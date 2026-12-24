//! Application contract test suite `V-10` for `P03-CP07` / `P03-T14` (`P03-AC14`,
//! `P03-TC14a–f`, `P03-D08`, `P03-PR-06`).

use std::cell::RefCell;

use nt_application::source_reuse::{
    ApplySourceReuseRequest, AuthorKind, BlockAnchorSignature, DependencyFingerprint,
    DependencyNodeKind, EvidenceAnchorKind, EvidenceAnchorRef, ExistingUnitRecord, GenerationId,
    NarrativePosition, OperationId, ProtectedResourceHash, RebaseCandidate, RebaseMode,
    ResourceFingerprint, ReuseBlockReason, ReuseDecisionKind, ReuseProvenanceCommitOutcome,
    ReuseProvenanceCommitRequest, ReuseProvenanceRecord, RevealMilestoneFingerprint, RevisionId,
    RuleScopeFingerprint, ScopeIdentifier, SeriesId, SnapshotBasis, SourceBlockId,
    SourceReuseError, SourceReuseRepository, SourceReuseRequest, SourceReuseStorageError,
    TargetAlignment, TranslationUnitId, VolumeId, apply_source_reuse, evaluate_source_reuse,
};

fn b32(tag: u8) -> [u8; 32] {
    [tag; 32]
}

fn unit_id(tag: u8) -> TranslationUnitId {
    TranslationUnitId::from_bytes(b32(tag))
}

fn block_id(tag: u8) -> SourceBlockId {
    SourceBlockId::from_bytes(b32(tag))
}

fn rev_id(num: u32) -> RevisionId {
    RevisionId::parse(format!("{num:032x}")).unwrap()
}

fn op_id(num: u32) -> OperationId {
    OperationId::parse(format!("{num:032x}")).unwrap()
}

fn gen_id(num: u32) -> GenerationId {
    GenerationId::parse(format!("{num:032x}")).unwrap()
}

fn series_id() -> SeriesId {
    SeriesId::parse("11111111111111111111111111111111").unwrap()
}

fn vol_id() -> VolumeId {
    VolumeId::parse("22222222222222222222222222222222").unwrap()
}

fn scope_id(s: &str) -> ScopeIdentifier {
    ScopeIdentifier::parse(s).unwrap()
}

fn snap(epub: u8, mapping: u8, parser: &str) -> SnapshotBasis {
    SnapshotBasis {
        epub_sha256: b32(epub),
        mapping_version: b32(mapping),
        parser_version: parser.to_owned(),
    }
}

#[allow(clippy::too_many_arguments)]
fn anchor(
    path: &str,
    locator: &str,
    blk: u8,
    text_hash: u8,
    text: &str,
    start: u32,
    end: u32,
    resources: Vec<ResourceFingerprint>,
    protected: Vec<ProtectedResourceHash>,
) -> BlockAnchorSignature {
    BlockAnchorSignature {
        canonical_path: path.to_owned(),
        locator_key: locator.to_owned(),
        block_id: block_id(blk),
        content_hash: b32(text_hash),
        parser_version: "p-v1".to_owned(),
        protected_resource_hashes: protected,
        resolved_resources: resources,
        range_start: start,
        range_end: end,
        visible_text: text.to_owned(),
    }
}

fn sample_unit(
    u: u8,
    chapter: &str,
    rev: u32,
    snapshot: SnapshotBasis,
    range: BlockAnchorSignature,
    alignment: TargetAlignment,
) -> ExistingUnitRecord {
    ExistingUnitRecord {
        unit_id: unit_id(u),
        chapter_anchor: chapter.to_owned(),
        revision_id: rev_id(rev),
        author_kind: AuthorKind::Human,
        snapshot,
        ranges: vec![range],
        target_alignment: alignment,
        dependencies: vec![DependencyFingerprint {
            kind: DependencyNodeKind::RuleEntry,
            id: scope_id("rule.term.station"),
            content_hash: b32(0x41),
        }],
        rule_scopes: vec![RuleScopeFingerprint {
            rule_id: scope_id("rule.scope.main"),
            scope_key: "whole_series".to_owned(),
            version: 1,
            content_hash: b32(0x51),
        }],
        reveal_milestones: vec![RevealMilestoneFingerprint {
            entity_id: scope_id("char.hero"),
            reveal_at: NarrativePosition::new(1, 3, 2, 0),
            fact_hash: b32(0x61),
        }],
        is_human_translation: true,
    }
}

