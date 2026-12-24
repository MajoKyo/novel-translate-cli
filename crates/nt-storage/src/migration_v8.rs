//! Version-eight immutable schema for candidate aggregation, version history, and
//! durable approval intents (`P03-T08`, `P03-T09`, `P03-T10` / `P03-D06`, `P03-D07`, `DB-16`).

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use nt_application::workspace::WorkspaceError;
use rusqlite::{Connection, Transaction, TransactionBehavior};

use super::migration_v3::hash_file;
use super::migration_v4::{copy_backup_files, open_candidate};
use super::{create_private_directory, ensure_same_workspace};
use crate::import::verify_import_integrity;
use crate::workspace::{map_io_error, map_sqlite_error, validate_database};

pub(super) const M008_SCHEMA: &str = r#"
CREATE TABLE p03_candidates (
    series_id TEXT NOT NULL,
    candidate_id TEXT NOT NULL CHECK (length(candidate_id) BETWEEN 1 AND 128),
    version INTEGER NOT NULL CHECK (version >= 1),
    category TEXT NOT NULL CHECK (category IN ('style', 'character', 'term', 'place', 'addressing', 'exception')),
    lookup_term TEXT NOT NULL CHECK (length(trim(lookup_term)) > 0),
    meaning_key TEXT,
    entity_id TEXT,
    scope_kind TEXT NOT NULL CHECK (scope_kind IN ('whole_series', 'explicit')),
    scope_value TEXT,
    proposed_title TEXT NOT NULL,
    choices_encoded TEXT NOT NULL,
    selected_option_id TEXT,
    rationale TEXT NOT NULL,
    status TEXT NOT NULL CHECK (status IN ('pending', 'needs_clarification', 'promoted', 'rejected')),
    clarification_reason TEXT,
    payload_template_encoded TEXT,
    created_at_utc_ms INTEGER NOT NULL CHECK (created_at_utc_ms >= 0),
    updated_at_utc_ms INTEGER NOT NULL CHECK (updated_at_utc_ms >= 0),
    PRIMARY KEY (series_id, candidate_id),
    FOREIGN KEY (series_id)
        REFERENCES series(series_id) ON DELETE RESTRICT
);

CREATE TABLE p03_candidate_occurrences (
    series_id TEXT NOT NULL,
    occurrence_key TEXT NOT NULL CHECK (length(occurrence_key) BETWEEN 1 AND 128),
    candidate_id TEXT NOT NULL,
    source_kind TEXT NOT NULL CHECK (source_kind IN ('context_prep', 'translation', 'review', 'research')),
    evidence_id TEXT NOT NULL CHECK (length(trim(evidence_id)) > 0),
    volume_id TEXT NOT NULL,
    unit_id TEXT NOT NULL
        CHECK (length(unit_id) = 64 AND unit_id NOT GLOB '*[^0-9a-f]*'),
    revision_id TEXT,
    chapter_anchor TEXT NOT NULL CHECK (length(trim(chapter_anchor)) > 0),
    scene_milestone TEXT,
    canonical_path TEXT NOT NULL CHECK (length(trim(canonical_path)) > 0),
    block_id BLOB NOT NULL CHECK (typeof(block_id) = 'blob' AND length(block_id) = 32),
    unit_start INTEGER NOT NULL CHECK (unit_start >= 0),
    unit_end INTEGER NOT NULL CHECK (unit_end > unit_start),
    epub_sha256 BLOB NOT NULL CHECK (typeof(epub_sha256) = 'blob' AND length(epub_sha256) = 32),
    parser_version TEXT NOT NULL CHECK (length(trim(parser_version)) > 0),
    mapping_version BLOB NOT NULL CHECK (typeof(mapping_version) = 'blob' AND length(mapping_version) = 32),
    quote_utf8 TEXT NOT NULL,
    rationale TEXT NOT NULL,
    created_at_utc_ms INTEGER NOT NULL CHECK (created_at_utc_ms >= 0),
    PRIMARY KEY (series_id, candidate_id, occurrence_key),
    FOREIGN KEY (series_id, candidate_id)
        REFERENCES p03_candidates(series_id, candidate_id) ON DELETE RESTRICT
);

CREATE INDEX p03_candidate_occurrences_candidate_idx
    ON p03_candidate_occurrences(series_id, candidate_id);

