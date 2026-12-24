//! Integration & fault-injection test suite `V-06` for `P03-CP05`:
//! candidate aggregation (`P03-T08` / `TC08a–d`), atomic batch approval intents
//! (`P03-T09` / `TC09a–d`), and Skill publication / external sync / recovery
//! (`P03-T10` / `TC10a–g`).

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use nt_application::approval::{
    ApprovalBatchRequest, ApprovalIntentStatus, ApprovalOutcomeKind, ApprovalPreflightIssueCode,
    ApprovalRepository, ApprovalSelectionItem, ApprovalServiceError, CandidateCategory,
    CandidateChoiceOption, CandidateEvidence, CandidateProposalSubmission, CandidateSourceKind,
    CandidateStatus, GenerationId, LocalSkillPayload, LocalSkillScope, OperationId,
    ScopeIdentifier, SeriesId, SkillPublishHooks,
};
use nt_application::skills::{
    ConfirmLocalSkillImportRequest, SeriesSharedSelection, SeriesSkillRepository,
    SharedContentRole, SharedLibraryRegistryPort, SkillStage, StagedLocalSkillPreview,
    confirm_local_skill_import, parse_and_preview_local_skill, render_local_skill_markdown,
    sha256_bytes,
};
use nt_application::workspace::{WorkspaceRepository, create_workspace};
use nt_domain::revision::TranslationUnitId;
use nt_domain::skills::{ConfirmedLocalSkillDocument, LocalSkillEntry, LocalSkillSectionKind};
use nt_domain::workspace::VolumeId;
use nt_storage::{
    FileSharedLibraryRegistry, SqliteApprovalRepository, SqliteSeriesSkillRepository,
    SqliteWorkspaceRepository,
};
use rusqlite::Connection;

static TEST_SEQ: AtomicUsize = AtomicUsize::new(0);

struct TempFixture {
    dir: PathBuf,
}

impl TempFixture {
    fn new(label: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "nt-cp05-{label}-{}-{}",
            std::process::id(),
            TEST_SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Self { dir }
    }

    fn path(&self) -> &Path {
        &self.dir
    }
}

impl Drop for TempFixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn op_id(n: u64) -> OperationId {
    OperationId::parse(format!("{n:032x}")).unwrap()
}

fn gen_id(n: u64) -> GenerationId {
    GenerationId::parse(format!("{n:032x}")).unwrap()
}

fn vol_id(n: u64) -> VolumeId {
    VolumeId::parse(format!("{n:032x}")).unwrap()
}

fn unit_id(n: u64) -> TranslationUnitId {
    TranslationUnitId::parse(&format!("{n:064x}")).unwrap()
}

fn init_ws(path: &Path) -> (SeriesId, SqliteApprovalRepository) {
    let meta = create_workspace(&SqliteWorkspaceRepository, path).unwrap();
    assert_eq!(meta.schema_version, 9);
    (meta.series.id, SqliteApprovalRepository::open(path))
}

fn make_evidence(
    source_kind: CandidateSourceKind,
    evidence_idx: u64,
    start: usize,
    quote: &str,
) -> CandidateEvidence {
    CandidateEvidence {
        source_kind,
        evidence_id: format!("ev-{evidence_idx}"),
        volume_id: vol_id(1),
        unit_id: unit_id(evidence_idx + 1),
        revision_id: None,
        chapter_anchor: "ch-01".to_owned(),
        scene_milestone: Some("vol-1-ch-1-s-1".to_owned()),
        canonical_path: "OEBPS/ch01.xhtml".to_owned(),
        block_id: [u8::try_from((evidence_idx % 250) + 1).unwrap(); 32],
        unit_start: start,
        unit_end: start + quote.len().max(1),
        epub_sha256: [0x11; 32],
        parser_version: "p02-v1".to_owned(),
        mapping_version: [0x22; 32],
        quote_utf8: quote.to_owned(),
        expected_source_text: Some(format!("前文 {quote} 後文")),
        rationale: "tự sinh kiểm thử".to_owned(),
    }
}

fn make_term_submission(
    series_id: &SeriesId,
    term: &str,
    meaning: Option<&str>,
    translation: &str,
    scope: LocalSkillScope,
    source_kind: CandidateSourceKind,
    idx: u64,
) -> CandidateProposalSubmission {
    CandidateProposalSubmission {
        series_id: series_id.clone(),
        category: CandidateCategory::Term,
        lookup_term: term.to_owned(),
        meaning_key: meaning.map(str::to_owned),
        entity_id: None,
        scope,
        proposed_title: term.to_owned(),
        choices: vec![
            CandidateChoiceOption {
                option_id: "opt-a".to_owned(),
                label: translation.to_owned(),
                translated_value: translation.to_owned(),
                rationale: "ưu tiên ngữ cảnh".to_owned(),
            },
            CandidateChoiceOption {
                option_id: "opt-b".to_owned(),
                label: format!("{translation} (biến thể)"),
                translated_value: format!("{translation} (biến thể)"),
                rationale: "phương án phụ".to_owned(),
            },
        ],
        selected_option_id: Some("opt-a".to_owned()),
        rationale: "đề xuất kiểm thử".to_owned(),
        evidence: make_evidence(source_kind, idx, 0, term),
        payload_template: None,
    }
}

fn active_entry_count(ws: &Path) -> i64 {
    let conn = Connection::open(ws.join("series.sqlite3")).unwrap();
    conn.query_row(
        "SELECT count(*) FROM p03_local_skill_entries WHERE active = 1",
        [],
        |r| r.get(0),
    )
    .unwrap()
}

fn history_count_for_op(ws: &Path, op: &OperationId) -> i64 {
    let conn = Connection::open(ws.join("series.sqlite3")).unwrap();
    conn.query_row(
        "SELECT count(*) FROM p03_local_skill_history WHERE operation_id = ?1",
        [op.as_str()],
        |r| r.get(0),
    )
    .unwrap()
}

fn intent_count(ws: &Path) -> i64 {
    let conn = Connection::open(ws.join("series.sqlite3")).unwrap();
    conn.query_row("SELECT count(*) FROM p03_approval_intents", [], |r| {
        r.get(0)
    })
    .unwrap()
}

fn current_gen(ws: &Path) -> GenerationId {
    let meta = SqliteWorkspaceRepository.open(ws).unwrap();
    meta.current_generation
}

// =============================================================================
// P03-TC08: Candidate Aggregation, Evidence Validation, Replay & Versioning
// =============================================================================

#[test]
fn tc08a_twenty_occurrences_across_four_sources_aggregate_into_one_candidate() {
    let fx = TempFixture::new("tc08a");
    let ws = fx.path().join("series-a");
    let (series_id, repo) = init_ws(&ws);

    let sources = [
        CandidateSourceKind::ContextPrep,
        CandidateSourceKind::Translation,
        CandidateSourceKind::Review,
        CandidateSourceKind::Research,
    ];
    let mut last_id = None;
    for i in 0..20_u64 {
        let src = sources[(i as usize) % sources.len()];
        let sub = make_term_submission(
            &series_id,
            "夏の切符",
            Some("vé câu lạc bộ đường sắt"),
            "Vé mùa hạ",
            LocalSkillScope::WholeSeries,
            src,
            i,
        );
        let out = repo.submit_candidate(sub).unwrap();
        assert!(!out.deduplicated_replay);
        if i == 0 {
            assert!(out.created_new_candidate);
        } else {
            assert!(!out.created_new_candidate);
        }
        last_id = Some(out.candidate.candidate_id);
    }

    let list = repo.list_candidates(&series_id).unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].candidate_id, last_id.unwrap());
    assert_eq!(list[0].occurrence_count(), 20);
    assert_eq!(list[0].status, CandidateStatus::Pending);
    assert_eq!(active_entry_count(&ws), 0);
}

#[test]
fn tc08b_distinct_meanings_and_unknown_meaning_stay_separate() {
    let fx = TempFixture::new("tc08b");
    let ws = fx.path().join("series-a");
    let (series_id, repo) = init_ws(&ws);

    let out1 = repo
        .submit_candidate(make_term_submission(
            &series_id,
            "駅",
            Some("ga tàu hỏa"),
            "Ga",
            LocalSkillScope::WholeSeries,
            CandidateSourceKind::Translation,
            1,
        ))
        .unwrap();
    let out2 = repo
        .submit_candidate(make_term_submission(
            &series_id,
            "駅",
            Some("trạm dừng thời gian"),
            "Trạm",
            LocalSkillScope::WholeSeries,
            CandidateSourceKind::Review,
            2,
        ))
        .unwrap();
    let out3 = repo
        .submit_candidate(make_term_submission(
            &series_id,
            "駅",
            Some("ga tàu hỏa"),
            "Ga",
            LocalSkillScope::Explicit("Tập 2".to_owned()),
            CandidateSourceKind::Research,
            3,
        ))
        .unwrap();
    let out4 = repo
        .submit_candidate(make_term_submission(
            &series_id,
            "駅",
            None,
            "Ga",
            LocalSkillScope::WholeSeries,
            CandidateSourceKind::ContextPrep,
            4,
        ))
        .unwrap();

    assert_ne!(out1.candidate.candidate_id, out2.candidate.candidate_id);
    assert_ne!(out1.candidate.candidate_id, out3.candidate.candidate_id);
    assert_ne!(out1.candidate.candidate_id, out4.candidate.candidate_id);
    assert_eq!(out4.candidate.status, CandidateStatus::NeedsClarification);
    assert_eq!(repo.list_candidates(&series_id).unwrap().len(), 4);
}

#[test]
fn tc08c_invalid_quote_or_range_rejected_and_active_set_unchanged() {
    let fx = TempFixture::new("tc08c");
    let ws = fx.path().join("series-a");
    let (series_id, repo) = init_ws(&ws);

    let mut bad_quote = make_term_submission(
        &series_id,
        "夏の切符",
        Some("vé tàu"),
        "Vé mùa hạ",
        LocalSkillScope::WholeSeries,
        CandidateSourceKind::Translation,
        1,
    );
    bad_quote.evidence.expected_source_text = Some("完全に別の本文".to_owned());
    assert!(matches!(
        repo.submit_candidate(bad_quote),
        Err(ApprovalServiceError::InvalidEvidence(_))
    ));

    let mut bad_range = make_term_submission(
        &series_id,
        "夏の切符",
        Some("vé tàu"),
        "Vé mùa hạ",
        LocalSkillScope::WholeSeries,
        CandidateSourceKind::Review,
        2,
    );
    bad_range.evidence.unit_start = 10;
    bad_range.evidence.unit_end = 10;
    assert!(matches!(
        repo.submit_candidate(bad_range),
        Err(ApprovalServiceError::InvalidEvidence(_))
    ));

    assert!(repo.list_candidates(&series_id).unwrap().is_empty());
    assert_eq!(active_entry_count(&ws), 0);
}

