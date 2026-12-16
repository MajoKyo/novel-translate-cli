//! SQLite persistence for P03-T04 dependency edges, occurrence index, and validity invalidations.

use std::path::{Path, PathBuf};

use nt_application::dependency::{
    DependencyEdge, DependencyEdgeKind, DependencyNode, DependencyNodeKind, DependencyRepository,
    DependencyStorageError, DependencyWriteRequest, InvalidationCommitOutcome,
    InvalidationCommitRequest, InvalidationReason, InvalidationTarget, OccurrenceRecord, RuleScope,
    ScopeIdentifier,
};
use nt_application::object_store::ImmutableObjectStore;
use nt_domain::chapter_map::BlockUnitRange;
use nt_domain::object::ObjectHash;
use nt_domain::revision::{
    InvalidationReason as UnitValidityReason, RevisionId, SourceScopeAnchor, TranslationUnitId,
};
use nt_domain::source_range::SourceBlockId;
use nt_domain::workspace::{GenerationCommitError, GenerationCommitResult, SeriesId, VolumeId};
use rusqlite::{Connection, OptionalExtension, Transaction};
use sha2::{Digest, Sha256};

use crate::SqliteGenerationWriter;
use crate::generation::{hash_field, map_commit_sqlite_error, run_cas_generation_tx};
use crate::revision_codec::{
    decode_fields, decode_invalidation_reasons, encode_fields, encode_invalidation_reasons,
};
use crate::workspace::open_read_only_workspace;

const DEP_WRITE_DOMAIN: &[u8] = b"nt-p03-dep-write-v1";
const DEP_INVALIDATE_DOMAIN: &[u8] = b"nt-p03-dep-invalidate-v1";

#[derive(Clone, Debug)]
pub struct SqliteDependencyRepository {
    root: PathBuf,
    series_id: SeriesId,
}

impl SqliteDependencyRepository {
    pub fn open(root: impl AsRef<Path>) -> Result<Self, DependencyStorageError> {
        let root = root.as_ref().to_path_buf();
        let (conn, meta) =
            open_read_only_workspace(&root).map_err(DependencyStorageError::Workspace)?;
        drop(conn);
        if meta.schema_version < 7 {
            return Err(DependencyStorageError::StorageFailure(
                "workspace schema < 7 chưa sẵn sàng cho dependency store".to_owned(),
            ));
        }
        Ok(Self {
            root,
            series_id: meta.series.id,
        })
    }

    pub fn series_id(&self) -> &SeriesId {
        &self.series_id
    }
}

impl DependencyRepository for SqliteDependencyRepository {
    fn record_dependencies(
        &self,
        series_id: &SeriesId,
        request: DependencyWriteRequest,
    ) -> Result<GenerationCommitResult, DependencyStorageError> {
        if series_id != &self.series_id {
            return Err(DependencyStorageError::Validation(
                nt_domain::dependency::DependencyValidationError::CrossSeriesEdge {
                    expected: self.series_id.as_str().to_owned(),
                    found: series_id.as_str().to_owned(),
                },
            ));
        }
        for edge in &request.edges {
            edge.validate(series_id)?;
        }
        for occ in &request.occurrences {
            occ.validate(series_id)?;
        }
        let writer = SqliteGenerationWriter::open(&self.root)?;
        writer.commit_dependencies(request)
    }

    fn list_edges(
        &self,
        series_id: &SeriesId,
    ) -> Result<Vec<DependencyEdge>, DependencyStorageError> {
        if series_id != &self.series_id {
            return Ok(Vec::new());
        }
        let (conn, _meta) =
            open_read_only_workspace(&self.root).map_err(DependencyStorageError::Workspace)?;
        let tx = conn
            .unchecked_transaction()
            .map_err(|e| DependencyStorageError::GenerationCommit(map_commit_sqlite_error(e)))?;
        read_edges_tx(&tx, series_id)
    }

    fn list_occurrences(
        &self,
        series_id: &SeriesId,
    ) -> Result<Vec<OccurrenceRecord>, DependencyStorageError> {
        if series_id != &self.series_id {
            return Ok(Vec::new());
        }
        let (conn, _meta) =
            open_read_only_workspace(&self.root).map_err(DependencyStorageError::Workspace)?;
        let tx = conn
            .unchecked_transaction()
            .map_err(|e| DependencyStorageError::GenerationCommit(map_commit_sqlite_error(e)))?;
        read_occurrences_tx(&tx, series_id)
    }

