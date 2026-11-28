use super::*;
use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::buffer::{Buffer, CellWidth};
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::Line;
use ratatui::widgets::{Block, Borders, Clear, Paragraph, Widget, Wrap};
use unicode_segmentation::UnicodeSegmentation;

pub(crate) struct BrowserFrame {
    ready: bool,
    title: String,
    summary: String,
    notice: String,
    mode_title: String,
    tree: Vec<(String, BookEntryId)>,
    tree_selected: usize,
    rows: Vec<content::Row>,
    selected: usize,
    scroll: usize,
    tree_scroll: usize,
    tree_focus: bool,
    footer: String,
    help: String,
}

fn layout(area: Rect) -> (Rect, Rect, Rect, Rect, Rect, Rect) {
    let toolbar = Rect::new(area.x, area.y + 5, area.width, 1);
    let notice = Rect::new(area.x, area.y + 4, area.width, 1);
    let body = Rect::new(
        area.x,
        area.y + 6,
        area.width,
        area.height.saturating_sub(7),
    );
    let tree = if area.width >= 120 {
        Rect::new(body.x, body.y, (area.width / 3).clamp(28, 42), body.height)
    } else {
        Rect::default()
    };
    let detail = Rect::new(
        body.x + tree.width,
        body.y,
        body.width.saturating_sub(tree.width),
        body.height,
    );
    let footer = Rect::new(area.x, area.bottom().saturating_sub(1), area.width, 1);
    (toolbar, notice, body, tree, detail, footer)
}

fn fitted(text: &str, width: u16) -> String {
    let mut used = 0;
    let mut output = String::new();
    for grapheme in text.graphemes(true) {
        let size = grapheme.cell_width();
        if used + size > width {
            break;
        }
        output.push_str(grapheme);
        used += size;
    }
    output
}

fn reveal(selected: usize, scroll: usize, height: usize) -> usize {
    if selected < scroll {
        selected
    } else if selected >= scroll.saturating_add(height) {
        selected.saturating_sub(height.saturating_sub(1))
    } else {
        scroll
    }
}

fn button_rects(area: Rect, ready: bool) -> Vec<(Rect, Action, &'static str)> {
    let (toolbar, ..) = layout(area);
    let mut x = toolbar.x;
    let mut output = Vec::new();
    for (label, action) in [
        ("[＋ Nhập tập truyện]", Action::Import),
        ("[Ảnh toàn tập]", Action::Images(None)),
        ("[Cần xem lại]", Action::Issues),
        ("[Thao tác khác]", Action::More),
        ("[Đọc lại]", Action::Retry),
    ] {
        if !ready && !matches!(action, Action::Import | Action::Retry) {
            continue;
        }
        let width = label.cell_width();
        if x + width <= toolbar.right() {
            output.push((Rect::new(x, toolbar.y, width, 1), action, label));
        }
        x = x.saturating_add(width + 1);
    }
    output
}

