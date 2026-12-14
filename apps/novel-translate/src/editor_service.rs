//! Application/storage bridge for the UI-04 Japanese-Vietnamese Editor.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use nt_application::revision::{
    AuthorKind, BlockUnitRange, DraftProjectedUnit, DraftProjectionSpec, GenerationCommitError,
    GenerationId, MarkdownSyncRepository, OperationId, OutboxJobId, OutboxJobStatus, QualityState,
    RevisionAuthor, RevisionCommitError, RevisionHistoryEntry, RevisionId, RevisionRepository,
    SourceScopeAnchor, SyncMarkdownConfirmOutcome, SyncMarkdownConfirmRequest,
    SyncMarkdownPreviewOutcome, SyncMarkdownPreviewRequest, TranslationUnitId, TranslationUnitKey,
    TranslationUnitKind, TranslationUnitSnapshot, VolumeId, body_object_reference,
    derive_hex32_tag, render_draft_markdown,
};
use nt_application::workspace::open_workspace;
use nt_storage::{SqliteRevisionReader, SqliteRevisionRepository, SqliteWorkspaceRepository};
use nt_tui::book_reading::BookReadContent;
use nt_tui::{
    BookWorkspace, EditorChapterSeed, EditorCommands, EditorConfirmSyncRequest, EditorRubySpan,
    EditorSaveError, EditorSaveOutcome, EditorSaveRequest, EditorUnitView, EditorVolumeData,
    VolumeCommands,
};

use crate::import_service::ImportService;

static NEXT_EDITOR_OP_NONCE: AtomicU64 = AtomicU64::new(1);

pub(crate) struct EditorService {
    imports: Arc<ImportService>,
}

impl EditorService {
    pub(crate) fn new(imports: Arc<ImportService>) -> Self {
        Self { imports }
    }
}

impl EditorCommands for EditorService {
    fn load_volume(
        &self,
        workspace_root: &Path,
        volume_id: &VolumeId,
    ) -> Result<EditorVolumeData, String> {
        let meta = open_workspace(&SqliteWorkspaceRepository, workspace_root)
            .map_err(|err| format!("Không mở được workspace: {err:?}"))?;

        let mut reader = SqliteRevisionReader::open(workspace_root)
            .map_err(|err| format!("Không mở được revision reader: {err}"))?;
        let snap = reader
            .begin_snapshot()
            .map_err(|err| format!("Không đọc được snapshot revision: {err}"))?;
        let generation_id = snap.generation_id().clone();
        let saved_units: HashMap<TranslationUnitId, TranslationUnitSnapshot> = snap
            .read_volume_units(volume_id)
            .map_err(|err| format!("Không đọc được danh sách đơn vị đã lưu: {err}"))?
            .into_iter()
            .map(|u| (u.unit_id, u))
            .collect();
        let outbox_jobs = snap.read_outbox_jobs().unwrap_or_default();
        snap.finish()
            .map_err(|err| format!("Lỗi hoàn tất snapshot đọc: {err}"))?;

        let book_ws = BookWorkspace {
            path: workspace_root.to_path_buf(),
            series: meta.series.id.clone(),
            generation: generation_id.clone(),
        };
        let volume_title = self
            .imports
            .catalog(&book_ws)
            .ok()
            .and_then(|cat| {
                cat.volumes
                    .into_iter()
                    .find(|v| &v.id == volume_id)
                    .map(|v| v.title)
            })
            .unwrap_or_else(|| format!("Tập {}", &volume_id.as_str()[..8]));
        let outline = self
            .imports
            .book_reader()
            .outline(&book_ws, volume_id)
            .map_err(|err| format!("Không đọc được mục lục tập: {err:?}"))?;
        let Some(context) = outline.context.as_ref() else {
            return Ok(EditorVolumeData {
                workspace_root: workspace_root.to_path_buf(),
                series_id: meta.series.id,
                generation_id,
                volume_id: volume_id.clone(),
                volume_title,
                chapters: Vec::new(),
            });
        };

        let scope = SourceScopeAnchor {
            series_id: meta.series.id.clone(),
            volume_id: volume_id.clone(),
            epub_sha256: context.version.epub_sha256,
            parser_version: context.version.parser_version.clone(),
            mapping_version: context.version.mapping_version,
        };
        let vol_prefix = format!("drafts/{}/", volume_id.as_str());

        let mut chapters = Vec::with_capacity(outline.entries.len());
        for (entry_idx, entry) in outline.entries.iter().enumerate() {
            let anchor = format!("ch-{:04}", entry_idx + 1);
            let chapter_suffix = format!("/{anchor}.md");
            let latest_job = outbox_jobs.iter().rev().find(|job| {
                job.target_relative_path.starts_with(&vol_prefix)
                    && job.target_relative_path.ends_with(&chapter_suffix)
            });
            let default_markdown_path = latest_job
                .map(|job| job.target_relative_path.clone())
                .or_else(|| Some(format!("{vol_prefix}{anchor}.md")));
            let chapter_outbox_notice = latest_job.map(|job| job.status.user_notice().to_owned());

            let items = self.read_chapter_items(context, entry.id)?;
            let units = extract_chapter_units(
                &scope,
                items,
                &saved_units,
                chapter_outbox_notice.as_deref(),
            );
            chapters.push(EditorChapterSeed {
                volume_id: volume_id.clone(),
                chapter_anchor: anchor.clone(),
                chapter_title: entry.title.clone(),
                document_id: format!("{}:{anchor}", volume_id.as_str()),
                default_markdown_path,
                units,
            });
        }

        Ok(EditorVolumeData {
            workspace_root: workspace_root.to_path_buf(),
            series_id: meta.series.id,
            generation_id,
            volume_id: volume_id.clone(),
            volume_title,
            chapters,
        })
    }

