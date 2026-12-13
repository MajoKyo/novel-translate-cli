//! Atomic WAL snapshot reads, unit revision history, outbox queries, and RevisionRepository.

use std::io::Read;
use std::path::{Path, PathBuf};

use nt_application::object_store::ImmutableObjectStore;
use nt_application::revision::{
    OutboxFlushOutcome, OutboxJobSnapshot, OutboxJobStatus, RevisionCommitError,
    RevisionCommitOutcome, RevisionHistoryEntry, RevisionReadError, RevisionRepository,
    StateTransitionOutcome, StateTransitionWriteRequest, TranslationUnitSnapshot,
};
use nt_domain::chapter_map::BlockUnitRange;
use nt_domain::object::{ObjectHash, ObjectReference};
use nt_domain::revision::{
    AuthorKind, MAX_REVISION_BODY_BYTES, OutboxJobId, ProjectionId, RevisionAuthor, RevisionId,
    RevisionWriteRequest, SourceScopeAnchor, ThreeAxisState, TranslationUnitId,
    TranslationUnitKind, ValidityState,
};
use nt_domain::source_range::SourceBlockId;
use nt_domain::workspace::{GenerationId, OperationId, SeriesId, VolumeId};
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior};

use crate::FileObjectStore;
use crate::SqliteGenerationWriter;
use crate::outbox::flush_pending_outbox;
use crate::revision_codec::{
    decode_execution_columns, decode_invalidation_reasons, decode_quality_columns,
};
use crate::workspace::open_read_only_workspace;

/// Read-only generation-pinned snapshot reader for revisions, three-axis state, and outbox jobs.
pub struct SqliteRevisionReader {
    connection: Connection,
    series_id: SeriesId,
    root: PathBuf,
}

pub struct RevisionSnapshot<'connection> {
    transaction: Transaction<'connection>,
    series_id: SeriesId,
    generation_id: GenerationId,
    store: FileObjectStore,
}

impl SqliteRevisionReader {
    pub fn open(root: impl AsRef<Path>) -> Result<Self, RevisionReadError> {
        let root_path = root.as_ref().to_path_buf();
        let (connection, metadata) = open_read_only_workspace(&root_path)?;
        Ok(Self {
            connection,
            series_id: metadata.series.id,
            root: root_path,
        })
    }

    pub fn begin_snapshot(&mut self) -> Result<RevisionSnapshot<'_>, RevisionReadError> {
        let store = FileObjectStore::new(&self.root)?;
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Deferred)
            .map_err(|_| RevisionReadError::StorageFailure)?;
        // Querying current_generation immediately acquires the WAL read snapshot before sibling writes.
        let gen_raw: String = transaction
            .query_row(
                "SELECT generation_id FROM current_generation WHERE singleton = 1 AND series_id = ?1",
                [self.series_id.as_str()],
                |row| row.get(0),
            )
            .map_err(|_| RevisionReadError::CorruptWorkspace)?;
        let generation_id =
            GenerationId::parse(gen_raw).map_err(|_| RevisionReadError::CorruptWorkspace)?;
        Ok(RevisionSnapshot {
            transaction,
            series_id: self.series_id.clone(),
            generation_id,
            store,
        })
    }
}

