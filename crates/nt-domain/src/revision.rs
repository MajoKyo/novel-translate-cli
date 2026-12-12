//! Pure domain contracts for immutable translation revisions and three-axis state.

use std::fmt;
use std::str::FromStr;

use crate::chapter_map::BlockUnitRange;
use crate::object::{ObjectHash, ObjectReference};
use crate::sha256::Sha256Hasher;
use crate::source_range::SourceBlockId;
use crate::workspace::{GenerationId, OperationId, SeriesId, VolumeId};

pub const MAX_REVISION_BODY_BYTES: usize = 16 * 1024 * 1024;
pub const MAX_AUTHOR_LABEL_BYTES: usize = 128;
pub const MAX_REASON_BYTES: usize = 512;
pub const MAX_CHAPTER_ANCHOR_BYTES: usize = 256;

const LOWER_HEX_32_LEN: usize = 32;
const LOWER_HEX_64_LEN: usize = 64;

macro_rules! hex32_id_type {
    ($name:ident, $label:literal) => {
        #[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
        pub struct $name(String);

        impl $name {
            pub fn parse(value: impl Into<String>) -> Result<Self, InvalidRevisionIdentifier> {
                let value = value.into();
                if value.len() != LOWER_HEX_32_LEN
                    || !value
                        .bytes()
                        .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
                {
                    return Err(InvalidRevisionIdentifier {
                        kind: $label,
                        reason: "must be 32 lowercase hexadecimal characters",
                    });
                }
                Ok(Self(value))
            }

            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str(&self.0)
            }
        }

        impl FromStr for $name {
            type Err = InvalidRevisionIdentifier;

            fn from_str(value: &str) -> Result<Self, Self::Err> {
                Self::parse(value)
            }
        }
    };
}

macro_rules! hash64_id_type {
    ($name:ident, $label:literal) => {
        #[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
        pub struct $name([u8; 32]);

        impl $name {
            pub const fn from_bytes(bytes: [u8; 32]) -> Self {
                Self(bytes)
            }

            pub const fn as_bytes(&self) -> &[u8; 32] {
                &self.0
            }

            pub fn to_hex(self) -> String {
                ObjectHash::from_bytes(self.0).to_hex()
            }

            pub fn parse(value: &str) -> Result<Self, InvalidRevisionIdentifier> {
                if value.len() != LOWER_HEX_64_LEN {
                    return Err(InvalidRevisionIdentifier {
                        kind: $label,
                        reason: "must be 64 lowercase hexadecimal characters",
                    });
                }
                let parsed = ObjectHash::parse(value).map_err(|_| InvalidRevisionIdentifier {
                    kind: $label,
                    reason: "must be 64 lowercase hexadecimal characters",
                })?;
                Ok(Self(*parsed.as_bytes()))
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str(&self.to_hex())
            }
        }

        impl FromStr for $name {
            type Err = InvalidRevisionIdentifier;

            fn from_str(value: &str) -> Result<Self, Self::Err> {
                Self::parse(value)
            }
        }
    };
}

hex32_id_type!(RevisionId, "revision_id");
hex32_id_type!(OutboxJobId, "outbox_job_id");
hash64_id_type!(TranslationUnitId, "translation_unit_id");
hash64_id_type!(ProjectionId, "projection_id");

#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct ExecutionTaskId(String);

impl ExecutionTaskId {
    pub fn parse(value: impl Into<String>) -> Result<Self, InvalidRevisionIdentifier> {
        let value = value.into();
        if value.is_empty()
            || value.len() > 64
            || !value
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
        {
            return Err(InvalidRevisionIdentifier {
                kind: "execution_task_id",
                reason: "must be 1..=64 safe ASCII identifier characters [A-Za-z0-9._-]",
            });
        }
        Ok(Self(value))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ExecutionTaskId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct InvalidRevisionIdentifier {
    pub kind: &'static str,
    pub reason: &'static str,
}

impl fmt::Display for InvalidRevisionIdentifier {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "invalid {}: {}", self.kind, self.reason)
    }
}

impl std::error::Error for InvalidRevisionIdentifier {}

/// Six-part immutable source identity required by P03-PR-01.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SourceScopeAnchor {
    pub series_id: SeriesId,
    pub volume_id: VolumeId,
    pub epub_sha256: [u8; 32],
    pub parser_version: String,
    pub mapping_version: [u8; 32],
}