fn sample_candidate(
    u: u8,
    chapter: &str,
    snapshot: SnapshotBasis,
    range: BlockAnchorSignature,
    touches_boundary: bool,
) -> RebaseCandidate {
    RebaseCandidate {
        candidate_unit_id: unit_id(u),
        chapter_anchor: chapter.to_owned(),
        snapshot,
        ranges: vec![range],
        dependencies: vec![DependencyFingerprint {
            kind: DependencyNodeKind::RuleEntry,
            id: scope_id("rule.term.station"),
            content_hash: b32(0x41),
        }],
        rule_scopes: vec![RuleScopeFingerprint {
            rule_id: scope_id("rule.scope.main"),
            scope_key: "whole_series".to_owned(),
            version: 1,
            content_hash: b32(0x51),
        }],
        reveal_milestones: vec![RevealMilestoneFingerprint {
            entity_id: scope_id("char.hero"),
            reveal_at: NarrativePosition::new(1, 3, 2, 0),
            fact_hash: b32(0x61),
        }],
        touches_boundary,
        split_part_count: 1,
        merged_from_unit_ids: Vec::new(),
    }
}

#[derive(Default)]
struct MemoryReuseRepo {
    records: RefCell<Vec<ReuseProvenanceRecord>>,
    commit_count: RefCell<usize>,
}

impl SourceReuseRepository for MemoryReuseRepo {
    fn load_resource_fingerprints(
        &self,
        _series_id: &SeriesId,
        _generation_id: &GenerationId,
        _volume_id: &VolumeId,
    ) -> Result<Vec<ResourceFingerprint>, SourceReuseStorageError> {
        Ok(Vec::new())
    }

    fn commit_reuse_plan(
        &self,
        request: ReuseProvenanceCommitRequest,
    ) -> Result<ReuseProvenanceCommitOutcome, SourceReuseStorageError> {
        *self.commit_count.borrow_mut() += 1;
        let mut out = Vec::new();
        for dec in &request.plan.decisions {
            out.push(ReuseProvenanceRecord {
                provenance_id: format!("{:064x}", dec.old_unit_id.as_bytes()[0]),
                series_id: request.series_id.clone(),
                volume_id: request.volume_id.clone(),
                operation_id: request.operation_id.clone(),
                old_unit_id: dec.old_unit_id,
                old_revision_id: dec.old_revision_id.clone(),
                old_epub_sha256: dec.old_snapshot.epub_sha256,
                old_mapping_version: dec.old_snapshot.mapping_version,
                old_parser_version: dec.old_snapshot.parser_version.clone(),
                new_unit_id: dec.new_unit_id,
                new_epub_sha256: dec.new_snapshot.epub_sha256,
                new_mapping_version: dec.new_snapshot.mapping_version,
                new_parser_version: dec.new_snapshot.parser_version.clone(),
                decision: dec.decision,
                reason_codes: dec.reasons.iter().map(|r| r.code().to_owned()).collect(),
                affected_evidence_ids: dec
                    .affected_evidence_ids
                    .iter()
                    .map(|e| e.as_str().to_owned())
                    .collect(),
                preserve_human_translation: dec.preserve_human_translation,
                provenance_hash: dec.provenance_hash,
                created_generation_id: request.result_generation.clone(),
            });
        }
        *self.records.borrow_mut() = out.clone();
        Ok(ReuseProvenanceCommitOutcome {
            generation: nt_application::source_reuse::GenerationCommitResult {
                generation_id: request.result_generation,
                replayed: false,
            },
            replayed: false,
            records: out,
            invalidated_unit_count: request.plan.non_reusable_units.len()
                + request.plan.kept_whole_units.len(),
        })
    }

    fn list_reuse_provenance(
        &self,
        _series_id: &SeriesId,
        _volume_id: &VolumeId,
    ) -> Result<Vec<ReuseProvenanceRecord>, SourceReuseStorageError> {
        Ok(self.records.borrow().clone())
    }
}

#[test]
fn tc14a_same_snapshot_boundary_change_keeps_valid_unit_and_flags_seam_context() {
    let old_snap = snap(1, 1, "p-v1");
    let new_snap = snap(1, 2, "p-v1");
    let u_seam = sample_unit(
        1,
        "ch-01",
        10,
        old_snap.clone(),
        anchor(
            "text/ch1.xhtml",
            "p[5]",
            11,
            21,
            "駅に着いた。",
            0,
            6,
            vec![],
            vec![],
        ),
        TargetAlignment::WholeUnit,
    );
    let u_far = sample_unit(
        2,
        "ch-04",
        20,
        old_snap.clone(),
        anchor(
            "text/ch4.xhtml",
            "p[2]",
            12,
            22,
            "静かな夜だった。",
            0,
            8,
            vec![],
            vec![],
        ),
        TargetAlignment::WholeUnit,
    );
    let plan = evaluate_source_reuse(&SourceReuseRequest {
        volume_id: vol_id(),
        mode: RebaseMode::SameSnapshotBoundaryChange,
        target_snapshot: new_snap.clone(),
        existing_units: vec![u_seam, u_far],
        candidates: vec![
            sample_candidate(
                1,
                "ch-02",
                new_snap.clone(),
                anchor(
                    "text/ch1.xhtml",
                    "p[5]",
                    11,
                    21,
                    "駅に着いた。",
                    0,
                    6,
                    vec![],
                    vec![],
                ),
                true,
            ),
            sample_candidate(
                2,
                "ch-04",
                new_snap,
                anchor(
                    "text/ch4.xhtml",
                    "p[2]",
                    12,
                    22,
                    "静かな夜だった。",
                    0,
                    8,
                    vec![],
                    vec![],
                ),
                false,
            ),
        ],
        evidence_anchors: vec![],
    })
    .unwrap();

    assert!(plan.kept_whole_units.contains(&unit_id(1)));
    assert!(plan.reused_units.contains(&unit_id(2)));
    assert!(plan.non_reusable_units.is_empty());
    assert!(plan.context_revalidation_chapters.contains("ch-02"));
    assert!(!plan.context_revalidation_chapters.contains("ch-04"));
}

