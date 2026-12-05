use super::*;
use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::buffer::{Buffer, CellWidth};
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::Line;
use ratatui::widgets::{Block, Borders, Clear, Paragraph, Widget, Wrap};
use unicode_segmentation::UnicodeSegmentation;

#[derive(Clone, Debug)]
pub(crate) struct CoverPanel {
    pub(crate) meta_rect: Rect,
    pub(crate) meta_lines: Vec<String>,
    pub(crate) list_y_offset: u16,
}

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
    cover_panel: Option<CoverPanel>,
    viewer: Option<crate::image_viewer::ViewerFrame>,
    image_count: Option<usize>,
    has_cover: bool,
    volume_count: usize,
    cover_focus: bool,
}

pub(crate) fn cover_viewport(
    area: Rect,
    ready: bool,
    mode: Mode,
) -> Option<crate::cover_images::ViewportRect> {
    if !ready || area.width < 80 || area.height < 24 || !matches!(mode, Mode::Tree | Mode::Entry(_))
    {
        return None;
    }
    let (_, _, body, _, detail, _) = layout(area);
    let target = if area.width < 120 { body } else { detail };
    let inner = Block::default().borders(Borders::ALL).inner(target);
    let cover_h = if area.width >= 120 {
        8.min(inner.height.saturating_sub(6))
    } else {
        6.min(inner.height.saturating_sub(6))
    };
    let cover_w = if area.width >= 120 {
        20.min(inner.width.saturating_sub(24))
    } else {
        14.min(inner.width.saturating_sub(24))
    };
    if cover_w < 8 || cover_h < 4 {
        return None;
    }
    crate::cover_images::ViewportRect::new(inner.x, inner.y, cover_w, cover_h)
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

fn button_rects(
    area: Rect,
    ready: bool,
    image_count: Option<usize>,
) -> Vec<(Rect, Action, String)> {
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
        let label = if matches!(action, Action::Images(None))
            && let Some(image_count) = image_count
        {
            format!("[Ảnh toàn tập ({image_count})]")
        } else {
            label.to_owned()
        };
        let width = label.cell_width();
        if x + width <= toolbar.right() {
            output.push((Rect::new(x, toolbar.y, width, 1), action, label));
        }
        x = x.saturating_add(width + 1);
    }
    output
}

fn volume_button_rects(area: Rect, volume_count: usize) -> Vec<(Rect, Action, &'static str)> {
    if volume_count <= 1 || area.width < 80 {
        return Vec::new();
    }
    let next_label = "[Tập ▶]";
    let prev_label = "[◀ Tập]";
    let next_w = next_label.cell_width();
    let prev_w = prev_label.cell_width();
    let y = area.y + 1;
    let next_x = area.right().saturating_sub(next_w);
    let prev_x = next_x.saturating_sub(prev_w + 1);
    vec![
        (
            Rect::new(prev_x, y, prev_w, 1),
            Action::PreviousVolume,
            prev_label,
        ),
        (
            Rect::new(next_x, y, next_w, 1),
            Action::NextVolume,
            next_label,
        ),
    ]
}

fn footer_action_rects(area: Rect, footer_text: &str) -> Vec<(Rect, Action)> {
    let footer = layout(area).5;
    let mut actions = vec![(
        Rect::new(footer.right().saturating_sub(9), footer.y, 9, 1),
        Action::Exit,
    )];
    let visible = fitted(footer_text, footer.width.saturating_sub(9));
    for (label, action) in [("Esc Lùi", Action::Back), ("F1 Giúp", Action::Help)] {
        if let Some(offset) = visible.find(label) {
            let start = footer.x.saturating_add(visible[..offset].cell_width());
            actions.push((Rect::new(start, footer.y, label.cell_width(), 1), action));
        }
    }
    actions
}

