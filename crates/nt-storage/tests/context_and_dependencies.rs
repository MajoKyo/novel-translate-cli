//! Real SQLite v7 & filesystem integration tests for P03-T04 dependencies, P03-T05 skills,
//! and v5->v6->v7 migration of M2 workspaces with `volumes/vol-01/images/source/...` images.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use nt_application::dependency::{
    DependencyEdge, DependencyEdgeKind, DependencyNode, DependencyRepository,
    DependencyStorageError, DependencyWriteRequest, OccurrenceRecord, RevisionId, RuleScope,
    ScopeIdentifier, SourceScopeAnchor, TranslationUnitId, invalidate_on_context_change,
    invalidate_on_new_rule, record_dependencies,
};
use nt_application::object_store::ImmutableObjectStore;
use nt_application::revision::{
    AuthorKind, QualityState, RevisionAuthor, RevisionRepository, RevisionWriteRequest,
    StateTransitionWriteRequest, TranslationUnitKey, TranslationUnitKind, UnitStateTransition,
    ValidityState,
};
use nt_application::skills::{
    ConfirmLocalSkillImportRequest, SeriesSharedSelection, SeriesSkillRepository,
    SharedContentRole, SharedLibraryRegistryPort, SharedLookupQuery, SkillServiceError, SkillStage,
    WorkspaceArtifactKind, confirm_local_skill_import, preview_local_skill_from_bytes,
};
use nt_application::volume_import::{
    ImportOperation, ImportedVolumeState, StagedPayload, VolumeImportRepository,
    VolumeImportWriteRequest, VolumeResource,
};
use nt_application::workspace::{WorkspaceRepository, create_workspace};
use nt_domain::chapter_map::BlockUnitRange;
use nt_domain::revision::{QualityEvent, ReviewEvidence};
use nt_domain::source_range::SourceBlockId;
use nt_domain::source_scope::ScopeMode;
use nt_domain::workspace::{GenerationId, OperationId, SeriesId, VolumeId};
use nt_storage::{
    FileImportSourceStore, FileObjectStore, FileSharedLibraryRegistry, SqliteDependencyRepository,
    SqliteGenerationWriter, SqliteRevisionRepository, SqliteSeriesSkillRepository,
    SqliteWorkspaceRepository, stage_import_payload,
};
use rusqlite::Connection;

static NEXT_DIR: AtomicUsize = AtomicUsize::new(0);

struct TempWorkspace {
    base: PathBuf,
    root: PathBuf,
    series_id: SeriesId,
    vol1: VolumeId,
    vol2: VolumeId,
}

