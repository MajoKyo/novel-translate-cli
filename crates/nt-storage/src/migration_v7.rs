//! Version-seven immutable schema for dependency graph, occurrence index, and two-tier Skills (P03-T04 / P03-T05).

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

pub(super) const M007_SCHEMA: &str = r#"
CREATE TABLE p03_dependency_edges (
    series_id TEXT NOT NULL,
    edge_id TEXT NOT NULL CHECK (length(edge_id) BETWEEN 1 AND 128),
    generation_id TEXT NOT NULL CHECK (generation_id <> 'g0'),
    edge_kind TEXT NOT NULL CHECK (
        edge_kind IN (
            'unit_uses_context',
            'unit_uses_source',
            'chapter_depends_on_unit',
            'chapter_depends_on_context',
            'rule_derived_from',
            'batch_covers_unit'
        )
    ),
    from_kind TEXT NOT NULL CHECK (
        from_kind IN (
            'unit',
            'chapter_review',
            'source_scope',
            'rule',
            'shared_source',
            'addressing_pair',
            'batch_context'
        )
    ),
    from_id TEXT NOT NULL CHECK (length(from_id) BETWEEN 1 AND 512),
    to_kind TEXT NOT NULL CHECK (
        to_kind IN (
            'unit',
            'chapter_review',
            'source_scope',
            'rule',
            'shared_source',
            'addressing_pair',
            'batch_context'
        )
    ),
    to_id TEXT NOT NULL CHECK (length(to_id) BETWEEN 1 AND 512),
    provided_in_context INTEGER NOT NULL CHECK (provided_in_context IN (0, 1)),
    model_reported_used INTEGER NOT NULL CHECK (model_reported_used IN (0, 1)),
    unit_scope_encoded TEXT,
    detail TEXT NOT NULL,
    created_at_utc_ms INTEGER NOT NULL CHECK (created_at_utc_ms >= 0),
    PRIMARY KEY (series_id, edge_id),
    UNIQUE (series_id, edge_kind, from_id, to_id),
    CHECK (
        (edge_kind = 'unit_uses_context' AND from_kind = 'unit' AND to_kind IN ('rule', 'shared_source', 'addressing_pair', 'batch_context') AND provided_in_context = 1)
        OR (edge_kind = 'unit_uses_source' AND from_kind = 'unit' AND to_kind = 'source_scope')
        OR (edge_kind = 'chapter_depends_on_unit' AND from_kind = 'chapter_review' AND to_kind = 'unit')
        OR (edge_kind = 'chapter_depends_on_context' AND from_kind = 'chapter_review' AND to_kind IN ('rule', 'shared_source', 'addressing_pair', 'batch_context') AND provided_in_context = 1)
        OR (edge_kind = 'rule_derived_from' AND from_kind IN ('rule', 'addressing_pair') AND to_kind IN ('rule', 'shared_source'))
        OR (edge_kind = 'batch_covers_unit' AND from_kind = 'batch_context' AND to_kind = 'unit')
    ),
    FOREIGN KEY (series_id)
        REFERENCES series(series_id) ON DELETE RESTRICT,
    FOREIGN KEY (series_id, generation_id)
        REFERENCES generations(series_id, generation_id) ON DELETE RESTRICT
);

CREATE INDEX p03_dependency_edges_to_idx
    ON p03_dependency_edges(series_id, to_kind, to_id);

CREATE TABLE p03_occurrences (
    series_id TEXT NOT NULL,
    occurrence_id TEXT NOT NULL CHECK (length(occurrence_id) BETWEEN 1 AND 128),
    volume_id TEXT NOT NULL,
    generation_id TEXT NOT NULL CHECK (generation_id <> 'g0'),
    unit_id TEXT NOT NULL
        CHECK (length(unit_id) = 64 AND unit_id NOT GLOB '*[^0-9a-f]*'),
    revision_id TEXT,
    chapter_anchor TEXT NOT NULL CHECK (length(chapter_anchor) BETWEEN 1 AND 128),
    scene_milestone TEXT,
    lookup_key TEXT NOT NULL CHECK (length(trim(lookup_key)) > 0),
    canonical_path TEXT NOT NULL CHECK (length(canonical_path) > 0),
    block_id TEXT NOT NULL
        CHECK (length(block_id) = 64 AND block_id NOT GLOB '*[^0-9a-f]*'),
    unit_start INTEGER NOT NULL CHECK (unit_start >= 0),
    unit_end INTEGER NOT NULL CHECK (unit_end > unit_start),
    epub_sha256 BLOB NOT NULL
        CHECK (typeof(epub_sha256) = 'blob' AND length(epub_sha256) = 32),
    parser_version TEXT NOT NULL CHECK (length(parser_version) BETWEEN 1 AND 128),
    mapping_version BLOB NOT NULL
        CHECK (typeof(mapping_version) = 'blob' AND length(mapping_version) = 32),
    rule_id TEXT,
    entity_id TEXT,
    created_at_utc_ms INTEGER NOT NULL CHECK (created_at_utc_ms >= 0),
    PRIMARY KEY (series_id, occurrence_id),
    FOREIGN KEY (series_id, volume_id, unit_id)
        REFERENCES p03_translation_units(series_id, volume_id, unit_id) ON DELETE RESTRICT,
    FOREIGN KEY (series_id, generation_id)
        REFERENCES generations(series_id, generation_id) ON DELETE RESTRICT
);

