//! V-03 contract tests: 3-way Markdown sync, marker relinking, fence/preamble checks, and TOCTOU guards.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use nt_application::object_store::ImmutableObjectStore;
use nt_application::revision::{
    MarkdownSyncRepository, RelinkAssignment, RelinkChoice, RelinkSegmentReason,
    RevisionRepository, SyncConflictChoice, SyncConflictDecision, SyncMarkdownConfirmRequest,
    SyncMarkdownError, SyncMarkdownPreviewRequest, SyncUnitResolution,
};
use nt_application::volume_import::{
    ImportOperation, ImportedVolumeState, StagedPayload, VolumeImportRepository,
    VolumeImportWriteRequest,
};
use nt_application::workspace::create_workspace;
use nt_domain::chapter_map::BlockUnitRange;
use nt_domain::draft_template::{
    DraftProjectedUnit, DraftProjectionSpec, DraftTemplateError, parse_draft_markdown,
    render_draft_markdown,
};
use nt_domain::object::{ObjectHash, ObjectReference};
use nt_domain::revision::{
    AuthorKind, OutboxJobId, QualityState, RevisionAuthor, RevisionId, RevisionWriteRequest,
    SourceScopeAnchor, TranslationUnitId, TranslationUnitKey, TranslationUnitKind,
};
use nt_domain::source_range::SourceBlockId;
use nt_domain::source_scope::ScopeMode;
use nt_domain::workspace::{GenerationId, OperationId, SeriesId, VolumeId};
use nt_storage::{
    FileObjectStore, SqliteGenerationWriter, SqliteRevisionRepository, SqliteWorkspaceRepository,
    stage_import_payload,
};
use rusqlite::Connection;
use sha2::{Digest, Sha256};

static NEXT_DIR: AtomicUsize = AtomicUsize::new(0);

struct SyncTestFixture {
    base: PathBuf,
    root: PathBuf,
    _series: SeriesId,
    vol1: VolumeId,
    vol2: VolumeId,
    scope1: SourceScopeAnchor,
    unit_a_key: TranslationUnitKey,
    unit_b_key: TranslationUnitKey,
    unit_a: TranslationUnitId,
    unit_b: TranslationUnitId,
    current_gen: GenerationId,
}

impl SyncTestFixture {
    fn new() -> Self {
        let base = std::env::temp_dir().join(format!(
            "nt-storage-v03-sync-{}-{}",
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
        for (vol, title) in [(&vol1, "Tập 1"), (&vol2, "Tập 2")] {
            conn.execute(
                "INSERT INTO volumes(series_id, volume_id, display_title, created_at_utc_ms) VALUES (?1, ?2, ?3, 10)",
                (metadata.series.id.as_str(), vol.as_str(), title),
            )
            .unwrap();
        }
        drop(conn);

        let writer = SqliteGenerationWriter::open(&root).unwrap();
        let store = FileObjectStore::new(&root).unwrap();

        let (g1, epub1) = import_volume(
            (&writer, &store, &metadata.series.id),
            (1, "g0", &vol1),
            b"epub-vol-1",
            11,
        );
        let (g2, _) = import_volume(
            (&writer, &store, &metadata.series.id),
            (2, g1.as_str(), &vol2),
            b"epub-vol-2",
            22,
        );

        let scope1 = SourceScopeAnchor {
            series_id: metadata.series.id.clone(),
            volume_id: vol1.clone(),
            epub_sha256: epub1,
            parser_version: "parser-v2".to_owned(),
            mapping_version: [11; 32],
        };
        let unit_a_key = unit_key(scope1.clone(), TranslationUnitKind::ChapterTitle, 1, 0, 12);
        let unit_b_key = unit_key(scope1.clone(), TranslationUnitKind::Body, 2, 0, 24);
        let unit_a = unit_a_key.derive_unit_id().unwrap();
        let unit_b = unit_b_key.derive_unit_id().unwrap();

        Self {
            base,
            root,
            _series: metadata.series.id,
            vol1,
            vol2,
            scope1,
            unit_a_key,
            unit_b_key,
            unit_a,
            unit_b,
            current_gen: g2,
        }
    }

    fn save_initial_two_units_and_flush(
        &mut self,
        preamble: Option<&str>,
        rel_path: &str,
    ) -> (RevisionId, RevisionId) {
        let repo = SqliteRevisionRepository::open(&self.root).unwrap();
        let rev_a1 = rev(1);
        let g3 = gen_id(3);
        repo.save_revision(
            RevisionWriteRequest {
                operation_id: op(10),
                expected_parent_generation: self.current_gen.clone(),
                result_generation: g3.clone(),
                unit_key: self.unit_a_key.clone(),
                unit_id: self.unit_a,
                revision_id: rev_a1.clone(),
                parent_revision_id: None,
                body_object: sha_ref("Chương 1: Khởi đầu"),
                author: human_author(),
                reason: "initial".to_owned(),
                attached_objects: Vec::new(),
                outbox: None,
            },
            "Chương 1: Khởi đầu",
        )
        .unwrap();

        let rev_b1 = rev(2);
        let g4 = gen_id(4);
        let spec = DraftProjectionSpec {
            scope: self.scope1.clone(),
            chapter_anchor: "ch-01".to_owned(),
            readonly_preamble: preamble.map(str::to_owned),
            units: vec![
                DraftProjectedUnit {
                    unit_id: self.unit_a,
                    kind: TranslationUnitKind::ChapterTitle,
                    revision_id: rev_a1.clone(),
                    text: "Chương 1: Khởi đầu".to_owned(),
                },
                DraftProjectedUnit {
                    unit_id: self.unit_b,
                    kind: TranslationUnitKind::Body,
                    revision_id: rev_b1.clone(),
                    text: "Đoạn gốc thứ nhất.".to_owned(),
                },
            ],
        };
        let rendered = render_draft_markdown(&spec).unwrap();
        let outbox = rendered
            .into_outbox_plan(job(1), "ch-01".to_owned(), rel_path.to_owned(), None)
            .unwrap();
        repo.save_revision(
            RevisionWriteRequest {
                operation_id: op(11),
                expected_parent_generation: g3,
                result_generation: g4.clone(),
                unit_key: self.unit_b_key.clone(),
                unit_id: self.unit_b,
                revision_id: rev_b1.clone(),
                parent_revision_id: None,
                body_object: sha_ref("Đoạn gốc thứ nhất."),
                author: human_author(),
                reason: "initial".to_owned(),
                attached_objects: Vec::new(),
                outbox: Some(outbox),
            },
            "Đoạn gốc thứ nhất.",
        )
        .unwrap();
        repo.flush_pending_outbox().unwrap();
        self.current_gen = g4;
        (rev_a1, rev_b1)
    }
}

impl Drop for SyncTestFixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.base);
    }
}

