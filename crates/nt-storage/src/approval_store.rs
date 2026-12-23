//! SQLite + Windows-safe file persistence for candidate aggregation (`P03-T08`),
//! atomic batch approval intents (`P03-T09`), and Skill publication/external sync/recovery
//! (`P03-T10` / `P03-D06` / `P03-D07` / `DB-16`).

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use nt_application::approval::{
    ApprovalBatchOutcome, ApprovalBatchRequest, ApprovalIntentRecord, ApprovalIntentStatus,
    ApprovalOutcomeKind, ApprovalPreflightIssue, ApprovalPreflightIssueCode, ApprovalRepository,
    ApprovalServiceError, CandidateCategory, CandidateChoiceOption, CandidateOccurrenceRecord,
    CandidateProposalSubmission, CandidateRecord, CandidateSourceKind, CandidateStatus,
    CandidateSubmitOutcome, CandidateVersionSnapshot, ExternalLocalSkillSyncOutcome, GenerationId,
    LocalSkillEntry, LocalSkillMergeOutcome, LocalSkillPayload, LocalSkillScope,
    MaterializedApprovalItem, OperationId, ScopeIdentifier, SeriesId, SharedSourceDriftItem,
    SkillPublishHooks, SkillPublishOutcome, diff_external_local_skill, preflight_approval_batch,
    render_approved_local_skill, scope_canonical_key, three_way_merge_local_skill,
    validate_candidate_evidence, verify_intent_items_in_skill_bytes,
};
use nt_application::skills::{
    ConfirmedLocalSkillDocument, SKILL_FORMAT_VERSION, parse_and_preview_local_skill, sha256_bytes,
    sha256_hex, validate_relative_workspace_path,
};
use nt_domain::approval::CandidateAggregationKey;
use nt_domain::dependency::{
    DependencyGraph, DependencyNode, DependencyNodeKind, InvalidationReason, InvalidationReport,
    RuleScope,
};
use nt_domain::revision::{RevisionId, TranslationUnitId};
use nt_domain::workspace::VolumeId;
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use sha2::{Digest, Sha256};

use crate::FileObjectStore;
use crate::dependency_store::{
    apply_invalidation_report_tx, decode_node, read_edges_tx, read_occurrences_tx,
};
use crate::generation::{hash_field, map_commit_sqlite_error, run_cas_generation_tx};
use crate::immutable_store::is_reparse_point;
use crate::outbox::{
    CheckedReplaceOutcome, replace_file_preserving_external, resolve_safe_target_path,
};
use crate::revision_codec::{decode_fields, encode_fields};
use crate::skill_store::{
    decode_local_payload, encode_local_payload, parse_section_kind, reject_if_reparse_path,
    starts_with_canonical,
};
use crate::workspace::open_read_only_workspace;

const BACKUP_DIR_NAME: &str = ".nt-skill-backups";
const PUBLISH_ACTIVATE_DOMAIN: &[u8] = b"nt-p03-approval-activate-v1";
const EXTERNAL_SYNC_DOMAIN: &[u8] = b"nt-p03-local-skill-ext-sync-v1";
static NEXT_SKILL_TEMP_NONCE: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Debug)]
pub struct SqliteApprovalRepository {
    root: PathBuf,
}

impl SqliteApprovalRepository {
    pub fn open(root: impl AsRef<Path>) -> Self {
        Self {
            root: root.as_ref().to_path_buf(),
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    fn open_rw(
        &self,
    ) -> Result<(Connection, nt_domain::workspace::WorkspaceMetadata), ApprovalServiceError> {
        let db_path = self.root.join("series.sqlite3");
        let conn = Connection::open(&db_path)
            .map_err(|e| ApprovalServiceError::StorageFailure(e.to_string()))?;
        crate::workspace::configure_existing_database(&conn)?;
        let meta = crate::workspace::validate_database(&conn)?;
        if meta.schema_version < 8 {
            return Err(ApprovalServiceError::Workspace(
                nt_application::workspace::WorkspaceError::UnsupportedFormat,
            ));
        }
        Ok((conn, meta))
    }

    fn open_ro(
        &self,
    ) -> Result<(Connection, nt_domain::workspace::WorkspaceMetadata), ApprovalServiceError> {
        let (conn, meta) = open_read_only_workspace(&self.root)?;
        if meta.schema_version < 8 {
            return Err(ApprovalServiceError::Workspace(
                nt_application::workspace::WorkspaceError::UnsupportedFormat,
            ));
        }
        Ok((conn, meta))
    }

    /// Reads workspace metadata in strict SQLite read-only mode without WAL changes or migrations.
    pub fn read_workspace_metadata(
        &self,
    ) -> Result<nt_application::workspace::WorkspaceMetadata, ApprovalServiceError> {
        let (_conn, meta) = self.open_ro()?;
        Ok(meta)
    }

    /// Validates `relative_path` against workspace containment, reparse points, and read-only
    /// shared-library roots before reading the existing local Skill file SHA-256.
    pub fn read_validated_local_skill_base_sha256(
        &self,
        relative_path: &str,
        shared_library_roots: &[PathBuf],
    ) -> Result<Option<[u8; 32]>, ApprovalServiceError> {
        let target =
            validate_local_skill_target(&self.root, relative_path, shared_library_roots, &[])?;
        match fs::read(&target) {
            Ok(bytes) => Ok(Some(sha256_bytes(&bytes))),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(err) => Err(ApprovalServiceError::Io(err.to_string())),
        }
    }
}

impl ApprovalRepository for SqliteApprovalRepository {
    fn submit_candidate(
        &self,
        submission: CandidateProposalSubmission,
    ) -> Result<CandidateSubmitOutcome, ApprovalServiceError> {
        validate_candidate_evidence(&submission.evidence)
            .map_err(ApprovalServiceError::InvalidEvidence)?;

        if let Some(sel) = submission.selected_option_id.as_deref()
            && !submission.choices.iter().any(|c| c.option_id == sel)
        {
            return Err(ApprovalServiceError::InvalidSelection(format!(
                "phương án `{sel}` không tồn tại trong danh sách lựa chọn"
            )));
        }

        let (mut conn, meta) = self.open_rw()?;
        if submission.series_id != meta.series.id {
            return Err(ApprovalServiceError::InvalidEvidence(
                "đề xuất không thuộc bộ truyện hiện tại".to_owned(),
            ));
        }

        let agg_key = CandidateAggregationKey::from_submission(&submission);
        let candidate_id = agg_key.derive_candidate_id();
        let occ_key = submission.evidence.dedup_key();
        let now_ms = current_utc_ms();

        let tx = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|e| ApprovalServiceError::StorageFailure(e.to_string()))?;

        // Check replay deduplication scoped by `(series_id, candidate_id, occurrence_key)` (TC08d / CP05-B05).
        let occ_exists: bool = tx
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM p03_candidate_occurrences WHERE series_id = ?1 AND candidate_id = ?2 AND occurrence_key = ?3)",
                (meta.series.id.as_str(), candidate_id.as_str(), occ_key.as_str()),
                |r| r.get(0),
            )
            .map_err(|e| ApprovalServiceError::StorageFailure(e.to_string()))?;

        if occ_exists {
            let record = load_candidate_tx(&tx, &meta.series.id, &candidate_id)?
                .ok_or_else(|| ApprovalServiceError::CandidateNotFound(candidate_id.clone()))?;
            tx.commit()
                .map_err(|e| ApprovalServiceError::StorageFailure(e.to_string()))?;
            return Ok(CandidateSubmitOutcome {
                candidate: record,
                deduplicated_replay: true,
                version_bumped: false,
                created_new_candidate: false,
            });
        }

