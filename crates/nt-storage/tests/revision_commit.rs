//! V-02 contract tests: revision lineage, M2 coexistence, schema v5->v6, outbox recovery, and anti-regression.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Barrier};

use nt_application::object_store::ImmutableObjectStore;
use nt_application::revision::{
    MARKDOWN_OUTBOX_DEFERRED_NOTICE, OutboxJobStatus, RevisionCommitError, RevisionReadError,
    RevisionRepository, StateTransitionWriteRequest, UnitStateTransition,
};
use nt_application::volume_import::{
    ImportOperation, ImportWriteError, ImportedVolumeState, StagedPayload, VolumeImportRepository,
    VolumeImportWriteRequest,
};
use nt_application::workspace::{WorkspaceRepository, create_workspace};
use nt_domain::chapter_map::BlockUnitRange;
use nt_domain::draft_template::{
    DraftProjectedUnit, DraftProjectionSpec, parse_draft_markdown, render_draft_markdown,
};
use nt_domain::object::{ObjectHash, ObjectReference};
use nt_domain::revision::{
    AuthorKind, EditSourceLocationCheck, ExecutionEvent, ExecutionState, ExecutionTaskId,
    InvalidationReason, OutboxJobId, QualityEvent, QualityState, ReviewEvidence, RevisionAuthor,
    RevisionId, RevisionWriteRequest, SourceScopeAnchor, TranslationUnitKey, TranslationUnitKind,
    ValidityEvent, ValidityState, validate_editable_locations,
};
use nt_domain::source_range::SourceBlockId;
use nt_domain::source_scope::ScopeMode;
use nt_domain::workspace::{GenerationCommitError, GenerationId, OperationId, SeriesId, VolumeId};
use nt_storage::{
    FileObjectStore, SqliteGenerationReader, SqliteGenerationWriter, SqliteRevisionRepository,
    SqliteVolumeImportReader, SqliteWorkspaceRepository, stage_import_payload,
};
use rusqlite::Connection;
use sha2::{Digest, Sha256};

static NEXT_DIR: AtomicUsize = AtomicUsize::new(0);

struct TestWorkspace {
    base: PathBuf,
    root: PathBuf,
    series: SeriesId,
    vol1: VolumeId,
    vol2: VolumeId,
}

impl TestWorkspace {
    fn new(create_at_v6: bool) -> Self {
        let base = std::env::temp_dir().join(format!(
            "nt-storage-p03-rev-{}-{}",
            std::process::id(),
            NEXT_DIR.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&base).unwrap();
        let root = base.join("series");
        let metadata = create_workspace(&SqliteWorkspaceRepository, &root).unwrap();
        let vol1 = VolumeId::parse("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa").unwrap();
        let vol2 = VolumeId::parse("bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb").unwrap();

        let conn = Connection::open(root.join("series.sqlite3")).unwrap();
        conn.execute_batch("PRAGMA foreign_keys = ON;").unwrap();
        for (vol, title) in [(&vol1, "Tập 1 — Chương 1"), (&vol2, "Tập 2 — Chương 1")] {
            conn.execute(
                "INSERT INTO volumes(series_id, volume_id, display_title, created_at_utc_ms) VALUES (?1, ?2, ?3, 10)",
                (metadata.series.id.as_str(), vol.as_str(), title),
            )
            .unwrap();
        }
        if !create_at_v6 {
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
        }
        drop(conn);

        Self {
            base,
            root,
            series: metadata.series.id,
            vol1,
            vol2,
        }
    }

    fn import_volume(
        &self,
        op_ordinal: u128,
        parent: &str,
        volume: &VolumeId,
        epub_tag: &[u8],
        mapping_seed: u8,
        payload_bytes: &[u8],
    ) -> (GenerationId, [u8; 32]) {
        let writer = SqliteGenerationWriter::open(&self.root).unwrap();
        let store = FileObjectStore::new(&self.root).unwrap();
        let epub_obj = store.put(&mut &epub_tag[..]).unwrap();
        let epub_sha256 = *epub_obj.hash.as_bytes();
        let payload: StagedPayload = stage_import_payload(&store, &mut &payload_bytes[..]).unwrap();
        let gen_val = GenerationId::parse(format!("{op_ordinal:032x}")).unwrap();
        let req = VolumeImportWriteRequest::new(
            self.series.clone(),
            op(op_ordinal),
            GenerationId::parse(parent).unwrap(),
            gen_val.clone(),
            ImportOperation::Publish {
                volume_id: volume.clone(),
                state: ImportedVolumeState {
                    mode: ScopeMode::Story,
                    epub_sha256,
                    mapping_version: [mapping_seed; 32],
                    payload,
                },
                resources: Vec::new(),
                default_delta: None,
            },
            vec![epub_obj, payload.object],
        )
        .unwrap();
        let res = writer.commit_volume_import(req).unwrap();
        assert_eq!(res.generation_id, gen_val);
        (gen_val, epub_sha256)
    }

    fn scope(
        &self,
        volume: &VolumeId,
        epub_sha256: [u8; 32],
        mapping_seed: u8,
    ) -> SourceScopeAnchor {
        SourceScopeAnchor {
            series_id: self.series.clone(),
            volume_id: volume.clone(),
            epub_sha256,
            parser_version: "parser-v2".to_owned(),
            mapping_version: [mapping_seed; 32],
        }
    }
}

impl Drop for TestWorkspace {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.base);
    }
}

fn op(n: u128) -> OperationId {
    OperationId::parse(format!("a{:031x}", n)).unwrap()
}

fn rev(n: u128) -> RevisionId {
    RevisionId::parse(format!("b{:031x}", n)).unwrap()
}

fn job(n: u128) -> OutboxJobId {
    OutboxJobId::parse(format!("c{:031x}", n)).unwrap()
}

fn gen_id(n: u128) -> GenerationId {
    GenerationId::parse(format!("d{:031x}", n)).unwrap()
}

fn sha_ref(body: &str) -> ObjectReference {
    let mut h = Sha256::new();
    h.update(body.as_bytes());
    let digest: [u8; 32] = h.finalize().into();
    ObjectReference {
        hash: ObjectHash::from_bytes(digest),
        byte_len: body.len() as u64,
    }
}