    fn load_history(
        &self,
        workspace_root: &Path,
        volume_id: &VolumeId,
        unit_id: &TranslationUnitId,
    ) -> Result<Vec<RevisionHistoryEntry>, String> {
        nt_storage::read_unit_history_at(workspace_root, volume_id, unit_id)
            .map_err(|err| format!("Không đọc được lịch sử revision: {err}"))
    }

    fn save_revision(
        &self,
        request: EditorSaveRequest,
    ) -> Result<EditorSaveOutcome, EditorSaveError> {
        let meta = open_workspace(&SqliteWorkspaceRepository, &request.workspace_root)
            .map_err(|err| EditorSaveError::Other(format!("Không mở được workspace: {err:?}")))?;
        let repo = SqliteRevisionRepository::open(&request.workspace_root)
            .map_err(|err| EditorSaveError::Other(format!("Không mở được kho revision: {err}")))?;

        let (op_id, next_gen, rev_id) = alloc_ids(
            meta.series.id.as_str(),
            request.unit_id.to_hex().as_bytes(),
            request.new_vi_text.as_bytes(),
        )
        .map_err(EditorSaveError::Other)?;

        let outbox = self
            .build_chapter_outbox_plan(&request, &meta.series.id, &rev_id, &op_id)
            .map_err(EditorSaveError::Other)?;

        let body_object = body_object_reference(&request.new_vi_text);
        let write_req = nt_application::revision::RevisionWriteRequest {
            operation_id: op_id,
            expected_parent_generation: request.expected_parent_generation.clone(),
            result_generation: next_gen,
            unit_key: request.unit_key.clone(),
            unit_id: request.unit_id,
            revision_id: rev_id,
            parent_revision_id: request.parent_revision_id.clone(),
            body_object,
            author: RevisionAuthor {
                kind: AuthorKind::Human,
                label: "owner".to_owned(),
            },
            reason: request.reason.clone(),
            attached_objects: Vec::new(),
            outbox,
        };
        let outcome = match repo.save_revision(write_req, &request.new_vi_text) {
            Ok(outcome) => outcome,
            Err(
                RevisionCommitError::Commit(GenerationCommitError::StaleGeneration)
                | RevisionCommitError::ParentRevisionMismatch,
            ) => {
                return Err(read_competing_save_conflict(&request));
            }
            Err(err) => {
                return Err(EditorSaveError::Other(format!("Lỗi lưu revision: {err}")));
            }
        };

        let flushed = repo.flush_pending_outbox().unwrap_or_default();
        let notice = outcome
            .outbox
            .as_ref()
            .and_then(|queued| {
                flushed
                    .iter()
                    .find(|done| done.job_id == queued.job_id)
                    .map(|done| done.status.user_notice().to_owned())
                    .or_else(|| Some(queued.status.user_notice().to_owned()))
            })
            .unwrap_or_else(|| "Đã lưu revision mới (Chờ kiểm duyệt)".to_owned());

        Ok(EditorSaveOutcome {
            new_generation_id: outcome.generation.generation_id,
            revision_id: outcome.revision_id,
            unit_id: outcome.unit_id,
            quality_state: QualityState::PendingReview,
            notice,
        })
    }