impl TempWorkspace {
    fn new(label: &str) -> Self {
        let base = std::env::temp_dir().join(format!(
            "nt-storage-p03-ctx-{label}-{}-{}",
            std::process::id(),
            NEXT_DIR.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&base).unwrap();
        let root = base.join("series");
        let meta = create_workspace(&SqliteWorkspaceRepository, &root).unwrap();
        assert_eq!(meta.schema_version, 9);
        let vol1 = VolumeId::parse("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa").unwrap();
        let vol2 = VolumeId::parse("bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb").unwrap();
        let conn = Connection::open(root.join("series.sqlite3")).unwrap();
        conn.execute_batch("PRAGMA foreign_keys = ON;").unwrap();
        for (vol, title) in [(&vol1, "Tập 1"), (&vol2, "Tập 2")] {
            conn.execute(
                "INSERT INTO volumes (series_id, volume_id, display_title, created_at_utc_ms)
                 VALUES (?1, ?2, ?3, 10)",
                (meta.series.id.as_str(), vol.as_str(), title),
            )
            .unwrap();
        }
        Self {
            base,
            root,
            series_id: meta.series.id,
            vol1,
            vol2,
        }
    }

    fn import_volume(
        &self,
        op_ord: u128,
        parent: &str,
        volume: &VolumeId,
        seed: u8,
    ) -> (GenerationId, [u8; 32]) {
        let writer = SqliteGenerationWriter::open(&self.root).unwrap();
        let store = FileObjectStore::new(&self.root).unwrap();
        let epub_bytes = format!("epub-{}", volume.as_str());
        let epub_obj = store.put(&mut epub_bytes.as_bytes()).unwrap();
        let epub_sha256 = *epub_obj.hash.as_bytes();
        let payload: StagedPayload = stage_import_payload(
            &store,
            &mut format!("payload-{}", volume.as_str()).as_bytes(),
        )
        .unwrap();
        let next_gen = gen_id(op_ord);
        let req = VolumeImportWriteRequest::new(
            self.series_id.clone(),
            op(op_ord),
            GenerationId::parse(parent).unwrap(),
            next_gen.clone(),
            ImportOperation::Publish {
                volume_id: volume.clone(),
                state: ImportedVolumeState {
                    mode: ScopeMode::Story,
                    epub_sha256,
                    mapping_version: [seed; 32],
                    payload,
                },
                resources: Vec::new(),
                default_delta: None,
            },
            vec![epub_obj, payload.object],
        )
        .unwrap();
        writer.commit_volume_import(req).unwrap();
        (next_gen, epub_sha256)
    }

    #[allow(clippy::too_many_arguments)]
    fn seed_translated_unit(
        &self,
        op_ord: u128,
        parent: &GenerationId,
        volume: &VolumeId,
        epub_sha256: [u8; 32],
        unit_seed: u8,
        rev_seed: &str,
        body: &str,
    ) -> (GenerationId, TranslationUnitId, RevisionId) {
        let store = FileObjectStore::new(&self.root).unwrap();
        let body_obj = store.put(&mut body.as_bytes()).unwrap();
        let unit_key = TranslationUnitKey {
            scope: SourceScopeAnchor {
                series_id: self.series_id.clone(),
                volume_id: volume.clone(),
                epub_sha256,
                parser_version: "p03-v1".to_owned(),
                mapping_version: [unit_seed; 32],
            },
            kind: TranslationUnitKind::Body,
            unit_ranges: vec![BlockUnitRange {
                canonical_path: "OEBPS/ch01.xhtml".to_owned(),
                block_id: SourceBlockId::from_bytes([unit_seed; 32]),
                start: 0,
                end: 10,
            }],
        };
        let unit_id = unit_key.derive_unit_id().unwrap();
        let rev_id = RevisionId::parse(rev_seed.repeat(32)).unwrap();
        let save_gen = gen_id(op_ord);
        let repo = SqliteRevisionRepository::open(&self.root).unwrap();

        let req = RevisionWriteRequest {
            operation_id: op(op_ord),
            expected_parent_generation: parent.clone(),
            result_generation: save_gen,
            unit_key,
            unit_id,
            revision_id: rev_id.clone(),
            parent_revision_id: None,
            body_object: body_obj,
            author: RevisionAuthor {
                kind: AuthorKind::Human,
                label: "translator".to_owned(),
            },
            reason: "Initial draft".to_owned(),
            attached_objects: Vec::new(),
            outbox: None,
        };
        let res = repo.save_revision(req, body).unwrap();

        let approve_gen = gen_id(op_ord + 100);
        repo.transition_unit_state(StateTransitionWriteRequest {
            operation_id: op(op_ord + 100),
            expected_parent_generation: res.generation.generation_id.clone(),
            result_generation: approve_gen.clone(),
            volume_id: volume.clone(),
            unit_id,
            transition: UnitStateTransition::Quality(QualityEvent::Approve {
                expected_revision: rev_id.clone(),
                evidence: ReviewEvidence {
                    review_id: "rev-01".to_owned(),
                    target_revision: rev_id.clone(),
                    verifier_label: "Reviewer".to_owned(),
                    basis_refs: vec!["OK".to_owned()],
                },
            }),
        })
        .unwrap();
        (approve_gen, unit_id, rev_id)
    }
}

impl Drop for TempWorkspace {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.base);
    }
}

fn op(n: u128) -> OperationId {
    OperationId::parse(format!("{n:032x}")).unwrap()
}

fn gen_id(n: u128) -> GenerationId {
    GenerationId::parse(format!("{n:032x}")).unwrap()
}