#[test]
fn tc14b_new_snapshot_unique_match_reuses_and_flags_stale_addressing_evidence() {
    let old_snap = snap(1, 1, "p-v1");
    let new_snap = snap(2, 2, "p-v1");
    let res = ResourceFingerprint {
        canonical_path: "images/ill01.jpg".to_owned(),
        object_sha256: b32(0xaa),
        alt_text: Some("Bìa ga".to_owned()),
    };
    let u = sample_unit(
        3,
        "ch-01",
        30,
        old_snap.clone(),
        anchor(
            "text/ch1.xhtml",
            "p[1]",
            31,
            41,
            "発車のベルが鳴った。",
            0,
            10,
            vec![res.clone()],
            vec![],
        ),
        TargetAlignment::WholeUnit,
    );
    let c = sample_candidate(
        103,
        "ch-01",
        new_snap.clone(),
        anchor(
            "text/ch1.xhtml",
            "p[1]",
            91,
            41,
            "発車のベルが鳴った。",
            0,
            10,
            vec![res],
            vec![],
        ),
        false,
    );
    let repo = MemoryReuseRepo::default();
    let outcome = apply_source_reuse(
        &repo,
        ApplySourceReuseRequest {
            series_id: series_id(),
            volume_id: vol_id(),
            operation_id: op_id(1402),
            expected_parent_generation: gen_id(1),
            result_generation: gen_id(2),
            reuse_request: SourceReuseRequest {
                volume_id: vol_id(),
                mode: RebaseMode::NewSnapshotReimport,
                target_snapshot: new_snap.clone(),
                existing_units: vec![u],
                candidates: vec![c],
                evidence_anchors: vec![EvidenceAnchorRef {
                    evidence_id: scope_id("ev.addr.01"),
                    kind: EvidenceAnchorKind::AddressingEvidence,
                    block_id: block_id(31),
                    unit_id: unit_id(3),
                    epub_sha256: old_snap.epub_sha256,
                    mapping_version: old_snap.mapping_version,
                }],
            },
        },
    )
    .unwrap();

    assert!(outcome.plan.reused_units.contains(&unit_id(3)));
    let dec = &outcome.plan.decisions[0];
    assert_eq!(dec.decision, ReuseDecisionKind::ReusedWhole);
    assert_eq!(dec.old_revision_id, rev_id(30));
    assert_eq!(dec.new_unit_id, Some(unit_id(103)));
    assert_eq!(dec.new_snapshot, new_snap);
    assert!(dec.preserve_human_translation);
    // P03-PR-06: addressing evidence anchored to old block/snapshot is flagged for revalidation.
    assert_eq!(outcome.plan.revalidation_evidence.len(), 1);
    assert_eq!(
        outcome.plan.revalidation_evidence[0].reason,
        ReuseBlockReason::SnapshotEvidenceStale
    );
    assert_eq!(*repo.commit_count.borrow(), 1);
}