CREATE TABLE p03_candidate_versions (
    series_id TEXT NOT NULL,
    candidate_id TEXT NOT NULL,
    version INTEGER NOT NULL CHECK (version >= 1),
    meaning_key TEXT,
    entity_id TEXT,
    scope_kind TEXT NOT NULL CHECK (scope_kind IN ('whole_series', 'explicit')),
    scope_value TEXT,
    selected_option_id TEXT,
    status TEXT NOT NULL CHECK (status IN ('pending', 'needs_clarification', 'promoted', 'rejected')),
    change_reason TEXT NOT NULL,
    recorded_at_utc_ms INTEGER NOT NULL CHECK (recorded_at_utc_ms >= 0),
    PRIMARY KEY (series_id, candidate_id, version),
    FOREIGN KEY (series_id, candidate_id)
        REFERENCES p03_candidates(series_id, candidate_id) ON DELETE RESTRICT
);

CREATE TABLE p03_approval_intents (
    series_id TEXT NOT NULL,
    operation_id TEXT NOT NULL
        CHECK (length(operation_id) = 32 AND operation_id NOT GLOB '*[^0-9a-f]*'),
    request_fingerprint BLOB NOT NULL CHECK (typeof(request_fingerprint) = 'blob' AND length(request_fingerprint) = 32),
    target_relative_path TEXT NOT NULL CHECK (length(target_relative_path) BETWEEN 1 AND 512),
    base_file_sha256 BLOB CHECK (base_file_sha256 IS NULL OR (typeof(base_file_sha256) = 'blob' AND length(base_file_sha256) = 32)),
    target_file_sha256 BLOB NOT NULL CHECK (typeof(target_file_sha256) = 'blob' AND length(target_file_sha256) = 32),
    reconciled_target_sha256 BLOB CHECK (reconciled_target_sha256 IS NULL OR (typeof(reconciled_target_sha256) = 'blob' AND length(reconciled_target_sha256) = 32)),
    backup_sha256 BLOB CHECK (backup_sha256 IS NULL OR (typeof(backup_sha256) = 'blob' AND length(backup_sha256) = 32)),
    backup_relative_path TEXT,
    expected_parent_generation TEXT NOT NULL,
    result_generation TEXT NOT NULL,
    activated_generation_id TEXT,
    approved_by TEXT NOT NULL CHECK (length(trim(approved_by)) > 0),
    status TEXT NOT NULL CHECK (status IN ('pending_sync', 'conflict_needs_review', 'activated')),
    items_encoded TEXT NOT NULL,
    last_detail TEXT,
    created_at_utc_ms INTEGER NOT NULL CHECK (created_at_utc_ms >= 0),
    updated_at_utc_ms INTEGER NOT NULL CHECK (updated_at_utc_ms >= 0),
    PRIMARY KEY (series_id, operation_id),
    FOREIGN KEY (series_id)
        REFERENCES series(series_id) ON DELETE RESTRICT
);

CREATE INDEX p03_approval_intents_status_idx
    ON p03_approval_intents(series_id, status);
"#;

const M008_TABLES: [&str; 4] = [
    "p03_candidates",
    "p03_candidate_occurrences",
    "p03_candidate_versions",
    "p03_approval_intents",
];

pub(crate) fn apply_m008(transaction: &Transaction<'_>) -> Result<(), WorkspaceError> {
    transaction
        .execute_batch(M008_SCHEMA)
        .map_err(map_sqlite_error)?;
    transaction
        .pragma_update(None, "user_version", 8_u32)
        .map_err(map_sqlite_error)
}

pub(crate) fn validate_m008(connection: &Connection) -> Result<(), WorkspaceError> {
    let expected = Connection::open_in_memory().map_err(map_sqlite_error)?;
    expected
        .execute_batch("CREATE TABLE series (series_id TEXT PRIMARY KEY);")
        .map_err(map_sqlite_error)?;
    expected
        .execute_batch(M008_SCHEMA)
        .map_err(map_sqlite_error)?;

    let expected_defs = read_m008_schema_sql(&expected)?;
    let actual_defs = read_m008_schema_sql(connection)?;
    for table_name in M008_TABLES {
        let Some(expected_sql) = expected_defs.get(table_name) else {
            return Err(WorkspaceError::StorageFailure);
        };
        let actual_normalized = actual_defs.get(table_name).map(|s| s.replace('"', ""));
        if actual_normalized.as_deref() != Some(expected_sql.as_str()) {
            return Err(WorkspaceError::CorruptWorkspace);
        }
    }
    Ok(())
}

fn read_m008_schema_sql(
    connection: &Connection,
) -> Result<BTreeMap<String, String>, WorkspaceError> {
    let mut statement = connection
        .prepare("SELECT name, sql FROM sqlite_schema WHERE type = 'table' AND name LIKE 'p03_%'")
        .map_err(map_sqlite_error)?;
    let rows = statement
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })
        .map_err(map_sqlite_error)?;
    let mut map = BTreeMap::new();
    for row in rows {
        let (name, sql) = row.map_err(map_sqlite_error)?;
        map.insert(name, sql);
    }
    Ok(map)
}