    fn preview_markdown_sync(
        &self,
        workspace_root: &Path,
        volume_id: &VolumeId,
        relative_path: &str,
    ) -> Result<SyncMarkdownPreviewOutcome, String> {
        let repo = SqliteRevisionRepository::open(workspace_root)
            .map_err(|err| format!("Không mở được kho revision: {err}"))?;
        repo.preview_markdown_sync(SyncMarkdownPreviewRequest {
            volume_id: volume_id.clone(),
            relative_path: relative_path.to_owned(),
        })
        .map_err(|err| format!("Không đối chiếu được tệp Markdown: {err}"))
    }

    fn confirm_markdown_sync(
        &self,
        request: EditorConfirmSyncRequest,
    ) -> Result<SyncMarkdownConfirmOutcome, String> {
        let meta = open_workspace(&SqliteWorkspaceRepository, &request.workspace_root)
            .map_err(|err| format!("Không mở được workspace: {err:?}"))?;
        let repo = SqliteRevisionRepository::open(&request.workspace_root)
            .map_err(|err| format!("Không mở được kho revision: {err}"))?;
        let (op_id, next_gen, _) = alloc_ids(
            meta.series.id.as_str(),
            request.projection_id.to_hex().as_bytes(),
            request.relative_path.as_bytes(),
        )?;
        repo.confirm_markdown_sync(SyncMarkdownConfirmRequest {
            operation_id: op_id,
            expected_parent_generation: request.expected_parent_generation,
            result_generation: next_gen,
            volume_id: request.volume_id,
            projection_id: request.projection_id,
            relative_path: request.relative_path,
            expected_disk_sha256: request.expected_disk_sha256,
            unit_expectations: request.unit_expectations,
            conflict_decisions: request.conflict_decisions,
            relink_assignments: request.relink_assignments,
            author: RevisionAuthor {
                kind: AuthorKind::Human,
                label: "owner".to_owned(),
            },
            update_disk_projection: request.update_disk_projection,
        })
        .map_err(|err| format!("Không xác nhận được đồng bộ Markdown: {err}"))
    }
}

fn alloc_ids(
    series_id: &str,
    subject: &[u8],
    payload: &[u8],
) -> Result<(OperationId, GenerationId, RevisionId), String> {
    let nonce = NEXT_EDITOR_OP_NONCE.fetch_add(1, Ordering::Relaxed);
    let now_ns = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let nonce_bytes = nonce.to_le_bytes();
    let time_bytes = now_ns.to_le_bytes();

    let op_hex = derive_hex32_tag(
        b"nt-tui-op-v1",
        &[
            series_id.as_bytes(),
            subject,
            payload,
            &nonce_bytes,
            &time_bytes,
        ],
    );
    let gen_hex = derive_hex32_tag(
        b"nt-tui-gen-v1",
        &[series_id.as_bytes(), subject, &nonce_bytes, &time_bytes],
    );
    let rev_hex = derive_hex32_tag(
        b"nt-tui-rev-v1",
        &[
            series_id.as_bytes(),
            subject,
            payload,
            &nonce_bytes,
            &time_bytes,
        ],
    );

    let op_id = OperationId::parse(op_hex).map_err(|err| err.to_string())?;
    let gen_id = GenerationId::parse(gen_hex).map_err(|err| err.to_string())?;
    let rev_id = RevisionId::parse(rev_hex).map_err(|err| err.to_string())?;
    Ok((op_id, gen_id, rev_id))
}

impl EditorService {
    fn read_chapter_items(
        &self,
        context: &nt_tui::book_reading::BookReadContext,
        entry_id: nt_tui::book_reading::BookEntryId,
    ) -> Result<Vec<nt_tui::book_reading::BookReadItem>, String> {
        let mut items = Vec::new();
        let mut cursor = 0_u64;
        loop {
            let page = self
                .imports
                .book_reader()
                .read_content(context, entry_id, cursor, 512)
                .map_err(|err| format!("Không đọc được nội dung chương: {err:?}"))?;
            items.extend(page.items);
            match page.next {
                Some(next) => cursor = next,
                None => break,
            }
        }
        Ok(items)
    }