#[test]
fn tc14c_text_protected_structure_dependency_and_ambiguous_matches_block_reuse() {
    let old_snap = snap(1, 1, "p-v1");
    let new_snap = snap(2, 2, "p-v1");

    // 1) Text changed
    let u_text = sample_unit(
        1,
        "ch-01",
        1,
        old_snap.clone(),
        anchor(
            "text/ch1.xhtml",
            "p[1]",
            1,
            10,
            "同じ文字",
            0,
            4,
            vec![],
            vec![],
        ),
        TargetAlignment::WholeUnit,
    );
    let c_text = sample_candidate(
        101,
        "ch-01",
        new_snap.clone(),
        anchor(
            "text/ch1.xhtml",
            "p[1]",
            1,
            11,
            "別の文字",
            0,
            4,
            vec![],
            vec![],
        ),
        false,
    );

    // 2) Protected structure changed (ruby/inline)
    let u_prot = sample_unit(
        2,
        "ch-01",
        2,
        old_snap.clone(),
        anchor(
            "text/ch1.xhtml",
            "p[2]",
            2,
            20,
            "雲駅",
            0,
            2,
            vec![],
            vec![ProtectedResourceHash {
                canonical_path: "images/a.png".to_owned(),
                sha256: b32(0x10),
            }],
        ),
        TargetAlignment::WholeUnit,
    );
    let c_prot = sample_candidate(
        102,
        "ch-01",
        new_snap.clone(),
        anchor(
            "text/ch1.xhtml",
            "p[2]",
            2,
            20,
            "雲駅",
            0,
            2,
            vec![],
            vec![ProtectedResourceHash {
                canonical_path: "images/a.png".to_owned(),
                sha256: b32(0x11),
            }],
        ),
        false,
    );

    // 3) Dependency changed
    let u_dep = sample_unit(
        3,
        "ch-01",
        3,
        old_snap.clone(),
        anchor(
            "text/ch1.xhtml",
            "p[3]",
            3,
            30,
            "了解した。",
            0,
            5,
            vec![],
            vec![],
        ),
        TargetAlignment::WholeUnit,
    );
    let mut c_dep = sample_candidate(
        103,
        "ch-01",
        new_snap.clone(),
        anchor(
            "text/ch1.xhtml",
            "p[3]",
            3,
            30,
            "了解した。",
            0,
            5,
            vec![],
            vec![],
        ),
        false,
    );
    c_dep.dependencies[0].content_hash = b32(0x99);

    // 4) Ambiguous match (two identical candidates share canonical_path + locator)
    let u_amb = sample_unit(
        4,
        "ch-01",
        4,
        old_snap,
        anchor(
            "text/ch1.xhtml",
            "p[4]",
            4,
            40,
            "はい。",
            0,
            3,
            vec![],
            vec![],
        ),
        TargetAlignment::WholeUnit,
    );
    let c_amb_a = sample_candidate(
        104,
        "ch-01",
        new_snap.clone(),
        anchor(
            "text/ch1.xhtml",
            "p[4]",
            41,
            40,
            "はい。",
            0,
            3,
            vec![],
            vec![],
        ),
        false,
    );
    let c_amb_b = sample_candidate(
        105,
        "ch-01",
        new_snap.clone(),
        anchor(
            "text/ch1.xhtml",
            "p[4]",
            42,
            40,
            "はい。",
            0,
            3,
            vec![],
            vec![],
        ),
        false,
    );

    let plan = evaluate_source_reuse(&SourceReuseRequest {
        volume_id: vol_id(),
        mode: RebaseMode::NewSnapshotReimport,
        target_snapshot: new_snap,
        existing_units: vec![u_text, u_prot, u_dep, u_amb],
        candidates: vec![c_text, c_prot, c_dep, c_amb_a, c_amb_b],
        evidence_anchors: vec![],
    })
    .unwrap();

    assert!(plan.reused_units.is_empty());
    assert_eq!(plan.non_reusable_units.len(), 4);
    assert!(
        plan.decisions[0]
            .reasons
            .contains(&ReuseBlockReason::SourceTextChanged)
    );
    assert!(
        plan.decisions[1]
            .reasons
            .contains(&ReuseBlockReason::ProtectedStructureChanged)
    );
    assert!(plan.decisions[2].reasons.iter().any(|r| matches!(
        r,
        ReuseBlockReason::DependencyChanged { dependency_id } if dependency_id.as_str() == "rule.term.station"
    )));
    assert!(plan.decisions[3].reasons.iter().any(|r| matches!(
        r,
        ReuseBlockReason::AmbiguousCandidateMatch { candidate_count: 2 }
    )));
}

