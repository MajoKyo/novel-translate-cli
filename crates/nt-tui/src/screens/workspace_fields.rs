use super::*;
use crate::theme::{SymbolMode, SymbolSet, ThemeTokens};
use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Modifier, Style},
    widgets::{Paragraph, Widget, Wrap},
};
use unicode_segmentation::UnicodeSegmentation;

const BROWSE: u16 = 47;
const CONFIRM: u16 = 60;
const FORGET: u16 = 59;
const ACTIONS: u16 = 10;
const HISTORY: u16 = 6;
const PAGE: usize = 3;

fn tail(value: &str, max: u16) -> String {
    let clean: String = value.chars().filter(|c| !c.is_control()).collect();
    if clean.cell_width() <= max {
        return clean;
    }
    let mut width = 3;
    let mut start = clean.len();
    for (idx, g) in clean.grapheme_indices(true).rev() {
        width += g.cell_width();
        if width > max {
            break;
        }
        start = idx;
    }
    format!("...{}", &clean[start..])
}

fn page(control: FormControl) -> usize {
    if let FormControl::Recent(i) = control {
        i / PAGE * PAGE
    } else {
        0
    }
}

impl WorkspaceForm {
    pub(crate) fn sync_history(&mut self, prefs: &crate::ui_prefs::UiPreferences) {
        self.history = prefs
            .recent_workspaces()
            .iter()
            .map(|p| {
                let label = prefs.display_names.get(p).cloned().unwrap_or_else(|| {
                    p.file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned()
                });
                (p.clone(), label)
            })
            .collect();
    }
    pub(crate) fn created_label(&self) -> Option<&str> {
        (!self.display_name.trim().is_empty()).then(|| self.display_name.trim())
    }
    pub(super) fn history_action(&mut self, i: usize, remove: bool) {
        if let Some((path, _)) = self.history.get(i).cloned() {
            if remove {
                self.forget = Some(path);
                self.control = FormControl::Choose;
            } else {
                self.open_recent(&path);
            }
        }
    }
    #[allow(dead_code)] // Retained for unit tests calling the full 11-row form coordinate space directly.
    pub(crate) fn field_click(&mut self, row: u16, col: u16, mode: SymbolMode) -> bool {
        self.field_click_in_bounds(row, col, mode, true)
    }

    pub(crate) fn field_click_in_bounds(
        &mut self,
        row: u16,
        col: u16,
        mode: SymbolMode,
        full_field_layout: bool,
    ) -> bool {
        if !full_field_layout {
            return self.click_with_symbols(row, col, mode);
        }
        let op = match self.status {
            FormStatus::Editing(op) | FormStatus::Failed { operation: op, .. } => op,
            _ => return self.click_with_symbols(row, col, mode),
        };
        match (row, col) {
            (2, BROWSE..) if col < BROWSE + op.browse(mode).cell_width() + 2 => self.choose(op),
            (2, 0..=44) => self.control = FormControl::Path,
            (ACTIONS, 0..=4) => self.dismiss(),
            (ACTIONS, CONFIRM..)
                if col < CONFIRM + op.verb().cell_width() + 2
                    && !self.path_text.trim().is_empty() =>
            {
                self.accept_direct_path();
                self.submit(op);
            }
            (6, _) if op == WorkspaceOperation::Create => self.control = FormControl::Name,
            (HISTORY..=8, _) if op == WorkspaceOperation::Open => {
                let i = page(self.control) + usize::from(row - HISTORY);
                if i >= self.history.len() || col >= FORGET + 4 || col == FORGET - 1 {
                    return false;
                }
                self.history_action(i, col >= FORGET);
            }
            (5, _)
                if op == WorkspaceOperation::Open
                    && self.history.len() > PAGE
                    && matches!(col,52..=58|60..=64) =>
            {
                let pages = self.history.len().div_ceil(PAGE);
                let current = page(self.control) / PAGE;
                self.control = FormControl::Recent(
                    ((current + if col < 60 { pages - 1 } else { 1 }) % pages) * PAGE,
                );
            }
            _ => return false,
        }
        true
    }
}

