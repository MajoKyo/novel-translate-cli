//! Pure domain dependency graph, occurrence index, and invalidation propagation (P03-D03 / DB-17).

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt;

use crate::chapter_map::BlockUnitRange;
use crate::revision::{RevisionId, SourceScopeAnchor, TranslationUnitId};
use crate::sha256::Sha256Hasher;
use crate::workspace::{SeriesId, VolumeId};

pub const MAX_IDENTIFIER_LEN: usize = 128;

/// Validated ASCII rule/entity/source identifier (`[A-Za-z0-9._:/-]`, 1..=128 bytes).
#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct ScopeIdentifier(String);

impl ScopeIdentifier {
    pub fn parse(value: impl Into<String>) -> Result<Self, DependencyValidationError> {
        let value = value.into();
        if value.is_empty()
            || value.len() > MAX_IDENTIFIER_LEN
            || !value
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b':' | b'/'))
        {
            return Err(DependencyValidationError::InvalidIdentifier(value));
        }
        Ok(Self(value))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ScopeIdentifier {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum DependencyNodeKind {
    TranslationUnit,
    ChapterReview,
    SourceScope,
    RuleEntry,
    SharedLibrarySource,
    AddressingPair,
    BatchContextSnapshot,
}

impl DependencyNodeKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::TranslationUnit => "unit",
            Self::ChapterReview => "chapter_review",
            Self::SourceScope => "source_scope",
            Self::RuleEntry => "rule",
            Self::SharedLibrarySource => "shared_source",
            Self::AddressingPair => "addressing_pair",
            Self::BatchContextSnapshot => "batch_context",
        }
    }

    pub fn parse(value: &str) -> Result<Self, DependencyValidationError> {
        match value {
            "unit" => Ok(Self::TranslationUnit),
            "chapter_review" => Ok(Self::ChapterReview),
            "source_scope" => Ok(Self::SourceScope),
            "rule" => Ok(Self::RuleEntry),
            "shared_source" => Ok(Self::SharedLibrarySource),
            "addressing_pair" => Ok(Self::AddressingPair),
            "batch_context" => Ok(Self::BatchContextSnapshot),
            other => Err(DependencyValidationError::UnknownNodeKind(other.to_owned())),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum DependencyEdgeKind {
    UnitUsesContext,
    UnitUsesSource,
    ChapterDependsOnUnit,
    ChapterDependsOnContext,
    RuleDerivedFrom,
    BatchContextCoversUnit,
}

impl DependencyEdgeKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::UnitUsesContext => "unit_uses_context",
            Self::UnitUsesSource => "unit_uses_source",
            Self::ChapterDependsOnUnit => "chapter_depends_on_unit",
            Self::ChapterDependsOnContext => "chapter_depends_on_context",
            Self::RuleDerivedFrom => "rule_derived_from",
            Self::BatchContextCoversUnit => "batch_covers_unit",
        }
    }

    pub fn parse(value: &str) -> Result<Self, DependencyValidationError> {
        match value {
            "unit_uses_context" => Ok(Self::UnitUsesContext),
            "unit_uses_source" => Ok(Self::UnitUsesSource),
            "chapter_depends_on_unit" => Ok(Self::ChapterDependsOnUnit),
            "chapter_depends_on_context" => Ok(Self::ChapterDependsOnContext),
            "rule_derived_from" => Ok(Self::RuleDerivedFrom),
            "batch_covers_unit" => Ok(Self::BatchContextCoversUnit),
            other => Err(DependencyValidationError::UnknownEdgeKind(other.to_owned())),
        }
    }

    /// Enforces DB-17 typing policy for `(edge_kind, from_kind, to_kind)`.
    pub const fn allows_endpoints(self, from: DependencyNodeKind, to: DependencyNodeKind) -> bool {
        match self {
            Self::UnitUsesContext => matches!(
                (from, to),
                (
                    DependencyNodeKind::TranslationUnit,
                    DependencyNodeKind::RuleEntry
                        | DependencyNodeKind::SharedLibrarySource
                        | DependencyNodeKind::AddressingPair
                        | DependencyNodeKind::BatchContextSnapshot
                )
            ),
            Self::UnitUsesSource => matches!(
                (from, to),
                (
                    DependencyNodeKind::TranslationUnit,
                    DependencyNodeKind::SourceScope
                )
            ),
            Self::ChapterDependsOnUnit => matches!(
                (from, to),
                (
                    DependencyNodeKind::ChapterReview,
                    DependencyNodeKind::TranslationUnit
                )
            ),
            Self::ChapterDependsOnContext => matches!(
                (from, to),
                (
                    DependencyNodeKind::ChapterReview,
                    DependencyNodeKind::RuleEntry
                        | DependencyNodeKind::SharedLibrarySource
                        | DependencyNodeKind::AddressingPair
                        | DependencyNodeKind::BatchContextSnapshot
                )
            ),
            Self::RuleDerivedFrom => matches!(
                (from, to),
                (
                    DependencyNodeKind::RuleEntry | DependencyNodeKind::AddressingPair,
                    DependencyNodeKind::RuleEntry | DependencyNodeKind::SharedLibrarySource
                )
            ),
            Self::BatchContextCoversUnit => matches!(
                (from, to),
                (
                    DependencyNodeKind::BatchContextSnapshot,
                    DependencyNodeKind::TranslationUnit
                )
            ),
        }
    }
}