        let existing = load_candidate_tx(&tx, &meta.series.id, &candidate_id)?;
        let (created_new, version_bumped) = match existing {
            None => {
                let has_meaning = submission.entity_id.is_some()
                    || submission
                        .meaning_key
                        .as_deref()
                        .is_some_and(|m| !m.trim().is_empty());
                let (status, clarification_reason) = if has_meaning {
                    (CandidateStatus::Pending, None)
                } else {
                    (
                        CandidateStatus::NeedsClarification,
                        Some("chưa xác định nghĩa hoặc thực thể".to_owned()),
                    )
                };
                let (scope_kind, scope_value) = encode_scope(&submission.scope);
                let choices_encoded = encode_choices(&submission.choices);
                let payload_encoded = submission
                    .payload_template
                    .as_ref()
                    .map(encode_local_payload);

                tx.execute(
                    "INSERT INTO p03_candidates (
                        series_id, candidate_id, version, category, lookup_term, meaning_key,
                        entity_id, scope_kind, scope_value, proposed_title, choices_encoded,
                        selected_option_id, rationale, status, clarification_reason,
                        payload_template_encoded, created_at_utc_ms, updated_at_utc_ms
                    ) VALUES (?1, ?2, 1, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?16)",
                    params![
                        meta.series.id.as_str(),
                        candidate_id.as_str(),
                        submission.category.as_str(),
                        submission.lookup_term.trim(),
                        submission.meaning_key.as_deref(),
                        submission.entity_id.as_ref().map(ScopeIdentifier::as_str),
                        scope_kind,
                        scope_value,
                        if submission.proposed_title.trim().is_empty() {
                            submission.lookup_term.trim()
                        } else {
                            submission.proposed_title.trim()
                        },
                        choices_encoded,
                        submission.selected_option_id.as_deref(),
                        submission.rationale.as_str(),
                        status.as_str(),
                        clarification_reason.as_deref(),
                        payload_encoded.as_deref(),
                        now_ms,
                    ],
                )
                .map_err(|e| ApprovalServiceError::StorageFailure(e.to_string()))?;

                tx.execute(
                    "INSERT INTO p03_candidate_versions (
                        series_id, candidate_id, version, meaning_key, entity_id,
                        scope_kind, scope_value, selected_option_id, status,
                        change_reason, recorded_at_utc_ms
                    ) VALUES (?1, ?2, 1, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                    (
                        meta.series.id.as_str(),
                        candidate_id.as_str(),
                        submission.meaning_key.as_deref(),
                        submission.entity_id.as_ref().map(ScopeIdentifier::as_str),
                        scope_kind,
                        scope_value,
                        submission.selected_option_id.as_deref(),
                        status.as_str(),
                        "initial_submission",
                        now_ms,
                    ),
                )
                .map_err(|e| ApprovalServiceError::StorageFailure(e.to_string()))?;
                (true, false)
            }
            Some(prev) => {
                if matches!(
                    prev.status,
                    CandidateStatus::Promoted | CandidateStatus::Rejected
                ) {
                    return Err(ApprovalServiceError::InvalidCandidateState(format!(
                        "đề xuất `{}` đã ở trạng thái `{}` nên không thể sửa đổi",
                        prev.candidate_id,
                        prev.status.as_str()
                    )));
                }
                // Merge any newly offered choice options without silently overwriting an existing choice.
                let mut merged_choices = prev.choices.clone();
                let mut choices_changed = false;
                for ch in &submission.choices {
                    if !merged_choices.iter().any(|c| c.option_id == ch.option_id) {
                        merged_choices.push(ch.clone());
                        choices_changed = true;
                    }
                }
                let next_selected = match (&prev.selected_option_id, &submission.selected_option_id)
                {
                    (Some(cur), Some(incoming)) if cur != incoming => Some(incoming.clone()),
                    (None, Some(incoming)) => Some(incoming.clone()),
                    (cur, _) => cur.clone(),
                };
                if let Some(sel) = next_selected.as_deref()
                    && !merged_choices.iter().any(|c| c.option_id == sel)
                {
                    return Err(ApprovalServiceError::InvalidSelection(format!(
                        "phương án `{sel}` không tồn tại trong đề xuất `{}`",
                        prev.candidate_id
                    )));
                }
                let choice_changed = next_selected != prev.selected_option_id;
                let bumped = if choice_changed {
                    let next_ver = prev.version + 1;
                    let (scope_kind, scope_value) = encode_scope(&prev.scope);
                    tx.execute(
                        "UPDATE p03_candidates
                         SET version = ?1, choices_encoded = ?2, selected_option_id = ?3, updated_at_utc_ms = ?4
                         WHERE series_id = ?5 AND candidate_id = ?6",
                        (
                            i64::try_from(next_ver).unwrap_or(i64::MAX),
                            encode_choices(&merged_choices),
                            next_selected.as_deref(),
                            now_ms,
                            meta.series.id.as_str(),
                            candidate_id.as_str(),
                        ),
                    )
                    .map_err(|e| ApprovalServiceError::StorageFailure(e.to_string()))?;
                    tx.execute(
                        "INSERT INTO p03_candidate_versions (
                            series_id, candidate_id, version, meaning_key, entity_id,
                            scope_kind, scope_value, selected_option_id, status,
                            change_reason, recorded_at_utc_ms
                        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                        (
                            meta.series.id.as_str(),
                            candidate_id.as_str(),
                            i64::try_from(next_ver).unwrap_or(i64::MAX),
                            prev.meaning_key.as_deref(),
                            prev.entity_id.as_ref().map(ScopeIdentifier::as_str),
                            scope_kind,
                            scope_value,
                            next_selected.as_deref(),
                            prev.status.as_str(),
                            "selection_updated_via_submission",
                            now_ms,
                        ),
                    )
                    .map_err(|e| ApprovalServiceError::StorageFailure(e.to_string()))?;
                    true
                } else {
                    if choices_changed {
                        tx.execute(
                            "UPDATE p03_candidates SET choices_encoded = ?1, updated_at_utc_ms = ?2
                             WHERE series_id = ?3 AND candidate_id = ?4",
                            (
                                encode_choices(&merged_choices),
                                now_ms,
                                meta.series.id.as_str(),
                                candidate_id.as_str(),
                            ),
                        )
                        .map_err(|e| ApprovalServiceError::StorageFailure(e.to_string()))?;
                    }
                    false
                };
                (false, bumped)
            }
        };

        let ev = &submission.evidence;
        tx.execute(
            "INSERT INTO p03_candidate_occurrences (
                series_id, occurrence_key, candidate_id, source_kind, evidence_id,
                volume_id, unit_id, revision_id, chapter_anchor, scene_milestone,
                canonical_path, block_id, unit_start, unit_end, epub_sha256,
                parser_version, mapping_version, quote_utf8, rationale, created_at_utc_ms
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20)",
            params![
                meta.series.id.as_str(),
                occ_key.as_str(),
                candidate_id.as_str(),
                ev.source_kind.as_str(),
                ev.evidence_id.trim(),
                ev.volume_id.as_str(),
                ev.unit_id.to_hex(),
                ev.revision_id.as_ref().map(RevisionId::as_str),
                ev.chapter_anchor.trim(),
                ev.scene_milestone.as_deref(),
                ev.canonical_path.trim(),
                ev.block_id.as_slice(),
                i64::try_from(ev.unit_start).unwrap_or(0),
                i64::try_from(ev.unit_end).unwrap_or(1),
                ev.epub_sha256.as_slice(),
                ev.parser_version.trim(),
                ev.mapping_version.as_slice(),
                ev.quote_utf8.as_str(),
                ev.rationale.as_str(),
                now_ms,
            ],
        )
        .map_err(|e| ApprovalServiceError::StorageFailure(e.to_string()))?;

        let record = load_candidate_tx(&tx, &meta.series.id, &candidate_id)?
            .ok_or_else(|| ApprovalServiceError::CandidateNotFound(candidate_id.clone()))?;
        tx.commit()
            .map_err(|e| ApprovalServiceError::StorageFailure(e.to_string()))?;

        Ok(CandidateSubmitOutcome {
            candidate: record,
            deduplicated_replay: false,
            version_bumped,
            created_new_candidate: created_new,
        })
    }

    fn update_candidate_choice(
        &self,
        series_id: &SeriesId,
        candidate_id: &ScopeIdentifier,
        selected_option_id: Option<String>,
        new_meaning_key: Option<String>,
        new_scope: Option<LocalSkillScope>,
        change_reason: &str,
    ) -> Result<CandidateRecord, ApprovalServiceError> {
        let (mut conn, meta) = self.open_rw()?;
        if series_id != &meta.series.id {
            return Err(ApprovalServiceError::CandidateNotFound(
                candidate_id.clone(),
            ));
        }
        let now_ms = current_utc_ms();
        let tx = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|e| ApprovalServiceError::StorageFailure(e.to_string()))?;

        let prev = load_candidate_tx(&tx, series_id, candidate_id)?
            .ok_or_else(|| ApprovalServiceError::CandidateNotFound(candidate_id.clone()))?;

        if matches!(
            prev.status,
            CandidateStatus::Promoted | CandidateStatus::Rejected
        ) {
            return Err(ApprovalServiceError::InvalidCandidateState(format!(
                "đề xuất `{}` đã ở trạng thái `{}` nên không thể chỉnh sửa",
                prev.candidate_id,
                prev.status.as_str()
            )));
        }

        let next_meaning = new_meaning_key.or_else(|| prev.meaning_key.clone());
        let next_scope = new_scope.unwrap_or_else(|| prev.scope.clone());
        let next_selected = selected_option_id.or_else(|| prev.selected_option_id.clone());

        if let Some(sel) = next_selected.as_deref()
            && !prev.choices.iter().any(|c| c.option_id == sel)
        {
            return Err(ApprovalServiceError::InvalidSelection(format!(
                "phương án `{sel}` không tồn tại trong đề xuất `{}`",
                prev.candidate_id
            )));
        }

        let meaning_changed = next_meaning != prev.meaning_key;
        let scope_changed = scope_canonical_key(&next_scope) != scope_canonical_key(&prev.scope);
        let choice_changed = next_selected != prev.selected_option_id;

        if !meaning_changed && !scope_changed && !choice_changed {
            tx.commit()
                .map_err(|e| ApprovalServiceError::StorageFailure(e.to_string()))?;
            return Ok(prev);
        }

        let next_ver = prev.version + 1;
        let has_meaning = prev.entity_id.is_some()
            || next_meaning
                .as_deref()
                .is_some_and(|m| !m.trim().is_empty());
        let next_status = if prev.status == CandidateStatus::NeedsClarification && has_meaning {
            CandidateStatus::Pending
        } else {
            prev.status
        };
        let next_clarification = if next_status == CandidateStatus::Pending {
            None
        } else {
            prev.clarification_reason.clone()
        };
        let (scope_kind, scope_value) = encode_scope(&next_scope);

        tx.execute(
            "UPDATE p03_candidates
             SET version = ?1, meaning_key = ?2, scope_kind = ?3, scope_value = ?4,
                 selected_option_id = ?5, status = ?6, clarification_reason = ?7, updated_at_utc_ms = ?8
             WHERE series_id = ?9 AND candidate_id = ?10",
            (
                i64::try_from(next_ver).unwrap_or(i64::MAX),
                next_meaning.as_deref(),
                scope_kind,
                scope_value,
                next_selected.as_deref(),
                next_status.as_str(),
                next_clarification.as_deref(),
                now_ms,
                series_id.as_str(),
                candidate_id.as_str(),
            ),
        )
        .map_err(|e| ApprovalServiceError::StorageFailure(e.to_string()))?;

        tx.execute(
            "INSERT INTO p03_candidate_versions (
                series_id, candidate_id, version, meaning_key, entity_id,
                scope_kind, scope_value, selected_option_id, status,
                change_reason, recorded_at_utc_ms
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            (
                series_id.as_str(),
                candidate_id.as_str(),
                i64::try_from(next_ver).unwrap_or(i64::MAX),
                next_meaning.as_deref(),
                prev.entity_id.as_ref().map(ScopeIdentifier::as_str),
                scope_kind,
                scope_value,
                next_selected.as_deref(),
                next_status.as_str(),
                if change_reason.trim().is_empty() {
                    "manual_update"
                } else {
                    change_reason.trim()
                },
                now_ms,
            ),
        )
        .map_err(|e| ApprovalServiceError::StorageFailure(e.to_string()))?;

        let updated = load_candidate_tx(&tx, series_id, candidate_id)?
            .ok_or_else(|| ApprovalServiceError::CandidateNotFound(candidate_id.clone()))?;
        tx.commit()
            .map_err(|e| ApprovalServiceError::StorageFailure(e.to_string()))?;
        Ok(updated)
    }

    fn list_candidates(
        &self,
        series_id: &SeriesId,
    ) -> Result<Vec<CandidateRecord>, ApprovalServiceError> {
        let (conn, meta) = self.open_ro()?;
        if series_id != &meta.series.id {
            return Ok(Vec::new());
        }
        let mut stmt = conn
            .prepare("SELECT candidate_id FROM p03_candidates WHERE series_id = ?1 ORDER BY created_at_utc_ms ASC, candidate_id ASC")
            .map_err(|e| ApprovalServiceError::StorageFailure(e.to_string()))?;
        let ids: Vec<String> = stmt
            .query_map([series_id.as_str()], |r| r.get(0))
            .map_err(|e| ApprovalServiceError::StorageFailure(e.to_string()))?
            .collect::<Result<_, _>>()
            .map_err(|e| ApprovalServiceError::StorageFailure(e.to_string()))?;
        let mut out = Vec::with_capacity(ids.len());
        for raw_id in ids {
            let cid = ScopeIdentifier::parse(raw_id)
                .map_err(|e| ApprovalServiceError::StorageFailure(e.to_string()))?;
            if let Some(rec) = load_candidate_conn(&conn, series_id, &cid)? {
                out.push(rec);
            }
        }
        Ok(out)
    }

    fn get_candidate(
        &self,
        series_id: &SeriesId,
        candidate_id: &ScopeIdentifier,
    ) -> Result<Option<CandidateRecord>, ApprovalServiceError> {
        let (conn, meta) = self.open_ro()?;
        if series_id != &meta.series.id {
            return Ok(None);
        }
        load_candidate_conn(&conn, series_id, candidate_id)
    }

    fn confirm_approval_batch(
        &self,
        request: ApprovalBatchRequest,
        shared_library_roots: &[PathBuf],
        other_series_roots: &[PathBuf],
    ) -> Result<ApprovalBatchOutcome, ApprovalServiceError> {
        let fingerprint = request.compute_fingerprint();

        // Check replay first before running side-effect checks.
        if let Some(existing) = self.get_approval_intent(&request.operation_id)? {
            if existing.request_fingerprint != fingerprint {
                return Err(ApprovalServiceError::OperationIdPayloadMismatch(
                    request.operation_id,
                ));
            }
            let kind = match existing.status {
                ApprovalIntentStatus::PendingSync => ApprovalOutcomeKind::PendingSkillSync,
                ApprovalIntentStatus::ConflictNeedsReview => {
                    ApprovalOutcomeKind::ConflictNeedsReview
                }
                ApprovalIntentStatus::Activated => ApprovalOutcomeKind::Activated,
            };
            return Ok(ApprovalBatchOutcome {
                kind,
                replayed: true,
                intent: Some(existing),
                issues: Vec::new(),
                next_action: kind.next_action(),
                detail: Some("đã phát lại đúng kết quả intent đã ghi".to_owned()),
            });
        }

        // Validate target path is strictly a series-local file in THIS workspace (TC10g).
        let target_path = match validate_local_skill_target(
            &self.root,
            &request.target_relative_path,
            shared_library_roots,
            other_series_roots,
        ) {
            Ok(p) => p,
            Err(ApprovalServiceError::TargetIsSharedLibrary(path)) => {
                return Ok(ApprovalBatchOutcome {
                    kind: ApprovalOutcomeKind::Rejected,
                    replayed: false,
                    intent: None,
                    issues: vec![ApprovalPreflightIssue {
                        candidate_id: None,
                        code: ApprovalPreflightIssueCode::TargetIsSharedLibrary,
                        message: format!("từ chối đích ghi thuộc thư viện chung: {path}"),
                    }],
                    next_action: ApprovalOutcomeKind::Rejected.next_action(),
                    detail: Some("thư viện chung chỉ đọc".to_owned()),
                });
            }
            Err(ApprovalServiceError::TargetBelongsToOtherSeries(path)) => {
                return Ok(ApprovalBatchOutcome {
                    kind: ApprovalOutcomeKind::Rejected,
                    replayed: false,
                    intent: None,
                    issues: vec![ApprovalPreflightIssue {
                        candidate_id: None,
                        code: ApprovalPreflightIssueCode::TargetBelongsToOtherSeries,
                        message: format!("từ chối đích ghi thuộc bộ truyện khác: {path}"),
                    }],
                    next_action: ApprovalOutcomeKind::Rejected.next_action(),
                    detail: Some("không được ghi sang workspace bộ khác".to_owned()),
                });
            }
            Err(err) => return Err(err),
        };

        let existing_disk_bytes = match fs::read(&target_path) {
            Ok(bytes) => Some(bytes),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(ApprovalServiceError::Io(e.to_string())),
        };
        let actual_base_sha = existing_disk_bytes.as_deref().map(sha256_bytes);

        let (mut conn, meta) = self.open_rw()?;
        if request.series_id != meta.series.id {
            return Ok(ApprovalBatchOutcome {
                kind: ApprovalOutcomeKind::Rejected,
                replayed: false,
                intent: None,
                issues: vec![ApprovalPreflightIssue {
                    candidate_id: None,
                    code: ApprovalPreflightIssueCode::CrossSeriesMismatch,
                    message: "series_id không khớp với workspace hiện tại".to_owned(),
                }],
                next_action: ApprovalOutcomeKind::Rejected.next_action(),
                detail: Some("sai bộ truyện".to_owned()),
            });
        }

        let tx = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|e| ApprovalServiceError::StorageFailure(e.to_string()))?;

        // Re-check replay under write lock.
        if let Some(existing) = load_intent_tx(&tx, &meta.series.id, &request.operation_id)? {
            tx.commit()
                .map_err(|e| ApprovalServiceError::StorageFailure(e.to_string()))?;
            if existing.request_fingerprint != fingerprint {
                return Err(ApprovalServiceError::OperationIdPayloadMismatch(
                    request.operation_id,
                ));
            }
            let kind = match existing.status {
                ApprovalIntentStatus::PendingSync => ApprovalOutcomeKind::PendingSkillSync,
                ApprovalIntentStatus::ConflictNeedsReview => {
                    ApprovalOutcomeKind::ConflictNeedsReview
                }
                ApprovalIntentStatus::Activated => ApprovalOutcomeKind::Activated,
            };
            return Ok(ApprovalBatchOutcome {
                kind,
                replayed: true,
                intent: Some(existing),
                issues: Vec::new(),
                next_action: kind.next_action(),
                detail: Some("đã phát lại đúng kết quả intent đã ghi".to_owned()),
            });
        }

        let candidates_map = load_all_candidates_map_tx(&tx, &meta.series.id)?;
        let active_entries = load_active_local_entries_tx(&tx, &meta.series.id)?;

        let materialized = match preflight_approval_batch(
            &request,
            &candidates_map,
            &active_entries,
            actual_base_sha,
        ) {
            Ok(items) => items,
            Err(issues) => {
                tx.commit()
                    .map_err(|e| ApprovalServiceError::StorageFailure(e.to_string()))?;
                return Ok(ApprovalBatchOutcome {
                    kind: ApprovalOutcomeKind::Rejected,
                    replayed: false,
                    intent: None,
                    issues,
                    next_action: ApprovalOutcomeKind::Rejected.next_action(),
                    detail: Some("preflight từ chối cả nhóm; chưa đổi tệp hay quy tắc".to_owned()),
                });
            }
        };

        let base_doc = match &existing_disk_bytes {
            Some(bytes) => {
                let p = parse_and_preview_local_skill(bytes)?;
                Some(ConfirmedLocalSkillDocument {
                    format_version: p.format_version,
                    series_title: p.series_title,
                    entries: p.readable,
                })
            }
            None => None,
        };
        let (_doc, _target_bytes, target_sha) =
            render_approved_local_skill(base_doc.as_ref(), "Quy ước của bộ truyện", &materialized);

        // Save base bytes backup immediately when base exists so recovery & 3-way merge always
        // have the exact base even if disk changes later before publish runs (TC10b / TC10e).
        let (backup_rel, backup_sha) =
            if let (Some(bytes), Some(sha)) = (&existing_disk_bytes, actual_base_sha) {
                let rel = save_skill_backup(&self.root, &request.operation_id, sha, bytes)?;
                (Some(rel), Some(sha))
            } else {
                (None, None)
            };

        let now_ms = current_utc_ms();
        let items_encoded = encode_materialized_items(&materialized);
        tx.execute(
            "INSERT INTO p03_approval_intents (
                series_id, operation_id, request_fingerprint, target_relative_path,
                base_file_sha256, target_file_sha256, reconciled_target_sha256,
                backup_sha256, backup_relative_path, expected_parent_generation,
                result_generation, activated_generation_id, approved_by, status,
                items_encoded, last_detail, created_at_utc_ms, updated_at_utc_ms
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, NULL, ?7, ?8, ?9, ?10, NULL, ?11, 'pending_sync', ?12, ?13, ?14, ?14)",
            (
                meta.series.id.as_str(),
                request.operation_id.as_str(),
                fingerprint.as_slice(),
                request.target_relative_path.trim(),
                actual_base_sha.as_ref().map(|s| s.as_slice()),
                target_sha.as_slice(),
                backup_sha.as_ref().map(|s| s.as_slice()),
                backup_rel.as_deref(),
                request.expected_parent_generation.as_str(),
                request.result_generation.as_str(),
                request.approved_by.trim(),
                items_encoded.as_str(),
                "Đã nhận xác nhận, chờ đồng bộ Skill",
                now_ms,
            ),
        )
        .map_err(|e| ApprovalServiceError::StorageFailure(e.to_string()))?;

        let intent = load_intent_tx(&tx, &meta.series.id, &request.operation_id)?
            .ok_or_else(|| ApprovalServiceError::IntentNotFound(request.operation_id.clone()))?;
        tx.commit()
            .map_err(|e| ApprovalServiceError::StorageFailure(e.to_string()))?;

        Ok(ApprovalBatchOutcome {
            kind: ApprovalOutcomeKind::PendingSkillSync,
            replayed: false,
            intent: Some(intent),
            issues: Vec::new(),
            next_action: ApprovalOutcomeKind::PendingSkillSync.next_action(),
            detail: Some("Đã nhận xác nhận, chờ đồng bộ Skill".to_owned()),
        })
    }

    fn get_approval_intent(
        &self,
        operation_id: &OperationId,
    ) -> Result<Option<ApprovalIntentRecord>, ApprovalServiceError> {
        let (conn, meta) = self.open_ro()?;
        load_intent_conn(&conn, &meta.series.id, operation_id)
    }

    fn list_pending_approval_intents(
        &self,
        series_id: &SeriesId,
    ) -> Result<Vec<ApprovalIntentRecord>, ApprovalServiceError> {
        let (conn, meta) = self.open_ro()?;
        if series_id != &meta.series.id {
            return Ok(Vec::new());
        }
        let mut stmt = conn
            .prepare(
                "SELECT operation_id FROM p03_approval_intents
                 WHERE series_id = ?1 AND status = 'pending_sync'
                 ORDER BY created_at_utc_ms ASC, operation_id ASC",
            )
            .map_err(|e| ApprovalServiceError::StorageFailure(e.to_string()))?;
        let ops: Vec<String> = stmt
            .query_map([series_id.as_str()], |r| r.get(0))
            .map_err(|e| ApprovalServiceError::StorageFailure(e.to_string()))?
            .collect::<Result<_, _>>()
            .map_err(|e| ApprovalServiceError::StorageFailure(e.to_string()))?;
        let mut out = Vec::with_capacity(ops.len());
        for raw in ops {
            let oid = OperationId::parse(raw)
                .map_err(|e| ApprovalServiceError::StorageFailure(e.to_string()))?;
            if let Some(rec) = load_intent_conn(&conn, series_id, &oid)? {
                out.push(rec);
            }
        }
        Ok(out)
    }

    fn publish_skill_intent(
        &self,
        operation_id: &OperationId,
        shared_library_roots: &[PathBuf],
        other_series_roots: &[PathBuf],
        mut hooks: SkillPublishHooks<'_>,
    ) -> Result<SkillPublishOutcome, ApprovalServiceError> {
        let intent = self
            .get_approval_intent(operation_id)?
            .ok_or_else(|| ApprovalServiceError::IntentNotFound(operation_id.clone()))?;

        if intent.status == ApprovalIntentStatus::Activated {
            return Ok(SkillPublishOutcome {
                kind: ApprovalOutcomeKind::Activated,
                replayed: true,
                intent,
                preserved_external_entry_ids: Vec::new(),
                overlapping_entry_ids: Vec::new(),
                next_action: ApprovalOutcomeKind::Activated.next_action(),
                detail: Some("nhóm đã được kích hoạt trước đó; không kích hoạt lặp".to_owned()),
            });
        }
        if intent.status == ApprovalIntentStatus::ConflictNeedsReview {
            return Ok(SkillPublishOutcome {
                kind: ApprovalOutcomeKind::ConflictNeedsReview,
                replayed: true,
                detail: intent.last_detail.clone(),
                intent,
                preserved_external_entry_ids: Vec::new(),
                overlapping_entry_ids: Vec::new(),
                next_action: ApprovalOutcomeKind::ConflictNeedsReview.next_action(),
            });
        }

        let target_path = validate_local_skill_target(
            &self.root,
            &intent.target_relative_path,
            shared_library_roots,
            other_series_roots,
        )?;

        // CP05-B01: Revalidate candidate versions, statuses, and scopes BEFORE touching disk!
        if let Some(reason) = self.check_intent_candidates_drift(&intent.series_id, &intent)? {
            let updated =
                self.mark_intent_conflict(&intent.series_id, operation_id, None, None, &reason)?;
            return Ok(SkillPublishOutcome {
                kind: ApprovalOutcomeKind::ConflictNeedsReview,
                replayed: false,
                intent: updated,
                preserved_external_entry_ids: Vec::new(),
                overlapping_entry_ids: Vec::new(),
                next_action: ApprovalOutcomeKind::ConflictNeedsReview.next_action(),
                detail: Some(reason),
            });
        }

        if let Some(hook) = hooks.after_intent_before_file.as_deref_mut() {
            hook(&intent)?;
        }

        let expected_final_sha = intent
            .reconciled_target_sha256
            .unwrap_or(intent.target_file_sha256);
        let disk_bytes_opt = match fs::read(&target_path) {
            Ok(b) => Some(b),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(ApprovalServiceError::Io(e.to_string())),
        };
        let disk_sha_opt = disk_bytes_opt.as_deref().map(sha256_bytes);

        let mut preserved_external = Vec::new();
        let mut active_expected_sha = expected_final_sha;

        if disk_sha_opt != Some(expected_final_sha) {
            // Need to write (or 3-way merge) target file safely.
            let base_bytes = load_base_backup_bytes(&self.root, &intent)?;
            let write_bytes = match disk_bytes_opt.as_deref() {
                None => {
                    if intent.base_file_sha256.is_some() {
                        // Expected base file disappeared outside the app -> hold for review.
                        let reason = "tệp Skill nền bị xóa bên ngoài trước khi đồng bộ".to_owned();
                        let updated = self.mark_intent_conflict(
                            &intent.series_id,
                            operation_id,
                            None,
                            None,
                            &reason,
                        )?;
                        return Ok(SkillPublishOutcome {
                            kind: ApprovalOutcomeKind::ConflictNeedsReview,
                            replayed: false,
                            intent: updated,
                            preserved_external_entry_ids: Vec::new(),
                            overlapping_entry_ids: Vec::new(),
                            next_action: ApprovalOutcomeKind::ConflictNeedsReview.next_action(),
                            detail: Some(reason),
                        });
                    }
                    let (_, bytes, sha) =
                        render_approved_local_skill(None, "Quy ước của bộ truyện", &intent.items);
                    if sha != expected_final_sha {
                        return Err(ApprovalServiceError::StorageFailure(
                            "hash tệp Skill dựng lại không khớp intent".to_owned(),
                        ));
                    }
                    bytes
                }
                Some(disk_bytes) => {
                    let disk_sha = sha256_bytes(disk_bytes);
                    match three_way_merge_local_skill(
                        base_bytes.as_deref(),
                        disk_bytes,
                        "Quy ước của bộ truyện",
                        &intent.items,
                    ) {
                        LocalSkillMergeOutcome::CleanFastForward {
                            merged_bytes,
                            sha256,
                        } => {
                            active_expected_sha = sha256;
                            merged_bytes
                        }
                        LocalSkillMergeOutcome::MergedDisjoint {
                            merged_bytes,
                            sha256,
                            preserved_external_entry_ids,
                            ..
                        } => {
                            let backup_rel =
                                save_skill_backup(&self.root, operation_id, disk_sha, disk_bytes)?;
                            self.record_intent_reconciled(
                                &intent.series_id,
                                operation_id,
                                sha256,
                                &backup_rel,
                                disk_sha,
                            )?;
                            active_expected_sha = sha256;
                            preserved_external = preserved_external_entry_ids;
                            merged_bytes
                        }
                        LocalSkillMergeOutcome::Conflict {
                            reason,
                            overlapping_entry_ids,
                            ..
                        } => {
                            let backup_rel =
                                save_skill_backup(&self.root, operation_id, disk_sha, disk_bytes)?;
                            let updated = self.mark_intent_conflict(
                                &intent.series_id,
                                operation_id,
                                Some(&backup_rel),
                                Some(disk_sha),
                                &reason,
                            )?;
                            return Ok(SkillPublishOutcome {
                                kind: ApprovalOutcomeKind::ConflictNeedsReview,
                                replayed: false,
                                intent: updated,
                                preserved_external_entry_ids: Vec::new(),
                                overlapping_entry_ids,
                                next_action: ApprovalOutcomeKind::ConflictNeedsReview.next_action(),
                                detail: Some(reason),
                            });
                        }
                    }
                }
            };

            if let Some(hook) = hooks.before_replace_file.as_deref_mut() {
                hook(&intent)?;
            }

            // Re-check disk SHA immediately before replace to catch late external writer races (TC10b).
            match disk_sha_opt {
                None => {
                    if target_path.exists() {
                        let race_bytes = fs::read(&target_path)
                            .map_err(|e| ApprovalServiceError::Io(e.to_string()))?;
                        let race_sha = sha256_bytes(&race_bytes);
                        let backup_rel =
                            save_skill_backup(&self.root, operation_id, race_sha, &race_bytes)?;
                        let reason = "tệp Skill được tạo bên ngoài đúng lúc đang ghi; đã giữ nguyên bản ngoài".to_owned();
                        let updated = self.mark_intent_conflict(
                            &intent.series_id,
                            operation_id,
                            Some(&backup_rel),
                            Some(race_sha),
                            &reason,
                        )?;
                        return Ok(SkillPublishOutcome {
                            kind: ApprovalOutcomeKind::ConflictNeedsReview,
                            replayed: false,
                            intent: updated,
                            preserved_external_entry_ids: Vec::new(),
                            overlapping_entry_ids: Vec::new(),
                            next_action: ApprovalOutcomeKind::ConflictNeedsReview.next_action(),
                            detail: Some(reason),
                        });
                    }
                    match write_new_skill_file_atomic(&target_path, &write_bytes) {
                        Ok(CreateNewOutcome::Created) => {}
                        Ok(CreateNewOutcome::AlreadyExists) => {
                            let race_bytes = fs::read(&target_path)
                                .map_err(|e| ApprovalServiceError::Io(e.to_string()))?;
                            let race_sha = sha256_bytes(&race_bytes);
                            let backup_rel =
                                save_skill_backup(&self.root, operation_id, race_sha, &race_bytes)?;
                            let reason = "tệp Skill được tạo bên ngoài đúng lúc đang ghi; đã giữ nguyên bản ngoài".to_owned();
                            let updated = self.mark_intent_conflict(
                                &intent.series_id,
                                operation_id,
                                Some(&backup_rel),
                                Some(race_sha),
                                &reason,
                            )?;
                            return Ok(SkillPublishOutcome {
                                kind: ApprovalOutcomeKind::ConflictNeedsReview,
                                replayed: false,
                                intent: updated,
                                preserved_external_entry_ids: Vec::new(),
                                overlapping_entry_ids: Vec::new(),
                                next_action: ApprovalOutcomeKind::ConflictNeedsReview.next_action(),
                                detail: Some(reason),
                            });
                        }
                        Err(err) => {
                            self.record_intent_io_detail(
                                &intent.series_id,
                                operation_id,
                                &format!("Đã nhận xác nhận, chờ đồng bộ Skill: {err}"),
                            )?;
                            return Err(ApprovalServiceError::Io(err));
                        }
                    }
                }
                Some(prev_sha) => {
                    match replace_file_preserving_external(&target_path, prev_sha, &write_bytes) {
                        Ok(CheckedReplaceOutcome::Replaced) => {}
                        Ok(CheckedReplaceOutcome::ExternalEditPreserved) => {
                            let race_bytes = fs::read(&target_path)
                                .map_err(|e| ApprovalServiceError::Io(e.to_string()))?;
                            let race_sha = sha256_bytes(&race_bytes);
                            let backup_rel =
                                save_skill_backup(&self.root, operation_id, race_sha, &race_bytes)?;
                            match three_way_merge_local_skill(
                                base_bytes.as_deref(),
                                &race_bytes,
                                "Quy ước của bộ truyện",
                                &intent.items,
                            ) {
                                LocalSkillMergeOutcome::MergedDisjoint {
                                    merged_bytes,
                                    sha256,
                                    preserved_external_entry_ids,
                                    ..
                                } => {
                                    match replace_file_preserving_external(
                                        &target_path,
                                        race_sha,
                                        &merged_bytes,
                                    ) {
                                        Ok(CheckedReplaceOutcome::Replaced) => {
                                            self.record_intent_reconciled(
                                                &intent.series_id,
                                                operation_id,
                                                sha256,
                                                &backup_rel,
                                                race_sha,
                                            )?;
                                            active_expected_sha = sha256;
                                            preserved_external = preserved_external_entry_ids;
                                        }
                                        Ok(CheckedReplaceOutcome::ExternalEditPreserved) => {
                                            let reason = "tệp Skill liên tục bị sửa ngoài trong khi ghép; giữ nguyên bản trên đĩa".to_owned();
                                            let updated = self.mark_intent_conflict(
                                                &intent.series_id,
                                                operation_id,
                                                Some(&backup_rel),
                                                Some(race_sha),
                                                &reason,
                                            )?;
                                            return Ok(SkillPublishOutcome {
                                                kind: ApprovalOutcomeKind::ConflictNeedsReview,
                                                replayed: false,
                                                intent: updated,
                                                preserved_external_entry_ids: Vec::new(),
                                                overlapping_entry_ids: Vec::new(),
                                                next_action:
                                                    ApprovalOutcomeKind::ConflictNeedsReview
                                                        .next_action(),
                                                detail: Some(reason),
                                            });
                                        }
                                        Err(e) => {
                                            self.record_intent_io_detail(
                                                &intent.series_id,
                                                operation_id,
                                                &format!(
                                                    "Đã nhận xác nhận, chờ đồng bộ Skill: {e}"
                                                ),
                                            )?;
                                            return Err(ApprovalServiceError::Io(e.to_string()));
                                        }
                                    }
                                }
                                LocalSkillMergeOutcome::Conflict {
                                    reason,
                                    overlapping_entry_ids,
                                    ..
                                } => {
                                    let updated = self.mark_intent_conflict(
                                        &intent.series_id,
                                        operation_id,
                                        Some(&backup_rel),
                                        Some(race_sha),
                                        &reason,
                                    )?;
                                    return Ok(SkillPublishOutcome {
                                        kind: ApprovalOutcomeKind::ConflictNeedsReview,
                                        replayed: false,
                                        intent: updated,
                                        preserved_external_entry_ids: Vec::new(),
                                        overlapping_entry_ids,
                                        next_action: ApprovalOutcomeKind::ConflictNeedsReview
                                            .next_action(),
                                        detail: Some(reason),
                                    });
                                }
                                LocalSkillMergeOutcome::CleanFastForward {
                                    merged_bytes,
                                    sha256,
                                } => {
                                    match replace_file_preserving_external(
                                        &target_path,
                                        race_sha,
                                        &merged_bytes,
                                    ) {
                                        Ok(CheckedReplaceOutcome::Replaced) => {
                                            active_expected_sha = sha256;
                                        }
                                        Ok(CheckedReplaceOutcome::ExternalEditPreserved) => {
                                            let reason = "tệp Skill liên tục bị sửa ngoài trong khi ghi; giữ nguyên bản trên đĩa".to_owned();
                                            let updated = self.mark_intent_conflict(
                                                &intent.series_id,
                                                operation_id,
                                                Some(&backup_rel),
                                                Some(race_sha),
                                                &reason,
                                            )?;
                                            return Ok(SkillPublishOutcome {
                                                kind: ApprovalOutcomeKind::ConflictNeedsReview,
                                                replayed: false,
                                                intent: updated,
                                                preserved_external_entry_ids: Vec::new(),
                                                overlapping_entry_ids: Vec::new(),
                                                next_action:
                                                    ApprovalOutcomeKind::ConflictNeedsReview
                                                        .next_action(),
                                                detail: Some(reason),
                                            });
                                        }
                                        Err(e) => {
                                            self.record_intent_io_detail(
                                                &intent.series_id,
                                                operation_id,
                                                &format!(
                                                    "Đã nhận xác nhận, chờ đồng bộ Skill: {e}"
                                                ),
                                            )?;
                                            return Err(ApprovalServiceError::Io(e.to_string()));
                                        }
                                    }
                                }
                            }
                        }
                        Err(err) => {
                            self.record_intent_io_detail(
                                &intent.series_id,
                                operation_id,
                                &format!("Đã nhận xác nhận, chờ đồng bộ Skill: {err}"),
                            )?;
                            return Err(ApprovalServiceError::Io(err.to_string()));
                        }
                    }
                }
            }
        }

        if let Some(hook) = hooks.after_file_before_activation.as_deref_mut() {
            hook(&intent)?;
        }

        // Verify disk bytes, hash, v1 syntax, and every intent item before activation (TC10c/d/e).
        let verified_bytes =
            fs::read(&target_path).map_err(|e| ApprovalServiceError::Io(e.to_string()))?;
        let verified_sha = sha256_bytes(&verified_bytes);
        if verified_sha != active_expected_sha {
            let backup_rel =
                save_skill_backup(&self.root, operation_id, verified_sha, &verified_bytes)?;
            let reason =
                "hash tệp Skill đích sau khi ghi không khớp với hash đã xác nhận".to_owned();
            let updated = self.mark_intent_conflict(
                &intent.series_id,
                operation_id,
                Some(&backup_rel),
                Some(verified_sha),
                &reason,
            )?;
            return Ok(SkillPublishOutcome {
                kind: ApprovalOutcomeKind::ConflictNeedsReview,
                replayed: false,
                intent: updated,
                preserved_external_entry_ids: Vec::new(),
                overlapping_entry_ids: Vec::new(),
                next_action: ApprovalOutcomeKind::ConflictNeedsReview.next_action(),
                detail: Some(reason),
            });
        }
        if let Err(err) = verify_intent_items_in_skill_bytes(&verified_bytes, &intent.items) {
            let backup_rel =
                save_skill_backup(&self.root, operation_id, verified_sha, &verified_bytes)?;
            let updated = self.mark_intent_conflict(
                &intent.series_id,
                operation_id,
                Some(&backup_rel),
                Some(verified_sha),
                &err,
            )?;
            return Ok(SkillPublishOutcome {
                kind: ApprovalOutcomeKind::ConflictNeedsReview,
                replayed: false,
                intent: updated,
                preserved_external_entry_ids: Vec::new(),
                overlapping_entry_ids: Vec::new(),
                next_action: ApprovalOutcomeKind::ConflictNeedsReview.next_action(),
                detail: Some(err),
            });
        }

        let verified_doc_preview = parse_and_preview_local_skill(&verified_bytes)?;
        let (activated_intent, replayed) = self.activate_intent_tx(
            operation_id,
            &intent,
            verified_sha,
            &verified_doc_preview.series_title,
            &verified_doc_preview.readable,
        )?;

        if let Some(hook) = hooks.after_activation_before_ack.as_deref_mut() {
            hook(&activated_intent)?;
        }

        let kind = match activated_intent.status {
            ApprovalIntentStatus::Activated => ApprovalOutcomeKind::Activated,
            ApprovalIntentStatus::ConflictNeedsReview => ApprovalOutcomeKind::ConflictNeedsReview,
            ApprovalIntentStatus::PendingSync => ApprovalOutcomeKind::PendingSkillSync,
        };
        Ok(SkillPublishOutcome {
            kind,
            replayed,
            detail: activated_intent.last_detail.clone(),
            intent: activated_intent,
            preserved_external_entry_ids: preserved_external,
            overlapping_entry_ids: Vec::new(),
            next_action: kind.next_action(),
        })
    }

    fn reconcile_pending_skill_intents(
        &self,
        series_id: &SeriesId,
        shared_library_roots: &[PathBuf],
        other_series_roots: &[PathBuf],
    ) -> Result<Vec<SkillPublishOutcome>, ApprovalServiceError> {
        let pending = self.list_pending_approval_intents(series_id)?;
        let mut outcomes = Vec::with_capacity(pending.len());
        for intent in pending {
            outcomes.push(self.publish_skill_intent(
                &intent.operation_id,
                shared_library_roots,
                other_series_roots,
                SkillPublishHooks::default(),
            )?);
        }
        Ok(outcomes)
    }

    fn sync_external_local_skill(
        &self,
        series_id: &SeriesId,
        relative_path: &str,
        operation_id: OperationId,
        expected_parent_generation: GenerationId,
        result_generation: GenerationId,
        approved_by: &str,
    ) -> Result<ExternalLocalSkillSyncOutcome, ApprovalServiceError> {
        validate_relative_workspace_path(relative_path)
            .map_err(|_| ApprovalServiceError::InvalidTargetPath(relative_path.to_owned()))?;
        let target_path = resolve_safe_target_path(&self.root, relative_path)
            .map_err(ApprovalServiceError::InvalidTargetPath)?;
        let disk_bytes =
            fs::read(&target_path).map_err(|e| ApprovalServiceError::Io(e.to_string()))?;

        let (mut conn, meta) = self.open_rw()?;
        if series_id != &meta.series.id {
            return Err(ApprovalServiceError::TargetBelongsToOtherSeries(
                relative_path.to_owned(),
            ));
        }

        let active_entries = load_active_local_entries_conn(&conn, series_id)?;
        let diff = diff_external_local_skill(&active_entries, &disk_bytes)?;
        if !diff.clarification_items.is_empty() {
            return Ok(ExternalLocalSkillSyncOutcome {
                applied: false,
                generation: None,
                detail: format!(
                    "tệp Skill ngoài có {} mục mơ hồ hoặc trùng ID; giữ nguyên bản hợp lệ gần nhất",
                    diff.clarification_items.len()
                ),
                diff,
            });
        }
        if diff.updated_entries.is_empty()
            && diff.added_entries.is_empty()
            && diff.removed_entry_ids.is_empty()
        {
            return Ok(ExternalLocalSkillSyncOutcome {
                applied: false,
                generation: None,
                diff,
                detail: "tệp Skill ngoài không có thay đổi ngữ nghĩa".to_owned(),
            });
        }

        let preview = parse_and_preview_local_skill(&disk_bytes)?;
        let fingerprint = fingerprint_external_sync(
            series_id,
            relative_path,
            diff.content_sha256,
            &operation_id,
            &expected_parent_generation,
            &result_generation,
        );
        let store = FileObjectStore::new(&self.root)
            .map_err(|e| ApprovalServiceError::StorageFailure(e.to_string()))?;
        let gen_result = run_cas_generation_tx(
            &mut conn,
            &store,
            series_id,
            &operation_id,
            &expected_parent_generation,
            &result_generation,
            fingerprint,
            |tx, updated_at| {
                tx.execute(
                    "INSERT INTO p03_local_skill_documents (
                        series_id, relative_path, format_version, series_title, content_sha256, generation_id, updated_at_utc_ms
                    ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
                    ON CONFLICT(series_id, relative_path) DO UPDATE SET
                        format_version = excluded.format_version,
                        series_title = excluded.series_title,
                        content_sha256 = excluded.content_sha256,
                        generation_id = excluded.generation_id,
                        updated_at_utc_ms = excluded.updated_at_utc_ms",
                    (
                        series_id.as_str(),
                        relative_path,
                        i64::from(preview.format_version),
                        preview.series_title.as_str(),
                        diff.content_sha256.as_slice(),
                        result_generation.as_str(),
                        updated_at,
                    ),
                )
                .map_err(|e| ApprovalServiceError::GenerationCommit(map_commit_sqlite_error(e)))?;

                let mut skill_changes = Vec::new();
                for (entry, _prev_ver) in &diff.updated_entries {
                    let prev_scope = active_entries
                        .iter()
                        .find(|a| a.id == entry.id)
                        .map(|a| a.scope.clone());
                    upsert_local_skill_entry_tx(
                        tx,
                        series_id,
                        entry,
                        approved_by,
                        &result_generation,
                        &operation_id,
                        "updated",
                        "external_skill_sync_update",
                        updated_at,
                    )?;
                    skill_changes.push(SkillChangeEvent::Updated {
                        entry: entry.clone(),
                        prev_scope,
                    });
                }
                for entry in &diff.added_entries {
                    upsert_local_skill_entry_tx(
                        tx,
                        series_id,
                        entry,
                        approved_by,
                        &result_generation,
                        &operation_id,
                        "created",
                        "external_skill_sync_add",
                        updated_at,
                    )?;
                    skill_changes.push(SkillChangeEvent::Added {
                        entry: entry.clone(),
                    });
                }
                for removed_id in &diff.removed_entry_ids {
                    let prev_entry = active_entries.iter().find(|a| &a.id == removed_id);
                    let next_ver = prev_entry.map_or(1, |a| a.version + 1);
                    tx.execute(
                        "UPDATE p03_local_skill_entries
                         SET active = 0, version = ?1, generation_id = ?2, updated_at_utc_ms = ?3
                         WHERE series_id = ?4 AND entry_id = ?5",
                        (
                            i64::try_from(next_ver).unwrap_or(i64::MAX),
                            result_generation.as_str(),
                            updated_at,
                            series_id.as_str(),
                            removed_id.as_str(),
                        ),
                    )
                    .map_err(|e| {
                        ApprovalServiceError::GenerationCommit(map_commit_sqlite_error(e))
                    })?;
                    tx.execute(
                        "INSERT OR IGNORE INTO p03_local_skill_history (
                            series_id, entry_id, version, operation_id, action, summary, approved_by, created_at_utc_ms
                        ) VALUES (?1, ?2, ?3, ?4, 'disabled', 'external_skill_sync_remove', ?5, ?6)",
                        (
                            series_id.as_str(),
                            removed_id.as_str(),
                            i64::try_from(next_ver).unwrap_or(i64::MAX),
                            operation_id.as_str(),
                            approved_by,
                            updated_at,
                        ),
                    )
                    .map_err(|e| ApprovalServiceError::GenerationCommit(map_commit_sqlite_error(e)))?;
                    skill_changes.push(SkillChangeEvent::Disabled {
                        entry_id: removed_id.clone(),
                    });
                }
                invalidate_for_skill_changes_tx(
                    tx,
                    series_id,
                    &operation_id,
                    &result_generation,
                    updated_at,
                    &skill_changes,
                )?;
                Ok::<(), ApprovalServiceError>(())
            },
        )?;

        Ok(ExternalLocalSkillSyncOutcome {
            applied: true,
            generation: Some(gen_result),
            diff,
            detail: "đã đồng bộ các thay đổi rõ ràng từ tệp Skill ngoài".to_owned(),
        })
    }

    fn check_shared_source_drift(
        &self,
        series_id: &SeriesId,
    ) -> Result<Vec<SharedSourceDriftItem>, ApprovalServiceError> {
        let (conn, meta) = self.open_ro()?;
        if series_id != &meta.series.id {
            return Ok(Vec::new());
        }
        let mut stmt = conn
            .prepare(
                "SELECT source_id, canonical_path, enabled, pinned_sha256
                 FROM p03_shared_skill_selections
                 WHERE series_id = ?1
                 ORDER BY source_id ASC",
            )
            .map_err(|e| ApprovalServiceError::StorageFailure(e.to_string()))?;
        let rows: Vec<(String, String, i64, Vec<u8>)> = stmt
            .query_map([series_id.as_str()], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })
            .map_err(|e| ApprovalServiceError::StorageFailure(e.to_string()))?
            .collect::<Result<_, _>>()
            .map_err(|e| ApprovalServiceError::StorageFailure(e.to_string()))?;

        let mut drifted = Vec::new();
        for (raw_sid, raw_path, enabled_i64, pinned_vec) in rows {
            let enabled = enabled_i64 != 0;
            if !enabled {
                // Disabled shared sources are isolated and never trigger drift for this series (TC10f).
                continue;
            }
            let pinned: [u8; 32] = pinned_vec.try_into().map_err(|_| {
                ApprovalServiceError::StorageFailure("pinned_sha256 sai độ dài".to_owned())
            })?;
            let path = PathBuf::from(&raw_path);
            let actual = if path.is_dir() {
                // Skip direct file-byte read on directory entries; per-file drift is tracked by registry rescan.
                continue;
            } else {
                match fs::read(&path) {
                    Ok(bytes) => Some(sha256_bytes(&bytes)),
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
                    Err(_) => None,
                }
            };
            if actual != Some(pinned) {
                let source_id = ScopeIdentifier::parse(raw_sid)
                    .map_err(|e| ApprovalServiceError::StorageFailure(e.to_string()))?;
                let affected =
                    query_dependent_nodes_for_shared_source(&conn, series_id, source_id.as_str())?;
                drifted.push(SharedSourceDriftItem {
                    source_id,
                    canonical_path: path,
                    pinned_sha256: pinned,
                    actual_sha256: actual,
                    enabled,
                    affected_dependency_nodes: affected,
                });
            }
        }
        Ok(drifted)
    }
}

