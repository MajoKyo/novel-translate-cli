//! V-01 contract tests: unit identity, three-axis state transitions, edit guard, and draft template.

use nt_domain::chapter_map::BlockUnitRange;
use nt_domain::draft_template::{
    DraftProjectedUnit, DraftProjectionSpec, DraftTemplateError, parse_draft_markdown,
    render_draft_markdown, verify_parsed_matches_scope,
};
use nt_domain::object::{ObjectHash, ObjectReference};
use nt_domain::revision::{
    AuthorKind, EditSourceGuardError, EditSourceLocationCheck, ExecutionEvent, ExecutionState,
    ExecutionTaskId, InvalidationReason, ProjectionId, QualityEvent, QualityState, ReviewEvidence,
    RevisionAuthor, RevisionId, RevisionValidationError, RevisionWriteRequest, SourceScopeAnchor,
    StateTransitionError, ThreeAxisState, TranslationUnitKey, TranslationUnitKind, ValidityEvent,
    ValidityState, validate_editable_locations,
};
use nt_domain::source_range::SourceBlockId;
use nt_domain::workspace::{GenerationId, OperationId, SeriesId, VolumeId};

fn sample_scope(volume_hex: &str, epub_seed: u8, mapping_seed: u8) -> SourceScopeAnchor {
    SourceScopeAnchor {
        series_id: SeriesId::parse("11111111111111111111111111111111").expect("series id"),
        volume_id: VolumeId::parse(volume_hex).expect("volume id"),
        epub_sha256: [epub_seed; 32],
        parser_version: "parser-v2".to_owned(),
        mapping_version: [mapping_seed; 32],
    }
}

fn sample_range(block_seed: u8, start: u32, end: u32) -> BlockUnitRange {
    BlockUnitRange {
        canonical_path: "OEBPS/ch01.xhtml".to_owned(),
        block_id: SourceBlockId::from_bytes([block_seed; 32]),
        start,
        end,
    }
}

#[test]
fn unit_id_and_projection_id_separate_two_volumes_with_same_chapter() {
    let scope_a = sample_scope("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", 1, 2);
    let scope_b = sample_scope("bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb", 1, 2);
    let ranges = vec![sample_range(7, 0, 12)];

    let unit_a = TranslationUnitKey {
        scope: scope_a.clone(),
        kind: TranslationUnitKind::Body,
        unit_ranges: ranges.clone(),
    }
    .derive_unit_id()
    .expect("derive unit A");
    let unit_b = TranslationUnitKey {
        scope: scope_b.clone(),
        kind: TranslationUnitKind::Body,
        unit_ranges: ranges,
    }
    .derive_unit_id()
    .expect("derive unit B");
    assert_ne!(unit_a, unit_b);

    let proj_a = ProjectionId::derive(&scope_a, "OEBPS/ch01.xhtml#heading-1").expect("proj A");
    let proj_b = ProjectionId::derive(&scope_b, "OEBPS/ch01.xhtml#heading-1").expect("proj B");
    assert_ne!(proj_a, proj_b);

    let scope_re_mapped = sample_scope("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", 1, 3);
    let unit_a_remapped = TranslationUnitKey {
        scope: scope_re_mapped,
        kind: TranslationUnitKind::Body,
        unit_ranges: vec![sample_range(7, 0, 12)],
    }
    .derive_unit_id()
    .expect("derive remapped unit A");
    assert_ne!(unit_a, unit_a_remapped);
}

#[test]
fn edit_source_guard_blocks_missing_block_or_range_at_read_boundary() {
    let missing_block = vec![EditSourceLocationCheck {
        display_label: "Dòng 12 (ghi chú)".to_owned(),
        canonical_path: Some("OEBPS/ch01.xhtml".to_owned()),
        block_id: None,
        start: Some(0),
        end: Some(4),
    }];
    assert_eq!(
        validate_editable_locations(&missing_block),
        Err(EditSourceGuardError::MissingSourceBlock {
            label: "Dòng 12 (ghi chú)".to_owned(),
        })
    );

    let missing_range = vec![EditSourceLocationCheck {
        display_label: "Dòng 13".to_owned(),
        canonical_path: Some("OEBPS/ch01.xhtml".to_owned()),
        block_id: Some(SourceBlockId::from_bytes([9; 32])),
        start: None,
        end: None,
    }];
    assert_eq!(
        validate_editable_locations(&missing_range),
        Err(EditSourceGuardError::MissingSourceRange {
            label: "Dòng 13".to_owned(),
        })
    );

    let valid = vec![EditSourceLocationCheck {
        display_label: "Đoạn 1".to_owned(),
        canonical_path: Some("OEBPS/ch01.xhtml".to_owned()),
        block_id: Some(SourceBlockId::from_bytes([9; 32])),
        start: Some(0),
        end: Some(15),
    }];
    let ranges = validate_editable_locations(&valid).expect("valid editable span");
    assert_eq!(ranges, vec![sample_range(9, 0, 15)]);
}

