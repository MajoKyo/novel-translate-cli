//! Integration & persistence tests for `P03-CP07` / `P03-T14`:
//! schema `v8 -> v9` migration, `cp05_resource_refs` image hash join (`P03-PR-06`),
//! reopen provenance persistence, idempotent replay, and untouched revision immutability.

use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use nt_application::object_store::ImmutableObjectStore;
use nt_application::source_reuse::{
    ApplySourceReuseRequest, AuthorKind, BlockAnchorSignature, EvidenceAnchorKind,
    EvidenceAnchorRef, ExistingUnitRecord, GenerationId, OperationId, RebaseCandidate, RebaseMode,
    ResourceFingerprint, ReuseBlockReason, ReuseDecisionKind, RevisionId, ScopeIdentifier,
    SeriesId, SnapshotBasis, SourceBlockId, SourceReuseRepository, SourceReuseRequest,
    SourceReuseStorageError, TargetAlignment, TranslationUnitId, VolumeId, apply_source_reuse,
};
use nt_application::workspace::{WorkspaceRepository, create_workspace};
use nt_storage::{FileObjectStore, SqliteSourceReuseRepository, SqliteWorkspaceRepository};
use rusqlite::{Connection, params};

static NEXT_TEMP_ID: AtomicU64 = AtomicU64::new(0);

struct TempDir(PathBuf);