impl Browser {
    pub fn frame(&mut self, area: Rect) -> BrowserFrame {
        let (_, _, _, _, detail, _) = layout(area);
        let mode = if area.width >= 120 && self.place.mode == Mode::Tree {
            self.place.tree.map_or(Mode::Tree, Mode::Entry)
        } else {
            self.place.mode
        };
        let width = detail.width.saturating_sub(4).max(1);
        let rows = content::rows(self, width, mode);
        let resized = self.width != width;
        let height = usize::from(detail.height.saturating_sub(2)).max(1);
        if resized && matches!(self.place.mode, Mode::Read(_)) {
            self.place.cursor = rows
                .iter()
                .position(|row| row.unit == self.place.anchor)
                .or_else(|| rows.iter().rposition(|row| row.unit < self.place.anchor))
                .unwrap_or(0);
        }
        self.width = width;
        self.place.cursor = self.place.cursor.min(rows.len().saturating_sub(1));
        self.place.scroll = self.place.scroll.min(rows.len().saturating_sub(height));
        if resized && matches!(self.place.mode, Mode::Read(_)) {
            self.place.scroll = reveal(self.place.cursor, self.place.scroll, height);
        }
        let ids = content::tree(self);
        let tree_selected = ids
            .iter()
            .position(|id| Some(*id) == self.place.tree)
            .unwrap_or(0);
        self.place.tree_scroll = self.place.tree_scroll.min(ids.len().saturating_sub(height));
        if self.place.mode == Mode::Tree && area.width < 120 {
            self.place.cursor = tree_selected;
        }
        let tree = self
            .outline
            .as_ref()
            .map(|outline| {
                ids.iter()
                    .map(|id| (content::entry_label(outline, &outline.entries[id.0]), *id))
                    .collect()
            })
            .unwrap_or_default();
        let summary = self.outline.as_ref().map_or_else(
            || {
                if self.just_imported && self.error.is_some() {
                    "Đã nhập tập · Chưa đọc lại được mục lục".into()
                } else if self.just_imported {
                    "Đã nhập tập · Đang đọc mục lục…".into()
                } else if self.pending.is_some() || !self.catalog_ready {
                    "Đang đọc mục lục…".into()
                } else {
                    "Tập và chương".into()
                }
            },
            |outline| {
                format!(
                    "{} · {} chương chính · {} ảnh · {} ghi nhận cần xem lại",
                    if self.just_imported {
                        "Đã nhập tập"
                    } else {
                        "Đang xem"
                    },
                    outline.main_chapters,
                    outline.images.len(),
                    outline.issue_records
                )
            },
        );
        let mode_title = match self.place.mode {
            Mode::Tree => "Mục lục".into(),
            Mode::Entry(id) | Mode::Read(id) => self
                .outline
                .as_ref()
                .and_then(|outline| outline.entries.get(id.0))
                .map(|entry| entry.title.clone())
                .unwrap_or_default(),
            Mode::Images(Some(_)) => "Ảnh trong chương".into(),
            Mode::Images(None) => "Ảnh toàn tập".into(),
            Mode::Image(_) => "Thông tin ảnh gốc".into(),
            Mode::Uses(_) => "Vị trí ảnh trong nguyên tác".into(),
            Mode::Issues => "Cần xem lại".into(),
            Mode::Issue(_) => "Xem lý do".into(),
            Mode::More => "Thao tác khác".into(),
        };
        let in_tree = self.place.tree_focus && area.width >= 120 || self.place.mode == Mode::Tree;
        let (scroll, total) = if in_tree {
            (self.place.tree_scroll, ids.len())
        } else {
            (self.place.scroll, rows.len())
        };
        let page_hint = match (scroll > 0, scroll < total.saturating_sub(height)) {
            (true, true) => " · PgUp/PgDn Cuộn",
            (true, false) => " · PgUp Cuộn",
            (false, true) => " · PgDn Cuộn",
            (false, false) => "",
        };
        let selection_visible = if in_tree {
            (scroll..scroll.saturating_add(height)).contains(&tree_selected) && !ids.is_empty()
        } else {
            (scroll..scroll.saturating_add(height)).contains(&self.place.cursor)
                && rows
                    .get(self.place.cursor)
                    .is_some_and(|row| row.action.is_some())
        };
        let activate_hint = if selection_visible {
            " · Enter Mở"
        } else {
            ""
        };
        let footer = format!("↑↓ Chọn{activate_hint}{page_hint} · Esc Lùi · F1 Giúp");
        let help = format!(
            "{mode_title}\n\n{footer}\nI: Nhập EPUB bằng hộp chọn tệp. A: Ảnh toàn tập. V: Các ghi nhận cần xem lại. F2: Thao tác khác. R: Đọc lại nguồn đã lưu.\n\nChọn một chương để Đọc chương hoặc xem Ảnh trong chương. Chọn ảnh dùng nhiều lần để chọn đúng vị trí. Các ghi nhận có liên kết nguồn khi đã định vị được; ghi nhận cấp tập giải thích phần chưa rõ.\n\nThao tác khác mở các bản nháp/phạm vi/phân loại và chỉnh chương. Xem trước rồi xác nhận riêng mới lưu. Esc chỉ quay lại. Tab từ vùng bên phải đi tới Thoát và Điều hướng.\n\nCtrl+C: Thoát ứng dụng. Esc: Đóng trợ giúp."
        );
        let notice = if let Some(error) = &self.error {
            format!("{} · R: Đọc lại nguồn đã lưu", error.message())
        } else if self.pending.is_some() {
            "Đang đọc dữ liệu…".into()
        } else if !self.status.is_empty() {
            self.status.clone()
        } else if !self.notice.is_empty() {
            self.notice.clone()
        } else if let Some(outline) = &self.outline
            && outline.provisional_chapters > 0
        {
            format!(
                "{} chương còn tạm: cần đối chiếu phân loại và điểm đầu/cuối.",
                outline.provisional_chapters
            )
        } else {
            String::new()
        };
        BrowserFrame {
            ready: self.context().is_some(),
            title: self.title.clone(),
            summary,
            notice,
            mode_title,
            tree,
            tree_selected,
            rows,
            selected: self.place.cursor,
            scroll: if self.place.mode == Mode::Tree && area.width < 120 {
                self.place.tree_scroll
            } else {
                self.place.scroll
            },
            tree_scroll: self.place.tree_scroll,
            tree_focus: self.place.tree_focus,
            footer,
            help,
        }
    }

