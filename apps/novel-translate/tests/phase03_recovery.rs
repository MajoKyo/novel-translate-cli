//! End-to-end M3 integration and crash-recovery suite `V-08` (`P03-CP08` / `P03-T15`,
//! `P03-AC15`, `P03-TC15a–g`, `P03-TC10d/e/g`, `P03-TC13d–f`).

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

use nt_application::approval::{
    ApprovalBatchRequest, ApprovalOutcomeKind, ApprovalRepository, ApprovalSelectionItem,
    ApprovalServiceError, CandidateCategory, CandidateChoiceOption, CandidateEvidence,
    CandidateProposalSubmission, CandidateSourceKind, CandidateStatus, LocalSkillScope,
    ScopeIdentifier, SeriesId, SkillPublishHooks,
};
use nt_application::dependency::{
    DependencyEdge, DependencyEdgeKind, DependencyNode, DependencyWriteRequest, OccurrenceRecord,
    RuleScope, invalidate_on_context_change, record_dependencies,
};
use nt_application::object_store::ImmutableObjectStore;
use nt_application::revision::{
    AuthorKind, BlockUnitRange, DraftProjectedUnit, DraftProjectionSpec, ExecutionState,
    MarkdownSyncRepository, ObjectReference, OutboxJobId, OutboxJobStatus, QualityState,
    RevisionAuthor, RevisionId, RevisionRepository, RevisionWriteRequest, SourceScopeAnchor,
    SyncConflictChoice, SyncConflictDecision, SyncMarkdownConfirmRequest,
    SyncMarkdownPreviewRequest, TranslationUnitId, TranslationUnitKey, TranslationUnitKind,
    ValidityState, body_object_reference, render_draft_markdown,
};
use nt_application::skills::{
    ConfirmLocalSkillImportRequest, SeriesSharedSelection, SeriesSkillRepository,
    SharedContentRole, SharedLibraryRegistryPort, SkillStage, confirm_local_skill_import,
    preview_local_skill_from_bytes, sha256_bytes,
};
use nt_application::source_reuse::{
    ApplySourceReuseRequest, BlockAnchorSignature, ExistingUnitRecord, RebaseCandidate, RebaseMode,
    ResourceFingerprint, ReuseDecisionKind, SnapshotBasis, SourceBlockId, SourceReuseRepository,
    SourceReuseRequest, TargetAlignment, apply_source_reuse,
};
use nt_application::volume_import::{
    ImportOperation, ImportedVolumeState, StagedPayload, VolumeImportRepository,
    VolumeImportWriteRequest, source_scope::ScopeMode,
};
use nt_application::workspace::{WorkspaceError, WorkspaceRepository, create_workspace};
use nt_storage::{
    FileObjectStore, FileSharedLibraryRegistry, SqliteApprovalRepository,
    SqliteDependencyRepository, SqliteGenerationWriter, SqliteRevisionRepository,
    SqliteSeriesSkillRepository, SqliteSourceReuseRepository, SqliteWorkspaceRepository,
    read_unit_history_at, read_unit_snapshot_at, stage_import_payload,
};
use rusqlite::{Connection, OpenFlags, params};
use serde_json::{Value, json};

const CRASH_EXIT: i32 = 74;
const PRIVATE_SENTINEL: &str = "NT_PRIVATE_SENTINEL_9f3c2a1b";
static NEXT_DIR: AtomicU64 = AtomicU64::new(0);

struct TempDir(PathBuf);