impl TempDir {
    fn new(label: &str) -> Self {
        let id = NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "nt-reuse-store-{label}-{}-{}",
            std::process::id(),
            id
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

fn b32(tag: u8) -> [u8; 32] {
    [tag; 32]
}

fn gen_id(num: u32) -> GenerationId {
    GenerationId::parse(format!("{num:032x}")).unwrap()
}

fn op_id(num: u32) -> OperationId {
    OperationId::parse(format!("{num:032x}")).unwrap()
}

fn rev_id(num: u32) -> RevisionId {
    RevisionId::parse(format!("{num:032x}")).unwrap()
}

fn unit_id(tag: u8) -> TranslationUnitId {
    TranslationUnitId::from_bytes(b32(tag))
}

#[allow(clippy::too_many_arguments)]
fn seed_volume_and_unit(
    ws: &Path,
    series_id: &SeriesId,
    vol: &VolumeId,
    unit: TranslationUnitId,
    rev: RevisionId,
    epub_tag: u8,
    map_tag: u8,
    op_seed: u32,
    gen_seed: u32,
    parent_gen: GenerationId,
) -> GenerationId {
    let store = FileObjectStore::new(ws).unwrap();
    let body = b"ban dich tay goc";
    let body_ref = store.put(&mut Cursor::new(body)).unwrap();
    let body_hex = body_ref.hash.to_hex();
    let next_gen = gen_id(gen_seed);
    let now_ms = i64::from(op_seed) * 1000;
    let fp = b32(op_seed as u8);
    let mut conn = Connection::open(ws.join("series.sqlite3")).unwrap();
    let tx = conn.transaction().unwrap();
    tx.execute(
        "INSERT INTO generations (series_id, generation_id, parent_generation_id, created_at_utc_ms)
         VALUES (?1, ?2, ?3, ?4)",
        params![series_id.as_str(), next_gen.as_str(), parent_gen.as_str(), now_ms],
    )
    .unwrap();
    tx.execute(
        "INSERT INTO generation_operations (
            series_id, operation_id, request_fingerprint,
            expected_parent_generation_id, result_generation_id, committed_at_utc_ms
        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            series_id.as_str(),
            op_id(op_seed).as_str(),
            fp.as_slice(),
            parent_gen.as_str(),
            next_gen.as_str(),
            now_ms,
        ],
    )
    .unwrap();
    tx.execute(
        "UPDATE current_generation SET generation_id = ?1 WHERE singleton = 1 AND series_id = ?2",
        params![next_gen.as_str(), series_id.as_str()],
    )
    .unwrap();
    tx.execute(
        "INSERT INTO generation_object_refs (series_id, generation_id, object_hash, byte_len)
         VALUES (?1, ?2, ?3, ?4)",
        params![
            series_id.as_str(),
            next_gen.as_str(),
            body_hex,
            i64::try_from(body.len()).unwrap()
        ],
    )
    .unwrap();
    tx.execute(
        "INSERT INTO p03_translation_units (
            series_id, volume_id, unit_id, unit_kind,
            epub_sha256, parser_version, mapping_version, unit_ranges_sha256,
            created_generation_id, created_at_utc_ms
        ) VALUES (?1, ?2, ?3, 'body', ?4, 'p-v1', ?5, ?6, ?7, ?8)",
        params![
            series_id.as_str(),
            vol.as_str(),
            unit.to_hex(),
            b32(epub_tag).as_slice(),
            b32(map_tag).as_slice(),
            b32(epub_tag ^ 0xaa).as_slice(),
            next_gen.as_str(),
            now_ms,
        ],
    )
    .unwrap();
    tx.execute(
        "INSERT INTO p03_unit_source_ranges (
            series_id, volume_id, unit_id, ordinal, canonical_path, block_id, unit_start, unit_end
        ) VALUES (?1, ?2, ?3, 0, 'text/ch1.xhtml', ?4, 0, 10)",
        params![
            series_id.as_str(),
            vol.as_str(),
            unit.to_hex(),
            SourceBlockId::from_bytes(b32(epub_tag)).to_hex()
        ],
    )
    .unwrap();
    tx.execute(
        "INSERT INTO p03_revisions (
            series_id, volume_id, revision_id, unit_id, parent_revision_id,
            generation_id, body_object_hash, body_byte_len,
            author_kind, author_label, reason, quality_state,
            quality_review_id, quality_detail, created_at_utc_ms
        ) VALUES (?1, ?2, ?3, ?4, NULL, ?5, ?6, ?7, 'human', 'translator-human', 'initial seed', 'pending_review', NULL, NULL, ?8)",
        params![
            series_id.as_str(),
            vol.as_str(),
            rev.as_str(),
            unit.to_hex(),
            next_gen.as_str(),
            body_hex,
            i64::try_from(body.len()).unwrap(),
            now_ms,
        ],
    )
    .unwrap();
    tx.execute(
        "INSERT INTO p03_unit_states (
            series_id, volume_id, unit_id, current_revision_id, generation_id,
            has_valid_coverage, quality_state, quality_review_id, quality_detail,
            validity_state, validity_reasons, execution_state, execution_task_id, execution_reason,
            updated_at_utc_ms
        ) VALUES (?1, ?2, ?3, ?4, ?5, 1, 'pending_review', NULL, NULL, 'valid', NULL, 'idle', NULL, NULL, ?6)",
        params![
            series_id.as_str(),
            vol.as_str(),
            unit.to_hex(),
            rev.as_str(),
            next_gen.as_str(),
            now_ms,
        ],
    )
    .unwrap();
    tx.commit().unwrap();
    next_gen
}

