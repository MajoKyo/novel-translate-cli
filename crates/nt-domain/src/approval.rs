//! Pure domain contracts for candidate aggregation (`P03-T08` / `P03-D06`),
//! atomic approval batch preflight (`P03-T09` / `P03-D07` / `DB-16`), and
//! three-way local Skill merge/sync (`P03-T10` / `Q13`).

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use crate::dependency::ScopeIdentifier;
use crate::revision::{RevisionId, TranslationUnitId};
use crate::sha256::Sha256Hasher;
use crate::skills::{
    ConfirmedLocalSkillDocument, LocalSkillEntry, LocalSkillPayload, LocalSkillScope,
    LocalSkillSectionKind, SKILL_FORMAT_VERSION, parse_and_preview_local_skill,
    render_local_skill_markdown, sha256_bytes, sha256_hex,
};
use crate::workspace::{GenerationId, OperationId, SeriesId, VolumeId};

// =============================================================================
// P03-T08: Unified Candidate Intake, Aggregation, Replay Dedup & Versioning
// =============================================================================

/// Four logical upstream producers feeding the single candidate list per series.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum CandidateSourceKind {
    ContextPrep,
    Translation,
    Review,
    Research,
}

impl CandidateSourceKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ContextPrep => "context_prep",
            Self::Translation => "translation",
            Self::Review => "review",
            Self::Research => "research",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "context_prep" | "context-prep" | "context" => Some(Self::ContextPrep),
            "translation" | "translate" => Some(Self::Translation),
            "review" => Some(Self::Review),
            "research" => Some(Self::Research),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum CandidateCategory {
    Style,
    Character,
    Term,
    Place,
    Addressing,
    Exception,
}