fn make_unit_key(
    scope: SourceScopeAnchor,
    block_seed: u8,
    start: u32,
    end: u32,
) -> TranslationUnitKey {
    TranslationUnitKey {
        scope,
        kind: TranslationUnitKind::Body,
        unit_ranges: vec![BlockUnitRange {
            canonical_path: "OEBPS/ch01.xhtml".to_owned(),
            block_id: SourceBlockId::from_bytes([block_seed; 32]),
            start,
            end,
        }],
    }
}

fn make_save_req(
    op_n: u128,
    expected_parent: GenerationId,
    unit_key: TranslationUnitKey,
    rev_n: u128,
    parent_rev: Option<RevisionId>,
    body_utf8: &str,
    with_outbox: Option<(u128, &str, Option<[u8; 32]>)>,
) -> RevisionWriteRequest {
    let unit_id = unit_key.derive_unit_id().unwrap();
    let revision_id = rev(rev_n);
    let outbox = with_outbox.map(|(job_n, rel_path, expected_prev)| {
        let spec = DraftProjectionSpec {
            scope: unit_key.scope.clone(),
            chapter_anchor: "OEBPS/ch01.xhtml#heading-1".to_owned(),
            readonly_preamble: Some("> Tập 1 — Chương 1".to_owned()),
            units: vec![DraftProjectedUnit {
                unit_id,
                kind: unit_key.kind,
                revision_id: revision_id.clone(),
                text: body_utf8.to_owned(),
            }],
        };
        let rendered = render_draft_markdown(&spec).unwrap();
        rendered
            .into_outbox_plan(
                job(job_n),
                "OEBPS/ch01.xhtml#heading-1".to_owned(),
                rel_path.to_owned(),
                expected_prev,
            )
            .unwrap()
    });

    RevisionWriteRequest {
        operation_id: op(op_n),
        expected_parent_generation: expected_parent,
        result_generation: gen_id(op_n),
        unit_key,
        unit_id,
        revision_id,
        parent_revision_id: parent_rev,
        body_object: sha_ref(body_utf8),
        author: RevisionAuthor {
            kind: AuthorKind::Human,
            label: "Biên tập viên".to_owned(),
        },
        reason: "Chỉnh câu văn tự nhiên".to_owned(),
        attached_objects: Vec::new(),
        outbox,
    }
}

#[test]
fn tc01a_save_r1_then_manual_r2_reopen_preserves_history_and_verifies_objects() {
    let ws = TestWorkspace::new(true);
    let (g1, epub1) = ws.import_volume(1, "g0", &ws.vol1, b"epub-1", 20, b"vol1-v1");
    let scope = ws.scope(&ws.vol1, epub1, 20);
    let unit_key = make_unit_key(scope, 1, 0, 24);
    let unit_id = unit_key.derive_unit_id().unwrap();

    let repo = SqliteRevisionRepository::open(&ws.root).unwrap();
    let r1_body = "Bản dịch nháp đầu tiên.";
    let o1 = repo
        .save_revision(
            make_save_req(10, g1, unit_key.clone(), 1, None, r1_body, None),
            r1_body,
        )
        .unwrap();
    assert_eq!(o1.revision_id, rev(1));

    let r2_body = "Bản sửa tay hoàn chỉnh.";
    let o2 = repo
        .save_revision(
            make_save_req(
                11,
                o1.generation.generation_id.clone(),
                unit_key.clone(),
                2,
                Some(rev(1)),
                r2_body,
                None,
            ),
            r2_body,
        )
        .unwrap();
    assert_eq!(o2.revision_id, rev(2));
    drop(repo);

    // Reopen fresh and read back snapshot & complete lineage.
    let reopened = SqliteRevisionRepository::open(&ws.root).unwrap();
    let snapshot = reopened
        .read_unit_snapshot(&ws.vol1, &unit_id)
        .unwrap()
        .expect("unit snapshot");
    assert_eq!(snapshot.current.revision_id, rev(2));
    assert_eq!(snapshot.current.parent_revision_id, Some(rev(1)));
    assert_eq!(snapshot.current.body_utf8, r2_body);
    assert_eq!(snapshot.state.quality, QualityState::PendingReview);
    assert_eq!(snapshot.unit_ranges, unit_key.unit_ranges);

    let history = reopened.read_unit_history(&ws.vol1, &unit_id).unwrap();
    assert_eq!(history.len(), 2);
    assert_eq!(history[0].revision_id, rev(1));
    assert_eq!(history[0].body_utf8, r1_body);
    assert_eq!(history[1].revision_id, rev(2));
    assert_eq!(history[1].body_utf8, r2_body);

    // Tampering r1's immutable object file on disk is caught on history read.
    let r1_hash = history[0].body_object.hash.to_hex();
    let blob_path = ws.root.join("objects").join(format!("{r1_hash}.blob"));
    let mut perms = fs::metadata(&blob_path).unwrap().permissions();
    #[allow(clippy::permissions_set_readonly_false)]
    perms.set_readonly(false);
    fs::set_permissions(&blob_path, perms).unwrap();
    fs::write(&blob_path, b"corrupted payload bytes").unwrap();

    assert!(matches!(
        reopened.read_unit_history(&ws.vol1, &unit_id),
        Err(RevisionReadError::ObjectIntegrity(_))
    ));
}

