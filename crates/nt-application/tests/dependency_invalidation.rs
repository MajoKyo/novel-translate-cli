//! V-04 contract tests: P03-T04 dependency graph, occurrence index, and invalidation propagation (TC04a-f).

use std::cell::RefCell;
use std::collections::BTreeMap;

use nt_application::dependency::{
    DependencyEdge, DependencyEdgeKind, DependencyNode, DependencyRepository,
    DependencyStorageError, DependencyWriteRequest, InvalidationCommitOutcome,
    InvalidationCommitRequest, InvalidationReason, InvalidationTarget, OccurrenceRecord,
    RevisionId, RuleScope, ScopeIdentifier, SourceScopeAnchor, TranslationUnitId,
    invalidate_on_context_change, invalidate_on_new_rule, invalidate_on_rule_scope_change,
    invalidate_on_shared_source_change, record_dependencies,
};
use nt_domain::chapter_map::BlockUnitRange;
use nt_domain::source_range::SourceBlockId;
use nt_domain::workspace::{GenerationCommitResult, GenerationId, OperationId, SeriesId, VolumeId};

#[derive(Default)]
struct InMemoryDependencyRepo {
    edges: RefCell<BTreeMap<SeriesId, Vec<DependencyEdge>>>,
    occurrences: RefCell<BTreeMap<SeriesId, Vec<OccurrenceRecord>>>,
    committed: RefCell<Vec<(SeriesId, InvalidationCommitRequest)>>,
}

impl DependencyRepository for InMemoryDependencyRepo {
    fn record_dependencies(
        &self,
        series_id: &SeriesId,
        request: DependencyWriteRequest,
    ) -> Result<GenerationCommitResult, DependencyStorageError> {
        for edge in &request.edges {
            edge.validate(series_id)?;
        }
        for occ in &request.occurrences {
            occ.validate(series_id)?;
        }
        self.edges
            .borrow_mut()
            .entry(series_id.clone())
            .or_default()
            .extend(request.edges);
        self.occurrences
            .borrow_mut()
            .entry(series_id.clone())
            .or_default()
            .extend(request.occurrences);
        Ok(GenerationCommitResult {
            generation_id: request.result_generation,
            replayed: false,
        })
    }

    fn list_edges(
        &self,
        series_id: &SeriesId,
    ) -> Result<Vec<DependencyEdge>, DependencyStorageError> {
        Ok(self
            .edges
            .borrow()
            .get(series_id)
            .cloned()
            .unwrap_or_default())
    }

    fn list_occurrences(
        &self,
        series_id: &SeriesId,
    ) -> Result<Vec<OccurrenceRecord>, DependencyStorageError> {
        Ok(self
            .occurrences
            .borrow()
            .get(series_id)
            .cloned()
            .unwrap_or_default())
    }

    fn commit_invalidation(
        &self,
        series_id: &SeriesId,
        request: InvalidationCommitRequest,
    ) -> Result<InvalidationCommitOutcome, DependencyStorageError> {
        let units = request.report.affected_unit_ids();
        let chapters = request.report.affected_chapter_reviews();
        let generation = GenerationCommitResult {
            generation_id: request.result_generation.clone(),
            replayed: false,
        };
        self.committed
            .borrow_mut()
            .push((series_id.clone(), request));
        Ok(InvalidationCommitOutcome {
            generation,
            invalidated_units: units,
            invalidated_chapter_reviews: chapters,
        })
    }
}

fn series(seed: &str) -> SeriesId {
    SeriesId::parse(seed.repeat(32)).unwrap()
}

fn vol(seed: &str) -> VolumeId {
    VolumeId::parse(seed.repeat(32)).unwrap()
}

fn gen_id(n: u128) -> GenerationId {
    GenerationId::parse(format!("{n:032x}")).unwrap()
}

fn op_id(n: u128) -> OperationId {
    OperationId::parse(format!("{n:032x}")).unwrap()
}

fn sid(val: &str) -> ScopeIdentifier {
    ScopeIdentifier::parse(val).unwrap()
}

fn unit(seed: u8) -> TranslationUnitId {
    TranslationUnitId::from_bytes([seed; 32])
}

fn make_range(seed: u8, start: u32, end: u32) -> BlockUnitRange {
    BlockUnitRange {
        canonical_path: "OEBPS/ch01.xhtml".to_owned(),
        block_id: SourceBlockId::from_bytes([seed; 32]),
        start,
        end,
    }
}