impl Browser {
    pub fn frame(&mut self, area: Rect) -> BrowserFrame {
        self.area_width = area.width;
        if let Some(viewer) = self.viewer_frame() {
            return BrowserFrame {
                ready: true,
                title: String::new(),
                summary: String::new(),
                notice: String::new(),
                mode_title: String::new(),
                tree: Vec::new(),
                tree_selected: 0,
                rows: Vec::new(),
                selected: 0,
                scroll: 0,
                tree_scroll: 0,
                tree_focus: false,
                footer: String::new(),
                help: String::new(),
                cover_panel: None,
                viewer: Some(viewer),
                image_count: Some(self.image_count()),
                has_cover: false,
                volume_count: self.volume_count,
                cover_focus: false,
            };
        }
        let (_, _, body, tree, detail, _) = layout(area);
        let mode = if area.width >= 120 && self.place.mode == Mode::Tree {
            self.place.tree.map_or(Mode::Tree, Mode::Entry)
        } else {
            self.place.mode
        };
        let target = if area.width < 120 { body } else { detail };
        let detail_inner = Block::default().borders(Borders::ALL).inner(target);
        let tree_inner = Block::default().borders(Borders::ALL).inner(tree);
        let ready = self.context().is_some();
        let cover_vp = cover_viewport(area, ready, mode);
        let list_y_offset = cover_vp.map_or(0, |vp| vp.height());
        let width = detail.width.saturating_sub(4).max(1);
        let rows = content::rows(self, width, mode);
        let resized = self.width != width;
        let height = usize::from(detail_inner.height.saturating_sub(list_y_offset)).max(1);
        let tree_height = if area.width >= 120 {
            usize::from(tree_inner.height).max(1)
        } else {
            height
        };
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
        self.place.tree_scroll = self
            .place
            .tree_scroll
            .min(ids.len().saturating_sub(tree_height));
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
                    self.image_count(),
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
            Mode::Image(_) | Mode::UnavailableImage(_) => "Thông tin ảnh gốc".into(),
            Mode::Uses(_) => "Vị trí ảnh trong nguyên tác".into(),
            Mode::Issues => "Cần xem lại".into(),
            Mode::Issue(_) => "Xem lý do".into(),
            Mode::More => "Thao tác khác".into(),
        };
        let in_tree = self.place.tree_focus && area.width >= 120 || self.place.mode == Mode::Tree;
        let pane_height = if in_tree && area.width >= 120 {
            tree_height
        } else {
            height
        };
        let (scroll, total) = if in_tree {
            (self.place.tree_scroll, ids.len())
        } else {
            (self.place.scroll, rows.len())
        };
        let page_hint = match (scroll > 0, scroll < total.saturating_sub(pane_height)) {
            (true, true) => " · PgUp/PgDn Cuộn",
            (true, false) => " · PgUp Cuộn",
            (false, true) => " · PgDn Cuộn",
            (false, false) => "",
        };
        let selection_visible = if in_tree {
            (scroll..scroll.saturating_add(pane_height)).contains(&tree_selected) && !ids.is_empty()
        } else {
            (scroll..scroll.saturating_add(pane_height)).contains(&self.place.cursor)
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
        let cover_panel = cover_vp.map(|viewport| {
            let meta_x = viewport
                .x()
                .saturating_add(viewport.width())
                .saturating_add(1);
            let meta_w = detail_inner.right().saturating_sub(meta_x);
            let meta_rect = Rect::new(meta_x, viewport.y(), meta_w, viewport.height());
            let mut meta_lines = vec![
                fitted(&format!("Tập: {}", self.title), meta_w),
                fitted(&summary, meta_w),
            ];
            let mut status_line = String::new();
            let mut status_width = 0;
            for word in self.cover_status.split_whitespace() {
                let word_width = word.cell_width();
                if !status_line.is_empty() {
                    if status_width + 1 + word_width > meta_w {
                        meta_lines.push(std::mem::take(&mut status_line));
                        status_width = 0;
                    } else {
                        status_line.push(' ');
                        status_width += 1;
                    }
                }
                status_line.push_str(word);
                status_width += word_width;
            }
            if !status_line.is_empty() {
                meta_lines.push(status_line);
            }
            let hint = if self.has_cover_control() {
                if self.place.cover_focus {
                    "› Bìa [Enter: Xem lớn] · A: Ảnh toàn tập"
                } else {
                    "C: Chọn bìa · A: Ảnh toàn tập · Esc Lùi"
                }
            } else {
                "[A] Ảnh toàn tập · Esc Lùi"
            };
            meta_lines.push(fitted(hint, meta_w));
            CoverPanel {
                meta_rect,
                meta_lines,
                list_y_offset,
            }
        });
        BrowserFrame {
            ready,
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
            cover_panel,
            viewer: None,
            image_count: self
                .image_catalog
                .as_ref()
                .map(|catalog| catalog.entries.len()),
            has_cover: self.has_cover_control(),
            volume_count: self.volume_count,
            cover_focus: self.place.cover_focus,
        }
    }

