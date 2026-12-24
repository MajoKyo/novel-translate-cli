//! Version-nine additive schema for immutable source reuse/rebase provenance (`P03-T14` / `P03-D08`).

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

pub(super) const M009_SCHEMA: &str = r#"
CREATE TABLE p03_reuse_provenance (
    series_id TEXT NOT NULL,
    provenance_id TEXT NOT NULL CHECK (length(provenance_id) = 64 AND provenance_id NOT GLOB '*[^0-9a-f]*'),
    volume_id TEXT NOT NULL,
    operation_id TEXT NOT NULL
        CHECK (length(operation_id) = 32 AND operation_id NOT GLOB '*[^0-9a-f]*'),
    old_unit_id TEXT NOT NULL
        CHECK (length(old_unit_id) = 64 AND old_unit_id NOT GLOB '*[^0-9a-f]*'),
    old_revision_id TEXT NOT NULL
        CHECK (length(old_revision_id) = 32 AND old_revision_id NOT GLOB '*[^0-9a-f]*'),
    old_epub_sha256 BLOB NOT NULL
        CHECK (typeof(old_epub_sha256) = 'blob' AND length(old_epub_sha256) = 32),
    old_mapping_version BLOB NOT NULL
        CHECK (typeof(old_mapping_version) = 'blob' AND length(old_mapping_version) = 32),
    old_parser_version TEXT NOT NULL CHECK (length(trim(old_parser_version)) > 0),
    new_unit_id TEXT
        CHECK (new_unit_id IS NULL OR (length(new_unit_id) = 64 AND new_unit_id NOT GLOB '*[^0-9a-f]*')),
    new_epub_sha256 BLOB NOT NULL
        CHECK (typeof(new_epub_sha256) = 'blob' AND length(new_epub_sha256) = 32),
    new_mapping_version BLOB NOT NULL
        CHECK (typeof(new_mapping_version) = 'blob' AND length(new_mapping_version) = 32),
    new_parser_version TEXT NOT NULL CHECK (length(trim(new_parser_version)) > 0),
    decision TEXT NOT NULL CHECK (
        decision IN (
            'reused_whole',
            'kept_whole_needs_revalidation',
            'needs_review',
            'split_target_not_allowed'
        )
    ),
    reasons_encoded TEXT NOT NULL,
    old_block_ids_encoded TEXT NOT NULL,
    new_block_ids_encoded TEXT NOT NULL,
    affected_evidence_ids_encoded TEXT NOT NULL,
    preserve_human_translation INTEGER NOT NULL CHECK (preserve_human_translation IN (0, 1)),
    provenance_hash BLOB NOT NULL
        CHECK (typeof(provenance_hash) = 'blob' AND length(provenance_hash) = 32),
    created_generation_id TEXT NOT NULL CHECK (created_generation_id <> 'g0'),
    created_at_utc_ms INTEGER NOT NULL CHECK (created_at_utc_ms >= 0),
    PRIMARY KEY (series_id, provenance_id),
    UNIQUE (series_id, operation_id, old_unit_id),
    FOREIGN KEY (series_id)
        REFERENCES series(series_id) ON DELETE RESTRICT,
    FOREIGN KEY (series_id, volume_id)
        REFERENCES volumes(series_id, volume_id) ON DELETE RESTRICT,
    FOREIGN KEY (series_id, created_generation_id)
        REFERENCES generations(series_id, generation_id) ON DELETE RESTRICT,
    FOREIGN KEY (series_id, volume_id, old_unit_id)
        REFERENCES p03_translation_units(series_id, volume_id, unit_id) ON DELETE RESTRICT,
    FOREIGN KEY (series_id, volume_id, old_unit_id, old_revision_id)
        REFERENCES p03_revisions(series_id, volume_id, unit_id, revision_id) ON DELETE RESTRICT
);

CREATE INDEX p03_reuse_provenance_unit_idx
    ON p03_reuse_provenance(series_id, volume_id, old_unit_id);