fn sid(v: &str) -> ScopeIdentifier {
    ScopeIdentifier::parse(v).unwrap()
}

#[test]
fn sqlite_dependency_repo_persists_validates_endpoints_and_preserves_quality_on_invalidation() {
    let ws = TempWorkspace::new("dep-sqlite");
    let (g_imp1, epub1) = ws.import_volume(1, "g0", &ws.vol1, 1);
    let (g_imp2, epub2) = ws.import_volume(2, g_imp1.as_str(), &ws.vol2, 2);
    let (g_after_u1, u1, r1) =
        ws.seed_translated_unit(10, &g_imp2, &ws.vol1, epub1, 1, "a", "Đoạn một.");
    let (g_after_u2, u2, r2) =
        ws.seed_translated_unit(11, &g_after_u1, &ws.vol2, epub2, 2, "b", "Đoạn hai.");

    let dep_repo = SqliteDependencyRepository::open(&ws.root).unwrap();
    let rule_node = DependencyNode::RuleEntry {
        rule_id: sid("term-ve-mua-ha"),
        rule_version: 1,
    };
    let u1_node = DependencyNode::TranslationUnit {
        volume_id: ws.vol1.clone(),
        unit_id: u1,
        revision_id: Some(r1),
    };

    // Missing TranslationUnit endpoint must be rejected cleanly by SQLite storage.
    let missing_unit_node = DependencyNode::TranslationUnit {
        volume_id: ws.vol1.clone(),
        unit_id: TranslationUnitId::from_bytes([99; 32]),
        revision_id: None,
    };
    let err = record_dependencies(
        &dep_repo,
        &ws.series_id,
        DependencyWriteRequest {
            operation_id: op(300),
            expected_parent_generation: g_after_u2.clone(),
            result_generation: gen_id(300),
            edges: vec![DependencyEdge {
                series_id: ws.series_id.clone(),
                edge_id: sid("e-missing-unit"),
                kind: DependencyEdgeKind::UnitUsesContext,
                from: missing_unit_node,
                to: rule_node.clone(),
                provided_in_context: true,
                model_reported_used: true,
                unit_scope: None,
                detail: "missing unit".to_owned(),
            }],
            occurrences: Vec::new(),
        },
    )
    .unwrap_err();
    assert!(matches!(
        err,
        DependencyStorageError::MissingEndpoint { .. }
    ));

    // Record valid edge + occurrence on u1 & u2 (u1 has edge, u2 only has occurrence).
    let g_dep = record_dependencies(
        &dep_repo,
        &ws.series_id,
        DependencyWriteRequest {
            operation_id: op(301),
            expected_parent_generation: g_after_u2,
            result_generation: gen_id(301),
            edges: vec![DependencyEdge {
                series_id: ws.series_id.clone(),
                edge_id: DependencyEdge::derive_edge_id(
                    &ws.series_id,
                    DependencyEdgeKind::UnitUsesContext,
                    &u1_node,
                    &rule_node,
                ),
                kind: DependencyEdgeKind::UnitUsesContext,
                from: u1_node,
                to: rule_node.clone(),
                provided_in_context: true,
                model_reported_used: false,
                unit_scope: Some(RuleScope::WholeSeries),
                detail: "supplied context".to_owned(),
            }],
            occurrences: vec![OccurrenceRecord {
                series_id: ws.series_id.clone(),
                occurrence_id: sid("occ-u2"),
                volume_id: ws.vol2.clone(),
                unit_id: u2,
                revision_id: Some(r2),
                chapter_anchor: sid("ch-01"),
                scene_milestone: None,
                lookup_key: "Ga Mây".to_owned(),
                source_range: BlockUnitRange {
                    canonical_path: "OEBPS/ch01.xhtml".to_owned(),
                    block_id: SourceBlockId::from_bytes([2; 32]),
                    start: 0,
                    end: 6,
                },
                source_scope: SourceScopeAnchor {
                    series_id: ws.series_id.clone(),
                    volume_id: ws.vol2.clone(),
                    epub_sha256: epub2,
                    parser_version: "p03-v1".to_owned(),
                    mapping_version: [2; 32],
                },
                rule_id: None,
                entity_id: None,
            }],
        },
    )
    .unwrap();
    assert_eq!(dep_repo.list_edges(&ws.series_id).unwrap().len(), 1);
    assert_eq!(dep_repo.list_occurrences(&ws.series_id).unwrap().len(), 1);

    // Propagate context change on `term-ve-mua-ha` -> invalidates u1, keeps QualityState::Approved, leaves u2 Valid!
    let inv = invalidate_on_context_change(
        &dep_repo,
        &ws.series_id,
        op(302),
        g_dep.generation_id.clone(),
        gen_id(302),
        &rule_node,
        true,
        "Sửa thuật ngữ Vé mùa hạ",
    )
    .unwrap();
    assert!(inv.invalidated_units.contains(&u1));
    assert!(!inv.invalidated_units.contains(&u2));

    let rev_repo = SqliteRevisionRepository::open(&ws.root).unwrap();
    let s1 = rev_repo
        .read_unit_snapshot(&ws.vol1, &u1)
        .unwrap()
        .expect("u1 snapshot");
    let s2 = rev_repo
        .read_unit_snapshot(&ws.vol2, &u2)
        .unwrap()
        .expect("u2 snapshot");
    assert!(matches!(
        s1.state.validity,
        ValidityState::NeedsRevalidation { .. }
    ));
    assert!(matches!(s1.state.quality, QualityState::Approved(_)));
    assert_eq!(s2.state.validity, ValidityState::Valid);

    // Adding new rule "Ga Mây" hits u2 via SQLite occurrence index.
    let occ_inv = invalidate_on_new_rule(
        &dep_repo,
        &ws.series_id,
        op(303),
        inv.generation.generation_id,
        gen_id(303),
        &sid("place-ga-may"),
        &["Ga Mây".to_owned()],
        &RuleScope::Volume(ws.vol2.clone()),
    )
    .unwrap();
    assert!(occ_inv.invalidated_units.contains(&u2));
    let s2_after = rev_repo
        .read_unit_snapshot(&ws.vol2, &u2)
        .unwrap()
        .expect("u2 after new rule");
    assert!(matches!(
        s2_after.state.validity,
        ValidityState::NeedsRevalidation { .. }
    ));
}