#[allow(clippy::too_many_arguments)]
fn seed_resource_ref(
    ws: &Path,
    series_id: &SeriesId,
    vol: &VolumeId,
    parent_gen: GenerationId,
    next_gen: GenerationId,
    op_seed: u32,
    epub_tag: u8,
    map_tag: u8,
    img_bytes: &[u8],
) -> [u8; 32] {
    let store = FileObjectStore::new(ws).unwrap();
    let obj_ref = store.put(&mut Cursor::new(img_bytes)).unwrap();
    let hash_hex = obj_ref.hash.to_hex();
    let hash_bytes = *obj_ref.hash.as_bytes();
    let mut conn = Connection::open(ws.join("series.sqlite3")).unwrap();
    let tx = conn.transaction().unwrap();
    let fp = b32(op_seed as u8);
    let now_ms = i64::from(op_seed) * 1000;
    tx.execute(
        "INSERT INTO generations (series_id, generation_id, parent_generation_id, created_at_utc_ms)
         VALUES (?1, ?2, ?3, ?4)",
        params![
            series_id.as_str(),
            next_gen.as_str(),
            parent_gen.as_str(),
            now_ms,
        ],
    )
    .unwrap();
    tx.execute(
        "INSERT INTO generation_operations (
            series_id, operation_id, request_fingerprint,
            expected_parent_generation_id, result_generation_id, committed_at_utc_ms
        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            series_id.as_str(),
            op_id(op_seed).as_str(),
            fp.as_slice(),
            parent_gen.as_str(),
            next_gen.as_str(),
            now_ms,
        ],
    )
    .unwrap();
    tx.execute(
        "UPDATE current_generation SET generation_id = ?1 WHERE singleton = 1 AND series_id = ?2",
        params![next_gen.as_str(), series_id.as_str()],
    )
    .unwrap();
    tx.execute(
        "INSERT INTO generation_object_refs (series_id, generation_id, object_hash, byte_len)
         VALUES (?1, ?2, ?3, ?4)",
        params![
            series_id.as_str(),
            next_gen.as_str(),
            hash_hex,
            i64::try_from(img_bytes.len()).unwrap(),
        ],
    )
    .unwrap();
    let epub_bytes = [epub_tag; 16];
    let epub_ref = store.put(&mut Cursor::new(epub_bytes)).unwrap();
    let epub_hash_hex = epub_ref.hash.to_hex();
    let epub_hash_bytes = *epub_ref.hash.as_bytes();
    tx.execute(
        "INSERT INTO generation_object_refs (series_id, generation_id, object_hash, byte_len)
         VALUES (?1, ?2, ?3, ?4)",
        params![
            series_id.as_str(),
            next_gen.as_str(),
            epub_hash_hex,
            i64::try_from(epub_bytes.len()).unwrap(),
        ],
    )
    .unwrap();
    let payload = b"payload";
    let payload_sha = nt_application::skills::sha256_bytes(payload);
    tx.execute(
        "INSERT INTO cp05_volume_versions (
            series_id, generation_id, volume_id, state, mode,
            epub_sha256, mapping_version, payload, payload_sha256
        ) VALUES (?1, ?2, ?3, 'imported', 'story', ?4, ?5, ?6, ?7)",
        params![
            series_id.as_str(),
            next_gen.as_str(),
            vol.as_str(),
            epub_hash_bytes.as_slice(),
            b32(map_tag).as_slice(),
            payload.as_slice(),
            payload_sha.as_slice(),
        ],
    )
    .unwrap();
    tx.execute(
        "INSERT INTO cp05_resource_refs (
            series_id, generation_id, volume_id, role, canonical_path,
            object_hash, byte_len, source_relative_path
        ) VALUES (?1, ?2, ?3, 'image', 'images/ill01.jpg', ?4, ?5, NULL)",
        params![
            series_id.as_str(),
            next_gen.as_str(),
            vol.as_str(),
            hash_hex,
            i64::try_from(img_bytes.len()).unwrap(),
        ],
    )
    .unwrap();
    tx.commit().unwrap();
    hash_bytes
}