impl RevisionSnapshot<'_> {
    pub fn generation_id(&self) -> &GenerationId {
        &self.generation_id
    }

    pub fn series_id(&self) -> &SeriesId {
        &self.series_id
    }

    pub(crate) fn transaction(&self) -> &Transaction<'_> {
        &self.transaction
    }

    pub(crate) fn store(&self) -> &FileObjectStore {
        &self.store
    }

    pub fn read_volume_units(
        &self,
        volume_id: &VolumeId,
    ) -> Result<Vec<TranslationUnitSnapshot>, RevisionReadError> {
        read_volume_units_tx(&self.transaction, &self.store, &self.series_id, volume_id)
    }

    pub fn read_unit_snapshot(
        &self,
        volume_id: &VolumeId,
        unit_id: &TranslationUnitId,
    ) -> Result<Option<TranslationUnitSnapshot>, RevisionReadError> {
        read_unit_snapshot_tx(
            &self.transaction,
            &self.store,
            &self.series_id,
            volume_id,
            unit_id,
        )
    }

    pub fn read_unit_history(
        &self,
        volume_id: &VolumeId,
        unit_id: &TranslationUnitId,
    ) -> Result<Vec<RevisionHistoryEntry>, RevisionReadError> {
        read_unit_history_inner(
            &self.transaction,
            &self.store,
            &self.series_id,
            volume_id,
            unit_id,
        )
    }

    pub fn read_outbox_jobs(&self) -> Result<Vec<OutboxJobSnapshot>, RevisionReadError> {
        read_outbox_jobs_tx(&self.transaction, &self.series_id)
    }

    pub fn finish(self) -> Result<(), RevisionReadError> {
        self.transaction
            .commit()
            .map_err(|_| RevisionReadError::StorageFailure)
    }
}

pub struct SqliteRevisionRepository {
    root: PathBuf,
    writer: SqliteGenerationWriter,
}

impl SqliteRevisionRepository {
    pub fn open(root: impl AsRef<Path>) -> Result<Self, RevisionCommitError> {
        let root_path = root.as_ref().to_path_buf();
        let writer = SqliteGenerationWriter::open(&root_path)?;
        Ok(Self {
            root: root_path,
            writer,
        })
    }

    pub(crate) fn root(&self) -> &Path {
        &self.root
    }

    pub fn writer(&self) -> &SqliteGenerationWriter {
        &self.writer
    }

    pub fn flush_pending_outbox_with_hooks(
        &self,
        before_write: &mut dyn FnMut(&OutboxJobSnapshot) -> std::io::Result<()>,
        after_file_write: &mut dyn FnMut(&OutboxJobSnapshot) -> Result<(), RevisionCommitError>,
    ) -> Result<Vec<OutboxFlushOutcome>, RevisionCommitError> {
        crate::outbox::flush_pending_outbox_with_hooks(
            &self.root,
            &self.writer,
            before_write,
            after_file_write,
        )
    }

    pub fn reconcile_unknown_revision(
        &self,
        operation_id: &OperationId,
        request: &RevisionWriteRequest,
    ) -> Result<RevisionCommitOutcome, RevisionCommitError> {
        self.writer
            .reconcile_revision_request(operation_id, request)
    }
}

impl RevisionRepository for SqliteRevisionRepository {
    fn save_revision(
        &self,
        request: RevisionWriteRequest,
        body_utf8: &str,
    ) -> Result<RevisionCommitOutcome, RevisionCommitError> {
        self.writer.commit_revision(request, body_utf8)
    }

    fn transition_unit_state(
        &self,
        request: StateTransitionWriteRequest,
    ) -> Result<StateTransitionOutcome, RevisionCommitError> {
        self.writer.commit_state_transition(request)
    }

    fn reconcile_revision(
        &self,
        operation_id: &OperationId,
    ) -> Result<Option<RevisionCommitOutcome>, RevisionReadError> {
        reconcile_revision_by_operation(&self.root, operation_id)
    }

    fn flush_pending_outbox(&self) -> Result<Vec<OutboxFlushOutcome>, RevisionCommitError> {
        flush_pending_outbox(&self.root, &self.writer)
    }

    fn read_unit_snapshot(
        &self,
        volume_id: &VolumeId,
        unit_id: &TranslationUnitId,
    ) -> Result<Option<TranslationUnitSnapshot>, RevisionReadError> {
        read_unit_snapshot_at(&self.root, volume_id, unit_id)
    }

    fn read_unit_history(
        &self,
        volume_id: &VolumeId,
        unit_id: &TranslationUnitId,
    ) -> Result<Vec<RevisionHistoryEntry>, RevisionReadError> {
        read_unit_history_at(&self.root, volume_id, unit_id)
    }

    fn read_outbox_jobs(&self) -> Result<Vec<OutboxJobSnapshot>, RevisionReadError> {
        read_all_outbox_jobs(&self.root)
    }
}

