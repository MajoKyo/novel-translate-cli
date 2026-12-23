//! CLI commands `terms list` and `terms confirm --file <json>` (`P03-T13` / `P03-AC13` / `P03-PR-11`).

use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

use nt_application::approval::{
    ApprovalBatchRequest, ApprovalIntentRecord, ApprovalIntentStatus, ApprovalOutcomeKind,
    ApprovalPreflightIssue, ApprovalPreflightIssueCode, ApprovalRepository, ApprovalSelectionItem,
    ApprovalServiceError, CandidateRecord, GenerationId, LocalSkillScope, OperationId,
    ScopeIdentifier, SeriesId, SkillPublishHooks, scope_canonical_key,
};
use nt_application::revision::ObjectHash;
use nt_application::skills::{SeriesSkillRepository, sha256_bytes};
use nt_application::workspace::{WorkspaceError, WorkspaceRepository};
use nt_storage::{
    SqliteApprovalRepository, SqliteSeriesSkillRepository, SqliteWorkspaceRepository,
};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{
    Decision, ErrorEnvelope, Issue, invalid_arguments_for, is_option_like_path, workspace_issue,
};

const MAX_CONFIRM_JSON_BYTES: u64 = 1024 * 1024;
const DEFAULT_TARGET_SKILL_PATH: &str = "Skills/SKILL.md";
const DEFAULT_APPROVER: &str = "cli";

#[derive(Debug, Eq, PartialEq)]
pub(crate) struct TermsCommand {
    workspace: PathBuf,
    action: TermsAction,
    json: bool,
}

#[derive(Debug, Eq, PartialEq)]
enum TermsAction {
    List,
    Confirm(PathBuf),
}