#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum DependencyNode {
    TranslationUnit {
        volume_id: VolumeId,
        unit_id: TranslationUnitId,
        revision_id: Option<RevisionId>,
    },
    ChapterReview {
        volume_id: VolumeId,
        chapter_anchor: ScopeIdentifier,
        review_id: ScopeIdentifier,
    },
    SourceScope {
        volume_id: VolumeId,
        scope_id: ScopeIdentifier,
    },
    RuleEntry {
        rule_id: ScopeIdentifier,
        rule_version: u64,
    },
    SharedLibrarySource {
        source_id: ScopeIdentifier,
        content_sha256: [u8; 32],
        config_version: u64,
    },
    AddressingPair {
        rule_id: ScopeIdentifier,
        speaker_id: ScopeIdentifier,
        listener_id: ScopeIdentifier,
        rule_version: u64,
    },
    BatchContextSnapshot {
        batch_id: ScopeIdentifier,
        narrowing_proven: bool,
    },
}

impl DependencyNode {
    pub const fn kind(&self) -> DependencyNodeKind {
        match self {
            Self::TranslationUnit { .. } => DependencyNodeKind::TranslationUnit,
            Self::ChapterReview { .. } => DependencyNodeKind::ChapterReview,
            Self::SourceScope { .. } => DependencyNodeKind::SourceScope,
            Self::RuleEntry { .. } => DependencyNodeKind::RuleEntry,
            Self::SharedLibrarySource { .. } => DependencyNodeKind::SharedLibrarySource,
            Self::AddressingPair { .. } => DependencyNodeKind::AddressingPair,
            Self::BatchContextSnapshot { .. } => DependencyNodeKind::BatchContextSnapshot,
        }
    }

    /// Logical graph key stable across revisions for traversal within a single `SeriesId`.
    pub fn canonical_key(&self) -> String {
        match self {
            Self::TranslationUnit {
                volume_id, unit_id, ..
            } => format!("unit:{}:{}", volume_id.as_str(), unit_id.to_hex()),
            Self::ChapterReview {
                volume_id,
                chapter_anchor,
                review_id,
            } => format!(
                "chapter_review:{}:{}:{}",
                volume_id.as_str(),
                chapter_anchor.as_str(),
                review_id.as_str()
            ),
            Self::SourceScope {
                volume_id,
                scope_id,
            } => format!("source_scope:{}:{}", volume_id.as_str(), scope_id.as_str()),
            Self::RuleEntry { rule_id, .. } => format!("rule:{}", rule_id.as_str()),
            Self::SharedLibrarySource { source_id, .. } => {
                format!("shared_source:{}", source_id.as_str())
            }
            Self::AddressingPair {
                rule_id,
                speaker_id,
                listener_id,
                ..
            } => format!(
                "addressing_pair:{}:{}:{}",
                rule_id.as_str(),
                speaker_id.as_str(),
                listener_id.as_str()
            ),
            Self::BatchContextSnapshot { batch_id, .. } => {
                format!("batch_context:{}", batch_id.as_str())
            }
        }
    }

    pub fn volume_id(&self) -> Option<&VolumeId> {
        match self {
            Self::TranslationUnit { volume_id, .. }
            | Self::ChapterReview { volume_id, .. }
            | Self::SourceScope { volume_id, .. } => Some(volume_id),
            Self::RuleEntry { .. }
            | Self::SharedLibrarySource { .. }
            | Self::AddressingPair { .. }
            | Self::BatchContextSnapshot { .. } => None,
        }
    }
}

