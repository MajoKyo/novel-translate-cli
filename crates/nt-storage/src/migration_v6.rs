//! Version-six immutable schema for revision lineage, three-axis states, projections, and outbox.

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

pub(super) const M006_SCHEMA: &str = r#"
CREATE TABLE p03_translation_units (
    series_id TEXT NOT NULL,
    volume_id TEXT NOT NULL,
    unit_id TEXT NOT NULL
        CHECK (length(unit_id) = 64 AND unit_id NOT GLOB '*[^0-9a-f]*'),
    unit_kind TEXT NOT NULL CHECK (unit_kind IN ('chapter-title', 'body')),
    epub_sha256 BLOB NOT NULL
        CHECK (typeof(epub_sha256) = 'blob' AND length(epub_sha256) = 32),
    parser_version TEXT NOT NULL
        CHECK (length(parser_version) BETWEEN 1 AND 128),
    mapping_version BLOB NOT NULL
        CHECK (typeof(mapping_version) = 'blob' AND length(mapping_version) = 32),
    unit_ranges_sha256 BLOB NOT NULL
        CHECK (typeof(unit_ranges_sha256) = 'blob' AND length(unit_ranges_sha256) = 32),
    created_generation_id TEXT NOT NULL CHECK (created_generation_id <> 'g0'),
    created_at_utc_ms INTEGER NOT NULL CHECK (created_at_utc_ms >= 0),
    PRIMARY KEY (series_id, volume_id, unit_id),
    FOREIGN KEY (series_id, volume_id)
        REFERENCES volumes(series_id, volume_id) ON DELETE RESTRICT,
    FOREIGN KEY (series_id, created_generation_id)
        REFERENCES generations(series_id, generation_id) ON DELETE RESTRICT
);

CREATE TABLE p03_unit_source_ranges (
    series_id TEXT NOT NULL,
    volume_id TEXT NOT NULL,
    unit_id TEXT NOT NULL,
    ordinal INTEGER NOT NULL CHECK (ordinal >= 0),
    canonical_path TEXT NOT NULL CHECK (length(canonical_path) > 0),
    block_id TEXT NOT NULL
        CHECK (length(block_id) = 64 AND block_id NOT GLOB '*[^0-9a-f]*'),
    unit_start INTEGER NOT NULL CHECK (unit_start >= 0),
    unit_end INTEGER NOT NULL CHECK (unit_end > unit_start),
    PRIMARY KEY (series_id, volume_id, unit_id, ordinal),
    FOREIGN KEY (series_id, volume_id, unit_id)
        REFERENCES p03_translation_units(series_id, volume_id, unit_id) ON DELETE RESTRICT
);

CREATE TABLE p03_revisions (
    series_id TEXT NOT NULL,
    volume_id TEXT NOT NULL,
    revision_id TEXT NOT NULL
        CHECK (length(revision_id) = 32 AND revision_id NOT GLOB '*[^0-9a-f]*'),
    unit_id TEXT NOT NULL,
    parent_revision_id TEXT,
    generation_id TEXT NOT NULL CHECK (generation_id <> 'g0'),
    body_object_hash TEXT NOT NULL
        CHECK (length(body_object_hash) = 64 AND body_object_hash NOT GLOB '*[^0-9a-f]*'),
    body_byte_len INTEGER NOT NULL CHECK (body_byte_len BETWEEN 1 AND 16777216),
    author_kind TEXT NOT NULL CHECK (author_kind IN ('human', 'translator', 'system-sync')),
    author_label TEXT NOT NULL CHECK (length(author_label) BETWEEN 1 AND 128),
    reason TEXT NOT NULL CHECK (length(reason) BETWEEN 1 AND 512),
    quality_state TEXT NOT NULL
        CHECK (quality_state IN ('pending_review', 'approved', 'rejected', 'superseded')),
    quality_review_id TEXT,
    quality_detail TEXT,
    created_at_utc_ms INTEGER NOT NULL CHECK (created_at_utc_ms >= 0),
    PRIMARY KEY (series_id, volume_id, revision_id),
    UNIQUE (series_id, revision_id),
    UNIQUE (series_id, volume_id, unit_id, revision_id),
    FOREIGN KEY (series_id, volume_id, unit_id)
        REFERENCES p03_translation_units(series_id, volume_id, unit_id) ON DELETE RESTRICT,
    FOREIGN KEY (series_id, volume_id, unit_id, parent_revision_id)
        REFERENCES p03_revisions(series_id, volume_id, unit_id, revision_id) ON DELETE RESTRICT,
    FOREIGN KEY (series_id, generation_id, body_object_hash)
        REFERENCES generation_object_refs(series_id, generation_id, object_hash) ON DELETE RESTRICT
);