impl TermsAction {
    const fn canonical(&self) -> &'static str {
        match self {
            Self::List => "terms list",
            Self::Confirm(_) => "terms confirm",
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct TermsConfirmInput {
    schema_version: u32,
    #[serde(default)]
    operation_id: Option<String>,
    #[serde(default)]
    target_path: Option<String>,
    #[serde(default)]
    approved_by: Option<String>,
    #[serde(default)]
    expected_base_file_sha256: Option<String>,
    items: Vec<TermsConfirmItemInput>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct TermsConfirmItemInput {
    candidate_id: String,
    version: u64,
    choice: String,
    #[serde(default)]
    scope: Option<String>,
    #[serde(default)]
    target_entry_id: Option<String>,
}

struct ParsedConfirmPayload {
    operation_id: Option<OperationId>,
    target_relative_path: String,
    approved_by: String,
    expected_base_file_sha256: Option<[u8; 32]>,
    has_explicit_base_hash: bool,
    items: Vec<ApprovalSelectionItem>,
}

pub(super) fn parse(tokens: &[&OsStr], json: bool) -> Option<Decision> {
    let mut command_position = 0;
    while tokens
        .get(command_position)
        .is_some_and(|t| *t == OsStr::new("--workspace") || *t == OsStr::new("--file"))
    {
        if command_position + 1 >= tokens.len() {
            break;
        }
        command_position += 2;
    }
    let (sub_name, sub_pos) = match tokens.get(command_position)?.to_str()? {
        "terms" => (
            tokens.get(command_position + 1).and_then(|t| t.to_str()),
            command_position + 1,
        ),
        _ => return None,
    };
    let command = match sub_name {
        Some("list") => "terms list",
        Some("confirm") => "terms confirm",
        _ => return Some(invalid_arguments_for(json, Some("terms"))),
    };
    let _ = sub_pos;
    let invalid = || Some(invalid_arguments_for(json, Some(command)));

    let mut workspace = None;
    let mut file = None;
    let mut positional = Vec::new();
    let mut arguments = tokens.iter().copied();
    while let Some(token) = arguments.next() {
        let option = match token.to_str() {
            Some("--workspace") => &mut workspace,
            Some("--file") if command == "terms confirm" => &mut file,
            Some(flag) if flag.starts_with('-') => return invalid(),
            _ => {
                positional.push(token);
                continue;
            }
        };
        let Some(value) = arguments.next() else {
            return invalid();
        };
        if option.is_some() || value.is_empty() || is_option_like_path(value) {
            return invalid();
        }
        *option = Some(value);
    }

    // Require explicit `--workspace <path>`; never guess CWD (ADR-008 / P03-PR-11).
    let Some(workspace) = workspace else {
        return invalid();
    };
    let action = match (positional.as_slice(), command) {
        ([root, sub], "terms list")
            if *root == OsStr::new("terms") && *sub == OsStr::new("list") && file.is_none() =>
        {
            TermsAction::List
        }
        ([root, sub], "terms confirm")
            if *root == OsStr::new("terms") && *sub == OsStr::new("confirm") =>
        {
            let Some(json_file) = file else {
                return invalid();
            };
            TermsAction::Confirm(PathBuf::from(json_file))
        }
        _ => return invalid(),
    };
    Some(Decision::Terms(TermsCommand {
        workspace: PathBuf::from(workspace),
        action,
        json,
    }))
}

pub(crate) fn run(command: TermsCommand) -> (i32, String, String) {
    match &command.action {
        TermsAction::List => run_list(&command),
        TermsAction::Confirm(file_path) => run_confirm(&command, file_path),
    }
}

fn run_list(command: &TermsCommand) -> (i32, String, String) {
    let command_name = command.action.canonical();
    let approval = SqliteApprovalRepository::open(&command.workspace);
    let metadata = match approval.read_workspace_metadata() {
        Ok(m) => m,
        Err(err) => return render_service_error(command_name, command.json, &err),
    };
    let candidates = match approval.list_candidates(&metadata.series.id) {
        Ok(c) => c,
        Err(err) => return render_service_error(command_name, command.json, &err),
    };
    let pending_intents = match approval.list_pending_approval_intents(&metadata.series.id) {
        Ok(i) => i,
        Err(err) => return render_service_error(command_name, command.json, &err),
    };

    if command.json {
        let mut envelope = base_envelope(command_name, "complete");
        envelope.result = Some(json!({
            "series_id": metadata.series.id.as_str(),
            "current_generation": metadata.current_generation.as_str(),
            "candidates": candidates.iter().map(candidate_to_json).collect::<Vec<_>>(),
            "pending_intents": pending_intents.iter().map(intent_summary_to_json).collect::<Vec<_>>(),
        }));
        return (0, serialize_envelope(&envelope), String::new());
    }

    let mut out = format!(
        "Bộ truyện: {}\nGeneration: {}\nĐề xuất: {}\nIntent chờ đồng bộ: {}\n",
        metadata.series.id.as_str(),
        metadata.current_generation.as_str(),
        candidates.len(),
        pending_intents.len()
    );
    for c in &candidates {
        out.push_str(&format!(
            "- {} (v{}, {}, {}): {} [{} vị trí]\n",
            c.candidate_id.as_str(),
            c.version,
            c.category.as_str(),
            c.status.as_str(),
            c.lookup_term,
            c.occurrence_count()
        ));
    }
    for intent in &pending_intents {
        out.push_str(&format!(
            "- intent {} ({}, {} mục): {}\n",
            intent.operation_id.as_str(),
            intent.status.as_str(),
            intent.items.len(),
            intent.target_relative_path
        ));
    }
    (0, out, String::new())
}

fn run_confirm(command: &TermsCommand, file_path: &Path) -> (i32, String, String) {
    let command_name = command.action.canonical();

    // Step 1: Parse and validate `--file <json>` strictly BEFORE touching workspace/DB (exit 2 on error).
    let parsed = match read_and_parse_confirm_file(file_path) {
        Ok(p) => p,
        Err((code, message)) => {
            return render_error_exit(
                command_name,
                command.json,
                2,
                "failed",
                code,
                message,
                Some("provide_arguments"),
            );
        }
    };

    // Step 2: Open workspace explicitly (exit 3 on IO/DB/corruption errors).
    let metadata = match SqliteWorkspaceRepository.open(&command.workspace) {
        Ok(m) => m,
        Err(err) => return render_workspace_error(command_name, command.json, &err),
    };
    let approval = SqliteApprovalRepository::open(&command.workspace);
    let shared_roots = match load_shared_library_roots(&command.workspace, &metadata.series.id) {
        Ok(roots) => roots,
        Err(()) => {
            return render_error_exit(
                command_name,
                command.json,
                3,
                "failed",
                "terms.storage_failed",
                "Không thể đọc danh sách thư viện chung của workspace.",
                Some("check_storage_and_retry"),
            );
        }
    };

    let operation_id = parsed
        .operation_id
        .clone()
        .unwrap_or_else(|| derive_deterministic_operation_id(&metadata.series.id, &parsed));

    // Step 3: Idempotent replay / pending reconciliation check BEFORE base-file hash/generation check (TC13e).
    match approval.get_approval_intent(&operation_id) {
        Ok(Some(existing)) => {
            if !intent_matches_confirm_payload(&existing, &metadata.series.id, &parsed) {
                return render_error_exit(
                    command_name,
                    command.json,
                    4,
                    "conflict",
                    "terms.operation_conflict",
                    "Mã thao tác đã được dùng cho một danh sách xác nhận khác.",
                    Some("review_pending"),
                );
            }
            return publish_and_render(
                command_name,
                command.json,
                &approval,
                &operation_id,
                &shared_roots,
                existing.status != ApprovalIntentStatus::PendingSync,
            );
        }
        Ok(None) => {}
        Err(err) => return render_service_error(command_name, command.json, &err),
    }

    // Step 4: Resolve expected base file hash (use explicit hash if provided, otherwise validate target before reading).
    let expected_base_sha = if parsed.has_explicit_base_hash {
        parsed.expected_base_file_sha256
    } else {
        match approval
            .read_validated_local_skill_base_sha256(&parsed.target_relative_path, &shared_roots)
        {
            Ok(hash) => hash,
            Err(err) => return render_service_error(command_name, command.json, &err),
        }
    };

    let result_generation = derive_result_generation(&metadata.current_generation, &operation_id);
    let request = ApprovalBatchRequest {
        series_id: metadata.series.id.clone(),
        operation_id: operation_id.clone(),
        expected_parent_generation: metadata.current_generation,
        result_generation,
        target_relative_path: parsed.target_relative_path.clone(),
        expected_base_file_sha256: expected_base_sha,
        approved_by: parsed.approved_by.clone(),
        items: parsed.items,
    };

    // Step 5: Atomic batch preflight + durable intent write (`pending_sync`).
    let batch_outcome = match approval.confirm_approval_batch(request, &shared_roots, &[]) {
        Ok(o) => o,
        Err(ApprovalServiceError::OperationIdPayloadMismatch(_)) => {
            return render_error_exit(
                command_name,
                command.json,
                4,
                "conflict",
                "terms.operation_conflict",
                "Mã thao tác đã được dùng cho một danh sách xác nhận khác.",
                Some("review_pending"),
            );
        }
        Err(ApprovalServiceError::InvalidTargetPath(_)) => {
            return render_error_exit(
                command_name,
                command.json,
                4,
                "conflict",
                "terms.invalid_target",
                "Đường dẫn tệp Skill đích không hợp lệ hoặc nằm ngoài workspace.",
                Some("review_pending"),
            );
        }
        Err(err) => return render_service_error(command_name, command.json, &err),
    };

    match batch_outcome.kind {
        ApprovalOutcomeKind::Rejected => {
            let issues: Vec<(&'static str, String)> = batch_outcome
                .issues
                .iter()
                .map(sanitize_preflight_issue)
                .collect();
            let issue_count = issues.len();
            if command.json {
                let envelope = OwnedEnvelope {
                    schema_version: 1,
                    command: Some(command_name.to_owned()),
                    state: "conflict",
                    task_id: None,
                    scope: Some(workspace_scope_json()),
                    result: Some(json!({
                        "sync_status": "rejected",
                        "replayed": false,
                        "intent_id": Value::Null,
                        "item_count": 0,
                        "issues_count": issue_count,
                    })),
                    issues: issues
                        .iter()
                        .map(|(code, msg)| OwnedIssue {
                            code,
                            severity: "error",
                            message: msg.clone(),
                        })
                        .collect(),
                    next_action: Some("review_pending"),
                };
                let stderr =
                    "Nhóm xác nhận bị từ chối do xung đột hoặc dữ liệu không hợp lệ.\n".to_owned();
                (4, serialize_owned_envelope(&envelope), stderr)
            } else {
                let mut stderr = String::from("Nhóm xác nhận bị từ chối.\n");
                for (_, msg) in issues {
                    stderr.push_str("- ");
                    stderr.push_str(&msg);
                    stderr.push('\n');
                }
                (4, String::new(), stderr)
            }
        }
        ApprovalOutcomeKind::PendingSkillSync
        | ApprovalOutcomeKind::Activated
        | ApprovalOutcomeKind::ConflictNeedsReview => publish_and_render(
            command_name,
            command.json,
            &approval,
            &operation_id,
            &shared_roots,
            batch_outcome.replayed,
        ),
    }
}

fn publish_and_render(
    command_name: &str,
    json_mode: bool,
    approval: &SqliteApprovalRepository,
    operation_id: &OperationId,
    shared_roots: &[PathBuf],
    prior_replayed: bool,
) -> (i32, String, String) {
    match approval.publish_skill_intent(
        operation_id,
        shared_roots,
        &[],
        SkillPublishHooks::default(),
    ) {
        Ok(outcome) => {
            let replayed = prior_replayed || outcome.replayed;
            let item_count = outcome.intent.items.len();
            let intent_id = outcome.intent.operation_id.as_str();
            let target_path = outcome.intent.target_relative_path.as_str();
            match outcome.kind {
                ApprovalOutcomeKind::Activated => {
                    if json_mode {
                        let mut envelope = base_envelope(command_name, "complete");
                        envelope.result = Some(json!({
                            "sync_status": "activated",
                            "replayed": replayed,
                            "intent_id": intent_id,
                            "target_path": target_path,
                            "item_count": item_count,
                            "activated_generation_id": outcome.intent.activated_generation_id.as_ref().map(GenerationId::as_str),
                        }));
                        return (0, serialize_envelope(&envelope), String::new());
                    }
                    let msg = if replayed {
                        format!("Nhóm {intent_id} đã được kích hoạt trước đó ({item_count} mục).\n")
                    } else {
                        format!("Đã xác nhận và kích hoạt {item_count} mục ({intent_id}).\n")
                    };
                    (0, msg, String::new())
                }
                ApprovalOutcomeKind::PendingSkillSync => {
                    let message = "Đã nhận xác nhận, đang chờ đồng bộ tệp Skill.";
                    if json_mode {
                        let mut envelope = base_envelope(command_name, "incomplete");
                        envelope.result = Some(json!({
                            "sync_status": "pending_skill_sync",
                            "replayed": replayed,
                            "intent_id": intent_id,
                            "target_path": target_path,
                            "item_count": item_count,
                        }));
                        envelope.issues.push(Issue {
                            code: "terms.pending_skill_sync",
                            severity: "warning",
                            message,
                        });
                        envelope.next_action = Some("reconcile_skill_sync");
                        return (7, serialize_envelope(&envelope), format!("{message}\n"));
                    }
                    (7, String::new(), format!("{message} ({intent_id})\n"))
                }
                ApprovalOutcomeKind::ConflictNeedsReview | ApprovalOutcomeKind::Rejected => {
                    let detail = outcome.detail.unwrap_or_else(|| {
                        "Tệp Skill hoặc đề xuất có xung đột cần xem lại.".to_owned()
                    });
                    if json_mode {
                        let envelope = OwnedEnvelope {
                            schema_version: 1,
                            command: Some(command_name.to_owned()),
                            state: "conflict",
                            task_id: None,
                            scope: Some(workspace_scope_json()),
                            result: Some(json!({
                                "sync_status": "conflict_needs_review",
                                "replayed": replayed,
                                "intent_id": intent_id,
                                "target_path": target_path,
                                "item_count": item_count,
                                "overlapping_entry_ids": outcome.overlapping_entry_ids.iter().map(ScopeIdentifier::as_str).collect::<Vec<_>>(),
                            })),
                            issues: vec![OwnedIssue {
                                code: "terms.skill_conflict",
                                severity: "error",
                                message: detail.clone(),
                            }],
                            next_action: Some("resolve_skill_conflict"),
                        };
                        return (
                            4,
                            serialize_owned_envelope(&envelope),
                            "Tệp Skill có xung đột cần xem lại; dữ liệu trên đĩa được giữ nguyên.\n".to_owned(),
                        );
                    }
                    (
                        4,
                        String::new(),
                        format!("Xung đột khi đồng bộ Skill ({intent_id}): {detail}\n"),
                    )
                }
            }
        }
        Err(ApprovalServiceError::Io(_)) | Err(ApprovalServiceError::Interrupted(_)) => {
            // Intent is already durably persisted in SQLite; return ADR-008 exit 7 (`incomplete`).
            let intent_info = approval.get_approval_intent(operation_id).ok().flatten();
            let item_count = intent_info.as_ref().map_or(0, |i| i.items.len());
            let target_path = intent_info.as_ref().map_or(DEFAULT_TARGET_SKILL_PATH, |i| {
                i.target_relative_path.as_str()
            });
            let message = "Đã lưu intent xác nhận nhưng chưa ghi được tệp Skill; hãy chạy lại lệnh sau khi giải phóng tệp.";
            if json_mode {
                let mut envelope = base_envelope(command_name, "incomplete");
                envelope.result = Some(json!({
                    "sync_status": "pending_skill_sync",
                    "replayed": prior_replayed,
                    "intent_id": operation_id.as_str(),
                    "target_path": target_path,
                    "item_count": item_count,
                }));
                envelope.issues.push(Issue {
                    code: "terms.pending_skill_sync",
                    severity: "warning",
                    message,
                });
                envelope.next_action = Some("reconcile_skill_sync");
                return (7, serialize_envelope(&envelope), format!("{message}\n"));
            }
            (
                7,
                String::new(),
                format!("{message} ({})\n", operation_id.as_str()),
            )
        }
        Err(err) => render_service_error(command_name, json_mode, &err),
    }
}

fn read_and_parse_confirm_file(
    path: &Path,
) -> Result<ParsedConfirmPayload, (&'static str, &'static str)> {
    let meta = fs::metadata(path).map_err(|_| {
        (
            "terms.confirm_file_unreadable",
            "Không thể đọc tệp JSON xác nhận thuật ngữ.",
        )
    })?;
    if !meta.is_file() || meta.len() > MAX_CONFIRM_JSON_BYTES {
        return Err((
            "terms.confirm_file_invalid",
            "Tệp JSON xác nhận không hợp lệ hoặc vượt quá giới hạn kích thước.",
        ));
    }
    let bytes = fs::read(path).map_err(|_| {
        (
            "terms.confirm_file_unreadable",
            "Không thể đọc tệp JSON xác nhận thuật ngữ.",
        )
    })?;
    let input: TermsConfirmInput = serde_json::from_slice(&bytes).map_err(|_| {
        (
            "terms.confirm_json_invalid",
            "Nội dung tệp xác nhận không đúng cú pháp hoặc chứa trường không được hỗ trợ.",
        )
    })?;
    if input.schema_version != 1 {
        return Err((
            "terms.confirm_schema_unsupported",
            "Phiên bản schema tệp xác nhận chưa được hỗ trợ (cần schema_version = 1).",
        ));
    }
    let operation_id = input
        .operation_id
        .as_deref()
        .map(|raw| {
            OperationId::parse(raw.trim()).map_err(|_| {
                (
                    "terms.invalid_operation_id",
                    "operation_id phải gồm đúng 32 ký tự hex chữ thường.",
                )
            })
        })
        .transpose()?;
    let target_relative_path = input
        .target_path
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| DEFAULT_TARGET_SKILL_PATH.to_owned());
    let approved_by = input
        .approved_by
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| DEFAULT_APPROVER.to_owned());
    let has_explicit_base_hash = input.expected_base_file_sha256.is_some();
    let expected_base_file_sha256 = input
        .expected_base_file_sha256
        .as_deref()
        .map(|hex| {
            let trimmed = hex.trim();
            if trimmed.len() != 64 || !trimmed.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err((
                    "terms.invalid_base_hash",
                    "expected_base_file_sha256 phải gồm đúng 64 ký tự hex.",
                ));
            }
            ObjectHash::parse(&trimmed.to_ascii_lowercase())
                .map(|h| *h.as_bytes())
                .map_err(|_| {
                    (
                        "terms.invalid_base_hash",
                        "expected_base_file_sha256 không hợp lệ.",
                    )
                })
        })
        .transpose()?;

    if input.items.is_empty() {
        return Err((
            "terms.confirm_items_empty",
            "Danh sách items trong tệp xác nhận không được rỗng.",
        ));
    }
    let mut items = Vec::with_capacity(input.items.len());
    for raw in input.items {
        let candidate_id = ScopeIdentifier::parse(raw.candidate_id.trim()).map_err(|_| {
            (
                "terms.invalid_candidate_id",
                "Một candidate_id trong tệp xác nhận không hợp lệ.",
            )
        })?;
        if raw.version < 1 {
            return Err((
                "terms.invalid_candidate_version",
                "version của đề xuất phải lớn hơn hoặc bằng 1.",
            ));
        }
        let chosen_option_id = raw.choice.trim().to_owned();
        if chosen_option_id.is_empty() {
            return Err((
                "terms.invalid_choice",
                "choice của đề xuất không được để trống.",
            ));
        }
        let scope = match raw.scope.as_deref().map(str::trim) {
            None | Some("") | Some("whole_series") | Some("Toàn bộ bộ truyện") => {
                LocalSkillScope::WholeSeries
            }
            Some(explicit) => LocalSkillScope::Explicit(explicit.to_owned()),
        };
        let target_entry_id = raw
            .target_entry_id
            .as_deref()
            .map(|s| {
                ScopeIdentifier::parse(s.trim()).map_err(|_| {
                    (
                        "terms.invalid_target_entry_id",
                        "target_entry_id trong tệp xác nhận không hợp lệ.",
                    )
                })
            })
            .transpose()?;
        items.push(ApprovalSelectionItem {
            candidate_id,
            expected_version: raw.version,
            chosen_option_id,
            scope,
            target_entry_id,
        });
    }

    Ok(ParsedConfirmPayload {
        operation_id,
        target_relative_path,
        approved_by,
        expected_base_file_sha256,
        has_explicit_base_hash,
        items,
    })
}

fn intent_matches_confirm_payload(
    existing: &ApprovalIntentRecord,
    series_id: &SeriesId,
    parsed: &ParsedConfirmPayload,
) -> bool {
    if &existing.series_id != series_id
        || existing.target_relative_path != parsed.target_relative_path
        || existing.approved_by != parsed.approved_by
        || existing.items.len() != parsed.items.len()
    {
        return false;
    }
    if parsed.has_explicit_base_hash
        && existing.base_file_sha256 != parsed.expected_base_file_sha256
    {
        return false;
    }
    existing.items.iter().zip(&parsed.items).all(|(ex, req)| {
        ex.candidate_id == req.candidate_id
            && ex.candidate_version == req.expected_version
            && ex.chosen_option_id == req.chosen_option_id
            && scope_canonical_key(&ex.entry.scope) == scope_canonical_key(&req.scope)
            && match &req.target_entry_id {
                Some(eid) => &ex.entry.id == eid,
                None => true,
            }
    })
}

fn derive_deterministic_operation_id(
    series_id: &SeriesId,
    parsed: &ParsedConfirmPayload,
) -> OperationId {
    let mut buf = Vec::new();
    buf.extend_from_slice(b"nt-p03-cli-terms-confirm-v1\0");
    buf.extend_from_slice(series_id.as_str().as_bytes());
    buf.push(0);
    buf.extend_from_slice(parsed.target_relative_path.as_bytes());
    buf.push(0);
    buf.extend_from_slice(parsed.approved_by.as_bytes());
    buf.push(0);
    match parsed.expected_base_file_sha256 {
        Some(h) => {
            buf.push(1);
            buf.extend_from_slice(&h);
        }
        None => buf.push(0),
    }
    for item in &parsed.items {
        buf.extend_from_slice(item.candidate_id.as_str().as_bytes());
        buf.push(0);
        buf.extend_from_slice(&item.expected_version.to_be_bytes());
        buf.extend_from_slice(item.chosen_option_id.as_bytes());
        buf.push(0);
        buf.extend_from_slice(scope_canonical_key(&item.scope).as_bytes());
        buf.push(0);
        if let Some(eid) = &item.target_entry_id {
            buf.extend_from_slice(eid.as_str().as_bytes());
        }
        buf.push(0);
    }
    let hex = ObjectHash::from_bytes(sha256_bytes(&buf)).to_hex();
    OperationId::parse(&hex[..32]).expect("32 lowercase hex is valid OperationId")
}

fn derive_result_generation(parent: &GenerationId, operation_id: &OperationId) -> GenerationId {
    let mut buf = Vec::new();
    buf.extend_from_slice(b"nt-p03-cli-terms-gen-v1\0");
    buf.extend_from_slice(parent.as_str().as_bytes());
    buf.push(0);
    buf.extend_from_slice(operation_id.as_str().as_bytes());
    let hex = ObjectHash::from_bytes(sha256_bytes(&buf)).to_hex();
    GenerationId::parse(&hex[..32]).expect("32 lowercase hex is valid GenerationId")
}

fn load_shared_library_roots(workspace: &Path, series_id: &SeriesId) -> Result<Vec<PathBuf>, ()> {
    let skill_repo = SqliteSeriesSkillRepository::open(workspace).map_err(|_| ())?;
    let selections = skill_repo
        .list_shared_selections(series_id)
        .map_err(|_| ())?;
    let mut roots = Vec::new();
    for sel in selections {
        let p = sel.canonical_path;
        if !roots.contains(&p) {
            roots.push(p);
        }
    }
    Ok(roots)
}

fn sanitize_preflight_issue(issue: &ApprovalPreflightIssue) -> (&'static str, String) {
    match &issue.code {
        ApprovalPreflightIssueCode::EmptyBatch => (
            "terms.empty_batch",
            "Danh sách xác nhận không được rỗng.".to_owned(),
        ),
        ApprovalPreflightIssueCode::DuplicateCandidateId => {
            ("terms.duplicate_candidate", issue.message.clone())
        }
        ApprovalPreflightIssueCode::CandidateNotFound => {
            ("terms.candidate_not_found", issue.message.clone())
        }
        ApprovalPreflightIssueCode::CrossSeriesMismatch => {
            ("terms.cross_series", issue.message.clone())
        }
        ApprovalPreflightIssueCode::StaleCandidateVersion { .. } => {
            ("terms.stale_candidate", issue.message.clone())
        }
        ApprovalPreflightIssueCode::CandidateNotApprovable { .. } => {
            ("terms.candidate_not_approvable", issue.message.clone())
        }
        ApprovalPreflightIssueCode::InvalidChoiceOption => {
            ("terms.invalid_choice", issue.message.clone())
        }
        ApprovalPreflightIssueCode::DuplicateTargetEntryId => {
            ("terms.duplicate_target_entry_id", issue.message.clone())
        }
        ApprovalPreflightIssueCode::IncompletePayload => {
            ("terms.incomplete_payload", issue.message.clone())
        }
        ApprovalPreflightIssueCode::ScopeMismatch { .. } => {
            ("terms.scope_mismatch", issue.message.clone())
        }
        ApprovalPreflightIssueCode::IntraBatchConflict { .. } => {
            ("terms.intrabatch_conflict", issue.message.clone())
        }
        ApprovalPreflightIssueCode::ActiveRuleConflict { .. } => {
            ("terms.active_rule_conflict", issue.message.clone())
        }
        ApprovalPreflightIssueCode::InvalidTargetPath => (
            "terms.invalid_target",
            "Đường dẫn tệp Skill đích không hợp lệ hoặc nằm ngoài workspace.".to_owned(),
        ),
        ApprovalPreflightIssueCode::TargetIsSharedLibrary => (
            "terms.target_is_shared_library",
            "Từ chối ghi đè thư viện chung chỉ đọc.".to_owned(),
        ),
        ApprovalPreflightIssueCode::TargetBelongsToOtherSeries => (
            "terms.target_other_series",
            "Từ chối ghi sang tệp Skill thuộc bộ truyện khác.".to_owned(),
        ),
        ApprovalPreflightIssueCode::BaseFileHashMismatch { .. } => (
            "terms.base_hash_mismatch",
            "Tệp Skill nền trên đĩa đã thay đổi so với hash đã chọn.".to_owned(),
        ),
        ApprovalPreflightIssueCode::InvalidApprover => (
            "terms.invalid_approver",
            "Thiếu người xác nhận duyệt hợp lệ.".to_owned(),
        ),
    }
}

fn candidate_to_json(c: &CandidateRecord) -> Value {
    json!({
        "candidate_id": c.candidate_id.as_str(),
        "version": c.version,
        "category": c.category.as_str(),
        "status": c.status.as_str(),
        "lookup_term": c.lookup_term,
        "meaning_key": c.meaning_key,
        "scope": c.scope.display_label(),
        "selected_option_id": c.selected_option_id,
        "occurrence_count": c.occurrence_count(),
        "choices": c.choices.iter().map(|ch| json!({
            "option_id": ch.option_id,
            "label": ch.label,
            "translated_value": ch.translated_value,
        })).collect::<Vec<_>>(),
    })
}

fn intent_summary_to_json(intent: &ApprovalIntentRecord) -> Value {
    let status = match intent.status {
        ApprovalIntentStatus::PendingSync => "pending_skill_sync",
        ApprovalIntentStatus::ConflictNeedsReview => "conflict_needs_review",
        ApprovalIntentStatus::Activated => "activated",
    };
    json!({
        "intent_id": intent.operation_id.as_str(),
        "status": status,
        "target_path": intent.target_relative_path,
        "item_count": intent.items.len(),
    })
}

fn workspace_scope_json() -> Value {
    json!({
        "kind": "workspace",
        "volume_ids": [],
        "chapter_ids": []
    })
}

fn base_envelope(command_name: &str, state: &'static str) -> ErrorEnvelope {
    ErrorEnvelope {
        schema_version: 1,
        command: Some(command_name.to_owned()),
        state,
        task_id: None,
        scope: Some(workspace_scope_json()),
        result: None,
        issues: Vec::new(),
        next_action: None,
    }
}

#[derive(serde::Serialize)]
struct OwnedEnvelope {
    schema_version: u8,
    command: Option<String>,
    state: &'static str,
    task_id: Option<String>,
    scope: Option<Value>,
    result: Option<Value>,
    issues: Vec<OwnedIssue>,
    next_action: Option<&'static str>,
}

#[derive(serde::Serialize)]
struct OwnedIssue {
    code: &'static str,
    severity: &'static str,
    message: String,
}

fn serialize_envelope(envelope: &ErrorEnvelope) -> String {
    let mut s = serde_json::to_string(envelope).expect("terms envelope is serializable");
    s.push('\n');
    s
}

fn serialize_owned_envelope(envelope: &OwnedEnvelope) -> String {
    let mut s = serde_json::to_string(envelope).expect("terms envelope is serializable");
    s.push('\n');
    s
}

fn render_workspace_error(
    command_name: &str,
    json_mode: bool,
    error: &WorkspaceError,
) -> (i32, String, String) {
    let (code, message, next_action) = workspace_issue(error);
    render_error_exit(
        command_name,
        json_mode,
        3,
        "failed",
        code,
        message,
        next_action,
    )
}

fn render_service_error(
    command_name: &str,
    json_mode: bool,
    error: &ApprovalServiceError,
) -> (i32, String, String) {
    match error {
        ApprovalServiceError::Workspace(ws_err) => {
            render_workspace_error(command_name, json_mode, ws_err)
        }
        ApprovalServiceError::OperationIdPayloadMismatch(_) => render_error_exit(
            command_name,
            json_mode,
            4,
            "conflict",
            "terms.operation_conflict",
            "Mã thao tác đã được dùng cho một danh sách xác nhận khác.",
            Some("review_pending"),
        ),
        ApprovalServiceError::TargetIsSharedLibrary(_) => render_error_exit(
            command_name,
            json_mode,
            4,
            "conflict",
            "terms.target_is_shared_library",
            "Từ chối ghi đè thư viện chung chỉ đọc.",
            Some("review_pending"),
        ),
        ApprovalServiceError::TargetBelongsToOtherSeries(_) => render_error_exit(
            command_name,
            json_mode,
            4,
            "conflict",
            "terms.target_other_series",
            "Từ chối ghi sang tệp Skill thuộc bộ truyện khác.",
            Some("review_pending"),
        ),
        ApprovalServiceError::InvalidTargetPath(_) => render_error_exit(
            command_name,
            json_mode,
            4,
            "conflict",
            "terms.invalid_target",
            "Đường dẫn tệp Skill đích không hợp lệ hoặc nằm ngoài workspace.",
            Some("review_pending"),
        ),
        _ => render_error_exit(
            command_name,
            json_mode,
            3,
            "failed",
            "terms.storage_failed",
            "Không thể đọc hoặc cập nhật dữ liệu thuật ngữ an toàn.",
            Some("check_storage_and_retry"),
        ),
    }
}

fn render_error_exit(
    command_name: &str,
    json_mode: bool,
    exit_code: i32,
    state: &'static str,
    code: &'static str,
    message: &'static str,
    next_action: Option<&'static str>,
) -> (i32, String, String) {
    if json_mode {
        let mut envelope = base_envelope(command_name, state);
        envelope.issues.push(Issue {
            code,
            severity: "error",
            message,
        });
        envelope.next_action = next_action;
        (
            exit_code,
            serialize_envelope(&envelope),
            format!("{message}\n"),
        )
    } else {
        (exit_code, String::new(), format!("{message}\n"))
    }
}