#[test]
fn sqlite_and_fs_skill_stores_persist_across_reopen_and_refuse_overwrite() {
    let ws = TempWorkspace::new("skills-sqlite");
    let shared_dir = ws.base.join("shared");
    let nested_ws = shared_dir.join("other-series-ws");
    fs::create_dir_all(nested_ws.join("Skills")).unwrap();
    fs::write(
        shared_dir.join("kanji.md"),
        "# Từ điển mẫu\n\n## 夏駅\nGa mùa hạ\n",
    )
    .unwrap();
    fs::write(
        shared_dir.join("ch01-draft.md"),
        "<!-- translation-format: 1 -->\nBản nháp thuộc workspace\n",
    )
    .unwrap();
    fs::write(
        nested_ws.join("Skills").join("SKILL.md"),
        "<!-- skill-format: 1 -->\n# Riêng khác\n",
    )
    .unwrap();

    let reg_file = ws.base.join("shared-registry.txt");
    let registry = FileSharedLibraryRegistry::open(&reg_file);
    let reg = registry
        .register_path(&shared_dir, std::slice::from_ref(&nested_ws))
        .unwrap();
    assert_eq!(reg.files.len(), 1);
    assert_eq!(reg.files[0].relative_path, "kanji.md");
    assert_eq!(reg.excluded_workspace_files.len(), 2);
    assert!(
        reg.excluded_workspace_files
            .iter()
            .any(|(_, k)| *k == WorkspaceArtifactKind::ChapterDraftMarkdown)
    );
    assert!(
        reg.excluded_workspace_files
            .iter()
            .any(|(p, _)| p.contains("other-series-ws"))
    );
    assert!(reg.warnings.iter().any(|w| w.contains("other-series-ws")));

    // CP03-B04: re-registering unchanged path preserves config_version; adding a new file keeps it Suggested.
    let unchanged = registry
        .register_path(&shared_dir, std::slice::from_ref(&nested_ws))
        .unwrap();
    assert_eq!(unchanged.config_version, reg.config_version);

    fs::write(
        shared_dir.join("new-glossary.md"),
        "## Bến Sương\nTên địa danh\n",
    )
    .unwrap();
    let with_new = registry.register_path(&shared_dir, &[nested_ws]).unwrap();
    assert_eq!(with_new.config_version, reg.config_version + 1);
    assert_eq!(with_new.files.len(), 1);
    assert_eq!(
        with_new.suggested_new_files,
        vec!["new-glossary.md".to_owned()]
    );

    // Reopen registry cleanly from disk and lookup Kanji `夏駅`.
    let reopened_reg = FileSharedLibraryRegistry::open(&reg_file);
    let hits = reopened_reg
        .lookup_section(
            &reg.source_id,
            &SharedLookupQuery {
                key: "夏駅".to_owned(),
                target_language: None,
            },
        )
        .unwrap();
    assert_eq!(hits.len(), 1);

    let skill_repo = SqliteSeriesSkillRepository::open(&ws.root).unwrap();
    let g1 = skill_repo
        .save_shared_selection(
            &SeriesSharedSelection {
                series_id: ws.series_id.clone(),
                source_id: reg.source_id,
                canonical_path: reg.canonical_path,
                role: SharedContentRole::Lookup,
                stages: vec![SkillStage::Translation],
                enabled: true,
                pinned_sha256: reg.files[0].content_sha256,
                config_version: 1,
            },
            op(10),
            GenerationId::parse("g0").unwrap(),
            gen_id(10),
        )
        .unwrap();
    assert_eq!(
        skill_repo
            .list_shared_selections(&ws.series_id)
            .unwrap()
            .len(),
        1
    );

    let sample_md = "<!-- skill-format: 1 -->\n# Sân ga mùa hạ\n\n## Địa danh\n### Ga Mây\n- Tên gốc: 雲駅\n- Tên dịch: Ga Mây\n- Phạm vi: Toàn bộ bộ truyện\n";
    let preview = preview_local_skill_from_bytes(sample_md.as_bytes(), None).unwrap();
    let ids: Vec<_> = preview
        .preview
        .readable
        .iter()
        .map(|e| e.id.clone())
        .collect();
    let published = confirm_local_skill_import(
        &skill_repo,
        ConfirmLocalSkillImportRequest {
            series_id: ws.series_id.clone(),
            operation_id: op(11),
            expected_parent_generation: g1.generation_id,
            result_generation: gen_id(11),
            relative_path: "Skills/SKILL.md".to_owned(),
            approved_by: "Owner".to_owned(),
            preview: preview.clone(),
            confirmed_entry_ids: ids.clone(),
        },
        Some(sample_md.as_bytes()),
    )
    .unwrap();
    assert_eq!(published.published_count, 1);
    assert!(ws.root.join("Skills").join("SKILL.md").is_file());

    // Reopen repository -> entry + history persisted cleanly.
    let reopened_repo = SqliteSeriesSkillRepository::open(&ws.root).unwrap();
    assert_eq!(
        reopened_repo
            .load_local_skill_entries(&ws.series_id)
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        reopened_repo
            .read_local_skill_history(&ws.series_id)
            .unwrap()
            .len(),
        1
    );

    // Calling confirm again refuses overwrite and returns DestinationAlreadyExistsRequiresSync.
    let err = confirm_local_skill_import(
        &reopened_repo,
        ConfirmLocalSkillImportRequest {
            series_id: ws.series_id.clone(),
            operation_id: op(12),
            expected_parent_generation: gen_id(11),
            result_generation: gen_id(12),
            relative_path: "Skills/SKILL.md".to_owned(),
            approved_by: "Owner".to_owned(),
            preview,
            confirmed_entry_ids: ids,
        },
        Some(sample_md.as_bytes()),
    )
    .unwrap_err();
    assert!(matches!(
        err,
        SkillServiceError::DestinationAlreadyExistsRequiresSync { .. }
    ));
}