pub(crate) fn read_outbox_job_row(
    connection: &Connection,
    series_id: &SeriesId,
    job_id: &OutboxJobId,
) -> Result<Option<OutboxJobSnapshot>, RevisionReadError> {
    #[allow(clippy::type_complexity)]
    let row: Option<(
        String,
        String,
        String,
        String,
        Vec<u8>,
        Option<Vec<u8>>,
        String,
        Option<String>,
        i64,
    )> = connection
        .query_row(
            "SELECT operation_id, projection_id, generation_id, target_relative_path, \
                    target_content_sha256, expected_previous_file_sha256, status, last_error, updated_at_utc_ms \
             FROM p03_markdown_outbox WHERE series_id = ?1 AND job_id = ?2",
            (series_id.as_str(), job_id.as_str()),
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                    row.get(6)?,
                    row.get(7)?,
                    row.get(8)?,
                ))
            },
        )
        .optional()
        .map_err(|_| RevisionReadError::StorageFailure)?;

    let Some((
        op_raw,
        proj_raw,
        gen_raw,
        target_relative_path,
        target_sha_raw,
        prev_sha_raw,
        status_raw,
        last_error,
        updated_at_utc_ms,
    )) = row
    else {
        return Ok(None);
    };

    let target_content_sha256: [u8; 32] = target_sha_raw
        .try_into()
        .map_err(|_| RevisionReadError::CorruptWorkspace)?;
    let expected_previous_file_sha256 = match prev_sha_raw {
        Some(bytes) => {
            let arr: [u8; 32] = bytes
                .try_into()
                .map_err(|_| RevisionReadError::CorruptWorkspace)?;
            Some(arr)
        }
        None => None,
    };

    Ok(Some(OutboxJobSnapshot {
        job_id: job_id.clone(),
        operation_id: OperationId::parse(op_raw)
            .map_err(|_| RevisionReadError::CorruptWorkspace)?,
        projection_id: ProjectionId::parse(&proj_raw)
            .map_err(|_| RevisionReadError::CorruptWorkspace)?,
        generation_id: GenerationId::parse(gen_raw)
            .map_err(|_| RevisionReadError::CorruptWorkspace)?,
        target_relative_path,
        target_content_sha256,
        expected_previous_file_sha256,
        status: OutboxJobStatus::parse(&status_raw).ok_or(RevisionReadError::CorruptWorkspace)?,
        last_error,
        updated_at_utc_ms,
    }))
}

pub fn read_unit_snapshot_at(
    root: &Path,
    volume_id: &VolumeId,
    unit_id: &TranslationUnitId,
) -> Result<Option<TranslationUnitSnapshot>, RevisionReadError> {
    let mut reader = SqliteRevisionReader::open(root)?;
    let snap = reader.begin_snapshot()?;
    let value = snap.read_unit_snapshot(volume_id, unit_id)?;
    snap.finish()?;
    Ok(value)
}

fn read_volume_units_tx(
    connection: &Connection,
    store: &FileObjectStore,
    series_id: &SeriesId,
    volume_id: &VolumeId,
) -> Result<Vec<TranslationUnitSnapshot>, RevisionReadError> {
    let mut stmt = connection
        .prepare(
            "SELECT unit_id FROM p03_translation_units \
             WHERE series_id = ?1 AND volume_id = ?2 ORDER BY rowid ASC",
        )
        .map_err(|_| RevisionReadError::StorageFailure)?;
    let rows = stmt
        .query_map((series_id.as_str(), volume_id.as_str()), |row| {
            row.get::<_, String>(0)
        })
        .map_err(|_| RevisionReadError::StorageFailure)?;
    let mut units = Vec::new();
    for row in rows {
        let raw = row.map_err(|_| RevisionReadError::StorageFailure)?;
        let unit_id =
            TranslationUnitId::parse(&raw).map_err(|_| RevisionReadError::CorruptWorkspace)?;
        if let Some(snapshot) =
            read_unit_snapshot_tx(connection, store, series_id, volume_id, &unit_id)?
        {
            units.push(snapshot);
        }
    }
    Ok(units)
}