#[test]
fn tc08d_replay_dedup_and_choice_change_bumps_version_with_history() {
    let fx = TempFixture::new("tc08d");
    let ws = fx.path().join("series-a");
    let (series_id, repo) = init_ws(&ws);

    let sub = make_term_submission(
        &series_id,
        "雲駅",
        Some("ga Mây"),
        "Ga Mây",
        LocalSkillScope::WholeSeries,
        CandidateSourceKind::Translation,
        7,
    );
    let first = repo.submit_candidate(sub.clone()).unwrap();
    let replay = repo.submit_candidate(sub).unwrap();
    assert!(replay.deduplicated_replay);
    assert_eq!(replay.candidate.occurrence_count(), 1);
    assert_eq!(replay.candidate.version, 1);

    let updated = repo
        .update_candidate_choice(
            &series_id,
            &first.candidate.candidate_id,
            Some("opt-b".to_owned()),
            None,
            None,
            "đổi phương án dịch",
        )
        .unwrap();
    assert_eq!(updated.version, 2);
    assert_eq!(updated.selected_option_id.as_deref(), Some("opt-b"));
    assert_eq!(updated.version_history.len(), 2);
    assert_eq!(updated.version_history[0].version, 1);
    assert_eq!(
        updated.version_history[0].selected_option_id.as_deref(),
        Some("opt-a")
    );
    assert_eq!(updated.version_history[1].version, 2);
    assert_eq!(
        updated.version_history[1].selected_option_id.as_deref(),
        Some("opt-b")
    );
}

// =============================================================================
// P03-TC09: Atomic Batch Preflight, Stale Detection & Durable Intents
// =============================================================================

#[test]
fn tc09a_and_c_batch_of_ten_with_one_stale_rejects_all_then_revised_nine_succeed_without_eleventh()
{
    let fx = TempFixture::new("tc09a");
    let ws = fx.path().join("series-a");
    let (series_id, repo) = init_ws(&ws);

    let mut cands = Vec::new();
    for i in 0..10_u64 {
        let out = repo
            .submit_candidate(make_term_submission(
                &series_id,
                &format!("用語{i}"),
                Some(&format!("nghĩa {i}")),
                &format!("Thuật ngữ {i}"),
                LocalSkillScope::WholeSeries,
                CandidateSourceKind::Translation,
                100 + i,
            ))
            .unwrap();
        cands.push(out.candidate);
    }

    // Mutate item #4 so its version becomes 2 (stale relative to user's selection v1).
    let mutated = repo
        .update_candidate_choice(
            &series_id,
            &cands[4].candidate_id,
            Some("opt-b".to_owned()),
            None,
            None,
            "sửa đổi sau khi lập danh sách",
        )
        .unwrap();
    assert_eq!(mutated.version, 2);

    // Item #11 arrives after user built selection list.
    let eleventh = repo
        .submit_candidate(make_term_submission(
            &series_id,
            "新用語11",
            Some("nghĩa 11"),
            "Thuật ngữ 11",
            LocalSkillScope::WholeSeries,
            CandidateSourceKind::Review,
            200,
        ))
        .unwrap()
        .candidate;

    let items_10: Vec<ApprovalSelectionItem> = cands
        .iter()
        .map(|c| ApprovalSelectionItem {
            candidate_id: c.candidate_id.clone(),
            expected_version: 1,
            chosen_option_id: "opt-a".to_owned(),
            scope: c.scope.clone(),
            target_entry_id: None,
        })
        .collect();

    let rejected = repo
        .confirm_approval_batch(
            ApprovalBatchRequest {
                series_id: series_id.clone(),
                operation_id: op_id(9001),
                expected_parent_generation: current_gen(&ws),
                result_generation: gen_id(1),
                target_relative_path: "Skills/SKILL.md".to_owned(),
                expected_base_file_sha256: None,
                approved_by: "reviewer".to_owned(),
                items: items_10.clone(),
            },
            &[],
            &[],
        )
        .unwrap();
    assert_eq!(rejected.kind, ApprovalOutcomeKind::Rejected);
    assert!(rejected.intent.is_none());
    assert!(rejected.issues.iter().any(|iss| matches!(
        iss.code,
        ApprovalPreflightIssueCode::StaleCandidateVersion {
            expected: 1,
            actual: 2
        }
    )));
    assert_eq!(intent_count(&ws), 0);
    assert_eq!(active_entry_count(&ws), 0);
    assert!(!ws.join("Skills/SKILL.md").exists());

    // User explicitly drops stale item #4 and re-confirms exact 9 items.
    let items_9: Vec<ApprovalSelectionItem> = items_10
        .into_iter()
        .filter(|it| it.candidate_id != cands[4].candidate_id)
        .collect();
    assert_eq!(items_9.len(), 9);

    let confirmed = repo
        .confirm_approval_batch(
            ApprovalBatchRequest {
                series_id: series_id.clone(),
                operation_id: op_id(9002),
                expected_parent_generation: current_gen(&ws),
                result_generation: gen_id(2),
                target_relative_path: "Skills/SKILL.md".to_owned(),
                expected_base_file_sha256: None,
                approved_by: "reviewer".to_owned(),
                items: items_9,
            },
            &[],
            &[],
        )
        .unwrap();
    assert_eq!(confirmed.kind, ApprovalOutcomeKind::PendingSkillSync);
    let intent = confirmed.intent.unwrap();
    assert_eq!(intent.items.len(), 9);
    assert_eq!(intent.status, ApprovalIntentStatus::PendingSync);
    // Active set MUST still be 0 before publication!
    assert_eq!(active_entry_count(&ws), 0);
    assert!(
        !intent
            .items
            .iter()
            .any(|i| i.candidate_id == eleventh.candidate_id)
    );
    assert_eq!(
        repo.get_candidate(&series_id, &eleventh.candidate_id)
            .unwrap()
            .unwrap()
            .status,
        CandidateStatus::Pending
    );
}

#[test]
fn tc09b_duplicate_and_intrabatch_conflicts_rejected() {
    let fx = TempFixture::new("tc09b");
    let ws = fx.path().join("series-a");
    let (series_id, repo) = init_ws(&ws);

    let c1 = repo
        .submit_candidate(make_term_submission(
            &series_id,
            "切符",
            Some("vé"),
            "Vé",
            LocalSkillScope::WholeSeries,
            CandidateSourceKind::Translation,
            1,
        ))
        .unwrap()
        .candidate;
    let c2 = repo
        .submit_candidate(make_term_submission(
            &series_id,
            "切符",
            Some("thẻ"),
            "Thẻ",
            LocalSkillScope::WholeSeries,
            CandidateSourceKind::Review,
            2,
        ))
        .unwrap()
        .candidate;

    // Duplicate selection
    let dup = repo
        .confirm_approval_batch(
            ApprovalBatchRequest {
                series_id: series_id.clone(),
                operation_id: op_id(9101),
                expected_parent_generation: current_gen(&ws),
                result_generation: gen_id(1),
                target_relative_path: "Skills/SKILL.md".to_owned(),
                expected_base_file_sha256: None,
                approved_by: "owner".to_owned(),
                items: vec![
                    ApprovalSelectionItem {
                        candidate_id: c1.candidate_id.clone(),
                        expected_version: 1,
                        chosen_option_id: "opt-a".to_owned(),
                        scope: c1.scope.clone(),
                        target_entry_id: None,
                    },
                    ApprovalSelectionItem {
                        candidate_id: c1.candidate_id.clone(),
                        expected_version: 1,
                        chosen_option_id: "opt-a".to_owned(),
                        scope: c1.scope.clone(),
                        target_entry_id: None,
                    },
                ],
            },
            &[],
            &[],
        )
        .unwrap();
    assert_eq!(dup.kind, ApprovalOutcomeKind::Rejected);
    assert!(
        dup.issues
            .iter()
            .any(|i| matches!(i.code, ApprovalPreflightIssueCode::DuplicateCandidateId))
    );

    // Intra-batch conflict on same term/scope with different translated values
    let conflict = repo
        .confirm_approval_batch(
            ApprovalBatchRequest {
                series_id: series_id.clone(),
                operation_id: op_id(9102),
                expected_parent_generation: current_gen(&ws),
                result_generation: gen_id(2),
                target_relative_path: "Skills/SKILL.md".to_owned(),
                expected_base_file_sha256: None,
                approved_by: "owner".to_owned(),
                items: vec![
                    ApprovalSelectionItem {
                        candidate_id: c1.candidate_id.clone(),
                        expected_version: 1,
                        chosen_option_id: "opt-a".to_owned(),
                        scope: c1.scope.clone(),
                        target_entry_id: None,
                    },
                    ApprovalSelectionItem {
                        candidate_id: c2.candidate_id.clone(),
                        expected_version: 1,
                        chosen_option_id: "opt-a".to_owned(),
                        scope: c2.scope.clone(),
                        target_entry_id: None,
                    },
                ],
            },
            &[],
            &[],
        )
        .unwrap();
    assert_eq!(conflict.kind, ApprovalOutcomeKind::Rejected);
    assert!(conflict.issues.iter().any(|i| matches!(
        i.code,
        ApprovalPreflightIssueCode::IntraBatchConflict { .. }
    )));
    assert_eq!(intent_count(&ws), 0);

    // Active rule conflict: seed an active entry `切符 -> Vé ga` then propose `切符 -> Vé`
    let skill_dir = ws.join("Skills");
    fs::create_dir_all(&skill_dir).unwrap();
    let seed_md = r#"<!-- skill-format: 1 -->
# Sân ga
## Thuật ngữ và danh hiệu
### 切符
- ID: term-active-1
- Nguyên ngữ: 切符
- Cách dịch: Vé ga
- Nghĩa/định danh: vé tàu
- Phạm vi: Toàn bộ bộ truyện
"#;
    let seed_path = skill_dir.join("SKILL.md");
    fs::write(&seed_path, seed_md).unwrap();
    let seed_sha = sha256_bytes(seed_md.as_bytes());
    let sync_out = repo
        .sync_external_local_skill(
            &series_id,
            "Skills/SKILL.md",
            op_id(9103),
            current_gen(&ws),
            gen_id(3),
            "owner",
        )
        .unwrap();
    assert!(sync_out.applied);
    let active_conflict = repo
        .confirm_approval_batch(
            ApprovalBatchRequest {
                series_id: series_id.clone(),
                operation_id: op_id(9104),
                expected_parent_generation: current_gen(&ws),
                result_generation: gen_id(4),
                target_relative_path: "Skills/SKILL.md".to_owned(),
                expected_base_file_sha256: Some(seed_sha),
                approved_by: "owner".to_owned(),
                items: vec![ApprovalSelectionItem {
                    candidate_id: c1.candidate_id.clone(),
                    expected_version: 1,
                    chosen_option_id: "opt-a".to_owned(),
                    scope: c1.scope.clone(),
                    target_entry_id: None,
                }],
            },
            &[],
            &[],
        )
        .unwrap();
    assert_eq!(active_conflict.kind, ApprovalOutcomeKind::Rejected);
    assert!(active_conflict.issues.iter().any(|i| matches!(
        i.code,
        ApprovalPreflightIssueCode::ActiveRuleConflict { .. }
    )));
    assert_eq!(intent_count(&ws), 0);
}