    fn build_chapter_outbox_plan(
        &self,
        request: &EditorSaveRequest,
        series_id: &nt_application::revision::SeriesId,
        rev_id: &RevisionId,
        op_id: &OperationId,
    ) -> Result<Option<nt_application::revision::OutboxProjectionPlan>, String> {
        let mut reader = SqliteRevisionReader::open(&request.workspace_root)
            .map_err(|err| format!("Không mở được revision reader: {err}"))?;
        let snap = reader
            .begin_snapshot()
            .map_err(|err| format!("Không đọc được snapshot outbox: {err}"))?;
        let saved_units: HashMap<TranslationUnitId, TranslationUnitSnapshot> = snap
            .read_volume_units(&request.volume_id)
            .map_err(|err| format!("Không đọc được danh sách đơn vị đã lưu: {err}"))?
            .into_iter()
            .map(|u| (u.unit_id, u))
            .collect();
        let outbox_jobs = snap.read_outbox_jobs().unwrap_or_default();
        let snap_gen = snap.generation_id().clone();
        snap.finish()
            .map_err(|err| format!("Lỗi đóng snapshot outbox: {err}"))?;

        let book_ws = BookWorkspace {
            path: request.workspace_root.clone(),
            series: series_id.clone(),
            generation: snap_gen,
        };
        let outline = self
            .imports
            .book_reader()
            .outline(&book_ws, &request.volume_id)
            .map_err(|err| format!("Không đọc được mục lục tập: {err:?}"))?;
        let Some(context) = outline.context.as_ref() else {
            return Ok(None);
        };
        let chapter_idx = outline
            .entries
            .iter()
            .enumerate()
            .find_map(|(idx, _)| {
                (format!("ch-{:04}", idx + 1) == request.chapter_anchor).then_some(idx)
            })
            .ok_or_else(|| {
                format!(
                    "Không tìm thấy chương '{}' trong mục lục tập.",
                    request.chapter_anchor
                )
            })?;
        let entry = &outline.entries[chapter_idx];
        let scope = SourceScopeAnchor {
            series_id: series_id.clone(),
            volume_id: request.volume_id.clone(),
            epub_sha256: context.version.epub_sha256,
            parser_version: context.version.parser_version.clone(),
            mapping_version: context.version.mapping_version,
        };
        let items = self.read_chapter_items(context, entry.id)?;
        let unit_views = extract_chapter_units(&scope, items, &saved_units, None);

        let mut projected_units = Vec::new();
        let mut saw_target = false;
        for uv in unit_views {
            let Some(uid) = uv.unit_id else {
                continue;
            };
            let kind = uv
                .unit_key
                .as_ref()
                .map_or(TranslationUnitKind::Body, |k| k.kind);
            if uid == request.unit_id {
                saw_target = true;
                projected_units.push(DraftProjectedUnit {
                    unit_id: uid,
                    kind,
                    revision_id: rev_id.clone(),
                    text: request.new_vi_text.clone(),
                });
            } else if let Some(existing) = saved_units.get(&uid) {
                projected_units.push(DraftProjectedUnit {
                    unit_id: uid,
                    kind: existing.kind,
                    revision_id: existing.current.revision_id.clone(),
                    text: existing.current.body_utf8.clone(),
                });
            }
        }
        if !saw_target {
            projected_units.push(DraftProjectedUnit {
                unit_id: request.unit_id,
                kind: request.unit_key.kind,
                revision_id: rev_id.clone(),
                text: request.new_vi_text.clone(),
            });
        }

        let vol_prefix = format!("drafts/{}/", request.volume_id.as_str());
        let chapter_suffix = format!("/{}.md", request.chapter_anchor);
        let rel_path = outbox_jobs
            .iter()
            .rev()
            .find(|job| {
                job.target_relative_path.starts_with(&vol_prefix)
                    && job.target_relative_path.ends_with(&chapter_suffix)
            })
            .map(|job| job.target_relative_path.clone())
            .unwrap_or_else(|| format!("{vol_prefix}{}.md", request.chapter_anchor));
        let expected_previous_file_sha256 = outbox_jobs
            .iter()
            .rev()
            .find(|job| {
                job.target_relative_path == rel_path && job.status == OutboxJobStatus::Completed
            })
            .map(|job| job.target_content_sha256);

        let spec = DraftProjectionSpec {
            scope,
            chapter_anchor: request.chapter_anchor.clone(),
            readonly_preamble: Some(format!("# {}", entry.title)),
            units: projected_units,
        };
        let rendered = render_draft_markdown(&spec)
            .map_err(|err| format!("Lỗi dựng bản thảo Markdown: {err}"))?;
        let job_hex = derive_hex32_tag(
            b"nt-tui-outbox-job-v1",
            &[
                series_id.as_str().as_bytes(),
                op_id.as_str().as_bytes(),
                rel_path.as_bytes(),
            ],
        );
        let job_id = OutboxJobId::parse(job_hex).map_err(|err| err.to_string())?;
        rendered
            .into_outbox_plan(
                job_id,
                request.chapter_anchor.clone(),
                rel_path,
                expected_previous_file_sha256,
            )
            .map(Some)
            .map_err(|err| format!("Lỗi tạo kế hoạch outbox: {err}"))
    }
}

