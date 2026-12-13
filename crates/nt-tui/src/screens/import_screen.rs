use std::path::PathBuf;
use std::sync::{Arc, mpsc};
use std::thread::{self, JoinHandle};

use crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use nt_application::volume_import::{VolumeId, source_scope::ScopeMode};

use crate::book_browser::{Browser, BrowserFrame, Effect, Reply, Request, RequestKind};
use crate::companion::CompanionEvent;
use crate::cover_images::CoverController;
use crate::image_actions::{ImageCommands, ImageController, ImageSelection};
use crate::import_commands::{
    BookCatalog, BookChange, BookCoverResolution, BookError, BookPosition, BookSummary, BookView,
    BookWorkspace, VolumeCommands,
};
use crate::input::EventLayer;
use crate::navigation::Screen;
use crate::rendering::input_form::{InputControl, InputForm};
use crate::theme::{SymbolMode, SymbolSet};
use ratatui::layout::Rect;

#[path = "import_draft.rs"]
mod draft;
use draft::{Draft, DraftAction};

#[cfg(test)]
#[path = "book_browser_tests.rs"]
mod browser_tests;
#[cfg(test)]
#[path = "import_screen_tests.rs"]
mod tests;
#[cfg(test)]
#[path = "../image_viewer/screen_tests.rs"]
mod viewer_tests;

pub(crate) const PICKER_LABEL: &str = "＋ Nhập tập truyện";
pub(crate) const PICKER_LABEL_ASCII: &str = "+ Nhập tập truyện";

pub(crate) const fn picker_label(mode: SymbolMode) -> &'static str {
    match mode {
        SymbolMode::Unicode => PICKER_LABEL,
        SymbolMode::Ascii => PICKER_LABEL_ASCII,
    }
}

pub(crate) struct ImportScreen {
    commands: Option<Arc<dyn VolumeCommands>>,
    workspace: Option<(u64, BookWorkspace)>,
    catalog: Vec<BookSummary>,
    selected: Option<VolumeId>,
    view: Option<BookView>,
    position: BookPosition,
    previous_positions: Vec<(VolumeId, BookPosition)>,
    picker_focused: bool,
    screen: Screen,
    notice: String,
    companion_event: Option<CompanionEvent>,
    read_error: Option<BookError>,
    drafts: Vec<Draft>,
    next_draft_id: u64,
    editing: bool,
    queued_read: Option<ReadRequest>,
    read_job: Option<Job<ReadResult>>,
    change_job: Option<Job<ChangeResult>>,
    writer_active: bool,
    browser: Browser,
    browser_enabled: bool,
    browser_area: Rect,
    leave_browser_focus: bool,
    browser_help: bool,
    browser_quit: bool,
    browser_navigation: Option<Screen>,
    image_size_action: Option<crate::book_browser::ImageSizeAction>,
    recent_import: Option<VolumeId>,
    image_actions: ImageController,
    cover_controller: CoverController,
    cover_resolution: Option<(crate::book_reading::BookReadContext, BookCoverResolution)>,
    sidebar_collapsed_volumes: Vec<VolumeId>,
}

enum ReadRequest {
    Browser(Box<Request>),
    Catalog,
    View(VolumeId, BookPosition),
}

enum ReadResult {
    Browser(
        Box<Request>,
        Box<Reply>,
        Option<Box<(crate::book_reading::BookReadContext, BookCoverResolution)>>,
        Result<Option<Arc<crate::image_viewer::ImageCatalog>>, BookError>,
    ),
    Catalog(Result<BookCatalog, BookError>),
    View {
        volume: VolumeId,
        position: BookPosition,
        result: Result<Box<BookView>, BookError>,
    },
}

enum ChangeResult {
    Chosen(Result<Option<PathBuf>, BookError>),
    Imported(Result<BookChange, BookError>),
    Preview(u64, Result<String, BookError>),
    Saved(u64, VolumeId, Result<BookChange, BookError>),
}

struct Job<T> {
    epoch: u64,
    workspace: BookWorkspace,
    receiver: mpsc::Receiver<T>,
    thread: JoinHandle<()>,
}

impl<T: Send + 'static> Job<T> {
    fn start(
        epoch: u64,
        workspace: BookWorkspace,
        name: &str,
        run: impl FnOnce(&BookWorkspace) -> T + Send + 'static,
    ) -> Result<Self, BookError> {
        let (sender, receiver) = mpsc::sync_channel(1);
        let origin = workspace.clone();
        let thread = thread::Builder::new()
            .name(name.to_owned())
            .spawn(move || {
                let _ = sender.send(run(&origin));
            })
            .map_err(|_| BookError::NotSaved)?;
        Ok(Self {
            epoch,
            workspace,
            receiver,
            thread,
        })
    }

    fn result(&self) -> Option<Result<T, BookError>> {
        match self.receiver.try_recv() {
            Ok(value) => Some(Ok(value)),
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => Some(Err(BookError::NotSaved)),
        }
    }
}

impl ImportScreen {
    pub(crate) fn with_images(mut self, commands: Option<Arc<dyn ImageCommands>>) -> Self {
        self.image_actions.set_commands(commands);
        self
    }

    fn active_image_selection(&self) -> Option<ImageSelection> {
        if !self.is_browser_screen() {
            return None;
        }
        let selection = self.browser.image_selection()?;
        let (_, workspace) = self.workspace.as_ref()?;
        (workspace == &selection.context.workspace
            && self.selected.as_ref() == Some(&selection.context.volume))
        .then_some(selection)
    }

    fn browser_effect(&mut self, effect: Effect) {
        let selection = self.active_image_selection();
        self.image_actions.sync(selection.as_ref());
        match effect {
            Effect::Image(selection, action) => {
                if self.active_image_selection().as_ref() == Some(&selection) {
                    self.notice = self.image_actions.start(selection, action);
                } else {
                    self.notice = crate::image_actions::ImageActionError::Stale
                        .message()
                        .into();
                }
            }
            Effect::None => {}
            Effect::Read(request) => {
                self.queued_read = Some(ReadRequest::Browser(Box::new(request)))
            }
            Effect::BeginEdit(view, key) => {
                self.position = view.position;
                self.view = Some(view);
                self.start_draft(key);
            }
            Effect::Import => self.open_picker(),
            Effect::ReloadCatalog => {
                self.queued_read = Some(ReadRequest::Catalog);
                self.read_error = None;
                self.notice = "Đang đọc lại nguồn đã lưu…".into();
            }
            Effect::LeaveFocus => self.leave_browser_focus = true,
            Effect::Help => self.browser_help = true,
            Effect::ShiftVolume(forward) => self.shift_volume(forward),
            Effect::SelectVolume(volume) => {
                self.select_volume(volume);
                self.editing = false;
                self.picker_focused = false;
                self.queue_view();
            }
            Effect::GoLibrary => {
                self.browser.clear_viewer_mode();
                self.browser_navigation = Some(Screen::VolumesAndChapters);
            }
            Effect::GoExport => {
                self.browser.clear_viewer_mode();
                self.browser_navigation = Some(Screen::Export);
            }
            Effect::ImageSize(action) => self.image_size_action = Some(action),
            Effect::Shutdown => self.browser_quit = true,
        }
    }