fn make_scope(series_id: &SeriesId, vol_id: &VolumeId, seed: u8) -> SourceScopeAnchor {
    SourceScopeAnchor {
        series_id: series_id.clone(),
        volume_id: vol_id.clone(),
        epub_sha256: [seed; 32],
        parser_version: "p03-v1".to_owned(),
        mapping_version: [seed; 32],
    }
}

fn rev_id(seed: &str) -> RevisionId {
    RevisionId::parse(seed.repeat(32)).unwrap()
}

fn unit_node(vol_id: &VolumeId, u: TranslationUnitId, rev: &str) -> DependencyNode {
    DependencyNode::TranslationUnit {
        volume_id: vol_id.clone(),
        unit_id: u,
        revision_id: Some(rev_id(rev)),
    }
}

#[test]
fn tc04a_supplied_context_not_reported_by_model_still_invalidates_unit_and_chapter_review() {
    let s1 = series("1");
    let v1 = vol("a");
    let u_scene1 = unit(1);
    let u_scene2 = unit(2);
    let rule_node = DependencyNode::RuleEntry {
        rule_id: sid("term-ve-mua-ha"),
        rule_version: 1,
    };
    let u1_node = unit_node(&v1, u_scene1, "a");
    let u2_node = unit_node(&v1, u_scene2, "b");
    let rev_ch = DependencyNode::ChapterReview {
        volume_id: v1.clone(),
        chapter_anchor: sid("ch-01"),
        review_id: sid("rev-ch-01"),
    };

    let repo = InMemoryDependencyRepo::default();
    record_dependencies(
        &repo,
        &s1,
        DependencyWriteRequest {
            operation_id: op_id(1),
            expected_parent_generation: GenerationId::parse("g0").unwrap(),
            result_generation: gen_id(1),
            edges: vec![
                // Model reported used = false, but provided_in_context = true MUST record and propagate.
                DependencyEdge {
                    series_id: s1.clone(),
                    edge_id: DependencyEdge::derive_edge_id(
                        &s1,
                        DependencyEdgeKind::UnitUsesContext,
                        &u1_node,
                        &rule_node,
                    ),
                    kind: DependencyEdgeKind::UnitUsesContext,
                    from: u1_node.clone(),
                    to: rule_node.clone(),
                    provided_in_context: true,
                    model_reported_used: false,
                    unit_scope: Some(RuleScope::WholeSeries),
                    detail: "supplied prompt context".to_owned(),
                },
                DependencyEdge {
                    series_id: s1.clone(),
                    edge_id: DependencyEdge::derive_edge_id(
                        &s1,
                        DependencyEdgeKind::UnitUsesContext,
                        &u2_node,
                        &rule_node,
                    ),
                    kind: DependencyEdgeKind::UnitUsesContext,
                    from: u2_node.clone(),
                    to: rule_node.clone(),
                    provided_in_context: true,
                    model_reported_used: true,
                    unit_scope: Some(RuleScope::WholeSeries),
                    detail: "second scene uses same rule".to_owned(),
                },
                DependencyEdge {
                    series_id: s1.clone(),
                    edge_id: DependencyEdge::derive_edge_id(
                        &s1,
                        DependencyEdgeKind::ChapterDependsOnUnit,
                        &rev_ch,
                        &u1_node,
                    ),
                    kind: DependencyEdgeKind::ChapterDependsOnUnit,
                    from: rev_ch.clone(),
                    to: u1_node,
                    provided_in_context: false,
                    model_reported_used: true,
                    unit_scope: None,
                    detail: "chapter review covers scene 1".to_owned(),
                },
                DependencyEdge {
                    series_id: s1.clone(),
                    edge_id: DependencyEdge::derive_edge_id(
                        &s1,
                        DependencyEdgeKind::ChapterDependsOnUnit,
                        &rev_ch,
                        &u2_node,
                    ),
                    kind: DependencyEdgeKind::ChapterDependsOnUnit,
                    from: rev_ch,
                    to: u2_node,
                    provided_in_context: false,
                    model_reported_used: true,
                    unit_scope: None,
                    detail: "chapter review covers scene 2".to_owned(),
                },
            ],
            occurrences: Vec::new(),
        },
    )
    .unwrap();

    let outcome = invalidate_on_context_change(
        &repo,
        &s1,
        op_id(2),
        gen_id(1),
        gen_id(2),
        &rule_node,
        true,
        "Cập nhật thuật ngữ Vé mùa hạ",
    )
    .unwrap();

    assert!(outcome.invalidated_units.contains(&u_scene1));
    assert!(outcome.invalidated_units.contains(&u_scene2));
    assert_eq!(outcome.invalidated_units.len(), 2);
    assert_eq!(
        outcome.invalidated_chapter_reviews,
        vec![(v1, "ch-01".to_owned(), "rev-ch-01".to_owned())]
    );
}