impl SourceScopeAnchor {
    pub fn validate(&self) -> Result<(), RevisionValidationError> {
        if self.parser_version.trim().is_empty() || self.parser_version.len() > 128 {
            return Err(RevisionValidationError::InvalidParserVersion);
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum TranslationUnitKind {
    ChapterTitle,
    Body,
}

impl TranslationUnitKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ChapterTitle => "chapter-title",
            Self::Body => "body",
        }
    }

    pub fn parse(value: &str) -> Result<Self, RevisionValidationError> {
        match value {
            "chapter-title" => Ok(Self::ChapterTitle),
            "body" => Ok(Self::Body),
            _ => Err(RevisionValidationError::InvalidUnitKind),
        }
    }
}

/// Complete durable key for a translation unit anchored to exact mapped ranges.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TranslationUnitKey {
    pub scope: SourceScopeAnchor,
    pub kind: TranslationUnitKind,
    pub unit_ranges: Vec<BlockUnitRange>,
}

impl TranslationUnitKey {
    pub fn validate(&self) -> Result<(), RevisionValidationError> {
        self.scope.validate()?;
        ensure_valid_unit_ranges(&self.unit_ranges).map_err(RevisionValidationError::SourceGuard)
    }

    pub fn derive_unit_id(&self) -> Result<TranslationUnitId, RevisionValidationError> {
        self.validate()?;
        let mut hasher = Sha256Hasher::new();
        hasher.update(b"NT-TRANSLATION-UNIT-V1\0");
        hasher.update_len_prefixed(self.scope.series_id.as_str().as_bytes());
        hasher.update_len_prefixed(self.scope.volume_id.as_str().as_bytes());
        hasher.update(&self.scope.epub_sha256);
        hasher.update_len_prefixed(self.scope.parser_version.as_bytes());
        hasher.update(&self.scope.mapping_version);
        hasher.update_len_prefixed(self.kind.as_str().as_bytes());
        hasher.update(&(self.unit_ranges.len() as u64).to_be_bytes());
        for range in &self.unit_ranges {
            hasher.update_len_prefixed(range.canonical_path.as_bytes());
            hasher.update(range.block_id.as_bytes());
            hasher.update(&range.start.to_be_bytes());
            hasher.update(&range.end.to_be_bytes());
        }
        Ok(TranslationUnitId::from_bytes(hasher.finalize()))
    }

    pub fn unit_ranges_sha256(&self) -> Result<[u8; 32], RevisionValidationError> {
        ensure_valid_unit_ranges(&self.unit_ranges)
            .map_err(RevisionValidationError::SourceGuard)?;
        let mut hasher = Sha256Hasher::new();
        hasher.update(b"NT-UNIT-RANGES-V1\0");
        hasher.update(&(self.unit_ranges.len() as u64).to_be_bytes());
        for range in &self.unit_ranges {
            hasher.update_len_prefixed(range.canonical_path.as_bytes());
            hasher.update(range.block_id.as_bytes());
            hasher.update(&range.start.to_be_bytes());
            hasher.update(&range.end.to_be_bytes());
        }
        Ok(hasher.finalize())
    }
}

impl ProjectionId {
    pub fn derive(
        scope: &SourceScopeAnchor,
        chapter_anchor: &str,
    ) -> Result<Self, RevisionValidationError> {
        scope.validate()?;
        validate_chapter_anchor(chapter_anchor)?;
        let mut hasher = Sha256Hasher::new();
        hasher.update(b"NT-PROJECTION-V1\0");
        hasher.update_len_prefixed(scope.series_id.as_str().as_bytes());
        hasher.update_len_prefixed(scope.volume_id.as_str().as_bytes());
        hasher.update(&scope.epub_sha256);
        hasher.update_len_prefixed(scope.parser_version.as_bytes());
        hasher.update(&scope.mapping_version);
        hasher.update_len_prefixed(chapter_anchor.as_bytes());
        Ok(Self::from_bytes(hasher.finalize()))
    }
}

