//! Pure domain context resolver, precedence rules, conflict reporting, and
//! deterministic provenance tracking (P03-T07 / P03-D05 / Q09 / Q12 / Q16).

use std::collections::{BTreeMap, BTreeSet};

use crate::addressing::{
    AddressingException, AddressingQuery, AddressingResolution, CharacterDirectory,
    DirectedAddressingRule, NarrativePosition, RuleProvenance, StoryInterval, StoryPosition,
    resolve_addressing,
};
use crate::dependency::{DependencyNode, RuleScope, ScopeIdentifier};
use crate::revision::TranslationUnitId;
use crate::sha256::Sha256Hasher;
use crate::skills::{
    GoldExampleGroup, GuardrailPair, SharedContentRole, SharedMarkdownDocument, SkillStage,
    TableData, language_tag_matches,
};
use crate::workspace::{SeriesId, VolumeId};

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum ContentKind {
    Dialogue,
    Narration,
    Quote,
    Mixed,
}

impl ContentKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Dialogue => "dialogue",
            Self::Narration => "narration",
            Self::Quote => "quote",
            Self::Mixed => "mixed",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum ContextTier {
    SeriesApprovedRule,
    SharedMandatoryGuideline,
    SharedLookup,
    SharedExample,
    SharedCritique,
    SharedReference,
}

