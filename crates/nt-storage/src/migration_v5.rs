//! Record stable short human-readable folder names (`vol-01`, `vol-02`, ...) per volume.

use std::fs;
use std::path::Path;

use nt_application::workspace::WorkspaceError;
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior};

use super::migration_v3::hash_file;
use super::migration_v4::{copy_backup_files, open_candidate};
use super::{create_private_directory, ensure_same_workspace};
use crate::FileImportSourceStore;
use crate::import::verify_import_integrity;
use crate::workspace::{map_io_error, map_sqlite_error, validate_database};

const M005_SCHEMA: &str = "
CREATE TABLE volume_folders (
    series_id TEXT NOT NULL,
    volume_id TEXT NOT NULL,
    folder_name TEXT NOT NULL
        CHECK (length(folder_name) BETWEEN 1 AND 64
               AND folder_name NOT GLOB '*[^a-z0-9_-]*'),
    PRIMARY KEY (series_id, volume_id),
    UNIQUE (series_id, folder_name),
    FOREIGN KEY (series_id, volume_id)
        REFERENCES volumes(series_id, volume_id) ON DELETE RESTRICT
);";

pub(crate) fn apply_m005(transaction: &Transaction<'_>) -> Result<(), WorkspaceError> {
    transaction
        .execute_batch(M005_SCHEMA)
        .map_err(map_sqlite_error)?;
    transaction
        .pragma_update(None, "user_version", 5)
        .map_err(map_sqlite_error)
}

pub(crate) fn validate_m005(connection: &Connection) -> Result<(), WorkspaceError> {
    let definition: Option<String> = connection
        .query_row(
            "SELECT sql FROM sqlite_schema WHERE type = 'table' AND name = 'volume_folders'",
            [],
            |row| row.get(0),
        )
        .optional()
        .map_err(map_sqlite_error)?;
    if definition.as_deref() != Some(M005_SCHEMA.trim().trim_end_matches(';')) {
        return Err(WorkspaceError::CorruptWorkspace);
    }
    let mut statement = connection
        .prepare("SELECT folder_name FROM volume_folders")
        .map_err(map_sqlite_error)?;
    let mut rows = statement.query([]).map_err(map_sqlite_error)?;
    while let Some(row) = rows.next().map_err(map_sqlite_error)? {
        let folder: String = row.get(0).map_err(map_sqlite_error)?;
        FileImportSourceStore::validate_folder_name(&folder)
            .map_err(|_| WorkspaceError::CorruptWorkspace)?;
    }
    Ok(())
}

pub(crate) fn migrate_v4_to_v5(
    root: &Path,
    connection: &mut Connection,
) -> Result<(), WorkspaceError> {
    let transaction = connection
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(map_sqlite_error)?;
    let before = validate_database(&transaction)?;
    if before.schema_version == 5 {
        return Ok(());
    }
    if before.schema_version != 4 {
        return Err(WorkspaceError::UnsupportedFormat);
    }
    let backup_root = create_private_directory(root, "migration-backup")?;
    let backup_path = backup_root.join("series.sqlite3");
    super::create_migration_backup(&transaction, &backup_path)?;
    let backup = open_candidate(&backup_path)?;
    let saved = validate_database(&backup)?;
    ensure_same_workspace(&before, &saved)?;
    if saved.schema_version != 4 {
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
        let transaction = stage
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(map_sqlite_error)?;
        apply_m005(&transaction)?;
        transaction.commit().map_err(map_sqlite_error)?;
        let validated = validate_database(&stage)?;
        ensure_same_workspace(&before, &validated)?;
        Ok::<_, WorkspaceError>(validated)
    })();
    fs::remove_dir_all(stage_root).map_err(map_io_error)?;
    let staged = staged?;

    apply_m005(&transaction)?;
    let ready = validate_database(&transaction)?;
    ensure_same_workspace(&staged, &ready)?;
    transaction.commit().map_err(map_sqlite_error)?;
    validate_database(connection).map(|_| ())
}