pub(crate) fn migrate_v7_to_v8(
    root: &Path,
    connection: &mut Connection,
) -> Result<(), WorkspaceError> {
    migrate_with_hook(root, connection, || Ok(()), || Ok(()))
}

#[cfg(test)]
pub(crate) fn migrate_v7_to_v8_with_hooks(
    root: &Path,
    connection: &mut Connection,
    after_staging: impl FnOnce() -> Result<(), WorkspaceError>,
    after_ddl: impl FnOnce() -> Result<(), WorkspaceError>,
) -> Result<(), WorkspaceError> {
    migrate_with_hook(root, connection, after_staging, after_ddl)
}

fn migrate_with_hook(
    root: &Path,
    connection: &mut Connection,
    after_staging: impl FnOnce() -> Result<(), WorkspaceError>,
    after_ddl: impl FnOnce() -> Result<(), WorkspaceError>,
) -> Result<(), WorkspaceError> {
    let transaction = connection
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(map_sqlite_error)?;
    let before = validate_database(&transaction)?;
    if before.schema_version >= 8 {
        return Ok(());
    }
    if before.schema_version != 7 {
        return Err(WorkspaceError::UnsupportedFormat);
    }
    let backup_root = create_private_directory(root, "migration-backup")?;
    let backup_path = backup_root.join("series.sqlite3");
    super::create_migration_backup(&transaction, &backup_path)?;
    let backup = open_candidate(&backup_path)?;
    let saved = validate_database(&backup)?;
    ensure_same_workspace(&before, &saved)?;
    if saved.schema_version != 7 {
        return Err(WorkspaceError::Busy);
    }
    let _pins = copy_backup_files(root, &backup_root, &backup)?;
    verify_import_integrity(&backup_root, &backup, &saved.series.id)?;
    drop(backup);

    let stage_root = create_private_directory(root, "migration-stage")?;
    let stage_path = stage_root.join("series.sqlite3");
    let staged = (|| {
        fs::copy(&backup_path, &stage_path).map_err(map_io_error)?;
        if hash_file(&backup_path)? != hash_file(&stage_path)? {
            return Err(WorkspaceError::CorruptWorkspace);
        }
        let mut stage = open_candidate(&stage_path)?;
        let stage_tx = stage
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(map_sqlite_error)?;
        apply_m008(&stage_tx)?;
        stage_tx.commit().map_err(map_sqlite_error)?;
        let validated = validate_database(&stage)?;
        ensure_same_workspace(&before, &validated)?;
        Ok::<_, WorkspaceError>(validated)
    })();
    fs::remove_dir_all(stage_root).map_err(map_io_error)?;
    let staged = staged?;
    after_staging()?;

    apply_m008(&transaction)?;
    after_ddl()?;
    let ready = validate_database(&transaction)?;
    ensure_same_workspace(&staged, &ready)?;
    transaction.commit().map_err(map_sqlite_error)?;
    validate_database(connection).map(|_| ())
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use nt_application::workspace::{WorkspaceError, WorkspaceRepository, create_workspace};
    use rusqlite::Connection;

    use crate::SqliteWorkspaceRepository;

    static NEXT: AtomicUsize = AtomicUsize::new(0);

    #[test]
    fn interrupted_v7_to_v8_migration_rolls_back_and_retries_cleanly() {
        let base = std::env::temp_dir().join(format!(
            "nt-m008-hook-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&base).unwrap();
        let root = base.join("series");
        create_workspace(&SqliteWorkspaceRepository, &root).unwrap();
        {
            let conn = Connection::open(root.join("series.sqlite3")).unwrap();
            conn.execute_batch(
                "DROP TABLE p03_reuse_provenance;
                 DROP TABLE p03_approval_intents;
                 DROP TABLE p03_candidate_versions;
                 DROP TABLE p03_candidate_occurrences;
                 DROP TABLE p03_candidates;
                 PRAGMA user_version = 7;
                 PRAGMA wal_checkpoint(TRUNCATE);",
            )
            .unwrap();
        }
        let mut conn = Connection::open(root.join("series.sqlite3")).unwrap();
        let err = super::migrate_v7_to_v8_with_hooks(
            &root,
            &mut conn,
            || Ok(()),
            || Err(WorkspaceError::Busy),
        )
        .unwrap_err();
        assert_eq!(err, WorkspaceError::Busy);
        drop(conn);

        let reopened = SqliteWorkspaceRepository.open(&root).unwrap();
        assert_eq!(reopened.schema_version, 9);
        let _ = fs::remove_dir_all(&base);
    }
}
