use crate::input::{EventLayer, UiAction, dispatch_event, is_shutdown_request};
use crate::screens::{ImportScreen, WorkspaceForm, WorkspaceFormSnapshot};
use crate::state::{AppState, FocusRegion, ShellFocus};
use crate::ui_prefs::UiPreferences;
#[cfg(windows)]
use crate::windows_input::WindowsInputReader;
use crate::{
    BookWorkspace, DiagnosticComponent, DiagnosticEvent, DiagnosticSeverity, DiagnosticStore,
    VolumeCommands, WorkspaceCommands,
};
use crate::{TuiError, TuiErrorKind};
#[cfg(not(windows))]
use crossterm::event;
use crossterm::event::{Event, MouseButton, MouseEventKind};
use crossterm::terminal::{self, EnterAlternateScreen, LeaveAlternateScreen};
use crossterm::{
    cursor::{Hide, Show},
    execute,
};
use ratatui::buffer::Buffer;
#[cfg(test)]
use ratatui::buffer::CellWidth;
use ratatui::layout::Rect;
use std::io::{self, Write};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::time::Duration;

mod frame;
use frame::FrameRenderer;
pub(crate) use frame::{SixelOverlay, SixelOverlayMeta};

const INPUT_POLL_INTERVAL: Duration = Duration::from_millis(100);

trait TerminalDriver {
    fn probe_cover_capability(
        &mut self,
        controller: &mut crate::cover_images::CoverController,
        now: std::time::Instant,
    ) {
        let _ = (controller, now);
    }
    fn terminal_area(&self) -> io::Result<Rect>;
    fn enable_raw_mode(&mut self) -> io::Result<()>;
    fn enter_alternate_screen(&mut self) -> io::Result<()>;
    fn hide_cursor(&mut self) -> io::Result<()>;
    fn show_cursor(&mut self) -> io::Result<()>;
    fn leave_alternate_screen(&mut self) -> io::Result<()>;
    fn disable_raw_mode(&mut self) -> io::Result<()>;
    fn draw_shell(&mut self, area: Rect, state: &AppState) -> io::Result<()>;
    fn draw_shell_with_workspace(
        &mut self,
        area: Rect,
        state: &AppState,
        _workspace: &WorkspaceFormSnapshot,
    ) -> io::Result<()> {
        self.draw_shell(area, state)
    }
    fn draw_shell_with_volumes(
        &mut self,
        area: Rect,
        state: &AppState,
        workspace: &WorkspaceFormSnapshot,
        _volumes: &str,
    ) -> io::Result<()> {
        self.draw_shell_with_workspace(area, state, workspace)
    }
    fn draw_shell_with_input(
        &mut self,
        area: Rect,
        state: &AppState,
        workspace: &WorkspaceFormSnapshot,
        volumes: &str,
        _form: Option<&crate::rendering::input_form::InputForm>,
    ) -> io::Result<()> {
        self.draw_shell_with_volumes(area, state, workspace, volumes)
    }
    #[allow(clippy::too_many_arguments)] // Carries all immutable inputs for one shell-hosted BookBrowser/Hero/Viewer frame.
    fn draw_shell_browser_with_reports_and_sixel(
        &mut self,
        area: Rect,
        state: &AppState,
        workspace: &WorkspaceFormSnapshot,
        recent: &[std::path::PathBuf],
        frame: &crate::book_browser::BrowserFrame,
        _reports: crate::rendering::ReportContext<'_>,
        sixel: Option<frame::SixelOverlay<'_>>,
    ) -> io::Result<()> {
        self.draw_shell_browser_with_sixel(area, state, workspace, recent, frame, sixel)
    }
    #[allow(clippy::too_many_arguments)] // Carries all immutable inputs for one shell-hosted BookBrowser/Hero/Viewer frame.
    fn draw_shell_browser_with_sixel(
        &mut self,
        area: Rect,
        state: &AppState,
        workspace: &WorkspaceFormSnapshot,
        recent: &[std::path::PathBuf],
        frame: &crate::book_browser::BrowserFrame,
        _sixel: Option<frame::SixelOverlay<'_>>,
    ) -> io::Result<()> {
        let _ = frame;
        self.draw_hybrid_with_context(area, state, workspace, recent, None, None, None)
    }
    #[allow(clippy::too_many_arguments)] // Carries report context for shell-hosted ImportEpub frames.
    fn draw_shell_import_epub_with_reports(
        &mut self,
        area: Rect,
        state: &AppState,
        workspace: &WorkspaceFormSnapshot,
        recent: &[std::path::PathBuf],
        imports: &ImportScreen,
        _reports: crate::rendering::ReportContext<'_>,
    ) -> io::Result<()> {
        self.draw_shell_import_epub(area, state, workspace, recent, imports)
    }
    fn draw_shell_import_epub(
        &mut self,
        area: Rect,
        state: &AppState,
        workspace: &WorkspaceFormSnapshot,
        recent: &[std::path::PathBuf],
        _imports: &ImportScreen,
    ) -> io::Result<()> {
        self.draw_hybrid_with_context(area, state, workspace, recent, None, None, None)
    }
    #[allow(clippy::too_many_arguments)] // Carries report context alongside frame inputs.
    fn draw_hybrid_with_reports(
        &mut self,
        area: Rect,
        state: &AppState,
        workspace: &WorkspaceFormSnapshot,
        recent: &[std::path::PathBuf],
        body: Option<&str>,
        form: Option<&crate::rendering::input_form::InputForm>,
        _reports: crate::rendering::ReportContext<'_>,
        sixel: Option<frame::SixelOverlay<'_>>,
    ) -> io::Result<()> {
        self.draw_hybrid_with_context(area, state, workspace, recent, body, form, sixel)
    }
    #[allow(clippy::too_many_arguments)] // Carries all immutable inputs for one terminal frame.
    fn draw_hybrid_with_context(
        &mut self,
        area: Rect,
        state: &AppState,
        workspace: &WorkspaceFormSnapshot,
        _recent: &[std::path::PathBuf],
        body: Option<&str>,
        form: Option<&crate::rendering::input_form::InputForm>,
        sixel: Option<frame::SixelOverlay<'_>>,
    ) -> io::Result<()> {
        let _ = sixel;
        match body {
            Some(body) => self.draw_shell_with_input(area, state, workspace, body, form),
            None => self.draw_shell_with_workspace(area, state, workspace),
        }
    }
    fn read_event(&mut self) -> io::Result<Event>;
    fn poll_event(&mut self, _timeout: Duration) -> io::Result<Option<Event>> {
        self.read_event().map(Some)
    }
    fn poll_event_with_cover(
        &mut self,
        timeout: Duration,
        _controller: &mut crate::cover_images::CoverController,
    ) -> io::Result<Option<Event>> {
        self.poll_event(timeout)
    }
}

/// Runs the small lifecycle shell until the user requests shutdown.
/// The main shell presentation is supplied by the following TUI tasks.
pub fn run_shell() -> Result<(), TuiError> {
    let driver =
        CrosstermTerminal::new(false).map_err(|_| TuiError::new(TuiErrorKind::EventRead))?;
    run_shell_with_driver(driver)
}

pub fn run_shell_with_workspace(commands: Arc<dyn WorkspaceCommands>) -> Result<(), TuiError> {
    let driver =
        CrosstermTerminal::new(true).map_err(|_| TuiError::new(TuiErrorKind::EventRead))?;
    run_shell_with_driver_and_workspace(driver, Some(commands), None, None)
}

pub fn run_shell_with_volumes(
    commands: Arc<dyn WorkspaceCommands>,
    volumes: Arc<dyn VolumeCommands>,
) -> Result<(), TuiError> {
    let driver =
        CrosstermTerminal::new(true).map_err(|_| TuiError::new(TuiErrorKind::EventRead))?;
    run_shell_with_driver_and_workspace(driver, Some(commands), Some(volumes), None)
}

pub fn run_shell_with_images(
    commands: Arc<dyn WorkspaceCommands>,
    volumes: Arc<dyn VolumeCommands>,
    images: Arc<dyn crate::image_actions::ImageCommands>,
) -> Result<(), TuiError> {
    run_shell_with_images_and_diagnostics(commands, volumes, images, DiagnosticStore::default())
}

pub fn run_shell_with_images_and_diagnostics(
    commands: Arc<dyn WorkspaceCommands>,
    volumes: Arc<dyn VolumeCommands>,
    images: Arc<dyn crate::image_actions::ImageCommands>,
    diagnostics: DiagnosticStore,
) -> Result<(), TuiError> {
    run_shell_with_editor_and_diagnostics(
        commands,
        volumes,
        images,
        Arc::new(crate::editor::NoopEditorCommands),
        diagnostics,
    )
}

pub fn run_shell_with_editor_and_diagnostics(
    commands: Arc<dyn WorkspaceCommands>,
    volumes: Arc<dyn VolumeCommands>,
    images: Arc<dyn crate::image_actions::ImageCommands>,
    editor: Arc<dyn crate::editor::EditorCommands>,
    diagnostics: DiagnosticStore,
) -> Result<(), TuiError> {
    let driver =
        CrosstermTerminal::new(true).map_err(|_| TuiError::new(TuiErrorKind::EventRead))?;
    run_shell_with_driver_and_workspace_and_diagnostics_and_editor(
        driver,
        Some(commands),
        Some(volumes),
        Some(images),
        Some(editor),
        diagnostics,
    )
}

fn run_shell_with_driver<D: TerminalDriver>(driver: D) -> Result<(), TuiError> {
    run_shell_with_driver_and_workspace(driver, None, None, None)
}

fn run_shell_with_driver_and_workspace<D: TerminalDriver>(
    driver: D,
    commands: Option<Arc<dyn WorkspaceCommands>>,
    volumes: Option<Arc<dyn VolumeCommands>>,
    images: Option<Arc<dyn crate::image_actions::ImageCommands>>,
) -> Result<(), TuiError> {
    run_shell_with_driver_and_workspace_and_diagnostics(
        driver,
        commands,
        volumes,
        images,
        DiagnosticStore::default(),
    )
}

fn run_shell_with_driver_and_workspace_and_diagnostics<D: TerminalDriver>(
    driver: D,
    commands: Option<Arc<dyn WorkspaceCommands>>,
    volumes: Option<Arc<dyn VolumeCommands>>,
    images: Option<Arc<dyn crate::image_actions::ImageCommands>>,
    diagnostics: DiagnosticStore,
) -> Result<(), TuiError> {
    run_shell_with_driver_and_workspace_and_diagnostics_and_editor(
        driver,
        commands,
        volumes,
        images,
        None,
        diagnostics,
    )
}

fn run_shell_with_driver_and_workspace_and_diagnostics_and_editor<D: TerminalDriver>(
    driver: D,
    commands: Option<Arc<dyn WorkspaceCommands>>,
    volumes: Option<Arc<dyn VolumeCommands>>,
    images: Option<Arc<dyn crate::image_actions::ImageCommands>>,
    editor_commands: Option<Arc<dyn crate::editor::EditorCommands>>,
    diagnostics: DiagnosticStore,
) -> Result<(), TuiError> {
    let mut state = AppState::default();
    let (preferences, preference_error) = UiPreferences::load_default();
    record_preferences_failure(&diagnostics, preference_error.is_some());
    state.set_theme(preferences.theme);
    state.set_companion_mode(preferences.companion_mode);
    state.set_image_size(preferences.image_size);
    state.set_symbol_mode(if preferences.ascii_mode {
        crate::theme::SymbolMode::Ascii
    } else {
        crate::theme::SymbolMode::Unicode
    });
    let workspace_form = WorkspaceForm::new(commands);
    let imports = ImportScreen::new(volumes).with_images(images);
    run_shell_loop_with_editor(
        driver,
        state,
        workspace_form,
        imports,
        preferences,
        diagnostics,
        editor_commands,
    )
}

#[cfg(test)]
fn run_shell_loop<D: TerminalDriver>(
    driver: D,
    state: AppState,
    workspace_form: WorkspaceForm,
    imports: ImportScreen,
    preferences: UiPreferences,
    diagnostics: DiagnosticStore,
) -> Result<(), TuiError> {
    run_shell_loop_with_editor(
        driver,
        state,
        workspace_form,
        imports,
        preferences,
        diagnostics,
        None,
    )
}