impl SqliteApprovalRepository {
    fn activate_intent_tx(
        &self,
        operation_id: &OperationId,
        intent: &ApprovalIntentRecord,
        verified_file_sha: [u8; 32],
        series_title: &str,
        disk_entries: &[LocalSkillEntry],
    ) -> Result<(ApprovalIntentRecord, bool), ApprovalServiceError> {
        let (mut conn, meta) = self.open_rw()?;
        let store = FileObjectStore::new(&self.root)
            .map_err(|e| ApprovalServiceError::StorageFailure(e.to_string()))?;

        // Quick check under read state for already activated (replay safety).
        if let Some(current) = load_intent_conn(&conn, &meta.series.id, operation_id)?
            && current.status == ApprovalIntentStatus::Activated
        {
            return Ok((current, true));
        }

        // Revalidate candidate versions & scopes BEFORE opening generation commit.
        {
            let check_tx = conn
                .transaction_with_behavior(TransactionBehavior::Immediate)
                .map_err(|e| ApprovalServiceError::StorageFailure(e.to_string()))?;
            let current_intent = load_intent_tx(&check_tx, &meta.series.id, operation_id)?
                .ok_or_else(|| ApprovalServiceError::IntentNotFound(operation_id.clone()))?;
            if current_intent.status == ApprovalIntentStatus::Activated {
                check_tx
                    .commit()
                    .map_err(|e| ApprovalServiceError::StorageFailure(e.to_string()))?;
                return Ok((current_intent, true));
            }
            for item in &current_intent.items {
                let Some(cand) = load_candidate_tx(&check_tx, &meta.series.id, &item.candidate_id)?
                else {
                    let reason = format!(
                        "đề xuất `{}` không còn tồn tại khi kích hoạt",
                        item.candidate_id
                    );
                    drop(check_tx);
                    let updated = self.mark_intent_conflict(
                        &meta.series.id,
                        operation_id,
                        None,
                        None,
                        &reason,
                    )?;
                    return Ok((updated, false));
                };
                if cand.version != item.candidate_version {
                    let reason = format!(
                        "đề xuất `{}` đã đổi phiên bản trước khi kích hoạt (intent v{}, hiện hành v{})",
                        item.candidate_id, item.candidate_version, cand.version
                    );
                    drop(check_tx);
                    let updated = self.mark_intent_conflict(
                        &meta.series.id,
                        operation_id,
                        None,
                        None,
                        &reason,
                    )?;
                    return Ok((updated, false));
                }
                if scope_canonical_key(&cand.scope) != scope_canonical_key(&item.entry.scope) {
                    let reason = format!(
                        "phạm vi của đề xuất `{}` đã đổi trước khi kích hoạt",
                        item.candidate_id
                    );
                    drop(check_tx);
                    let updated = self.mark_intent_conflict(
                        &meta.series.id,
                        operation_id,
                        None,
                        None,
                        &reason,
                    )?;
                    return Ok((updated, false));
                }
            }
            check_tx
                .commit()
                .map_err(|e| ApprovalServiceError::StorageFailure(e.to_string()))?;
        }

        let current_gen = meta.current_generation.clone();
        let next_gen = if current_gen == intent.expected_parent_generation {
            intent.result_generation.clone()
        } else {
            derive_recovery_generation_id(&current_gen, operation_id)
        };
        let fingerprint = fingerprint_publish_activate(
            &meta.series.id,
            operation_id,
            &current_gen,
            &next_gen,
            verified_file_sha,
        );

        let disk_by_id: BTreeMap<&ScopeIdentifier, &LocalSkillEntry> =
            disk_entries.iter().map(|e| (&e.id, e)).collect();

        let tx_outcome = run_cas_generation_tx(
            &mut conn,
            &store,
            &meta.series.id,
            operation_id,
            &current_gen,
            &next_gen,
            fingerprint,
            |tx, updated_at| {
                // Re-check intent & every candidate INSIDE the activation transaction (CP05-B01: zero TOCTOU).
                let current_intent = load_intent_tx(tx, &meta.series.id, operation_id)?
                    .ok_or_else(|| ApprovalServiceError::IntentNotFound(operation_id.clone()))?;
                if current_intent.status == ApprovalIntentStatus::Activated {
                    return Ok::<(), ApprovalServiceError>(());
                }
                if let Some(reason) =
                    validate_intent_candidates_tx(tx, &meta.series.id, &current_intent)?
                {
                    return Err(ApprovalServiceError::InvalidCandidateState(reason));
                }

                let existing_active = load_active_local_entries_tx(tx, &meta.series.id)?;
                let existing_active_by_id: BTreeMap<ScopeIdentifier, LocalSkillEntry> =
                    existing_active
                        .into_iter()
                        .map(|e| (e.id.clone(), e))
                        .collect();

                tx.execute(
                    "INSERT INTO p03_local_skill_documents (
                        series_id, relative_path, format_version, series_title, content_sha256, generation_id, updated_at_utc_ms
                    ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
                    ON CONFLICT(series_id, relative_path) DO UPDATE SET
                        format_version = excluded.format_version,
                        series_title = excluded.series_title,
                        content_sha256 = excluded.content_sha256,
                        generation_id = excluded.generation_id,
                        updated_at_utc_ms = excluded.updated_at_utc_ms",
                    (
                        meta.series.id.as_str(),
                        current_intent.target_relative_path.as_str(),
                        i64::from(SKILL_FORMAT_VERSION),
                        series_title,
                        verified_file_sha.as_slice(),
                        next_gen.as_str(),
                        updated_at,
                    ),
                )
                .map_err(|e| ApprovalServiceError::GenerationCommit(map_commit_sqlite_error(e)))?;

                let mut skill_changes = Vec::new();
                let mut activated_ids = BTreeSet::new();
                for item in &current_intent.items {
                    let prev_entry = existing_active_by_id.get(&item.entry.id);
                    let prev_ver: Option<u64> = tx
                        .query_row(
                            "SELECT version FROM p03_local_skill_entries WHERE series_id = ?1 AND entry_id = ?2",
                            (meta.series.id.as_str(), item.entry.id.as_str()),
                            |r| r.get::<_, i64>(0),
                        )
                        .optional()
                        .map_err(|e| ApprovalServiceError::GenerationCommit(map_commit_sqlite_error(e)))?
                        .and_then(|v| u64::try_from(v).ok());

                    let mut to_store = item.entry.clone();
                    let action = if let Some(v) = prev_ver {
                        to_store.version = v + 1;
                        "updated"
                    } else {
                        to_store.version = 1;
                        "created"
                    };
                    upsert_local_skill_entry_tx(
                        tx,
                        &meta.series.id,
                        &to_store,
                        &current_intent.approved_by,
                        &next_gen,
                        operation_id,
                        action,
                        "approval_batch_activated",
                        updated_at,
                    )?;
                    activated_ids.insert(to_store.id.clone());
                    if action == "created" {
                        skill_changes.push(SkillChangeEvent::Added { entry: to_store });
                    } else {
                        skill_changes.push(SkillChangeEvent::Updated {
                            entry: to_store,
                            prev_scope: prev_entry.map(|e| e.scope.clone()),
                        });
                    }

                    tx.execute(
                        "UPDATE p03_candidates SET status = 'promoted', updated_at_utc_ms = ?1
                         WHERE series_id = ?2 AND candidate_id = ?3",
                        (
                            updated_at,
                            meta.series.id.as_str(),
                            item.candidate_id.as_str(),
                        ),
                    )
                    .map_err(|e| {
                        ApprovalServiceError::GenerationCommit(map_commit_sqlite_error(e))
                    })?;
                }

                // CP05-B01: Fully reconcile disjoint external entries (created, updated, AND deleted) against DB.
                for (disk_id, disk_entry) in &disk_by_id {
                    if activated_ids.contains(*disk_id) {
                        continue;
                    }
                    match existing_active_by_id.get(*disk_id) {
                        None => {
                            let existing_ver: Option<u64> = tx
                                .query_row(
                                    "SELECT version FROM p03_local_skill_entries WHERE series_id = ?1 AND entry_id = ?2",
                                    (meta.series.id.as_str(), disk_id.as_str()),
                                    |r| r.get::<_, i64>(0),
                                )
                                .optional()
                                .map_err(|e| ApprovalServiceError::GenerationCommit(map_commit_sqlite_error(e)))?
                                .and_then(|v| u64::try_from(v).ok());
                            let mut added = (*disk_entry).clone();
                            added.version = existing_ver.map_or(1, |v| v + 1);
                            upsert_local_skill_entry_tx(
                                tx,
                                &meta.series.id,
                                &added,
                                "external-edit",
                                &next_gen,
                                operation_id,
                                if existing_ver.is_some() {
                                    "updated"
                                } else {
                                    "created"
                                },
                                "preserved_external_disjoint_entry",
                                updated_at,
                            )?;
                            skill_changes.push(SkillChangeEvent::Added { entry: added });
                        }
                        Some(active_entry) => {
                            if !nt_application::approval::entries_semantically_equal(
                                active_entry,
                                disk_entry,
                            ) {
                                let mut updated = (*disk_entry).clone();
                                updated.version = active_entry.version + 1;
                                upsert_local_skill_entry_tx(
                                    tx,
                                    &meta.series.id,
                                    &updated,
                                    "external-edit",
                                    &next_gen,
                                    operation_id,
                                    "updated",
                                    "preserved_external_disjoint_update",
                                    updated_at,
                                )?;
                                skill_changes.push(SkillChangeEvent::Updated {
                                    entry: updated,
                                    prev_scope: Some(active_entry.scope.clone()),
                                });
                            }
                        }
                    }
                }
                for (active_id, active_entry) in &existing_active_by_id {
                    if activated_ids.contains(active_id) || disk_by_id.contains_key(active_id) {
                        continue;
                    }
                    let next_ver = active_entry.version + 1;
                    tx.execute(
                        "UPDATE p03_local_skill_entries
                         SET active = 0, version = ?1, generation_id = ?2, updated_at_utc_ms = ?3
                         WHERE series_id = ?4 AND entry_id = ?5",
                        (
                            i64::try_from(next_ver).unwrap_or(i64::MAX),
                            next_gen.as_str(),
                            updated_at,
                            meta.series.id.as_str(),
                            active_id.as_str(),
                        ),
                    )
                    .map_err(|e| {
                        ApprovalServiceError::GenerationCommit(map_commit_sqlite_error(e))
                    })?;
                    tx.execute(
                        "INSERT OR IGNORE INTO p03_local_skill_history (
                            series_id, entry_id, version, operation_id, action, summary, approved_by, created_at_utc_ms
                        ) VALUES (?1, ?2, ?3, ?4, 'disabled', 'preserved_external_disjoint_remove', 'external-edit', ?5)",
                        (
                            meta.series.id.as_str(),
                            active_id.as_str(),
                            i64::try_from(next_ver).unwrap_or(i64::MAX),
                            operation_id.as_str(),
                            updated_at,
                        ),
                    )
                    .map_err(|e| ApprovalServiceError::GenerationCommit(map_commit_sqlite_error(e)))?;
                    skill_changes.push(SkillChangeEvent::Disabled {
                        entry_id: active_id.clone(),
                    });
                }

                // CP05-B02: Trigger dependency invalidation (P03-T04) in the exact same generation transaction!
                invalidate_for_skill_changes_tx(
                    tx,
                    &meta.series.id,
                    operation_id,
                    &next_gen,
                    updated_at,
                    &skill_changes,
                )?;

                tx.execute(
                    "UPDATE p03_approval_intents
                     SET status = 'activated',
                         activated_generation_id = ?1,
                         last_detail = 'đã xác minh tệp và kích hoạt cả nhóm đúng một lần',
                         updated_at_utc_ms = ?2
                     WHERE series_id = ?3 AND operation_id = ?4",
                    (
                        next_gen.as_str(),
                        updated_at,
                        meta.series.id.as_str(),
                        operation_id.as_str(),
                    ),
                )
                .map_err(|e| ApprovalServiceError::GenerationCommit(map_commit_sqlite_error(e)))?;
                Ok::<(), ApprovalServiceError>(())
            },
        );