#[test]
fn tc04b_new_rule_invalidates_matching_old_occurrences_in_scope_not_outside_scope() {
    let s1 = series("1");
    let v1 = vol("a");
    let v2 = vol("b");
    let u_v1_match = unit(3);
    let u_v2_outside = unit(4);
    let u_v1_other = unit(5);

    let repo = InMemoryDependencyRepo::default();
    record_dependencies(
        &repo,
        &s1,
        DependencyWriteRequest {
            operation_id: op_id(1),
            expected_parent_generation: GenerationId::parse("g0").unwrap(),
            result_generation: gen_id(1),
            edges: Vec::new(),
            occurrences: vec![
                OccurrenceRecord {
                    series_id: s1.clone(),
                    occurrence_id: sid("occ-1"),
                    volume_id: v1.clone(),
                    unit_id: u_v1_match,
                    revision_id: Some(rev_id("1")),
                    chapter_anchor: sid("ch-02"),
                    scene_milestone: Some(sid("sc-01")),
                    lookup_key: "Ga Mây".to_owned(),
                    source_range: make_range(1, 0, 12),
                    source_scope: make_scope(&s1, &v1, 1),
                    rule_id: None,
                    entity_id: None,
                },
                OccurrenceRecord {
                    series_id: s1.clone(),
                    occurrence_id: sid("occ-2"),
                    volume_id: v2.clone(),
                    unit_id: u_v2_outside,
                    revision_id: Some(rev_id("1")),
                    chapter_anchor: sid("ch-01"),
                    scene_milestone: None,
                    lookup_key: "Ga Mây".to_owned(),
                    source_range: make_range(2, 0, 12),
                    source_scope: make_scope(&s1, &v2, 2),
                    rule_id: None,
                    entity_id: None,
                },
                OccurrenceRecord {
                    series_id: s1.clone(),
                    occurrence_id: sid("occ-3"),
                    volume_id: v1.clone(),
                    unit_id: u_v1_other,
                    revision_id: Some(rev_id("1")),
                    chapter_anchor: sid("ch-02"),
                    scene_milestone: None,
                    lookup_key: "Cảng Gió".to_owned(),
                    source_range: make_range(3, 0, 10),
                    source_scope: make_scope(&s1, &v1, 1),
                    rule_id: None,
                    entity_id: None,
                },
            ],
        },
    )
    .unwrap();

    // Add rule "Ga Mây" scoped only to Vol 1.
    let outcome = invalidate_on_new_rule(
        &repo,
        &s1,
        op_id(2),
        gen_id(1),
        gen_id(2),
        &sid("place-ga-may"),
        &["Ga Mây".to_owned()],
        &RuleScope::Volume(v1.clone()),
    )
    .unwrap();

    assert_eq!(outcome.invalidated_units.len(), 1);
    assert!(outcome.invalidated_units.contains(&u_v1_match));
    assert!(!outcome.invalidated_units.contains(&u_v2_outside));
    assert!(!outcome.invalidated_units.contains(&u_v1_other));
}

