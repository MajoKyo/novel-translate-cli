//! Application ports, DTOs, and fault-injection hooks for candidate aggregation
//! (`P03-T08`), atomic batch approval (`P03-T09`), and Skill publication/sync (`P03-T10`).

use std::fmt;
use std::path::PathBuf;

pub use nt_domain::approval::{
    ApprovalBatchRequest, ApprovalDomainError, ApprovalIntentRecord, ApprovalIntentStatus,
    ApprovalOutcomeKind, ApprovalPreflightIssue, ApprovalPreflightIssueCode, ApprovalSelectionItem,
    CandidateAggregationKey, CandidateCategory, CandidateChoiceOption, CandidateEvidence,
    CandidateOccurrenceRecord, CandidateProposalSubmission, CandidateRecord, CandidateSourceKind,
    CandidateStatus, CandidateVersionSnapshot, ExternalSkillSyncDiff, LocalSkillMergeOutcome,
    MaterializedApprovalItem, diff_external_local_skill, entries_semantically_equal,
    entry_primary_value, preflight_approval_batch, render_approved_local_skill,
    scope_canonical_key, three_way_merge_local_skill, validate_candidate_evidence,
    verify_intent_items_in_skill_bytes,
};
pub use nt_domain::dependency::ScopeIdentifier;
pub use nt_domain::skills::{
    ClarificationItem, LocalSkillEntry, LocalSkillPayload, LocalSkillScope, LocalSkillSectionKind,
    SkillParseError,
};
pub use nt_domain::workspace::{
    GenerationCommitError, GenerationCommitResult, GenerationId, OperationId, SeriesId,
};