    pub fn key(&mut self, key: KeyEvent, area: Rect) -> Option<Effect> {
        if key.modifiers != KeyModifiers::NONE && key.modifiers != KeyModifiers::SHIFT {
            return None;
        }
        if !matches!(key.kind, KeyEventKind::Press | KeyEventKind::Repeat) {
            return Some(Effect::None);
        }
        if key.kind == KeyEventKind::Repeat && !matches!(key.code, KeyCode::Up | KeyCode::Down) {
            return Some(Effect::None);
        }
        let frame = self.frame(area);
        let height = usize::from(layout(area).4.height.saturating_sub(2)).max(1);
        let in_tree = self.place.tree_focus && area.width >= 120 || self.place.mode == Mode::Tree;
        match key.code {
            KeyCode::Tab if self.place.tree_focus => {
                self.place.tree_focus = false;
                if self.place.mode == Mode::Tree
                    && let Some(entry) = self.place.tree
                {
                    self.push(Mode::Entry(entry));
                }
                Some(Effect::None)
            }
            KeyCode::BackTab if !self.place.tree_focus && area.width >= 120 => {
                self.place.tree_focus = true;
                Some(Effect::None)
            }
            KeyCode::Tab | KeyCode::BackTab => None,
            KeyCode::Left | KeyCode::Right if !self.catalog_ready => Some(Effect::None),
            KeyCode::Up | KeyCode::Down => {
                if in_tree {
                    let ids = content::tree(self);
                    if !ids.is_empty() {
                        let at = ids
                            .iter()
                            .position(|id| Some(*id) == self.place.tree)
                            .unwrap_or(0);
                        let last_visible = self.place.tree_scroll.saturating_add(height - 1);
                        let at = if !(self.place.tree_scroll..=last_visible).contains(&at) {
                            at.clamp(self.place.tree_scroll, last_visible.min(ids.len() - 1))
                        } else if key.code == KeyCode::Down {
                            (at + 1).min(ids.len() - 1)
                        } else {
                            at.saturating_sub(1)
                        };
                        self.place.tree = Some(ids[at]);
                        self.place.tree_scroll = reveal(at, self.place.tree_scroll, height);
                        if self.place.mode == Mode::Tree {
                            self.place.cursor = at;
                        }
                    }
                } else {
                    let last_visible = self
                        .place
                        .scroll
                        .saturating_add(height - 1)
                        .min(frame.rows.len().saturating_sub(1));
                    self.place.cursor = if self.place.cursor < self.place.scroll
                        || self.place.cursor > last_visible
                    {
                        self.place.cursor.clamp(self.place.scroll, last_visible)
                    } else if key.code == KeyCode::Down {
                        (self.place.cursor + 1).min(frame.rows.len().saturating_sub(1))
                    } else {
                        self.place.cursor.saturating_sub(1)
                    };
                    self.place.scroll = reveal(self.place.cursor, self.place.scroll, height);
                    if let Some(row) = frame.rows.get(self.place.cursor) {
                        self.place.anchor = row.unit;
                    }
                }
                Some(Effect::None)
            }
            KeyCode::Enter => {
                if in_tree {
                    if !(frame.tree_scroll..frame.tree_scroll.saturating_add(height))
                        .contains(&frame.tree_selected)
                    {
                        return Some(Effect::None);
                    }
                    Some(
                        self.place
                            .tree
                            .map_or(Effect::None, |entry| self.action(Action::Entry(entry))),
                    )
                } else {
                    if !(frame.scroll..frame.scroll.saturating_add(height))
                        .contains(&self.place.cursor)
                    {
                        return Some(Effect::None);
                    }
                    Some(
                        frame
                            .rows
                            .get(self.place.cursor)
                            .and_then(|row| row.action.clone())
                            .map_or(Effect::None, |action| self.action(action)),
                    )
                }
            }
            KeyCode::Esc if self.place.mode == Mode::Tree && self.back.is_empty() => {
                Some(Effect::LeaveFocus)
            }
            KeyCode::Esc => Some(self.action(Action::Back)),
            KeyCode::PageDown | KeyCode::PageUp => {
                let (scroll, total) = if in_tree {
                    (&mut self.place.tree_scroll, frame.tree.len())
                } else {
                    (&mut self.place.scroll, frame.rows.len())
                };
                *scroll = if key.code == KeyCode::PageDown {
                    scroll
                        .saturating_add(height)
                        .min(total.saturating_sub(height))
                } else {
                    scroll.saturating_sub(height)
                };
                if !in_tree
                    && matches!(self.place.mode, Mode::Read(_))
                    && let Some(row) = frame.rows.get(*scroll)
                {
                    self.place.anchor = row.unit;
                }
                Some(Effect::None)
            }
            KeyCode::Char('i' | 'I') => Some(Effect::Import),
            KeyCode::Char('r' | 'R') => Some(self.action(Action::Retry)),
            KeyCode::Char('a' | 'A') => Some(self.action(Action::Images(None))),
            KeyCode::Char('v' | 'V') => Some(self.action(Action::Issues)),
            KeyCode::F(2) => Some(self.action(Action::More)),
            KeyCode::Char(key) if "pbnmsdk".contains(key.to_ascii_lowercase()) => {
                Some(self.action(Action::Edit(key.to_ascii_lowercase())))
            }
            _ => None,
        }
    }
}