fn read_competing_save_conflict(request: &EditorSaveRequest) -> EditorSaveError {
    let Ok(mut reader) = SqliteRevisionReader::open(&request.workspace_root) else {
        return EditorSaveError::Other(
            "Revision thay đổi đồng thời nhưng không đọc lại được snapshot mới.".to_owned(),
        );
    };
    let Ok(snap) = reader.begin_snapshot() else {
        return EditorSaveError::Other(
            "Revision thay đổi đồng thời nhưng không đọc lại được snapshot mới.".to_owned(),
        );
    };
    let latest_generation_id = snap.generation_id().clone();
    let unit_snap = snap
        .read_unit_snapshot(&request.volume_id, &request.unit_id)
        .ok()
        .flatten();
    let history = snap
        .read_unit_history(&request.volume_id, &request.unit_id)
        .unwrap_or_default();
    let _ = snap.finish();

    let latest_revision_id = unit_snap.as_ref().map(|u| u.current.revision_id.clone());
    let current_text = unit_snap.map(|u| u.current.body_utf8).unwrap_or_default();
    let base_text = request.parent_revision_id.as_ref().and_then(|parent_id| {
        history
            .into_iter()
            .find(|h| &h.revision_id == parent_id)
            .map(|h| h.body_utf8)
    });

    EditorSaveError::CompetingUpdate {
        latest_generation_id,
        latest_revision_id,
        base_text,
        current_text,
        detail: "Cơ sở dữ liệu vừa có revision mới hơn từ tác vụ khác; hãy chọn giữ hoặc ghi đè."
            .to_owned(),
    }
}