use crate::workspace::WorkspaceError;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CandidateSubmitOutcome {
    pub candidate: CandidateRecord,
    pub deduplicated_replay: bool,
    pub version_bumped: bool,
    pub created_new_candidate: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ApprovalBatchOutcome {
    pub kind: ApprovalOutcomeKind,
    pub replayed: bool,
    pub intent: Option<ApprovalIntentRecord>,
    pub issues: Vec<ApprovalPreflightIssue>,
    pub next_action: &'static str,
    pub detail: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SkillPublishOutcome {
    pub kind: ApprovalOutcomeKind,
    pub replayed: bool,
    pub intent: ApprovalIntentRecord,
    pub preserved_external_entry_ids: Vec<ScopeIdentifier>,
    pub overlapping_entry_ids: Vec<ScopeIdentifier>,
    pub next_action: &'static str,
    pub detail: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ExternalLocalSkillSyncOutcome {
    pub applied: bool,
    pub generation: Option<GenerationCommitResult>,
    pub diff: ExternalSkillSyncDiff,
    pub detail: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SharedSourceDriftItem {
    pub source_id: ScopeIdentifier,
    pub canonical_path: PathBuf,
    pub pinned_sha256: [u8; 32],
    pub actual_sha256: Option<[u8; 32]>,
    pub enabled: bool,
    pub affected_dependency_nodes: Vec<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ApprovalServiceError {
    Domain(ApprovalDomainError),
    InvalidEvidence(String),
    InvalidSelection(String),
    InvalidCandidateState(String),
    CandidateNotFound(ScopeIdentifier),
    IntentNotFound(OperationId),
    OperationIdPayloadMismatch(OperationId),
    GenerationCommit(GenerationCommitError),
    Workspace(WorkspaceError),
    SkillParse(SkillParseError),
    InvalidTargetPath(String),
    TargetIsSharedLibrary(String),
    TargetBelongsToOtherSeries(String),
    Io(String),
    StorageFailure(String),
    Interrupted(String),
}

impl fmt::Display for ApprovalServiceError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Domain(err) => err.fmt(formatter),
            Self::InvalidEvidence(msg) => write!(formatter, "bằng chứng không hợp lệ: {msg}"),
            Self::InvalidSelection(msg) => {
                write!(formatter, "lựa chọn phương án không hợp lệ: {msg}")
            }
            Self::InvalidCandidateState(msg) => {
                write!(
                    formatter,
                    "trạng thái đề xuất không cho phép chỉnh sửa: {msg}"
                )
            }
            Self::CandidateNotFound(id) => write!(formatter, "không tìm thấy đề xuất `{id}`"),
            Self::IntentNotFound(op) => write!(formatter, "không tìm thấy intent `{op}`"),
            Self::OperationIdPayloadMismatch(op) => write!(
                formatter,
                "mã thao tác `{op}` đã được dùng cho payload duyệt khác"
            ),
            Self::GenerationCommit(err) => err.fmt(formatter),
            Self::Workspace(err) => err.fmt(formatter),
            Self::SkillParse(err) => err.fmt(formatter),
            Self::InvalidTargetPath(path) => {
                write!(formatter, "đường dẫn Skill đích không hợp lệ: {path}")
            }
            Self::TargetIsSharedLibrary(path) => {
                write!(formatter, "từ chối ghi đè thư viện chung chỉ đọc: {path}")
            }
            Self::TargetBelongsToOtherSeries(path) => write!(
                formatter,
                "từ chối ghi sang tệp Skill thuộc bộ truyện khác: {path}"
            ),
            Self::Io(msg) => write!(formatter, "lỗi tệp Skill: {msg}"),
            Self::StorageFailure(msg) => write!(formatter, "lỗi lưu trữ duyệt: {msg}"),
            Self::Interrupted(msg) => write!(formatter, "thao tác bị gián đoạn: {msg}"),
        }
    }
}

impl std::error::Error for ApprovalServiceError {}

impl From<ApprovalDomainError> for ApprovalServiceError {
    fn from(value: ApprovalDomainError) -> Self {
        Self::Domain(value)
    }
}

impl From<GenerationCommitError> for ApprovalServiceError {
    fn from(value: GenerationCommitError) -> Self {
        Self::GenerationCommit(value)
    }
}

impl From<WorkspaceError> for ApprovalServiceError {
    fn from(value: WorkspaceError) -> Self {
        Self::Workspace(value)
    }
}

impl From<SkillParseError> for ApprovalServiceError {
    fn from(value: SkillParseError) -> Self {
        Self::SkillParse(value)
    }
}

/// Callback type for deterministic fault-injection hooks during Skill publication.
pub type SkillPublishHook<'a> =
    &'a mut dyn FnMut(&ApprovalIntentRecord) -> Result<(), ApprovalServiceError>;

/// Optional fault-injection hooks for deterministic crash/race tests (`TC10b`, `TC10d`, `TC10e`, `TC10g`).
#[derive(Default)]
pub struct SkillPublishHooks<'a> {
    pub after_intent_before_file: Option<SkillPublishHook<'a>>,
    pub before_replace_file: Option<SkillPublishHook<'a>>,
    pub after_file_before_activation: Option<SkillPublishHook<'a>>,
    pub after_activation_before_ack: Option<SkillPublishHook<'a>>,
}

/// Repository/service port for candidates (`P03-T08`), batch approval intents (`P03-T09`),
/// and Skill publication/external sync/recovery (`P03-T10`).
pub trait ApprovalRepository {
    /// Intake a proposal from any of the four sources (`context_prep`, `translation`, `review`, `research`).
    /// Never modifies active local Skill rules.
    fn submit_candidate(
        &self,
        submission: CandidateProposalSubmission,
    ) -> Result<CandidateSubmitOutcome, ApprovalServiceError>;

    /// Updates a candidate's choice/meaning/scope, bumping `version` and recording version history.
    fn update_candidate_choice(
        &self,
        series_id: &SeriesId,
        candidate_id: &ScopeIdentifier,
        selected_option_id: Option<String>,
        new_meaning_key: Option<String>,
        new_scope: Option<LocalSkillScope>,
        change_reason: &str,
    ) -> Result<CandidateRecord, ApprovalServiceError>;

    fn list_candidates(
        &self,
        series_id: &SeriesId,
    ) -> Result<Vec<CandidateRecord>, ApprovalServiceError>;

    fn get_candidate(
        &self,
        series_id: &SeriesId,
        candidate_id: &ScopeIdentifier,
    ) -> Result<Option<CandidateRecord>, ApprovalServiceError>;

    /// Atomic preflight + durable intent write (`pending_sync`). Never activates rules yet.
    fn confirm_approval_batch(
        &self,
        request: ApprovalBatchRequest,
        shared_library_roots: &[PathBuf],
        other_series_roots: &[PathBuf],
    ) -> Result<ApprovalBatchOutcome, ApprovalServiceError>;

    fn get_approval_intent(
        &self,
        operation_id: &OperationId,
    ) -> Result<Option<ApprovalIntentRecord>, ApprovalServiceError>;

    fn list_pending_approval_intents(
        &self,
        series_id: &SeriesId,
    ) -> Result<Vec<ApprovalIntentRecord>, ApprovalServiceError>;

    /// Executes publication/verification/single-transaction activation for a durable intent.
    fn publish_skill_intent(
        &self,
        operation_id: &OperationId,
        shared_library_roots: &[PathBuf],
        other_series_roots: &[PathBuf],
        hooks: SkillPublishHooks<'_>,
    ) -> Result<SkillPublishOutcome, ApprovalServiceError>;

    /// Reconciles all pending intents (called on reopen or watcher notification for `operation_id`).
    fn reconcile_pending_skill_intents(
        &self,
        series_id: &SeriesId,
        shared_library_roots: &[PathBuf],
        other_series_roots: &[PathBuf],
    ) -> Result<Vec<SkillPublishOutcome>, ApprovalServiceError>;

    /// Detects and applies clear external edits to the series-local Skill file (`Q13` / `TC10a`).
    fn sync_external_local_skill(
        &self,
        series_id: &SeriesId,
        relative_path: &str,
        operation_id: OperationId,
        expected_parent_generation: GenerationId,
        result_generation: GenerationId,
        approved_by: &str,
    ) -> Result<ExternalLocalSkillSyncOutcome, ApprovalServiceError>;

    /// Checks enabled shared library files for SHA-256 drift in the current series only (`TC10f`).
    fn check_shared_source_drift(
        &self,
        series_id: &SeriesId,
    ) -> Result<Vec<SharedSourceDriftItem>, ApprovalServiceError>;
}
