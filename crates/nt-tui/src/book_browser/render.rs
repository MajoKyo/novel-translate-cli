use super::*;
use crate::theme::{ImageSizePreset, SymbolMode, SymbolSet, ThemeTokens};
use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::buffer::{Buffer, CellWidth};
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
#[cfg(test)]
use ratatui::text::Line;
use ratatui::text::Span;
use ratatui::widgets::{Block, Borders, Paragraph, Widget};
#[cfg(test)]
use ratatui::widgets::{Clear, Wrap};
use unicode_segmentation::UnicodeSegmentation;

#[derive(Clone, Debug)]
pub(crate) struct CoverPanel {
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) meta_rect: Rect,
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) meta_lines: Vec<String>,
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) list_y_offset: u16,
}

pub(crate) struct BrowserFrame {
    ready: bool,
    mode: Mode,
    title: String,
    pub(crate) workspace_label: String,
    summary: String,
    notice: String,
    cover_status: String,
    mode_title: String,
    tree: Vec<(String, BookEntryId)>,
    tree_selected: usize,
    rows: Vec<content::Row>,
    selected: usize,
    scroll: usize,
    tree_scroll: usize,
    #[allow(dead_code)]
    tree_focus: bool,
    #[cfg_attr(not(test), allow(dead_code))]
    footer: String,
    #[cfg_attr(not(test), allow(dead_code))]
    help: String,
    cover_panel: Option<CoverPanel>,
    viewer: Option<crate::image_viewer::ViewerFrame>,
    image_count: Option<usize>,
    has_cover: bool,
    volume_count: usize,
    pub(crate) volumes: Vec<(VolumeId, String, bool)>,
    cover_focus: bool,
    chapter_query: String,
    chapter_search_active: bool,
    main_chapters: usize,
    issue_records: usize,
    chapters_expanded: bool,
    selected_entry: Option<BookEntryId>,
    selected_entry_title: String,
    image_size: ImageSizePreset,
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

const SEARCH_LINK: &str = "[/] Tìm chương";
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

#[cfg(test)]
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

#[cfg(test)]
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

#[cfg(test)]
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
    fn two_pane(&self, width: u16) -> bool {
        if self.in_shell { false } else { width >= 120 }
    }

    fn pane_geometry(&self, area: Rect, mode: Mode) -> (usize, usize, u16, bool) {
        if self.in_shell {
            let hero_layout = shell_hero_layout_with_switcher(
                area,
                mode,
                &self.volumes,
                !self.volumes.is_empty(),
                self.sidebar_full,
                self.chapters_expanded(),
                SymbolSet::for_mode(SymbolMode::Unicode),
                self.image_size,
            );
            let ready = self.context().is_some();
            let cover_ok = shell_cover_viewport_with(
                area,
                ready,
                mode,
                self.volumes.len(),
                self.sidebar_full,
                self.chapters_expanded(),
                self.image_size,
                self.place.cover_focus && self.controls_focused,
            )
            .is_some();
            if let Some(hero) = &hero_layout.hero {
                let list_h = usize::from(hero.list_rect.height).max(1);
                let detail_w = hero.page_area.width.saturating_sub(4).max(1);
                return (list_h, list_h, detail_w, cover_ok);
            }
            let sub_h = usize::from(hero_layout.sub_list.height).max(1);
            let detail_w = hero_layout.sub_list.width.saturating_sub(2).max(1);
            return (sub_h, sub_h, detail_w, false);
        }
        let (_, _, body, tree, detail, _) = layout(area);
        let target = if area.width < 120 { body } else { detail };
        let detail_inner = Block::default().borders(Borders::ALL).inner(target);
        let tree_inner = Block::default().borders(Borders::ALL).inner(tree);
        let ready = self.context().is_some();
        let cover_vp = cover_viewport(area, ready, mode);
        let list_y_offset = cover_vp.map_or(0, |vp| vp.height());
        let height = usize::from(detail_inner.height.saturating_sub(list_y_offset)).max(1);
        let tree_height = if area.width >= 120 {
            usize::from(tree_inner.height).max(1)
        } else {
            height
        };
        (
            height,
            tree_height,
            detail.width.saturating_sub(4).max(1),
            cover_vp.is_some(),
        )
    }