#[test]
fn tc14d_split_on_reordered_vietnamese_target_refuses_naive_slice() {
    let s = snap(1, 1, "p-v1");
    let u = sample_unit(
        5,
        "ch-01",
        50,
        s.clone(),
        anchor(
            "text/ch1.xhtml",
            "p[9]",
            51,
            51,
            "長い一文を分割する。",
            0,
            10,
            vec![],
            vec![],
        ),
        TargetAlignment::ReorderedUnseparable,
    );
    let mut part1 = sample_candidate(
        151,
        "ch-01",
        s.clone(),
        anchor(
            "text/ch1.xhtml",
            "p[9]",
            51,
            51,
            "長い一文を",
            0,
            5,
            vec![],
            vec![],
        ),
        true,
    );
    part1.split_part_count = 2;
    let mut part2 = sample_candidate(
        152,
        "ch-02",
        s.clone(),
        anchor(
            "text/ch1.xhtml",
            "p[9]",
            51,
            51,
            "分割する。",
            5,
            10,
            vec![],
            vec![],
        ),
        true,
    );
    part2.split_part_count = 2;

    let plan = evaluate_source_reuse(&SourceReuseRequest {
        volume_id: vol_id(),
        mode: RebaseMode::SameSnapshotBoundaryChange,
        target_snapshot: s,
        existing_units: vec![u],
        candidates: vec![part1, part2],
        evidence_anchors: vec![],
    })
    .unwrap();

    assert_eq!(
        plan.decisions[0].decision,
        ReuseDecisionKind::SplitTargetNotAllowed
    );
    assert_eq!(
        plan.decisions[0].reasons,
        vec![ReuseBlockReason::UnseparableReorderedTarget]
    );
    assert_eq!(plan.decisions[0].old_revision_id, rev_id(50));
    assert!(plan.decisions[0].preserve_human_translation);
    assert!(plan.boundary_duplication_prevented >= 1);
}

#[test]
fn tc14e_same_text_reimport_rejects_image_hash_rule_scope_and_reveal_milestone_changes() {
    let old_snap = snap(1, 1, "p-v1");
    let new_snap = snap(2, 2, "p-v1");
    let img_v1 = ResourceFingerprint {
        canonical_path: "images/ill01.jpg".to_owned(),
        object_sha256: b32(0xaa),
        alt_text: Some("minh hoa".to_owned()),
    };
    let img_v2 = ResourceFingerprint {
        canonical_path: "images/ill01.jpg".to_owned(),
        object_sha256: b32(0xbb),
        alt_text: Some("minh hoa".to_owned()),
    };

    let make_pair = |u: u8, res_old: ResourceFingerprint, res_new: ResourceFingerprint| {
        let unit = sample_unit(
            u,
            "ch-01",
            u32::from(u),
            old_snap.clone(),
            anchor(
                "text/ch1.xhtml",
                &format!("p[{u}]"),
                u,
                77,
                "同一テキスト",
                0,
                6,
                vec![res_old],
                vec![],
            ),
            TargetAlignment::WholeUnit,
        );
        let cand = sample_candidate(
            u + 100,
            "ch-01",
            new_snap.clone(),
            anchor(
                "text/ch1.xhtml",
                &format!("p[{u}]"),
                u + 50,
                77,
                "同一テキスト",
                0,
                6,
                vec![res_new],
                vec![],
            ),
            false,
        );
        (unit, cand)
    };

    // 1) P03-PR-06: same XHTML text and path, swapped image bytes
    let (u1, c1) = make_pair(1, img_v1.clone(), img_v2);
    // 2) Rule scope changed
    let (u2, mut c2) = make_pair(2, img_v1.clone(), img_v1.clone());
    c2.rule_scopes[0].scope_key = "vol-01".to_owned();
    // 3) Reveal milestone changed
    let (u3, mut c3) = make_pair(3, img_v1.clone(), img_v1.clone());
    c3.reveal_milestones[0].reveal_at = NarrativePosition::new(1, 5, 1, 0);
    // 4) Control: everything matches
    let (u4, c4) = make_pair(4, img_v1.clone(), img_v1);

    let plan = evaluate_source_reuse(&SourceReuseRequest {
        volume_id: vol_id(),
        mode: RebaseMode::NewSnapshotReimport,
        target_snapshot: new_snap,
        existing_units: vec![u1, u2, u3, u4],
        candidates: vec![c1, c2, c3, c4],
        evidence_anchors: vec![],
    })
    .unwrap();

    assert_eq!(plan.reused_units.len(), 1);
    assert!(plan.reused_units.contains(&unit_id(4)));
    assert_eq!(plan.non_reusable_units.len(), 3);
    assert!(plan.decisions[0].reasons.iter().any(|r| matches!(
        r,
        ReuseBlockReason::ProtectedResourceHashChanged { resource_path } if resource_path == "images/ill01.jpg"
    )));
    assert!(plan.decisions[1].reasons.iter().any(|r| matches!(
        r,
        ReuseBlockReason::RuleScopeChanged { rule_id } if rule_id.as_str() == "rule.scope.main"
    )));
    assert!(plan.decisions[2].reasons.iter().any(|r| matches!(
        r,
        ReuseBlockReason::RevealMilestoneChanged { entity_id } if entity_id.as_str() == "char.hero"
    )));
    assert!(plan.decisions.iter().all(|d| d.preserve_human_translation));
}