CREATE TABLE p03_unit_states (
    series_id TEXT NOT NULL,
    volume_id TEXT NOT NULL,
    unit_id TEXT NOT NULL,
    current_revision_id TEXT NOT NULL,
    generation_id TEXT NOT NULL CHECK (generation_id <> 'g0'),
    has_valid_coverage INTEGER NOT NULL CHECK (has_valid_coverage IN (0, 1)),
    quality_state TEXT NOT NULL
        CHECK (quality_state IN ('pending_review', 'approved', 'rejected', 'superseded')),
    quality_review_id TEXT,
    quality_detail TEXT,
    validity_state TEXT NOT NULL CHECK (validity_state IN ('valid', 'needs_revalidation')),
    validity_reasons TEXT,
    execution_state TEXT NOT NULL
        CHECK (execution_state IN ('idle', 'queued', 'running', 'paused', 'failed')),
    execution_task_id TEXT,
    execution_reason TEXT,
    updated_at_utc_ms INTEGER NOT NULL CHECK (updated_at_utc_ms >= 0),
    PRIMARY KEY (series_id, volume_id, unit_id),
    FOREIGN KEY (series_id, volume_id, unit_id, current_revision_id)
        REFERENCES p03_revisions(series_id, volume_id, unit_id, revision_id) ON DELETE RESTRICT,
    FOREIGN KEY (series_id, generation_id)
        REFERENCES generations(series_id, generation_id) ON DELETE RESTRICT
);

CREATE TABLE p03_state_events (
    series_id TEXT NOT NULL,
    operation_id TEXT NOT NULL
        CHECK (length(operation_id) = 32 AND operation_id NOT GLOB '*[^0-9a-f]*'),
    event_ordinal INTEGER NOT NULL CHECK (event_ordinal >= 0),
    volume_id TEXT NOT NULL,
    unit_id TEXT NOT NULL,
    revision_id TEXT NOT NULL,
    generation_id TEXT NOT NULL CHECK (generation_id <> 'g0'),
    axis TEXT NOT NULL CHECK (axis IN ('quality', 'validity', 'execution', 'revision')),
    from_state TEXT NOT NULL,
    to_state TEXT NOT NULL,
    detail TEXT NOT NULL,
    created_at_utc_ms INTEGER NOT NULL CHECK (created_at_utc_ms >= 0),
    PRIMARY KEY (series_id, operation_id, event_ordinal),
    FOREIGN KEY (series_id, operation_id)
        REFERENCES generation_operations(series_id, operation_id) ON DELETE RESTRICT,
    FOREIGN KEY (series_id, volume_id, unit_id, revision_id)
        REFERENCES p03_revisions(series_id, volume_id, unit_id, revision_id) ON DELETE RESTRICT
);

CREATE TABLE p03_projections (
    series_id TEXT NOT NULL,
    projection_id TEXT NOT NULL
        CHECK (length(projection_id) = 64 AND projection_id NOT GLOB '*[^0-9a-f]*'),
    volume_id TEXT NOT NULL,
    epub_sha256 BLOB NOT NULL
        CHECK (typeof(epub_sha256) = 'blob' AND length(epub_sha256) = 32),
    parser_version TEXT NOT NULL
        CHECK (length(parser_version) BETWEEN 1 AND 128),
    mapping_version BLOB NOT NULL
        CHECK (typeof(mapping_version) = 'blob' AND length(mapping_version) = 32),
    chapter_anchor TEXT NOT NULL CHECK (length(chapter_anchor) BETWEEN 1 AND 256),
    readonly_preamble_sha256 BLOB NOT NULL
        CHECK (typeof(readonly_preamble_sha256) = 'blob' AND length(readonly_preamble_sha256) = 32),
    target_relative_path TEXT NOT NULL CHECK (length(target_relative_path) BETWEEN 1 AND 512),
    generation_id TEXT NOT NULL CHECK (generation_id <> 'g0'),
    updated_at_utc_ms INTEGER NOT NULL CHECK (updated_at_utc_ms >= 0),
    PRIMARY KEY (series_id, projection_id),
    FOREIGN KEY (series_id, volume_id)
        REFERENCES volumes(series_id, volume_id) ON DELETE RESTRICT,
    FOREIGN KEY (series_id, generation_id)
        REFERENCES generations(series_id, generation_id) ON DELETE RESTRICT
);