pub(crate) fn read_unit_snapshot_tx(
    connection: &Connection,
    store: &FileObjectStore,
    series_id: &SeriesId,
    volume_id: &VolumeId,
    unit_id: &TranslationUnitId,
) -> Result<Option<TranslationUnitSnapshot>, RevisionReadError> {
    let unit_id_hex = unit_id.to_hex();

    let unit_meta: Option<(String, Vec<u8>, String, Vec<u8>)> = connection
        .query_row(
            "SELECT unit_kind, epub_sha256, parser_version, mapping_version \
             FROM p03_translation_units WHERE series_id = ?1 AND volume_id = ?2 AND unit_id = ?3",
            (series_id.as_str(), volume_id.as_str(), &unit_id_hex),
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .optional()
        .map_err(|_| RevisionReadError::StorageFailure)?;
    let Some((kind_raw, epub_raw, parser_version, mapping_raw)) = unit_meta else {
        return Ok(None);
    };

    let kind =
        TranslationUnitKind::parse(&kind_raw).map_err(|_| RevisionReadError::CorruptWorkspace)?;
    let epub_sha256: [u8; 32] = epub_raw
        .try_into()
        .map_err(|_| RevisionReadError::CorruptWorkspace)?;
    let mapping_version: [u8; 32] = mapping_raw
        .try_into()
        .map_err(|_| RevisionReadError::CorruptWorkspace)?;

    let mut ranges_stmt = connection
        .prepare(
            "SELECT canonical_path, block_id, unit_start, unit_end \
             FROM p03_unit_source_ranges \
             WHERE series_id = ?1 AND volume_id = ?2 AND unit_id = ?3 \
             ORDER BY ordinal ASC",
        )
        .map_err(|_| RevisionReadError::StorageFailure)?;
    let range_rows = ranges_stmt
        .query_map(
            (series_id.as_str(), volume_id.as_str(), &unit_id_hex),
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, i64>(2)?,
                    row.get::<_, i64>(3)?,
                ))
            },
        )
        .map_err(|_| RevisionReadError::StorageFailure)?;
    let mut unit_ranges = Vec::new();
    for row in range_rows {
        let (canonical_path, block_hex, start, end) =
            row.map_err(|_| RevisionReadError::StorageFailure)?;
        let hash =
            ObjectHash::parse(&block_hex).map_err(|_| RevisionReadError::CorruptWorkspace)?;
        unit_ranges.push(BlockUnitRange {
            canonical_path,
            block_id: SourceBlockId::from_bytes(*hash.as_bytes()),
            start: u32::try_from(start).map_err(|_| RevisionReadError::CorruptWorkspace)?,
            end: u32::try_from(end).map_err(|_| RevisionReadError::CorruptWorkspace)?,
        });
    }

    #[allow(clippy::type_complexity)]
    let state_row: (
        String,
        i64,
        String,
        Option<String>,
        Option<String>,
        String,
        Option<String>,
        String,
        Option<String>,
        Option<String>,
    ) = connection
        .query_row(
            "SELECT current_revision_id, has_valid_coverage, \
                    quality_state, quality_review_id, quality_detail, \
                    validity_state, validity_reasons, \
                    execution_state, execution_task_id, execution_reason \
             FROM p03_unit_states WHERE series_id = ?1 AND volume_id = ?2 AND unit_id = ?3",
            (series_id.as_str(), volume_id.as_str(), &unit_id_hex),
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                    row.get(6)?,
                    row.get(7)?,
                    row.get(8)?,
                    row.get(9)?,
                ))
            },
        )
        .map_err(|_| RevisionReadError::CorruptWorkspace)?;

    let current_revision =
        RevisionId::parse(state_row.0).map_err(|_| RevisionReadError::CorruptWorkspace)?;
    let quality =
        decode_quality_columns(&state_row.2, state_row.3.as_deref(), state_row.4.as_deref())?;
    let validity = match state_row.5.as_str() {
        "valid" => ValidityState::Valid,
        "needs_revalidation" => ValidityState::NeedsRevalidation {
            reasons: decode_invalidation_reasons(state_row.6.as_deref().unwrap_or(""))?,
        },
        _ => return Err(RevisionReadError::CorruptWorkspace),
    };
    let execution =
        decode_execution_columns(&state_row.7, state_row.8.as_deref(), state_row.9.as_deref())?;

    let history = read_unit_history_inner(connection, store, series_id, volume_id, unit_id)?;
    let current = history
        .into_iter()
        .find(|entry| entry.revision_id == current_revision)
        .ok_or(RevisionReadError::CorruptWorkspace)?;

    Ok(Some(TranslationUnitSnapshot {
        unit_id: *unit_id,
        kind,
        scope: SourceScopeAnchor {
            series_id: series_id.clone(),
            volume_id: volume_id.clone(),
            epub_sha256,
            parser_version,
            mapping_version,
        },
        unit_ranges,
        current,
        state: ThreeAxisState {
            current_revision,
            quality,
            validity,
            execution,
            has_valid_coverage: state_row.1 != 0,
        },
    }))
}