    fn commit_invalidation(
        &self,
        series_id: &SeriesId,
        request: InvalidationCommitRequest,
    ) -> Result<InvalidationCommitOutcome, DependencyStorageError> {
        if series_id != &self.series_id {
            return Err(DependencyStorageError::Validation(
                nt_domain::dependency::DependencyValidationError::CrossSeriesEdge {
                    expected: self.series_id.as_str().to_owned(),
                    found: series_id.as_str().to_owned(),
                },
            ));
        }
        let writer = SqliteGenerationWriter::open(&self.root)?;
        writer.commit_invalidation(request)
    }
}

pub(crate) fn fingerprint_dependency_write(
    series_id: &SeriesId,
    request: &DependencyWriteRequest,
) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hash_field(&mut hasher, DEP_WRITE_DOMAIN);
    hash_field(&mut hasher, series_id.as_str().as_bytes());
    hash_field(&mut hasher, request.operation_id.as_str().as_bytes());
    hash_field(
        &mut hasher,
        request.expected_parent_generation.as_str().as_bytes(),
    );
    hash_field(&mut hasher, request.result_generation.as_str().as_bytes());
    hasher.update((request.edges.len() as u64).to_be_bytes());
    for edge in &request.edges {
        hash_field(&mut hasher, edge.edge_id.as_str().as_bytes());
        hash_field(&mut hasher, edge.kind.as_str().as_bytes());
        hash_field(&mut hasher, encode_node(&edge.from).as_bytes());
        hash_field(&mut hasher, encode_node(&edge.to).as_bytes());
        hasher.update([
            u8::from(edge.provided_in_context),
            u8::from(edge.model_reported_used),
        ]);
        match &edge.unit_scope {
            Some(scope) => {
                hasher.update([1]);
                hash_field(&mut hasher, encode_scope(scope).as_bytes());
            }
            None => hasher.update([0]),
        }
        hash_field(&mut hasher, edge.detail.as_bytes());
    }
    hasher.update((request.occurrences.len() as u64).to_be_bytes());
    for occ in &request.occurrences {
        hash_field(&mut hasher, occ.occurrence_id.as_str().as_bytes());
        hash_field(&mut hasher, occ.volume_id.as_str().as_bytes());
        hash_field(&mut hasher, occ.unit_id.to_hex().as_bytes());
        match &occ.revision_id {
            Some(rev) => {
                hasher.update([1]);
                hash_field(&mut hasher, rev.as_str().as_bytes());
            }
            None => hasher.update([0]),
        }
        hash_field(&mut hasher, occ.chapter_anchor.as_str().as_bytes());
        match &occ.scene_milestone {
            Some(sc) => {
                hasher.update([1]);
                hash_field(&mut hasher, sc.as_str().as_bytes());
            }
            None => hasher.update([0]),
        }
        hash_field(&mut hasher, occ.lookup_key.as_bytes());
        hash_field(&mut hasher, occ.source_range.canonical_path.as_bytes());
        hash_field(&mut hasher, occ.source_range.block_id.as_bytes());
        hasher.update(occ.source_range.start.to_be_bytes());
        hasher.update(occ.source_range.end.to_be_bytes());
        hash_field(&mut hasher, &occ.source_scope.epub_sha256);
        hash_field(&mut hasher, occ.source_scope.parser_version.as_bytes());
        hash_field(&mut hasher, &occ.source_scope.mapping_version);
        match &occ.rule_id {
            Some(rid) => {
                hasher.update([1]);
                hash_field(&mut hasher, rid.as_str().as_bytes());
            }
            None => hasher.update([0]),
        }
        match &occ.entity_id {
            Some(eid) => {
                hasher.update([1]);
                hash_field(&mut hasher, eid.as_str().as_bytes());
            }
            None => hasher.update([0]),
        }
    }
    hasher.finalize().into()
}

pub(crate) fn fingerprint_invalidation(
    series_id: &SeriesId,
    request: &InvalidationCommitRequest,
) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hash_field(&mut hasher, DEP_INVALIDATE_DOMAIN);
    hash_field(&mut hasher, series_id.as_str().as_bytes());
    hash_field(&mut hasher, request.operation_id.as_str().as_bytes());
    hash_field(
        &mut hasher,
        request.expected_parent_generation.as_str().as_bytes(),
    );
    hash_field(&mut hasher, request.result_generation.as_str().as_bytes());
    hasher.update((request.report.affected.len() as u64).to_be_bytes());
    for (target, reasons) in &request.report.affected {
        match target {
            InvalidationTarget::Unit { volume_id, unit_id } => {
                hash_field(&mut hasher, b"unit");
                hash_field(&mut hasher, volume_id.as_str().as_bytes());
                hash_field(&mut hasher, unit_id.to_hex().as_bytes());
            }
            InvalidationTarget::ChapterReview {
                volume_id,
                chapter_anchor,
                review_id,
            } => {
                hash_field(&mut hasher, b"chapter");
                hash_field(&mut hasher, volume_id.as_str().as_bytes());
                hash_field(&mut hasher, chapter_anchor.as_str().as_bytes());
                hash_field(&mut hasher, review_id.as_str().as_bytes());
            }
        }
        hasher.update((reasons.len() as u64).to_be_bytes());
        for reason in reasons {
            let encoded = reason_summary(reason);
            hash_field(&mut hasher, encoded.as_bytes());
        }
    }
    hasher.finalize().into()
}