#[test]
fn tc01c_three_axes_hold_approved_r2_needs_revalidation_and_paused_simultaneously() {
    let r2 = RevisionId::parse("22222222222222222222222222222222").expect("r2");
    let task_id = ExecutionTaskId::parse("task-p03-ch01-01").expect("task id");
    let mut state = ThreeAxisState::new_for_revision(r2.clone(), true);

    state
        .apply_quality_event(QualityEvent::Approve {
            expected_revision: r2.clone(),
            evidence: ReviewEvidence {
                review_id: "rev-chk-01".to_owned(),
                target_revision: r2.clone(),
                verifier_label: "Model Reviewer".to_owned(),
                basis_refs: vec!["unit-source-span".to_owned()],
            },
        })
        .expect("approve r2 with evidence and coverage");

    state
        .apply_validity_event(ValidityEvent::MarkNeedsRevalidation {
            reason: InvalidationReason::ContextChanged {
                reference_id: "term-01".to_owned(),
                summary: "term meaning changed".to_owned(),
            },
        })
        .expect("invalidate unit");

    state
        .apply_execution_event(ExecutionEvent::Enqueue {
            task_id: task_id.clone(),
        })
        .expect("enqueue");
    state
        .apply_execution_event(ExecutionEvent::Pause {
            task_id: task_id.clone(),
            reason: "Chờ người dịch kiểm tra thuật ngữ".to_owned(),
        })
        .expect("pause task");

    assert!(matches!(state.quality, QualityState::Approved(_)));
    assert!(matches!(
        state.validity,
        ValidityState::NeedsRevalidation { ref reasons } if reasons.len() == 1
    ));
    assert_eq!(
        state.execution,
        ExecutionState::Paused {
            task_id,
            reason: "Chờ người dịch kiểm tra thuật ngữ".to_owned(),
        }
    );
    assert_eq!(state.current_revision, r2);
}

#[test]
fn tc01d_invalid_transitions_keep_all_three_axes_unchanged() {
    let r1 = RevisionId::parse("11111111111111111111111111111111").expect("r1");
    let r2 = RevisionId::parse("22222222222222222222222222222222").expect("r2");

    // 1) Missing source coverage blocks approval and preserves PendingReview.
    let mut no_coverage = ThreeAxisState::new_for_revision(r2.clone(), false);
    let snapshot = no_coverage.clone();
    let err = no_coverage
        .apply_quality_event(QualityEvent::Approve {
            expected_revision: r2.clone(),
            evidence: ReviewEvidence {
                review_id: "rev-01".to_owned(),
                target_revision: r2.clone(),
                verifier_label: "Reviewer".to_owned(),
                basis_refs: vec!["span".to_owned()],
            },
        })
        .expect_err("must reject without coverage");
    assert_eq!(err, StateTransitionError::MissingSourceCoverage);
    assert_eq!(no_coverage, snapshot);

    // 2) Stale expected_revision or mismatched evidence target is rejected cleanly.
    let mut active = ThreeAxisState::new_for_revision(r2.clone(), true);
    let err = active
        .apply_quality_event(QualityEvent::Approve {
            expected_revision: r1.clone(),
            evidence: ReviewEvidence {
                review_id: "rev-02".to_owned(),
                target_revision: r2.clone(),
                verifier_label: "Reviewer".to_owned(),
                basis_refs: vec!["span".to_owned()],
            },
        })
        .expect_err("stale revision must fail");
    assert!(matches!(err, StateTransitionError::StaleRevision { .. }));
    assert_eq!(active.quality, QualityState::PendingReview);

    let err = active
        .apply_quality_event(QualityEvent::Approve {
            expected_revision: r2.clone(),
            evidence: ReviewEvidence {
                review_id: "rev-03".to_owned(),
                target_revision: r1,
                verifier_label: "Reviewer".to_owned(),
                basis_refs: vec!["span".to_owned()],
            },
        })
        .expect_err("evidence mismatch must fail");
    assert!(matches!(
        err,
        StateTransitionError::EvidenceTargetMismatch { .. }
    ));

    // 3) Invalid execution state jump leaves execution untouched.
    let task_id = ExecutionTaskId::parse("task-01").expect("task id");
    let err = active
        .apply_execution_event(ExecutionEvent::Resume { task_id })
        .expect_err("resume from idle must fail");
    assert!(matches!(
        err,
        StateTransitionError::InvalidExecutionTransition(_)
    ));
    assert_eq!(active.execution, ExecutionState::Idle);
}