        match tx_outcome {
            Ok(_) => {
                let final_intent = self
                    .get_approval_intent(operation_id)?
                    .ok_or_else(|| ApprovalServiceError::IntentNotFound(operation_id.clone()))?;
                Ok((final_intent, false))
            }
            Err(ApprovalServiceError::InvalidCandidateState(reason)) => {
                let updated =
                    self.mark_intent_conflict(&meta.series.id, operation_id, None, None, &reason)?;
                Ok((updated, false))
            }
            Err(err) => Err(err),
        }
    }

    fn check_intent_candidates_drift(
        &self,
        series_id: &SeriesId,
        intent: &ApprovalIntentRecord,
    ) -> Result<Option<String>, ApprovalServiceError> {
        let (conn, _meta) = self.open_ro()?;
        for item in &intent.items {
            let Some(cand) = load_candidate_conn(&conn, series_id, &item.candidate_id)? else {
                return Ok(Some(format!(
                    "đề xuất `{}` không còn tồn tại trước khi ghi tệp Skill",
                    item.candidate_id
                )));
            };
            if cand.status != CandidateStatus::Pending {
                return Ok(Some(format!(
                    "đề xuất `{}` đã chuyển sang trạng thái `{}` trước khi kích hoạt",
                    item.candidate_id,
                    cand.status.as_str()
                )));
            }
            if cand.version != item.candidate_version {
                return Ok(Some(format!(
                    "đề xuất `{}` đã đổi phiên bản trước khi ghi tệp Skill (intent v{}, hiện hành v{})",
                    item.candidate_id, item.candidate_version, cand.version
                )));
            }
            if scope_canonical_key(&cand.scope) != scope_canonical_key(&item.entry.scope) {
                return Ok(Some(format!(
                    "phạm vi của đề xuất `{}` đã đổi trước khi ghi tệp Skill",
                    item.candidate_id
                )));
            }
        }
        Ok(None)
    }

    fn record_intent_reconciled(
        &self,
        series_id: &SeriesId,
        operation_id: &OperationId,
        reconciled_sha: [u8; 32],
        backup_rel: &str,
        backup_sha: [u8; 32],
    ) -> Result<(), ApprovalServiceError> {
        let (conn, _) = self.open_rw()?;
        conn.execute(
            "UPDATE p03_approval_intents
             SET reconciled_target_sha256 = ?1, backup_relative_path = ?2, backup_sha256 = ?3, updated_at_utc_ms = ?4
             WHERE series_id = ?5 AND operation_id = ?6",
            (
                reconciled_sha.as_slice(),
                backup_rel,
                backup_sha.as_slice(),
                current_utc_ms(),
                series_id.as_str(),
                operation_id.as_str(),
            ),
        )
        .map_err(|e| ApprovalServiceError::StorageFailure(e.to_string()))?;
        Ok(())
    }

    fn record_intent_io_detail(
        &self,
        series_id: &SeriesId,
        operation_id: &OperationId,
        detail: &str,
    ) -> Result<(), ApprovalServiceError> {
        let (conn, _) = self.open_rw()?;
        conn.execute(
            "UPDATE p03_approval_intents SET last_detail = ?1, updated_at_utc_ms = ?2
             WHERE series_id = ?3 AND operation_id = ?4",
            (
                detail,
                current_utc_ms(),
                series_id.as_str(),
                operation_id.as_str(),
            ),
        )
        .map_err(|e| ApprovalServiceError::StorageFailure(e.to_string()))?;
        Ok(())
    }

    fn mark_intent_conflict(
        &self,
        series_id: &SeriesId,
        operation_id: &OperationId,
        backup_rel: Option<&str>,
        backup_sha: Option<[u8; 32]>,
        reason: &str,
    ) -> Result<ApprovalIntentRecord, ApprovalServiceError> {
        let (conn, _) = self.open_rw()?;
        conn.execute(
            "UPDATE p03_approval_intents
             SET status = 'conflict_needs_review',
                 backup_relative_path = COALESCE(?1, backup_relative_path),
                 backup_sha256 = COALESCE(?2, backup_sha256),
                 last_detail = ?3,
                 updated_at_utc_ms = ?4
             WHERE series_id = ?5 AND operation_id = ?6",
            (
                backup_rel,
                backup_sha.as_ref().map(|s| s.as_slice()),
                reason,
                current_utc_ms(),
                series_id.as_str(),
                operation_id.as_str(),
            ),
        )
        .map_err(|e| ApprovalServiceError::StorageFailure(e.to_string()))?;
        load_intent_conn(&conn, series_id, operation_id)?
            .ok_or_else(|| ApprovalServiceError::IntentNotFound(operation_id.clone()))
    }
}