fn run_shell_loop_with_editor<D: TerminalDriver>(
    driver: D,
    mut state: AppState,
    mut workspace_form: WorkspaceForm,
    mut imports: ImportScreen,
    mut preferences: UiPreferences,
    diagnostics: DiagnosticStore,
    editor_commands: Option<Arc<dyn crate::editor::EditorCommands>>,
) -> Result<(), TuiError> {
    let mut editor = crate::editor::EditorController::new(
        editor_commands.unwrap_or_else(|| Arc::new(crate::editor::NoopEditorCommands)),
    );
    run_with_driver(driver, |driver| {
        let mut last_diagnostic_sequence = diagnostics
            .snapshot()
            .records
            .last()
            .map_or(0, |record| record.sequence);
        workspace_form.sync_history(&preferences);
        let mut opened_workspace_epoch = workspace_form.opened().map(|(epoch, _, _)| epoch);
        let mut welcome_artwork = crate::cover_images::WelcomeArtwork::new();
        let mut rendered_area = None;
        let mut redraw_needed = true;
        let mut terminal_focused = true;
        let mut companion_event_generation = state.companion().generation();
        let mut companion_deadline: Option<std::time::Instant> = None;
        loop {
            if let Some(path) = workspace_form.forget.take() {
                preferences.recent_workspaces.retain(|p| *p != path);
                preferences.display_names.remove(&path);
                workspace_form.sync_history(&preferences);
                record_preferences_failure(&diagnostics, preferences.save_default().is_err());
                redraw_needed = true;
            }
            let workspace_changed = workspace_form.poll_result();
            if let Some(event) = workspace_form.take_companion_event() {
                state.trigger_companion(event);
                redraw_needed = true;
            }
            if workspace_changed
                && let Some((epoch, path, metadata)) = workspace_form.opened()
                && opened_workspace_epoch != Some(epoch)
            {
                opened_workspace_epoch = Some(epoch);
                imports.open_workspace(
                    epoch,
                    BookWorkspace {
                        path: path.to_path_buf(),
                        series: metadata.series_id.clone(),
                        generation: metadata.current_generation.clone(),
                    },
                );
                state.set_workspace_open(true);
                state.navigate_to(crate::navigation::Screen::Overview);
                let remembered = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
                preferences.remember_workspace(&remembered);
                if let Some(label) = workspace_form.created_label() {
                    preferences
                        .display_names
                        .insert(remembered, label.to_owned());
                }
                workspace_form.sync_history(&preferences);
                state.welcome_choice = None;
                record_preferences_failure(&diagnostics, preferences.save_default().is_err());
            }
            let (import_state_changed, imported) = imports.poll();
            if let Some(event) = imports.take_companion_event() {
                state.trigger_companion(event);
                redraw_needed = true;
            }
            let diagnostic_snapshot = diagnostics.snapshot();
            let previous_diagnostic_sequence = last_diagnostic_sequence;
            for record in diagnostic_snapshot
                .records
                .iter()
                .filter(|record| record.sequence > previous_diagnostic_sequence)
            {
                match record.severity {
                    DiagnosticSeverity::Warn => {
                        state.trigger_companion(crate::companion::CompanionEvent::Warning);
                        redraw_needed = true;
                    }
                    DiagnosticSeverity::Error => {
                        state.trigger_companion(crate::companion::CompanionEvent::Error);
                        redraw_needed = true;
                    }
                    DiagnosticSeverity::Trace
                    | DiagnosticSeverity::Debug
                    | DiagnosticSeverity::Info => {}
                }
                last_diagnostic_sequence = record.sequence;
            }
            let companion = state.companion();
            if companion.generation() != companion_event_generation {
                companion_event_generation = companion.generation();
                companion_deadline = companion
                    .event()
                    .is_transient()
                    .then(|| std::time::Instant::now() + Duration::from_secs(6));
                redraw_needed = true;
            }
            if companion_deadline.is_some_and(|deadline| std::time::Instant::now() >= deadline) {
                state.clear_companion_event();
                companion_deadline = None;
                redraw_needed = true;
            }
            let workspace_form_active = state.current_screen()
                == crate::navigation::Screen::WorkspaceForm
                && workspace_form.is_active_form();
            if imported && imports.available(state.current_screen()) && !workspace_form_active {
                state.navigate_to(crate::navigation::Screen::VolumesAndChapters);
                state.set_workspace_controls(true);
                state.set_shell_focus(ShellFocus::Main);
                state.set_scroll_offset(0);
                state.set_scroll_anchor_byte(0);
            }
            let screen = state.current_screen();
            let workspace_open = workspace_form.snapshot().has_workspace();
            state.set_workspace_open(workspace_open);
            let workspace_visible = screen == crate::navigation::Screen::WorkspaceForm;
            let imports_available = imports.available(state.current_screen());
            let imports_visible = imports_available
                && matches!(
                    screen,
                    crate::navigation::Screen::Overview
                        | crate::navigation::Screen::VolumesAndChapters
                        | crate::navigation::Screen::ImagesAndExport
                        | crate::navigation::Screen::ImportEpub
                );
            state.set_workspace_controls(workspace_visible || imports_visible);
            imports.set_screen(state.current_screen());
            state.set_image_viewer_active(imports.viewer_active());
            state.set_volume_hero_root(imports.is_hero_root());
            state.library_detail = imports.library_detail();
            let controls_focused = matches!(
                state.shell_focus(),
                ShellFocus::Main | ShellFocus::Inspector
            );
            workspace_form.set_panel_focus(
                workspace_visible && controls_focused,
                imports_visible && imports_available,
            );
            let workspace = workspace_form.snapshot();
            let editor_changed = editor.poll_worker();
            editor.ensure_active_volume(
                imports.workspace_root(),
                imports.selected_volume_id(),
                imports.selected_chapter_index(),
            );
            state.set_text_input_active(
                workspace_form.text_input_focused()
                    || (imports_visible && imports.text_input_active())
                    || imports
                        .input_form()
                        .is_some_and(|form| form.text_input_active())
                    || (screen == crate::navigation::Screen::JapaneseVietnameseEditor
                        && editor.captures_shell_input()),
            );
            let volume_body = imports_visible
                .then(|| imports.body_with_symbols(controls_focused, state.symbol_mode()));
            let body = volume_body.as_deref();
            let area = driver.terminal_area().map_err(|_| TuiErrorKind::Render)?;
            let shell = crate::rendering::shell_areas(area, &state, workspace_open);
            let sidebar_full = shell.sidebar.width >= 24;
            imports.set_shell_context(true, sidebar_full);
            imports.set_controls_focused(controls_focused);
            let overlay_blocking = state.help_open() || state.overlays().top().is_some();
            let sixel_blocked = overlay_blocking || !state.terminal_size_supported();
            if imports.should_probe_sixel() {
                driver.probe_cover_capability(
                    imports.cover_controller_mut(),
                    std::time::Instant::now(),
                );
            }
            let active_tokens = crate::theme::ThemeTokens::for_theme(state.theme());
            let bg_rgb = crate::theme::ThemeTokens::color_rgb(active_tokens.bg);
            let surface_rgb = crate::theme::ThemeTokens::color_rgb(active_tokens.surface);
            imports.set_image_size(state.image_size());
            imports.set_cover_matte_rgb(if imports.is_image_viewer() {
                bg_rgb
            } else {
                surface_rgb
            });
            let cover_changed = imports.sync_cover_in_shell(
                shell.main,
                sixel_blocked,
                sidebar_full,
                std::time::Instant::now(),
            );
            let welcome_art_changed = {
                let cell = imports.cover_controller_mut().cell_pixel_size();
                let protocol = imports.cover_controller_mut().active_protocol();
                let target = if screen == crate::navigation::Screen::Welcome && !sixel_blocked {
                    let art = crate::screens::welcome_artwork_area_with(
                        shell.main,
                        state.image_size(),
                        cell.map(|c| (c.width(), c.height())),
                    );
                    crate::cover_images::ViewportRect::new(art.x, art.y, art.width, art.height)
                } else {
                    None
                };
                match protocol {
                    Some(proto) => welcome_artwork.sync_with_protocol(target, cell, proto, bg_rgb),
                    None => welcome_artwork.sync_with_protocol(
                        None,
                        None,
                        crate::cover_images::ImageProtocol::Sixel,
                        bg_rgb,
                    ),
                }
            };
            let report_stats = imports.report_stats();
            let sidebar_catalog = workspace_open.then(|| imports.sidebar_catalog());
            let reports = crate::rendering::ReportContext {
                diagnostics: Some(&diagnostic_snapshot),
                stats: Some(&report_stats),
                sidebar: sidebar_catalog.as_ref(),
                editor: Some(&editor),
            };
            let browser_frame = if imports_visible && imports.is_browser_screen() {
                imports.shell_browser_frame(shell.main)
            } else {
                None
            };
            if redraw_needed
                || rendered_area != Some(area)
                || workspace_changed
                || import_state_changed
                || editor_changed
                || cover_changed
                || welcome_art_changed
            {
                refresh_scroll_layout(&mut state, area, body);
                let welcome_cell = imports.cover_controller_mut().cell_pixel_size();
                let sixel_overlay =
                    if should_draw_cover_overlay(terminal_focused, browser_frame.is_some()) {
                        imports.active_sixel_in_shell(shell.main, sixel_blocked, sidebar_full)
                    } else {
                        None
                    };
                let sixel_overlay = sixel_overlay.or_else(|| {
                    if screen == crate::navigation::Screen::Welcome && !sixel_blocked {
                        let art = crate::screens::welcome_artwork_area_with(
                            shell.main,
                            state.image_size(),
                            welcome_cell.map(|c| (c.width(), c.height())),
                        );
                        let viewport = crate::cover_images::ViewportRect::new(
                            art.x, art.y, art.width, art.height,
                        )?;
                        welcome_artwork.active_sixel(viewport)
                    } else {
                        None
                    }
                });
                let result = if let Some(frame) = &browser_frame {
                    driver.draw_shell_browser_with_reports_and_sixel(
                        area,
                        &state,
                        &workspace,
                        preferences.recent_workspaces(),
                        frame,
                        reports,
                        sixel_overlay,
                    )
                } else if screen == crate::navigation::Screen::ImportEpub
                    && imports_visible
                    && !imports.editing()
                {
                    driver.draw_shell_import_epub_with_reports(
                        area,
                        &state,
                        &workspace,
                        preferences.recent_workspaces(),
                        &imports,
                        reports,
                    )
                } else {
                    let form = (imports_visible && controls_focused)
                        .then(|| imports.input_form())
                        .flatten();
                    driver.draw_hybrid_with_reports(
                        area,
                        &state,
                        &workspace,
                        preferences.recent_workspaces(),
                        body,
                        form.as_ref(),
                        reports,
                        sixel_overlay,
                    )
                };
                result.map_err(|_| TuiErrorKind::Render)?;
                rendered_area = Some(area);
                redraw_needed = false;
            }
            let controls_hidden_in_last_frame = !state.terminal_size_supported();
            let event = driver
                .poll_event_with_cover(INPUT_POLL_INTERVAL, imports.cover_controller_mut())
                .map_err(|_| TuiErrorKind::EventRead)?;
            let Some(event) = event else {
                let area = driver.terminal_area().map_err(|_| TuiErrorKind::Render)?;
                if rendered_area != Some(area) {
                    redraw_needed = true;
                }
                continue;
            };
            if update_terminal_focus(&mut terminal_focused, &event) && terminal_focused {
                redraw_needed = true;
            }
            if is_shutdown_request(&event) {
                return Ok(());
            }
            if matches!(event, Event::Resize(..)) {
                redraw_needed = true;
            }
            let area = driver.terminal_area().map_err(|_| TuiErrorKind::Render)?;
            refresh_scroll_layout(&mut state, area, body);
            if controls_hidden_in_last_frame && state.terminal_size_supported() {
                redraw_needed = true;
                continue;
            }
            if !state.terminal_size_supported() {
                redraw_needed = true;
                continue;
            }
            let workspace_shortcut_screen = matches!(
                state.current_screen(),
                crate::navigation::Screen::Welcome | crate::navigation::Screen::Overview
            ) && browser_frame.is_none()
                && !imports.editing();
            if let Event::Key(key) = &event
                && key.kind == crossterm::event::KeyEventKind::Press
                && matches!(
                    key.modifiers,
                    crossterm::event::KeyModifiers::NONE | crossterm::event::KeyModifiers::SHIFT
                )
                && state.overlays().top().is_none()
                && !state.text_input_active()
            {
                match key.code {
                    crossterm::event::KeyCode::Char('c' | 'C') if workspace_shortcut_screen => {
                        state.open_workspace_form();
                        workspace_form.start_create();
                        redraw_needed = true;
                        continue;
                    }
                    crossterm::event::KeyCode::Char('o' | 'O') if workspace_shortcut_screen => {
                        state.open_workspace_form();
                        workspace_form.start_open();
                        redraw_needed = true;
                        continue;
                    }
                    crossterm::event::KeyCode::Up | crossterm::event::KeyCode::Down
                        if state.current_screen() == crate::navigation::Screen::Welcome =>
                    {
                        let first = u8::from(
                            !state.workspace_open() && preferences.recent_workspaces().is_empty(),
                        );
                        let current = state.welcome_choice.unwrap_or(first).max(first);
                        state.welcome_choice = Some(
                            first
                                + (current - first
                                    + if key.code == crossterm::event::KeyCode::Down {
                                        1
                                    } else {
                                        2 - first
                                    })
                                    % (3 - first),
                        );
                        redraw_needed = true;
                        continue;
                    }
                    crossterm::event::KeyCode::Enter
                        if key.modifiers == crossterm::event::KeyModifiers::NONE
                            && state.current_screen() == crate::navigation::Screen::Welcome =>
                    {
                        activate_welcome(&mut state, &mut workspace_form, &preferences);
                        redraw_needed = true;
                        continue;
                    }
                    _ => {}
                }
            }
            if let Event::Key(key) = &event
                && key.kind == crossterm::event::KeyEventKind::Press
                && state.current_screen() == crate::navigation::Screen::ImportEpub
                && controls_focused
                && state.overlays().top().is_none()
                && !state.text_input_active()
                && ((key.code == crossterm::event::KeyCode::Enter
                    && key.modifiers == crossterm::event::KeyModifiers::NONE)
                    || (matches!(key.code, crossterm::event::KeyCode::Char('i' | 'I'))
                        && matches!(
                            key.modifiers,
                            crossterm::event::KeyModifiers::NONE
                                | crossterm::event::KeyModifiers::SHIFT
                        )))
            {
                imports.open_picker();
                redraw_needed = true;
                continue;
            }
            if let Event::Mouse(mouse) = &event {
                if !state.terminal_size_supported() {
                    continue;
                }
                if let Some(top_overlay) = state.overlays().top() {
                    if handle_overlay_mouse(
                        top_overlay,
                        area,
                        &mut state,
                        &mut workspace_form,
                        &mut imports,
                        mouse,
                    ) {
                        sync_preferences(&state, &mut preferences, &diagnostics);
                        redraw_needed = true;
                    }
                    continue;
                }
                if mouse.kind == MouseEventKind::Moved
                    && state.current_screen() == crate::navigation::Screen::Welcome
                {
                    let choice = match crate::rendering::welcome_hit(
                        area,
                        &state,
                        preferences.recent_workspaces().len(),
                        mouse.column,
                        mouse.row,
                    ) {
                        Some(crate::rendering::WelcomeHit::Continue) => Some(0),
                        Some(crate::rendering::WelcomeHit::Create) => Some(1),
                        Some(crate::rendering::WelcomeHit::Open) => Some(2),
                        _ => None,
                    };
                    if choice.is_some() && state.welcome_choice != choice {
                        state.welcome_choice = choice;
                        redraw_needed = true;
                    }
                    continue;
                }
                if mouse.kind == MouseEventKind::Down(MouseButton::Left)
                    && let Some(action) =
                        crate::rendering::keybar_hit(area, &state, mouse.column, mouse.row)
                {
                    if route_keybar_action(
                        action,
                        area.width,
                        &mut state,
                        &mut workspace_form,
                        &mut imports,
                        &mut editor,
                        &preferences,
                    ) == UiAction::Shutdown
                    {
                        return Ok(());
                    }
                    apply_browser_image_size_action(&mut state, &mut imports);
                    if let Some(next_screen) = imports.take_browser_navigation() {
                        state.navigate_to(next_screen);
                        workspace_form.route_left();
                    }
                    sync_preferences(&state, &mut preferences, &diagnostics);
                    redraw_needed = true;
                    continue;
                }
                match mouse.kind {
                    MouseEventKind::ScrollUp | MouseEventKind::ScrollDown => {
                        let down = mouse.kind == MouseEventKind::ScrollDown;
                        if browser_frame.is_some()
                            && imports.scroll_browser_in_shell(
                                shell.main,
                                state.symbol_mode(),
                                sidebar_full,
                                mouse.column,
                                mouse.row,
                                down,
                            )
                        {
                            redraw_needed = true;
                            continue;
                        }
                        let form_preview = imports_visible
                            && controls_focused
                            && imports.input_form().is_some()
                            && crate::rendering::input_form::preview_contains_in_panel(
                                shell.main,
                                mouse.column,
                                mouse.row,
                            );
                        if form_preview || shell.main.contains((mouse.column, mouse.row).into()) {
                            match state.current_screen() {
                                crate::navigation::Screen::Diagnostics => {
                                    state.scroll_diagnostics(down, 3);
                                    let filtered_count = diagnostic_snapshot
                                        .records
                                        .iter()
                                        .filter(|record| {
                                            state.diagnostics_filter().matches(record.severity)
                                        })
                                        .count();
                                    state.clamp_diagnostics_scroll(filtered_count);
                                    redraw_needed = true;
                                }
                                crate::navigation::Screen::Help => {
                                    state.scroll_help(down, 3);
                                    redraw_needed = true;
                                }
                                _ if state.scroll_lines(down, 3) => {
                                    redraw_needed = true;
                                }
                                _ => {}
                            }
                        }
                    }
                    MouseEventKind::Down(MouseButton::Left) => {
                        if imports_visible
                            && controls_focused
                            && let Some(form) = imports.input_form()
                            && let Some(control) = crate::rendering::input_form::hit_in_panel(
                                shell.main,
                                &form,
                                mouse.column,
                                mouse.row,
                            )
                        {
                            let editing_before = imports.editing();
                            if imports.click_input(control) {
                                state.set_shell_focus(ShellFocus::Main);
                                state.set_scroll_offset(0);
                                state.set_scroll_anchor_byte(0);
                                if imports.editing() != editing_before {
                                    state.set_scroll_metrics(1, 0);
                                }
                                redraw_needed = true;
                            }
                            continue;
                        }
                        if browser_frame.is_some()
                            && shell.main.contains((mouse.column, mouse.row).into())
                        {
                            state.set_shell_focus(ShellFocus::Main);
                            if imports.click_browser_in_shell(
                                shell.main,
                                state.symbol_mode(),
                                sidebar_full,
                                mouse.column,
                                mouse.row,
                            ) {
                                if imports.take_browser_quit() {
                                    return Ok(());
                                }
                                if imports.take_browser_help() {
                                    state.open_help();
                                } else if imports.take_browser_leave() {
                                    state.set_shell_focus(ShellFocus::Topbar);
                                }
                                apply_browser_image_size_action(&mut state, &mut imports);
                                if let Some(next_screen) = imports.take_browser_navigation() {
                                    state.navigate_to(next_screen);
                                    workspace_form.route_left();
                                }
                                sync_preferences(&state, &mut preferences, &diagnostics);
                            }
                            redraw_needed = true;
                            continue;
                        }
                        if screen == crate::navigation::Screen::ImportEpub
                            && imports_visible
                            && !imports.editing()
                            && shell.main.contains((mouse.column, mouse.row).into())
                        {
                            state.set_shell_focus(ShellFocus::Main);
                            imports.click_import_epub_in_shell(
                                shell.main,
                                state.symbol_mode(),
                                mouse.column,
                                mouse.row,
                            );
                            if let Some(next_screen) = imports.take_browser_navigation() {
                                state.navigate_to(next_screen);
                                workspace_form.route_left();
                            }
                            redraw_needed = true;
                            continue;
                        }
                        if let Some(action) = crate::rendering::workspace_header_hit(
                            area,
                            &state,
                            Some(&workspace),
                            mouse.column,
                            mouse.row,
                        ) {
                            match action {
                                crate::rendering::WorkspaceHeaderAction::OpenSwitcher => {
                                    state.open_workspace_form();
                                    workspace_form.start_open();
                                }
                                crate::rendering::WorkspaceHeaderAction::OpenSettings => {
                                    if state.current_screen()
                                        == crate::navigation::Screen::SettingsReportsAndHelp
                                    {
                                        state.close_settings();
                                    } else {
                                        state.open_settings();
                                    }
                                }
                            }
                            redraw_needed = true;
                            continue;
                        }
                        if crate::rendering::companion_toggle_hit(
                            area,
                            &state,
                            mouse.column,
                            mouse.row,
                        ) {
                            state.cycle_companion_mode();
                            sync_preferences(&state, &mut preferences, &diagnostics);
                            redraw_needed = true;
                            continue;
                        }
                        if let Some(group) =
                            crate::rendering::topbar_hit(area, &state, mouse.column, mouse.row)
                        {
                            state.select_group(group);
                            workspace_form.route_left();
                            imports.cancel_editing();
                            redraw_needed = true;
                            continue;
                        }
                        if let Some(action) = crate::rendering::sidebar_hit(
                            area,
                            &state,
                            reports,
                            mouse.column,
                            mouse.row,
                        ) {
                            match action {
                                crate::rendering::SidebarAction::ToggleCollapse => {
                                    state.toggle_sidebar();
                                }
                                crate::rendering::SidebarAction::Navigate(target) => {
                                    state.navigate_to(target);
                                    workspace_form.route_left();
                                    imports.cancel_editing();
                                }
                                crate::rendering::SidebarAction::ManageWorkspace => {
                                    state.open_workspace_form();
                                    workspace_form.start_open();
                                    imports.cancel_editing();
                                }
                                crate::rendering::SidebarAction::SelectVolume(vol_id) => {
                                    imports.cancel_editing();
                                    imports.select_volume_from_sidebar(vol_id, false);
                                    if !matches!(
                                        state.current_screen(),
                                        crate::navigation::Screen::Overview
                                            | crate::navigation::Screen::VolumesAndChapters
                                            | crate::navigation::Screen::JapaneseVietnameseEditor
                                    ) {
                                        state.navigate_to(
                                            crate::navigation::Screen::VolumesAndChapters,
                                        );
                                    }
                                    workspace_form.route_left();
                                }
                                crate::rendering::SidebarAction::ToggleVolumeExpand(vol_id) => {
                                    imports.cancel_editing();
                                    imports.select_volume_from_sidebar(vol_id, true);
                                    if !matches!(
                                        state.current_screen(),
                                        crate::navigation::Screen::Overview
                                            | crate::navigation::Screen::VolumesAndChapters
                                            | crate::navigation::Screen::JapaneseVietnameseEditor
                                    ) {
                                        state.navigate_to(
                                            crate::navigation::Screen::VolumesAndChapters,
                                        );
                                    }
                                    workspace_form.route_left();
                                }
                                crate::rendering::SidebarAction::SelectChapter(
                                    vol_id,
                                    entry_idx,
                                ) => {
                                    imports.cancel_editing();
                                    imports.select_chapter_from_sidebar(vol_id, entry_idx);
                                    if state.current_screen()
                                        == crate::navigation::Screen::JapaneseVietnameseEditor
                                    {
                                        editor.set_chapter_index(entry_idx);
                                    } else {
                                        state.navigate_to(
                                            crate::navigation::Screen::VolumesAndChapters,
                                        );
                                    }
                                    workspace_form.route_left();
                                }
                            }
                            redraw_needed = true;
                            continue;
                        }
                        if let Some(hit) = crate::rendering::status_hit(
                            shell.status,
                            &state,
                            Some(&workspace),
                            reports,
                            mouse.column,
                            mouse.row,
                        ) {
                            match hit {
                                crate::rendering::StatusHit::Tasks => {
                                    state.navigate_to(crate::navigation::Screen::Tasks);
                                    workspace_form.route_left();
                                    imports.cancel_editing();
                                }
                                crate::rendering::StatusHit::Diagnostics => {
                                    state.navigate_to(crate::navigation::Screen::Diagnostics);
                                    workspace_form.route_left();
                                    imports.cancel_editing();
                                }
                            }
                            redraw_needed = true;
                            continue;
                        }
                        if crate::rendering::coming_soon_back_hit(
                            area,
                            &state,
                            mouse.column,
                            mouse.row,
                        ) {
                            state.navigate_to(if state.workspace_open() {
                                crate::navigation::Screen::VolumesAndChapters
                            } else {
                                crate::navigation::Screen::Welcome
                            });
                            redraw_needed = true;
                            continue;
                        }
                        if browser_frame.is_none()
                            && crate::rendering::overview_import_hit(
                                area,
                                &state,
                                mouse.column,
                                mouse.row,
                            )
                        {
                            imports.open_picker();
                            state.set_shell_focus(ShellFocus::Main);
                            redraw_needed = true;
                            continue;
                        }
                        match state.current_screen() {
                            crate::navigation::Screen::Welcome => {
                                match crate::rendering::welcome_hit(
                                    area,
                                    &state,
                                    preferences.recent_workspaces().len(),
                                    mouse.column,
                                    mouse.row,
                                ) {
                                    Some(crate::rendering::WelcomeHit::Create) => {
                                        state.open_workspace_form();
                                        workspace_form.start_create();
                                        redraw_needed = true;
                                    }
                                    Some(crate::rendering::WelcomeHit::Open) => {
                                        state.open_workspace_form();
                                        workspace_form.start_open();
                                        redraw_needed = true;
                                    }
                                    Some(crate::rendering::WelcomeHit::Continue) => {
                                        state.welcome_choice = Some(0);
                                        activate_welcome(
                                            &mut state,
                                            &mut workspace_form,
                                            &preferences,
                                        );
                                        redraw_needed = true;
                                    }
                                    Some(crate::rendering::WelcomeHit::Recent) => {
                                        state.open_workspace_form();
                                        workspace_form.start_open();
                                        redraw_needed = true;
                                    }
                                    None => {}
                                }
                            }
                            crate::navigation::Screen::WorkspaceForm => {
                                if let Some((row, column)) = crate::rendering::workspace_form_hit(
                                    shell.main,
                                    mouse.column,
                                    mouse.row,
                                ) {
                                    let form_inner = crate::screens::workspace_form_inner(
                                        crate::screens::workspace_form_panel(shell.main),
                                    );
                                    let full_field_layout =
                                        form_inner.width >= 68 && form_inner.height >= 11;
                                    if workspace_form.field_click_in_bounds(
                                        row,
                                        column,
                                        state.symbol_mode(),
                                        full_field_layout,
                                    ) {
                                        if !workspace_form.is_active_form() {
                                            state.close_workspace_form();
                                        }
                                        redraw_needed = true;
                                    }
                                }
                            }

                            crate::navigation::Screen::JapaneseVietnameseEditor
                                if shell.main.contains((mouse.column, mouse.row).into()) =>
                            {
                                state.set_shell_focus(ShellFocus::Main);
                                if crate::editor::handle_editor_click(
                                    shell.main,
                                    &mut editor,
                                    mouse.column,
                                    mouse.row,
                                ) {
                                    redraw_needed = true;
                                }
                            }
                            crate::navigation::Screen::SettingsReportsAndHelp
                                if shell.main.contains((mouse.column, mouse.row).into()) =>
                            {
                                match crate::rendering::settings_hit(
                                    shell.main,
                                    &state,
                                    mouse.column,
                                    mouse.row,
                                ) {
                                    Some(crate::rendering::SettingsHit::Category(cat)) => {
                                        state.select_settings_category(cat);
                                        redraw_needed = true;
                                    }
                                    Some(crate::rendering::SettingsHit::Option(cat, opt)) => {
                                        state.select_settings_option(cat, opt);
                                        sync_preferences(&state, &mut preferences, &diagnostics);
                                        redraw_needed = true;
                                    }
                                    None => {}
                                }
                            }
                            crate::navigation::Screen::Diagnostics
                                if shell.main.contains((mouse.column, mouse.row).into()) =>
                            {
                                if let Some(crate::rendering::ReportsHit::Filter(filter)) =
                                    crate::rendering::reports_hit(
                                        shell.main,
                                        &state,
                                        mouse.column,
                                        mouse.row,
                                    )
                                {
                                    state.set_diagnostics_filter(filter);
                                    redraw_needed = true;
                                }
                            }
                            crate::navigation::Screen::Help
                                if shell.main.contains((mouse.column, mouse.row).into()) =>
                            {
                                state.set_help_search_focused(
                                    crate::rendering::help_screen_search_hit(shell.main, mouse.row),
                                );
                                redraw_needed = true;
                            }
                            screen => {
                                if matches!(
                                    screen,
                                    crate::navigation::Screen::Overview
                                        | crate::navigation::Screen::VolumesAndChapters
                                        | crate::navigation::Screen::ImagesAndExport
                                ) && shell.main.contains((mouse.column, mouse.row).into())
                                {
                                    state.set_shell_focus(ShellFocus::Main);
                                    redraw_needed = true;
                                }
                            }
                        }
                    }
                    _ => {}
                }
                continue;
            }
            let screen_before_dispatch = state.current_screen();
            let scroll_offset_before_dispatch = state.scroll_offset();
            let focus_before_dispatch = state.focus_region();
            let active_form_before_dispatch = workspace_form.is_active_form();
            let editing_before_dispatch = imports.editing();
            let mut controls = WorkspaceControls {
                form: workspace_visible.then_some(&mut workspace_form),
                imports: (imports_visible && controls_focused).then_some(&mut imports),
                editor: (state.current_screen()
                    == crate::navigation::Screen::JapaneseVietnameseEditor
                    && (state.shell_focus() == ShellFocus::Main || editor.captures_shell_input()))
                .then_some(&mut editor),
            };
            match dispatch_event(&mut state, &event, None, Some(&mut controls)) {
                UiAction::Shutdown => return Ok(()),
                UiAction::None => {}
            }
            if imports.take_browser_leave() {
                state.set_shell_focus(ShellFocus::Topbar);
            }
            apply_browser_image_size_action(&mut state, &mut imports);
            if let Some(next_screen) = imports.take_browser_navigation() {
                state.navigate_to(next_screen);
                workspace_form.route_left();
            }
            if imports.take_browser_quit() {
                return Ok(());
            }
            if state.focus_region() == FocusRegion::Workspace
                && focus_before_dispatch != FocusRegion::Workspace
            {
                imports.focus_picker();
                state.set_scroll_offset(0);
                state.set_scroll_anchor_byte(0);
            }
            if screen_before_dispatch == crate::navigation::Screen::Welcome
                && !active_form_before_dispatch
                && workspace_form.is_active_form()
            {
                state.navigate_to(crate::navigation::Screen::WorkspaceForm);
            }
            if state.current_screen() == crate::navigation::Screen::WorkspaceForm
                && active_form_before_dispatch
                && !workspace_form.is_active_form()
                && matches!(&event, Event::Key(key) if key.code == crossterm::event::KeyCode::Esc)
            {
                state.close_workspace_form();
            }
            if imports.editing() != editing_before_dispatch
                || workspace_form.is_active_form() != active_form_before_dispatch
            {
                state.set_scroll_offset(0);
                state.set_scroll_anchor_byte(0);
            }
            refresh_scroll_layout(&mut state, area, body);
            if state.current_screen() == crate::navigation::Screen::Diagnostics {
                let filtered_count = diagnostic_snapshot
                    .records
                    .iter()
                    .filter(|record| state.diagnostics_filter().matches(record.severity))
                    .count();
                state.clamp_diagnostics_scroll(filtered_count);
            }
            if state.current_screen() != screen_before_dispatch {
                if state.current_screen() == crate::navigation::Screen::WorkspaceForm
                    && !workspace_form.is_active_form()
                {
                    workspace_form.start_open();
                } else {
                    workspace_form.route_left();
                }
                let offset = crate::rendering::scroll_offset_for_anchor(area, &state, None);
                state.set_scroll_offset(offset);
            } else if state.scroll_offset() != scroll_offset_before_dispatch {
                crate::rendering::capture_scroll_anchor(&mut state, area, body);
            }
            sync_preferences(&state, &mut preferences, &diagnostics);
            redraw_needed = true;
        }
    })
}

fn handle_overlay_mouse(
    top: crate::overlay::OverlayKind,
    area: Rect,
    state: &mut AppState,
    workspace_form: &mut WorkspaceForm,
    imports: &mut ImportScreen,
    mouse: &crossterm::event::MouseEvent,
) -> bool {
    let _ = state
        .overlay_focus()
        .absorbs_mouse(area, mouse.column, mouse.row);
    match top {
        crate::overlay::OverlayKind::CommandPalette => match mouse.kind {
            MouseEventKind::ScrollUp | MouseEventKind::ScrollDown => {
                if matches!(
                    crate::rendering::palette_hit(area, state, mouse.column, mouse.row),
                    crate::rendering::PaletteHit::Backdrop
                ) {
                    return false;
                }
                state.move_palette_selection(mouse.kind == MouseEventKind::ScrollDown, 1);
                true
            }
            MouseEventKind::Down(MouseButton::Left) => {
                match crate::rendering::palette_hit(area, state, mouse.column, mouse.row) {
                    crate::rendering::PaletteHit::Close => {
                        state.close_command_palette();
                        true
                    }
                    crate::rendering::PaletteHit::Row(idx) => {
                        let matches = crate::palette::filter_commands(
                            state.palette_query(),
                            state.workspace_open(),
                        );
                        if let Some(entry) = matches.get(idx)
                            && entry.enabled
                        {
                            state.select_palette_index(idx);
                            crate::palette::apply_palette_command(state, entry.command.id);
                            if state.current_screen() == crate::navigation::Screen::WorkspaceForm
                                && !workspace_form.is_active_form()
                            {
                                workspace_form.start_open();
                            }
                            if state.current_screen() != crate::navigation::Screen::WorkspaceForm {
                                workspace_form.route_left();
                            }
                            if state.current_screen() != crate::navigation::Screen::ImportEpub {
                                imports.cancel_editing();
                            }
                            return true;
                        }
                        false
                    }
                    crate::rendering::PaletteHit::Input
                    | crate::rendering::PaletteHit::Backdrop => false,
                }
            }
            _ => false,
        },
        crate::overlay::OverlayKind::Help => match mouse.kind {
            MouseEventKind::ScrollUp | MouseEventKind::ScrollDown => {
                if matches!(
                    crate::rendering::help_overlay_hit(area, state, mouse.column, mouse.row),
                    crate::rendering::HelpHit::Backdrop
                ) {
                    return false;
                }
                state.scroll_help(mouse.kind == MouseEventKind::ScrollDown, 2);
                true
            }
            MouseEventKind::Down(MouseButton::Left) => {
                if matches!(
                    crate::rendering::help_overlay_hit(area, state, mouse.column, mouse.row),
                    crate::rendering::HelpHit::Close
                ) {
                    state.close_help();
                    true
                } else {
                    false
                }
            }
            _ => false,
        },
        crate::overlay::OverlayKind::Modal => false,
    }
}

fn apply_browser_image_size_action(state: &mut AppState, imports: &mut ImportScreen) {
    if let Some(action) = imports.take_image_size_action() {
        let next = match action {
            crate::book_browser::ImageSizeAction::Cycle => state.image_size().next(),
            crate::book_browser::ImageSizeAction::Grow => state.image_size().grow(),
            crate::book_browser::ImageSizeAction::Shrink => state.image_size().shrink(),
        };
        state.set_image_size(next);
        imports.set_image_size(next);
    }
}

fn sync_preferences(
    state: &AppState,
    preferences: &mut UiPreferences,
    diagnostics: &DiagnosticStore,
) {
    let ascii_mode = state.symbol_mode() == crate::theme::SymbolMode::Ascii;
    let preference_changed = preferences.theme != state.theme()
        || preferences.companion_mode != state.companion().mode()
        || preferences.ascii_mode != ascii_mode
        || preferences.image_size != state.image_size();
    preferences.theme = state.theme();
    preferences.companion_mode = state.companion().mode();
    preferences.ascii_mode = ascii_mode;
    preferences.image_size = state.image_size();
    if preference_changed {
        record_preferences_failure(diagnostics, preferences.save_default().is_err());
    }
}

fn record_preferences_failure(diagnostics: &DiagnosticStore, failed: bool) {
    if failed {
        diagnostics.record(
            DiagnosticSeverity::Warn,
            DiagnosticComponent::Tui,
            DiagnosticEvent::ConfigurationFailed,
        );
    }
}

