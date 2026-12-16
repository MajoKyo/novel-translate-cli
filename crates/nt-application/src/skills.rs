//! Application ports and use cases for two-tier Skills registration, lookup,
//! three-group preview, and hash-pinned Skill creation/reuse (P03-T05 / D04).

use std::collections::BTreeSet;
use std::fmt;
use std::path::{Path, PathBuf};

pub use nt_domain::dependency::ScopeIdentifier;
pub use nt_domain::revision::validate_relative_workspace_path;
pub use nt_domain::skills::{
    ClarificationItem, ConfirmedLocalSkillDocument, D04ParsingLimits, GoldExampleGroup,
    GuardrailPair, LocalSkillEntry, LocalSkillPayload, LocalSkillPreview, LocalSkillScope,
    LocalSkillSectionKind, MAX_LOCAL_SKILL_BYTES, MAX_SHARED_FILE_BYTES, MAX_SHARED_INDEX_SECTIONS,
    NoteItem, SKILL_FORMAT_VERSION, SharedContentRole, SharedFrontmatter, SharedMarkdownDocument,
    SharedMarkdownSection, SkillActivationMode, SkillParseError, SkillStage, TableData,
    WorkspaceArtifactKind, detect_workspace_artifact, empty_local_skill_template,
    parse_and_preview_local_skill, parse_shared_markdown, parse_shared_markdown_with_limits,
    render_local_skill_markdown, sha256_bytes, sha256_hex,
};
pub use nt_domain::workspace::{
    GenerationCommitError, GenerationCommitResult, GenerationId, OperationId, SeriesId,
};