// =============================================================================
// Safety & File Helpers
// =============================================================================

fn validate_local_skill_target(
    workspace_root: &Path,
    relative_path: &str,
    shared_library_roots: &[PathBuf],
    other_series_roots: &[PathBuf],
) -> Result<PathBuf, ApprovalServiceError> {
    let trimmed = relative_path.trim();
    let candidate_raw_path = Path::new(trimmed);
    if candidate_raw_path.is_absolute() {
        let canon = canonicalize_with_nonexistent_tail(candidate_raw_path);
        for shared in shared_library_roots {
            if let Ok(sc) = fs::canonicalize(shared)
                && starts_with_canonical(&canon, &sc)
            {
                return Err(ApprovalServiceError::TargetIsSharedLibrary(
                    trimmed.to_owned(),
                ));
            }
        }
        for other in other_series_roots {
            if let Ok(oc) = fs::canonicalize(other)
                && starts_with_canonical(&canon, &oc)
            {
                return Err(ApprovalServiceError::TargetBelongsToOtherSeries(
                    trimmed.to_owned(),
                ));
            }
        }
        return Err(ApprovalServiceError::InvalidTargetPath(trimmed.to_owned()));
    }

    validate_relative_workspace_path(trimmed)
        .map_err(|_| ApprovalServiceError::InvalidTargetPath(trimmed.to_owned()))?;
    let target = resolve_safe_target_path(workspace_root, trimmed)
        .map_err(ApprovalServiceError::InvalidTargetPath)?;
    reject_if_reparse_path(&target)
        .map_err(|e| ApprovalServiceError::InvalidTargetPath(e.to_string()))?;

    let target_check = canonicalize_with_nonexistent_tail(&target);
    for shared in shared_library_roots {
        if let Ok(sc) = fs::canonicalize(shared)
            && starts_with_canonical(&target_check, &sc)
        {
            return Err(ApprovalServiceError::TargetIsSharedLibrary(
                trimmed.to_owned(),
            ));
        }
    }
    for other in other_series_roots {
        if let Ok(oc) = fs::canonicalize(other)
            && starts_with_canonical(&target_check, &oc)
        {
            return Err(ApprovalServiceError::TargetBelongsToOtherSeries(
                trimmed.to_owned(),
            ));
        }
    }
    Ok(target)
}

