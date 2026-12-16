//! Application ports and invalidation orchestration for P03-T04 (DB-17 / Q09).

use std::collections::BTreeSet;
use std::fmt;

pub use nt_domain::dependency::{
    DependencyEdge, DependencyEdgeKind, DependencyGraph, DependencyNode, DependencyNodeKind,
    DependencyValidationError, InvalidationReason, InvalidationReport, InvalidationTarget,
    OccurrenceRecord, RuleScope, ScopeIdentifier,
};
pub use nt_domain::revision::{RevisionId, SourceScopeAnchor, TranslationUnitId};
pub use nt_domain::workspace::{
    GenerationCommitError, GenerationCommitResult, GenerationId, OperationId, SeriesId, VolumeId,
};

use crate::workspace::WorkspaceError;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DependencyWriteRequest {
    pub operation_id: OperationId,
    pub expected_parent_generation: GenerationId,
    pub result_generation: GenerationId,
    pub edges: Vec<DependencyEdge>,
    pub occurrences: Vec<OccurrenceRecord>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct InvalidationCommitRequest {
    pub operation_id: OperationId,
    pub expected_parent_generation: GenerationId,
    pub result_generation: GenerationId,
    pub report: InvalidationReport,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct InvalidationCommitOutcome {
    pub generation: GenerationCommitResult,
    pub invalidated_units: BTreeSet<TranslationUnitId>,
    pub invalidated_chapter_reviews: Vec<(VolumeId, String, String)>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DependencyStorageError {
    Validation(DependencyValidationError),
    MissingEndpoint {
        kind: DependencyNodeKind,
        id: String,
    },
    GenerationCommit(GenerationCommitError),
    Workspace(WorkspaceError),
    StorageFailure(String),
}

impl fmt::Display for DependencyStorageError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Validation(err) => err.fmt(formatter),
            Self::MissingEndpoint { kind, id } => {
                write!(
                    formatter,
                    "thiếu đầu mút phụ thuộc {} (`{id}`)",
                    kind.as_str()
                )
            }
            Self::GenerationCommit(err) => err.fmt(formatter),
            Self::Workspace(err) => err.fmt(formatter),
            Self::StorageFailure(msg) => write!(formatter, "lỗi lưu phụ thuộc: {msg}"),
        }
    }
}

impl std::error::Error for DependencyStorageError {}

impl From<DependencyValidationError> for DependencyStorageError {
    fn from(value: DependencyValidationError) -> Self {
        Self::Validation(value)
    }
}

impl From<GenerationCommitError> for DependencyStorageError {
    fn from(value: GenerationCommitError) -> Self {
        Self::GenerationCommit(value)
    }
}

pub trait DependencyRepository {
    fn record_dependencies(
        &self,
        series_id: &SeriesId,
        request: DependencyWriteRequest,
    ) -> Result<GenerationCommitResult, DependencyStorageError>;

    fn list_edges(
        &self,
        series_id: &SeriesId,
    ) -> Result<Vec<DependencyEdge>, DependencyStorageError>;

    fn list_occurrences(
        &self,
        series_id: &SeriesId,
    ) -> Result<Vec<OccurrenceRecord>, DependencyStorageError>;

    fn commit_invalidation(
        &self,
        series_id: &SeriesId,
        request: InvalidationCommitRequest,
    ) -> Result<InvalidationCommitOutcome, DependencyStorageError>;
}

pub fn record_dependencies(
    repository: &dyn DependencyRepository,
    series_id: &SeriesId,
    request: DependencyWriteRequest,
) -> Result<GenerationCommitResult, DependencyStorageError> {
    for edge in &request.edges {
        edge.validate(series_id)?;
    }
    for occ in &request.occurrences {
        occ.validate(series_id)?;
    }
    repository.record_dependencies(series_id, request)
}