#[test]
fn tc01b_rejects_wrong_parent_or_scope_without_mutating_db_or_object_refs() {
    let ws = TestWorkspace::new(true);
    let (g1, epub1) = ws.import_volume(1, "g0", &ws.vol1, b"epub-1", 20, b"vol1-v1");
    let repo = SqliteRevisionRepository::open(&ws.root).unwrap();

    // 1) Wrong parent revision for a brand-new unit.
    let scope_ok = ws.scope(&ws.vol1, epub1, 20);
    let key_ok = make_unit_key(scope_ok.clone(), 5, 0, 10);
    let body = "Thử sai parent";
    let err = repo
        .save_revision(
            make_save_req(20, g1.clone(), key_ok, 1, Some(rev(99)), body, None),
            body,
        )
        .unwrap_err();
    assert_eq!(err, RevisionCommitError::ParentRevisionMismatch);

    // 2) Wrong snapshot/mapping version vs imported volume.
    let wrong_scope = ws.scope(&ws.vol1, [99; 32], 20);
    let key_wrong = make_unit_key(wrong_scope, 5, 0, 10);
    let err = repo
        .save_revision(
            make_save_req(21, g1.clone(), key_wrong, 2, None, body, None),
            body,
        )
        .unwrap_err();
    assert_eq!(err, RevisionCommitError::VolumeScopeMismatch);

    // 3) Volume unimported (vol2).
    let unimported_scope = ws.scope(&ws.vol2, epub1, 20);
    let key_unimported = make_unit_key(unimported_scope, 5, 0, 10);
    let err = repo
        .save_revision(
            make_save_req(22, g1.clone(), key_unimported, 3, None, body, None),
            body,
        )
        .unwrap_err();
    assert_eq!(err, RevisionCommitError::VolumeScopeMismatch);

    // Verify zero revisions and generation stayed at g1.
    let conn = Connection::open(ws.root.join("series.sqlite3")).unwrap();
    let rev_count: i64 = conn
        .query_row("SELECT count(*) FROM p03_revisions", [], |r| r.get(0))
        .unwrap();
    let cur_gen: String = conn
        .query_row("SELECT generation_id FROM current_generation", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(rev_count, 0);
    assert_eq!(cur_gen, g1.as_str());
}

#[test]
fn tc01c_and_tc01d_persists_three_axes_independently_and_rejects_invalid_transitions() {
    let ws = TestWorkspace::new(true);
    let (g1, epub1) = ws.import_volume(1, "g0", &ws.vol1, b"epub-1", 20, b"vol1-v1");
    let scope = ws.scope(&ws.vol1, epub1, 20);
    let unit_key = make_unit_key(scope, 2, 0, 20);
    let unit_id = unit_key.derive_unit_id().unwrap();
    let repo = SqliteRevisionRepository::open(&ws.root).unwrap();

    let o1 = repo
        .save_revision(
            make_save_req(30, g1, unit_key.clone(), 1, None, "r1", None),
            "r1",
        )
        .unwrap();
    let o2 = repo
        .save_revision(
            make_save_req(
                31,
                o1.generation.generation_id.clone(),
                unit_key,
                2,
                Some(rev(1)),
                "r2",
                None,
            ),
            "r2",
        )
        .unwrap();
    let mut g = o2.generation.generation_id;

    // Invalid Quality: stale revision target r1 -> rejected, nothing advances.
    let err = repo
        .transition_unit_state(StateTransitionWriteRequest {
            operation_id: op(32),
            expected_parent_generation: g.clone(),
            result_generation: gen_id(32),
            volume_id: ws.vol1.clone(),
            unit_id,
            transition: UnitStateTransition::Quality(QualityEvent::Approve {
                expected_revision: rev(1),
                evidence: ReviewEvidence {
                    review_id: "rev-bad".to_owned(),
                    target_revision: rev(1),
                    verifier_label: "B".to_owned(),
                    basis_refs: vec!["span".to_owned()],
                },
            }),
        })
        .unwrap_err();
    assert!(matches!(
        err,
        RevisionCommitError::StateTransition(
            nt_domain::revision::StateTransitionError::StaleRevision { .. }
        )
    ));

    // Approve r2 with valid ReviewEvidence.
    let evidence = ReviewEvidence {
        review_id: "rev-ok-2".to_owned(),
        target_revision: rev(2),
        verifier_label: "Reviewer".to_owned(),
        basis_refs: vec!["unit-span-ok".to_owned()],
    };
    g = repo
        .transition_unit_state(StateTransitionWriteRequest {
            operation_id: op(33),
            expected_parent_generation: g,
            result_generation: gen_id(33),
            volume_id: ws.vol1.clone(),
            unit_id,
            transition: UnitStateTransition::Quality(QualityEvent::Approve {
                expected_revision: rev(2),
                evidence: evidence.clone(),
            }),
        })
        .unwrap()
        .generation
        .generation_id;

    // Mark Validity = NeedsRevalidation.
    g = repo
        .transition_unit_state(StateTransitionWriteRequest {
            operation_id: op(34),
            expected_parent_generation: g,
            result_generation: gen_id(34),
            volume_id: ws.vol1.clone(),
            unit_id,
            transition: UnitStateTransition::Validity(ValidityEvent::MarkNeedsRevalidation {
                reason: InvalidationReason::ContextChanged {
                    reference_id: "rule-01".to_owned(),
                    summary: "Ngữ cảnh thay đổi".to_owned(),
                },
            }),
        })
        .unwrap()
        .generation
        .generation_id;

    // Execution: Enqueue -> Pause.
    let task_id = ExecutionTaskId::parse("task-pause-1").unwrap();
    g = repo
        .transition_unit_state(StateTransitionWriteRequest {
            operation_id: op(35),
            expected_parent_generation: g,
            result_generation: gen_id(35),
            volume_id: ws.vol1.clone(),
            unit_id,
            transition: UnitStateTransition::Execution(ExecutionEvent::Enqueue {
                task_id: task_id.clone(),
            }),
        })
        .unwrap()
        .generation
        .generation_id;
    let _g = repo
        .transition_unit_state(StateTransitionWriteRequest {
            operation_id: op(36),
            expected_parent_generation: g,
            result_generation: gen_id(36),
            volume_id: ws.vol1.clone(),
            unit_id,
            transition: UnitStateTransition::Execution(ExecutionEvent::Pause {
                task_id: task_id.clone(),
                reason: "Tạm dừng theo yêu cầu".to_owned(),
            }),
        })
        .unwrap();
    drop(repo);

    // Reopen and verify all three axes persisted independently at once.
    let reopened = SqliteRevisionRepository::open(&ws.root).unwrap();
    let snap = reopened
        .read_unit_snapshot(&ws.vol1, &unit_id)
        .unwrap()
        .unwrap();
    assert_eq!(snap.state.current_revision, rev(2));
    assert_eq!(snap.state.quality, QualityState::Approved(evidence));
    assert!(matches!(
        snap.state.validity,
        ValidityState::NeedsRevalidation { ref reasons } if reasons.len() == 1
    ));
    assert_eq!(
        snap.state.execution,
        ExecutionState::Paused {
            task_id,
            reason: "Tạm dừng theo yêu cầu".to_owned(),
        }
    );
    assert_eq!(
        reopened.read_unit_history(&ws.vol1, &unit_id).unwrap()[0].quality_state,
        QualityState::PendingReview
    );
}

#[test]
fn tc01e_upgrades_v5_copy_with_duplicate_chapter_titles_and_enforces_edit_guard() {
    let ws = TestWorkspace::new(false);
    // Verify database starts at schema v5 before upgrading.
    {
        let conn = Connection::open(ws.root.join("series.sqlite3")).unwrap();
        let ver: i64 = conn
            .pragma_query_value(None, "user_version", |r| r.get(0))
            .unwrap();
        assert_eq!(ver, 5);
    }

    let meta = SqliteWorkspaceRepository.open(&ws.root).unwrap();
    assert_eq!(meta.schema_version, 9);

    let (g1, epub1) = ws.import_volume(1, "g0", &ws.vol1, b"epub-vol-1", 10, b"vol-1-source-bytes");
    let (g2, epub2) = ws.import_volume(
        2,
        g1.as_str(),
        &ws.vol2,
        b"epub-vol-2",
        10,
        b"vol-2-source-bytes",
    );

    // Simulate reading a row missing SourceBlockId -> blocked at read->edit boundary.
    let unmapped_row = [EditSourceLocationCheck {
        display_label: "Chương 1 (chưa map block)".to_owned(),
        canonical_path: Some("OEBPS/ch01.xhtml".to_owned()),
        block_id: None,
        start: Some(0),
        end: Some(12),
    }];
    assert!(validate_editable_locations(&unmapped_row).is_err());

    // Valid spanned location saves ONLY on vol1; vol2 retains empty revision history & intact M2 bytes.
    let scope1 = ws.scope(&ws.vol1, epub1, 10);
    let key1 = make_unit_key(scope1, 77, 0, 12);
    let unit1 = key1.derive_unit_id().unwrap();
    let scope2 = ws.scope(&ws.vol2, epub2, 10);
    let key2 = make_unit_key(scope2, 77, 0, 12);
    let unit2 = key2.derive_unit_id().unwrap();
    assert_ne!(unit1, unit2);

    let repo = SqliteRevisionRepository::open(&ws.root).unwrap();
    repo.save_revision(
        make_save_req(10, g2, key1, 1, None, "Chỉ tập 1 có sửa", None),
        "Chỉ tập 1 có sửa",
    )
    .unwrap();
    drop(repo);

    let reopened = SqliteRevisionRepository::open(&ws.root).unwrap();
    assert!(
        reopened
            .read_unit_snapshot(&ws.vol1, &unit1)
            .unwrap()
            .is_some()
    );
    assert!(
        reopened
            .read_unit_snapshot(&ws.vol2, &unit2)
            .unwrap()
            .is_none()
    );

    let mut import_reader = SqliteVolumeImportReader::open(&ws.root).unwrap();
    let snap = import_reader.begin_snapshot().unwrap();
    let mut b1 = Vec::new();
    std::io::Read::read_to_end(&mut snap.open_payload(&ws.vol1).unwrap().unwrap(), &mut b1)
        .unwrap();
    let mut b2 = Vec::new();
    std::io::Read::read_to_end(&mut snap.open_payload(&ws.vol2).unwrap().unwrap(), &mut b2)
        .unwrap();
    assert_eq!(b1, b"vol-1-source-bytes");
    assert_eq!(b2, b"vol-2-source-bytes");
}

#[test]
fn tc02a_and_tc02b_cas_racing_saves_and_atomic_reader_visibility() {
    let ws = TestWorkspace::new(true);
    let (g1, epub1) = ws.import_volume(1, "g0", &ws.vol1, b"epub-1", 20, b"vol1-v1");
    let scope = ws.scope(&ws.vol1, epub1, 20);
    let unit_key = make_unit_key(scope, 1, 0, 18);
    let unit_id = unit_key.derive_unit_id().unwrap();

    let barrier = Arc::new(Barrier::new(2));
    let root_a = ws.root.clone();
    let root_b = ws.root.clone();
    let b_a = Arc::clone(&barrier);
    let b_b = Arc::clone(&barrier);
    let key_a = unit_key.clone();
    let key_b = unit_key.clone();
    let g1_a = g1.clone();
    let g1_b = g1.clone();

    let h_a = std::thread::spawn(move || {
        let repo = SqliteRevisionRepository::open(&root_a).unwrap();
        b_a.wait();
        repo.save_revision(
            make_save_req(
                40,
                g1_a,
                key_a,
                10,
                None,
                "nhánh A",
                Some((40, "drafts/ch01.md", None)),
            ),
            "nhánh A",
        )
    });
    let h_b = std::thread::spawn(move || {
        let repo = SqliteRevisionRepository::open(&root_b).unwrap();
        b_b.wait();
        repo.save_revision(
            make_save_req(
                41,
                g1_b,
                key_b,
                11,
                None,
                "nhánh B",
                Some((41, "drafts/ch01.md", None)),
            ),
            "nhánh B",
        )
    });

    let res_a = h_a.join().unwrap();
    let res_b = h_b.join().unwrap();
    let (winner_op, winner_body, winner_job, loser_res) = match (res_a, res_b) {
        (Ok(ok), Err(err)) => (40_u128, "nhánh A", ok.outbox.unwrap(), err),
        (Err(err), Ok(ok)) => (41_u128, "nhánh B", ok.outbox.unwrap(), err),
        other => panic!("expected one win and one stale conflict, got: {other:?}"),
    };
    assert_eq!(
        loser_res,
        RevisionCommitError::Commit(GenerationCommitError::StaleGeneration)
    );
    assert_eq!(winner_job.status, OutboxJobStatus::Pending);

    // Concurrent generation snapshot observes complete committed state.
    let mut reader = SqliteGenerationReader::open(&ws.root).unwrap();
    let snap = reader.begin_snapshot().unwrap();
    assert_eq!(snap.generation_id(), &winner_job.generation_id);
    snap.finish().unwrap();

    // Replay of winner operation returns replayed=true without spawning extra revision or job.
    let repo = SqliteRevisionRepository::open(&ws.root).unwrap();
    let replay = repo
        .save_revision(
            make_save_req(
                winner_op,
                g1,
                unit_key,
                if winner_op == 40 { 10 } else { 11 },
                None,
                winner_body,
                Some((winner_op, "drafts/ch01.md", None)),
            ),
            winner_body,
        )
        .unwrap();
    assert!(replay.generation.replayed);
    assert_eq!(repo.read_unit_history(&ws.vol1, &unit_id).unwrap().len(), 1);
    assert_eq!(repo.read_outbox_jobs().unwrap().len(), 1);
}

#[test]
fn tc02c_and_tc02d_outbox_io_failure_deferred_conflict_crash_recovery_and_anti_regression() {
    let ws = TestWorkspace::new(true);
    let (g1, epub1) = ws.import_volume(1, "g0", &ws.vol1, b"epub-1", 20, b"vol1-v1");
    let scope = ws.scope(&ws.vol1, epub1, 20);
    let unit_key = make_unit_key(scope, 1, 0, 25);
    let unit_id = unit_key.derive_unit_id().unwrap();

    let unrelated = ws.root.join("drafts/unrelated.md");
    fs::create_dir_all(unrelated.parent().unwrap()).unwrap();
    fs::write(&unrelated, b"unrelated external file bytes").unwrap();

    let repo = SqliteRevisionRepository::open(&ws.root).unwrap();
    let o1 = repo
        .save_revision(
            make_save_req(
                50,
                g1,
                unit_key.clone(),
                1,
                None,
                "r1 text",
                Some((50, "drafts/ch01.md", None)),
            ),
            "r1 text",
        )
        .unwrap();

    // 1) Inject IO failure during outbox write -> DB saved, job becomes PendingIoRetry with notice, unrelated file intact.
    let flush_io_fail = repo
        .flush_pending_outbox_with_hooks(
            &mut |_| {
                Err(std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    "disk read-only",
                ))
            },
            &mut |_| Ok(()),
        )
        .unwrap();
    assert_eq!(flush_io_fail[0].status, OutboxJobStatus::PendingIoRetry);
    assert!(
        flush_io_fail[0]
            .detail
            .as_deref()
            .unwrap()
            .contains(MARKDOWN_OUTBOX_DEFERRED_NOTICE)
    );
    assert_eq!(
        fs::read(&unrelated).unwrap(),
        b"unrelated external file bytes"
    );

    // 2) Simulate crash right AFTER disk write succeeds and BEFORE job completion is recorded (`TC02d`).
    let crash_res = repo.flush_pending_outbox_with_hooks(&mut |_| Ok(()), &mut |_| {
        Err(RevisionCommitError::StorageFailure)
    });
    assert_eq!(crash_res, Err(RevisionCommitError::StorageFailure));
    let draft_file = ws.root.join("drafts/ch01.md");
    assert!(draft_file.is_file());
    let disk_after_r1 = fs::read_to_string(&draft_file).unwrap();
    let parsed = parse_draft_markdown(&disk_after_r1).unwrap();
    assert_eq!(parsed.units[0].text, "r1 text");
    drop(repo);

    // Reopen completes pending_io_retry idempotently by matching target hash -> Completed, 1 revision total.
    let reopened = SqliteRevisionRepository::open(&ws.root).unwrap();
    let recovered = reopened.flush_pending_outbox().unwrap();
    assert_eq!(recovered[0].status, OutboxJobStatus::Completed);
    assert_eq!(
        reopened
            .read_unit_history(&ws.vol1, &unit_id)
            .unwrap()
            .len(),
        1
    );

    // 3) External edit on drafts/ch01.md while r2 commits with expected_previous = r1 hash -> preserves external bytes!
    fs::write(&draft_file, b"User manually edited file outside TUI!").unwrap();
    let o1_hash = o1.outbox.unwrap().target_content_sha256;
    let o2 = reopened
        .save_revision(
            make_save_req(
                51,
                o1.generation.generation_id,
                unit_key.clone(),
                2,
                Some(rev(1)),
                "r2 text",
                Some((51, "drafts/ch01.md", Some(o1_hash))),
            ),
            "r2 text",
        )
        .unwrap();
    let conflict_flush = reopened.flush_pending_outbox().unwrap();
    assert_eq!(conflict_flush[0].status, OutboxJobStatus::DeferredConflict);
    assert_eq!(
        fs::read(&draft_file).unwrap(),
        b"User manually edited file outside TUI!"
    );

    // 4) Old job encountering a newer revision's job (`TC02d` anti-regression): stale job -> Superseded without overwriting newer file.
    let _o3 = reopened
        .save_revision(
            make_save_req(
                52,
                o2.generation.generation_id.clone(),
                unit_key.clone(),
                3,
                Some(rev(2)),
                "r3 stale job",
                Some((52, "drafts/ch02.md", None)),
            ),
            "r3 stale job",
        )
        .unwrap();
    let _o4 = reopened
        .save_revision(
            make_save_req(
                53,
                gen_id(52),
                unit_key,
                4,
                Some(rev(3)),
                "r4 newest content",
                Some((53, "drafts/ch02.md", None)),
            ),
            "r4 newest content",
        )
        .unwrap();
    let anti_reg = reopened.flush_pending_outbox().unwrap();
    assert_eq!(anti_reg.len(), 2);
    assert_eq!(anti_reg[0].status, OutboxJobStatus::Superseded);
    assert_eq!(anti_reg[1].status, OutboxJobStatus::Completed);
    let final_ch02 =
        parse_draft_markdown(&fs::read_to_string(ws.root.join("drafts/ch02.md")).unwrap()).unwrap();
    assert_eq!(final_ch02.units[0].text, "r4 newest content");
}