#[test]
fn revision_write_request_rejects_mismatched_unit_id_and_self_parent() {
    let scope = sample_scope("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", 5, 6);
    let unit_key = TranslationUnitKey {
        scope,
        kind: TranslationUnitKind::Body,
        unit_ranges: vec![sample_range(4, 0, 8)],
    };
    let unit_id = unit_key.derive_unit_id().expect("unit id");
    let r1 = RevisionId::parse("11111111111111111111111111111111").expect("r1");

    let req = RevisionWriteRequest {
        operation_id: OperationId::parse("99999999999999999999999999999999").expect("op"),
        expected_parent_generation: GenerationId::parse("g0").expect("g0"),
        result_generation: GenerationId::parse("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa").expect("g1"),
        unit_key,
        unit_id,
        revision_id: r1.clone(),
        parent_revision_id: Some(r1),
        body_object: ObjectReference {
            hash: ObjectHash::from_bytes([8; 32]),
            byte_len: 12,
        },
        author: RevisionAuthor {
            kind: AuthorKind::Human,
            label: "Editor".to_owned(),
        },
        reason: "Manual edit".to_owned(),
        attached_objects: Vec::new(),
        outbox: None,
    };
    assert_eq!(
        req.validate(),
        Err(RevisionValidationError::SelfParentRevision)
    );
}

#[test]
fn tc02g_draft_template_roundtrip_escapes_markers_outside_fence_and_preserves_fence_content() {
    let scope = sample_scope("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", 11, 12);
    let title_key = TranslationUnitKey {
        scope: scope.clone(),
        kind: TranslationUnitKind::ChapterTitle,
        unit_ranges: vec![sample_range(1, 0, 14)],
    };
    let u1_key = TranslationUnitKey {
        scope: scope.clone(),
        kind: TranslationUnitKind::Body,
        unit_ranges: vec![sample_range(2, 0, 20)],
    };
    let u2_key = TranslationUnitKey {
        scope: scope.clone(),
        kind: TranslationUnitKind::Body,
        unit_ranges: vec![sample_range(3, 0, 35)],
    };
    let r1 = RevisionId::parse("11111111111111111111111111111111").expect("r1");
    let r2 = RevisionId::parse("22222222222222222222222222222222").expect("r2");

    let title_text = "# Chương 1 — Sân ga mùa hạ".to_owned();
    let u1_text = "Trời vừa tạnh mưa.\n\n“Cậu đến từ bao giờ thế?”".to_owned();
    let u2_text = format!(
        "<!-- unit-id: {} -->\n```markdown\n<!-- unit-id: {} -->\n<!-- /unit-id: {} -->\n```\nChú thích bình thường.",
        u1_key.derive_unit_id().expect("id1"),
        u1_key.derive_unit_id().expect("id1"),
        u1_key.derive_unit_id().expect("id1"),
    );

    let spec = DraftProjectionSpec {
        scope: scope.clone(),
        chapter_anchor: "OEBPS/ch01.xhtml#heading-1".to_owned(),
        readonly_preamble: Some("> Bản nháp đọc từ workspace".to_owned()),
        units: vec![
            DraftProjectedUnit {
                unit_id: title_key.derive_unit_id().expect("title id"),
                kind: TranslationUnitKind::ChapterTitle,
                revision_id: r1.clone(),
                text: title_text.clone(),
            },
            DraftProjectedUnit {
                unit_id: u1_key.derive_unit_id().expect("u1 id"),
                kind: TranslationUnitKind::Body,
                revision_id: r1,
                text: u1_text.clone(),
            },
            DraftProjectedUnit {
                unit_id: u2_key.derive_unit_id().expect("u2 id"),
                kind: TranslationUnitKind::Body,
                revision_id: r2,
                text: u2_text.clone(),
            },
        ],
    };

    let rendered = render_draft_markdown(&spec).expect("render draft");
    let rendered_again = render_draft_markdown(&spec).expect("deterministic re-render");
    assert_eq!(rendered, rendered_again);

    let parsed = parse_draft_markdown(&rendered.markdown).expect("parse rendered markdown");
    verify_parsed_matches_scope(&parsed, &scope).expect("scope matches");
    assert_eq!(parsed.header.format_version, 1);
    assert_eq!(parsed.header.projection_id, rendered.projection_id);
    assert_eq!(
        parsed.readonly_preamble_sha256,
        rendered.readonly_preamble_sha256
    );
    assert_eq!(parsed.units.len(), 3);
    assert_eq!(parsed.units[0].text, title_text);
    assert_eq!(parsed.units[1].text, u1_text);
    assert_eq!(parsed.units[2].text, u2_text);
    assert_eq!(
        parsed.units[2].rendered_unit_sha256,
        rendered.unit_hashes[2].rendered_unit_sha256
    );

    // Reject unescaped rogue content outside markers.
    let tampered = format!("{}\nExtra unguarded text\n", rendered.markdown);
    assert!(matches!(
        parse_draft_markdown(&tampered),
        Err(DraftTemplateError::ContentOutsideUnitMarkers { .. })
    ));
}