fn activate_welcome(state: &mut AppState, form: &mut WorkspaceForm, prefs: &UiPreferences) {
    let first = u8::from(!state.workspace_open() && prefs.recent_workspaces().is_empty());
    let selection = state.welcome_choice.unwrap_or(first).max(first);
    if selection == 0 && state.workspace_open() {
        state.navigate_to(crate::navigation::Screen::Overview);
        return;
    }
    state.open_workspace_form();
    match selection {
        0 => form.open_recent(&prefs.recent_workspaces()[0]),
        1 => form.start_create(),
        _ => form.start_open(),
    }
}
fn route_keybar_action(
    action: crate::rendering::KeybarAction,
    terminal_width: u16,
    state: &mut AppState,
    workspace_form: &mut WorkspaceForm,
    imports: &mut ImportScreen,
    editor: &mut crate::editor::EditorController,
    preferences: &UiPreferences,
) -> UiAction {
    use crate::navigation::Screen;
    use crate::rendering::KeybarAction;
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

    match action {
        KeybarAction::CreateWorkspace | KeybarAction::OpenWorkspace => {
            state.open_workspace_form();
            if action == KeybarAction::CreateWorkspace {
                workspace_form.start_create();
            } else {
                workspace_form.start_open();
            }
        }
        KeybarAction::BrowserKey(code) => {
            state.set_shell_focus(ShellFocus::Main);
            imports.handle_event(&Event::Key(KeyEvent::new(code, KeyModifiers::NONE)));
        }
        KeybarAction::Help => state.open_help(),
        KeybarAction::Continue => match state.current_screen() {
            Screen::Welcome => activate_welcome(state, workspace_form, preferences),
            Screen::WorkspaceForm => {
                workspace_form.handle_event(&Event::Key(KeyEvent::new(
                    KeyCode::Enter,
                    KeyModifiers::NONE,
                )));
            }
            _ => {
                imports.handle_event(&Event::Key(KeyEvent::new(
                    KeyCode::Enter,
                    KeyModifiers::NONE,
                )));
                if matches!(
                    state.current_screen(),
                    Screen::Overview | Screen::VolumesAndChapters
                ) {
                    state.set_shell_focus(ShellFocus::Main);
                }
            }
        },
        KeybarAction::Companion => state.cycle_companion_mode(),
        KeybarAction::Settings => {
            if state.current_screen() == Screen::SettingsReportsAndHelp {
                state.close_settings();
            } else {
                state.open_settings();
            }
        }
        KeybarAction::More => {
            imports.handle_event(&Event::Key(KeyEvent::new(
                KeyCode::F(2),
                KeyModifiers::NONE,
            )));
            if matches!(
                state.current_screen(),
                Screen::Overview | Screen::VolumesAndChapters
            ) {
                state.set_shell_focus(ShellFocus::Main);
            }
        }
        KeybarAction::FocusNext => {
            if state.current_screen() == Screen::WorkspaceForm {
                workspace_form
                    .handle_event(&Event::Key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE)));
            } else {
                state.cycle_shell_focus(false, terminal_width);
            }
        }
        KeybarAction::Palette => state.open_command_palette(),
        KeybarAction::ToggleSidebar => state.toggle_sidebar(),
        KeybarAction::Back => match state.current_screen() {
            Screen::WorkspaceForm => {
                let active_before = workspace_form.is_active_form();
                workspace_form
                    .handle_event(&Event::Key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE)));
                if !active_before || !workspace_form.is_active_form() {
                    state.close_workspace_form();
                }
            }
            Screen::SettingsReportsAndHelp => state.close_settings(),
            Screen::JapaneseVietnameseEditor => {
                if editor.captures_shell_input() {
                    editor
                        .handle_event(&Event::Key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE)));
                } else {
                    state.navigate_to(Screen::Overview);
                }
            }
            _ if imports.is_browser_screen()
                && (!imports.is_hero_root() || state.library_detail) =>
            {
                imports.handle_event(&Event::Key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE)));
                if let Some(next_screen) = imports.take_browser_navigation() {
                    state.navigate_to(next_screen);
                }
            }
            _ => state.navigate_to(if state.workspace_open() {
                Screen::Overview
            } else {
                Screen::Welcome
            }),
        },
        KeybarAction::SettingsNext => state.change_settings_selection(true),
        KeybarAction::SettingsToggle => state.change_settings_value(true),
        KeybarAction::Shutdown => return UiAction::Shutdown,
    }
    UiAction::None
}

fn update_terminal_focus(focused: &mut bool, event: &Event) -> bool {
    let next = match event {
        Event::FocusLost => false,
        Event::FocusGained => true,
        _ => return false,
    };
    let changed = *focused != next;
    *focused = next;
    changed
}

fn should_draw_cover_overlay(_focused: bool, browser_frame: bool) -> bool {
    browser_frame
}

struct WorkspaceControls<'a> {
    form: Option<&'a mut WorkspaceForm>,
    imports: Option<&'a mut ImportScreen>,
    editor: Option<&'a mut crate::editor::EditorController>,
}

impl crate::input::EventLayer for WorkspaceControls<'_> {
    fn handle_event(&mut self, event: &Event) -> bool {
        self.form
            .as_mut()
            .is_some_and(|form| form.handle_event(event))
            || self
                .imports
                .as_mut()
                .is_some_and(|imports| imports.handle_event(event))
            || self
                .editor
                .as_mut()
                .is_some_and(|editor| editor.handle_event(event))
    }
}

fn refresh_scroll_layout(state: &mut AppState, area: Rect, volumes: Option<&str>) {
    let (previous_width, previous_height) = state.terminal_size();
    let resized = (previous_width, previous_height) != (area.width, area.height);
    state.set_terminal_size(area.width, area.height);
    let (page_lines, scroll_limit) = crate::rendering::scroll_metrics(area, state, volumes);
    state.set_scroll_metrics(page_lines, scroll_limit);
    if resized && state.terminal_size_supported() {
        let offset = crate::rendering::scroll_offset_for_anchor(area, state, volumes);
        state.set_scroll_offset(offset);
    }
}

fn run_with_driver<D, F>(driver: D, operation: F) -> Result<(), TuiError>
where
    D: TerminalDriver,
    F: FnOnce(&mut D) -> Result<(), TuiErrorKind>,
{
    let mut session = TerminalSession::new(driver);
    let outcome = catch_unwind(AssertUnwindSafe(|| {
        session.setup()?;
        operation(&mut session.driver)
    }));
    let cleanup_error = session.cleanup();

    match outcome {
        Ok(Ok(())) => match cleanup_error {
            Some(kind) => Err(TuiError::new(kind)),
            None => Ok(()),
        },
        Ok(Err(primary)) => Err(error_with_cleanup(primary, cleanup_error)),
        Err(payload) => {
            // The app's panic hook records only a safe marker; never format the payload.
            discard_panic_payload(payload);
            Err(error_with_cleanup(TuiErrorKind::Panic, cleanup_error))
        }
    }
}

fn discard_panic_payload(payload: Box<dyn std::any::Any + Send>) {
    // A payload destructor is arbitrary code too. Contain a second panic while
    // the app's safe hook is still installed; its nested payload is intentionally
    // forgotten because running another destructor could unwind again.
    if let Err(nested_payload) = catch_unwind(AssertUnwindSafe(|| drop(payload))) {
        std::mem::forget(nested_payload);
    }
}

fn error_with_cleanup(primary: TuiErrorKind, cleanup: Option<TuiErrorKind>) -> TuiError {
    match cleanup {
        Some(cleanup) => TuiError::with_cleanup(primary, cleanup),
        None => TuiError::new(primary),
    }
}

struct TerminalSession<D> {
    driver: D,
    raw_mode_may_be_enabled: bool,
    alternate_screen_may_be_active: bool,
    cursor_may_be_hidden: bool,
    cleanup_result: Option<Option<TuiErrorKind>>,
}

impl<D: TerminalDriver> TerminalSession<D> {
    fn new(driver: D) -> Self {
        Self {
            driver,
            raw_mode_may_be_enabled: false,
            alternate_screen_may_be_active: false,
            cursor_may_be_hidden: false,
            cleanup_result: None,
        }
    }

    fn setup(&mut self) -> Result<(), TuiErrorKind> {
        // Record a resource before issuing its command: a failed command may
        // still have performed part of its terminal side effect.
        self.raw_mode_may_be_enabled = true;
        self.driver
            .enable_raw_mode()
            .map_err(|_| TuiErrorKind::TerminalSetup)?;

        self.alternate_screen_may_be_active = true;
        self.driver
            .enter_alternate_screen()
            .map_err(|_| TuiErrorKind::TerminalSetup)?;

        self.cursor_may_be_hidden = true;
        self.driver
            .hide_cursor()
            .map_err(|_| TuiErrorKind::TerminalSetup)?;
        Ok(())
    }

    fn cleanup(&mut self) -> Option<TuiErrorKind> {
        if let Some(result) = self.cleanup_result {
            return result;
        }
        let mut failed = false;

        if self.cursor_may_be_hidden {
            self.cursor_may_be_hidden = false;
            failed |= attempt_cleanup(|| self.driver.show_cursor());
        }
        if self.alternate_screen_may_be_active {
            self.alternate_screen_may_be_active = false;
            failed |= attempt_cleanup(|| self.driver.leave_alternate_screen());
        }
        if self.raw_mode_may_be_enabled {
            self.raw_mode_may_be_enabled = false;
            failed |= attempt_cleanup(|| self.driver.disable_raw_mode());
        }

        let result = failed.then_some(TuiErrorKind::TerminalCleanup);
        self.cleanup_result = Some(result);
        result
    }
}

fn attempt_cleanup(action: impl FnOnce() -> io::Result<()>) -> bool {
    // Keep the entire Result, including destruction of any custom io::Error
    // payload, inside the unwind boundary.
    match catch_unwind(AssertUnwindSafe(|| action().is_err())) {
        Ok(failed) => failed,
        Err(payload) => {
            discard_panic_payload(payload);
            true
        }
    }
}

struct CrosstermTerminal {
    frame: FrameRenderer,
    #[cfg(windows)]
    windows_input: WindowsInputReader,
    capture_volume_clicks: bool,
    #[cfg(not(windows))]
    mouse_captured: bool,
}

impl CrosstermTerminal {
    fn new(capture_volume_clicks: bool) -> io::Result<Self> {
        #[cfg(windows)]
        {
            Ok(Self {
                frame: FrameRenderer::default(),
                windows_input: WindowsInputReader::new()?,
                capture_volume_clicks,
            })
        }
        #[cfg(not(windows))]
        {
            Ok(Self {
                frame: FrameRenderer::default(),
                capture_volume_clicks,
                mouse_captured: false,
            })
        }
    }
}

impl TerminalDriver for CrosstermTerminal {
    fn draw_shell_browser_with_reports_and_sixel(
        &mut self,
        area: Rect,
        state: &AppState,
        workspace: &WorkspaceFormSnapshot,
        recent: &[std::path::PathBuf],
        frame: &crate::book_browser::BrowserFrame,
        reports: crate::rendering::ReportContext<'_>,
        sixel: Option<frame::SixelOverlay<'_>>,
    ) -> io::Result<()> {
        let mut buffer = Buffer::empty(area);
        let shell = crate::rendering::shell_areas(area, state, workspace.has_workspace());
        let sidebar_full = shell.sidebar.width >= 24;
        crate::rendering::render_hybrid_with_main_and_reports(
            &mut buffer,
            area,
            state,
            Some(workspace),
            recent,
            reports,
            |buf, main_area, tokens, symbols, no_color| {
                frame.render_in_shell(
                    buf,
                    main_area,
                    state,
                    tokens,
                    symbols,
                    no_color,
                    sidebar_full,
                );
            },
        );
        self.frame
            .draw_with_cursor_and_sixel(&mut io::stdout().lock(), &buffer, None, sixel)
    }

    fn draw_shell_browser_with_sixel(
        &mut self,
        area: Rect,
        state: &AppState,
        workspace: &WorkspaceFormSnapshot,
        recent: &[std::path::PathBuf],
        frame: &crate::book_browser::BrowserFrame,
        sixel: Option<frame::SixelOverlay<'_>>,
    ) -> io::Result<()> {
        self.draw_shell_browser_with_reports_and_sixel(
            area,
            state,
            workspace,
            recent,
            frame,
            crate::rendering::ReportContext::default(),
            sixel,
        )
    }

    fn draw_shell_import_epub_with_reports(
        &mut self,
        area: Rect,
        state: &AppState,
        workspace: &WorkspaceFormSnapshot,
        recent: &[std::path::PathBuf],
        imports: &ImportScreen,
        reports: crate::rendering::ReportContext<'_>,
    ) -> io::Result<()> {
        let mut buffer = Buffer::empty(area);
        crate::rendering::render_hybrid_with_main_and_reports(
            &mut buffer,
            area,
            state,
            Some(workspace),
            recent,
            reports,
            |buf, main_area, tokens, symbols, no_color| {
                imports.render_import_epub_in_shell(buf, main_area, tokens, symbols, no_color);
            },
        );
        self.frame.draw(&mut io::stdout(), &buffer)
    }

    fn draw_shell_import_epub(
        &mut self,
        area: Rect,
        state: &AppState,
        workspace: &WorkspaceFormSnapshot,
        recent: &[std::path::PathBuf],
        imports: &ImportScreen,
    ) -> io::Result<()> {
        self.draw_shell_import_epub_with_reports(
            area,
            state,
            workspace,
            recent,
            imports,
            crate::rendering::ReportContext::default(),
        )
    }

    fn probe_cover_capability(
        &mut self,
        controller: &mut crate::cover_images::CoverController,
        now: std::time::Instant,
    ) {
        #[cfg(windows)]
        {
            let mut stdout = io::stdout();
            match stdout
                .write_all(b"\x1b[c\x1b[16t")
                .and_then(|()| stdout.flush())
            {
                Ok(()) => controller.begin_probe(now),
                Err(_) => controller.mark_probe_error(),
            }
        }
        #[cfg(not(windows))]
        {
            probe_unix_cover_capability(controller, now);
        }
    }

    fn terminal_area(&self) -> io::Result<Rect> {
        let (width, height) = terminal::size()?;
        Ok(Rect::new(0, 0, width, height))
    }

    fn enable_raw_mode(&mut self) -> io::Result<()> {
        terminal::enable_raw_mode()?;
        #[cfg(windows)]
        if self.capture_volume_clicks {
            // The native input reader restores the full mode during cleanup.
            let _ = self.windows_input.enable_mouse_input();
        }
        #[cfg(not(windows))]
        if self.capture_volume_clicks {
            self.mouse_captured = true;
            let _ = execute!(io::stdout(), event::EnableMouseCapture);
        }
        Ok(())
    }

    fn enter_alternate_screen(&mut self) -> io::Result<()> {
        self.frame.invalidate();
        let mut stdout = io::stdout();
        execute!(stdout, EnterAlternateScreen)
    }

    fn hide_cursor(&mut self) -> io::Result<()> {
        let mut stdout = io::stdout();
        execute!(stdout, Hide)
    }

    fn show_cursor(&mut self) -> io::Result<()> {
        let mut stdout = io::stdout();
        execute!(stdout, Show)
    }

    fn leave_alternate_screen(&mut self) -> io::Result<()> {
        let _ = self.frame.clear_sixel(&mut io::stdout());
        self.frame.invalidate();
        let mut stdout = io::stdout();
        execute!(stdout, LeaveAlternateScreen)
    }

    fn disable_raw_mode(&mut self) -> io::Result<()> {
        #[cfg(not(windows))]
        let mouse_restored = if self.mouse_captured {
            self.mouse_captured = false;
            execute!(io::stdout(), event::DisableMouseCapture)
        } else {
            Ok(())
        };
        let result = terminal::disable_raw_mode();
        #[cfg(windows)]
        {
            let restored = self.windows_input.restore_input_mode();
            result.and(restored)
        }
        #[cfg(not(windows))]
        {
            mouse_restored.and(result)
        }
    }

    fn draw_shell(&mut self, area: Rect, state: &AppState) -> io::Result<()> {
        let mut stdout = io::stdout();
        draw_shell_to(&mut stdout, &mut self.frame, area, state)
    }

    fn draw_shell_with_workspace(
        &mut self,
        area: Rect,
        state: &AppState,
        workspace: &WorkspaceFormSnapshot,
    ) -> io::Result<()> {
        let mut stdout = io::stdout();
        draw_shell_to_with_workspace(&mut stdout, &mut self.frame, area, state, workspace)
    }

    fn draw_shell_with_volumes(
        &mut self,
        area: Rect,
        state: &AppState,
        workspace: &WorkspaceFormSnapshot,
        volumes: &str,
    ) -> io::Result<()> {
        let mut buffer = Buffer::empty(area);
        crate::rendering::render_hybrid(
            &mut buffer,
            area,
            state,
            Some(workspace),
            &[],
            Some(volumes),
        );
        self.frame.draw(&mut io::stdout(), &buffer)
    }

    fn draw_shell_with_input(
        &mut self,
        area: Rect,
        state: &AppState,
        workspace: &WorkspaceFormSnapshot,
        volumes: &str,
        form: Option<&crate::rendering::input_form::InputForm>,
    ) -> io::Result<()> {
        let mut buffer = Buffer::empty(area);
        let shell = crate::rendering::render_hybrid(
            &mut buffer,
            area,
            state,
            Some(workspace),
            &[],
            Some(volumes),
        );
        let caret = form.and_then(|form| {
            crate::rendering::input_form::render_in_panel(&mut buffer, shell.main, state, form)
        });
        self.frame
            .draw_with_cursor(&mut io::stdout(), &buffer, caret)
    }

    fn draw_hybrid_with_reports(
        &mut self,
        area: Rect,
        state: &AppState,
        workspace: &WorkspaceFormSnapshot,
        recent: &[std::path::PathBuf],
        body: Option<&str>,
        form: Option<&crate::rendering::input_form::InputForm>,
        reports: crate::rendering::ReportContext<'_>,
        sixel: Option<frame::SixelOverlay<'_>>,
    ) -> io::Result<()> {
        let mut buffer = Buffer::empty(area);
        let shell = crate::rendering::render_hybrid_with_reports(
            &mut buffer,
            area,
            state,
            Some(workspace),
            recent,
            body,
            reports,
        );
        let caret = form.and_then(|form| {
            crate::rendering::input_form::render_in_panel(&mut buffer, shell.main, state, form)
        });
        self.frame
            .draw_with_cursor_and_sixel(&mut io::stdout().lock(), &buffer, caret, sixel)
    }

    fn draw_hybrid_with_context(
        &mut self,
        area: Rect,
        state: &AppState,
        workspace: &WorkspaceFormSnapshot,
        recent: &[std::path::PathBuf],
        body: Option<&str>,
        form: Option<&crate::rendering::input_form::InputForm>,
        sixel: Option<frame::SixelOverlay<'_>>,
    ) -> io::Result<()> {
        self.draw_hybrid_with_reports(
            area,
            state,
            workspace,
            recent,
            body,
            form,
            crate::rendering::ReportContext::default(),
            sixel,
        )
    }

    fn read_event(&mut self) -> io::Result<Event> {
        #[cfg(windows)]
        {
            self.windows_input.read_event()
        }
        #[cfg(not(windows))]
        {
            event::read()
        }
    }

    fn poll_event(&mut self, timeout: Duration) -> io::Result<Option<Event>> {
        #[cfg(windows)]
        {
            self.windows_input.read_event_timeout(timeout)
        }
        #[cfg(not(windows))]
        {
            if event::poll(timeout)? {
                event::read().map(Some)
            } else {
                Ok(None)
            }
        }
    }

    fn poll_event_with_cover(
        &mut self,
        timeout: Duration,
        controller: &mut crate::cover_images::CoverController,
    ) -> io::Result<Option<Event>> {
        #[cfg(windows)]
        {
            self.windows_input
                .read_event_timeout_with_cover(timeout, controller)
        }
        #[cfg(not(windows))]
        {
            let _ = controller;
            self.poll_event(timeout)
        }
    }
}

#[cfg(not(windows))]
fn probe_unix_cover_capability(
    controller: &mut crate::cover_images::CoverController,
    now: std::time::Instant,
) {
    let fallback_cell = unix_window_cell_pixel_size();
    match run_unix_tty_probe(fallback_cell) {
        Ok(outcome) => controller.apply_unix_probe(outcome, now),
        Err(_) => controller.mark_probe_unsupported(),
    }
}

#[cfg(not(windows))]
fn unix_window_cell_pixel_size() -> Option<crate::cover_images::CellPixelSize> {
    let ws = terminal::window_size().ok()?;
    if ws.columns == 0 || ws.rows == 0 || ws.width == 0 || ws.height == 0 {
        return None;
    }
    let cell_w = ws.width / ws.columns;
    let cell_h = ws.height / ws.rows;
    crate::cover_images::CellPixelSize::new(cell_w, cell_h)
}

#[cfg(all(
    target_os = "linux",
    any(
        target_arch = "x86_64",
        target_arch = "aarch64",
        target_arch = "x86",
        target_arch = "arm",
        target_arch = "riscv64"
    )
))]
fn run_unix_tty_probe(
    fallback_cell: Option<crate::cover_images::CellPixelSize>,
) -> io::Result<crate::cover_images::UnixProbeOutcome> {
    use std::fs::OpenOptions;
    use std::io::Read;
    use std::os::unix::fs::OpenOptionsExt;

    // Linux asm-generic O_NONBLOCK = 0o4000 (0x800). Opening /dev/tty with
    // O_NONBLOCK creates an independent open file description so stdin/stdout
    // flags remain untouched and reads never block on non-responding terminals.
    const LINUX_O_NONBLOCK: i32 = 0o4000;
    const PROBE_BYTES: &[u8] = b"\x1b_Gi=31,s=1,v=1,a=q,t=d,f=24;AAAA\x1b\\\x1b[16t\x1b[c";
    const MAX_REPLY_BYTES: usize = 512;

    let mut tty = OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(LINUX_O_NONBLOCK)
        .open("/dev/tty")?;
    tty.write_all(PROBE_BYTES)?;
    tty.flush()?;

    let mut buf = [0u8; MAX_REPLY_BYTES];
    let mut len = 0usize;
    let deadline = std::time::Instant::now() + crate::cover_images::CAPABILITY_DEADLINE;
    while len < MAX_REPLY_BYTES && std::time::Instant::now() < deadline {
        match tty.read(&mut buf[len..]) {
            Ok(0) => break,
            Ok(n) => {
                len += n;
                if crate::cover_images::has_complete_da1_reply(&buf[..len]) {
                    // Drain any immediately queued bytes without waiting further.
                    while len < MAX_REPLY_BYTES {
                        match tty.read(&mut buf[len..]) {
                            Ok(0) => break,
                            Ok(extra) => len += extra,
                            Err(err) if err.kind() == io::ErrorKind::WouldBlock => break,
                            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
                            Err(_) => break,
                        }
                    }
                    break;
                }
            }
            Err(err) if err.kind() == io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(1));
            }
            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
            Err(err) => return Err(err),
        }
    }

    Ok(crate::cover_images::parse_unix_probe_bytes(
        &buf[..len],
        fallback_cell,
    ))
}

#[cfg(all(
    not(windows),
    not(all(
        target_os = "linux",
        any(
            target_arch = "x86_64",
            target_arch = "aarch64",
            target_arch = "x86",
            target_arch = "arm",
            target_arch = "riscv64"
        )
    ))
))]
fn run_unix_tty_probe(
    fallback_cell: Option<crate::cover_images::CellPixelSize>,
) -> io::Result<crate::cover_images::UnixProbeOutcome> {
    let _ = fallback_cell;
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "non-Linux Unix probe unavailable",
    ))
}

fn draw_shell_to<W: Write>(
    writer: &mut W,
    frame: &mut FrameRenderer,
    area: Rect,
    state: &AppState,
) -> io::Result<()> {
    let buffer = render_shell_buffer(area, state);
    frame.draw(writer, &buffer)
}

fn draw_shell_to_with_workspace<W: Write>(
    writer: &mut W,
    frame: &mut FrameRenderer,
    area: Rect,
    state: &AppState,
    workspace: &WorkspaceFormSnapshot,
) -> io::Result<()> {
    let buffer = render_shell_buffer_with_workspace(area, state, workspace);
    frame.draw(writer, &buffer)
}

#[cfg(test)]
fn buffer_row_text(buffer: &Buffer, area: Rect, row: u16) -> String {
    let mut line = String::new();
    let mut column = 0;
    while column < area.width {
        let symbol = buffer[(column, row)].symbol();
        line.push_str(symbol);
        // Ratatui stores a wide grapheme in its leading cell and marks the
        // following cell as occupied. The terminal advances across both cells
        // when the grapheme is printed, so do not emit the continuation cell.
        column = column.saturating_add(symbol.cell_width().max(1));
    }
    line
}

fn render_shell_buffer(area: Rect, state: &AppState) -> Buffer {
    let mut buffer = Buffer::empty(area);
    crate::rendering::render_hybrid(&mut buffer, area, state, None, &[], None);
    buffer
}

fn render_shell_buffer_with_workspace(
    area: Rect,
    state: &AppState,
    workspace: &WorkspaceFormSnapshot,
) -> Buffer {
    let mut buffer = Buffer::empty(area);
    crate::rendering::render_hybrid(&mut buffer, area, state, Some(workspace), &[], None);
    buffer
}