#[test]
fn tc02e_lost_ack_reconcile_and_operation_conflict_on_every_semantic_mutation() {
    let ws = TestWorkspace::new(true);
    let (g1, epub1) = ws.import_volume(1, "g0", &ws.vol1, b"epub-1", 20, b"vol1-v1");
    let scope = ws.scope(&ws.vol1, epub1, 20);
    let unit_key = make_unit_key(scope.clone(), 4, 0, 16);
    let unit_id = unit_key.derive_unit_id().unwrap();
    let repo = SqliteRevisionRepository::open(&ws.root).unwrap();

    let canonical = make_save_req(
        60,
        g1.clone(),
        unit_key.clone(),
        1,
        None,
        "bản chuẩn",
        Some((60, "drafts/ch01.md", None)),
    );
    let committed = repo.save_revision(canonical.clone(), "bản chuẩn").unwrap();

    // Lost-ACK reconciliation returns generation + revision + outbox job status.
    let reconciled = repo
        .reconcile_unknown_revision(&op(60), &canonical)
        .unwrap();
    assert_eq!(
        reconciled.generation.generation_id,
        committed.generation.generation_id
    );
    assert!(reconciled.generation.replayed);
    assert_eq!(reconciled.revision_id, rev(1));
    assert_eq!(reconciled.outbox.unwrap().status, OutboxJobStatus::Pending);

    // Exact replay returns replayed=true.
    let replayed = repo.save_revision(canonical.clone(), "bản chuẩn").unwrap();
    assert!(replayed.generation.replayed);

    // Mutate body -> OperationConflict.
    let mut bad_body = canonical.clone();
    bad_body.body_object = sha_ref("bản khác");
    assert_eq!(
        repo.save_revision(bad_body, "bản khác").unwrap_err(),
        RevisionCommitError::Commit(GenerationCommitError::OperationConflict)
    );

    // Mutate unit ranges -> OperationConflict (Validation checks UnitIdMismatch if unit_id kept, or updated unit_id gives OperationConflict).
    let alt_key_range = make_unit_key(scope.clone(), 4, 0, 17);
    let mut bad_range = make_save_req(
        60,
        g1.clone(),
        alt_key_range,
        1,
        None,
        "bản chuẩn",
        Some((60, "drafts/ch01.md", None)),
    );
    bad_range.author = canonical.author.clone();
    assert_eq!(
        repo.save_revision(bad_range, "bản chuẩn").unwrap_err(),
        RevisionCommitError::Commit(GenerationCommitError::OperationConflict)
    );

    // Mutate scope -> OperationConflict.
    let alt_key_scope = make_unit_key(ws.scope(&ws.vol1, epub1, 21), 4, 0, 16);
    let bad_scope = make_save_req(
        60,
        g1.clone(),
        alt_key_scope,
        1,
        None,
        "bản chuẩn",
        Some((60, "drafts/ch01.md", None)),
    );
    assert_eq!(
        repo.save_revision(bad_scope, "bản chuẩn").unwrap_err(),
        RevisionCommitError::Commit(GenerationCommitError::OperationConflict)
    );

    // Mutate reason/parent -> OperationConflict.
    let mut bad_reason = canonical.clone();
    bad_reason.reason = "Lý do bị sửa".to_owned();
    assert_eq!(
        repo.save_revision(bad_reason, "bản chuẩn").unwrap_err(),
        RevisionCommitError::Commit(GenerationCommitError::OperationConflict)
    );

    assert_eq!(repo.read_unit_history(&ws.vol1, &unit_id).unwrap().len(), 1);
    assert_eq!(repo.read_outbox_jobs().unwrap().len(), 1);
}