#[test]
fn tc09d_exact_replay_returns_same_intent_and_payload_mismatch_rejected() {
    let fx = TempFixture::new("tc09d");
    let ws = fx.path().join("series-a");
    let (series_id, repo) = init_ws(&ws);

    let c1 = repo
        .submit_candidate(make_term_submission(
            &series_id,
            "駅長",
            Some("trưởng ga"),
            "Trưởng ga",
            LocalSkillScope::WholeSeries,
            CandidateSourceKind::Research,
            1,
        ))
        .unwrap()
        .candidate;

    let req = ApprovalBatchRequest {
        series_id: series_id.clone(),
        operation_id: op_id(9201),
        expected_parent_generation: current_gen(&ws),
        result_generation: gen_id(1),
        target_relative_path: "Skills/SKILL.md".to_owned(),
        expected_base_file_sha256: None,
        approved_by: "owner".to_owned(),
        items: vec![ApprovalSelectionItem {
            candidate_id: c1.candidate_id.clone(),
            expected_version: 1,
            chosen_option_id: "opt-a".to_owned(),
            scope: c1.scope.clone(),
            target_entry_id: None,
        }],
    };
    let first = repo.confirm_approval_batch(req.clone(), &[], &[]).unwrap();
    assert_eq!(first.kind, ApprovalOutcomeKind::PendingSkillSync);
    assert!(!first.replayed);

    let replay = repo.confirm_approval_batch(req.clone(), &[], &[]).unwrap();
    assert!(replay.replayed);
    assert_eq!(
        replay.intent.unwrap().target_file_sha256,
        first.intent.unwrap().target_file_sha256
    );
    assert_eq!(intent_count(&ws), 1);

    let mut tampered = req;
    tampered.items[0].chosen_option_id = "opt-b".to_owned();
    assert!(matches!(
        repo.confirm_approval_batch(tampered, &[], &[]),
        Err(ApprovalServiceError::OperationIdPayloadMismatch(_))
    ));
}

// =============================================================================
// P03-TC10: Publication, External Edits, Race, Fault Recovery & Drift
// =============================================================================

#[test]
fn tc10a_external_local_skill_edit_updates_version_adds_entry_and_flags_ambiguous_ids() {
    let fx = TempFixture::new("tc10a");
    let ws = fx.path().join("series-a");
    let (series_id, repo) = init_ws(&ws);

    let skill_dir = ws.join("Skills");
    fs::create_dir_all(&skill_dir).unwrap();
    let skill_path = skill_dir.join("SKILL.md");

    let initial_doc = ConfirmedLocalSkillDocument {
        format_version: 1,
        series_title: "Sân ga".to_owned(),
        entries: vec![LocalSkillEntry {
            id: ScopeIdentifier::parse("term-01").unwrap(),
            version: 1,
            section: LocalSkillSectionKind::TermsAndTitles,
            title: "Vé mùa hạ".to_owned(),
            scope: LocalSkillScope::WholeSeries,
            payload: LocalSkillPayload::Term {
                source_term: "夏の切符".to_owned(),
                translation: "Vé mùa hạ".to_owned(),
                meaning: "vé câu lạc bộ".to_owned(),
                reading: None,
            },
            notes: None,
            source_line: 1,
        }],
    };
    fs::write(&skill_path, render_local_skill_markdown(&initial_doc)).unwrap();
    let out = repo
        .sync_external_local_skill(
            &series_id,
            "Skills/SKILL.md",
            op_id(10001),
            current_gen(&ws),
            gen_id(1),
            "owner",
        )
        .unwrap();
    assert!(out.applied);
    assert_eq!(out.diff.added_entries.len(), 1);
    assert_eq!(active_entry_count(&ws), 1);

    // Edit existing term-01 AND add a new clear entry.
    let edited_md = r#"<!-- skill-format: 1 -->
# Sân ga

## Thuật ngữ và danh hiệu

### Vé mùa hạ
- ID: term-01
- Nguyên ngữ: 夏の切符
- Cách dịch: Tấm vé mùa hạ
- Nghĩa/định danh: vé câu lạc bộ
- Phạm vi: Toàn bộ bộ truyện

### Ga Mây
- Nguyên ngữ: 雲駅
- Cách dịch: Ga Mây
- Nghĩa/định danh: nhà ga trên đồi
- Phạm vi: Toàn bộ bộ truyện
"#;
    fs::write(&skill_path, edited_md).unwrap();
    let out2 = repo
        .sync_external_local_skill(
            &series_id,
            "Skills/SKILL.md",
            op_id(10002),
            current_gen(&ws),
            gen_id(2),
            "owner",
        )
        .unwrap();
    assert!(out2.applied);
    assert_eq!(out2.diff.updated_entries.len(), 1);
    assert_eq!(out2.diff.updated_entries[0].0.version, 2);
    assert_eq!(out2.diff.added_entries.len(), 1);
    assert_eq!(active_entry_count(&ws), 2);

    // Duplicate IDs MUST be held for clarification without mutating DB active set.
    let dup_id_md = r#"<!-- skill-format: 1 -->
# Sân ga

## Thuật ngữ và danh hiệu

### Mục 1
- ID: term-01
- Nguyên ngữ: A
- Cách dịch: A1
- Nghĩa/định danh: m1

### Mục 2
- ID: term-01
- Nguyên ngữ: B
- Cách dịch: B1
- Nghĩa/định danh: m2
"#;
    fs::write(&skill_path, dup_id_md).unwrap();
    let out3 = repo
        .sync_external_local_skill(
            &series_id,
            "Skills/SKILL.md",
            op_id(10003),
            current_gen(&ws),
            gen_id(3),
            "owner",
        )
        .unwrap();
    assert!(!out3.applied);
    assert!(!out3.diff.clarification_items.is_empty());
    assert_eq!(active_entry_count(&ws), 2);
}