#[test]
fn tc14f_merge_boundary_with_reordered_sentences_preserves_distant_unit_and_is_deterministic() {
    let s = snap(1, 1, "p-v1");
    let u_edge = sample_unit(
        10,
        "ch-02",
        100,
        s.clone(),
        anchor(
            "text/ch2.xhtml",
            "p[1]",
            10,
            80,
            "境界の文。",
            0,
            5,
            vec![],
            vec![],
        ),
        TargetAlignment::ReorderedUnseparable,
    );
    let u_far = sample_unit(
        20,
        "ch-09",
        200,
        s.clone(),
        anchor(
            "text/ch9.xhtml",
            "p[1]",
            20,
            90,
            "独立した段落。",
            0,
            7,
            vec![],
            vec![],
        ),
        TargetAlignment::WholeUnit,
    );
    let mut c_merged = sample_candidate(
        110,
        "ch-01-merged",
        s.clone(),
        anchor(
            "text/ch1.xhtml",
            "p[99]",
            99,
            99,
            "結合された段落。",
            0,
            8,
            vec![],
            vec![],
        ),
        true,
    );
    c_merged.merged_from_unit_ids = vec![unit_id(10)];
    let c_far = sample_candidate(
        20,
        "ch-09",
        s.clone(),
        anchor(
            "text/ch9.xhtml",
            "p[1]",
            20,
            90,
            "独立した段落。",
            0,
            7,
            vec![],
            vec![],
        ),
        false,
    );

    let req = SourceReuseRequest {
        volume_id: vol_id(),
        mode: RebaseMode::SameSnapshotBoundaryChange,
        target_snapshot: s,
        existing_units: vec![u_edge, u_far],
        candidates: vec![c_merged, c_far],
        evidence_anchors: vec![],
    };

    let plan_first = evaluate_source_reuse(&req).unwrap();
    let plan_second = evaluate_source_reuse(&req).unwrap();
    assert_eq!(plan_first, plan_second);
    assert!(plan_first.reused_units.contains(&unit_id(20)));
    assert!(plan_first.non_reusable_units.contains(&unit_id(10)));
    assert_eq!(
        plan_first.decisions[0].reasons,
        vec![ReuseBlockReason::MergeBoundaryAmbiguous]
    );
    assert_eq!(plan_first.decisions[0].old_revision_id, rev_id(100));
    assert!(plan_first.boundary_duplication_prevented >= 1);
    assert!(!plan_first.context_revalidation_chapters.contains("ch-09"));
}

#[test]
fn rejects_snapshot_mismatch_in_same_snapshot_mode() {
    let err = evaluate_source_reuse(&SourceReuseRequest {
        volume_id: vol_id(),
        mode: RebaseMode::SameSnapshotBoundaryChange,
        target_snapshot: snap(2, 2, "p-v1"),
        existing_units: vec![sample_unit(
            1,
            "ch-01",
            1,
            snap(1, 1, "p-v1"),
            anchor("text/ch1.xhtml", "p[1]", 1, 1, "text", 0, 4, vec![], vec![]),
            TargetAlignment::WholeUnit,
        )],
        candidates: vec![],
        evidence_anchors: vec![],
    })
    .unwrap_err();
    assert_eq!(err, SourceReuseError::SnapshotMismatchForSameSnapshotMode);
}