impl CandidateCategory {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Style => "style",
            Self::Character => "character",
            Self::Term => "term",
            Self::Place => "place",
            Self::Addressing => "addressing",
            Self::Exception => "exception",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "style" => Some(Self::Style),
            "character" | "characters" => Some(Self::Character),
            "term" | "terms" => Some(Self::Term),
            "place" | "places" => Some(Self::Place),
            "addressing" => Some(Self::Addressing),
            "exception" | "exceptions" => Some(Self::Exception),
            _ => None,
        }
    }

    pub const fn to_section_kind(self) -> LocalSkillSectionKind {
        match self {
            Self::Style => LocalSkillSectionKind::Style,
            Self::Character => LocalSkillSectionKind::CharactersAndAliases,
            Self::Term => LocalSkillSectionKind::TermsAndTitles,
            Self::Place => LocalSkillSectionKind::Places,
            Self::Addressing => LocalSkillSectionKind::Addressing,
            Self::Exception => LocalSkillSectionKind::Exceptions,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum CandidateStatus {
    Pending,
    NeedsClarification,
    Promoted,
    Rejected,
}

impl CandidateStatus {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::NeedsClarification => "needs_clarification",
            Self::Promoted => "promoted",
            Self::Rejected => "rejected",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "pending" => Some(Self::Pending),
            "needs_clarification" => Some(Self::NeedsClarification),
            "promoted" => Some(Self::Promoted),
            "rejected" => Some(Self::Rejected),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CandidateChoiceOption {
    pub option_id: String,
    pub label: String,
    pub translated_value: String,
    pub rationale: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CandidateEvidence {
    pub source_kind: CandidateSourceKind,
    pub evidence_id: String,
    pub volume_id: VolumeId,
    pub unit_id: TranslationUnitId,
    pub revision_id: Option<RevisionId>,
    pub chapter_anchor: String,
    pub scene_milestone: Option<String>,
    pub canonical_path: String,
    pub block_id: [u8; 32],
    pub unit_start: usize,
    pub unit_end: usize,
    pub epub_sha256: [u8; 32],
    pub parser_version: String,
    pub mapping_version: [u8; 32],
    pub quote_utf8: String,
    /// Optional snapshot text at `[unit_start..unit_end]` provided by the caller/store for quote verification.
    pub expected_source_text: Option<String>,
    pub rationale: String,
}

impl CandidateEvidence {
    /// Deterministic replay deduplication key (source, evidence, unit, revision, range, quote hash).
    pub fn dedup_key(&self) -> String {
        let mut hasher = Sha256Hasher::new();
        hash_len_prefixed(&mut hasher, b"nt-p03-cand-occ-v1");
        hash_len_prefixed(&mut hasher, self.source_kind.as_str().as_bytes());
        hash_len_prefixed(&mut hasher, self.evidence_id.trim().as_bytes());
        hash_len_prefixed(&mut hasher, self.volume_id.as_str().as_bytes());
        hash_len_prefixed(&mut hasher, self.unit_id.as_bytes());
        match &self.revision_id {
            Some(rev) => {
                hash_len_prefixed(&mut hasher, b"rev");
                hash_len_prefixed(&mut hasher, rev.as_str().as_bytes());
            }
            None => hash_len_prefixed(&mut hasher, b"no-rev"),
        }
        hash_len_prefixed(&mut hasher, &self.block_id);
        hash_len_prefixed(&mut hasher, &(self.unit_start as u64).to_be_bytes());
        hash_len_prefixed(&mut hasher, &(self.unit_end as u64).to_be_bytes());
        hash_len_prefixed(&mut hasher, &self.epub_sha256);
        hash_len_prefixed(&mut hasher, self.parser_version.trim().as_bytes());
        hash_len_prefixed(&mut hasher, &self.mapping_version);
        hash_len_prefixed(&mut hasher, &sha256_bytes(self.quote_utf8.as_bytes()));
        let digest = hasher.finalize();
        format!(
            "occ-{}",
            crate::object::ObjectHash::from_bytes(digest).to_hex()
        )
    }
}

/// Validates quote/range integrity against source snapshot evidence (`TC08c`).
pub fn validate_candidate_evidence(evidence: &CandidateEvidence) -> Result<(), String> {
    if evidence.evidence_id.trim().is_empty() {
        return Err("thiếu evidence_id".to_owned());
    }
    if evidence.canonical_path.trim().is_empty() {
        return Err("thiếu canonical_path".to_owned());
    }
    if evidence.chapter_anchor.trim().is_empty() {
        return Err("thiếu chapter_anchor".to_owned());
    }
    if evidence.parser_version.trim().is_empty() {
        return Err("thiếu parser_version".to_owned());
    }
    if evidence.unit_end <= evidence.unit_start {
        return Err("khoảng nguồn không hợp lệ (unit_end <= unit_start)".to_owned());
    }
    if evidence.quote_utf8.trim().is_empty() {
        return Err("đoạn trích dẫn (quote) rỗng".to_owned());
    }
    if let Some(source_text) = &evidence.expected_source_text
        && !source_text.contains(evidence.quote_utf8.trim())
    {
        return Err("đoạn trích dẫn không khớp với nội dung nguồn trong snapshot".to_owned());
    }
    Ok(())
}

/// Unified proposal submission from ContextPrep, Translation, Review, or Research.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CandidateProposalSubmission {
    pub series_id: SeriesId,
    pub category: CandidateCategory,
    pub lookup_term: String,
    /// `None` means meaning/entity is not yet determined -> kept separate as `NeedsClarification`.
    pub meaning_key: Option<String>,
    pub entity_id: Option<ScopeIdentifier>,
    pub scope: LocalSkillScope,
    pub proposed_title: String,
    pub choices: Vec<CandidateChoiceOption>,
    pub selected_option_id: Option<String>,
    pub rationale: String,
    pub evidence: CandidateEvidence,
    /// Optional structured payload template used when promoting into the local Skill file.
    pub payload_template: Option<LocalSkillPayload>,
}

/// Canonical aggregation identity (P03-D06).
/// Same series, category, normalized lookup term, meaning/entity, and scope collapse into one candidate.
/// Unknown meaning (`meaning_key == None && entity_id == None`) stays isolated by evidence key so
/// ambiguous occurrences are never silently merged into a known meaning.
#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct CandidateAggregationKey {
    pub series_id: String,
    pub category: CandidateCategory,
    pub normalized_term: String,
    pub normalized_meaning_or_entity: String,
    pub scope_key: String,
    pub ambiguous_discriminator: Option<String>,
}

impl CandidateAggregationKey {
    pub fn from_submission(submission: &CandidateProposalSubmission) -> Self {
        let normalized_term = normalize_key_text(&submission.lookup_term);
        let entity_norm = submission
            .entity_id
            .as_ref()
            .map(|id| format!("entity:{}", id.as_str().trim().to_ascii_lowercase()));
        let meaning_norm = submission
            .meaning_key
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| format!("meaning:{}", normalize_key_text(s)));

        let (normalized_meaning_or_entity, ambiguous_discriminator) =
            match (entity_norm, meaning_norm) {
                (Some(e), Some(m)) => (format!("{e}|{m}"), None),
                (Some(e), None) => (e, None),
                (None, Some(m)) => (m, None),
                (None, None) => ("unknown".to_owned(), Some(submission.evidence.dedup_key())),
            };

        let scope_key = scope_canonical_key(&submission.scope);
        Self {
            series_id: submission.series_id.as_str().to_owned(),
            category: submission.category,
            normalized_term,
            normalized_meaning_or_entity,
            scope_key,
            ambiguous_discriminator,
        }
    }

    pub fn derive_candidate_id(&self) -> ScopeIdentifier {
        let mut hasher = Sha256Hasher::new();
        hash_len_prefixed(&mut hasher, b"nt-p03-candidate-id-v1");
        hash_len_prefixed(&mut hasher, self.series_id.as_bytes());
        hash_len_prefixed(&mut hasher, self.category.as_str().as_bytes());
        hash_len_prefixed(&mut hasher, self.normalized_term.as_bytes());
        hash_len_prefixed(&mut hasher, self.normalized_meaning_or_entity.as_bytes());
        hash_len_prefixed(&mut hasher, self.scope_key.as_bytes());
        match &self.ambiguous_discriminator {
            Some(disc) => {
                hash_len_prefixed(&mut hasher, b"ambig");
                hash_len_prefixed(&mut hasher, disc.as_bytes());
            }
            None => hash_len_prefixed(&mut hasher, b"resolved"),
        }
        let hex = crate::object::ObjectHash::from_bytes(hasher.finalize()).to_hex();
        ScopeIdentifier::parse(format!("cand-{}", &hex[..16]))
            .expect("derived candidate id is always valid ASCII")
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CandidateOccurrenceRecord {
    pub occurrence_key: String,
    pub source_kind: CandidateSourceKind,
    pub evidence_id: String,
    pub volume_id: VolumeId,
    pub unit_id: TranslationUnitId,
    pub revision_id: Option<RevisionId>,
    pub chapter_anchor: String,
    pub scene_milestone: Option<String>,
    pub canonical_path: String,
    pub block_id: [u8; 32],
    pub unit_start: usize,
    pub unit_end: usize,
    pub epub_sha256: [u8; 32],
    pub parser_version: String,
    pub mapping_version: [u8; 32],
    pub quote_utf8: String,
    pub rationale: String,
    pub created_at_utc_ms: i64,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CandidateVersionSnapshot {
    pub version: u64,
    pub meaning_key: Option<String>,
    pub entity_id: Option<ScopeIdentifier>,
    pub scope: LocalSkillScope,
    pub selected_option_id: Option<String>,
    pub status: CandidateStatus,
    pub change_reason: String,
    pub recorded_at_utc_ms: i64,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CandidateRecord {
    pub candidate_id: ScopeIdentifier,
    pub series_id: SeriesId,
    pub version: u64,
    pub category: CandidateCategory,
    pub lookup_term: String,
    pub meaning_key: Option<String>,
    pub entity_id: Option<ScopeIdentifier>,
    pub scope: LocalSkillScope,
    pub proposed_title: String,
    pub choices: Vec<CandidateChoiceOption>,
    pub selected_option_id: Option<String>,
    pub rationale: String,
    pub status: CandidateStatus,
    pub clarification_reason: Option<String>,
    pub payload_template: Option<LocalSkillPayload>,
    pub occurrences: Vec<CandidateOccurrenceRecord>,
    pub version_history: Vec<CandidateVersionSnapshot>,
    pub created_at_utc_ms: i64,
    pub updated_at_utc_ms: i64,
}

impl CandidateRecord {
    pub fn occurrence_count(&self) -> usize {
        self.occurrences.len()
    }

    pub fn resolve_choice(&self, option_id: &str) -> Option<&CandidateChoiceOption> {
        self.choices.iter().find(|opt| opt.option_id == option_id)
    }

    pub fn has_resolved_meaning(&self) -> bool {
        self.entity_id.is_some()
            || self
                .meaning_key
                .as_deref()
                .is_some_and(|m| !m.trim().is_empty())
    }
}

/// Validates and merges a submission into an existing candidate map (pure helper usable in tests/domain).
pub fn is_valid_candidate_mutation(
    existing: &CandidateRecord,
    new_choice: Option<&str>,
    new_meaning: Option<&str>,
    new_scope: &LocalSkillScope,
) -> bool {
    let meaning_changed =
        normalize_opt_text(existing.meaning_key.as_deref()) != normalize_opt_text(new_meaning);
    let scope_changed = scope_canonical_key(&existing.scope) != scope_canonical_key(new_scope);
    let choice_changed = existing.selected_option_id.as_deref() != new_choice;
    meaning_changed || scope_changed || choice_changed
}

// =============================================================================
// P03-T09: Atomic Approval Batch Preflight & D07 Outcome Contract
// =============================================================================

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ApprovalSelectionItem {
    pub candidate_id: ScopeIdentifier,
    pub expected_version: u64,
    pub chosen_option_id: String,
    pub scope: LocalSkillScope,
    pub target_entry_id: Option<ScopeIdentifier>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ApprovalBatchRequest {
    pub series_id: SeriesId,
    pub operation_id: OperationId,
    pub expected_parent_generation: GenerationId,
    pub result_generation: GenerationId,
    pub target_relative_path: String,
    /// `None` when creating the local Skill file for the first time; `Some(hash)` when updating.
    pub expected_base_file_sha256: Option<[u8; 32]>,
    pub approved_by: String,
    pub items: Vec<ApprovalSelectionItem>,
}

impl ApprovalBatchRequest {
    /// Canonical SHA-256 fingerprint covering every meaningful request field for replay safety.
    pub fn compute_fingerprint(&self) -> [u8; 32] {
        let mut hasher = Sha256Hasher::new();
        hash_len_prefixed(&mut hasher, b"nt-p03-approval-batch-v1");
        hash_len_prefixed(&mut hasher, self.series_id.as_str().as_bytes());
        hash_len_prefixed(&mut hasher, self.operation_id.as_str().as_bytes());
        hash_len_prefixed(
            &mut hasher,
            self.expected_parent_generation.as_str().as_bytes(),
        );
        hash_len_prefixed(&mut hasher, self.result_generation.as_str().as_bytes());
        hash_len_prefixed(&mut hasher, self.target_relative_path.trim().as_bytes());
        match self.expected_base_file_sha256 {
            Some(sha) => {
                hash_len_prefixed(&mut hasher, b"base");
                hash_len_prefixed(&mut hasher, &sha);
            }
            None => hash_len_prefixed(&mut hasher, b"no-base"),
        }
        hash_len_prefixed(&mut hasher, self.approved_by.trim().as_bytes());
        hash_len_prefixed(&mut hasher, &(self.items.len() as u64).to_be_bytes());
        for item in &self.items {
            hash_len_prefixed(&mut hasher, item.candidate_id.as_str().as_bytes());
            hash_len_prefixed(&mut hasher, &item.expected_version.to_be_bytes());
            hash_len_prefixed(&mut hasher, item.chosen_option_id.trim().as_bytes());
            hash_len_prefixed(&mut hasher, scope_canonical_key(&item.scope).as_bytes());
            match &item.target_entry_id {
                Some(eid) => {
                    hash_len_prefixed(&mut hasher, b"eid");
                    hash_len_prefixed(&mut hasher, eid.as_str().as_bytes());
                }
                None => hash_len_prefixed(&mut hasher, b"auto-eid"),
            }
        }
        hasher.finalize()
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ApprovalPreflightIssueCode {
    EmptyBatch,
    DuplicateCandidateId,
    CandidateNotFound,
    CrossSeriesMismatch,
    StaleCandidateVersion {
        expected: u64,
        actual: u64,
    },
    CandidateNotApprovable {
        status: CandidateStatus,
    },
    InvalidChoiceOption,
    DuplicateTargetEntryId,
    IncompletePayload,
    ScopeMismatch {
        requested: String,
        actual: String,
    },
    IntraBatchConflict {
        conflicting_candidate_id: ScopeIdentifier,
        conflict_key: String,
    },
    ActiveRuleConflict {
        conflicting_entry_id: ScopeIdentifier,
        conflicting_version: u64,
        conflict_key: String,
        existing_value: String,
        proposed_value: String,
    },
    InvalidTargetPath,
    TargetIsSharedLibrary,
    TargetBelongsToOtherSeries,
    BaseFileHashMismatch {
        expected: Option<[u8; 32]>,
        actual: Option<[u8; 32]>,
    },
    InvalidApprover,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ApprovalPreflightIssue {
    pub candidate_id: Option<ScopeIdentifier>,
    pub code: ApprovalPreflightIssueCode,
    pub message: String,
}

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum ApprovalIntentStatus {
    PendingSync,
    ConflictNeedsReview,
    Activated,
}

impl ApprovalIntentStatus {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::PendingSync => "pending_sync",
            Self::ConflictNeedsReview => "conflict_needs_review",
            Self::Activated => "activated",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "pending_sync" => Some(Self::PendingSync),
            "conflict_needs_review" => Some(Self::ConflictNeedsReview),
            "activated" => Some(Self::Activated),
            _ => None,
        }
    }
}

/// D07 Contract Result Kind & next action (consumed directly by `P03-T13` CLI / ADR-008).
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum ApprovalOutcomeKind {
    Rejected,
    PendingSkillSync,
    ConflictNeedsReview,
    Activated,
}

impl ApprovalOutcomeKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Rejected => "rejected",
            Self::PendingSkillSync => "pending_skill_sync",
            Self::ConflictNeedsReview => "conflict_needs_review",
            Self::Activated => "activated",
        }
    }

    pub const fn next_action(self) -> &'static str {
        match self {
            Self::Rejected => "revise_selection",
            Self::PendingSkillSync => "sync_local_skill",
            Self::ConflictNeedsReview => "resolve_skill_conflict",
            Self::Activated => "none",
        }
    }

    /// Canonical ADR-008 §5.1 envelope `state` field.
    pub const fn adr008_state_str(self) -> &'static str {
        match self {
            Self::Activated => "complete",
            Self::PendingSkillSync => "incomplete",
            Self::Rejected => "conflict",
            Self::ConflictNeedsReview => "conflict",
        }
    }

    /// Exit code contract for `P03-T13` CLI (`ADR-008 §5.1` & `P03-PR-11`).
    pub const fn suggested_cli_exit_code(self) -> i32 {
        match self {
            Self::Activated => 0,
            Self::PendingSkillSync => 7,
            Self::Rejected => 4,
            Self::ConflictNeedsReview => 4,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MaterializedApprovalItem {
    pub candidate_id: ScopeIdentifier,
    pub candidate_version: u64,
    pub chosen_option_id: String,
    pub chosen_value: String,
    pub entry: LocalSkillEntry,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ApprovalIntentRecord {
    pub operation_id: OperationId,
    pub series_id: SeriesId,
    pub target_relative_path: String,
    pub base_file_sha256: Option<[u8; 32]>,
    pub target_file_sha256: [u8; 32],
    pub reconciled_target_sha256: Option<[u8; 32]>,
    pub backup_sha256: Option<[u8; 32]>,
    pub backup_relative_path: Option<String>,
    pub expected_parent_generation: GenerationId,
    pub result_generation: GenerationId,
    pub activated_generation_id: Option<GenerationId>,
    pub approved_by: String,
    pub request_fingerprint: [u8; 32],
    pub status: ApprovalIntentStatus,
    pub items: Vec<MaterializedApprovalItem>,
    pub last_detail: Option<String>,
    pub created_at_utc_ms: i64,
    pub updated_at_utc_ms: i64,
}

/// Validates an entire approval batch atomically against candidate rows and active local Skill entries.
/// Returns materialized entries on clean preflight, or ALL detected issues without side effects.
pub fn preflight_approval_batch(
    request: &ApprovalBatchRequest,
    candidates_by_id: &BTreeMap<ScopeIdentifier, CandidateRecord>,
    active_entries: &[LocalSkillEntry],
    actual_base_file_sha256: Option<[u8; 32]>,
) -> Result<Vec<MaterializedApprovalItem>, Vec<ApprovalPreflightIssue>> {
    let mut issues = Vec::new();

    if request.approved_by.trim().is_empty() {
        issues.push(ApprovalPreflightIssue {
            candidate_id: None,
            code: ApprovalPreflightIssueCode::InvalidApprover,
            message: "thiếu tên người duyệt (approved_by)".to_owned(),
        });
    }

    if request.items.is_empty() {
        issues.push(ApprovalPreflightIssue {
            candidate_id: None,
            code: ApprovalPreflightIssueCode::EmptyBatch,
            message: "danh sách xác nhận không được rỗng".to_owned(),
        });
    }

    if request.expected_base_file_sha256 != actual_base_file_sha256 {
        issues.push(ApprovalPreflightIssue {
            candidate_id: None,
            code: ApprovalPreflightIssueCode::BaseFileHashMismatch {
                expected: request.expected_base_file_sha256,
                actual: actual_base_file_sha256,
            },
            message: "SHA-256 tệp Skill nền không khớp với bản hiện tại trên đĩa".to_owned(),
        });
    }

    let mut seen_ids: BTreeSet<ScopeIdentifier> = BTreeSet::new();
    let mut batch_entry_ids: BTreeSet<ScopeIdentifier> = BTreeSet::new();
    let mut materialized: Vec<MaterializedApprovalItem> = Vec::new();
    let mut batch_keys: BTreeMap<
        (LocalSkillSectionKind, String, String),
        (ScopeIdentifier, String),
    > = BTreeMap::new();

    let active_by_key = index_active_entries_by_conflict_key(active_entries);
    let active_by_id: BTreeMap<&ScopeIdentifier, &LocalSkillEntry> =
        active_entries.iter().map(|e| (&e.id, e)).collect();
    let mut reserved_entry_ids: BTreeSet<String> = active_entries
        .iter()
        .map(|e| e.id.as_str().to_owned())
        .collect();

    for item in &request.items {
        if !seen_ids.insert(item.candidate_id.clone()) {
            issues.push(ApprovalPreflightIssue {
                candidate_id: Some(item.candidate_id.clone()),
                code: ApprovalPreflightIssueCode::DuplicateCandidateId,
                message: format!(
                    "mục `{}` bị chọn trùng lặp trong cùng nhóm",
                    item.candidate_id
                ),
            });
            continue;
        }

        let Some(cand) = candidates_by_id.get(&item.candidate_id) else {
            issues.push(ApprovalPreflightIssue {
                candidate_id: Some(item.candidate_id.clone()),
                code: ApprovalPreflightIssueCode::CandidateNotFound,
                message: format!("không tìm thấy đề xuất `{}`", item.candidate_id),
            });
            continue;
        };

        if cand.series_id != request.series_id {
            issues.push(ApprovalPreflightIssue {
                candidate_id: Some(item.candidate_id.clone()),
                code: ApprovalPreflightIssueCode::CrossSeriesMismatch,
                message: format!(
                    "đề xuất `{}` không thuộc bộ truyện hiện tại",
                    item.candidate_id
                ),
            });
            continue;
        }

        if cand.version != item.expected_version {
            issues.push(ApprovalPreflightIssue {
                candidate_id: Some(item.candidate_id.clone()),
                code: ApprovalPreflightIssueCode::StaleCandidateVersion {
                    expected: item.expected_version,
                    actual: cand.version,
                },
                message: format!(
                    "đề xuất `{}` đã đổi phiên bản (chọn v{}, hiện hành v{})",
                    item.candidate_id, item.expected_version, cand.version
                ),
            });
            continue;
        }

        if cand.status != CandidateStatus::Pending {
            issues.push(ApprovalPreflightIssue {
                candidate_id: Some(item.candidate_id.clone()),
                code: ApprovalPreflightIssueCode::CandidateNotApprovable {
                    status: cand.status,
                },
                message: format!(
                    "đề xuất `{}` ở trạng thái `{}` nên chưa thể duyệt",
                    item.candidate_id,
                    cand.status.as_str()
                ),
            });
            continue;
        }

        if scope_canonical_key(&item.scope) != scope_canonical_key(&cand.scope) {
            issues.push(ApprovalPreflightIssue {
                candidate_id: Some(item.candidate_id.clone()),
                code: ApprovalPreflightIssueCode::ScopeMismatch {
                    requested: item.scope.display_label().to_owned(),
                    actual: cand.scope.display_label().to_owned(),
                },
                message: format!(
                    "phạm vi của `{}` không khớp (chọn `{}`, đề xuất `{}`)",
                    item.candidate_id,
                    item.scope.display_label(),
                    cand.scope.display_label()
                ),
            });
            continue;
        }

        let Some(choice) = cand.resolve_choice(&item.chosen_option_id) else {
            issues.push(ApprovalPreflightIssue {
                candidate_id: Some(item.candidate_id.clone()),
                code: ApprovalPreflightIssueCode::InvalidChoiceOption,
                message: format!(
                    "phương án `{}` không tồn tại trong đề xuất `{}`",
                    item.chosen_option_id, item.candidate_id
                ),
            });
            continue;
        };

        let section = cand.category.to_section_kind();
        let entry_id = match &item.target_entry_id {
            Some(explicit) => explicit.clone(),
            None => derive_local_entry_id(cand, &mut reserved_entry_ids),
        };
        if !batch_entry_ids.insert(entry_id.clone()) {
            issues.push(ApprovalPreflightIssue {
                candidate_id: Some(item.candidate_id.clone()),
                code: ApprovalPreflightIssueCode::DuplicateTargetEntryId,
                message: format!("mã quy ước đích `{entry_id}` bị trùng lặp trong cùng nhóm duyệt"),
            });
            continue;
        }
        reserved_entry_ids.insert(entry_id.as_str().to_owned());

        let payload = match build_entry_payload(cand, choice) {
            Ok(p) => p,
            Err(reason) => {
                issues.push(ApprovalPreflightIssue {
                    candidate_id: Some(item.candidate_id.clone()),
                    code: ApprovalPreflightIssueCode::IncompletePayload,
                    message: reason,
                });
                continue;
            }
        };
        let conflict_key = conflict_key_for_payload(&payload, &cand.lookup_term);
        let scope_key = scope_canonical_key(&item.scope);
        let full_key = (section, conflict_key.clone(), scope_key);
        let proposed_primary = entry_primary_value(&payload);

        // Explicit target_entry_id MUST NOT overwrite an unrelated active rule with a different key/scope.
        if let Some(explicit_id) = &item.target_entry_id
            && let Some(existing_by_id) = active_by_id.get(explicit_id)
        {
            let existing_key = (
                existing_by_id.section,
                conflict_key_for_payload(&existing_by_id.payload, &existing_by_id.title),
                scope_canonical_key(&existing_by_id.scope),
            );
            if existing_key != full_key {
                issues.push(ApprovalPreflightIssue {
                    candidate_id: Some(item.candidate_id.clone()),
                    code: ApprovalPreflightIssueCode::ActiveRuleConflict {
                        conflicting_entry_id: existing_by_id.id.clone(),
                        conflicting_version: existing_by_id.version,
                        conflict_key: conflict_key.clone(),
                        existing_value: entry_primary_value(&existing_by_id.payload),
                        proposed_value: proposed_primary.clone(),
                    },
                    message: format!(
                        "mã đích `{explicit_id}` đang thuộc quy tắc khác (`{}` v{}); từ chối ghi đè chéo",
                        existing_by_id.title, existing_by_id.version
                    ),
                });
                continue;
            }
        }

        if let Some((other_id, other_val)) = batch_keys.get(&full_key)
            && other_val != &proposed_primary
        {
            issues.push(ApprovalPreflightIssue {
                candidate_id: Some(item.candidate_id.clone()),
                code: ApprovalPreflightIssueCode::IntraBatchConflict {
                    conflicting_candidate_id: other_id.clone(),
                    conflict_key: conflict_key.clone(),
                },
                message: format!(
                    "xung đột trong cùng nhóm giữa `{}` (`{}`) và `{}` (`{proposed_primary}`) ở khóa `{conflict_key}`",
                    other_id, other_val, item.candidate_id
                ),
            });
            continue;
        }
        batch_keys.insert(
            full_key.clone(),
            (item.candidate_id.clone(), proposed_primary.clone()),
        );

        if let Some(existing_entry) = active_by_key.get(&full_key) {
            let existing_val = entry_primary_value(&existing_entry.payload);
            if existing_val != proposed_primary
                && item.target_entry_id.as_ref() != Some(&existing_entry.id)
            {
                issues.push(ApprovalPreflightIssue {
                    candidate_id: Some(item.candidate_id.clone()),
                    code: ApprovalPreflightIssueCode::ActiveRuleConflict {
                        conflicting_entry_id: existing_entry.id.clone(),
                        conflicting_version: existing_entry.version,
                        conflict_key: conflict_key.clone(),
                        existing_value: existing_val.clone(),
                        proposed_value: proposed_primary.clone(),
                    },
                    message: format!(
                        "mâu thuẫn với quy tắc đang hiệu lực `{}` (v{}, `{existing_val}`) tại khóa `{conflict_key}`",
                        existing_entry.id, existing_entry.version
                    ),
                });
                continue;
            }
        }

        let entry = LocalSkillEntry {
            id: entry_id,
            version: 1,
            section,
            title: if cand.proposed_title.trim().is_empty() {
                cand.lookup_term.clone()
            } else {
                cand.proposed_title.clone()
            },
            scope: item.scope.clone(),
            payload,
            notes: Some(choice.rationale.clone()),
            source_line: 1,
        };

        materialized.push(MaterializedApprovalItem {
            candidate_id: item.candidate_id.clone(),
            candidate_version: cand.version,
            chosen_option_id: choice.option_id.clone(),
            chosen_value: choice.translated_value.clone(),
            entry,
        });
    }

    if issues.is_empty() {
        Ok(materialized)
    } else {
        Err(issues)
    }
}

/// Applies materialized approval items onto a base `ConfirmedLocalSkillDocument` deterministically
/// and returns both the new document and exact UTF-8 Markdown bytes + SHA-256.
pub fn render_approved_local_skill(
    base_doc: Option<&ConfirmedLocalSkillDocument>,
    default_title: &str,
    items: &[MaterializedApprovalItem],
) -> (ConfirmedLocalSkillDocument, Vec<u8>, [u8; 32]) {
    let mut entries = base_doc.map(|d| d.entries.clone()).unwrap_or_default();
    let series_title = base_doc
        .map(|d| d.series_title.clone())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| {
            if default_title.trim().is_empty() {
                "Quy ước của bộ truyện".to_owned()
            } else {
                default_title.trim().to_owned()
            }
        });

    for item in items {
        if let Some(existing) = entries.iter_mut().find(|e| e.id == item.entry.id) {
            let next_ver = existing.version + 1;
            *existing = item.entry.clone();
            existing.version = next_ver;
        } else {
            entries.push(item.entry.clone());
        }
    }

    let doc = ConfirmedLocalSkillDocument {
        format_version: SKILL_FORMAT_VERSION,
        series_title,
        entries,
    };
    let rendered = render_local_skill_markdown(&doc);
    let bytes = rendered.into_bytes();
    let sha = sha256_bytes(&bytes);
    (doc, bytes, sha)
}

// =============================================================================
// P03-T10: Three-Way Local Skill Entry Merge & External Sync Diff (Q13)
// =============================================================================

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum LocalSkillMergeOutcome {
    /// Target file still matches base hash exactly; safe to write `intent_bytes` directly.
    CleanFastForward {
        merged_bytes: Vec<u8>,
        sha256: [u8; 32],
    },
    /// Disk file changed externally, but ONLY on disjoint entry IDs; merged both sides cleanly.
    MergedDisjoint {
        merged_doc: ConfirmedLocalSkillDocument,
        merged_bytes: Vec<u8>,
        sha256: [u8; 32],
        preserved_external_entry_ids: Vec<ScopeIdentifier>,
    },
    /// Same entry ID edited on both sides, or external file has ambiguous/corrupt entries.
    Conflict {
        reason: String,
        overlapping_entry_ids: Vec<ScopeIdentifier>,
        external_clarification_count: usize,
    },
}

/// Three-way entry-level merge comparing `base_bytes`, `external_disk_bytes`, and `intent_items`.
/// Never overwrites overlapping or ambiguous external edits (`TC10b`).
pub fn three_way_merge_local_skill(
    base_bytes: Option<&[u8]>,
    external_disk_bytes: &[u8],
    default_title: &str,
    intent_items: &[MaterializedApprovalItem],
) -> LocalSkillMergeOutcome {
    let base_sha = base_bytes.map(sha256_bytes);
    let disk_sha = sha256_bytes(external_disk_bytes);

    let base_preview = match base_bytes {
        Some(bytes) => match parse_and_preview_local_skill(bytes) {
            Ok(p) => Some(p),
            Err(err) => {
                return LocalSkillMergeOutcome::Conflict {
                    reason: format!("không thể đọc tệp nền: {err}"),
                    overlapping_entry_ids: Vec::new(),
                    external_clarification_count: 0,
                };
            }
        },
        None => None,
    };

    if base_sha == Some(disk_sha) {
        let base_doc = base_preview.map(|p| ConfirmedLocalSkillDocument {
            format_version: p.format_version,
            series_title: p.series_title,
            entries: p.readable,
        });
        let (_, merged_bytes, sha256) =
            render_approved_local_skill(base_doc.as_ref(), default_title, intent_items);
        return LocalSkillMergeOutcome::CleanFastForward {
            merged_bytes,
            sha256,
        };
    }

    let disk_preview = match parse_and_preview_local_skill(external_disk_bytes) {
        Ok(p) => p,
        Err(err) => {
            return LocalSkillMergeOutcome::Conflict {
                reason: format!("tệp Skill sửa ngoài không hợp lệ: {err}"),
                overlapping_entry_ids: Vec::new(),
                external_clarification_count: 0,
            };
        }
    };

    if !disk_preview.needs_clarification.is_empty() {
        return LocalSkillMergeOutcome::Conflict {
            reason: format!(
                "tệp Skill sửa ngoài có {} mục mơ hồ hoặc trùng ID",
                disk_preview.needs_clarification.len()
            ),
            overlapping_entry_ids: Vec::new(),
            external_clarification_count: disk_preview.needs_clarification.len(),
        };
    }

    let user_notes_count = disk_preview
        .notes_only
        .iter()
        .filter(|note| {
            let formatted = format!("<!-- {} -->", note.text.trim());
            let is_builtin_hint = note.title == "Chú thích hướng dẫn"
                && LocalSkillSectionKind::ALL
                    .iter()
                    .any(|sec| sec.empty_hint_vi() == formatted);
            !is_builtin_hint
        })
        .count();
    if user_notes_count > 0 {
        return LocalSkillMergeOutcome::Conflict {
            reason: format!(
                "tệp Skill sửa ngoài có {user_notes_count} ghi chú tự do; tạm dừng ghép để không làm mất nội dung tay"
            ),
            overlapping_entry_ids: Vec::new(),
            external_clarification_count: 0,
        };
    }

    let base_map: BTreeMap<ScopeIdentifier, LocalSkillEntry> = base_preview
        .as_ref()
        .map(|p| {
            p.readable
                .iter()
                .map(|e| (e.id.clone(), e.clone()))
                .collect()
        })
        .unwrap_or_default();
    let disk_map: BTreeMap<ScopeIdentifier, LocalSkillEntry> = disk_preview
        .readable
        .iter()
        .map(|e| (e.id.clone(), e.clone()))
        .collect();
    let intent_ids: BTreeSet<ScopeIdentifier> =
        intent_items.iter().map(|i| i.entry.id.clone()).collect();
    let intent_by_key: BTreeMap<
        (LocalSkillSectionKind, String, String),
        &MaterializedApprovalItem,
    > = intent_items
        .iter()
        .map(|i| {
            (
                (
                    i.entry.section,
                    conflict_key_for_payload(&i.entry.payload, &i.entry.title),
                    scope_canonical_key(&i.entry.scope),
                ),
                i,
            )
        })
        .collect();

    let mut overlapping = Vec::new();
    let mut preserved_external = Vec::new();

    for (id, disk_entry) in &disk_map {
        let changed_from_base = match base_map.get(id) {
            Some(base_entry) => !entries_semantically_equal(base_entry, disk_entry),
            None => true,
        };
        if changed_from_base {
            if intent_ids.contains(id) {
                overlapping.push(id.clone());
            } else {
                let disk_key = (
                    disk_entry.section,
                    conflict_key_for_payload(&disk_entry.payload, &disk_entry.title),
                    scope_canonical_key(&disk_entry.scope),
                );
                if let Some(intent_item) = intent_by_key.get(&disk_key)
                    && entry_primary_value(&disk_entry.payload)
                        != entry_primary_value(&intent_item.entry.payload)
                {
                    overlapping.push(id.clone());
                } else {
                    preserved_external.push(id.clone());
                }
            }
        }
    }

    for id in base_map.keys() {
        if !disk_map.contains_key(id) {
            if intent_ids.contains(id) {
                overlapping.push(id.clone());
            } else {
                preserved_external.push(id.clone());
            }
        }
    }

    if !overlapping.is_empty() {
        return LocalSkillMergeOutcome::Conflict {
            reason: format!(
                "xung đột sửa chồng {} mục giữa bản ngoài và nhóm đang duyệt",
                overlapping.len()
            ),
            overlapping_entry_ids: overlapping,
            external_clarification_count: 0,
        };
    }

    let disk_doc = ConfirmedLocalSkillDocument {
        format_version: disk_preview.format_version,
        series_title: disk_preview.series_title,
        entries: disk_preview.readable,
    };
    let (merged_doc, merged_bytes, sha256) =
        render_approved_local_skill(Some(&disk_doc), default_title, intent_items);
    LocalSkillMergeOutcome::MergedDisjoint {
        merged_doc,
        merged_bytes,
        sha256,
        preserved_external_entry_ids: preserved_external,
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ExternalSkillSyncDiff {
    pub updated_entries: Vec<(LocalSkillEntry, u64)>,
    pub added_entries: Vec<LocalSkillEntry>,
    pub removed_entry_ids: Vec<ScopeIdentifier>,
    pub clarification_items: Vec<crate::skills::ClarificationItem>,
    pub content_sha256: [u8; 32],
}

/// Diffs an externally edited local Skill file against currently active entries (`Q13` / `TC10a`).
pub fn diff_external_local_skill(
    active_entries: &[LocalSkillEntry],
    disk_bytes: &[u8],
) -> Result<ExternalSkillSyncDiff, crate::skills::SkillParseError> {
    let preview = parse_and_preview_local_skill(disk_bytes)?;
    let active_by_id: BTreeMap<&ScopeIdentifier, &LocalSkillEntry> =
        active_entries.iter().map(|e| (&e.id, e)).collect();
    let mut disk_seen_ids: BTreeSet<ScopeIdentifier> = BTreeSet::new();

    let mut updated_entries = Vec::new();
    let mut added_entries = Vec::new();

    for entry in &preview.readable {
        disk_seen_ids.insert(entry.id.clone());
        match active_by_id.get(&entry.id) {
            Some(active) => {
                if !entries_semantically_equal(active, entry) {
                    let mut next = entry.clone();
                    next.version = active.version + 1;
                    updated_entries.push((next, active.version));
                }
            }
            None => {
                let mut added = entry.clone();
                added.version = 1;
                added_entries.push(added);
            }
        }
    }

    let removed_entry_ids: Vec<ScopeIdentifier> = active_entries
        .iter()
        .filter(|e| !disk_seen_ids.contains(&e.id))
        .map(|e| e.id.clone())
        .collect();

    Ok(ExternalSkillSyncDiff {
        updated_entries,
        added_entries,
        removed_entry_ids,
        clarification_items: preview.needs_clarification,
        content_sha256: preview.source_sha256,
    })
}

/// Verifies every materialized intent item is present in the rendered file on disk with matching
/// ID, scope, and primary value before activation (`TC10e`).
pub fn verify_intent_items_in_skill_bytes(
    disk_bytes: &[u8],
    expected_items: &[MaterializedApprovalItem],
) -> Result<(), String> {
    let preview =
        parse_and_preview_local_skill(disk_bytes).map_err(|e| format!("tệp Skill lỗi: {e}"))?;
    if !preview.needs_clarification.is_empty() {
        return Err(format!(
            "tệp Skill đích có {} mục cần làm rõ/trùng ID",
            preview.needs_clarification.len()
        ));
    }
    let by_id: BTreeMap<&ScopeIdentifier, &LocalSkillEntry> =
        preview.readable.iter().map(|e| (&e.id, e)).collect();
    for item in expected_items {
        let Some(found) = by_id.get(&item.entry.id) else {
            return Err(format!("thiếu mục `{}` trên tệp Skill đích", item.entry.id));
        };
        if found.section != item.entry.section {
            return Err(format!("lệch nhóm mục `{}`", item.entry.id));
        }
        if scope_canonical_key(&found.scope) != scope_canonical_key(&item.entry.scope) {
            return Err(format!("lệch phạm vi mục `{}`", item.entry.id));
        }
        let expected_val = entry_primary_value(&item.entry.payload);
        let actual_val = entry_primary_value(&found.payload);
        if expected_val != actual_val {
            return Err(format!(
                "lệch giá trị mục `{}` (kỳ vọng `{expected_val}`, thực tế `{actual_val}`)",
                item.entry.id
            ));
        }
    }
    Ok(())
}

// =============================================================================
// Internal Helpers
// =============================================================================

pub fn scope_canonical_key(scope: &LocalSkillScope) -> String {
    match scope {
        LocalSkillScope::WholeSeries => "whole_series".to_owned(),
        LocalSkillScope::Explicit(val) => format!("explicit:{}", normalize_key_text(val)),
    }
}

pub fn entries_semantically_equal(a: &LocalSkillEntry, b: &LocalSkillEntry) -> bool {
    a.section == b.section
        && a.title.trim() == b.title.trim()
        && scope_canonical_key(&a.scope) == scope_canonical_key(&b.scope)
        && a.payload == b.payload
}

pub fn entry_primary_value(payload: &LocalSkillPayload) -> String {
    match payload {
        LocalSkillPayload::Style { rule } => rule.trim().to_owned(),
        LocalSkillPayload::Character {
            translated_name, ..
        } => translated_name.trim().to_owned(),
        LocalSkillPayload::Term { translation, .. } => translation.trim().to_owned(),
        LocalSkillPayload::Place {
            translated_name, ..
        } => translated_name.trim().to_owned(),
        LocalSkillPayload::Addressing {
            self_term,
            call_term,
            ..
        } => format!("{}/{}", self_term.trim(), call_term.trim()),
        LocalSkillPayload::Exception { rule_detail, .. } => rule_detail.trim().to_owned(),
    }
}

fn index_active_entries_by_conflict_key(
    entries: &[LocalSkillEntry],
) -> BTreeMap<(LocalSkillSectionKind, String, String), &LocalSkillEntry> {
    let mut map = BTreeMap::new();
    for entry in entries {
        let key = conflict_key_for_payload(&entry.payload, &entry.title);
        map.insert(
            (entry.section, key, scope_canonical_key(&entry.scope)),
            entry,
        );
    }
    map
}

fn conflict_key_for_payload(payload: &LocalSkillPayload, fallback_title: &str) -> String {
    match payload {
        LocalSkillPayload::Term { source_term, .. } => normalize_key_text(source_term),
        LocalSkillPayload::Character { source_name, .. } => normalize_key_text(source_name),
        LocalSkillPayload::Place { source_name, .. } => normalize_key_text(source_name),
        LocalSkillPayload::Addressing {
            speaker, listener, ..
        } => format!(
            "{}->{}",
            normalize_key_text(speaker),
            normalize_key_text(listener)
        ),
        LocalSkillPayload::Style { .. } => normalize_key_text(fallback_title),
        LocalSkillPayload::Exception {
            related_rule_id, ..
        } => related_rule_id
            .as_deref()
            .map(normalize_key_text)
            .unwrap_or_else(|| normalize_key_text(fallback_title)),
    }
}

fn derive_local_entry_id(
    cand: &CandidateRecord,
    reserved: &mut BTreeSet<String>,
) -> ScopeIdentifier {
    let prefix = match cand.category {
        CandidateCategory::Style => "style",
        CandidateCategory::Character => "char",
        CandidateCategory::Term => "term",
        CandidateCategory::Place => "place",
        CandidateCategory::Addressing => "addr",
        CandidateCategory::Exception => "exception",
    };
    let short_hash = &sha256_hex(cand.candidate_id.as_str().as_bytes())[..8];
    let mut candidate_str = format!("{prefix}-{short_hash}");
    let mut suffix = 1_usize;
    while reserved.contains(&candidate_str) {
        candidate_str = format!("{prefix}-{short_hash}-{suffix}");
        suffix += 1;
    }
    reserved.insert(candidate_str.clone());
    ScopeIdentifier::parse(candidate_str).expect("generated entry id is always valid")
}

fn build_entry_payload(
    cand: &CandidateRecord,
    choice: &CandidateChoiceOption,
) -> Result<LocalSkillPayload, String> {
    if let Some(template) = &cand.payload_template {
        let built = match template.clone() {
            LocalSkillPayload::Style { .. } => LocalSkillPayload::Style {
                rule: choice.translated_value.clone(),
            },
            LocalSkillPayload::Character {
                source_name,
                aliases,
                reading,
                ..
            } => LocalSkillPayload::Character {
                source_name,
                translated_name: choice.translated_value.clone(),
                aliases,
                reading,
            },
            LocalSkillPayload::Term {
                source_term,
                meaning,
                reading,
                ..
            } => LocalSkillPayload::Term {
                source_term,
                translation: choice.translated_value.clone(),
                meaning,
                reading,
            },
            LocalSkillPayload::Place { source_name, .. } => LocalSkillPayload::Place {
                source_name,
                translated_name: choice.translated_value.clone(),
            },
            LocalSkillPayload::Addressing {
                speaker,
                listener,
                self_term,
                effective_from,
                reader_reveal,
                ..
            } => {
                if speaker.trim().is_empty()
                    || listener.trim().is_empty()
                    || self_term.trim().is_empty()
                {
                    return Err(format!(
                        "đề xuất xưng hô `{}` thiếu người nói, người nghe hoặc tự xưng rõ ràng",
                        cand.candidate_id
                    ));
                }
                let (next_self, next_call) = match choice.translated_value.split_once('/') {
                    Some((s, c)) if !s.trim().is_empty() && !c.trim().is_empty() => {
                        (s.trim().to_owned(), c.trim().to_owned())
                    }
                    _ => (self_term, choice.translated_value.clone()),
                };
                LocalSkillPayload::Addressing {
                    speaker,
                    listener,
                    self_term: next_self,
                    call_term: next_call,
                    effective_from,
                    reader_reveal,
                }
            }
            LocalSkillPayload::Exception {
                related_rule_id, ..
            } => LocalSkillPayload::Exception {
                related_rule_id,
                rule_detail: choice.translated_value.clone(),
            },
        };
        return Ok(built);
    }

    match cand.category {
        CandidateCategory::Style => Ok(LocalSkillPayload::Style {
            rule: choice.translated_value.clone(),
        }),
        CandidateCategory::Character => Ok(LocalSkillPayload::Character {
            source_name: cand.lookup_term.clone(),
            translated_name: choice.translated_value.clone(),
            aliases: Vec::new(),
            reading: None,
        }),
        CandidateCategory::Term => Ok(LocalSkillPayload::Term {
            source_term: cand.lookup_term.clone(),
            translation: choice.translated_value.clone(),
            meaning: cand
                .meaning_key
                .clone()
                .unwrap_or_else(|| "chưa ghi rõ nghĩa".to_owned()),
            reading: None,
        }),
        CandidateCategory::Place => Ok(LocalSkillPayload::Place {
            source_name: cand.lookup_term.clone(),
            translated_name: choice.translated_value.clone(),
        }),
        CandidateCategory::Addressing => Err(format!(
            "đề xuất xưng hô `{}` thiếu thông tin có cấu trúc (người nói, người nghe, tự xưng, cách gọi)",
            cand.candidate_id
        )),
        CandidateCategory::Exception => Ok(LocalSkillPayload::Exception {
            related_rule_id: None,
            rule_detail: choice.translated_value.clone(),
        }),
    }
}

fn normalize_key_text(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

fn normalize_opt_text(opt: Option<&str>) -> String {
    opt.map(normalize_key_text).unwrap_or_default()
}

fn hash_len_prefixed(hasher: &mut Sha256Hasher, bytes: &[u8]) {
    hasher.update(&(bytes.len() as u64).to_be_bytes());
    hasher.update(bytes);
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ApprovalDomainError {
    InvalidEvidence(String),
    InvalidCandidate(String),
}

impl fmt::Display for ApprovalDomainError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidEvidence(msg) => {
                write!(formatter, "bằng chứng đề xuất không hợp lệ: {msg}")
            }
            Self::InvalidCandidate(msg) => write!(formatter, "đề xuất không hợp lệ: {msg}"),
        }
    }
}

impl std::error::Error for ApprovalDomainError {}