#[test]
fn cp03_b01_b04_b05_skill_replay_rollback_empty_title_and_cas_operation_conflicts() {
    use nt_domain::workspace::GenerationCommitError;

    // 1. Empty series_title creates template & SQLite row cleanly; replay after commit returns replayed=true.
    let ws = TempWorkspace::new("b01-replay");
    let repo = SqliteSeriesSkillRepository::open(&ws.root).unwrap();
    let created = repo
        .create_empty_local_skill(
            &ws.series_id,
            "",
            "Skills/SKILL.md",
            op(70),
            GenerationId::parse("g0").unwrap(),
            gen_id(70),
        )
        .unwrap();
    assert!(!created.generation.replayed);
    assert!(ws.root.join("Skills").join("SKILL.md").is_file());

    let replayed = repo
        .create_empty_local_skill(
            &ws.series_id,
            "   ",
            "Skills/SKILL.md",
            op(70),
            GenerationId::parse("g0").unwrap(),
            gen_id(70),
        )
        .unwrap();
    assert!(replayed.generation.replayed);
    assert_eq!(replayed.generation.generation_id, gen_id(70));

    // 2. Stale parent generation during creation of a new path MUST roll back the newly created file (zero orphan!).
    let stale_err = repo
        .create_empty_local_skill(
            &ws.series_id,
            "Sân ga mùa hạ",
            "Skills/ALT.md",
            op(71),
            GenerationId::parse("g0").unwrap(),
            gen_id(71),
        )
        .unwrap_err();
    assert!(matches!(
        stale_err,
        SkillServiceError::GenerationCommit(GenerationCommitError::StaleGeneration)
    ));
    assert!(!ws.root.join("Skills").join("ALT.md").exists());

    // 3. CP03-B05: Same operation_id with changed `stages` or dependency `rule_version`/`unit_scope` -> OperationConflict!
    let shared_dir = ws.base.join("shared");
    fs::create_dir_all(&shared_dir).unwrap();
    fs::write(shared_dir.join("notes.md"), "# Ghi chú chung\nGọn nhẹ.\n").unwrap();
    let reg = FileSharedLibraryRegistry::open(ws.base.join("reg.txt"))
        .register_path(&shared_dir, &[])
        .unwrap();
    let sel_op = op(72);
    let sel_res = repo
        .save_shared_selection(
            &SeriesSharedSelection {
                series_id: ws.series_id.clone(),
                source_id: reg.source_id.clone(),
                canonical_path: reg.canonical_path.clone(),
                role: SharedContentRole::Style,
                stages: vec![SkillStage::Translation],
                enabled: true,
                pinned_sha256: reg.files[0].content_sha256,
                config_version: 1,
            },
            sel_op.clone(),
            gen_id(70),
            gen_id(72),
        )
        .unwrap();
    assert_eq!(sel_res.generation_id, gen_id(72));

    let conflict_stages = repo
        .save_shared_selection(
            &SeriesSharedSelection {
                series_id: ws.series_id.clone(),
                source_id: reg.source_id,
                canonical_path: reg.canonical_path,
                role: SharedContentRole::Style,
                stages: vec![SkillStage::Review],
                enabled: true,
                pinned_sha256: reg.files[0].content_sha256,
                config_version: 1,
            },
            sel_op,
            gen_id(70),
            gen_id(72),
        )
        .unwrap_err();
    assert_eq!(
        conflict_stages,
        SkillServiceError::GenerationCommit(GenerationCommitError::OperationConflict)
    );

    // Same operation_id in DependencyRepository with changed `rule_version` / `unit_scope` -> OperationConflict!
    let dep_repo = SqliteDependencyRepository::open(&ws.root).unwrap();
    let (_, epub1) = ws.import_volume(73, gen_id(72).as_str(), &ws.vol1, 7);
    let (g_u1, u1, r1) = ws.seed_translated_unit(
        74,
        &gen_id(73),
        &ws.vol1,
        epub1,
        7,
        "7",
        "Đoạn thử xung đột.",
    );
    let dep_op = op(75);
    record_dependencies(
        &dep_repo,
        &ws.series_id,
        DependencyWriteRequest {
            operation_id: dep_op.clone(),
            expected_parent_generation: g_u1.clone(),
            result_generation: gen_id(75),
            edges: vec![DependencyEdge {
                series_id: ws.series_id.clone(),
                edge_id: sid("e-conflict-test"),
                kind: DependencyEdgeKind::UnitUsesContext,
                from: DependencyNode::TranslationUnit {
                    volume_id: ws.vol1.clone(),
                    unit_id: u1,
                    revision_id: Some(r1.clone()),
                },
                to: DependencyNode::RuleEntry {
                    rule_id: sid("style-01"),
                    rule_version: 1,
                },
                provided_in_context: true,
                model_reported_used: true,
                unit_scope: Some(RuleScope::WholeSeries),
                detail: "v1".to_owned(),
            }],
            occurrences: Vec::new(),
        },
    )
    .unwrap();

    let dep_conflict = record_dependencies(
        &dep_repo,
        &ws.series_id,
        DependencyWriteRequest {
            operation_id: dep_op,
            expected_parent_generation: g_u1,
            result_generation: gen_id(75),
            edges: vec![DependencyEdge {
                series_id: ws.series_id.clone(),
                edge_id: sid("e-conflict-test"),
                kind: DependencyEdgeKind::UnitUsesContext,
                from: DependencyNode::TranslationUnit {
                    volume_id: ws.vol1.clone(),
                    unit_id: u1,
                    revision_id: Some(r1),
                },
                to: DependencyNode::RuleEntry {
                    rule_id: sid("style-01"),
                    rule_version: 2,
                },
                provided_in_context: true,
                model_reported_used: true,
                unit_scope: Some(RuleScope::WholeSeries),
                detail: "v1".to_owned(),
            }],
            occurrences: Vec::new(),
        },
    )
    .unwrap_err();
    assert_eq!(
        dep_conflict,
        DependencyStorageError::GenerationCommit(GenerationCommitError::OperationConflict)
    );
}

