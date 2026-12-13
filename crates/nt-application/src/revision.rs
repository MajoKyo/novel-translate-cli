//! Application-level revision, state transition, and Markdown outbox ports.

use std::fmt;

pub use nt_domain::chapter_map::BlockUnitRange;
use nt_domain::draft_sync::SyncMarkerIssue;
pub use nt_domain::draft_template::{
    DraftProjectedUnit, DraftProjectionSpec, DraftTemplateError, render_draft_markdown,
};
pub use nt_domain::object::{ObjectHash, ObjectReference};
pub use nt_domain::revision::{
    AuthorKind, ExecutionState, OutboxJobId, OutboxProjectionPlan, ProjectionId, QualityState,
    RevisionAuthor, RevisionId, RevisionWriteRequest, SourceScopeAnchor, ThreeAxisState,
    TranslationUnitId, TranslationUnitKey, TranslationUnitKind, ValidityState,
};
use nt_domain::revision::{
    EditSourceGuardError, ExecutionEvent, QualityEvent, RevisionValidationError,
    StateTransitionError, ValidityEvent,
};
use nt_domain::workspace::GenerationCommitResult;
pub use nt_domain::workspace::{
    GenerationCommitError, GenerationId, OperationId, SeriesId, VolumeId,
};

use crate::object_store::ObjectStoreError;
use crate::workspace::WorkspaceError;

pub const MARKDOWN_OUTBOX_DEFERRED_NOTICE: &str = "Đã lưu bản dịch, chờ dựng Markdown";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OutboxJobStatus {
    Pending,
    Completed,
    PendingIoRetry,
    DeferredConflict,
    Superseded,
}