struct RawRevisionRow {
    rev_raw: String,
    parent_raw: Option<String>,
    gen_raw: String,
    hash_raw: String,
    byte_len: i64,
    author_kind_raw: String,
    author_label: String,
    reason: String,
    q_state: String,
    q_rev: Option<String>,
    q_detail: Option<String>,
    created_at_utc_ms: i64,
}

pub(crate) fn read_revision_entry_tx(
    connection: &Connection,
    store: &FileObjectStore,
    series_id: &SeriesId,
    volume_id: &VolumeId,
    revision_id: &RevisionId,
) -> Result<RevisionHistoryEntry, RevisionReadError> {
    let row = connection
        .query_row(
            "SELECT revision_id, parent_revision_id, generation_id, body_object_hash, body_byte_len, \
                    author_kind, author_label, reason, quality_state, quality_review_id, quality_detail, created_at_utc_ms \
             FROM p03_revisions \
             WHERE series_id = ?1 AND volume_id = ?2 AND revision_id = ?3",
            (series_id.as_str(), volume_id.as_str(), revision_id.as_str()),
            |row| {
                Ok(RawRevisionRow {
                    rev_raw: row.get(0)?,
                    parent_raw: row.get(1)?,
                    gen_raw: row.get(2)?,
                    hash_raw: row.get(3)?,
                    byte_len: row.get(4)?,
                    author_kind_raw: row.get(5)?,
                    author_label: row.get(6)?,
                    reason: row.get(7)?,
                    q_state: row.get(8)?,
                    q_rev: row.get(9)?,
                    q_detail: row.get(10)?,
                    created_at_utc_ms: row.get(11)?,
                })
            },
        )
        .optional()
        .map_err(|_| RevisionReadError::StorageFailure)?
        .ok_or(RevisionReadError::CorruptWorkspace)?;
    decode_revision_history_row(store, row)
}

fn decode_revision_history_row(
    store: &FileObjectStore,
    row: RawRevisionRow,
) -> Result<RevisionHistoryEntry, RevisionReadError> {
    let RawRevisionRow {
        rev_raw,
        parent_raw,
        gen_raw,
        hash_raw,
        byte_len,
        author_kind_raw,
        author_label,
        reason,
        q_state,
        q_rev,
        q_detail,
        created_at_utc_ms,
    } = row;
    if byte_len <= 0 || byte_len as usize > MAX_REVISION_BODY_BYTES {
        return Err(RevisionReadError::CorruptWorkspace);
    }
    let hash = ObjectHash::parse(&hash_raw).map_err(|_| RevisionReadError::CorruptWorkspace)?;
    let mut reader = store.open_verified(hash)?;
    let mut bytes = Vec::with_capacity(byte_len as usize);
    reader
        .read_to_end(&mut bytes)
        .map_err(|_| RevisionReadError::StorageFailure)?;
    if u64::try_from(bytes.len()).ok() != Some(byte_len as u64) {
        return Err(RevisionReadError::CorruptWorkspace);
    }
    let body_utf8 = String::from_utf8(bytes).map_err(|_| RevisionReadError::CorruptWorkspace)?;

    Ok(RevisionHistoryEntry {
        revision_id: RevisionId::parse(rev_raw).map_err(|_| RevisionReadError::CorruptWorkspace)?,
        parent_revision_id: parent_raw
            .map(RevisionId::parse)
            .transpose()
            .map_err(|_| RevisionReadError::CorruptWorkspace)?,
        generation_id: GenerationId::parse(gen_raw)
            .map_err(|_| RevisionReadError::CorruptWorkspace)?,
        body_object: ObjectReference {
            hash,
            byte_len: byte_len as u64,
        },
        body_utf8,
        author: RevisionAuthor {
            kind: AuthorKind::parse(&author_kind_raw)
                .map_err(|_| RevisionReadError::CorruptWorkspace)?,
            label: author_label,
        },
        reason,
        quality_state: decode_quality_columns(&q_state, q_rev.as_deref(), q_detail.as_deref())?,
        created_at_utc_ms,
    })
}