impl TempDir {
    fn new(label: &str) -> Self {
        let id = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "nt-p03-recovery-{label}-{}-{id}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn gen_id(n: u64) -> nt_application::revision::GenerationId {
    nt_application::revision::GenerationId::parse(format!("{n:032x}")).unwrap()
}

fn op_id(n: u64) -> nt_application::revision::OperationId {
    nt_application::revision::OperationId::parse(format!("a{n:031x}")).unwrap()
}

fn rev_id(n: u64) -> RevisionId {
    RevisionId::parse(format!("b{n:031x}")).unwrap()
}

fn vol_id(n: u64) -> nt_application::revision::VolumeId {
    nt_application::revision::VolumeId::parse(format!("c{n:031x}")).unwrap()
}

fn job_id(n: u64) -> OutboxJobId {
    OutboxJobId::parse(format!("d{n:031x}")).unwrap()
}

fn unit_id_seed(n: u8) -> TranslationUnitId {
    TranslationUnitId::from_bytes([n; 32])
}

fn human_author() -> RevisionAuthor {
    RevisionAuthor {
        kind: AuthorKind::Human,
        label: "owner".to_owned(),
    }
}

fn current_gen(ws: &Path) -> nt_application::revision::GenerationId {
    SqliteWorkspaceRepository
        .open(ws)
        .unwrap()
        .current_generation
}

fn open_ro(ws: &Path) -> Connection {
    Connection::open_with_flags(
        ws.join("series.sqlite3"),
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .unwrap()
}

fn table_count(conn: &Connection) -> i64 {
    conn.query_row(
        "SELECT count(*) FROM sqlite_schema WHERE type='table' AND name NOT LIKE 'sqlite_%'",
        [],
        |r| r.get(0),
    )
    .unwrap()
}

fn assert_db_healthy(ws: &Path) {
    let conn = open_ro(ws);
    let integrity: String = conn
        .query_row("PRAGMA integrity_check", [], |r| r.get(0))
        .unwrap();
    assert_eq!(integrity, "ok");
    let fk_violated = conn
        .prepare("PRAGMA foreign_key_check")
        .unwrap()
        .exists([])
        .unwrap();
    assert!(!fk_violated, "PRAGMA foreign_key_check returned rows");
}

fn run_cli(args: &[&str], env_home: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_novel-translate-cli"))
        .args(args)
        .current_dir(env_home)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .env("APPDATA", env_home)
        .env("LOCALAPPDATA", env_home)
        .env("USERPROFILE", env_home)
        .env("HOME", env_home)
        .output()
        .expect("spawn novel-translate-cli")
}

fn parse_single_envelope(output: &Output) -> Value {
    let stdout = String::from_utf8(output.stdout.clone()).expect("UTF-8 stdout");
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(lines.len(), 1, "expected single JSON line: {stdout:?}");
    let val: Value = serde_json::from_str(lines[0]).expect("valid JSON envelope");
    assert_eq!(val["schema_version"], 1);
    assert!(val["task_id"].is_null());
    val
}

fn import_volume(
    ws: &Path,
    series_id: &SeriesId,
    op_num: u64,
    parent: &str,
    volume: &nt_application::revision::VolumeId,
    epub_bytes: &[u8],
    map_seed: u8,
) -> (nt_application::revision::GenerationId, [u8; 32]) {
    let writer = SqliteGenerationWriter::open(ws).unwrap();
    let store = FileObjectStore::new(ws).unwrap();
    let epub_obj = store.put(&mut &epub_bytes[..]).unwrap();
    let epub_sha256 = *epub_obj.hash.as_bytes();
    let payload: StagedPayload = stage_import_payload(&store, &mut &b"[]"[..]).unwrap();
    let next_gen = gen_id(op_num);
    let req = VolumeImportWriteRequest::new(
        series_id.clone(),
        op_id(op_num),
        nt_application::revision::GenerationId::parse(parent).unwrap(),
        next_gen.clone(),
        ImportOperation::Publish {
            volume_id: volume.clone(),
            state: ImportedVolumeState {
                mode: ScopeMode::Story,
                epub_sha256,
                mapping_version: [map_seed; 32],
                payload,
            },
            resources: Vec::new(),
            default_delta: None,
        },
        vec![epub_obj, payload.object],
    )
    .unwrap();
    let res = writer.commit_volume_import(req).unwrap();
    assert_eq!(res.generation_id, next_gen);
    (next_gen, epub_sha256)
}

fn seed_volume_row(
    ws: &Path,
    series_id: &SeriesId,
    vol: &nt_application::revision::VolumeId,
    title: &str,
) {
    let conn = Connection::open(ws.join("series.sqlite3")).unwrap();
    conn.execute_batch("PRAGMA foreign_keys = ON;").unwrap();
    conn.execute(
        "INSERT INTO volumes (series_id, volume_id, display_title, created_at_utc_ms)
         VALUES (?1, ?2, ?3, 100)",
        params![series_id.as_str(), vol.as_str(), title],
    )
    .unwrap();
}

fn seed_two_volume_v5_workspace(
    ws: &Path,
) -> (
    SeriesId,
    nt_application::revision::VolumeId,
    nt_application::revision::VolumeId,
    ObjectReference,
) {
    let meta = create_workspace(&SqliteWorkspaceRepository, ws).unwrap();
    let vol1 = vol_id(1);
    let vol2 = vol_id(2);
    seed_volume_row(ws, &meta.series.id, &vol1, "Tập 1 — Chương 1");
    seed_volume_row(ws, &meta.series.id, &vol2, "Tập 2 — Chương 1");

    let store = FileObjectStore::new(ws).unwrap();
    let epub_bytes = b"m2-v5-referenced-epub-bytes";
    let epub_obj = store.put(&mut &epub_bytes[..]).unwrap();
    let epub_sha256 = *epub_obj.hash.as_bytes();
    let payload: StagedPayload = stage_import_payload(&store, &mut &b"[]"[..]).unwrap();
    let writer = SqliteGenerationWriter::open(ws).unwrap();
    let req = VolumeImportWriteRequest::new(
        meta.series.id.clone(),
        op_id(1),
        nt_application::revision::GenerationId::parse("g0").unwrap(),
        gen_id(1),
        ImportOperation::Publish {
            volume_id: vol1.clone(),
            state: ImportedVolumeState {
                mode: ScopeMode::Story,
                epub_sha256,
                mapping_version: [0x31u8; 32],
                payload,
            },
            resources: Vec::new(),
            default_delta: None,
        },
        vec![epub_obj, payload.object],
    )
    .unwrap();
    writer.commit_volume_import(req).unwrap();
    drop(writer);

    let conn = Connection::open(ws.join("series.sqlite3")).unwrap();
    conn.execute_batch("PRAGMA foreign_keys = ON;").unwrap();
    // Seed a real cp05_resource_refs row pointing at the committed EPUB object in g1.
    conn.execute(
        "INSERT INTO cp05_resource_refs (
            series_id, generation_id, volume_id, role, canonical_path, object_hash, byte_len, source_relative_path
        ) VALUES (?1, ?2, ?3, 'image', 'OEBPS/images/cover.png', ?4, ?5, NULL)",
        params![
            meta.series.id.as_str(),
            gen_id(1).as_str(),
            vol1.as_str(),
            epub_obj.hash.to_hex(),
            i64::try_from(epub_bytes.len()).unwrap()
        ],
    )
    .unwrap();
    // Drop M3 tables to return cleanly to M2 schema v5.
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
    assert_eq!(table_count(&conn), 11);
    drop(conn);
    (meta.series.id, vol1, vol2, epub_obj)
}

fn make_unit_key(
    scope: SourceScopeAnchor,
    kind: TranslationUnitKind,
    block_tag: u8,
    start: u32,
    end: u32,
) -> TranslationUnitKey {
    TranslationUnitKey {
        scope,
        kind,
        unit_ranges: vec![BlockUnitRange {
            canonical_path: "OEBPS/ch01.xhtml".to_owned(),
            block_id: SourceBlockId::from_bytes([block_tag; 32]),
            start,
            end,
        }],
    }
}

fn seed_term(
    repo: &SqliteApprovalRepository,
    series_id: &SeriesId,
    term: &str,
    meaning: &str,
    translation: &str,
    idx: u64,
) -> (ScopeIdentifier, u64) {
    let sub = CandidateProposalSubmission {
        series_id: series_id.clone(),
        category: CandidateCategory::Term,
        lookup_term: term.to_owned(),
        meaning_key: Some(meaning.to_owned()),
        entity_id: None,
        scope: LocalSkillScope::WholeSeries,
        proposed_title: term.to_owned(),
        choices: vec![
            CandidateChoiceOption {
                option_id: "opt-a".to_owned(),
                label: translation.to_owned(),
                translated_value: translation.to_owned(),
                rationale: "ưu tiên".to_owned(),
            },
            CandidateChoiceOption {
                option_id: "opt-b".to_owned(),
                label: format!("{translation} (khác)"),
                translated_value: format!("{translation} (khác)"),
                rationale: "dự phòng".to_owned(),
            },
        ],
        selected_option_id: Some("opt-a".to_owned()),
        rationale: "m3-recovery".to_owned(),
        evidence: CandidateEvidence {
            source_kind: CandidateSourceKind::Translation,
            evidence_id: format!("ev-{idx}"),
            volume_id: vol_id(1),
            unit_id: unit_id_seed(u8::try_from((idx % 200) + 1).unwrap()),
            revision_id: None,
            chapter_anchor: "ch-01".to_owned(),
            scene_milestone: None,
            canonical_path: "OEBPS/ch01.xhtml".to_owned(),
            block_id: [u8::try_from((idx % 200) + 1).unwrap(); 32],
            unit_start: 0,
            unit_end: term.len().max(1),
            epub_sha256: [0x11; 32],
            parser_version: "parser-v2".to_owned(),
            mapping_version: [0x22; 32],
            quote_utf8: term.to_owned(),
            expected_source_text: Some(format!("前 {term} 後")),
            rationale: "m3-recovery".to_owned(),
        },
        payload_template: None,
    };
    let rec = repo.submit_candidate(sub).unwrap().candidate;
    (rec.candidate_id, rec.version)
}

fn active_entry_count(ws: &Path) -> i64 {
    open_ro(ws)
        .query_row(
            "SELECT count(*) FROM p03_local_skill_entries WHERE active = 1",
            [],
            |r| r.get(0),
        )
        .unwrap()
}

fn history_count_for_op(ws: &Path, op: &nt_application::revision::OperationId) -> i64 {
    open_ro(ws)
        .query_row(
            "SELECT count(*) FROM p03_local_skill_history WHERE operation_id = ?1",
            [op.as_str()],
            |r| r.get(0),
        )
        .unwrap()
}

fn backup_dirs(ws: &Path) -> Vec<PathBuf> {
    fs::read_dir(ws)
        .unwrap()
        .map(Result::unwrap)
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with(".nt-migration-backup-"))
        })
        .collect()
}