fn import_volume(
    (writer, store, series): (&SqliteGenerationWriter, &FileObjectStore, &SeriesId),
    (op_n, parent, volume): (u128, &str, &VolumeId),
    epub_tag: &[u8],
    mapping_seed: u8,
) -> (GenerationId, [u8; 32]) {
    let epub_obj = store.put(&mut &epub_tag[..]).unwrap();
    let epub_sha256 = *epub_obj.hash.as_bytes();
    let payload: StagedPayload = stage_import_payload(store, &mut &b"payload"[..]).unwrap();
    let gen_val = GenerationId::parse(format!("{op_n:032x}")).unwrap();
    let req = VolumeImportWriteRequest::new(
        series.clone(),
        op(op_n),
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
    writer.commit_volume_import(req).unwrap();
    (gen_val, epub_sha256)
}

fn unit_key(
    scope: SourceScopeAnchor,
    kind: TranslationUnitKind,
    block_seed: u8,
    start: u32,
    end: u32,
) -> TranslationUnitKey {
    TranslationUnitKey {
        scope,
        kind,
        unit_ranges: vec![BlockUnitRange {
            canonical_path: "OEBPS/ch01.xhtml".to_owned(),
            block_id: SourceBlockId::from_bytes([block_seed; 32]),
            start,
            end,
        }],
    }
}

fn human_author() -> RevisionAuthor {
    RevisionAuthor {
        kind: AuthorKind::Human,
        label: "owner".to_owned(),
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

#[test]
fn tc03a_syncs_edited_unit_from_projection_base_while_other_unit_advanced_in_db() {
    let mut fix = SyncTestFixture::new();
    let (_rev_a1, rev_b1) = fix.save_initial_two_units_and_flush(None, "chapters/ch-01.md");
    let repo = SqliteRevisionRepository::open(&fix.root).unwrap();

    // System/editor updates unit B in DB AFTER ch-01.md was exported (no new outbox overwrite).
    let rev_b2 = rev(3);
    let g5 = gen_id(5);
    repo.save_revision(
        RevisionWriteRequest {
            operation_id: op(12),
            expected_parent_generation: fix.current_gen.clone(),
            result_generation: g5.clone(),
            unit_key: fix.unit_b_key.clone(),
            unit_id: fix.unit_b,
            revision_id: rev_b2.clone(),
            parent_revision_id: Some(rev_b1),
            body_object: sha_ref("Đoạn văn đã được tinh chỉnh trong DB."),
            author: RevisionAuthor {
                kind: AuthorKind::Translator,
                label: "pipeline".to_owned(),
            },
            reason: "db-refinement".to_owned(),
            attached_objects: Vec::new(),
            outbox: None,
        },
        "Đoạn văn đã được tinh chỉnh trong DB.",
    )
    .unwrap();
    fix.current_gen = g5;

    // External user edits ONLY unit A (with CRLF line endings) while leaving unit B at base text.
    let disk_path = fix.root.join("chapters/ch-01.md");
    let disk_before = fs::read_to_string(&disk_path).unwrap();
    let edited = disk_before
        .replace("Chương 1: Khởi đầu", "Chương 1: Khởi đầu mới")
        .replace('\n', "\r\n");
    fs::write(&disk_path, edited.as_bytes()).unwrap();

    let preview = repo
        .preview_markdown_sync(SyncMarkdownPreviewRequest {
            volume_id: fix.vol1.clone(),
            relative_path: "chapters/ch-01.md".to_owned(),
        })
        .unwrap();
    assert!(preview.relink_segments.is_empty());
    assert_eq!(preview.unit_plans.len(), 2);
    assert_eq!(
        preview.unit_plans[0].resolution,
        SyncUnitResolution::UserChanged
    );
    assert_eq!(
        preview.unit_plans[1].resolution,
        SyncUnitResolution::CurrentChanged
    );

    let g6 = gen_id(6);
    let confirm = repo
        .confirm_markdown_sync(SyncMarkdownConfirmRequest {
            operation_id: op(13),
            expected_parent_generation: preview.generation_id.clone(),
            result_generation: g6.clone(),
            volume_id: fix.vol1.clone(),
            projection_id: preview.projection_id,
            relative_path: "chapters/ch-01.md".to_owned(),
            expected_disk_sha256: preview.disk_sha256,
            unit_expectations: preview
                .unit_plans
                .iter()
                .map(|p| (p.unit_id, p.current_revision_id.clone()))
                .collect(),
            conflict_decisions: Vec::new(),
            relink_assignments: Vec::new(),
            author: human_author(),
            update_disk_projection: true,
        })
        .unwrap();
    assert_eq!(confirm.created_revisions.len(), 1);
    assert_eq!(confirm.created_revisions[0].0, fix.unit_a);
    assert!(confirm.disk_file_updated);

    let snap_a = repo
        .read_unit_snapshot(&fix.vol1, &fix.unit_a)
        .unwrap()
        .unwrap();
    assert_eq!(snap_a.current.body_utf8, "Chương 1: Khởi đầu mới");
    assert_eq!(snap_a.state.quality, QualityState::PendingReview);
    let snap_b = repo
        .read_unit_snapshot(&fix.vol1, &fix.unit_b)
        .unwrap()
        .unwrap();
    assert_eq!(snap_b.current.revision_id, rev_b2);

    let updated_md = fs::read_to_string(&disk_path).unwrap();
    let reparsed = parse_draft_markdown(&updated_md).unwrap();
    assert_eq!(reparsed.units[0].text, "Chương 1: Khởi đầu mới");
    assert_eq!(
        reparsed.units[1].text,
        "Đoạn văn đã được tinh chỉnh trong DB."
    );
}

#[test]
fn tc03b_detects_same_unit_conflict_preserves_disk_bytes_and_applies_resolution() {
    let mut fix = SyncTestFixture::new();
    let (_rev_a1, rev_b1) = fix.save_initial_two_units_and_flush(None, "chapters/ch-01.md");
    let repo = SqliteRevisionRepository::open(&fix.root).unwrap();

    let rev_b2 = rev(4);
    let g5 = gen_id(5);
    repo.save_revision(
        RevisionWriteRequest {
            operation_id: op(20),
            expected_parent_generation: fix.current_gen.clone(),
            result_generation: g5.clone(),
            unit_key: fix.unit_b_key.clone(),
            unit_id: fix.unit_b,
            revision_id: rev_b2.clone(),
            parent_revision_id: Some(rev_b1),
            body_object: sha_ref("Bản DB mới hơn"),
            author: human_author(),
            reason: "db-edit".to_owned(),
            attached_objects: Vec::new(),
            outbox: None,
        },
        "Bản DB mới hơn",
    )
    .unwrap();
    fix.current_gen = g5;

    let disk_path = fix.root.join("chapters/ch-01.md");
    let edited = fs::read_to_string(&disk_path)
        .unwrap()
        .replace("Đoạn gốc thứ nhất.", "Bản sửa tay ngoài đĩa");
    fs::write(&disk_path, edited.as_bytes()).unwrap();
    let raw_before = fs::read(&disk_path).unwrap();

    let preview = repo
        .preview_markdown_sync(SyncMarkdownPreviewRequest {
            volume_id: fix.vol1.clone(),
            relative_path: "chapters/ch-01.md".to_owned(),
        })
        .unwrap();
    assert_eq!(
        preview.unit_plans[1].resolution,
        SyncUnitResolution::Conflict
    );
    assert_eq!(preview.unit_plans[1].base_text, "Đoạn gốc thứ nhất.");
    assert_eq!(preview.unit_plans[1].user_text, "Bản sửa tay ngoài đĩa");
    assert_eq!(preview.unit_plans[1].current_text, "Bản DB mới hơn");
    assert_eq!(fs::read(&disk_path).unwrap(), raw_before);

    // Missing conflict decision fails cleanly and never touches disk.
    let err = repo
        .confirm_markdown_sync(SyncMarkdownConfirmRequest {
            operation_id: op(21),
            expected_parent_generation: preview.generation_id.clone(),
            result_generation: gen_id(6),
            volume_id: fix.vol1.clone(),
            projection_id: preview.projection_id,
            relative_path: "chapters/ch-01.md".to_owned(),
            expected_disk_sha256: preview.disk_sha256,
            unit_expectations: preview
                .unit_plans
                .iter()
                .map(|p| (p.unit_id, p.current_revision_id.clone()))
                .collect(),
            conflict_decisions: Vec::new(),
            relink_assignments: Vec::new(),
            author: human_author(),
            update_disk_projection: true,
        })
        .unwrap_err();
    assert_eq!(err, SyncMarkdownError::UnresolvedConflicts);
    assert_eq!(fs::read(&disk_path).unwrap(), raw_before);

    // Confirming with merged text commits cleanly and refreshes the projection.
    let ok = repo
        .confirm_markdown_sync(SyncMarkdownConfirmRequest {
            operation_id: op(22),
            expected_parent_generation: preview.generation_id,
            result_generation: gen_id(6),
            volume_id: fix.vol1.clone(),
            projection_id: preview.projection_id,
            relative_path: "chapters/ch-01.md".to_owned(),
            expected_disk_sha256: preview.disk_sha256,
            unit_expectations: preview
                .unit_plans
                .iter()
                .map(|p| (p.unit_id, p.current_revision_id.clone()))
                .collect(),
            conflict_decisions: vec![SyncConflictDecision {
                unit_id: fix.unit_b,
                choice: SyncConflictChoice::UseCustomText("Bản hợp nhất hoàn chỉnh".to_owned()),
            }],
            relink_assignments: Vec::new(),
            author: human_author(),
            update_disk_projection: true,
        })
        .unwrap();
    assert_eq!(ok.created_revisions.len(), 1);
    let snap_b = repo
        .read_unit_snapshot(&fix.vol1, &fix.unit_b)
        .unwrap()
        .unwrap();
    assert_eq!(snap_b.current.body_utf8, "Bản hợp nhất hoàn chỉnh");
}

#[test]
fn tc03c_missing_and_duplicate_markers_require_manual_candidate_relink() {
    let mut fix = SyncTestFixture::new();
    fix.save_initial_two_units_and_flush(None, "chapters/ch-01.md");
    let repo = SqliteRevisionRepository::open(&fix.root).unwrap();

    // Corrupt markers on unit B: omit its unit-id markers, leaving orphan text outside markers.
    let disk_path = fix.root.join("chapters/ch-01.md");
    let original = fs::read_to_string(&disk_path).unwrap();
    let broken = original
        .replace(&format!("<!-- unit-id: {} -->\n", fix.unit_b.to_hex()), "")
        .replace(&format!("\n<!-- /unit-id: {} -->", fix.unit_b.to_hex()), "")
        .replace("Đoạn gốc thứ nhất.", "Đoạn mồ côi do lỡ xóa marker.");
    fs::write(&disk_path, broken.as_bytes()).unwrap();
    let raw_broken = fs::read(&disk_path).unwrap();

    let preview = repo
        .preview_markdown_sync(SyncMarkdownPreviewRequest {
            volume_id: fix.vol1.clone(),
            relative_path: "chapters/ch-01.md".to_owned(),
        })
        .unwrap();
    assert_eq!(preview.relink_segments.len(), 1);
    assert_eq!(
        preview.relink_segments[0].reason,
        RelinkSegmentReason::OrphanOutsideMarkers
    );
    assert_eq!(
        preview.relink_segments[0].text,
        "Đoạn mồ côi do lỡ xóa marker."
    );
    assert_eq!(preview.relink_segments[0].candidates[0].unit_id, fix.unit_b);
    assert!(preview.relink_segments[0].candidates[0].is_missing_from_file);
    assert_eq!(fs::read(&disk_path).unwrap(), raw_broken);

    // Must refuse implicit commit while relink is unassigned.
    let err = repo
        .confirm_markdown_sync(SyncMarkdownConfirmRequest {
            operation_id: op(30),
            expected_parent_generation: preview.generation_id.clone(),
            result_generation: gen_id(5),
            volume_id: fix.vol1.clone(),
            projection_id: preview.projection_id,
            relative_path: "chapters/ch-01.md".to_owned(),
            expected_disk_sha256: preview.disk_sha256,
            unit_expectations: preview
                .unit_plans
                .iter()
                .map(|p| (p.unit_id, p.current_revision_id.clone()))
                .collect(),
            conflict_decisions: Vec::new(),
            relink_assignments: Vec::new(),
            author: human_author(),
            update_disk_projection: true,
        })
        .unwrap_err();
    assert_eq!(err, SyncMarkdownError::UnresolvedRelinks);
    assert_eq!(fs::read(&disk_path).unwrap(), raw_broken);

    // Assigning candidate B repairs the link and writes PendingReview revision.
    let confirm = repo
        .confirm_markdown_sync(SyncMarkdownConfirmRequest {
            operation_id: op(31),
            expected_parent_generation: preview.generation_id,
            result_generation: gen_id(5),
            volume_id: fix.vol1.clone(),
            projection_id: preview.projection_id,
            relative_path: "chapters/ch-01.md".to_owned(),
            expected_disk_sha256: preview.disk_sha256,
            unit_expectations: preview
                .unit_plans
                .iter()
                .map(|p| (p.unit_id, p.current_revision_id.clone()))
                .collect(),
            conflict_decisions: Vec::new(),
            relink_assignments: vec![RelinkAssignment {
                segment_key: preview.relink_segments[0].segment_key.clone(),
                choice: RelinkChoice::AssignUnit(fix.unit_b),
            }],
            author: human_author(),
            update_disk_projection: true,
        })
        .unwrap();
    assert_eq!(confirm.created_revisions.len(), 1);
    let snap_b = repo
        .read_unit_snapshot(&fix.vol1, &fix.unit_b)
        .unwrap()
        .unwrap();
    assert_eq!(snap_b.current.body_utf8, "Đoạn mồ côi do lỡ xóa marker.");
    assert_eq!(snap_b.state.quality, QualityState::PendingReview);

    // Duplicate unit-id markers must also surface relink entries instead of picking silently.
    let dup_text = format!(
        "{}\n\n<!-- unit-id: {} -->\nBản sao thứ hai\n<!-- /unit-id: {} -->\n",
        fs::read_to_string(&disk_path).unwrap().trim_end(),
        fix.unit_a.to_hex(),
        fix.unit_a.to_hex()
    );
    fs::write(&disk_path, dup_text.as_bytes()).unwrap();
    let dup_preview = repo
        .preview_markdown_sync(SyncMarkdownPreviewRequest {
            volume_id: fix.vol1.clone(),
            relative_path: "chapters/ch-01.md".to_owned(),
        })
        .unwrap();
    assert_eq!(dup_preview.relink_segments.len(), 2);
    assert!(
        dup_preview
            .relink_segments
            .iter()
            .all(|seg| seg.reason == RelinkSegmentReason::DuplicateUnitMarker)
    );
}

#[test]
fn tc03d_rejects_foreign_volume_snapshot_mapping_version_and_out_of_scope_paths() {
    let mut fix = SyncTestFixture::new();
    fix.save_initial_two_units_and_flush(None, "chapters/ch-01.md");
    let repo = SqliteRevisionRepository::open(&fix.root).unwrap();
    let disk_path = fix.root.join("chapters/ch-01.md");
    let valid_text = fs::read_to_string(&disk_path).unwrap();

    // Cross-volume preview request against vol2 fails cleanly.
    let vol_err = repo
        .preview_markdown_sync(SyncMarkdownPreviewRequest {
            volume_id: fix.vol2.clone(),
            relative_path: "chapters/ch-01.md".to_owned(),
        })
        .unwrap_err();
    assert!(matches!(
        vol_err,
        SyncMarkdownError::VolumeScopeMismatch { .. }
    ));

    // Path traversal outside workspace fails before reading disk.
    let path_err = repo
        .preview_markdown_sync(SyncMarkdownPreviewRequest {
            volume_id: fix.vol1.clone(),
            relative_path: "../outside.md".to_owned(),
        })
        .unwrap_err();
    assert!(matches!(path_err, SyncMarkdownError::PathOutOfScope(_)));

    // Unsupported template version rejected preserving bytes.
    let bad_ver = valid_text.replacen(
        "<!-- translation-format: 1 -->",
        "<!-- translation-format: 99 -->",
        1,
    );
    fs::write(&disk_path, bad_ver.as_bytes()).unwrap();
    let ver_err = repo
        .preview_markdown_sync(SyncMarkdownPreviewRequest {
            volume_id: fix.vol1.clone(),
            relative_path: "chapters/ch-01.md".to_owned(),
        })
        .unwrap_err();
    assert_eq!(
        ver_err,
        SyncMarkdownError::DraftTemplate(DraftTemplateError::UnsupportedFormatVersion(99))
    );
    assert_eq!(fs::read(&disk_path).unwrap(), bad_ver.as_bytes());

    // Wrong epub_sha256 rejected without modifying bytes.
    let mut bad_hash = "0".repeat(64);
    if valid_text.contains(&bad_hash) {
        bad_hash = "f".repeat(64);
    }
    let wrong_epub = valid_text.replacen(
        &format!(
            "<!-- epub-sha256: {} -->",
            ObjectHash::from_bytes(fix.scope1.epub_sha256)
        ),
        &format!("<!-- epub-sha256: {bad_hash} -->"),
        1,
    );
    fs::write(&disk_path, wrong_epub.as_bytes()).unwrap();
    let snap_err = repo
        .preview_markdown_sync(SyncMarkdownPreviewRequest {
            volume_id: fix.vol1.clone(),
            relative_path: "chapters/ch-01.md".to_owned(),
        })
        .unwrap_err();
    assert_eq!(snap_err, SyncMarkdownError::SnapshotMismatch);
    assert_eq!(fs::read(&disk_path).unwrap(), wrong_epub.as_bytes());
}

#[test]
fn tc03e_competing_disk_or_db_changes_abort_confirm_safely() {
    let mut fix = SyncTestFixture::new();
    let (_rev_a1, _rev_b1) = fix.save_initial_two_units_and_flush(None, "chapters/ch-01.md");
    let repo = SqliteRevisionRepository::open(&fix.root).unwrap();
    let disk_path = fix.root.join("chapters/ch-01.md");

    let edited = fs::read_to_string(&disk_path)
        .unwrap()
        .replace("Chương 1: Khởi đầu", "Chương 1: Bản thử 1");
    fs::write(&disk_path, edited.as_bytes()).unwrap();

    let preview = repo
        .preview_markdown_sync(SyncMarkdownPreviewRequest {
            volume_id: fix.vol1.clone(),
            relative_path: "chapters/ch-01.md".to_owned(),
        })
        .unwrap();

    // External tool modifies file on disk right after preview.
    let race_text = edited.replace("Chương 1: Bản thử 1", "Chương 1: Sửa chen ngang");
    fs::write(&disk_path, race_text.as_bytes()).unwrap();

    let err = repo
        .confirm_markdown_sync(SyncMarkdownConfirmRequest {
            operation_id: op(40),
            expected_parent_generation: preview.generation_id,
            result_generation: gen_id(5),
            volume_id: fix.vol1.clone(),
            projection_id: preview.projection_id,
            relative_path: "chapters/ch-01.md".to_owned(),
            expected_disk_sha256: preview.disk_sha256,
            unit_expectations: preview
                .unit_plans
                .iter()
                .map(|p| (p.unit_id, p.current_revision_id.clone()))
                .collect(),
            conflict_decisions: Vec::new(),
            relink_assignments: Vec::new(),
            author: human_author(),
            update_disk_projection: true,
        })
        .unwrap_err();
    assert_eq!(err, SyncMarkdownError::DiskFileChangedSincePreview);
    assert_eq!(fs::read_to_string(&disk_path).unwrap(), race_text);
}

#[test]
fn tc03f_idempotent_resync_and_readonly_preamble_and_fences() {
    let mut fix = SyncTestFixture::new();
    fix.save_initial_two_units_and_flush(Some("# Hướng dẫn chỉ đọc"), "chapters/ch-01.md");
    let repo = SqliteRevisionRepository::open(&fix.root).unwrap();
    let disk_path = fix.root.join("chapters/ch-01.md");

    // 1. Clean unchanged sync creates zero redundant revisions.
    let preview = repo
        .preview_markdown_sync(SyncMarkdownPreviewRequest {
            volume_id: fix.vol1.clone(),
            relative_path: "chapters/ch-01.md".to_owned(),
        })
        .unwrap();
    let confirm = repo
        .confirm_markdown_sync(SyncMarkdownConfirmRequest {
            operation_id: op(50),
            expected_parent_generation: preview.generation_id.clone(),
            result_generation: gen_id(5),
            volume_id: fix.vol1.clone(),
            projection_id: preview.projection_id,
            relative_path: "chapters/ch-01.md".to_owned(),
            expected_disk_sha256: preview.disk_sha256,
            unit_expectations: Vec::new(),
            conflict_decisions: Vec::new(),
            relink_assignments: Vec::new(),
            author: human_author(),
            update_disk_projection: false,
        })
        .unwrap();
    assert!(confirm.created_revisions.is_empty());
    assert_eq!(confirm.generation.generation_id, preview.generation_id);

    // 2. Literal marker text inside a Markdown code fence within an editable unit syncs safely!
    let base_text = fs::read_to_string(&disk_path).unwrap();
    let with_fence = base_text.replace(
        "Đoạn gốc thứ nhất.",
        "```md\n<!-- unit-id: fake -->\n```\nĐoạn có code block.",
    );
    fs::write(&disk_path, with_fence.as_bytes()).unwrap();
    let fenced_preview = repo
        .preview_markdown_sync(SyncMarkdownPreviewRequest {
            volume_id: fix.vol1.clone(),
            relative_path: "chapters/ch-01.md".to_owned(),
        })
        .unwrap();
    assert!(fenced_preview.relink_segments.is_empty());
    assert_eq!(
        fenced_preview.unit_plans[1].resolution,
        SyncUnitResolution::UserChanged
    );

    // 3. Editing read-only preamble must fail clearly without overwriting disk bytes.
    let edited_preamble = with_fence.replace("# Hướng dẫn chỉ đọc", "# Đã sửa vùng chỉ đọc");
    fs::write(&disk_path, edited_preamble.as_bytes()).unwrap();
    let err = repo
        .preview_markdown_sync(SyncMarkdownPreviewRequest {
            volume_id: fix.vol1.clone(),
            relative_path: "chapters/ch-01.md".to_owned(),
        })
        .unwrap_err();
    assert_eq!(err, SyncMarkdownError::ReadonlyPreambleModified);
    assert_eq!(fs::read_to_string(&disk_path).unwrap(), edited_preamble);
}

#[test]
fn cp02_b01_outbox_deferred_on_same_projection_does_not_overwrite_newer_db_revision() {
    let mut fix = SyncTestFixture::new();
    let (rev_a1, rev_b1) = fix.save_initial_two_units_and_flush(None, "chapters/ch-01.md");
    let repo = SqliteRevisionRepository::open(&fix.root).unwrap();
    let disk_path = fix.root.join("chapters/ch-01.md");

    // 1. User edits unit B directly on disk (unit A remains untouched at r1 = "Chương 1: Khởi đầu").
    let disk_edited = fs::read_to_string(&disk_path)
        .unwrap()
        .replace("Đoạn gốc thứ nhất.", "Đoạn B sửa ngoài đĩa");
    fs::write(&disk_path, disk_edited.as_bytes()).unwrap();

    // 2. Editor/DB commits unit A = r2 WITH an outbox projection for the SAME projection_id!
    // Flushing hits DeferredConflict so disk still has g4 (unit A = r1).
    let rev_a2 = rev(90);
    let g5 = gen_id(5);
    let spec = DraftProjectionSpec {
        scope: fix.scope1.clone(),
        chapter_anchor: "ch-01".to_owned(),
        readonly_preamble: None,
        units: vec![
            DraftProjectedUnit {
                unit_id: fix.unit_a,
                kind: TranslationUnitKind::ChapterTitle,
                revision_id: rev_a2.clone(),
                text: "Chương 1: Bản DB mới r2".to_owned(),
            },
            DraftProjectedUnit {
                unit_id: fix.unit_b,
                kind: TranslationUnitKind::Body,
                revision_id: rev_b1,
                text: "Đoạn gốc thứ nhất.".to_owned(),
            },
        ],
    };
    let rendered = render_draft_markdown(&spec).unwrap();
    let outbox = rendered
        .into_outbox_plan(
            job(90),
            "ch-01".to_owned(),
            "chapters/ch-01.md".to_owned(),
            None,
        )
        .unwrap();
    repo.save_revision(
        RevisionWriteRequest {
            operation_id: op(90),
            expected_parent_generation: fix.current_gen.clone(),
            result_generation: g5.clone(),
            unit_key: fix.unit_a_key.clone(),
            unit_id: fix.unit_a,
            revision_id: rev_a2.clone(),
            parent_revision_id: Some(rev_a1),
            body_object: sha_ref("Chương 1: Bản DB mới r2"),
            author: human_author(),
            reason: "db-new".to_owned(),
            attached_objects: Vec::new(),
            outbox: Some(outbox),
        },
        "Chương 1: Bản DB mới r2",
    )
    .unwrap();
    repo.flush_pending_outbox().unwrap();
    fix.current_gen = g5;

    // 3. Preview sync MUST resolve base from completed g4 (so unit A base=r1, user=r1, current=r2 => CurrentChanged, NOT UserChanged!).
    let preview = repo
        .preview_markdown_sync(SyncMarkdownPreviewRequest {
            volume_id: fix.vol1.clone(),
            relative_path: "chapters/ch-01.md".to_owned(),
        })
        .unwrap();
    assert_eq!(
        preview.unit_plans[0].resolution,
        SyncUnitResolution::CurrentChanged
    );
    assert_eq!(
        preview.unit_plans[1].resolution,
        SyncUnitResolution::UserChanged
    );

    let confirm = repo
        .confirm_markdown_sync(SyncMarkdownConfirmRequest {
            operation_id: op(91),
            expected_parent_generation: preview.generation_id.clone(),
            result_generation: gen_id(6),
            volume_id: fix.vol1.clone(),
            projection_id: preview.projection_id,
            relative_path: "chapters/ch-01.md".to_owned(),
            expected_disk_sha256: preview.disk_sha256,
            unit_expectations: preview
                .unit_plans
                .iter()
                .map(|p| (p.unit_id, p.current_revision_id.clone()))
                .collect(),
            conflict_decisions: Vec::new(),
            relink_assignments: Vec::new(),
            author: human_author(),
            update_disk_projection: true,
        })
        .unwrap();
    assert_eq!(confirm.created_revisions.len(), 1);
    assert_eq!(confirm.created_revisions[0].0, fix.unit_b);

    // Verify unit A r2 in DB was NEVER overwritten back to r1!
    let snap_a = repo
        .read_unit_snapshot(&fix.vol1, &fix.unit_a)
        .unwrap()
        .unwrap();
    assert_eq!(snap_a.current.revision_id, rev_a2);
    assert_eq!(snap_a.current.body_utf8, "Chương 1: Bản DB mới r2");
}

#[test]
fn cp02_b02_malformed_marker_blocks_confirm_duplicate_can_discard_and_replay_is_idempotent() {
    let mut fix = SyncTestFixture::new();
    fix.save_initial_two_units_and_flush(None, "chapters/ch-01.md");
    let repo = SqliteRevisionRepository::open(&fix.root).unwrap();
    let disk_path = fix.root.join("chapters/ch-01.md");
    let clean_disk = fs::read_to_string(&disk_path).unwrap();

    // 1. Malformed marker (missing closing `-->`) closes active unit cleanly and blocks confirm.
    let malformed = clean_disk.replace(
        &format!("<!-- /unit-id: {} -->", fix.unit_a.to_hex()),
        &format!("<!-- /unit-id: {}", fix.unit_a.to_hex()),
    );
    fs::write(&disk_path, malformed.as_bytes()).unwrap();
    let bad_preview = repo
        .preview_markdown_sync(SyncMarkdownPreviewRequest {
            volume_id: fix.vol1.clone(),
            relative_path: "chapters/ch-01.md".to_owned(),
        })
        .unwrap();
    assert!(!bad_preview.marker_issues.is_empty());
    let err = repo
        .confirm_markdown_sync(SyncMarkdownConfirmRequest {
            operation_id: op(95),
            expected_parent_generation: bad_preview.generation_id,
            result_generation: gen_id(5),
            volume_id: fix.vol1.clone(),
            projection_id: bad_preview.projection_id,
            relative_path: "chapters/ch-01.md".to_owned(),
            expected_disk_sha256: bad_preview.disk_sha256,
            unit_expectations: Vec::new(),
            conflict_decisions: Vec::new(),
            relink_assignments: bad_preview
                .relink_segments
                .iter()
                .map(|s| RelinkAssignment {
                    segment_key: s.segment_key.clone(),
                    choice: RelinkChoice::AssignUnit(fix.unit_a),
                })
                .collect(),
            author: human_author(),
            update_disk_projection: false,
        })
        .unwrap_err();
    assert_eq!(err, SyncMarkdownError::UnresolvedMarkerIssues);

    // 2. Duplicate markers: Assign one copy to unit_a and explicitly DiscardDuplicate the extra copy!
    let duplicated = format!(
        "{}\n\n<!-- unit-id: {} -->\nBản sao dư thừa\n<!-- /unit-id: {} -->\n",
        clean_disk.trim_end(),
        fix.unit_a.to_hex(),
        fix.unit_a.to_hex(),
    )
    .replace("Chương 1: Khởi đầu", "Chương 1: Bản giữ lại");
    fs::write(&disk_path, duplicated.as_bytes()).unwrap();
    let dup_preview = repo
        .preview_markdown_sync(SyncMarkdownPreviewRequest {
            volume_id: fix.vol1.clone(),
            relative_path: "chapters/ch-01.md".to_owned(),
        })
        .unwrap();
    assert_eq!(dup_preview.relink_segments.len(), 2);

    let confirm_req = SyncMarkdownConfirmRequest {
        operation_id: op(96),
        expected_parent_generation: dup_preview.generation_id.clone(),
        result_generation: gen_id(6),
        volume_id: fix.vol1.clone(),
        projection_id: dup_preview.projection_id,
        relative_path: "chapters/ch-01.md".to_owned(),
        expected_disk_sha256: dup_preview.disk_sha256,
        unit_expectations: dup_preview
            .unit_plans
            .iter()
            .map(|p| (p.unit_id, p.current_revision_id.clone()))
            .collect(),
        conflict_decisions: Vec::new(),
        relink_assignments: vec![
            RelinkAssignment {
                segment_key: dup_preview.relink_segments[0].segment_key.clone(),
                choice: RelinkChoice::AssignUnit(fix.unit_a),
            },
            RelinkAssignment {
                segment_key: dup_preview.relink_segments[1].segment_key.clone(),
                choice: RelinkChoice::DiscardDuplicate,
            },
        ],
        author: human_author(),
        update_disk_projection: true,
    };
    let confirmed = repo.confirm_markdown_sync(confirm_req.clone()).unwrap();
    assert!(!confirmed.generation.replayed);
    assert_eq!(confirmed.created_revisions.len(), 1);
    assert!(confirmed.disk_file_updated);

    // 3. Replaying confirm_markdown_sync with the SAME operation_id after DB + disk changed succeeds idempotently!
    let replayed = repo.confirm_markdown_sync(confirm_req).unwrap();
    assert!(replayed.generation.replayed);
    assert_eq!(
        replayed.generation.generation_id,
        confirmed.generation.generation_id
    );
    assert_eq!(replayed.created_revisions, confirmed.created_revisions);
    assert!(replayed.disk_file_updated);
}