    pub(crate) fn is_browser_screen(&self) -> bool {
        self.browser_enabled
            && !self.editing
            && (self.screen == Screen::VolumesAndChapters
                || (self.screen == Screen::Overview && !self.catalog.is_empty())
                || (self.screen == Screen::ImagesAndExport && self.browser.is_viewer_active()))
    }

    pub(crate) fn cancel_editing(&mut self) {
        self.editing = false;
        self.picker_focused = false;
    }

    pub(crate) fn text_input_active(&self) -> bool {
        self.editing || (self.is_browser_screen() && self.browser.searching())
    }

    pub(crate) fn library_detail(&self) -> bool {
        self.is_browser_screen() && !self.browser.is_hero_root() && !self.viewer_active()
    }
    pub(crate) fn viewer_active(&self) -> bool {
        self.is_browser_screen() && self.browser.is_viewer_active()
    }

    pub(crate) fn report_stats(&self) -> crate::rendering::WorkspaceReportStats {
        let active_volume = self
            .selected
            .as_ref()
            .and_then(|id| {
                self.catalog
                    .iter()
                    .find(|book| &book.id == id)
                    .map(|book| book.title.clone())
            })
            .or_else(|| (!self.browser.title.is_empty()).then(|| self.browser.title.clone()));
        let (chapters, images, issues) = if let Some(outline) = self.browser.outline.as_ref() {
            (
                outline.entries.len(),
                outline.images.len(),
                outline.issue_records,
            )
        } else if let Some(view) = self.view.as_ref() {
            (view.rows, 0, view.review_count)
        } else {
            (0, 0, 0)
        };
        crate::rendering::WorkspaceReportStats {
            volumes: self.catalog.len(),
            active_volume,
            chapters,
            images,
            issues,
        }
    }

    pub(crate) fn set_shell_context(&mut self, in_shell: bool, sidebar_full: bool) {
        self.browser.set_shell_context(in_shell, sidebar_full);
    }

    pub(crate) fn set_controls_focused(&mut self, focused: bool) {
        self.browser.set_controls_focused(focused);
    }

    fn sync_browser_volumes(&mut self) {
        self.browser.volume_count = self.catalog.len();
        self.browser.volumes = self
            .catalog
            .iter()
            .map(|book| {
                let active = Some(&book.id) == self.selected.as_ref();
                (book.id.clone(), book.title.clone(), active)
            })
            .collect();
    }

    pub(crate) fn is_hero_root(&self) -> bool {
        self.browser_enabled
            && !self.editing
            && self.browser.is_hero_root()
            && ((self.screen == Screen::Overview && !self.catalog.is_empty())
                || self.screen == Screen::VolumesAndChapters)
    }

    pub(crate) fn take_browser_navigation(&mut self) -> Option<Screen> {
        self.browser_navigation.take()
    }

    pub(crate) fn take_image_size_action(
        &mut self,
    ) -> Option<crate::book_browser::ImageSizeAction> {
        self.image_size_action.take()
    }

    pub(crate) fn set_image_size(&mut self, size: crate::theme::ImageSizePreset) {
        self.browser.set_image_size(size);
    }

    pub(crate) fn is_image_viewer(&self) -> bool {
        self.browser.is_viewer_active()
    }

    pub(crate) fn set_cover_matte_rgb(&mut self, matte_rgb: (u8, u8, u8)) {
        self.cover_controller.set_matte_rgb(matte_rgb);
    }