pub(crate) fn commit_dependencies_tx(
    connection: &mut Connection,
    store: &impl ImmutableObjectStore,
    series_id: &SeriesId,
    request: DependencyWriteRequest,
    fingerprint: [u8; 32],
) -> Result<GenerationCommitResult, DependencyStorageError> {
    for edge in &request.edges {
        edge.validate(series_id)?;
    }
    for occ in &request.occurrences {
        occ.validate(series_id)?;
    }
    run_cas_generation_tx(
        connection,
        store,
        series_id,
        &request.operation_id,
        &request.expected_parent_generation,
        &request.result_generation,
        fingerprint,
        |tx, committed_at| {
            for edge in &request.edges {
                verify_node_exists_tx(tx, series_id, &edge.from)?;
                verify_node_exists_tx(tx, series_id, &edge.to)?;
                let from_enc = encode_node(&edge.from);
                let to_enc = encode_node(&edge.to);
                let scope_enc = edge.unit_scope.as_ref().map(encode_scope);
                tx.execute(
                    "INSERT OR REPLACE INTO p03_dependency_edges (
                        series_id, edge_id, generation_id, edge_kind,
                        from_kind, from_id, to_kind, to_id,
                        provided_in_context, model_reported_used,
                        unit_scope_encoded, detail, created_at_utc_ms
                    ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
                    (
                        series_id.as_str(),
                        edge.edge_id.as_str(),
                        request.result_generation.as_str(),
                        edge.kind.as_str(),
                        edge.from.kind().as_str(),
                        from_enc,
                        edge.to.kind().as_str(),
                        to_enc,
                        i64::from(edge.provided_in_context),
                        i64::from(edge.model_reported_used),
                        scope_enc,
                        edge.detail.as_str(),
                        committed_at,
                    ),
                )
                .map_err(|e| {
                    DependencyStorageError::GenerationCommit(map_commit_sqlite_error(e))
                })?;
            }
            for occ in &request.occurrences {
                verify_unit_exists_tx(
                    tx,
                    series_id,
                    &occ.volume_id,
                    &occ.unit_id,
                    occ.revision_id.as_ref(),
                )?;
                tx.execute(
                    "INSERT OR REPLACE INTO p03_occurrences (
                        series_id, occurrence_id, volume_id, generation_id, unit_id, revision_id,
                        chapter_anchor, scene_milestone, lookup_key, canonical_path, block_id,
                        unit_start, unit_end, epub_sha256, parser_version, mapping_version,
                        rule_id, entity_id, created_at_utc_ms
                    ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19)",
                    rusqlite::params![
                        series_id.as_str(),
                        occ.occurrence_id.as_str(),
                        occ.volume_id.as_str(),
                        request.result_generation.as_str(),
                        occ.unit_id.to_hex(),
                        occ.revision_id.as_ref().map(RevisionId::as_str),
                        occ.chapter_anchor.as_str(),
                        occ.scene_milestone.as_ref().map(ScopeIdentifier::as_str),
                        occ.lookup_key.as_str(),
                        occ.source_range.canonical_path.as_str(),
                        ObjectHash::from_bytes(*occ.source_range.block_id.as_bytes()).to_hex(),
                        i64::from(occ.source_range.start),
                        i64::from(occ.source_range.end),
                        occ.source_scope.epub_sha256.as_slice(),
                        occ.source_scope.parser_version.as_str(),
                        occ.source_scope.mapping_version.as_slice(),
                        occ.rule_id.as_ref().map(ScopeIdentifier::as_str),
                        occ.entity_id.as_ref().map(ScopeIdentifier::as_str),
                        committed_at,
                    ],
                )
                .map_err(|e| DependencyStorageError::GenerationCommit(map_commit_sqlite_error(e)))?;
            }
            Ok::<(), DependencyStorageError>(())
        },
    )
}

