//! Process-level integration & contract test suite `V-09` for `P03-CP06` / `P03-T13`:
//! CLI `terms list` and `terms confirm --file <json>` (`P03-AC13`, `P03-TC13a–f`, `P03-PR-11`, `ADR-008 §5.1`).

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

use nt_application::approval::{
    ApprovalBatchRequest, ApprovalOutcomeKind, ApprovalRepository, ApprovalSelectionItem,
    CandidateCategory, CandidateChoiceOption, CandidateEvidence, CandidateProposalSubmission,
    CandidateSourceKind, CandidateStatus, GenerationId, LocalSkillScope, OperationId, SeriesId,
};
use nt_application::revision::{ObjectHash, TranslationUnitId, VolumeId};
use nt_application::skills::{
    SeriesSharedSelection, SeriesSkillRepository, SharedContentRole, SharedLibraryRegistryPort,
    SkillStage, sha256_bytes,
};
use nt_application::workspace::{WorkspaceRepository, create_workspace};
use nt_storage::{
    FileSharedLibraryRegistry, SqliteApprovalRepository, SqliteSeriesSkillRepository,
    SqliteWorkspaceRepository,
};
use rusqlite::Connection;
use serde_json::{Value, json};

const SECRET_ENV: &str = "NT_TERMS_TEST_SECRET_ENV";
const SECRET_SENTINEL: &str = "synthetic-terms-secret-7a91c4";
static NEXT_TEMP_ID: AtomicU64 = AtomicU64::new(0);

struct TempDir(PathBuf);

impl TempDir {
    fn new(label: &str) -> Self {
        let id = NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("nt-terms-cli-{label}-{}-{id}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn run_cli_in(args: &[&str], cwd: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_novel-translate-cli"))
        .args(args)
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .env(SECRET_ENV, SECRET_SENTINEL)
        .env("APPDATA", cwd)
        .env("LOCALAPPDATA", cwd)
        .env("USERPROFILE", cwd)
        .env("HOME", cwd)
        .output()
        .expect("spawn novel-translate-cli")
}

fn parse_single_envelope(output: &Output) -> Value {
    let stdout = String::from_utf8(output.stdout.clone()).expect("stdout must be UTF-8");
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(
        lines.len(),
        1,
        "expected exactly 1 JSON line, got: {stdout:?}"
    );
    let value: Value = serde_json::from_str(lines[0]).expect("stdout must be valid JSON");
    let obj = value.as_object().expect("envelope must be JSON object");
    assert_eq!(
        obj.len(),
        8,
        "ADR-008 envelope must have exactly 8 fields: {obj:?}"
    );
    for key in [
        "schema_version",
        "command",
        "state",
        "task_id",
        "scope",
        "result",
        "issues",
        "next_action",
    ] {
        assert!(obj.contains_key(key), "missing envelope key {key}");
    }
    assert_eq!(value["schema_version"], 1);
    assert!(
        value["task_id"].is_null(),
        "fake task_id must never be emitted"
    );
    assert!(value["issues"].is_array());
    // Redaction check: never leak env secret sentinel.
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!stdout.contains(SECRET_SENTINEL));
    assert!(!stderr.contains(SECRET_SENTINEL));
    value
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