fn extract_chapter_units(
    scope: &SourceScopeAnchor,
    items: Vec<nt_tui::book_reading::BookReadItem>,
    saved_units: &HashMap<TranslationUnitId, TranslationUnitSnapshot>,
    chapter_outbox_notice: Option<&str>,
) -> Vec<EditorUnitView> {
    let mut units = Vec::new();
    let mut para_text = String::new();
    let mut para_ruby: Vec<EditorRubySpan> = Vec::new();
    let mut para_ranges: Vec<BlockUnitRange> = Vec::new();
    let mut para_heading = false;
    let mut body_idx = 1usize;

    let flush_para = |text: &mut String,
                      ruby: &mut Vec<EditorRubySpan>,
                      ranges: &mut Vec<BlockUnitRange>,
                      heading: &mut bool,
                      body_counter: &mut usize,
                      out: &mut Vec<EditorUnitView>| {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            text.clear();
            ruby.clear();
            ranges.clear();
            *heading = false;
            return;
        }
        let kind = if *heading {
            TranslationUnitKind::ChapterTitle
        } else {
            TranslationUnitKind::Body
        };
        let order_label = if kind == TranslationUnitKind::ChapterTitle {
            "Tiêu đề".to_owned()
        } else {
            let label = format!("Đoạn {}", *body_counter);
            *body_counter += 1;
            label
        };

        if ranges.is_empty() {
            out.push(EditorUnitView {
                unit_key: None,
                unit_id: None,
                order_label,
                source_jp: trimmed.to_owned(),
                ruby_spans: std::mem::take(ruby),
                current_revision_id: None,
                current_vi: None,
                state: None,
                outbox_notice: None,
                edit_blocked_reason: Some(
                    "Đoạn nguyên tác thiếu block/range trong mapping nên chỉ xem (không lưu revision)."
                        .to_owned(),
                ),
            });
            text.clear();
            *heading = false;
            return;
        }

        let unit_key = TranslationUnitKey {
            scope: scope.clone(),
            kind,
            unit_ranges: std::mem::take(ranges),
        };
        match unit_key.derive_unit_id() {
            Ok(unit_id) => {
                let existing = saved_units.get(&unit_id);
                out.push(EditorUnitView {
                    unit_key: Some(unit_key),
                    unit_id: Some(unit_id),
                    order_label,
                    source_jp: trimmed.to_owned(),
                    ruby_spans: std::mem::take(ruby),
                    current_revision_id: existing.map(|s| s.current.revision_id.clone()),
                    current_vi: existing.map(|s| s.current.body_utf8.clone()),
                    state: existing.map(|s| s.state.clone()),
                    outbox_notice: existing.and(chapter_outbox_notice).map(str::to_owned),
                    edit_blocked_reason: None,
                });
            }
            Err(_) => {
                out.push(EditorUnitView {
                    unit_key: None,
                    unit_id: None,
                    order_label,
                    source_jp: trimmed.to_owned(),
                    ruby_spans: std::mem::take(ruby),
                    current_revision_id: None,
                    current_vi: None,
                    state: None,
                    outbox_notice: None,
                    edit_blocked_reason: Some(
                        "Không dựng được mã đơn vị từ phạm vi mapping; chỉ xem (không lưu revision)."
                            .to_owned(),
                    ),
                });
            }
        }
        text.clear();
        *heading = false;
    };

    for item in items {
        match item.content {
            BookReadContent::Text { text, heading } => {
                para_heading |= heading;
                para_text.push_str(&text);
            }
            BookReadContent::Ruby { base, annotation } => {
                para_text.push_str(&base);
                para_ruby.push(EditorRubySpan {
                    surface: base,
                    reading: annotation,
                });
            }
            BookReadContent::LineBreak => {
                para_text.push('\n');
            }
            BookReadContent::SceneBreak => {
                para_text.push_str("* * *");
            }
            BookReadContent::Image { .. } | BookReadContent::Marker { .. } => {}
        }

        if let (Some(block_id), Some(start), Some(end)) =
            (item.source.block, item.source.start, item.source.end)
            && end > start
        {
            if let Some(last) = para_ranges.last_mut()
                && last.canonical_path == item.source.path
                && last.block_id == block_id
                && last.end == start
            {
                last.end = end;
            } else {
                para_ranges.push(BlockUnitRange {
                    canonical_path: item.source.path,
                    block_id,
                    start,
                    end,
                });
            }
        }

        if item.paragraph_end {
            flush_para(
                &mut para_text,
                &mut para_ruby,
                &mut para_ranges,
                &mut para_heading,
                &mut body_idx,
                &mut units,
            );
        }
    }
    flush_para(
        &mut para_text,
        &mut para_ruby,
        &mut para_ranges,
        &mut para_heading,
        &mut body_idx,
        &mut units,
    );
    units
}

#[cfg(test)]
mod unit_tests {
    use super::extract_chapter_units;
    use nt_application::revision::{SeriesId, SourceScopeAnchor, VolumeId};
    use nt_tui::book_reading::{BookReadContent, BookReadItem, BookSourceLocation};
    use std::collections::HashMap;

    #[test]
    fn tc11d_extract_chapter_units_preserves_anchorless_paragraph_as_readonly() {
        let scope = SourceScopeAnchor {
            series_id: SeriesId::parse("00000000000000000000000000000001").unwrap(),
            volume_id: VolumeId::parse("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa").unwrap(),
            epub_sha256: [1; 32],
            parser_version: "p1".to_owned(),
            mapping_version: [2; 32],
        };
        let items = vec![BookReadItem {
            paragraph_end: true,
            source: BookSourceLocation {
                path: "OEBPS/ch01.xhtml".to_owned(),
                block: None,
                start: None,
                end: None,
                line: None,
                column: None,
            },
            content: BookReadContent::Text {
                text: "範囲のない注記。".to_owned(),
                heading: false,
            },
        }];
        let units = extract_chapter_units(&scope, items, &HashMap::new(), None);
        assert_eq!(units.len(), 1);
        assert_eq!(units[0].order_label, "Đoạn 1");
        assert_eq!(units[0].source_jp, "範囲のない注記。");
        assert!(!units[0].is_editable());
        assert!(units[0].unit_id.is_none());
        assert!(units[0].edit_blocked_reason.is_some());
    }
}