    fn populate_browser_metadata(&mut self, mut frame: BrowserFrame) -> BrowserFrame {
        self.sync_browser_volumes();
        frame.volumes = self.browser.volumes.clone();
        frame.workspace_label = self
            .workspace
            .as_ref()
            .and_then(|(_, ws)| ws.path.file_name())
            .map(|name| name.to_string_lossy().into_owned())
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| "Workspace".to_owned());
        frame
    }

    #[cfg(test)]
    pub(crate) fn browser_frame(&mut self, area: Rect) -> Option<BrowserFrame> {
        self.browser_area = area;
        if !self.browser_enabled || self.screen != Screen::VolumesAndChapters || self.editing {
            return None;
        }
        self.browser.status = self.notice.clone();
        self.browser.cover_status = self.cover_controller.status_line();
        self.sync_browser_volumes();
        let frame = self.browser.frame(area);
        Some(self.populate_browser_metadata(frame))
    }

    pub(crate) fn shell_browser_frame(&mut self, main_area: Rect) -> Option<BrowserFrame> {
        self.browser_area = main_area;
        if !self.is_browser_screen() {
            return None;
        }
        self.browser.status = self.notice.clone();
        self.browser.cover_status = self.cover_controller.status_line();
        self.sync_browser_volumes();
        let frame = self.browser.frame(main_area);
        Some(self.populate_browser_metadata(frame))
    }

    #[cfg(windows)]
    pub(crate) fn should_probe_sixel(&mut self) -> bool {
        self.cover_controller.should_send_probe()
    }

    #[cfg(any(windows, test))]
    pub(crate) fn begin_cover_probe(&mut self, started: std::time::Instant) {
        self.cover_controller.begin_probe(started);
    }

    #[cfg(any(windows, test))]
    pub(crate) fn mark_cover_probe_unsupported(&mut self) {
        self.cover_controller.mark_probe_unsupported();
    }

    #[cfg(windows)]
    pub(crate) fn mark_cover_probe_error(&mut self) {
        self.cover_controller.mark_probe_error();
    }

    pub(crate) fn cover_controller_mut(&mut self) -> &mut CoverController {
        &mut self.cover_controller
    }

    fn sync_cover_with_viewport(
        &mut self,
        active: Option<(
            crate::book_reading::BookReadContext,
            crate::cover_images::ViewportRect,
        )>,
        now: std::time::Instant,
    ) -> bool {
        if active.is_some()
            && let Some(context) = self.browser.context().cloned()
        {
            if let Some(resolution) = self.browser.image_resolution() {
                self.cover_controller.set_resolution(context, resolution);
            } else if let Some((ctx, resolution)) = &self.cover_resolution
                && ctx == &context
            {
                self.cover_controller
                    .set_resolution(ctx.clone(), resolution.clone());
            } else {
                self.cover_controller
                    .clear_resolution_for_pending(Some(context));
            }
        }
        self.cover_controller.sync_ui(active, now)
    }

    pub(crate) fn sync_cover_in_shell(
        &mut self,
        main_area: Rect,
        help_open: bool,
        sidebar_full: bool,
        now: std::time::Instant,
    ) -> bool {
        self.sync_browser_volumes();
        self.browser.set_shell_context(true, sidebar_full);
        let active = if self.is_browser_screen() && !help_open {
            self.browser.context().cloned().zip(
                self.browser
                    .image_viewport_in_shell(main_area, sidebar_full),
            )
        } else {
            None
        };
        self.sync_cover_with_viewport(active, now)
    }

    #[cfg(test)]
    pub(crate) fn browser_image_viewport_in_shell(
        &self,
        main_area: Rect,
        sidebar_full: bool,
    ) -> Option<crate::cover_images::ViewportRect> {
        self.browser
            .image_viewport_in_shell(main_area, sidebar_full)
    }

    pub(crate) fn active_sixel_in_shell(
        &self,
        main_area: Rect,
        help_open: bool,
        sidebar_full: bool,
    ) -> Option<crate::terminal::SixelOverlay<'_>> {
        if !self.is_browser_screen() || help_open {
            return None;
        }
        let vp = self
            .browser
            .image_viewport_in_shell(main_area, sidebar_full)?;
        self.cover_controller.active_sixel(vp)
    }

    #[cfg(test)]
    pub(crate) fn sync_cover(
        &mut self,
        area: Rect,
        help_open: bool,
        now: std::time::Instant,
    ) -> bool {
        let active = if self.browser_enabled
            && self.screen == Screen::VolumesAndChapters
            && !self.editing
            && !help_open
        {
            self.browser
                .context()
                .cloned()
                .zip(self.browser.image_viewport(area))
        } else {
            None
        };
        self.sync_cover_with_viewport(active, now)
    }

    #[cfg(test)]
    pub(crate) fn active_sixel(
        &self,
        area: Rect,
        help_open: bool,
    ) -> Option<crate::terminal::SixelOverlay<'_>> {
        if !self.browser_enabled
            || self.screen != Screen::VolumesAndChapters
            || self.editing
            || help_open
        {
            return None;
        }
        let vp = self.browser.image_viewport(area)?;
        self.cover_controller.active_sixel(vp)
    }

    pub(crate) fn click_browser_in_shell(
        &mut self,
        main_area: Rect,
        symbol_mode: SymbolMode,
        sidebar_full: bool,
        x: u16,
        y: u16,
    ) -> bool {
        self.browser.set_shell_context(true, sidebar_full);
        let Some(frame) = self.shell_browser_frame(main_area) else {
            return false;
        };
        let Some(action) = frame.hit_in_shell(main_area, symbol_mode, sidebar_full, x, y) else {
            return false;
        };
        self.notice.clear();
        let viewer_was_active = self.browser.is_viewer_active();
        let effect = self.browser.action(action);
        self.browser_effect(effect);
        if self.screen == Screen::ImagesAndExport
            && viewer_was_active
            && !self.browser.is_viewer_active()
            && self.browser_navigation.is_none()
        {
            self.browser.clear_viewer_mode();
            self.browser_navigation = Some(Screen::VolumesAndChapters);
        }
        true
    }

    pub(crate) fn scroll_browser_in_shell(
        &mut self,
        main_area: Rect,
        symbol_mode: SymbolMode,
        sidebar_full: bool,
        x: u16,
        y: u16,
        down: bool,
    ) -> bool {
        if !self.is_browser_screen() {
            return false;
        }
        self.sync_browser_volumes();
        self.browser
            .scroll_wheel_in_shell(main_area, symbol_mode, x, y, down, sidebar_full)
    }

    #[cfg(test)]
    pub(crate) fn click_browser(&mut self, area: Rect, x: u16, y: u16) -> bool {
        let Some(frame) = self.browser_frame(area) else {
            return false;
        };
        let Some(action) = frame.hit(area, x, y) else {
            return false;
        };
        self.notice.clear();
        let effect = self.browser.action(action);
        self.browser_effect(effect);
        true
    }

    #[cfg(test)]
    pub(crate) fn scroll_browser(&mut self, area: Rect, x: u16, y: u16, down: bool) -> bool {
        if !self.browser_enabled || self.screen != Screen::VolumesAndChapters || self.editing {
            return false;
        }
        self.browser.volume_count = self.catalog.len();
        self.browser.scroll_wheel(area, x, y, down)
    }

    pub(crate) fn take_browser_leave(&mut self) -> bool {
        std::mem::take(&mut self.leave_browser_focus)
    }
    pub(crate) fn take_browser_help(&mut self) -> bool {
        std::mem::take(&mut self.browser_help)
    }
    pub(crate) fn take_browser_quit(&mut self) -> bool {
        std::mem::take(&mut self.browser_quit)
    }

    pub(crate) fn new(commands: Option<Arc<dyn VolumeCommands>>) -> Self {
        let browser_enabled = commands
            .as_ref()
            .is_some_and(|commands| commands.has_book_browser());
        let cover_controller = CoverController::new(commands.as_ref().map(Arc::clone));
        Self {
            commands,
            workspace: None,
            catalog: Vec::new(),
            selected: None,
            view: None,
            position: BookPosition::default(),
            previous_positions: Vec::new(),
            picker_focused: true,
            screen: Screen::Overview,
            notice: String::new(),
            companion_event: None,
            read_error: None,
            drafts: Vec::new(),
            next_draft_id: 1,
            editing: false,
            queued_read: None,
            read_job: None,
            change_job: None,
            writer_active: false,
            browser: Browser::default(),
            browser_enabled,
            browser_area: Rect::new(0, 0, 80, 24),
            leave_browser_focus: false,
            browser_help: false,
            browser_quit: false,
            browser_navigation: None,
            image_size_action: None,
            recent_import: None,
            image_actions: ImageController::default(),
            cover_controller,
            cover_resolution: None,
            sidebar_collapsed_volumes: Vec::new(),
        }
    }

    pub(crate) fn sidebar_catalog(&self) -> crate::rendering::SidebarCatalog {
        let active_outline = self.browser.sidebar_outline();
        let active_selected_idx = self.browser.selected_entry_index();
        let volumes = self
            .catalog
            .iter()
            .map(|book| {
                let active = Some(&book.id) == self.selected.as_ref();
                let collapsed = self.sidebar_collapsed_volumes.contains(&book.id);
                let expanded = active && !collapsed;
                let (chapter_count, chapters) = if active {
                    let count = self
                        .browser
                        .outline
                        .as_ref()
                        .map(|outline| outline.main_chapters);
                    let list = active_outline
                        .iter()
                        .map(
                            |(entry_id, title, _, issues)| crate::rendering::SidebarChapterItem {
                                entry_index: entry_id.0,
                                title: title.clone(),
                                issues: *issues,
                                selected: active_selected_idx == Some(entry_id.0),
                            },
                        )
                        .collect();
                    (count, list)
                } else {
                    (None, Vec::new())
                };
                crate::rendering::SidebarVolumeItem {
                    volume_id: book.id.clone(),
                    title: book.title.clone(),
                    active,
                    expanded,
                    chapter_count,
                    chapters,
                }
            })
            .collect();
        crate::rendering::SidebarCatalog { volumes }
    }

    pub(crate) fn select_volume_from_sidebar(&mut self, volume: VolumeId, toggle_if_active: bool) {
        if Some(&volume) == self.selected.as_ref() {
            if toggle_if_active {
                if let Some(pos) = self
                    .sidebar_collapsed_volumes
                    .iter()
                    .position(|id| id == &volume)
                {
                    self.sidebar_collapsed_volumes.remove(pos);
                } else {
                    self.sidebar_collapsed_volumes.push(volume);
                }
            }
            return;
        }
        self.sidebar_collapsed_volumes.retain(|id| id != &volume);
        self.select_volume(volume);
        self.editing = false;
        self.picker_focused = false;
        self.browser.clear_viewer_mode();
        self.queue_view();
    }

    pub(crate) fn select_chapter_from_sidebar(&mut self, volume: VolumeId, entry_index: usize) {
        if Some(&volume) != self.selected.as_ref() {
            self.select_volume(volume);
            self.editing = false;
            self.picker_focused = false;
            self.queue_view();
        }
        self.browser.clear_viewer_mode();
        let effect = self.browser.action(crate::book_browser::Action::Read(
            crate::book_reading::BookEntryId(entry_index),
            0,
        ));
        self.browser_effect(effect);
    }

    pub(crate) fn workspace_root(&self) -> Option<&std::path::Path> {
        self.workspace.as_ref().map(|(_, ws)| ws.path.as_path())
    }

    pub(crate) fn selected_volume_id(&self) -> Option<&VolumeId> {
        self.selected.as_ref()
    }

    pub(crate) fn selected_chapter_index(&self) -> Option<usize> {
        self.browser.selected_entry_index()
    }

    pub(crate) fn available(&self, screen: Screen) -> bool {
        self.workspace.is_some()
            && matches!(
                screen,
                Screen::Overview
                    | Screen::VolumesAndChapters
                    | Screen::ImportEpub
                    | Screen::ImagesAndExport
            )
    }

    pub(crate) fn set_screen(&mut self, screen: Screen) {
        if self.screen != screen {
            self.image_actions.cancel();
            if self.browser_enabled {
                if screen == Screen::ImagesAndExport {
                    let effect = self.browser.open_image_viewer_if_ready();
                    self.browser_effect(effect);
                } else if matches!(screen, Screen::Overview | Screen::VolumesAndChapters) {
                    self.browser.clear_viewer_mode();
                } else {
                    self.cover_controller
                        .sync_ui(None, std::time::Instant::now());
                }
            }
        }
        self.screen = screen;
        if self.browser_enabled {
            self.browser.set_overview_mode(screen == Screen::Overview);
        }
    }

    pub(crate) fn render_import_epub_in_shell(
        &self,
        buffer: &mut ratatui::buffer::Buffer,
        main_area: Rect,
        tokens: crate::theme::ThemeTokens,
        symbols: SymbolSet,
        no_color: bool,
    ) {
        use ratatui::buffer::CellWidth;
        use ratatui::style::{Modifier, Style};
        use ratatui::text::{Line, Span};
        use ratatui::widgets::{Block, Paragraph, Widget, Wrap};

        if main_area.width < 30 || main_area.height < 8 {
            return;
        }
        let main_area = import_content(main_area);
        let divider = if symbols.ascii { "|" } else { "·" };
        let pick_label = if symbols.ascii {
            "[+ Chọn file .epub...]".to_owned()
        } else {
            "[＋ Chọn file .epub…]".to_owned()
        };
        let back_label = if symbols.ascii {
            "[< Quay lại Thư viện]"
        } else {
            "[‹ Quay lại Thư viện]"
        };
        let mut y = main_area.y;
        Paragraph::new(Line::from(vec![Span::styled(
            "NHẬP TẬP TRUYỆN TỪ EPUB",
            Style::default()
                .fg(tokens.color(tokens.accent_primary, no_color))
                .add_modifier(Modifier::BOLD),
        )]))
        .render(Rect::new(main_area.x, y, main_area.width, 1), buffer);
        y = y.saturating_add(1);

        let badge =
            format!("EPUB 2/3 không DRM {divider} Xử lý trên máy {divider} Giữ nguyên tệp gốc");
        Paragraph::new(Span::styled(
            badge,
            Style::default().fg(tokens.color(tokens.text_secondary, no_color)),
        ))
        .render(Rect::new(main_area.x, y, main_area.width, 1), buffer);
        y = y.saturating_add(2);

        let pick_w = pick_label.cell_width().min(main_area.width);
        Paragraph::new(Span::styled(
            pick_label,
            Style::default()
                .fg(tokens.color(tokens.selection_fg, no_color))
                .bg(tokens.color(tokens.selection_bg, no_color))
                .add_modifier(Modifier::BOLD),
        ))
        .render(Rect::new(main_area.x, y, pick_w, 1), buffer);

        let back_w = back_label.cell_width();
        let back_x = main_area.x.saturating_add(pick_w).saturating_add(2);
        if back_x.saturating_add(back_w) <= main_area.right() {
            Paragraph::new(Span::styled(
                back_label,
                Style::default()
                    .fg(tokens.color(tokens.text_secondary, no_color))
                    .add_modifier(Modifier::BOLD),
            ))
            .render(Rect::new(back_x, y, back_w, 1), buffer);
        }
        y = y.saturating_add(2);

        let notice = if let Some(error) = &self.read_error {
            error.message().to_owned()
        } else if !self.notice.is_empty() {
            self.notice.clone()
        } else {
            "Nhấn Enter hoặc I để chọn tệp EPUB và bắt đầu nhập.".to_owned()
        };
        let notice_style = if self.read_error.is_some()
            || self.notice.contains("Lỗi")
            || self.notice.contains("Không")
            || self.notice.contains("DRM")
        {
            Style::default().fg(tokens.color(tokens.error, no_color))
        } else if self.recent_import.is_some() {
            Style::default().fg(tokens.color(tokens.success, no_color))
        } else {
            Style::default().fg(tokens.color(tokens.info, no_color))
        };
        let notice_ascii = crate::book_browser::ascii_safe(&notice, symbols.ascii);
        Paragraph::new(notice_ascii)
            .style(notice_style)
            .wrap(Wrap { trim: true })
            .render(Rect::new(main_area.x, y, main_area.width, 2), buffer);
        y = y.saturating_add(3);

        let body_h = main_area.bottom().saturating_sub(y);
        if body_h < 4 {
            return;
        }
        let scope_text = self.view.as_ref().map_or(
            "AllText (Dịch tất cả) / Story (Giữ phụ lục)",
            |view| scope_label(view.mode),
        );
        let vol_count = self.catalog.len();
        let selected_title = self
            .selected
            .as_ref()
            .and_then(|id| self.catalog.iter().find(|v| &v.id == id))
            .map_or("Chưa có tập", |v| v.title.as_str());
        let left_lines = vec![
            Line::from(Span::styled(
                format!("Số tập hiện có: {vol_count} {divider} Tập đang chọn: {selected_title}"),
                Style::default().fg(tokens.color(tokens.text_primary, no_color)),
            )),
            Line::from(Span::styled(
                format!("Phạm vi văn bản: {scope_text}"),
                Style::default().fg(tokens.color(tokens.text_secondary, no_color)),
            )),
            Line::from(Span::styled(
                "Ứng dụng lưu một bản sao trong workspace.",
                Style::default().fg(tokens.color(tokens.text_muted, no_color)),
            )),
            Line::from(Span::styled(
                "Tệp không đọc được hoặc có DRM sẽ bị từ chối.",
                Style::default().fg(tokens.color(tokens.text_muted, no_color)),
            )),
        ];
        Paragraph::new(left_lines)
            .block(
                Block::bordered()
                    .border_set(symbols.border_set())
                    .border_style(Style::default().fg(tokens.color(tokens.border, no_color)))
                    .title(Span::styled(
                        " Thư viện hiện tại ",
                        Style::default().fg(tokens.color(tokens.text_secondary, no_color)),
                    )),
            )
            .wrap(Wrap { trim: true })
            .render(
                Rect::new(main_area.x, y, main_area.width.min(88), body_h.min(9)),
                buffer,
            );
    }

    pub(crate) fn click_import_epub_in_shell(
        &mut self,
        main_area: Rect,
        symbol_mode: SymbolMode,
        x: u16,
        y: u16,
    ) -> bool {
        use ratatui::buffer::CellWidth;
        if main_area.width < 30 || main_area.height < 8 {
            return false;
        }
        let symbols = SymbolSet::for_mode(symbol_mode);
        let main_area = import_content(main_area);
        let btn_y = main_area.y.saturating_add(3);
        let pick_label = if symbols.ascii {
            "[+ Chọn file .epub...]"
        } else {
            "[＋ Chọn file .epub…]"
        };
        let pick_w = pick_label.cell_width().min(main_area.width);
        let pick_rect = Rect::new(main_area.x, btn_y, pick_w, 1);
        if pick_rect.contains((x, y).into()) {
            self.open_picker();
            return true;
        }
        let back_label = if symbols.ascii {
            "[< Quay lại Thư viện]"
        } else {
            "[‹ Quay lại Thư viện]"
        };
        let back_w = back_label.cell_width();
        let back_rect = Rect::new(
            main_area.x.saturating_add(pick_w).saturating_add(2),
            btn_y,
            back_w,
            1,
        );
        if back_rect.contains((x, y).into()) {
            self.browser_navigation = Some(Screen::VolumesAndChapters);
            return true;
        }
        false
    }

    pub(crate) fn editing(&self) -> bool {
        self.editing
    }

    pub(crate) fn focus_picker(&mut self) {
        self.picker_focused = true;
        self.editing = false;
    }

    pub(crate) fn take_companion_event(&mut self) -> Option<CompanionEvent> {
        self.companion_event.take()
    }

    pub(crate) fn open_workspace(&mut self, epoch: u64, workspace: BookWorkspace) {
        if self.commands.is_none()
            || self
                .workspace
                .as_ref()
                .is_some_and(|(active, _)| *active == epoch)
        {
            return;
        }
        self.image_actions.cancel();
        self.cover_controller.clear_all();
        if self.browser_enabled {
            self.browser.workspace(workspace.clone());
        }
        self.recent_import = None;
        self.workspace = Some((epoch, workspace));
        self.catalog.clear();
        self.read_error = None;
        self.selected = None;
        self.sync_browser_volumes();
        self.view = None;
        self.position = BookPosition::default();
        self.previous_positions.clear();
        self.focus_picker();
        self.notice = "Đang đọc danh sách tập…".into();
        self.queued_read = Some(ReadRequest::Catalog);
    }

    /// Returns whether to redraw and whether a new import needs keyboard focus.
    pub(crate) fn poll(&mut self) -> (bool, bool) {
        let mut redraw = self.poll_read();
        if self.cover_controller.poll() {
            redraw = true;
        }
        let selection = self.active_image_selection();
        if let Some(notice) = self.image_actions.poll(selection.as_ref()) {
            self.notice = notice;
            redraw = true;
        }
        let mut imported = false;
        if let Some(result) = self.change_job.as_ref().and_then(Job::result) {
            let job = self.change_job.take().expect("a result has a job");
            self.writer_active = false;
            if self
                .workspace
                .as_ref()
                .is_some_and(|(epoch, _)| *epoch == job.epoch)
            {
                redraw = true;
                match result {
                    Ok(ChangeResult::Chosen(Ok(Some(path)))) => {
                        if self
                            .workspace
                            .as_ref()
                            .is_some_and(|(_, active)| active == &job.workspace)
                        {
                            self.start_import(path);
                        } else {
                            self.notice = BookError::Stale.message();
                            self.companion_event = Some(CompanionEvent::Warning);
                        }
                    }
                    Ok(ChangeResult::Chosen(Ok(None))) => self.notice = "Đã hủy chọn EPUB.".into(),
                    Ok(ChangeResult::Imported(Ok(change))) => {
                        self.recent_import = Some(change.volume.clone());
                        self.select_volume(change.volume.clone());
                        self.picker_focused = false;
                        self.editing = false;
                        self.finish_write(change);
                        self.companion_event = Some(CompanionEvent::ImportCompleted);
                        imported = true;
                    }
                    Ok(ChangeResult::Saved(draft_id, volume, Ok(change))) => {
                        self.recent_import = None;
                        self.drafts.retain(|draft| draft.id != draft_id);
                        if self.selected.as_ref() == Some(&volume) {
                            self.editing = false;
                        }
                        self.finish_write(change);
                    }
                    Ok(ChangeResult::Preview(draft_id, preview)) => {
                        if let Some(draft) =
                            self.drafts.iter_mut().find(|draft| draft.id == draft_id)
                        {
                            draft.set_preview(preview);
                        }
                        self.notice.clear();
                    }
                    Ok(
                        ChangeResult::Chosen(Err(error))
                        | ChangeResult::Imported(Err(error))
                        | ChangeResult::Saved(_, _, Err(error)),
                    )
                    | Err(error) => {
                        self.notice = error.message();
                        self.companion_event = Some(CompanionEvent::Error);
                    }
                }
            }
        }
        self.start_queued_read();
        (redraw, imported)
    }

    fn poll_read(&mut self) -> bool {
        let Some(result) = self.read_job.as_ref().and_then(Job::result) else {
            return false;
        };
        let job = self.read_job.take().expect("a result has a job");
        if self
            .workspace
            .as_ref()
            .is_none_or(|(epoch, active)| *epoch != job.epoch || active != &job.workspace)
        {
            return false;
        }
        match result {
            Ok(ReadResult::Browser(request, reply, cover_resolution, image_catalog)) => {
                if !self.browser.expects(&request) {
                    return false;
                }
                if let Some((ctx, res)) = cover_resolution.map(|item| *item) {
                    self.cover_resolution = Some((ctx.clone(), res.clone()));
                    self.cover_controller.set_resolution(ctx, res);
                } else if matches!(request.kind, RequestKind::Outline(_)) {
                    self.cover_controller.clear_resolution_for_pending(None);
                }
                let effect = self.browser.accept(&request, *reply);
                match image_catalog {
                    Ok(Some(catalog)) => {
                        self.browser.set_image_catalog(catalog);
                        if self.screen == Screen::ImagesAndExport {
                            let next = self.browser.open_image_viewer_if_ready();
                            self.browser_effect(next);
                        }
                    }
                    Err(error) => self.browser.image_catalog_failed(error),
                    Ok(None) => {}
                }
                self.browser_effect(effect);
            }
            Ok(ReadResult::Catalog(Ok(catalog))) => {
                if let Some((_, workspace)) = &mut self.workspace {
                    workspace.generation = catalog.generation;
                }
                self.catalog = catalog.volumes;
                if self.browser_enabled {
                    self.browser.catalog_ready();
                }
                if !self
                    .catalog
                    .iter()
                    .any(|book| Some(&book.id) == self.selected.as_ref())
                {
                    self.selected = self.catalog.first().map(|book| book.id.clone());
                    self.position = BookPosition::default();
                }
                self.queue_view();
                if self.browser_enabled {
                    self.notice.clear();
                }
                if self.notice == "Đang đọc danh sách tập…" {
                    self.notice.clear();
                }
                self.sync_browser_volumes();
            }
            Ok(ReadResult::View {
                volume,
                position,
                result,
            }) => {
                if self.selected.as_ref() == Some(&volume) && self.position == position {
                    match result {
                        Ok(view) => {
                            self.position = view.position;
                            self.view = Some(*view);
                        }
                        Err(error) => {
                            self.read_error = Some(error);
                            self.companion_event = Some(CompanionEvent::Error);
                        }
                    }
                }
            }
            Ok(ReadResult::Catalog(Err(error))) | Err(error) => {
                if self.browser_enabled {
                    self.browser.catalog_error(error.clone());
                }
                if self.notice == "Đang đọc danh sách tập…" {
                    self.notice.clear();
                }
                self.read_error = Some(error);
                self.companion_event = Some(CompanionEvent::Error);
            }
        }
        true
    }

    fn queue_view(&mut self) {
        self.view = None;
        if self.browser_enabled {
            if let (Some(volume), Some((_, workspace))) =
                (self.selected.clone(), self.workspace.as_ref())
            {
                let title = self
                    .catalog
                    .iter()
                    .find(|book| book.id == volume)
                    .map(|book| book.title.clone())
                    .unwrap_or_else(|| "Tập vừa nhập".into());
                let imported = self.recent_import.as_ref() == Some(&volume);
                let effect = self.browser.select(workspace, volume, title, imported);
                self.browser_effect(effect);
            }
            return;
        }
        if let Some(volume) = &self.selected {
            self.queued_read = Some(ReadRequest::View(volume.clone(), self.position));
        }
    }

    fn start_queued_read(&mut self) {
        if self.read_job.is_some() {
            return;
        }
        let (Some(request), Some((epoch, workspace)), Some(commands)) = (
            self.queued_read.take(),
            self.workspace.clone(),
            self.commands.as_ref().map(Arc::clone),
        ) else {
            return;
        };
        self.read_error = None;
        match Job::start(
            epoch,
            workspace,
            "nt-volume-view",
            move |workspace| match request {
                ReadRequest::Catalog => ReadResult::Catalog(commands.catalog(workspace)),
                ReadRequest::Browser(request) => {
                    let mut cover_resolution = None;
                    let mut image_catalog = Ok(None);
                    let reply = match &request.kind {
                        RequestKind::Outline(volume) => {
                            let outline = commands.outline(workspace, volume);
                            if let Ok(ref book_outline) = outline
                                && let Some(ctx) = book_outline.context.as_ref()
                                && let Ok(res) = commands.resolve_declared_cover(ctx)
                            {
                                cover_resolution = Some(Box::new((ctx.clone(), res)));
                            }
                            if let Ok(ref outline) = outline
                                && let Some(ctx) = &outline.context
                            {
                                image_catalog = commands.terminal_image_catalog(ctx);
                            }
                            Reply::Outline(outline)
                        }
                        RequestKind::Content(context, entry, start) => {
                            Reply::Content(commands.read_content(context, *entry, *start, 512))
                        }
                        RequestKind::Issues(context, start) => {
                            Reply::Issues(commands.review_issues(context, *start, 100))
                        }
                        RequestKind::Edit(context, entry, source, _) => {
                            Reply::Edit(commands.edit_view(context, *entry, source.as_ref()))
                        }
                    };
                    ReadResult::Browser(request, Box::new(reply), cover_resolution, image_catalog)
                }
                ReadRequest::View(volume, position) => {
                    let result = commands.view(workspace, &volume, position).map(Box::new);
                    ReadResult::View {
                        volume,
                        position,
                        result,
                    }
                }
            },
        ) {
            Ok(job) => self.read_job = Some(job),
            Err(error) => {
                self.read_error = Some(error);
                self.companion_event = Some(CompanionEvent::Error);
            }
        }
    }

    fn start_change(
        &mut self,
        writer: bool,
        message: &str,
        operation: impl FnOnce(&dyn VolumeCommands, &BookWorkspace) -> ChangeResult + Send + 'static,
    ) {
        if self.change_job.is_some() {
            return;
        }
        let (Some((epoch, workspace)), Some(commands)) = (
            self.workspace.clone(),
            self.commands.as_ref().map(Arc::clone),
        ) else {
            return;
        };
        match Job::start(epoch, workspace, "nt-volume-command", move |workspace| {
            operation(commands.as_ref(), workspace)
        }) {
            Ok(job) => {
                self.writer_active = writer;
                self.change_job = Some(job);
                self.notice = message.to_owned();
            }
            Err(error) => {
                self.notice = error.message();
                self.companion_event = Some(CompanionEvent::Error);
            }
        }
    }

    pub(crate) fn open_picker(&mut self) {
        self.focus_picker();
        self.start_change(false, "Đang mở hộp chọn EPUB…", |commands, _| {
            ChangeResult::Chosen(commands.choose_epub())
        });
    }

    fn start_import(&mut self, epub: PathBuf) {
        let message = if self.browser_enabled {
            format!(
                "Đang nhập {}…",
                epub.file_name()
                    .map(|name| name.to_string_lossy())
                    .unwrap_or_default()
            )
        } else {
            "Đang nhập EPUB…".into()
        };
        self.start_change(true, &message, move |commands, workspace| {
            ChangeResult::Imported(commands.import_epub(workspace, &epub))
        });
        if self.change_job.is_some() {
            self.companion_event = Some(CompanionEvent::ImportStarted);
        }
    }

    fn finish_write(&mut self, change: BookChange) {
        self.image_actions.cancel();
        if let Some((_, workspace)) = &mut self.workspace {
            workspace.generation = change.generation;
            if self.browser_enabled {
                self.browser.workspace(workspace.clone());
                self.browser.just_imported = self.recent_import.as_ref() == Some(&change.volume);
            }
        }
        self.view = None;
        self.notice = "Đã lưu tập.".into();
        self.queued_read = Some(ReadRequest::Catalog);
    }

    fn shift_volume(&mut self, forward: bool) {
        let Some(index) = self
            .catalog
            .iter()
            .position(|item| Some(&item.id) == self.selected.as_ref())
        else {
            return;
        };
        if let Some(index) = shift_index(index, self.catalog.len(), forward) {
            self.select_volume(self.catalog[index].id.clone());
            self.editing = false;
            self.picker_focused = false;
            self.queue_view();
        }
    }

    fn select_volume(&mut self, volume: VolumeId) {
        if Some(&volume) == self.selected.as_ref() {
            return;
        }
        self.image_actions.cancel();
        if let Some(previous) = self.selected.replace(volume.clone()) {
            if let Some((_, position)) = self
                .previous_positions
                .iter_mut()
                .find(|(id, _)| id == &previous)
            {
                *position = self.position;
            } else {
                self.previous_positions.push((previous, self.position));
            }
        }
        self.position = self
            .previous_positions
            .iter()
            .find(|(id, _)| id == &volume)
            .map_or_else(BookPosition::default, |(_, position)| *position);
        self.sync_browser_volumes();
    }

    fn shift_position(&mut self, selection: KeyCode) {
        let Some(view) = &self.view else { return };
        let before = self.position;
        match selection {
            KeyCode::Down | KeyCode::Up => {
                if let Some(row) =
                    shift_index(self.position.row, view.rows, selection == KeyCode::Down)
                {
                    self.position = BookPosition {
                        row,
                        ..BookPosition::default()
                    };
                }
            }
            KeyCode::PageDown | KeyCode::PageUp => {
                if let Some(range) = shift_index(
                    self.position.range,
                    view.ranges,
                    selection == KeyCode::PageDown,
                ) {
                    self.position = BookPosition {
                        row: self.position.row,
                        range,
                        unit: 0,
                    };
                }
            }
            KeyCode::Char(']') => {
                if let Some(source) = &view.source {
                    self.position.unit = self.position.unit.saturating_add(96).min(source.end - 1);
                }
            }
            KeyCode::Char('[') => self.position.unit = self.position.unit.saturating_sub(96),
            _ => {}
        }
        if before != self.position {
            self.queue_view();
        }
    }

    fn active_draft(&self) -> Option<usize> {
        let (_, workspace) = self.workspace.as_ref()?;
        let id = self.selected.as_ref()?;
        self.drafts
            .iter()
            .position(|draft| draft.is_for(workspace, id))
    }

    fn start_draft(&mut self, key: char) {
        if self.change_job.is_some() && self.writer_active {
            return;
        }
        let (Some(view), Some((_, workspace)), Some(volume)) = (
            self.view.as_ref(),
            self.workspace.as_ref(),
            self.selected.as_ref(),
        ) else {
            return;
        };
        if let Some(index) = self.active_draft() {
            self.editing = true;
            self.drafts[index].resume_focus();
            self.notice = if &self.drafts[index].workspace == workspace {
                "Đang mở bản nháp. F2: Bỏ bản nháp.".into()
            } else {
                BookError::Stale.message()
            };
            return;
        }
        let Some(draft) = Draft::new(
            self.next_draft_id,
            workspace.clone(),
            volume.clone(),
            view,
            key,
        ) else {
            self.notice = BookError::InvalidEdit.message();
            return;
        };
        self.notice.clear();
        self.next_draft_id = self.next_draft_id.wrapping_add(1);
        self.drafts.push(draft);
        self.editing = true;
    }

    fn edit_event(&mut self, mut key: KeyEvent) -> bool {
        let Some(index) = self.active_draft() else {
            return false;
        };
        if matches!(key.code, KeyCode::Tab | KeyCode::BackTab) {
            self.drafts[index].handle(key);
            return true;
        }
        if key.code == KeyCode::Enter {
            key.code = match self.drafts[index].input_form().focused {
                InputControl::Back => KeyCode::Esc,
                InputControl::Discard => KeyCode::F(2),
                _ => KeyCode::Enter,
            };
        }
        match key.code {
            KeyCode::Esc => {
                self.editing = false;
                self.notice.clear();
                true
            }
            KeyCode::F(2) if !self.writer_active => {
                self.drafts.remove(index);
                self.editing = false;
                self.notice = "Đã bỏ bản nháp.".into();
                true
            }
            _ => {
                let draft = &mut self.drafts[index];
                if self.change_job.is_some() {
                    return true;
                }
                if self
                    .workspace
                    .as_ref()
                    .is_some_and(|(_, workspace)| &draft.workspace != workspace)
                {
                    self.notice = BookError::Stale.message();
                    return true;
                }
                let volume = draft.volume.clone();
                let draft_id = draft.id;
                match draft.handle(key) {
                    DraftAction::Preview(edit) => self.start_change(
                        false,
                        "Đang dựng bản xem trước…",
                        move |commands, origin| {
                            ChangeResult::Preview(
                                draft_id,
                                commands.preview(origin, &volume, &edit),
                            )
                        },
                    ),
                    DraftAction::Save(edit) => {
                        self.start_change(true, "Đang lưu…", move |commands, origin| {
                            let result = commands.save(origin, &volume, &edit);
                            ChangeResult::Saved(draft_id, volume, result)
                        })
                    }
                    DraftAction::Dismiss => {
                        self.editing = false;
                        self.notice.clear();
                    }
                    DraftAction::Discard => {
                        self.drafts.remove(index);
                        self.editing = false;
                        self.notice = "Đã bỏ bản nháp.".into();
                    }
                    DraftAction::None => {}
                }
                true
            }
        }
    }

    fn resume_existing_draft(&mut self) {
        let index = self.active_draft();
        self.editing = index.is_some();
        if let Some(index) = index {
            self.drafts[index].resume_focus();
        }
    }

    pub(crate) fn input_form(&self) -> Option<InputForm> {
        if !matches!(self.screen, Screen::Overview | Screen::VolumesAndChapters) || !self.editing {
            return None;
        }
        let index = self.active_draft()?;
        let mut form = self.drafts[index].input_form();
        let mut notices = Vec::new();
        if !self.notice.is_empty() {
            notices.push(self.notice.clone());
        }
        if let Some(error) = &self.read_error {
            notices.push(error.message().to_owned());
        }
        if !form.message.is_empty() {
            notices.push(form.message);
        }
        form.message = notices.join("\n");
        Some(form)
    }

    pub(crate) fn click_input(&mut self, control: InputControl) -> bool {
        if !self.editing {
            return false;
        }
        let Some(index) = self.active_draft() else {
            return false;
        };
        self.drafts[index].focus_control(control);
        if control != InputControl::Text {
            return self.edit_event(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        }
        true
    }

    pub(crate) fn body_with_symbols(&self, focused: bool, mode: SymbolMode) -> String {
        self.body_with_workspace_actions_and_symbols(focused, "", mode)
    }

    #[cfg(test)]
    pub(crate) fn body(&self, focused: bool) -> String {
        self.body_with_symbols(focused, SymbolMode::Unicode)
    }

    fn body_with_workspace_actions_and_symbols(
        &self,
        focused: bool,
        actions: &str,
        mode: SymbolMode,
    ) -> String {
        let symbols = SymbolSet::for_mode(mode);
        let divider = if symbols.ascii { "|" } else { "·" };
        let ellipsis = if symbols.ascii { "..." } else { "…" };
        let marker = if focused && self.picker_focused {
            format!("{} ", symbols.breadcrumb)
        } else {
            "  ".to_owned()
        };
        let mut body = format!("{marker}[{}]", picker_label(mode));
        if !actions.is_empty() {
            body.push('\n');
            body.push_str(actions);
        }
        if self.browser_enabled && self.screen == Screen::VolumesAndChapters && !self.editing {
            body.push('\n');
            body.push_str(&self.browser.fallback_body());
            return body;
        }
        if !self.notice.is_empty() {
            let notice = if symbols.ascii {
                self.notice
                    .replace('…', "...")
                    .replace('·', "|")
                    .replace('–', "-")
            } else {
                self.notice.clone()
            };
            body.push_str(&format!("\n{notice}"));
        }
        if self.screen == Screen::ImportEpub {
            if self.notice.is_empty() {
                body.push_str("\nChọn EPUB nguồn để kiểm tra cấu trúc trước khi nhập.");
            }
            body.push_str("\nEnter hoặc I mở hộp chọn EPUB.");
            return body;
        }
        if let Some(error) = &self.read_error {
            body.push_str(&format!("\n{} R: Đọc lại.", error.message()));
        }
        if self.screen == Screen::Overview {
            if self.catalog.is_empty() {
                if !self.browser_enabled
                    || self.browser.catalog_loaded() && self.read_error.is_none()
                {
                    body.push_str("\nWorkspace chưa có tập.");
                }
            } else {
                body.push_str(&format!(
                    "\n{} tập {divider} Mở Tập và chương để xem.",
                    self.catalog.len()
                ));
            }
            body.push_str(&format!("\nC: Tạo workspace {divider} O: Mở workspace"));
            return body;
        }
        let Some(index) = self
            .catalog
            .iter()
            .position(|book| Some(&book.id) == self.selected.as_ref())
        else {
            if self.screen == Screen::ImagesAndExport {
                body.push_str("\nĐối khớp images/edit/: Đang phát triển (Phase 07).");
            }
            body.push_str("\nWorkspace chưa có tập.");
            return body;
        };
        let selected_marker = if focused && !self.picker_focused {
            symbols.breadcrumb
        } else {
            " "
        };
        body.push_str(&format!(
            "\n{selected_marker} Tập {}/{} {divider} {}",
            index + 1,
            self.catalog.len(),
            self.catalog[index].title
        ));
        if self.editing
            && let Some(index) = self.active_draft()
        {
            body.push_str(&format!("\n{}", self.drafts[index].body()));
            return body;
        }
        let Some(view) = &self.view else {
            body.push_str(&format!("\nĐang đọc cây tập{ellipsis}"));
            return body;
        };
        body.push_str(&format!(
            "\n{} {divider} {} cần kiểm",
            scope_label(view.mode),
            view.review_count
        ));
        if view.rows == 0 {
            body.push_str(&format!("\n{}", view.caption));
        } else {
            body.push_str(&format!(
                "\n  {}/{} {divider} {}",
                view.position.row + 1,
                view.rows,
                view.caption
            ));
        }
        if let Some(source) = &view.source {
            let range_dash = if symbols.ascii { "-" } else { "–" };
            body.push_str(&format!(
                "\n    Vùng {}/{} {divider} mục {}{range_dash}{}\n{}",
                view.position.range + 1,
                view.ranges,
                view.position.unit,
                source.end,
                source.text
            ));
            if source.classification.is_some() {
                body.push_str("\nCần phân loại ở vùng này. K: Chọn loại.");
            }
        }
        if symbols.ascii {
            body.push_str("\nLeft/Right Tập | Up/Down Chương | PgUp/PgDn Vùng | [ ] Đọc tiếp");
            body.push_str(
                "\nP Phạm vi | B Mặc định bộ | N Đổi tên | M Gộp | S Tách | D Dời ranh giới",
            );
        } else {
            body.push_str("\n←/→ Tập · ↑/↓ Chương · PgUp/PgDn Vùng · [ ] Đọc tiếp");
            body.push_str(
                "\nP Phạm vi · B Mặc định bộ · N Đổi tên · M Gộp · S Tách · D Dời ranh giới",
            );
        }
        body
    }
}

