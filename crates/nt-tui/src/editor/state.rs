//! Interactive UI-04 Editor state, per-document draft retention, and guarded async worker.

use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

use crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use nt_application::revision::{
    GenerationId, RelinkAssignment, RelinkChoice, RelinkSegmentReason, RevisionHistoryEntry,
    RevisionId, SyncConflictChoice, SyncConflictDecision, SyncMarkdownConfirmOutcome,
    SyncMarkdownPreviewOutcome, SyncUnitResolution, ThreeAxisState, TranslationUnitId,
    TranslationUnitKey, VolumeId,
};

use super::commands::{
    EditorChapterSeed, EditorCommands, EditorConfirmSyncRequest, EditorSaveError,
    EditorSaveOutcome, EditorSaveRequest, EditorUnitView, EditorVolumeData, NoopEditorCommands,
};
use crate::input::EventLayer;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum EditorMode {
    Normal,
    Compose,
    History,
    SyncModal,
    SaveConflict,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum EditorPaneFocus {
    Units,
    Compose,
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub(crate) struct DocUiKey {
    pub workspace_root: PathBuf,
    pub volume_id: String,
    pub document_id: String,
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub(crate) struct DraftKey {
    pub workspace_root: PathBuf,
    pub volume_id: String,
    pub document_id: String,
    pub unit_id: TranslationUnitId,
    pub base_revision_id: Option<RevisionId>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct RequestGuardKey {
    pub request_id: u64,
    pub workspace_id: PathBuf,
    pub volume_id: VolumeId,
    pub document_id: String,
    pub unit_id: Option<TranslationUnitId>,
    pub base_revision_id: Option<RevisionId>,
    pub draft_version: u64,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct DocUiState {
    pub selected_unit: usize,
    pub unit_list_scroll: usize,
    pub source_scroll: usize,
    pub history_scroll: usize,
    pub pane_focus: Option<EditorPaneFocus>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct DraftBuffer {
    pub text: String,
    pub cursor_byte: usize,
    pub version: u64,
    pub dirty: bool,
}

impl DraftBuffer {
    pub(crate) fn from_initial(initial: &str) -> Self {
        Self {
            text: initial.to_owned(),
            cursor_byte: initial.len(),
            version: 0,
            dirty: false,
        }
    }

    pub(crate) fn insert_char(&mut self, ch: char) {
        if ch.is_control() && ch != '\n' {
            return;
        }
        let pos = clamp_char_boundary(&self.text, self.cursor_byte);
        self.text.insert(pos, ch);
        self.cursor_byte = pos + ch.len_utf8();
        self.version += 1;
        self.dirty = true;
    }

    pub(crate) fn insert_str(&mut self, value: &str) {
        if value.is_empty() {
            return;
        }
        let pos = clamp_char_boundary(&self.text, self.cursor_byte);
        self.text.insert_str(pos, value);
        self.cursor_byte = pos + value.len();
        self.version += 1;
        self.dirty = true;
    }

    pub(crate) fn backspace(&mut self) -> bool {
        let pos = clamp_char_boundary(&self.text, self.cursor_byte);
        if pos == 0 {
            return false;
        }
        let Some((prev_idx, _)) = self.text[..pos].char_indices().next_back() else {
            return false;
        };
        self.text.replace_range(prev_idx..pos, "");
        self.cursor_byte = prev_idx;
        self.version += 1;
        self.dirty = true;
        true
    }

    pub(crate) fn delete_forward(&mut self) -> bool {
        let pos = clamp_char_boundary(&self.text, self.cursor_byte);
        if pos >= self.text.len() {
            return false;
        }
        let Some((_, ch)) = self.text[pos..].char_indices().next() else {
            return false;
        };
        self.text.replace_range(pos..pos + ch.len_utf8(), "");
        self.version += 1;
        self.dirty = true;
        true
    }

    pub(crate) fn move_left(&mut self) {
        let pos = clamp_char_boundary(&self.text, self.cursor_byte);
        if let Some((prev, _)) = self.text[..pos].char_indices().next_back() {
            self.cursor_byte = prev;
        }
    }

    pub(crate) fn move_right(&mut self) {
        let pos = clamp_char_boundary(&self.text, self.cursor_byte);
        if let Some((_, ch)) = self.text[pos..].char_indices().next() {
            self.cursor_byte = pos + ch.len_utf8();
        }
    }

    pub(crate) fn move_home(&mut self) {
        let pos = clamp_char_boundary(&self.text, self.cursor_byte);
        let start = self.text[..pos].rfind('\n').map_or(0, |idx| idx + 1);
        self.cursor_byte = start;
    }

    pub(crate) fn move_end(&mut self) {
        let pos = clamp_char_boundary(&self.text, self.cursor_byte);
        let end = self.text[pos..]
            .find('\n')
            .map_or(self.text.len(), |rel| pos + rel);
        self.cursor_byte = end;
    }

    pub(crate) fn move_vertical(&mut self, down: bool) {
        let (cur_line, cur_col) = self.cursor_line_col();
        let target_line = if down {
            cur_line.saturating_add(1)
        } else if cur_line > 0 {
            cur_line - 1
        } else {
            return;
        };
        let mut line_start = 0;
        for (idx, line) in self.text.split('\n').enumerate() {
            if idx == target_line {
                let target_col = cur_col.min(line.chars().count());
                let byte_in_line = line
                    .char_indices()
                    .nth(target_col)
                    .map_or(line.len(), |(b, _)| b);
                self.cursor_byte = line_start + byte_in_line;
                return;
            }
            line_start += line.len() + 1;
        }
    }

    pub(crate) fn cursor_line_col(&self) -> (usize, usize) {
        let pos = clamp_char_boundary(&self.text, self.cursor_byte);
        let prefix = &self.text[..pos];
        let line = prefix.matches('\n').count();
        let line_start = prefix.rfind('\n').map_or(0, |idx| idx + 1);
        let col = prefix[line_start..].chars().count();
        (line, col)
    }
}

fn clamp_char_boundary(s: &str, mut byte_idx: usize) -> usize {
    byte_idx = byte_idx.min(s.len());
    while byte_idx > 0 && !s.is_char_boundary(byte_idx) {
        byte_idx -= 1;
    }
    byte_idx
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum RelinkUiSelection {
    Candidate(usize),
    Discard,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct SaveConflictState {
    pub workspace_root: PathBuf,
    pub volume_id: VolumeId,
    pub document_id: String,
    pub chapter_anchor: String,
    pub unit_key: TranslationUnitKey,
    pub unit_id: TranslationUnitId,
    pub stale_parent_revision_id: Option<RevisionId>,
    pub latest_generation_id: GenerationId,
    pub latest_revision_id: Option<RevisionId>,
    pub base_text: String,
    pub draft_text: String,
    pub current_text: String,
    pub selected_choice: usize,
}

#[derive(Clone, Debug)]
pub(crate) struct SyncModalState {
    pub path_input: String,
    pub path_focused: bool,
    pub preview: Option<SyncMarkdownPreviewOutcome>,
    pub selected_item: usize,
    pub conflict_choices: BTreeMap<TranslationUnitId, SyncConflictChoice>,
    pub relink_selections: BTreeMap<String, RelinkUiSelection>,
    pub unsaved_drafts: BTreeMap<TranslationUnitId, String>,
    pub latest_preview_request_id: u64,
    pub busy: bool,
    pub status: Option<String>,
}

impl SyncModalState {
    fn new(default_path: &str, unsaved_drafts: BTreeMap<TranslationUnitId, String>) -> Self {
        let initial_status = if !unsaved_drafts.is_empty() {
            Some(format!(
                "Cảnh báo: {} đơn vị đang có bản nháp chưa lưu trong Editor.",
                unsaved_drafts.len()
            ))
        } else {
            None
        };
        Self {
            path_input: default_path.to_owned(),
            path_focused: default_path.is_empty(),
            preview: None,
            selected_item: 0,
            conflict_choices: BTreeMap::new(),
            relink_selections: BTreeMap::new(),
            unsaved_drafts,
            latest_preview_request_id: 0,
            busy: false,
            status: initial_status,
        }
    }

    pub(crate) fn conflict_unit_ids(&self) -> Vec<TranslationUnitId> {
        self.preview
            .as_ref()
            .map(|p| {
                p.unit_plans
                    .iter()
                    .filter(|u| u.resolution == SyncUnitResolution::Conflict)
                    .map(|u| u.unit_id)
                    .collect()
            })
            .unwrap_or_default()
    }

    pub(crate) fn total_selectable_items(&self) -> usize {
        let conflicts = self.conflict_unit_ids().len();
        let relinks = self.preview.as_ref().map_or(0, |p| p.relink_segments.len());
        conflicts + relinks
    }
}

pub(crate) enum WorkerReply {
    VolumeLoaded {
        guard: RequestGuardKey,
        result: Result<EditorVolumeData, String>,
    },
    HistoryLoaded {
        guard: RequestGuardKey,
        unit_id: TranslationUnitId,
        result: Result<Vec<RevisionHistoryEntry>, String>,
    },
    RevisionSaved {
        guard: RequestGuardKey,
        result: Result<EditorSaveOutcome, EditorSaveError>,
        saved_text: String,
    },
    SyncPreviewed {
        guard: RequestGuardKey,
        result: Result<SyncMarkdownPreviewOutcome, String>,
    },
    SyncConfirmed {
        guard: RequestGuardKey,
        result: Result<SyncMarkdownConfirmOutcome, String>,
    },
}

pub(crate) struct EditorController {
    commands: Arc<dyn EditorCommands>,
    reply_tx: Sender<WorkerReply>,
    reply_rx: Receiver<WorkerReply>,
    next_request_id: u64,
    mode: EditorMode,
    active_workspace: Option<PathBuf>,
    active_volume: Option<VolumeId>,
    active_chapter_idx: usize,
    last_synced_import_selection: Option<(Option<PathBuf>, Option<VolumeId>, Option<usize>)>,
    loaded_volumes: HashMap<(PathBuf, String), EditorVolumeData>,
    loading_target: Option<(PathBuf, String, u64)>,
    failed_volumes: HashMap<(PathBuf, String), String>,
    doc_ui: HashMap<DocUiKey, DocUiState>,
    drafts: HashMap<DraftKey, DraftBuffer>,
    history_cache: HashMap<(PathBuf, String, TranslationUnitId), Vec<RevisionHistoryEntry>>,
    sync_modal: Option<SyncModalState>,
    save_conflict: Option<SaveConflictState>,
    status_line: Option<String>,
    in_flight_saves: usize,
    latest_gen_request_id: u64,
    latest_save_request_id_by_unit: HashMap<TranslationUnitId, u64>,
    last_revision_for_test: Option<RequestGuardKey>,
}

impl fmt::Debug for EditorController {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EditorController")
            .field("mode", &self.mode)
            .field("active_volume", &self.active_volume)
            .field("active_chapter_idx", &self.active_chapter_idx)
            .field("in_flight_saves", &self.in_flight_saves)
            .finish()
    }
}

impl Default for EditorController {
    fn default() -> Self {
        Self::new(Arc::new(NoopEditorCommands))
    }
}

impl EditorController {
    pub(crate) fn new(commands: Arc<dyn EditorCommands>) -> Self {
        let (reply_tx, reply_rx) = mpsc::channel();
        Self {
            commands,
            reply_tx,
            reply_rx,
            next_request_id: 1,
            mode: EditorMode::Normal,
            active_workspace: None,
            active_volume: None,
            active_chapter_idx: 0,
            last_synced_import_selection: None,
            loaded_volumes: HashMap::new(),
            loading_target: None,
            failed_volumes: HashMap::new(),
            doc_ui: HashMap::new(),
            drafts: HashMap::new(),
            history_cache: HashMap::new(),
            sync_modal: None,
            save_conflict: None,
            status_line: None,
            in_flight_saves: 0,
            latest_gen_request_id: 0,
            latest_save_request_id_by_unit: HashMap::new(),
            last_revision_for_test: None,
        }
    }

    pub(crate) fn mode(&self) -> EditorMode {
        self.mode
    }

    pub(crate) fn captures_shell_input(&self) -> bool {
        matches!(
            self.mode,
            EditorMode::Compose
                | EditorMode::History
                | EditorMode::SyncModal
                | EditorMode::SaveConflict
        )
    }

    pub(crate) fn has_any_dirty_draft(&self) -> bool {
        self.drafts.values().any(|d| d.dirty)
    }

    pub(crate) fn active_chapter_idx(&self) -> usize {
        self.active_chapter_idx
    }

    pub(crate) fn status_line(&self) -> Option<&str> {
        self.status_line.as_deref()
    }

    pub(crate) fn failed_load_message(&self) -> Option<&str> {
        let ws = self.active_workspace.as_ref()?;
        let vol = self.active_volume.as_ref()?;
        self.failed_volumes
            .get(&(ws.clone(), vol.as_str().to_owned()))
            .map(String::as_str)
    }

    pub(crate) fn is_saving(&self) -> bool {
        self.in_flight_saves > 0
    }

    pub(crate) fn sync_modal(&self) -> Option<&SyncModalState> {
        self.sync_modal.as_ref()
    }

    pub(crate) fn save_conflict(&self) -> Option<&SaveConflictState> {
        self.save_conflict.as_ref()
    }

    pub(crate) fn close_sync_modal(&mut self) {
        self.sync_modal = None;
        if self.mode == EditorMode::SyncModal {
            self.mode = EditorMode::Normal;
        }
    }

    pub(crate) fn set_chapter_index(&mut self, chapter_idx: usize) {
        if let Some(vol) = self.active_volume_data()
            && !vol.chapters.is_empty()
        {
            self.active_chapter_idx = chapter_idx.min(vol.chapters.len() - 1);
            if matches!(self.mode, EditorMode::History) {
                self.request_active_history();
            }
        }
    }

    pub(crate) fn ensure_active_volume(
        &mut self,
        workspace_root: Option<&Path>,
        volume_id: Option<&VolumeId>,
        preferred_chapter: Option<usize>,
    ) {
        let next_ws = workspace_root.map(Path::to_path_buf);
        let next_vol = volume_id.cloned();
        let current_selection = (next_ws.clone(), next_vol.clone(), preferred_chapter);
        let selection_changed =
            self.last_synced_import_selection.as_ref() != Some(&current_selection);
        let target_changed = self.active_workspace != next_ws || self.active_volume != next_vol;
        self.last_synced_import_selection = Some(current_selection);

        if target_changed {
            self.active_workspace = next_ws.clone();
            self.active_volume = next_vol.clone();
            if self.mode != EditorMode::Normal {
                self.mode = EditorMode::Normal;
            }
            self.sync_modal = None;
            self.save_conflict = None;
            self.active_chapter_idx = preferred_chapter.unwrap_or(0);
        } else if selection_changed
            && let Some(idx) = preferred_chapter
            && let Some(vol) = self.active_volume_data()
            && idx < vol.chapters.len()
        {
            self.active_chapter_idx = idx;
        }

        if let (Some(ws), Some(vol)) = (next_ws, next_vol) {
            let key = (ws.clone(), vol.as_str().to_owned());
            let already_loading = self
                .loading_target
                .as_ref()
                .is_some_and(|(lw, lv, _)| (lw, lv.as_str()) == (&ws, vol.as_str()));
            if !self.loaded_volumes.contains_key(&key)
                && !self.failed_volumes.contains_key(&key)
                && !already_loading
            {
                self.request_load_volume(ws, vol);
            }
        }
    }

    pub(crate) fn retry_load_volume(&mut self) {
        let (Some(ws), Some(vol)) = (self.active_workspace.clone(), self.active_volume.clone())
        else {
            return;
        };
        let key = (ws.clone(), vol.as_str().to_owned());
        self.failed_volumes.remove(&key);
        self.loaded_volumes.remove(&key);
        self.status_line = Some("Đang thử tải lại dữ liệu tập...".to_owned());
        self.request_load_volume(ws, vol);
    }

    pub(crate) fn request_load_volume(&mut self, workspace_root: PathBuf, volume_id: VolumeId) {
        let request_id = self.alloc_request_id();
        self.loading_target = Some((
            workspace_root.clone(),
            volume_id.as_str().to_owned(),
            request_id,
        ));
        let guard = RequestGuardKey {
            request_id,
            workspace_id: workspace_root.clone(),
            volume_id: volume_id.clone(),
            document_id: String::new(),
            unit_id: None,
            base_revision_id: None,
            draft_version: 0,
        };
        let commands = Arc::clone(&self.commands);
        let tx = self.reply_tx.clone();
        thread::spawn(move || {
            let result = commands.load_volume(&workspace_root, &volume_id);
            let _ = tx.send(WorkerReply::VolumeLoaded { guard, result });
        });
    }

    pub(crate) fn request_active_history(&mut self) {
        let Some((ws, vol_id, doc_id, _anchor, unit)) = self.active_unit_owned() else {
            return;
        };
        let Some(uid) = unit.unit_id else {
            self.status_line = unit.edit_blocked_reason;
            return;
        };
        let guard = RequestGuardKey {
            request_id: self.alloc_request_id(),
            workspace_id: ws.clone(),
            volume_id: vol_id.clone(),
            document_id: doc_id,
            unit_id: Some(uid),
            base_revision_id: unit.current_revision_id.clone(),
            draft_version: 0,
        };
        let commands = Arc::clone(&self.commands);
        let tx = self.reply_tx.clone();
        thread::spawn(move || {
            let result = commands.load_history(&ws, &vol_id, &uid);
            let _ = tx.send(WorkerReply::HistoryLoaded {
                guard,
                unit_id: uid,
                result,
            });
        });
    }

    pub(crate) fn save_active_draft(&mut self) -> bool {
        let Some((ws, vol_id, doc_id, anchor, unit)) = self.active_unit_owned() else {
            return false;
        };
        let (Some(unit_key), Some(unit_id)) = (unit.unit_key.clone(), unit.unit_id) else {
            self.status_line = Some(unit.edit_blocked_reason.unwrap_or_else(|| {
                "Đoạn nguyên tác thiếu phạm vi mapping nên chỉ xem (không thể lưu revision)."
                    .to_owned()
            }));
            return false;
        };
        let Some(vol_data) = self
            .loaded_volumes
            .get(&(ws.clone(), vol_id.as_str().to_owned()))
        else {
            return false;
        };
        let expected_gen = vol_data.generation_id.clone();
        let draft_key = DraftKey {
            workspace_root: ws.clone(),
            volume_id: vol_id.as_str().to_owned(),
            document_id: doc_id.clone(),
            unit_id,
            base_revision_id: unit.current_revision_id.clone(),
        };
        let draft =
            self.drafts.get(&draft_key).cloned().unwrap_or_else(|| {
                DraftBuffer::from_initial(unit.current_vi.as_deref().unwrap_or(""))
            });
        if draft.text.trim().is_empty() {
            self.status_line = Some("Bản dịch không được để trống.".to_owned());
            return false;
        }
        self.dispatch_save_request(
            ws,
            vol_id,
            doc_id,
            anchor,
            unit_key,
            unit_id,
            unit.current_revision_id,
            expected_gen,
            draft,
        );
        true
    }

    #[allow(clippy::too_many_arguments)]
    fn dispatch_save_request(
        &mut self,
        ws: PathBuf,
        vol_id: VolumeId,
        doc_id: String,
        chapter_anchor: String,
        unit_key: TranslationUnitKey,
        unit_id: TranslationUnitId,
        parent_revision_id: Option<RevisionId>,
        expected_parent_generation: GenerationId,
        draft: DraftBuffer,
    ) {
        let req_id = self.alloc_request_id();
        self.latest_gen_request_id = req_id;
        self.latest_save_request_id_by_unit.insert(unit_id, req_id);
        let guard = RequestGuardKey {
            request_id: req_id,
            workspace_id: ws.clone(),
            volume_id: vol_id.clone(),
            document_id: doc_id,
            unit_id: Some(unit_id),
            base_revision_id: parent_revision_id.clone(),
            draft_version: draft.version,
        };
        self.last_revision_for_test = Some(guard.clone());
        self.in_flight_saves = self.in_flight_saves.saturating_add(1);
        self.status_line = Some("Đang lưu revision bản dịch...".to_owned());

        let request = EditorSaveRequest {
            workspace_root: ws,
            volume_id: vol_id,
            chapter_anchor,
            unit_key,
            unit_id,
            parent_revision_id,
            expected_parent_generation,
            new_vi_text: draft.text.clone(),
            reason: "tui-editor-save".to_owned(),
        };
        let commands = Arc::clone(&self.commands);
        let tx = self.reply_tx.clone();
        thread::spawn(move || {
            let result = commands.save_revision(request);
            let _ = tx.send(WorkerReply::RevisionSaved {
                guard,
                result,
                saved_text: draft.text,
            });
        });
    }

    fn collect_chapter_unsaved_drafts(&self) -> BTreeMap<TranslationUnitId, String> {
        let mut out = BTreeMap::new();
        let Some((ws, vol, doc_id)) = self.current_doc_key_parts() else {
            return out;
        };
        let Some(ch) = self.active_chapter() else {
            return out;
        };
        for unit in &ch.units {
            let Some(uid) = unit.unit_id else {
                continue;
            };
            let key = DraftKey {
                workspace_root: ws.clone(),
                volume_id: vol.as_str().to_owned(),
                document_id: doc_id.clone(),
                unit_id: uid,
                base_revision_id: unit.current_revision_id.clone(),
            };
            if let Some(buf) = self.drafts.get(&key)
                && buf.dirty
            {
                out.insert(uid, buf.text.clone());
            }
        }
        out
    }

    pub(crate) fn open_sync_modal(&mut self) {
        let default_path = self
            .active_chapter()
            .and_then(|c| c.default_markdown_path.clone())
            .unwrap_or_else(
                || match (self.active_volume.as_ref(), self.active_chapter()) {
                    (Some(vol), Some(ch)) => {
                        format!("drafts/{}/{}.md", vol.as_str(), ch.chapter_anchor)
                    }
                    _ => String::new(),
                },
            );
        let unsaved = self.collect_chapter_unsaved_drafts();
        let mut modal = SyncModalState::new(&default_path, unsaved);
        self.mode = EditorMode::SyncModal;
        let auto_preview = !modal.path_input.is_empty();
        if auto_preview {
            modal.busy = true;
        }
        self.sync_modal = Some(modal);
        if auto_preview {
            self.trigger_sync_preview();
        }
    }

    pub(crate) fn trigger_sync_preview(&mut self) {
        let (Some(ws), Some(vol_id)) = (self.active_workspace.clone(), self.active_volume.clone())
        else {
            return;
        };
        let doc_id = self
            .active_chapter()
            .map(|c| c.document_id.clone())
            .unwrap_or_default();
        let unsaved = self.collect_chapter_unsaved_drafts();
        let req_id = self.alloc_request_id();
        let Some(modal) = self.sync_modal.as_mut() else {
            return;
        };
        modal.unsaved_drafts = unsaved;
        let rel_path = modal.path_input.trim().to_owned();
        if rel_path.is_empty() {
            modal.status =
                Some("Nhập đường dẫn tệp Markdown tương đối trong workspace.".to_owned());
            return;
        }
        modal.latest_preview_request_id = req_id;
        modal.busy = true;
        modal.path_focused = false;
        modal.status = Some("Đang đối chiếu 3 phía tệp Markdown...".to_owned());

        let guard = RequestGuardKey {
            request_id: req_id,
            workspace_id: ws.clone(),
            volume_id: vol_id.clone(),
            document_id: doc_id,
            unit_id: None,
            base_revision_id: None,
            draft_version: 0,
        };
        let commands = Arc::clone(&self.commands);
        let tx = self.reply_tx.clone();
        thread::spawn(move || {
            let result = commands.preview_markdown_sync(&ws, &vol_id, &rel_path);
            let _ = tx.send(WorkerReply::SyncPreviewed { guard, result });
        });
    }

    pub(crate) fn trigger_sync_confirm(&mut self) -> bool {
        let (Some(ws), Some(vol_id)) = (self.active_workspace.clone(), self.active_volume.clone())
        else {
            return false;
        };
        let doc_id = self
            .active_chapter()
            .map(|c| c.document_id.clone())
            .unwrap_or_default();
        let Some(modal) = self.sync_modal.as_mut() else {
            return false;
        };
        let Some(preview) = modal.preview.clone() else {
            return false;
        };
        for conflict_uid in preview
            .unit_plans
            .iter()
            .filter(|u| u.resolution == SyncUnitResolution::Conflict)
            .map(|u| u.unit_id)
        {
            if !modal.conflict_choices.contains_key(&conflict_uid) {
                modal.status = Some("Cần chọn phương án cho mọi đơn vị xung đột.".to_owned());
                return false;
            }
        }
        let mut relink_assignments = Vec::with_capacity(preview.relink_segments.len());
        for seg in &preview.relink_segments {
            let Some(choice) = modal.relink_selections.get(&seg.segment_key).copied() else {
                modal.status = Some(
                    "Cần chọn đơn vị đích hoặc bỏ bản trùng cho đoạn thiếu/trùng marker."
                        .to_owned(),
                );
                return false;
            };
            let resolved_choice = match choice {
                RelinkUiSelection::Discard => {
                    if seg.reason != RelinkSegmentReason::DuplicateUnitMarker {
                        modal.status = Some(
                            "Chỉ có thể bỏ bản trùng khi marker bị lặp lại trong tệp.".to_owned(),
                        );
                        return false;
                    }
                    RelinkChoice::DiscardDuplicate
                }
                RelinkUiSelection::Candidate(cand_idx) => {
                    let Some(cand) = seg.candidates.get(cand_idx) else {
                        modal.status = Some("Ứng viên đã chọn không hợp lệ.".to_owned());
                        return false;
                    };
                    RelinkChoice::AssignUnit(cand.unit_id)
                }
            };
            relink_assignments.push(RelinkAssignment {
                segment_key: seg.segment_key.clone(),
                choice: resolved_choice,
            });
        }
        let conflict_decisions: Vec<SyncConflictDecision> = modal
            .conflict_choices
            .iter()
            .map(|(uid, choice)| SyncConflictDecision {
                unit_id: *uid,
                choice: choice.clone(),
            })
            .collect();
        let unit_expectations = preview
            .unit_plans
            .iter()
            .map(|p| (p.unit_id, p.current_revision_id.clone()))
            .collect();

        modal.busy = true;
        modal.status = Some("Đang xác nhận đồng bộ Markdown...".to_owned());

        let guard = RequestGuardKey {
            request_id: self.alloc_request_id(),
            workspace_id: ws.clone(),
            volume_id: vol_id.clone(),
            document_id: doc_id,
            unit_id: None,
            base_revision_id: None,
            draft_version: 0,
        };
        let req = EditorConfirmSyncRequest {
            workspace_root: ws.clone(),
            expected_parent_generation: preview.generation_id,
            volume_id: vol_id,
            projection_id: preview.projection_id,
            relative_path: preview.relative_path,
            expected_disk_sha256: preview.disk_sha256,
            unit_expectations,
            conflict_decisions,
            relink_assignments,
            update_disk_projection: true,
        };
        let commands = Arc::clone(&self.commands);
        let tx = self.reply_tx.clone();
        thread::spawn(move || {
            let result = commands.confirm_markdown_sync(req);
            let _ = tx.send(WorkerReply::SyncConfirmed { guard, result });
        });
        true
    }

    /// Drains pending worker replies and returns `true` if any visible state changed.
    pub(crate) fn poll_worker(&mut self) -> bool {
        let mut changed = false;
        while let Ok(reply) = self.reply_rx.try_recv() {
            changed = true;
            match reply {
                WorkerReply::VolumeLoaded { guard, result } => {
                    let key = (
                        guard.workspace_id.clone(),
                        guard.volume_id.as_str().to_owned(),
                    );
                    if self
                        .loading_target
                        .as_ref()
                        .is_some_and(|(_, _, id)| *id == guard.request_id)
                    {
                        self.loading_target = None;
                    }
                    match result {
                        Ok(data) => {
                            self.failed_volumes.remove(&key);
                            if self.active_workspace.as_ref() == Some(&guard.workspace_id)
                                && self.active_volume.as_ref() == Some(&guard.volume_id)
                                && !data.chapters.is_empty()
                            {
                                self.active_chapter_idx =
                                    self.active_chapter_idx.min(data.chapters.len() - 1);
                            }
                            self.loaded_volumes.insert(key, data);
                        }
                        Err(err) => {
                            self.failed_volumes.insert(key, err.clone());
                            if self.active_workspace.as_ref() == Some(&guard.workspace_id)
                                && self.active_volume.as_ref() == Some(&guard.volume_id)
                            {
                                self.status_line = Some(err);
                            }
                        }
                    }
                }
                WorkerReply::HistoryLoaded {
                    guard,
                    unit_id,
                    result,
                } => match result {
                    Ok(entries) => {
                        self.history_cache.insert(
                            (
                                guard.workspace_id,
                                guard.volume_id.as_str().to_owned(),
                                unit_id,
                            ),
                            entries,
                        );
                    }
                    Err(err) => {
                        self.status_line = Some(err);
                    }
                },
                WorkerReply::RevisionSaved {
                    guard,
                    result,
                    saved_text,
                } => {
                    self.apply_save_reply(guard, result, saved_text);
                }
                WorkerReply::SyncPreviewed { guard, result } => {
                    let is_current = self.active_workspace.as_ref() == Some(&guard.workspace_id)
                        && self.active_volume.as_ref() == Some(&guard.volume_id);
                    if is_current
                        && let Some(modal) = self.sync_modal.as_mut()
                        && modal.latest_preview_request_id == guard.request_id
                    {
                        modal.busy = false;
                        match result {
                            Ok(preview) => {
                                modal.conflict_choices.clear();
                                modal.relink_selections.clear();
                                modal.selected_item = 0;
                                let unsaved_note = if modal.unsaved_drafts.is_empty() {
                                    String::new()
                                } else {
                                    format!(
                                        " · Lưu ý {} nháp Editor chưa lưu",
                                        modal.unsaved_drafts.len()
                                    )
                                };
                                modal.status = Some(format!(
                                    "Đã đọc {} đơn vị, {} mục cần gắn lại{unsaved_note}.",
                                    preview.unit_plans.len(),
                                    preview.relink_segments.len()
                                ));
                                modal.preview = Some(preview);
                            }
                            Err(err) => {
                                modal.preview = None;
                                modal.status = Some(err);
                            }
                        }
                    }
                }
                WorkerReply::SyncConfirmed { guard, result } => {
                    self.apply_sync_confirm_reply(guard, result);
                }
            }
        }
        changed
    }

    fn apply_save_reply(
        &mut self,
        guard: RequestGuardKey,
        result: Result<EditorSaveOutcome, EditorSaveError>,
        saved_text: String,
    ) {
        self.in_flight_saves = self.in_flight_saves.saturating_sub(1);
        let is_latest_gen = guard.request_id >= self.latest_gen_request_id;
        let is_latest_for_unit = guard.unit_id.is_none_or(|uid| {
            self.latest_save_request_id_by_unit
                .get(&uid)
                .is_none_or(|latest| guard.request_id >= *latest)
        });
        let is_active_context = self.active_workspace.as_ref() == Some(&guard.workspace_id)
            && self.active_volume.as_ref() == Some(&guard.volume_id);

        match result {
            Ok(outcome) => {
                if let Some(vol) = self.loaded_volumes.get_mut(&(
                    guard.workspace_id.clone(),
                    guard.volume_id.as_str().to_owned(),
                )) {
                    if is_latest_gen {
                        vol.generation_id = outcome.new_generation_id.clone();
                    }
                    if is_latest_for_unit {
                        for ch in &mut vol.chapters {
                            if let Some(unit) = ch
                                .units
                                .iter_mut()
                                .find(|u| u.unit_id == Some(outcome.unit_id))
                            {
                                unit.current_revision_id = Some(outcome.revision_id.clone());
                                unit.current_vi = Some(saved_text.clone());
                                unit.outbox_notice = Some(outcome.notice.clone());
                                if let Some(st) = &mut unit.state {
                                    st.current_revision = outcome.revision_id.clone();
                                    st.quality = outcome.quality_state.clone();
                                } else {
                                    unit.state = Some(ThreeAxisState::new_for_revision(
                                        outcome.revision_id.clone(),
                                        true,
                                    ));
                                }
                            }
                        }
                    }
                }

                // Tuple guard against late / out-of-order replies:
                // Migrate newer draft text under the new base revision and keep `dirty = true`
                // whenever draft_version advanced OR a newer save request superseded this one.
                if is_latest_for_unit && let Some(unit_id) = guard.unit_id {
                    let old_key = DraftKey {
                        workspace_root: guard.workspace_id.clone(),
                        volume_id: guard.volume_id.as_str().to_owned(),
                        document_id: guard.document_id.clone(),
                        unit_id,
                        base_revision_id: guard.base_revision_id.clone(),
                    };
                    if let Some(existing) = self.drafts.remove(&old_key) {
                        let new_key = DraftKey {
                            workspace_root: guard.workspace_id.clone(),
                            volume_id: guard.volume_id.as_str().to_owned(),
                            document_id: guard.document_id.clone(),
                            unit_id,
                            base_revision_id: Some(outcome.revision_id.clone()),
                        };
                        if existing.version == guard.draft_version {
                            self.drafts.insert(
                                new_key,
                                DraftBuffer {
                                    text: saved_text,
                                    cursor_byte: existing.cursor_byte.min(existing.text.len()),
                                    version: existing.version,
                                    dirty: false,
                                },
                            );
                        } else {
                            self.drafts.insert(new_key, existing);
                            if is_active_context {
                                self.status_line = Some(
                                    "Đã lưu bản trước; tiếp tục giữ nội dung mới đang soạn (chưa lưu)."
                                        .to_owned(),
                                );
                            }
                            return;
                        }
                    }
                }

                if is_active_context && is_latest_for_unit {
                    self.status_line = Some(outcome.notice);
                }
            }
            Err(EditorSaveError::CompetingUpdate {
                latest_generation_id,
                latest_revision_id,
                base_text,
                current_text,
                detail,
            }) => {
                if !is_active_context || !is_latest_for_unit {
                    return;
                }
                let Some(unit_id) = guard.unit_id else {
                    self.status_line = Some(detail);
                    return;
                };
                let (anchor, unit_key) = self
                    .loaded_volumes
                    .get(&(
                        guard.workspace_id.clone(),
                        guard.volume_id.as_str().to_owned(),
                    ))
                    .and_then(|vol| {
                        vol.chapters.iter().find_map(|ch| {
                            ch.units
                                .iter()
                                .find(|u| u.unit_id == Some(unit_id))
                                .and_then(|u| {
                                    u.unit_key.clone().map(|k| (ch.chapter_anchor.clone(), k))
                                })
                        })
                    })
                    .unzip();
                let draft_key = DraftKey {
                    workspace_root: guard.workspace_id.clone(),
                    volume_id: guard.volume_id.as_str().to_owned(),
                    document_id: guard.document_id.clone(),
                    unit_id,
                    base_revision_id: guard.base_revision_id.clone(),
                };
                let draft_text = self
                    .drafts
                    .get(&draft_key)
                    .map_or(saved_text, |d| d.text.clone());
                if let (Some(chapter_anchor), Some(unit_key)) = (anchor, unit_key) {
                    self.save_conflict = Some(SaveConflictState {
                        workspace_root: guard.workspace_id,
                        volume_id: guard.volume_id,
                        document_id: guard.document_id,
                        chapter_anchor,
                        unit_key,
                        unit_id,
                        stale_parent_revision_id: guard.base_revision_id,
                        latest_generation_id,
                        latest_revision_id,
                        base_text: base_text.unwrap_or_default(),
                        draft_text,
                        current_text,
                        selected_choice: 0,
                    });
                    self.mode = EditorMode::SaveConflict;
                }
                self.status_line = Some(detail);
            }
            Err(EditorSaveError::Other(err)) => {
                if is_active_context && is_latest_for_unit {
                    self.status_line = Some(format!("Lưu thất bại (giữ nguyên bản nháp): {err}"));
                }
            }
        }
    }

    pub(crate) fn resolve_save_conflict(&mut self, keep_db: bool) {
        let Some(conflict) = self.save_conflict.take() else {
            self.mode = EditorMode::Normal;
            return;
        };
        let old_key = DraftKey {
            workspace_root: conflict.workspace_root.clone(),
            volume_id: conflict.volume_id.as_str().to_owned(),
            document_id: conflict.document_id.clone(),
            unit_id: conflict.unit_id,
            base_revision_id: conflict.stale_parent_revision_id.clone(),
        };
        let existing_version = self
            .drafts
            .remove(&old_key)
            .map_or(1, |d| d.version.saturating_add(1));
        if let Some(vol) = self.loaded_volumes.get_mut(&(
            conflict.workspace_root.clone(),
            conflict.volume_id.as_str().to_owned(),
        )) {
            vol.generation_id = conflict.latest_generation_id.clone();
            for ch in &mut vol.chapters {
                if let Some(unit) = ch
                    .units
                    .iter_mut()
                    .find(|u| u.unit_id == Some(conflict.unit_id))
                {
                    unit.current_revision_id = conflict.latest_revision_id.clone();
                    unit.current_vi = Some(conflict.current_text.clone());
                }
            }
        }
        let new_key = DraftKey {
            workspace_root: conflict.workspace_root.clone(),
            volume_id: conflict.volume_id.as_str().to_owned(),
            document_id: conflict.document_id.clone(),
            unit_id: conflict.unit_id,
            base_revision_id: conflict.latest_revision_id.clone(),
        };
        self.mode = EditorMode::Normal;
        if keep_db {
            self.drafts.insert(
                new_key,
                DraftBuffer {
                    text: conflict.current_text,
                    cursor_byte: 0,
                    version: existing_version,
                    dirty: false,
                },
            );
            self.status_line = Some("Đã giữ bản dịch mới nhất từ cơ sở dữ liệu.".to_owned());
        } else {
            let draft_buf = DraftBuffer {
                text: conflict.draft_text,
                cursor_byte: 0,
                version: existing_version,
                dirty: true,
            };
            self.drafts.insert(new_key, draft_buf.clone());
            self.dispatch_save_request(
                conflict.workspace_root,
                conflict.volume_id,
                conflict.document_id,
                conflict.chapter_anchor,
                conflict.unit_key,
                conflict.unit_id,
                conflict.latest_revision_id,
                conflict.latest_generation_id,
                draft_buf,
            );
        }
    }

    fn apply_sync_confirm_reply(
        &mut self,
        guard: RequestGuardKey,
        result: Result<SyncMarkdownConfirmOutcome, String>,
    ) {
        let is_current = self.active_workspace.as_ref() == Some(&guard.workspace_id)
            && self.active_volume.as_ref() == Some(&guard.volume_id);
        match result {
            Ok(outcome) => {
                self.drafts.retain(|key, _| {
                    !(key.workspace_root == guard.workspace_id
                        && key.volume_id == guard.volume_id.as_str()
                        && outcome
                            .created_revisions
                            .iter()
                            .any(|(unit_id, _)| *unit_id == key.unit_id))
                });
                self.loaded_volumes.remove(&(
                    guard.workspace_id.clone(),
                    guard.volume_id.as_str().to_owned(),
                ));
                if is_current {
                    self.sync_modal = None;
                    self.mode = EditorMode::Normal;
                    self.status_line = Some(format!(
                        "Đồng bộ thành công: {} revision mới.",
                        outcome.created_revisions.len()
                    ));
                    self.request_load_volume(guard.workspace_id, guard.volume_id);
                }
            }
            Err(err) => {
                if is_current && let Some(modal) = self.sync_modal.as_mut() {
                    modal.busy = false;
                    modal.status = Some(err);
                }
            }
        }
    }

    pub(crate) fn active_volume_data(&self) -> Option<&EditorVolumeData> {
        let ws = self.active_workspace.as_ref()?;
        let vol = self.active_volume.as_ref()?;
        self.loaded_volumes
            .get(&(ws.clone(), vol.as_str().to_owned()))
    }

    pub(crate) fn active_chapter(&self) -> Option<&EditorChapterSeed> {
        self.active_volume_data()?
            .chapters
            .get(self.active_chapter_idx)
    }

    pub(crate) fn current_doc_ui(&self) -> DocUiState {
        let Some((ws, vol, doc_id)) = self.current_doc_key_parts() else {
            return DocUiState::default();
        };
        self.doc_ui
            .get(&DocUiKey {
                workspace_root: ws,
                volume_id: vol.as_str().to_owned(),
                document_id: doc_id,
            })
            .cloned()
            .unwrap_or_default()
    }

    fn current_doc_key_parts(&self) -> Option<(PathBuf, VolumeId, String)> {
        let ws = self.active_workspace.clone()?;
        let vol = self.active_volume.clone()?;
        let doc = self.active_chapter()?.document_id.clone();
        Some((ws, vol, doc))
    }

    pub(crate) fn active_unit(&self) -> Option<&EditorUnitView> {
        let ch = self.active_chapter()?;
        let doc_ui = self.current_doc_ui();
        ch.units
            .get(doc_ui.selected_unit.min(ch.units.len().saturating_sub(1)))
    }

    fn active_unit_owned(&self) -> Option<(PathBuf, VolumeId, String, String, EditorUnitView)> {
        let (ws, vol, doc_id) = self.current_doc_key_parts()?;
        let anchor = self.active_chapter()?.chapter_anchor.clone();
        let unit = self.active_unit()?.clone();
        Some((ws, vol, doc_id, anchor, unit))
    }

    pub(crate) fn active_draft(&self) -> Option<DraftBuffer> {
        let (ws, vol, doc_id, _anchor, unit) = self.active_unit_owned()?;
        let uid = unit.unit_id?;
        let key = DraftKey {
            workspace_root: ws,
            volume_id: vol.as_str().to_owned(),
            document_id: doc_id,
            unit_id: uid,
            base_revision_id: unit.current_revision_id.clone(),
        };
        Some(
            self.drafts.get(&key).cloned().unwrap_or_else(|| {
                DraftBuffer::from_initial(unit.current_vi.as_deref().unwrap_or(""))
            }),
        )
    }

    pub(crate) fn active_history(&self) -> &[RevisionHistoryEntry] {
        let (Some(ws), Some(vol), Some(unit)) = (
            self.active_workspace.as_ref(),
            self.active_volume.as_ref(),
            self.active_unit(),
        ) else {
            return &[];
        };
        let Some(uid) = unit.unit_id else {
            return &[];
        };
        self.history_cache
            .get(&(ws.clone(), vol.as_str().to_owned(), uid))
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    fn mutate_active_draft<F: FnOnce(&mut DraftBuffer)>(&mut self, f: F) {
        let Some((ws, vol, doc_id, _anchor, unit)) = self.active_unit_owned() else {
            return;
        };
        let Some(uid) = unit.unit_id else {
            return;
        };
        let key = DraftKey {
            workspace_root: ws,
            volume_id: vol.as_str().to_owned(),
            document_id: doc_id,
            unit_id: uid,
            base_revision_id: unit.current_revision_id.clone(),
        };
        let entry = self
            .drafts
            .entry(key)
            .or_insert_with(|| DraftBuffer::from_initial(unit.current_vi.as_deref().unwrap_or("")));
        f(entry);
    }

    pub(crate) fn select_unit(&mut self, index: usize) {
        let unit_count = self.active_chapter().map_or(0, |c| c.units.len());
        if unit_count == 0 {
            return;
        }
        let clamped = index.min(unit_count - 1);
        if let Some((ws, vol, doc_id)) = self.current_doc_key_parts() {
            let entry = self
                .doc_ui
                .entry(DocUiKey {
                    workspace_root: ws,
                    volume_id: vol.as_str().to_owned(),
                    document_id: doc_id,
                })
                .or_default();
            entry.selected_unit = clamped;
            if clamped < entry.unit_list_scroll {
                entry.unit_list_scroll = clamped;
            }
            entry.source_scroll = 0;
            entry.history_scroll = 0;
        }
        if matches!(self.mode, EditorMode::History) {
            self.request_active_history();
        }
    }

    pub(crate) fn enter_compose(&mut self) -> bool {
        let Some(unit) = self.active_unit().cloned() else {
            return false;
        };
        if !unit.is_editable() {
            self.status_line = Some(unit.edit_blocked_reason.unwrap_or_else(|| {
                "Đoạn nguyên tác thiếu phạm vi mapping nên chỉ xem (không thể soạn/lưu).".to_owned()
            }));
            return false;
        }
        self.mode = EditorMode::Compose;
        if let Some((ws, vol, doc_id)) = self.current_doc_key_parts() {
            let entry = self
                .doc_ui
                .entry(DocUiKey {
                    workspace_root: ws,
                    volume_id: vol.as_str().to_owned(),
                    document_id: doc_id,
                })
                .or_default();
            entry.pane_focus = Some(EditorPaneFocus::Compose);
        }
        true
    }

    pub(crate) fn set_mode(&mut self, mode: EditorMode) {
        match mode {
            EditorMode::Compose => {
                let _ = self.enter_compose();
            }
            EditorMode::Normal => {
                self.sync_modal = None;
                self.save_conflict = None;
                self.mode = EditorMode::Normal;
            }
            EditorMode::History => {
                if self.active_unit().is_some_and(EditorUnitView::is_editable) {
                    self.mode = EditorMode::History;
                    self.request_active_history();
                } else if let Some(unit) = self.active_unit() {
                    self.status_line = unit.edit_blocked_reason.clone();
                }
            }
            EditorMode::SyncModal | EditorMode::SaveConflict => {
                self.mode = mode;
            }
        }
    }

    pub(crate) fn set_sync_conflict_choice(
        &mut self,
        unit_id: TranslationUnitId,
        choice: SyncConflictChoice,
    ) {
        if let Some(modal) = self.sync_modal.as_mut() {
            modal.conflict_choices.insert(unit_id, choice);
        }
    }

    pub(crate) fn set_sync_relink_selection(&mut self, segment_key: &str, candidate_idx: usize) {
        if let Some(modal) = self.sync_modal.as_mut() {
            modal.relink_selections.insert(
                segment_key.to_owned(),
                RelinkUiSelection::Candidate(candidate_idx),
            );
        }
    }

    pub(crate) fn set_sync_relink_discard(&mut self, segment_key: &str) {
        if let Some(modal) = self.sync_modal.as_mut() {
            modal
                .relink_selections
                .insert(segment_key.to_owned(), RelinkUiSelection::Discard);
        }
    }

    fn alloc_request_id(&mut self) -> u64 {
        let id = self.next_request_id;
        self.next_request_id = self.next_request_id.saturating_add(1);
        id
    }

    fn handle_key(&mut self, key: KeyEvent) -> bool {
        if !matches!(key.kind, KeyEventKind::Press | KeyEventKind::Repeat) {
            return false;
        }
        match self.mode {
            EditorMode::Compose => self.handle_compose_key(key),
            EditorMode::History => self.handle_history_key(key),
            EditorMode::SyncModal => self.handle_sync_modal_key(key),
            EditorMode::SaveConflict => self.handle_save_conflict_key(key),
            EditorMode::Normal => self.handle_normal_key(key),
        }
    }

    fn handle_compose_key(&mut self, key: KeyEvent) -> bool {
        match (key.code, key.modifiers) {
            (KeyCode::Char('s' | 'S'), KeyModifiers::CONTROL) => {
                self.save_active_draft();
                true
            }
            (KeyCode::Esc, KeyModifiers::NONE) => {
                self.mode = EditorMode::Normal;
                if let Some((ws, vol, doc_id)) = self.current_doc_key_parts() {
                    let entry = self
                        .doc_ui
                        .entry(DocUiKey {
                            workspace_root: ws,
                            volume_id: vol.as_str().to_owned(),
                            document_id: doc_id,
                        })
                        .or_default();
                    entry.pane_focus = Some(EditorPaneFocus::Units);
                }
                true
            }
            (KeyCode::Enter, KeyModifiers::NONE) => {
                self.mutate_active_draft(|d| d.insert_char('\n'));
                true
            }
            (KeyCode::Backspace, KeyModifiers::NONE) => {
                self.mutate_active_draft(|d| {
                    d.backspace();
                });
                true
            }
            (KeyCode::Delete, KeyModifiers::NONE) => {
                self.mutate_active_draft(|d| {
                    d.delete_forward();
                });
                true
            }
            (KeyCode::Left, KeyModifiers::NONE) => {
                self.mutate_active_draft(DraftBuffer::move_left);
                true
            }
            (KeyCode::Right, KeyModifiers::NONE) => {
                self.mutate_active_draft(DraftBuffer::move_right);
                true
            }
            (KeyCode::Up, KeyModifiers::NONE) => {
                self.mutate_active_draft(|d| d.move_vertical(false));
                true
            }
            (KeyCode::Down, KeyModifiers::NONE) => {
                self.mutate_active_draft(|d| d.move_vertical(true));
                true
            }
            (KeyCode::Home, KeyModifiers::NONE) => {
                self.mutate_active_draft(DraftBuffer::move_home);
                true
            }
            (KeyCode::End, KeyModifiers::NONE) => {
                self.mutate_active_draft(DraftBuffer::move_end);
                true
            }
            (KeyCode::Char(ch), KeyModifiers::NONE | KeyModifiers::SHIFT) => {
                self.mutate_active_draft(|d| d.insert_char(ch));
                true
            }
            _ => true,
        }
    }

    fn handle_history_key(&mut self, key: KeyEvent) -> bool {
        match (key.code, key.modifiers) {
            (KeyCode::Esc | KeyCode::Char('h' | 'H'), KeyModifiers::NONE) => {
                self.mode = EditorMode::Normal;
                true
            }
            (KeyCode::Up, KeyModifiers::NONE) => {
                self.scroll_history(false);
                true
            }
            (KeyCode::Down, KeyModifiers::NONE) => {
                self.scroll_history(true);
                true
            }
            _ => true,
        }
    }

    fn handle_sync_modal_key(&mut self, key: KeyEvent) -> bool {
        let Some(modal) = self.sync_modal.as_mut() else {
            self.mode = EditorMode::Normal;
            return false;
        };
        if key.code == KeyCode::Esc && key.modifiers == KeyModifiers::NONE {
            if modal.path_focused && modal.preview.is_some() {
                modal.path_focused = false;
            } else {
                self.sync_modal = None;
                self.mode = EditorMode::Normal;
            }
            return true;
        }
        if modal.path_focused {
            match (key.code, key.modifiers) {
                (KeyCode::Enter, KeyModifiers::NONE) => {
                    self.trigger_sync_preview();
                    true
                }
                (KeyCode::Backspace, KeyModifiers::NONE) => {
                    modal.path_input.pop();
                    true
                }
                (KeyCode::Char(ch), KeyModifiers::NONE | KeyModifiers::SHIFT) => {
                    if !ch.is_control() {
                        modal.path_input.push(ch);
                    }
                    true
                }
                _ => true,
            }
        } else {
            let total = modal.total_selectable_items();
            match (key.code, key.modifiers) {
                (KeyCode::Char('p' | 'P'), KeyModifiers::NONE) => {
                    modal.path_focused = true;
                    true
                }
                (KeyCode::Up, KeyModifiers::NONE) => {
                    modal.selected_item = modal.selected_item.saturating_sub(1);
                    true
                }
                (KeyCode::Down, KeyModifiers::NONE) => {
                    if total > 0 {
                        modal.selected_item = (modal.selected_item + 1).min(total - 1);
                    }
                    true
                }
                (KeyCode::Left | KeyCode::Right | KeyCode::Char(' '), KeyModifiers::NONE) => {
                    let forward = key.code != KeyCode::Left;
                    cycle_sync_item(modal, forward);
                    true
                }
                (KeyCode::Char('d' | 'D'), KeyModifiers::NONE) => {
                    discard_duplicate_sync_item(modal);
                    true
                }
                (KeyCode::Char('s' | 'S'), KeyModifiers::CONTROL)
                | (KeyCode::Enter, KeyModifiers::NONE) => {
                    self.trigger_sync_confirm();
                    true
                }
                _ => true,
            }
        }
    }

    fn handle_save_conflict_key(&mut self, key: KeyEvent) -> bool {
        let Some(conflict) = self.save_conflict.as_mut() else {
            self.mode = EditorMode::Normal;
            return false;
        };
        match (key.code, key.modifiers) {
            (KeyCode::Esc, KeyModifiers::NONE) => {
                self.save_conflict = None;
                self.mode = EditorMode::Normal;
                true
            }
            (KeyCode::Left | KeyCode::Up, KeyModifiers::NONE) => {
                conflict.selected_choice = 0;
                true
            }
            (KeyCode::Right | KeyCode::Down, KeyModifiers::NONE) => {
                conflict.selected_choice = 1;
                true
            }
            (KeyCode::Char(' '), KeyModifiers::NONE) => {
                conflict.selected_choice = 1 - conflict.selected_choice.min(1);
                true
            }
            (KeyCode::Enter, KeyModifiers::NONE)
            | (KeyCode::Char('s' | 'S'), KeyModifiers::CONTROL) => {
                let keep_db = conflict.selected_choice == 0;
                self.resolve_save_conflict(keep_db);
                true
            }
            _ => true,
        }
    }

    fn handle_normal_key(&mut self, key: KeyEvent) -> bool {
        match (key.code, key.modifiers) {
            (KeyCode::Char('s' | 'S'), KeyModifiers::CONTROL) => {
                self.save_active_draft();
                true
            }
            (KeyCode::Char('e' | 'E') | KeyCode::Enter, KeyModifiers::NONE) => {
                self.enter_compose();
                true
            }
            (KeyCode::Char('r' | 'R'), KeyModifiers::NONE)
                if self.failed_load_message().is_some() =>
            {
                self.retry_load_volume();
                true
            }
            (KeyCode::Char('h' | 'H'), KeyModifiers::NONE) => {
                if self.active_unit().is_some() {
                    self.set_mode(EditorMode::History);
                }
                true
            }
            (KeyCode::Char('y' | 'Y'), KeyModifiers::NONE) => {
                if self.active_volume_data().is_some() {
                    self.open_sync_modal();
                }
                true
            }
            (KeyCode::Up, KeyModifiers::NONE) => {
                let current = self.current_doc_ui().selected_unit;
                self.select_unit(current.saturating_sub(1));
                true
            }
            (KeyCode::Down, KeyModifiers::NONE) => {
                let current = self.current_doc_ui().selected_unit;
                self.select_unit(current.saturating_add(1));
                true
            }
            (KeyCode::Char('['), KeyModifiers::NONE) => {
                let prev = self.active_chapter_idx.saturating_sub(1);
                self.set_chapter_index(prev);
                true
            }
            (KeyCode::Char(']'), KeyModifiers::NONE) => {
                self.set_chapter_index(self.active_chapter_idx.saturating_add(1));
                true
            }
            (KeyCode::PageUp, KeyModifiers::NONE) => {
                self.scroll_source(false);
                true
            }
            (KeyCode::PageDown, KeyModifiers::NONE) => {
                self.scroll_source(true);
                true
            }
            _ => false,
        }
    }

    fn scroll_source(&mut self, down: bool) {
        if let Some((ws, vol, doc_id)) = self.current_doc_key_parts() {
            let entry = self
                .doc_ui
                .entry(DocUiKey {
                    workspace_root: ws,
                    volume_id: vol.as_str().to_owned(),
                    document_id: doc_id,
                })
                .or_default();
            entry.source_scroll = if down {
                entry.source_scroll.saturating_add(3)
            } else {
                entry.source_scroll.saturating_sub(3)
            };
        }
    }

    fn scroll_history(&mut self, down: bool) {
        if let Some((ws, vol, doc_id)) = self.current_doc_key_parts() {
            let entry = self
                .doc_ui
                .entry(DocUiKey {
                    workspace_root: ws,
                    volume_id: vol.as_str().to_owned(),
                    document_id: doc_id,
                })
                .or_default();
            entry.history_scroll = if down {
                entry.history_scroll.saturating_add(1)
            } else {
                entry.history_scroll.saturating_sub(1)
            };
        }
    }
}

fn cycle_sync_item(modal: &mut SyncModalState, forward: bool) {
    let conflicts = modal.conflict_unit_ids();
    if modal.selected_item < conflicts.len() {
        let uid = conflicts[modal.selected_item];
        let mut options = vec![
            SyncConflictChoice::UseUserDisk,
            SyncConflictChoice::KeepCurrent,
        ];
        if let Some(draft_text) = modal.unsaved_drafts.get(&uid) {
            options.push(SyncConflictChoice::UseCustomText(draft_text.clone()));
        }
        let next_idx = match modal
            .conflict_choices
            .get(&uid)
            .and_then(|c| options.iter().position(|opt| opt == c))
        {
            None => 0,
            Some(cur) => {
                if forward {
                    (cur + 1) % options.len()
                } else if cur == 0 {
                    options.len() - 1
                } else {
                    cur - 1
                }
            }
        };
        modal
            .conflict_choices
            .insert(uid, options.swap_remove(next_idx));
        return;
    }
    let relink_idx = modal.selected_item - conflicts.len();
    let Some(preview) = modal.preview.as_ref() else {
        return;
    };
    let Some(seg) = preview.relink_segments.get(relink_idx) else {
        return;
    };
    let mut choices: Vec<RelinkUiSelection> = (0..seg.candidates.len())
        .map(RelinkUiSelection::Candidate)
        .collect();
    if seg.reason == RelinkSegmentReason::DuplicateUnitMarker {
        choices.push(RelinkUiSelection::Discard);
    }
    if choices.is_empty() {
        return;
    }
    let next_idx = match modal
        .relink_selections
        .get(&seg.segment_key)
        .and_then(|sel| choices.iter().position(|c| c == sel))
    {
        None => 0,
        Some(cur) => {
            if forward {
                (cur + 1) % choices.len()
            } else if cur == 0 {
                choices.len() - 1
            } else {
                cur - 1
            }
        }
    };
    modal
        .relink_selections
        .insert(seg.segment_key.clone(), choices[next_idx]);
}

fn discard_duplicate_sync_item(modal: &mut SyncModalState) {
    let conflicts = modal.conflict_unit_ids();
    if modal.selected_item < conflicts.len() {
        return;
    }
    let relink_idx = modal.selected_item - conflicts.len();
    let Some(preview) = modal.preview.as_ref() else {
        return;
    };
    let Some(seg) = preview.relink_segments.get(relink_idx) else {
        return;
    };
    if seg.reason == RelinkSegmentReason::DuplicateUnitMarker {
        modal
            .relink_selections
            .insert(seg.segment_key.clone(), RelinkUiSelection::Discard);
    }
}

impl EventLayer for EditorController {
    fn handle_event(&mut self, event: &Event) -> bool {
        match event {
            Event::Key(key) => self.handle_key(*key),
            Event::Paste(text) if self.mode == EditorMode::Compose => {
                self.mutate_active_draft(|d| d.insert_str(text));
                true
            }
            _ => false,
        }
    }
}
