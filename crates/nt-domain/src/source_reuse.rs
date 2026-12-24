//! Pure domain rules for source reuse, mapping/snapshot rebase, target split/merge safety,
//! protected-resource hash verification, two-axis reveal milestone checks, and provenance
//! generation (`P03-T14` / `P03-D08` / `P03-PR-06` / `ADR-003`).

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use crate::addressing::NarrativePosition;
use crate::dependency::{DependencyNodeKind, InvalidationTarget, ScopeIdentifier};
use crate::object::ObjectHash;
use crate::revision::{AuthorKind, RevisionId, TranslationUnitId};
use crate::sha256::Sha256Hasher;
use crate::source_range::{ProtectedResourceHash, SourceBlockId};
use crate::workspace::VolumeId;

pub const MAX_REUSE_REASON_LEN: usize = 512;

/// Identifies one immutable imported snapshot and mapping configuration.
#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct SnapshotBasis {
    pub epub_sha256: [u8; 32],
    pub mapping_version: [u8; 32],
    pub parser_version: String,
}

/// Content-addressed fingerprint joined from `cp05_resource_refs.object_hash` and `alt` text
/// (`P03-PR-06`: prevents reusing units when an image's bytes change under the same path).
#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct ResourceFingerprint {
    pub canonical_path: String,
    pub object_sha256: [u8; 32],
    pub alt_text: Option<String>,
}

#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct DependencyFingerprint {
    pub kind: DependencyNodeKind,
    pub id: ScopeIdentifier,
    pub content_hash: [u8; 32],
}

#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct RuleScopeFingerprint {
    pub rule_id: ScopeIdentifier,
    pub scope_key: String,
    pub version: u64,
    pub content_hash: [u8; 32],
}

#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct RevealMilestoneFingerprint {
    pub entity_id: ScopeIdentifier,
    pub reveal_at: NarrativePosition,
    pub fact_hash: [u8; 32],
}

/// Source anchor metadata for one block/range inside a unit or rebase candidate.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BlockAnchorSignature {
    pub canonical_path: String,
    pub locator_key: String,
    pub block_id: SourceBlockId,
    pub content_hash: [u8; 32],
    pub parser_version: String,
    pub protected_resource_hashes: Vec<ProtectedResourceHash>,
    pub resolved_resources: Vec<ResourceFingerprint>,
    pub range_start: u32,
    pub range_end: u32,
    pub visible_text: String,
}

impl BlockAnchorSignature {
    pub fn canonical_locator_key(&self) -> (&str, &str) {
        (self.canonical_path.as_str(), self.locator_key.as_str())
    }

    pub fn normalized_protected_hashes(&self) -> Vec<ProtectedResourceHash> {
        let mut items = self.protected_resource_hashes.clone();
        items.sort_by(|a, b| {
            a.canonical_path
                .cmp(&b.canonical_path)
                .then(a.sha256.cmp(&b.sha256))
        });
        items
    }

    pub fn normalized_resolved_resources(&self) -> Vec<ResourceFingerprint> {
        let mut items = self.resolved_resources.clone();
        items.sort();
        items
    }
}

/// Describes whether a Vietnamese target revision can be split cleanly when source ranges change.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TargetAlignment {
    /// Atomic unit — keep whole, never slice arbitrarily.
    WholeUnit,
    /// Vietnamese clauses align 1-to-1 with source sub-ranges.
    SeparableSegments { segment_count: usize },
    /// Vietnamese word order is inverted/reordered relative to source ranges; cannot slice safely.
    ReorderedUnseparable,
}

impl TargetAlignment {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::WholeUnit => "whole_unit",
            Self::SeparableSegments { .. } => "separable_segments",
            Self::ReorderedUnseparable => "reordered_unseparable",
        }
    }
}

/// Existing translated unit snapshot considered during rebase/reuse.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ExistingUnitRecord {
    pub unit_id: TranslationUnitId,
    pub chapter_anchor: String,
    pub revision_id: RevisionId,
    pub author_kind: AuthorKind,
    pub snapshot: SnapshotBasis,
    pub ranges: Vec<BlockAnchorSignature>,
    pub target_alignment: TargetAlignment,
    pub dependencies: Vec<DependencyFingerprint>,
    pub rule_scopes: Vec<RuleScopeFingerprint>,
    pub reveal_milestones: Vec<RevealMilestoneFingerprint>,
    pub is_human_translation: bool,
}

/// Candidate unit/range produced by a new mapping boundary or new EPUB snapshot.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RebaseCandidate {
    pub candidate_unit_id: TranslationUnitId,
    pub chapter_anchor: String,
    pub snapshot: SnapshotBasis,
    pub ranges: Vec<BlockAnchorSignature>,
    pub dependencies: Vec<DependencyFingerprint>,
    pub rule_scopes: Vec<RuleScopeFingerprint>,
    pub reveal_milestones: Vec<RevealMilestoneFingerprint>,
    /// True when this candidate belongs to a split/merge boundary seam.
    pub touches_boundary: bool,
    /// When a single original unit was split into multiple candidate sub-ranges.
    pub split_part_count: usize,
    /// When multiple original units were merged into one candidate unit.
    pub merged_from_unit_ids: Vec<TranslationUnitId>,
}

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum EvidenceAnchorKind {
    AddressingEvidence,
    Occurrence,
    RuleRationale,
}

impl EvidenceAnchorKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::AddressingEvidence => "addressing_evidence",
            Self::Occurrence => "occurrence",
            Self::RuleRationale => "rule_rationale",
        }
    }
}