impl EventLayer for ImportScreen {
    fn handle_event(&mut self, event: &Event) -> bool {
        let Event::Key(key) = event else { return false };
        let alt_graph_text = matches!(self.screen, Screen::Overview | Screen::VolumesAndChapters)
            && self.editing
            && matches!(key.code, KeyCode::Char(character) if !character.is_control())
            && (key.modifiers == (KeyModifiers::CONTROL | KeyModifiers::ALT)
                || key.modifiers
                    == (KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SHIFT));
        if !(key.modifiers == KeyModifiers::NONE
            || key.modifiers == KeyModifiers::SHIFT
            || alt_graph_text)
        {
            return false;
        }
        if matches!(self.screen, Screen::Overview | Screen::VolumesAndChapters) && self.editing {
            if !matches!(key.kind, KeyEventKind::Press | KeyEventKind::Repeat)
                || (key.kind == KeyEventKind::Repeat
                    && !matches!(key.code, KeyCode::Char(_) | KeyCode::Backspace))
            {
                return true;
            }
            return self.edit_event(*key);
        }
        if self.is_browser_screen() {
            self.sync_browser_volumes();
            let viewer_was_active = self.browser.is_viewer_active();
            if let Some(effect) = self.browser.key(*key, self.browser_area) {
                self.notice.clear();
                self.browser_effect(effect);
                if self.screen == Screen::ImagesAndExport
                    && viewer_was_active
                    && !self.browser.is_viewer_active()
                    && self.browser_navigation.is_none()
                {
                    self.browser.clear_viewer_mode();
                    self.browser_navigation = Some(Screen::VolumesAndChapters);
                }
                return true;
            }
        }
        if key.kind != KeyEventKind::Press || matches!(key.code, KeyCode::Tab | KeyCode::BackTab) {
            return false;
        }
        if key.code == KeyCode::Enter && self.picker_focused
            || matches!(key.code, KeyCode::Char('i' | 'I'))
        {
            self.open_picker();
            return true;
        }
        if key.code == KeyCode::Esc {
            self.notice.clear();
            self.picker_focused = true;
            return true;
        }
        if matches!(key.code, KeyCode::Char('r' | 'R')) {
            self.queued_read = Some(ReadRequest::Catalog);
            return true;
        }
        if self.screen != Screen::VolumesAndChapters {
            return false;
        }
        match key.code {
            KeyCode::Home => self.focus_picker(),
            KeyCode::Left | KeyCode::Right => self.shift_volume(key.code == KeyCode::Right),
            KeyCode::Down if self.picker_focused => self.picker_focused = false,
            KeyCode::Up if !self.picker_focused && self.position.row == 0 => {
                self.picker_focused = true
            }
            KeyCode::Down
            | KeyCode::Up
            | KeyCode::PageDown
            | KeyCode::PageUp
            | KeyCode::Char('[' | ']') => {
                self.shift_position(key.code);
            }
            KeyCode::Char('e' | 'E') => self.resume_existing_draft(),
            KeyCode::Char(action) if "pbnmsdk".contains(action.to_ascii_lowercase()) => {
                self.start_draft(action.to_ascii_lowercase())
            }
            _ => return false,
        }
        true
    }
}

impl Drop for ImportScreen {
    fn drop(&mut self) {
        self.cover_controller.clear_all();
        // A dialog and read jobs never write. An accepted write drains its
        // transaction before main exits, even if the terminal has closed.
        if self.writer_active
            && let Some(job) = self.change_job.take()
        {
            let _ = job.thread.join();
        }
    }
}

fn import_content(area: ratatui::layout::Rect) -> ratatui::layout::Rect {
    let width = area.width.saturating_sub(4).min(92);
    ratatui::layout::Rect::new(
        area.x + (area.width - width) / 2,
        area.y,
        width,
        area.height,
    )
}
fn shift_index(index: usize, length: usize, forward: bool) -> Option<usize> {
    if forward {
        index.checked_add(1).filter(|candidate| *candidate < length)
    } else {
        index.checked_sub(1)
    }
}

fn scope_label(mode: ScopeMode) -> &'static str {
    match mode {
        ScopeMode::Story => "Chỉ truyện",
        ScopeMode::AllText => "Toàn bộ phần chữ",
    }
}