CREATE TABLE p03_projection_units (
    series_id TEXT NOT NULL,
    projection_id TEXT NOT NULL,
    generation_id TEXT NOT NULL CHECK (generation_id <> 'g0'),
    ordinal INTEGER NOT NULL CHECK (ordinal >= 0),
    unit_id TEXT NOT NULL,
    volume_id TEXT NOT NULL,
    base_revision_id TEXT NOT NULL,
    rendered_unit_sha256 BLOB NOT NULL
        CHECK (typeof(rendered_unit_sha256) = 'blob' AND length(rendered_unit_sha256) = 32),
    PRIMARY KEY (series_id, projection_id, generation_id, ordinal),
    UNIQUE (series_id, projection_id, generation_id, unit_id),
    FOREIGN KEY (series_id, projection_id)
        REFERENCES p03_projections(series_id, projection_id) ON DELETE RESTRICT,
    FOREIGN KEY (series_id, volume_id, unit_id)
        REFERENCES p03_translation_units(series_id, volume_id, unit_id) ON DELETE RESTRICT,
    FOREIGN KEY (series_id, volume_id, unit_id, base_revision_id)
        REFERENCES p03_revisions(series_id, volume_id, unit_id, revision_id) ON DELETE RESTRICT
);

CREATE TABLE p03_markdown_outbox (
    series_id TEXT NOT NULL,
    job_id TEXT NOT NULL
        CHECK (length(job_id) = 32 AND job_id NOT GLOB '*[^0-9a-f]*'),
    operation_id TEXT NOT NULL,
    volume_id TEXT NOT NULL,
    generation_id TEXT NOT NULL CHECK (generation_id <> 'g0'),
    projection_id TEXT NOT NULL,
    target_relative_path TEXT NOT NULL CHECK (length(target_relative_path) BETWEEN 1 AND 512),
    target_content_sha256 BLOB NOT NULL
        CHECK (typeof(target_content_sha256) = 'blob' AND length(target_content_sha256) = 32),
    expected_previous_file_sha256 BLOB
        CHECK (expected_previous_file_sha256 IS NULL OR (typeof(expected_previous_file_sha256) = 'blob' AND length(expected_previous_file_sha256) = 32)),
    rendered_object_hash TEXT NOT NULL
        CHECK (length(rendered_object_hash) = 64 AND rendered_object_hash NOT GLOB '*[^0-9a-f]*'),
    rendered_byte_len INTEGER NOT NULL CHECK (rendered_byte_len > 0),
    status TEXT NOT NULL
        CHECK (status IN ('pending', 'completed', 'pending_io_retry', 'deferred_conflict', 'superseded')),
    last_error TEXT,
    updated_at_utc_ms INTEGER NOT NULL CHECK (updated_at_utc_ms >= 0),
    PRIMARY KEY (series_id, job_id),
    UNIQUE (series_id, operation_id),
    FOREIGN KEY (series_id, operation_id)
        REFERENCES generation_operations(series_id, operation_id) ON DELETE RESTRICT,
    FOREIGN KEY (series_id, projection_id)
        REFERENCES p03_projections(series_id, projection_id) ON DELETE RESTRICT,
    FOREIGN KEY (series_id, generation_id, rendered_object_hash)
        REFERENCES generation_object_refs(series_id, generation_id, object_hash) ON DELETE RESTRICT
);
"#;

const M006_TABLES: [&str; 8] = [
    "p03_translation_units",
    "p03_unit_source_ranges",
    "p03_revisions",
    "p03_unit_states",
    "p03_state_events",
    "p03_projections",
    "p03_projection_units",
    "p03_markdown_outbox",
];

pub(crate) fn apply_m006(transaction: &Transaction<'_>) -> Result<(), WorkspaceError> {
    transaction
        .execute_batch(M006_SCHEMA)
        .map_err(map_sqlite_error)?;
    transaction
        .pragma_update(None, "user_version", 6_u32)
        .map_err(map_sqlite_error)
}