#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum RuleScope {
    WholeSeries,
    Volume(VolumeId),
    Chapter {
        volume_id: VolumeId,
        chapter_anchor: ScopeIdentifier,
    },
    Scene {
        volume_id: VolumeId,
        chapter_anchor: ScopeIdentifier,
        scene_anchor: ScopeIdentifier,
    },
    Unit {
        volume_id: VolumeId,
        unit_id: TranslationUnitId,
    },
}

impl RuleScope {
    pub fn matches_occurrence(&self, occurrence: &OccurrenceRecord) -> bool {
        match self {
            Self::WholeSeries => true,
            Self::Volume(volume_id) => &occurrence.volume_id == volume_id,
            Self::Chapter {
                volume_id,
                chapter_anchor,
            } => &occurrence.volume_id == volume_id && &occurrence.chapter_anchor == chapter_anchor,
            Self::Scene {
                volume_id,
                chapter_anchor,
                scene_anchor,
            } => {
                &occurrence.volume_id == volume_id
                    && &occurrence.chapter_anchor == chapter_anchor
                    && occurrence.scene_milestone.as_ref() == Some(scene_anchor)
            }
            Self::Unit { volume_id, unit_id } => {
                &occurrence.volume_id == volume_id && &occurrence.unit_id == unit_id
            }
        }
    }

    pub fn matches_unit_location(
        &self,
        volume_id: &VolumeId,
        chapter_anchor: Option<&ScopeIdentifier>,
        scene_milestone: Option<&ScopeIdentifier>,
        unit_id: &TranslationUnitId,
    ) -> bool {
        match self {
            Self::WholeSeries => true,
            Self::Volume(v) => v == volume_id,
            Self::Chapter {
                volume_id: v,
                chapter_anchor: ch,
            } => v == volume_id && chapter_anchor == Some(ch),
            Self::Scene {
                volume_id: v,
                chapter_anchor: ch,
                scene_anchor: sc,
            } => v == volume_id && chapter_anchor == Some(ch) && scene_milestone == Some(sc),
            Self::Unit {
                volume_id: v,
                unit_id: u,
            } => v == volume_id && u == unit_id,
        }
    }

