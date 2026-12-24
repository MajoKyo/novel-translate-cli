//! Application ports and orchestration for source reuse/rebase with provenance persistence
//! (`P03-T14` / `P03-D08` / `P03-PR-06`).

use std::fmt;

pub use nt_domain::addressing::NarrativePosition;
pub use nt_domain::dependency::{DependencyNodeKind, InvalidationTarget, ScopeIdentifier};
pub use nt_domain::revision::{AuthorKind, RevisionId, TranslationUnitId};
pub use nt_domain::source_range::{ProtectedResourceHash, SourceBlockId};
pub use nt_domain::source_reuse::{
    AffectedEvidenceItem, BlockAnchorSignature, DependencyFingerprint, EvidenceAnchorKind,
    EvidenceAnchorRef, ExistingUnitRecord, RebaseCandidate, RebaseMode, ResourceFingerprint,
    ReuseBlockReason, ReuseDecisionKind, RevealMilestoneFingerprint, RuleScopeFingerprint,
    SnapshotBasis, SourceReuseError, SourceReusePlan, SourceReuseRequest, TargetAlignment,
    UnitReuseDecision, evaluate_source_reuse, provenance_hash_hex,
};
pub use nt_domain::workspace::{
    GenerationCommitError, GenerationCommitResult, GenerationId, OperationId, SeriesId, VolumeId,
};

use crate::workspace::WorkspaceError;

/// Persisted provenance row returned from storage (original revisions remain immutable).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReuseProvenanceRecord {
    pub provenance_id: String,
    pub series_id: SeriesId,
    pub volume_id: VolumeId,
    pub operation_id: OperationId,
    pub old_unit_id: TranslationUnitId,
    pub old_revision_id: RevisionId,
    pub old_epub_sha256: [u8; 32],
    pub old_mapping_version: [u8; 32],
    pub old_parser_version: String,
    pub new_unit_id: Option<TranslationUnitId>,
    pub new_epub_sha256: [u8; 32],
    pub new_mapping_version: [u8; 32],
    pub new_parser_version: String,
    pub decision: ReuseDecisionKind,
    pub reason_codes: Vec<String>,
    pub affected_evidence_ids: Vec<String>,
    pub preserve_human_translation: bool,
    pub provenance_hash: [u8; 32],
    pub created_generation_id: GenerationId,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReuseProvenanceCommitRequest {
    pub series_id: SeriesId,
    pub volume_id: VolumeId,
    pub operation_id: OperationId,
    pub expected_parent_generation: GenerationId,
    pub result_generation: GenerationId,
    pub plan: SourceReusePlan,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReuseProvenanceCommitOutcome {
    pub generation: GenerationCommitResult,
    pub replayed: bool,
    pub records: Vec<ReuseProvenanceRecord>,
    pub invalidated_unit_count: usize,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SourceReuseStorageError {
    Domain(SourceReuseError),
    GenerationCommit(GenerationCommitError),
    OperationIdPayloadMismatch(OperationId),
    SeriesMismatch,
    VolumeMismatch {
        requested: VolumeId,
        plan_volume: VolumeId,
    },
    Workspace(WorkspaceError),
    StorageFailure(String),
}

impl fmt::Display for SourceReuseStorageError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Domain(err) => err.fmt(formatter),
            Self::GenerationCommit(err) => err.fmt(formatter),
            Self::OperationIdPayloadMismatch(op) => {
                write!(formatter, "mã thao tác `{op}` đã dùng cho kế hoạch khác")
            }
            Self::SeriesMismatch => {
                formatter.write_str("series_id không khớp với workspace hiện tại")
            }
            Self::VolumeMismatch {
                requested,
                plan_volume,
            } => write!(
                formatter,
                "volume_id `{requested}` không khớp với yêu cầu reuse `{plan_volume}`"
            ),
            Self::Workspace(err) => err.fmt(formatter),
            Self::StorageFailure(msg) => write!(formatter, "lỗi lưu provenance tái sử dụng: {msg}"),
        }
    }
}

impl std::error::Error for SourceReuseStorageError {}

impl From<SourceReuseError> for SourceReuseStorageError {
    fn from(value: SourceReuseError) -> Self {
        Self::Domain(value)
    }
}

impl From<GenerationCommitError> for SourceReuseStorageError {
    fn from(value: GenerationCommitError) -> Self {
        Self::GenerationCommit(value)
    }
}

impl From<WorkspaceError> for SourceReuseStorageError {
    fn from(value: WorkspaceError) -> Self {
        Self::Workspace(value)
    }
}

pub trait SourceReuseRepository {
    /// Reads `cp05_resource_refs` strictly read-only for the given snapshot generation so callers
    /// can compare resolved `object_sha256` values when reimporting an EPUB (`P03-PR-06`).
    fn load_resource_fingerprints(
        &self,
        series_id: &SeriesId,
        generation_id: &GenerationId,
        volume_id: &VolumeId,
    ) -> Result<Vec<ResourceFingerprint>, SourceReuseStorageError>;

    /// Atomically persists provenance rows and marks affected unit states `needs_revalidation`
    /// while leaving historical `p03_revisions` strictly immutable.
    fn commit_reuse_plan(
        &self,
        request: ReuseProvenanceCommitRequest,
    ) -> Result<ReuseProvenanceCommitOutcome, SourceReuseStorageError>;

    /// Reads persisted provenance rows strictly read-only.
    fn list_reuse_provenance(
        &self,
        series_id: &SeriesId,
        volume_id: &VolumeId,
    ) -> Result<Vec<ReuseProvenanceRecord>, SourceReuseStorageError>;
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ApplySourceReuseRequest {
    pub series_id: SeriesId,
    pub volume_id: VolumeId,
    pub operation_id: OperationId,
    pub expected_parent_generation: GenerationId,
    pub result_generation: GenerationId,
    pub reuse_request: SourceReuseRequest,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ApplySourceReuseOutcome {
    pub plan: SourceReusePlan,
    pub commit: ReuseProvenanceCommitOutcome,
}

/// Evaluates deterministic reuse/rebase decisions and commits provenance atomically.
pub fn apply_source_reuse(
    repository: &dyn SourceReuseRepository,
    request: ApplySourceReuseRequest,
) -> Result<ApplySourceReuseOutcome, SourceReuseStorageError> {
    if request.volume_id != request.reuse_request.volume_id {
        return Err(SourceReuseStorageError::VolumeMismatch {
            requested: request.volume_id,
            plan_volume: request.reuse_request.volume_id,
        });
    }
    let plan = evaluate_source_reuse(&request.reuse_request)?;
    let commit = repository.commit_reuse_plan(ReuseProvenanceCommitRequest {
        series_id: request.series_id,
        volume_id: request.volume_id,
        operation_id: request.operation_id,
        expected_parent_generation: request.expected_parent_generation,
        result_generation: request.result_generation,
        plan: plan.clone(),
    })?;
    Ok(ApplySourceReuseOutcome { plan, commit })
}