/// Canonicalizes the longest existing ancestor (preserving Windows `\\?\` verbatim prefix)
/// and re-appends any nonexistent tail components (`CP05-B05`).
fn canonicalize_with_nonexistent_tail(path: &Path) -> PathBuf {
    if let Ok(canon) = fs::canonicalize(path) {
        return canon;
    }
    let mut tail = Vec::new();
    let mut cur = path;
    while let Some(name) = cur.file_name() {
        tail.push(name.to_os_string());
        let Some(parent) = cur.parent() else {
            break;
        };
        if parent.as_os_str().is_empty() {
            break;
        }
        if let Ok(mut canon) = fs::canonicalize(parent) {
            for comp in tail.into_iter().rev() {
                canon.push(comp);
            }
            return canon;
        }
        cur = parent;
    }
    path.to_path_buf()
}

fn deterministic_backup_rel_path(operation_id: &OperationId, content_sha: [u8; 32]) -> String {
    let hex = nt_domain::object::ObjectHash::from_bytes(content_sha).to_hex();
    format!(
        "{BACKUP_DIR_NAME}/{}-{}.md",
        operation_id.as_str(),
        &hex[..16]
    )
}

fn save_skill_backup(
    workspace_root: &Path,
    operation_id: &OperationId,
    content_sha: [u8; 32],
    bytes: &[u8],
) -> Result<String, ApprovalServiceError> {
    let rel = deterministic_backup_rel_path(operation_id, content_sha);
    let full = workspace_root.join(&rel);
    if let Some(parent) = full.parent() {
        fs::create_dir_all(parent).map_err(|e| ApprovalServiceError::Io(e.to_string()))?;
    }
    if full.exists() {
        let existing = fs::read(&full).map_err(|e| ApprovalServiceError::Io(e.to_string()))?;
        if sha256_bytes(&existing) == content_sha {
            return Ok(rel);
        }
    }
    match write_new_skill_file_atomic(&full, bytes).map_err(ApprovalServiceError::Io)? {
        CreateNewOutcome::Created => Ok(rel),
        CreateNewOutcome::AlreadyExists => {
            let existing = fs::read(&full).map_err(|e| ApprovalServiceError::Io(e.to_string()))?;
            if sha256_bytes(&existing) == content_sha {
                Ok(rel)
            } else {
                Err(ApprovalServiceError::Io(
                    "bản sao lưu trùng tên nhưng khác nội dung hash".to_owned(),
                ))
            }
        }
    }
}

/// Loads the exact base snapshot recorded at confirm time using the deterministic backup path
/// `(operation_id, base_file_sha256)`, so updating `backup_relative_path` with later external
/// disk backups can NEVER lose the 3-way merge base (`CP05-B04`).
fn load_base_backup_bytes(
    workspace_root: &Path,
    intent: &ApprovalIntentRecord,
) -> Result<Option<Vec<u8>>, ApprovalServiceError> {
    let Some(base_sha) = intent.base_file_sha256 else {
        return Ok(None);
    };
    let rel = deterministic_backup_rel_path(&intent.operation_id, base_sha);
    let full = workspace_root.join(rel);
    match fs::read(&full) {
        Ok(bytes) if sha256_bytes(&bytes) == base_sha => Ok(Some(bytes)),
        _ => Ok(None),
    }
}

enum CreateNewOutcome {
    Created,
    AlreadyExists,
}

/// Atomically creates a brand-new file WITHOUT overwriting an existing target on Windows or POSIX
/// using `hard_link` + unlink of temp (`CP05-B04`).
fn write_new_skill_file_atomic(target: &Path, bytes: &[u8]) -> Result<CreateNewOutcome, String> {
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        let meta = fs::symlink_metadata(parent).map_err(|e| e.to_string())?;
        if is_reparse_point(&meta) {
            return Err("không cho phép ghi vào thư mục symlink hoặc NTFS junction".to_owned());
        }
    }
    let dir = target.parent().unwrap_or_else(|| Path::new("."));
    let nonce = NEXT_SKILL_TEMP_NONCE.fetch_add(1, Ordering::Relaxed);
    let temp_path = dir.join(format!(
        ".nt-skill-{}-{nonce}.tmp",
        &sha256_hex(bytes)[..12]
    ));
    let mut temp = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temp_path)
        .map_err(|e| e.to_string())?;
    if let Err(err) = temp.write_all(bytes).and_then(|()| temp.sync_all()) {
        let _ = fs::remove_file(&temp_path);
        return Err(err.to_string());
    }
    drop(temp);
    let outcome = match fs::hard_link(&temp_path, target) {
        Ok(()) => Ok(CreateNewOutcome::Created),
        Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
            Ok(CreateNewOutcome::AlreadyExists)
        }
        Err(err) => Err(err.to_string()),
    };
    let _ = fs::remove_file(&temp_path);
    outcome
}

// =============================================================================
// DB Encoding / Decoding Helpers
// =============================================================================

#[allow(clippy::too_many_arguments)]
fn upsert_local_skill_entry_tx(
    tx: &Transaction<'_>,
    series_id: &SeriesId,
    entry: &LocalSkillEntry,
    approved_by: &str,
    generation_id: &GenerationId,
    operation_id: &OperationId,
    action: &str,
    summary: &str,
    updated_at: i64,
) -> Result<(), ApprovalServiceError> {
    let (scope_kind, scope_value) = encode_scope(&entry.scope);
    let payload_encoded = encode_local_payload(&entry.payload);
    tx.execute(
        "INSERT INTO p03_local_skill_entries (
            series_id, entry_id, version, section_kind, title, scope_kind, scope_value,
            payload_encoded, notes, source_line, approved_by, active, generation_id, updated_at_utc_ms
        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, 1, ?12, ?13)
        ON CONFLICT(series_id, entry_id) DO UPDATE SET
            version = excluded.version,
            section_kind = excluded.section_kind,
            title = excluded.title,
            scope_kind = excluded.scope_kind,
            scope_value = excluded.scope_value,
            payload_encoded = excluded.payload_encoded,
            notes = excluded.notes,
            source_line = excluded.source_line,
            approved_by = excluded.approved_by,
            active = 1,
            generation_id = excluded.generation_id,
            updated_at_utc_ms = excluded.updated_at_utc_ms",
        (
            series_id.as_str(),
            entry.id.as_str(),
            i64::try_from(entry.version).unwrap_or(1),
            entry.section.as_str(),
            entry.title.as_str(),
            scope_kind,
            scope_value,
            payload_encoded.as_str(),
            entry.notes.as_deref(),
            i64::try_from(entry.source_line.max(1)).unwrap_or(1),
            approved_by,
            generation_id.as_str(),
            updated_at,
        ),
    )
    .map_err(|e| ApprovalServiceError::GenerationCommit(map_commit_sqlite_error(e)))?;

    tx.execute(
        "INSERT OR IGNORE INTO p03_local_skill_history (
            series_id, entry_id, version, operation_id, action, summary, approved_by, created_at_utc_ms
        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        (
            series_id.as_str(),
            entry.id.as_str(),
            i64::try_from(entry.version).unwrap_or(1),
            operation_id.as_str(),
            action,
            summary,
            approved_by,
            updated_at,
        ),
    )
    .map_err(|e| ApprovalServiceError::GenerationCommit(map_commit_sqlite_error(e)))?;
    Ok(())
}

fn load_candidate_tx(
    tx: &Transaction<'_>,
    series_id: &SeriesId,
    candidate_id: &ScopeIdentifier,
) -> Result<Option<CandidateRecord>, ApprovalServiceError> {
    load_candidate_conn(tx, series_id, candidate_id)
}