pub(crate) fn commit_invalidation_tx(
    connection: &mut Connection,
    store: &impl ImmutableObjectStore,
    series_id: &SeriesId,
    request: InvalidationCommitRequest,
    fingerprint: [u8; 32],
) -> Result<InvalidationCommitOutcome, DependencyStorageError> {
    let invalidated_units = request.report.affected_unit_ids();
    let invalidated_chapter_reviews = request.report.affected_chapter_reviews();
    let generation = run_cas_generation_tx(
        connection,
        store,
        series_id,
        &request.operation_id,
        &request.expected_parent_generation,
        &request.result_generation,
        fingerprint,
        |tx, committed_at| {
            let mut ordinal: i64 = 0;
            for (target, reasons) in &request.report.affected {
                if let InvalidationTarget::Unit { volume_id, unit_id } = target {
                    let row: Option<(String, String, Option<String>)> = tx
                        .query_row(
                            "SELECT current_revision_id, validity_state, validity_reasons
                             FROM p03_unit_states
                             WHERE series_id = ?1 AND volume_id = ?2 AND unit_id = ?3",
                            (series_id.as_str(), volume_id.as_str(), unit_id.to_hex()),
                            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                        )
                        .optional()
                        .map_err(|e| {
                            DependencyStorageError::GenerationCommit(map_commit_sqlite_error(e))
                        })?;
                    let Some((current_rev, prev_validity, existing_reasons_enc)) = row else {
                        continue;
                    };
                    let mut all_reasons = match existing_reasons_enc.as_deref() {
                        Some(enc) => decode_invalidation_reasons(enc).map_err(|_| {
                            DependencyStorageError::GenerationCommit(
                                GenerationCommitError::CorruptWorkspace,
                            )
                        })?,
                        None => Vec::new(),
                    };
                    for r in reasons {
                        let mapped = map_to_unit_validity_reason(r);
                        if !all_reasons.contains(&mapped) {
                            all_reasons.push(mapped);
                        }
                    }
                    let encoded = encode_invalidation_reasons(&all_reasons);
                    tx.execute(
                        "UPDATE p03_unit_states
                         SET validity_state = 'needs_revalidation',
                             validity_reasons = ?1,
                             generation_id = ?2,
                             updated_at_utc_ms = ?3
                         WHERE series_id = ?4 AND volume_id = ?5 AND unit_id = ?6",
                        (
                            &encoded,
                            request.result_generation.as_str(),
                            committed_at,
                            series_id.as_str(),
                            volume_id.as_str(),
                            unit_id.to_hex(),
                        ),
                    )
                    .map_err(|e| {
                        DependencyStorageError::GenerationCommit(map_commit_sqlite_error(e))
                    })?;

                    tx.execute(
                        "INSERT INTO p03_state_events (
                            series_id, operation_id, event_ordinal, volume_id, unit_id, revision_id,
                            generation_id, axis, from_state, to_state, detail, created_at_utc_ms
                        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'validity', ?8, ?9, ?10, ?11)",
                        (
                            series_id.as_str(),
                            request.operation_id.as_str(),
                            ordinal,
                            volume_id.as_str(),
                            unit_id.to_hex(),
                            current_rev,
                            request.result_generation.as_str(),
                            prev_validity,
                            "needs_revalidation",
                            encoded,
                            committed_at,
                        ),
                    )
                    .map_err(|e| {
                        DependencyStorageError::GenerationCommit(map_commit_sqlite_error(e))
                    })?;
                    ordinal += 1;
                }
            }
            Ok::<(), DependencyStorageError>(())
        },
    )?;

    Ok(InvalidationCommitOutcome {
        generation,
        invalidated_units,
        invalidated_chapter_reviews,
    })
}

pub(crate) fn reconcile_invalidation_unknown(
    connection: &Connection,
    series_id: &SeriesId,
    request: &InvalidationCommitRequest,
    fingerprint: [u8; 32],
) -> Result<InvalidationCommitOutcome, DependencyStorageError> {
    let generation = crate::generation::lookup_operation_reconcile(
        connection,
        series_id,
        &request.operation_id,
        fingerprint,
    )?
    .ok_or(DependencyStorageError::GenerationCommit(
        GenerationCommitError::CommitOutcomeUnknown,
    ))?;
    Ok(InvalidationCommitOutcome {
        generation,
        invalidated_units: request.report.affected_unit_ids(),
        invalidated_chapter_reviews: request.report.affected_chapter_reviews(),
    })
}

fn verify_node_exists_tx(
    tx: &Transaction<'_>,
    series_id: &SeriesId,
    node: &DependencyNode,
) -> Result<(), DependencyStorageError> {
    match node {
        DependencyNode::TranslationUnit {
            volume_id,
            unit_id,
            revision_id,
        } => verify_unit_exists_tx(tx, series_id, volume_id, unit_id, revision_id.as_ref()),
        DependencyNode::ChapterReview { volume_id, .. }
        | DependencyNode::SourceScope { volume_id, .. } => {
            let exists: bool = tx
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM volumes WHERE series_id = ?1 AND volume_id = ?2)",
                    (series_id.as_str(), volume_id.as_str()),
                    |r| r.get(0),
                )
                .map_err(|e| {
                    DependencyStorageError::GenerationCommit(map_commit_sqlite_error(e))
                })?;
            if !exists {
                return Err(DependencyStorageError::MissingEndpoint {
                    kind: node.kind(),
                    id: volume_id.as_str().to_owned(),
                });
            }
            Ok::<(), DependencyStorageError>(())
        }
        DependencyNode::RuleEntry { .. }
        | DependencyNode::SharedLibrarySource { .. }
        | DependencyNode::AddressingPair { .. }
        | DependencyNode::BatchContextSnapshot { .. } => Ok(()),
    }
}