#[test]
fn tc15a_upgrade_populated_m2_v5_workspace_to_v9_and_fail_closed_guards() {
    let fx = TempDir::new("tc15a");
    let ws = fx.path().join("series");
    let (series_id, vol1, vol2, kept_obj) = seed_two_volume_v5_workspace(&ws);

    // 1. Active writer lock blocks upgrade before creating any backup or mutating v5 schema.
    let locker = Connection::open(ws.join("series.sqlite3")).unwrap();
    locker
        .busy_timeout(std::time::Duration::from_millis(25))
        .unwrap();
    locker.execute_batch("BEGIN IMMEDIATE").unwrap();
    let busy_err = SqliteWorkspaceRepository.open(&ws).unwrap_err();
    assert_eq!(busy_err, WorkspaceError::Busy);
    assert!(backup_dirs(&ws).is_empty());
    let ver_during_lock: i64 = open_ro(&ws)
        .pragma_query_value(None, "user_version", |r| r.get(0))
        .unwrap();
    assert_eq!(ver_during_lock, 5);
    locker.execute_batch("ROLLBACK").unwrap();
    drop(locker);

    // 2. Clean reopen upgrades v5 -> v6 -> v7 -> v8 -> v9 preserving all M2 data and creating backups.
    let meta = SqliteWorkspaceRepository.open(&ws).unwrap();
    assert_eq!(meta.schema_version, 9);
    assert_eq!(meta.series.id, series_id);
    assert_eq!(meta.current_generation, gen_id(1));
    assert_db_healthy(&ws);

    let conn = open_ro(&ws);
    assert_eq!(table_count(&conn), 30);
    let titles: Vec<String> = conn
        .prepare("SELECT display_title FROM volumes ORDER BY volume_id")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(titles, vec!["Tập 1 — Chương 1", "Tập 2 — Chương 1"]);
    let ref_hash: String = conn
        .query_row(
            "SELECT object_hash FROM cp05_resource_refs WHERE series_id = ?1 AND volume_id = ?2",
            params![series_id.as_str(), vol1.as_str()],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(ref_hash, kept_obj.hash.to_hex());
    let vol2_exists: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM volumes WHERE series_id = ?1 AND volume_id = ?2)",
            params![series_id.as_str(), vol2.as_str()],
            |r| r.get(0),
        )
        .unwrap();
    assert!(vol2_exists);
    drop(conn);

    // Original object bytes remain readable and verified.
    let store = FileObjectStore::new(&ws).unwrap();
    let mut restored = Vec::new();
    store
        .open_verified(kept_obj.hash)
        .unwrap()
        .read_to_end(&mut restored)
        .unwrap();
    assert_eq!(restored, b"m2-v5-referenced-epub-bytes");

    // Backups exist and each backup DB opens cleanly at an earlier schema version (5..=8).
    let backups = backup_dirs(&ws);
    assert!(!backups.is_empty());
    let mut backup_versions = Vec::new();
    for dir in backups {
        let bconn = Connection::open_with_flags(
            dir.join("series.sqlite3"),
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .unwrap();
        let ver: i64 = bconn
            .pragma_query_value(None, "user_version", |r| r.get(0))
            .unwrap();
        assert!((5..=8).contains(&ver));
        let ok: String = bconn
            .query_row("PRAGMA integrity_check", [], |r| r.get(0))
            .unwrap();
        assert_eq!(ok, "ok");
        backup_versions.push(ver);
    }
    assert!(backup_versions.contains(&5));

    // 3. Unsupported future schema version fails closed without altering DB bytes.
    let bad_dir = fx.path().join("unsupported");
    create_workspace(&SqliteWorkspaceRepository, &bad_dir).unwrap();
    let bad_conn = Connection::open(bad_dir.join("series.sqlite3")).unwrap();
    bad_conn.pragma_update(None, "user_version", 99).unwrap();
    drop(bad_conn);
    let before_bytes = fs::read(bad_dir.join("series.sqlite3")).unwrap();
    assert_eq!(
        SqliteWorkspaceRepository.open(&bad_dir).unwrap_err(),
        WorkspaceError::NewerSchema {
            found: 99,
            supported: 9
        }
    );
    assert_eq!(
        fs::read(bad_dir.join("series.sqlite3")).unwrap(),
        before_bytes
    );
}

#[test]
fn tc15b_after_revision_commit_before_markdown_render_crash_recovers() {
    let fx = TempDir::new("tc15b-rev");
    let ws = fx.path().join("series");
    let marker = fx.path().join("marker");
    let meta = create_workspace(&SqliteWorkspaceRepository, &ws).unwrap();
    let vol1 = vol_id(1);
    seed_volume_row(&ws, &meta.series.id, &vol1, "Tập 1");
    let (g1, epub1) = import_volume(&ws, &meta.series.id, 1, "g0", &vol1, b"epub-crash-1", 11);
    let scope = SourceScopeAnchor {
        series_id: meta.series.id.clone(),
        volume_id: vol1.clone(),
        epub_sha256: epub1,
        parser_version: "parser-v2".to_owned(),
        mapping_version: [11; 32],
    };
    let unit_key = make_unit_key(scope.clone(), TranslationUnitKind::Body, 1, 0, 12);
    let unit_id = unit_key.derive_unit_id().unwrap();
    let r1 = rev_id(1);
    let rendered = render_draft_markdown(&DraftProjectionSpec {
        scope,
        chapter_anchor: "ch-01".to_owned(),
        readonly_preamble: None,
        units: vec![DraftProjectedUnit {
            unit_id,
            kind: TranslationUnitKind::Body,
            revision_id: r1.clone(),
            text: "Câu đã lưu trước khi dựng file.".to_owned(),
        }],
    })
    .unwrap();
    let outbox = rendered
        .into_outbox_plan(
            job_id(1),
            "ch-01".to_owned(),
            "drafts/ch-01.md".to_owned(),
            None,
        )
        .unwrap();
    let repo = SqliteRevisionRepository::open(&ws).unwrap();
    repo.save_revision(
        RevisionWriteRequest {
            operation_id: op_id(10),
            expected_parent_generation: g1,
            result_generation: gen_id(10),
            unit_key,
            unit_id,
            revision_id: r1.clone(),
            parent_revision_id: None,
            body_object: body_object_reference("Câu đã lưu trước khi dựng file."),
            author: human_author(),
            reason: "save".to_owned(),
            attached_objects: Vec::new(),
            outbox: Some(outbox),
        },
        "Câu đã lưu trước khi dựng file.",
    )
    .unwrap();
    drop(repo);

    let child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "crash_child_runner", "--nocapture"])
        .env("NT_PHASE03_CRASH_STAGE", "before-markdown-write")
        .env("NT_PHASE03_CRASH_WS", &ws)
        .env("NT_PHASE03_CRASH_MARKER", &marker)
        .output()
        .unwrap();
    assert_eq!(child.status.code(), Some(CRASH_EXIT));
    assert_eq!(
        fs::read_to_string(&marker).unwrap(),
        "before-markdown-write"
    );
    assert!(!ws.join("drafts/ch-01.md").exists());

    let snap = read_unit_snapshot_at(&ws, &vol1, &unit_id)
        .unwrap()
        .expect("saved unit exists");
    assert_eq!(snap.current.revision_id, r1);
    assert_eq!(snap.current.body_utf8, "Câu đã lưu trước khi dựng file.");
    let repo2 = SqliteRevisionRepository::open(&ws).unwrap();
    let flushed = repo2
        .flush_pending_outbox_with_hooks(&mut |_| Ok(()), &mut |_| Ok(()))
        .unwrap();
    assert_eq!(flushed.len(), 1);
    assert_eq!(flushed[0].status, OutboxJobStatus::Completed);
    let md = fs::read_to_string(ws.join("drafts/ch-01.md")).unwrap();
    assert!(md.contains("Câu đã lưu trước khi dựng file."));
    assert!(
        repo2
            .flush_pending_outbox_with_hooks(&mut |_| Ok(()), &mut |_| Ok(()))
            .unwrap()
            .is_empty()
    );
    assert_eq!(read_unit_history_at(&ws, &vol1, &unit_id).unwrap().len(), 1);
    assert_db_healthy(&ws);
}