#[allow(clippy::too_many_arguments)]
pub fn invalidate_on_context_change(
    repository: &dyn DependencyRepository,
    series_id: &SeriesId,
    operation_id: OperationId,
    expected_parent_generation: GenerationId,
    result_generation: GenerationId,
    changed: &DependencyNode,
    narrowing_proven: bool,
    detail: impl Into<String>,
) -> Result<InvalidationCommitOutcome, DependencyStorageError> {
    let edges = repository.list_edges(series_id)?;
    let graph = DependencyGraph::new(series_id.clone(), edges)?;
    let detail_owned = detail.into();
    let item_key = changed.canonical_key();
    let report = graph.propagate_node_change(
        changed,
        |hop_path| InvalidationReason::ContextItemChanged {
            item_key: item_key.clone(),
            hop_path: hop_path.to_vec(),
            detail: detail_owned.clone(),
        },
        narrowing_proven,
    );
    repository.commit_invalidation(
        series_id,
        InvalidationCommitRequest {
            operation_id,
            expected_parent_generation,
            result_generation,
            report,
        },
    )
}

#[allow(clippy::too_many_arguments)]
pub fn invalidate_on_new_rule(
    repository: &dyn DependencyRepository,
    series_id: &SeriesId,
    operation_id: OperationId,
    expected_parent_generation: GenerationId,
    result_generation: GenerationId,
    rule_id: &ScopeIdentifier,
    lookup_keys: &[String],
    rule_scope: &RuleScope,
) -> Result<InvalidationCommitOutcome, DependencyStorageError> {
    let edges = repository.list_edges(series_id)?;
    let occurrences = repository.list_occurrences(series_id)?;
    let graph = DependencyGraph::new(series_id.clone(), edges)?;
    let report = graph.evaluate_new_rule(rule_id, lookup_keys, rule_scope, &occurrences);
    repository.commit_invalidation(
        series_id,
        InvalidationCommitRequest {
            operation_id,
            expected_parent_generation,
            result_generation,
            report,
        },
    )
}

#[allow(clippy::too_many_arguments)]
pub fn invalidate_on_rule_scope_change(
    repository: &dyn DependencyRepository,
    series_id: &SeriesId,
    operation_id: OperationId,
    expected_parent_generation: GenerationId,
    result_generation: GenerationId,
    rule_id: &ScopeIdentifier,
    lookup_keys: &[String],
    previous_scope: &RuleScope,
    new_scope: &RuleScope,
) -> Result<InvalidationCommitOutcome, DependencyStorageError> {
    let edges = repository.list_edges(series_id)?;
    let occurrences = repository.list_occurrences(series_id)?;
    let graph = DependencyGraph::new(series_id.clone(), edges)?;
    let report = graph.evaluate_rule_scope_change(
        rule_id,
        lookup_keys,
        previous_scope,
        new_scope,
        &occurrences,
    );
    repository.commit_invalidation(
        series_id,
        InvalidationCommitRequest {
            operation_id,
            expected_parent_generation,
            result_generation,
            report,
        },
    )
}

#[allow(clippy::too_many_arguments)]
pub fn invalidate_on_shared_source_change(
    repository: &dyn DependencyRepository,
    series_id: &SeriesId,
    operation_id: OperationId,
    expected_parent_generation: GenerationId,
    result_generation: GenerationId,
    source_id: &ScopeIdentifier,
    disabled: bool,
    old_hash_hex: Option<String>,
    new_hash_hex: Option<String>,
) -> Result<InvalidationCommitOutcome, DependencyStorageError> {
    let edges = repository.list_edges(series_id)?;
    let graph = DependencyGraph::new(series_id.clone(), edges)?;
    let changed = DependencyNode::SharedLibrarySource {
        source_id: source_id.clone(),
        content_sha256: [0; 32],
        config_version: 0,
    };
    let report = graph.propagate_node_change(
        &changed,
        |_| InvalidationReason::SharedSourceChanged {
            source_id: source_id.clone(),
            disabled,
            old_hash_hex: old_hash_hex.clone(),
            new_hash_hex: new_hash_hex.clone(),
        },
        true,
    );
    repository.commit_invalidation(
        series_id,
        InvalidationCommitRequest {
            operation_id,
            expected_parent_generation,
            result_generation,
            report,
        },
    )
}