fn seed_term(
    repo: &SqliteApprovalRepository,
    series_id: &SeriesId,
    term: &str,
    meaning: &str,
    translation: &str,
    idx: u64,
) -> String {
    let sub = CandidateProposalSubmission {
        series_id: series_id.clone(),
        category: CandidateCategory::Term,
        lookup_term: term.to_owned(),
        meaning_key: Some(meaning.to_owned()),
        entity_id: None,
        scope: LocalSkillScope::WholeSeries,
        proposed_title: term.to_owned(),
        choices: vec![
            CandidateChoiceOption {
                option_id: "opt-a".to_owned(),
                label: translation.to_owned(),
                translated_value: translation.to_owned(),
                rationale: "ưu tiên".to_owned(),
            },
            CandidateChoiceOption {
                option_id: "opt-b".to_owned(),
                label: format!("{translation} (khác)"),
                translated_value: format!("{translation} (khác)"),
                rationale: "phương án phụ".to_owned(),
            },
        ],
        selected_option_id: Some("opt-a".to_owned()),
        rationale: "fixture".to_owned(),
        evidence: CandidateEvidence {
            source_kind: CandidateSourceKind::Translation,
            evidence_id: format!("ev-{idx}"),
            volume_id: vol_id(1),
            unit_id: unit_id(idx + 1),
            revision_id: None,
            chapter_anchor: "ch-01".to_owned(),
            scene_milestone: None,
            canonical_path: "OEBPS/ch01.xhtml".to_owned(),
            block_id: [u8::try_from((idx % 250) + 1).unwrap(); 32],
            unit_start: 0,
            unit_end: term.len().max(1),
            epub_sha256: [0x11; 32],
            parser_version: "p02-v1".to_owned(),
            mapping_version: [0x22; 32],
            quote_utf8: term.to_owned(),
            expected_source_text: Some(format!("前 {term} 後")),
            rationale: "fixture".to_owned(),
        },
        payload_template: None,
    };
    repo.submit_candidate(sub)
        .unwrap()
        .candidate
        .candidate_id
        .as_str()
        .to_owned()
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

fn history_count_for_op(ws: &Path, op_hex: &str) -> i64 {
    let conn = Connection::open(ws.join("series.sqlite3")).unwrap();
    conn.query_row(
        "SELECT count(*) FROM p03_local_skill_history WHERE operation_id = ?1",
        [op_hex],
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
    SqliteWorkspaceRepository
        .open(ws)
        .unwrap()
        .current_generation
}

#[test]
fn tc13a_terms_list_returns_valid_envelope_without_writing_or_guessing_cwd() {
    let fx = TempDir::new("tc13a");
    let ws = fx.path().join("series");
    let meta = create_workspace(&SqliteWorkspaceRepository, &ws).unwrap();
    let repo = SqliteApprovalRepository::open(&ws);
    let cid1 = seed_term(&repo, &meta.series.id, "雲駅", "nhà ga", "Ga Mây", 1);
    let cid2 = seed_term(&repo, &meta.series.id, "切符", "vé tàu", "Vé tàu", 2);
    let gen_before = current_gen(&ws);

    // Run `terms list` from workspace dir WITHOUT `--workspace` -> MUST return exit 2 (never guess CWD).
    let missing_ws = run_cli_in(&["--json", "--non-interactive", "terms", "list"], &ws);
    assert_eq!(missing_ws.status.code(), Some(2));
    let miss_env = parse_single_envelope(&missing_ws);
    assert_eq!(miss_env["command"], "terms list");
    assert_eq!(miss_env["state"], "failed");
    assert_eq!(miss_env["task_id"], Value::Null);
    assert_eq!(miss_env["scope"], Value::Null);
    assert_eq!(miss_env["result"], Value::Null);
    assert_eq!(miss_env["issues"][0]["code"], "cli.arguments_invalid");
    assert_eq!(miss_env["next_action"], Value::Null);

    // Verify strict read-only contract (CP06-B02): `terms list` MUST succeed when `series.sqlite3` is read-only.
    let db_path = ws.join("series.sqlite3");
    let orig_perms = fs::metadata(&db_path).unwrap().permissions();
    let mut ro_perms = orig_perms.clone();
    ro_perms.set_readonly(true);
    fs::set_permissions(&db_path, ro_perms).unwrap();
    let out = run_cli_in(
        &[
            "--json",
            "--non-interactive",
            "terms",
            "list",
            "--workspace",
            ws.to_str().unwrap(),
        ],
        fx.path(),
    );
    // Restore write permissions on the main DB and any SQLite sidecar files. On Linux, SQLite
    // inherits the 0o444 mode from the main DB when creating `-shm` during a WAL read-only open,
    // which would otherwise fail subsequent read-write opens with PermissionDenied.
    fs::set_permissions(&db_path, orig_perms.clone()).unwrap();
    for suffix in ["series.sqlite3-wal", "series.sqlite3-shm"] {
        let sidecar = ws.join(suffix);
        if sidecar.exists() {
            fs::set_permissions(&sidecar, orig_perms.clone()).unwrap();
        }
    }
    assert_eq!(out.status.code(), Some(0));
    let env = parse_single_envelope(&out);
    assert_eq!(env["command"], "terms list");
    assert_eq!(env["state"], "complete");
    assert!(env["next_action"].is_null());
    assert_eq!(env["result"]["series_id"], meta.series.id.as_str());
    assert_eq!(env["result"]["current_generation"], gen_before.as_str());
    let cands = env["result"]["candidates"].as_array().unwrap();
    assert_eq!(cands.len(), 2);
    let ids: Vec<&str> = cands
        .iter()
        .map(|c| c["candidate_id"].as_str().unwrap())
        .collect();
    assert!(ids.contains(&cid1.as_str()));
    assert!(ids.contains(&cid2.as_str()));
    // Read-only guarantee: generation unchanged, active entries still 0.
    assert_eq!(current_gen(&ws), gen_before);
    assert_eq!(active_entry_count(&ws), 0);
}

#[test]
fn tc13b_invalid_args_bad_json_unknown_fields_and_stale_versions_reject_cleanly() {
    let fx = TempDir::new("tc13b");
    let ws = fx.path().join("series");
    let meta = create_workspace(&SqliteWorkspaceRepository, &ws).unwrap();
    let repo = SqliteApprovalRepository::open(&ws);
    let cid = seed_term(&repo, &meta.series.id, "駅長", "trưởng ga", "Trưởng ga", 1);

    // Missing --workspace on confirm -> exit 2.
    let batch_path = fx.path().join("batch.json");
    fs::write(&batch_path, "{}").unwrap();
    let no_ws = run_cli_in(
        &[
            "--json",
            "--non-interactive",
            "terms",
            "confirm",
            "--file",
            batch_path.to_str().unwrap(),
        ],
        &ws,
    );
    assert_eq!(no_ws.status.code(), Some(2));
    assert_eq!(parse_single_envelope(&no_ws)["state"], "failed");

    // Missing --file on confirm -> exit 2.
    let no_file = run_cli_in(
        &[
            "--json",
            "--non-interactive",
            "terms",
            "confirm",
            "--workspace",
            ws.to_str().unwrap(),
        ],
        fx.path(),
    );
    assert_eq!(no_file.status.code(), Some(2));
    assert_eq!(parse_single_envelope(&no_file)["state"], "failed");

    // Unknown JSON field & unsupported schema_version -> exit 2, zero side effects.
    for bad_json in [
        r#"{"schema_version": 2, "items": []}"#,
        r#"{"schema_version": 1, "extra_field": true, "items": []}"#,
        r#"{"schema_version": 1, "items": []}"#,
        r#"{"schema_version": 1, "operation_id": "BAD", "items": [{"candidate_id":"cand-1","version":1,"choice":"opt-a"}]}"#,
        r#"{not valid json"#,
    ] {
        fs::write(&batch_path, bad_json).unwrap();
        let out = run_cli_in(
            &[
                "--json",
                "--non-interactive",
                "terms",
                "confirm",
                "--file",
                batch_path.to_str().unwrap(),
                "--workspace",
                ws.to_str().unwrap(),
            ],
            fx.path(),
        );
        assert_eq!(out.status.code(), Some(2), "payload: {bad_json}");
        let env = parse_single_envelope(&out);
        assert_eq!(env["state"], "failed");
        assert_eq!(env["next_action"], "provide_arguments");
        // Never echo raw host path in diagnostics.
        assert!(
            !out.stdout
                .windows(ws.to_string_lossy().len())
                .any(|w| w == ws.to_string_lossy().as_bytes())
        );
    }

    // Stale version -> exit 4, `conflict`, `review_pending`, zero intents/active entries.
    let stale_json = json!({
        "schema_version": 1,
        "items": [{
            "candidate_id": cid,
            "version": 99,
            "choice": "opt-a",
            "scope": "whole_series"
        }]
    });
    fs::write(&batch_path, stale_json.to_string()).unwrap();
    let stale = run_cli_in(
        &[
            "--json",
            "--non-interactive",
            "terms",
            "confirm",
            "--file",
            batch_path.to_str().unwrap(),
            "--workspace",
            ws.to_str().unwrap(),
        ],
        fx.path(),
    );
    assert_eq!(stale.status.code(), Some(4));
    let stale_env = parse_single_envelope(&stale);
    assert_eq!(stale_env["state"], "conflict");
    assert_eq!(stale_env["next_action"], "review_pending");
    assert_eq!(intent_count(&ws), 0);
    assert_eq!(active_entry_count(&ws), 0);

    // Reject targeting a registered shared library file -> exit 4, redacted (no host path echoed).
    let shared_dir = fx.path().join("shared-lib");
    fs::create_dir_all(&shared_dir).unwrap();
    let shared_file = shared_dir.join("common.md");
    fs::write(&shared_file, "# Common\n").unwrap();
    let reg = FileSharedLibraryRegistry::open(fx.path().join("registry.txt"));
    let registered = reg.register_path(&shared_file, &[]).unwrap();
    let skill_repo = SqliteSeriesSkillRepository::open(&ws).unwrap();
    skill_repo
        .save_shared_selection(
            &SeriesSharedSelection {
                series_id: meta.series.id.clone(),
                source_id: registered.source_id,
                canonical_path: shared_file.clone(),
                role: SharedContentRole::Guideline,
                stages: vec![SkillStage::Translation],
                enabled: true,
                pinned_sha256: registered.files[0].content_sha256,
                config_version: registered.config_version,
            },
            op_id(3001),
            current_gen(&ws),
            gen_id(3001),
        )
        .unwrap();
    let shared_target = json!({
        "schema_version": 1,
        "target_path": shared_file.to_string_lossy(),
        "items": [{
            "candidate_id": cid,
            "version": 1,
            "choice": "opt-a",
            "scope": "whole_series"
        }]
    });
    fs::write(&batch_path, shared_target.to_string()).unwrap();
    let bad_target = run_cli_in(
        &[
            "--json",
            "--non-interactive",
            "terms",
            "confirm",
            "--file",
            batch_path.to_str().unwrap(),
            "--workspace",
            ws.to_str().unwrap(),
        ],
        fx.path(),
    );
    assert_eq!(bad_target.status.code(), Some(4));
    let bt_env = parse_single_envelope(&bad_target);
    assert_eq!(bt_env["state"], "conflict");
    assert!(!String::from_utf8_lossy(&bad_target.stdout).contains(shared_file.to_str().unwrap()));

    // CP06-B01: Relative path traversal targets without `expected_base_file_sha256` MUST be rejected
    // with exit 4 (`terms.invalid_target`) before any `fs::read` touches files outside the workspace.
    let outside_file = fx.path().join("outside.md");
    fs::write(&outside_file, b"sentinel-outside-content").unwrap();
    for traversal in ["../outside.md", "..", "Skills\\..\\..\\outside.md"] {
        let traversal_json = json!({
            "schema_version": 1,
            "target_path": traversal,
            "items": [{
                "candidate_id": cid,
                "version": 1,
                "choice": "opt-a",
                "scope": "whole_series"
            }]
        });
        fs::write(&batch_path, traversal_json.to_string()).unwrap();
        let trav_out = run_cli_in(
            &[
                "--json",
                "--non-interactive",
                "terms",
                "confirm",
                "--file",
                batch_path.to_str().unwrap(),
                "--workspace",
                ws.to_str().unwrap(),
            ],
            fx.path(),
        );
        assert_eq!(trav_out.status.code(), Some(4), "traversal: {traversal}");
        let trav_env = parse_single_envelope(&trav_out);
        assert_eq!(trav_env["state"], "conflict");
        assert_eq!(trav_env["issues"][0]["code"], "terms.invalid_target");
        assert!(
            !String::from_utf8_lossy(&trav_out.stdout).contains(outside_file.to_str().unwrap())
        );
    }
}

#[test]
fn tc13c_and_f_confirms_exact_nine_of_ten_excluding_stale_and_eleventh_candidate() {
    let fx = TempDir::new("tc13cf");
    let ws = fx.path().join("series");
    let meta = create_workspace(&SqliteWorkspaceRepository, &ws).unwrap();
    let repo = SqliteApprovalRepository::open(&ws);

    let mut cids = Vec::new();
    for i in 0..10_u64 {
        cids.push(seed_term(
            &repo,
            &meta.series.id,
            &format!("用語{i}"),
            &format!("nghĩa {i}"),
            &format!("Thuật ngữ {i}"),
            i,
        ));
    }
    // Mutate item #4 to v2.
    let stale_id = nt_application::dependency::ScopeIdentifier::parse(&cids[4]).unwrap();
    repo.update_candidate_choice(
        &meta.series.id,
        &stale_id,
        Some("opt-b".to_owned()),
        None,
        None,
        "drift",
    )
    .unwrap();
    // Item #11 arrives after listing.
    let eleventh = seed_term(&repo, &meta.series.id, "新11", "mới 11", "Mới 11", 50);

    let batch_path = fx.path().join("batch.json");
    let items_10: Vec<Value> = cids
        .iter()
        .map(|cid| json!({ "candidate_id": cid, "version": 1, "choice": "opt-a", "scope": "whole_series" }))
        .collect();
    fs::write(
        &batch_path,
        json!({ "schema_version": 1, "items": items_10 }).to_string(),
    )
    .unwrap();

    // First attempt with all 10 rejects ALL -> exit 4, 0 active, 0 intents.
    let rej = run_cli_in(
        &[
            "--json",
            "--non-interactive",
            "terms",
            "confirm",
            "--file",
            batch_path.to_str().unwrap(),
            "--workspace",
            ws.to_str().unwrap(),
        ],
        fx.path(),
    );
    assert_eq!(rej.status.code(), Some(4));
    assert_eq!(parse_single_envelope(&rej)["state"], "conflict");
    assert_eq!(active_entry_count(&ws), 0);
    assert_eq!(intent_count(&ws), 0);

    // Revise to exact 9 items (omitting stale #4) -> exit 0, 9 active; #4 and #11 stay pending!
    let items_9: Vec<Value> = cids
        .iter()
        .enumerate()
        .filter(|(i, _)| *i != 4)
        .map(|(_, cid)| json!({ "candidate_id": cid, "version": 1, "choice": "opt-a", "scope": "whole_series" }))
        .collect();
    let op_hex = "00000000000000000000000000001309";
    fs::write(
        &batch_path,
        json!({ "schema_version": 1, "operation_id": op_hex, "items": items_9 }).to_string(),
    )
    .unwrap();
    let ok = run_cli_in(
        &[
            "--json",
            "--non-interactive",
            "terms",
            "confirm",
            "--file",
            batch_path.to_str().unwrap(),
            "--workspace",
            ws.to_str().unwrap(),
        ],
        fx.path(),
    );
    assert_eq!(ok.status.code(), Some(0));
    let env = parse_single_envelope(&ok);
    assert_eq!(env["state"], "complete");
    assert_eq!(env["result"]["sync_status"], "activated");
    assert_eq!(env["result"]["replayed"], false);
    assert_eq!(env["result"]["item_count"], 9);
    assert_eq!(env["result"]["intent_id"], op_hex);
    assert!(env["next_action"].is_null());
    assert_eq!(active_entry_count(&ws), 9);
    assert_eq!(history_count_for_op(&ws, op_hex), 9);

    // Re-running exact same file replays cleanly with `replayed: true` and NO duplicate history!
    let replay = run_cli_in(
        &[
            "--json",
            "--non-interactive",
            "terms",
            "confirm",
            "--file",
            batch_path.to_str().unwrap(),
            "--workspace",
            ws.to_str().unwrap(),
        ],
        fx.path(),
    );
    assert_eq!(replay.status.code(), Some(0));
    let rep_env = parse_single_envelope(&replay);
    assert_eq!(rep_env["result"]["sync_status"], "activated");
    assert_eq!(rep_env["result"]["replayed"], true);
    assert_eq!(history_count_for_op(&ws, op_hex), 9);

    // Verify stale #4 and late #11 are still Pending (NOT promoted).
    let list_after = repo.list_candidates(&meta.series.id).unwrap();
    let c4 = list_after
        .iter()
        .find(|c| c.candidate_id.as_str() == cids[4])
        .unwrap();
    let c11 = list_after
        .iter()
        .find(|c| c.candidate_id.as_str() == eleventh)
        .unwrap();
    assert_eq!(c4.status, CandidateStatus::Pending);
    assert_eq!(c11.status, CandidateStatus::Pending);

    // Reusing same operation_id with a different payload -> exit 4 `conflict`!
    let tampered = json!({
        "schema_version": 1,
        "operation_id": op_hex,
        "items": [{ "candidate_id": eleventh, "version": 1, "choice": "opt-a", "scope": "whole_series" }]
    });
    fs::write(&batch_path, tampered.to_string()).unwrap();
    let conflict = run_cli_in(
        &[
            "--json",
            "--non-interactive",
            "terms",
            "confirm",
            "--file",
            batch_path.to_str().unwrap(),
            "--workspace",
            ws.to_str().unwrap(),
        ],
        fx.path(),
    );
    assert_eq!(conflict.status.code(), Some(4));
    assert_eq!(parse_single_envelope(&conflict)["state"], "conflict");
    assert_eq!(active_entry_count(&ws), 9);
}

#[test]
fn tc13d_and_e_pending_intent_reconciles_via_cli_and_lock_returns_exit_7_then_0() {
    let fx = TempDir::new("tc13de");
    let ws = fx.path().join("series");
    let meta = create_workspace(&SqliteWorkspaceRepository, &ws).unwrap();
    let repo = SqliteApprovalRepository::open(&ws);
    let cid_str = seed_term(&repo, &meta.series.id, "発車", "khởi hành", "Khởi hành", 7);
    let cid = nt_application::dependency::ScopeIdentifier::parse(&cid_str).unwrap();

    // Seed an existing Skill file so we can hold an exclusive lock on Windows.
    fs::create_dir_all(ws.join("Skills")).unwrap();
    let skill_path = ws.join("Skills/SKILL.md");
    let base_bytes = b"<!-- skill-format: 1 -->\n# Station\n";
    fs::write(&skill_path, base_bytes).unwrap();
    let base_sha = sha256_bytes(base_bytes);
    let base_sha_hex = ObjectHash::from_bytes(base_sha).to_hex();

    // Pre-persist a durable pending_sync intent (simulating crash/IO failure after intent commit).
    let op_hex = "0000000000000000000000000000130d";
    let confirmed = repo
        .confirm_approval_batch(
            ApprovalBatchRequest {
                series_id: meta.series.id.clone(),
                operation_id: OperationId::parse(op_hex).unwrap(),
                expected_parent_generation: current_gen(&ws),
                result_generation: gen_id(1301),
                target_relative_path: "Skills/SKILL.md".to_owned(),
                expected_base_file_sha256: Some(base_sha),
                approved_by: "cli".to_owned(),
                items: vec![ApprovalSelectionItem {
                    candidate_id: cid,
                    expected_version: 1,
                    chosen_option_id: "opt-a".to_owned(),
                    scope: LocalSkillScope::WholeSeries,
                    target_entry_id: None,
                }],
            },
            &[],
            &[],
        )
        .unwrap();
    assert_eq!(confirmed.kind, ApprovalOutcomeKind::PendingSkillSync);

    let batch_path = fx.path().join("pending.json");
    fs::write(
        &batch_path,
        json!({
            "schema_version": 1,
            "operation_id": op_hex,
            "target_path": "Skills/SKILL.md",
            "approved_by": "cli",
            "expected_base_file_sha256": base_sha_hex,
            "items": [{
                "candidate_id": cid_str,
                "version": 1,
                "choice": "opt-a",
                "scope": "whole_series"
            }]
        })
        .to_string(),
    )
    .unwrap();

    // `terms list` surfaces the pending intent!
    let list_out = run_cli_in(
        &[
            "--json",
            "--non-interactive",
            "terms",
            "list",
            "--workspace",
            ws.to_str().unwrap(),
        ],
        fx.path(),
    );
    assert_eq!(list_out.status.code(), Some(0));
    let list_env = parse_single_envelope(&list_out);
    assert_eq!(
        list_env["result"]["pending_intents"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        list_env["result"]["pending_intents"][0]["intent_id"],
        op_hex
    );
    assert_eq!(active_entry_count(&ws), 0);

    // On Windows, hold exclusive lock on `Skills/SKILL.md` -> CLI MUST return exit 7 (`incomplete`, `pending_skill_sync`)!
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        let lock = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .share_mode(0)
            .open(&skill_path)
            .unwrap();
        let locked = run_cli_in(
            &[
                "--json",
                "--non-interactive",
                "terms",
                "confirm",
                "--file",
                batch_path.to_str().unwrap(),
                "--workspace",
                ws.to_str().unwrap(),
            ],
            fx.path(),
        );
        assert_eq!(locked.status.code(), Some(7));
        let lock_env = parse_single_envelope(&locked);
        assert_eq!(lock_env["state"], "incomplete");
        assert_eq!(lock_env["result"]["sync_status"], "pending_skill_sync");
        assert_eq!(lock_env["result"]["intent_id"], op_hex);
        assert_eq!(lock_env["next_action"], "reconcile_skill_sync");
        assert_eq!(active_entry_count(&ws), 0);
        drop(lock);
    }

    // Re-running with BOTH `--workspace` and `--file` BEFORE subcommand (CP06-B03) reconciles pending
    // intent for the first time -> exit 0, `replayed == false`, 1 intent total, 1 activation!
    let reconciled = run_cli_in(
        &[
            "--json",
            "--non-interactive",
            "--workspace",
            ws.to_str().unwrap(),
            "--file",
            batch_path.to_str().unwrap(),
            "terms",
            "confirm",
        ],
        fx.path(),
    );
    assert_eq!(reconciled.status.code(), Some(0));
    let rec_env = parse_single_envelope(&reconciled);
    assert_eq!(rec_env["state"], "complete");
    assert_eq!(rec_env["result"]["sync_status"], "activated");
    assert_eq!(rec_env["result"]["replayed"], false);
    assert_eq!(rec_env["result"]["intent_id"], op_hex);
    assert_eq!(intent_count(&ws), 1);
    assert_eq!(active_entry_count(&ws), 1);
    assert_eq!(history_count_for_op(&ws, op_hex), 1);

    // Subsequent replay (with `--file` before `--workspace` before subcommand) -> exit 0, `replayed == true`.
    let replayed = run_cli_in(
        &[
            "--json",
            "--non-interactive",
            "--file",
            batch_path.to_str().unwrap(),
            "--workspace",
            ws.to_str().unwrap(),
            "terms",
            "confirm",
        ],
        fx.path(),
    );
    assert_eq!(replayed.status.code(), Some(0));
    let rep_env = parse_single_envelope(&replayed);
    assert_eq!(rep_env["state"], "complete");
    assert_eq!(rep_env["result"]["sync_status"], "activated");
    assert_eq!(rep_env["result"]["replayed"], true);
    assert_eq!(rep_env["result"]["intent_id"], op_hex);
    assert_eq!(intent_count(&ws), 1);
    assert_eq!(active_entry_count(&ws), 1);
    assert_eq!(history_count_for_op(&ws, op_hex), 1);
}