fn verify_unit_exists_tx(
    tx: &Transaction<'_>,
    series_id: &SeriesId,
    volume_id: &VolumeId,
    unit_id: &TranslationUnitId,
    revision_id: Option<&RevisionId>,
) -> Result<(), DependencyStorageError> {
    let exists: bool = tx
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM p03_translation_units WHERE series_id = ?1 AND volume_id = ?2 AND unit_id = ?3)",
            (series_id.as_str(), volume_id.as_str(), unit_id.to_hex()),
            |r| r.get(0),
        )
        .map_err(|e| DependencyStorageError::GenerationCommit(map_commit_sqlite_error(e)))?;
    if !exists {
        return Err(DependencyStorageError::MissingEndpoint {
            kind: DependencyNodeKind::TranslationUnit,
            id: unit_id.to_hex(),
        });
    }
    if let Some(rev) = revision_id {
        let rev_exists: bool = tx
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM p03_revisions WHERE series_id = ?1 AND volume_id = ?2 AND unit_id = ?3 AND revision_id = ?4)",
                (series_id.as_str(), volume_id.as_str(), unit_id.to_hex(), rev.as_str()),
                |r| r.get(0),
            )
            .map_err(|e| DependencyStorageError::GenerationCommit(map_commit_sqlite_error(e)))?;
        if !rev_exists {
            return Err(DependencyStorageError::MissingEndpoint {
                kind: DependencyNodeKind::TranslationUnit,
                id: rev.as_str().to_owned(),
            });
        }
    }
    Ok(())
}

fn read_edges_tx(
    tx: &Transaction<'_>,
    series_id: &SeriesId,
) -> Result<Vec<DependencyEdge>, DependencyStorageError> {
    let mut stmt = tx
        .prepare(
            "SELECT edge_id, edge_kind, from_kind, from_id, to_kind, to_id,
                    provided_in_context, model_reported_used, unit_scope_encoded, detail
             FROM p03_dependency_edges
             WHERE series_id = ?1
             ORDER BY edge_id",
        )
        .map_err(|e| DependencyStorageError::GenerationCommit(map_commit_sqlite_error(e)))?;
    let rows = stmt
        .query_map([series_id.as_str()], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, String>(5)?,
                row.get::<_, i64>(6)?,
                row.get::<_, i64>(7)?,
                row.get::<_, Option<String>>(8)?,
                row.get::<_, String>(9)?,
            ))
        })
        .map_err(|e| DependencyStorageError::GenerationCommit(map_commit_sqlite_error(e)))?;

    let mut edges = Vec::new();
    for row in rows {
        let (eid, ek, fk, fi, tk, ti, prov, model_used, scope_enc, detail) =
            row.map_err(|e| DependencyStorageError::GenerationCommit(map_commit_sqlite_error(e)))?;
        let edge_id = ScopeIdentifier::parse(eid)?;
        let kind = DependencyEdgeKind::parse(&ek)?;
        let from_kind = DependencyNodeKind::parse(&fk)?;
        let to_kind = DependencyNodeKind::parse(&tk)?;
        let from = decode_node(from_kind, &fi)?;
        let to = decode_node(to_kind, &ti)?;
        let unit_scope = scope_enc.as_deref().map(decode_scope).transpose()?;
        edges.push(DependencyEdge {
            series_id: series_id.clone(),
            edge_id,
            kind,
            from,
            to,
            provided_in_context: prov != 0,
            model_reported_used: model_used != 0,
            unit_scope,
            detail,
        });
    }
    Ok(edges)
}

