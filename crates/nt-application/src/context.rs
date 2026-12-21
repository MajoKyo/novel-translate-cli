//! Application read contract and orchestration for addressing resolution and
//! context selection (P03-T06 + P03-T07 / P03-D05), ready for P04-T01 consumers.

use std::collections::BTreeMap;

pub use nt_domain::addressing::{
    AddressingConflictSource, AddressingException, AddressingModelError, AddressingQuery,
    AddressingResolution, AddressingUndeterminedReason, AliasRecord, AliasResolution,
    AliasUnresolvedReason, BuiltAddressingModel, CharacterDirectory, CharacterEntity,
    DirectedAddressingRule, EntityMatchKind, ExcludedAddressingRule,
    LocalAddressingUnresolvedEntry, NarrativePosition, RuleProvenance, SpeechKind, StoryInterval,
    StoryPosition, build_addressing_model_from_local_entries, parse_position_label,
    parse_story_interval_label, resolve_addressing,
};
pub use nt_domain::context_resolver::{
    ClarificationReason, ContentKind, ContextClarification, ContextConflict,
    ContextResolutionRequest, ContextSelection, ContextSourceRef, ContextStatus, ContextTier,
    ExcludedContextItem, ExclusionReason, LocalRuleInput, PendingCandidateRule,
    SelectedContextItem, SelectedPayload, SharedDirective, SharedSourceInput,
    SupersededContextItem, resolve_context,
};
pub use nt_domain::dependency::{DependencyNode, RuleScope, ScopeIdentifier};
pub use nt_domain::skills::{
    LocalSkillEntry, LocalSkillPayload, LocalSkillScope, SharedMarkdownDocument, SkillStage,
};
pub use nt_domain::workspace::SeriesId;

use crate::skills::{PublishedLocalSkillEntry, SkillServiceError};

/// Convert published P03-T05 series-local entries into domain addressing structures
/// (characters, aliases, directed rules, scene exceptions) without guessing unanchored milestones.
pub fn build_addressing_model_from_published(
    series_id: &SeriesId,
    published: &[PublishedLocalSkillEntry],
    milestone_bindings: &BTreeMap<String, StoryPosition>,
) -> Result<BuiltAddressingModel, SkillServiceError> {
    let entries: Vec<(LocalSkillEntry, bool, bool)> = published
        .iter()
        .filter(|e| &e.series_id == series_id)
        .map(|e| (e.entry.clone(), e.active, e.active))
        .collect();
    build_addressing_model_from_local_entries(series_id, &entries, milestone_bindings)
        .map_err(|err| SkillServiceError::InvalidSelection(err.to_string()))
}

/// Resolve the full turn context selection (mandatory approved rules, directed addressing,
/// targeted shared lookup/examples/guardrails, exclusions, conflicts, clarifications, and
/// supplied dependencies) deterministically regardless of input ordering.
pub fn resolve_context_selection(
    request: &ContextResolutionRequest,
    directory: &CharacterDirectory,
    addressing_rules: &[DirectedAddressingRule],
    addressing_exceptions: &[AddressingException],
    local_rules: &[LocalRuleInput],
    shared_sources: &[SharedSourceInput],
    pending_candidates: &[PendingCandidateRule],
) -> ContextSelection {
    resolve_context(
        request,
        directory,
        addressing_rules,
        addressing_exceptions,
        local_rules,
        shared_sources,
        pending_candidates,
    )
}