impl OutboxJobStatus {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Completed => "completed",
            Self::PendingIoRetry => "pending_io_retry",
            Self::DeferredConflict => "deferred_conflict",
            Self::Superseded => "superseded",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "pending" => Some(Self::Pending),
            "completed" => Some(Self::Completed),
            "pending_io_retry" => Some(Self::PendingIoRetry),
            "deferred_conflict" => Some(Self::DeferredConflict),
            "superseded" => Some(Self::Superseded),
            _ => None,
        }
    }

    pub const fn user_notice(self) -> &'static str {
        match self {
            Self::Pending => "Đã lưu bản dịch, đang chờ dựng Markdown",
            Self::Completed => "Đã lưu bản dịch và dựng Markdown",
            Self::PendingIoRetry => MARKDOWN_OUTBOX_DEFERRED_NOTICE,
            Self::DeferredConflict => {
                "Đã lưu bản dịch, tệp Markdown đã được sửa ngoài và đang giữ nguyên"
            }
            Self::Superseded => "Tác vụ dựng Markdown cũ đã được thay thế bởi revision mới hơn",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OutboxJobSnapshot {
    pub job_id: OutboxJobId,
    pub operation_id: OperationId,
    pub projection_id: ProjectionId,
    pub generation_id: GenerationId,
    pub target_relative_path: String,
    pub target_content_sha256: [u8; 32],
    pub expected_previous_file_sha256: Option<[u8; 32]>,
    pub status: OutboxJobStatus,
    pub last_error: Option<String>,
    pub updated_at_utc_ms: i64,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RevisionCommitOutcome {
    pub generation: GenerationCommitResult,
    pub revision_id: RevisionId,
    pub unit_id: TranslationUnitId,
    pub outbox: Option<OutboxJobSnapshot>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OutboxFlushOutcome {
    pub job_id: OutboxJobId,
    pub projection_id: ProjectionId,
    pub status: OutboxJobStatus,
    pub detail: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RevisionHistoryEntry {
    pub revision_id: RevisionId,
    pub parent_revision_id: Option<RevisionId>,
    pub generation_id: GenerationId,
    pub body_object: ObjectReference,
    pub body_utf8: String,
    pub author: RevisionAuthor,
    pub reason: String,
    pub quality_state: QualityState,
    pub created_at_utc_ms: i64,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TranslationUnitSnapshot {
    pub unit_id: TranslationUnitId,
    pub kind: TranslationUnitKind,
    pub scope: SourceScopeAnchor,
    pub unit_ranges: Vec<BlockUnitRange>,
    pub current: RevisionHistoryEntry,
    pub state: ThreeAxisState,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum UnitStateTransition {
    Quality(QualityEvent),
    Validity(ValidityEvent),
    Execution(ExecutionEvent),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StateTransitionWriteRequest {
    pub operation_id: OperationId,
    pub expected_parent_generation: GenerationId,
    pub result_generation: GenerationId,
    pub volume_id: VolumeId,
    pub unit_id: TranslationUnitId,
    pub transition: UnitStateTransition,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StateTransitionOutcome {
    pub generation: GenerationCommitResult,
    pub state: ThreeAxisState,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RevisionCommitError {
    Commit(GenerationCommitError),
    Validation(RevisionValidationError),
    StateTransition(StateTransitionError),
    SourceGuard(EditSourceGuardError),
    DraftTemplate(DraftTemplateError),
    ObjectIntegrity(String),
    Workspace(WorkspaceError),
    ParentRevisionMismatch,
    UnitNotFound,
    VolumeScopeMismatch,
    BodyObjectMismatch,
    StorageFailure,
}

impl From<GenerationCommitError> for RevisionCommitError {
    fn from(value: GenerationCommitError) -> Self {
        Self::Commit(value)
    }
}

impl From<RevisionValidationError> for RevisionCommitError {
    fn from(value: RevisionValidationError) -> Self {
        Self::Validation(value)
    }
}

impl From<StateTransitionError> for RevisionCommitError {
    fn from(value: StateTransitionError) -> Self {
        Self::StateTransition(value)
    }
}

impl From<EditSourceGuardError> for RevisionCommitError {
    fn from(value: EditSourceGuardError) -> Self {
        Self::SourceGuard(value)
    }
}

impl From<DraftTemplateError> for RevisionCommitError {
    fn from(value: DraftTemplateError) -> Self {
        Self::DraftTemplate(value)
    }
}

impl From<ObjectStoreError> for RevisionCommitError {
    fn from(value: ObjectStoreError) -> Self {
        match value {
            ObjectStoreError::CorruptObject
            | ObjectStoreError::ObjectConflict
            | ObjectStoreError::ObjectNotFound => Self::ObjectIntegrity(value.to_string()),
            ObjectStoreError::InvalidWorkspaceRoot
            | ObjectStoreError::UnsupportedFilesystem
            | ObjectStoreError::UnsupportedCapability
            | ObjectStoreError::Io(_) => Self::StorageFailure,
        }
    }
}

impl From<WorkspaceError> for RevisionCommitError {
    fn from(value: WorkspaceError) -> Self {
        Self::Workspace(value)
    }
}

impl fmt::Display for RevisionCommitError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Commit(err) => err.fmt(formatter),
            Self::Validation(err) => err.fmt(formatter),
            Self::StateTransition(err) => err.fmt(formatter),
            Self::SourceGuard(err) => err.fmt(formatter),
            Self::DraftTemplate(err) => err.fmt(formatter),
            Self::ObjectIntegrity(detail) => write!(formatter, "object integrity error: {detail}"),
            Self::Workspace(err) => write!(formatter, "workspace error: {err:?}"),
            Self::ParentRevisionMismatch => {
                formatter.write_str("parent_revision_id does not match unit current revision")
            }
            Self::UnitNotFound => formatter.write_str("target translation unit does not exist"),
            Self::VolumeScopeMismatch => formatter.write_str(
                "revision source scope does not match registered imported volume snapshot/mapping",
            ),
            Self::BodyObjectMismatch => {
                formatter.write_str("staged revision body digest/size does not match payload")
            }
            Self::StorageFailure => formatter.write_str("revision storage failure"),
        }
    }
}

impl std::error::Error for RevisionCommitError {}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RevisionReadError {
    Workspace(WorkspaceError),
    ObjectIntegrity(String),
    CorruptWorkspace,
    StorageFailure,
}

impl From<WorkspaceError> for RevisionReadError {
    fn from(value: WorkspaceError) -> Self {
        Self::Workspace(value)
    }
}

impl From<ObjectStoreError> for RevisionReadError {
    fn from(value: ObjectStoreError) -> Self {
        match value {
            ObjectStoreError::CorruptObject
            | ObjectStoreError::ObjectConflict
            | ObjectStoreError::ObjectNotFound => Self::ObjectIntegrity(value.to_string()),
            ObjectStoreError::InvalidWorkspaceRoot
            | ObjectStoreError::UnsupportedFilesystem
            | ObjectStoreError::UnsupportedCapability
            | ObjectStoreError::Io(_) => Self::StorageFailure,
        }
    }
}

impl fmt::Display for RevisionReadError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Workspace(err) => write!(formatter, "workspace error: {err:?}"),
            Self::ObjectIntegrity(detail) => write!(formatter, "object integrity error: {detail}"),
            Self::CorruptWorkspace => formatter.write_str("workspace revision data is corrupt"),
            Self::StorageFailure => formatter.write_str("revision read storage failure"),
        }
    }
}

impl std::error::Error for RevisionReadError {}

pub trait RevisionRepository {
    fn save_revision(
        &self,
        request: RevisionWriteRequest,
        body_utf8: &str,
    ) -> Result<RevisionCommitOutcome, RevisionCommitError>;

    fn transition_unit_state(
        &self,
        request: StateTransitionWriteRequest,
    ) -> Result<StateTransitionOutcome, RevisionCommitError>;

    fn reconcile_revision(
        &self,
        operation_id: &OperationId,
    ) -> Result<Option<RevisionCommitOutcome>, RevisionReadError>;

    fn flush_pending_outbox(&self) -> Result<Vec<OutboxFlushOutcome>, RevisionCommitError>;

    fn read_unit_snapshot(
        &self,
        volume_id: &VolumeId,
        unit_id: &TranslationUnitId,
    ) -> Result<Option<TranslationUnitSnapshot>, RevisionReadError>;

    fn read_unit_history(
        &self,
        volume_id: &VolumeId,
        unit_id: &TranslationUnitId,
    ) -> Result<Vec<RevisionHistoryEntry>, RevisionReadError>;

    fn read_outbox_jobs(&self) -> Result<Vec<OutboxJobSnapshot>, RevisionReadError>;
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SyncUnitResolution {
    Unchanged,
    UserChanged,
    CurrentChanged,
    Converged,
    Conflict,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SyncUnitPlan {
    pub unit_id: TranslationUnitId,
    pub kind: TranslationUnitKind,
    pub base_revision_id: RevisionId,
    pub current_revision_id: RevisionId,
    pub base_text: String,
    pub user_text: String,
    pub current_text: String,
    pub resolution: SyncUnitResolution,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RelinkSegmentReason {
    OrphanOutsideMarkers,
    UnclosedMarker,
    MismatchedClosingMarker,
    PreFirstMarkerWithEmptyPreamble,
    DuplicateUnitMarker,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RelinkCandidate {
    pub unit_id: TranslationUnitId,
    pub kind: TranslationUnitKind,
    pub current_revision_id: RevisionId,
    pub base_text: String,
    pub current_text: String,
    pub is_missing_from_file: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RelinkSegment {
    pub segment_key: String,
    pub start_line: usize,
    pub end_line: usize,
    pub hint_unit_id: Option<TranslationUnitId>,
    pub reason: RelinkSegmentReason,
    pub text: String,
    pub candidates: Vec<RelinkCandidate>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RelinkChoice {
    AssignUnit(TranslationUnitId),
    DiscardDuplicate,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RelinkAssignment {
    pub segment_key: String,
    pub choice: RelinkChoice,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SyncConflictChoice {
    KeepCurrent,
    UseUserDisk,
    UseCustomText(String),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SyncConflictDecision {
    pub unit_id: TranslationUnitId,
    pub choice: SyncConflictChoice,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SyncMarkdownPreviewRequest {
    pub volume_id: VolumeId,
    pub relative_path: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SyncMarkdownPreviewOutcome {
    pub projection_id: ProjectionId,
    pub chapter_anchor: String,
    pub relative_path: String,
    pub disk_sha256: [u8; 32],
    pub generation_id: GenerationId,
    pub unit_plans: Vec<SyncUnitPlan>,
    pub relink_segments: Vec<RelinkSegment>,
    pub marker_issues: Vec<SyncMarkerIssue>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SyncMarkdownConfirmRequest {
    pub operation_id: OperationId,
    pub expected_parent_generation: GenerationId,
    pub result_generation: GenerationId,
    pub volume_id: VolumeId,
    pub projection_id: ProjectionId,
    pub relative_path: String,
    pub expected_disk_sha256: [u8; 32],
    pub unit_expectations: Vec<(TranslationUnitId, RevisionId)>,
    pub conflict_decisions: Vec<SyncConflictDecision>,
    pub relink_assignments: Vec<RelinkAssignment>,
    pub author: RevisionAuthor,
    pub update_disk_projection: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SyncMarkdownConfirmOutcome {
    pub generation: GenerationCommitResult,
    pub created_revisions: Vec<(TranslationUnitId, RevisionId)>,
    pub new_projection_id: Option<ProjectionId>,
    pub disk_file_updated: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SyncMarkdownError {
    PathOutOfScope(String),
    DraftTemplate(DraftTemplateError),
    VolumeScopeMismatch { expected: VolumeId, found: VolumeId },
    SnapshotMismatch,
    MappingMismatch,
    ChapterAnchorMismatch,
    ProjectionNotFound,
    ReadonlyPreambleModified,
    UnresolvedConflicts,
    UnresolvedRelinks,
    UnresolvedMarkerIssues,
    InvalidRelinkTarget(String),
    DiskFileChangedSincePreview,
    CompetingRevisionChanged,
    StaleGeneration,
    Commit(RevisionCommitError),
    Read(RevisionReadError),
    Io(String),
}

impl From<DraftTemplateError> for SyncMarkdownError {
    fn from(value: DraftTemplateError) -> Self {
        Self::DraftTemplate(value)
    }
}

impl From<RevisionCommitError> for SyncMarkdownError {
    fn from(value: RevisionCommitError) -> Self {
        Self::Commit(value)
    }
}

impl From<RevisionReadError> for SyncMarkdownError {
    fn from(value: RevisionReadError) -> Self {
        Self::Read(value)
    }
}

impl fmt::Display for SyncMarkdownError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::PathOutOfScope(detail) => {
                write!(formatter, "path out of workspace scope: {detail}")
            }
            Self::DraftTemplate(err) => err.fmt(formatter),
            Self::VolumeScopeMismatch { expected, found } => write!(
                formatter,
                "markdown volume mismatch: expected {expected}, found {found}"
            ),
            Self::SnapshotMismatch => formatter
                .write_str("markdown epub_sha256 does not match registered volume snapshot"),
            Self::MappingMismatch => formatter
                .write_str("markdown mapping_version does not match registered volume mapping"),
            Self::ChapterAnchorMismatch => {
                formatter.write_str("markdown chapter_anchor does not match registered projection")
            }
            Self::ProjectionNotFound => {
                formatter.write_str("markdown projection-id is not registered in this workspace")
            }
            Self::ReadonlyPreambleModified => formatter.write_str(
                "read-only Markdown preamble changed externally; keeping disk bytes intact",
            ),
            Self::UnresolvedConflicts => {
                formatter.write_str("one or more units have unresolved 3-way merge conflicts")
            }
            Self::UnresolvedRelinks => formatter
                .write_str("missing or duplicate unit markers require manual target selection"),
            Self::UnresolvedMarkerIssues => formatter
                .write_str("syntax errors in unit markers must be fixed before sync confirmation"),
            Self::InvalidRelinkTarget(detail) => {
                write!(formatter, "invalid relink target: {detail}")
            }
            Self::DiskFileChangedSincePreview => {
                formatter.write_str("markdown file on disk changed after sync preview")
            }
            Self::CompetingRevisionChanged => {
                formatter.write_str("translation unit current revision changed after sync preview")
            }
            Self::StaleGeneration => {
                formatter.write_str("workspace generation changed before sync confirm")
            }
            Self::Commit(err) => err.fmt(formatter),
            Self::Read(err) => err.fmt(formatter),
            Self::Io(detail) => write!(formatter, "markdown sync I/O error: {detail}"),
        }
    }
}

impl std::error::Error for SyncMarkdownError {}

pub trait MarkdownSyncRepository {
    fn preview_markdown_sync(
        &self,
        request: SyncMarkdownPreviewRequest,
    ) -> Result<SyncMarkdownPreviewOutcome, SyncMarkdownError>;

    fn confirm_markdown_sync(
        &self,
        request: SyncMarkdownConfirmRequest,
    ) -> Result<SyncMarkdownConfirmOutcome, SyncMarkdownError>;
}

pub fn body_object_reference(body_utf8: &str) -> ObjectReference {
    ObjectReference {
        hash: ObjectHash::hash_bytes(body_utf8.as_bytes()),
        byte_len: body_utf8.len() as u64,
    }
}

pub fn derive_hex32_tag(domain: &[u8], parts: &[&[u8]]) -> String {
    let mut buf = Vec::with_capacity(domain.len() + 64);
    buf.extend_from_slice(domain);
    for part in parts {
        buf.extend_from_slice(&(part.len() as u64).to_le_bytes());
        buf.extend_from_slice(part);
    }
    let hex = ObjectHash::hash_bytes(&buf).to_hex();
    hex[..32].to_owned()
}