fn read_occurrences_tx(
    tx: &Transaction<'_>,
    series_id: &SeriesId,
) -> Result<Vec<OccurrenceRecord>, DependencyStorageError> {
    let mut stmt = tx
        .prepare(
            "SELECT occurrence_id, volume_id, unit_id, revision_id, chapter_anchor, scene_milestone,
                    lookup_key, canonical_path, block_id, unit_start, unit_end,
                    epub_sha256, parser_version, mapping_version, rule_id, entity_id
             FROM p03_occurrences
             WHERE series_id = ?1
             ORDER BY occurrence_id",
        )
        .map_err(|e| DependencyStorageError::GenerationCommit(map_commit_sqlite_error(e)))?;
    let rows = stmt
        .query_map([series_id.as_str()], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, Option<String>>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, Option<String>>(5)?,
                row.get::<_, String>(6)?,
                row.get::<_, String>(7)?,
                row.get::<_, String>(8)?,
                row.get::<_, u32>(9)?,
                row.get::<_, u32>(10)?,
                row.get::<_, [u8; 32]>(11)?,
                row.get::<_, String>(12)?,
                row.get::<_, [u8; 32]>(13)?,
                row.get::<_, Option<String>>(14)?,
                row.get::<_, Option<String>>(15)?,
            ))
        })
        .map_err(|e| DependencyStorageError::GenerationCommit(map_commit_sqlite_error(e)))?;

    let mut out = Vec::new();
    for row in rows {
        let (
            occ_id,
            vol_id,
            unit_hex,
            rev_opt,
            ch_anchor,
            scene_opt,
            lookup_key,
            canonical_path,
            block_hex,
            start,
            end,
            epub_sha256,
            parser_version,
            mapping_version,
            rule_opt,
            entity_opt,
        ) =
            row.map_err(|e| DependencyStorageError::GenerationCommit(map_commit_sqlite_error(e)))?;
        let volume_id = VolumeId::parse(vol_id).map_err(|_| {
            DependencyStorageError::GenerationCommit(GenerationCommitError::CorruptWorkspace)
        })?;
        let unit_id = TranslationUnitId::parse(&unit_hex).map_err(|_| {
            DependencyStorageError::GenerationCommit(GenerationCommitError::CorruptWorkspace)
        })?;
        let revision_id = rev_opt.map(RevisionId::parse).transpose().map_err(|_| {
            DependencyStorageError::GenerationCommit(GenerationCommitError::CorruptWorkspace)
        })?;
        let block_hash = ObjectHash::parse(&block_hex).map_err(|_| {
            DependencyStorageError::GenerationCommit(GenerationCommitError::CorruptWorkspace)
        })?;
        out.push(OccurrenceRecord {
            series_id: series_id.clone(),
            occurrence_id: ScopeIdentifier::parse(occ_id)?,
            volume_id: volume_id.clone(),
            unit_id,
            revision_id,
            chapter_anchor: ScopeIdentifier::parse(ch_anchor)?,
            scene_milestone: scene_opt.map(ScopeIdentifier::parse).transpose()?,
            lookup_key,
            source_range: BlockUnitRange {
                canonical_path,
                block_id: SourceBlockId::from_bytes(*block_hash.as_bytes()),
                start,
                end,
            },
            source_scope: SourceScopeAnchor {
                series_id: series_id.clone(),
                volume_id,
                epub_sha256,
                parser_version,
                mapping_version,
            },
            rule_id: rule_opt.map(ScopeIdentifier::parse).transpose()?,
            entity_id: entity_opt.map(ScopeIdentifier::parse).transpose()?,
        });
    }
    Ok(out)
}

fn encode_node(node: &DependencyNode) -> String {
    match node {
        DependencyNode::TranslationUnit {
            volume_id,
            unit_id,
            revision_id,
        } => encode_fields(&[
            volume_id.as_str(),
            &unit_id.to_hex(),
            revision_id.as_ref().map_or("", RevisionId::as_str),
        ]),
        DependencyNode::ChapterReview {
            volume_id,
            chapter_anchor,
            review_id,
        } => encode_fields(&[
            volume_id.as_str(),
            chapter_anchor.as_str(),
            review_id.as_str(),
        ]),
        DependencyNode::SourceScope {
            volume_id,
            scope_id,
        } => encode_fields(&[volume_id.as_str(), scope_id.as_str()]),
        DependencyNode::RuleEntry {
            rule_id,
            rule_version,
        } => encode_fields(&[rule_id.as_str(), &rule_version.to_string()]),
        DependencyNode::SharedLibrarySource {
            source_id,
            content_sha256,
            config_version,
        } => encode_fields(&[
            source_id.as_str(),
            &ObjectHash::from_bytes(*content_sha256).to_hex(),
            &config_version.to_string(),
        ]),
        DependencyNode::AddressingPair {
            rule_id,
            speaker_id,
            listener_id,
            rule_version,
        } => encode_fields(&[
            rule_id.as_str(),
            speaker_id.as_str(),
            listener_id.as_str(),
            &rule_version.to_string(),
        ]),
        DependencyNode::BatchContextSnapshot {
            batch_id,
            narrowing_proven,
        } => encode_fields(&[batch_id.as_str(), if *narrowing_proven { "1" } else { "0" }]),
    }
}