impl BrowserFrame {
    pub fn hit(&self, area: Rect, x: u16, y: u16) -> Option<Action> {
        if area.width < 80 || area.height < 24 {
            return None;
        }
        let footer = layout(area).5;
        if Rect::new(footer.right().saturating_sub(9), footer.y, 9, 1).contains((x, y).into()) {
            return Some(Action::Exit);
        }
        for (rect, action, _) in button_rects(area, self.ready) {
            if rect.contains((x, y).into()) {
                return Some(action);
            }
        }
        let (_, _, body, tree, detail, _) = layout(area);
        if area.width >= 120 && tree.contains((x, y).into()) {
            let inner = Block::default().borders(Borders::ALL).inner(tree);
            if inner.contains((x, y).into()) {
                let index = self.tree_scroll + usize::from(y - inner.y);
                return self.tree.get(index).map(|(_, id)| Action::Entry(*id));
            }
        }
        let target = if area.width < 120 { body } else { detail };
        let inner = Block::default().borders(Borders::ALL).inner(target);
        if inner.contains((x, y).into()) {
            let index = self.scroll + usize::from(y - inner.y);
            return self.rows.get(index).map(|row| {
                if row.action.is_some() {
                    Action::Activate(index)
                } else {
                    Action::Select(index)
                }
            });
        }
        None
    }