#[test]
fn tc02f_competing_save_and_import_preserve_both_streams_after_retry() {
    for save_wins_first in [true, false] {
        let ws = TestWorkspace::new(true);
        let (g1, epub1) =
            ws.import_volume(1, "g0", &ws.vol1, b"epub-1", 20, b"vol1-canonical-source");
        let scope = ws.scope(&ws.vol1, epub1, 20);
        let unit_key = make_unit_key(scope, 9, 0, 14);
        let unit_id = unit_key.derive_unit_id().unwrap();

        let rev_repo = SqliteRevisionRepository::open(&ws.root).unwrap();
        let gen_writer = SqliteGenerationWriter::open(&ws.root).unwrap();
        let store = FileObjectStore::new(&ws.root).unwrap();
        let epub2_obj = store.put(&mut &b"epub-2"[..]).unwrap();
        let payload2 = stage_import_payload(&store, &mut &b"vol2-canonical-source"[..]).unwrap();

        let save_req = make_save_req(
            70,
            g1.clone(),
            unit_key.clone(),
            1,
            None,
            "Bản dịch vol1",
            Some((70, "drafts/ch01.md", None)),
        );
        let import_req = |parent: GenerationId, op_n: u128| {
            VolumeImportWriteRequest::new(
                ws.series.clone(),
                op(op_n),
                parent,
                gen_id(op_n),
                ImportOperation::Publish {
                    volume_id: ws.vol2.clone(),
                    state: ImportedVolumeState {
                        mode: ScopeMode::Story,
                        epub_sha256: *epub2_obj.hash.as_bytes(),
                        mapping_version: [88; 32],
                        payload: payload2,
                    },
                    resources: Vec::new(),
                    default_delta: None,
                },
                vec![epub2_obj, payload2.object],
            )
            .unwrap()
        };

        if save_wins_first {
            let save_ok = rev_repo.save_revision(save_req, "Bản dịch vol1").unwrap();
            let import_err = gen_writer
                .commit_volume_import(import_req(g1.clone(), 71))
                .unwrap_err();
            assert!(matches!(
                import_err,
                ImportWriteError::Generation(GenerationCommitError::StaleGeneration)
            ));
            // Retry import on winner generation.
            let retry_ok = gen_writer
                .commit_volume_import(import_req(save_ok.generation.generation_id, 72))
                .unwrap();
            assert_eq!(retry_ok.generation_id, gen_id(72));
        } else {
            let import_ok = gen_writer
                .commit_volume_import(import_req(g1.clone(), 71))
                .unwrap();
            let save_err = rev_repo
                .save_revision(save_req, "Bản dịch vol1")
                .unwrap_err();
            assert_eq!(
                save_err,
                RevisionCommitError::Commit(GenerationCommitError::StaleGeneration)
            );
            // Retry save on winner generation.
            let save_retry = make_save_req(
                73,
                import_ok.generation_id,
                unit_key,
                1,
                None,
                "Bản dịch vol1",
                Some((73, "drafts/ch01.md", None)),
            );
            rev_repo.save_revision(save_retry, "Bản dịch vol1").unwrap();
        }

        // Verify both M2 imported volumes AND M3 revision snapshot remain completely valid.
        drop(rev_repo);
        drop(gen_writer);
        SqliteWorkspaceRepository.open(&ws.root).unwrap();
        let reopened_rev = SqliteRevisionRepository::open(&ws.root).unwrap();
        assert_eq!(
            reopened_rev
                .read_unit_snapshot(&ws.vol1, &unit_id)
                .unwrap()
                .unwrap()
                .current
                .body_utf8,
            "Bản dịch vol1"
        );
        let mut import_reader = SqliteVolumeImportReader::open(&ws.root).unwrap();
        let snap = import_reader.begin_snapshot().unwrap();
        let mut v1_bytes = Vec::new();
        std::io::Read::read_to_end(
            &mut snap.open_payload(&ws.vol1).unwrap().unwrap(),
            &mut v1_bytes,
        )
        .unwrap();
        let mut v2_bytes = Vec::new();
        std::io::Read::read_to_end(
            &mut snap.open_payload(&ws.vol2).unwrap().unwrap(),
            &mut v2_bytes,
        )
        .unwrap();
        assert_eq!(v1_bytes, b"vol1-canonical-source");
        assert_eq!(v2_bytes, b"vol2-canonical-source");
    }
}