pub fn validate_chapter_anchor(anchor: &str) -> Result<(), RevisionValidationError> {
    if anchor.trim().is_empty()
        || anchor.len() > MAX_CHAPTER_ANCHOR_BYTES
        || anchor.contains('\n')
        || anchor.contains('\r')
        || anchor.contains("-->")
    {
        return Err(RevisionValidationError::InvalidChapterAnchor);
    }
    Ok(())
}

/// UI read->edit location candidate checked before allowing edit/save mode.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EditSourceLocationCheck {
    pub display_label: String,
    pub canonical_path: Option<String>,
    pub block_id: Option<SourceBlockId>,
    pub start: Option<u32>,
    pub end: Option<u32>,
}

/// Enforces P03-PR-01 at the read->edit boundary so rows lacking block or range cannot save.
pub fn validate_editable_locations(
    locations: &[EditSourceLocationCheck],
) -> Result<Vec<BlockUnitRange>, EditSourceGuardError> {
    if locations.is_empty() {
        return Err(EditSourceGuardError::EmptyUnitRanges);
    }
    let mut ranges = Vec::with_capacity(locations.len());
    for entry in locations {
        let label = entry.display_label.clone();
        let canonical_path = entry
            .canonical_path
            .as_deref()
            .filter(|value| !value.trim().is_empty())
            .ok_or_else(|| EditSourceGuardError::MissingCanonicalPath {
                label: label.clone(),
            })?;
        let block_id = entry
            .block_id
            .ok_or_else(|| EditSourceGuardError::MissingSourceBlock {
                label: label.clone(),
            })?;
        let (Some(start), Some(end)) = (entry.start, entry.end) else {
            return Err(EditSourceGuardError::MissingSourceRange { label });
        };
        if start >= end {
            return Err(EditSourceGuardError::InvalidSourceRange { label, start, end });
        }
        ranges.push(BlockUnitRange {
            canonical_path: canonical_path.to_owned(),
            block_id,
            start,
            end,
        });
    }
    Ok(ranges)
}

pub fn ensure_valid_unit_ranges(ranges: &[BlockUnitRange]) -> Result<(), EditSourceGuardError> {
    if ranges.is_empty() {
        return Err(EditSourceGuardError::EmptyUnitRanges);
    }
    for (index, range) in ranges.iter().enumerate() {
        let label = format!("range[{index}]");
        if range.canonical_path.trim().is_empty() {
            return Err(EditSourceGuardError::MissingCanonicalPath { label });
        }
        if range.start >= range.end {
            return Err(EditSourceGuardError::InvalidSourceRange {
                label,
                start: range.start,
                end: range.end,
            });
        }
    }
    Ok(())
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum EditSourceGuardError {
    EmptyUnitRanges,
    MissingCanonicalPath { label: String },
    MissingSourceBlock { label: String },
    MissingSourceRange { label: String },
    InvalidSourceRange { label: String, start: u32, end: u32 },
}

impl fmt::Display for EditSourceGuardError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyUnitRanges => {
                formatter.write_str("source location has no mapped unit ranges to verify")
            }
            Self::MissingCanonicalPath { label } => {
                write!(
                    formatter,
                    "location '{label}' is missing canonical source path"
                )
            }
            Self::MissingSourceBlock { label } => {
                write!(
                    formatter,
                    "location '{label}' is missing SourceBlockId anchor"
                )
            }
            Self::MissingSourceRange { label } => {
                write!(
                    formatter,
                    "location '{label}' is missing [start, end) unit range"
                )
            }
            Self::InvalidSourceRange { label, start, end } => write!(
                formatter,
                "location '{label}' has invalid source range [{start}, {end})"
            ),
        }
    }
}

impl std::error::Error for EditSourceGuardError {}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AuthorKind {
    Human,
    Translator,
    SystemSync,
}