impl WorkspaceFormSnapshot {
    pub(crate) fn first_label(&self) -> Option<&str> {
        self.history.first().map(|(_, s)| s.as_str())
    }
    pub(crate) fn render_fields(
        &self,
        buf: &mut Buffer,
        area: Rect,
        t: ThemeTokens,
        symbols: SymbolSet,
        no_color: bool,
    ) -> bool {
        if area.width < 68 || area.height < 11 {
            return false;
        }
        if let FormStatus::Pending { operation, .. } = self.status {
            let title = format!(
                "Đang {} workspace{}",
                operation.past_tense(),
                if symbols.ascii { "..." } else { "…" }
            );
            Paragraph::new(title)
                .centered()
                .style(
                    Style::default()
                        .fg(t.color(t.accent_primary, no_color))
                        .add_modifier(Modifier::BOLD),
                )
                .render(Rect::new(area.x, area.y + 4, 68, 1), buf);
            Paragraph::new(tail(&self.path_text, 66))
                .centered()
                .style(Style::default().fg(t.color(t.text_secondary, no_color)))
                .render(Rect::new(area.x, area.y + 6, 68, 1), buf);
            return true;
        }
        let op = match self.status {
            FormStatus::Editing(op) | FormStatus::Failed { operation: op, .. } => op,
            _ => return false,
        };
        let mode = if symbols.ascii {
            SymbolMode::Ascii
        } else {
            SymbolMode::Unicode
        };
        let base = Style::default()
            .fg(t.color(t.text_primary, no_color))
            .bg(t.color(t.surface_elevated, no_color));
        let muted = base.fg(t.color(t.text_muted, no_color));
        let accent = base
            .fg(t.color(t.accent_primary, no_color))
            .add_modifier(Modifier::BOLD);
        let focus = if no_color {
            base.add_modifier(Modifier::REVERSED)
        } else {
            Style::default()
                .fg(t.color(t.selection_fg, no_color))
                .bg(t.color(t.selection_bg, no_color))
                .add_modifier(Modifier::BOLD)
        };
        let field = base
            .bg(t.color(t.bg, no_color))
            .add_modifier(Modifier::UNDERLINED);
        let mut line = |row: u16, col: u16, width: u16, text: &str, style: Style| {
            let rect = Rect::new(area.x + col, area.y + row, width, 1);
            buf.set_style(rect, style);
            Paragraph::new(text).style(style).render(rect, buf);
        };
        let create = op == WorkspaceOperation::Create;
        line(
            0,
            0,
            68,
            if create {
                "Chọn thư mục trống để lưu bộ truyện mới."
            } else {
                "Chọn thư mục workspace hoặc mở từ danh sách gần đây."
            },
            muted,
        );
        line(1, 0, 44, "Đường dẫn thư mục", base);
        let input = |s: &str, placeholder: &str, c: FormControl, width: u16| {
            if self.control == c {
                if s.is_empty() {
                    String::from("_")
                } else {
                    format!("{}_", tail(s, width.saturating_sub(1)))
                }
            } else if s.is_empty() {
                tail(placeholder, width)
            } else {
                tail(s, width)
            }
        };
        line(
            2,
            0,
            45,
            &input(
                &self.path_text,
                "Nhập hoặc dán đường dẫn",
                FormControl::Path,
                45,
            ),
            if self.control == FormControl::Path {
                focus
            } else {
                field
            },
        );
        line(
            2,
            BROWSE,
            21,
            &format!("[{}]", op.browse(mode)),
            if self.control == FormControl::Choose {
                focus
            } else {
                accent
            },
        );
        if create {
            line(
                9,
                0,
                68,
                "Shift+Tab từ nút chọn thư mục để nhập tên truyện",
                muted,
            );
            line(
                5,
                0,
                68,
                "Tên bộ truyện (tùy chọn, chỉ hiển thị trên máy này)",
                base,
            );
            line(
                6,
                0,
                68,
                &input(
                    &self.display_name,
                    "Mặc định dùng tên thư mục",
                    FormControl::Name,
                    68,
                ),
                if self.control == FormControl::Name {
                    focus
                } else {
                    field
                },
            );
        } else if !self.history.is_empty() {
            let start = page(self.control);
            line(
                5,
                0,
                50,
                &format!(
                    "Gần đây   {}/{}    Del: bỏ khỏi lịch sử",
                    start / PAGE + 1,
                    self.history.len().div_ceil(PAGE)
                ),
                muted,
            );
            if self.history.len() > PAGE {
                line(5, 52, 16, "[Trước] [Sau]", accent);
            }
            for (idx, (path, name)) in self.history.iter().enumerate().skip(start).take(PAGE) {
                let y = HISTORY + (idx - start) as u16;
                let missing = matches!(
                    self.status,
                    FormStatus::Failed {
                        error: WorkspaceError::NotFound,
                        ..
                    }
                ) && self.path.as_ref() == Some(path);
                let style = if self.control == FormControl::Recent(idx) {
                    focus
                } else {
                    base
                };
                if missing {
                    line(
                        y,
                        0,
                        22,
                        "! Không tìm thấy",
                        style.fg(t.color(t.error, no_color)),
                    );
                } else {
                    line(y, 0, 22, &tail(name, 21), style);
                }
                line(y, 22, 36, &tail(&path.to_string_lossy(), 35), style);
                line(y, FORGET, 6, "[Bỏ]", muted);
            }
        }
        line(ACTIONS, 0, 5, "[Hủy]", base);
        line(
            ACTIONS,
            8,
            48,
            "Tab đổi ô   Enter chọn   Esc quay lại",
            muted,
        );
        line(
            ACTIONS,
            CONFIRM,
            8,
            &format!("[{}]", op.verb()),
            if self.control == FormControl::Confirm {
                focus
            } else if self.path_text.trim().is_empty() {
                muted
            } else {
                accent
            },
        );
        let error = match &self.status {
            FormStatus::Failed { error, .. } => Some(workspace_error_message(error)),
            _ => self.chooser_error.map(picker_error_message),
        };
        if let Some(msg) = error.or_else(|| {
            (self.control == FormControl::Confirm && self.path_text.trim().is_empty())
                .then_some("Chọn thư mục hoặc nhập đường dẫn trước khi xác nhận.")
        }) {
            Paragraph::new(msg)
                .style(
                    base.fg(t.color(t.error, no_color))
                        .add_modifier(Modifier::BOLD),
                )
                .wrap(Wrap { trim: false })
                .render(Rect::new(area.x, area.y + 3, 68, 2), buf);
        }
        true
    }
}