#[cfg(windows)]
#[test]
fn cp03_b04_windows_case_insensitive_dedup_and_ntfs_junction_rejection() {
    use std::process::{Command, Stdio};

    let ws = TempWorkspace::new("b04-win");
    let shared_dir = ws.base.join("SharedCaseDir");
    fs::create_dir_all(&shared_dir).unwrap();
    fs::write(shared_dir.join("terms.md"), "## 夏駅\nGa mùa hạ\n").unwrap();

    let reg = FileSharedLibraryRegistry::open(ws.base.join("reg.txt"));
    let r1 = reg.register_path(&shared_dir, &[]).unwrap();

    // Windows case-insensitive dedup against lowercase alias.
    let lower_alias = ws.base.join("sharedcasedir");
    let r2 = reg.register_path(&lower_alias, &[]).unwrap();
    assert_eq!(r1.source_id, r2.source_id);
    assert_eq!(r1.config_version, r2.config_version);

    // Create an unprivileged NTFS directory junction pointing to `shared_dir`.
    let junction = ws.base.join("shared-junction");
    let status = Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(&junction)
        .arg(&shared_dir)
        .stdout(Stdio::null())
        .status()
        .unwrap();
    assert!(status.success());

    // Direct registration of junction must be rejected before canonicalize!
    let err = reg.register_path(&junction, &[]).unwrap_err();
    assert!(matches!(err, SkillServiceError::InvalidRelativePath(_)));

    // Nested junction loop back to parent inside a directory must be skipped cleanly without infinite recursion!
    let outer = ws.base.join("outer-shared");
    fs::create_dir_all(&outer).unwrap();
    fs::write(outer.join("safe.md"), "# An toàn\nNội dung\n").unwrap();
    let nested_junction = outer.join("loop-parent");
    let status_nested = Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(&nested_junction)
        .arg(&outer)
        .stdout(Stdio::null())
        .status()
        .unwrap();
    assert!(status_nested.success());

    let outer_reg = reg.register_path(&outer, &[]).unwrap();
    assert_eq!(outer_reg.files.len(), 1);
    assert!(outer_reg.warnings.iter().any(|w| w.contains("loop-parent")));
}

