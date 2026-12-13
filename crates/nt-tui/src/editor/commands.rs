//! Port traits and DTOs connecting nt-tui Editor (UI-04) to application/storage.

use std::path::{Path, PathBuf};

use nt_application::revision::{
    GenerationId, ProjectionId, QualityState, RelinkAssignment, RevisionHistoryEntry, RevisionId,
    SeriesId, SyncConflictDecision, SyncMarkdownConfirmOutcome, SyncMarkdownPreviewOutcome,
    ThreeAxisState, TranslationUnitId, TranslationUnitKey, VolumeId,
};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EditorRubySpan {
    pub surface: String,
    pub reading: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EditorUnitView {
    pub unit_key: Option<TranslationUnitKey>,
    pub unit_id: Option<TranslationUnitId>,
    pub order_label: String,
    pub source_jp: String,
    pub ruby_spans: Vec<EditorRubySpan>,
    pub current_revision_id: Option<RevisionId>,
    pub current_vi: Option<String>,
    pub state: Option<ThreeAxisState>,
    pub outbox_notice: Option<String>,
    pub edit_blocked_reason: Option<String>,
}

impl EditorUnitView {
    pub fn is_editable(&self) -> bool {
        self.edit_blocked_reason.is_none() && self.unit_key.is_some() && self.unit_id.is_some()
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EditorChapterSeed {
    pub volume_id: VolumeId,
    pub chapter_anchor: String,
    pub chapter_title: String,
    pub document_id: String,
    pub default_markdown_path: Option<String>,
    pub units: Vec<EditorUnitView>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EditorVolumeData {
    pub workspace_root: PathBuf,
    pub series_id: SeriesId,
    pub generation_id: GenerationId,
    pub volume_id: VolumeId,
    pub volume_title: String,
    pub chapters: Vec<EditorChapterSeed>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EditorSaveRequest {
    pub workspace_root: PathBuf,
    pub volume_id: VolumeId,
    pub chapter_anchor: String,
    pub unit_key: TranslationUnitKey,
    pub unit_id: TranslationUnitId,
    pub parent_revision_id: Option<RevisionId>,
    pub expected_parent_generation: GenerationId,
    pub new_vi_text: String,
    pub reason: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum EditorSaveError {
    CompetingUpdate {
        latest_generation_id: GenerationId,
        latest_revision_id: Option<RevisionId>,
        base_text: Option<String>,
        current_text: String,
        detail: String,
    },
    Other(String),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EditorSaveOutcome {
    pub new_generation_id: GenerationId,
    pub revision_id: RevisionId,
    pub unit_id: TranslationUnitId,
    pub quality_state: QualityState,
    pub notice: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EditorConfirmSyncRequest {
    pub workspace_root: PathBuf,
    pub expected_parent_generation: GenerationId,
    pub volume_id: VolumeId,
    pub projection_id: ProjectionId,
    pub relative_path: String,
    pub expected_disk_sha256: [u8; 32],
    pub unit_expectations: Vec<(TranslationUnitId, RevisionId)>,
    pub conflict_decisions: Vec<SyncConflictDecision>,
    pub relink_assignments: Vec<RelinkAssignment>,
    pub update_disk_projection: bool,
}

pub trait EditorCommands: Send + Sync {
    fn load_volume(
        &self,
        workspace_root: &Path,
        volume_id: &VolumeId,
    ) -> Result<EditorVolumeData, String>;

    fn load_history(
        &self,
        workspace_root: &Path,
        volume_id: &VolumeId,
        unit_id: &TranslationUnitId,
    ) -> Result<Vec<RevisionHistoryEntry>, String>;

    fn save_revision(
        &self,
        request: EditorSaveRequest,
    ) -> Result<EditorSaveOutcome, EditorSaveError>;

    fn preview_markdown_sync(
        &self,
        workspace_root: &Path,
        volume_id: &VolumeId,
        relative_path: &str,
    ) -> Result<SyncMarkdownPreviewOutcome, String>;

    fn confirm_markdown_sync(
        &self,
        request: EditorConfirmSyncRequest,
    ) -> Result<SyncMarkdownConfirmOutcome, String>;
}

#[derive(Default)]
pub(crate) struct NoopEditorCommands;

impl EditorCommands for NoopEditorCommands {
    fn load_volume(
        &self,
        _workspace_root: &Path,
        _volume_id: &VolumeId,
    ) -> Result<EditorVolumeData, String> {
        Err("Chưa kết nối kho dữ liệu Editor cho workspace này.".to_owned())
    }

    fn load_history(
        &self,
        _workspace_root: &Path,
        _volume_id: &VolumeId,
        _unit_id: &TranslationUnitId,
    ) -> Result<Vec<RevisionHistoryEntry>, String> {
        Ok(Vec::new())
    }

    fn save_revision(
        &self,
        _request: EditorSaveRequest,
    ) -> Result<EditorSaveOutcome, EditorSaveError> {
        Err(EditorSaveError::Other(
            "Lưu revision chưa khả dụng ở chế độ này.".to_owned(),
        ))
    }

    fn preview_markdown_sync(
        &self,
        _workspace_root: &Path,
        _volume_id: &VolumeId,
        _relative_path: &str,
    ) -> Result<SyncMarkdownPreviewOutcome, String> {
        Err("Đồng bộ Markdown chưa khả dụng ở chế độ này.".to_owned())
    }

    fn confirm_markdown_sync(
        &self,
        _request: EditorConfirmSyncRequest,
    ) -> Result<SyncMarkdownConfirmOutcome, String> {
        Err("Đồng bộ Markdown chưa khả dụng ở chế độ này.".to_owned())
    }
}