#[test]
fn cp07_b02_ambiguous_reordered_merge_whole_collision_dup_keys_and_candidate_snapshot() {
    let old_snap = snap(1, 1, "p-v1");
    let new_snap = snap(2, 2, "p-v1");

    // 1) Ambiguous non-split multi-match on ReorderedUnseparable -> NeedsReview + AmbiguousCandidateMatch
    //    (NOT SplitTargetNotAllowed / UnseparableReorderedTarget).
    let u_reord = sample_unit(
        1,
        "ch-01",
        1,
        old_snap.clone(),
        anchor(
            "text/ch1.xhtml",
            "p[1]",
            1,
            10,
            "はい。",
            0,
            3,
            vec![],
            vec![],
        ),
        TargetAlignment::ReorderedUnseparable,
    );
    let c_dup1 = sample_candidate(
        101,
        "ch-01",
        new_snap.clone(),
        anchor(
            "text/ch1.xhtml",
            "p[1]",
            11,
            10,
            "はい。",
            0,
            3,
            vec![],
            vec![],
        ),
        false,
    );
    let c_dup2 = sample_candidate(
        102,
        "ch-01",
        new_snap.clone(),
        anchor(
            "text/ch1.xhtml",
            "p[1]",
            12,
            10,
            "はい。",
            0,
            3,
            vec![],
            vec![],
        ),
        false,
    );
    let amb_plan = evaluate_source_reuse(&SourceReuseRequest {
        volume_id: vol_id(),
        mode: RebaseMode::NewSnapshotReimport,
        target_snapshot: new_snap.clone(),
        existing_units: vec![u_reord],
        candidates: vec![c_dup1, c_dup2],
        evidence_anchors: vec![],
    })
    .unwrap();
    assert_eq!(
        amb_plan.decisions[0].decision,
        ReuseDecisionKind::NeedsReview
    );
    assert_eq!(
        amb_plan.decisions[0].reasons,
        vec![ReuseBlockReason::AmbiguousCandidateMatch { candidate_count: 2 }]
    );

    // 2) Merge involving WholeUnit + partial split (1 candidate with split_part_count == 2) -> explicit handling.
    let u_whole_merge_a = sample_unit(
        2,
        "ch-01",
        2,
        old_snap.clone(),
        anchor("text/ch1.xhtml", "p[2]", 2, 20, "A。", 0, 2, vec![], vec![]),
        TargetAlignment::WholeUnit,
    );
    let u_whole_merge_b = sample_unit(
        3,
        "ch-02",
        3,
        old_snap.clone(),
        anchor("text/ch2.xhtml", "p[1]", 3, 21, "B。", 0, 2, vec![], vec![]),
        TargetAlignment::WholeUnit,
    );
    let mut c_merged = sample_candidate(
        103,
        "ch-01-merged",
        old_snap.clone(),
        anchor(
            "text/ch1.xhtml",
            "p[99]",
            99,
            99,
            "AB。",
            0,
            3,
            vec![],
            vec![],
        ),
        true,
    );
    c_merged.merged_from_unit_ids = vec![unit_id(2), unit_id(3)];
    let u_whole_split = sample_unit(
        4,
        "ch-03",
        4,
        old_snap.clone(),
        anchor("text/ch3.xhtml", "p[1]", 4, 22, "C。", 0, 2, vec![], vec![]),
        TargetAlignment::WholeUnit,
    );
    let mut c_partial_split = sample_candidate(
        104,
        "ch-03",
        old_snap.clone(),
        anchor("text/ch3.xhtml", "p[1]", 4, 22, "C。", 0, 2, vec![], vec![]),
        true,
    );
    c_partial_split.split_part_count = 2;
    let merge_split_plan = evaluate_source_reuse(&SourceReuseRequest {
        volume_id: vol_id(),
        mode: RebaseMode::SameSnapshotBoundaryChange,
        target_snapshot: old_snap.clone(),
        existing_units: vec![u_whole_merge_a, u_whole_merge_b, u_whole_split],
        candidates: vec![c_merged, c_partial_split],
        evidence_anchors: vec![],
    })
    .unwrap();
    for uid in [unit_id(2), unit_id(3)] {
        let d = merge_split_plan
            .decisions
            .iter()
            .find(|d| d.old_unit_id == uid)
            .unwrap();
        assert_eq!(d.decision, ReuseDecisionKind::NeedsReview);
        assert_eq!(d.reasons, vec![ReuseBlockReason::MergeBoundaryAmbiguous]);
        assert_eq!(d.new_unit_id, Some(unit_id(103)));
    }
    let d_split = merge_split_plan
        .decisions
        .iter()
        .find(|d| d.old_unit_id == unit_id(4))
        .unwrap();
    assert_eq!(d_split.decision, ReuseDecisionKind::NeedsReview);
    assert_eq!(d_split.reasons, vec![ReuseBlockReason::SourceRangeChanged]);

    // 3) Order-independent candidate collision: BOTH old units become NeedsReview!
    let u_col_1 = sample_unit(
        5,
        "ch-01",
        5,
        old_snap.clone(),
        anchor(
            "text/ch1.xhtml",
            "p[5]",
            5,
            30,
            "同。",
            0,
            2,
            vec![],
            vec![],
        ),
        TargetAlignment::WholeUnit,
    );
    let u_col_2 = sample_unit(
        6,
        "ch-01",
        6,
        old_snap.clone(),
        anchor(
            "text/ch1.xhtml",
            "p[5]",
            6,
            30,
            "同。",
            0,
            2,
            vec![],
            vec![],
        ),
        TargetAlignment::WholeUnit,
    );
    let c_shared = sample_candidate(
        105,
        "ch-01",
        new_snap.clone(),
        anchor(
            "text/ch1.xhtml",
            "p[5]",
            50,
            30,
            "同。",
            0,
            2,
            vec![],
            vec![],
        ),
        false,
    );
    let col_plan = evaluate_source_reuse(&SourceReuseRequest {
        volume_id: vol_id(),
        mode: RebaseMode::NewSnapshotReimport,
        target_snapshot: new_snap.clone(),
        existing_units: vec![u_col_1, u_col_2],
        candidates: vec![c_shared],
        evidence_anchors: vec![],
    })
    .unwrap();
    assert!(col_plan.reused_units.is_empty());
    assert_eq!(col_plan.non_reusable_units.len(), 2);
    for d in &col_plan.decisions {
        assert_eq!(d.decision, ReuseDecisionKind::NeedsReview);
        assert_eq!(
            d.reasons,
            vec![ReuseBlockReason::AmbiguousCandidateMatch { candidate_count: 2 }]
        );
    }

    // 4) Duplicate resource path with different alt_text MUST NOT overwrite earlier entry.
    let res_a = ResourceFingerprint {
        canonical_path: "images/ill01.jpg".to_owned(),
        object_sha256: b32(0xaa),
        alt_text: Some("first".to_owned()),
    };
    let res_b = ResourceFingerprint {
        canonical_path: "images/ill01.jpg".to_owned(),
        object_sha256: b32(0xaa),
        alt_text: Some("second".to_owned()),
    };
    let res_c = ResourceFingerprint {
        canonical_path: "images/ill01.jpg".to_owned(),
        object_sha256: b32(0xaa),
        alt_text: Some("changed".to_owned()),
    };
    let u_dup_key = sample_unit(
        7,
        "ch-01",
        7,
        old_snap.clone(),
        anchor(
            "text/ch1.xhtml",
            "p[7]",
            7,
            40,
            "絵",
            0,
            1,
            vec![res_a, res_b.clone()],
            vec![],
        ),
        TargetAlignment::WholeUnit,
    );
    let c_dup_key = sample_candidate(
        107,
        "ch-01",
        new_snap.clone(),
        anchor(
            "text/ch1.xhtml",
            "p[7]",
            70,
            40,
            "絵",
            0,
            1,
            vec![res_c, res_b],
            vec![],
        ),
        false,
    );
    let dup_key_plan = evaluate_source_reuse(&SourceReuseRequest {
        volume_id: vol_id(),
        mode: RebaseMode::NewSnapshotReimport,
        target_snapshot: new_snap.clone(),
        existing_units: vec![u_dup_key],
        candidates: vec![c_dup_key],
        evidence_anchors: vec![],
    })
    .unwrap();
    assert_eq!(
        dup_key_plan.decisions[0].decision,
        ReuseDecisionKind::NeedsReview
    );
    assert!(dup_key_plan.decisions[0].reasons.iter().any(|r| matches!(
        r,
        ReuseBlockReason::ProtectedResourceHashChanged { resource_path } if resource_path == "images/ill01.jpg"
    )));

    // 5) Candidate snapshot validation rejects mismatched target_snapshot and empty parser_version.
    let bad_cand_snap = sample_candidate(
        108,
        "ch-01",
        snap(9, 9, "p-v1"),
        anchor("text/ch1.xhtml", "p[8]", 8, 50, "x", 0, 1, vec![], vec![]),
        false,
    );
    assert_eq!(
        evaluate_source_reuse(&SourceReuseRequest {
            volume_id: vol_id(),
            mode: RebaseMode::NewSnapshotReimport,
            target_snapshot: new_snap.clone(),
            existing_units: vec![],
            candidates: vec![bad_cand_snap],
            evidence_anchors: vec![],
        })
        .unwrap_err(),
        SourceReuseError::CandidateSnapshotMismatch(unit_id(108))
    );
    let empty_parser_cand = sample_candidate(
        109,
        "ch-01",
        snap(2, 2, "   "),
        anchor("text/ch1.xhtml", "p[9]", 9, 50, "x", 0, 1, vec![], vec![]),
        false,
    );
    assert_eq!(
        evaluate_source_reuse(&SourceReuseRequest {
            volume_id: vol_id(),
            mode: RebaseMode::NewSnapshotReimport,
            target_snapshot: new_snap,
            existing_units: vec![],
            candidates: vec![empty_parser_cand],
            evidence_anchors: vec![],
        })
        .unwrap_err(),
        SourceReuseError::EmptyParserVersion
    );
}

#[test]
fn cp07_b03_apply_source_reuse_rejects_volume_mismatch() {
    let repo = MemoryReuseRepo::default();
    let other_vol = VolumeId::parse("33333333333333333333333333333333").unwrap();
    let err = apply_source_reuse(
        &repo,
        ApplySourceReuseRequest {
            series_id: series_id(),
            volume_id: other_vol.clone(),
            operation_id: op_id(1999),
            expected_parent_generation: gen_id(1),
            result_generation: gen_id(2),
            reuse_request: SourceReuseRequest {
                volume_id: vol_id(),
                mode: RebaseMode::NewSnapshotReimport,
                target_snapshot: snap(2, 2, "p-v1"),
                existing_units: vec![],
                candidates: vec![],
                evidence_anchors: vec![],
            },
        },
    )
    .unwrap_err();
    assert_eq!(
        err,
        SourceReuseStorageError::VolumeMismatch {
            requested: other_vol,
            plan_volume: vol_id(),
        }
    );
    assert_eq!(*repo.commit_count.borrow(), 0);
}