#[test]
fn cp01_b02_pinned_revision_snapshot_is_isolated_from_concurrent_commits() {
    let ws = TestWorkspace::new(true);
    let (g1, epub1) = ws.import_volume(1, "g0", &ws.vol1, b"epub-1", 20, b"vol1-v1");
    let scope = ws.scope(&ws.vol1, epub1, 20);
    let unit_key = make_unit_key(scope, 3, 0, 20);
    let unit_id = unit_key.derive_unit_id().unwrap();
    let repo = SqliteRevisionRepository::open(&ws.root).unwrap();

    let o1 = repo
        .save_revision(
            make_save_req(
                80,
                g1,
                unit_key.clone(),
                1,
                None,
                "snapshot-r1",
                Some((80, "drafts/ch01.md", None)),
            ),
            "snapshot-r1",
        )
        .unwrap();

    // Acquire WAL read snapshot pinned at r1 BEFORE committing r2.
    let mut reader_before = nt_storage::SqliteRevisionReader::open(&ws.root).unwrap();
    let snap_old = reader_before.begin_snapshot().unwrap();
    assert_eq!(snap_old.generation_id(), &o1.generation.generation_id);

    let o2 = repo
        .save_revision(
            make_save_req(
                81,
                o1.generation.generation_id.clone(),
                unit_key,
                2,
                Some(rev(1)),
                "snapshot-r2",
                Some((81, "drafts/ch01.md", None)),
            ),
            "snapshot-r2",
        )
        .unwrap();

    // Pinned old snapshot STILL sees complete r1 milestone (1 revision, r1 body, 1 job).
    let old_unit = snap_old
        .read_unit_snapshot(&ws.vol1, &unit_id)
        .unwrap()
        .unwrap();
    assert_eq!(old_unit.current.revision_id, rev(1));
    assert_eq!(old_unit.current.body_utf8, "snapshot-r1");
    assert_eq!(
        snap_old
            .read_unit_history(&ws.vol1, &unit_id)
            .unwrap()
            .len(),
        1
    );
    assert_eq!(snap_old.read_outbox_jobs().unwrap().len(), 1);
    snap_old.finish().unwrap();

    // Fresh snapshot atomically sees complete r2 milestone (2 revisions, r2 body, 2 jobs).
    let mut reader_after = nt_storage::SqliteRevisionReader::open(&ws.root).unwrap();
    let snap_new = reader_after.begin_snapshot().unwrap();
    assert_eq!(snap_new.generation_id(), &o2.generation.generation_id);
    let new_unit = snap_new
        .read_unit_snapshot(&ws.vol1, &unit_id)
        .unwrap()
        .unwrap();
    assert_eq!(new_unit.current.revision_id, rev(2));
    assert_eq!(new_unit.current.body_utf8, "snapshot-r2");
    assert_eq!(
        snap_new
            .read_unit_history(&ws.vol1, &unit_id)
            .unwrap()
            .len(),
        2
    );
    assert_eq!(snap_new.read_outbox_jobs().unwrap().len(), 2);
}