#[test]
fn tc04c_rejects_incompatible_and_cross_series_edges_and_stops_cleanly_on_cycles() {
    let s1 = series("1");
    let s2 = series("2");
    let v1 = vol("a");
    let u1 = unit(6);
    let r_a = DependencyNode::RuleEntry {
        rule_id: sid("rule-a"),
        rule_version: 1,
    };
    let r_b = DependencyNode::RuleEntry {
        rule_id: sid("rule-b"),
        rule_version: 1,
    };
    let u1_node = unit_node(&v1, u1, "c");
    let rev_ch = DependencyNode::ChapterReview {
        volume_id: v1.clone(),
        chapter_anchor: sid("ch-01"),
        review_id: sid("rev-01"),
    };

    let repo = InMemoryDependencyRepo::default();
    // Invalid (from, to) pair under DB-17: SourceScope cannot point at RuleEntry via UnitUsesContext.
    let bad_endpoint = DependencyEdge {
        series_id: s1.clone(),
        edge_id: sid("e-bad"),
        kind: DependencyEdgeKind::UnitUsesContext,
        from: DependencyNode::SourceScope {
            volume_id: v1.clone(),
            scope_id: sid("sc-1"),
        },
        to: r_a.clone(),
        provided_in_context: true,
        model_reported_used: true,
        unit_scope: None,
        detail: "invalid".to_owned(),
    };
    assert!(
        record_dependencies(
            &repo,
            &s1,
            DependencyWriteRequest {
                operation_id: op_id(1),
                expected_parent_generation: GenerationId::parse("g0").unwrap(),
                result_generation: gen_id(1),
                edges: vec![bad_endpoint],
                occurrences: Vec::new(),
            }
        )
        .is_err()
    );

    // Cross-series edge is rejected cleanly.
    let cross_edge = DependencyEdge {
        series_id: s2,
        edge_id: sid("e-cross"),
        kind: DependencyEdgeKind::UnitUsesContext,
        from: u1_node.clone(),
        to: r_a.clone(),
        provided_in_context: true,
        model_reported_used: true,
        unit_scope: None,
        detail: "cross-series".to_owned(),
    };
    assert!(
        record_dependencies(
            &repo,
            &s1,
            DependencyWriteRequest {
                operation_id: op_id(2),
                expected_parent_generation: GenerationId::parse("g0").unwrap(),
                result_generation: gen_id(1),
                edges: vec![cross_edge],
                occurrences: Vec::new(),
            }
        )
        .is_err()
    );

    // Cyclic rule chain: rule-a <-> rule-b -> u1 -> rev_ch must terminate without looping.
    record_dependencies(
        &repo,
        &s1,
        DependencyWriteRequest {
            operation_id: op_id(3),
            expected_parent_generation: GenerationId::parse("g0").unwrap(),
            result_generation: gen_id(1),
            edges: vec![
                DependencyEdge {
                    series_id: s1.clone(),
                    edge_id: DependencyEdge::derive_edge_id(
                        &s1,
                        DependencyEdgeKind::RuleDerivedFrom,
                        &r_a,
                        &r_b,
                    ),
                    kind: DependencyEdgeKind::RuleDerivedFrom,
                    from: r_a.clone(),
                    to: r_b.clone(),
                    provided_in_context: true,
                    model_reported_used: true,
                    unit_scope: None,
                    detail: "cycle 1".to_owned(),
                },
                DependencyEdge {
                    series_id: s1.clone(),
                    edge_id: DependencyEdge::derive_edge_id(
                        &s1,
                        DependencyEdgeKind::RuleDerivedFrom,
                        &r_b,
                        &r_a,
                    ),
                    kind: DependencyEdgeKind::RuleDerivedFrom,
                    from: r_b,
                    to: r_a.clone(),
                    provided_in_context: true,
                    model_reported_used: true,
                    unit_scope: None,
                    detail: "cycle 2".to_owned(),
                },
                DependencyEdge {
                    series_id: s1.clone(),
                    edge_id: DependencyEdge::derive_edge_id(
                        &s1,
                        DependencyEdgeKind::UnitUsesContext,
                        &u1_node,
                        &r_a,
                    ),
                    kind: DependencyEdgeKind::UnitUsesContext,
                    from: u1_node.clone(),
                    to: r_a.clone(),
                    provided_in_context: true,
                    model_reported_used: false,
                    unit_scope: None,
                    detail: "unit consumes rule in cycle".to_owned(),
                },
                DependencyEdge {
                    series_id: s1.clone(),
                    edge_id: DependencyEdge::derive_edge_id(
                        &s1,
                        DependencyEdgeKind::ChapterDependsOnUnit,
                        &rev_ch,
                        &u1_node,
                    ),
                    kind: DependencyEdgeKind::ChapterDependsOnUnit,
                    from: rev_ch,
                    to: u1_node,
                    provided_in_context: false,
                    model_reported_used: true,
                    unit_scope: None,
                    detail: "chapter depends on u1".to_owned(),
                },
            ],
            occurrences: Vec::new(),
        },
    )
    .unwrap();

    let outcome = invalidate_on_context_change(
        &repo,
        &s1,
        op_id(4),
        gen_id(1),
        gen_id(2),
        &r_a,
        true,
        "cycle stop check",
    )
    .unwrap();
    assert!(outcome.invalidated_units.contains(&u1));
    assert_eq!(outcome.invalidated_chapter_reviews.len(), 1);
}