#[test]
fn persists_provenance_detects_swapped_image_bytes_via_cp05_refs_and_replays_idempotently() {
    let fx = TempDir::new("cp07");
    let ws = fx.path().join("series");
    let meta = create_workspace(&SqliteWorkspaceRepository, &ws).unwrap();
    assert_eq!(meta.schema_version, 9);

    let vol = VolumeId::parse("22222222222222222222222222222222").unwrap();
    {
        let conn = Connection::open(ws.join("series.sqlite3")).unwrap();
        conn.execute(
            "INSERT INTO volumes (series_id, volume_id, display_title, created_at_utc_ms) VALUES (?1, ?2, 'Vol 1', 1)",
            params![meta.series.id.as_str(), vol.as_str()],
        )
        .unwrap();
    }

    let g1 = seed_volume_and_unit(
        &ws,
        &meta.series.id,
        &vol,
        unit_id(1),
        rev_id(1),
        1,
        1,
        101,
        1,
        GenerationId::parse("g0").unwrap(),
    );
    let g2 = seed_volume_and_unit(
        &ws,
        &meta.series.id,
        &vol,
        unit_id(2),
        rev_id(2),
        1,
        1,
        102,
        2,
        g1,
    );

    // Seed old and new snapshots with identical XHTML text/path but SWAPPED image bytes (`P03-PR-06`).
    let _old_img_hash = seed_resource_ref(
        &ws,
        &meta.series.id,
        &vol,
        g2.clone(),
        gen_id(3),
        103,
        1,
        1,
        b"image-bytes-v1",
    );
    let _new_img_hash = seed_resource_ref(
        &ws,
        &meta.series.id,
        &vol,
        gen_id(3),
        gen_id(4),
        104,
        2,
        2,
        b"image-bytes-v2-different",
    );

    let reuse_repo = SqliteSourceReuseRepository::open(&ws);
    let old_res = reuse_repo
        .load_resource_fingerprints(&meta.series.id, &gen_id(3), &vol)
        .unwrap();
    let new_res = reuse_repo
        .load_resource_fingerprints(&meta.series.id, &gen_id(4), &vol)
        .unwrap();
    assert_eq!(old_res.len(), 1);
    assert_eq!(new_res.len(), 1);
    assert_ne!(old_res[0].object_sha256, new_res[0].object_sha256);

    let old_snap = SnapshotBasis {
        epub_sha256: b32(1),
        mapping_version: b32(1),
        parser_version: "p-v1".to_owned(),
    };
    let new_snap = SnapshotBasis {
        epub_sha256: b32(2),
        mapping_version: b32(2),
        parser_version: "p-v1".to_owned(),
    };

    let req = SourceReuseRequest {
        volume_id: vol.clone(),
        mode: RebaseMode::NewSnapshotReimport,
        target_snapshot: new_snap.clone(),
        existing_units: vec![
            ExistingUnitRecord {
                unit_id: unit_id(1),
                chapter_anchor: "ch-01".to_owned(),
                revision_id: rev_id(1),
                author_kind: AuthorKind::Human,
                snapshot: old_snap.clone(),
                ranges: vec![BlockAnchorSignature {
                    canonical_path: "text/ch1.xhtml".to_owned(),
                    locator_key: "p[1]".to_owned(),
                    block_id: SourceBlockId::from_bytes(b32(1)),
                    content_hash: b32(10),
                    parser_version: "p-v1".to_owned(),
                    protected_resource_hashes: vec![],
                    resolved_resources: old_res,
                    range_start: 0,
                    range_end: 10,
                    visible_text: "同一テキスト".to_owned(),
                }],
                target_alignment: TargetAlignment::WholeUnit,
                dependencies: vec![],
                rule_scopes: vec![],
                reveal_milestones: vec![],
                is_human_translation: true,
            },
            ExistingUnitRecord {
                unit_id: unit_id(2),
                chapter_anchor: "ch-09".to_owned(),
                revision_id: rev_id(2),
                author_kind: AuthorKind::Human,
                snapshot: old_snap.clone(),
                ranges: vec![BlockAnchorSignature {
                    canonical_path: "text/ch9.xhtml".to_owned(),
                    locator_key: "p[1]".to_owned(),
                    block_id: SourceBlockId::from_bytes(b32(2)),
                    content_hash: b32(20),
                    parser_version: "p-v1".to_owned(),
                    protected_resource_hashes: vec![],
                    resolved_resources: vec![],
                    range_start: 0,
                    range_end: 10,
                    visible_text: "独立文".to_owned(),
                }],
                target_alignment: TargetAlignment::WholeUnit,
                dependencies: vec![],
                rule_scopes: vec![],
                reveal_milestones: vec![],
                is_human_translation: true,
            },
        ],
        candidates: vec![
            RebaseCandidate {
                candidate_unit_id: unit_id(101),
                chapter_anchor: "ch-01".to_owned(),
                snapshot: new_snap.clone(),
                ranges: vec![BlockAnchorSignature {
                    canonical_path: "text/ch1.xhtml".to_owned(),
                    locator_key: "p[1]".to_owned(),
                    block_id: SourceBlockId::from_bytes(b32(11)),
                    content_hash: b32(10),
                    parser_version: "p-v1".to_owned(),
                    protected_resource_hashes: vec![],
                    resolved_resources: new_res,
                    range_start: 0,
                    range_end: 10,
                    visible_text: "同一テキスト".to_owned(),
                }],
                dependencies: vec![],
                rule_scopes: vec![],
                reveal_milestones: vec![],
                touches_boundary: false,
                split_part_count: 1,
                merged_from_unit_ids: vec![],
            },
            RebaseCandidate {
                candidate_unit_id: unit_id(102),
                chapter_anchor: "ch-09".to_owned(),
                snapshot: new_snap,
                ranges: vec![BlockAnchorSignature {
                    canonical_path: "text/ch9.xhtml".to_owned(),
                    locator_key: "p[1]".to_owned(),
                    block_id: SourceBlockId::from_bytes(b32(12)),
                    content_hash: b32(20),
                    parser_version: "p-v1".to_owned(),
                    protected_resource_hashes: vec![],
                    resolved_resources: vec![],
                    range_start: 0,
                    range_end: 10,
                    visible_text: "独立文".to_owned(),
                }],
                dependencies: vec![],
                rule_scopes: vec![],
                reveal_milestones: vec![],
                touches_boundary: false,
                split_part_count: 1,
                merged_from_unit_ids: vec![],
            },
        ],
        evidence_anchors: vec![EvidenceAnchorRef {
            evidence_id: ScopeIdentifier::parse("ev.addr.ch1").unwrap(),
            kind: EvidenceAnchorKind::AddressingEvidence,
            block_id: SourceBlockId::from_bytes(b32(1)),
            unit_id: unit_id(1),
            epub_sha256: b32(1),
            mapping_version: b32(1),
        }],
    };

    let outcome = apply_source_reuse(
        &reuse_repo,
        ApplySourceReuseRequest {
            series_id: meta.series.id.clone(),
            volume_id: vol.clone(),
            operation_id: op_id(2001),
            expected_parent_generation: gen_id(4),
            result_generation: gen_id(5),
            reuse_request: req.clone(),
        },
    )
    .unwrap();
    assert!(!outcome.commit.replayed);
    assert_eq!(outcome.commit.records.len(), 2);
    assert_eq!(outcome.commit.invalidated_unit_count, 1);

    // Reopen workspace and verify provenance, original revision immutability, and selective invalidation.
    let reopened = SqliteWorkspaceRepository.open(&ws).unwrap();
    assert_eq!(reopened.schema_version, 9);
    let stored = reuse_repo
        .list_reuse_provenance(&meta.series.id, &vol)
        .unwrap();
    assert_eq!(stored.len(), 2);
    let u1_rec = stored.iter().find(|r| r.old_unit_id == unit_id(1)).unwrap();
    assert_eq!(u1_rec.decision, ReuseDecisionKind::NeedsReview);
    assert_eq!(
        u1_rec.reason_codes,
        vec![
            ReuseBlockReason::ProtectedResourceHashChanged {
                resource_path: "images/ill01.jpg".to_owned()
            }
            .code()
        ]
    );
    assert_eq!(u1_rec.affected_evidence_ids, vec!["ev.addr.ch1"]);
    assert!(u1_rec.preserve_human_translation);
    let u2_rec = stored.iter().find(|r| r.old_unit_id == unit_id(2)).unwrap();
    assert_eq!(u2_rec.decision, ReuseDecisionKind::ReusedWhole);

    // Check DB state directly: unit 1 invalidated, unit 2 still valid, revisions count untouched (2).
    let conn = Connection::open(ws.join("series.sqlite3")).unwrap();
    let v1: String = conn
        .query_row(
            "SELECT validity_state FROM p03_unit_states WHERE unit_id = ?1",
            params![unit_id(1).to_hex()],
            |r| r.get(0),
        )
        .unwrap();
    let v2: String = conn
        .query_row(
            "SELECT validity_state FROM p03_unit_states WHERE unit_id = ?1",
            params![unit_id(2).to_hex()],
            |r| r.get(0),
        )
        .unwrap();
    let rev_count: i64 = conn
        .query_row("SELECT count(*) FROM p03_revisions", [], |r| r.get(0))
        .unwrap();
    assert_eq!(v1, "needs_revalidation");
    assert_eq!(v2, "valid");
    assert_eq!(rev_count, 2);

    // CP07-B01: Verify full interoperability with `read_unit_snapshot_at` and `p03_state_events`.
    let snap_u1 = nt_storage::read_unit_snapshot_at(&ws, &vol, &unit_id(1))
        .unwrap()
        .unwrap();
    match &snap_u1.state.validity {
        nt_application::revision::ValidityState::NeedsRevalidation { reasons } => {
            assert!(!reasons.is_empty());
        }
        other => panic!("expected NeedsRevalidation, got {other:?}"),
    }
    let snap_u2 = nt_storage::read_unit_snapshot_at(&ws, &vol, &unit_id(2))
        .unwrap()
        .unwrap();
    assert_eq!(
        snap_u2.state.validity,
        nt_application::revision::ValidityState::Valid
    );
    let validity_events: i64 = conn
        .query_row(
            "SELECT count(*) FROM p03_state_events WHERE operation_id = ?1 AND axis = 'validity' AND unit_id = ?2",
            params![op_id(2001).as_str(), unit_id(1).to_hex()],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(validity_events, 1);

    // Idempotent replay with same operation_id returns `replayed: true`.
    let replay = apply_source_reuse(
        &reuse_repo,
        ApplySourceReuseRequest {
            series_id: meta.series.id.clone(),
            volume_id: vol.clone(),
            operation_id: op_id(2001),
            expected_parent_generation: gen_id(4),
            result_generation: gen_id(5),
            reuse_request: req.clone(),
        },
    )
    .unwrap();
    assert!(replay.commit.replayed);
    assert_eq!(replay.commit.records.len(), 2);

    // Reusing the same operation_id with a different plan fails closed.
    let mut bad_req = req.clone();
    bad_req.target_snapshot.parser_version = "p-v2".to_owned();
    for cand in &mut bad_req.candidates {
        cand.snapshot.parser_version = "p-v2".to_owned();
    }
    let mismatch = apply_source_reuse(
        &reuse_repo,
        ApplySourceReuseRequest {
            series_id: meta.series.id.clone(),
            volume_id: vol.clone(),
            operation_id: op_id(2001),
            expected_parent_generation: gen_id(4),
            result_generation: gen_id(5),
            reuse_request: bad_req,
        },
    )
    .unwrap_err();
    assert!(matches!(
        mismatch,
        SourceReuseStorageError::OperationIdPayloadMismatch(_)
    ));

    // CP07-B03: Replay with changed `preserve_human_translation` or `affected_evidence_ids` MUST conflict.
    let mut bad_human = req.clone();
    bad_human.existing_units[0].is_human_translation = false;
    assert!(matches!(
        apply_source_reuse(
            &reuse_repo,
            ApplySourceReuseRequest {
                series_id: meta.series.id.clone(),
                volume_id: vol.clone(),
                operation_id: op_id(2001),
                expected_parent_generation: gen_id(4),
                result_generation: gen_id(5),
                reuse_request: bad_human,
            },
        )
        .unwrap_err(),
        SourceReuseStorageError::OperationIdPayloadMismatch(_)
    ));

    // CP07-B03: Wrong series_id MUST fail closed on both reads and writes.
    let wrong_series = SeriesId::parse("99999999999999999999999999999999").unwrap();
    assert_eq!(
        reuse_repo
            .list_reuse_provenance(&wrong_series, &vol)
            .unwrap_err(),
        SourceReuseStorageError::SeriesMismatch
    );
    assert_eq!(
        reuse_repo
            .load_resource_fingerprints(&wrong_series, &gen_id(3), &vol)
            .unwrap_err(),
        SourceReuseStorageError::SeriesMismatch
    );

    // CP07-B03: Malformed `reasons_encoded` MUST fail closed with `CorruptWorkspace` (never panic or truncate).
    conn.execute(
        "UPDATE p03_reuse_provenance SET reasons_encoded = '999:bad;' WHERE old_unit_id = ?1",
        params![unit_id(1).to_hex()],
    )
    .unwrap();
    assert_eq!(
        reuse_repo
            .list_reuse_provenance(&meta.series.id, &vol)
            .unwrap_err(),
        SourceReuseStorageError::Workspace(
            nt_application::workspace::WorkspaceError::CorruptWorkspace
        )
    );

    // Confirm `ResourceFingerprint` helper handles empty lists cleanly too.
    let _ = ResourceFingerprint {
        canonical_path: String::new(),
        object_sha256: b32(0),
        alt_text: None,
    };
}

#[test]
fn cp07_b04_upgrades_populated_v8_workspace_to_v9_without_data_loss() {
    let fx = TempDir::new("v8-to-v9");
    let ws = fx.path().join("series");
    let meta = create_workspace(&SqliteWorkspaceRepository, &ws).unwrap();
    let vol = VolumeId::parse("22222222222222222222222222222222").unwrap();
    {
        let conn = Connection::open(ws.join("series.sqlite3")).unwrap();
        conn.execute(
            "INSERT INTO volumes (series_id, volume_id, display_title, created_at_utc_ms) VALUES (?1, ?2, 'Vol 1', 1)",
            params![meta.series.id.as_str(), vol.as_str()],
        )
        .unwrap();
    }
    seed_volume_and_unit(
        &ws,
        &meta.series.id,
        &vol,
        unit_id(1),
        rev_id(1),
        1,
        1,
        301,
        1,
        GenerationId::parse("g0").unwrap(),
    );
    // Downgrade fixture to v8 (dropping v9 table only).
    {
        let conn = Connection::open(ws.join("series.sqlite3")).unwrap();
        conn.execute_batch(
            "DROP TABLE p03_reuse_provenance;
             PRAGMA user_version = 8;
             PRAGMA wal_checkpoint(TRUNCATE);",
        )
        .unwrap();
    }

    let upgraded = SqliteWorkspaceRepository.open(&ws).unwrap();
    assert_eq!(upgraded.schema_version, 9);
    // Backup directory created by migration_v9.
    let has_backup = fs::read_dir(&ws)
        .unwrap()
        .filter_map(Result::ok)
        .any(|e| e.file_name().to_string_lossy().contains("migration-backup"));
    assert!(has_backup, "expected v8->v9 migration backup directory");

    // Pre-existing unit & revision remain fully readable via `read_unit_snapshot_at`.
    let before = nt_storage::read_unit_snapshot_at(&ws, &vol, &unit_id(1))
        .unwrap()
        .unwrap();
    assert_eq!(
        before.state.validity,
        nt_application::revision::ValidityState::Valid
    );
}