#[test]
fn cp01_b01_draft_template_preserves_unclosed_tildes_injective_escapes_and_utf8_bom() {
    let scope = sample_scope("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", 11, 12);
    let u1_id = TranslationUnitKey {
        scope: scope.clone(),
        kind: TranslationUnitKind::Body,
        unit_ranges: vec![sample_range(10, 0, 12)],
    }
    .derive_unit_id()
    .expect("u1");
    let u2_id = TranslationUnitKey {
        scope,
        kind: TranslationUnitKind::Body,
        unit_ranges: vec![sample_range(11, 0, 12)],
    }
    .derive_unit_id()
    .expect("u2");
    let r1 = RevisionId::parse("11111111111111111111111111111111").expect("r1");

    // 1) Two adjacent units BOTH containing lone `~~~` scene breaks + literal `&#60;!-- unit-id: ...`
    let u1_text = "~~~".to_owned();
    let u2_text = format!(
        "~~~\n&#60;!-- unit-id: {u1_id} -->\n&#38;&#60;!-- unit-id: {u1_id} -->\n````\nunclosed backticks"
    );
    let spec = DraftProjectionSpec {
        scope: sample_scope("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", 11, 12),
        chapter_anchor: "OEBPS/ch02.xhtml#top".to_owned(),
        readonly_preamble: None,
        units: vec![
            DraftProjectedUnit {
                unit_id: u1_id,
                kind: TranslationUnitKind::Body,
                revision_id: r1.clone(),
                text: u1_text.clone(),
            },
            DraftProjectedUnit {
                unit_id: u2_id,
                kind: TranslationUnitKind::Body,
                revision_id: r1,
                text: u2_text.clone(),
            },
        ],
    };
    let rendered = render_draft_markdown(&spec).expect("render");
    let parsed = parse_draft_markdown(&rendered.markdown).expect("parse rendered");
    assert_eq!(parsed.units.len(), 2);
    assert_eq!(parsed.units[0].text, u1_text);
    assert_eq!(parsed.units[1].text, u2_text);

    // 2) UTF-8 BOM + CRLF roundtrips identically.
    let with_bom = format!("\u{feff}{}", rendered.markdown.replace('\n', "\r\n"));
    let parsed_bom = parse_draft_markdown(&with_bom).expect("parse BOM + CRLF");
    assert_eq!(parsed_bom.units[0].text, u1_text);
    assert_eq!(parsed_bom.units[1].text, u2_text);
}

#[test]
fn cp01_b04_validate_relative_workspace_path_rejects_backslash_and_windows_reserved_names() {
    use nt_domain::revision::validate_relative_workspace_path;

    assert!(validate_relative_workspace_path("drafts/ch01.md").is_ok());
    for invalid in [
        "drafts\\ch01.md",
        "drafts/CON.md",
        "drafts/lpt1.md",
        "drafts/ch01.md.",
        "drafts/ch01.md ",
        "drafts/ch<01>.md",
        "../outside.md",
        "/abs/ch01.md",
    ] {
        assert_eq!(
            validate_relative_workspace_path(invalid),
            Err(RevisionValidationError::InvalidTargetRelativePath),
            "expected invalid path: {invalid}"
        );
    }
}