#[test]
fn tc04d_unproven_batch_narrowing_invalidates_entire_turn_and_chapter_conclusion() {
    let s1 = series("1");
    let v1 = vol("a");
    let u_match = unit(7);
    let u_sibling = unit(8);
    let u_match_node = unit_node(&v1, u_match, "d");
    let u_sib_node = unit_node(&v1, u_sibling, "e");
    let batch_node = DependencyNode::BatchContextSnapshot {
        batch_id: sid("batch-ch03-turn"),
        narrowing_proven: false,
    };
    let rev_ch = DependencyNode::ChapterReview {
        volume_id: v1.clone(),
        chapter_anchor: sid("ch-03"),
        review_id: sid("rev-ch-03"),
    };

    let repo = InMemoryDependencyRepo::default();
    record_dependencies(
        &repo,
        &s1,
        DependencyWriteRequest {
            operation_id: op_id(1),
            expected_parent_generation: GenerationId::parse("g0").unwrap(),
            result_generation: gen_id(1),
            edges: vec![
                DependencyEdge {
                    series_id: s1.clone(),
                    edge_id: DependencyEdge::derive_edge_id(
                        &s1,
                        DependencyEdgeKind::UnitUsesContext,
                        &u_match_node,
                        &batch_node,
                    ),
                    kind: DependencyEdgeKind::UnitUsesContext,
                    from: u_match_node,
                    to: batch_node.clone(),
                    provided_in_context: true,
                    model_reported_used: true,
                    unit_scope: None,
                    detail: "unit 1 in batch".to_owned(),
                },
                DependencyEdge {
                    series_id: s1.clone(),
                    edge_id: DependencyEdge::derive_edge_id(
                        &s1,
                        DependencyEdgeKind::BatchContextCoversUnit,
                        &batch_node,
                        &u_sib_node,
                    ),
                    kind: DependencyEdgeKind::BatchContextCoversUnit,
                    from: batch_node.clone(),
                    to: u_sib_node.clone(),
                    provided_in_context: true,
                    model_reported_used: false,
                    unit_scope: None,
                    detail: "sibling covered by unnarrowed turn".to_owned(),
                },
                DependencyEdge {
                    series_id: s1.clone(),
                    edge_id: DependencyEdge::derive_edge_id(
                        &s1,
                        DependencyEdgeKind::ChapterDependsOnUnit,
                        &rev_ch,
                        &u_sib_node,
                    ),
                    kind: DependencyEdgeKind::ChapterDependsOnUnit,
                    from: rev_ch,
                    to: u_sib_node,
                    provided_in_context: false,
                    model_reported_used: true,
                    unit_scope: None,
                    detail: "chapter depends on sibling".to_owned(),
                },
            ],
            occurrences: Vec::new(),
        },
    )
    .unwrap();

    let outcome = invalidate_on_context_change(
        &repo,
        &s1,
        op_id(2),
        gen_id(1),
        gen_id(2),
        &batch_node,
        false,
        "cannot isolate batch rule usage",
    )
    .unwrap();

    assert!(outcome.invalidated_units.contains(&u_match));
    assert!(outcome.invalidated_units.contains(&u_sibling));
    assert_eq!(outcome.invalidated_chapter_reviews.len(), 1);
}