use crate::workspace::WorkspaceError;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SharedSourceFileRecord {
    pub relative_path: String,
    pub content_sha256: [u8; 32],
    pub byte_len: usize,
    pub role_hint: SharedContentRole,
    pub section_count: usize,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SharedSourceRegistration {
    pub source_id: ScopeIdentifier,
    pub canonical_path: PathBuf,
    pub is_directory: bool,
    pub files: Vec<SharedSourceFileRecord>,
    /// Newly discovered `.md` files that are NOT auto-enabled (suggested only, TC05k).
    pub suggested_new_files: Vec<String>,
    /// Workspace-owned drafts or local skills excluded from the shared library index.
    pub excluded_workspace_files: Vec<(String, WorkspaceArtifactKind)>,
    pub warnings: Vec<String>,
    pub config_version: u64,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SeriesSharedSelection {
    pub series_id: SeriesId,
    pub source_id: ScopeIdentifier,
    pub canonical_path: PathBuf,
    pub role: SharedContentRole,
    pub stages: Vec<SkillStage>,
    pub enabled: bool,
    pub pinned_sha256: [u8; 32],
    pub config_version: u64,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SharedLookupQuery {
    pub key: String,
    pub target_language: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SharedLookupHit {
    pub source_id: ScopeIdentifier,
    pub relative_path: String,
    pub source_sha256: [u8; 32],
    pub section: SharedMarkdownSection,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StagedLocalSkillPreview {
    pub source_path: Option<PathBuf>,
    pub preview: LocalSkillPreview,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ConfirmLocalSkillImportRequest {
    pub series_id: SeriesId,
    pub operation_id: OperationId,
    pub expected_parent_generation: GenerationId,
    pub result_generation: GenerationId,
    pub relative_path: String,
    pub approved_by: String,
    pub preview: StagedLocalSkillPreview,
    /// Only IDs explicitly confirmed from `preview.readable` become active rules.
    pub confirmed_entry_ids: Vec<ScopeIdentifier>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PublishedLocalSkillEntry {
    pub series_id: SeriesId,
    pub entry: LocalSkillEntry,
    pub approved_by: String,
    pub active: bool,
    pub generation_id: GenerationId,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LocalSkillHistoryRecord {
    pub series_id: SeriesId,
    pub entry_id: ScopeIdentifier,
    pub version: u64,
    pub operation_id: OperationId,
    pub action: String,
    pub summary: String,
    pub approved_by: String,
    pub created_at_utc_ms: i64,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LocalSkillPublishOutcome {
    pub generation: GenerationCommitResult,
    pub relative_path: String,
    pub content_sha256: [u8; 32],
    pub published_count: usize,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SeriesRuleReuseCandidate {
    pub source_series_id: SeriesId,
    pub target_series_id: SeriesId,
    pub preview: LocalSkillPreview,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum SkillServiceError {
    Parse(SkillParseError),
    GenerationCommit(GenerationCommitError),
    Workspace(WorkspaceError),
    InvalidRelativePath(String),
    IoError(String),
    SourceNotFound(String),
    /// Original file changed between preview and confirmation -> user must re-preview (TC05h).
    StalePreview {
        expected_sha256: [u8; 32],
        actual_sha256: [u8; 32],
    },
    /// Destination file already exists on disk; creation refuses overwrite and hands off to T10 sync.
    DestinationAlreadyExistsRequiresSync {
        relative_path: String,
    },
    /// User attempted to confirm an ID not present in `preview.readable`.
    InvalidSelection(String),
    StorageFailure(String),
}

impl fmt::Display for SkillServiceError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Parse(err) => err.fmt(formatter),
            Self::GenerationCommit(err) => err.fmt(formatter),
            Self::Workspace(err) => err.fmt(formatter),
            Self::InvalidRelativePath(path) => {
                write!(formatter, "đường dẫn Skill không hợp lệ: {path}")
            }
            Self::IoError(msg) => write!(formatter, "lỗi tệp Skill: {msg}"),
            Self::SourceNotFound(msg) => write!(formatter, "không tìm thấy nguồn Skill: {msg}"),
            Self::StalePreview { .. } => write!(
                formatter,
                "tệp nguồn đã thay đổi sau bước xem trước; vui lòng xem trước lại"
            ),
            Self::DestinationAlreadyExistsRequiresSync { relative_path } => write!(
                formatter,
                "tệp `{relative_path}` đã tồn tại; hãy mở luồng đồng bộ Skill (T10) để cập nhật"
            ),
            Self::InvalidSelection(msg) => {
                write!(formatter, "lựa chọn xác nhận không hợp lệ: {msg}")
            }
            Self::StorageFailure(msg) => write!(formatter, "lỗi lưu Skill: {msg}"),
        }
    }
}

impl std::error::Error for SkillServiceError {}

impl From<SkillParseError> for SkillServiceError {
    fn from(value: SkillParseError) -> Self {
        Self::Parse(value)
    }
}

impl From<GenerationCommitError> for SkillServiceError {
    fn from(value: GenerationCommitError) -> Self {
        Self::GenerationCommit(value)
    }
}

impl From<WorkspaceError> for SkillServiceError {
    fn from(value: WorkspaceError) -> Self {
        Self::Workspace(value)
    }
}

pub trait SharedLibraryRegistryPort {
    fn register_path(
        &self,
        path: &Path,
        excluded_workspace_roots: &[PathBuf],
    ) -> Result<SharedSourceRegistration, SkillServiceError>;

    fn list_registered(&self) -> Result<Vec<SharedSourceRegistration>, SkillServiceError>;

    fn rescan_source(
        &self,
        source_id: &ScopeIdentifier,
        excluded_workspace_roots: &[PathBuf],
    ) -> Result<SharedSourceRegistration, SkillServiceError>;

    fn lookup_section(
        &self,
        source_id: &ScopeIdentifier,
        query: &SharedLookupQuery,
    ) -> Result<Vec<SharedLookupHit>, SkillServiceError>;
}

pub trait SeriesSkillRepository {
    fn save_shared_selection(
        &self,
        selection: &SeriesSharedSelection,
        operation_id: OperationId,
        expected_parent_generation: GenerationId,
        result_generation: GenerationId,
    ) -> Result<GenerationCommitResult, SkillServiceError>;

    fn list_shared_selections(
        &self,
        series_id: &SeriesId,
    ) -> Result<Vec<SeriesSharedSelection>, SkillServiceError>;

    fn create_empty_local_skill(
        &self,
        series_id: &SeriesId,
        series_title: &str,
        relative_path: &str,
        operation_id: OperationId,
        expected_parent_generation: GenerationId,
        result_generation: GenerationId,
    ) -> Result<LocalSkillPublishOutcome, SkillServiceError>;

    fn publish_confirmed_local_skill(
        &self,
        request: &ConfirmLocalSkillImportRequest,
        doc: &ConfirmedLocalSkillDocument,
    ) -> Result<LocalSkillPublishOutcome, SkillServiceError>;

    fn load_local_skill_entries(
        &self,
        series_id: &SeriesId,
    ) -> Result<Vec<PublishedLocalSkillEntry>, SkillServiceError>;

    fn read_local_skill_history(
        &self,
        series_id: &SeriesId,
    ) -> Result<Vec<LocalSkillHistoryRecord>, SkillServiceError>;
}

pub fn preview_local_skill_from_bytes(
    raw_bytes: &[u8],
    source_path: Option<PathBuf>,
) -> Result<StagedLocalSkillPreview, SkillServiceError> {
    let preview = parse_and_preview_local_skill(raw_bytes)?;
    Ok(StagedLocalSkillPreview {
        source_path,
        preview,
    })
}

/// Validates hash consistency and explicit user confirmation before delegating creation of
/// the series-local Skill file + SQLite entries to storage.
pub fn confirm_local_skill_import(
    repository: &dyn SeriesSkillRepository,
    request: ConfirmLocalSkillImportRequest,
    current_source_bytes: Option<&[u8]>,
) -> Result<LocalSkillPublishOutcome, SkillServiceError> {
    validate_relative_workspace_path(&request.relative_path)
        .map_err(|err| SkillServiceError::InvalidRelativePath(err.to_string()))?;
    if request.approved_by.trim().is_empty() {
        return Err(SkillServiceError::InvalidSelection(
            "thiếu người xác nhận duyệt Skill".to_owned(),
        ));
    }
    if let Some(live_bytes) = current_source_bytes {
        let actual_sha256 = sha256_bytes(live_bytes);
        if actual_sha256 != request.preview.preview.source_sha256 {
            return Err(SkillServiceError::StalePreview {
                expected_sha256: request.preview.preview.source_sha256,
                actual_sha256,
            });
        }
    }

    let wanted: BTreeSet<ScopeIdentifier> = request.confirmed_entry_ids.iter().cloned().collect();
    if wanted.len() != request.confirmed_entry_ids.len() {
        return Err(SkillServiceError::InvalidSelection(
            "danh sách ID xác nhận bị trùng lặp".to_owned(),
        ));
    }
    let mut selected_entries = Vec::with_capacity(wanted.len());
    for entry in &request.preview.preview.readable {
        if wanted.contains(&entry.id) {
            selected_entries.push(entry.clone());
        }
    }
    if selected_entries.len() != wanted.len() {
        return Err(SkillServiceError::InvalidSelection(
            "có mục được chọn không nằm trong nhóm Đọc được của bản xem trước".to_owned(),
        ));
    }

    let doc = ConfirmedLocalSkillDocument {
        format_version: SKILL_FORMAT_VERSION,
        series_title: request.preview.preview.series_title.clone(),
        entries: selected_entries,
    };
    repository.publish_confirmed_local_skill(&request, &doc)
}

/// Previews copying a subset of rules from Series A to Series B without transferring
/// Series A's internal IDs, approval history, or spoiler/reveal milestones (TC05m).
pub fn preview_reuse_rules_subset(
    source_series_id: &SeriesId,
    target_series_id: &SeriesId,
    source_entries: &[PublishedLocalSkillEntry],
    selected_source_ids: &[ScopeIdentifier],
    target_existing_entries: &[PublishedLocalSkillEntry],
    target_valid_scope_labels: &[String],
) -> Result<SeriesRuleReuseCandidate, SkillServiceError> {
    if source_series_id == target_series_id {
        return Err(SkillServiceError::InvalidSelection(
            "bộ nguồn và bộ đích không được trùng nhau".to_owned(),
        ));
    }
    let mut seen_ids = BTreeSet::new();
    for wanted_id in selected_source_ids {
        if !seen_ids.insert(wanted_id.clone()) {
            return Err(SkillServiceError::InvalidSelection(
                "danh sách ID quy tắc nguồn bị trùng lặp".to_owned(),
            ));
        }
    }
    let existing_target_names: BTreeSet<String> = target_existing_entries
        .iter()
        .filter(|e| e.active)
        .filter_map(|e| match &e.entry.payload {
            LocalSkillPayload::Character {
                source_name,
                translated_name,
                ..
            } => Some(vec![
                source_name.to_lowercase(),
                translated_name.to_lowercase(),
            ]),
            LocalSkillPayload::Term { source_term, .. } => Some(vec![source_term.to_lowercase()]),
            _ => None,
        })
        .flatten()
        .collect();
    let existing_target_ids: BTreeSet<String> = target_existing_entries
        .iter()
        .map(|e| e.entry.id.as_str().to_owned())
        .collect();

    let mut readable = Vec::new();
    let mut needs_clarification = Vec::new();
    let mut counter = 1_usize;

    for wanted_id in selected_source_ids {
        let Some(src) = source_entries
            .iter()
            .find(|e| e.active && &e.entry.id == wanted_id)
        else {
            return Err(SkillServiceError::InvalidSelection(format!(
                "không tìm thấy quy tắc nguồn `{wanted_id}`"
            )));
        };

        let mut cloned_entry = src.entry.clone();
        // Strip Series A reveal milestones & source-local cross references; allocate fresh Series B ID (TC05m).
        let fresh_id = loop {
            let candidate = format!("reused-{}-{:02}", cloned_entry.section.as_str(), counter);
            counter += 1;
            if !existing_target_ids.contains(&candidate) {
                break ScopeIdentifier::parse(candidate).expect("valid reuse id");
            }
        };
        cloned_entry.id = fresh_id;
        cloned_entry.version = 1;
        let mut needs_target_rebinding_reason: Option<&'static str> = None;
        match &mut cloned_entry.payload {
            LocalSkillPayload::Addressing { reader_reveal, .. } => {
                *reader_reveal = None;
                needs_target_rebinding_reason = Some(
                    "Quy tắc xưng hô mang tham chiếu nhân vật và mốc truyện của bộ nguồn; cần xác nhận lại nhân vật và mốc hiệu lực ở bộ đích",
                );
            }
            LocalSkillPayload::Exception {
                related_rule_id, ..
            } => {
                if related_rule_id.take().is_some() {
                    needs_target_rebinding_reason = Some(
                        "Ngoại lệ phụ thuộc ID quy tắc của bộ nguồn; cần xác nhận lại quy tắc liên kết ở bộ đích",
                    );
                }
            }
            _ => {}
        }

        let name_collision = match &cloned_entry.payload {
            LocalSkillPayload::Character {
                source_name,
                translated_name,
                ..
            } => {
                existing_target_names.contains(&source_name.to_lowercase())
                    || existing_target_names.contains(&translated_name.to_lowercase())
            }
            LocalSkillPayload::Term { source_term, .. } => {
                existing_target_names.contains(&source_term.to_lowercase())
            }
            _ => false,
        };
        let scope_missing_in_target = match &cloned_entry.scope {
            LocalSkillScope::WholeSeries => false,
            LocalSkillScope::Explicit(label) => !target_valid_scope_labels
                .iter()
                .any(|valid| valid.eq_ignore_ascii_case(label)),
        };

        if let Some(rebind_reason) = needs_target_rebinding_reason {
            needs_clarification.push(ClarificationItem {
                section: cloned_entry.section,
                title: cloned_entry.title.clone(),
                source_line: cloned_entry.source_line,
                reason: rebind_reason.to_owned(),
                raw_text: cloned_entry.scope.display_label().to_owned(),
            });
        } else if name_collision || scope_missing_in_target {
            let reason = if name_collision {
                "Tên nhân vật/thuật ngữ trùng với mục đã có ở bộ đích; cần xác nhận rõ trước khi lưu"
            } else {
                "Phạm vi của quy tắc nguồn chưa khớp với tập/chương hiện có ở bộ đích"
            };
            needs_clarification.push(ClarificationItem {
                section: cloned_entry.section,
                title: cloned_entry.title.clone(),
                source_line: cloned_entry.source_line,
                reason: reason.to_owned(),
                raw_text: cloned_entry.scope.display_label().to_owned(),
            });
        } else {
            readable.push(cloned_entry);
        }
    }

    let rendered = render_local_skill_markdown(&ConfirmedLocalSkillDocument {
        format_version: SKILL_FORMAT_VERSION,
        series_title: format!("Quy ước nhận sang bộ {}", target_series_id.as_str()),
        entries: readable.clone(),
    });
    let source_sha256 = sha256_bytes(rendered.as_bytes());
    Ok(SeriesRuleReuseCandidate {
        source_series_id: source_series_id.clone(),
        target_series_id: target_series_id.clone(),
        preview: LocalSkillPreview {
            format_version: SKILL_FORMAT_VERSION,
            series_title: format!("Quy ước bộ {}", target_series_id.as_str()),
            source_sha256,
            readable,
            needs_clarification,
            notes_only: Vec::new(),
        },
    })
}