pub(crate) fn validate_m006(connection: &Connection) -> Result<(), WorkspaceError> {
    let expected = Connection::open_in_memory().map_err(map_sqlite_error)?;
    expected
        .execute_batch(
            "CREATE TABLE series (series_id TEXT PRIMARY KEY);
             CREATE TABLE volumes (series_id TEXT, volume_id TEXT, PRIMARY KEY(series_id, volume_id));
             CREATE TABLE generations (series_id TEXT, generation_id TEXT, PRIMARY KEY(series_id, generation_id));
             CREATE TABLE generation_operations (series_id TEXT, operation_id TEXT, PRIMARY KEY(series_id, operation_id));
             CREATE TABLE generation_object_refs (series_id TEXT, generation_id TEXT, object_hash TEXT, PRIMARY KEY(series_id, generation_id, object_hash));",
        )
        .map_err(map_sqlite_error)?;
    expected
        .execute_batch(M006_SCHEMA)
        .map_err(map_sqlite_error)?;

    let expected_defs = read_schema_sql(&expected)?;
    let actual_defs = read_schema_sql(connection)?;
    for table_name in M006_TABLES {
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

fn read_schema_sql(connection: &Connection) -> Result<BTreeMap<String, String>, WorkspaceError> {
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

pub(crate) fn migrate_v5_to_v6(
    root: &Path,
    connection: &mut Connection,
) -> Result<(), WorkspaceError> {
    migrate_with_hook(root, connection, || Ok(()), || Ok(()))
}

#[cfg(test)]
pub(crate) fn migrate_v5_to_v6_with_hooks(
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
    if before.schema_version >= 6 {
        return Ok(());
    }
    if before.schema_version != 5 {
        return Err(WorkspaceError::UnsupportedFormat);
    }
    let backup_root = create_private_directory(root, "migration-backup")?;
    let backup_path = backup_root.join("series.sqlite3");
    super::create_migration_backup(&transaction, &backup_path)?;
    let backup = open_candidate(&backup_path)?;
    let saved = validate_database(&backup)?;
    ensure_same_workspace(&before, &saved)?;
    if saved.schema_version != 5 {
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
        apply_m006(&stage_tx)?;
        stage_tx.commit().map_err(map_sqlite_error)?;
        let validated = validate_database(&stage)?;
        ensure_same_workspace(&before, &validated)?;
        Ok::<_, WorkspaceError>(validated)
    })();
    fs::remove_dir_all(stage_root).map_err(map_io_error)?;
    let staged = staged?;
    after_staging()?;

    apply_m006(&transaction)?;
    after_ddl()?;
    let ready = validate_database(&transaction)?;
    ensure_same_workspace(&staged, &ready)?;
    transaction.commit().map_err(map_sqlite_error)?;
    validate_database(connection).map(|_| ())
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use nt_application::workspace::WorkspaceError;
    use rusqlite::Connection;

    use super::migrate_v5_to_v6_with_hooks;
    use crate::workspace::configure_connection;

    struct TestDir(PathBuf);
    impl TestDir {
        fn new() -> Self {
            static SEQ: AtomicUsize = AtomicUsize::new(0);
            let dir = std::env::temp_dir().join(format!(
                "nt-storage-m006-test-{}-{}",
                std::process::id(),
                SEQ.fetch_add(1, Ordering::Relaxed)
            ));
            std::fs::create_dir(&dir).unwrap();
            Self(dir)
        }
    }
    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn create_v5_workspace(root: &std::path::Path) -> Connection {
        let db_path = root.join("series.sqlite3");
        let mut conn = Connection::open(&db_path).unwrap();
        configure_connection(&conn).unwrap();
        conn.execute_batch("PRAGMA journal_mode = WAL;").unwrap();
        let tx = conn.transaction().unwrap();
        tx.execute_batch(crate::workspace::SCHEMA_V1).unwrap();
        crate::migration::apply_m002(&tx).unwrap();
        tx.execute(
            "INSERT INTO series(singleton, series_id, created_at_utc_ms) VALUES (1, '11111111111111111111111111111111', 7)",
            [],
        )
        .unwrap();
        tx.execute(
            "INSERT INTO generations(series_id, generation_id, parent_generation_id, created_at_utc_ms) VALUES ('11111111111111111111111111111111', 'g0', NULL, 7)",
            [],
        )
        .unwrap();
        tx.execute(
            "INSERT INTO current_generation(singleton, series_id, generation_id) VALUES (1, '11111111111111111111111111111111', 'g0')",
            [],
        )
        .unwrap();
        crate::migration::apply_m003(&tx).unwrap();
        crate::migration::apply_m004(&tx).unwrap();
        crate::migration::apply_m005(&tx).unwrap();
        tx.pragma_update(None, "application_id", crate::workspace::APPLICATION_ID)
            .unwrap();
        tx.pragma_update(None, "user_version", 5_u32).unwrap();
        tx.commit().unwrap();
        conn
    }

    #[test]
    fn migration_v5_to_v6_rolls_back_cleanly_on_ddl_hook_failure() {
        let temp = TestDir::new();
        let mut conn = create_v5_workspace(&temp.0);
        let err = migrate_v5_to_v6_with_hooks(
            &temp.0,
            &mut conn,
            || Ok(()),
            || Err(WorkspaceError::StorageFailure),
        )
        .unwrap_err();
        assert_eq!(err, WorkspaceError::StorageFailure);
        let version: i64 = conn
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .unwrap();
        assert_eq!(version, 5);
    }
}