fn load_candidate_conn(
    conn: &Connection,
    series_id: &SeriesId,
    candidate_id: &ScopeIdentifier,
) -> Result<Option<CandidateRecord>, ApprovalServiceError> {
    type CandRow = (
        i64,
        String,
        String,
        Option<String>,
        Option<String>,
        String,
        Option<String>,
        String,
        String,
        Option<String>,
        String,
        String,
        Option<String>,
        Option<String>,
        i64,
        i64,
    );
    let row: Option<CandRow> = conn
        .query_row(
            "SELECT version, category, lookup_term, meaning_key, entity_id,
                    scope_kind, scope_value, proposed_title, choices_encoded,
                    selected_option_id, rationale, status, clarification_reason,
                    payload_template_encoded, created_at_utc_ms, updated_at_utc_ms
             FROM p03_candidates
             WHERE series_id = ?1 AND candidate_id = ?2",
            (series_id.as_str(), candidate_id.as_str()),
            |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                    r.get(7)?,
                    r.get(8)?,
                    r.get(9)?,
                    r.get(10)?,
                    r.get(11)?,
                    r.get(12)?,
                    r.get(13)?,
                    r.get(14)?,
                    r.get(15)?,
                ))
            },
        )
        .optional()
        .map_err(|e| ApprovalServiceError::StorageFailure(e.to_string()))?;
    let Some((
        version_i64,
        category_s,
        lookup_term,
        meaning_key,
        entity_id_s,
        scope_kind,
        scope_value,
        proposed_title,
        choices_encoded,
        selected_option_id,
        rationale,
        status_s,
        clarification_reason,
        payload_encoded,
        created_at_utc_ms,
        updated_at_utc_ms,
    )) = row
    else {
        return Ok(None);
    };

    let category = CandidateCategory::parse(&category_s)
        .ok_or_else(|| ApprovalServiceError::StorageFailure("category không hợp lệ".to_owned()))?;
    let status = CandidateStatus::parse(&status_s)
        .ok_or_else(|| ApprovalServiceError::StorageFailure("status không hợp lệ".to_owned()))?;
    let entity_id = entity_id_s
        .map(ScopeIdentifier::parse)
        .transpose()
        .map_err(|e| ApprovalServiceError::StorageFailure(e.to_string()))?;
    let scope = decode_scope(&scope_kind, scope_value);
    let choices = decode_choices(&choices_encoded)?;
    let payload_template = payload_encoded
        .as_deref()
        .map(|enc| {
            decode_local_payload(category.to_section_kind(), enc)
                .map_err(|e| ApprovalServiceError::StorageFailure(e.to_string()))
        })
        .transpose()?;

    let mut occ_stmt = conn
        .prepare(
            "SELECT occurrence_key, source_kind, evidence_id, volume_id, unit_id,
                    revision_id, chapter_anchor, scene_milestone, canonical_path,
                    block_id, unit_start, unit_end, epub_sha256, parser_version,
                    mapping_version, quote_utf8, rationale, created_at_utc_ms
             FROM p03_candidate_occurrences
             WHERE series_id = ?1 AND candidate_id = ?2
             ORDER BY created_at_utc_ms ASC, occurrence_key ASC",
        )
        .map_err(|e| ApprovalServiceError::StorageFailure(e.to_string()))?;
    let occurrences = occ_stmt
        .query_map((series_id.as_str(), candidate_id.as_str()), |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, Option<String>>(5)?,
                r.get::<_, String>(6)?,
                r.get::<_, Option<String>>(7)?,
                r.get::<_, String>(8)?,
                r.get::<_, Vec<u8>>(9)?,
                r.get::<_, i64>(10)?,
                r.get::<_, i64>(11)?,
                r.get::<_, Vec<u8>>(12)?,
                r.get::<_, String>(13)?,
                r.get::<_, Vec<u8>>(14)?,
                r.get::<_, String>(15)?,
                r.get::<_, String>(16)?,
                r.get::<_, i64>(17)?,
            ))
        })
        .map_err(|e| ApprovalServiceError::StorageFailure(e.to_string()))?
        .map(|res| {
            let (
                occurrence_key,
                source_kind_s,
                evidence_id,
                volume_id_s,
                unit_id_s,
                revision_id_s,
                chapter_anchor,
                scene_milestone,
                canonical_path,
                block_id_v,
                unit_start_i,
                unit_end_i,
                epub_sha_v,
                parser_version,
                mapping_ver_v,
                quote_utf8,
                rationale,
                created_at_utc_ms,
            ) = res.map_err(|e| ApprovalServiceError::StorageFailure(e.to_string()))?;
            let source_kind = CandidateSourceKind::parse(&source_kind_s).ok_or_else(|| {
                ApprovalServiceError::StorageFailure("source_kind không hợp lệ".to_owned())
            })?;
            let volume_id = VolumeId::parse(volume_id_s)
                .map_err(|_| ApprovalServiceError::StorageFailure("volume_id lỗi".to_owned()))?;
            let unit_id = TranslationUnitId::parse(&unit_id_s)
                .map_err(|_| ApprovalServiceError::StorageFailure("unit_id lỗi".to_owned()))?;
            let revision_id = revision_id_s
                .map(RevisionId::parse)
                .transpose()
                .map_err(|_| ApprovalServiceError::StorageFailure("revision_id lỗi".to_owned()))?;
            let block_id: [u8; 32] = block_id_v
                .try_into()
                .map_err(|_| ApprovalServiceError::StorageFailure("block_id lỗi".to_owned()))?;
            let epub_sha256: [u8; 32] = epub_sha_v
                .try_into()
                .map_err(|_| ApprovalServiceError::StorageFailure("epub_sha256 lỗi".to_owned()))?;
            let mapping_version: [u8; 32] = mapping_ver_v.try_into().map_err(|_| {
                ApprovalServiceError::StorageFailure("mapping_version lỗi".to_owned())
            })?;
            Ok(CandidateOccurrenceRecord {
                occurrence_key,
                source_kind,
                evidence_id,
                volume_id,
                unit_id,
                revision_id,
                chapter_anchor,
                scene_milestone,
                canonical_path,
                block_id,
                unit_start: usize::try_from(unit_start_i).unwrap_or(0),
                unit_end: usize::try_from(unit_end_i).unwrap_or(0),
                epub_sha256,
                parser_version,
                mapping_version,
                quote_utf8,
                rationale,
                created_at_utc_ms,
            })
        })
        .collect::<Result<Vec<_>, ApprovalServiceError>>()?;

    let mut ver_stmt = conn
        .prepare(
            "SELECT version, meaning_key, entity_id, scope_kind, scope_value,
                    selected_option_id, status, change_reason, recorded_at_utc_ms
             FROM p03_candidate_versions
             WHERE series_id = ?1 AND candidate_id = ?2
             ORDER BY version ASC",
        )
        .map_err(|e| ApprovalServiceError::StorageFailure(e.to_string()))?;
    let version_history = ver_stmt
        .query_map((series_id.as_str(), candidate_id.as_str()), |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, Option<String>>(1)?,
                r.get::<_, Option<String>>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, Option<String>>(4)?,
                r.get::<_, Option<String>>(5)?,
                r.get::<_, String>(6)?,
                r.get::<_, String>(7)?,
                r.get::<_, i64>(8)?,
            ))
        })
        .map_err(|e| ApprovalServiceError::StorageFailure(e.to_string()))?
        .map(|res| {
            let (v, mk, eid_s, sk, sv, sel, st, reason, ts) =
                res.map_err(|e| ApprovalServiceError::StorageFailure(e.to_string()))?;
            Ok(CandidateVersionSnapshot {
                version: u64::try_from(v).unwrap_or(1),
                meaning_key: mk,
                entity_id: eid_s
                    .map(ScopeIdentifier::parse)
                    .transpose()
                    .map_err(|e| ApprovalServiceError::StorageFailure(e.to_string()))?,
                scope: decode_scope(&sk, sv),
                selected_option_id: sel,
                status: CandidateStatus::parse(&st).unwrap_or(CandidateStatus::Pending),
                change_reason: reason,
                recorded_at_utc_ms: ts,
            })
        })
        .collect::<Result<Vec<_>, ApprovalServiceError>>()?;

    Ok(Some(CandidateRecord {
        candidate_id: candidate_id.clone(),
        series_id: series_id.clone(),
        version: u64::try_from(version_i64).unwrap_or(1),
        category,
        lookup_term,
        meaning_key,
        entity_id,
        scope,
        proposed_title,
        choices,
        selected_option_id,
        rationale,
        status,
        clarification_reason,
        payload_template,
        occurrences,
        version_history,
        created_at_utc_ms,
        updated_at_utc_ms,
    }))
}

fn load_all_candidates_map_tx(
    tx: &Transaction<'_>,
    series_id: &SeriesId,
) -> Result<BTreeMap<ScopeIdentifier, CandidateRecord>, ApprovalServiceError> {
    let mut stmt = tx
        .prepare("SELECT candidate_id FROM p03_candidates WHERE series_id = ?1")
        .map_err(|e| ApprovalServiceError::StorageFailure(e.to_string()))?;
    let ids: Vec<String> = stmt
        .query_map([series_id.as_str()], |r| r.get(0))
        .map_err(|e| ApprovalServiceError::StorageFailure(e.to_string()))?
        .collect::<Result<_, _>>()
        .map_err(|e| ApprovalServiceError::StorageFailure(e.to_string()))?;
    let mut map = BTreeMap::new();
    for raw in ids {
        let cid = ScopeIdentifier::parse(raw)
            .map_err(|e| ApprovalServiceError::StorageFailure(e.to_string()))?;
        if let Some(rec) = load_candidate_tx(tx, series_id, &cid)? {
            map.insert(cid, rec);
        }
    }
    Ok(map)
}

fn load_active_local_entries_tx(
    tx: &Transaction<'_>,
    series_id: &SeriesId,
) -> Result<Vec<LocalSkillEntry>, ApprovalServiceError> {
    load_active_local_entries_conn(tx, series_id)
}

fn load_active_local_entries_conn(
    conn: &Connection,
    series_id: &SeriesId,
) -> Result<Vec<LocalSkillEntry>, ApprovalServiceError> {
    let mut stmt = conn
        .prepare(
            "SELECT entry_id, version, section_kind, title, scope_kind, scope_value,
                    payload_encoded, notes, source_line
             FROM p03_local_skill_entries
             WHERE series_id = ?1 AND active = 1
             ORDER BY entry_id ASC",
        )
        .map_err(|e| ApprovalServiceError::StorageFailure(e.to_string()))?;
    let rows = stmt
        .query_map([series_id.as_str()], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, Option<String>>(5)?,
                r.get::<_, String>(6)?,
                r.get::<_, Option<String>>(7)?,
                r.get::<_, i64>(8)?,
            ))
        })
        .map_err(|e| ApprovalServiceError::StorageFailure(e.to_string()))?;
    let mut out = Vec::new();
    for row in rows {
        let (eid, ver, sec_s, title, sk, sv, payload_enc, notes, src_line) =
            row.map_err(|e| ApprovalServiceError::StorageFailure(e.to_string()))?;
        let id = ScopeIdentifier::parse(eid)
            .map_err(|e| ApprovalServiceError::StorageFailure(e.to_string()))?;
        let section = parse_section_kind(&sec_s)
            .map_err(|e| ApprovalServiceError::StorageFailure(e.to_string()))?;
        let payload = decode_local_payload(section, &payload_enc)
            .map_err(|e| ApprovalServiceError::StorageFailure(e.to_string()))?;
        out.push(LocalSkillEntry {
            id,
            version: u64::try_from(ver).unwrap_or(1),
            section,
            title,
            scope: decode_scope(&sk, sv),
            payload,
            notes,
            source_line: usize::try_from(src_line).unwrap_or(1),
        });
    }
    Ok(out)
}

fn load_intent_tx(
    tx: &Transaction<'_>,
    series_id: &SeriesId,
    operation_id: &OperationId,
) -> Result<Option<ApprovalIntentRecord>, ApprovalServiceError> {
    load_intent_conn(tx, series_id, operation_id)
}

fn load_intent_conn(
    conn: &Connection,
    series_id: &SeriesId,
    operation_id: &OperationId,
) -> Result<Option<ApprovalIntentRecord>, ApprovalServiceError> {
    type IntentRow = (
        Vec<u8>,
        String,
        Option<Vec<u8>>,
        Vec<u8>,
        Option<Vec<u8>>,
        Option<Vec<u8>>,
        Option<String>,
        String,
        String,
        Option<String>,
        String,
        String,
        String,
        Option<String>,
        i64,
        i64,
    );
    let row: Option<IntentRow> = conn
        .query_row(
            "SELECT request_fingerprint, target_relative_path, base_file_sha256,
                    target_file_sha256, reconciled_target_sha256, backup_sha256,
                    backup_relative_path, expected_parent_generation, result_generation,
                    activated_generation_id, approved_by, status, items_encoded,
                    last_detail, created_at_utc_ms, updated_at_utc_ms
             FROM p03_approval_intents
             WHERE series_id = ?1 AND operation_id = ?2",
            (series_id.as_str(), operation_id.as_str()),
            |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                    r.get(7)?,
                    r.get(8)?,
                    r.get(9)?,
                    r.get(10)?,
                    r.get(11)?,
                    r.get(12)?,
                    r.get(13)?,
                    r.get(14)?,
                    r.get(15)?,
                ))
            },
        )
        .optional()
        .map_err(|e| ApprovalServiceError::StorageFailure(e.to_string()))?;

    let Some((
        fp_v,
        target_relative_path,
        base_v,
        target_v,
        reconciled_v,
        backup_v,
        backup_relative_path,
        expected_parent_s,
        result_gen_s,
        activated_gen_s,
        approved_by,
        status_s,
        items_encoded,
        last_detail,
        created_at_utc_ms,
        updated_at_utc_ms,
    )) = row
    else {
        return Ok(None);
    };

    let request_fingerprint: [u8; 32] = fp_v
        .try_into()
        .map_err(|_| ApprovalServiceError::StorageFailure("request_fingerprint lỗi".to_owned()))?;
    let base_file_sha256 = base_v
        .map(|v| v.try_into())
        .transpose()
        .map_err(|_| ApprovalServiceError::StorageFailure("base_file_sha256 lỗi".to_owned()))?;
    let target_file_sha256: [u8; 32] = target_v
        .try_into()
        .map_err(|_| ApprovalServiceError::StorageFailure("target_file_sha256 lỗi".to_owned()))?;
    let reconciled_target_sha256 =
        reconciled_v
            .map(|v| v.try_into())
            .transpose()
            .map_err(|_| {
                ApprovalServiceError::StorageFailure("reconciled_target_sha256 lỗi".to_owned())
            })?;
    let backup_sha256 = backup_v
        .map(|v| v.try_into())
        .transpose()
        .map_err(|_| ApprovalServiceError::StorageFailure("backup_sha256 lỗi".to_owned()))?;
    let expected_parent_generation = GenerationId::parse(expected_parent_s).map_err(|_| {
        ApprovalServiceError::StorageFailure("expected_parent_generation lỗi".to_owned())
    })?;
    let result_generation = GenerationId::parse(result_gen_s)
        .map_err(|_| ApprovalServiceError::StorageFailure("result_generation lỗi".to_owned()))?;
    let activated_generation_id = activated_gen_s
        .map(GenerationId::parse)
        .transpose()
        .map_err(|_| {
            ApprovalServiceError::StorageFailure("activated_generation_id lỗi".to_owned())
        })?;
    let status = ApprovalIntentStatus::parse(&status_s)
        .ok_or_else(|| ApprovalServiceError::StorageFailure("intent status lỗi".to_owned()))?;
    let items = decode_materialized_items(&items_encoded)?;

    Ok(Some(ApprovalIntentRecord {
        operation_id: operation_id.clone(),
        series_id: series_id.clone(),
        target_relative_path,
        base_file_sha256,
        target_file_sha256,
        reconciled_target_sha256,
        backup_sha256,
        backup_relative_path,
        expected_parent_generation,
        result_generation,
        activated_generation_id,
        approved_by,
        request_fingerprint,
        status,
        items,
        last_detail,
        created_at_utc_ms,
        updated_at_utc_ms,
    }))
}

enum SkillChangeEvent {
    Added {
        entry: LocalSkillEntry,
    },
    Updated {
        entry: LocalSkillEntry,
        prev_scope: Option<LocalSkillScope>,
    },
    Disabled {
        entry_id: ScopeIdentifier,
    },
}