CREATE INDEX p03_reuse_provenance_operation_idx
    ON p03_reuse_provenance(series_id, operation_id);
"#;

const M009_TABLES: [&str; 1] = ["p03_reuse_provenance"];

pub(crate) fn apply_m009(transaction: &Transaction<'_>) -> Result<(), WorkspaceError> {
    transaction
        .execute_batch(M009_SCHEMA)
        .map_err(map_sqlite_error)?;
    transaction
        .pragma_update(None, "user_version", 9_u32)
        .map_err(map_sqlite_error)
}

pub(crate) fn validate_m009(connection: &Connection) -> Result<(), WorkspaceError> {
    let expected = Connection::open_in_memory().map_err(map_sqlite_error)?;
    expected
        .execute_batch(
            "CREATE TABLE series (series_id TEXT PRIMARY KEY);
             CREATE TABLE volumes (series_id TEXT NOT NULL, volume_id TEXT NOT NULL, PRIMARY KEY (series_id, volume_id));
             CREATE TABLE generations (series_id TEXT NOT NULL, generation_id TEXT NOT NULL, PRIMARY KEY (series_id, generation_id));
             CREATE TABLE p03_translation_units (series_id TEXT NOT NULL, volume_id TEXT NOT NULL, unit_id TEXT NOT NULL, PRIMARY KEY (series_id, volume_id, unit_id));
             CREATE TABLE p03_revisions (series_id TEXT NOT NULL, volume_id TEXT NOT NULL, unit_id TEXT NOT NULL, revision_id TEXT NOT NULL, PRIMARY KEY (series_id, volume_id, unit_id, revision_id));",
        )
        .map_err(map_sqlite_error)?;
    expected
        .execute_batch(M009_SCHEMA)
        .map_err(map_sqlite_error)?;

    let expected_defs = read_m009_schema_sql(&expected)?;
    let actual_defs = read_m009_schema_sql(connection)?;
    for table_name in M009_TABLES {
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

fn read_m009_schema_sql(
    connection: &Connection,
) -> Result<BTreeMap<String, String>, WorkspaceError> {
    let mut statement = connection
        .prepare("SELECT name, sql FROM sqlite_schema WHERE type = 'table' AND name = 'p03_reuse_provenance'")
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

pub(crate) fn migrate_v8_to_v9(
    root: &Path,
    connection: &mut Connection,
) -> Result<(), WorkspaceError> {
    migrate_with_hook(root, connection, || Ok(()), || Ok(()))
}

#[cfg(test)]
pub(crate) fn migrate_v8_to_v9_with_hooks(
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
    if before.schema_version >= 9 {
        return Ok(());
    }
    if before.schema_version != 8 {
        return Err(WorkspaceError::UnsupportedFormat);
    }
    let backup_root = create_private_directory(root, "migration-backup")?;
    let backup_path = backup_root.join("series.sqlite3");
    super::create_migration_backup(&transaction, &backup_path)?;
    let backup = open_candidate(&backup_path)?;
    let saved = validate_database(&backup)?;
    ensure_same_workspace(&before, &saved)?;
    if saved.schema_version != 8 {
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
        apply_m009(&stage_tx)?;
        stage_tx.commit().map_err(map_sqlite_error)?;
        let validated = validate_database(&stage)?;
        ensure_same_workspace(&before, &validated)?;
        Ok::<_, WorkspaceError>(validated)
    })();
    fs::remove_dir_all(stage_root).map_err(map_io_error)?;
    let staged = staged?;
    after_staging()?;

    apply_m009(&transaction)?;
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
    fn interrupted_v8_to_v9_migration_rolls_back_and_retries_cleanly() {
        let base = std::env::temp_dir().join(format!(
            "nt-m009-hook-{}-{}",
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
                 PRAGMA user_version = 8;
                 PRAGMA wal_checkpoint(TRUNCATE);",
            )
            .unwrap();
        }
        let mut conn = Connection::open(root.join("series.sqlite3")).unwrap();
        let err = super::migrate_v8_to_v9_with_hooks(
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