pub fn read_unit_history_at(
    root: &Path,
    volume_id: &VolumeId,
    unit_id: &TranslationUnitId,
) -> Result<Vec<RevisionHistoryEntry>, RevisionReadError> {
    let mut reader = SqliteRevisionReader::open(root)?;
    let snap = reader.begin_snapshot()?;
    let value = snap.read_unit_history(volume_id, unit_id)?;
    snap.finish()?;
    Ok(value)
}

fn read_unit_history_inner(
    connection: &Connection,
    store: &FileObjectStore,
    series_id: &SeriesId,
    volume_id: &VolumeId,
    unit_id: &TranslationUnitId,
) -> Result<Vec<RevisionHistoryEntry>, RevisionReadError> {
    let mut stmt = connection
        .prepare(
            "SELECT revision_id, parent_revision_id, generation_id, body_object_hash, body_byte_len, \
                    author_kind, author_label, reason, quality_state, quality_review_id, quality_detail, created_at_utc_ms \
             FROM p03_revisions \
             WHERE series_id = ?1 AND volume_id = ?2 AND unit_id = ?3 \
             ORDER BY rowid ASC",
        )
        .map_err(|_| RevisionReadError::StorageFailure)?;
    let rows = stmt
        .query_map(
            (series_id.as_str(), volume_id.as_str(), unit_id.to_hex()),
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, Option<String>>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, i64>(4)?,
                    row.get::<_, String>(5)?,
                    row.get::<_, String>(6)?,
                    row.get::<_, String>(7)?,
                    row.get::<_, String>(8)?,
                    row.get::<_, Option<String>>(9)?,
                    row.get::<_, Option<String>>(10)?,
                    row.get::<_, i64>(11)?,
                ))
            },
        )
        .map_err(|_| RevisionReadError::StorageFailure)?;

    let mut history = Vec::new();
    for row in rows {
        let (
            rev_raw,
            parent_raw,
            gen_raw,
            hash_raw,
            byte_len_raw,
            author_kind_raw,
            author_label,
            reason,
            q_state,
            q_rev,
            q_detail,
            created_at_utc_ms,
        ) = row.map_err(|_| RevisionReadError::StorageFailure)?;

        let byte_len =
            u64::try_from(byte_len_raw).map_err(|_| RevisionReadError::CorruptWorkspace)?;
        if byte_len == 0 || byte_len > MAX_REVISION_BODY_BYTES as u64 {
            return Err(RevisionReadError::CorruptWorkspace);
        }
        let hash = ObjectHash::parse(&hash_raw).map_err(|_| RevisionReadError::CorruptWorkspace)?;
        let mut reader = store.open_verified(hash)?;
        let mut bytes = Vec::with_capacity(byte_len as usize);
        reader
            .read_to_end(&mut bytes)
            .map_err(|_| RevisionReadError::StorageFailure)?;
        if u64::try_from(bytes.len()).ok() != Some(byte_len) {
            return Err(RevisionReadError::CorruptWorkspace);
        }
        let body_utf8 =
            String::from_utf8(bytes).map_err(|_| RevisionReadError::CorruptWorkspace)?;

        history.push(RevisionHistoryEntry {
            revision_id: RevisionId::parse(rev_raw)
                .map_err(|_| RevisionReadError::CorruptWorkspace)?,
            parent_revision_id: parent_raw
                .map(RevisionId::parse)
                .transpose()
                .map_err(|_| RevisionReadError::CorruptWorkspace)?,
            generation_id: GenerationId::parse(gen_raw)
                .map_err(|_| RevisionReadError::CorruptWorkspace)?,
            body_object: ObjectReference { hash, byte_len },
            body_utf8,
            author: RevisionAuthor {
                kind: AuthorKind::parse(&author_kind_raw)
                    .map_err(|_| RevisionReadError::CorruptWorkspace)?,
                label: author_label,
            },
            reason,
            quality_state: decode_quality_columns(&q_state, q_rev.as_deref(), q_detail.as_deref())?,
            created_at_utc_ms,
        });
    }
    Ok(history)
}