impl AuthorKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Human => "human",
            Self::Translator => "translator",
            Self::SystemSync => "system-sync",
        }
    }

    pub fn parse(value: &str) -> Result<Self, RevisionValidationError> {
        match value {
            "human" => Ok(Self::Human),
            "translator" => Ok(Self::Translator),
            "system-sync" => Ok(Self::SystemSync),
            _ => Err(RevisionValidationError::InvalidAuthor),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RevisionAuthor {
    pub kind: AuthorKind,
    pub label: String,
}

impl RevisionAuthor {
    pub fn validate(&self) -> Result<(), RevisionValidationError> {
        if self.label.trim().is_empty() || self.label.len() > MAX_AUTHOR_LABEL_BYTES {
            return Err(RevisionValidationError::InvalidAuthor);
        }
        Ok(())
    }
}

/// Structured review basis required before promoting QualityState to Approved.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReviewEvidence {
    pub review_id: String,
    pub target_revision: RevisionId,
    pub verifier_label: String,
    pub basis_refs: Vec<String>,
}

impl ReviewEvidence {
    pub fn validate(&self) -> Result<(), StateTransitionError> {
        if self.review_id.trim().is_empty() || self.verifier_label.trim().is_empty() {
            return Err(StateTransitionError::MissingReviewEvidence(
                "review_id and verifier_label are required",
            ));
        }
        if self.basis_refs.is_empty() || self.basis_refs.iter().any(|entry| entry.trim().is_empty())
        {
            return Err(StateTransitionError::MissingReviewEvidence(
                "at least one non-empty basis reference is required",
            ));
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum QualityState {
    PendingReview,
    Approved(ReviewEvidence),
    Rejected { review_id: String, reason: String },
    Superseded { replaced_by: RevisionId },
}

impl QualityState {
    pub const fn kind_str(&self) -> &'static str {
        match self {
            Self::PendingReview => "pending_review",
            Self::Approved(_) => "approved",
            Self::Rejected { .. } => "rejected",
            Self::Superseded { .. } => "superseded",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum InvalidationReason {
    SourceChanged {
        summary: String,
    },
    ContextChanged {
        reference_id: String,
        summary: String,
    },
    ScopeChanged {
        summary: String,
    },
    DependencyPending {
        reference_id: String,
        summary: String,
    },
}

impl InvalidationReason {
    pub fn validate(&self) -> Result<(), StateTransitionError> {
        let non_empty = match self {
            Self::SourceChanged { summary } | Self::ScopeChanged { summary } => {
                !summary.trim().is_empty()
            }
            Self::ContextChanged {
                reference_id,
                summary,
            }
            | Self::DependencyPending {
                reference_id,
                summary,
            } => !reference_id.trim().is_empty() && !summary.trim().is_empty(),
        };
        if !non_empty {
            return Err(StateTransitionError::InvalidTransitionInput(
                "invalidation reason fields must be non-empty",
            ));
        }
        Ok(())
    }

    pub fn stable_tag(&self) -> String {
        match self {
            Self::SourceChanged { summary } => format!("source:{summary}"),
            Self::ContextChanged {
                reference_id,
                summary,
            } => format!("context:{reference_id}:{summary}"),
            Self::ScopeChanged { summary } => format!("scope:{summary}"),
            Self::DependencyPending {
                reference_id,
                summary,
            } => format!("dependency:{reference_id}:{summary}"),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ValidityState {
    Valid,
    NeedsRevalidation { reasons: Vec<InvalidationReason> },
}

impl ValidityState {
    pub const fn kind_str(&self) -> &'static str {
        match self {
            Self::Valid => "valid",
            Self::NeedsRevalidation { .. } => "needs_revalidation",
        }
    }
}

/// Execution axis modeled in pure domain + minimal M3 persistence (P03-PR-13).
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ExecutionState {
    Idle,
    Queued {
        task_id: ExecutionTaskId,
    },
    Running {
        task_id: ExecutionTaskId,
    },
    Paused {
        task_id: ExecutionTaskId,
        reason: String,
    },
    Failed {
        task_id: ExecutionTaskId,
        reason: String,
    },
}

impl ExecutionState {
    pub const fn kind_str(&self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Queued { .. } => "queued",
            Self::Running { .. } => "running",
            Self::Paused { .. } => "paused",
            Self::Failed { .. } => "failed",
        }
    }

    pub fn task_id(&self) -> Option<&ExecutionTaskId> {
        match self {
            Self::Idle => None,
            Self::Queued { task_id }
            | Self::Running { task_id }
            | Self::Paused { task_id, .. }
            | Self::Failed { task_id, .. } => Some(task_id),
        }
    }

    pub fn reason(&self) -> Option<&str> {
        match self {
            Self::Paused { reason, .. } | Self::Failed { reason, .. } => Some(reason.as_str()),
            Self::Idle | Self::Queued { .. } | Self::Running { .. } => None,
        }
    }
}

/// Independent three-axis state bound to a unit's current revision.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ThreeAxisState {
    pub current_revision: RevisionId,
    pub quality: QualityState,
    pub validity: ValidityState,
    pub execution: ExecutionState,
    pub has_valid_coverage: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum QualityEvent {
    Approve {
        expected_revision: RevisionId,
        evidence: ReviewEvidence,
    },
    Reject {
        expected_revision: RevisionId,
        review_id: String,
        reason: String,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ValidityEvent {
    MarkNeedsRevalidation {
        reason: InvalidationReason,
    },
    MarkValid {
        expected_revision: RevisionId,
        resolution_id: String,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ExecutionEvent {
    Enqueue {
        task_id: ExecutionTaskId,
    },
    Start {
        task_id: ExecutionTaskId,
    },
    Pause {
        task_id: ExecutionTaskId,
        reason: String,
    },
    Resume {
        task_id: ExecutionTaskId,
    },
    Fail {
        task_id: ExecutionTaskId,
        reason: String,
    },
    Complete {
        task_id: ExecutionTaskId,
    },
    Cancel {
        task_id: ExecutionTaskId,
    },
    ResetIdle,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum StateTransitionError {
    StaleRevision {
        expected: RevisionId,
        actual: RevisionId,
    },
    EvidenceTargetMismatch {
        evidence_target: RevisionId,
        actual: RevisionId,
    },
    SupersededRevision,
    MissingSourceCoverage,
    MissingReviewEvidence(&'static str),
    InvalidQualityStateTransition(&'static str),
    InvalidExecutionTransition(&'static str),
    InvalidTransitionInput(&'static str),
}

impl fmt::Display for StateTransitionError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::StaleRevision { expected, actual } => write!(
                formatter,
                "transition targets revision {expected}, but current revision is {actual}"
            ),
            Self::EvidenceTargetMismatch {
                evidence_target,
                actual,
            } => write!(
                formatter,
                "review evidence targets revision {evidence_target}, expected {actual}"
            ),
            Self::SupersededRevision => {
                formatter.write_str("cannot transition quality of a superseded revision")
            }
            Self::MissingSourceCoverage => formatter
                .write_str("cannot approve or validate unit without complete source coverage"),
            Self::MissingReviewEvidence(detail) => {
                write!(formatter, "missing review evidence: {detail}")
            }
            Self::InvalidQualityStateTransition(detail) => {
                write!(formatter, "invalid quality transition: {detail}")
            }
            Self::InvalidExecutionTransition(detail) => {
                write!(formatter, "invalid execution transition: {detail}")
            }
            Self::InvalidTransitionInput(detail) => {
                write!(formatter, "invalid transition input: {detail}")
            }
        }
    }
}

impl std::error::Error for StateTransitionError {}

impl ThreeAxisState {
    pub fn new_for_revision(current_revision: RevisionId, has_valid_coverage: bool) -> Self {
        Self {
            current_revision,
            quality: QualityState::PendingReview,
            validity: ValidityState::Valid,
            execution: ExecutionState::Idle,
            has_valid_coverage,
        }
    }

    /// Transitions ONLY the Quality axis after checking coverage, current revision, and evidence.
    pub fn apply_quality_event(&mut self, event: QualityEvent) -> Result<(), StateTransitionError> {
        match event {
            QualityEvent::Approve {
                expected_revision,
                evidence,
            } => {
                self.require_matching_revision(&expected_revision)?;
                if matches!(self.quality, QualityState::Superseded { .. }) {
                    return Err(StateTransitionError::SupersededRevision);
                }
                if matches!(self.quality, QualityState::Rejected { .. }) {
                    return Err(StateTransitionError::InvalidQualityStateTransition(
                        "rejected revision requires a new revision before approval",
                    ));
                }
                if !self.has_valid_coverage {
                    return Err(StateTransitionError::MissingSourceCoverage);
                }
                evidence.validate()?;
                if evidence.target_revision != self.current_revision {
                    return Err(StateTransitionError::EvidenceTargetMismatch {
                        evidence_target: evidence.target_revision,
                        actual: self.current_revision.clone(),
                    });
                }
                self.quality = QualityState::Approved(evidence);
                Ok(())
            }
            QualityEvent::Reject {
                expected_revision,
                review_id,
                reason,
            } => {
                self.require_matching_revision(&expected_revision)?;
                if matches!(self.quality, QualityState::Superseded { .. }) {
                    return Err(StateTransitionError::SupersededRevision);
                }
                if review_id.trim().is_empty() || reason.trim().is_empty() {
                    return Err(StateTransitionError::InvalidTransitionInput(
                        "review_id and rejection reason are required",
                    ));
                }
                self.quality = QualityState::Rejected { review_id, reason };
                Ok(())
            }
        }
    }

    /// Transitions ONLY the Validity axis; Quality and Execution remain independent.
    pub fn apply_validity_event(
        &mut self,
        event: ValidityEvent,
    ) -> Result<(), StateTransitionError> {
        match event {
            ValidityEvent::MarkNeedsRevalidation { reason } => {
                reason.validate()?;
                match &mut self.validity {
                    ValidityState::Valid => {
                        self.validity = ValidityState::NeedsRevalidation {
                            reasons: vec![reason],
                        };
                    }
                    ValidityState::NeedsRevalidation { reasons } => {
                        if !reasons.contains(&reason) {
                            reasons.push(reason);
                        }
                    }
                }
                Ok(())
            }
            ValidityEvent::MarkValid {
                expected_revision,
                resolution_id,
            } => {
                self.require_matching_revision(&expected_revision)?;
                if resolution_id.trim().is_empty() {
                    return Err(StateTransitionError::InvalidTransitionInput(
                        "resolution_id is required when marking unit valid",
                    ));
                }
                if !self.has_valid_coverage {
                    return Err(StateTransitionError::MissingSourceCoverage);
                }
                self.validity = ValidityState::Valid;
                Ok(())
            }
        }
    }

    /// Transitions ONLY the Execution axis; Quality and Validity remain independent.
    pub fn apply_execution_event(
        &mut self,
        event: ExecutionEvent,
    ) -> Result<(), StateTransitionError> {
        let next = match (&self.execution, event) {
            (
                ExecutionState::Idle | ExecutionState::Failed { .. },
                ExecutionEvent::Enqueue { task_id },
            ) => ExecutionState::Queued { task_id },
            (_, ExecutionEvent::Enqueue { .. }) => {
                return Err(StateTransitionError::InvalidExecutionTransition(
                    "cannot enqueue while an execution task is active or paused",
                ));
            }
            (ExecutionState::Queued { task_id: active }, ExecutionEvent::Start { task_id })
                if *active == task_id =>
            {
                ExecutionState::Running { task_id }
            }
            (_, ExecutionEvent::Start { .. }) => {
                return Err(StateTransitionError::InvalidExecutionTransition(
                    "start requires matching queued task",
                ));
            }
            (
                ExecutionState::Queued { task_id: active }
                | ExecutionState::Running { task_id: active },
                ExecutionEvent::Pause { task_id, reason },
            ) if *active == task_id => {
                if reason.trim().is_empty() {
                    return Err(StateTransitionError::InvalidTransitionInput(
                        "pause reason must not be empty",
                    ));
                }
                ExecutionState::Paused { task_id, reason }
            }
            (_, ExecutionEvent::Pause { .. }) => {
                return Err(StateTransitionError::InvalidExecutionTransition(
                    "pause requires matching queued or running task",
                ));
            }
            (
                ExecutionState::Paused {
                    task_id: active, ..
                },
                ExecutionEvent::Resume { task_id },
            ) if *active == task_id => ExecutionState::Running { task_id },
            (_, ExecutionEvent::Resume { .. }) => {
                return Err(StateTransitionError::InvalidExecutionTransition(
                    "resume requires matching paused task",
                ));
            }
            (
                ExecutionState::Queued { task_id: active }
                | ExecutionState::Running { task_id: active }
                | ExecutionState::Paused {
                    task_id: active, ..
                },
                ExecutionEvent::Fail { task_id, reason },
            ) if *active == task_id => {
                if reason.trim().is_empty() {
                    return Err(StateTransitionError::InvalidTransitionInput(
                        "failure reason must not be empty",
                    ));
                }
                ExecutionState::Failed { task_id, reason }
            }
            (_, ExecutionEvent::Fail { .. }) => {
                return Err(StateTransitionError::InvalidExecutionTransition(
                    "fail requires matching queued, running, or paused task",
                ));
            }
            (ExecutionState::Running { task_id: active }, ExecutionEvent::Complete { task_id })
                if *active == task_id =>
            {
                ExecutionState::Idle
            }
            (_, ExecutionEvent::Complete { .. }) => {
                return Err(StateTransitionError::InvalidExecutionTransition(
                    "complete requires matching running task",
                ));
            }
            (
                ExecutionState::Queued { task_id: active }
                | ExecutionState::Running { task_id: active }
                | ExecutionState::Paused {
                    task_id: active, ..
                },
                ExecutionEvent::Cancel { task_id },
            ) if *active == task_id => ExecutionState::Idle,
            (_, ExecutionEvent::Cancel { .. }) => {
                return Err(StateTransitionError::InvalidExecutionTransition(
                    "cancel requires matching queued, running, or paused task",
                ));
            }
            (ExecutionState::Idle | ExecutionState::Failed { .. }, ExecutionEvent::ResetIdle) => {
                ExecutionState::Idle
            }
            (_, ExecutionEvent::ResetIdle) => {
                return Err(StateTransitionError::InvalidExecutionTransition(
                    "cannot reset execution directly while task is active or paused",
                ));
            }
        };
        self.execution = next;
        Ok(())
    }

    fn require_matching_revision(&self, expected: &RevisionId) -> Result<(), StateTransitionError> {
        if *expected != self.current_revision {
            return Err(StateTransitionError::StaleRevision {
                expected: expected.clone(),
                actual: self.current_revision.clone(),
            });
        }
        Ok(())
    }
}

/// Optional Markdown outbox emission plan attached atomically to a revision commit.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OutboxProjectionPlan {
    pub job_id: OutboxJobId,
    pub projection_id: ProjectionId,
    pub chapter_anchor: String,
    pub target_relative_path: String,
    pub readonly_preamble_sha256: [u8; 32],
    pub target_content_sha256: [u8; 32],
    pub expected_previous_file_sha256: Option<[u8; 32]>,
    pub units: Vec<OutboxProjectedUnit>,
    pub rendered_markdown: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OutboxProjectedUnit {
    pub unit_id: TranslationUnitId,
    pub base_revision_id: RevisionId,
    pub rendered_unit_sha256: [u8; 32],
}

/// Typed storage-independent request to atomically commit one immutable revision + outbox job.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RevisionWriteRequest {
    pub operation_id: OperationId,
    pub expected_parent_generation: GenerationId,
    pub result_generation: GenerationId,
    pub unit_key: TranslationUnitKey,
    pub unit_id: TranslationUnitId,
    pub revision_id: RevisionId,
    pub parent_revision_id: Option<RevisionId>,
    pub body_object: ObjectReference,
    pub author: RevisionAuthor,
    pub reason: String,
    pub attached_objects: Vec<ObjectReference>,
    pub outbox: Option<OutboxProjectionPlan>,
}

impl RevisionWriteRequest {
    pub fn validate(&self) -> Result<(), RevisionValidationError> {
        if self.expected_parent_generation == self.result_generation
            || self.result_generation.as_str() == "g0"
        {
            return Err(RevisionValidationError::InvalidGenerationPair);
        }
        let derived_unit_id = self.unit_key.derive_unit_id()?;
        if derived_unit_id != self.unit_id {
            return Err(RevisionValidationError::UnitIdMismatch);
        }
        if self.parent_revision_id.as_ref() == Some(&self.revision_id) {
            return Err(RevisionValidationError::SelfParentRevision);
        }
        if self.body_object.byte_len == 0
            || self.body_object.byte_len > MAX_REVISION_BODY_BYTES as u64
        {
            return Err(RevisionValidationError::InvalidBodySize);
        }
        self.author.validate()?;
        if self.reason.trim().is_empty() || self.reason.len() > MAX_REASON_BYTES {
            return Err(RevisionValidationError::InvalidReason);
        }
        if let Some(outbox) = &self.outbox {
            outbox.validate(&self.unit_key.scope)?;
            let matching_unit = outbox.units.iter().find(|u| u.unit_id == self.unit_id);
            let Some(unit_entry) = matching_unit else {
                return Err(RevisionValidationError::OutboxUnitRevisionMismatch);
            };
            if unit_entry.base_revision_id != self.revision_id {
                return Err(RevisionValidationError::OutboxUnitRevisionMismatch);
            }
        }
        Ok(())
    }
}

impl OutboxProjectionPlan {
    pub fn validate(&self, scope: &SourceScopeAnchor) -> Result<(), RevisionValidationError> {
        let derived = ProjectionId::derive(scope, &self.chapter_anchor)?;
        if derived != self.projection_id {
            return Err(RevisionValidationError::ProjectionIdMismatch);
        }
        validate_relative_workspace_path(&self.target_relative_path)?;
        if self.units.is_empty() {
            return Err(RevisionValidationError::EmptyProjectionUnits);
        }
        let mut seen = std::collections::BTreeSet::new();
        for unit in &self.units {
            if !seen.insert(unit.unit_id) {
                return Err(RevisionValidationError::DuplicateProjectionUnit);
            }
        }
        Ok(())
    }
}

pub fn validate_relative_workspace_path(path: &str) -> Result<(), RevisionValidationError> {
    if path.is_empty()
        || path.len() > 512
        || path.starts_with('/')
        || path.contains('\\')
        || path.bytes().any(|b| {
            b < 0x20 || b == 0x7f || matches!(b, b'<' | b'>' | b'"' | b'|' | b'?' | b'*' | b':')
        })
    {
        return Err(RevisionValidationError::InvalidTargetRelativePath);
    }
    for segment in path.split('/') {
        if segment.is_empty()
            || segment == "."
            || segment == ".."
            || segment.ends_with('.')
            || segment.ends_with(' ')
            || is_windows_reserved_device_name(segment)
        {
            return Err(RevisionValidationError::InvalidTargetRelativePath);
        }
    }
    Ok(())
}

fn is_windows_reserved_device_name(segment: &str) -> bool {
    let stem = segment.split('.').next().unwrap_or(segment);
    let upper = stem.to_ascii_uppercase();
    matches!(
        upper.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RevisionValidationError {
    InvalidParserVersion,
    InvalidUnitKind,
    InvalidChapterAnchor,
    InvalidAuthor,
    InvalidReason,
    InvalidGenerationPair,
    UnitIdMismatch,
    ProjectionIdMismatch,
    OutboxUnitRevisionMismatch,
    DuplicateProjectionUnit,
    SelfParentRevision,
    InvalidBodySize,
    EmptyProjectionUnits,
    InvalidTargetRelativePath,
    SourceGuard(EditSourceGuardError),
}

impl fmt::Display for RevisionValidationError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidParserVersion => {
                formatter.write_str("parser_version must be 1..=128 non-whitespace bytes")
            }
            Self::InvalidUnitKind => formatter.write_str("unsupported translation unit kind"),
            Self::InvalidChapterAnchor => {
                formatter.write_str("chapter_anchor must be a single-line non-empty identifier")
            }
            Self::InvalidAuthor => formatter.write_str("revision author label is invalid"),
            Self::InvalidReason => formatter.write_str("revision reason must be 1..=512 bytes"),
            Self::InvalidGenerationPair => {
                formatter.write_str("result generation must advance beyond expected parent")
            }
            Self::UnitIdMismatch => {
                formatter.write_str("translation_unit_id does not match canonical six-part key")
            }
            Self::ProjectionIdMismatch => {
                formatter.write_str("projection_id does not match scope and chapter anchor")
            }
            Self::OutboxUnitRevisionMismatch => formatter.write_str(
                "outbox projection must reference the committed unit_id with its new revision_id",
            ),
            Self::DuplicateProjectionUnit => {
                formatter.write_str("outbox projection must not contain duplicate unit_id entries")
            }
            Self::SelfParentRevision => {
                formatter.write_str("revision cannot name itself as parent_revision_id")
            }
            Self::InvalidBodySize => {
                formatter.write_str("revision body size must be within 1..=16 MiB")
            }
            Self::EmptyProjectionUnits => {
                formatter.write_str("outbox projection plan must include at least one unit")
            }
            Self::InvalidTargetRelativePath => {
                formatter.write_str("target_relative_path must stay cleanly inside the workspace")
            }
            Self::SourceGuard(error) => error.fmt(formatter),
        }
    }
}

impl std::error::Error for RevisionValidationError {}