    pub fn describe(&self) -> String {
        match self {
            Self::WholeSeries => "Toàn bộ bộ truyện".to_owned(),
            Self::Volume(vol) => format!("Tập {}", vol.as_str()),
            Self::Chapter {
                volume_id,
                chapter_anchor,
            } => format!("Tập {} / Chương {}", volume_id.as_str(), chapter_anchor),
            Self::Scene {
                volume_id,
                chapter_anchor,
                scene_anchor,
            } => format!(
                "Tập {} / Chương {} / Cảnh {}",
                volume_id.as_str(),
                chapter_anchor,
                scene_anchor
            ),
            Self::Unit { volume_id, unit_id } => {
                format!("Đơn vị {}:{}", volume_id.as_str(), unit_id.to_hex())
            }
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DependencyEdge {
    pub series_id: SeriesId,
    pub edge_id: ScopeIdentifier,
    pub kind: DependencyEdgeKind,
    pub from: DependencyNode,
    pub to: DependencyNode,
    /// Every context item supplied to the prompt/turn is recorded (`provided_in_context == true`),
    /// whereas `model_reported_used` is auxiliary metadata only (P03-T04 / Q09).
    pub provided_in_context: bool,
    pub model_reported_used: bool,
    pub unit_scope: Option<RuleScope>,
    pub detail: String,
}

impl DependencyEdge {
    pub fn validate(&self, expected_series: &SeriesId) -> Result<(), DependencyValidationError> {
        if &self.series_id != expected_series {
            return Err(DependencyValidationError::CrossSeriesEdge {
                expected: expected_series.as_str().to_owned(),
                found: self.series_id.as_str().to_owned(),
            });
        }
        if !self.kind.allows_endpoints(self.from.kind(), self.to.kind()) {
            return Err(DependencyValidationError::IncompatibleEdgeEndpoints {
                edge_kind: self.kind,
                from_kind: self.from.kind(),
                to_kind: self.to.kind(),
            });
        }
        if matches!(
            self.kind,
            DependencyEdgeKind::UnitUsesContext | DependencyEdgeKind::ChapterDependsOnContext
        ) && !self.provided_in_context
        {
            return Err(DependencyValidationError::UnprovidedContextEdge);
        }
        Ok(())
    }

    pub fn derive_edge_id(
        series_id: &SeriesId,
        kind: DependencyEdgeKind,
        from: &DependencyNode,
        to: &DependencyNode,
    ) -> ScopeIdentifier {
        let mut hasher = Sha256Hasher::new();
        hasher.update(b"nt-p03-dep-edge-v1\0");
        hasher.update(series_id.as_str().as_bytes());
        hasher.update(b"\0");
        hasher.update(kind.as_str().as_bytes());
        hasher.update(b"\0");
        hasher.update(from.canonical_key().as_bytes());
        hasher.update(b"\0");
        hasher.update(to.canonical_key().as_bytes());
        let digest = hasher.finalize();
        let hex = crate::object::ObjectHash::from_bytes(digest).to_hex();
        ScopeIdentifier::parse(format!("e-{}", &hex[..28])).expect("valid fixed hex edge id")
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OccurrenceRecord {
    pub series_id: SeriesId,
    pub occurrence_id: ScopeIdentifier,
    pub volume_id: VolumeId,
    pub unit_id: TranslationUnitId,
    pub revision_id: Option<RevisionId>,
    pub chapter_anchor: ScopeIdentifier,
    pub scene_milestone: Option<ScopeIdentifier>,
    pub lookup_key: String,
    pub source_range: BlockUnitRange,
    pub source_scope: SourceScopeAnchor,
    pub rule_id: Option<ScopeIdentifier>,
    pub entity_id: Option<ScopeIdentifier>,
}

impl OccurrenceRecord {
    pub fn validate(&self, expected_series: &SeriesId) -> Result<(), DependencyValidationError> {
        if &self.series_id != expected_series {
            return Err(DependencyValidationError::CrossSeriesEdge {
                expected: expected_series.as_str().to_owned(),
                found: self.series_id.as_str().to_owned(),
            });
        }
        if &self.source_scope.series_id != expected_series
            || self.source_scope.volume_id != self.volume_id
        {
            return Err(DependencyValidationError::CrossSeriesEdge {
                expected: expected_series.as_str().to_owned(),
                found: self.source_scope.series_id.as_str().to_owned(),
            });
        }
        if self.lookup_key.trim().is_empty() {
            return Err(DependencyValidationError::EmptyLookupKey);
        }
        if self.source_range.canonical_path.trim().is_empty()
            || self.source_range.end <= self.source_range.start
        {
            return Err(DependencyValidationError::InvalidSourceRange);
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum InvalidationTarget {
    Unit {
        volume_id: VolumeId,
        unit_id: TranslationUnitId,
    },
    ChapterReview {
        volume_id: VolumeId,
        chapter_anchor: ScopeIdentifier,
        review_id: ScopeIdentifier,
    },
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum InvalidationReason {
    ContextItemChanged {
        item_key: String,
        hop_path: Vec<String>,
        detail: String,
    },
    RuleAddedInScope {
        rule_id: ScopeIdentifier,
        lookup_key: String,
        occurrence_id: ScopeIdentifier,
    },
    RuleRemovedFromScope {
        rule_id: ScopeIdentifier,
        previous_scope: String,
        new_scope: String,
    },
    RuleScopeNarrowed {
        rule_id: ScopeIdentifier,
        previous_scope: String,
        new_scope: String,
    },
    SharedSourceChanged {
        source_id: ScopeIdentifier,
        disabled: bool,
        old_hash_hex: Option<String>,
        new_hash_hex: Option<String>,
    },
    UnprovenNarrowingBatchImpact {
        batch_id: ScopeIdentifier,
        trigger: String,
    },
    DependentUnitInvalidated {
        unit_id: TranslationUnitId,
    },
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct InvalidationReport {
    pub affected: BTreeMap<InvalidationTarget, Vec<InvalidationReason>>,
    pub visited_nodes: BTreeSet<String>,
}

impl InvalidationReport {
    pub fn affected_unit_ids(&self) -> BTreeSet<TranslationUnitId> {
        self.affected
            .keys()
            .filter_map(|target| match target {
                InvalidationTarget::Unit { unit_id, .. } => Some(*unit_id),
                InvalidationTarget::ChapterReview { .. } => None,
            })
            .collect()
    }

    pub fn affected_chapter_reviews(&self) -> Vec<(VolumeId, String, String)> {
        self.affected
            .keys()
            .filter_map(|target| match target {
                InvalidationTarget::ChapterReview {
                    volume_id,
                    chapter_anchor,
                    review_id,
                } => Some((
                    volume_id.clone(),
                    chapter_anchor.as_str().to_owned(),
                    review_id.as_str().to_owned(),
                )),
                InvalidationTarget::Unit { .. } => None,
            })
            .collect()
    }

    fn record(&mut self, target: InvalidationTarget, reason: InvalidationReason) {
        let reasons = self.affected.entry(target).or_default();
        if !reasons.contains(&reason) {
            reasons.push(reason);
        }
    }
}

/// Pure, cycle-safe dependency graph engine scoped strictly to a single `SeriesId`.
#[derive(Clone, Debug)]
pub struct DependencyGraph {
    series_id: SeriesId,
    edges: Vec<DependencyEdge>,
}

impl DependencyGraph {
    pub fn new(
        series_id: SeriesId,
        edges: Vec<DependencyEdge>,
    ) -> Result<Self, DependencyValidationError> {
        for edge in &edges {
            edge.validate(&series_id)?;
        }
        Ok(Self { series_id, edges })
    }

    pub fn series_id(&self) -> &SeriesId {
        &self.series_id
    }

    pub fn edges(&self) -> &[DependencyEdge] {
        &self.edges
    }

    /// Propagate invalidations from a changed/toggled node across all reverse dependency hops,
    /// stopping cleanly on cycles and expanding unproven batches to the full turn.
    pub fn propagate_node_change(
        &self,
        changed: &DependencyNode,
        base_reason: impl Fn(&[String]) -> InvalidationReason,
        narrowing_proven: bool,
    ) -> InvalidationReport {
        let mut report = InvalidationReport::default();
        let start_key = changed.canonical_key();
        let mut queue: VecDeque<(String, Vec<String>)> = VecDeque::new();
        report.visited_nodes.insert(start_key.clone());
        queue.push_back((start_key, vec![changed.canonical_key()]));

        // Forward lookup `batch_covers_unit` for unproven batch widening (P03-T04 / TC04d).
        let mut forward_batch_units: BTreeMap<String, Vec<&DependencyEdge>> = BTreeMap::new();
        let mut reverse_edges: BTreeMap<String, Vec<&DependencyEdge>> = BTreeMap::new();
        for edge in &self.edges {
            reverse_edges
                .entry(edge.to.canonical_key())
                .or_default()
                .push(edge);
            if edge.kind == DependencyEdgeKind::BatchContextCoversUnit {
                forward_batch_units
                    .entry(edge.from.canonical_key())
                    .or_default()
                    .push(edge);
            }
        }

        while let Some((current_key, path)) = queue.pop_front() {
            if let Some(incoming) = reverse_edges.get(&current_key) {
                for edge in incoming {
                    let from_key = edge.from.canonical_key();
                    let mut next_path = path.clone();
                    next_path.push(from_key.clone());
                    match &edge.from {
                        DependencyNode::TranslationUnit {
                            volume_id, unit_id, ..
                        } => {
                            let reason = match edge.to {
                                DependencyNode::BatchContextSnapshot { ref batch_id, .. } => {
                                    InvalidationReason::UnprovenNarrowingBatchImpact {
                                        batch_id: batch_id.clone(),
                                        trigger: path.first().cloned().unwrap_or_default(),
                                    }
                                }
                                _ => base_reason(&next_path),
                            };
                            report.record(
                                InvalidationTarget::Unit {
                                    volume_id: volume_id.clone(),
                                    unit_id: *unit_id,
                                },
                                reason,
                            );
                        }
                        DependencyNode::ChapterReview {
                            volume_id,
                            chapter_anchor,
                            review_id,
                        } => {
                            let reason = match &edge.to {
                                DependencyNode::TranslationUnit { unit_id, .. } => {
                                    InvalidationReason::DependentUnitInvalidated {
                                        unit_id: *unit_id,
                                    }
                                }
                                DependencyNode::BatchContextSnapshot { batch_id, .. } => {
                                    InvalidationReason::UnprovenNarrowingBatchImpact {
                                        batch_id: batch_id.clone(),
                                        trigger: path.first().cloned().unwrap_or_default(),
                                    }
                                }
                                _ => base_reason(&next_path),
                            };
                            report.record(
                                InvalidationTarget::ChapterReview {
                                    volume_id: volume_id.clone(),
                                    chapter_anchor: chapter_anchor.clone(),
                                    review_id: review_id.clone(),
                                },
                                reason,
                            );
                        }
                        DependencyNode::BatchContextSnapshot {
                            batch_id,
                            narrowing_proven: batch_proven,
                        } => {
                            if (!narrowing_proven || !batch_proven)
                                && let Some(covered_edges) = forward_batch_units.get(&from_key)
                            {
                                for cov in covered_edges {
                                    if let DependencyNode::TranslationUnit {
                                        volume_id,
                                        unit_id,
                                        ..
                                    } = &cov.to
                                    {
                                        report.record(
                                            InvalidationTarget::Unit {
                                                volume_id: volume_id.clone(),
                                                unit_id: *unit_id,
                                            },
                                            InvalidationReason::UnprovenNarrowingBatchImpact {
                                                batch_id: batch_id.clone(),
                                                trigger: path.first().cloned().unwrap_or_default(),
                                            },
                                        );
                                        let cov_key = cov.to.canonical_key();
                                        if report.visited_nodes.insert(cov_key.clone()) {
                                            let mut p = next_path.clone();
                                            p.push(cov_key.clone());
                                            queue.push_back((cov_key, p));
                                        }
                                    }
                                }
                            }
                        }
                        _ => {}
                    }
                    if report.visited_nodes.insert(from_key.clone()) {
                        queue.push_back((from_key, next_path));
                    }
                }
            }
            // If current_key is an un-narrowed BatchContextSnapshot, also fan out covered units directly.
            let start_unproven_batch = matches!(
                changed,
                DependencyNode::BatchContextSnapshot {
                    narrowing_proven: false,
                    ..
                }
            ) && current_key == changed.canonical_key();
            if (!narrowing_proven || start_unproven_batch)
                && let Some(covered_edges) = forward_batch_units.get(&current_key)
            {
                for cov in covered_edges {
                    if let (
                        DependencyNode::BatchContextSnapshot { batch_id, .. },
                        DependencyNode::TranslationUnit {
                            volume_id, unit_id, ..
                        },
                    ) = (&cov.from, &cov.to)
                    {
                        report.record(
                            InvalidationTarget::Unit {
                                volume_id: volume_id.clone(),
                                unit_id: *unit_id,
                            },
                            InvalidationReason::UnprovenNarrowingBatchImpact {
                                batch_id: batch_id.clone(),
                                trigger: path.first().cloned().unwrap_or_default(),
                            },
                        );
                        let cov_key = cov.to.canonical_key();
                        if report.visited_nodes.insert(cov_key.clone()) {
                            let mut p = path.clone();
                            p.push(cov_key.clone());
                            queue.push_back((cov_key, p));
                        }
                    }
                }
            }
        }

        report
    }

    /// Evaluate impact of adding a new rule using indexed occurrences within the rule's scope (TC04b).
    pub fn evaluate_new_rule(
        &self,
        rule_id: &ScopeIdentifier,
        lookup_keys: &[String],
        scope: &RuleScope,
        occurrences: &[OccurrenceRecord],
    ) -> InvalidationReport {
        let mut report = InvalidationReport::default();
        for occ in occurrences {
            if occ.series_id != self.series_id {
                continue;
            }
            let key_matches = occ.rule_id.as_ref() == Some(rule_id)
                || lookup_keys.iter().any(|key| key == &occ.lookup_key);
            if key_matches && scope.matches_occurrence(occ) {
                let unit_node = DependencyNode::TranslationUnit {
                    volume_id: occ.volume_id.clone(),
                    unit_id: occ.unit_id,
                    revision_id: occ.revision_id.clone(),
                };
                report.record(
                    InvalidationTarget::Unit {
                        volume_id: occ.volume_id.clone(),
                        unit_id: occ.unit_id,
                    },
                    InvalidationReason::RuleAddedInScope {
                        rule_id: rule_id.clone(),
                        lookup_key: occ.lookup_key.clone(),
                        occurrence_id: occ.occurrence_id.clone(),
                    },
                );
                let chapter_dep = self.propagate_node_change(
                    &unit_node,
                    |_| InvalidationReason::DependentUnitInvalidated {
                        unit_id: occ.unit_id,
                    },
                    true,
                );
                for (target, reasons) in chapter_dep.affected {
                    for reason in reasons {
                        report.record(target.clone(), reason);
                    }
                }
            }
        }
        report
    }

    /// Evaluate narrowing or changing a rule's scope (TC04e), reporting both:
    /// - Units/chapters losing validity because the rule moved out of their scope (`RuleRemovedFromScope`),
    /// - Units/chapters still or newly inside the updated scope (`RuleScopeNarrowed` / `RuleAddedInScope`).
    ///
    /// Independent units and other series remain untouched.
    pub fn evaluate_rule_scope_change(
        &self,
        rule_id: &ScopeIdentifier,
        lookup_keys: &[String],
        previous_scope: &RuleScope,
        new_scope: &RuleScope,
        occurrences: &[OccurrenceRecord],
    ) -> InvalidationReport {
        let mut report = InvalidationReport::default();
        let target_node = DependencyNode::RuleEntry {
            rule_id: rule_id.clone(),
            rule_version: 0,
        };
        let target_key = target_node.canonical_key();
        let occ_by_unit: BTreeMap<(VolumeId, TranslationUnitId), &OccurrenceRecord> = occurrences
            .iter()
            .filter(|occ| occ.series_id == self.series_id)
            .map(|occ| ((occ.volume_id.clone(), occ.unit_id), occ))
            .collect();

        // Walk direct & transitive edges ending at `rule_id`.
        let mut direct_and_chained = self.propagate_node_change(
            &target_node,
            |hop_path| {
                InvalidationReason::RuleScopeNarrowed {
                    rule_id: rule_id.clone(),
                    previous_scope: previous_scope.describe(),
                    new_scope: new_scope.describe(),
                }
                .with_hop_context(hop_path)
            },
            true,
        );
        // Refine direct unit reasons between "removed from scope" and "narrowed in scope".
        let unit_edge_scopes: BTreeMap<(VolumeId, TranslationUnitId), RuleScope> = self
            .edges
            .iter()
            .filter(|edge| edge.to.canonical_key() == target_key)
            .filter_map(|edge| match (&edge.from, &edge.unit_scope) {
                (
                    DependencyNode::TranslationUnit {
                        volume_id, unit_id, ..
                    },
                    Some(scope),
                ) => Some(((volume_id.clone(), *unit_id), scope.clone())),
                _ => None,
            })
            .collect();

        for (target, reasons) in std::mem::take(&mut direct_and_chained.affected) {
            if let InvalidationTarget::Unit { volume_id, unit_id } = &target {
                let edge_scope = unit_edge_scopes.get(&(volume_id.clone(), *unit_id));
                let occ_opt = occ_by_unit.get(&(volume_id.clone(), *unit_id)).copied();
                let in_prev = unit_in_rule_scope(
                    previous_scope,
                    volume_id,
                    unit_id,
                    edge_scope,
                    occ_opt,
                    true,
                );
                let in_new =
                    unit_in_rule_scope(new_scope, volume_id, unit_id, edge_scope, occ_opt, false);

                if in_prev && !in_new {
                    report.record(
                        target,
                        InvalidationReason::RuleRemovedFromScope {
                            rule_id: rule_id.clone(),
                            previous_scope: previous_scope.describe(),
                            new_scope: new_scope.describe(),
                        },
                    );
                } else {
                    for reason in reasons {
                        report.record(target.clone(), reason);
                    }
                }
            } else {
                for reason in reasons {
                    report.record(target.clone(), reason);
                }
            }
        }

        // Also include newly in-scope occurrences that had no prior dependency on this rule,
        // propagating to dependent ChapterReview & unproven batches (CP03-B06).
        for occ in occurrences {
            if occ.series_id != self.series_id {
                continue;
            }
            let key_matches = occ.rule_id.as_ref() == Some(rule_id)
                || lookup_keys.iter().any(|key| key == &occ.lookup_key);
            if key_matches
                && new_scope.matches_occurrence(occ)
                && !previous_scope.matches_occurrence(occ)
            {
                let unit_node = DependencyNode::TranslationUnit {
                    volume_id: occ.volume_id.clone(),
                    unit_id: occ.unit_id,
                    revision_id: occ.revision_id.clone(),
                };
                report.record(
                    InvalidationTarget::Unit {
                        volume_id: occ.volume_id.clone(),
                        unit_id: occ.unit_id,
                    },
                    InvalidationReason::RuleAddedInScope {
                        rule_id: rule_id.clone(),
                        lookup_key: occ.lookup_key.clone(),
                        occurrence_id: occ.occurrence_id.clone(),
                    },
                );
                let downstream = self.propagate_node_change(
                    &unit_node,
                    |_| InvalidationReason::DependentUnitInvalidated {
                        unit_id: occ.unit_id,
                    },
                    true,
                );
                for (target, reasons) in downstream.affected {
                    for reason in reasons {
                        report.record(target.clone(), reason);
                    }
                }
            }
        }

        report
    }
}

fn unit_in_rule_scope(
    target_scope: &RuleScope,
    volume_id: &VolumeId,
    unit_id: &TranslationUnitId,
    edge_scope: Option<&RuleScope>,
    occ: Option<&OccurrenceRecord>,
    is_previous_scope: bool,
) -> bool {
    let occ_chapter = occ.map(|o| &o.chapter_anchor);
    let occ_scene = occ.and_then(|o| o.scene_milestone.as_ref());
    if let Some(sc) = edge_scope {
        match sc {
            RuleScope::Volume(v) => match target_scope {
                RuleScope::WholeSeries => true,
                RuleScope::Volume(tv) => tv == v,
                RuleScope::Chapter { .. } | RuleScope::Scene { .. } => occ
                    .map(|o| target_scope.matches_occurrence(o))
                    .unwrap_or(false),
                RuleScope::Unit {
                    volume_id: tv,
                    unit_id: tu,
                } => tv == v && tu == unit_id,
            },
            RuleScope::Chapter {
                volume_id: v,
                chapter_anchor,
            } => target_scope.matches_unit_location(v, Some(chapter_anchor), occ_scene, unit_id),
            RuleScope::Scene {
                volume_id: v,
                chapter_anchor,
                scene_anchor,
            } => target_scope.matches_unit_location(
                v,
                Some(chapter_anchor),
                Some(scene_anchor),
                unit_id,
            ),
            RuleScope::Unit {
                volume_id: v,
                unit_id: u,
            } => {
                // Enrich unit-level edge scopes with indexed chapter/scene location when available.
                target_scope.matches_unit_location(v, occ_chapter, occ_scene, u)
            }
            RuleScope::WholeSeries => {
                if let Some(o) = occ {
                    target_scope.matches_occurrence(o)
                } else {
                    matches!(target_scope, RuleScope::WholeSeries)
                }
            }
        }
    } else if let Some(o) = occ {
        target_scope.matches_occurrence(o)
    } else if matches!(target_scope, RuleScope::WholeSeries) {
        true
    } else if let RuleScope::Volume(tv) = target_scope {
        tv == volume_id
    } else if let RuleScope::Unit {
        volume_id: tv,
        unit_id: tu,
    } = target_scope
    {
        tv == volume_id && tu == unit_id
    } else {
        is_previous_scope
    }
}

impl InvalidationReason {
    fn with_hop_context(self, _hop_path: &[String]) -> Self {
        self
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DependencyValidationError {
    InvalidIdentifier(String),
    UnknownNodeKind(String),
    UnknownEdgeKind(String),
    CrossSeriesEdge {
        expected: String,
        found: String,
    },
    IncompatibleEdgeEndpoints {
        edge_kind: DependencyEdgeKind,
        from_kind: DependencyNodeKind,
        to_kind: DependencyNodeKind,
    },
    UnprovidedContextEdge,
    EmptyLookupKey,
    InvalidSourceRange,
}

impl fmt::Display for DependencyValidationError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidIdentifier(id) => write!(formatter, "mã thực thể/cạnh không hợp lệ: {id}"),
            Self::UnknownNodeKind(kind) => write!(formatter, "loại nút phụ thuộc lạ: {kind}"),
            Self::UnknownEdgeKind(kind) => write!(formatter, "loại cạnh phụ thuộc lạ: {kind}"),
            Self::CrossSeriesEdge { expected, found } => {
                write!(
                    formatter,
                    "cạnh phụ thuộc sai bộ truyện (chờ {expected}, thấy {found})"
                )
            }
            Self::IncompatibleEdgeEndpoints {
                edge_kind,
                from_kind,
                to_kind,
            } => write!(
                formatter,
                "loại cạnh {} không hỗ trợ {} -> {}",
                edge_kind.as_str(),
                from_kind.as_str(),
                to_kind.as_str()
            ),
            Self::UnprovidedContextEdge => {
                write!(
                    formatter,
                    "cạnh ngữ cảnh bắt buộc phải đánh dấu đã cung cấp"
                )
            }
            Self::EmptyLookupKey => write!(formatter, "khóa tra cứu occurrence không được trống"),
            Self::InvalidSourceRange => write!(formatter, "phạm vi nguồn occurrence không hợp lệ"),
        }
    }
}

impl std::error::Error for DependencyValidationError {}