#[cfg(test)]
fn buffer_text(buffer: &Buffer, area: Rect) -> String {
    (0..area.height)
        .map(|row| {
            (0..area.width)
                .map(|column| buffer[(column, row)].symbol())
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::{
        TerminalDriver, TerminalSession, buffer_row_text, buffer_text, frame,
        record_preferences_failure, render_shell_buffer, render_shell_buffer_with_workspace,
        run_shell_loop, run_shell_with_driver, run_shell_with_driver_and_workspace,
        run_with_driver, should_draw_cover_overlay, update_terminal_focus,
    };
    use crate::input::is_shutdown_request;
    use crate::screens::{ImportScreen, WorkspaceForm, WorkspaceFormSnapshot};
    use crate::state::AppState;
    use crate::ui_prefs::UiPreferences;
    use crate::{
        BookWorkspace, DiagnosticComponent, DiagnosticEvent, DiagnosticSeverity, DiagnosticStore,
        TuiErrorKind, VolumeCommands, WorkspaceCommands,
    };
    use crossterm::event::{
        Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent,
        MouseEventKind,
    };
    use nt_application::workspace::{WorkspaceError, WorkspaceMetadata};
    use ratatui::buffer::{Buffer, CellWidth};
    use ratatui::layout::Rect;
    use ratatui::widgets::{Paragraph, Widget};
    use std::cell::RefCell;
    use std::collections::{HashSet, VecDeque};
    use std::io;
    use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
    use std::path::Path;
    use std::rc::Rc;
    use std::sync::Arc;
    use std::sync::Mutex;
    use std::time::Duration;

    #[test]
    fn focus_loss_preserves_cover_and_focus_gain_keeps_it() {
        let mut focused = true;
        assert!(should_draw_cover_overlay(focused, true));
        assert!(update_terminal_focus(&mut focused, &Event::FocusLost));
        assert!(should_draw_cover_overlay(focused, true));
        assert!(!update_terminal_focus(&mut focused, &Event::Resize(80, 24)));
        assert!(!focused);
        assert!(update_terminal_focus(&mut focused, &Event::FocusGained));
        assert!(should_draw_cover_overlay(focused, true));
        assert!(!should_draw_cover_overlay(focused, false));
    }

    #[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
    enum Operation {
        EnableRaw,
        EnterAlternate,
        HideCursor,
        ShowCursor,
        LeaveAlternate,
        DisableRaw,
        Draw,
        Read,
    }

    struct FakeTerminal {
        calls: Rc<RefCell<Vec<Operation>>>,
        output: Rc<RefCell<Vec<u8>>>,
        frames: Rc<RefCell<Vec<String>>>,
        area: Rect,
        failures: HashSet<Operation>,
        panics: HashSet<Operation>,
        error_payload_panics: HashSet<Operation>,
        events: VecDeque<Option<Event>>,
        area_changes_after_reads: VecDeque<Option<Rect>>,
        render_workspace: bool,
    }

    impl FakeTerminal {
        fn new() -> Self {
            Self {
                calls: Rc::new(RefCell::new(Vec::new())),
                output: Rc::new(RefCell::new(Vec::new())),
                frames: Rc::new(RefCell::new(Vec::new())),
                area: Rect::new(0, 0, 80, 24),
                failures: HashSet::new(),
                panics: HashSet::new(),
                error_payload_panics: HashSet::new(),
                events: VecDeque::from([Some(key(KeyCode::Char('c'), KeyModifiers::CONTROL))]),
                area_changes_after_reads: VecDeque::new(),
                render_workspace: false,
            }
        }

        fn with_workspace_rendering(mut self) -> Self {
            self.render_workspace = true;
            self
        }

        fn failing(mut self, operation: Operation) -> Self {
            self.failures.insert(operation);
            self
        }

        fn panicking(mut self, operation: Operation) -> Self {
            self.panics.insert(operation);
            self
        }

        fn error_payload_panics_when_dropped(mut self, operation: Operation) -> Self {
            self.error_payload_panics.insert(operation);
            self
        }

        fn with_events(mut self, events: impl IntoIterator<Item = Event>) -> Self {
            self.events = events.into_iter().map(Some).collect();
            self
        }

        fn with_reads(mut self, reads: impl IntoIterator<Item = Option<Event>>) -> Self {
            self.events = reads.into_iter().collect();
            self
        }

        fn with_size(mut self, width: u16, height: u16) -> Self {
            self.area = Rect::new(0, 0, width, height);
            self
        }

        fn with_area_changes_after_reads(
            mut self,
            areas: impl IntoIterator<Item = Option<Rect>>,
        ) -> Self {
            self.area_changes_after_reads = areas.into_iter().collect();
            self
        }

        fn perform(&mut self, operation: Operation) -> io::Result<()> {
            self.calls.borrow_mut().push(operation);
            if self.panics.contains(&operation) {
                panic!("synthetic terminal panic");
            }
            if self.error_payload_panics.contains(&operation) {
                return Err(io::Error::other(PanickingIoError));
            }
            if self.failures.contains(&operation) {
                Err(io::Error::other("synthetic terminal fault"))
            } else {
                Ok(())
            }
        }

        fn next_read(&mut self) -> Option<Event> {
            let event = self
                .events
                .pop_front()
                .unwrap_or_else(|| Some(key(KeyCode::Char('c'), KeyModifiers::CONTROL)));
            if let Some(area) = self.area_changes_after_reads.pop_front().flatten() {
                self.area = area;
            }
            match event {
                Some(Event::Resize(width, height)) => {
                    self.area = Rect::new(0, 0, width, height);
                    Some(Event::Resize(width, height))
                }
                event => event,
            }
        }
    }

    impl TerminalDriver for FakeTerminal {
        fn terminal_area(&self) -> io::Result<Rect> {
            Ok(self.area)
        }

        fn enable_raw_mode(&mut self) -> io::Result<()> {
            self.perform(Operation::EnableRaw)
        }
        fn enter_alternate_screen(&mut self) -> io::Result<()> {
            self.perform(Operation::EnterAlternate)
        }
        fn hide_cursor(&mut self) -> io::Result<()> {
            self.perform(Operation::HideCursor)
        }
        fn show_cursor(&mut self) -> io::Result<()> {
            self.perform(Operation::ShowCursor)
        }
        fn leave_alternate_screen(&mut self) -> io::Result<()> {
            self.perform(Operation::LeaveAlternate)
        }
        fn disable_raw_mode(&mut self) -> io::Result<()> {
            self.perform(Operation::DisableRaw)
        }
        fn draw_shell(&mut self, area: Rect, state: &AppState) -> io::Result<()> {
            self.perform(Operation::Draw)?;
            let buffer = render_shell_buffer(area, state);
            let frame = buffer_text(&buffer, area);
            self.frames.borrow_mut().push(frame.clone());
            self.output.borrow_mut().extend_from_slice(frame.as_bytes());
            Ok(())
        }
        fn draw_shell_with_workspace(
            &mut self,
            area: Rect,
            state: &AppState,
            workspace: &crate::screens::WorkspaceFormSnapshot,
        ) -> io::Result<()> {
            if !self.render_workspace {
                return self.draw_shell(area, state);
            }
            self.perform(Operation::Draw)?;
            let buffer = render_shell_buffer_with_workspace(area, state, workspace);
            let frame = buffer_text(&buffer, area);
            self.frames.borrow_mut().push(frame.clone());
            self.output.borrow_mut().extend_from_slice(frame.as_bytes());
            Ok(())
        }
        fn draw_shell_with_volumes(
            &mut self,
            area: Rect,
            state: &AppState,
            workspace: &crate::screens::WorkspaceFormSnapshot,
            volumes: &str,
        ) -> io::Result<()> {
            if !self.render_workspace {
                return self.draw_shell(area, state);
            }
            self.perform(Operation::Draw)?;
            let mut buffer = ratatui::buffer::Buffer::empty(area);
            crate::rendering::render_with_volumes(&mut buffer, area, state, workspace, volumes);
            let frame = buffer_text(&buffer, area);
            self.frames.borrow_mut().push(frame.clone());
            self.output.borrow_mut().extend_from_slice(frame.as_bytes());
            Ok(())
        }
        fn draw_shell_with_input(
            &mut self,
            area: Rect,
            state: &AppState,
            workspace: &crate::screens::WorkspaceFormSnapshot,
            volumes: &str,
            form: Option<&crate::rendering::input_form::InputForm>,
        ) -> io::Result<()> {
            if !self.render_workspace {
                return self.draw_shell_with_volumes(area, state, workspace, volumes);
            }
            self.perform(Operation::Draw)?;
            let mut buffer = ratatui::buffer::Buffer::empty(area);
            crate::rendering::render_with_volumes(&mut buffer, area, state, workspace, volumes);
            if let Some(form) = form {
                crate::rendering::input_form::render(&mut buffer, area, state, form);
            }
            let frame = buffer_text(&buffer, area);
            self.frames.borrow_mut().push(frame.clone());
            self.output.borrow_mut().extend_from_slice(frame.as_bytes());
            Ok(())
        }
        fn draw_shell_browser_with_sixel(
            &mut self,
            area: Rect,
            state: &AppState,
            workspace: &crate::screens::WorkspaceFormSnapshot,
            recent: &[std::path::PathBuf],
            frame: &crate::book_browser::BrowserFrame,
            _sixel: Option<frame::SixelOverlay<'_>>,
        ) -> io::Result<()> {
            if !self.render_workspace {
                return self.draw_shell_with_workspace(area, state, workspace);
            }
            self.perform(Operation::Draw)?;
            let mut buffer = ratatui::buffer::Buffer::empty(area);
            let shell = crate::rendering::shell_areas(area, state, workspace.has_workspace());
            let sidebar_full = shell.sidebar.width >= 24;
            crate::rendering::render_hybrid_with_main(
                &mut buffer,
                area,
                state,
                Some(workspace),
                recent,
                |buf, main_area, tokens, symbols, no_color| {
                    frame.render_in_shell(
                        buf,
                        main_area,
                        state,
                        tokens,
                        symbols,
                        no_color,
                        sidebar_full,
                    );
                },
            );
            let text = buffer_text(&buffer, area);
            self.frames.borrow_mut().push(text.clone());
            self.output.borrow_mut().extend_from_slice(text.as_bytes());
            Ok(())
        }
        fn draw_shell_import_epub(
            &mut self,
            area: Rect,
            state: &AppState,
            workspace: &crate::screens::WorkspaceFormSnapshot,
            recent: &[std::path::PathBuf],
            imports: &ImportScreen,
        ) -> io::Result<()> {
            if !self.render_workspace {
                return self.draw_shell_with_workspace(area, state, workspace);
            }
            self.perform(Operation::Draw)?;
            let mut buffer = ratatui::buffer::Buffer::empty(area);
            crate::rendering::render_hybrid_with_main(
                &mut buffer,
                area,
                state,
                Some(workspace),
                recent,
                |buf, main_area, tokens, symbols, no_color| {
                    imports.render_import_epub_in_shell(buf, main_area, tokens, symbols, no_color);
                },
            );
            let text = buffer_text(&buffer, area);
            self.frames.borrow_mut().push(text.clone());
            self.output.borrow_mut().extend_from_slice(text.as_bytes());
            Ok(())
        }
        fn read_event(&mut self) -> io::Result<Event> {
            loop {
                self.perform(Operation::Read)?;
                if let Some(event) = self.next_read() {
                    return Ok(event);
                }
            }
        }

        fn poll_event(&mut self, _timeout: Duration) -> io::Result<Option<Event>> {
            self.perform(Operation::Read)?;
            Ok(self.next_read())
        }
    }

    #[derive(Debug)]
    struct PanickingIoError;

    impl std::fmt::Display for PanickingIoError {
        fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            formatter.write_str("synthetic I/O error")
        }
    }

    impl std::error::Error for PanickingIoError {}

    impl Drop for PanickingIoError {
        fn drop(&mut self) {
            std::panic::panic_any("synthetic I/O error payload destructor panic");
        }
    }

    fn key(code: KeyCode, modifiers: KeyModifiers) -> Event {
        Event::Key(KeyEvent::new_with_kind(
            code,
            modifiers,
            KeyEventKind::Press,
        ))
    }

    fn repeated_key(code: KeyCode, modifiers: KeyModifiers) -> Event {
        Event::Key(KeyEvent::new_with_kind(
            code,
            modifiers,
            KeyEventKind::Repeat,
        ))
    }

    #[test]
    fn successful_shutdown_restores_terminal_in_reverse_order() {
        let fake =
            FakeTerminal::new().with_events([key(KeyCode::Char('c'), KeyModifiers::CONTROL)]);
        let calls = fake.calls.clone();
        assert!(run_shell_with_driver(fake).is_ok());
        assert_eq!(
            *calls.borrow(),
            vec![
                Operation::EnableRaw,
                Operation::EnterAlternate,
                Operation::HideCursor,
                Operation::Draw,
                Operation::Read,
                Operation::ShowCursor,
                Operation::LeaveAlternate,
                Operation::DisableRaw,
            ]
        );
    }

    #[test]
    fn timeout_redraws_viewport_only_resize_and_preserves_help() {
        let fake = FakeTerminal::new()
            .with_reads([
                Some(key(KeyCode::F(1), KeyModifiers::NONE)),
                None,
                None,
                Some(key(KeyCode::Char('c'), KeyModifiers::CONTROL)),
            ])
            .with_area_changes_after_reads([
                None,
                Some(Rect::new(0, 0, 79, 22)),
                Some(Rect::new(0, 0, 80, 24)),
                None,
            ]);
        let frames = fake.frames.clone();
        let calls = fake.calls.clone();

        assert!(run_shell_with_driver(fake).is_ok());

        let frames = frames.borrow();
        assert_eq!(frames.len(), 4);
        assert!(frames[1].contains("Trợ giúp · Chào mừng"));
        assert!(frames[2].contains("79×22 quá nhỏ"));
        assert!(!frames[2].contains("Enter: Thoát"));
        assert!(frames[3].contains("Trợ giúp · Chào mừng"));
        assert_eq!(frames[3], frames[1]);
        assert_eq!(
            calls
                .borrow()
                .iter()
                .filter(|call| **call == Operation::Read)
                .count(),
            4
        );
    }

    #[test]
    fn unchanged_timeouts_do_not_redraw_the_shell() {
        let fake = FakeTerminal::new().with_reads([
            None,
            None,
            None,
            Some(key(KeyCode::Char('c'), KeyModifiers::CONTROL)),
        ]);
        let frames = fake.frames.clone();

        assert!(run_shell_with_driver(fake).is_ok());

        assert_eq!(frames.borrow().len(), 1);
    }

    #[test]
    fn default_shell_output_does_not_include_terminal_cleanup_commands() {
        let fake = FakeTerminal::new();
        let calls = fake.calls.clone();
        let output = fake.output.clone();
        let result = run_with_driver(fake, |driver| {
            let area = driver.terminal_area().map_err(|_| TuiErrorKind::Render)?;
            driver
                .draw_shell(area, &AppState::default())
                .map_err(|_| TuiErrorKind::Render)?;
            let event = driver.read_event().map_err(|_| TuiErrorKind::EventRead)?;
            assert!(is_shutdown_request(&event));
            Ok(())
        });

        assert!(result.is_ok());
        assert_eq!(
            *calls.borrow(),
            vec![
                Operation::EnableRaw,
                Operation::EnterAlternate,
                Operation::HideCursor,
                Operation::Draw,
                Operation::Read,
                Operation::ShowCursor,
                Operation::LeaveAlternate,
                Operation::DisableRaw,
            ]
        );
        let rendered = String::from_utf8(output.borrow().clone()).expect("renderer emits UTF-8");
        assert!(rendered.contains("Tạo workspace mới"));
        assert!(rendered.contains("Mở workspace"));
        assert!(!rendered.contains("\u{1b}[?25h"));
    }

    #[test]
    fn preference_failures_record_only_a_safe_configuration_event() {
        let diagnostics = DiagnosticStore::default();
        record_preferences_failure(&diagnostics, true);
        record_preferences_failure(&diagnostics, false);

        let snapshot = diagnostics.snapshot();
        assert_eq!(snapshot.records.len(), 1);
        assert_eq!(snapshot.records[0].severity, DiagnosticSeverity::Warn);
        assert_eq!(snapshot.records[0].component, DiagnosticComponent::Tui);
        assert_eq!(
            snapshot.records[0].event,
            DiagnosticEvent::ConfigurationFailed
        );
    }

    struct RenderWorkspaceCommands;

    impl WorkspaceCommands for RenderWorkspaceCommands {
        fn create_workspace(&self, _path: &Path) -> Result<WorkspaceMetadata, WorkspaceError> {
            Err(WorkspaceError::StorageFailure)
        }

        fn open_workspace(&self, _path: &Path) -> Result<WorkspaceMetadata, WorkspaceError> {
            Err(WorkspaceError::NotFound)
        }
    }

    #[test]
    fn workspace_form_is_visible_at_the_minimum_supported_terminal_size() {
        let area = Rect::new(0, 0, 80, 24);
        let workspace = WorkspaceForm::new(Some(Arc::new(RenderWorkspaceCommands))).snapshot();
        let mut state = AppState::default();
        state.navigate_to(crate::navigation::Screen::WorkspaceForm);
        let buffer = render_shell_buffer_with_workspace(area, &state, &workspace);
        let rendered = buffer_text(&buffer, area);

        assert!(rendered.contains("Chưa mở workspace"));
        assert!(rendered.contains("[Tạo workspace]"));
        assert!(rendered.contains("[Mở workspace]"));
    }
    #[test]
    fn buffer_renderer_never_emits_a_cursor_restore_command() {
        let area = Rect::new(0, 0, 80, 24);
        let buffer = render_shell_buffer(area, &AppState::default());
        let rendered = buffer_text(&buffer, area);

        assert!(rendered.contains("Tạo workspace mới"));
        assert!(!rendered.contains("\u{1b}[?25h"));
    }

    #[test]
    fn production_row_writer_counts_wide_glyphs_and_keeps_source_spaces() {
        let area = Rect::new(0, 0, 80, 1);
        let source = "日本語  a\u{0301} Tiếng Việt";
        let mut buffer = ratatui::buffer::Buffer::empty(area);
        Paragraph::new(source).render(area, &mut buffer);

        let row = buffer_row_text(&buffer, area, 0);

        assert!(row.starts_with(source));
        assert_eq!(row.cell_width(), area.width);
    }

    #[test]
    fn welcome_tab_is_not_exit_and_ctrl_c_uses_the_lifecycle_cleanup() {
        let fake = FakeTerminal::new().with_events([
            key(KeyCode::Tab, KeyModifiers::NONE),
            repeated_key(KeyCode::Enter, KeyModifiers::NONE),
            key(KeyCode::Enter, KeyModifiers::NONE),
            key(KeyCode::Char('c'), KeyModifiers::CONTROL),
        ]);
        let frames = fake.frames.clone();
        let calls = fake.calls.clone();

        let result = run_shell_with_driver(fake);

        assert!(result.is_ok());
        assert_eq!(frames.borrow().len(), 4);
        assert!(frames.borrow()[0].contains("Tạo workspace mới"));
        assert!(frames.borrow()[3].contains("Workspace service is not available"));
        assert_eq!(
            calls
                .borrow()
                .iter()
                .filter(|call| **call == Operation::Read)
                .count(),
            4
        );
        assert_eq!(
            calls
                .borrow()
                .iter()
                .filter(|call| **call == Operation::Draw)
                .count(),
            4
        );
    }

    #[test]
    fn contextual_help_owns_the_welcome_view_and_escape_restores_it() {
        let fake = FakeTerminal::new().with_events([
            key(KeyCode::F(1), KeyModifiers::NONE),
            key(KeyCode::Tab, KeyModifiers::NONE),
            key(KeyCode::Enter, KeyModifiers::NONE),
            key(KeyCode::Esc, KeyModifiers::NONE),
            key(KeyCode::Char('c'), KeyModifiers::CONTROL),
        ]);
        let frames = fake.frames.clone();

        assert!(run_shell_with_driver(fake).is_ok());

        let frames = frames.borrow();
        assert_eq!(frames.len(), 5);
        assert!(frames[0].contains("Tạo workspace mới"));
        assert!(frames[1].contains("Trợ giúp · Chào mừng"));
        assert!(frames[1].contains("F3 / Alt+C"));
        assert!(frames[1].contains("F2"));
        assert!(frames[2].contains("Trợ giúp · Chào mừng"));
        assert!(frames[2].contains("Tab / Shift+Tab"));
        assert!(frames[3].contains("Trợ giúp · Chào mừng"));
        assert!(!frames[4].contains("Trợ giúp · Chào mừng"));
        assert!(frames[4].contains("Tạo workspace mới"));
    }

    #[test]
    fn welcome_keyboard_skips_unavailable_continue_and_down_selects_open() {
        let events = [
            key(KeyCode::Enter, KeyModifiers::NONE),
            key(KeyCode::Esc, KeyModifiers::NONE),
            key(KeyCode::Down, KeyModifiers::NONE),
            key(KeyCode::Enter, KeyModifiers::NONE),
            key(KeyCode::Esc, KeyModifiers::NONE),
            key(KeyCode::Char('c'), KeyModifiers::CONTROL),
        ];
        let fake = FakeTerminal::new()
            .with_workspace_rendering()
            .with_size(120, 24)
            .with_events(events);
        let frames = fake.frames.clone();
        let commands = Arc::new(HybridMockWorkspace {
            picker_result: Mutex::new(None),
            fail_bad: false,
        });
        assert!(run_shell_with_driver_and_workspace(fake, Some(commands), None, None).is_ok());
        let frames = frames.borrow();
        assert!(frames[1].contains("Tên bộ truyện"));
        assert!(frames[4].contains("Chọn workspace"));
    }
    #[test]
    fn responsive_resize_adapts_shell_and_palette_excludes_terminal_presets() {
        assert!(crate::palette::filter_commands("80 x 24", false).is_empty());
        assert!(crate::palette::filter_commands("Toàn màn hình", false).is_empty());
        assert!(crate::palette::filter_commands("Theo cửa sổ", false).is_empty());

        let fake = FakeTerminal::new().with_size(160, 45).with_events([
            Event::Resize(100, 30),
            Event::Resize(80, 24),
            Event::Resize(72, 20),
            Event::Resize(120, 40),
            key(KeyCode::Char('c'), KeyModifiers::CONTROL),
        ]);
        let frames = fake.frames.clone();
        assert!(run_shell_with_driver(fake).is_ok());
        let frames = frames.borrow();
        assert!(frames[0].contains("Novel Translate"));
        assert!(!frames[0].contains("160×45 ▾"));
        assert!(!frames[0].contains("Alt+Enter"));
        assert!(frames[3].contains("72×20 quá nhỏ"));
        assert!(frames[4].contains("Novel Translate"));
        assert!(!frames[4].contains("72×20 quá nhỏ"));
    }
    #[test]
    fn integrated_v04_tour_preserves_settings_overlay_future_routes_and_terminal_cleanup() {
        let events = [
            key(KeyCode::F(10), KeyModifiers::NONE),
            key(KeyCode::Down, KeyModifiers::NONE),
            key(KeyCode::Right, KeyModifiers::NONE),
            key(KeyCode::F(3), KeyModifiers::NONE),
            key(KeyCode::F(1), KeyModifiers::NONE),
            key(KeyCode::Tab, KeyModifiers::NONE),
            key(KeyCode::Enter, KeyModifiers::NONE),
            key(KeyCode::Esc, KeyModifiers::NONE),
            key(KeyCode::Char('t'), KeyModifiers::CONTROL),
            key(KeyCode::F(1), KeyModifiers::NONE),
            key(KeyCode::Esc, KeyModifiers::NONE),
            key(KeyCode::Char('d'), KeyModifiers::CONTROL),
            Event::Resize(120, 24),
            Event::Resize(79, 24),
            Event::Resize(80, 24),
            key(KeyCode::Char('c'), KeyModifiers::CONTROL),
        ];
        let event_count = events.len();

        let fake = FakeTerminal::new().with_events(events);
        let frames = fake.frames.clone();
        let calls = fake.calls.clone();

        assert!(run_shell_with_driver(fake).is_ok());

        let frames = frames.borrow();
        assert_eq!(frames.len(), event_count);
        assert!(frames[1].contains("Starlight Library"));
        assert!(frames[1].contains("Giao diện"));
        assert!(frames[5].contains("Trợ giúp · Cài đặt"));
        assert!(frames[6].contains("Tab / Shift+Tab"));
        assert!(frames[7].contains("Trợ giúp · Cài đặt"));
        assert!(!frames[8].contains("Trợ giúp · Cài đặt"));
        assert!(frames[9].contains("Đang phát triển"));
        assert!(frames[9].contains("Phase 05"));
        assert!(frames[10].contains("Trợ giúp · Task Manager"));
        assert!(frames[12].contains("Chẩn đoán"));
        assert!(frames[14].contains("79×24 quá nhỏ"));
        assert!(frames[15].contains("Chẩn đoán"));

        let calls = calls.borrow();
        assert_eq!(
            &calls[calls.len() - 3..],
            &[
                Operation::ShowCursor,
                Operation::LeaveAlternate,
                Operation::DisableRaw,
            ]
        );
        for cleanup in [
            Operation::ShowCursor,
            Operation::LeaveAlternate,
            Operation::DisableRaw,
        ] {
            assert_eq!(calls.iter().filter(|call| **call == cleanup).count(), 1);
        }
    }

    #[test]
    fn resize_hides_controls_when_too_small_and_restores_help_and_focus() {
        let fake = FakeTerminal::new().with_size(80, 24).with_events([
            key(KeyCode::F(10), KeyModifiers::NONE),
            key(KeyCode::F(1), KeyModifiers::NONE),
            Event::Resize(79, 24),
            Event::Resize(120, 24),
            key(KeyCode::Tab, KeyModifiers::NONE),
            key(KeyCode::Esc, KeyModifiers::NONE),
            key(KeyCode::Char('c'), KeyModifiers::CONTROL),
        ]);
        let frames = fake.frames.clone();

        assert!(run_shell_with_driver(fake).is_ok());

        let frames = frames.borrow();
        assert_eq!(frames.len(), 7);
        assert!(frames[2].contains("Trợ giúp · Cài đặt"));
        assert!(frames[3].contains("79×24 quá nhỏ"));
        assert!(frames[4].contains("Trợ giúp · Cài đặt"));
        assert!(frames[4].contains("Tab / Shift+Tab"));
        assert!(frames[5].contains("Trợ giúp · Cài đặt"));
        assert!(!frames[6].contains("Trợ giúp · Cài đặt"));
        assert!(frames[6].contains("Giao diện"));
    }

    #[test]
    fn viewport_only_shrink_blocks_shell_input_and_draws_warning() {
        let fake = FakeTerminal::new()
            .with_events([
                key(KeyCode::F(10), KeyModifiers::NONE),
                key(KeyCode::F(1), KeyModifiers::NONE),
                key(KeyCode::Tab, KeyModifiers::NONE),
                key(KeyCode::Char('c'), KeyModifiers::CONTROL),
            ])
            .with_area_changes_after_reads([None, None, Some(Rect::new(0, 0, 79, 10)), None]);
        let frames = fake.frames.clone();
        let calls = fake.calls.clone();

        assert!(run_shell_with_driver(fake).is_ok());

        let frames = frames.borrow();
        assert_eq!(frames.len(), 4);
        assert!(frames[1].contains("Giao diện"));
        assert!(frames[2].contains("Trợ giúp · Cài đặt"));
        assert!(frames[3].contains("79×10 quá nhỏ"));
        assert_eq!(
            calls
                .borrow()
                .iter()
                .filter(|call| **call == Operation::Read)
                .count(),
            4
        );
    }

    #[test]
    fn viewport_only_growth_redraws_the_shell_before_dispatching_input() {
        let fake = FakeTerminal::new()
            .with_events([
                key(KeyCode::F(10), KeyModifiers::NONE),
                key(KeyCode::F(1), KeyModifiers::NONE),
                key(KeyCode::F(1), KeyModifiers::NONE),
                key(KeyCode::Char('c'), KeyModifiers::CONTROL),
            ])
            .with_area_changes_after_reads([
                None,
                Some(Rect::new(0, 0, 79, 10)),
                Some(Rect::new(0, 0, 80, 24)),
                None,
                None,
            ]);
        let frames = fake.frames.clone();
        let calls = fake.calls.clone();

        assert!(run_shell_with_driver(fake).is_ok());

        let frames = frames.borrow();
        assert_eq!(frames.len(), 4);
        assert!(frames[0].contains("Tạo workspace mới"));
        assert!(frames[1].contains("Giao diện"));
        assert!(frames[2].contains("79×10 quá nhỏ"));
        assert!(frames[3].contains("Giao diện"));
        assert_eq!(
            calls
                .borrow()
                .iter()
                .filter(|call| **call == Operation::Read)
                .count(),
            4
        );
    }

    #[test]
    fn setup_failures_attempt_cleanup_for_the_current_partial_step_and_previous_steps() {
        let cases = [
            (
                Operation::EnableRaw,
                vec![Operation::EnableRaw, Operation::DisableRaw],
            ),
            (
                Operation::EnterAlternate,
                vec![
                    Operation::EnableRaw,
                    Operation::EnterAlternate,
                    Operation::LeaveAlternate,
                    Operation::DisableRaw,
                ],
            ),
            (
                Operation::HideCursor,
                vec![
                    Operation::EnableRaw,
                    Operation::EnterAlternate,
                    Operation::HideCursor,
                    Operation::ShowCursor,
                    Operation::LeaveAlternate,
                    Operation::DisableRaw,
                ],
            ),
        ];

        for (failed_step, expected_calls) in cases {
            let fake = FakeTerminal::new().failing(failed_step);
            let calls = fake.calls.clone();
            let mut session = TerminalSession::new(fake);
            assert_eq!(session.setup(), Err(TuiErrorKind::TerminalSetup));
            assert_eq!(session.cleanup(), None);
            assert_eq!(*calls.borrow(), expected_calls);
        }
    }

    #[test]
    fn draw_and_read_failures_restore_all_acquired_resources() {
        for (failed_step, expected_kind, expected_prefix) in [
            (Operation::Draw, TuiErrorKind::Render, vec![Operation::Draw]),
            (
                Operation::Read,
                TuiErrorKind::EventRead,
                vec![Operation::Draw, Operation::Read],
            ),
        ] {
            let fake = FakeTerminal::new().failing(failed_step);
            let calls = fake.calls.clone();
            let result = run_with_driver(fake, |driver| {
                let area = driver.terminal_area().map_err(|_| TuiErrorKind::Render)?;
                driver
                    .draw_shell(area, &AppState::default())
                    .map_err(|_| TuiErrorKind::Render)?;
                driver.read_event().map_err(|_| TuiErrorKind::EventRead)?;
                Ok(())
            });
            let error = result.expect_err("fault must return an operational error");
            assert_eq!(error.kind(), expected_kind);
            assert_eq!(error.cleanup_kind(), None);

            let expected = [
                vec![
                    Operation::EnableRaw,
                    Operation::EnterAlternate,
                    Operation::HideCursor,
                ],
                expected_prefix,
                vec![
                    Operation::ShowCursor,
                    Operation::LeaveAlternate,
                    Operation::DisableRaw,
                ],
            ]
            .concat();
            assert_eq!(*calls.borrow(), expected);
        }
    }

    #[test]
    fn cleanup_continues_after_each_cleanup_step_fails_and_preserves_primary() {
        for failed_cleanup in [
            Operation::ShowCursor,
            Operation::LeaveAlternate,
            Operation::DisableRaw,
        ] {
            let fake = FakeTerminal::new().failing(failed_cleanup);
            let calls = fake.calls.clone();
            let result = run_with_driver(fake, |driver| {
                let area = driver.terminal_area().map_err(|_| TuiErrorKind::Render)?;
                driver
                    .draw_shell(area, &AppState::default())
                    .map_err(|_| TuiErrorKind::Render)?;
                Err(TuiErrorKind::Render)
            });
            let error = result.expect_err("cleanup failure must not report success");
            assert_eq!(error.kind(), TuiErrorKind::Render);
            assert_eq!(error.cleanup_kind(), Some(TuiErrorKind::TerminalCleanup));
            assert_eq!(
                *calls.borrow(),
                vec![
                    Operation::EnableRaw,
                    Operation::EnterAlternate,
                    Operation::HideCursor,
                    Operation::Draw,
                    Operation::ShowCursor,
                    Operation::LeaveAlternate,
                    Operation::DisableRaw,
                ]
            );
        }
    }

    #[test]
    fn cleanup_panics_continue_and_keep_the_original_failure_primary() {
        for panicking_cleanup in [
            Operation::ShowCursor,
            Operation::LeaveAlternate,
            Operation::DisableRaw,
        ] {
            let fake = FakeTerminal::new()
                .failing(Operation::Read)
                .panicking(panicking_cleanup);
            let calls = fake.calls.clone();
            let result = with_suppressed_panic_hook(|| {
                run_with_driver(fake, |driver| {
                    driver.read_event().map_err(|_| TuiErrorKind::EventRead)?;
                    Ok(())
                })
            });
            let error = result.expect_err("cleanup panic must not erase the primary error");

            assert_eq!(error.kind(), TuiErrorKind::EventRead);
            assert_eq!(error.cleanup_kind(), Some(TuiErrorKind::TerminalCleanup));
            assert_eq!(
                *calls.borrow(),
                vec![
                    Operation::EnableRaw,
                    Operation::EnterAlternate,
                    Operation::HideCursor,
                    Operation::Read,
                    Operation::ShowCursor,
                    Operation::LeaveAlternate,
                    Operation::DisableRaw,
                ]
            );
        }
    }

    #[test]
    fn cleanup_panic_without_an_earlier_failure_still_returns_failure() {
        for panicking_cleanup in [
            Operation::ShowCursor,
            Operation::LeaveAlternate,
            Operation::DisableRaw,
        ] {
            let fake = FakeTerminal::new().panicking(panicking_cleanup);
            let calls = fake.calls.clone();
            let result = with_suppressed_panic_hook(|| run_with_driver(fake, |_driver| Ok(())));
            let error = result.expect_err("cleanup panic cannot report success");

            assert_eq!(error.kind(), TuiErrorKind::TerminalCleanup);
            assert_eq!(error.cleanup_kind(), None);
            assert_eq!(
                *calls.borrow(),
                vec![
                    Operation::EnableRaw,
                    Operation::EnterAlternate,
                    Operation::HideCursor,
                    Operation::ShowCursor,
                    Operation::LeaveAlternate,
                    Operation::DisableRaw,
                ]
            );
        }
    }

    #[test]
    fn cleanup_error_payload_panics_are_contained_for_each_step() {
        for panicking_cleanup in [
            Operation::ShowCursor,
            Operation::LeaveAlternate,
            Operation::DisableRaw,
        ] {
            let fake = FakeTerminal::new()
                .failing(Operation::Read)
                .error_payload_panics_when_dropped(panicking_cleanup);
            let calls = fake.calls.clone();
            let result = with_suppressed_panic_hook(|| {
                run_with_driver(fake, |driver| {
                    driver.read_event().map_err(|_| TuiErrorKind::EventRead)?;
                    Ok(())
                })
            });
            let error = result.expect_err("I/O error payload panic cannot erase the failure");

            assert_eq!(error.kind(), TuiErrorKind::EventRead);
            assert_eq!(error.cleanup_kind(), Some(TuiErrorKind::TerminalCleanup));
            assert_eq!(
                *calls.borrow(),
                vec![
                    Operation::EnableRaw,
                    Operation::EnterAlternate,
                    Operation::HideCursor,
                    Operation::Read,
                    Operation::ShowCursor,
                    Operation::LeaveAlternate,
                    Operation::DisableRaw,
                ]
            );

            let fake = FakeTerminal::new().error_payload_panics_when_dropped(panicking_cleanup);
            let calls = fake.calls.clone();
            let result = with_suppressed_panic_hook(|| run_with_driver(fake, |_driver| Ok(())));
            let error = result.expect_err("cleanup-only I/O payload panic cannot report success");

            assert_eq!(error.kind(), TuiErrorKind::TerminalCleanup);
            assert_eq!(error.cleanup_kind(), None);
            assert_eq!(
                *calls.borrow(),
                vec![
                    Operation::EnableRaw,
                    Operation::EnterAlternate,
                    Operation::HideCursor,
                    Operation::ShowCursor,
                    Operation::LeaveAlternate,
                    Operation::DisableRaw,
                ]
            );
        }
    }

    struct PanickingDrop;

    impl Drop for PanickingDrop {
        fn drop(&mut self) {
            panic!("synthetic terminal payload destructor panic");
        }
    }

    #[test]
    fn panic_payload_destructor_is_contained_after_terminal_cleanup() {
        let fake = FakeTerminal::new();
        let calls = fake.calls.clone();
        let result = with_suppressed_panic_hook(|| {
            run_with_driver(fake, |_driver| {
                std::panic::panic_any(PanickingDrop);
            })
        });
        let error = result.expect_err("panic payload destructor must not escape");

        assert_eq!(error.kind(), TuiErrorKind::Panic);
        assert_eq!(error.cleanup_kind(), None);
        assert_eq!(
            *calls.borrow(),
            vec![
                Operation::EnableRaw,
                Operation::EnterAlternate,
                Operation::HideCursor,
                Operation::ShowCursor,
                Operation::LeaveAlternate,
                Operation::DisableRaw,
            ]
        );
    }

    #[test]
    fn cleanup_failure_without_an_earlier_error_still_returns_failure() {
        let fake = FakeTerminal::new().failing(Operation::ShowCursor);
        let calls = fake.calls.clone();
        let output = fake.output.clone();
        let result = run_with_driver(fake, |driver| {
            let area = driver.terminal_area().map_err(|_| TuiErrorKind::Render)?;
            driver
                .draw_shell(area, &AppState::default())
                .map_err(|_| TuiErrorKind::Render)?;
            Ok(())
        });
        let error = result.expect_err("cleanup failure cannot return success");

        assert_eq!(error.kind(), TuiErrorKind::TerminalCleanup);
        assert_eq!(error.cleanup_kind(), None);
        assert_eq!(
            *calls.borrow(),
            vec![
                Operation::EnableRaw,
                Operation::EnterAlternate,
                Operation::HideCursor,
                Operation::Draw,
                Operation::ShowCursor,
                Operation::LeaveAlternate,
                Operation::DisableRaw,
            ]
        );
        let rendered = String::from_utf8(output.borrow().clone()).expect("renderer emits UTF-8");
        assert!(!rendered.contains("Failed to show the cursor"));
        assert!(!rendered.contains("synthetic terminal fault"));
    }

    #[test]
    fn cleanup_is_idempotent_and_does_not_repeat_terminal_commands() {
        let mut session = TerminalSession::new(FakeTerminal::new().failing(Operation::ShowCursor));
        assert_eq!(session.setup(), Ok(()));
        let cleanup_result = session.cleanup();
        assert_eq!(cleanup_result, Some(TuiErrorKind::TerminalCleanup));
        let first_call_count = session.driver.calls.borrow().len();
        assert_eq!(session.cleanup(), cleanup_result);
        assert_eq!(session.driver.calls.borrow().len(), first_call_count);
    }

    #[test]
    fn panic_unwind_runs_cleanup_and_returns_only_the_panic_kind() {
        const SECRET_SENTINEL: &str = "P01_T12_FAKE_PANIC_SECRET_SENTINEL";
        let fake = FakeTerminal::new();
        let calls = fake.calls.clone();
        let output = fake.output.clone();
        let result = with_suppressed_panic_hook(|| {
            run_with_driver(fake, |driver| {
                let area = driver.terminal_area().map_err(|_| TuiErrorKind::Render)?;
                driver
                    .draw_shell(area, &AppState::default())
                    .map_err(|_| TuiErrorKind::Render)?;
                panic!("synthetic panic payload contains {SECRET_SENTINEL}");
            })
        });
        let error = result.expect_err("panic unwind must return failure");
        assert_eq!(error.kind(), TuiErrorKind::Panic);
        assert_eq!(error.cleanup_kind(), None);
        let safe_error = format!("{error:?} {error}");
        assert!(!safe_error.contains(SECRET_SENTINEL));
        let rendered = String::from_utf8(output.borrow().clone()).expect("renderer emits UTF-8");
        assert!(!rendered.contains(SECRET_SENTINEL));
        assert_eq!(
            *calls.borrow(),
            vec![
                Operation::EnableRaw,
                Operation::EnterAlternate,
                Operation::HideCursor,
                Operation::Draw,
                Operation::ShowCursor,
                Operation::LeaveAlternate,
                Operation::DisableRaw,
            ]
        );
    }

    #[test]
    fn shutdown_requests_are_only_press_events() {
        assert!(is_shutdown_request(&key(
            KeyCode::Char('c'),
            KeyModifiers::CONTROL
        )));
        assert!(!is_shutdown_request(&key(
            KeyCode::Char('q'),
            KeyModifiers::NONE
        )));
        assert!(!is_shutdown_request(&key(KeyCode::Esc, KeyModifiers::NONE)));
        assert!(!is_shutdown_request(&key(
            KeyCode::Char('x'),
            KeyModifiers::NONE
        )));

        let release = Event::Key(KeyEvent::new_with_kind(
            KeyCode::Char('c'),
            KeyModifiers::CONTROL,
            KeyEventKind::Release,
        ));
        assert!(!is_shutdown_request(&release));
    }

    fn with_suppressed_panic_hook<R>(operation: impl FnOnce() -> R) -> R {
        static HOOK_LOCK: Mutex<()> = Mutex::new(());
        let _guard = HOOK_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let previous_hook = std::panic::take_hook();
        std::panic::set_hook(Box::new(|_| {}));
        let outcome = catch_unwind(AssertUnwindSafe(operation));
        std::panic::set_hook(previous_hook);
        match outcome {
            Ok(value) => value,
            Err(payload) => resume_unwind(payload),
        }
    }

    fn mouse_click(column: u16, row: u16) -> Event {
        Event::Mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column,
            row,
            modifiers: KeyModifiers::NONE,
        })
    }

    fn mouse_wheel(column: u16, row: u16, down: bool) -> Event {
        Event::Mouse(MouseEvent {
            kind: if down {
                MouseEventKind::ScrollDown
            } else {
                MouseEventKind::ScrollUp
            },
            column,
            row,
            modifiers: KeyModifiers::NONE,
        })
    }

    #[test]
    fn tc24_clicking_a_visible_keybar_chip_routes_its_action() {
        let area = Rect::new(0, 0, 120, 40);
        let mut state = AppState::default();
        state.set_terminal_size(area.width, area.height);
        let keybar = crate::rendering::shell_areas(area, &state, false).keybar;
        let x = (keybar.x..keybar.right())
            .find(|x| {
                crate::rendering::keybar_hit(area, &state, *x, keybar.y)
                    == Some(crate::rendering::KeybarAction::Help)
            })
            .expect("visible Help chip has a hitbox");
        let fake = FakeTerminal::new()
            .with_size(area.width, area.height)
            .with_events([
                mouse_click(x, keybar.y),
                key(KeyCode::Esc, KeyModifiers::NONE),
                key(KeyCode::Char('c'), KeyModifiers::CONTROL),
            ]);
        let frames = fake.frames.clone();

        assert!(run_shell_with_driver(fake).is_ok());

        let frames = frames.borrow();
        assert!(frames[1].contains("Trợ giúp · Chào mừng"));
        assert!(!frames[2].contains("Trợ giúp · Chào mừng"));
    }

    #[test]
    fn tc24_undersized_terminal_blocks_workspace_actions_but_keeps_ctrl_c() {
        let fake = FakeTerminal::new().with_size(72, 20).with_events([
            key(KeyCode::Char('c'), KeyModifiers::NONE),
            key(KeyCode::Char('o'), KeyModifiers::NONE),
            key(KeyCode::Enter, KeyModifiers::NONE),
            mouse_click(40, 18),
            key(KeyCode::Char('c'), KeyModifiers::CONTROL),
        ]);
        let frames = fake.frames.clone();

        assert!(run_shell_with_driver(fake).is_ok());

        let frames = frames.borrow();
        assert_eq!(frames.len(), 5);
        assert!(frames.iter().all(|frame| frame.contains("72×20 quá nhỏ")));
        assert!(
            frames
                .iter()
                .all(|frame| !frame.contains("[Tab] Điều khiển"))
        );
    }

    #[test]
    fn tc24_resize_back_from_small_terminal_preserves_input_state_until_redrawn() {
        let fake = FakeTerminal::new().with_size(72, 20).with_events([
            key(KeyCode::Char('c'), KeyModifiers::NONE),
            Event::Resize(80, 24),
            key(KeyCode::Char('c'), KeyModifiers::NONE),
            key(KeyCode::Char('c'), KeyModifiers::CONTROL),
        ]);
        let frames = fake.frames.clone();

        assert!(run_shell_with_driver(fake).is_ok());

        let frames = frames.borrow();
        assert_eq!(frames.len(), 4);
        assert!(frames[0].contains("72×20 quá nhỏ"));
        assert!(frames[1].contains("72×20 quá nhỏ"));
        assert!(frames[2].contains("Tạo workspace mới"));
        assert!(frames[3].contains("Tab Điều khiển"));
    }

    #[test]
    fn tc22_shell_mouse_navigation_help_modal_and_size_guard_work_once_and_block_hidden() {
        let ws_commands = Arc::new(RenderWorkspaceCommands);
        let fake = FakeTerminal::new()
            .with_workspace_rendering()
            .with_size(120, 24)
            .with_events([
                // Welcome actions are centered in the main panel; the second row opens Create.
                mouse_click(50, 16),
                Event::Mouse(MouseEvent {
                    kind: MouseEventKind::Down(MouseButton::Right),
                    column: 50,
                    row: 16,
                    modifiers: KeyModifiers::NONE,
                }),
                Event::Mouse(MouseEvent {
                    kind: MouseEventKind::Up(MouseButton::Left),
                    column: 50,
                    row: 16,
                    modifiers: KeyModifiers::NONE,
                }),
                // An outside click leaves the active form alone.
                mouse_click(5, 10),
                key(KeyCode::F(1), KeyModifiers::NONE),
                // The top overlay absorbs mouse input outside its panel too.
                mouse_click(5, 10),
                key(KeyCode::Esc, KeyModifiers::NONE),
                Event::Resize(79, 24),
                mouse_click(50, 16),
                Event::Resize(120, 24),
                key(KeyCode::Char('c'), KeyModifiers::CONTROL),
            ]);
        let frames = fake.frames.clone();
        assert!(run_shell_with_driver_and_workspace(fake, Some(ws_commands), None, None).is_ok());

        let frames = frames.borrow();
        assert_eq!(frames.len(), 7);
        assert!(frames[0].contains("Tạo workspace mới"));
        assert!(frames[1].contains("[Chọn nơi lưu…]"));
        assert!(frames[1].contains("[Hủy]"));
        assert!(frames[2].contains("Trợ giúp · Workspace"));
        assert!(!frames[3].contains("Trợ giúp · Workspace"));
        assert!(frames[3].contains("[Hủy]"));
        assert!(frames[4].contains("79×24 quá nhỏ"));
        assert!(frames[5].contains("79×24 quá nhỏ"));
        assert!(frames[6].contains("[Hủy]"));
    }

    #[test]
    fn tc22b_welcome_wheel_does_not_trigger_actions_and_keyboard_stays_available() {
        let fake = FakeTerminal::new().with_size(80, 24).with_events([
            mouse_wheel(5, 0, true),
            mouse_wheel(10, 6, true),
            Event::FocusLost,
            Event::FocusGained,
            key(KeyCode::F(10), KeyModifiers::NONE),
            key(KeyCode::Char('c'), KeyModifiers::CONTROL),
        ]);
        let frames = fake.frames.clone();
        assert!(run_shell_with_driver(fake).is_ok());
        let frames = frames.borrow();
        assert_eq!(frames.len(), 4);
        assert!(frames[0].contains("Tạo workspace mới"));
        assert!(frames[1].contains("Tạo workspace mới"));
        assert!(frames[2].contains("Tạo workspace mới"));
        assert!(frames[3].contains("Giao diện"));
    }

    struct HybridTestDriver {
        area: Rect,
        events: VecDeque<Option<Event>>,
        frames: Rc<RefCell<Vec<String>>>,
    }

    impl HybridTestDriver {
        fn new(width: u16, height: u16, events: Vec<Option<Event>>) -> Self {
            Self {
                area: Rect::new(0, 0, width, height),
                events: events.into(),
                frames: Rc::new(RefCell::new(Vec::new())),
            }
        }
    }

    impl TerminalDriver for HybridTestDriver {
        fn terminal_area(&self) -> io::Result<Rect> {
            Ok(self.area)
        }
        fn enable_raw_mode(&mut self) -> io::Result<()> {
            Ok(())
        }
        fn enter_alternate_screen(&mut self) -> io::Result<()> {
            Ok(())
        }
        fn hide_cursor(&mut self) -> io::Result<()> {
            Ok(())
        }
        fn show_cursor(&mut self) -> io::Result<()> {
            Ok(())
        }
        fn leave_alternate_screen(&mut self) -> io::Result<()> {
            Ok(())
        }
        fn disable_raw_mode(&mut self) -> io::Result<()> {
            Ok(())
        }
        fn draw_shell(&mut self, area: Rect, state: &AppState) -> io::Result<()> {
            let mut buffer = Buffer::empty(area);
            crate::rendering::render_hybrid(&mut buffer, area, state, None, &[], None);
            self.frames.borrow_mut().push(buffer_text(&buffer, area));
            Ok(())
        }
        fn draw_shell_browser_with_sixel(
            &mut self,
            area: Rect,
            state: &AppState,
            workspace: &WorkspaceFormSnapshot,
            recent: &[std::path::PathBuf],
            frame: &crate::book_browser::BrowserFrame,
            _sixel: Option<frame::SixelOverlay<'_>>,
        ) -> io::Result<()> {
            let mut buffer = Buffer::empty(area);
            let shell = crate::rendering::shell_areas(area, state, workspace.has_workspace());
            let sidebar_full = shell.sidebar.width >= 24;
            crate::rendering::render_hybrid_with_main(
                &mut buffer,
                area,
                state,
                Some(workspace),
                recent,
                |buf, main_area, tokens, symbols, no_color| {
                    frame.render_in_shell(
                        buf,
                        main_area,
                        state,
                        tokens,
                        symbols,
                        no_color,
                        sidebar_full,
                    );
                },
            );
            self.frames.borrow_mut().push(buffer_text(&buffer, area));
            Ok(())
        }
        fn draw_shell_import_epub(
            &mut self,
            area: Rect,
            state: &AppState,
            workspace: &WorkspaceFormSnapshot,
            recent: &[std::path::PathBuf],
            imports: &ImportScreen,
        ) -> io::Result<()> {
            let mut buffer = Buffer::empty(area);
            crate::rendering::render_hybrid_with_main(
                &mut buffer,
                area,
                state,
                Some(workspace),
                recent,
                |buf, main_area, tokens, symbols, no_color| {
                    imports.render_import_epub_in_shell(buf, main_area, tokens, symbols, no_color);
                },
            );
            self.frames.borrow_mut().push(buffer_text(&buffer, area));
            Ok(())
        }
        fn draw_shell_browser_with_reports_and_sixel(
            &mut self,
            area: Rect,
            state: &AppState,
            workspace: &WorkspaceFormSnapshot,
            recent: &[std::path::PathBuf],
            frame: &crate::book_browser::BrowserFrame,
            reports: crate::rendering::ReportContext<'_>,
            _sixel: Option<frame::SixelOverlay<'_>>,
        ) -> io::Result<()> {
            let mut buffer = Buffer::empty(area);
            let shell = crate::rendering::shell_areas(area, state, workspace.has_workspace());
            let sidebar_full = shell.sidebar.width >= 24;
            crate::rendering::render_hybrid_with_main_and_reports(
                &mut buffer,
                area,
                state,
                Some(workspace),
                recent,
                reports,
                |buf, main_area, tokens, symbols, no_color| {
                    frame.render_in_shell(
                        buf,
                        main_area,
                        state,
                        tokens,
                        symbols,
                        no_color,
                        sidebar_full,
                    );
                },
            );
            self.frames.borrow_mut().push(buffer_text(&buffer, area));
            Ok(())
        }
        fn draw_shell_import_epub_with_reports(
            &mut self,
            area: Rect,
            state: &AppState,
            workspace: &WorkspaceFormSnapshot,
            recent: &[std::path::PathBuf],
            imports: &ImportScreen,
            reports: crate::rendering::ReportContext<'_>,
        ) -> io::Result<()> {
            let mut buffer = Buffer::empty(area);
            crate::rendering::render_hybrid_with_main_and_reports(
                &mut buffer,
                area,
                state,
                Some(workspace),
                recent,
                reports,
                |buf, main_area, tokens, symbols, no_color| {
                    imports.render_import_epub_in_shell(buf, main_area, tokens, symbols, no_color);
                },
            );
            self.frames.borrow_mut().push(buffer_text(&buffer, area));
            Ok(())
        }
        fn draw_hybrid_with_reports(
            &mut self,
            area: Rect,
            state: &AppState,
            workspace: &WorkspaceFormSnapshot,
            recent: &[std::path::PathBuf],
            body: Option<&str>,
            form: Option<&crate::rendering::input_form::InputForm>,
            reports: crate::rendering::ReportContext<'_>,
            _sixel: Option<frame::SixelOverlay<'_>>,
        ) -> io::Result<()> {
            let mut buffer = Buffer::empty(area);
            let shell = crate::rendering::render_hybrid_with_reports(
                &mut buffer,
                area,
                state,
                Some(workspace),
                recent,
                body,
                reports,
            );
            if let Some(form) = form {
                crate::rendering::input_form::render_in_panel(&mut buffer, shell.main, state, form);
            }
            self.frames.borrow_mut().push(buffer_text(&buffer, area));
            Ok(())
        }
        fn draw_hybrid_with_context(
            &mut self,
            area: Rect,
            state: &AppState,
            workspace: &WorkspaceFormSnapshot,
            recent: &[std::path::PathBuf],
            body: Option<&str>,
            form: Option<&crate::rendering::input_form::InputForm>,
            _sixel: Option<frame::SixelOverlay<'_>>,
        ) -> io::Result<()> {
            let mut buffer = Buffer::empty(area);
            let shell = crate::rendering::render_hybrid(
                &mut buffer,
                area,
                state,
                Some(workspace),
                recent,
                body,
            );
            if let Some(form) = form {
                crate::rendering::input_form::render_in_panel(&mut buffer, shell.main, state, form);
            }
            self.frames.borrow_mut().push(buffer_text(&buffer, area));
            Ok(())
        }
        fn read_event(&mut self) -> io::Result<Event> {
            Ok(key(KeyCode::Char('c'), KeyModifiers::CONTROL))
        }
        fn poll_event(&mut self, _timeout: Duration) -> io::Result<Option<Event>> {
            std::thread::sleep(Duration::from_millis(15));
            match self.events.pop_front() {
                Some(Some(Event::Resize(width, height))) => {
                    self.area = Rect::new(0, 0, width, height);
                    Ok(Some(Event::Resize(width, height)))
                }
                Some(event) => Ok(event),
                None => Ok(Some(key(KeyCode::Char('c'), KeyModifiers::CONTROL))),
            }
        }
    }

    struct HybridMockWorkspace {
        picker_result: Mutex<Option<std::path::PathBuf>>,
        fail_bad: bool,
    }

    impl WorkspaceCommands for HybridMockWorkspace {
        fn choose_workspace_folder(
            &self,
        ) -> Result<Option<std::path::PathBuf>, crate::FolderPickerError> {
            Ok(self.picker_result.lock().unwrap().clone())
        }
        fn create_workspace(&self, _path: &Path) -> Result<WorkspaceMetadata, WorkspaceError> {
            Err(WorkspaceError::StorageFailure)
        }
        fn open_workspace(&self, path: &Path) -> Result<WorkspaceMetadata, WorkspaceError> {
            if self.fail_bad && path.to_string_lossy().contains("bad") {
                return Err(WorkspaceError::LegacyGoWorkspace);
            }
            Err(WorkspaceError::NotFound)
        }
    }

    struct HybridMockVolumes {
        choose_calls: std::sync::atomic::AtomicUsize,
    }

    impl VolumeCommands for HybridMockVolumes {
        fn has_book_browser(&self) -> bool {
            true
        }
        fn choose_epub(
            &self,
        ) -> Result<Option<std::path::PathBuf>, crate::import_commands::BookError> {
            self.choose_calls
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(None)
        }
        fn import_epub(
            &self,
            _: &BookWorkspace,
            _: &Path,
        ) -> Result<crate::import_commands::BookChange, crate::import_commands::BookError> {
            Err(crate::import_commands::BookError::InvalidEdit)
        }
        fn catalog(
            &self,
            workspace: &BookWorkspace,
        ) -> Result<crate::import_commands::BookCatalog, crate::import_commands::BookError>
        {
            Ok(crate::import_commands::BookCatalog {
                generation: workspace.generation.clone(),
                volumes: vec![crate::import_commands::BookSummary {
                    id: nt_application::volume_import::VolumeId::parse(
                        "00000000000000000000000000000001",
                    )
                    .unwrap(),
                    title: "Tap 01".into(),
                }],
            })
        }
        fn outline(
            &self,
            workspace: &BookWorkspace,
            volume: &nt_application::volume_import::VolumeId,
        ) -> Result<Arc<crate::book_reading::BookOutline>, crate::import_commands::BookError>
        {
            use crate::book_reading::{
                BookEntry, BookEntryId, BookEntryKind, BookEvidenceStatus, BookImage, BookImageId,
                BookImageUses, BookOutline, BookReadContext,
            };
            let ctx = BookReadContext {
                workspace: workspace.clone(),
                volume: volume.clone(),
                version: crate::import_commands::BookVersion {
                    epub_sha256: [1; 32],
                    parser_version: "p".into(),
                    mapping_version: [2; 32],
                },
            };
            Ok(Arc::new(BookOutline {
                context: Some(ctx),
                entries: vec![BookEntry {
                    id: BookEntryId(0),
                    parent: None,
                    mapping_row: 0,
                    chapter: Some(1),
                    title: "Chuong 1".into(),
                    kind: BookEntryKind::Chapter,
                    role_status: BookEvidenceStatus::Confirmed,
                    boundary_status: BookEvidenceStatus::Confirmed,
                    evidence: String::new(),
                    source: None,
                    image_uses: BookImageUses::default(),
                    unit_count: 10,
                }],
                images: vec![BookImage {
                    id: BookImageId(0),
                    name: "cover.png".into(),
                    canonical_path: "images/cover.png".into(),
                    object_sha256: Some([3; 32]),
                    byte_len: Some(128),
                    source_relative_path: Some("images/cover.png".into()),
                    uses: vec![],
                    unassigned_reason: None,
                }],
                occurrences: vec![],
                main_chapters: 1,
                provisional_chapters: 0,
                issue_records: 0,
                issue_counts: vec![],
            }))
        }
        fn resolve_declared_cover(
            &self,
            ctx: &crate::book_reading::BookReadContext,
        ) -> Result<crate::import_commands::BookCoverResolution, crate::import_commands::BookError>
        {
            Ok(crate::import_commands::BookCoverResolution::Declared(
                Box::new(crate::import_commands::BookCoverDeclaration {
                    context: ctx.clone(),
                    image: crate::book_reading::BookImageId(0),
                    name: "cover.png".into(),
                    media_type: Some("image/png".into()),
                    byte_len: Some(128),
                    object_sha256: Some([3; 32]),
                }),
            ))
        }
        fn terminal_image_catalog(
            &self,
            ctx: &crate::book_reading::BookReadContext,
        ) -> Result<Option<Arc<crate::image_viewer::ImageCatalog>>, crate::import_commands::BookError>
        {
            Ok(Some(Arc::new(crate::image_viewer::ImageCatalog {
                context: ctx.clone(),
                cover: Some(crate::image_viewer::CatalogImageKey(0)),
                entries: vec![crate::image_viewer::ImageResource {
                    key: crate::image_viewer::CatalogImageKey(0),
                    image: Some(crate::book_reading::BookImageId(0)),
                    name: "cover.png".into(),
                    canonical_path: Some("images/cover.png".into()),
                    occurrences: vec![],
                    media_type: Some("image/png".into()),
                    byte_len: Some(128),
                    object_sha256: Some([3; 32]),
                    unavailable: None,
                }],
            })))
        }
        fn view(
            &self,
            _: &BookWorkspace,
            _: &nt_application::volume_import::VolumeId,
            _: crate::import_commands::BookPosition,
        ) -> Result<crate::import_commands::BookView, crate::import_commands::BookError> {
            Err(crate::import_commands::BookError::NotSaved)
        }
        fn preview(
            &self,
            _: &BookWorkspace,
            _: &nt_application::volume_import::VolumeId,
            _: &crate::import_commands::BookEdit,
        ) -> Result<String, crate::import_commands::BookError> {
            Err(crate::import_commands::BookError::InvalidEdit)
        }
        fn save(
            &self,
            _: &BookWorkspace,
            _: &nt_application::volume_import::VolumeId,
            _: &crate::import_commands::BookEdit,
        ) -> Result<crate::import_commands::BookChange, crate::import_commands::BookError> {
            Err(crate::import_commands::BookError::InvalidEdit)
        }
    }

    struct HybridMockImages {
        reveals: std::sync::atomic::AtomicUsize,
    }

    impl crate::image_actions::ImageCommands for HybridMockImages {
        fn execute(
            &self,
            request: &crate::image_actions::ImageRequest,
        ) -> Result<crate::image_actions::ImageOutcome, crate::image_actions::ImageActionError>
        {
            if request.action == crate::image_actions::ImageAction::Reveal {
                self.reveals
                    .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            }
            Ok(crate::image_actions::ImageOutcome::Opened)
        }
    }

    fn seed_open_workspace_loop(
        ws_commands: Arc<dyn WorkspaceCommands>,
        volumes: Option<Arc<dyn VolumeCommands>>,
        images: Option<Arc<dyn crate::image_actions::ImageCommands>>,
        screen: crate::navigation::Screen,
    ) -> (AppState, WorkspaceForm, ImportScreen) {
        use nt_application::volume_import::{GenerationId, SeriesId};

        let series = SeriesId::parse("00000000000000000000000000000001").unwrap();
        let generation = GenerationId::parse("g0").unwrap();
        let ws_path = std::path::PathBuf::from("D:/ws1");

        let mut state = AppState::default();
        state.set_terminal_size(120, 40);
        state.set_workspace_open(true);
        state.navigate_to(screen);

        let mut workspace_form = WorkspaceForm::new(Some(ws_commands));
        workspace_form.seed_opened(
            1,
            ws_path.clone(),
            crate::screens::OpenedWorkspace {
                series_id: series.clone(),
                schema_version: 5,
                current_generation: generation.clone(),
            },
        );

        let mut imports = ImportScreen::new(volumes).with_images(images);
        imports.open_workspace(
            1,
            BookWorkspace {
                path: ws_path,
                series,
                generation,
            },
        );
        (state, workspace_form, imports)
    }

    fn wait_imports_ready(imports: &mut ImportScreen) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        let mut ready_polls = 0usize;
        while std::time::Instant::now() < deadline {
            if imports.poll().0 {
                ready_polls += 1;
                if ready_polls >= 2 {
                    return;
                }
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!(
            "timed out waiting for mock Catalog + Outline reads (got {ready_polls} ready polls)"
        );
    }

    fn seed_loaded_workspace_loop(
        ws_commands: Arc<dyn WorkspaceCommands>,
        volumes: Option<Arc<dyn VolumeCommands>>,
        images: Option<Arc<dyn crate::image_actions::ImageCommands>>,
        screen: crate::navigation::Screen,
    ) -> (AppState, WorkspaceForm, ImportScreen) {
        let (state, workspace_form, mut imports) =
            seed_open_workspace_loop(ws_commands, volumes, images, screen);
        imports.set_screen(screen);
        wait_imports_ready(&mut imports);
        (state, workspace_form, imports)
    }

    #[test]
    fn tc24_b05_switching_workspace_via_picker_or_error_stays_on_workspace_form() {
        let ws_picker = Arc::new(HybridMockWorkspace {
            picker_result: Mutex::new(Some(std::path::PathBuf::from("D:/second-ws"))),
            fail_bad: false,
        });
        let (state, workspace_form, imports) =
            seed_open_workspace_loop(ws_picker, None, None, crate::navigation::Screen::Overview);
        let driver = HybridTestDriver::new(
            120,
            40,
            vec![
                Some(key(KeyCode::Char('o'), KeyModifiers::NONE)),
                Some(key(KeyCode::Enter, KeyModifiers::NONE)),
                None,
                None,
                Some(key(KeyCode::Char('c'), KeyModifiers::CONTROL)),
            ],
        );
        let frames = driver.frames.clone();
        assert!(
            run_shell_loop(
                driver,
                state,
                workspace_form,
                imports,
                UiPreferences::default(),
                DiagnosticStore::default(),
            )
            .is_ok()
        );
        let last = frames.borrow().last().unwrap().clone();
        assert!(last.contains("D:/second-ws"), "last frame:\n{last}");
        assert!(last.contains("[Mở]"), "last frame:\n{last}");

        let ws_error = Arc::new(HybridMockWorkspace {
            picker_result: Mutex::new(None),
            fail_bad: true,
        });
        let (state, workspace_form, imports) =
            seed_open_workspace_loop(ws_error, None, None, crate::navigation::Screen::Overview);
        let driver = HybridTestDriver::new(
            120,
            40,
            vec![
                Some(key(KeyCode::Char('o'), KeyModifiers::NONE)),
                Some(key(KeyCode::Tab, KeyModifiers::NONE)),
                Some(key(KeyCode::Char('b'), KeyModifiers::NONE)),
                Some(key(KeyCode::Char('a'), KeyModifiers::NONE)),
                Some(key(KeyCode::Char('d'), KeyModifiers::NONE)),
                Some(key(KeyCode::Tab, KeyModifiers::NONE)),
                Some(key(KeyCode::Enter, KeyModifiers::NONE)),
                None,
                None,
                Some(key(KeyCode::Char('c'), KeyModifiers::CONTROL)),
            ],
        );
        let frames = driver.frames.clone();
        assert!(
            run_shell_loop(
                driver,
                state,
                workspace_form,
                imports,
                UiPreferences::default(),
                DiagnosticStore::default(),
            )
            .is_ok()
        );
        let last = frames.borrow().last().unwrap().clone();
        assert!(last.contains("workspace Go cũ"), "last frame:\n{last}");
    }

    #[test]
    fn tc24_b13_book_browser_c_and_image_viewer_o_are_not_hijacked_by_workspace_shortcuts() {
        let ws = Arc::new(HybridMockWorkspace {
            picker_result: Mutex::new(None),
            fail_bad: false,
        });
        let vols = Arc::new(HybridMockVolumes {
            choose_calls: std::sync::atomic::AtomicUsize::new(0),
        });
        let imgs = Arc::new(HybridMockImages {
            reveals: std::sync::atomic::AtomicUsize::new(0),
        });
        let (state, workspace_form, imports) = seed_open_workspace_loop(
            ws,
            Some(vols),
            Some(imgs.clone()),
            crate::navigation::Screen::VolumesAndChapters,
        );
        let driver = HybridTestDriver::new(
            120,
            40,
            vec![
                None,
                None,
                Some(key(KeyCode::Char('c'), KeyModifiers::NONE)),
                Some(key(KeyCode::Char('a'), KeyModifiers::NONE)),
                Some(key(KeyCode::Enter, KeyModifiers::NONE)),
                Some(key(KeyCode::Char('o'), KeyModifiers::NONE)),
                None,
                None,
                Some(key(KeyCode::Char('c'), KeyModifiers::CONTROL)),
            ],
        );
        let frames = driver.frames.clone();
        assert!(
            run_shell_loop(
                driver,
                state,
                workspace_form,
                imports,
                UiPreferences::default(),
                DiagnosticStore::default(),
            )
            .is_ok()
        );
        assert_eq!(imgs.reveals.load(std::sync::atomic::Ordering::SeqCst), 1);
        let frames = frames.borrow();
        assert!(frames.iter().all(|frame| !frame.contains("Tạo workspace")));
        assert!(frames.iter().all(|frame| !frame.contains("Mở workspace")));
    }

    #[test]
    fn tc24_b14_book_browser_footer_clicks_are_not_hijacked_by_hybrid_keybar() {
        let ws = Arc::new(HybridMockWorkspace {
            picker_result: Mutex::new(None),
            fail_bad: false,
        });
        let vols = Arc::new(HybridMockVolumes {
            choose_calls: std::sync::atomic::AtomicUsize::new(0),
        });
        let (state, workspace_form, imports) = seed_open_workspace_loop(
            ws,
            Some(vols),
            None,
            crate::navigation::Screen::VolumesAndChapters,
        );
        let driver = HybridTestDriver::new(
            120,
            40,
            vec![
                None,
                None,
                None,
                None,
                Some(mouse_click(5, 39)),
                Some(mouse_click(28, 6)),
                None,
                Some(key(KeyCode::Char('c'), KeyModifiers::CONTROL)),
            ],
        );
        let frames = driver.frames.clone();
        assert!(
            run_shell_loop(
                driver,
                state,
                workspace_form,
                imports,
                UiPreferences::default(),
                DiagnosticStore::default(),
            )
            .is_ok()
        );
        let frames = frames.borrow();
        assert!(
            frames.iter().any(|frame| frame.contains("Thao tác khác")),
            "clicking y=39 Keybar F2 must invoke Thao tác khác under shell-hosted browser:\n{:?}",
            frames.last()
        );
        let last = frames.last().unwrap();
        assert!(
            last.contains("1:Thư viện")
                && !last.contains("› Tập và chương")
                && (last.contains("▾ Chương truyện") || last.contains("▸ Chương truyện")),
            "clicking [‹ Quay lại] in shell.main must leave Thao tác khác cleanly while keeping shell chrome:\n{last}"
        );
    }

    #[test]
    fn tc24_b15_import_epub_sidebar_enter_navigates_instead_of_opening_picker() {
        let ws = Arc::new(HybridMockWorkspace {
            picker_result: Mutex::new(None),
            fail_bad: false,
        });
        let vols = Arc::new(HybridMockVolumes {
            choose_calls: std::sync::atomic::AtomicUsize::new(0),
        });
        let (state, workspace_form, imports) = seed_open_workspace_loop(
            ws,
            Some(vols.clone()),
            None,
            crate::navigation::Screen::ImportEpub,
        );
        let driver = HybridTestDriver::new(
            120,
            40,
            vec![
                None,
                Some(key(KeyCode::Tab, KeyModifiers::NONE)),
                Some(key(KeyCode::Tab, KeyModifiers::NONE)),
                Some(key(KeyCode::Tab, KeyModifiers::NONE)),
                Some(key(KeyCode::Up, KeyModifiers::NONE)),
                Some(key(KeyCode::Enter, KeyModifiers::NONE)),
                None,
                Some(key(KeyCode::Char('c'), KeyModifiers::CONTROL)),
            ],
        );
        let frames = driver.frames.clone();
        assert!(
            run_shell_loop(
                driver,
                state,
                workspace_form,
                imports,
                UiPreferences::default(),
                DiagnosticStore::default(),
            )
            .is_ok()
        );
        assert_eq!(
            vols.choose_calls.load(std::sync::atomic::Ordering::SeqCst),
            0
        );
        let last = frames.borrow().last().unwrap().clone();
        assert!(last.contains("Tap 01"), "last frame:\n{last}");
    }

    #[test]
    fn tc24_leaving_book_browser_restores_shell_and_topbar_focus() {
        let ws = Arc::new(HybridMockWorkspace {
            picker_result: Mutex::new(None),
            fail_bad: false,
        });
        let vols = Arc::new(HybridMockVolumes {
            choose_calls: std::sync::atomic::AtomicUsize::new(0),
        });
        let (state, workspace_form, imports) = seed_open_workspace_loop(
            ws,
            Some(vols),
            None,
            crate::navigation::Screen::VolumesAndChapters,
        );
        let driver = HybridTestDriver::new(
            120,
            40,
            vec![
                None,
                None,
                Some(key(KeyCode::Esc, KeyModifiers::NONE)),
                None,
                Some(key(KeyCode::Char('c'), KeyModifiers::CONTROL)),
            ],
        );
        let frames = driver.frames.clone();
        assert!(
            run_shell_loop(
                driver,
                state,
                workspace_form,
                imports,
                UiPreferences::default(),
                DiagnosticStore::default(),
            )
            .is_ok()
        );
        let last = frames.borrow().last().unwrap().clone();
        assert!(
            last.contains("1:Thư viện") || last.contains("Thư viện"),
            "leaving BookBrowser must restore visible shell topbar/sidebar:\n{last}"
        );
    }

    #[test]
    fn tc24_b16_clicking_main_after_leaving_book_browser_redraws_immediately() {
        let ws = Arc::new(HybridMockWorkspace {
            picker_result: Mutex::new(None),
            fail_bad: false,
        });
        let vols = Arc::new(HybridMockVolumes {
            choose_calls: std::sync::atomic::AtomicUsize::new(0),
        });
        let (state, workspace_form, imports) = seed_open_workspace_loop(
            ws,
            Some(vols),
            None,
            crate::navigation::Screen::VolumesAndChapters,
        );
        let driver = HybridTestDriver::new(
            120,
            40,
            vec![
                None,
                None,
                Some(key(KeyCode::Esc, KeyModifiers::NONE)),
                Some(mouse_click(60, 15)),
                Some(key(KeyCode::F(2), KeyModifiers::NONE)),
                None,
                Some(key(KeyCode::Char('c'), KeyModifiers::CONTROL)),
            ],
        );
        let frames = driver.frames.clone();
        assert!(
            run_shell_loop(
                driver,
                state,
                workspace_form,
                imports,
                UiPreferences::default(),
                DiagnosticStore::default(),
            )
            .is_ok()
        );
        let frames = frames.borrow();
        assert!(
            frames.iter().all(|frame| frame.contains("1:Thư viện")),
            "shell-hosted BookBrowser must keep Hybrid Topbar visible before and after Esc/click"
        );
        let last = frames.last().unwrap();
        assert!(
            last.contains("Thao tác khác") && last.contains("1:Thư viện"),
            "clicking shell.main after Esc must focus Main immediately so F2 opens Thao tác khác inside shell:\n{last}"
        );
    }

    struct RichHeroVolumes {
        choose_calls: std::sync::atomic::AtomicUsize,
    }

    #[test]
    fn sidebar_click_reads_second_chapter_directly() {
        let ws = Arc::new(HybridMockWorkspace {
            picker_result: Mutex::new(None),
            fail_bad: false,
        });
        let vols = Arc::new(RichHeroVolumes {
            choose_calls: std::sync::atomic::AtomicUsize::new(0),
        });
        let (state, form, imports) =
            seed_loaded_workspace_loop(ws, Some(vols), None, crate::navigation::Screen::Overview);
        let driver = HybridTestDriver::new(
            120,
            40,
            vec![
                None,
                Some(mouse_click(9, 11)),
                None,
                None,
                None,
                None,
                Some(key(KeyCode::Char('c'), KeyModifiers::CONTROL)),
            ],
        );
        let frames = driver.frames.clone();
        assert!(
            run_shell_loop(
                driver,
                state,
                form,
                imports,
                UiPreferences::default(),
                DiagnosticStore::default()
            )
            .is_ok()
        );
        let frames = frames.borrow();
        let last = frames.last().unwrap();
        assert!(
            last.contains("Nguon so 2") && !last.contains("Đọc nguyên tác") && !last.contains("ℹ"),
            "{last}"
        );
    }
    impl VolumeCommands for RichHeroVolumes {
        fn read_content(
            &self,
            context: &crate::book_reading::BookReadContext,
            entry: crate::book_reading::BookEntryId,
            start: u64,
            _limit: usize,
        ) -> Result<crate::book_reading::BookReadPage, crate::import_commands::BookError> {
            use crate::book_reading::{BookReadContent, BookReadItem, BookReadPage};
            Ok(BookReadPage {
                context: context.clone(),
                entry,
                start,
                next: None,
                items: vec![BookReadItem {
                    source: crate::book_browser::tests::source(entry.0, 0, 8),
                    content: BookReadContent::Text {
                        text: format!("Nguon so {}", entry.0 + 1),
                        heading: false,
                    },
                    paragraph_end: true,
                }],
            })
        }

        fn has_book_browser(&self) -> bool {
            true
        }
        fn choose_epub(
            &self,
        ) -> Result<Option<std::path::PathBuf>, crate::import_commands::BookError> {
            self.choose_calls
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(None)
        }
        fn import_epub(
            &self,
            _: &BookWorkspace,
            _: &Path,
        ) -> Result<crate::import_commands::BookChange, crate::import_commands::BookError> {
            Err(crate::import_commands::BookError::InvalidEdit)
        }
        fn catalog(
            &self,
            workspace: &BookWorkspace,
        ) -> Result<crate::import_commands::BookCatalog, crate::import_commands::BookError>
        {
            Ok(crate::import_commands::BookCatalog {
                generation: workspace.generation.clone(),
                volumes: vec![
                    crate::import_commands::BookSummary {
                        id: nt_application::volume_import::VolumeId::parse(
                            "00000000000000000000000000000001",
                        )
                        .unwrap(),
                        title: "Tap 01".into(),
                    },
                    crate::import_commands::BookSummary {
                        id: nt_application::volume_import::VolumeId::parse(
                            "00000000000000000000000000000002",
                        )
                        .unwrap(),
                        title: "Tap 02".into(),
                    },
                ],
            })
        }
        fn outline(
            &self,
            workspace: &BookWorkspace,
            volume: &nt_application::volume_import::VolumeId,
        ) -> Result<Arc<crate::book_reading::BookOutline>, crate::import_commands::BookError>
        {
            use crate::book_reading::{
                BookEntry, BookEntryId, BookEntryKind, BookEvidenceStatus, BookImage, BookImageId,
                BookImageUses, BookOutline, BookReadContext,
            };
            let is_v2 = volume.as_str().ends_with('2');
            let first_title = if is_v2 { "Mo dau Tap 02" } else { "Chuong 1" };
            let second_title = if is_v2 {
                "Chuong 2 Tap 02"
            } else {
                "Ngoai truyen"
            };
            let ctx = BookReadContext {
                workspace: workspace.clone(),
                volume: volume.clone(),
                version: crate::import_commands::BookVersion {
                    epub_sha256: [if is_v2 { 9 } else { 1 }; 32],
                    parser_version: "p".into(),
                    mapping_version: [2; 32],
                },
            };
            Ok(Arc::new(BookOutline {
                context: Some(ctx),
                entries: vec![
                    BookEntry {
                        id: BookEntryId(0),
                        parent: None,
                        mapping_row: 0,
                        chapter: Some(1),
                        title: first_title.into(),
                        kind: BookEntryKind::Chapter,
                        role_status: BookEvidenceStatus::Confirmed,
                        boundary_status: BookEvidenceStatus::Confirmed,
                        evidence: String::new(),
                        source: None,
                        image_uses: BookImageUses::default(),
                        unit_count: 10,
                    },
                    BookEntry {
                        id: BookEntryId(1),
                        parent: None,
                        mapping_row: 1,
                        chapter: Some(2),
                        title: second_title.into(),
                        kind: BookEntryKind::Chapter,
                        role_status: BookEvidenceStatus::Confirmed,
                        boundary_status: BookEvidenceStatus::Confirmed,
                        evidence: String::new(),
                        source: None,
                        image_uses: BookImageUses::default(),
                        unit_count: 12,
                    },
                ],
                images: vec![
                    BookImage {
                        id: BookImageId(0),
                        name: "cover.png".into(),
                        canonical_path: "images/cover.png".into(),
                        object_sha256: Some([3; 32]),
                        byte_len: Some(128),
                        source_relative_path: Some("images/cover.png".into()),
                        uses: vec![],
                        unassigned_reason: None,
                    },
                    BookImage {
                        id: BookImageId(1),
                        name: "scene1.png".into(),
                        canonical_path: "images/scene1.png".into(),
                        object_sha256: Some([4; 32]),
                        byte_len: Some(256),
                        source_relative_path: Some("images/scene1.png".into()),
                        uses: vec![],
                        unassigned_reason: None,
                    },
                ],
                occurrences: vec![],
                main_chapters: 2,
                provisional_chapters: 0,
                issue_records: 0,
                issue_counts: vec![],
            }))
        }
        fn resolve_declared_cover(
            &self,
            ctx: &crate::book_reading::BookReadContext,
        ) -> Result<crate::import_commands::BookCoverResolution, crate::import_commands::BookError>
        {
            Ok(crate::import_commands::BookCoverResolution::Declared(
                Box::new(crate::import_commands::BookCoverDeclaration {
                    context: ctx.clone(),
                    image: crate::book_reading::BookImageId(0),
                    name: "cover.png".into(),
                    media_type: Some("image/png".into()),
                    byte_len: Some(128),
                    object_sha256: Some([3; 32]),
                }),
            ))
        }
        fn terminal_image_catalog(
            &self,
            ctx: &crate::book_reading::BookReadContext,
        ) -> Result<Option<Arc<crate::image_viewer::ImageCatalog>>, crate::import_commands::BookError>
        {
            Ok(Some(Arc::new(crate::image_viewer::ImageCatalog {
                context: ctx.clone(),
                cover: Some(crate::image_viewer::CatalogImageKey(0)),
                entries: vec![
                    crate::image_viewer::ImageResource {
                        key: crate::image_viewer::CatalogImageKey(0),
                        image: Some(crate::book_reading::BookImageId(0)),
                        name: "cover.png".into(),
                        canonical_path: Some("images/cover.png".into()),
                        occurrences: vec![],
                        media_type: Some("image/png".into()),
                        byte_len: Some(128),
                        object_sha256: Some([3; 32]),
                        unavailable: None,
                    },
                    crate::image_viewer::ImageResource {
                        key: crate::image_viewer::CatalogImageKey(1),
                        image: Some(crate::book_reading::BookImageId(1)),
                        name: "scene1.png".into(),
                        canonical_path: Some("images/scene1.png".into()),
                        occurrences: vec![],
                        media_type: Some("image/png".into()),
                        byte_len: Some(256),
                        object_sha256: Some([4; 32]),
                        unavailable: None,
                    },
                ],
            })))
        }
        fn view(
            &self,
            _: &BookWorkspace,
            _: &nt_application::volume_import::VolumeId,
            _: crate::import_commands::BookPosition,
        ) -> Result<crate::import_commands::BookView, crate::import_commands::BookError> {
            Err(crate::import_commands::BookError::NotSaved)
        }
        fn preview(
            &self,
            _: &BookWorkspace,
            _: &nt_application::volume_import::VolumeId,
            _: &crate::import_commands::BookEdit,
        ) -> Result<String, crate::import_commands::BookError> {
            Err(crate::import_commands::BookError::InvalidEdit)
        }
        fn save(
            &self,
            _: &BookWorkspace,
            _: &nt_application::volume_import::VolumeId,
            _: &crate::import_commands::BookEdit,
        ) -> Result<crate::import_commands::BookChange, crate::import_commands::BookError> {
            Err(crate::import_commands::BookError::InvalidEdit)
        }
    }

    #[test]
    fn library_search_retains_highlight_and_does_not_offer_a_hidden_chapter() {
        let ws = Arc::new(HybridMockWorkspace {
            picker_result: Mutex::new(None),
            fail_bad: false,
        });
        let vols = Arc::new(RichHeroVolumes {
            choose_calls: std::sync::atomic::AtomicUsize::new(0),
        });
        let (state, form, imports) =
            seed_loaded_workspace_loop(ws, Some(vols), None, crate::navigation::Screen::Overview);
        let driver = HybridTestDriver::new(
            100,
            30,
            vec![
                None,
                None,
                Some(key(KeyCode::Char('/'), KeyModifiers::NONE)),
                Some(key(KeyCode::Down, KeyModifiers::NONE)),
                Some(key(KeyCode::Enter, KeyModifiers::NONE)),
                Some(key(KeyCode::Char('/'), KeyModifiers::NONE)),
                Some(key(KeyCode::Char('z'), KeyModifiers::NONE)),
                Some(key(KeyCode::Char('c'), KeyModifiers::CONTROL)),
            ],
        );
        let frames = driver.frames.clone();
        assert!(
            run_shell_loop(
                driver,
                state,
                form,
                imports,
                UiPreferences::default(),
                DiagnosticStore::default()
            )
            .is_ok()
        );
        let f = frames.borrow();
        assert!(
            f.iter()
                .any(|s| s.contains("Mở Ngoai truyen") && !s.contains("Hủy tìm")),
            "{}",
            f[f.len() - 3]
        );
        let last = f.last().unwrap();
        assert!(
            last.contains("Chương truyện (0)")
                && last.contains("Xóa bộ lọc")
                && !last.contains("Đọc nguyên tác"),
            "{last}"
        );
    }
    #[test]
    fn tc25_hero_hosted_in_overview_with_switcher_chapter_search_f2_import_and_f11() {
        let ws = Arc::new(HybridMockWorkspace {
            picker_result: Mutex::new(None),
            fail_bad: false,
        });
        let vols = Arc::new(RichHeroVolumes {
            choose_calls: std::sync::atomic::AtomicUsize::new(0),
        });
        let (mut state, workspace_form, imports) = seed_loaded_workspace_loop(
            ws,
            Some(vols.clone()),
            None,
            crate::navigation::Screen::Overview,
        );
        // Toggle Sidebar off with Ctrl+B at 100x30 so Volume Switcher pills appear inside main_area.
        state.set_terminal_size(100, 30);
        let driver = HybridTestDriver::new(
            100,
            30,
            vec![
                None,
                Some(key(KeyCode::Char('b'), KeyModifiers::CONTROL)),
                // Click Volume Switcher pill "Tap 02" on row y=4 (header=0, topbar=1, companion=2, pad=3, pills=4)
                Some(mouse_click(14, 4)),
                None,
                None,
                None,
                None,
                None,
                None,
                // Enter chapter search '/', type '2' and 'c' (both would trigger topbar/workspace if not guarded!)
                Some(key(KeyCode::Char('/'), KeyModifiers::NONE)),
                Some(key(KeyCode::Char('2'), KeyModifiers::NONE)),
                Some(key(KeyCode::Char('c'), KeyModifiers::NONE)),
                // Esc clears chapter search cleanly
                Some(key(KeyCode::Esc, KeyModifiers::NONE)),
                // F2 opens Thao tác khác inside shell.main on Overview
                Some(key(KeyCode::F(2), KeyModifiers::NONE)),
                Some(key(KeyCode::Esc, KeyModifiers::NONE)),
                // Navigate to ImportEpub (Sidebar shortcut via Topbar or Ctrl+F?) -> click '2' vs 'O': open F11 focus mode!
                Some(key(KeyCode::F(11), KeyModifiers::NONE)),
                Some(key(KeyCode::F(11), KeyModifiers::NONE)),
                Some(key(KeyCode::Char('c'), KeyModifiers::CONTROL)),
            ],
        );
        let frames = driver.frames.clone();
        assert!(
            run_shell_loop(
                driver,
                state,
                workspace_form,
                imports,
                UiPreferences::default(),
                DiagnosticStore::default(),
            )
            .is_ok()
        );
        let frames = frames.borrow();
        // Overview Hero keeps Topbar + Companion + Keybar visible and shows Tap 01/02 switcher pills.
        assert!(
            frames.iter().any(|f| f.contains("1:Thư viện")
                && f.contains("Tap 01")
                && f.contains("Tap 02")
                && f.contains("Đang phát triển (Phase 03–04)")),
            "expected shell-hosted Volume Hero with switcher pills:\n{:?}",
            frames.first()
        );
        // Volume Switcher click switched to Tap 02 outline ("Mo dau Tap 02").
        assert!(
            frames.iter().any(|f| f.contains("Mo dau Tap 02")),
            "clicking Tap 02 pill must switch to Tap 02 outline"
        );
        // Chapter search guard kept '2' and 'c' inside Tìm chương without hijacking Topbar or Workspace Create.
        assert!(
            frames.iter().any(|f| f.contains("Tìm: 2c_")
                && f.contains("1:Thư viện")
                && !f.contains("Tạo workspace")),
            "chapter search '/' + '2c' must stay guarded inside Overview Volume Hero"
        );
        // F2 opened Thao tác khác without hiding F3 Shaula companion bar.
        assert!(
            frames
                .iter()
                .any(|f| f.contains("Thao tác khác") && f.contains("✦ Shaula")),
            "F2 on Overview Hero must keep Companion bar intact"
        );
        // F11 Focus Mode hides Companion bar in one frame, and second F11 restores it.
        assert!(
            frames
                .iter()
                .any(|f| !f.contains("✦ Shaula") && f.contains("Mo dau Tap 02")),
            "F11 Focus Mode must hide Companion bar while keeping Volume Hero"
        );
        let last = frames.last().unwrap();
        assert!(
            last.contains("1:Thư viện")
                && last.contains("✦ Shaula")
                && last.contains("F3")
                && last.contains("Ctrl+B Sidebar"),
            "second F11 must restore full Hybrid shell chrome:\n{last}"
        );
    }

    #[test]
    fn tc25_import_epub_screen_in_hybrid_shell_triggers_picker() {
        let ws = Arc::new(HybridMockWorkspace {
            picker_result: Mutex::new(None),
            fail_bad: false,
        });
        let vols = Arc::new(RichHeroVolumes {
            choose_calls: std::sync::atomic::AtomicUsize::new(0),
        });
        let (state, workspace_form, imports) = seed_open_workspace_loop(
            ws,
            Some(vols.clone()),
            None,
            crate::navigation::Screen::ImportEpub,
        );
        let driver = HybridTestDriver::new(
            120,
            40,
            vec![
                None,
                // Button row inside shell.main (y = header(1)+topbar(1)+companion(1)+breadcrumb(1)+3 = 7)
                Some(mouse_click(50, 14)),
                Some(mouse_click(26, 7)),
                Some(key(KeyCode::Char('c'), KeyModifiers::CONTROL)),
            ],
        );
        let frames = driver.frames.clone();
        assert!(
            run_shell_loop(
                driver,
                state,
                workspace_form,
                imports,
                UiPreferences::default(),
                DiagnosticStore::default(),
            )
            .is_ok()
        );
        assert_eq!(
            vols.choose_calls.load(std::sync::atomic::Ordering::SeqCst),
            1
        );
        let first = frames.borrow().first().unwrap().clone();
        assert!(
            first.contains("NHẬP TẬP TRUYỆN TỪ EPUB") && first.contains("EPUB 2/3"),
            "Screen 05 v0.4 layout must render inside Hybrid Shell:\n{first}"
        );
    }

    #[test]
    fn tc26_quiet_image_viewer_entry_points_sidebar_autohide_pager_and_actions() {
        let ws = Arc::new(HybridMockWorkspace {
            picker_result: Mutex::new(None),
            fail_bad: false,
        });
        let vols = Arc::new(RichHeroVolumes {
            choose_calls: std::sync::atomic::AtomicUsize::new(0),
        });
        let imgs = Arc::new(HybridMockImages {
            reveals: std::sync::atomic::AtomicUsize::new(0),
        });
        let (state, workspace_form, imports) = seed_loaded_workspace_loop(
            ws,
            Some(vols),
            Some(imgs.clone()),
            crate::navigation::Screen::Overview,
        );
        let driver = HybridTestDriver::new(
            120,
            40,
            vec![
                None,
                // Open Quiet Image Viewer via 'A' (Gallery [Ảnh toàn tập (2)]) -> Enter first image
                Some(key(KeyCode::Char('a'), KeyModifiers::NONE)),
                Some(key(KeyCode::Enter, KeyModifiers::NONE)),
                // Pager Next ('→') moves 1/2 -> 2/2 (scene1.png), Reveal ('O'), Prev ('←'), Esc restores Sidebar
                Some(key(KeyCode::Right, KeyModifiers::NONE)),
                Some(key(KeyCode::Char('o'), KeyModifiers::NONE)),
                Some(key(KeyCode::Left, KeyModifiers::NONE)),
                Some(key(KeyCode::Esc, KeyModifiers::NONE)),
                // Also verify Cover key 'C' -> 'Enter' opens Quiet Image Viewer on Overview
                Some(key(KeyCode::Char('c'), KeyModifiers::NONE)),
                Some(key(KeyCode::Enter, KeyModifiers::NONE)),
                Some(key(KeyCode::Esc, KeyModifiers::NONE)),
                // Click Sidebar "Ảnh & Xuất bản" (group 1, item 4 -> screen ImagesAndExport)
                // Or press Tab -> Sidebar -> Down to ImagesAndExport -> Enter:
                Some(key(KeyCode::Char('4'), KeyModifiers::NONE)),
                None,
                Some(key(KeyCode::Char('c'), KeyModifiers::CONTROL)),
            ],
        );
        let frames = driver.frames.clone();
        assert!(
            run_shell_loop(
                driver,
                state,
                workspace_form,
                imports,
                UiPreferences::default(),
                DiagnosticStore::default(),
            )
            .is_ok()
        );
        assert_eq!(imgs.reveals.load(std::sync::atomic::Ordering::SeqCst), 1);
        let frames = frames.borrow();
        assert!(
            frames.iter().any(|f| f.contains("Hình ảnh · Tap 01")
                && f.contains("1/2")
                && f.contains("Đối khớp images/edit/: Đang phát triển (Phase 07)")
                && f.contains("Mở thư mục (O)")
                && !f.contains("Tổng quan")),
            "Quiet Image Viewer must render .image-browser layout and auto-hide Sidebar"
        );
        assert!(
            frames
                .iter()
                .any(|f| f.contains("2/2") && f.contains("scene1.png")),
            "Right arrow must advance Quiet Image Viewer pager to 2/2 scene1.png"
        );
        assert!(
            frames
                .iter()
                .any(|f| f.contains("Tổng quan") && f.contains("Đang phát triển (Phase 03–04)")),
            "Esc from Quiet Image Viewer must restore Sidebar and return to Overview Hero"
        );
        let last = frames.last().unwrap();
        assert!(
            last.contains("Hình ảnh · Tap 01") && last.contains("4:Xuất bản"),
            "Switching to group 4 must land on ImagesAndExport and auto-open Quiet Image Viewer:\n{last}"
        );
    }

    #[test]
    fn tc26_images_and_export_screen_auto_opens_viewer_and_navigates_to_export() {
        let ws = Arc::new(HybridMockWorkspace {
            picker_result: Mutex::new(None),
            fail_bad: false,
        });
        let vols = Arc::new(RichHeroVolumes {
            choose_calls: std::sync::atomic::AtomicUsize::new(0),
        });
        let imgs = Arc::new(HybridMockImages {
            reveals: std::sync::atomic::AtomicUsize::new(0),
        });
        let (state, workspace_form, imports) = seed_loaded_workspace_loop(
            ws,
            Some(vols),
            Some(imgs),
            crate::navigation::Screen::ImagesAndExport,
        );
        let driver = HybridTestDriver::new(
            120,
            40,
            vec![
                None,
                // Click second image entry "scene1.png" on left pane (container_x=10, list_y=6, row 1 = y=8)
                Some(mouse_click(14, 8)),
                // Click "Xuất EPUB ›" button on viewer header row (y = 4, right-aligned x=99..110)
                Some(mouse_click(102, 4)),
                Some(key(KeyCode::Char('c'), KeyModifiers::CONTROL)),
            ],
        );
        let frames = driver.frames.clone();
        assert!(
            run_shell_loop(
                driver,
                state,
                workspace_form,
                imports,
                UiPreferences::default(),
                DiagnosticStore::default(),
            )
            .is_ok()
        );
        let frames = frames.borrow();
        assert!(
            frames
                .iter()
                .any(|f| f.contains("Hình ảnh · Tap 01") && !f.contains("Tổng quan")),
            "Screen::ImagesAndExport must auto-open Quiet Image Viewer with Sidebar hidden"
        );
        assert!(
            frames
                .iter()
                .any(|f| f.contains("2/2") && f.contains("scene1.png")),
            "clicking scene1.png in left list must switch viewer to 2/2 scene1.png"
        );
        let last = frames.last().unwrap();
        assert!(
            last.contains("Export sẽ được triển khai") && last.contains("4:Xuất bản"),
            "clicking Xuất EPUB › must navigate to Screen::Export and restore chrome:\n{last}"
        );
    }

    #[test]
    fn cp14_b01_sixel_cover_viewport_and_scroll_wheel_align_with_volume_switcher() {
        let ws = Arc::new(HybridMockWorkspace {
            picker_result: Mutex::new(None),
            fail_bad: false,
        });
        let vols = Arc::new(RichHeroVolumes {
            choose_calls: std::sync::atomic::AtomicUsize::new(0),
        });
        let (mut state, _workspace_form, mut imports) =
            seed_loaded_workspace_loop(ws, Some(vols), None, crate::navigation::Screen::Overview);
        state.set_terminal_size(80, 24);

        let area = Rect::new(0, 0, 80, 24);
        state.set_volume_hero_root(imports.is_hero_root());
        let shell = crate::rendering::shell_areas(area, &state, true);
        let sidebar_full = shell.sidebar.width >= 24;
        assert!(!sidebar_full);
        imports.set_shell_context(true, sidebar_full);

        let frame = imports.shell_browser_frame(shell.main).unwrap();
        let mut buf = Buffer::empty(area);
        let mut cover_vp_from_render = None;
        crate::rendering::render_hybrid_with_main(
            &mut buf,
            area,
            &state,
            None,
            &[],
            |b, main_area, tokens, symbols, no_color| {
                frame.render_in_shell(
                    b,
                    main_area,
                    &state,
                    tokens,
                    symbols,
                    no_color,
                    sidebar_full,
                );
                // Borderless Volume Cover starts at main_area.y + 3 (row 1=top_pad, row 2=pills, gap, row 3=hero top).
                cover_vp_from_render = Some(main_area.y + 3);
            },
        );
        let rendered = buffer_text(&buf, area);
        assert!(
            rendered.contains("Tap 01") && rendered.contains("Tap 02"),
            "Volume Switcher pills must render at 80x24:\n{rendered}"
        );
        let computed_vp = imports
            .browser_image_viewport_in_shell(shell.main, sidebar_full)
            .expect("browser_image_viewport_in_shell must exist when 2 volumes loaded");
        assert_eq!(
            computed_vp.y(),
            cover_vp_from_render.unwrap(),
            "Sixel cover viewport y must align exactly with borderless cover box below Volume Switcher"
        );
        // Verify scroll_wheel_in_shell does not panic and aligns hit coordinates with switcher present.
        assert!(
            !imports.scroll_browser_in_shell(
                shell.main,
                state.symbol_mode(),
                sidebar_full,
                shell.main.x + 1,
                shell.main.y,
                true
            ),
            "scrolling on switcher bar itself must not scroll list"
        );
    }

    #[test]
    fn cp14_b02_volume_switcher_visible_at_100x30_compact_rail() {
        let ws = Arc::new(HybridMockWorkspace {
            picker_result: Mutex::new(None),
            fail_bad: false,
        });
        let vols = Arc::new(RichHeroVolumes {
            choose_calls: std::sync::atomic::AtomicUsize::new(0),
        });
        let (mut state, workspace_form, imports) =
            seed_loaded_workspace_loop(ws, Some(vols), None, crate::navigation::Screen::Overview);
        state.set_terminal_size(100, 30);
        // No Ctrl+B pressed: 100x30 shows 5ch icon rail, so Volume Switcher pills MUST be visible.
        // Sidebar occupies x=0..5 -> main_area.x = 5 -> page_x=7 -> " Tap 01 " at x=7..15, " Tap 02 " at x=16..24 on y=4.
        let driver = HybridTestDriver::new(
            100,
            30,
            vec![
                None,
                Some(mouse_click(18, 4)),
                None,
                None,
                None,
                None,
                None,
                None,
                Some(key(KeyCode::Char('c'), KeyModifiers::CONTROL)),
            ],
        );
        let frames = driver.frames.clone();
        assert!(
            run_shell_loop(
                driver,
                state,
                workspace_form,
                imports,
                UiPreferences::default(),
                DiagnosticStore::default(),
            )
            .is_ok()
        );
        let frames = frames.borrow();
        assert!(
            frames.iter().any(|f| f.contains("Tap 01")
                && f.contains("Tap 02")
                && f.contains("◆")
                && f.contains("TQ")),
            "100x30 Compact rail must display Volume Switcher pills alongside 5ch rail"
        );
        let last = frames.last().unwrap();
        assert!(
            last.contains("ws1")
                && !last.contains("ws1 / Tap 02")
                && last.contains("Tap 02")
                && last.contains("▸ Chương truyện (2)"),
            "Clicking Tap 02 on Compact 100x30 switcher must switch active volume without repeating title:\n{last}"
        );
    }

    #[test]
    fn cp14_b04_cover_focus_c_at_80x24_and_120x40_two_pane_chapter_detail() {
        // Part A: 80x24 Cover focus with 'c' + Enter must open Quiet Image Viewer instead of opening chapter 1.
        let ws = Arc::new(HybridMockWorkspace {
            picker_result: Mutex::new(None),
            fail_bad: false,
        });
        let vols = Arc::new(RichHeroVolumes {
            choose_calls: std::sync::atomic::AtomicUsize::new(0),
        });
        let (mut state, workspace_form, imports) =
            seed_loaded_workspace_loop(ws, Some(vols), None, crate::navigation::Screen::Overview);
        state.set_terminal_size(80, 24);
        let driver = HybridTestDriver::new(
            80,
            24,
            vec![
                None,
                Some(key(KeyCode::Char('c'), KeyModifiers::NONE)),
                Some(key(KeyCode::Enter, KeyModifiers::NONE)),
                Some(key(KeyCode::Char('c'), KeyModifiers::CONTROL)),
            ],
        );
        let frames_80 = driver.frames.clone();
        assert!(
            run_shell_loop(
                driver,
                state,
                workspace_form,
                imports,
                UiPreferences::default(),
                DiagnosticStore::default(),
            )
            .is_ok()
        );
        let last_80 = frames_80.borrow().last().unwrap().clone();
        assert!(
            last_80.contains("Hình ảnh · Tap 01"),
            "At 80x24 in Hybrid Shell, pressing 'c' + Enter must focus Cover and open Quiet Image Viewer:\n{last_80}"
        );

        // Part B: 120x40 (main_area width = 96 >= 84) must render left "Mục lục" and right chapter detail "Chuong 1" (not duplicate Mục lục!).
        let ws2 = Arc::new(HybridMockWorkspace {
            picker_result: Mutex::new(None),
            fail_bad: false,
        });
        let vols2 = Arc::new(RichHeroVolumes {
            choose_calls: std::sync::atomic::AtomicUsize::new(0),
        });
        let (state2, workspace_form2, imports2) =
            seed_loaded_workspace_loop(ws2, Some(vols2), None, crate::navigation::Screen::Overview);
        let driver2 = HybridTestDriver::new(
            120,
            40,
            vec![None, Some(key(KeyCode::Char('c'), KeyModifiers::CONTROL))],
        );
        let frames_120 = driver2.frames.clone();
        assert!(
            run_shell_loop(
                driver2,
                state2,
                workspace_form2,
                imports2,
                UiPreferences::default(),
                DiagnosticStore::default(),
            )
            .is_ok()
        );
        let last_120 = frames_120.borrow().last().unwrap().clone();
        assert!(
            last_120.contains("▸ Chương truyện (2)")
                && last_120.contains("Đọc nguyên tác ▸")
                && last_120.contains("Thao tác khác (F2)")
                && !last_120.contains("┌Mục lục"),
            "At 120x40 Overview, quiet Volume Hero must keep chapters collapsed cleanly without heavy ┌Mục lục boxes:\n{last_120}"
        );
        // Switching to Library (VolumesAndChapters) expands .chapter-quiet cleanly with selected chapter footer.
        let ws3 = Arc::new(HybridMockWorkspace {
            picker_result: Mutex::new(None),
            fail_bad: false,
        });
        let vols3 = Arc::new(RichHeroVolumes {
            choose_calls: std::sync::atomic::AtomicUsize::new(0),
        });
        let (state3, workspace_form3, imports3) = seed_loaded_workspace_loop(
            ws3,
            Some(vols3),
            None,
            crate::navigation::Screen::VolumesAndChapters,
        );
        let driver3 = HybridTestDriver::new(
            120,
            40,
            vec![None, Some(key(KeyCode::Char('c'), KeyModifiers::CONTROL))],
        );
        let frames_lib = driver3.frames.clone();
        assert!(
            run_shell_loop(
                driver3,
                state3,
                workspace_form3,
                imports3,
                UiPreferences::default(),
                DiagnosticStore::default(),
            )
            .is_ok()
        );
        let last_lib = frames_lib.borrow().last().unwrap().clone();
        assert!(
            last_lib.contains("▾ Chương truyện (2)")
                && last_lib.contains("Chuong 1")
                && last_lib.contains("Mở Chuong 1 ▸"),
            "At 120x40 Library, quiet chapter list must default expanded and show selected chapter footer:\n{last_lib}"
        );
    }

    #[test]
    fn cp14_b05_images_and_export_empty_workspace_keeps_sidebar_and_esc_leaves_viewer_cleanly() {
        // Case A: Empty workspace on Screen::ImagesAndExport must keep Sidebar visible so Export stays reachable.
        let ws = Arc::new(HybridMockWorkspace {
            picker_result: Mutex::new(None),
            fail_bad: false,
        });
        let (state, workspace_form, imports) =
            seed_open_workspace_loop(ws, None, None, crate::navigation::Screen::ImagesAndExport);
        let driver = HybridTestDriver::new(
            120,
            40,
            vec![None, Some(key(KeyCode::Char('c'), KeyModifiers::CONTROL))],
        );
        let frames_empty = driver.frames.clone();
        assert!(
            run_shell_loop(
                driver,
                state,
                workspace_form,
                imports,
                UiPreferences::default(),
                DiagnosticStore::default(),
            )
            .is_ok()
        );
        let last_empty = frames_empty.borrow().last().unwrap().clone();
        assert!(
            last_empty.contains("◆ Ảnh bìa & Minh họa")
                && last_empty.contains("◇ Validation & Expor")
                && last_empty.contains("Phase 07"),
            "Empty workspace on ImagesAndExport must keep Group 4 Sidebar visible:\n{last_empty}"
        );

        // Case B: Workspace with volumes auto-opens Quiet Image Viewer on ImagesAndExport, and Esc exits cleanly to Library with Sidebar restored.
        let ws2 = Arc::new(HybridMockWorkspace {
            picker_result: Mutex::new(None),
            fail_bad: false,
        });
        let vols2 = Arc::new(RichHeroVolumes {
            choose_calls: std::sync::atomic::AtomicUsize::new(0),
        });
        let (state2, workspace_form2, imports2) = seed_loaded_workspace_loop(
            ws2,
            Some(vols2),
            None,
            crate::navigation::Screen::ImagesAndExport,
        );
        let driver2 = HybridTestDriver::new(
            120,
            40,
            vec![
                None,
                Some(key(KeyCode::Esc, KeyModifiers::NONE)),
                Some(key(KeyCode::Char('c'), KeyModifiers::CONTROL)),
            ],
        );
        let frames_populated = driver2.frames.clone();
        assert!(
            run_shell_loop(
                driver2,
                state2,
                workspace_form2,
                imports2,
                UiPreferences::default(),
                DiagnosticStore::default(),
            )
            .is_ok()
        );
        let last_populated = frames_populated.borrow().last().unwrap().clone();
        assert!(
            last_populated.contains("◇ Tổng quan")
                && last_populated.contains("▾ Tap 01")
                && last_populated.contains("▾ Chương truyện (2)"),
            "Pressing Esc in ImagesAndExport viewer must navigate to VolumesAndChapters with Sidebar restored:\n{last_populated}"
        );
    }

    #[test]
    fn tc27_terminal_shell_palette_settings_reports_help_and_mouse_isolation() {
        let ws = Arc::new(HybridMockWorkspace {
            picker_result: Mutex::new(None),
            fail_bad: false,
        });
        let vols = Arc::new(RichHeroVolumes {
            choose_calls: std::sync::atomic::AtomicUsize::new(0),
        });
        let diagnostics = DiagnosticStore::default();
        diagnostics.record(
            DiagnosticSeverity::Warn,
            DiagnosticComponent::Tui,
            DiagnosticEvent::ConfigurationFailed,
        );
        diagnostics.record(
            DiagnosticSeverity::Info,
            DiagnosticComponent::Application,
            DiagnosticEvent::ArgumentsInvalid,
        );

        let (state, workspace_form, imports) = seed_loaded_workspace_loop(
            ws,
            Some(vols),
            None,
            crate::navigation::Screen::VolumesAndChapters,
        );
        // Flow:
        // 1. Ctrl+P -> open Command Palette
        // 2. Click outside Palette backdrop (0, 0) -> MUST NOT trigger background controls
        // 3. Type "cai dat" + Enter -> opens Settings 2-column screen
        // 4. Click Theme B (Sakura Dream) directly on details column -> theme changes immediately
        // 5. Click StatusBar diagnostics ("▲ 1 (Ctrl+D)") at bottom -> opens Reports & Diagnostics
        // 6. Press F1 -> Help overlay, filter "F2", Esc closes Help
        // 7. Ctrl+C -> clean shutdown
        let events = vec![
            None,
            Some(key(KeyCode::Char('p'), KeyModifiers::CONTROL)),
            Some(mouse_click(0, 0)),
            Some(key(KeyCode::Char('c'), KeyModifiers::NONE)),
            Some(key(KeyCode::Char('a'), KeyModifiers::NONE)),
            Some(key(KeyCode::Char('i'), KeyModifiers::NONE)),
            Some(key(KeyCode::Char(' '), KeyModifiers::NONE)),
            Some(key(KeyCode::Char('d'), KeyModifiers::NONE)),
            Some(key(KeyCode::Char('a'), KeyModifiers::NONE)),
            Some(key(KeyCode::Char('t'), KeyModifiers::NONE)),
            Some(key(KeyCode::Enter, KeyModifiers::NONE)),
            Some(mouse_click(62, 8)),
            Some(key(KeyCode::Char('d'), KeyModifiers::CONTROL)),
            Some(key(KeyCode::F(1), KeyModifiers::NONE)),
            Some(key(KeyCode::Char('F'), KeyModifiers::SHIFT)),
            Some(key(KeyCode::Char('2'), KeyModifiers::NONE)),
            Some(key(KeyCode::Esc, KeyModifiers::NONE)),
            Some(key(KeyCode::Char('c'), KeyModifiers::CONTROL)),
        ];
        let driver = HybridTestDriver::new(120, 40, events);
        let frames = driver.frames.clone();
        assert!(
            run_shell_loop(
                driver,
                state,
                workspace_form,
                imports,
                UiPreferences::default(),
                diagnostics,
            )
            .is_ok()
        );
        let all = frames.borrow();
        assert!(
            all.iter()
                .any(|f| f.contains("⌘ COMMAND PALETTE") && f.contains("Tìm: cai dat_")),
            "Command Palette must filter with Vietnamese/ASCII folding"
        );
        assert!(
            all.iter()
                .any(|f| f.contains("DANH MỤC CÀI ĐẶT") && f.contains("AI Provider & Budget")),
            "Settings must render 2-column 4-category layout"
        );
        assert!(
            all.iter().any(|f| f.contains("● Theme B — Sakura Dream")),
            "Clicking Sakura Dream option must immediately activate Theme B"
        );
        assert!(
            all.iter().any(|f| f.contains("Chẩn đoán")
                && f.contains("tui.config_failed")
                && f.contains("Tập: 2")),
            "Reports/Diagnostics must display real DiagnosticStore events and Phase 02 volume counts"
        );
        assert!(
            all.iter()
                .any(|f| f.contains("Tìm (/): F2_") && f.contains("Thao tác khác")),
            "Help overlay must filter live and show F2 Thao tác khác"
        );
    }

    #[test]
    fn tc28_terminal_shell_v04_round_trip_preserves_state_across_resizes() {
        let ws = Arc::new(HybridMockWorkspace {
            picker_result: Mutex::new(None),
            fail_bad: false,
        });
        let vols = Arc::new(RichHeroVolumes {
            choose_calls: std::sync::atomic::AtomicUsize::new(0),
        });
        let (state, workspace_form, imports) =
            seed_loaded_workspace_loop(ws, Some(vols), None, crate::navigation::Screen::Overview);
        // Visit Volume Hero -> Settings (F10) -> Reports (Ctrl+D) -> Shrink 72x20 -> Restore 100x30 -> Esc back -> Palette Ctrl+P -> Library
        let events = vec![
            None,
            Some(key(KeyCode::F(10), KeyModifiers::NONE)),
            Some(key(KeyCode::Char('d'), KeyModifiers::CONTROL)),
            Some(Event::Resize(72, 20)),
            Some(Event::Resize(100, 30)),
            Some(key(KeyCode::Char('p'), KeyModifiers::CONTROL)),
            Some(key(KeyCode::Char('t'), KeyModifiers::NONE)),
            Some(key(KeyCode::Char('a'), KeyModifiers::NONE)),
            Some(key(KeyCode::Char('p'), KeyModifiers::NONE)),
            Some(key(KeyCode::Enter, KeyModifiers::NONE)),
            None,
            Some(key(KeyCode::Char('c'), KeyModifiers::CONTROL)),
        ];
        let driver = HybridTestDriver::new(120, 40, events);
        let frames = driver.frames.clone();
        assert!(
            run_shell_loop(
                driver,
                state,
                workspace_form,
                imports,
                UiPreferences::default(),
                DiagnosticStore::default(),
            )
            .is_ok()
        );
        let all = frames.borrow();
        assert!(
            all.iter().any(|f| f.contains("Terminal 72×20 quá nhỏ")),
            "72x20 resize must trigger undersized guard"
        );
        let last = all.last().unwrap();
        assert!(
            last.contains("Tap 01") && last.contains("Chuong 1"),
            "After resize round-trip and Command Palette return to Library, loaded EPUB volume must remain intact:\n{last}"
        );
    }

    #[test]
    fn tp_b01_volume_hero_actions_wrap_and_remain_clickable_across_all_sizes() {
        for (w, h) in [(80, 24), (100, 30), (120, 40), (160, 45)] {
            let ws = Arc::new(HybridMockWorkspace {
                picker_result: Mutex::new(None),
                fail_bad: false,
            });
            let vols = Arc::new(RichHeroVolumes {
                choose_calls: std::sync::atomic::AtomicUsize::new(0),
            });
            let (mut state, _, mut imports) = seed_loaded_workspace_loop(
                ws,
                Some(vols),
                None,
                crate::navigation::Screen::Overview,
            );
            state.set_terminal_size(w, h);
            state.set_volume_hero_root(imports.is_hero_root());
            let area = Rect::new(0, 0, w, h);
            let shell = crate::rendering::shell_areas(area, &state, true);
            let sidebar_full = shell.sidebar.width >= 24;
            imports.set_shell_context(true, sidebar_full);
            let frame = imports.shell_browser_frame(shell.main).expect("hero frame");
            let mut buf = Buffer::empty(area);
            crate::rendering::render_hybrid_with_main(
                &mut buf,
                area,
                &state,
                None,
                &[],
                |b, main_area, tokens, symbols, no_color| {
                    frame.render_in_shell(
                        b,
                        main_area,
                        &state,
                        tokens,
                        symbols,
                        no_color,
                        sidebar_full,
                    );
                },
            );
            let rendered = buffer_text(&buf, area);
            for required in [
                "Đọc nguyên tác ▸",
                "Hình ảnh (2)",
                "Cần xem lại",
                "Thao tác khác (F2)",
                "Nhập tập",
            ] {
                assert!(
                    rendered.contains(required),
                    "missing Hero action `{required}` at {w}x{h}:\n{rendered}"
                );
            }

            if (w, h) == (80, 24) || (w, h) == (120, 40) {
                let find_pos = |needle: &str| -> (u16, u16) {
                    rendered
                        .lines()
                        .enumerate()
                        .find_map(|(y, line)| {
                            let main_slice: String =
                                line.chars().skip(usize::from(shell.main.x)).collect();
                            let byte = main_slice.find(needle)?;
                            let col = shell.main.x + main_slice[..byte].chars().count() as u16;
                            Some((col, y as u16))
                        })
                        .unwrap_or_else(|| panic!("missing `{needle}` inside main at {w}x{h}"))
                };
                let (more_x, more_y) = find_pos("Thao tác khác (F2)");
                let (imp_x, imp_y) = find_pos("Nhập tập");
                assert!(more_y >= shell.main.y && imp_y >= shell.main.y);

                let ws_click = Arc::new(HybridMockWorkspace {
                    picker_result: Mutex::new(None),
                    fail_bad: false,
                });
                let vols_click = Arc::new(RichHeroVolumes {
                    choose_calls: std::sync::atomic::AtomicUsize::new(0),
                });
                let (mut click_state, click_ws_form, click_imports) = seed_loaded_workspace_loop(
                    ws_click,
                    Some(vols_click.clone()),
                    None,
                    crate::navigation::Screen::Overview,
                );
                click_state.set_terminal_size(w, h);
                let driver = HybridTestDriver::new(
                    w,
                    h,
                    vec![
                        None,
                        Some(mouse_click(imp_x + 1, imp_y)),
                        Some(mouse_click(more_x + 1, more_y)),
                        Some(key(KeyCode::Char('c'), KeyModifiers::CONTROL)),
                    ],
                );
                let click_frames = driver.frames.clone();
                assert!(
                    run_shell_loop(
                        driver,
                        click_state,
                        click_ws_form,
                        click_imports,
                        UiPreferences::default(),
                        DiagnosticStore::default(),
                    )
                    .is_ok()
                );
                assert_eq!(
                    vols_click
                        .choose_calls
                        .load(std::sync::atomic::Ordering::SeqCst),
                    1,
                    "Clicking `Nhập tập` at ({imp_x},{imp_y}) on {w}x{h} must invoke choose picker"
                );
                assert!(
                    click_frames
                        .borrow()
                        .iter()
                        .any(|f| f.contains("‹ Quay lại")),
                    "Clicking `Thao tác khác [F2]` at ({more_x},{more_y}) on {w}x{h} must open Thao tác khác"
                );
            }
        }
    }

    #[test]
    fn tui_aud_04_sidebar_and_topbar_cancel_epub_edit_across_responsive_sizes() {
        // 1. Live Event::Resize transitions reflow Shell, Sidebar, Inspector, and TooSmall smoothly.
        let ws = Arc::new(HybridMockWorkspace {
            picker_result: Mutex::new(None),
            fail_bad: false,
        });
        let vols = Arc::new(RichHeroVolumes {
            choose_calls: std::sync::atomic::AtomicUsize::new(0),
        });
        let (state, workspace_form, imports) = seed_loaded_workspace_loop(
            ws,
            Some(vols),
            None,
            crate::navigation::Screen::VolumesAndChapters,
        );
        let driver = HybridTestDriver::new(
            160,
            45,
            vec![
                None,
                Some(Event::Resize(100, 30)),
                Some(Event::Resize(80, 24)),
                Some(Event::Resize(72, 20)),
                Some(Event::Resize(120, 40)),
                Some(key(KeyCode::Char('c'), KeyModifiers::CONTROL)),
            ],
        );
        let frames = driver.frames.clone();
        assert!(
            run_shell_loop(
                driver,
                state,
                workspace_form,
                imports,
                UiPreferences::default(),
                DiagnosticStore::default(),
            )
            .is_ok()
        );
        let all = frames.borrow();
        let f160 = all
            .iter()
            .find(|f| f.lines().count() == 45)
            .expect("160x45 frame");
        let f100 = all
            .iter()
            .find(|f| f.lines().count() == 30)
            .expect("100x30 frame");
        let f80 = all
            .iter()
            .find(|f| f.lines().count() == 24)
            .expect("80x24 frame");
        assert!(
            f160.contains("WORKSPACE") && f160.contains("▾ Tap 01"),
            "160x45 must show full Sidebar on VolumesAndChapters:\n{f160}"
        );
        assert!(
            !f100.contains("WORKSPACE"),
            "100x30 must collapse full Sidebar text to compact icon rail:\n{f100}"
        );
        assert!(
            !f80.contains("▾ Tap 01") && f80.contains("Tap 01"),
            "80x24 must auto-hide Sidebar rail and keep Hero content clean:\n{f80}"
        );
        assert!(
            all.iter().any(|f| f.contains("72×20 quá nhỏ")),
            "shrink below 80x24 must render undersized notice"
        );
        let restored = all.last().expect("restored 120x40 frame");
        assert!(
            restored.contains("▾ Tap 01")
                && restored.contains("▾ Chương truyện (2)")
                && !restored.contains("quá nhỏ"),
            "120x40 resize must cleanly restore Sidebar and Volume Hero:\n{restored}"
        );

        // 2. Topbar and Sidebar navigation exits active EPUB editing cleanly (CP02-N02).
        let ws2 = Arc::new(HybridMockWorkspace {
            picker_result: Mutex::new(None),
            fail_bad: false,
        });
        struct EditReadyVolumes(RichHeroVolumes);
        impl crate::import_commands::VolumeCommands for EditReadyVolumes {
            fn has_book_browser(&self) -> bool {
                self.0.has_book_browser()
            }
            fn choose_epub(
                &self,
            ) -> Result<Option<std::path::PathBuf>, crate::import_commands::BookError> {
                self.0.choose_epub()
            }
            fn import_epub(
                &self,
                ws: &BookWorkspace,
                p: &Path,
            ) -> Result<crate::import_commands::BookChange, crate::import_commands::BookError>
            {
                self.0.import_epub(ws, p)
            }
            fn catalog(
                &self,
                ws: &BookWorkspace,
            ) -> Result<crate::import_commands::BookCatalog, crate::import_commands::BookError>
            {
                self.0.catalog(ws)
            }
            fn outline(
                &self,
                ws: &BookWorkspace,
                vol: &nt_application::volume_import::VolumeId,
            ) -> Result<Arc<crate::book_reading::BookOutline>, crate::import_commands::BookError>
            {
                self.0.outline(ws, vol)
            }
            fn read_content(
                &self,
                ctx: &crate::book_reading::BookReadContext,
                entry: crate::book_reading::BookEntryId,
                start: u64,
                limit: usize,
            ) -> Result<crate::book_reading::BookReadPage, crate::import_commands::BookError>
            {
                self.0.read_content(ctx, entry, start, limit)
            }
            fn resolve_declared_cover(
                &self,
                ctx: &crate::book_reading::BookReadContext,
            ) -> Result<
                crate::import_commands::BookCoverResolution,
                crate::import_commands::BookError,
            > {
                self.0.resolve_declared_cover(ctx)
            }
            fn terminal_image_catalog(
                &self,
                ctx: &crate::book_reading::BookReadContext,
            ) -> Result<
                Option<Arc<crate::image_viewer::ImageCatalog>>,
                crate::import_commands::BookError,
            > {
                self.0.terminal_image_catalog(ctx)
            }
            fn edit_view(
                &self,
                ctx: &crate::book_reading::BookReadContext,
                _entry: crate::book_reading::BookEntryId,
                _source: Option<&crate::book_reading::BookSourceLocation>,
            ) -> Result<crate::import_commands::BookView, crate::import_commands::BookError>
            {
                let mut v = crate::book_browser::tests::view();
                v.version = Some(ctx.version.clone());
                Ok(v)
            }
            fn view(
                &self,
                _ws: &BookWorkspace,
                _vol: &nt_application::volume_import::VolumeId,
                position: crate::import_commands::BookPosition,
            ) -> Result<crate::import_commands::BookView, crate::import_commands::BookError>
            {
                let mut v = crate::book_browser::tests::view();
                v.version = Some(crate::import_commands::BookVersion {
                    epub_sha256: [1; 32],
                    parser_version: "p".into(),
                    mapping_version: [2; 32],
                });
                v.position = position;
                Ok(v)
            }
            fn preview(
                &self,
                ws: &BookWorkspace,
                vol: &nt_application::volume_import::VolumeId,
                edit: &crate::import_commands::BookEdit,
            ) -> Result<String, crate::import_commands::BookError> {
                self.0.preview(ws, vol, edit)
            }
            fn save(
                &self,
                ws: &BookWorkspace,
                vol: &nt_application::volume_import::VolumeId,
                edit: &crate::import_commands::BookEdit,
            ) -> Result<crate::import_commands::BookChange, crate::import_commands::BookError>
            {
                self.0.save(ws, vol, edit)
            }
        }
        let vols2 = Arc::new(EditReadyVolumes(RichHeroVolumes {
            choose_calls: std::sync::atomic::AtomicUsize::new(0),
        }));
        let (mut state2, workspace_form2, imports2) = seed_loaded_workspace_loop(
            ws2,
            Some(vols2),
            None,
            crate::navigation::Screen::VolumesAndChapters,
        );
        state2.set_terminal_size(120, 40);
        let area = Rect::new(0, 0, 120, 40);
        let reports = crate::rendering::ReportContext::default();
        let mut buf = ratatui::buffer::Buffer::empty(area);
        let shell = crate::rendering::render_hybrid_with_reports_and_color_mode(
            &mut buf,
            area,
            &state2,
            None,
            &[],
            None,
            reports,
            false,
        );
        let (nav_x, nav_y) = (shell.sidebar.x..shell.sidebar.right())
            .flat_map(|sx| (shell.sidebar.y..shell.sidebar.bottom()).map(move |sy| (sx, sy)))
            .find(|&(sx, sy)| {
                matches!(
                    crate::rendering::sidebar_hit(area, &state2, reports, sx, sy),
                    Some(crate::rendering::SidebarAction::Navigate(_))
                )
            })
            .expect("sidebar navigation target at 120x40");
        assert!(crate::rendering::topbar_hit(area, &state2, 18, 1).is_some());

        let driver2 = HybridTestDriver::new(
            120,
            40,
            vec![
                None,
                Some(key(KeyCode::F(2), KeyModifiers::NONE)),
                None,
                None,
                Some(key(KeyCode::Char('n'), KeyModifiers::NONE)),
                Some(mouse_click(nav_x, nav_y)),
                Some(key(KeyCode::Char('c'), KeyModifiers::CONTROL)),
            ],
        );
        let edit_frames = driver2.frames.clone();
        assert!(
            run_shell_loop(
                driver2,
                state2,
                workspace_form2,
                imports2,
                UiPreferences::default(),
                DiagnosticStore::default(),
            )
            .is_ok()
        );
        let frames_vec = edit_frames.borrow();
        assert!(
            frames_vec
                .iter()
                .any(|f| f.contains("Đổi tên chương") && f.contains("[Bỏ nháp]")),
            "test precondition: EPUB edit form must open before Sidebar click:\n{}",
            frames_vec.join("\n---\n")
        );
        let final_frame = frames_vec.last().unwrap();
        assert!(
            !final_frame.contains("Tên chương mới:") && !final_frame.contains("[Bỏ nháp]"),
            "CP02-N02: Sidebar navigation click must cancel EPUB editing and switch screen:\n{final_frame}"
        );
    }
}