CREATE INDEX p03_occurrences_lookup_idx
    ON p03_occurrences(series_id, lookup_key);

CREATE TABLE p03_shared_skill_selections (
    series_id TEXT NOT NULL,
    source_id TEXT NOT NULL CHECK (length(source_id) BETWEEN 1 AND 128),
    canonical_path TEXT NOT NULL CHECK (length(canonical_path) > 0),
    role TEXT NOT NULL CHECK (role IN ('guideline', 'lookup', 'example', 'critique', 'style', 'formatting', 'reference')),
    stages_encoded TEXT NOT NULL CHECK (length(stages_encoded) > 0),
    enabled INTEGER NOT NULL CHECK (enabled IN (0, 1)),
    pinned_sha256 BLOB NOT NULL
        CHECK (typeof(pinned_sha256) = 'blob' AND length(pinned_sha256) = 32),
    config_version INTEGER NOT NULL CHECK (config_version >= 1),
    generation_id TEXT NOT NULL CHECK (generation_id <> 'g0'),
    updated_at_utc_ms INTEGER NOT NULL CHECK (updated_at_utc_ms >= 0),
    PRIMARY KEY (series_id, source_id),
    FOREIGN KEY (series_id)
        REFERENCES series(series_id) ON DELETE RESTRICT,
    FOREIGN KEY (series_id, generation_id)
        REFERENCES generations(series_id, generation_id) ON DELETE RESTRICT
);

CREATE TABLE p03_local_skill_documents (
    series_id TEXT NOT NULL,
    relative_path TEXT NOT NULL CHECK (length(relative_path) BETWEEN 1 AND 512),
    format_version INTEGER NOT NULL CHECK (format_version = 1),
    series_title TEXT NOT NULL CHECK (length(series_title) BETWEEN 1 AND 256),
    content_sha256 BLOB NOT NULL
        CHECK (typeof(content_sha256) = 'blob' AND length(content_sha256) = 32),
    generation_id TEXT NOT NULL CHECK (generation_id <> 'g0'),
    updated_at_utc_ms INTEGER NOT NULL CHECK (updated_at_utc_ms >= 0),
    PRIMARY KEY (series_id, relative_path),
    FOREIGN KEY (series_id)
        REFERENCES series(series_id) ON DELETE RESTRICT,
    FOREIGN KEY (series_id, generation_id)
        REFERENCES generations(series_id, generation_id) ON DELETE RESTRICT
);

CREATE TABLE p03_local_skill_entries (
    series_id TEXT NOT NULL,
    entry_id TEXT NOT NULL CHECK (length(entry_id) BETWEEN 1 AND 128),
    version INTEGER NOT NULL CHECK (version >= 1),
    section_kind TEXT NOT NULL CHECK (section_kind IN ('style', 'characters', 'terms', 'places', 'addressing', 'exceptions')),
    title TEXT NOT NULL CHECK (length(title) > 0),
    scope_kind TEXT NOT NULL CHECK (scope_kind IN ('whole_series', 'explicit')),
    scope_value TEXT,
    payload_encoded TEXT NOT NULL,
    notes TEXT,
    source_line INTEGER NOT NULL CHECK (source_line >= 1),
    approved_by TEXT NOT NULL CHECK (length(trim(approved_by)) > 0),
    active INTEGER NOT NULL CHECK (active IN (0, 1)),
    generation_id TEXT NOT NULL CHECK (generation_id <> 'g0'),
    updated_at_utc_ms INTEGER NOT NULL CHECK (updated_at_utc_ms >= 0),
    PRIMARY KEY (series_id, entry_id),
    FOREIGN KEY (series_id)
        REFERENCES series(series_id) ON DELETE RESTRICT,
    FOREIGN KEY (series_id, generation_id)
        REFERENCES generations(series_id, generation_id) ON DELETE RESTRICT
);