#[test]
fn opening_v5_workspace_with_vol01_imported_images_migrates_cleanly_to_v7() {
    let ws = TempWorkspace::new("v5-vol01-upgrade");
    let store = FileObjectStore::new(&ws.root).unwrap();
    let epub_obj = store
        .put(&mut b"fake-epub-archive-bytes".as_slice())
        .unwrap();
    let payload: StagedPayload =
        stage_import_payload(&store, &mut b"imported-payload".as_slice()).unwrap();

    // Pre-register `vol-01` folder (as M2 v5 workspace does on volume creation) and materialize
    // using `FileImportSourceStore::volume_source_relative_path`.
    let conn = Connection::open(ws.root.join("series.sqlite3")).unwrap();
    conn.execute(
        "INSERT OR REPLACE INTO volume_folders (series_id, volume_id, folder_name) VALUES (?1, ?2, 'vol-01')",
        (ws.series_id.as_str(), ws.vol1.as_str()),
    )
    .unwrap();
    drop(conn);

    // Place a volume image inside `volumes/vol-01/images/source/...` (M2 schema v5 layout).
    let img_bytes = b"\x89PNG\r\n\x1a\nfake-cover-bytes";
    let img_obj = store.put(&mut &img_bytes[..]).unwrap();
    let import_store = FileImportSourceStore::new(&ws.root).unwrap();
    let vol01_rel =
        FileImportSourceStore::volume_source_relative_path("vol-01", "OEBPS/images/cover.png")
            .unwrap();
    import_store
        .materialize_at(&vol01_rel, img_obj, &mut &img_bytes[..])
        .unwrap();

    let writer = SqliteGenerationWriter::open(&ws.root).unwrap();
    let req = VolumeImportWriteRequest::new(
        ws.series_id.clone(),
        op(50),
        GenerationId::parse("g0").unwrap(),
        gen_id(50),
        ImportOperation::Publish {
            volume_id: ws.vol1.clone(),
            state: ImportedVolumeState {
                mode: ScopeMode::Story,
                epub_sha256: *epub_obj.hash.as_bytes(),
                mapping_version: [5; 32],
                payload,
            },
            resources: vec![VolumeResource {
                role: "Image".into(),
                canonical_path: "OEBPS/images/cover.png".to_owned(),
                source_relative_path: Some(vol01_rel),
                object: img_obj,
            }],
            default_delta: None,
        },
        vec![epub_obj, img_obj, payload.object],
    )
    .unwrap();
    writer.commit_volume_import(req).unwrap();
    drop(writer);

    let conn = Connection::open(ws.root.join("series.sqlite3")).unwrap();
    conn.execute_batch(
        "DROP TABLE p03_reuse_provenance;
         DROP TABLE p03_approval_intents;
         DROP TABLE p03_candidate_versions;
         DROP TABLE p03_candidate_occurrences;
         DROP TABLE p03_candidates;
         DROP TABLE p03_local_skill_history;
         DROP TABLE p03_local_skill_entries;
         DROP TABLE p03_local_skill_documents;
         DROP TABLE p03_shared_skill_selections;
         DROP TABLE p03_occurrences;
         DROP TABLE p03_dependency_edges;
         DROP TABLE p03_markdown_outbox;
         DROP TABLE p03_projection_units;
         DROP TABLE p03_projections;
         DROP TABLE p03_state_events;
         DROP TABLE p03_unit_states;
         DROP TABLE p03_revisions;
         DROP TABLE p03_unit_source_ranges;
         DROP TABLE p03_translation_units;
         PRAGMA user_version = 5;
         PRAGMA wal_checkpoint(TRUNCATE);",
    )
    .unwrap();
    drop(conn);

    // Opening the M2 schema v5 workspace must migrate cleanly v5 -> v6 -> v7 without CorruptWorkspace!
    let opened = SqliteWorkspaceRepository.open(&ws.root).unwrap();
    assert_eq!(opened.schema_version, 9);
    assert_eq!(opened.current_generation, gen_id(50));
}
