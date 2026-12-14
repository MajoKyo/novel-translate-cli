use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::thread;

use crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use nt_application::workspace::{WorkspaceError, WorkspaceMetadata};
use ratatui::buffer::CellWidth;

use crate::companion::CompanionEvent;
use crate::input::EventLayer;
use crate::{FolderPickerError, WorkspaceCommands};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum WorkspaceOperation {
    Create,
    Open,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum FormControl {
    Name,
    Recent(usize),
    Choose,
    Path,
    Confirm,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum OverviewAction {
    Import,
    Create,
    Open,
}

impl From<WorkspaceOperation> for OverviewAction {
    fn from(operation: WorkspaceOperation) -> Self {
        match operation {
            WorkspaceOperation::Create => Self::Create,
            WorkspaceOperation::Open => Self::Open,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
enum FormStatus {
    Idle,
    Editing(WorkspaceOperation),
    Choosing {
        operation: WorkspaceOperation,
        request_id: u64,
    },
    Pending {
        operation: WorkspaceOperation,
        request_id: u64,
    },
    Complete,
    Failed {
        operation: WorkspaceOperation,
        error: WorkspaceError,
    },
}

enum Reply {
    Folder {
        request_id: u64,
        result: Result<Option<PathBuf>, FolderPickerError>,
    },
    Workspace {
        request_id: u64,
        path: PathBuf,
        result: Result<WorkspaceMetadata, WorkspaceError>,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct OpenedWorkspace {
    pub(crate) series_id: nt_application::volume_import::SeriesId,
    pub(crate) schema_version: u32,
    pub(crate) current_generation: nt_application::volume_import::GenerationId,
}

impl From<WorkspaceMetadata> for OpenedWorkspace {
    fn from(metadata: WorkspaceMetadata) -> Self {
        Self {
            series_id: metadata.series.id,
            schema_version: metadata.schema_version,
            current_generation: metadata.current_generation,
        }
    }
}

pub(crate) struct WorkspaceForm {
    commands: Option<Arc<dyn WorkspaceCommands>>,
    opened: Option<(u64, PathBuf, OpenedWorkspace)>,
    status: FormStatus,
    path: Option<PathBuf>,
    path_text: String,
    display_name: String,
    history: Vec<(PathBuf, String)>,
    chooser_error: Option<FolderPickerError>,
    companion_event: Option<CompanionEvent>,
    panel_focus: bool,
    entry: OverviewAction,
    import_available: bool,
    control: FormControl,
    pub(crate) forget: Option<PathBuf>,
    next_request_id: u64,
    result_sender: SyncSender<Reply>,
    result_receiver: Receiver<Reply>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct WorkspaceFormSnapshot {
    status: FormStatus,
    current_workspace: Option<OpenedWorkspace>,
    current_workspace_path: Option<PathBuf>,
    path: Option<PathBuf>,
    path_text: String,
    display_name: String,
    history: Vec<(PathBuf, String)>,
    chooser_error: Option<FolderPickerError>,
    panel_focus: bool,
    entry: OverviewAction,
    control: FormControl,
}

impl WorkspaceForm {
    pub(crate) fn new(commands: Option<Arc<dyn WorkspaceCommands>>) -> Self {
        let (result_sender, result_receiver) = mpsc::sync_channel(1);
        Self {
            commands,
            opened: None,
            status: FormStatus::Idle,
            path: None,
            path_text: String::new(),
            display_name: String::new(),
            history: Vec::new(),
            forget: None,
            chooser_error: None,
            companion_event: None,
            panel_focus: false,
            entry: OverviewAction::Create,
            import_available: false,
            control: FormControl::Choose,
            next_request_id: 1,
            result_sender,
            result_receiver,
        }
    }

    pub(crate) fn available(&self) -> bool {
        self.commands.is_some()
    }

    pub(crate) fn set_panel_focus(&mut self, focused: bool, import_available: bool) {
        if (focused && !self.panel_focus && !self.is_active_form())
            || self.import_available != import_available
        {
            self.entry = if import_available {
                OverviewAction::Import
            } else {
                OverviewAction::Create
            };
        }
        self.panel_focus = focused;
        self.import_available = import_available;
    }

    pub(crate) fn focus_import(&mut self) {
        self.entry = OverviewAction::Import;
    }

    #[cfg(test)]
    pub(crate) fn import_focused(&self) -> bool {
        self.panel_focus && self.entry == OverviewAction::Import
    }

    pub(crate) fn opened(&self) -> Option<(u64, &Path, &OpenedWorkspace)> {
        self.opened
            .as_ref()
            .map(|(epoch, path, metadata)| (*epoch, path.as_path(), metadata))
    }

    #[cfg(test)]
    pub(crate) fn seed_opened(&mut self, epoch: u64, path: PathBuf, opened: OpenedWorkspace) {
        self.opened = Some((epoch, path, opened));
        self.next_request_id = self.next_request_id.max(epoch.saturating_add(1));
    }

    pub(crate) fn take_companion_event(&mut self) -> Option<CompanionEvent> {
        self.companion_event.take()
    }

    pub(crate) fn route_left(&mut self) {
        if matches!(
            self.status,
            FormStatus::Choosing { .. } | FormStatus::Editing(_) | FormStatus::Failed { .. }
        ) {
            self.dismiss();
        }
    }

    pub(crate) fn is_active_form(&self) -> bool {
        matches!(
            self.status,
            FormStatus::Editing(_)
                | FormStatus::Choosing { .. }
                | FormStatus::Pending { .. }
                | FormStatus::Failed { .. }
        )
    }

    pub(crate) fn text_input_focused(&self) -> bool {
        self.is_active_form() && matches!(self.control, FormControl::Path | FormControl::Name)
    }

    pub(crate) fn open_recent(&mut self, path: &Path) {
        if !self.available() {
            return;
        }
        self.begin(WorkspaceOperation::Open);
        self.path_text = path.to_string_lossy().into_owned();
        self.path = Some(path.to_path_buf());
        self.control = FormControl::Confirm;
        self.submit(WorkspaceOperation::Open);
    }

    pub(crate) fn start_create(&mut self) {
        if self.available() {
            self.begin(WorkspaceOperation::Create);
        }
    }

    pub(crate) fn start_open(&mut self) {
        if self.available() {
            self.begin(WorkspaceOperation::Open);
        }
    }

    pub(crate) fn poll_result(&mut self) -> bool {
        let mut changed = false;
        while let Ok(reply) = self.result_receiver.try_recv() {
            changed |= self.apply_reply(reply);
        }
        changed
    }

    fn apply_reply(&mut self, reply: Reply) -> bool {
        match (reply, &self.status) {
            (
                Reply::Folder { request_id, result },
                FormStatus::Choosing {
                    operation,
                    request_id: active_id,
                },
            ) if request_id == *active_id => {
                let operation = *operation;
                match result {
                    Ok(Some(path)) => {
                        self.path_text = path.to_string_lossy().into_owned();
                        self.path = Some(path);
                        self.control = FormControl::Confirm;
                    }
                    Ok(None) => {}
                    Err(error) => {
                        self.chooser_error = Some(error);
                        self.companion_event = Some(CompanionEvent::Error);
                    }
                }
                self.status = FormStatus::Editing(operation);
                true
            }
            (
                Reply::Workspace {
                    request_id,
                    path,
                    result,
                },
                FormStatus::Pending {
                    operation,
                    request_id: active_id,
                },
            ) if request_id == *active_id => {
                let operation = *operation;
                self.status = match result {
                    Ok(metadata) => {
                        self.opened = Some((request_id, path, metadata.into()));
                        self.companion_event = Some(match operation {
                            WorkspaceOperation::Create => CompanionEvent::WorkspaceCreated,
                            WorkspaceOperation::Open => CompanionEvent::WorkspaceOpened,
                        });
                        if self.import_available {
                            self.focus_import();
                        }
                        FormStatus::Complete
                    }
                    Err(error) => {
                        self.companion_event = Some(CompanionEvent::Error);
                        FormStatus::Failed { operation, error }
                    }
                };
                true
            }
            _ => false,
        }
    }

    pub(crate) fn snapshot(&self) -> WorkspaceFormSnapshot {
        WorkspaceFormSnapshot {
            status: self.status.clone(),
            current_workspace: self
                .opened
                .as_ref()
                .map(|(_, _, metadata)| metadata.clone()),
            current_workspace_path: self.opened.as_ref().map(|(_, path, _)| path.clone()),
            path: self.path.clone(),
            path_text: self.path_text.clone(),
            display_name: self.display_name.clone(),
            history: self.history.clone(),
            chooser_error: self.chooser_error,
            panel_focus: self.panel_focus,
            entry: self.entry,
            control: self.control,
        }
    }

    fn request_id(&mut self) -> u64 {
        let request = self.next_request_id;
        self.next_request_id = self.next_request_id.wrapping_add(1).max(1);
        request
    }

    fn begin(&mut self, operation: WorkspaceOperation) {
        self.display_name.clear();
        self.entry = operation.into();
        self.path = None;
        self.path_text.clear();
        self.chooser_error = None;
        self.control = FormControl::Choose;
        self.status = FormStatus::Editing(operation);
    }

    fn dismiss(&mut self) {
        self.path = None;
        self.path_text.clear();
        self.chooser_error = None;
        self.status = FormStatus::Idle;
    }

    fn choose(&mut self, operation: WorkspaceOperation) {
        let Some(commands) = self.commands.as_ref().map(Arc::clone) else {
            return;
        };
        let request_id = self.request_id();
        let sender = self.result_sender.clone();
        self.chooser_error = None;
        self.control = FormControl::Choose;
        self.status = FormStatus::Choosing {
            operation,
            request_id,
        };
        let spawn = thread::Builder::new()
            .name("nt-workspace-folder-picker".to_owned())
            .spawn(move || {
                let result = commands.choose_workspace_folder();
                let _ = sender.send(Reply::Folder { request_id, result });
            });
        if spawn.is_err() {
            self.status = FormStatus::Editing(operation);
            self.chooser_error = Some(FolderPickerError::Unavailable);
            self.companion_event = Some(CompanionEvent::Error);
        }
    }

    fn submit(&mut self, operation: WorkspaceOperation) {
        let (Some(path), Some(commands)) =
            (self.path.clone(), self.commands.as_ref().map(Arc::clone))
        else {
            return;
        };
        let request_id = self.request_id();
        let sender = self.result_sender.clone();
        self.status = FormStatus::Pending {
            operation,
            request_id,
        };
        let spawn = thread::Builder::new()
            .name("nt-workspace-form".to_owned())
            .spawn(move || {
                let result = match operation {
                    WorkspaceOperation::Create => commands.create_workspace(&path),
                    WorkspaceOperation::Open => commands.open_workspace(&path),
                };
                let _ = sender.send(Reply::Workspace {
                    request_id,
                    path,
                    result,
                });
            });
        if spawn.is_err() {
            self.status = FormStatus::Failed {
                operation,
                error: WorkspaceError::StorageFailure,
            };
            self.companion_event = Some(CompanionEvent::Error);
        }
    }

    #[cfg(test)]
    pub(crate) fn click(&mut self, page_row: u16, column: u16) -> bool {
        self.click_with_symbols(page_row, column, crate::theme::SymbolMode::Unicode)
    }

    pub(crate) fn click_with_symbols(
        &mut self,
        page_row: u16,
        column: u16,
        mode: crate::theme::SymbolMode,
    ) -> bool {
        if !self.available() {
            return false;
        }
        let op = match self.status {
            FormStatus::Editing(operation) | FormStatus::Failed { operation, .. } => operation,
            FormStatus::Idle | FormStatus::Complete => {
                match page_row {
                    0 if in_button(column, "Tạo workspace") => {
                        self.begin(WorkspaceOperation::Create)
                    }
                    1 if in_button(column, "Mở workspace") => {
                        self.begin(WorkspaceOperation::Open)
                    }
                    _ => return false,
                }
                return true;
            }
            FormStatus::Choosing { .. } | FormStatus::Pending { .. } => return false,
        };
        match page_row {
            0 if in_button(column, op.browse(mode)) => self.choose(op),
            0 if in_cancel_button(column, op.browse(mode)) => self.dismiss(),
            1 => self.control = FormControl::Path,
            2 if !self.path_text.trim().is_empty() && in_button(column, op.verb()) => {
                self.accept_direct_path();
                self.submit(op);
            }
            _ => return false,
        }
        true
    }

    fn form_key(&mut self, key: KeyEvent, operation: WorkspaceOperation) {
        match key.code {
            KeyCode::Esc => self.dismiss(),
            KeyCode::Tab | KeyCode::BackTab | KeyCode::Up | KeyCode::Down => {
                let reverse = matches!(key.code, KeyCode::BackTab | KeyCode::Up)
                    || key.modifiers.contains(KeyModifiers::SHIFT);
                let mut controls =
                    vec![FormControl::Choose, FormControl::Path, FormControl::Confirm];
                if operation == WorkspaceOperation::Create {
                    controls.push(FormControl::Name);
                } else {
                    controls.extend((0..self.history.len()).map(FormControl::Recent));
                }

                let index = controls
                    .iter()
                    .position(|c| *c == self.control)
                    .unwrap_or(0);
                self.control = controls
                    [(index + if reverse { controls.len() - 1 } else { 1 }) % controls.len()];
            }
            KeyCode::Enter | KeyCode::Delete if matches!(self.control, FormControl::Recent(_)) => {
                if let FormControl::Recent(i) = self.control {
                    self.history_action(i, key.code == KeyCode::Delete);
                }
            }
            KeyCode::Enter if self.control == FormControl::Name => {
                self.control = if self.path_text.trim().is_empty() {
                    FormControl::Choose
                } else {
                    FormControl::Confirm
                }
            }
            KeyCode::Char(c)
                if self.control == FormControl::Name
                    && !c.is_control()
                    && self.display_name.chars().count() < 80 =>
            {
                self.display_name.push(c)
            }
            KeyCode::Backspace if self.control == FormControl::Name => {
                self.display_name.pop();
            }
            KeyCode::Enter if self.control == FormControl::Choose => self.choose(operation),
            KeyCode::Enter if self.control == FormControl::Path => {
                self.accept_direct_path();
                self.control = FormControl::Confirm;
            }
            KeyCode::Enter => {
                self.accept_direct_path();
                self.submit(operation);
            }
            KeyCode::Backspace if self.control == FormControl::Path => {
                self.status = FormStatus::Editing(operation);
                self.path_text.pop();
                self.path = (!self.path_text.is_empty()).then(|| PathBuf::from(&self.path_text));
            }
            KeyCode::Char(character)
                if self.control == FormControl::Path
                    && matches!(key.modifiers, KeyModifiers::NONE | KeyModifiers::SHIFT)
                    && !character.is_control() =>
            {
                self.status = FormStatus::Editing(operation);
                self.path_text.push(character);
                self.path = Some(PathBuf::from(&self.path_text));
            }
            _ => {}
        }
    }

    fn accept_direct_path(&mut self) {
        let path = self.path_text.trim();
        self.path = (!path.is_empty()).then(|| PathBuf::from(path));
    }
}

impl EventLayer for WorkspaceForm {
    fn handle_event(&mut self, event: &Event) -> bool {
        let active = self.is_active_form();
        if let Event::Paste(value) = event
            && let FormStatus::Editing(op) | FormStatus::Failed { operation: op, .. } = self.status
        {
            if self.text_input_focused() && !value.chars().any(char::is_control) {
                self.status = FormStatus::Editing(op);
                if self.control == FormControl::Name {
                    self.display_name.extend(
                        value
                            .chars()
                            .take(80usize.saturating_sub(self.display_name.chars().count())),
                    );
                } else {
                    self.path_text.push_str(value.trim().trim_matches('"'));
                    self.accept_direct_path();
                }
            }
            return true;
        }
        let Event::Key(key) = *event else {
            return active;
        };
        if !matches!(key.kind, KeyEventKind::Press | KeyEventKind::Repeat)
            || !(key.modifiers == KeyModifiers::NONE || key.modifiers == KeyModifiers::SHIFT)
        {
            return active;
        }
        if matches!(key.code, KeyCode::PageUp | KeyCode::PageDown) {
            return false;
        }
        if matches!(self.status, FormStatus::Pending { .. }) {
            return true;
        }

        let shortcut = match key.code {
            KeyCode::Char('c' | 'C') => Some(WorkspaceOperation::Create),
            KeyCode::Char('o' | 'O') => Some(WorkspaceOperation::Open),
            _ => None,
        };
        if !active
            && self.available()
            && let Some(operation) = shortcut
        {
            self.begin(operation);
            return true;
        }
        match self.status {
            FormStatus::Choosing { operation, .. } => {
                if key.code == KeyCode::Esc {
                    self.status = FormStatus::Editing(operation);
                }
                true
            }
            FormStatus::Editing(operation) | FormStatus::Failed { operation, .. } => {
                self.form_key(key, operation);
                true
            }
            _ if self.panel_focus && self.available() => {
                let control = match (key.code, key.modifiers) {
                    (KeyCode::Tab, KeyModifiers::SHIFT) => KeyCode::BackTab,
                    (code, _) => code,
                };
                match (control, self.entry) {
                    (KeyCode::Enter, OverviewAction::Create) => {
                        self.begin(WorkspaceOperation::Create);
                    }
                    (KeyCode::Enter, OverviewAction::Open) => {
                        self.begin(WorkspaceOperation::Open);
                    }
                    (KeyCode::Tab | KeyCode::Right | KeyCode::Down, OverviewAction::Import) => {
                        self.entry = OverviewAction::Create;
                    }
                    (KeyCode::Tab | KeyCode::Right | KeyCode::Down, OverviewAction::Create) => {
                        self.entry = OverviewAction::Open;
                    }
                    (KeyCode::BackTab | KeyCode::Left | KeyCode::Up, OverviewAction::Open) => {
                        self.entry = OverviewAction::Create;
                    }
                    (KeyCode::BackTab | KeyCode::Left | KeyCode::Up, OverviewAction::Create)
                        if self.import_available =>
                    {
                        self.focus_import();
                    }
                    _ => return false,
                }
                true
            }
            _ => false,
        }
    }
}

impl WorkspaceFormSnapshot {
    pub(crate) fn has_workspace(&self) -> bool {
        self.current_workspace.is_some()
    }

    pub(crate) fn workspace_label(&self) -> Option<&str> {
        let path = self.current_workspace_path.as_deref()?;
        if let Some((_, label)) = self.history.iter().find(|(p, _)| p == path) {
            return Some(label);
        }
        if let Ok(abs_cur) = std::path::absolute(path)
            && let Some((_, label)) = self.history.iter().find(|(p, _)| {
                std::path::absolute(p)
                    .ok()
                    .is_some_and(|abs_p| abs_p == abs_cur)
            })
        {
            return Some(label);
        }
        path.file_name()?.to_str()
    }

    pub(crate) fn workspace_series_id(&self) -> Option<&str> {
        self.current_workspace
            .as_ref()
            .map(|workspace| workspace.series_id.as_str())
    }

    pub(crate) fn heading(&self) -> &'static str {
        match self.status {
            FormStatus::Editing(operation) | FormStatus::Choosing { operation, .. } => {
                operation.title()
            }
            FormStatus::Pending { operation, .. } => operation.title(),
            FormStatus::Failed { operation, .. } => match operation {
                WorkspaceOperation::Create => "Không thể tạo workspace",
                WorkspaceOperation::Open => "Không thể mở workspace",
            },
            _ if self.current_workspace.is_some() => "Workspace đã sẵn sàng",
            _ => "Chưa mở workspace",
        }
    }

    pub(crate) fn body(&self) -> String {
        self.body_with_symbols(crate::theme::SymbolSet::for_mode(
            crate::theme::SymbolMode::Unicode,
        ))
    }

    pub(crate) fn body_with_symbols(&self, symbols: crate::theme::SymbolSet) -> String {
        let active = active_workspace_message(self.current_workspace.as_ref(), symbols);
        match &self.status {
            FormStatus::Idle | FormStatus::Complete => {
                format!("{}\n{active}", self.entry_buttons_with_symbols(symbols))
            }
            FormStatus::Choosing { operation, .. } => {
                format!(
                    "{}\nĐang mở hộp chọn thư mục{}\n{}\n{active}",
                    button(
                        operation.browse(if symbols.ascii {
                            crate::theme::SymbolMode::Ascii
                        } else {
                            crate::theme::SymbolMode::Unicode
                        }),
                        true,
                        symbols
                    ),
                    if symbols.ascii { "..." } else { "…" },
                    self.selection()
                )
            }
            FormStatus::Editing(operation) | FormStatus::Failed { operation, .. } => {
                let mut body = format!(
                    "{}  [Hủy]",
                    button(
                        operation.browse(if symbols.ascii {
                            crate::theme::SymbolMode::Ascii
                        } else {
                            crate::theme::SymbolMode::Unicode
                        }),
                        self.control == FormControl::Choose,
                        symbols,
                    )
                );
                let value = if self.path_text.is_empty() {
                    if symbols.ascii {
                        "Nhập đường dẫn workspace trực tiếp..."
                    } else {
                        "Nhập đường dẫn workspace trực tiếp…"
                    }
                } else {
                    &self.path_text
                };
                let cursor = if self.control == FormControl::Path {
                    "_"
                } else {
                    ""
                };
                body.push_str(&format!(
                    "\n{} Đường dẫn: {value}{cursor}",
                    symbols.breadcrumb
                ));
                body.push_str(&format!(
                    "\n{}",
                    button(
                        operation.verb(),
                        self.control == FormControl::Confirm,
                        symbols,
                    )
                ));
                if let FormStatus::Failed { error, .. } = &self.status {
                    body.push_str(&format!("\n{}", workspace_error_message(error)));
                }
                if let Some(error) = self.chooser_error {
                    body.push_str(&format!("\n{}", picker_error_message(error)));
                }
                body.push_str(&format!("\n{}\n{active}", self.selection()));
                body
            }
            FormStatus::Pending { operation, .. } => {
                format!(
                    "Đang {} workspace{}\n{}\n{active}",
                    operation.past_tense(),
                    if symbols.ascii { "..." } else { "…" },
                    self.selection()
                )
            }
        }
    }

    #[cfg(test)]
    fn entry_buttons(&self) -> String {
        self.entry_buttons_with_symbols(crate::theme::SymbolSet::for_mode(
            crate::theme::SymbolMode::Unicode,
        ))
    }

    fn entry_buttons_with_symbols(&self, symbols: crate::theme::SymbolSet) -> String {
        format!(
            "{}\n{}",
            button(
                "Tạo workspace",
                self.panel_focus && self.entry == OverviewAction::Create,
                symbols,
            ),
            button(
                "Mở workspace",
                self.panel_focus && self.entry == OverviewAction::Open,
                symbols,
            ),
        )
    }

    fn selection(&self) -> String {
        let Some(path) = &self.path else {
            return "Chưa chọn thư mục.".to_owned();
        };
        let visible: String = path
            .to_string_lossy()
            .chars()
            .filter(|c| !c.is_control())
            .collect();
        format!("Nơi đã chọn: {visible}")
    }

    pub(crate) fn help_summary(&self) -> String {
        match self.status {
            FormStatus::Idle | FormStatus::Complete => {
                "Tổng quan: Tab đến Tạo hoặc Mở, nhấn Enter để vào form.".to_owned()
            }
            FormStatus::Choosing { .. } => {
                "Đang chọn thư mục. Hủy trong hộp chọn để quay lại form.".to_owned()
            }
            FormStatus::Pending { operation, .. } => format!(
                "Đang {} workspace ở tác vụ nền. Chờ kết quả.",
                operation.past_tense()
            ),
            FormStatus::Editing(_) => {
                "Chọn thư mục rồi dùng Tạo hoặc Mở để xác nhận. Tab đổi nút, Esc đóng form."
                    .to_owned()
            }
            FormStatus::Failed { .. } => {
                "Chọn lại thư mục hoặc thử lại. Tab đổi nút, Esc đóng lỗi.".to_owned()
            }
        }
    }

    pub(crate) const fn footer_text(&self) -> &'static str {
        match self.status {
            FormStatus::Idle | FormStatus::Complete => {
                "Tab chọn nút · Enter mở form · C tạo · O mở · F1 trợ giúp"
            }
            FormStatus::Choosing { .. } => "Đang chọn thư mục · Esc hủy · F1 trợ giúp",
            FormStatus::Editing(_) => "Tab đổi nút · Enter chọn · Esc đóng form · F1 trợ giúp",
            FormStatus::Failed { .. } => "Tab đổi nút · Enter thử lại · Esc đóng lỗi · F1 trợ giúp",
            FormStatus::Pending { .. } => "Đang xử lý · F1 trợ giúp · Ctrl+C thoát",
        }
    }
}

impl WorkspaceOperation {
    const fn title(self) -> &'static str {
        match self {
            Self::Create => "Tạo workspace",
            Self::Open => "Mở workspace",
        }
    }

    const fn browse(self, mode: crate::theme::SymbolMode) -> &'static str {
        match (self, mode) {
            (Self::Create, crate::theme::SymbolMode::Unicode) => "Chọn nơi lưu…",
            (Self::Open, crate::theme::SymbolMode::Unicode) => "Chọn workspace…",
            (Self::Create, crate::theme::SymbolMode::Ascii) => "Chọn nơi lưu...",
            (Self::Open, crate::theme::SymbolMode::Ascii) => "Chọn workspace...",
        }
    }

    const fn verb(self) -> &'static str {
        match self {
            Self::Create => "Tạo",
            Self::Open => "Mở",
        }
    }

    const fn past_tense(self) -> &'static str {
        match self {
            Self::Create => "tạo",
            Self::Open => "mở",
        }
    }
}

fn button(label: &str, focused: bool, symbols: crate::theme::SymbolSet) -> String {
    let marker = if focused { symbols.breadcrumb } else { " " };
    format!("{marker} [{label}]")
}

#[path = "workspace_fields.rs"]
mod fields;

fn in_button(column: u16, label: &str) -> bool {
    column < label.cell_width().saturating_add(4)
}

fn in_cancel_button(column: u16, browse_label: &str) -> bool {
    let start = browse_label.cell_width().saturating_add(6);
    let end = start.saturating_add("[Hủy]".cell_width());
    column >= start && column < end
}

fn active_workspace_message(
    workspace: Option<&OpenedWorkspace>,
    symbols: crate::theme::SymbolSet,
) -> String {
    let Some(workspace) = workspace else {
        return "Chưa có workspace nào đang mở.".to_owned();
    };
    let divider = if symbols.ascii { "|" } else { "·" };
    format!(
        "Workspace đang mở {divider} Series {} {divider} Schema {}",
        workspace.series_id.as_str(),
        workspace.schema_version,
    )
}

fn picker_error_message(error: FolderPickerError) -> &'static str {
    match error {
        FolderPickerError::Busy => "Hãy đóng hộp chọn đang mở rồi thử lại.",
        #[cfg(target_os = "linux")]
        FolderPickerError::Unavailable => {
            "Cần phiên desktop để chọn thư mục. Qua SSH, dùng lệnh workspace create hoặc workspace open."
        }
        #[cfg(not(target_os = "linux"))]
        FolderPickerError::Unavailable => {
            "Không mở được hộp chọn thư mục. Enter để thử lại hoặc Esc để trở về."
        }
        FolderPickerError::PermissionDenied => {
            "Thiếu quyền chọn thư mục. Kiểm tra quyền rồi thử lại."
        }
    }
}

fn workspace_error_message(error: &WorkspaceError) -> &'static str {
    match error {
        WorkspaceError::InvalidPath => "Đường dẫn workspace không hợp lệ.",
        WorkspaceError::UnsupportedFilesystem => "Workspace phải nằm trên ổ cục bộ được hỗ trợ.",
        WorkspaceError::AlreadyExists => "Workspace đã tồn tại tại vị trí này.",
        WorkspaceError::DirectoryNotEmpty => "Thư mục đích không trống.",
        WorkspaceError::NotFound => "Không tìm thấy workspace.",
        WorkspaceError::PermissionDenied => {
            "Thiếu quyền. Kiểm tra quyền truy cập tệp/thư mục rồi thử lại."
        }
        WorkspaceError::Busy => "Workspace đang bận. Đóng tiến trình khác rồi thử lại.",
        WorkspaceError::LegacyGoWorkspace => "Đây là workspace Go cũ; hãy tạo workspace Rust mới.",
        WorkspaceError::UnsupportedFormat => "Định dạng workspace không được hỗ trợ.",
        WorkspaceError::NewerSchema { .. } => "Workspace cần phiên bản ứng dụng mới hơn.",
        WorkspaceError::CorruptWorkspace => {
            "Workspace lỗi. Giữ nguyên thư mục hiện tại; Khôi phục từ bản sao lưu đã kiểm chứng."
        }
        WorkspaceError::StorageFailure => {
            "Không thể lưu hoặc đọc workspace an toàn. Kiểm tra ổ đĩa và thử mở lại; dữ liệu cũ vẫn được giữ."
        }
    }
}

#[cfg(test)]
#[path = "workspace_folder_tests.rs"]
mod tests;