#[test]
fn tc04e_narrowing_rule_scope_marks_lost_scope_and_keeps_unrelated_units_untouched() {
    let s1 = series("1");
    let v1 = vol("a");
    let v2 = vol("b");
    let u_vol1_affected = unit(9);
    let u_vol2_lost_scope = unit(10);
    let u_independent = unit(11);

    let rule_node = DependencyNode::RuleEntry {
        rule_id: sid("term-san-ga"),
        rule_version: 1,
    };
    let u1_node = unit_node(&v1, u_vol1_affected, "f");
    let u2_node = unit_node(&v2, u_vol2_lost_scope, "0");

    let repo = InMemoryDependencyRepo::default();
    record_dependencies(
        &repo,
        &s1,
        DependencyWriteRequest {
            operation_id: op_id(1),
            expected_parent_generation: GenerationId::parse("g0").unwrap(),
            result_generation: gen_id(1),
            edges: vec![
                DependencyEdge {
                    series_id: s1.clone(),
                    edge_id: DependencyEdge::derive_edge_id(
                        &s1,
                        DependencyEdgeKind::UnitUsesContext,
                        &u1_node,
                        &rule_node,
                    ),
                    kind: DependencyEdgeKind::UnitUsesContext,
                    from: u1_node,
                    to: rule_node.clone(),
                    provided_in_context: true,
                    model_reported_used: true,
                    unit_scope: Some(RuleScope::WholeSeries),
                    detail: "vol1 unit previously received whole-series rule".to_owned(),
                },
                DependencyEdge {
                    series_id: s1.clone(),
                    edge_id: DependencyEdge::derive_edge_id(
                        &s1,
                        DependencyEdgeKind::UnitUsesContext,
                        &u2_node,
                        &rule_node,
                    ),
                    kind: DependencyEdgeKind::UnitUsesContext,
                    from: u2_node,
                    to: rule_node,
                    provided_in_context: true,
                    model_reported_used: true,
                    unit_scope: Some(RuleScope::WholeSeries),
                    detail: "vol2 unit previously translated under whole-series rule".to_owned(),
                },
            ],
            occurrences: vec![
                OccurrenceRecord {
                    series_id: s1.clone(),
                    occurrence_id: sid("occ-v1"),
                    volume_id: v1.clone(),
                    unit_id: u_vol1_affected,
                    revision_id: Some(rev_id("1")),
                    chapter_anchor: sid("ch-01"),
                    scene_milestone: None,
                    lookup_key: "Sân ga mùa hạ".to_owned(),
                    source_range: make_range(1, 0, 14),
                    source_scope: make_scope(&s1, &v1, 1),
                    rule_id: Some(sid("term-san-ga")),
                    entity_id: None,
                },
                OccurrenceRecord {
                    series_id: s1.clone(),
                    occurrence_id: sid("occ-v2"),
                    volume_id: v2.clone(),
                    unit_id: u_vol2_lost_scope,
                    revision_id: Some(rev_id("1")),
                    chapter_anchor: sid("ch-01"),
                    scene_milestone: None,
                    lookup_key: "Sân ga mùa hạ".to_owned(),
                    source_range: make_range(2, 0, 14),
                    source_scope: make_scope(&s1, &v2, 2),
                    rule_id: Some(sid("term-san-ga")),
                    entity_id: None,
                },
                OccurrenceRecord {
                    series_id: s1.clone(),
                    occurrence_id: sid("occ-other"),
                    volume_id: v1.clone(),
                    unit_id: u_independent,
                    revision_id: Some(rev_id("1")),
                    chapter_anchor: sid("ch-09"),
                    scene_milestone: None,
                    lookup_key: "Đèn phố".to_owned(),
                    source_range: make_range(3, 0, 8),
                    source_scope: make_scope(&s1, &v1, 1),
                    rule_id: None,
                    entity_id: None,
                },
            ],
        },
    )
    .unwrap();

    // Narrow scope from WholeSeries -> Volume(v1).
    let outcome = invalidate_on_rule_scope_change(
        &repo,
        &s1,
        op_id(2),
        gen_id(1),
        gen_id(2),
        &sid("term-san-ga"),
        &["Sân ga mùa hạ".to_owned()],
        &RuleScope::WholeSeries,
        &RuleScope::Volume(v1.clone()),
    )
    .unwrap();

    assert!(outcome.invalidated_units.contains(&u_vol2_lost_scope));
    assert!(outcome.invalidated_units.contains(&u_vol1_affected));
    assert!(!outcome.invalidated_units.contains(&u_independent));

    let committed = repo.committed.borrow();
    let (_, req) = &committed[0];
    let v2_reasons = req
        .report
        .affected
        .get(&InvalidationTarget::Unit {
            volume_id: v2,
            unit_id: u_vol2_lost_scope,
        })
        .unwrap();
    assert!(
        v2_reasons
            .iter()
            .any(|r| matches!(r, InvalidationReason::RuleRemovedFromScope { .. }))
    );
}