    pub fn scroll_wheel(&mut self, area: Rect, x: u16, y: u16, down: bool) -> bool {
        const WHEEL_LINES: usize = 3;
        if area.width < 80 || area.height < 24 || self.viewer_frame().is_some() {
            return false;
        }
        let frame = self.frame(area);
        let (_, _, body, tree, detail, _) = layout(area);
        let step = |current: usize, max: usize| {
            if down {
                current.saturating_add(WHEEL_LINES).min(max)
            } else {
                current.saturating_sub(WHEEL_LINES)
            }
        };
        if area.width >= 120 {
            let tree_inner = Block::default().borders(Borders::ALL).inner(tree);
            if tree_inner.contains((x, y).into()) {
                let tree_height = usize::from(tree_inner.height).max(1);
                let max_scroll = frame.tree.len().saturating_sub(tree_height);
                let next = step(self.place.tree_scroll, max_scroll);
                let changed = next != self.place.tree_scroll;
                self.place.tree_scroll = next;
                return changed;
            }
        }
        let target = if area.width < 120 { body } else { detail };
        let inner = Block::default().borders(Borders::ALL).inner(target);
        let list_offset = frame.cover_panel.as_ref().map_or(0, |p| p.list_y_offset);
        let list_rect = Rect::new(
            inner.x,
            inner.y.saturating_add(list_offset),
            inner.width,
            inner.height.saturating_sub(list_offset),
        );
        if list_rect.contains((x, y).into()) {
            let list_height = usize::from(list_rect.height).max(1);
            let max_scroll = frame.rows.len().saturating_sub(list_height);
            if self.place.mode == Mode::Tree && area.width < 120 {
                let next = step(self.place.tree_scroll, max_scroll);
                let changed = next != self.place.tree_scroll;
                self.place.tree_scroll = next;
                return changed;
            }
            let next = step(self.place.scroll, max_scroll);
            let changed = next != self.place.scroll;
            self.place.scroll = next;
            if changed
                && matches!(self.place.mode, Mode::Read(_))
                && let Some(row) = frame.rows.get(next)
            {
                self.place.anchor = row.unit;
            }
            return changed;
        }
        false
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
        if self.viewer_frame().is_some() {
            let action = match key.code {
                KeyCode::Left => Some(Action::PreviousImage),
                KeyCode::Right => Some(Action::NextImage),
                KeyCode::Esc => Some(Action::Back),
                KeyCode::Char('o' | 'O') => Some(Action::ImageAction(
                    crate::image_actions::ImageAction::Reveal,
                )),
                KeyCode::Char('s' | 'S') => Some(Action::ImageAction(
                    crate::image_actions::ImageAction::SaveCopy,
                )),
                KeyCode::Char('u' | 'U') => {
                    if let Mode::Image(id) = self.place.mode {
                        Some(Action::Uses(id))
                    } else {
                        None
                    }
                }
                KeyCode::Char('g' | 'G') => self.place.image_use.map(Action::Occurrence),
                KeyCode::F(1) => return None,
                _ => return Some(Effect::None),
            };
            return Some(action.map_or(Effect::None, |action| self.action(action)));
        }
        let frame = self.frame(area);
        if self.place.cover_focus {
            match key.code {
                KeyCode::Enter => return Some(self.action(Action::Cover)),
                KeyCode::Tab => {
                    self.place.cover_focus = false;
                    if self.place.mode == Mode::Tree
                        && let Some(entry) = self.place.tree
                    {
                        self.push(Mode::Entry(entry));
                    }
                    self.place.tree_focus = false;
                    return Some(Effect::None);
                }
                KeyCode::BackTab => {
                    self.place.cover_focus = false;
                    self.place.tree_focus = true;
                    return Some(Effect::None);
                }
                KeyCode::Up | KeyCode::Down | KeyCode::Left | KeyCode::Right => {
                    return Some(Effect::None);
                }
                _ => {}
            }
        }
        let detail_offset = frame.cover_panel.as_ref().map_or(0, |p| p.list_y_offset);
        let in_tree = self.place.tree_focus && area.width >= 120 || self.place.mode == Mode::Tree;
        let pane_rect = if in_tree && area.width >= 120 {
            layout(area).3
        } else {
            layout(area).4
        };
        let pane_offset = if in_tree && area.width >= 120 {
            0
        } else {
            detail_offset
        };
        let height = usize::from(
            pane_rect
                .height
                .saturating_sub(2)
                .saturating_sub(pane_offset),
        )
        .max(1);
        match key.code {
            KeyCode::Char('c' | 'C') if self.has_cover_control() && frame.cover_panel.is_some() => {
                self.place.cover_focus = true;
                self.place.tree_focus = false;
                Some(Effect::None)
            }
            KeyCode::Tab
                if self.place.tree_focus
                    && self.has_cover_control()
                    && frame.cover_panel.is_some() =>
            {
                self.place.cover_focus = true;
                self.place.tree_focus = false;
                Some(Effect::None)
            }
            KeyCode::BackTab
                if !self.place.tree_focus
                    && self.has_cover_control()
                    && frame.cover_panel.is_some() =>
            {
                self.place.cover_focus = true;
                Some(Effect::None)
            }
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
        if let Some(viewer) = &self.viewer {
            return viewer.hit(area, x, y);
        }
        if self.has_cover
            && self.cover_panel.is_some()
            && let Some(vp) = cover_viewport(area, self.ready, Mode::Tree)
            && Rect::new(vp.x(), vp.y(), vp.width(), vp.height()).contains((x, y).into())
        {
            return Some(Action::Cover);
        }
        for (rect, action, _) in volume_button_rects(area, self.volume_count) {
            if rect.contains((x, y).into()) {
                return Some(action);
            }
        }
        for (rect, action) in footer_action_rects(area, &self.footer) {
            if rect.contains((x, y).into()) {
                return Some(action);
            }
        }
        for (rect, action, _) in button_rects(area, self.ready, self.image_count) {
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
        let list_offset = self
            .cover_panel
            .as_ref()
            .map_or(0, |panel| panel.list_y_offset);
        let list_rect = Rect::new(
            inner.x,
            inner.y.saturating_add(list_offset),
            inner.width,
            inner.height.saturating_sub(list_offset),
        );
        if list_rect.contains((x, y).into()) {
            let index = self.scroll + usize::from(y - list_rect.y);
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
        if let Some(viewer) = &self.viewer {
            viewer.render(buffer, area, state);
            return;
        }
        if area.width < 80 || area.height < 24 {
            crate::rendering::render(buffer, area, state);
            return;
        }
        let header = Rect::new(area.x, area.y, area.width, 3);
        Paragraph::new("Novel Translate")
            .block(Block::default().borders(Borders::BOTTOM))
            .render(header, buffer);
        let title_width = if self.volume_count > 1 && area.width >= 80 {
            area.width.saturating_sub(16)
        } else {
            area.width
        };
        Paragraph::new(fitted(&self.title, title_width))
            .render(Rect::new(area.x, area.y + 1, title_width, 1), buffer);
        for (rect, _, label) in volume_button_rects(area, self.volume_count) {
            Paragraph::new(label).render(rect, buffer);
        }
        Paragraph::new(fitted(&self.summary, area.width))
            .render(Rect::new(area.x, area.y + 3, area.width, 1), buffer);
        let (_, notice, body, tree, detail, footer) = layout(area);
        Paragraph::new(fitted(&self.notice, notice.width)).render(notice, buffer);
        for (rect, _, label) in button_rects(area, self.ready, self.image_count) {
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
        let list_offset = if let Some(panel) = &self.cover_panel {
            for (idx, line) in panel
                .meta_lines
                .iter()
                .take(usize::from(panel.meta_rect.height))
                .enumerate()
            {
                Paragraph::new(line.as_str())
                    .style(
                        if self.cover_focus
                            && line.starts_with("› Bìa")
                            && state.focus_region() == crate::state::FocusRegion::Workspace
                        {
                            Style::default().add_modifier(Modifier::REVERSED)
                        } else {
                            Style::default()
                        },
                    )
                    .render(
                        Rect::new(
                            panel.meta_rect.x,
                            panel.meta_rect.y + idx as u16,
                            panel.meta_rect.width,
                            1,
                        ),
                        buffer,
                    );
            }
            panel.list_y_offset
        } else {
            0
        };
        let list_y = inner.y.saturating_add(list_offset);
        let list_height = usize::from(inner.height.saturating_sub(list_offset));
        let start = self.scroll;
        for (index, row) in self.rows.iter().enumerate().skip(start).take(list_height) {
            let selected = index == self.selected;
            let style = if selected
                && !self.cover_focus
                && (!self.tree_focus || area.width < 120)
                && state.focus_region() == crate::state::FocusRegion::Workspace
            {
                Style::default().add_modifier(Modifier::REVERSED)
            } else {
                Style::default()
            };
            Paragraph::new(fitted(
                &format!(
                    "{} {}",
                    if selected && self.cover_focus {
                        "·"
                    } else if selected {
                        "›"
                    } else {
                        " "
                    },
                    row.text
                ),
                inner.width,
            ))
            .style(style)
            .render(
                Rect::new(inner.x, list_y + (index - start) as u16, inner.width, 1),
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