    pub fn render(&self, buffer: &mut Buffer, area: Rect, state: &crate::state::AppState) {
        if area.width < 80 || area.height < 24 {
            crate::rendering::render(buffer, area, state);
            return;
        }
        let header = Rect::new(area.x, area.y, area.width, 3);
        Paragraph::new("Novel Translate")
            .block(Block::default().borders(Borders::BOTTOM))
            .render(header, buffer);
        Paragraph::new(fitted(&self.title, area.width))
            .render(Rect::new(area.x, area.y + 1, area.width, 1), buffer);
        Paragraph::new(fitted(&self.summary, area.width))
            .render(Rect::new(area.x, area.y + 3, area.width, 1), buffer);
        let (_, notice, body, tree, detail, footer) = layout(area);
        Paragraph::new(fitted(&self.notice, notice.width)).render(notice, buffer);
        for (rect, _, label) in button_rects(area, self.ready) {
            Paragraph::new(label).render(rect, buffer);
        }
        if area.width >= 120 {
            let block = Block::default().borders(Borders::ALL).title("Mục lục");
            let inner = block.inner(tree);
            block.render(tree, buffer);
            let start = self.tree_scroll;
            for (index, (text, _)) in self
                .tree
                .iter()
                .enumerate()
                .skip(start)
                .take(usize::from(inner.height))
            {
                let selected = index == self.tree_selected;
                let style = if selected
                    && self.tree_focus
                    && state.focus_region() == crate::state::FocusRegion::Workspace
                {
                    Style::default().add_modifier(Modifier::REVERSED)
                } else {
                    Style::default()
                };
                Paragraph::new(fitted(
                    &format!("{} {text}", if selected { "›" } else { " " }),
                    inner.width,
                ))
                .style(style)
                .render(
                    Rect::new(inner.x, inner.y + (index - start) as u16, inner.width, 1),
                    buffer,
                );
            }
        }
        let target = if area.width < 120 { body } else { detail };
        let block = Block::default()
            .borders(Borders::ALL)
            .title(Line::from(self.mode_title.clone()));
        let inner = block.inner(target);
        block.render(target, buffer);
        let start = self.scroll;
        for (index, row) in self
            .rows
            .iter()
            .enumerate()
            .skip(start)
            .take(usize::from(inner.height))
        {
            let selected = index == self.selected;
            let style = if selected
                && (!self.tree_focus || area.width < 120)
                && state.focus_region() == crate::state::FocusRegion::Workspace
            {
                Style::default().add_modifier(Modifier::REVERSED)
            } else {
                Style::default()
            };
            Paragraph::new(fitted(
                &format!("{} {}", if selected { "›" } else { " " }, row.text),
                inner.width,
            ))
            .style(style)
            .render(
                Rect::new(inner.x, inner.y + (index - start) as u16, inner.width, 1),
                buffer,
            );
        }
        Paragraph::new(fitted(&self.footer, footer.width.saturating_sub(9))).render(footer, buffer);
        let exit = Rect::new(footer.right().saturating_sub(9), footer.y, 9, 1);
        Paragraph::new("[Thoát]")
            .style(if state.focus_region() == crate::state::FocusRegion::Exit {
                Style::default().add_modifier(Modifier::REVERSED)
            } else {
                Style::default()
            })
            .render(exit, buffer);
        if state.help_open() {
            Clear.render(footer, buffer);
            Paragraph::new("Esc: Đóng trợ giúp · Ctrl+C: Thoát").render(footer, buffer);
            Clear.render(body, buffer);
            Paragraph::new(self.help.as_str())
                .wrap(Wrap { trim: false })
                .block(
                    Block::default()
                        .borders(Borders::ALL)
                        .title("Trợ giúp theo mục đang mở"),
                )
                .render(body, buffer);
        }
    }
}