/// Evidence/occurrence anchored to an existing snapshot block that must be revalidated
/// if the snapshot/mapping shifts (`P03-PR-06`).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EvidenceAnchorRef {
    pub evidence_id: ScopeIdentifier,
    pub kind: EvidenceAnchorKind,
    pub block_id: SourceBlockId,
    pub unit_id: TranslationUnitId,
    pub epub_sha256: [u8; 32],
    pub mapping_version: [u8; 32],
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AffectedEvidenceItem {
    pub evidence_id: ScopeIdentifier,
    pub kind: EvidenceAnchorKind,
    pub unit_id: TranslationUnitId,
    pub block_id: SourceBlockId,
    pub reason: ReuseBlockReason,
}

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum RebaseMode {
    SameSnapshotBoundaryChange,
    NewSnapshotReimport,
}

impl RebaseMode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::SameSnapshotBoundaryChange => "same_snapshot_boundary_change",
            Self::NewSnapshotReimport => "new_snapshot_reimport",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum ReuseDecisionKind {
    ReusedWhole,
    KeptWholeNeedsRevalidation,
    NeedsReview,
    SplitTargetNotAllowed,
}

impl ReuseDecisionKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ReusedWhole => "reused_whole",
            Self::KeptWholeNeedsRevalidation => "kept_whole_needs_revalidation",
            Self::NeedsReview => "needs_review",
            Self::SplitTargetNotAllowed => "split_target_not_allowed",
        }
    }

    pub const fn is_reusable(self) -> bool {
        matches!(self, Self::ReusedWhole | Self::KeptWholeNeedsRevalidation)
    }
}

#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum ReuseBlockReason {
    NoCandidateMatch,
    AmbiguousCandidateMatch { candidate_count: usize },
    SourceTextChanged,
    ParserVersionChanged,
    SourceRangeChanged,
    ProtectedStructureChanged,
    ProtectedResourceHashChanged { resource_path: String },
    DependencyChanged { dependency_id: ScopeIdentifier },
    RuleScopeChanged { rule_id: ScopeIdentifier },
    RevealMilestoneChanged { entity_id: ScopeIdentifier },
    UnseparableReorderedTarget,
    MergeBoundaryAmbiguous,
    MissingOrInvalidRange,
    SnapshotEvidenceStale,
}