pub(crate) fn read_all_outbox_jobs(
    root: &Path,
) -> Result<Vec<OutboxJobSnapshot>, RevisionReadError> {
    let mut reader = SqliteRevisionReader::open(root)?;
    let snap = reader.begin_snapshot()?;
    let jobs = snap.read_outbox_jobs()?;
    snap.finish()?;
    Ok(jobs)
}

fn read_outbox_jobs_tx(
    connection: &Connection,
    series_id: &SeriesId,
) -> Result<Vec<OutboxJobSnapshot>, RevisionReadError> {
    let mut stmt = connection
        .prepare("SELECT job_id FROM p03_markdown_outbox WHERE series_id = ?1 ORDER BY rowid ASC")
        .map_err(|_| RevisionReadError::StorageFailure)?;
    let job_ids = stmt
        .query_map([series_id.as_str()], |row| row.get::<_, String>(0))
        .map_err(|_| RevisionReadError::StorageFailure)?;
    let mut jobs = Vec::new();
    for raw in job_ids {
        let raw = raw.map_err(|_| RevisionReadError::StorageFailure)?;
        let job_id = OutboxJobId::parse(raw).map_err(|_| RevisionReadError::CorruptWorkspace)?;
        if let Some(row) = read_outbox_job_row(connection, series_id, &job_id)? {
            jobs.push(row);
        }
    }
    Ok(jobs)
}

pub(crate) fn reconcile_revision_by_operation(
    root: &Path,
    operation_id: &OperationId,
) -> Result<Option<RevisionCommitOutcome>, RevisionReadError> {
    let (mut connection, metadata) = open_read_only_workspace(root)?;
    let tx = connection
        .transaction_with_behavior(TransactionBehavior::Deferred)
        .map_err(|_| RevisionReadError::StorageFailure)?;
    let series_id = &metadata.series.id;
    let row: Option<(String, String, String)> = tx
        .query_row(
            "SELECT generation_id, revision_id, unit_id \
             FROM p03_revisions \
             WHERE series_id = ?1 AND generation_id = ( \
                 SELECT result_generation_id FROM generation_operations \
                 WHERE series_id = ?1 AND operation_id = ?2 \
             )",
            (series_id.as_str(), operation_id.as_str()),
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()
        .map_err(|_| RevisionReadError::StorageFailure)?;
    let Some((gen_raw, rev_raw, unit_raw)) = row else {
        return Ok(None);
    };
    let outbox = crate::revision_writer::read_outbox_by_operation(&tx, series_id, operation_id)
        .map_err(|_| RevisionReadError::CorruptWorkspace)?;
    tx.commit().map_err(|_| RevisionReadError::StorageFailure)?;
    Ok(Some(RevisionCommitOutcome {
        generation: nt_domain::workspace::GenerationCommitResult {
            generation_id: GenerationId::parse(gen_raw)
                .map_err(|_| RevisionReadError::CorruptWorkspace)?,
            replayed: true,
        },
        revision_id: RevisionId::parse(rev_raw).map_err(|_| RevisionReadError::CorruptWorkspace)?,
        unit_id: TranslationUnitId::parse(&unit_raw)
            .map_err(|_| RevisionReadError::CorruptWorkspace)?,
        outbox,
    }))
}