#[test]
fn tc04f_two_series_with_identical_rule_ids_and_shared_library_stay_isolated() {
    let s1 = series("1");
    let s2 = series("2");
    let v1 = vol("a");
    let v2 = vol("b");
    let u_a = unit(12);
    let u_b = unit(13);
    let u_a_node = unit_node(&v1, u_a, "1");
    let u_b_node = unit_node(&v2, u_b, "2");
    let shared_rule = DependencyNode::RuleEntry {
        rule_id: sid("style-01"),
        rule_version: 1,
    };
    let shared_source = DependencyNode::SharedLibrarySource {
        source_id: sid("shared-kanji-guide"),
        content_sha256: [7; 32],
        config_version: 1,
    };

    let repo = InMemoryDependencyRepo::default();
    for (s, u_node, edge_suffix) in [(&s1, &u_a_node, "a"), (&s2, &u_b_node, "b")] {
        record_dependencies(
            &repo,
            s,
            DependencyWriteRequest {
                operation_id: op_id(if edge_suffix == "a" { 1 } else { 2 }),
                expected_parent_generation: GenerationId::parse("g0").unwrap(),
                result_generation: gen_id(1),
                edges: vec![
                    DependencyEdge {
                        series_id: s.clone(),
                        edge_id: sid(&format!("e-rule-{edge_suffix}")),
                        kind: DependencyEdgeKind::UnitUsesContext,
                        from: u_node.clone(),
                        to: shared_rule.clone(),
                        provided_in_context: true,
                        model_reported_used: true,
                        unit_scope: Some(RuleScope::WholeSeries),
                        detail: "same rule id style-01".to_owned(),
                    },
                    DependencyEdge {
                        series_id: s.clone(),
                        edge_id: sid(&format!("e-shared-{edge_suffix}")),
                        kind: DependencyEdgeKind::UnitUsesContext,
                        from: u_node.clone(),
                        to: shared_source.clone(),
                        provided_in_context: true,
                        model_reported_used: true,
                        unit_scope: Some(RuleScope::WholeSeries),
                        detail: "shared library entry".to_owned(),
                    },
                ],
                occurrences: Vec::new(),
            },
        )
        .unwrap();
    }

    // Series A edits `style-01` and disables shared source -> Series B sees ZERO invalidations.
    let a_rule = invalidate_on_context_change(
        &repo,
        &s1,
        op_id(3),
        gen_id(1),
        gen_id(2),
        &shared_rule,
        true,
        "Series A local edit",
    )
    .unwrap();
    assert!(a_rule.invalidated_units.contains(&u_a));
    assert!(!a_rule.invalidated_units.contains(&u_b));

    let a_shared = invalidate_on_shared_source_change(
        &repo,
        &s1,
        op_id(4),
        gen_id(2),
        gen_id(3),
        &sid("shared-kanji-guide"),
        true,
        None,
        None,
    )
    .unwrap();
    assert!(a_shared.invalidated_units.contains(&u_a));
    assert!(!a_shared.invalidated_units.contains(&u_b));
}