#[test]
fn tc15b_after_markdown_write_before_job_complete_crash_recovers() {
    let fx = TempDir::new("tc15b-md");
    let ws = fx.path().join("series");
    let marker = fx.path().join("marker");
    let meta = create_workspace(&SqliteWorkspaceRepository, &ws).unwrap();
    let vol1 = vol_id(1);
    seed_volume_row(&ws, &meta.series.id, &vol1, "Tập 1");
    let (g1, epub1) = import_volume(&ws, &meta.series.id, 1, "g0", &vol1, b"epub-crash-2", 12);
    let scope = SourceScopeAnchor {
        series_id: meta.series.id.clone(),
        volume_id: vol1.clone(),
        epub_sha256: epub1,
        parser_version: "parser-v2".to_owned(),
        mapping_version: [12; 32],
    };
    let unit_key = make_unit_key(scope.clone(), TranslationUnitKind::Body, 2, 0, 12);
    let unit_id = unit_key.derive_unit_id().unwrap();
    let r1 = rev_id(2);
    let rendered = render_draft_markdown(&DraftProjectionSpec {
        scope,
        chapter_anchor: "ch-01".to_owned(),
        readonly_preamble: None,
        units: vec![DraftProjectedUnit {
            unit_id,
            kind: TranslationUnitKind::Body,
            revision_id: r1.clone(),
            text: "Nội dung đã ghi ra đĩa.".to_owned(),
        }],
    })
    .unwrap();
    let outbox = rendered
        .into_outbox_plan(
            job_id(2),
            "ch-01".to_owned(),
            "drafts/ch-01.md".to_owned(),
            None,
        )
        .unwrap();
    let repo = SqliteRevisionRepository::open(&ws).unwrap();
    repo.save_revision(
        RevisionWriteRequest {
            operation_id: op_id(20),
            expected_parent_generation: g1,
            result_generation: gen_id(20),
            unit_key,
            unit_id,
            revision_id: r1,
            parent_revision_id: None,
            body_object: body_object_reference("Nội dung đã ghi ra đĩa."),
            author: human_author(),
            reason: "save".to_owned(),
            attached_objects: Vec::new(),
            outbox: Some(outbox),
        },
        "Nội dung đã ghi ra đĩa.",
    )
    .unwrap();
    drop(repo);

    let child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "crash_child_runner", "--nocapture"])
        .env("NT_PHASE03_CRASH_STAGE", "after-markdown-write")
        .env("NT_PHASE03_CRASH_WS", &ws)
        .env("NT_PHASE03_CRASH_MARKER", &marker)
        .output()
        .unwrap();
    assert_eq!(child.status.code(), Some(CRASH_EXIT));
    assert_eq!(fs::read_to_string(&marker).unwrap(), "after-markdown-write");

    let md_before = fs::read(ws.join("drafts/ch-01.md")).unwrap();
    let repo2 = SqliteRevisionRepository::open(&ws).unwrap();
    let flushed = repo2
        .flush_pending_outbox_with_hooks(&mut |_| Ok(()), &mut |_| Ok(()))
        .unwrap();
    assert_eq!(flushed.len(), 1);
    assert_eq!(flushed[0].status, OutboxJobStatus::Completed);
    assert_eq!(fs::read(ws.join("drafts/ch-01.md")).unwrap(), md_before);
    assert_eq!(read_unit_history_at(&ws, &vol1, &unit_id).unwrap().len(), 1);
    assert_db_healthy(&ws);
}

fn setup_nine_item_pending_intent(ws: &Path) -> (SeriesId, nt_application::revision::OperationId) {
    let meta = create_workspace(&SqliteWorkspaceRepository, ws).unwrap();
    let repo = SqliteApprovalRepository::open(ws);
    let mut items = Vec::new();
    for idx in 1..=9u64 {
        let (cid, ver) = seed_term(
            &repo,
            &meta.series.id,
            &format!("語{idx}"),
            &format!("nghĩa {idx}"),
            &format!("Thuật ngữ {idx}"),
            idx,
        );
        items.push(ApprovalSelectionItem {
            candidate_id: cid,
            expected_version: ver,
            chosen_option_id: "opt-a".to_owned(),
            scope: LocalSkillScope::WholeSeries,
            target_entry_id: Some(ScopeIdentifier::parse(format!("term-{idx:02}")).unwrap()),
        });
    }
    let op = op_id(300);
    let batch = repo
        .confirm_approval_batch(
            ApprovalBatchRequest {
                series_id: meta.series.id.clone(),
                operation_id: op.clone(),
                expected_parent_generation: current_gen(ws),
                result_generation: gen_id(300),
                target_relative_path: "Skills/SKILL.md".to_owned(),
                expected_base_file_sha256: None,
                approved_by: "owner".to_owned(),
                items,
            },
            &[],
            &[],
        )
        .unwrap();
    assert_eq!(batch.intent.expect("durable intent created").items.len(), 9);
    (meta.series.id, op)
}

#[test]
fn tc15b_after_intent_persist_before_skill_replace_crash_recovers() {
    verify_skill_crash_stage("after-intent-before-file", false);
}

#[test]
fn tc15b_after_skill_replace_before_activation_crash_recovers() {
    verify_skill_crash_stage("after-file-before-activation", false);
}

#[test]
fn tc15b_after_activation_before_ack_crash_recovers() {
    verify_skill_crash_stage("after-activation-before-ack", true);
}

fn verify_skill_crash_stage(stage: &str, expect_active_before_reconcile: bool) {
    let fx = TempDir::new(&format!("tc15b-{stage}"));
    let ws = fx.path().join("series");
    let marker = fx.path().join("marker");
    let (series_id, op) = setup_nine_item_pending_intent(&ws);
    assert_eq!(active_entry_count(&ws), 0);

    let child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "crash_child_runner", "--nocapture"])
        .env("NT_PHASE03_CRASH_STAGE", stage)
        .env("NT_PHASE03_CRASH_WS", &ws)
        .env("NT_PHASE03_CRASH_MARKER", &marker)
        .env("NT_PHASE03_CRASH_OP", op.as_str())
        .output()
        .unwrap();
    assert_eq!(
        child.status.code(),
        Some(CRASH_EXIT),
        "stderr: {}",
        String::from_utf8_lossy(&child.stderr)
    );
    assert_eq!(fs::read_to_string(&marker).unwrap(), stage);

    let expected_active = if expect_active_before_reconcile { 9 } else { 0 };
    assert_eq!(active_entry_count(&ws), expected_active);

    let repo = SqliteApprovalRepository::open(&ws);
    let outcomes = repo
        .reconcile_pending_skill_intents(&series_id, &[], &[])
        .unwrap();
    if expect_active_before_reconcile {
        assert!(outcomes.is_empty());
    } else {
        assert_eq!(outcomes.len(), 1);
        assert_eq!(outcomes[0].kind, ApprovalOutcomeKind::Activated);
    }
    assert_eq!(active_entry_count(&ws), 9);
    assert_eq!(history_count_for_op(&ws, &op), 9);
    let replay = repo
        .publish_skill_intent(&op, &[], &[], SkillPublishHooks::default())
        .unwrap();
    assert_eq!(replay.kind, ApprovalOutcomeKind::Activated);
    assert_eq!(active_entry_count(&ws), 9);
    assert_eq!(history_count_for_op(&ws, &op), 9);
    assert!(ws.join("Skills/SKILL.md").exists());
    assert_db_healthy(&ws);
}