#[test]
fn cp01_b03_b04_b05_enforces_outbox_unit_ownership_case_supersede_no_orphan_blobs_and_state_replay()
{
    let ws = TestWorkspace::new(true);
    let (g1, epub1) = ws.import_volume(1, "g0", &ws.vol1, b"epub-1", 20, b"vol1-v1");
    let scope = ws.scope(&ws.vol1, epub1, 20);
    let key1 = make_unit_key(scope.clone(), 1, 0, 12);
    let key2 = make_unit_key(scope.clone(), 2, 0, 12);
    let u1 = key1.derive_unit_id().unwrap();
    let u2 = key2.derive_unit_id().unwrap();
    let repo = SqliteRevisionRepository::open(&ws.root).unwrap();

    // B05: Invalid RevisionWriteRequest does NOT write orphan .blob files into objects/.
    let blob_count = || {
        fs::read_dir(ws.root.join("objects"))
            .unwrap()
            .filter_map(Result::ok)
            .filter(|e| e.path().extension().and_then(|s| s.to_str()) == Some("blob"))
            .count()
    };
    let blobs_before = blob_count();
    let mut bad_req = make_save_req(90, g1.clone(), key1.clone(), 1, None, "orphan check", None);
    bad_req.reason = "   ".to_owned();
    assert!(matches!(
        repo.save_revision(bad_req, "orphan check"),
        Err(RevisionCommitError::Validation(
            nt_domain::revision::RevisionValidationError::InvalidReason
        ))
    ));
    assert_eq!(blob_count(), blobs_before);

    // Save valid r1 for u1.
    let o1 = repo
        .save_revision(
            make_save_req(
                91,
                g1,
                key1.clone(),
                1,
                None,
                "u1-r1",
                Some((91, "drafts/ch01.md", None)),
            ),
            "u1-r1",
        )
        .unwrap();

    // B03: Cross-unit revision_id in outbox.units is rejected (both domain validation & DB FK).
    let mut bad_outbox_req = make_save_req(
        92,
        o1.generation.generation_id.clone(),
        key2.clone(),
        2,
        None,
        "u2-r1",
        Some((92, "drafts/ch02.md", None)),
    );
    if let Some(plan) = bad_outbox_req.outbox.as_mut() {
        plan.units[0].base_revision_id = rev(1); // u1's revision, not u2's rev(2)!
    }
    assert!(matches!(
        repo.save_revision(bad_outbox_req, "u2-r1"),
        Err(RevisionCommitError::Validation(
            nt_domain::revision::RevisionValidationError::OutboxUnitRevisionMismatch
        ))
    ));
    // Also verify SQLite M006 FK rejects inserting a bogus projection_unit pointing to u1's revision for u2.
    {
        let conn = Connection::open(ws.root.join("series.sqlite3")).unwrap();
        conn.execute_batch("PRAGMA foreign_keys = ON;").unwrap();
        let o2 = repo
            .save_revision(
                make_save_req(
                    93,
                    o1.generation.generation_id.clone(),
                    key2,
                    2,
                    None,
                    "u2-r1",
                    None,
                ),
                "u2-r1",
            )
            .unwrap();
        let proj_hex = o1.outbox.as_ref().unwrap().projection_id.to_hex();
        let fk_err = conn
            .execute(
                "INSERT INTO p03_projection_units(series_id, projection_id, generation_id, ordinal, unit_id, volume_id, base_revision_id, rendered_unit_sha256) \
                 VALUES (?1, ?2, ?3, 99, ?4, ?5, ?6, zeroblob(32))",
                (
                    ws.series.as_str(),
                    &proj_hex,
                    o2.generation.generation_id.as_str(),
                    u2.to_hex(),
                    ws.vol1.as_str(),
                    rev(1).as_str(), // belongs to u1, must violate FK!
                ),
            )
            .unwrap_err();
        assert_eq!(
            fk_err.sqlite_error_code(),
            Some(rusqlite::ErrorCode::ConstraintViolation)
        );
    }

    // B04: Job 91 targets "drafts/ch01.md"; Job 94 targets "drafts/CH01.md" -> Job 91 becomes Superseded cleanly on Windows.
    let g_cur = nt_storage::SqliteRevisionReader::open(&ws.root)
        .unwrap()
        .begin_snapshot()
        .unwrap()
        .generation_id()
        .clone();
    let _o3 = repo
        .save_revision(
            make_save_req(
                94,
                g_cur,
                key1,
                3,
                Some(rev(1)),
                "u1-r3-upper",
                Some((94, "drafts/CH01.md", None)),
            ),
            "u1-r3-upper",
        )
        .unwrap();
    let flushed = repo.flush_pending_outbox().unwrap();
    assert_eq!(flushed[0].status, OutboxJobStatus::Superseded);
    assert_eq!(flushed[1].status, OutboxJobStatus::Completed);

    // B05: Invalid generation pair on StateTransitionWriteRequest returns Validation(InvalidGenerationPair).
    let g_now = nt_storage::SqliteRevisionReader::open(&ws.root)
        .unwrap()
        .begin_snapshot()
        .unwrap()
        .generation_id()
        .clone();
    let invalid_gen = repo
        .transition_unit_state(StateTransitionWriteRequest {
            operation_id: op(95),
            expected_parent_generation: g_now.clone(),
            result_generation: g_now.clone(),
            volume_id: ws.vol1.clone(),
            unit_id: u1,
            transition: UnitStateTransition::Execution(ExecutionEvent::Enqueue {
                task_id: ExecutionTaskId::parse("task-1").unwrap(),
            }),
        })
        .unwrap_err();
    assert_eq!(
        invalid_gen,
        RevisionCommitError::Validation(
            nt_domain::revision::RevisionValidationError::InvalidGenerationPair
        )
    );

    // B05: Commit state transition, then commit ANOTHER transition, then replay original op -> returns original snapshot; conflict -> OperationConflict.
    let task_id = ExecutionTaskId::parse("task-96").unwrap();
    let first_req = StateTransitionWriteRequest {
        operation_id: op(96),
        expected_parent_generation: g_now,
        result_generation: gen_id(96),
        volume_id: ws.vol1.clone(),
        unit_id: u1,
        transition: UnitStateTransition::Execution(ExecutionEvent::Enqueue {
            task_id: task_id.clone(),
        }),
    };
    let first_out = repo.transition_unit_state(first_req.clone()).unwrap();
    assert!(!first_out.generation.replayed);

    let _second_out = repo
        .transition_unit_state(StateTransitionWriteRequest {
            operation_id: op(97),
            expected_parent_generation: gen_id(96),
            result_generation: gen_id(97),
            volume_id: ws.vol1.clone(),
            unit_id: u1,
            transition: UnitStateTransition::Execution(ExecutionEvent::Pause {
                task_id,
                reason: "pause later".to_owned(),
            }),
        })
        .unwrap();

    let replayed = repo.transition_unit_state(first_req).unwrap();
    assert!(replayed.generation.replayed);
    assert_eq!(replayed.state, first_out.state); // Must replay Queued, NOT later Paused!

    let conflict = repo
        .transition_unit_state(StateTransitionWriteRequest {
            operation_id: op(96),
            expected_parent_generation: gen_id(97),
            result_generation: gen_id(98),
            volume_id: ws.vol1.clone(),
            unit_id: u1,
            transition: UnitStateTransition::Execution(ExecutionEvent::ResetIdle),
        })
        .unwrap_err();
    assert_eq!(
        conflict,
        RevisionCommitError::Commit(GenerationCommitError::OperationConflict)
    );
}