impl ContextTier {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::SeriesApprovedRule => "series_approved_rule",
            Self::SharedMandatoryGuideline => "shared_mandatory_guideline",
            Self::SharedLookup => "shared_lookup",
            Self::SharedExample => "shared_example",
            Self::SharedCritique => "shared_critique",
            Self::SharedReference => "shared_reference",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LocalRuleInput {
    pub rule_id: ScopeIdentifier,
    pub rule_version: u64,
    pub series_id: SeriesId,
    /// Stable topic key used for override and conflict checks (e.g. `"term:先輩"`, `"style:tone"`).
    pub topic_key: String,
    pub directive_value: String,
    pub scope: RuleScope,
    pub story_interval: Option<StoryInterval>,
    pub reader_reveal_from: Option<NarrativePosition>,
    pub stages: Vec<SkillStage>,
    pub target_languages: Vec<String>,
    pub required_conditions: Vec<String>,
    pub entity_ids: Vec<ScopeIdentifier>,
    pub approved: bool,
    pub active_synced: bool,
    pub provenance: RuleProvenance,
}

impl LocalRuleInput {
    pub fn dependency_node(&self) -> DependencyNode {
        DependencyNode::RuleEntry {
            rule_id: self.rule_id.clone(),
            rule_version: self.rule_version,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SharedDirective {
    pub directive_id: ScopeIdentifier,
    pub topic_key: String,
    pub directive_value: String,
    pub mandatory: bool,
    pub languages: Vec<String>,
    pub stages: Vec<SkillStage>,
    pub required_conditions: Vec<String>,
    pub source_line: usize,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SharedSourceInput {
    pub source_id: ScopeIdentifier,
    pub relative_path: String,
    pub enabled: bool,
    pub stages: Vec<SkillStage>,
    pub pinned_sha256: [u8; 32],
    pub config_version: u64,
    pub document: SharedMarkdownDocument,
    pub directives: Vec<SharedDirective>,
}

impl SharedSourceInput {
    pub fn dependency_node(&self) -> DependencyNode {
        DependencyNode::SharedLibrarySource {
            source_id: self.source_id.clone(),
            content_sha256: self.pinned_sha256,
            config_version: self.config_version,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PendingCandidateRule {
    pub candidate_id: ScopeIdentifier,
    pub topic_key: String,
    pub proposed_value: String,
    pub provenance: RuleProvenance,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ContextResolutionRequest {
    pub series_id: SeriesId,
    pub volume_id: VolumeId,
    pub chapter_anchor: Option<ScopeIdentifier>,
    pub scene_anchor: Option<ScopeIdentifier>,
    pub unit_id: Option<TranslationUnitId>,
    pub target_language: String,
    pub stage: SkillStage,
    pub content_kind: ContentKind,
    pub reading_position: NarrativePosition,
    pub story_time: StoryPosition,
    pub is_flashback: bool,
    pub lookup_keys: Vec<String>,
    pub active_entity_ids: BTreeSet<ScopeIdentifier>,
    pub provided_conditions: BTreeSet<String>,
    pub addressing_queries: Vec<AddressingQuery>,
    pub optional_budget_bytes: Option<usize>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SelectedPayload {
    RuleDirective {
        topic_key: String,
        value: String,
    },
    LookupSection {
        heading: String,
        body: String,
        tables: Vec<TableData>,
        role: SharedContentRole,
    },
    GoldExample {
        heading: String,
        group: GoldExampleGroup,
    },
    Guardrail {
        heading: String,
        pair: GuardrailPair,
    },
    ReferenceNote {
        heading: String,
        body: String,
    },
}

impl SelectedPayload {
    pub fn estimated_bytes(&self) -> usize {
        match self {
            Self::RuleDirective { topic_key, value } => topic_key.len() + value.len(),
            Self::LookupSection {
                heading,
                body,
                tables,
                ..
            } => {
                heading.len()
                    + body.len()
                    + tables
                        .iter()
                        .map(|t| {
                            t.headers.iter().map(String::len).sum::<usize>()
                                + t.rows
                                    .iter()
                                    .flat_map(|r| r.iter().map(String::len))
                                    .sum::<usize>()
                        })
                        .sum::<usize>()
            }
            Self::GoldExample { heading, group } => {
                heading.len()
                    + group.source_jp.as_deref().map_or(0, str::len)
                    + group.english.as_deref().map_or(0, str::len)
                    + group.vietnamese.as_deref().map_or(0, str::len)
                    + group.explanation.as_deref().map_or(0, str::len)
            }
            Self::Guardrail { heading, pair } => {
                heading.len()
                    + pair.bad_label.len()
                    + pair.bad_text.len()
                    + pair.good_label.len()
                    + pair.good_text.len()
                    + pair.explanation.as_deref().map_or(0, str::len)
            }
            Self::ReferenceNote { heading, body } => heading.len() + body.len(),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SelectedContextItem {
    pub item_id: String,
    pub tier: ContextTier,
    pub mandatory: bool,
    pub version: u64,
    pub scope_label: String,
    pub reason: String,
    pub provenance: RuleProvenance,
    pub reading_position: NarrativePosition,
    pub story_time: StoryPosition,
    pub payload: SelectedPayload,
}

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum ExclusionReason {
    SourceDisabled,
    PendingSync,
    UnapprovedCandidate,
    StageMismatch,
    LanguageMismatch,
    ScopeMismatch,
    StoryTimeOutOfRange,
    FutureRevealFiltered,
    EntityMismatch,
    ContentKindMismatch,
    OverOptionalBudget,
    CrossSeriesExcluded,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ExcludedContextItem {
    pub item_id: String,
    pub version: u64,
    pub reason: ExclusionReason,
    pub detail: String,
    pub provenance: RuleProvenance,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SupersededContextItem {
    pub item_id: String,
    pub topic_key: String,
    pub overridden_by_rule_id: ScopeIdentifier,
    pub overridden_by_version: u64,
    pub reason: String,
    pub provenance: RuleProvenance,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ContextSourceRef {
    pub item_id: String,
    pub tier: ContextTier,
    pub version: u64,
    pub value: String,
    pub provenance: RuleProvenance,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ContextConflict {
    pub topic_key: String,
    pub sources: Vec<ContextSourceRef>,
    pub reason: String,
}

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum ClarificationReason {
    MissingActivationCondition,
    AmbiguousAlias,
    UndeterminedAddressing,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ContextClarification {
    pub item_id: String,
    pub reason: ClarificationReason,
    pub detail: String,
    pub provenance: Option<RuleProvenance>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ContextStatus {
    Ready,
    NeedsClarification,
    BlockedByConflict,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ContextSelection {
    pub series_id: SeriesId,
    pub stage: SkillStage,
    pub target_language: String,
    pub status: ContextStatus,
    pub mandatory_items: Vec<SelectedContextItem>,
    pub optional_items: Vec<SelectedContextItem>,
    pub addressing_resolutions: Vec<AddressingResolution>,
    pub excluded_items: Vec<ExcludedContextItem>,
    pub superseded_items: Vec<SupersededContextItem>,
    pub conflicts: Vec<ContextConflict>,
    pub clarifications: Vec<ContextClarification>,
    /// Complete set of every rule, shared source, and addressing pair supplied into this
    /// context selection so P03-T04 invalidation tracks all supplied dependencies.
    pub supplied_dependencies: Vec<DependencyNode>,
    /// Deterministic SHA-256 fingerprint proving output invariance under input reordering.
    pub selection_fingerprint: [u8; 32],
}

impl ContextSelection {
    pub fn has_blockers(&self) -> bool {
        !self.conflicts.is_empty() || !self.clarifications.is_empty()
    }
}

/// Deterministic context resolver implementing `#p03-skill-resolve`, `P03-T07`, and `P03-D05`:
/// - Input order is normalized canonically before filtering/precedence checks.
/// - Series-approved rules supersede mandatory shared guidelines on the same `topic_key`.
/// - Most-specific matching `RuleScope` wins (`Unit > Scene > Chapter > Volume > WholeSeries`).
/// - Examples, guardrails, and references stay advisory and never override rules.
/// - Conflicting mandatory rules at the same highest tier are reported with ALL sources.
/// - Missing activation conditions and unresolved aliases produce `clarifications` (separate from
///   `conflicts`).
/// - Optional items obey `optional_budget_bytes`; mandatory rules are never silently dropped.
pub fn resolve_context(
    request: &ContextResolutionRequest,
    directory: &CharacterDirectory,
    addressing_rules: &[DirectedAddressingRule],
    addressing_exceptions: &[AddressingException],
    local_rules: &[LocalRuleInput],
    shared_sources: &[SharedSourceInput],
    pending_candidates: &[PendingCandidateRule],
) -> ContextSelection {
    let mut mandatory_items = Vec::new();
    let mut optional_items = Vec::new();
    let mut excluded_items = Vec::new();
    let mut superseded_items = Vec::new();
    let mut conflicts = Vec::new();
    let mut clarifications = Vec::new();
    let mut supplied_deps: BTreeMap<String, DependencyNode> = BTreeMap::new();

    // 1. Explicitly record unapproved candidates as excluded so they never activate (TC07c).
    let mut sorted_candidates: Vec<&PendingCandidateRule> = pending_candidates.iter().collect();
    sorted_candidates.sort_by(|a, b| a.candidate_id.cmp(&b.candidate_id));
    for cand in sorted_candidates {
        excluded_items.push(ExcludedContextItem {
            item_id: cand.candidate_id.as_str().to_owned(),
            version: 0,
            reason: ExclusionReason::UnapprovedCandidate,
            detail: format!("đề xuất `{}` chưa được người dùng duyệt", cand.topic_key),
            provenance: cand.provenance.clone(),
        });
    }

    // 2. Resolve directed addressing queries (P03-T06).
    let mut addressing_resolutions = Vec::with_capacity(request.addressing_queries.len());
    for addr_query in &request.addressing_queries {
        if addr_query.series_id != request.series_id {
            excluded_items.push(ExcludedContextItem {
                item_id: format!(
                    "addressing:{}->{}",
                    addr_query.speaker_ref.as_deref().unwrap_or("?"),
                    addr_query.listener_ref.as_deref().unwrap_or("?")
                ),
                version: 0,
                reason: ExclusionReason::CrossSeriesExcluded,
                detail: "truy vấn xưng hô thuộc bộ truyện khác".to_owned(),
                provenance: RuleProvenance {
                    source_label: format!("series:{}", addr_query.series_id.as_str()),
                    source_line: 0,
                    source_sha256: None,
                    evidence_note: None,
                },
            });
            continue;
        }
        let outcome = resolve_addressing(
            directory,
            addressing_rules,
            addressing_exceptions,
            addr_query,
        );
        match &outcome {
            AddressingResolution::Resolved { dependencies, .. } => {
                for dep in dependencies {
                    supplied_deps
                        .entry(dep.canonical_key())
                        .or_insert_with(|| dep.clone());
                }
            }
            AddressingResolution::Conflict {
                speaker_id,
                listener_id,
                conflicting_sources,
                detail,
                ..
            } => {
                conflicts.push(ContextConflict {
                    topic_key: format!("addressing:{}->{}", speaker_id, listener_id),
                    sources: conflicting_sources
                        .iter()
                        .map(|src| ContextSourceRef {
                            item_id: src.rule_id.as_str().to_owned(),
                            tier: ContextTier::SeriesApprovedRule,
                            version: src.rule_version,
                            value: format!("{} / {}", src.self_term, src.call_term),
                            provenance: src.provenance.clone(),
                        })
                        .collect(),
                    reason: detail.clone(),
                });
            }
            AddressingResolution::Undetermined { detail, reason, .. } => {
                let c_reason = match reason {
                    crate::addressing::AddressingUndeterminedReason::SpeakerAliasUnresolved
                    | crate::addressing::AddressingUndeterminedReason::ListenerAliasUnresolved => {
                        ClarificationReason::AmbiguousAlias
                    }
                    _ => ClarificationReason::UndeterminedAddressing,
                };
                clarifications.push(ContextClarification {
                    item_id: format!(
                        "addressing:{}->{}",
                        addr_query.speaker_ref.as_deref().unwrap_or("?"),
                        addr_query.listener_ref.as_deref().unwrap_or("?")
                    ),
                    reason: c_reason,
                    detail: detail.clone(),
                    provenance: None,
                });
            }
            AddressingResolution::NotApplicable { .. } => {}
        }
        addressing_resolutions.push(outcome);
    }

    // 3. Filter and canonically sort local series rules.
    let mut sorted_local: Vec<&LocalRuleInput> = local_rules.iter().collect();
    sorted_local.sort_by(|a, b| {
        a.topic_key
            .cmp(&b.topic_key)
            .then(a.rule_id.cmp(&b.rule_id))
            .then(a.rule_version.cmp(&b.rule_version))
    });

    let mut active_local_by_topic: BTreeMap<String, Vec<&LocalRuleInput>> = BTreeMap::new();

    for rule in sorted_local {
        if rule.series_id != request.series_id {
            excluded_items.push(ExcludedContextItem {
                item_id: rule.rule_id.as_str().to_owned(),
                version: rule.rule_version,
                reason: ExclusionReason::CrossSeriesExcluded,
                detail: "quy tắc thuộc bộ truyện khác".to_owned(),
                provenance: rule.provenance.clone(),
            });
            continue;
        }
        if !rule.approved {
            excluded_items.push(ExcludedContextItem {
                item_id: rule.rule_id.as_str().to_owned(),
                version: rule.rule_version,
                reason: ExclusionReason::UnapprovedCandidate,
                detail: "quy tắc chưa được người dùng duyệt".to_owned(),
                provenance: rule.provenance.clone(),
            });
            continue;
        }
        if !rule.active_synced {
            excluded_items.push(ExcludedContextItem {
                item_id: rule.rule_id.as_str().to_owned(),
                version: rule.rule_version,
                reason: ExclusionReason::PendingSync,
                detail: "quy tắc đang chờ đồng bộ Skill".to_owned(),
                provenance: rule.provenance.clone(),
            });
            continue;
        }
        if !rule.stages.is_empty() && !rule.stages.contains(&request.stage) {
            excluded_items.push(ExcludedContextItem {
                item_id: rule.rule_id.as_str().to_owned(),
                version: rule.rule_version,
                reason: ExclusionReason::StageMismatch,
                detail: format!("chỉ dùng ở bước khác {:?}", rule.stages),
                provenance: rule.provenance.clone(),
            });
            continue;
        }
        if !language_matches(&rule.target_languages, &request.target_language) {
            excluded_items.push(ExcludedContextItem {
                item_id: rule.rule_id.as_str().to_owned(),
                version: rule.rule_version,
                reason: ExclusionReason::LanguageMismatch,
                detail: format!("không khớp ngôn ngữ đích `{}`", request.target_language),
                provenance: rule.provenance.clone(),
            });
            continue;
        }
        let scope_matches = match &rule.scope {
            RuleScope::Unit { .. } => request.unit_id.as_ref().is_some_and(|u| {
                rule.scope.matches_unit_location(
                    &request.volume_id,
                    request.chapter_anchor.as_ref(),
                    request.scene_anchor.as_ref(),
                    u,
                )
            }),
            _ => rule.scope.matches_unit_location(
                &request.volume_id,
                request.chapter_anchor.as_ref(),
                request.scene_anchor.as_ref(),
                &TranslationUnitId::from_bytes([0; 32]),
            ),
        };
        if !scope_matches {
            excluded_items.push(ExcludedContextItem {
                item_id: rule.rule_id.as_str().to_owned(),
                version: rule.rule_version,
                reason: ExclusionReason::ScopeMismatch,
                detail: format!("ngoài phạm vi `{}`", rule.scope.describe()),
                provenance: rule.provenance.clone(),
            });
            continue;
        }
        if rule
            .story_interval
            .is_some_and(|interval| !interval.contains(request.story_time))
        {
            excluded_items.push(ExcludedContextItem {
                item_id: rule.rule_id.as_str().to_owned(),
                version: rule.rule_version,
                reason: ExclusionReason::StoryTimeOutOfRange,
                detail: format!("ngoài mốc thời gian truyện tại {}", request.story_time),
                provenance: rule.provenance.clone(),
            });
            continue;
        }
        if rule
            .reader_reveal_from
            .is_some_and(|rev| request.reading_position < rev)
        {
            excluded_items.push(ExcludedContextItem {
                item_id: rule.rule_id.as_str().to_owned(),
                version: rule.rule_version,
                reason: ExclusionReason::FutureRevealFiltered,
                detail: format!("chưa tới mốc độc giả biết tại {}", request.reading_position),
                provenance: rule.provenance.clone(),
            });
            continue;
        }
        if !rule.entity_ids.is_empty()
            && !rule
                .entity_ids
                .iter()
                .any(|id| request.active_entity_ids.contains(id))
        {
            excluded_items.push(ExcludedContextItem {
                item_id: rule.rule_id.as_str().to_owned(),
                version: rule.rule_version,
                reason: ExclusionReason::EntityMismatch,
                detail: "không có thực thể liên quan trong đoạn này".to_owned(),
                provenance: rule.provenance.clone(),
            });
            continue;
        }
        match check_conditions(&rule.required_conditions, request) {
            ConditionCheck::Satisfied => {}
            ConditionCheck::ContentKindMismatch(cond) => {
                excluded_items.push(ExcludedContextItem {
                    item_id: rule.rule_id.as_str().to_owned(),
                    version: rule.rule_version,
                    reason: ExclusionReason::ContentKindMismatch,
                    detail: format!(
                        "quy tắc riêng chỉ áp dụng cho `{cond}`, không khớp loại đoạn `{}`",
                        request.content_kind.as_str()
                    ),
                    provenance: rule.provenance.clone(),
                });
                continue;
            }
            ConditionCheck::MissingActivation(cond) => {
                clarifications.push(ContextClarification {
                    item_id: rule.rule_id.as_str().to_owned(),
                    reason: ClarificationReason::MissingActivationCondition,
                    detail: format!("thiếu điều kiện kích hoạt `{cond}` cho quy tắc riêng"),
                    provenance: Some(rule.provenance.clone()),
                });
                continue;
            }
        }
        active_local_by_topic
            .entry(rule.topic_key.clone())
            .or_default()
            .push(rule);
    }

    // 4. Filter and canonically sort shared sources, mandatory directives, and optional items.
    let mut sorted_shared: Vec<&SharedSourceInput> = shared_sources.iter().collect();
    sorted_shared.sort_by(|a, b| {
        a.source_id
            .cmp(&b.source_id)
            .then(a.relative_path.cmp(&b.relative_path))
    });

    let mut active_shared_directives: BTreeMap<
        String,
        Vec<(&SharedSourceInput, &SharedDirective)>,
    > = BTreeMap::new();
    let mut optional_candidates: Vec<(SelectedContextItem, DependencyNode)> = Vec::new();

    for source in sorted_shared {
        let src_prov = RuleProvenance {
            source_label: format!("{}:{}", source.source_id.as_str(), source.relative_path),
            source_line: 1,
            source_sha256: Some(source.pinned_sha256),
            evidence_note: None,
        };
        if !source.enabled {
            excluded_items.push(ExcludedContextItem {
                item_id: source.source_id.as_str().to_owned(),
                version: source.config_version,
                reason: ExclusionReason::SourceDisabled,
                detail: format!("nguồn chung `{}` đang tắt ở bộ này", source.relative_path),
                provenance: src_prov,
            });
            continue;
        }
        if !source.stages.is_empty() && !source.stages.contains(&request.stage) {
            excluded_items.push(ExcludedContextItem {
                item_id: source.source_id.as_str().to_owned(),
                version: source.config_version,
                reason: ExclusionReason::StageMismatch,
                detail: format!("nguồn chung không bật cho bước {:?}", request.stage),
                provenance: src_prov,
            });
            continue;
        }

        let mut sorted_directives: Vec<&SharedDirective> = source.directives.iter().collect();
        sorted_directives.sort_by(|a, b| {
            a.topic_key
                .cmp(&b.topic_key)
                .then(a.directive_id.cmp(&b.directive_id))
        });

        for dir in sorted_directives {
            let dir_prov = RuleProvenance {
                source_label: format!("{}:{}", source.source_id.as_str(), source.relative_path),
                source_line: dir.source_line,
                source_sha256: Some(source.pinned_sha256),
                evidence_note: None,
            };
            if !dir.stages.is_empty() && !dir.stages.contains(&request.stage) {
                excluded_items.push(ExcludedContextItem {
                    item_id: dir.directive_id.as_str().to_owned(),
                    version: source.config_version,
                    reason: ExclusionReason::StageMismatch,
                    detail: "chỉ dẫn chung không áp dụng cho bước này".to_owned(),
                    provenance: dir_prov,
                });
                continue;
            }
            if !language_matches(&dir.languages, &request.target_language) {
                excluded_items.push(ExcludedContextItem {
                    item_id: dir.directive_id.as_str().to_owned(),
                    version: source.config_version,
                    reason: ExclusionReason::LanguageMismatch,
                    detail: format!(
                        "chỉ dẫn chung không khớp ngôn ngữ `{}`",
                        request.target_language
                    ),
                    provenance: dir_prov,
                });
                continue;
            }
            match check_conditions(&dir.required_conditions, request) {
                ConditionCheck::Satisfied => {}
                ConditionCheck::ContentKindMismatch(cond) => {
                    excluded_items.push(ExcludedContextItem {
                        item_id: dir.directive_id.as_str().to_owned(),
                        version: source.config_version,
                        reason: ExclusionReason::ContentKindMismatch,
                        detail: format!(
                            "chỉ dẫn chung chỉ áp dụng cho `{cond}`, không khớp loại đoạn `{}`",
                            request.content_kind.as_str()
                        ),
                        provenance: dir_prov,
                    });
                    continue;
                }
                ConditionCheck::MissingActivation(cond) => {
                    if dir.mandatory {
                        clarifications.push(ContextClarification {
                            item_id: dir.directive_id.as_str().to_owned(),
                            reason: ClarificationReason::MissingActivationCondition,
                            detail: format!(
                                "thiếu điều kiện kích hoạt `{cond}` cho chỉ dẫn bắt buộc `{}`",
                                dir.topic_key
                            ),
                            provenance: Some(dir_prov),
                        });
                    } else {
                        excluded_items.push(ExcludedContextItem {
                            item_id: dir.directive_id.as_str().to_owned(),
                            version: source.config_version,
                            reason: ExclusionReason::ContentKindMismatch,
                            detail: format!("chưa thỏa điều kiện `{cond}`"),
                            provenance: dir_prov,
                        });
                    }
                    continue;
                }
            }
            if dir.mandatory {
                active_shared_directives
                    .entry(dir.topic_key.clone())
                    .or_default()
                    .push((source, dir));
            } else {
                optional_candidates.push((
                    SelectedContextItem {
                        item_id: dir.directive_id.as_str().to_owned(),
                        tier: ContextTier::SharedReference,
                        mandatory: false,
                        version: source.config_version,
                        scope_label: "Thư viện chung (tham khảo)".to_owned(),
                        reason: "mục tham khảo tùy chọn từ nguồn chung đang bật".to_owned(),
                        provenance: dir_prov,
                        reading_position: request.reading_position,
                        story_time: request.story_time,
                        payload: SelectedPayload::ReferenceNote {
                            heading: dir.topic_key.clone(),
                            body: dir.directive_value.clone(),
                        },
                    },
                    source.dependency_node(),
                ));
            }
        }

        // Targeted lookup from the shared document index (NEVER dumps entire library).
        let mut sorted_keys: Vec<&String> = request.lookup_keys.iter().collect();
        sorted_keys.sort();
        sorted_keys.dedup();
        let mut seen_sections = BTreeSet::new();
        for key in sorted_keys {
            for section in source.document.lookup(key, Some(&request.target_language)) {
                if !seen_sections.insert(section.index) {
                    continue;
                }
                let sec_prov = RuleProvenance {
                    source_label: format!("{}:{}", source.source_id.as_str(), source.relative_path),
                    source_line: section.start_line,
                    source_sha256: Some(source.pinned_sha256),
                    evidence_note: Some(format!("khớp khóa tra cứu `{key}`")),
                };
                let src_dep = source.dependency_node();
                if !section.tables.is_empty()
                    || section.lead_in.is_some()
                    || (section.gold_examples.is_empty() && section.guardrails.is_empty())
                {
                    let tier = match section.suggested_role {
                        SharedContentRole::Example => ContextTier::SharedExample,
                        SharedContentRole::Critique => ContextTier::SharedCritique,
                        SharedContentRole::Lookup => ContextTier::SharedLookup,
                        _ => ContextTier::SharedReference,
                    };
                    optional_candidates.push((
                        SelectedContextItem {
                            item_id: format!("{}:sec-{}", source.source_id.as_str(), section.index),
                            tier,
                            mandatory: false,
                            version: source.config_version,
                            scope_label: format!(
                                "Thư viện chung ({})",
                                section.suggested_role.as_str()
                            ),
                            reason: format!("tra cứu có mục tiêu theo khóa `{key}`"),
                            provenance: sec_prov.clone(),
                            reading_position: request.reading_position,
                            story_time: request.story_time,
                            payload: SelectedPayload::LookupSection {
                                heading: section.heading.clone(),
                                body: section.body.clone(),
                                tables: section.tables.clone(),
                                role: section.suggested_role,
                            },
                        },
                        src_dep.clone(),
                    ));
                }
                for (idx, group) in section.gold_examples.iter().enumerate() {
                    if !group.matches_target_language(&request.target_language) {
                        continue;
                    }
                    optional_candidates.push((
                        SelectedContextItem {
                            item_id: format!(
                                "{}:sec-{}:gold-{idx}",
                                source.source_id.as_str(),
                                section.index
                            ),
                            tier: ContextTier::SharedExample,
                            mandatory: false,
                            version: source.config_version,
                            scope_label: "Ví dụ minh họa (không phải quy tắc bắt buộc)".to_owned(),
                            reason: format!("mẫu vàng nguyên vẹn khớp khóa `{key}`"),
                            provenance: sec_prov.clone(),
                            reading_position: request.reading_position,
                            story_time: request.story_time,
                            payload: SelectedPayload::GoldExample {
                                heading: section.heading.clone(),
                                group: group.clone(),
                            },
                        },
                        src_dep.clone(),
                    ));
                }
                for (idx, pair) in section.guardrails.iter().enumerate() {
                    if let Some(lang) = &pair.language
                        && !language_matches(std::slice::from_ref(lang), &request.target_language)
                    {
                        continue;
                    }
                    optional_candidates.push((
                        SelectedContextItem {
                            item_id: format!(
                                "{}:sec-{}:guardrail-{idx}",
                                source.source_id.as_str(),
                                section.index
                            ),
                            tier: ContextTier::SharedCritique,
                            mandatory: false,
                            version: source.config_version,
                            scope_label: "Cặp sai–đúng (giữ nguyên nhãn)".to_owned(),
                            reason: format!("guardrail khớp khóa `{key}`"),
                            provenance: sec_prov.clone(),
                            reading_position: request.reading_position,
                            story_time: request.story_time,
                            payload: SelectedPayload::Guardrail {
                                heading: section.heading.clone(),
                                pair: pair.clone(),
                            },
                        },
                        src_dep.clone(),
                    ));
                }
            }
        }
    }

    // 5. Resolve precedence per `topic_key` (`LocalApproved > SharedMandatory`).
    let mut all_topics = BTreeSet::new();
    all_topics.extend(active_local_by_topic.keys().cloned());
    all_topics.extend(active_shared_directives.keys().cloned());

    for topic_key in all_topics {
        if let Some(local_list) = active_local_by_topic.get(&topic_key) {
            let max_spec = local_list
                .iter()
                .map(|r| scope_specificity(&r.scope))
                .max()
                .unwrap_or(0);
            let winners: Vec<&&LocalRuleInput> = local_list
                .iter()
                .filter(|r| scope_specificity(&r.scope) == max_spec)
                .collect();
            let distinct_values: BTreeSet<&str> =
                winners.iter().map(|r| r.directive_value.as_str()).collect();
            if distinct_values.len() > 1 {
                conflicts.push(ContextConflict {
                    topic_key: topic_key.clone(),
                    sources: winners
                        .iter()
                        .map(|r| ContextSourceRef {
                            item_id: r.rule_id.as_str().to_owned(),
                            tier: ContextTier::SeriesApprovedRule,
                            version: r.rule_version,
                            value: r.directive_value.clone(),
                            provenance: r.provenance.clone(),
                        })
                        .collect(),
                    reason: format!(
                        "hai quy ước riêng đã duyệt cùng độ ưu tiên mâu thuẫn ở `{topic_key}`"
                    ),
                });
                continue;
            }
            let winning = *winners[0];
            mandatory_items.push(SelectedContextItem {
                item_id: winning.rule_id.as_str().to_owned(),
                tier: ContextTier::SeriesApprovedRule,
                mandatory: true,
                version: winning.rule_version,
                scope_label: winning.scope.describe(),
                reason: "quy ước riêng đã duyệt đúng phạm vi ưu tiên cao nhất".to_owned(),
                provenance: winning.provenance.clone(),
                reading_position: request.reading_position,
                story_time: request.story_time,
                payload: SelectedPayload::RuleDirective {
                    topic_key: topic_key.clone(),
                    value: winning.directive_value.clone(),
                },
            });
            let dep = winning.dependency_node();
            supplied_deps.entry(dep.canonical_key()).or_insert(dep);

            for shadowed in local_list {
                if scope_specificity(&shadowed.scope) < max_spec {
                    superseded_items.push(SupersededContextItem {
                        item_id: shadowed.rule_id.as_str().to_owned(),
                        topic_key: topic_key.clone(),
                        overridden_by_rule_id: winning.rule_id.clone(),
                        overridden_by_version: winning.rule_version,
                        reason: format!(
                            "được quy ước riêng phạm vi cụ thể hơn `{}` (v{}) ghi đè",
                            winning.rule_id.as_str(),
                            winning.rule_version
                        ),
                        provenance: shadowed.provenance.clone(),
                    });
                }
            }

            // Any shared mandatory directive for the same topic is cleanly overridden by the
            // approved series-local rule (no conflict reported — TC07f).
            if let Some(shared_list) = active_shared_directives.get(&topic_key) {
                for (source, dir) in shared_list {
                    superseded_items.push(SupersededContextItem {
                        item_id: dir.directive_id.as_str().to_owned(),
                        topic_key: topic_key.clone(),
                        overridden_by_rule_id: winning.rule_id.clone(),
                        overridden_by_version: winning.rule_version,
                        reason: format!(
                            "được quy ước riêng `{}` (v{}) ưu tiên ghi đè đúng phạm vi",
                            winning.rule_id.as_str(),
                            winning.rule_version
                        ),
                        provenance: RuleProvenance {
                            source_label: format!(
                                "{}:{}",
                                source.source_id.as_str(),
                                source.relative_path
                            ),
                            source_line: dir.source_line,
                            source_sha256: Some(source.pinned_sha256),
                            evidence_note: None,
                        },
                    });
                }
            }
        } else if let Some(shared_list) = active_shared_directives.get(&topic_key) {
            let distinct_values: BTreeSet<&str> = shared_list
                .iter()
                .map(|(_, d)| d.directive_value.as_str())
                .collect();
            if distinct_values.len() > 1 {
                conflicts.push(ContextConflict {
                    topic_key: topic_key.clone(),
                    sources: shared_list
                        .iter()
                        .map(|(src, d)| ContextSourceRef {
                            item_id: d.directive_id.as_str().to_owned(),
                            tier: ContextTier::SharedMandatoryGuideline,
                            version: src.config_version,
                            value: d.directive_value.clone(),
                            provenance: RuleProvenance {
                                source_label: format!(
                                    "{}:{}",
                                    src.source_id.as_str(),
                                    src.relative_path
                                ),
                                source_line: d.source_line,
                                source_sha256: Some(src.pinned_sha256),
                                evidence_note: None,
                            },
                        })
                        .collect(),
                    reason: format!(
                        "hai chỉ dẫn bắt buộc từ thư viện chung mâu thuẫn ở `{topic_key}`"
                    ),
                });
                continue;
            }
            let (src, dir) = shared_list[0];
            mandatory_items.push(SelectedContextItem {
                item_id: dir.directive_id.as_str().to_owned(),
                tier: ContextTier::SharedMandatoryGuideline,
                mandatory: true,
                version: src.config_version,
                scope_label: "Thư viện chung (hướng dẫn bắt buộc)".to_owned(),
                reason: "chỉ dẫn bắt buộc duy nhất từ nguồn chung đang bật".to_owned(),
                provenance: RuleProvenance {
                    source_label: format!("{}:{}", src.source_id.as_str(), src.relative_path),
                    source_line: dir.source_line,
                    source_sha256: Some(src.pinned_sha256),
                    evidence_note: None,
                },
                reading_position: request.reading_position,
                story_time: request.story_time,
                payload: SelectedPayload::RuleDirective {
                    topic_key: topic_key.clone(),
                    value: dir.directive_value.clone(),
                },
            });
            let dep = src.dependency_node();
            supplied_deps.entry(dep.canonical_key()).or_insert(dep);
        }
    }

    // 6. Apply optional budget canonically (never drops mandatory rules!).
    // Dependencies are recorded ONLY for items that survive the budget cap (CP04-B02).
    optional_candidates
        .sort_by(|(a, _), (b, _)| a.tier.cmp(&b.tier).then(a.item_id.cmp(&b.item_id)));
    let mut used_optional_bytes = 0_usize;
    for (item, dep) in optional_candidates {
        let est = item.payload.estimated_bytes();
        if let Some(budget) = request.optional_budget_bytes
            && used_optional_bytes.saturating_add(est) > budget
        {
            excluded_items.push(ExcludedContextItem {
                item_id: item.item_id,
                version: item.version,
                reason: ExclusionReason::OverOptionalBudget,
                detail: format!(
                    "vượt ngân sách tùy chọn ({} + {est} > {budget} bytes)",
                    used_optional_bytes
                ),
                provenance: item.provenance,
            });
            continue;
        }
        used_optional_bytes = used_optional_bytes.saturating_add(est);
        supplied_deps.entry(dep.canonical_key()).or_insert(dep);
        optional_items.push(item);
    }

    // 7. Canonicalize diagnostic lists for strict input-order invariance.
    excluded_items.sort_by(|a, b| {
        a.reason
            .cmp(&b.reason)
            .then(a.item_id.cmp(&b.item_id))
            .then(a.version.cmp(&b.version))
    });
    superseded_items.sort_by(|a, b| {
        a.topic_key
            .cmp(&b.topic_key)
            .then(a.item_id.cmp(&b.item_id))
    });
    conflicts.sort_by(|a, b| a.topic_key.cmp(&b.topic_key));
    clarifications.sort_by(|a, b| a.reason.cmp(&b.reason).then(a.item_id.cmp(&b.item_id)));

    let status = if !conflicts.is_empty() {
        ContextStatus::BlockedByConflict
    } else if !clarifications.is_empty() {
        ContextStatus::NeedsClarification
    } else {
        ContextStatus::Ready
    };

    let supplied_dependencies: Vec<DependencyNode> = supplied_deps.into_values().collect();
    let selection_fingerprint = compute_selection_fingerprint(
        status,
        &mandatory_items,
        &optional_items,
        &addressing_resolutions,
        &superseded_items,
        &conflicts,
        &clarifications,
        &supplied_dependencies,
    );

    ContextSelection {
        series_id: request.series_id.clone(),
        stage: request.stage,
        target_language: request.target_language.clone(),
        status,
        mandatory_items,
        optional_items,
        addressing_resolutions,
        excluded_items,
        superseded_items,
        conflicts,
        clarifications,
        supplied_dependencies,
        selection_fingerprint,
    }
}

fn scope_specificity(scope: &RuleScope) -> u8 {
    match scope {
        RuleScope::WholeSeries => 1,
        RuleScope::Volume(_) => 2,
        RuleScope::Chapter { .. } => 3,
        RuleScope::Scene { .. } => 4,
        RuleScope::Unit { .. } => 5,
    }
}

fn language_matches(allowed: &[String], target: &str) -> bool {
    if allowed.is_empty() {
        return true;
    }
    allowed.iter().any(|l| language_tag_matches(l, target))
}

enum ConditionCheck<'a> {
    Satisfied,
    ContentKindMismatch(&'a str),
    MissingActivation(&'a str),
}

fn check_conditions<'a>(
    required: &'a [String],
    request: &ContextResolutionRequest,
) -> ConditionCheck<'a> {
    for cond in required {
        let norm = cond.trim().to_ascii_lowercase();
        let explicit = request
            .provided_conditions
            .iter()
            .any(|c| c.eq_ignore_ascii_case(cond));
        match norm.as_str() {
            "dialogue" | "hội thoại" => {
                if !explicit
                    && !matches!(
                        request.content_kind,
                        ContentKind::Dialogue | ContentKind::Mixed
                    )
                {
                    return ConditionCheck::ContentKindMismatch(cond.as_str());
                }
            }
            "narration" | "lời kể" => {
                if !explicit
                    && !matches!(
                        request.content_kind,
                        ContentKind::Narration | ContentKind::Mixed
                    )
                {
                    return ConditionCheck::ContentKindMismatch(cond.as_str());
                }
            }
            "quote" | "trích dẫn" => {
                if !explicit
                    && !matches!(
                        request.content_kind,
                        ContentKind::Quote | ContentKind::Mixed
                    )
                {
                    return ConditionCheck::ContentKindMismatch(cond.as_str());
                }
            }
            _ => {
                if !explicit {
                    return ConditionCheck::MissingActivation(cond.as_str());
                }
            }
        }
    }
    ConditionCheck::Satisfied
}

fn hash_str(hasher: &mut Sha256Hasher, value: &str) {
    hasher.update(&(value.len() as u64).to_be_bytes());
    hasher.update(value.as_bytes());
}

fn hash_opt_str(hasher: &mut Sha256Hasher, value: Option<&str>) {
    match value {
        Some(v) => {
            hasher.update(&[1]);
            hash_str(hasher, v);
        }
        None => hasher.update(&[0]),
    }
}

fn hash_payload(hasher: &mut Sha256Hasher, payload: &SelectedPayload) {
    match payload {
        SelectedPayload::RuleDirective { topic_key, value } => {
            hasher.update(&[1]);
            hash_str(hasher, topic_key);
            hash_str(hasher, value);
        }
        SelectedPayload::LookupSection {
            heading,
            body,
            tables,
            role,
        } => {
            hasher.update(&[2]);
            hash_str(hasher, heading);
            hash_str(hasher, body);
            hash_str(hasher, role.as_str());
            hasher.update(&(tables.len() as u64).to_be_bytes());
            for table in tables {
                hasher.update(&(table.headers.len() as u64).to_be_bytes());
                for h in &table.headers {
                    hash_str(hasher, h);
                }
                hasher.update(&(table.rows.len() as u64).to_be_bytes());
                for row in &table.rows {
                    hasher.update(&(row.len() as u64).to_be_bytes());
                    for cell in row {
                        hash_str(hasher, cell);
                    }
                }
            }
        }
        SelectedPayload::GoldExample { heading, group } => {
            hasher.update(&[3]);
            hash_str(hasher, heading);
            hash_opt_str(hasher, group.source_jp.as_deref());
            hash_opt_str(hasher, group.english.as_deref());
            hash_opt_str(hasher, group.vietnamese.as_deref());
            hash_opt_str(hasher, group.explanation.as_deref());
        }
        SelectedPayload::Guardrail { heading, pair } => {
            hasher.update(&[4]);
            hash_str(hasher, heading);
            hash_str(hasher, &pair.bad_label);
            hash_str(hasher, &pair.bad_text);
            hash_str(hasher, &pair.good_label);
            hash_str(hasher, &pair.good_text);
            hash_opt_str(hasher, pair.explanation.as_deref());
            hash_opt_str(hasher, pair.language.as_deref());
        }
        SelectedPayload::ReferenceNote { heading, body } => {
            hasher.update(&[5]);
            hash_str(hasher, heading);
            hash_str(hasher, body);
        }
    }
}

fn hash_dependency_node(hasher: &mut Sha256Hasher, node: &DependencyNode) {
    hash_str(hasher, node.canonical_key().as_str());
    match node {
        DependencyNode::TranslationUnit { revision_id, .. } => {
            hasher.update(&[1]);
            match revision_id {
                Some(rev) => {
                    hasher.update(&[1]);
                    hasher.update(rev.as_str().as_bytes());
                }
                None => hasher.update(&[0]),
            }
        }
        DependencyNode::ChapterReview { .. } => hasher.update(&[2]),
        DependencyNode::SourceScope { .. } => hasher.update(&[3]),
        DependencyNode::RuleEntry { rule_version, .. } => {
            hasher.update(&[4]);
            hasher.update(&rule_version.to_be_bytes());
        }
        DependencyNode::SharedLibrarySource {
            content_sha256,
            config_version,
            ..
        } => {
            hasher.update(&[5]);
            hasher.update(content_sha256);
            hasher.update(&config_version.to_be_bytes());
        }
        DependencyNode::AddressingPair { rule_version, .. } => {
            hasher.update(&[6]);
            hasher.update(&rule_version.to_be_bytes());
        }
        DependencyNode::BatchContextSnapshot {
            narrowing_proven, ..
        } => {
            hasher.update(&[7, u8::from(*narrowing_proven)]);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn compute_selection_fingerprint(
    status: ContextStatus,
    mandatory: &[SelectedContextItem],
    optional: &[SelectedContextItem],
    addressing: &[AddressingResolution],
    superseded: &[SupersededContextItem],
    conflicts: &[ContextConflict],
    clarifications: &[ContextClarification],
    deps: &[DependencyNode],
) -> [u8; 32] {
    let mut hasher = Sha256Hasher::new();
    hasher.update(b"nt-p03-context-selection-v2\0");
    let status_tag = match status {
        ContextStatus::Ready => "ready",
        ContextStatus::NeedsClarification => "needs_clarification",
        ContextStatus::BlockedByConflict => "blocked_by_conflict",
    };
    hash_str(&mut hasher, status_tag);

    hasher.update(&(mandatory.len() as u64).to_be_bytes());
    hasher.update(&(optional.len() as u64).to_be_bytes());
    for item in mandatory.iter().chain(optional.iter()) {
        hash_str(&mut hasher, &item.item_id);
        hash_str(&mut hasher, item.tier.as_str());
        hasher.update(&item.version.to_be_bytes());
        hash_payload(&mut hasher, &item.payload);
    }

    hasher.update(&(addressing.len() as u64).to_be_bytes());
    for outcome in addressing {
        match outcome {
            AddressingResolution::Resolved {
                speaker_id,
                listener_id,
                base_rule_id,
                base_rule_version,
                applied_exception_id,
                applied_exception_version,
                self_term,
                call_term,
                is_flashback,
                reading_position,
                story_time,
                ..
            } => {
                hasher.update(&[1]);
                hash_str(&mut hasher, speaker_id.as_str());
                hash_str(&mut hasher, listener_id.as_str());
                hash_str(&mut hasher, base_rule_id.as_str());
                hasher.update(&base_rule_version.to_be_bytes());
                hash_opt_str(
                    &mut hasher,
                    applied_exception_id.as_ref().map(ScopeIdentifier::as_str),
                );
                hasher.update(&applied_exception_version.unwrap_or(0).to_be_bytes());
                hash_str(&mut hasher, self_term);
                hash_str(&mut hasher, call_term);
                hasher.update(&[u8::from(*is_flashback)]);
                hash_str(&mut hasher, &reading_position.to_string());
                hash_str(&mut hasher, &story_time.to_string());
            }
            AddressingResolution::NotApplicable {
                speech_kind,
                reason,
            } => {
                hasher.update(&[2, *speech_kind as u8]);
                hash_str(&mut hasher, reason);
            }
            AddressingResolution::Undetermined { reason, detail, .. } => {
                hasher.update(&[3, *reason as u8]);
                hash_str(&mut hasher, detail);
            }
            AddressingResolution::Conflict {
                speaker_id,
                listener_id,
                conflicting_sources,
                detail,
                ..
            } => {
                hasher.update(&[4]);
                hash_str(&mut hasher, speaker_id.as_str());
                hash_str(&mut hasher, listener_id.as_str());
                hash_str(&mut hasher, detail);
                hasher.update(&(conflicting_sources.len() as u64).to_be_bytes());
                for src in conflicting_sources {
                    hash_str(&mut hasher, src.rule_id.as_str());
                    hasher.update(&src.rule_version.to_be_bytes());
                    hash_str(&mut hasher, &src.self_term);
                    hash_str(&mut hasher, &src.call_term);
                }
            }
        }
    }

    hasher.update(&(superseded.len() as u64).to_be_bytes());
    for sup in superseded {
        hash_str(&mut hasher, &sup.item_id);
        hash_str(&mut hasher, &sup.topic_key);
        hash_str(&mut hasher, sup.overridden_by_rule_id.as_str());
        hasher.update(&sup.overridden_by_version.to_be_bytes());
    }

    hasher.update(&(conflicts.len() as u64).to_be_bytes());
    for conflict in conflicts {
        hash_str(&mut hasher, &conflict.topic_key);
        hash_str(&mut hasher, &conflict.reason);
        hasher.update(&(conflict.sources.len() as u64).to_be_bytes());
        for src in &conflict.sources {
            hash_str(&mut hasher, &src.item_id);
            hash_str(&mut hasher, src.tier.as_str());
            hasher.update(&src.version.to_be_bytes());
            hash_str(&mut hasher, &src.value);
        }
    }

    hasher.update(&(clarifications.len() as u64).to_be_bytes());
    for c in clarifications {
        hash_str(&mut hasher, &c.item_id);
        hasher.update(&[c.reason as u8]);
        hash_str(&mut hasher, &c.detail);
    }

    hasher.update(&(deps.len() as u64).to_be_bytes());
    for d in deps {
        hash_dependency_node(&mut hasher, d);
    }
    hasher.finalize()
}