#[test]
fn tc15c_tc15e_end_to_end_edit_sync_cli_approve_invalidate_reuse_reopen_replay() {
    let fx = TempDir::new("tc15ce");
    let ws = fx.path().join("series");
    let home = fx.path().join("home");
    fs::create_dir_all(&home).unwrap();

    // 1. Upgrade populated M2 v5 workspace -> v9.
    let (series_id, vol1, vol2, _) = seed_two_volume_v5_workspace(&ws);
    let meta = SqliteWorkspaceRepository.open(&ws).unwrap();
    assert_eq!(meta.schema_version, 9);

    let (g_v1, epub1) = import_volume(
        &ws,
        &series_id,
        2,
        gen_id(1).as_str(),
        &vol1,
        b"epub-v1",
        11,
    );
    let (g_v2, epub2) = import_volume(&ws, &series_id, 3, g_v1.as_str(), &vol2, b"epub-v2", 22);

    let scope1 = SourceScopeAnchor {
        series_id: series_id.clone(),
        volume_id: vol1.clone(),
        epub_sha256: epub1,
        parser_version: "parser-v2".to_owned(),
        mapping_version: [11; 32],
    };
    let scope2 = SourceScopeAnchor {
        series_id: series_id.clone(),
        volume_id: vol2.clone(),
        epub_sha256: epub2,
        parser_version: "parser-v2".to_owned(),
        mapping_version: [22; 32],
    };
    let key1 = make_unit_key(scope1.clone(), TranslationUnitKind::Body, 1, 0, 20);
    let key1_far = make_unit_key(scope1.clone(), TranslationUnitKind::Body, 2, 0, 20);
    let key2 = make_unit_key(scope2, TranslationUnitKind::Body, 1, 0, 20);
    let u1 = key1.derive_unit_id().unwrap();
    let u1_far = key1_far.derive_unit_id().unwrap();
    let u2 = key2.derive_unit_id().unwrap();

    // 2. Manual edits r1 -> r2 on Vol 1 (plus untouched u1_far and Vol 2 control u2).
    let rev_repo = SqliteRevisionRepository::open(&ws).unwrap();
    let r1 = rev_id(1);
    rev_repo
        .save_revision(
            RevisionWriteRequest {
                operation_id: op_id(10),
                expected_parent_generation: g_v2,
                result_generation: gen_id(10),
                unit_key: key1.clone(),
                unit_id: u1,
                revision_id: r1.clone(),
                parent_revision_id: None,
                body_object: body_object_reference("Bản dịch đầu tiên."),
                author: human_author(),
                reason: "initial".to_owned(),
                attached_objects: Vec::new(),
                outbox: None,
            },
            "Bản dịch đầu tiên.",
        )
        .unwrap();
    let r1_far = rev_id(10);
    rev_repo
        .save_revision(
            RevisionWriteRequest {
                operation_id: op_id(11),
                expected_parent_generation: gen_id(10),
                result_generation: gen_id(11),
                unit_key: key1_far,
                unit_id: u1_far,
                revision_id: r1_far.clone(),
                parent_revision_id: None,
                body_object: body_object_reference("Đoạn xa độc lập."),
                author: human_author(),
                reason: "far-unit".to_owned(),
                attached_objects: Vec::new(),
                outbox: None,
            },
            "Đoạn xa độc lập.",
        )
        .unwrap();
    let r2_ctrl = rev_id(20);
    rev_repo
        .save_revision(
            RevisionWriteRequest {
                operation_id: op_id(12),
                expected_parent_generation: gen_id(11),
                result_generation: gen_id(12),
                unit_key: key2,
                unit_id: u2,
                revision_id: r2_ctrl.clone(),
                parent_revision_id: None,
                body_object: body_object_reference("Tập đối chứng giữ nguyên."),
                author: human_author(),
                reason: "control".to_owned(),
                attached_objects: Vec::new(),
                outbox: None,
            },
            "Tập đối chứng giữ nguyên.",
        )
        .unwrap();

    let r2 = rev_id(2);
    let rendered = render_draft_markdown(&DraftProjectionSpec {
        scope: scope1.clone(),
        chapter_anchor: "ch-01".to_owned(),
        readonly_preamble: None,
        units: vec![DraftProjectedUnit {
            unit_id: u1,
            kind: TranslationUnitKind::Body,
            revision_id: r2.clone(),
            text: "Bản sửa tay ở Editor.".to_owned(),
        }],
    })
    .unwrap();
    let outbox = rendered
        .into_outbox_plan(
            job_id(12),
            "ch-01".to_owned(),
            "drafts/ch-01.md".to_owned(),
            None,
        )
        .unwrap();
    let r2_req = RevisionWriteRequest {
        operation_id: op_id(13),
        expected_parent_generation: gen_id(12),
        result_generation: gen_id(13),
        unit_key: key1,
        unit_id: u1,
        revision_id: r2.clone(),
        parent_revision_id: Some(r1.clone()),
        body_object: body_object_reference("Bản sửa tay ở Editor."),
        author: human_author(),
        reason: "editor-edit".to_owned(),
        attached_objects: Vec::new(),
        outbox: Some(outbox),
    };
    rev_repo
        .save_revision(r2_req.clone(), "Bản sửa tay ở Editor.")
        .unwrap();
    rev_repo
        .flush_pending_outbox_with_hooks(&mut |_| Ok(()), &mut |_| Ok(()))
        .unwrap();

    // 3. External Markdown edit -> preview -> 3-way sync confirm -> creates r3 pending review.
    let md_path = ws.join("drafts/ch-01.md");
    let edited_md = fs::read_to_string(&md_path)
        .unwrap()
        .replace("Bản sửa tay ở Editor.", "Bản sửa ngoài Markdown.");
    fs::write(&md_path, edited_md).unwrap();
    let preview = rev_repo
        .preview_markdown_sync(SyncMarkdownPreviewRequest {
            volume_id: vol1.clone(),
            relative_path: "drafts/ch-01.md".to_owned(),
        })
        .unwrap();
    assert_eq!(preview.unit_plans.len(), 1);
    let unit_expectations: Vec<_> = preview
        .unit_plans
        .iter()
        .map(|p| (p.unit_id, p.current_revision_id.clone()))
        .collect();
    let sync_out = rev_repo
        .confirm_markdown_sync(SyncMarkdownConfirmRequest {
            operation_id: op_id(14),
            expected_parent_generation: gen_id(13),
            result_generation: gen_id(14),
            volume_id: vol1.clone(),
            projection_id: preview.projection_id,
            relative_path: "drafts/ch-01.md".to_owned(),
            expected_disk_sha256: preview.disk_sha256,
            unit_expectations,
            conflict_decisions: vec![SyncConflictDecision {
                unit_id: u1,
                choice: SyncConflictChoice::UseUserDisk,
            }],
            relink_assignments: Vec::new(),
            author: human_author(),
            update_disk_projection: true,
        })
        .unwrap();
    assert_eq!(sync_out.created_revisions.len(), 1);
    let r3 = sync_out.created_revisions[0].1.clone();
    drop(rev_repo);

    // 4. Submit 11 candidates; attempt 10 with 1 stale -> rejected; reselect 9 via CLI `terms confirm`.
    let approval_repo = SqliteApprovalRepository::open(&ws);
    let mut cids = Vec::new();
    for idx in 1..=11u64 {
        cids.push(seed_term(
            &approval_repo,
            &series_id,
            &format!("語{idx}"),
            &format!("nghĩa {idx}"),
            &format!("Nghĩa {idx}"),
            idx,
        ));
    }
    let stale_cid = cids[9].0.clone();
    approval_repo
        .update_candidate_choice(
            &series_id,
            &stale_cid,
            Some("opt-b".to_owned()),
            None,
            None,
            "updated-before-confirm",
        )
        .unwrap();

    let stale_file = fx.path().join("confirm-stale.json");
    let stale_items: Vec<Value> = cids[..10]
        .iter()
        .map(
            |(cid, ver)| json!({ "candidate_id": cid.as_str(), "version": ver, "choice": "opt-a" }),
        )
        .collect();
    fs::write(
        &stale_file,
        serde_json::to_vec(&json!({ "schema_version": 1, "items": stale_items })).unwrap(),
    )
    .unwrap();
    let stale_out = run_cli(
        &[
            "--json",
            "--non-interactive",
            "terms",
            "confirm",
            "--workspace",
            ws.to_str().unwrap(),
            "--file",
            stale_file.to_str().unwrap(),
        ],
        &home,
    );
    assert_ne!(stale_out.status.code(), Some(0));
    assert_eq!(active_entry_count(&ws), 0);

    let confirm_file = fx.path().join("confirm-nine.json");
    let nine_op = op_id(50);
    let nine_items: Vec<Value> = cids[..9]
        .iter()
        .map(
            |(cid, ver)| json!({ "candidate_id": cid.as_str(), "version": ver, "choice": "opt-a" }),
        )
        .collect();
    fs::write(
        &confirm_file,
        serde_json::to_vec(&json!({
            "schema_version": 1,
            "operation_id": nine_op.as_str(),
            "items": nine_items
        }))
        .unwrap(),
    )
    .unwrap();
    let ok_out = run_cli(
        &[
            "--json",
            "--non-interactive",
            "terms",
            "confirm",
            "--workspace",
            ws.to_str().unwrap(),
            "--file",
            confirm_file.to_str().unwrap(),
        ],
        &home,
    );
    assert_eq!(
        ok_out.status.code(),
        Some(0),
        "stdout={} stderr={}",
        String::from_utf8_lossy(&ok_out.stdout),
        String::from_utf8_lossy(&ok_out.stderr)
    );
    let ok_env = parse_single_envelope(&ok_out);
    assert_eq!(ok_env["state"], "complete");
    assert_eq!(active_entry_count(&ws), 9);
    assert_eq!(
        approval_repo
            .get_candidate(&series_id, &cids[10].0)
            .unwrap()
            .unwrap()
            .status,
        CandidateStatus::Pending
    );

    // 5. Dependency invalidation affects only Vol 1 u1; u1_far and Vol 2 control stay Valid.
    let dep_repo = SqliteDependencyRepository::open(&ws).unwrap();
    let rule_id = ScopeIdentifier::parse("rule-shared-01").unwrap();
    let rule_node = DependencyNode::RuleEntry {
        rule_id: rule_id.clone(),
        rule_version: 1,
    };
    let u1_node = DependencyNode::TranslationUnit {
        volume_id: vol1.clone(),
        unit_id: u1,
        revision_id: Some(r3.clone()),
    };
    let edge = DependencyEdge {
        series_id: series_id.clone(),
        edge_id: DependencyEdge::derive_edge_id(
            &series_id,
            DependencyEdgeKind::UnitUsesContext,
            &u1_node,
            &rule_node,
        ),
        kind: DependencyEdgeKind::UnitUsesContext,
        from: u1_node,
        to: rule_node.clone(),
        provided_in_context: true,
        model_reported_used: true,
        unit_scope: Some(RuleScope::WholeSeries),
        detail: "m3-recovery".to_owned(),
    };
    record_dependencies(
        &dep_repo,
        &series_id,
        DependencyWriteRequest {
            operation_id: op_id(60),
            expected_parent_generation: current_gen(&ws),
            result_generation: gen_id(60),
            edges: vec![edge],
            occurrences: vec![OccurrenceRecord {
                series_id: series_id.clone(),
                occurrence_id: ScopeIdentifier::parse("occ-01").unwrap(),
                volume_id: vol1.clone(),
                unit_id: u1,
                revision_id: Some(r3.clone()),
                chapter_anchor: ScopeIdentifier::parse("ch-01").unwrap(),
                scene_milestone: None,
                lookup_key: "語1".to_owned(),
                source_range: BlockUnitRange {
                    canonical_path: "OEBPS/ch01.xhtml".to_owned(),
                    block_id: SourceBlockId::from_bytes([1; 32]),
                    start: 0,
                    end: 4,
                },
                source_scope: scope1,
                rule_id: Some(rule_id),
                entity_id: None,
            }],
        },
    )
    .unwrap();
    invalidate_on_context_change(
        &dep_repo,
        &series_id,
        op_id(61),
        current_gen(&ws),
        gen_id(61),
        &rule_node,
        true,
        "rule updated in integration test",
    )
    .unwrap();

    // 6. Source reuse on Vol 1 preserves u1_far as ReusedWhole.
    let reuse_repo = SqliteSourceReuseRepository::open(&ws);
    let reused_op = op_id(70);
    let target_snapshot = SnapshotBasis {
        epub_sha256: [0x99; 32],
        mapping_version: [0x88; 32],
        parser_version: "parser-v2".to_owned(),
    };
    let anchor = BlockAnchorSignature {
        canonical_path: "OEBPS/ch01.xhtml".to_owned(),
        locator_key: "p-2".to_owned(),
        block_id: SourceBlockId::from_bytes([2; 32]),
        content_hash: [0x55; 32],
        parser_version: "parser-v2".to_owned(),
        protected_resource_hashes: Vec::new(),
        resolved_resources: vec![ResourceFingerprint {
            canonical_path: "OEBPS/images/cover.png".to_owned(),
            object_sha256: [0x77; 32],
            alt_text: Some("Ảnh bìa tập 1".to_owned()),
        }],
        range_start: 0,
        range_end: 20,
        visible_text: "Đoạn xa độc lập.".to_owned(),
    };
    let reuse_req = ApplySourceReuseRequest {
        series_id: series_id.clone(),
        volume_id: vol1.clone(),
        operation_id: reused_op,
        expected_parent_generation: current_gen(&ws),
        result_generation: gen_id(70),
        reuse_request: SourceReuseRequest {
            volume_id: vol1.clone(),
            mode: RebaseMode::NewSnapshotReimport,
            target_snapshot: target_snapshot.clone(),
            existing_units: vec![ExistingUnitRecord {
                unit_id: u1_far,
                chapter_anchor: "ch-01".to_owned(),
                revision_id: r1_far.clone(),
                author_kind: AuthorKind::Human,
                snapshot: SnapshotBasis {
                    epub_sha256: epub1,
                    mapping_version: [11; 32],
                    parser_version: "parser-v2".to_owned(),
                },
                ranges: vec![anchor.clone()],
                target_alignment: TargetAlignment::WholeUnit,
                dependencies: Vec::new(),
                rule_scopes: Vec::new(),
                reveal_milestones: Vec::new(),
                is_human_translation: true,
            }],
            candidates: vec![RebaseCandidate {
                candidate_unit_id: unit_id_seed(201),
                chapter_anchor: "ch-01".to_owned(),
                snapshot: target_snapshot,
                ranges: vec![anchor],
                dependencies: Vec::new(),
                rule_scopes: Vec::new(),
                reveal_milestones: Vec::new(),
                touches_boundary: false,
                split_part_count: 1,
                merged_from_unit_ids: Vec::new(),
            }],
            evidence_anchors: Vec::new(),
        },
    };
    let reuse_out = apply_source_reuse(&reuse_repo, reuse_req.clone()).unwrap();
    assert_eq!(reuse_out.plan.decisions.len(), 1);
    assert_eq!(
        reuse_out.plan.decisions[0].decision,
        ReuseDecisionKind::ReusedWhole
    );

    // 7. Fresh reopen + assertions + idempotent replays!
    assert_db_healthy(&ws);
    let u1_snap = read_unit_snapshot_at(&ws, &vol1, &u1).unwrap().unwrap();
    assert_eq!(u1_snap.current.revision_id, r3);
    assert_eq!(u1_snap.current.body_utf8, "Bản sửa ngoài Markdown.");
    assert!(matches!(
        u1_snap.state.validity,
        ValidityState::NeedsRevalidation { .. }
    ));
    assert_eq!(u1_snap.state.quality, QualityState::PendingReview);
    assert_eq!(u1_snap.state.execution, ExecutionState::Idle);
    assert_eq!(read_unit_history_at(&ws, &vol1, &u1).unwrap().len(), 3);

    let far_snap = read_unit_snapshot_at(&ws, &vol1, &u1_far).unwrap().unwrap();
    assert_eq!(far_snap.state.validity, ValidityState::Valid);
    assert_eq!(far_snap.current.revision_id, r1_far);

    let u2_snap = read_unit_snapshot_at(&ws, &vol2, &u2).unwrap().unwrap();
    assert_eq!(u2_snap.current.revision_id, r2_ctrl);
    assert_eq!(u2_snap.current.body_utf8, "Tập đối chứng giữ nguyên.");
    assert_eq!(u2_snap.state.validity, ValidityState::Valid);

    // Replay revision save, approval intent, and source reuse -> zero duplicates!
    let rev_repo = SqliteRevisionRepository::open(&ws).unwrap();
    assert!(
        rev_repo
            .save_revision(r2_req, "Bản sửa tay ở Editor.")
            .unwrap()
            .generation
            .replayed
    );
    drop(rev_repo);
    assert_eq!(read_unit_history_at(&ws, &vol1, &u1).unwrap().len(), 3);
    let replay_ok = run_cli(
        &[
            "--json",
            "--non-interactive",
            "terms",
            "confirm",
            "--workspace",
            ws.to_str().unwrap(),
            "--file",
            confirm_file.to_str().unwrap(),
        ],
        &home,
    );
    assert_eq!(replay_ok.status.code(), Some(0));
    assert_eq!(active_entry_count(&ws), 9);
    assert_eq!(history_count_for_op(&ws, &nine_op), 9);
    let reuse_replay = apply_source_reuse(&reuse_repo, reuse_req).unwrap();
    assert!(reuse_replay.commit.replayed);
    assert_eq!(
        reuse_repo
            .list_reuse_provenance(&series_id, &vol1)
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn tc15f_clean_empty_library_and_two_series_shared_library_isolation() {
    let fx = TempDir::new("tc15f");
    let home = fx.path().join("clean-home");
    let ws_a = fx.path().join("series-a");
    let ws_b = fx.path().join("series-b");
    let shared_dir = fx.path().join("shared-lib");
    fs::create_dir_all(&home).unwrap();
    fs::create_dir_all(&shared_dir).unwrap();

    // Clean empty-library startup works on Series A with zero shared files.
    let meta_a = create_workspace(&SqliteWorkspaceRepository, &ws_a).unwrap();
    let meta_b = create_workspace(&SqliteWorkspaceRepository, &ws_b).unwrap();
    let empty_list = run_cli(
        &[
            "--json",
            "--non-interactive",
            "terms",
            "list",
            "--workspace",
            ws_a.to_str().unwrap(),
        ],
        &home,
    );
    assert_eq!(empty_list.status.code(), Some(0));
    assert_eq!(parse_single_envelope(&empty_list)["state"], "complete");

    // Initialize blank 6-section local Skill for both Series A and B.
    let blank_skill = "<!-- skill-format: 1 -->\n# Bộ mẫu\n\n## Văn phong\n\n## Lời thoại\n\n## Kính ngữ\n\n## Thuật ngữ và danh hiệu\n\n## Quy tắc xưng hô\n\n## Ghi chú biên tập\n";
    let skill_a = SqliteSeriesSkillRepository::open(&ws_a).unwrap();
    let skill_b = SqliteSeriesSkillRepository::open(&ws_b).unwrap();
    for (repo, sid, op_n) in [
        (&skill_a, &meta_a.series.id, 801u64),
        (&skill_b, &meta_b.series.id, 802u64),
    ] {
        let preview = preview_local_skill_from_bytes(blank_skill.as_bytes(), None).unwrap();
        confirm_local_skill_import(
            repo,
            ConfirmLocalSkillImportRequest {
                series_id: sid.clone(),
                operation_id: op_id(op_n),
                expected_parent_generation: nt_application::revision::GenerationId::parse("g0")
                    .unwrap(),
                result_generation: gen_id(op_n),
                relative_path: "Skills/SKILL.md".to_owned(),
                approved_by: "owner".to_owned(),
                preview,
                confirmed_entry_ids: Vec::new(),
            },
            Some(blank_skill.as_bytes()),
        )
        .unwrap();
    }

    // Register shared Markdown library once and enable in both Series A and B.
    let shared_file = shared_dir.join("common-style.md");
    let shared_v1 = "# Quy tắc chung\n\nƯu tiên câu tự nhiên.\n";
    fs::write(&shared_file, shared_v1).unwrap();
    let registry = FileSharedLibraryRegistry::open(home.join("shared-registry.json"));
    let reg_first = registry
        .register_path(&shared_file, &[ws_a.clone(), ws_b.clone()])
        .unwrap();
    let reg_second = registry
        .register_path(&shared_file, &[ws_a.clone(), ws_b.clone()])
        .unwrap();
    assert_eq!(reg_first.source_id, reg_second.source_id);
    let source_id = reg_first.source_id;
    let canonical_path = reg_first.canonical_path;
    let v1_hash = sha256_bytes(shared_v1.as_bytes());

    skill_a
        .save_shared_selection(
            &SeriesSharedSelection {
                series_id: meta_a.series.id.clone(),
                source_id: source_id.clone(),
                canonical_path: canonical_path.clone(),
                role: SharedContentRole::Style,
                stages: vec![SkillStage::Translation],
                enabled: true,
                pinned_sha256: v1_hash,
                config_version: 1,
            },
            op_id(803),
            current_gen(&ws_a),
            gen_id(803),
        )
        .unwrap();
    skill_b
        .save_shared_selection(
            &SeriesSharedSelection {
                series_id: meta_b.series.id.clone(),
                source_id: source_id.clone(),
                canonical_path: canonical_path.clone(),
                role: SharedContentRole::Style,
                stages: vec![SkillStage::Translation],
                enabled: true,
                pinned_sha256: v1_hash,
                config_version: 1,
            },
            op_id(804),
            current_gen(&ws_b),
            gen_id(804),
        )
        .unwrap();

    // Update shared file, disable ONLY in Series B, approve a term in Series A.
    let shared_v2 = "# Quy tắc chung\n\nCập nhật v2 cho bộ đang bật.\n";
    fs::write(&shared_file, shared_v2).unwrap();
    let shared_v2_hash = sha256_bytes(shared_v2.as_bytes());
    skill_b
        .save_shared_selection(
            &SeriesSharedSelection {
                series_id: meta_b.series.id.clone(),
                source_id: source_id.clone(),
                canonical_path,
                role: SharedContentRole::Style,
                stages: vec![SkillStage::Translation],
                enabled: false,
                pinned_sha256: v1_hash,
                config_version: 2,
            },
            op_id(805),
            current_gen(&ws_b),
            gen_id(805),
        )
        .unwrap();

    let b_skill_before = fs::read(ws_b.join("Skills/SKILL.md")).unwrap();
    let approval_a = SqliteApprovalRepository::open(&ws_a);
    let (cid, ver) = seed_term(
        &approval_a,
        &meta_a.series.id,
        "星",
        "ngôi sao",
        "Ngôi sao",
        1,
    );
    approval_a
        .confirm_approval_batch(
            ApprovalBatchRequest {
                series_id: meta_a.series.id.clone(),
                operation_id: op_id(810),
                expected_parent_generation: current_gen(&ws_a),
                result_generation: gen_id(810),
                target_relative_path: "Skills/SKILL.md".to_owned(),
                expected_base_file_sha256: Some(sha256_bytes(
                    &fs::read(ws_a.join("Skills/SKILL.md")).unwrap(),
                )),
                approved_by: "owner".to_owned(),
                items: vec![ApprovalSelectionItem {
                    candidate_id: cid,
                    expected_version: ver,
                    chosen_option_id: "opt-a".to_owned(),
                    scope: LocalSkillScope::WholeSeries,
                    target_entry_id: Some(ScopeIdentifier::parse("term-star").unwrap()),
                }],
            },
            &[shared_dir],
            std::slice::from_ref(&ws_b),
        )
        .unwrap();
    approval_a
        .publish_skill_intent(
            &op_id(810),
            &[],
            std::slice::from_ref(&ws_b),
            SkillPublishHooks::default(),
        )
        .unwrap();

    // Shared library and Series B remain byte-identical; reopen preserves independent toggles.
    assert_eq!(
        sha256_bytes(&fs::read(&shared_file).unwrap()),
        shared_v2_hash
    );
    assert_eq!(
        fs::read(ws_b.join("Skills/SKILL.md")).unwrap(),
        b_skill_before
    );
    let a_sels = SqliteSeriesSkillRepository::open(&ws_a)
        .unwrap()
        .list_shared_selections(&meta_a.series.id)
        .unwrap();
    let b_sels = SqliteSeriesSkillRepository::open(&ws_b)
        .unwrap()
        .list_shared_selections(&meta_b.series.id)
        .unwrap();
    assert!(a_sels.iter().any(|s| s.source_id == source_id && s.enabled));
    assert!(
        b_sels
            .iter()
            .any(|s| s.source_id == source_id && !s.enabled)
    );
}

#[test]
fn tc15g_synthetic_private_marker_never_leaks_on_error() {
    let fx = TempDir::new("tc15g");
    let home = fx.path().join("home");
    let ws = fx.path().join("series");
    let private_dir = fx.path().join("private");
    fs::create_dir_all(&home).unwrap();
    fs::create_dir_all(&private_dir).unwrap();
    create_workspace(&SqliteWorkspaceRepository, &ws).unwrap();

    let private_file = private_dir.join(format!("{PRIVATE_SENTINEL}.md"));
    fs::write(&private_file, format!("# Secret\n{PRIVATE_SENTINEL}\n")).unwrap();
    let registry = FileSharedLibraryRegistry::open(home.join("registry.json"));
    let _ = registry
        .register_path(&private_file, std::slice::from_ref(&ws))
        .unwrap();

    let err_out = run_cli(
        &[
            "--json",
            "--non-interactive",
            "terms",
            "confirm",
            "--workspace",
            ws.to_str().unwrap(),
            "--file",
            private_file.to_str().unwrap(),
        ],
        &home,
    );
    assert_ne!(err_out.status.code(), Some(0));
    let stdout = String::from_utf8_lossy(&err_out.stdout);
    let stderr = String::from_utf8_lossy(&err_out.stderr);
    assert!(!stdout.contains(PRIVATE_SENTINEL));
    assert!(!stderr.contains(PRIVATE_SENTINEL));
    assert!(
        !fs::read(ws.join("series.sqlite3"))
            .unwrap()
            .windows(PRIVATE_SENTINEL.len())
            .any(|w| w == PRIVATE_SENTINEL.as_bytes())
    );

    let clean_home = fx.path().join("clean");
    fs::create_dir_all(&clean_home).unwrap();
    let clean_out = run_cli(
        &[
            "--json",
            "--non-interactive",
            "terms",
            "list",
            "--workspace",
            ws.to_str().unwrap(),
        ],
        &clean_home,
    );
    assert_eq!(clean_out.status.code(), Some(0));
    assert!(!String::from_utf8_lossy(&clean_out.stdout).contains(PRIVATE_SENTINEL));
}

#[test]
fn crash_child_runner() {
    let Ok(stage) = std::env::var("NT_PHASE03_CRASH_STAGE") else {
        return;
    };
    let ws = PathBuf::from(std::env::var_os("NT_PHASE03_CRASH_WS").unwrap());
    let marker = PathBuf::from(std::env::var_os("NT_PHASE03_CRASH_MARKER").unwrap());

    match stage.as_str() {
        "before-markdown-write" => {
            let repo = SqliteRevisionRepository::open(&ws).unwrap();
            let _ = repo.flush_pending_outbox_with_hooks(
                &mut |_job| {
                    fs::write(&marker, stage.as_bytes()).unwrap();
                    std::process::exit(CRASH_EXIT);
                },
                &mut |_job| Ok(()),
            );
        }
        "after-markdown-write" => {
            let repo = SqliteRevisionRepository::open(&ws).unwrap();
            let _ = repo.flush_pending_outbox_with_hooks(&mut |_job| Ok(()), &mut |_job| {
                fs::write(&marker, stage.as_bytes()).unwrap();
                std::process::exit(CRASH_EXIT);
            });
        }
        "after-intent-before-file"
        | "after-file-before-activation"
        | "after-activation-before-ack" => {
            let op_hex = std::env::var("NT_PHASE03_CRASH_OP").unwrap();
            let op = nt_application::revision::OperationId::parse(op_hex).unwrap();
            let repo = SqliteApprovalRepository::open(&ws);
            let mut hook = |_intent: &_| -> Result<(), ApprovalServiceError> {
                fs::write(&marker, stage.as_bytes()).unwrap();
                std::process::exit(CRASH_EXIT);
            };
            let hooks = match stage.as_str() {
                "after-intent-before-file" => SkillPublishHooks {
                    after_intent_before_file: Some(&mut hook),
                    ..Default::default()
                },
                "after-file-before-activation" => SkillPublishHooks {
                    after_file_before_activation: Some(&mut hook),
                    ..Default::default()
                },
                "after-activation-before-ack" => SkillPublishHooks {
                    after_activation_before_ack: Some(&mut hook),
                    ..Default::default()
                },
                _ => unreachable!(),
            };
            let _ = repo.publish_skill_intent(&op, &[], &[], hooks);
        }
        other => panic!("unexpected crash stage: {other}"),
    }
    unreachable!("crash child must exit with CRASH_EXIT");
}