#[test]
fn tc10b_concurrent_external_writer_disjoint_merges_and_overlapping_conflicts_preserving_bytes() {
    let fx = TempFixture::new("tc10b");
    let ws = fx.path().join("series-a");
    let (series_id, repo) = init_ws(&ws);

    fs::create_dir_all(ws.join("Skills")).unwrap();
    let skill_path = ws.join("Skills/SKILL.md");
    let base_doc = ConfirmedLocalSkillDocument {
        format_version: 1,
        series_title: "Sân ga".to_owned(),
        entries: vec![LocalSkillEntry {
            id: ScopeIdentifier::parse("style-01").unwrap(),
            version: 1,
            section: LocalSkillSectionKind::Style,
            title: "Lời kể".to_owned(),
            scope: LocalSkillScope::WholeSeries,
            payload: LocalSkillPayload::Style {
                rule: "Câu ngắn.".to_owned(),
            },
            notes: None,
            source_line: 1,
        }],
    };
    let base_bytes = render_local_skill_markdown(&base_doc).into_bytes();
    fs::write(&skill_path, &base_bytes).unwrap();
    let base_sha = sha256_bytes(&base_bytes);

    // CP05-B01: Seed `style-01` into DB at v1 first so we verify disjoint external edit updates DB to v2!
    let seed_sync = repo
        .sync_external_local_skill(
            &series_id,
            "Skills/SKILL.md",
            op_id(10100),
            current_gen(&ws),
            gen_id(100),
            "owner",
        )
        .unwrap();
    assert!(seed_sync.applied);
    assert_eq!(active_entry_count(&ws), 1);

    let c1 = repo
        .submit_candidate(make_term_submission(
            &series_id,
            "切符",
            Some("vé tàu"),
            "Vé tàu",
            LocalSkillScope::WholeSeries,
            CandidateSourceKind::Translation,
            1,
        ))
        .unwrap()
        .candidate;

    let confirmed = repo
        .confirm_approval_batch(
            ApprovalBatchRequest {
                series_id: series_id.clone(),
                operation_id: op_id(10101),
                expected_parent_generation: current_gen(&ws),
                result_generation: gen_id(1),
                target_relative_path: "Skills/SKILL.md".to_owned(),
                expected_base_file_sha256: Some(base_sha),
                approved_by: "owner".to_owned(),
                items: vec![ApprovalSelectionItem {
                    candidate_id: c1.candidate_id.clone(),
                    expected_version: 1,
                    chosen_option_id: "opt-a".to_owned(),
                    scope: c1.scope.clone(),
                    target_entry_id: Some(ScopeIdentifier::parse("term-new").unwrap()),
                }],
            },
            &[],
            &[],
        )
        .unwrap();
    assert_eq!(confirmed.kind, ApprovalOutcomeKind::PendingSkillSync);

    // External writer modifies DISJOINT entry `style-01` RIGHT BEFORE replace!
    let disjoint_doc = ConfirmedLocalSkillDocument {
        format_version: 1,
        series_title: "Sân ga".to_owned(),
        entries: vec![LocalSkillEntry {
            id: ScopeIdentifier::parse("style-01").unwrap(),
            version: 1,
            section: LocalSkillSectionKind::Style,
            title: "Lời kể".to_owned(),
            scope: LocalSkillScope::WholeSeries,
            payload: LocalSkillPayload::Style {
                rule: "Câu ngắn, giọng kể ấm áp.".to_owned(),
            },
            notes: None,
            source_line: 1,
        }],
    };
    let disjoint_bytes = render_local_skill_markdown(&disjoint_doc).into_bytes();
    let skill_path_clone = skill_path.clone();
    let mut race_fired = false;
    let mut before_replace = |_: &_| {
        if !race_fired {
            race_fired = true;
            fs::write(&skill_path_clone, &disjoint_bytes).unwrap();
        }
        Ok(())
    };
    let outcome = repo
        .publish_skill_intent(
            &op_id(10101),
            &[],
            &[],
            SkillPublishHooks {
                before_replace_file: Some(&mut before_replace),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(outcome.kind, ApprovalOutcomeKind::Activated);
    assert!(
        outcome
            .preserved_external_entry_ids
            .contains(&ScopeIdentifier::parse("style-01").unwrap())
    );
    let final_text = fs::read_to_string(&skill_path).unwrap();
    assert!(final_text.contains("giọng kể ấm áp"));
    assert!(final_text.contains("Vé tàu"));

    // CP05-B01: Verify DB reconciled disjoint external edit on `style-01` to version 2!
    {
        let conn = Connection::open(ws.join("series.sqlite3")).unwrap();
        let (ver, payload_enc): (i64, String) = conn
            .query_row(
                "SELECT version, payload_encoded FROM p03_local_skill_entries WHERE series_id = ?1 AND entry_id = 'style-01'",
                [series_id.as_str()],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(ver, 2);
        assert!(payload_enc.contains("giọng kể ấm áp"));
    }

    // Now test OVERLAPPING external edit on the exact target entry ID -> preserve disk bytes!
    let c2 = repo
        .submit_candidate(make_term_submission(
            &series_id,
            "切符",
            Some("vé tàu đặc biệt"),
            "Vé đặc biệt",
            LocalSkillScope::WholeSeries,
            CandidateSourceKind::Review,
            2,
        ))
        .unwrap()
        .candidate;
    let disk_now = fs::read(&skill_path).unwrap();
    let disk_now_sha = sha256_bytes(&disk_now);
    repo.confirm_approval_batch(
        ApprovalBatchRequest {
            series_id: series_id.clone(),
            operation_id: op_id(10102),
            expected_parent_generation: current_gen(&ws),
            result_generation: gen_id(2),
            target_relative_path: "Skills/SKILL.md".to_owned(),
            expected_base_file_sha256: Some(disk_now_sha),
            approved_by: "owner".to_owned(),
            items: vec![ApprovalSelectionItem {
                candidate_id: c2.candidate_id.clone(),
                expected_version: 1,
                chosen_option_id: "opt-a".to_owned(),
                scope: c2.scope.clone(),
                target_entry_id: Some(ScopeIdentifier::parse("term-new").unwrap()),
            }],
        },
        &[],
        &[],
    )
    .unwrap();

    let overlap_md = r#"<!-- skill-format: 1 -->
# Sân ga

## Thuật ngữ và danh hiệu

### 切符
- ID: term-new
- Nguyên ngữ: 切符
- Cách dịch: Tấm vé tay ngoài
- Nghĩa/định danh: vé tàu
- Phạm vi: Toàn bộ bộ truyện
"#;
    fs::write(&skill_path, overlap_md).unwrap();
    let conflict = repo
        .publish_skill_intent(&op_id(10102), &[], &[], SkillPublishHooks::default())
        .unwrap();
    assert_eq!(conflict.kind, ApprovalOutcomeKind::ConflictNeedsReview);
    assert!(
        conflict
            .overlapping_entry_ids
            .contains(&ScopeIdentifier::parse("term-new").unwrap())
    );
    // Exact external disk bytes preserved untouched!
    assert_eq!(fs::read_to_string(&skill_path).unwrap(), overlap_md);
    // Full backup recorded!
    assert!(conflict.intent.backup_relative_path.is_some());
    assert!(conflict.intent.backup_sha256.is_some());
}

#[test]
fn tc10c_d_e_crash_recovery_reconciles_pending_intents_exactly_once() {
    let fx = TempFixture::new("tc10cde");
    let ws = fx.path().join("series-a");
    let (series_id, repo) = init_ws(&ws);

    let c1 = repo
        .submit_candidate(make_term_submission(
            &series_id,
            "雲駅",
            Some("ga trên đồi"),
            "Ga Mây",
            LocalSkillScope::WholeSeries,
            CandidateSourceKind::Translation,
            1,
        ))
        .unwrap()
        .candidate;

    let op = op_id(10201);
    repo.confirm_approval_batch(
        ApprovalBatchRequest {
            series_id: series_id.clone(),
            operation_id: op.clone(),
            expected_parent_generation: current_gen(&ws),
            result_generation: gen_id(1),
            target_relative_path: "Skills/SKILL.md".to_owned(),
            expected_base_file_sha256: None,
            approved_by: "owner".to_owned(),
            items: vec![ApprovalSelectionItem {
                candidate_id: c1.candidate_id.clone(),
                expected_version: 1,
                chosen_option_id: "opt-a".to_owned(),
                scope: c1.scope.clone(),
                target_entry_id: None,
            }],
        },
        &[],
        &[],
    )
    .unwrap();

    // TC10e: Interrupted after intent save, before file write.
    let mut crash_before_file = |_: &_| {
        Err(ApprovalServiceError::Interrupted(
            "crash before file".to_owned(),
        ))
    };
    let err1 = repo
        .publish_skill_intent(
            &op,
            &[],
            &[],
            SkillPublishHooks {
                after_intent_before_file: Some(&mut crash_before_file),
                ..Default::default()
            },
        )
        .unwrap_err();
    assert!(matches!(err1, ApprovalServiceError::Interrupted(_)));
    assert_eq!(active_entry_count(&ws), 0);
    assert!(!ws.join("Skills/SKILL.md").exists());

    // TC10d part 1: Interrupted after file replace, before DB activation.
    let mut crash_before_act = |_: &_| {
        Err(ApprovalServiceError::Interrupted(
            "crash before activation".to_owned(),
        ))
    };
    let err2 = repo
        .publish_skill_intent(
            &op,
            &[],
            &[],
            SkillPublishHooks {
                after_file_before_activation: Some(&mut crash_before_act),
                ..Default::default()
            },
        )
        .unwrap_err();
    assert!(matches!(err2, ApprovalServiceError::Interrupted(_)));
    // File EXISTS with verified content, but DB is NOT activated yet!
    assert!(ws.join("Skills/SKILL.md").exists());
    assert_eq!(active_entry_count(&ws), 0);
    assert_eq!(
        repo.get_approval_intent(&op).unwrap().unwrap().status,
        ApprovalIntentStatus::PendingSync
    );

    // Reopen & reconcile -> activates EXACTLY once without rewriting file!
    let reopened = SqliteApprovalRepository::open(&ws);
    let reconciled = reopened
        .reconcile_pending_skill_intents(&series_id, &[], &[])
        .unwrap();
    assert_eq!(reconciled.len(), 1);
    assert_eq!(reconciled[0].kind, ApprovalOutcomeKind::Activated);
    assert_eq!(active_entry_count(&ws), 1);
    assert_eq!(history_count_for_op(&ws, &op), 1);

    // Replay / duplicate watcher event -> returns Activated replay, still ONLY 1 activation!
    let replay = reopened
        .publish_skill_intent(&op, &[], &[], SkillPublishHooks::default())
        .unwrap();
    assert_eq!(replay.kind, ApprovalOutcomeKind::Activated);
    assert!(replay.replayed);
    assert_eq!(history_count_for_op(&ws, &op), 1);

    // TC10d part 2: Interrupted after DB activation, before ACK returns -> replay reports Activated without duplicating history!
    let mut crash_after_act = |_: &_| {
        Err(ApprovalServiceError::Interrupted(
            "crash after activation".to_owned(),
        ))
    };
    let err3 = reopened.publish_skill_intent(
        &op,
        &[],
        &[],
        SkillPublishHooks {
            after_activation_before_ack: Some(&mut crash_after_act),
            ..Default::default()
        },
    );
    // Because intent is already Activated on entry, early replay guard returns Ok(Activated) without invoking hook again.
    assert!(
        err3.as_ref()
            .is_ok_and(|o| o.kind == ApprovalOutcomeKind::Activated && o.replayed)
    );
    assert_eq!(history_count_for_op(&ws, &op), 1);

    // Also test a real first-time activation that interrupts inside `after_activation_before_ack`:
    let c_ack = repo
        .submit_candidate(make_term_submission(
            &series_id,
            "発車",
            Some("khởi hành"),
            "Khởi hành",
            LocalSkillScope::WholeSeries,
            CandidateSourceKind::Translation,
            55,
        ))
        .unwrap()
        .candidate;
    let ack_base = fs::read(ws.join("Skills/SKILL.md")).unwrap();
    let op_ack = op_id(10203);
    repo.confirm_approval_batch(
        ApprovalBatchRequest {
            series_id: series_id.clone(),
            operation_id: op_ack.clone(),
            expected_parent_generation: current_gen(&ws),
            result_generation: gen_id(3),
            target_relative_path: "Skills/SKILL.md".to_owned(),
            expected_base_file_sha256: Some(sha256_bytes(&ack_base)),
            approved_by: "owner".to_owned(),
            items: vec![ApprovalSelectionItem {
                candidate_id: c_ack.candidate_id.clone(),
                expected_version: 1,
                chosen_option_id: "opt-a".to_owned(),
                scope: c_ack.scope.clone(),
                target_entry_id: None,
            }],
        },
        &[],
        &[],
    )
    .unwrap();
    let err_ack = repo
        .publish_skill_intent(
            &op_ack,
            &[],
            &[],
            SkillPublishHooks {
                after_activation_before_ack: Some(&mut crash_after_act),
                ..Default::default()
            },
        )
        .unwrap_err();
    assert!(matches!(err_ack, ApprovalServiceError::Interrupted(_)));
    assert_eq!(active_entry_count(&ws), 2);
    assert_eq!(history_count_for_op(&ws, &op_ack), 1);
    let replay_ack = reopened
        .publish_skill_intent(&op_ack, &[], &[], SkillPublishHooks::default())
        .unwrap();
    assert_eq!(replay_ack.kind, ApprovalOutcomeKind::Activated);
    assert!(replay_ack.replayed);
    assert_eq!(history_count_for_op(&ws, &op_ack), 1);

    // TC10e drift variant: candidate version changes between intent save and publish -> ConflictNeedsReview!
    let c2 = repo
        .submit_candidate(make_term_submission(
            &series_id,
            "駅員",
            Some("nhân viên ga"),
            "Nhân viên ga",
            LocalSkillScope::WholeSeries,
            CandidateSourceKind::Review,
            2,
        ))
        .unwrap()
        .candidate;
    let base_bytes = fs::read(ws.join("Skills/SKILL.md")).unwrap();
    let base_sha = sha256_bytes(&base_bytes);
    let op2 = op_id(10202);
    repo.confirm_approval_batch(
        ApprovalBatchRequest {
            series_id: series_id.clone(),
            operation_id: op2.clone(),
            expected_parent_generation: current_gen(&ws),
            result_generation: gen_id(4),
            target_relative_path: "Skills/SKILL.md".to_owned(),
            expected_base_file_sha256: Some(base_sha),
            approved_by: "owner".to_owned(),
            items: vec![ApprovalSelectionItem {
                candidate_id: c2.candidate_id.clone(),
                expected_version: 1,
                chosen_option_id: "opt-a".to_owned(),
                scope: c2.scope.clone(),
                target_entry_id: None,
            }],
        },
        &[],
        &[],
    )
    .unwrap();
    repo.update_candidate_choice(
        &series_id,
        &c2.candidate_id,
        Some("opt-b".to_owned()),
        None,
        None,
        "đổi phiên bản trước khi kích hoạt",
    )
    .unwrap();
    let drift_out = repo
        .publish_skill_intent(&op2, &[], &[], SkillPublishHooks::default())
        .unwrap();
    assert_eq!(drift_out.kind, ApprovalOutcomeKind::ConflictNeedsReview);
    assert_eq!(active_entry_count(&ws), 2);
    // CP05-B01: Disk file MUST remain byte-identical to `base_bytes` when candidate drifted!
    assert_eq!(fs::read(ws.join("Skills/SKILL.md")).unwrap(), base_bytes);
}

#[test]
fn tc10f_shared_source_drift_detected_by_hash_only_for_enabled_series() {
    let fx = TempFixture::new("tc10f");
    let shared_dir = fx.path().join("shared-lib");
    fs::create_dir_all(&shared_dir).unwrap();
    let shared_file = shared_dir.join("guidelines.md");
    fs::write(&shared_file, "# Hướng dẫn\n- Giữ Senpai.\n").unwrap();

    let reg = FileSharedLibraryRegistry::open(fx.path().join("registry.txt"));
    let registered = reg.register_path(&shared_file, &[]).unwrap();
    let pinned_sha = registered.files[0].content_sha256;

    // Series A enables the shared source.
    let ws_a = fx.path().join("series-a");
    let (sid_a, approval_a) = init_ws(&ws_a);
    let skill_a = SqliteSeriesSkillRepository::open(&ws_a).unwrap();
    skill_a
        .save_shared_selection(
            &SeriesSharedSelection {
                series_id: sid_a.clone(),
                source_id: registered.source_id.clone(),
                canonical_path: shared_file.clone(),
                role: SharedContentRole::Guideline,
                stages: vec![SkillStage::Translation],
                enabled: true,
                pinned_sha256: pinned_sha,
                config_version: registered.config_version,
            },
            op_id(10301),
            current_gen(&ws_a),
            gen_id(1),
        )
        .unwrap();

    // Series B registers the same source but keeps it DISABLED.
    let ws_b = fx.path().join("series-b");
    let (sid_b, approval_b) = init_ws(&ws_b);
    let skill_b = SqliteSeriesSkillRepository::open(&ws_b).unwrap();
    skill_b
        .save_shared_selection(
            &SeriesSharedSelection {
                series_id: sid_b.clone(),
                source_id: registered.source_id.clone(),
                canonical_path: shared_file.clone(),
                role: SharedContentRole::Guideline,
                stages: vec![SkillStage::Translation],
                enabled: false,
                pinned_sha256: pinned_sha,
                config_version: registered.config_version,
            },
            op_id(10302),
            current_gen(&ws_b),
            gen_id(1),
        )
        .unwrap();

    // Before edit: no drift anywhere.
    assert!(
        approval_a
            .check_shared_source_drift(&sid_a)
            .unwrap()
            .is_empty()
    );
    assert!(
        approval_b
            .check_shared_source_drift(&sid_b)
            .unwrap()
            .is_empty()
    );

    // Edit shared file externally without emitting any watcher event.
    fs::write(
        &shared_file,
        "# Hướng dẫn v2\n- Giữ Senpai trong hội thoại.\n",
    )
    .unwrap();

    // Series A detects drift strictly via SHA-256; Series B (disabled) sees none!
    let drift_a = approval_a.check_shared_source_drift(&sid_a).unwrap();
    assert_eq!(drift_a.len(), 1);
    assert_eq!(drift_a[0].source_id, registered.source_id);
    assert_ne!(drift_a[0].actual_sha256, Some(pinned_sha));
    assert!(
        approval_b
            .check_shared_source_drift(&sid_b)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn tc10g_cross_series_and_shared_library_targets_rejected_while_series_a_publishes_once() {
    let fx = TempFixture::new("tc10g");
    let shared_dir = fx.path().join("shared-lib");
    fs::create_dir_all(&shared_dir).unwrap();
    let shared_file = shared_dir.join("common.md");
    fs::write(&shared_file, "# Thư viện chung\n").unwrap();
    let shared_hash_before = sha256_bytes(&fs::read(&shared_file).unwrap());

    let ws_a = fx.path().join("series-a");
    let ws_b = fx.path().join("series-b");
    let (sid_a, repo_a) = init_ws(&ws_a);
    let (_sid_b, _repo_b) = init_ws(&ws_b);

    let b_skill = ws_b.join("Skills/SKILL.md");
    fs::create_dir_all(b_skill.parent().unwrap()).unwrap();
    fs::write(&b_skill, "<!-- skill-format: 1 -->\n# Series B\n").unwrap();
    let b_hash_before = sha256_bytes(&fs::read(&b_skill).unwrap());

    let c1 = repo_a
        .submit_candidate(make_term_submission(
            &sid_a,
            "切符",
            Some("vé tàu"),
            "Vé tàu",
            LocalSkillScope::WholeSeries,
            CandidateSourceKind::Translation,
            1,
        ))
        .unwrap()
        .candidate;

    // Target = shared library -> REJECTED.
    let bad_shared = repo_a
        .confirm_approval_batch(
            ApprovalBatchRequest {
                series_id: sid_a.clone(),
                operation_id: op_id(10401),
                expected_parent_generation: current_gen(&ws_a),
                result_generation: gen_id(1),
                target_relative_path: shared_file.to_string_lossy().into_owned(),
                expected_base_file_sha256: None,
                approved_by: "owner".to_owned(),
                items: vec![ApprovalSelectionItem {
                    candidate_id: c1.candidate_id.clone(),
                    expected_version: 1,
                    chosen_option_id: "opt-a".to_owned(),
                    scope: c1.scope.clone(),
                    target_entry_id: None,
                }],
            },
            std::slice::from_ref(&shared_dir),
            std::slice::from_ref(&ws_b),
        )
        .unwrap();
    assert_eq!(bad_shared.kind, ApprovalOutcomeKind::Rejected);
    assert!(
        bad_shared
            .issues
            .iter()
            .any(|i| matches!(i.code, ApprovalPreflightIssueCode::TargetIsSharedLibrary))
    );

    // Target = Series B's Skill file -> REJECTED.
    let bad_other = repo_a
        .confirm_approval_batch(
            ApprovalBatchRequest {
                series_id: sid_a.clone(),
                operation_id: op_id(10402),
                expected_parent_generation: current_gen(&ws_a),
                result_generation: gen_id(2),
                target_relative_path: b_skill.to_string_lossy().into_owned(),
                expected_base_file_sha256: None,
                approved_by: "owner".to_owned(),
                items: vec![ApprovalSelectionItem {
                    candidate_id: c1.candidate_id.clone(),
                    expected_version: 1,
                    chosen_option_id: "opt-a".to_owned(),
                    scope: c1.scope.clone(),
                    target_entry_id: None,
                }],
            },
            std::slice::from_ref(&shared_dir),
            std::slice::from_ref(&ws_b),
        )
        .unwrap();
    assert_eq!(bad_other.kind, ApprovalOutcomeKind::Rejected);
    assert!(bad_other.issues.iter().any(|i| matches!(
        i.code,
        ApprovalPreflightIssueCode::TargetBelongsToOtherSeries
    )));

    // Target = Series A's own local Skill file -> publishes once!
    repo_a
        .confirm_approval_batch(
            ApprovalBatchRequest {
                series_id: sid_a.clone(),
                operation_id: op_id(10403),
                expected_parent_generation: current_gen(&ws_a),
                result_generation: gen_id(3),
                target_relative_path: "Skills/SKILL.md".to_owned(),
                expected_base_file_sha256: None,
                approved_by: "owner".to_owned(),
                items: vec![ApprovalSelectionItem {
                    candidate_id: c1.candidate_id.clone(),
                    expected_version: 1,
                    chosen_option_id: "opt-a".to_owned(),
                    scope: c1.scope.clone(),
                    target_entry_id: None,
                }],
            },
            std::slice::from_ref(&shared_dir),
            std::slice::from_ref(&ws_b),
        )
        .unwrap();
    let pub_out = repo_a
        .publish_skill_intent(
            &op_id(10403),
            std::slice::from_ref(&shared_dir),
            std::slice::from_ref(&ws_b),
            SkillPublishHooks::default(),
        )
        .unwrap();
    assert_eq!(pub_out.kind, ApprovalOutcomeKind::Activated);
    assert_eq!(
        sha256_bytes(&fs::read(&shared_file).unwrap()),
        shared_hash_before
    );
    assert_eq!(sha256_bytes(&fs::read(&b_skill).unwrap()), b_hash_before);
    assert!(ws_a.join("Skills/SKILL.md").exists());
}

#[test]
fn migration_v7_to_v8_upgrades_existing_workspace_preserving_data() {
    let fx = TempFixture::new("mig-v7-v8");
    let ws = fx.path().join("series");
    let (series_id, _) = init_ws(&ws);

    // Create a v7-era local Skill entry via existing repository first.
    let raw = r#"<!-- skill-format: 1 -->
# Sân ga
## Văn phong
### Lời kể
- ID: style-01
- Quy ước: Câu ngắn.
"#;
    let preview = parse_and_preview_local_skill(raw.as_bytes()).unwrap();
    let first_id = preview.readable[0].id.clone();
    let skill_repo = SqliteSeriesSkillRepository::open(&ws).unwrap();
    confirm_local_skill_import(
        &skill_repo,
        ConfirmLocalSkillImportRequest {
            series_id: series_id.clone(),
            operation_id: op_id(10501),
            expected_parent_generation: current_gen(&ws),
            result_generation: gen_id(1),
            relative_path: "Skills/SKILL.md".to_owned(),
            approved_by: "owner".to_owned(),
            preview: StagedLocalSkillPreview {
                source_path: None,
                preview,
            },
            confirmed_entry_ids: vec![first_id],
        },
        Some(raw.as_bytes()),
    )
    .unwrap();

    // Downgrade schema cleanly to v7.
    {
        let conn = Connection::open(ws.join("series.sqlite3")).unwrap();
        conn.execute_batch(
            "DROP TABLE p03_reuse_provenance;
             DROP TABLE p03_approval_intents;
             DROP TABLE p03_candidate_versions;
             DROP TABLE p03_candidate_occurrences;
             DROP TABLE p03_candidates;
             PRAGMA user_version = 7;
             PRAGMA wal_checkpoint(TRUNCATE);",
        )
        .unwrap();
    }

    // Reopen triggers automatic v7 -> v8 migration preserving existing data.
    let upgraded = SqliteWorkspaceRepository.open(&ws).unwrap();
    assert_eq!(upgraded.schema_version, 9);
    assert_eq!(active_entry_count(&ws), 1);
    assert!(
        SqliteApprovalRepository::open(&ws)
            .list_candidates(&series_id)
            .unwrap()
            .is_empty()
    );
}

// =============================================================================
// CP05 r02 Regression Tests (CP05-B02 .. CP05-B06)
// =============================================================================

#[test]
fn cp05_b02_skill_activation_invalidates_dependents_and_drift_decodes_shared_source_edges() {
    use nt_application::dependency::{
        DependencyEdge, DependencyEdgeKind, DependencyNode, DependencyRepository,
        DependencyWriteRequest, OccurrenceRecord,
    };
    use nt_domain::chapter_map::BlockUnitRange;
    use nt_domain::revision::{RevisionId, SourceScopeAnchor};
    use nt_domain::source_range::SourceBlockId;
    use nt_storage::SqliteDependencyRepository;

    let fx = TempFixture::new("cp05-b02");
    let ws = fx.path().join("series-a");
    let (series_id, repo) = init_ws(&ws);

    // Seed a real shared source so drift check validates real `encode_fields`-encoded `to_id`!
    let shared_dir = fx.path().join("shared");
    fs::create_dir_all(&shared_dir).unwrap();
    let shared_file = shared_dir.join("guide.md");
    fs::write(&shared_file, "# Guide\n").unwrap();
    let reg = FileSharedLibraryRegistry::open(fx.path().join("reg.txt"));
    let registered = reg.register_path(&shared_file, &[]).unwrap();
    let pinned_sha = registered.files[0].content_sha256;

    let skill_repo = SqliteSeriesSkillRepository::open(&ws).unwrap();
    skill_repo
        .save_shared_selection(
            &SeriesSharedSelection {
                series_id: series_id.clone(),
                source_id: registered.source_id.clone(),
                canonical_path: shared_file.clone(),
                role: SharedContentRole::Guideline,
                stages: vec![SkillStage::Translation],
                enabled: true,
                pinned_sha256: pinned_sha,
                config_version: registered.config_version,
            },
            op_id(20201),
            current_gen(&ws),
            gen_id(201),
        )
        .unwrap();

    // Seed volume, two translation units (u_dep and u_indep), revisions, and unit states.
    let v1 = vol_id(1);
    let u_dep = unit_id(1);
    let u_indep = unit_id(2);
    let rev_dep = RevisionId::parse(format!("{:032x}", 101)).unwrap();
    let rev_indep = RevisionId::parse(format!("{:032x}", 102)).unwrap();
    let g_seed = gen_id(202);
    let op_seed = op_id(20202);
    let store = nt_storage::FileObjectStore::new(&ws).unwrap();
    let stored_body =
        nt_application::object_store::ImmutableObjectStore::put(&store, &mut &b"seed-body"[..])
            .unwrap();
    let body_hash = stored_body.hash.to_hex();
    let now = 1000_i64;
    let parent_g = current_gen(&ws);
    {
        let conn = Connection::open(ws.join("series.sqlite3")).unwrap();
        conn.execute(
            "INSERT INTO volumes (series_id, volume_id, display_title, created_at_utc_ms) VALUES (?1, ?2, 'Vol 1', ?3)",
            (series_id.as_str(), v1.as_str(), now),
        )
        .unwrap();
        conn.execute(
            "INSERT INTO generations (series_id, generation_id, parent_generation_id, created_at_utc_ms) VALUES (?1, ?2, ?3, ?4)",
            (series_id.as_str(), g_seed.as_str(), parent_g.as_str(), now),
        )
        .unwrap();
        conn.execute(
            "UPDATE current_generation SET generation_id = ?1 WHERE singleton = 1",
            [g_seed.as_str()],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO generation_operations (series_id, operation_id, request_fingerprint, expected_parent_generation_id, result_generation_id, committed_at_utc_ms) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            (series_id.as_str(), op_seed.as_str(), [0x55_u8; 32].as_slice(), parent_g.as_str(), g_seed.as_str(), now),
        )
        .unwrap();
        conn.execute(
            "INSERT INTO generation_object_refs (series_id, generation_id, object_hash, byte_len) VALUES (?1, ?2, ?3, 9)",
            (series_id.as_str(), g_seed.as_str(), body_hash.as_str()),
        )
        .unwrap();
        for (uid, rid) in [(u_dep, &rev_dep), (u_indep, &rev_indep)] {
            conn.execute(
                "INSERT INTO p03_translation_units (series_id, volume_id, unit_id, unit_kind, epub_sha256, parser_version, mapping_version, unit_ranges_sha256, created_generation_id, created_at_utc_ms)
                 VALUES (?1, ?2, ?3, 'body', ?4, 'v1', ?5, ?6, ?7, ?8)",
                (series_id.as_str(), v1.as_str(), uid.to_hex(), [1_u8; 32].as_slice(), [2_u8; 32].as_slice(), [3_u8; 32].as_slice(), g_seed.as_str(), now),
            )
            .unwrap();
            conn.execute(
                "INSERT INTO p03_revisions (series_id, volume_id, revision_id, unit_id, parent_revision_id, generation_id, body_object_hash, body_byte_len, author_kind, author_label, reason, quality_state, quality_review_id, quality_detail, created_at_utc_ms)
                 VALUES (?1, ?2, ?3, ?4, NULL, ?5, ?6, 9, 'translator', 'tx', 'seed', 'approved', 'rv-1', 'ok', ?7)",
                (series_id.as_str(), v1.as_str(), rid.as_str(), uid.to_hex(), g_seed.as_str(), body_hash.as_str(), now),
            )
            .unwrap();
            conn.execute(
                "INSERT INTO p03_unit_states (series_id, volume_id, unit_id, current_revision_id, generation_id, has_valid_coverage, quality_state, quality_review_id, quality_detail, validity_state, validity_reasons, execution_state, execution_task_id, execution_reason, updated_at_utc_ms)
                 VALUES (?1, ?2, ?3, ?4, ?5, 1, 'approved', 'rv-1', 'ok', 'valid', NULL, 'idle', NULL, NULL, ?6)",
                (series_id.as_str(), v1.as_str(), uid.to_hex(), rid.as_str(), g_seed.as_str(), now),
            )
            .unwrap();
        }
    }

    // Record real T04 dependency edges + occurrence via SqliteDependencyRepository.
    let dep_repo = SqliteDependencyRepository::open(&ws).unwrap();
    let rule_id = ScopeIdentifier::parse("term-dep-1").unwrap();
    dep_repo
        .record_dependencies(
            &series_id,
            DependencyWriteRequest {
                operation_id: op_id(20203),
                expected_parent_generation: current_gen(&ws),
                result_generation: gen_id(203),
                edges: vec![
                    DependencyEdge {
                        series_id: series_id.clone(),
                        edge_id: ScopeIdentifier::parse("edge-rule").unwrap(),
                        kind: DependencyEdgeKind::UnitUsesContext,
                        from: DependencyNode::TranslationUnit {
                            volume_id: v1.clone(),
                            unit_id: u_dep,
                            revision_id: Some(rev_dep.clone()),
                        },
                        to: DependencyNode::RuleEntry {
                            rule_id: rule_id.clone(),
                            rule_version: 1,
                        },
                        provided_in_context: true,
                        model_reported_used: true,
                        unit_scope: None,
                        detail: "used rule".to_owned(),
                    },
                    DependencyEdge {
                        series_id: series_id.clone(),
                        edge_id: ScopeIdentifier::parse("edge-shared").unwrap(),
                        kind: DependencyEdgeKind::UnitUsesContext,
                        from: DependencyNode::TranslationUnit {
                            volume_id: v1.clone(),
                            unit_id: u_dep,
                            revision_id: Some(rev_dep.clone()),
                        },
                        to: DependencyNode::SharedLibrarySource {
                            source_id: registered.source_id.clone(),
                            content_sha256: pinned_sha,
                            config_version: registered.config_version,
                        },
                        provided_in_context: true,
                        model_reported_used: false,
                        unit_scope: None,
                        detail: "used shared".to_owned(),
                    },
                ],
                occurrences: vec![OccurrenceRecord {
                    series_id: series_id.clone(),
                    occurrence_id: ScopeIdentifier::parse("occ-1").unwrap(),
                    volume_id: v1.clone(),
                    unit_id: u_dep,
                    revision_id: Some(rev_dep.clone()),
                    chapter_anchor: ScopeIdentifier::parse("ch-01").unwrap(),
                    scene_milestone: None,
                    lookup_key: "切符".to_owned(),
                    source_range: BlockUnitRange {
                        canonical_path: "OEBPS/ch01.xhtml".to_owned(),
                        block_id: SourceBlockId::from_bytes([1_u8; 32]),
                        start: 0,
                        end: 2,
                    },
                    source_scope: SourceScopeAnchor {
                        series_id: series_id.clone(),
                        volume_id: v1.clone(),
                        epub_sha256: [1_u8; 32],
                        parser_version: "v1".to_owned(),
                        mapping_version: [2_u8; 32],
                    },
                    rule_id: Some(rule_id.clone()),
                    entity_id: None,
                }],
            },
        )
        .unwrap();

    // Activate a batch that adds `term-dep-1` -> u_dep MUST become `needs_revalidation` while quality stays `approved` and u_indep stays `valid`!
    let c1 = repo
        .submit_candidate(make_term_submission(
            &series_id,
            "切符",
            Some("vé tàu"),
            "Vé tàu",
            LocalSkillScope::WholeSeries,
            CandidateSourceKind::Translation,
            1,
        ))
        .unwrap()
        .candidate;
    repo.confirm_approval_batch(
        ApprovalBatchRequest {
            series_id: series_id.clone(),
            operation_id: op_id(20204),
            expected_parent_generation: current_gen(&ws),
            result_generation: gen_id(204),
            target_relative_path: "Skills/SKILL.md".to_owned(),
            expected_base_file_sha256: None,
            approved_by: "owner".to_owned(),
            items: vec![ApprovalSelectionItem {
                candidate_id: c1.candidate_id,
                expected_version: 1,
                chosen_option_id: "opt-a".to_owned(),
                scope: c1.scope,
                target_entry_id: Some(rule_id),
            }],
        },
        &[],
        &[],
    )
    .unwrap();
    let pub_out = repo
        .publish_skill_intent(&op_id(20204), &[], &[], SkillPublishHooks::default())
        .unwrap();
    assert_eq!(pub_out.kind, ApprovalOutcomeKind::Activated);

    {
        let conn = Connection::open(ws.join("series.sqlite3")).unwrap();
        let (q_dep, v_dep): (String, String) = conn
            .query_row(
                "SELECT quality_state, validity_state FROM p03_unit_states WHERE unit_id = ?1",
                [u_dep.to_hex()],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(q_dep, "approved");
        assert_eq!(v_dep, "needs_revalidation");

        let (q_ind, v_ind): (String, String) = conn
            .query_row(
                "SELECT quality_state, validity_state FROM p03_unit_states WHERE unit_id = ?1",
                [u_indep.to_hex()],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(q_ind, "approved");
        assert_eq!(v_ind, "valid");

        let event_count: i64 = conn
            .query_row(
                "SELECT count(*) FROM p03_state_events WHERE operation_id = ?1 AND axis = 'validity'",
                [op_id(20204).as_str()],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(event_count, 1);
    }

    // Mutate shared file and check drift decodes `encode_fields`-encoded `to_id`!
    fs::write(&shared_file, "# Guide v2\n").unwrap();
    let drift = repo.check_shared_source_drift(&series_id).unwrap();
    assert_eq!(drift.len(), 1);
    let expected_node = format!("unit:{}:{}", v1.as_str(), u_dep.to_hex());
    assert!(
        drift[0].affected_dependency_nodes.contains(&expected_node),
        "expected {expected_node}, got {:?}",
        drift[0].affected_dependency_nodes
    );
}

#[test]
fn cp05_b03_adr008_exit_codes_and_state_mapping() {
    assert_eq!(
        ApprovalOutcomeKind::Activated.adr008_state_str(),
        "complete"
    );
    assert_eq!(ApprovalOutcomeKind::Activated.suggested_cli_exit_code(), 0);
    assert_eq!(ApprovalOutcomeKind::Activated.next_action(), "none");

    assert_eq!(
        ApprovalOutcomeKind::PendingSkillSync.adr008_state_str(),
        "incomplete"
    );
    assert_eq!(
        ApprovalOutcomeKind::PendingSkillSync.suggested_cli_exit_code(),
        7
    );
    assert_eq!(
        ApprovalOutcomeKind::PendingSkillSync.next_action(),
        "sync_local_skill"
    );

    assert_eq!(ApprovalOutcomeKind::Rejected.adr008_state_str(), "conflict");
    assert_eq!(ApprovalOutcomeKind::Rejected.suggested_cli_exit_code(), 4);
    assert_eq!(
        ApprovalOutcomeKind::Rejected.next_action(),
        "revise_selection"
    );

    assert_eq!(
        ApprovalOutcomeKind::ConflictNeedsReview.adr008_state_str(),
        "conflict"
    );
    assert_eq!(
        ApprovalOutcomeKind::ConflictNeedsReview.suggested_cli_exit_code(),
        4
    );
    assert_eq!(
        ApprovalOutcomeKind::ConflictNeedsReview.next_action(),
        "resolve_skill_conflict"
    );
}

#[test]
fn cp05_b04_merge_conflicts_notes_preservation_and_create_new_race() {
    use nt_domain::approval::{
        LocalSkillMergeOutcome, MaterializedApprovalItem, three_way_merge_local_skill,
    };

    let intent_item = MaterializedApprovalItem {
        candidate_id: ScopeIdentifier::parse("cand-1").unwrap(),
        candidate_version: 1,
        chosen_option_id: "opt-a".to_owned(),
        chosen_value: "Vé tàu".to_owned(),
        entry: LocalSkillEntry {
            id: ScopeIdentifier::parse("term-intent").unwrap(),
            version: 1,
            section: LocalSkillSectionKind::TermsAndTitles,
            title: "切符".to_owned(),
            scope: LocalSkillScope::WholeSeries,
            payload: LocalSkillPayload::Term {
                source_term: "切符".to_owned(),
                translation: "Vé tàu".to_owned(),
                meaning: "vé".to_owned(),
                reading: None,
            },
            notes: None,
            source_line: 1,
        },
    };

    // Semantic conflict with DIFFERENT entry ID on same (section, key, scope) -> Conflict!
    let other_id_conflict_md = r#"<!-- skill-format: 1 -->
# Sân ga
## Thuật ngữ và danh hiệu
### 切符
- ID: term-external-diff-id
- Nguyên ngữ: 切符
- Cách dịch: Thẻ lên tàu
- Nghĩa/định danh: vé
- Phạm vi: Toàn bộ bộ truyện
"#;
    assert!(matches!(
        three_way_merge_local_skill(
            None,
            other_id_conflict_md.as_bytes(),
            "Sân ga",
            std::slice::from_ref(&intent_item)
        ),
        LocalSkillMergeOutcome::Conflict { .. }
    ));

    // Free-form `notes_only` on disk MUST NOT be silently dropped -> Conflict!
    let with_notes_md = r#"<!-- skill-format: 1 -->
# Sân ga
Ghi chú tự do của biên tập viên cần giữ nguyên.

## Thuật ngữ và danh hiệu
"#;
    assert!(matches!(
        three_way_merge_local_skill(
            None,
            with_notes_md.as_bytes(),
            "Sân ga",
            std::slice::from_ref(&intent_item)
        ),
        LocalSkillMergeOutcome::Conflict { .. }
    ));

    // Create-new race: external writer creates `Skills/SKILL.md` right before create-new hard_link -> never overwritten!
    let fx = TempFixture::new("cp05-b04-race");
    let ws = fx.path().join("series-a");
    let (series_id, repo) = init_ws(&ws);
    let c1 = repo
        .submit_candidate(make_term_submission(
            &series_id,
            "切符",
            Some("vé tàu"),
            "Vé tàu",
            LocalSkillScope::WholeSeries,
            CandidateSourceKind::Translation,
            1,
        ))
        .unwrap()
        .candidate;
    let op = op_id(20401);
    repo.confirm_approval_batch(
        ApprovalBatchRequest {
            series_id,
            operation_id: op.clone(),
            expected_parent_generation: current_gen(&ws),
            result_generation: gen_id(204),
            target_relative_path: "Skills/SKILL.md".to_owned(),
            expected_base_file_sha256: None,
            approved_by: "owner".to_owned(),
            items: vec![ApprovalSelectionItem {
                candidate_id: c1.candidate_id,
                expected_version: 1,
                chosen_option_id: "opt-a".to_owned(),
                scope: c1.scope,
                target_entry_id: None,
            }],
        },
        &[],
        &[],
    )
    .unwrap();
    let skill_path = ws.join("Skills/SKILL.md");
    let external_bytes = b"<!-- skill-format: 1 -->\n# External winner\n";
    let skill_path_clone = skill_path.clone();
    let mut before_replace = |_: &_| {
        fs::create_dir_all(skill_path_clone.parent().unwrap()).unwrap();
        fs::write(&skill_path_clone, external_bytes).unwrap();
        Ok(())
    };
    let race_out = repo
        .publish_skill_intent(
            &op,
            &[],
            &[],
            SkillPublishHooks {
                before_replace_file: Some(&mut before_replace),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(race_out.kind, ApprovalOutcomeKind::ConflictNeedsReview);
    assert_eq!(fs::read(&skill_path).unwrap(), external_bytes);
}

#[test]
fn cp05_b05_shared_occurrence_entry_id_collision_addressing_and_nonexistent_path_guard() {
    let fx = TempFixture::new("cp05-b05");
    let ws = fx.path().join("series-a");
    let shared_dir = fx.path().join("shared-lib");
    let other_ws = fx.path().join("series-b");
    fs::create_dir_all(&shared_dir).unwrap();
    fs::create_dir_all(&other_ws).unwrap();
    let (series_id, repo) = init_ws(&ws);

    // 1. Two distinct terms extracted from the EXACT same evidence_id and quote -> NO CandidateNotFound!
    let shared_ev = make_evidence(CandidateSourceKind::Translation, 99, 0, "雲駅 夏の切符");
    let sub1 = CandidateProposalSubmission {
        series_id: series_id.clone(),
        category: CandidateCategory::Term,
        lookup_term: "雲駅".to_owned(),
        meaning_key: Some("ga Mây".to_owned()),
        entity_id: None,
        scope: LocalSkillScope::WholeSeries,
        proposed_title: "雲駅".to_owned(),
        choices: vec![CandidateChoiceOption {
            option_id: "opt-a".to_owned(),
            label: "Ga Mây".to_owned(),
            translated_value: "Ga Mây".to_owned(),
            rationale: "r".to_owned(),
        }],
        selected_option_id: Some("opt-a".to_owned()),
        rationale: "r".to_owned(),
        evidence: shared_ev.clone(),
        payload_template: None,
    };
    let sub2 = CandidateProposalSubmission {
        lookup_term: "夏の切符".to_owned(),
        meaning_key: Some("vé mùa hạ".to_owned()),
        proposed_title: "夏の切符".to_owned(),
        choices: vec![CandidateChoiceOption {
            option_id: "opt-a".to_owned(),
            label: "Vé mùa hạ".to_owned(),
            translated_value: "Vé mùa hạ".to_owned(),
            rationale: "r".to_owned(),
        }],
        evidence: shared_ev,
        ..sub1.clone()
    };
    let c1 = repo.submit_candidate(sub1).unwrap().candidate;
    let c2 = repo.submit_candidate(sub2).unwrap().candidate;
    assert_ne!(c1.candidate_id, c2.candidate_id);

    // 2. Unknown selected_option_id rejected!
    assert!(matches!(
        repo.update_candidate_choice(
            &series_id,
            &c1.candidate_id,
            Some("opt-nonexistent".to_owned()),
            None,
            None,
            "bad option"
        ),
        Err(ApprovalServiceError::InvalidSelection(_))
    ));

    // 3. Duplicate `target_entry_id` within same batch rejected!
    let dup_eid = repo
        .confirm_approval_batch(
            ApprovalBatchRequest {
                series_id: series_id.clone(),
                operation_id: op_id(20501),
                expected_parent_generation: current_gen(&ws),
                result_generation: gen_id(205),
                target_relative_path: "Skills/SKILL.md".to_owned(),
                expected_base_file_sha256: None,
                approved_by: "owner".to_owned(),
                items: vec![
                    ApprovalSelectionItem {
                        candidate_id: c1.candidate_id.clone(),
                        expected_version: 1,
                        chosen_option_id: "opt-a".to_owned(),
                        scope: c1.scope.clone(),
                        target_entry_id: Some(ScopeIdentifier::parse("term-same").unwrap()),
                    },
                    ApprovalSelectionItem {
                        candidate_id: c2.candidate_id.clone(),
                        expected_version: 1,
                        chosen_option_id: "opt-a".to_owned(),
                        scope: c2.scope.clone(),
                        target_entry_id: Some(ScopeIdentifier::parse("term-same").unwrap()),
                    },
                ],
            },
            &[],
            &[],
        )
        .unwrap();
    assert_eq!(dup_eid.kind, ApprovalOutcomeKind::Rejected);
    assert!(
        dup_eid
            .issues
            .iter()
            .any(|i| matches!(i.code, ApprovalPreflightIssueCode::DuplicateTargetEntryId))
    );

    // 4. Addressing candidate without structured payload_template -> IncompletePayload (no fabricated listener)!
    let addr_cand = repo
        .submit_candidate(CandidateProposalSubmission {
            category: CandidateCategory::Addressing,
            lookup_term: "char-a->char-b".to_owned(),
            meaning_key: Some("cảnh gặp đầu".to_owned()),
            entity_id: None,
            scope: LocalSkillScope::WholeSeries,
            proposed_title: "A -> B".to_owned(),
            choices: vec![CandidateChoiceOption {
                option_id: "opt-a".to_owned(),
                label: "Senpai".to_owned(),
                translated_value: "Senpai".to_owned(),
                rationale: "r".to_owned(),
            }],
            selected_option_id: Some("opt-a".to_owned()),
            rationale: "r".to_owned(),
            evidence: make_evidence(CandidateSourceKind::Review, 120, 0, "先輩"),
            payload_template: None,
            series_id: series_id.clone(),
        })
        .unwrap()
        .candidate;
    let addr_rej = repo
        .confirm_approval_batch(
            ApprovalBatchRequest {
                series_id: series_id.clone(),
                operation_id: op_id(20502),
                expected_parent_generation: current_gen(&ws),
                result_generation: gen_id(206),
                target_relative_path: "Skills/SKILL.md".to_owned(),
                expected_base_file_sha256: None,
                approved_by: "owner".to_owned(),
                items: vec![ApprovalSelectionItem {
                    candidate_id: addr_cand.candidate_id,
                    expected_version: 1,
                    chosen_option_id: "opt-a".to_owned(),
                    scope: addr_cand.scope,
                    target_entry_id: None,
                }],
            },
            &[],
            &[],
        )
        .unwrap();
    assert_eq!(addr_rej.kind, ApprovalOutcomeKind::Rejected);
    assert!(
        addr_rej
            .issues
            .iter()
            .any(|i| matches!(i.code, ApprovalPreflightIssueCode::IncompletePayload))
    );

    // 5. Nonexistent path nested inside shared_library_roots / other_series_roots rejected on Windows (\\?\ normalized)!
    let nonexistent_shared = shared_dir.join("nested").join("new.md");
    let bad_shared = repo
        .confirm_approval_batch(
            ApprovalBatchRequest {
                series_id: series_id.clone(),
                operation_id: op_id(20503),
                expected_parent_generation: current_gen(&ws),
                result_generation: gen_id(207),
                target_relative_path: nonexistent_shared.to_string_lossy().into_owned(),
                expected_base_file_sha256: None,
                approved_by: "owner".to_owned(),
                items: vec![ApprovalSelectionItem {
                    candidate_id: c1.candidate_id.clone(),
                    expected_version: 1,
                    chosen_option_id: "opt-a".to_owned(),
                    scope: c1.scope.clone(),
                    target_entry_id: None,
                }],
            },
            std::slice::from_ref(&shared_dir),
            std::slice::from_ref(&other_ws),
        )
        .unwrap();
    assert_eq!(bad_shared.kind, ApprovalOutcomeKind::Rejected);
    assert!(
        bad_shared
            .issues
            .iter()
            .any(|i| matches!(i.code, ApprovalPreflightIssueCode::TargetIsSharedLibrary))
    );

    let nonexistent_other = other_ws.join("Skills").join("SKILL.md");
    let bad_other = repo
        .confirm_approval_batch(
            ApprovalBatchRequest {
                series_id: series_id.clone(),
                operation_id: op_id(20504),
                expected_parent_generation: current_gen(&ws),
                result_generation: gen_id(208),
                target_relative_path: nonexistent_other.to_string_lossy().into_owned(),
                expected_base_file_sha256: None,
                approved_by: "owner".to_owned(),
                items: vec![ApprovalSelectionItem {
                    candidate_id: c1.candidate_id.clone(),
                    expected_version: 1,
                    chosen_option_id: "opt-a".to_owned(),
                    scope: c1.scope.clone(),
                    target_entry_id: None,
                }],
            },
            std::slice::from_ref(&shared_dir),
            std::slice::from_ref(&other_ws),
        )
        .unwrap();
    assert_eq!(bad_other.kind, ApprovalOutcomeKind::Rejected);
    assert!(bad_other.issues.iter().any(|i| matches!(
        i.code,
        ApprovalPreflightIssueCode::TargetBelongsToOtherSeries
    )));

    // 6. Publish c1 -> Promoted candidate CANNOT be mutated!
    repo.confirm_approval_batch(
        ApprovalBatchRequest {
            series_id: series_id.clone(),
            operation_id: op_id(20505),
            expected_parent_generation: current_gen(&ws),
            result_generation: gen_id(209),
            target_relative_path: "Skills/SKILL.md".to_owned(),
            expected_base_file_sha256: None,
            approved_by: "owner".to_owned(),
            items: vec![ApprovalSelectionItem {
                candidate_id: c1.candidate_id.clone(),
                expected_version: 1,
                chosen_option_id: "opt-a".to_owned(),
                scope: c1.scope.clone(),
                target_entry_id: None,
            }],
        },
        &[],
        &[],
    )
    .unwrap();
    assert_eq!(
        repo.publish_skill_intent(&op_id(20505), &[], &[], SkillPublishHooks::default())
            .unwrap()
            .kind,
        ApprovalOutcomeKind::Activated
    );
    assert!(matches!(
        repo.update_candidate_choice(
            &series_id,
            &c1.candidate_id,
            None,
            Some("mới".to_owned()),
            None,
            "after promoted"
        ),
        Err(ApprovalServiceError::InvalidCandidateState(_))
    ));
}

#[test]
fn cp05_b06_tc10c_hash_mismatch_io_lock_and_external_remove_history() {
    let fx = TempFixture::new("cp05-b06");
    let ws = fx.path().join("series-a");
    let (series_id, repo) = init_ws(&ws);

    fs::create_dir_all(ws.join("Skills")).unwrap();
    let skill_path = ws.join("Skills/SKILL.md");
    let initial_md = r#"<!-- skill-format: 1 -->
# Sân ga
## Văn phong
### Lời kể
- ID: style-01
- Quy ước: Câu ngắn.
"#;
    fs::write(&skill_path, initial_md).unwrap();
    let sync1 = repo
        .sync_external_local_skill(
            &series_id,
            "Skills/SKILL.md",
            op_id(20601),
            current_gen(&ws),
            gen_id(201),
            "owner",
        )
        .unwrap();
    assert!(sync1.applied);
    assert_eq!(active_entry_count(&ws), 1);

    // 1. External removal bumps version, sets active = 0, and records 'disabled' history row!
    fs::write(&skill_path, "<!-- skill-format: 1 -->\n# Sân ga\n").unwrap();
    let sync2 = repo
        .sync_external_local_skill(
            &series_id,
            "Skills/SKILL.md",
            op_id(20602),
            current_gen(&ws),
            gen_id(202),
            "owner",
        )
        .unwrap();
    assert!(sync2.applied);
    assert_eq!(active_entry_count(&ws), 0);
    {
        let conn = Connection::open(ws.join("series.sqlite3")).unwrap();
        let (ver, active): (i64, i64) = conn
            .query_row(
                "SELECT version, active FROM p03_local_skill_entries WHERE entry_id = 'style-01'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!((ver, active), (2, 0));
        let action: String = conn
            .query_row(
                "SELECT action FROM p03_local_skill_history WHERE entry_id = 'style-01' AND version = 2",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(action, "disabled");
    }

    // 2. Post-write hash mismatch (TC10c) -> ConflictNeedsReview + backup saved + active set unchanged!
    let base_bytes = fs::read(&skill_path).unwrap();
    let base_sha = sha256_bytes(&base_bytes);
    let c1 = repo
        .submit_candidate(make_term_submission(
            &series_id,
            "切符",
            Some("vé tàu"),
            "Vé tàu",
            LocalSkillScope::WholeSeries,
            CandidateSourceKind::Translation,
            1,
        ))
        .unwrap()
        .candidate;
    let op_hash = op_id(20603);
    repo.confirm_approval_batch(
        ApprovalBatchRequest {
            series_id: series_id.clone(),
            operation_id: op_hash.clone(),
            expected_parent_generation: current_gen(&ws),
            result_generation: gen_id(203),
            target_relative_path: "Skills/SKILL.md".to_owned(),
            expected_base_file_sha256: Some(base_sha),
            approved_by: "owner".to_owned(),
            items: vec![ApprovalSelectionItem {
                candidate_id: c1.candidate_id.clone(),
                expected_version: 1,
                chosen_option_id: "opt-a".to_owned(),
                scope: c1.scope.clone(),
                target_entry_id: None,
            }],
        },
        &[],
        &[],
    )
    .unwrap();
    let sp_clone = skill_path.clone();
    let mut corrupt_after_write = |_: &_| {
        fs::write(
            &sp_clone,
            "<!-- skill-format: 1 -->\n# Corrupted after write\n",
        )
        .unwrap();
        Ok(())
    };
    let hash_out = repo
        .publish_skill_intent(
            &op_hash,
            &[],
            &[],
            SkillPublishHooks {
                after_file_before_activation: Some(&mut corrupt_after_write),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(hash_out.kind, ApprovalOutcomeKind::ConflictNeedsReview);
    assert!(hash_out.intent.backup_relative_path.is_some());
    assert_eq!(active_entry_count(&ws), 0);

    // 3. Real Windows exclusive sharing lock (TC10c) -> Io error keeps `pending_sync`, then succeeds after release!
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;

        fs::write(&skill_path, &base_bytes).unwrap();
        let op_lock = op_id(20604);
        repo.confirm_approval_batch(
            ApprovalBatchRequest {
                series_id,
                operation_id: op_lock.clone(),
                expected_parent_generation: current_gen(&ws),
                result_generation: gen_id(204),
                target_relative_path: "Skills/SKILL.md".to_owned(),
                expected_base_file_sha256: Some(base_sha),
                approved_by: "owner".to_owned(),
                items: vec![ApprovalSelectionItem {
                    candidate_id: c1.candidate_id,
                    expected_version: 1,
                    chosen_option_id: "opt-a".to_owned(),
                    scope: c1.scope,
                    target_entry_id: None,
                }],
            },
            &[],
            &[],
        )
        .unwrap();

        let lock_handle = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .share_mode(0)
            .open(&skill_path)
            .unwrap();
        let lock_err = repo
            .publish_skill_intent(&op_lock, &[], &[], SkillPublishHooks::default())
            .unwrap_err();
        assert!(matches!(lock_err, ApprovalServiceError::Io(_)));
        assert_eq!(
            repo.get_approval_intent(&op_lock).unwrap().unwrap().status,
            ApprovalIntentStatus::PendingSync
        );
        assert_eq!(active_entry_count(&ws), 0);
        drop(lock_handle);

        let recovered = repo
            .publish_skill_intent(&op_lock, &[], &[], SkillPublishHooks::default())
            .unwrap();
        assert_eq!(recovered.kind, ApprovalOutcomeKind::Activated);
        assert_eq!(active_entry_count(&ws), 1);
    }
}