fn decode_node(
    kind: DependencyNodeKind,
    encoded: &str,
) -> Result<DependencyNode, DependencyStorageError> {
    let fields = decode_fields(encoded).map_err(|_| {
        DependencyStorageError::GenerationCommit(GenerationCommitError::CorruptWorkspace)
    })?;
    let corrupt =
        || DependencyStorageError::GenerationCommit(GenerationCommitError::CorruptWorkspace);
    match kind {
        DependencyNodeKind::TranslationUnit => {
            if fields.len() != 3 {
                return Err(corrupt());
            }
            Ok(DependencyNode::TranslationUnit {
                volume_id: VolumeId::parse(fields[0]).map_err(|_| corrupt())?,
                unit_id: TranslationUnitId::parse(fields[1]).map_err(|_| corrupt())?,
                revision_id: if fields[2].is_empty() {
                    None
                } else {
                    Some(RevisionId::parse(fields[2]).map_err(|_| corrupt())?)
                },
            })
        }
        DependencyNodeKind::ChapterReview => {
            if fields.len() != 3 {
                return Err(corrupt());
            }
            Ok(DependencyNode::ChapterReview {
                volume_id: VolumeId::parse(fields[0]).map_err(|_| corrupt())?,
                chapter_anchor: ScopeIdentifier::parse(fields[1])?,
                review_id: ScopeIdentifier::parse(fields[2])?,
            })
        }
        DependencyNodeKind::SourceScope => {
            if fields.len() != 2 {
                return Err(corrupt());
            }
            Ok(DependencyNode::SourceScope {
                volume_id: VolumeId::parse(fields[0]).map_err(|_| corrupt())?,
                scope_id: ScopeIdentifier::parse(fields[1])?,
            })
        }
        DependencyNodeKind::RuleEntry => {
            if fields.len() != 2 {
                return Err(corrupt());
            }
            Ok(DependencyNode::RuleEntry {
                rule_id: ScopeIdentifier::parse(fields[0])?,
                rule_version: fields[1].parse().map_err(|_| corrupt())?,
            })
        }
        DependencyNodeKind::SharedLibrarySource => {
            if fields.len() != 3 {
                return Err(corrupt());
            }
            let hash = ObjectHash::parse(fields[1]).map_err(|_| corrupt())?;
            Ok(DependencyNode::SharedLibrarySource {
                source_id: ScopeIdentifier::parse(fields[0])?,
                content_sha256: *hash.as_bytes(),
                config_version: fields[2].parse().map_err(|_| corrupt())?,
            })
        }
        DependencyNodeKind::AddressingPair => {
            if fields.len() != 4 {
                return Err(corrupt());
            }
            Ok(DependencyNode::AddressingPair {
                rule_id: ScopeIdentifier::parse(fields[0])?,
                speaker_id: ScopeIdentifier::parse(fields[1])?,
                listener_id: ScopeIdentifier::parse(fields[2])?,
                rule_version: fields[3].parse().map_err(|_| corrupt())?,
            })
        }
        DependencyNodeKind::BatchContextSnapshot => {
            if fields.len() != 2 {
                return Err(corrupt());
            }
            Ok(DependencyNode::BatchContextSnapshot {
                batch_id: ScopeIdentifier::parse(fields[0])?,
                narrowing_proven: fields[1] == "1",
            })
        }
    }
}

fn encode_scope(scope: &RuleScope) -> String {
    match scope {
        RuleScope::WholeSeries => encode_fields(&["series"]),
        RuleScope::Volume(v) => encode_fields(&["volume", v.as_str()]),
        RuleScope::Chapter {
            volume_id,
            chapter_anchor,
        } => encode_fields(&["chapter", volume_id.as_str(), chapter_anchor.as_str()]),
        RuleScope::Scene {
            volume_id,
            chapter_anchor,
            scene_anchor,
        } => encode_fields(&[
            "scene",
            volume_id.as_str(),
            chapter_anchor.as_str(),
            scene_anchor.as_str(),
        ]),
        RuleScope::Unit { volume_id, unit_id } => {
            encode_fields(&["unit", volume_id.as_str(), &unit_id.to_hex()])
        }
    }
}

fn decode_scope(encoded: &str) -> Result<RuleScope, DependencyStorageError> {
    let fields = decode_fields(encoded).map_err(|_| {
        DependencyStorageError::GenerationCommit(GenerationCommitError::CorruptWorkspace)
    })?;
    let corrupt =
        || DependencyStorageError::GenerationCommit(GenerationCommitError::CorruptWorkspace);
    match fields.first().copied() {
        Some("series") => Ok(RuleScope::WholeSeries),
        Some("volume") if fields.len() == 2 => Ok(RuleScope::Volume(
            VolumeId::parse(fields[1]).map_err(|_| corrupt())?,
        )),
        Some("chapter") if fields.len() == 3 => Ok(RuleScope::Chapter {
            volume_id: VolumeId::parse(fields[1]).map_err(|_| corrupt())?,
            chapter_anchor: ScopeIdentifier::parse(fields[2])?,
        }),
        Some("scene") if fields.len() == 4 => Ok(RuleScope::Scene {
            volume_id: VolumeId::parse(fields[1]).map_err(|_| corrupt())?,
            chapter_anchor: ScopeIdentifier::parse(fields[2])?,
            scene_anchor: ScopeIdentifier::parse(fields[3])?,
        }),
        Some("unit") if fields.len() == 3 => Ok(RuleScope::Unit {
            volume_id: VolumeId::parse(fields[1]).map_err(|_| corrupt())?,
            unit_id: TranslationUnitId::parse(fields[2]).map_err(|_| corrupt())?,
        }),
        _ => Err(corrupt()),
    }
}