impl ReuseBlockReason {
    pub const fn code(&self) -> &'static str {
        match self {
            Self::NoCandidateMatch => "no_candidate_match",
            Self::AmbiguousCandidateMatch { .. } => "ambiguous_candidate_match",
            Self::SourceTextChanged => "source_text_changed",
            Self::ParserVersionChanged => "parser_version_changed",
            Self::SourceRangeChanged => "source_range_changed",
            Self::ProtectedStructureChanged => "protected_structure_changed",
            Self::ProtectedResourceHashChanged { .. } => "protected_resource_hash_changed",
            Self::DependencyChanged { .. } => "dependency_changed",
            Self::RuleScopeChanged { .. } => "rule_scope_changed",
            Self::RevealMilestoneChanged { .. } => "reveal_milestone_changed",
            Self::UnseparableReorderedTarget => "unseparable_reordered_target",
            Self::MergeBoundaryAmbiguous => "merge_boundary_ambiguous",
            Self::MissingOrInvalidRange => "missing_or_invalid_range",
            Self::SnapshotEvidenceStale => "snapshot_evidence_stale",
        }
    }

    pub fn description(&self) -> String {
        match self {
            Self::NoCandidateMatch => {
                "Không tìm thấy đơn vị nguồn khớp duy nhất trên bản mới.".to_owned()
            }
            Self::AmbiguousCandidateMatch { candidate_count } => format!(
                "Có {candidate_count} vị trí ứng viên cùng khớp chữ/locator; không tự tái dùng mù."
            ),
            Self::SourceTextChanged => "Nội dung văn bản nguồn đã thay đổi.".to_owned(),
            Self::ParserVersionChanged => "Phiên bản parser nguồn đã thay đổi.".to_owned(),
            Self::SourceRangeChanged => "Khoảng ký tự/đơn vị nguồn (range) đã thay đổi.".to_owned(),
            Self::ProtectedStructureChanged => {
                "Cấu trúc được bảo vệ (ruby/inline/marker/ngắt dòng) đã thay đổi.".to_owned()
            }
            Self::ProtectedResourceHashChanged { resource_path } => {
                format!("Nội dung byte hoặc alt text của tài nguyên `{resource_path}` đã thay đổi.")
            }
            Self::DependencyChanged { dependency_id } => {
                format!("Phụ thuộc ngữ cảnh `{dependency_id}` đã thay đổi.")
            }
            Self::RuleScopeChanged { rule_id } => {
                format!("Phạm vi hoặc nội dung quy tắc `{rule_id}` đã thay đổi.")
            }
            Self::RevealMilestoneChanged { entity_id } => {
                format!("Mốc tiết lộ thông tin của `{entity_id}` đã thay đổi.")
            }
            Self::UnseparableReorderedTarget => {
                "Bản Việt đã đảo trật tự từ nên không thể cắt tự động theo số ký tự nguồn."
                    .to_owned()
            }
            Self::MergeBoundaryAmbiguous => {
                "Gộp chương chứa câu đảo trật tự ở ranh giới; giữ liên kết bản gốc để đối chiếu."
                    .to_owned()
            }
            Self::MissingOrInvalidRange => "Range nguồn rỗng hoặc không hợp lệ.".to_owned(),
            Self::SnapshotEvidenceStale => {
                "Bằng chứng xưng hô hoặc occurrence đang neo vào snapshot/mapping cũ.".to_owned()
            }
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UnitReuseDecision {
    pub old_unit_id: TranslationUnitId,
    pub old_revision_id: RevisionId,
    pub old_chapter_anchor: String,
    pub old_snapshot: SnapshotBasis,
    pub new_unit_id: Option<TranslationUnitId>,
    pub new_chapter_anchor: Option<String>,
    pub new_snapshot: SnapshotBasis,
    pub decision: ReuseDecisionKind,
    pub reasons: Vec<ReuseBlockReason>,
    pub old_block_ids: Vec<SourceBlockId>,
    pub new_block_ids: Vec<SourceBlockId>,
    pub affected_evidence_ids: Vec<ScopeIdentifier>,
    pub preserve_human_translation: bool,
    pub provenance_hash: [u8; 32],
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SourceReuseRequest {
    pub volume_id: VolumeId,
    pub mode: RebaseMode,
    pub target_snapshot: SnapshotBasis,
    pub existing_units: Vec<ExistingUnitRecord>,
    pub candidates: Vec<RebaseCandidate>,
    pub evidence_anchors: Vec<EvidenceAnchorRef>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SourceReusePlan {
    pub mode: RebaseMode,
    pub target_snapshot: SnapshotBasis,
    pub decisions: Vec<UnitReuseDecision>,
    pub reused_units: BTreeSet<TranslationUnitId>,
    pub kept_whole_units: BTreeSet<TranslationUnitId>,
    pub non_reusable_units: BTreeSet<TranslationUnitId>,
    pub context_revalidation_chapters: BTreeSet<String>,
    pub revalidation_evidence: Vec<AffectedEvidenceItem>,
    pub affected_invalidation_targets: Vec<InvalidationTarget>,
    pub boundary_duplication_prevented: usize,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SourceReuseError {
    EmptyParserVersion,
    DuplicateExistingUnitId(TranslationUnitId),
    DuplicateCandidateUnitId(TranslationUnitId),
    DuplicateEvidenceId(ScopeIdentifier),
    EmptyCanonicalPath(TranslationUnitId),
    SnapshotMismatchForSameSnapshotMode,
    CandidateSnapshotMismatch(TranslationUnitId),
}

impl fmt::Display for SourceReuseError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyParserVersion => formatter.write_str("parser_version không được rỗng"),
            Self::DuplicateExistingUnitId(id) => {
                write!(formatter, "trùng unit_id hiện có `{id}`")
            }
            Self::DuplicateCandidateUnitId(id) => {
                write!(formatter, "trùng candidate_unit_id `{id}`")
            }
            Self::DuplicateEvidenceId(id) => write!(formatter, "trùng evidence_id `{id}`"),
            Self::EmptyCanonicalPath(id) => {
                write!(formatter, "canonical_path rỗng ở đơn vị `{id}`")
            }
            Self::SnapshotMismatchForSameSnapshotMode => formatter
                .write_str("đổi boundary trong cùng snapshot yêu cầu epub_sha256 khớp nhau"),
            Self::CandidateSnapshotMismatch(id) => {
                write!(
                    formatter,
                    "snapshot ứng viên `{id}` không khớp target_snapshot"
                )
            }
        }
    }
}

impl std::error::Error for SourceReuseError {}

/// Evaluates deterministic unit reuse/rebase decisions for both same-snapshot boundary changes
/// (`TC14a`, `TC14d`, `TC14f`) and full snapshot reimports (`TC14b`, `TC14c`, `TC14e`, `P03-PR-06`).
pub fn evaluate_source_reuse(
    request: &SourceReuseRequest,
) -> Result<SourceReusePlan, SourceReuseError> {
    if request.target_snapshot.parser_version.trim().is_empty() {
        return Err(SourceReuseError::EmptyParserVersion);
    }

    let mut seen_existing = BTreeSet::new();
    for unit in &request.existing_units {
        if unit.snapshot.parser_version.trim().is_empty() {
            return Err(SourceReuseError::EmptyParserVersion);
        }
        if !seen_existing.insert(unit.unit_id) {
            return Err(SourceReuseError::DuplicateExistingUnitId(unit.unit_id));
        }
        for r in &unit.ranges {
            if r.canonical_path.trim().is_empty() {
                return Err(SourceReuseError::EmptyCanonicalPath(unit.unit_id));
            }
        }
        if request.mode == RebaseMode::SameSnapshotBoundaryChange
            && unit.snapshot.epub_sha256 != request.target_snapshot.epub_sha256
        {
            return Err(SourceReuseError::SnapshotMismatchForSameSnapshotMode);
        }
    }

    let mut seen_candidates = BTreeSet::new();
    for cand in &request.candidates {
        if cand.snapshot.parser_version.trim().is_empty() {
            return Err(SourceReuseError::EmptyParserVersion);
        }
        if cand.snapshot != request.target_snapshot {
            return Err(SourceReuseError::CandidateSnapshotMismatch(
                cand.candidate_unit_id,
            ));
        }
        if !seen_candidates.insert(cand.candidate_unit_id) {
            return Err(SourceReuseError::DuplicateCandidateUnitId(
                cand.candidate_unit_id,
            ));
        }
        for r in &cand.ranges {
            if r.canonical_path.trim().is_empty() {
                return Err(SourceReuseError::EmptyCanonicalPath(cand.candidate_unit_id));
            }
        }
    }

    let mut seen_evidence = BTreeSet::new();
    for ev in &request.evidence_anchors {
        if !seen_evidence.insert(ev.evidence_id.clone()) {
            return Err(SourceReuseError::DuplicateEvidenceId(
                ev.evidence_id.clone(),
            ));
        }
    }

    // Index evidence by old `unit_id`.
    let mut evidence_by_unit: BTreeMap<TranslationUnitId, Vec<&EvidenceAnchorRef>> =
        BTreeMap::new();
    for ev in &request.evidence_anchors {
        evidence_by_unit.entry(ev.unit_id).or_default().push(ev);
    }

    // Index candidates by their ordered canonical `(canonical_path, locator_key)` tuple
    // (for unique anchor matching) and by `merged_from_unit_ids` (for chapter merges).
    let mut candidates_by_locator: BTreeMap<Vec<(String, String)>, Vec<&RebaseCandidate>> =
        BTreeMap::new();
    let mut candidates_by_merged_source: BTreeMap<TranslationUnitId, Vec<&RebaseCandidate>> =
        BTreeMap::new();
    let mut candidates_by_block_id: BTreeMap<Vec<SourceBlockId>, Vec<&RebaseCandidate>> =
        BTreeMap::new();

    for cand in &request.candidates {
        if !cand.ranges.is_empty() {
            candidates_by_locator
                .entry(locator_signature(&cand.ranges))
                .or_default()
                .push(cand);
            candidates_by_block_id
                .entry(cand.ranges.iter().map(|r| r.block_id).collect())
                .or_default()
                .push(cand);
        }
        for src_id in &cand.merged_from_unit_ids {
            candidates_by_merged_source
                .entry(*src_id)
                .or_default()
                .push(cand);
        }
    }

    let mut units_sorted: Vec<&ExistingUnitRecord> = request.existing_units.iter().collect();
    units_sorted.sort_by_key(|u| u.unit_id);

    let mut decisions = Vec::with_capacity(units_sorted.len());
    let mut reused_units = BTreeSet::new();
    let mut kept_whole_units = BTreeSet::new();
    let mut non_reusable_units = BTreeSet::new();
    let mut context_revalidation_chapters = BTreeSet::new();
    let mut revalidation_evidence = Vec::new();
    let mut affected_invalidation_targets = Vec::new();
    let mut boundary_duplication_prevented = 0_usize;

    // Pre-pass: compute candidate claims across all non-early-exit units so any collision
    // marks ALL colliding units identically (order-independent, CP07-B02).
    let find_matches = |unit: &ExistingUnitRecord, old_block_ids: &[SourceBlockId]| {
        let loc_key = locator_signature(&unit.ranges);
        match request.mode {
            RebaseMode::SameSnapshotBoundaryChange => candidates_by_block_id
                .get(old_block_ids)
                .cloned()
                .or_else(|| candidates_by_locator.get(&loc_key).cloned())
                .unwrap_or_default(),
            RebaseMode::NewSnapshotReimport => candidates_by_locator
                .get(&loc_key)
                .cloned()
                .unwrap_or_default(),
        }
    };
    let mut candidate_claim_counts: BTreeMap<TranslationUnitId, usize> = BTreeMap::new();
    for unit in &units_sorted {
        if unit.ranges.is_empty() || unit.ranges.iter().any(|r| r.range_end <= r.range_start) {
            continue;
        }
        if candidates_by_merged_source.contains_key(&unit.unit_id) {
            continue;
        }
        let old_block_ids: Vec<SourceBlockId> = unit.ranges.iter().map(|r| r.block_id).collect();
        let matched = find_matches(unit, &old_block_ids);
        let has_split_parts = matched.iter().any(|c| c.split_part_count > 1);
        if matched.len() == 1 && !has_split_parts {
            *candidate_claim_counts
                .entry(matched[0].candidate_unit_id)
                .or_insert(0) += 1;
        }
    }

    for unit in units_sorted {
        let old_block_ids: Vec<SourceBlockId> = unit.ranges.iter().map(|r| r.block_id).collect();
        let unit_evidence = evidence_by_unit
            .get(&unit.unit_id)
            .cloned()
            .unwrap_or_default();

        // Reject malformed/empty ranges immediately.
        if unit.ranges.is_empty() || unit.ranges.iter().any(|r| r.range_end <= r.range_start) {
            let reasons = vec![ReuseBlockReason::MissingOrInvalidRange];
            let ev_ids = collect_evidence_for_unit(
                &unit_evidence,
                ReuseBlockReason::MissingOrInvalidRange,
                &mut revalidation_evidence,
            );
            context_revalidation_chapters.insert(unit.chapter_anchor.clone());
            non_reusable_units.insert(unit.unit_id);
            affected_invalidation_targets.push(InvalidationTarget::Unit {
                volume_id: request.volume_id.clone(),
                unit_id: unit.unit_id,
            });
            decisions.push(build_decision(
                unit,
                None,
                None,
                &request.target_snapshot,
                ReuseDecisionKind::NeedsReview,
                reasons,
                old_block_ids,
                Vec::new(),
                ev_ids,
            ));
            continue;
        }

        // Case 1: Check explicit chapter merge involving this unit for ALL alignment kinds (`TC14f`, `CP07-B02`).
        if let Some(merge_cands) = candidates_by_merged_source.get(&unit.unit_id) {
            if merge_cands.len() > 1 {
                boundary_duplication_prevented += merge_cands.len().saturating_sub(1);
                let reasons = vec![ReuseBlockReason::AmbiguousCandidateMatch {
                    candidate_count: merge_cands.len(),
                }];
                let ev_ids = collect_evidence_for_unit(
                    &unit_evidence,
                    ReuseBlockReason::MergeBoundaryAmbiguous,
                    &mut revalidation_evidence,
                );
                context_revalidation_chapters.insert(unit.chapter_anchor.clone());
                for mc in merge_cands {
                    context_revalidation_chapters.insert(mc.chapter_anchor.clone());
                }
                non_reusable_units.insert(unit.unit_id);
                affected_invalidation_targets.push(InvalidationTarget::Unit {
                    volume_id: request.volume_id.clone(),
                    unit_id: unit.unit_id,
                });
                decisions.push(build_decision(
                    unit,
                    None,
                    None,
                    &request.target_snapshot,
                    ReuseDecisionKind::NeedsReview,
                    reasons,
                    old_block_ids,
                    Vec::new(),
                    ev_ids,
                ));
                continue;
            }
            let merge_cand = merge_cands[0];
            if merge_cand.touches_boundary
                || merge_cand.merged_from_unit_ids.len() > 1
                || unit.target_alignment == TargetAlignment::ReorderedUnseparable
            {
                boundary_duplication_prevented += 1;
                let reasons = vec![ReuseBlockReason::MergeBoundaryAmbiguous];
                let ev_ids = collect_evidence_for_unit(
                    &unit_evidence,
                    ReuseBlockReason::MergeBoundaryAmbiguous,
                    &mut revalidation_evidence,
                );
                context_revalidation_chapters.insert(unit.chapter_anchor.clone());
                context_revalidation_chapters.insert(merge_cand.chapter_anchor.clone());
                non_reusable_units.insert(unit.unit_id);
                affected_invalidation_targets.push(InvalidationTarget::Unit {
                    volume_id: request.volume_id.clone(),
                    unit_id: unit.unit_id,
                });
                decisions.push(build_decision(
                    unit,
                    Some(merge_cand.candidate_unit_id),
                    Some(merge_cand.chapter_anchor.clone()),
                    &request.target_snapshot,
                    ReuseDecisionKind::NeedsReview,
                    reasons,
                    old_block_ids,
                    merge_cand.ranges.iter().map(|r| r.block_id).collect(),
                    ev_ids,
                ));
                continue;
            }
        }

        // Case 2: Find matching candidate(s) and keep ambiguous multi-match separate from splits (`CP07-B02`).
        let matched = find_matches(unit, &old_block_ids);
        let has_split_parts = matched.iter().any(|c| c.split_part_count > 1);
        let partial_overlap =
            matched.is_empty() && has_partial_block_overlap(unit, &request.candidates);
        let is_ambiguous = matched.len() > 1 && !has_split_parts;
        let is_split = has_split_parts || partial_overlap;

        if is_ambiguous {
            boundary_duplication_prevented += matched.len().saturating_sub(1);
            let reason = ReuseBlockReason::AmbiguousCandidateMatch {
                candidate_count: matched.len(),
            };
            let ev_ids = collect_evidence_for_unit(
                &unit_evidence,
                reason.clone(),
                &mut revalidation_evidence,
            );
            context_revalidation_chapters.insert(unit.chapter_anchor.clone());
            non_reusable_units.insert(unit.unit_id);
            affected_invalidation_targets.push(InvalidationTarget::Unit {
                volume_id: request.volume_id.clone(),
                unit_id: unit.unit_id,
            });
            decisions.push(build_decision(
                unit,
                None,
                None,
                &request.target_snapshot,
                ReuseDecisionKind::NeedsReview,
                vec![reason],
                old_block_ids,
                matched
                    .iter()
                    .flat_map(|m| m.ranges.iter().map(|r| r.block_id))
                    .collect(),
                ev_ids,
            ));
            continue;
        }

        if is_split {
            let (kind, reason) = if unit.target_alignment == TargetAlignment::ReorderedUnseparable {
                // Never slice Vietnamese text by source char count or duplicate boundary sentences.
                boundary_duplication_prevented += matched.len().max(1);
                (
                    ReuseDecisionKind::SplitTargetNotAllowed,
                    ReuseBlockReason::UnseparableReorderedTarget,
                )
            } else {
                // Explicit partial-split handling for WholeUnit and SeparableSegments (no fallthrough).
                if matched.len() > 1 {
                    boundary_duplication_prevented += matched.len().saturating_sub(1);
                }
                (
                    ReuseDecisionKind::NeedsReview,
                    ReuseBlockReason::SourceRangeChanged,
                )
            };
            let ev_ids = collect_evidence_for_unit(
                &unit_evidence,
                reason.clone(),
                &mut revalidation_evidence,
            );
            context_revalidation_chapters.insert(unit.chapter_anchor.clone());
            for m in &matched {
                context_revalidation_chapters.insert(m.chapter_anchor.clone());
            }
            non_reusable_units.insert(unit.unit_id);
            affected_invalidation_targets.push(InvalidationTarget::Unit {
                volume_id: request.volume_id.clone(),
                unit_id: unit.unit_id,
            });
            decisions.push(build_decision(
                unit,
                None,
                matched.first().map(|m| m.chapter_anchor.clone()),
                &request.target_snapshot,
                kind,
                vec![reason],
                old_block_ids,
                matched
                    .iter()
                    .flat_map(|m| m.ranges.iter().map(|r| r.block_id))
                    .collect(),
                ev_ids,
            ));
            continue;
        }

        let Some(candidate) = matched.first().copied() else {
            let reasons = vec![ReuseBlockReason::NoCandidateMatch];
            let ev_ids = collect_evidence_for_unit(
                &unit_evidence,
                ReuseBlockReason::NoCandidateMatch,
                &mut revalidation_evidence,
            );
            context_revalidation_chapters.insert(unit.chapter_anchor.clone());
            non_reusable_units.insert(unit.unit_id);
            affected_invalidation_targets.push(InvalidationTarget::Unit {
                volume_id: request.volume_id.clone(),
                unit_id: unit.unit_id,
            });
            decisions.push(build_decision(
                unit,
                None,
                None,
                &request.target_snapshot,
                ReuseDecisionKind::NeedsReview,
                reasons,
                old_block_ids,
                Vec::new(),
                ev_ids,
            ));
            continue;
        };

        // Order-independent anti-duplication guard: ALL colliding old units become NeedsReview.
        let claim_count = candidate_claim_counts
            .get(&candidate.candidate_unit_id)
            .copied()
            .unwrap_or(1);
        if claim_count > 1 {
            boundary_duplication_prevented += 1;
            let reason = ReuseBlockReason::AmbiguousCandidateMatch {
                candidate_count: claim_count,
            };
            let ev_ids = collect_evidence_for_unit(
                &unit_evidence,
                reason.clone(),
                &mut revalidation_evidence,
            );
            context_revalidation_chapters.insert(unit.chapter_anchor.clone());
            context_revalidation_chapters.insert(candidate.chapter_anchor.clone());
            non_reusable_units.insert(unit.unit_id);
            affected_invalidation_targets.push(InvalidationTarget::Unit {
                volume_id: request.volume_id.clone(),
                unit_id: unit.unit_id,
            });
            decisions.push(build_decision(
                unit,
                None,
                Some(candidate.chapter_anchor.clone()),
                &request.target_snapshot,
                ReuseDecisionKind::NeedsReview,
                vec![reason],
                old_block_ids,
                candidate.ranges.iter().map(|r| r.block_id).collect(),
                ev_ids,
            ));
            continue;
        }

        let new_block_ids: Vec<SourceBlockId> =
            candidate.ranges.iter().map(|r| r.block_id).collect();
        let reasons = compare_unit_and_candidate(unit, candidate);

        if reasons.is_empty() {
            // Check whether snapshot/mapping changed for any evidence anchored to old block/snapshot (`P03-PR-06`).
            let snapshot_shifted = unit.snapshot.epub_sha256 != candidate.snapshot.epub_sha256
                || unit.snapshot.mapping_version != candidate.snapshot.mapping_version
                || old_block_ids != new_block_ids;
            let ev_ids = if snapshot_shifted && !unit_evidence.is_empty() {
                collect_evidence_for_unit(
                    &unit_evidence,
                    ReuseBlockReason::SnapshotEvidenceStale,
                    &mut revalidation_evidence,
                )
            } else {
                Vec::new()
            };

            if candidate.touches_boundary {
                // Unit itself stays intact whole, but seam/chapter context must be revalidated (`TC14a`).
                kept_whole_units.insert(unit.unit_id);
                context_revalidation_chapters.insert(candidate.chapter_anchor.clone());
                affected_invalidation_targets.push(InvalidationTarget::Unit {
                    volume_id: request.volume_id.clone(),
                    unit_id: unit.unit_id,
                });
                decisions.push(build_decision(
                    unit,
                    Some(candidate.candidate_unit_id),
                    Some(candidate.chapter_anchor.clone()),
                    &candidate.snapshot,
                    ReuseDecisionKind::KeptWholeNeedsRevalidation,
                    Vec::new(),
                    old_block_ids,
                    new_block_ids,
                    ev_ids,
                ));
            } else {
                // Completely intact unit — reused cleanly without touching distant reviews (`TC14b`, `TC14e` control, `TC14f`).
                reused_units.insert(unit.unit_id);
                decisions.push(build_decision(
                    unit,
                    Some(candidate.candidate_unit_id),
                    Some(candidate.chapter_anchor.clone()),
                    &candidate.snapshot,
                    ReuseDecisionKind::ReusedWhole,
                    Vec::new(),
                    old_block_ids,
                    new_block_ids,
                    ev_ids,
                ));
            }
        } else {
            // Basis mismatch: never silently reuse; preserve human translation link for comparison (`TC14c`, `TC14e`).
            let primary_reason = reasons[0].clone();
            let ev_ids = collect_evidence_for_unit(
                &unit_evidence,
                primary_reason,
                &mut revalidation_evidence,
            );
            context_revalidation_chapters.insert(unit.chapter_anchor.clone());
            context_revalidation_chapters.insert(candidate.chapter_anchor.clone());
            non_reusable_units.insert(unit.unit_id);
            affected_invalidation_targets.push(InvalidationTarget::Unit {
                volume_id: request.volume_id.clone(),
                unit_id: unit.unit_id,
            });
            decisions.push(build_decision(
                unit,
                Some(candidate.candidate_unit_id),
                Some(candidate.chapter_anchor.clone()),
                &candidate.snapshot,
                ReuseDecisionKind::NeedsReview,
                reasons,
                old_block_ids,
                new_block_ids,
                ev_ids,
            ));
        }
    }

    revalidation_evidence.sort_by(|a, b| {
        a.evidence_id
            .cmp(&b.evidence_id)
            .then(a.unit_id.cmp(&b.unit_id))
    });

    Ok(SourceReusePlan {
        mode: request.mode,
        target_snapshot: request.target_snapshot.clone(),
        decisions,
        reused_units,
        kept_whole_units,
        non_reusable_units,
        context_revalidation_chapters,
        revalidation_evidence,
        affected_invalidation_targets,
        boundary_duplication_prevented,
    })
}

fn locator_signature(ranges: &[BlockAnchorSignature]) -> Vec<(String, String)> {
    ranges
        .iter()
        .map(|r| (r.canonical_path.clone(), r.locator_key.clone()))
        .collect()
}

fn has_partial_block_overlap(unit: &ExistingUnitRecord, candidates: &[RebaseCandidate]) -> bool {
    let old_blocks: BTreeSet<SourceBlockId> = unit.ranges.iter().map(|r| r.block_id).collect();
    candidates.iter().any(|cand| {
        cand.ranges.iter().any(|r| {
            old_blocks.contains(&r.block_id)
                && unit.ranges.iter().any(|old_r| {
                    old_r.block_id == r.block_id
                        && (old_r.range_start != r.range_start || old_r.range_end != r.range_end)
                })
        })
    })
}

fn compare_unit_and_candidate(
    unit: &ExistingUnitRecord,
    candidate: &RebaseCandidate,
) -> Vec<ReuseBlockReason> {
    let mut reasons = BTreeSet::new();

    if unit.snapshot.parser_version != candidate.snapshot.parser_version {
        reasons.insert(ReuseBlockReason::ParserVersionChanged);
    }

    if unit.ranges.len() != candidate.ranges.len() {
        reasons.insert(ReuseBlockReason::SourceRangeChanged);
    } else {
        for (old_r, new_r) in unit.ranges.iter().zip(&candidate.ranges) {
            if old_r.parser_version != new_r.parser_version {
                reasons.insert(ReuseBlockReason::ParserVersionChanged);
            }
            if old_r.range_start != new_r.range_start || old_r.range_end != new_r.range_end {
                reasons.insert(ReuseBlockReason::SourceRangeChanged);
            }
            if old_r.content_hash != new_r.content_hash || old_r.visible_text != new_r.visible_text
            {
                reasons.insert(ReuseBlockReason::SourceTextChanged);
            }
            if old_r.normalized_protected_hashes() != new_r.normalized_protected_hashes() {
                reasons.insert(ReuseBlockReason::ProtectedStructureChanged);
            }
            // P03-PR-06: Compare resolved `cp05_resource_refs.object_hash` and `alt_text`!
            compare_resolved_resources(
                &old_r.normalized_resolved_resources(),
                &new_r.normalized_resolved_resources(),
                &mut reasons,
            );
        }
    }

    // Compare dependencies.
    compare_dependencies(&unit.dependencies, &candidate.dependencies, &mut reasons);

    // Compare rule scopes.
    compare_rule_scopes(&unit.rule_scopes, &candidate.rule_scopes, &mut reasons);

    // Compare two-axis reveal milestones (`P03-PR-06` / `P03-D05`).
    compare_reveal_milestones(
        &unit.reveal_milestones,
        &candidate.reveal_milestones,
        &mut reasons,
    );

    reasons.into_iter().collect()
}

type ResourceValueSet<'a> = BTreeSet<(&'a [u8; 32], Option<&'a str>)>;
type RuleScopeValueSet<'a> = BTreeSet<(&'a str, u64, &'a [u8; 32])>;

fn compare_resolved_resources(
    old_items: &[ResourceFingerprint],
    new_items: &[ResourceFingerprint],
    reasons: &mut BTreeSet<ReuseBlockReason>,
) {
    let mut old_map: BTreeMap<&str, ResourceValueSet<'_>> = BTreeMap::new();
    for r in old_items {
        old_map
            .entry(r.canonical_path.as_str())
            .or_default()
            .insert((&r.object_sha256, r.alt_text.as_deref()));
    }
    let mut new_map: BTreeMap<&str, ResourceValueSet<'_>> = BTreeMap::new();
    for r in new_items {
        new_map
            .entry(r.canonical_path.as_str())
            .or_default()
            .insert((&r.object_sha256, r.alt_text.as_deref()));
    }
    let all_paths: BTreeSet<&str> = old_map.keys().chain(new_map.keys()).copied().collect();
    for path in all_paths {
        if old_map.get(path) != new_map.get(path) {
            reasons.insert(ReuseBlockReason::ProtectedResourceHashChanged {
                resource_path: path.to_owned(),
            });
        }
    }
}

fn compare_dependencies(
    old_deps: &[DependencyFingerprint],
    new_deps: &[DependencyFingerprint],
    reasons: &mut BTreeSet<ReuseBlockReason>,
) {
    let mut old_map: BTreeMap<(&DependencyNodeKind, &ScopeIdentifier), BTreeSet<&[u8; 32]>> =
        BTreeMap::new();
    for d in old_deps {
        old_map
            .entry((&d.kind, &d.id))
            .or_default()
            .insert(&d.content_hash);
    }
    let mut new_map: BTreeMap<(&DependencyNodeKind, &ScopeIdentifier), BTreeSet<&[u8; 32]>> =
        BTreeMap::new();
    for d in new_deps {
        new_map
            .entry((&d.kind, &d.id))
            .or_default()
            .insert(&d.content_hash);
    }
    let all_keys: BTreeSet<_> = old_map.keys().chain(new_map.keys()).copied().collect();
    for key in all_keys {
        if old_map.get(&key) != new_map.get(&key) {
            reasons.insert(ReuseBlockReason::DependencyChanged {
                dependency_id: key.1.clone(),
            });
        }
    }
}

fn compare_rule_scopes(
    old_rules: &[RuleScopeFingerprint],
    new_rules: &[RuleScopeFingerprint],
    reasons: &mut BTreeSet<ReuseBlockReason>,
) {
    let mut old_map: BTreeMap<&ScopeIdentifier, RuleScopeValueSet<'_>> = BTreeMap::new();
    for r in old_rules {
        old_map.entry(&r.rule_id).or_default().insert((
            r.scope_key.as_str(),
            r.version,
            &r.content_hash,
        ));
    }
    let mut new_map: BTreeMap<&ScopeIdentifier, RuleScopeValueSet<'_>> = BTreeMap::new();
    for r in new_rules {
        new_map.entry(&r.rule_id).or_default().insert((
            r.scope_key.as_str(),
            r.version,
            &r.content_hash,
        ));
    }
    let all_rules: BTreeSet<_> = old_map.keys().chain(new_map.keys()).copied().collect();
    for rule_id in all_rules {
        if old_map.get(rule_id) != new_map.get(rule_id) {
            reasons.insert(ReuseBlockReason::RuleScopeChanged {
                rule_id: rule_id.clone(),
            });
        }
    }
}

fn compare_reveal_milestones(
    old_items: &[RevealMilestoneFingerprint],
    new_items: &[RevealMilestoneFingerprint],
    reasons: &mut BTreeSet<ReuseBlockReason>,
) {
    let mut old_map: BTreeMap<&ScopeIdentifier, BTreeSet<(&NarrativePosition, &[u8; 32])>> =
        BTreeMap::new();
    for m in old_items {
        old_map
            .entry(&m.entity_id)
            .or_default()
            .insert((&m.reveal_at, &m.fact_hash));
    }
    let mut new_map: BTreeMap<&ScopeIdentifier, BTreeSet<(&NarrativePosition, &[u8; 32])>> =
        BTreeMap::new();
    for m in new_items {
        new_map
            .entry(&m.entity_id)
            .or_default()
            .insert((&m.reveal_at, &m.fact_hash));
    }
    let all_entities: BTreeSet<_> = old_map.keys().chain(new_map.keys()).copied().collect();
    for entity_id in all_entities {
        if old_map.get(entity_id) != new_map.get(entity_id) {
            reasons.insert(ReuseBlockReason::RevealMilestoneChanged {
                entity_id: entity_id.clone(),
            });
        }
    }
}

fn collect_evidence_for_unit(
    unit_evidence: &[&EvidenceAnchorRef],
    reason: ReuseBlockReason,
    out: &mut Vec<AffectedEvidenceItem>,
) -> Vec<ScopeIdentifier> {
    let mut ids = Vec::with_capacity(unit_evidence.len());
    for ev in unit_evidence {
        ids.push(ev.evidence_id.clone());
        out.push(AffectedEvidenceItem {
            evidence_id: ev.evidence_id.clone(),
            kind: ev.kind,
            unit_id: ev.unit_id,
            block_id: ev.block_id,
            reason: reason.clone(),
        });
    }
    ids.sort();
    ids
}

#[allow(clippy::too_many_arguments)]
fn build_decision(
    unit: &ExistingUnitRecord,
    new_unit_id: Option<TranslationUnitId>,
    new_chapter_anchor: Option<String>,
    new_snapshot: &SnapshotBasis,
    decision: ReuseDecisionKind,
    reasons: Vec<ReuseBlockReason>,
    old_block_ids: Vec<SourceBlockId>,
    new_block_ids: Vec<SourceBlockId>,
    affected_evidence_ids: Vec<ScopeIdentifier>,
) -> UnitReuseDecision {
    let mut hasher = Sha256Hasher::new();
    hasher.update(b"nt-p03-source-reuse-provenance-v1\0");
    hasher.update(unit.unit_id.as_bytes());
    hasher.update(unit.revision_id.as_str().as_bytes());
    hasher.update(&unit.snapshot.epub_sha256);
    hasher.update(&unit.snapshot.mapping_version);
    hasher.update(unit.snapshot.parser_version.as_bytes());
    hasher.update(&new_snapshot.epub_sha256);
    hasher.update(&new_snapshot.mapping_version);
    hasher.update(new_snapshot.parser_version.as_bytes());
    if let Some(nid) = new_unit_id {
        hasher.update(&[1]);
        hasher.update(nid.as_bytes());
    } else {
        hasher.update(&[0]);
    }
    hasher.update(decision.as_str().as_bytes());
    hasher.update(&[0xff]);
    for r in &reasons {
        hasher.update(r.code().as_bytes());
        hasher.update(&[0]);
        match r {
            ReuseBlockReason::AmbiguousCandidateMatch { candidate_count } => {
                hasher.update(&candidate_count.to_be_bytes());
            }
            ReuseBlockReason::ProtectedResourceHashChanged { resource_path } => {
                hasher.update(resource_path.as_bytes());
            }
            ReuseBlockReason::DependencyChanged { dependency_id } => {
                hasher.update(dependency_id.as_str().as_bytes());
            }
            ReuseBlockReason::RuleScopeChanged { rule_id } => {
                hasher.update(rule_id.as_str().as_bytes());
            }
            ReuseBlockReason::RevealMilestoneChanged { entity_id } => {
                hasher.update(entity_id.as_str().as_bytes());
            }
            _ => {}
        }
        hasher.update(&[0]);
    }
    hasher.update(&[0xff]);
    for ev_id in &affected_evidence_ids {
        hasher.update(ev_id.as_str().as_bytes());
        hasher.update(&[0]);
    }
    hasher.update(&[u8::from(unit.is_human_translation)]);
    hasher.update(&[0xff]);
    for b in &old_block_ids {
        hasher.update(b.as_bytes());
    }
    hasher.update(&[0xff]);
    for b in &new_block_ids {
        hasher.update(b.as_bytes());
    }
    let provenance_hash = hasher.finalize();

    UnitReuseDecision {
        old_unit_id: unit.unit_id,
        old_revision_id: unit.revision_id.clone(),
        old_chapter_anchor: unit.chapter_anchor.clone(),
        old_snapshot: unit.snapshot.clone(),
        new_unit_id,
        new_chapter_anchor,
        new_snapshot: new_snapshot.clone(),
        decision,
        reasons,
        old_block_ids,
        new_block_ids,
        affected_evidence_ids,
        preserve_human_translation: unit.is_human_translation,
        provenance_hash,
    }
}

/// Helper formatting a deterministic hex digest for provenance records.
pub fn provenance_hash_hex(hash: [u8; 32]) -> String {
    ObjectHash::from_bytes(hash).to_hex()
}