fn validate_intent_candidates_tx(
    tx: &Transaction<'_>,
    series_id: &SeriesId,
    intent: &ApprovalIntentRecord,
) -> Result<Option<String>, ApprovalServiceError> {
    for item in &intent.items {
        let Some(cand) = load_candidate_tx(tx, series_id, &item.candidate_id)? else {
            return Ok(Some(format!(
                "đề xuất `{}` không còn tồn tại khi kích hoạt",
                item.candidate_id
            )));
        };
        if cand.status != CandidateStatus::Pending {
            return Ok(Some(format!(
                "đề xuất `{}` đã chuyển sang trạng thái `{}` trước khi kích hoạt",
                item.candidate_id,
                cand.status.as_str()
            )));
        }
        if cand.version != item.candidate_version {
            return Ok(Some(format!(
                "đề xuất `{}` đã đổi phiên bản trước khi kích hoạt (intent v{}, hiện hành v{})",
                item.candidate_id, item.candidate_version, cand.version
            )));
        }
        if scope_canonical_key(&cand.scope) != scope_canonical_key(&item.entry.scope) {
            return Ok(Some(format!(
                "phạm vi của đề xuất `{}` đã đổi trước khi kích hoạt",
                item.candidate_id
            )));
        }
    }
    Ok(None)
}

fn lookup_keys_for_skill_entry(entry: &LocalSkillEntry) -> Vec<String> {
    let mut keys = Vec::new();
    match &entry.payload {
        LocalSkillPayload::Term { source_term, .. } => keys.push(source_term.trim().to_owned()),
        LocalSkillPayload::Character {
            source_name,
            aliases,
            ..
        } => {
            keys.push(source_name.trim().to_owned());
            for alias in aliases {
                if !alias.trim().is_empty() {
                    keys.push(alias.trim().to_owned());
                }
            }
        }
        LocalSkillPayload::Place { source_name, .. } => keys.push(source_name.trim().to_owned()),
        LocalSkillPayload::Addressing {
            speaker, listener, ..
        } => {
            keys.push(speaker.trim().to_owned());
            keys.push(listener.trim().to_owned());
        }
        LocalSkillPayload::Style { .. } | LocalSkillPayload::Exception { .. } => {}
    }
    keys.retain(|k| !k.is_empty());
    keys.sort();
    keys.dedup();
    keys
}

fn merge_invalidation_report(into: &mut InvalidationReport, other: InvalidationReport) {
    for (target, reasons) in other.affected {
        let slot = into.affected.entry(target).or_default();
        for reason in reasons {
            if !slot.contains(&reason) {
                slot.push(reason);
            }
        }
    }
    into.visited_nodes.extend(other.visited_nodes);
}

fn invalidate_for_skill_changes_tx(
    tx: &Transaction<'_>,
    series_id: &SeriesId,
    operation_id: &OperationId,
    result_generation: &GenerationId,
    updated_at: i64,
    changes: &[SkillChangeEvent],
) -> Result<(), ApprovalServiceError> {
    if changes.is_empty() {
        return Ok(());
    }
    let edges = read_edges_tx(tx, series_id)
        .map_err(|e| ApprovalServiceError::StorageFailure(e.to_string()))?;
    let occurrences = read_occurrences_tx(tx, series_id)
        .map_err(|e| ApprovalServiceError::StorageFailure(e.to_string()))?;
    if edges.is_empty() && occurrences.is_empty() {
        return Ok(());
    }
    let graph = DependencyGraph::new(series_id.clone(), edges)
        .map_err(|e| ApprovalServiceError::StorageFailure(e.to_string()))?;
    let mut combined = InvalidationReport::default();

    for change in changes {
        match change {
            SkillChangeEvent::Added { entry } => {
                let keys = lookup_keys_for_skill_entry(entry);
                let report = graph.evaluate_new_rule(
                    &entry.id,
                    &keys,
                    &RuleScope::WholeSeries,
                    &occurrences,
                );
                merge_invalidation_report(&mut combined, report);
            }
            SkillChangeEvent::Updated { entry, prev_scope } => {
                let keys = lookup_keys_for_skill_entry(entry);
                let node = DependencyNode::RuleEntry {
                    rule_id: entry.id.clone(),
                    rule_version: entry.version,
                };
                let prop = graph.propagate_node_change(
                    &node,
                    |hop_path| InvalidationReason::ContextItemChanged {
                        item_key: entry.id.as_str().to_owned(),
                        detail: format!(
                            "Quy ước `{}` đã cập nhật lên v{}",
                            entry.id, entry.version
                        ),
                        hop_path: hop_path.to_vec(),
                    },
                    true,
                );
                merge_invalidation_report(&mut combined, prop);

                let scope_changed = prev_scope
                    .as_ref()
                    .is_some_and(|ps| scope_canonical_key(ps) != scope_canonical_key(&entry.scope));
                if scope_changed {
                    let scope_rep = graph.evaluate_rule_scope_change(
                        &entry.id,
                        &keys,
                        &RuleScope::WholeSeries,
                        &RuleScope::WholeSeries,
                        &occurrences,
                    );
                    merge_invalidation_report(&mut combined, scope_rep);
                }
            }
            SkillChangeEvent::Disabled { entry_id } => {
                let node = DependencyNode::RuleEntry {
                    rule_id: entry_id.clone(),
                    rule_version: 0,
                };
                let prop = graph.propagate_node_change(
                    &node,
                    |_| InvalidationReason::RuleRemovedFromScope {
                        rule_id: entry_id.clone(),
                        previous_scope: "active".to_owned(),
                        new_scope: "disabled".to_owned(),
                    },
                    true,
                );
                merge_invalidation_report(&mut combined, prop);
            }
        }
    }

    if !combined.affected.is_empty() {
        apply_invalidation_report_tx(
            tx,
            series_id,
            operation_id,
            result_generation,
            updated_at,
            0,
            &combined,
        )
        .map_err(|e| ApprovalServiceError::StorageFailure(e.to_string()))?;
    }
    Ok(())
}

/// CP05-B02: Decodes `encode_fields`-encoded `to_id` for `shared_source` edges and returns
/// canonical `DependencyNode::canonical_key()` identifiers matching `source_id`.
fn query_dependent_nodes_for_shared_source(
    conn: &Connection,
    series_id: &SeriesId,
    source_id: &str,
) -> Result<Vec<String>, ApprovalServiceError> {
    let mut stmt = conn
        .prepare(
            "SELECT from_kind, from_id, to_id FROM p03_dependency_edges
             WHERE series_id = ?1 AND to_kind = 'shared_source'",
        )
        .map_err(|e| ApprovalServiceError::StorageFailure(e.to_string()))?;
    let rows = stmt
        .query_map([series_id.as_str()], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
            ))
        })
        .map_err(|e| ApprovalServiceError::StorageFailure(e.to_string()))?;

    let mut matched = BTreeSet::new();
    for row in rows {
        let (from_kind_s, from_id_enc, to_id_enc) =
            row.map_err(|e| ApprovalServiceError::StorageFailure(e.to_string()))?;
        let to_fields = match decode_fields(&to_id_enc) {
            Ok(f) => f,
            Err(_) => continue,
        };
        if to_fields.first().copied() != Some(source_id) {
            continue;
        }
        if let Ok(from_kind) = DependencyNodeKind::parse(&from_kind_s)
            && let Ok(from_node) = decode_node(from_kind, &from_id_enc)
        {
            matched.insert(from_node.canonical_key());
        } else {
            matched.insert(format!("{from_kind_s}:{from_id_enc}"));
        }
    }
    Ok(matched.into_iter().collect())
}

fn encode_scope(scope: &LocalSkillScope) -> (&'static str, Option<&str>) {
    match scope {
        LocalSkillScope::WholeSeries => ("whole_series", None),
        LocalSkillScope::Explicit(val) => ("explicit", Some(val.as_str())),
    }
}

fn decode_scope(kind: &str, value: Option<String>) -> LocalSkillScope {
    match (kind, value) {
        ("explicit", Some(val)) if !val.trim().is_empty() => LocalSkillScope::Explicit(val),
        _ => LocalSkillScope::WholeSeries,
    }
}

fn encode_choices(choices: &[CandidateChoiceOption]) -> String {
    let encoded_items: Vec<String> = choices
        .iter()
        .map(|c| {
            encode_fields(&[
                c.option_id.as_str(),
                c.label.as_str(),
                c.translated_value.as_str(),
                c.rationale.as_str(),
            ])
        })
        .collect();
    let refs: Vec<&str> = encoded_items.iter().map(String::as_str).collect();
    encode_fields(&refs)
}

fn decode_choices(encoded: &str) -> Result<Vec<CandidateChoiceOption>, ApprovalServiceError> {
    if encoded.is_empty() {
        return Ok(Vec::new());
    }
    let items = decode_fields(encoded)
        .map_err(|_| ApprovalServiceError::StorageFailure("choices_encoded lỗi".to_owned()))?;
    let mut out = Vec::with_capacity(items.len());
    for raw in items {
        let cols = decode_fields(raw)
            .map_err(|_| ApprovalServiceError::StorageFailure("choice row lỗi".to_owned()))?;
        if cols.len() != 4 {
            return Err(ApprovalServiceError::StorageFailure(
                "choice cols != 4".to_owned(),
            ));
        }
        out.push(CandidateChoiceOption {
            option_id: cols[0].to_owned(),
            label: cols[1].to_owned(),
            translated_value: cols[2].to_owned(),
            rationale: cols[3].to_owned(),
        });
    }
    Ok(out)
}

fn encode_materialized_items(items: &[MaterializedApprovalItem]) -> String {
    let encoded_items: Vec<String> = items
        .iter()
        .map(|it| {
            let (sk, sv) = encode_scope(&it.entry.scope);
            let payload_enc = encode_local_payload(&it.entry.payload);
            let ver_s = it.candidate_version.to_string();
            let entry_ver_s = it.entry.version.to_string();
            let src_line_s = it.entry.source_line.to_string();
            encode_fields(&[
                it.candidate_id.as_str(),
                ver_s.as_str(),
                it.chosen_option_id.as_str(),
                it.chosen_value.as_str(),
                it.entry.id.as_str(),
                entry_ver_s.as_str(),
                it.entry.section.as_str(),
                it.entry.title.as_str(),
                sk,
                sv.unwrap_or(""),
                payload_enc.as_str(),
                it.entry.notes.as_deref().unwrap_or(""),
                src_line_s.as_str(),
            ])
        })
        .collect();
    let refs: Vec<&str> = encoded_items.iter().map(String::as_str).collect();
    encode_fields(&refs)
}

fn decode_materialized_items(
    encoded: &str,
) -> Result<Vec<MaterializedApprovalItem>, ApprovalServiceError> {
    if encoded.is_empty() {
        return Ok(Vec::new());
    }
    let rows = decode_fields(encoded)
        .map_err(|_| ApprovalServiceError::StorageFailure("items_encoded lỗi".to_owned()))?;
    let mut out = Vec::with_capacity(rows.len());
    for raw in rows {
        let cols = decode_fields(raw)
            .map_err(|_| ApprovalServiceError::StorageFailure("intent item row lỗi".to_owned()))?;
        if cols.len() != 13 {
            return Err(ApprovalServiceError::StorageFailure(
                "intent item cols != 13".to_owned(),
            ));
        }
        let section = parse_section_kind(cols[6])
            .map_err(|e| ApprovalServiceError::StorageFailure(e.to_string()))?;
        let payload: LocalSkillPayload = decode_local_payload(section, cols[10])
            .map_err(|e| ApprovalServiceError::StorageFailure(e.to_string()))?;
        let scope = if cols[8] == "explicit" && !cols[9].is_empty() {
            LocalSkillScope::Explicit(cols[9].to_owned())
        } else {
            LocalSkillScope::WholeSeries
        };
        let entry = LocalSkillEntry {
            id: ScopeIdentifier::parse(cols[4])
                .map_err(|e| ApprovalServiceError::StorageFailure(e.to_string()))?,
            version: cols[5].parse::<u64>().unwrap_or(1),
            section,
            title: cols[7].to_owned(),
            scope,
            payload,
            notes: (!cols[11].is_empty()).then(|| cols[11].to_owned()),
            source_line: cols[12].parse::<usize>().unwrap_or(1),
        };
        out.push(MaterializedApprovalItem {
            candidate_id: ScopeIdentifier::parse(cols[0])
                .map_err(|e| ApprovalServiceError::StorageFailure(e.to_string()))?,
            candidate_version: cols[1].parse::<u64>().unwrap_or(1),
            chosen_option_id: cols[2].to_owned(),
            chosen_value: cols[3].to_owned(),
            entry,
        });
    }
    Ok(out)
}

fn fingerprint_publish_activate(
    series_id: &SeriesId,
    operation_id: &OperationId,
    expected_parent: &GenerationId,
    result_generation: &GenerationId,
    verified_file_sha: [u8; 32],
) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hash_field(&mut hasher, PUBLISH_ACTIVATE_DOMAIN);
    hash_field(&mut hasher, series_id.as_str().as_bytes());
    hash_field(&mut hasher, operation_id.as_str().as_bytes());
    hash_field(&mut hasher, expected_parent.as_str().as_bytes());
    hash_field(&mut hasher, result_generation.as_str().as_bytes());
    hash_field(&mut hasher, &verified_file_sha);
    hasher.finalize().into()
}

fn fingerprint_external_sync(
    series_id: &SeriesId,
    relative_path: &str,
    content_sha256: [u8; 32],
    operation_id: &OperationId,
    expected_parent: &GenerationId,
    result_generation: &GenerationId,
) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hash_field(&mut hasher, EXTERNAL_SYNC_DOMAIN);
    hash_field(&mut hasher, series_id.as_str().as_bytes());
    hash_field(&mut hasher, operation_id.as_str().as_bytes());
    hash_field(&mut hasher, expected_parent.as_str().as_bytes());
    hash_field(&mut hasher, result_generation.as_str().as_bytes());
    hash_field(&mut hasher, relative_path.as_bytes());
    hash_field(&mut hasher, &content_sha256);
    hasher.finalize().into()
}

fn derive_recovery_generation_id(
    parent: &GenerationId,
    operation_id: &OperationId,
) -> GenerationId {
    let mut hasher = Sha256::new();
    hash_field(&mut hasher, b"nt-p03-recovery-gen-v1");
    hash_field(&mut hasher, parent.as_str().as_bytes());
    hash_field(&mut hasher, operation_id.as_str().as_bytes());
    let digest: [u8; 32] = hasher.finalize().into();
    let hex = nt_domain::object::ObjectHash::from_bytes(digest).to_hex();
    GenerationId::parse(&hex[..32]).expect("32 lowercase hex is valid GenerationId")
}

fn current_utc_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}