fn reason_summary(reason: &InvalidationReason) -> String {
    match reason {
        InvalidationReason::ContextItemChanged {
            item_key,
            hop_path,
            detail,
        } => encode_fields(&["context", item_key, &hop_path.join("->"), detail]),
        InvalidationReason::RuleAddedInScope {
            rule_id,
            lookup_key,
            occurrence_id,
        } => encode_fields(&[
            "rule-added",
            rule_id.as_str(),
            lookup_key,
            occurrence_id.as_str(),
        ]),
        InvalidationReason::RuleRemovedFromScope {
            rule_id,
            previous_scope,
            new_scope,
        } => encode_fields(&["rule-removed", rule_id.as_str(), previous_scope, new_scope]),
        InvalidationReason::RuleScopeNarrowed {
            rule_id,
            previous_scope,
            new_scope,
        } => encode_fields(&["rule-narrowed", rule_id.as_str(), previous_scope, new_scope]),
        InvalidationReason::SharedSourceChanged {
            source_id,
            disabled,
            old_hash_hex,
            new_hash_hex,
        } => encode_fields(&[
            "shared",
            source_id.as_str(),
            if *disabled { "1" } else { "0" },
            old_hash_hex.as_deref().unwrap_or(""),
            new_hash_hex.as_deref().unwrap_or(""),
        ]),
        InvalidationReason::UnprovenNarrowingBatchImpact { batch_id, trigger } => {
            encode_fields(&["batch", batch_id.as_str(), trigger])
        }
        InvalidationReason::DependentUnitInvalidated { unit_id } => {
            encode_fields(&["dep-unit", &unit_id.to_hex()])
        }
    }
}

fn map_to_unit_validity_reason(reason: &InvalidationReason) -> UnitValidityReason {
    match reason {
        InvalidationReason::ContextItemChanged {
            item_key, detail, ..
        } => UnitValidityReason::ContextChanged {
            reference_id: item_key.clone(),
            summary: detail.clone(),
        },
        InvalidationReason::RuleAddedInScope {
            rule_id,
            lookup_key,
            ..
        } => UnitValidityReason::ContextChanged {
            reference_id: rule_id.as_str().to_owned(),
            summary: format!("Quy tắc mới `{rule_id}` áp dụng cho khóa `{lookup_key}`"),
        },
        InvalidationReason::RuleRemovedFromScope {
            rule_id,
            previous_scope,
            new_scope,
        } => UnitValidityReason::ScopeChanged {
            summary: format!(
                "Quy tắc `{rule_id}` đổi phạm vi ({previous_scope} → {new_scope}), không còn áp dụng"
            ),
        },
        InvalidationReason::RuleScopeNarrowed {
            rule_id,
            previous_scope,
            new_scope,
        } => UnitValidityReason::ScopeChanged {
            summary: format!(
                "Quy tắc `{rule_id}` thu hẹp phạm vi ({previous_scope} → {new_scope})"
            ),
        },
        InvalidationReason::SharedSourceChanged {
            source_id,
            disabled,
            ..
        } => UnitValidityReason::ContextChanged {
            reference_id: source_id.as_str().to_owned(),
            summary: if *disabled {
                format!("Nguồn thư viện chung `{source_id}` đã tắt")
            } else {
                format!("Nguồn thư viện chung `{source_id}` đã đổi nội dung/phiên bản")
            },
        },
        InvalidationReason::UnprovenNarrowingBatchImpact { batch_id, trigger } => {
            UnitValidityReason::DependencyPending {
                reference_id: batch_id.as_str().to_owned(),
                summary: format!("Chưa chứng minh vùng hẹp cho lượt `{batch_id}` ({trigger})"),
            }
        }
        InvalidationReason::DependentUnitInvalidated { unit_id } => {
            UnitValidityReason::DependencyPending {
                reference_id: unit_id.to_hex(),
                summary: "Đơn vị phụ thuộc đã bị đánh dấu cần kiểm lại".to_owned(),
            }
        }
    }
}
