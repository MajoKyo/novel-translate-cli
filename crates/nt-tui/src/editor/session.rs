//! Headless shell session for driving the real UI-04 Editor, key router, and renderer offline.

use std::path::PathBuf;
use std::sync::Arc;

use crossterm::event::{
    Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use nt_application::revision::{RevisionId, VolumeId};
use ratatui::buffer::{Buffer, CellWidth};
use ratatui::layout::Rect;

use super::commands::EditorCommands;
use super::render::handle_editor_click;
use super::state::{EditorController, EditorMode};
use crate::input::dispatch_event;
use crate::navigation::Screen;
use crate::rendering::{ReportContext, render_hybrid_with_reports_and_color_mode, shell_areas};
use crate::state::{AppState, ShellFocus};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EditorSessionSnapshot {
    pub screen_title: &'static str,
    pub screen_phase: Option<&'static str>,
    pub composing: bool,
    pub history_open: bool,
    pub sync_open: bool,
    pub save_conflict_open: bool,
    pub text_input_active: bool,
    pub draft_text: Option<String>,
    pub draft_dirty: bool,
    pub draft_version: Option<u64>,
    pub active_chapter_idx: usize,
    pub selected_unit: usize,
    pub current_revision_id: Option<RevisionId>,
    pub status_line: Option<String>,
}

pub struct EditorShellSession {
    state: AppState,
    controller: EditorController,
    width: u16,
    height: u16,
    no_color: Option<bool>,
}

impl EditorShellSession {
    pub fn new(commands: Arc<dyn EditorCommands>) -> Self {
        let mut state = AppState::default();
        state.set_terminal_size(120, 40);
        Self {
            state,
            controller: EditorController::new(commands),
            width: 120,
            height: 40,
            no_color: None,
        }
    }

    pub fn open_volume(
        &mut self,
        workspace_root: PathBuf,
        volume_id: VolumeId,
        chapter_idx: Option<usize>,
    ) {
        self.state.set_workspace_open(true);
        self.state.navigate_to(Screen::JapaneseVietnameseEditor);
        self.state.set_shell_focus(ShellFocus::Main);
        self.controller
            .ensure_active_volume(Some(&workspace_root), Some(&volume_id), chapter_idx);
    }

    pub fn set_ascii_mode(&mut self, ascii: bool) {
        self.state.set_symbol_mode(if ascii {
            crate::theme::SymbolMode::Ascii
        } else {
            crate::theme::SymbolMode::Unicode
        });
    }

    pub fn set_theme_variant(&mut self, idx: usize, no_color: bool) {
        let variants = [
            crate::theme::ThemeId::StarlightLibrary,
            crate::theme::ThemeId::SakuraDream,
            crate::theme::ThemeId::MoonlightArchive,
        ];
        self.state.set_theme(variants[idx % variants.len()]);
        self.no_color = Some(no_color);
    }

    pub fn switch_chapter(&mut self, chapter_idx: usize) {
        self.controller.set_chapter_index(chapter_idx);
    }

    pub fn poll(&mut self) -> bool {
        self.controller.poll_worker()
    }

    pub fn send_key(&mut self, code: KeyCode, modifiers: KeyModifiers) {
        self.sync_input_flag();
        let event = Event::Key(KeyEvent::new_with_kind(
            code,
            modifiers,
            KeyEventKind::Press,
        ));
        let editor_owns = self.state.current_screen() == Screen::JapaneseVietnameseEditor
            && (self.state.shell_focus() == ShellFocus::Main
                || self.controller.captures_shell_input());
        let focused =
            editor_owns.then_some(&mut self.controller as &mut dyn crate::input::EventLayer);
        let _ = dispatch_event(&mut self.state, &event, None, focused);
        self.sync_input_flag();
    }

    pub fn send_mouse_click(&mut self, width: u16, height: u16, x: u16, y: u16) -> bool {
        self.width = width;
        self.height = height;
        self.state.set_terminal_size(width, height);
        let area = Rect::new(0, 0, width, height);
        let shell = shell_areas(area, &self.state, self.state.workspace_open());
        if self.state.current_screen() == Screen::JapaneseVietnameseEditor
            && shell.main.contains((x, y).into())
        {
            self.state.set_shell_focus(ShellFocus::Main);
            let handled = handle_editor_click(shell.main, &mut self.controller, x, y);
            self.sync_input_flag();
            return handled;
        }
        let mouse = MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: x,
            row: y,
            modifiers: KeyModifiers::NONE,
        };
        let event = Event::Mouse(mouse);
        let _ = dispatch_event(&mut self.state, &event, None, None);
        self.sync_input_flag();
        false
    }

    pub fn render(&mut self, width: u16, height: u16) -> String {
        self.width = width;
        self.height = height;
        self.state.set_terminal_size(width, height);
        self.sync_input_flag();
        let area = Rect::new(0, 0, width, height);
        let mut buffer = Buffer::empty(area);
        let reports = ReportContext {
            diagnostics: None,
            stats: None,
            sidebar: None,
            editor: Some(&self.controller),
        };
        render_hybrid_with_reports_and_color_mode(
            &mut buffer,
            area,
            &self.state,
            None,
            &[],
            None,
            reports,
            self.no_color.unwrap_or(false),
        );
        buffer_to_string(&buffer, area)
    }

    pub fn snapshot(&self) -> EditorSessionSnapshot {
        let draft = self.controller.active_draft();
        let unit = self.controller.active_unit();
        let doc = self.controller.current_doc_ui();
        EditorSessionSnapshot {
            screen_title: self.state.current_screen().title(),
            screen_phase: self.state.current_screen().phase(),
            composing: self.controller.mode() == EditorMode::Compose,
            history_open: self.controller.mode() == EditorMode::History,
            sync_open: self.controller.mode() == EditorMode::SyncModal,
            save_conflict_open: self.controller.mode() == EditorMode::SaveConflict,
            text_input_active: self.state.text_input_active(),
            draft_text: draft.as_ref().map(|d| d.text.clone()),
            draft_dirty: draft.as_ref().is_some_and(|d| d.dirty),
            draft_version: draft.as_ref().map(|d| d.version),
            active_chapter_idx: self.controller.active_chapter_idx(),
            selected_unit: doc.selected_unit,
            current_revision_id: unit.and_then(|u| u.current_revision_id.clone()),
            status_line: self
                .controller
                .sync_modal()
                .and_then(|m| m.status.clone())
                .or_else(|| self.controller.status_line().map(str::to_owned)),
        }
    }

    fn sync_input_flag(&mut self) {
        let active = self.state.current_screen() == Screen::JapaneseVietnameseEditor
            && self.controller.captures_shell_input();
        self.state.set_text_input_active(active);
    }
}

fn buffer_to_string(buffer: &Buffer, area: Rect) -> String {
    let mut lines = Vec::with_capacity(usize::from(area.height));
    for y in area.y..area.bottom() {
        let mut row = String::new();
        let mut x = area.x;
        while x < area.right() {
            let sym = buffer[(x, y)].symbol();
            row.push_str(sym);
            let step = sym.cell_width().max(1);
            x = x.saturating_add(step);
        }
        lines.push(row.trim_end().to_owned());
    }
    lines.join("\n")
}