CREATE TABLE p03_local_skill_history (
    series_id TEXT NOT NULL,
    entry_id TEXT NOT NULL,
    version INTEGER NOT NULL CHECK (version >= 1),
    operation_id TEXT NOT NULL
        CHECK (length(operation_id) = 32 AND operation_id NOT GLOB '*[^0-9a-f]*'),
    action TEXT NOT NULL CHECK (action IN ('created', 'updated', 'reused', 'disabled')),
    summary TEXT NOT NULL,
    approved_by TEXT NOT NULL CHECK (length(trim(approved_by)) > 0),
    created_at_utc_ms INTEGER NOT NULL CHECK (created_at_utc_ms >= 0),
    PRIMARY KEY (series_id, entry_id, version),
    FOREIGN KEY (series_id, operation_id)
        REFERENCES generation_operations(series_id, operation_id) ON DELETE RESTRICT
);
"#;

const M007_TABLES: [&str; 6] = [
    "p03_dependency_edges",
    "p03_occurrences",
    "p03_shared_skill_selections",
    "p03_local_skill_documents",
    "p03_local_skill_entries",
    "p03_local_skill_history",
];

pub(crate) fn apply_m007(transaction: &Transaction<'_>) -> Result<(), WorkspaceError> {
    transaction
        .execute_batch(M007_SCHEMA)
        .map_err(map_sqlite_error)?;
    transaction
        .pragma_update(None, "user_version", 7_u32)
        .map_err(map_sqlite_error)
}

pub(crate) fn validate_m007(connection: &Connection) -> Result<(), WorkspaceError> {
    let expected = Connection::open_in_memory().map_err(map_sqlite_error)?;
    expected
        .execute_batch(
            "CREATE TABLE series (series_id TEXT PRIMARY KEY);
             CREATE TABLE volumes (series_id TEXT, volume_id TEXT, PRIMARY KEY(series_id, volume_id));
             CREATE TABLE generations (series_id TEXT, generation_id TEXT, PRIMARY KEY(series_id, generation_id));
             CREATE TABLE generation_operations (series_id TEXT, operation_id TEXT, PRIMARY KEY(series_id, operation_id));
             CREATE TABLE p03_translation_units (series_id TEXT, volume_id TEXT, unit_id TEXT, PRIMARY KEY(series_id, volume_id, unit_id));",
        )
        .map_err(map_sqlite_error)?;
    expected
        .execute_batch(M007_SCHEMA)
        .map_err(map_sqlite_error)?;

    let expected_defs = read_m007_schema_sql(&expected)?;
    let actual_defs = read_m007_schema_sql(connection)?;
    for table_name in M007_TABLES {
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

fn read_m007_schema_sql(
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

pub(crate) fn migrate_v6_to_v7(
    root: &Path,
    connection: &mut Connection,
) -> Result<(), WorkspaceError> {
    migrate_with_hook(root, connection, || Ok(()), || Ok(()))
}

#[cfg(test)]
pub(crate) fn migrate_v6_to_v7_with_hooks(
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
    if before.schema_version >= 7 {
        return Ok(());
    }
    if before.schema_version != 6 {
        return Err(WorkspaceError::UnsupportedFormat);
    }
    let backup_root = create_private_directory(root, "migration-backup")?;
    let backup_path = backup_root.join("series.sqlite3");
    super::create_migration_backup(&transaction, &backup_path)?;
    let backup = open_candidate(&backup_path)?;
    let saved = validate_database(&backup)?;
    ensure_same_workspace(&before, &saved)?;
    if saved.schema_version != 6 {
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
        apply_m007(&stage_tx)?;
        stage_tx.commit().map_err(map_sqlite_error)?;
        let validated = validate_database(&stage)?;
        ensure_same_workspace(&before, &validated)?;
        Ok::<_, WorkspaceError>(validated)
    })();
    fs::remove_dir_all(stage_root).map_err(map_io_error)?;
    let staged = staged?;
    after_staging()?;

    apply_m007(&transaction)?;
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
    fn interrupted_v6_to_v7_migration_rolls_back_and_retries_cleanly() {
        let base = std::env::temp_dir().join(format!(
            "nt-m007-hook-{}-{}",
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
                 DROP TABLE p03_local_skill_history;
                 DROP TABLE p03_local_skill_entries;
                 DROP TABLE p03_local_skill_documents;
                 DROP TABLE p03_shared_skill_selections;
                 DROP TABLE p03_occurrences;
                 DROP TABLE p03_dependency_edges;
                 PRAGMA user_version = 6;
                 PRAGMA wal_checkpoint(TRUNCATE);",
            )
            .unwrap();
        }
        let mut conn = Connection::open(root.join("series.sqlite3")).unwrap();
        let err = super::migrate_v6_to_v7_with_hooks(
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