#[test]
fn cp03_b06_scope_change_propagates_chapter_and_batch_for_newly_included_and_unit_scoped_occurrences()
 {
    let s1 = series("1");
    let v1 = vol("a");
    let v2 = vol("b");
    let u_v1 = unit(20);
    let u_v2 = unit(21);
    let u_v2_sib = unit(22);
    let u1_node = unit_node(&v1, u_v1, "1");
    let u2_node = unit_node(&v2, u_v2, "2");
    let u2_sib_node = unit_node(&v2, u_v2_sib, "3");

    let rule_node = DependencyNode::RuleEntry {
        rule_id: sid("term-ve-mua-ha"),
        rule_version: 1,
    };
    let rev_v2 = DependencyNode::ChapterReview {
        volume_id: v2.clone(),
        chapter_anchor: sid("ch-02"),
        review_id: sid("rev-ch-02"),
    };
    let batch_v2 = DependencyNode::BatchContextSnapshot {
        batch_id: sid("batch-v2-ch02"),
        narrowing_proven: false,
    };

    let repo = InMemoryDependencyRepo::default();
    record_dependencies(
        &repo,
        &s1,
        DependencyWriteRequest {
            operation_id: op_id(10),
            expected_parent_generation: GenerationId::parse("g0").unwrap(),
            result_generation: gen_id(1),
            edges: vec![
                // Edge attached with Unit scope while occurrence indexes `ch-01` (case 2 of CP03-B06).
                DependencyEdge {
                    series_id: s1.clone(),
                    edge_id: sid("e-u1-unit-scope"),
                    kind: DependencyEdgeKind::UnitUsesContext,
                    from: u1_node,
                    to: rule_node,
                    provided_in_context: true,
                    model_reported_used: true,
                    unit_scope: Some(RuleScope::Unit {
                        volume_id: v1.clone(),
                        unit_id: u_v1,
                    }),
                    detail: "unit scope".to_owned(),
                },
                DependencyEdge {
                    series_id: s1.clone(),
                    edge_id: sid("e-rev-v2"),
                    kind: DependencyEdgeKind::ChapterDependsOnUnit,
                    from: rev_v2,
                    to: u2_node.clone(),
                    provided_in_context: false,
                    model_reported_used: true,
                    unit_scope: None,
                    detail: "chapter depends on newly in-scope unit".to_owned(),
                },
                DependencyEdge {
                    series_id: s1.clone(),
                    edge_id: sid("e-batch-v2-covers-u2"),
                    kind: DependencyEdgeKind::BatchContextCoversUnit,
                    from: batch_v2.clone(),
                    to: u2_node,
                    provided_in_context: true,
                    model_reported_used: true,
                    unit_scope: None,
                    detail: "batch covers u2".to_owned(),
                },
                DependencyEdge {
                    series_id: s1.clone(),
                    edge_id: sid("e-batch-v2-covers-sib"),
                    kind: DependencyEdgeKind::BatchContextCoversUnit,
                    from: batch_v2.clone(),
                    to: u2_sib_node,
                    provided_in_context: true,
                    model_reported_used: false,
                    unit_scope: None,
                    detail: "batch covers sibling".to_owned(),
                },
            ],
            occurrences: vec![
                OccurrenceRecord {
                    series_id: s1.clone(),
                    occurrence_id: sid("occ-v1-ch01"),
                    volume_id: v1.clone(),
                    unit_id: u_v1,
                    revision_id: Some(rev_id("1")),
                    chapter_anchor: sid("ch-01"),
                    scene_milestone: Some(sid("sc-01")),
                    lookup_key: "Vé mùa hạ".to_owned(),
                    source_range: make_range(1, 0, 10),
                    source_scope: make_scope(&s1, &v1, 1),
                    rule_id: Some(sid("term-ve-mua-ha")),
                    entity_id: None,
                },
                OccurrenceRecord {
                    series_id: s1.clone(),
                    occurrence_id: sid("occ-v2-ch02"),
                    volume_id: v2.clone(),
                    unit_id: u_v2,
                    revision_id: Some(rev_id("2")),
                    chapter_anchor: sid("ch-02"),
                    scene_milestone: None,
                    lookup_key: "Vé mùa hạ".to_owned(),
                    source_range: make_range(2, 0, 10),
                    source_scope: make_scope(&s1, &v2, 2),
                    rule_id: Some(sid("term-ve-mua-ha")),
                    entity_id: None,
                },
            ],
        },
    )
    .unwrap();

    // 1. Shift scope from WholeSeries -> Chapter(v1, ch-01): u_v1 stays RuleScopeNarrowed (not RuleRemovedFromScope!)
    let narrowed = invalidate_on_rule_scope_change(
        &repo,
        &s1,
        op_id(11),
        gen_id(1),
        gen_id(2),
        &sid("term-ve-mua-ha"),
        &["Vé mùa hạ".to_owned()],
        &RuleScope::WholeSeries,
        &RuleScope::Chapter {
            volume_id: v1.clone(),
            chapter_anchor: sid("ch-01"),
        },
    )
    .unwrap();
    assert!(narrowed.invalidated_units.contains(&u_v1));
    let committed = repo.committed.borrow();
    let u1_reasons = committed[0]
        .1
        .report
        .affected
        .get(&InvalidationTarget::Unit {
            volume_id: v1.clone(),
            unit_id: u_v1,
        })
        .unwrap();
    assert!(
        u1_reasons
            .iter()
            .any(|r| matches!(r, InvalidationReason::RuleScopeNarrowed { .. })),
        "expected RuleScopeNarrowed for unit_scope::Unit enriched with ch-01 occurrence, got {u1_reasons:?}"
    );
    drop(committed);

    // 2. Shift scope from Chapter(v1, ch-01) -> Volume(v2): newly in-scope occurrence `u_v2`
    // MUST propagate to `rev_v2` AND unproven `batch_v2` sibling `u_v2_sib`!
    let shifted = invalidate_on_rule_scope_change(
        &repo,
        &s1,
        op_id(12),
        gen_id(2),
        gen_id(3),
        &sid("term-ve-mua-ha"),
        &["Vé mùa hạ".to_owned()],
        &RuleScope::Chapter {
            volume_id: v1,
            chapter_anchor: sid("ch-01"),
        },
        &RuleScope::Volume(v2),
    )
    .unwrap();
    assert!(shifted.invalidated_units.contains(&u_v2));
    assert!(shifted.invalidated_units.contains(&u_v2_sib));
    assert_eq!(shifted.invalidated_chapter_reviews.len(), 1);

    // 3. Direct fan-out on BatchContextSnapshot { narrowing_proven: false } even when caller passes narrowing_proven = true.
    let direct_batch = invalidate_on_context_change(
        &repo,
        &s1,
        op_id(13),
        gen_id(3),
        gen_id(4),
        &batch_v2,
        true,
        "batch unproven check",
    )
    .unwrap();
    assert!(direct_batch.invalidated_units.contains(&u_v2));
    assert!(direct_batch.invalidated_units.contains(&u_v2_sib));
}