    pub fn frame(&mut self, area: Rect) -> BrowserFrame {
        self.area_width = area.width;
        if let Some(viewer) = self.viewer_frame() {
            return BrowserFrame {
                ready: true,
                mode: self.place.mode,
                title: String::new(),
                workspace_label: String::new(),
                summary: String::new(),
                notice: String::new(),
                cover_status: String::new(),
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
                volumes: self.volumes.clone(),
                cover_focus: false,
                chapter_query: self.chapter_query.clone(),
                chapter_search_active: self.chapter_search_active,
                main_chapters: self
                    .outline
                    .as_ref()
                    .map_or(0, |outline| outline.main_chapters),
                issue_records: self
                    .outline
                    .as_ref()
                    .map_or(0, |outline| outline.issue_records),
                chapters_expanded: self.chapters_expanded(),
                selected_entry: None,
                selected_entry_title: String::new(),
                image_size: self.image_size,
            };
        }
        let two_pane = self.two_pane(area.width);
        let mode = if two_pane && self.place.mode == Mode::Tree {
            self.place.tree.map_or(Mode::Tree, Mode::Entry)
        } else {
            self.place.mode
        };
        let ready = self.context().is_some();
        let (height, tree_height, width, cover_available) = self.pane_geometry(area, mode);
        let cover_vp = if self.in_shell {
            None
        } else {
            cover_viewport(area, ready, mode)
        };
        let list_y_offset = cover_vp.map_or(0, |vp| vp.height());
        let rows = content::rows(self, width, mode);
        let resized = self.width != width;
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
        if self.place.mode == Mode::Tree && !two_pane {
            self.place.cursor = tree_selected;
        }
        let tree: Vec<(String, BookEntryId)> = self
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
        let mode_title = match mode {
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
        let in_tree = self.place.tree_focus && two_pane || self.place.mode == Mode::Tree;
        let pane_height = if in_tree && two_pane {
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
        let (_, _, body, _, detail, _) = layout(area);
        let target = if area.width < 120 { body } else { detail };
        let detail_inner = Block::default().borders(Borders::ALL).inner(target);
        let cover_panel = if self.in_shell {
            cover_available.then(|| CoverPanel {
                meta_rect: Rect::default(),
                meta_lines: Vec::new(),
                list_y_offset: 0,
            })
        } else {
            cover_vp.map(|viewport| {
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
            })
        };
        let visible_entry = ids.get(tree_selected).copied();
        let selected_entry_title = self
            .outline
            .as_ref()
            .and_then(|outline| {
                let id = visible_entry?;
                outline.entries.get(id.0).map(|entry| entry.title.clone())
            })
            .unwrap_or_default();
        BrowserFrame {
            ready,
            mode: self.place.mode,
            title: self.title.clone(),
            workspace_label: String::new(),
            summary,
            notice,
            cover_status: self.cover_status.clone(),
            mode_title,
            tree,
            tree_selected,
            rows,
            selected: self.place.cursor,
            scroll: if self.place.mode == Mode::Tree && !two_pane {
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
            volumes: self.volumes.clone(),
            cover_focus: self.place.cover_focus,
            chapter_query: self.chapter_query.clone(),
            chapter_search_active: self.chapter_search_active,
            main_chapters: self
                .outline
                .as_ref()
                .map_or(0, |outline| outline.main_chapters),
            issue_records: self
                .outline
                .as_ref()
                .map_or(0, |outline| outline.issue_records),
            chapters_expanded: self.chapters_expanded(),
            selected_entry: visible_entry,
            selected_entry_title,
            image_size: self.image_size,
        }
    }

    #[cfg(test)]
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

    pub(crate) fn scroll_wheel_in_shell(
        &mut self,
        main_area: Rect,
        symbol_mode: SymbolMode,
        x: u16,
        y: u16,
        down: bool,
        sidebar_full: bool,
    ) -> bool {
        const WHEEL_LINES: usize = 3;
        if main_area.width < 30 || main_area.height < 8 || self.viewer_frame().is_some() {
            return false;
        }
        self.set_shell_context(true, sidebar_full);
        let frame = self.frame(main_area);
        let symbols = SymbolSet::for_mode(symbol_mode);
        let hero_layout = shell_hero_layout(
            main_area,
            self.place.mode,
            &frame.volumes,
            sidebar_full,
            frame.chapters_expanded,
            symbols,
            self.image_size,
        );
        let step = |current: usize, max: usize| {
            if down {
                current.saturating_add(WHEEL_LINES).min(max)
            } else {
                current.saturating_sub(WHEEL_LINES)
            }
        };
        if let Some(hero) = &hero_layout.hero {
            if hero.list_rect.contains((x, y).into()) {
                let h = usize::from(hero.list_rect.height).max(1);
                let next = step(self.place.tree_scroll, frame.tree.len().saturating_sub(h));
                let changed = next != self.place.tree_scroll;
                self.place.tree_scroll = next;
                return changed;
            }
            return false;
        }
        if hero_layout.sub_list.contains((x, y).into()) {
            let h = usize::from(hero_layout.sub_list.height).max(1);
            let next = step(self.place.scroll, frame.rows.len().saturating_sub(h));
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
                KeyCode::Char('-' | '[') => Some(Action::ShrinkImageSize),
                KeyCode::Char('+' | '=' | ']') => Some(Action::GrowImageSize),
                KeyCode::F(1) => return None,
                _ => return Some(Effect::None),
            };
            return Some(action.map_or(Effect::None, |action| self.action(action)));
        }
        if self.chapter_search_active {
            match key.code {
                KeyCode::Esc => {
                    self.chapter_search_active = false;
                    self.chapter_query.clear();
                    self.place.tree_scroll = 0;
                    return Some(Effect::None);
                }
                KeyCode::Enter => {
                    self.chapter_search_active = false;
                    let ids = content::tree(self);
                    if let Some(chosen) = self
                        .place
                        .tree
                        .filter(|id| ids.contains(id))
                        .or_else(|| ids.first().copied())
                    {
                        self.place.tree = Some(chosen);
                        if self.two_pane(area.width) {
                            self.place.mode = Mode::Entry(chosen);
                            self.place.tree_focus = false;
                        }
                    }
                    return Some(Effect::None);
                }
                KeyCode::Backspace => {
                    self.chapter_query.pop();
                    self.place.tree_scroll = 0;
                    if let Some(first) = content::tree(self).first().copied() {
                        self.place.tree = Some(first);
                    }
                    return Some(Effect::None);
                }
                KeyCode::Up | KeyCode::Down => {}
                KeyCode::Char(ch) if !ch.is_control() => {
                    self.chapter_query.push(ch);
                    self.place.tree_scroll = 0;
                    if let Some(first) = content::tree(self).first().copied() {
                        self.place.tree = Some(first);
                    }
                    return Some(Effect::None);
                }
                _ => return Some(Effect::None),
            }
        }
        if key.code == KeyCode::Char('/') && matches!(self.place.mode, Mode::Tree | Mode::Entry(_))
        {
            self.chapter_search_active = true;
            self.place.cover_focus = false;
            self.library_chapters_collapsed = false;
            if self.overview_mode {
                self.overview_chapters_expanded = true;
            }
            return Some(Effect::None);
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
        let two_pane = self.two_pane(area.width);
        let in_tree = (self.in_shell && matches!(self.place.mode, Mode::Tree | Mode::Entry(_)))
            || (self.place.tree_focus && two_pane || self.place.mode == Mode::Tree);
        let (list_h, tree_h, _, _) = self.pane_geometry(area, frame.mode);
        let height = if in_tree && two_pane { tree_h } else { list_h };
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
            KeyCode::BackTab if !self.place.tree_focus && two_pane => {
                self.place.tree_focus = true;
                Some(Effect::None)
            }
            KeyCode::Tab | KeyCode::BackTab => None,
            KeyCode::Left | KeyCode::Right if !self.catalog_ready => Some(Effect::None),
            KeyCode::Up | KeyCode::Down => {
                if in_tree {
                    if self.in_shell && !self.chapters_expanded() {
                        self.action(Action::ToggleChapters);
                        return Some(Effect::None);
                    }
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
                        } else if self.in_shell && matches!(self.place.mode, Mode::Entry(_)) {
                            self.place.mode = Mode::Entry(ids[at]);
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
                if in_tree && frame.tree.is_empty() && !self.chapter_query.is_empty() {
                    return Some(Effect::None);
                }
                if in_tree {
                    if !(frame.tree_scroll..frame.tree_scroll.saturating_add(height))
                        .contains(&frame.tree_selected)
                    {
                        return Some(Effect::None);
                    }
                    if self.in_shell
                        && let Some(target) = frame.selected_entry
                    {
                        return Some(self.action(Action::Read(target, 0)));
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
    #[cfg(test)]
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

    #[cfg(test)]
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

    fn chapter_summary(&self, symbols: SymbolSet) -> String {
        let tri = match (self.chapters_expanded, symbols.ascii) {
            (true, true) => "v",
            (true, false) => "▾",
            (false, true) => ">",
            (false, false) => "▸",
        };
        let count = self.tree.len();
        if self.chapter_query.is_empty() && count != self.main_chapters {
            format!("{tri} Mục lục ({count})")
        } else {
            format!("{tri} Chương truyện ({count})")
        }
    }
    pub(crate) fn hit_in_shell(
        &self,
        main_area: Rect,
        symbol_mode: SymbolMode,
        sidebar_full: bool,
        x: u16,
        y: u16,
    ) -> Option<Action> {
        if let Some(viewer) = &self.viewer {
            return viewer.hit_in_shell(main_area, symbol_mode, x, y);
        }
        if main_area.width < 30 || main_area.height < 8 {
            return None;
        }
        let symbols = SymbolSet::for_mode(symbol_mode);
        let hero_layout = shell_hero_layout(
            main_area,
            self.mode,
            &self.volumes,
            sidebar_full,
            self.chapters_expanded,
            symbols,
            self.image_size,
        );
        for (rect, index) in &hero_layout.volume_pills {
            if rect.contains((x, y).into()) {
                return Some(Action::SelectVolume(self.volumes[*index].0.clone()));
            }
        }
        if let Some(hero) = &hero_layout.hero {
            if self.has_cover && hero.cover_box.contains((x, y).into()) {
                return Some(Action::Cover);
            }
            for (rect, action, _, _) in shell_hero_button_rects(
                hero.actions_rect,
                self.ready,
                !self.chapter_query.is_empty(),
                self.selected_entry,
                self.image_count,
                symbols,
            ) {
                if rect.contains((x, y).into()) {
                    return Some(action);
                }
            }
            if hero.summary_rect.contains((x, y).into()) {
                let start = hero.summary_rect.x + self.chapter_summary(symbols).cell_width();
                return if x < start {
                    Some(Action::ToggleChapters)
                } else if !self.chapters_expanded
                    && (start + 2..start + 2 + SEARCH_LINK.cell_width()).contains(&x)
                {
                    Some(Action::ToggleChapterSearch)
                } else {
                    None
                };
            }
            if self.chapters_expanded {
                if hero.clear_btn.contains((x, y).into()) && !self.chapter_query.is_empty() {
                    return Some(Action::ClearChapterSearch);
                }
                if hero.search_bar.contains((x, y).into()) {
                    return Some(Action::ToggleChapterSearch);
                }
                if hero.list_rect.contains((x, y).into()) {
                    let index = self.tree_scroll + usize::from(y - hero.list_rect.y);
                    return self.tree.get(index).map(|(_, id)| Action::Read(*id, 0));
                }
                for (rect, action, _) in shell_chapter_footer_rects(
                    hero.chapter_footer_rect,
                    self.selected_entry,
                    &self.selected_entry_title,
                    symbols,
                ) {
                    if rect.contains((x, y).into()) {
                        return Some(action);
                    }
                }
            }
            return None;
        }

        for (rect, action, _) in shell_submode_button_rects(
            hero_layout.sub_toolbar,
            self.ready,
            self.image_count,
            self.volume_count,
            symbols,
        ) {
            if rect.contains((x, y).into()) {
                return Some(action);
            }
        }
        if hero_layout.sub_list.contains((x, y).into()) {
            let index = self.scroll + usize::from(y - hero_layout.sub_list.y);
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

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn render_in_shell(
        &self,
        buffer: &mut Buffer,
        main_area: Rect,
        state: &crate::state::AppState,
        tokens: ThemeTokens,
        symbols: SymbolSet,
        no_color: bool,
        sidebar_full: bool,
    ) {
        if let Some(viewer) = &self.viewer {
            viewer.render_in_shell(buffer, main_area, tokens, symbols, no_color);
            return;
        }
        if main_area.width < 30 || main_area.height < 8 {
            return;
        }
        let hero_layout = shell_hero_layout(
            main_area,
            self.mode,
            &self.volumes,
            sidebar_full,
            self.chapters_expanded,
            symbols,
            self.image_size,
        );
        let controls_focused = matches!(
            state.shell_focus(),
            crate::state::ShellFocus::Main | crate::state::ShellFocus::Inspector
        );

        if !hero_layout.volume_pills.is_empty() {
            for (rect, index) in &hero_layout.volume_pills {
                let (_, label, active) = &self.volumes[*index];
                let style = if *active {
                    if no_color {
                        Style::default().add_modifier(Modifier::REVERSED | Modifier::BOLD)
                    } else {
                        Style::default()
                            .fg(tokens.color(tokens.accent_primary, false))
                            .bg(tokens.color(tokens.surface, false))
                            .add_modifier(Modifier::BOLD)
                    }
                } else {
                    Style::default()
                        .fg(tokens.color(tokens.text_muted, no_color))
                        .bg(tokens.color(tokens.bg, no_color))
                };
                buffer.set_style(*rect, style);
                Paragraph::new(Span::styled(
                    {
                        let text = ascii_safe(label, symbols.ascii);
                        if text.cell_width().saturating_add(2) > rect.width {
                            format!(" {}...", fitted(&text, rect.width.saturating_sub(4)))
                        } else {
                            format!(" {text} ")
                        }
                    },
                    style,
                ))
                .render(*rect, buffer);
            }
        }

        if let Some(hero) = &hero_layout.hero {
            let cover_surface = tokens.color(tokens.surface, no_color);
            buffer.set_style(hero.cover_box, Style::default().bg(cover_surface));
            let cover_inner = if self.cover_focus && controls_focused {
                let focus_block = Block::bordered()
                    .border_set(symbols.border_set())
                    .border_style(
                        Style::default().fg(tokens.color(tokens.border_focused, no_color)),
                    )
                    .style(Style::default().bg(cover_surface));
                let inner = focus_block.inner(hero.cover_box);
                focus_block.render(hero.cover_box, buffer);
                inner
            } else {
                hero.cover_box
            };

            let sixel_drawing = self.has_cover
                && self.cover_status.contains("Đang hiển thị (Sixel)")
                && shell_cover_viewport_with(
                    main_area,
                    self.ready,
                    self.mode,
                    self.volumes.len(),
                    sidebar_full,
                    self.chapters_expanded,
                    self.image_size,
                    self.cover_focus && controls_focused,
                )
                .is_some();
            if !sixel_drawing && !cover_inner.is_empty() {
                let emblem = if symbols.ascii { "*" } else { "✧" };
                let reason = if !self.ready {
                    if self.volume_count > 0 {
                        "Đang tải bìa…"
                    } else {
                        "Chưa có tập"
                    }
                } else if !self.has_cover {
                    "Chưa có ảnh bìa"
                } else if self.cover_status.contains("Terminal chưa hỗ trợ Sixel") {
                    "Terminal chưa hỗ trợ Sixel"
                } else if self.cover_status.is_empty() {
                    "Bìa tập"
                } else {
                    self.cover_status.as_str()
                };
                let wrap_w = cover_inner.width.saturating_sub(2).max(1);
                let mut reason_lines = wrap_words(&ascii_safe(reason, symbols.ascii), wrap_w);
                reason_lines.truncate(usize::from(cover_inner.height.saturating_sub(2).max(1)));
                let total_h = (2 + reason_lines.len() as u16).min(cover_inner.height);
                let center_y = cover_inner
                    .y
                    .saturating_add(cover_inner.height.saturating_sub(total_h) / 2);
                let mut placeholder = vec![
                    ratatui::text::Line::from(Span::styled(
                        emblem,
                        Style::default().fg(tokens.color(tokens.accent_secondary, no_color)),
                    )),
                    ratatui::text::Line::from(Span::styled(
                        fitted(&ascii_safe(&self.title, symbols.ascii), cover_inner.width),
                        Style::default().fg(tokens.color(tokens.text_primary, no_color)),
                    )),
                ];
                for line in reason_lines {
                    placeholder.push(ratatui::text::Line::from(Span::styled(
                        line,
                        Style::default().fg(tokens.color(tokens.text_muted, no_color)),
                    )));
                }
                Paragraph::new(placeholder)
                    .alignment(ratatui::layout::Alignment::Center)
                    .style(Style::default().bg(cover_surface))
                    .render(
                        Rect::new(
                            cover_inner.x,
                            center_y,
                            cover_inner.width,
                            cover_inner.bottom().saturating_sub(center_y),
                        ),
                        buffer,
                    );
            }

            // Right Hero Info column
            let ws = if self.workspace_label.is_empty() {
                "Workspace"
            } else {
                self.workspace_label.as_str()
            };
            let active_vol = self
                .volumes
                .iter()
                .find(|(_, _, active)| *active)
                .map(|(_, label, _)| label.as_str())
                .filter(|label| !label.is_empty() && *label != self.title);
            let header_label = match active_vol {
                Some(vol) => ascii_safe(&format!("{ws} / {vol}"), symbols.ascii),
                None => ascii_safe(ws, symbols.ascii),
            };
            let divider_sym = if symbols.ascii { "|" } else { "·" };
            Paragraph::new(Span::styled(
                fitted(&header_label, hero.info_rect.width),
                Style::default().fg(tokens.color(tokens.accent_secondary, no_color)),
            ))
            .render(
                Rect::new(hero.info_rect.x, hero.info_rect.y, hero.info_rect.width, 1),
                buffer,
            );

            if hero.info_rect.height > 1 {
                Paragraph::new(Span::styled(
                    fitted(
                        &ascii_safe(&self.title, symbols.ascii),
                        hero.info_rect.width,
                    ),
                    Style::default()
                        .fg(tokens.color(tokens.text_primary, no_color))
                        .add_modifier(Modifier::BOLD),
                ))
                .render(
                    Rect::new(
                        hero.info_rect.x,
                        hero.info_rect.y.saturating_add(1),
                        hero.info_rect.width,
                        1,
                    ),
                    buffer,
                );
            }

            if hero.info_rect.height > 2 {
                let arrow = if symbols.ascii { "->" } else { "→" };
                let meta_spans = if self.ready {
                    let mut spans = vec![Span::styled(
                        format!(
                            "{} chương {divider_sym} Nhật {arrow} Việt",
                            self.main_chapters
                        ),
                        Style::default().fg(tokens.color(tokens.text_muted, no_color)),
                    )];
                    if let Some(imgs) = self.image_count {
                        spans.push(Span::styled(
                            format!(" {divider_sym} {imgs} ảnh"),
                            Style::default().fg(tokens.color(tokens.text_muted, no_color)),
                        ));
                    }
                    if self.issue_records > 0 {
                        spans.push(Span::styled(
                            format!(" {divider_sym} {} cần xem", self.issue_records),
                            Style::default().fg(tokens.color(tokens.warning, no_color)),
                        ));
                    }
                    spans
                } else {
                    vec![Span::styled(
                        fitted(
                            &ascii_safe(&self.summary, symbols.ascii),
                            hero.info_rect.width,
                        ),
                        Style::default().fg(tokens.color(tokens.text_muted, no_color)),
                    )]
                };
                Paragraph::new(ratatui::text::Line::from(meta_spans)).render(
                    Rect::new(
                        hero.info_rect.x,
                        hero.info_rect.y.saturating_add(2),
                        hero.info_rect.width,
                        1,
                    ),
                    buffer,
                );
            }

            if hero.info_rect.height > 3 && sixel_drawing && self.cover_focus && controls_focused {
                let focus_cue = format!("{} Bìa đang chọn (Enter Mở)", symbols.active);
                Paragraph::new(Span::styled(
                    fitted(&ascii_safe(&focus_cue, symbols.ascii), hero.info_rect.width),
                    Style::default()
                        .fg(tokens.color(tokens.accent_primary, no_color))
                        .add_modifier(Modifier::BOLD),
                ))
                .render(
                    Rect::new(
                        hero.info_rect.x,
                        hero.info_rect.y.saturating_add(3),
                        hero.info_rect.width,
                        1,
                    ),
                    buffer,
                );
            }
            if hero.info_rect.height > 4 {
                let phase = if symbols.ascii { "03-04" } else { "03–04" };
                let status = format!("Đang phát triển (Phase {phase})");
                let dev_note = if hero.info_rect.width >= 60 {
                    format!("Tiến độ dịch / kiểm duyệt {divider_sym} {status}")
                } else if hero.info_rect.width >= 44 {
                    format!("Dịch & duyệt {divider_sym} {status}")
                } else {
                    status
                };
                Paragraph::new(Span::styled(
                    fitted(&dev_note, hero.info_rect.width),
                    Style::default().fg(tokens.color(tokens.text_muted, no_color)),
                ))
                .render(
                    Rect::new(
                        hero.info_rect.x,
                        hero.info_rect.y.saturating_add(4),
                        hero.info_rect.width,
                        1,
                    ),
                    buffer,
                );
            }
            if hero.info_rect.height > 5 && !self.notice.is_empty() {
                Paragraph::new(Span::styled(
                    fitted(
                        &ascii_safe(&self.notice, symbols.ascii),
                        hero.info_rect.width,
                    ),
                    Style::default().fg(tokens.color(tokens.accent_secondary, no_color)),
                ))
                .render(
                    Rect::new(
                        hero.info_rect.x,
                        hero.info_rect.y.saturating_add(5),
                        hero.info_rect.width,
                        1,
                    ),
                    buffer,
                );
            }

            for (rect, _, label, is_primary) in shell_hero_button_rects(
                hero.actions_rect,
                self.ready,
                !self.chapter_query.is_empty(),
                self.selected_entry,
                self.image_count,
                symbols,
            ) {
                let style = if is_primary {
                    if no_color {
                        Style::default().add_modifier(Modifier::REVERSED | Modifier::BOLD)
                    } else {
                        Style::default()
                            .fg(tokens.color(tokens.accent_primary, false))
                            .bg(tokens.color(tokens.surface, false))
                            .add_modifier(Modifier::BOLD)
                    }
                } else {
                    Style::default().fg(tokens.color(tokens.text_muted, no_color))
                };
                buffer.set_style(rect, style);
                Paragraph::new(Span::styled(label, style)).render(rect, buffer);
            }

            render_divider(buffer, hero.hero_divider, tokens, symbols, no_color);

            let hint = if !self.chapters_expanded {
                format!("  {SEARCH_LINK}")
            } else if !self.chapter_query.is_empty() {
                "  kết quả".into()
            } else {
                String::new()
            };
            Paragraph::new(ratatui::text::Line::from(vec![
                Span::styled(
                    self.chapter_summary(symbols),
                    Style::default()
                        .fg(tokens.color(tokens.text_primary, no_color))
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    hint,
                    Style::default().fg(tokens.color(tokens.accent_secondary, no_color)),
                ),
            ]))
            .render(hero.summary_rect, buffer);

            if self.chapters_expanded && !hero.search_bar.is_empty() {
                let query_display = if self.chapter_query.is_empty() {
                    if self.chapter_search_active {
                        "Tìm chương (/): _"
                    } else if symbols.ascii {
                        "Tìm chương... (/)"
                    } else {
                        "Tìm chương… (/)"
                    }
                    .to_owned()
                } else {
                    format!(
                        "Tìm: {}{}",
                        ascii_safe(&self.chapter_query, symbols.ascii),
                        if self.chapter_search_active { "_" } else { "" }
                    )
                };
                let search_style = if self.chapter_search_active {
                    Style::default()
                        .fg(tokens.color(tokens.text_primary, no_color))
                        .bg(tokens.color(tokens.surface_selected, no_color))
                        .add_modifier(Modifier::BOLD)
                } else {
                    Style::default()
                        .fg(tokens.color(tokens.text_muted, no_color))
                        .bg(tokens.color(tokens.surface, no_color))
                };
                buffer.set_style(hero.search_bar, search_style);
                Paragraph::new(Span::styled(
                    fitted(
                        &ascii_safe(&format!(" {query_display}"), symbols.ascii),
                        hero.search_bar.width,
                    ),
                    search_style,
                ))
                .render(hero.search_bar, buffer);
                if !self.chapter_query.is_empty() && !hero.clear_btn.is_empty() {
                    let clr = if symbols.ascii { "x" } else { "×" };
                    Paragraph::new(Span::styled(
                        clr,
                        Style::default()
                            .fg(tokens.color(tokens.accent_secondary, no_color))
                            .add_modifier(Modifier::BOLD),
                    ))
                    .render(hero.clear_btn, buffer);
                }

                if self.tree.is_empty() && self.ready && !self.chapter_query.is_empty() {
                    if !hero.list_rect.is_empty() {
                        Paragraph::new(Span::styled(
                            "Không tìm thấy chương khớp bộ lọc.",
                            Style::default().fg(tokens.color(tokens.text_muted, no_color)),
                        ))
                        .render(
                            Rect::new(hero.list_rect.x, hero.list_rect.y, hero.list_rect.width, 1),
                            buffer,
                        );
                    }
                } else if !hero.list_rect.is_empty() {
                    for (idx, (text, _)) in self
                        .tree
                        .iter()
                        .enumerate()
                        .skip(self.tree_scroll)
                        .take(usize::from(hero.list_rect.height))
                    {
                        let selected = idx == self.tree_selected;
                        let marker = if selected {
                            symbols.active
                        } else {
                            symbols.inactive
                        };
                        let style = if selected && controls_focused && !self.cover_focus {
                            if no_color {
                                Style::default().add_modifier(Modifier::REVERSED | Modifier::BOLD)
                            } else {
                                Style::default()
                                    .fg(tokens.color(tokens.accent_primary, false))
                                    .bg(tokens.color(tokens.surface, false))
                                    .add_modifier(Modifier::BOLD)
                            }
                        } else if selected {
                            Style::default()
                                .fg(tokens.color(tokens.accent_primary, no_color))
                                .bg(tokens.color(tokens.surface, no_color))
                        } else {
                            Style::default()
                                .fg(tokens.color(tokens.text_secondary, no_color))
                                .bg(tokens.color(tokens.bg, no_color))
                        };
                        let row_rect = Rect::new(
                            hero.list_rect.x,
                            hero.list_rect.y + (idx - self.tree_scroll) as u16,
                            hero.list_rect.width,
                            1,
                        );
                        buffer.set_style(row_rect, style);
                        Paragraph::new(Span::styled(
                            fitted(
                                &ascii_safe(&format!(" {marker} {text}"), symbols.ascii),
                                hero.list_rect.width,
                            ),
                            style,
                        ))
                        .render(row_rect, buffer);
                    }
                }

                for (rect, _, label) in shell_chapter_footer_rects(
                    hero.chapter_footer_rect,
                    self.selected_entry,
                    &self.selected_entry_title,
                    symbols,
                ) {
                    Paragraph::new(Span::styled(
                        label,
                        Style::default().fg(tokens.color(tokens.text_muted, no_color)),
                    ))
                    .render(rect, buffer);
                }
            }
            return;
        }

        // Sub-modes (Read, Images, Uses, Issues, Issue, More)
        let title_str = ascii_safe(&self.mode_title, symbols.ascii);
        Paragraph::new(Span::styled(
            fitted(&title_str, hero_layout.sub_head.width),
            Style::default()
                .fg(tokens.color(tokens.accent_primary, no_color))
                .add_modifier(Modifier::BOLD),
        ))
        .render(hero_layout.sub_head, buffer);

        for (rect, _, label) in shell_submode_button_rects(
            hero_layout.sub_toolbar,
            self.ready,
            self.image_count,
            self.volume_count,
            symbols,
        ) {
            Paragraph::new(Span::styled(
                label,
                Style::default().fg(tokens.color(tokens.accent_primary, no_color)),
            ))
            .render(rect, buffer);
        }
        if !self.notice.is_empty() {
            Paragraph::new(Span::styled(
                fitted(
                    &ascii_safe(&self.notice, symbols.ascii),
                    hero_layout.sub_notice.width,
                ),
                Style::default().fg(tokens.color(tokens.accent_secondary, no_color)),
            ))
            .render(hero_layout.sub_notice, buffer);
        }
        render_divider(
            buffer,
            hero_layout.switcher_divider,
            tokens,
            symbols,
            no_color,
        );
        render_shell_rows(
            buffer,
            hero_layout.sub_list,
            &self.rows,
            self.selected,
            self.scroll,
            controls_focused,
            tokens,
            symbols,
            no_color,
        );
    }
}

pub(crate) fn ascii_safe(text: &str, ascii: bool) -> String {
    if !ascii {
        return text.to_owned();
    }
    text.replace('·', "|")
        .replace('…', "...")
        .replace('–', "-")
        .replace('›', ">")
        .replace('‹', "<")
        .replace('＋', "+")
        .replace('◆', "*")
        .replace('◇', "-")
        .replace('✓', "+")
        .replace('○', ".")
        .replace(['✧', '❖', '✦'], "*")
        .replace('◀', "<")
        .replace('▶', ">")
        .replace('▾', "v")
        .replace('▸', ">")
        .replace('×', "x")
}

struct HeroLayout {
    page_area: Rect,
    cover_box: Rect,
    info_rect: Rect,
    actions_rect: Rect,
    hero_divider: Rect,
    summary_rect: Rect,
    search_bar: Rect,
    clear_btn: Rect,
    list_rect: Rect,
    chapter_footer_rect: Rect,
}

struct ShellHeroLayout {
    volume_pills: Vec<(Rect, usize)>,
    switcher_divider: Rect,
    hero: Option<HeroLayout>,
    sub_head: Rect,
    sub_toolbar: Rect,
    sub_notice: Rect,
    sub_list: Rect,
}

fn volume_page_area(main_area: Rect) -> Rect {
    let page_w = main_area.width.saturating_sub(4).min(94);
    let page_x = main_area
        .x
        .saturating_add(main_area.width.saturating_sub(page_w) / 2);
    let top_pad = u16::from(main_area.height >= 12);
    Rect::new(
        page_x,
        main_area.y.saturating_add(top_pad),
        page_w,
        main_area.height.saturating_sub(top_pad),
    )
}

fn shell_hero_layout(
    main_area: Rect,
    mode: Mode,
    volumes: &[(VolumeId, String, bool)],
    sidebar_full: bool,
    chapters_expanded: bool,
    symbols: SymbolSet,
    image_size: ImageSizePreset,
) -> ShellHeroLayout {
    shell_hero_layout_with_switcher(
        main_area,
        mode,
        volumes,
        !volumes.is_empty(),
        sidebar_full,
        chapters_expanded,
        symbols,
        image_size,
    )
}

#[allow(clippy::too_many_arguments)]
fn shell_hero_layout_with_switcher(
    main_area: Rect,
    mode: Mode,
    volumes: &[(VolumeId, String, bool)],
    has_volumes: bool,
    sidebar_full: bool,
    chapters_expanded: bool,
    symbols: SymbolSet,
    image_size: ImageSizePreset,
) -> ShellHeroLayout {
    let page_area = volume_page_area(main_area);
    let mut y = page_area.y;
    let mut volume_pills = Vec::new();
    let is_hero = matches!(mode, Mode::Tree | Mode::Entry(_));

    if is_hero && !sidebar_full && has_volumes && page_area.height >= 12 {
        let mut x = page_area.x;
        let pill_width = |label: &str| {
            ascii_safe(label, symbols.ascii)
                .cell_width()
                .saturating_add(2)
                .min(26)
                .min(page_area.width)
        };
        let mut start = volumes.iter().position(|v| v.2).unwrap_or_default();
        let mut used = volumes.get(start).map_or(0, |v| pill_width(&v.1));
        while start > 0 {
            let next = used
                .saturating_add(1)
                .saturating_add(pill_width(&volumes[start - 1].1));
            if next > page_area.width {
                break;
            }
            used = next;
            start -= 1;
        }
        for (index, (_, label, _)) in volumes.iter().enumerate().skip(start) {
            let width = pill_width(label);
            if x.saturating_add(width) > page_area.right() {
                break;
            }
            volume_pills.push((Rect::new(x, y, width, 1), index));
            x = x.saturating_add(width.saturating_add(1));
        }
        y = y.saturating_add(2);
    }

    if is_hero {
        let avail_h = page_area.bottom().saturating_sub(y);
        let hero_h = if !chapters_expanded {
            match image_size {
                ImageSizePreset::Small => {
                    if avail_h >= 12 {
                        9
                    } else {
                        avail_h.clamp(7, 9)
                    }
                }
                ImageSizePreset::Medium => {
                    if avail_h >= 18 {
                        13
                    } else if avail_h >= 13 {
                        10
                    } else {
                        7
                    }
                }
                ImageSizePreset::Large => {
                    if avail_h >= 22 {
                        17
                    } else if avail_h >= 17 {
                        15
                    } else if avail_h >= 13 {
                        13
                    } else {
                        avail_h.max(7)
                    }
                }
            }
        } else {
            match image_size {
                ImageSizePreset::Small => 7,
                ImageSizePreset::Medium => {
                    if avail_h >= 24 {
                        11
                    } else if avail_h >= 18 {
                        9
                    } else {
                        7
                    }
                }
                ImageSizePreset::Large => {
                    if avail_h >= 24 {
                        13
                    } else if avail_h >= 18 {
                        11
                    } else {
                        8
                    }
                }
            }
        };
        let gap: u16 = if page_area.width >= 72 { 3 } else { 2 };
        let max_for_info = page_area
            .width
            .saturating_sub(gap.saturating_add(32))
            .max(12);
        let desired_cover_w = match image_size {
            ImageSizePreset::Small => {
                if page_area.width >= 60 {
                    17
                } else {
                    15
                }
            }
            ImageSizePreset::Medium => {
                if page_area.width >= 60 {
                    23
                } else {
                    15
                }
            }
            ImageSizePreset::Large => {
                if page_area.width >= 76 {
                    30
                } else if page_area.width >= 64 {
                    27
                } else {
                    20
                }
            }
        };
        let cover_w = desired_cover_w.min(max_for_info).min(page_area.width / 2);
        let cover_box = Rect::new(page_area.x, y, cover_w, hero_h);
        let gap: u16 = if page_area.width >= 72 { 3 } else { 2 };
        let info_x = cover_box.right().saturating_add(gap);
        let info_w = page_area.right().saturating_sub(info_x);
        let actions_h = if hero_h >= 7 { 2 } else { 1 };
        let info_h = hero_h.saturating_sub(actions_h);
        let info_rect = Rect::new(info_x, y, info_w, info_h);
        let actions_rect = Rect::new(info_x, y.saturating_add(info_h), info_w, actions_h);
        y = y.saturating_add(hero_h);
        if page_area.bottom().saturating_sub(y) >= 4 {
            y = y.saturating_add(1);
        }
        let hero_divider = Rect::new(page_area.x, y, page_area.width, 1);
        y = y.saturating_add(1);
        let summary_rect = Rect::new(page_area.x, y, page_area.width, 1);
        y = y.saturating_add(1);

        let (search_bar, clear_btn, list_rect, chapter_footer_rect) =
            if chapters_expanded && y < page_area.bottom() {
                let clr_w = 3_u16;
                let search_w = page_area
                    .width
                    .min(36)
                    .saturating_sub(clr_w.saturating_add(1));
                let search_bar = Rect::new(page_area.x, y, search_w, 1);
                let clear_btn = Rect::new(search_bar.right().saturating_add(1), y, clr_w, 1);
                y = y.saturating_add(1);
                let remaining = page_area.bottom().saturating_sub(y);
                let footer_h = u16::from(remaining >= 3);
                let list_h = remaining.saturating_sub(footer_h);
                let list_rect = Rect::new(page_area.x, y, page_area.width, list_h);
                let chapter_footer_rect = if footer_h > 0 {
                    Rect::new(page_area.x, list_rect.bottom(), page_area.width, 1)
                } else {
                    Rect::default()
                };
                (search_bar, clear_btn, list_rect, chapter_footer_rect)
            } else {
                (
                    Rect::default(),
                    Rect::default(),
                    Rect::default(),
                    Rect::default(),
                )
            };

        return ShellHeroLayout {
            volume_pills,
            switcher_divider: Rect::default(),
            hero: Some(HeroLayout {
                page_area,
                cover_box,
                info_rect,
                actions_rect,
                hero_divider,
                summary_rect,
                search_bar,
                clear_btn,
                list_rect,
                chapter_footer_rect,
            }),
            sub_head: Rect::default(),
            sub_toolbar: Rect::default(),
            sub_notice: Rect::default(),
            sub_list: Rect::default(),
        };
    }

    let sub_head = Rect::new(page_area.x, y, page_area.width, 1);
    y = y.saturating_add(1);
    let sub_toolbar = Rect::new(page_area.x, y, page_area.width, 1);
    y = y.saturating_add(1);
    let sub_notice = Rect::new(page_area.x, y, page_area.width, 1);
    y = y.saturating_add(1);
    let div_rect = Rect::new(page_area.x, y, page_area.width, 1);
    y = y.saturating_add(1);
    let sub_list = Rect::new(
        page_area.x,
        y,
        page_area.width,
        page_area.bottom().saturating_sub(y),
    );
    ShellHeroLayout {
        volume_pills,
        switcher_divider: div_rect,
        hero: None,
        sub_head,
        sub_toolbar,
        sub_notice,
        sub_list,
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn shell_cover_viewport_with(
    main_area: Rect,
    ready: bool,
    mode: Mode,
    volume_count: usize,
    sidebar_full: bool,
    chapters_expanded: bool,
    image_size: ImageSizePreset,
    cover_focused: bool,
) -> Option<crate::cover_images::ViewportRect> {
    if !ready
        || !matches!(mode, Mode::Tree | Mode::Entry(_))
        || main_area.width < 30
        || main_area.height < 8
    {
        return None;
    }
    let layout = shell_hero_layout_with_switcher(
        main_area,
        mode,
        &[],
        volume_count > 0,
        sidebar_full,
        chapters_expanded,
        SymbolSet::for_mode(SymbolMode::Unicode),
        image_size,
    );
    let hero = layout.hero?;
    let box_rect = if cover_focused {
        Rect::new(
            hero.cover_box.x.saturating_add(1),
            hero.cover_box.y.saturating_add(1),
            hero.cover_box.width.saturating_sub(2),
            hero.cover_box.height.saturating_sub(2),
        )
    } else {
        hero.cover_box
    };
    crate::cover_images::ViewportRect::new(box_rect.x, box_rect.y, box_rect.width, box_rect.height)
}

fn shell_hero_button_rects(
    area: Rect,
    ready: bool,
    filtered: bool,
    selected_entry: Option<BookEntryId>,
    image_count: Option<usize>,
    symbols: SymbolSet,
) -> Vec<(Rect, Action, String, bool)> {
    let mut specs = Vec::new();
    let primary_action = selected_entry.filter(|_| ready).map_or(
        if ready && filtered {
            Action::ClearChapterSearch
        } else {
            Action::Import
        },
        |id| Action::Read(id, 0),
    );
    let primary_label = if ready && selected_entry.is_some() {
        format!(" Đọc nguyên tác {} ", symbols.right)
    } else if ready && filtered {
        " Xóa bộ lọc ".to_owned()
    } else if symbols.ascii {
        " + Nhập tập truyện ".to_owned()
    } else {
        " ＋ Nhập tập truyện ".to_owned()
    };
    specs.push((primary_label, primary_action, true));
    if ready {
        specs.push((
            match image_count {
                Some(n) => format!("Hình ảnh ({n})"),
                None => "Hình ảnh".to_owned(),
            },
            Action::Images(None),
            false,
        ));
        specs.push(("Cần xem lại".to_owned(), Action::Issues, false));
        specs.push(("Thao tác khác (F2)".to_owned(), Action::More, false));
    }
    if ready && (selected_entry.is_some() || filtered) {
        specs.push(("Nhập tập".to_owned(), Action::Import, false));
    }

    let mut x = area.x;
    let mut row_y = area.y;
    let mut out = Vec::new();
    for (label, action, is_primary) in specs {
        let w = label.cell_width().min(area.width);
        if x > area.x && x.saturating_add(w) > area.right() {
            row_y = row_y.saturating_add(1);
            x = area.x;
        }
        if row_y >= area.bottom() {
            break;
        }
        out.push((Rect::new(x, row_y, w, 1), action, label, is_primary));
        x = x.saturating_add(w.saturating_add(2));
    }
    out
}

fn shell_chapter_footer_rects(
    area: Rect,
    selected_entry: Option<BookEntryId>,
    selected_title: &str,
    symbols: SymbolSet,
) -> Vec<(Rect, Action, String)> {
    let Some(entry) = selected_entry else {
        return Vec::new();
    };
    if area.is_empty() {
        return Vec::new();
    }
    let short_title = if selected_title.trim().is_empty() {
        "chương".to_owned()
    } else {
        fitted(selected_title, 20)
    };
    let specs = vec![
        (
            format!("Mở {short_title} {}", symbols.right),
            Action::Read(entry, 0),
        ),
        ("Ảnh chương".to_owned(), Action::Images(Some(entry))),
        ("Thao tác khác (F2)".to_owned(), Action::More),
    ];
    let mut x = area.x;
    let mut out = Vec::new();
    for (label, action) in specs {
        let w = label.cell_width();
        if x.saturating_add(w) <= area.right() {
            out.push((Rect::new(x, area.y, w, 1), action, label));
        }
        x = x.saturating_add(w.saturating_add(3));
    }
    out
}

fn shell_submode_button_rects(
    area: Rect,
    ready: bool,
    image_count: Option<usize>,
    volume_count: usize,
    symbols: SymbolSet,
) -> Vec<(Rect, Action, String)> {
    let back_label = if symbols.ascii {
        "< Quay lại"
    } else {
        "‹ Quay lại"
    };
    let mut specs = vec![(back_label.to_owned(), Action::Back)];
    if ready {
        specs.push((
            match image_count {
                Some(n) => format!("Ảnh toàn tập ({n})"),
                None => "Ảnh toàn tập".to_owned(),
            },
            Action::Images(None),
        ));
        specs.push(("Thao tác khác".to_owned(), Action::More));
    }
    specs.push((
        if symbols.ascii {
            "+ Nhập tập"
        } else {
            "＋ Nhập tập"
        }
        .to_owned(),
        Action::Import,
    ));
    if volume_count > 1 {
        specs.push((
            if symbols.ascii {
                "< Tập trước"
            } else {
                "‹ Tập trước"
            }
            .to_owned(),
            Action::PreviousVolume,
        ));
        specs.push((
            if symbols.ascii {
                "Tập sau >"
            } else {
                "Tập sau ›"
            }
            .to_owned(),
            Action::NextVolume,
        ));
    }
    let mut x = area.x;
    let mut out = Vec::new();
    for (label, action) in specs {
        let w = label.cell_width();
        if x.saturating_add(w) <= area.right() {
            out.push((Rect::new(x, area.y, w, 1), action, label));
        }
        x = x.saturating_add(w.saturating_add(2));
    }
    out
}

fn render_divider(
    buffer: &mut Buffer,
    area: Rect,
    tokens: ThemeTokens,
    symbols: SymbolSet,
    no_color: bool,
) {
    if area.is_empty() {
        return;
    }
    let ch = if symbols.ascii { "-" } else { "─" };
    let line: String = std::iter::repeat_n(ch, usize::from(area.width)).collect();
    Paragraph::new(Span::styled(
        line,
        Style::default().fg(tokens.color(tokens.divider, no_color)),
    ))
    .render(area, buffer);
}

fn wrap_words(text: &str, width: u16) -> Vec<String> {
    let limit = usize::from(width.max(1));
    let mut lines = Vec::new();
    let mut current = String::new();
    let mut current_w = 0usize;
    for word in text.split_whitespace() {
        let word_w = usize::from(word.cell_width());
        if current.is_empty() {
            if word_w <= limit {
                current.push_str(word);
                current_w = word_w;
            } else {
                lines.extend(content::wrap(word, width));
            }
        } else if current_w + 1 + word_w <= limit {
            current.push(' ');
            current.push_str(word);
            current_w += 1 + word_w;
        } else {
            lines.push(std::mem::take(&mut current));
            if word_w <= limit {
                current.push_str(word);
                current_w = word_w;
            } else {
                lines.extend(content::wrap(word, width));
                current_w = 0;
            }
        }
    }
    if !current.is_empty() {
        lines.push(current);
    }
    if lines.is_empty() {
        lines.push(String::new());
    }
    lines
}

#[allow(clippy::too_many_arguments)]
fn render_shell_rows(
    buffer: &mut Buffer,
    area: Rect,
    rows: &[content::Row],
    selected_idx: usize,
    scroll: usize,
    focused: bool,
    tokens: ThemeTokens,
    symbols: SymbolSet,
    no_color: bool,
) {
    for (index, row) in rows
        .iter()
        .enumerate()
        .skip(scroll)
        .take(usize::from(area.height))
    {
        let selected = index == selected_idx;
        let marker = if selected { symbols.breadcrumb } else { " " };
        let style = if selected && focused {
            Style::default()
                .fg(tokens.color(tokens.selection_fg, no_color))
                .bg(tokens.color(tokens.selection_bg, no_color))
                .add_modifier(Modifier::BOLD)
        } else if row.action.is_some() {
            Style::default().fg(tokens.color(tokens.accent_primary, no_color))
        } else {
            Style::default().fg(tokens.color(tokens.text_primary, no_color))
        };
        let line = Rect::new(area.x, area.y + (index - scroll) as u16, area.width, 1);
        let style = if no_color && selected && focused {
            style.add_modifier(Modifier::REVERSED)
        } else {
            style
        };
        buffer.set_style(line, style);
        Paragraph::new(Span::styled(
            fitted(
                &ascii_safe(&format!("{marker} {}", row.text), symbols.ascii),
                area.width,
            ),
            style,
        ))
        .render(line, buffer);
    }
}
