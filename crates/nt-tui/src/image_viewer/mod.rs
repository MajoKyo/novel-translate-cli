//! Read-only terminal image presentation for the versioned T19 catalog.
use crate::book_reading::{BookImageId, BookImageUseId, BookReadContext};
use crate::theme::{SymbolSet, ThemeTokens};
use crate::{BookCoverData, BookCoverDeclaration, BookCoverFailure, BookCoverResolution};
use ratatui::buffer::{Buffer, CellWidth};
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
#[cfg(test)]
use ratatui::widgets::{Block, Borders, Clear};
use ratatui::widgets::{Paragraph, Widget, Wrap};

/// A position in the distinct, ordered catalog. Never a `BookImageId`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CatalogImageKey(pub usize);

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ImageResource {
    pub key: CatalogImageKey,
    pub image: Option<BookImageId>,
    pub name: String,
    pub canonical_path: Option<String>,
    pub occurrences: Vec<BookImageUseId>,
    pub media_type: Option<String>,
    pub byte_len: Option<u64>,
    pub object_sha256: Option<[u8; 32]>,
    pub unavailable: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ImageCatalog {
    pub context: BookReadContext,
    pub cover: Option<CatalogImageKey>,
    pub entries: Vec<ImageResource>,
}

/// One moved, verified local source allocation; never retained in UI state.
pub struct ImageData {
    pub context: BookReadContext,
    pub image: BookImageId,
    pub name: String,
    pub media_type: String,
    pub bytes: Vec<u8>,
}

impl From<BookCoverData> for ImageData {
    fn from(data: BookCoverData) -> Self {
        Self {
            context: data.context,
            image: data.image,
            name: data.name,
            media_type: data.media_type,
            bytes: data.bytes,
        }
    }
}

impl ImageResource {
    pub(crate) fn resolution(&self, context: &BookReadContext) -> BookCoverResolution {
        if self.unavailable.is_some() || self.image.is_none() {
            return BookCoverResolution::Unavailable(BookCoverFailure::SourceUnavailable);
        }
        BookCoverResolution::Declared(Box::new(BookCoverDeclaration {
            context: context.clone(),
            image: self.image.expect("checked image identity"),
            name: self.name.clone(),
            media_type: self.media_type.clone(),
            byte_len: self.byte_len,
            object_sha256: self.object_sha256,
        }))
    }
}

#[cfg(test)]
pub(crate) fn viewport(area: Rect) -> Option<crate::cover_images::ViewportRect> {
    if area.width < 80 || area.height < 24 {
        return None;
    }
    crate::cover_images::ViewportRect::new(
        area.x.saturating_add(1),
        area.y.saturating_add(7),
        area.width.saturating_sub(2),
        area.height.saturating_sub(12),
    )
}

#[derive(Clone, Copy)]
struct ShellLayout {
    container: Rect,
    head_y: u16,
    lib_btn: Rect,
    export_btn: Rect,
    list: Rect,
    divider_x: u16,
    stage: Rect,
    viewport: Option<crate::cover_images::ViewportRect>,
    meta_y: u16,
    prev_btn: Rect,
    counter_rect: Rect,
    next_btn: Rect,
    details_y: u16,
    actions_y: u16,
    notice_y: u16,
}

fn image_head_labels(ascii: bool) -> (&'static str, &'static str) {
    if ascii {
        ("< Thu vien", "Xuat EPUB >")
    } else {
        ("‹ Thư viện", "Xuất EPUB ›")
    }
}

fn image_pager_labels(ascii: bool) -> (&'static str, &'static str) {
    if ascii {
        ("< Truoc", "Sau >")
    } else {
        ("‹ Trước", "Sau ›")
    }
}

fn viewer_shell_layout(
    main_area: Rect,
    symbol_mode: crate::theme::SymbolMode,
    total_images: usize,
    current_index: usize,
    image_size: crate::theme::ImageSizePreset,
) -> ShellLayout {
    let empty = ShellLayout {
        container: Rect::default(),
        head_y: main_area.y,
        lib_btn: Rect::default(),
        export_btn: Rect::default(),
        list: Rect::default(),
        divider_x: main_area.x,
        stage: Rect::default(),
        viewport: None,
        meta_y: main_area.y,
        prev_btn: Rect::default(),
        counter_rect: Rect::default(),
        next_btn: Rect::default(),
        details_y: main_area.y,
        actions_y: main_area.y,
        notice_y: main_area.y,
    };
    if main_area.width < 40 || main_area.height < 11 {
        return empty;
    }
    let symbols = SymbolSet::for_mode(symbol_mode);
    let container_w = main_area.width.saturating_sub(4).min(100);
    let container_x = main_area
        .x
        .saturating_add(main_area.width.saturating_sub(container_w) / 2);
    let container_y = main_area.y.saturating_add(1);
    let container_h = main_area.height.saturating_sub(1);
    let container = Rect::new(container_x, container_y, container_w, container_h);

    let (lib_label, export_label) = image_head_labels(symbols.ascii);
    let lib_w = lib_label.cell_width();
    let exp_w = export_label.cell_width();
    let export_btn = Rect::new(
        container.right().saturating_sub(exp_w),
        container.y,
        exp_w,
        1,
    );
    let lib_btn = Rect::new(
        export_btn.x.saturating_sub(lib_w.saturating_add(2)),
        container.y,
        lib_w,
        1,
    );

    let list_w = if container.width >= 88 { 27 } else { 19 }.min(container.width / 3);
    let body_y = container.y.saturating_add(2);
    let body_h = container.bottom().saturating_sub(body_y);
    let list = Rect::new(container.x, body_y, list_w, body_h);
    let divider_x = list.right();
    let right_x = divider_x.saturating_add(2);
    let right_w = container.right().saturating_sub(right_x);

    let compact_details = body_h < 12;
    let details_h: u16 = if compact_details { 1 } else { 2 };
    let reserved_bottom = 4_u16
        .saturating_add(details_h)
        .saturating_add(u16::from(body_h >= 12));
    let stage_h = body_h.saturating_sub(reserved_bottom).max(2);
    let stage = Rect::new(right_x, body_y, right_w, stage_h);
    let (vp_w, vp_h) = match image_size {
        crate::theme::ImageSizePreset::Small => (
            (u32::from(stage.width) * 60 / 100).max(8) as u16,
            (u32::from(stage.height) * 60 / 100).max(2) as u16,
        ),
        crate::theme::ImageSizePreset::Medium => (
            (u32::from(stage.width) * 82 / 100).max(8) as u16,
            (u32::from(stage.height) * 82 / 100).max(2) as u16,
        ),
        crate::theme::ImageSizePreset::Large => (stage.width, stage.height),
    };
    let vp_w = vp_w.min(stage.width);
    let vp_h = vp_h.min(stage.height);
    let vp_x = stage.x.saturating_add(stage.width.saturating_sub(vp_w) / 2);
    let vp_y = stage
        .y
        .saturating_add(stage.height.saturating_sub(vp_h) / 2);
    let viewport = if vp_w >= 8 && vp_h >= 2 {
        crate::cover_images::ViewportRect::new(vp_x, vp_y, vp_w, vp_h)
    } else {
        None
    };

    let last_y = container.bottom().saturating_sub(1);
    let notice_y = last_y;
    let actions_y = notice_y.saturating_sub(1).max(body_y);
    let details_y = actions_y.saturating_sub(details_h).max(body_y);
    let pager_y = details_y.saturating_sub(1).max(body_y);
    let meta_y = pager_y.saturating_sub(1).max(body_y);

    let (prev_label, next_label) = image_pager_labels(symbols.ascii);
    let counter_text = format!("{}/{}", current_index + 1, total_images.max(1));
    let prev_w = prev_label.cell_width();
    let ctr_w = counter_text.cell_width();
    let next_w = next_label.cell_width();
    let gap = 3_u16;
    let total_pager_w = prev_w
        .saturating_add(gap)
        .saturating_add(ctr_w)
        .saturating_add(gap)
        .saturating_add(next_w)
        .min(right_w);
    let pager_x = right_x.saturating_add(right_w.saturating_sub(total_pager_w) / 2);
    let prev_btn = Rect::new(pager_x, pager_y, prev_w.min(right_w), 1);
    let counter_rect = Rect::new(
        prev_btn.right().saturating_add(gap).min(container.right()),
        pager_y,
        ctr_w.min(container.right().saturating_sub(prev_btn.right())),
        1,
    );
    let next_btn = Rect::new(
        counter_rect
            .right()
            .saturating_add(gap)
            .min(container.right().saturating_sub(next_w)),
        pager_y,
        next_w.min(right_w),
        1,
    );

    ShellLayout {
        container,
        head_y: container.y,
        lib_btn,
        export_btn,
        list,
        divider_x,
        stage,
        viewport,
        meta_y,
        prev_btn,
        counter_rect,
        next_btn,
        details_y,
        actions_y,
        notice_y,
    }
}

pub(crate) fn shell_viewport_with(
    main_area: Rect,
    image_size: crate::theme::ImageSizePreset,
) -> Option<crate::cover_images::ViewportRect> {
    viewer_shell_layout(
        main_area,
        crate::theme::SymbolMode::Unicode,
        1,
        0,
        image_size,
    )
    .viewport
}

pub(crate) struct ViewerFrame {
    pub(crate) index: usize,
    pub(crate) total: usize,
    pub(crate) resource: ImageResource,
    pub(crate) entries: Vec<(CatalogImageKey, String, bool)>,
    pub(crate) occurrence: Option<BookImageUseId>,
    pub(crate) status: String,
    pub(crate) notice: String,
    pub(crate) title: String,
    pub(crate) image_size: crate::theme::ImageSizePreset,
}

impl ViewerFrame {
    #[cfg(test)]
    fn controls(&self, area: Rect) -> Vec<(Rect, crate::book_browser::Action, &'static str)> {
        use crate::book_browser::Action;
        use crate::image_actions::ImageAction;
        let mut controls = vec![
            (Action::PreviousImage, "[← Trước]"),
            (Action::NextImage, "[→ Tiếp]"),
            (Action::Back, "[Esc Trở về]"),
            (Action::Help, "[F1 Giúp]"),
        ];
        if let Some(image) = self.resource.image {
            controls.extend([
                (Action::ImageAction(ImageAction::Reveal), "[O Mở thư mục]"),
                (
                    Action::ImageAction(ImageAction::SaveCopy),
                    "[S Lưu bản sao]",
                ),
                (Action::Uses(image), "[U Vị trí]"),
            ]);
        }
        let mut x = area.x;
        let mut y = area.bottom().saturating_sub(3);
        let mut output = Vec::new();
        use ratatui::buffer::CellWidth;
        for (action, label) in controls {
            let width = label.cell_width();
            if x.saturating_add(width) > area.right() {
                x = area.x;
                y = y.saturating_add(1);
            }
            output.push((Rect::new(x, y, width.min(area.width), 1), action, label));
            x = x.saturating_add(width + 1);
        }
        output
    }

    #[cfg(test)]
    pub(crate) fn hit(&self, area: Rect, x: u16, y: u16) -> Option<crate::book_browser::Action> {
        self.controls(area)
            .into_iter()
            .find(|(rect, _, _)| rect.contains((x, y).into()))
            .map(|(_, action, _)| action)
    }

    #[cfg(test)]
    pub(crate) fn render(&self, buffer: &mut Buffer, area: Rect, state: &crate::state::AppState) {
        if area.width < 80 || area.height < 24 {
            crate::rendering::render(buffer, area, state);
            return;
        }
        Clear.render(area, buffer);
        Paragraph::new("Novel Translate — Xem ảnh EPUB")
            .render(Rect::new(area.x, area.y, area.width, 1), buffer);
        Paragraph::new(self.title.as_str())
            .render(Rect::new(area.x, area.y + 1, area.width, 1), buffer);
        Paragraph::new(format!(
            "Ảnh {} / {} · {}",
            self.index + 1,
            self.total,
            self.resource.name
        ))
        .render(Rect::new(area.x, area.y + 3, area.width, 1), buffer);
        let location = self
            .resource
            .canonical_path
            .as_deref()
            .unwrap_or("Không có đường dẫn nguồn hợp lệ");
        Paragraph::new(location).render(Rect::new(area.x, area.y + 4, area.width, 1), buffer);
        let body = Rect::new(
            area.x,
            area.y + 6,
            area.width,
            area.height.saturating_sub(10),
        );
        Block::default()
            .borders(Borders::ALL)
            .title("Ảnh nguyên tác")
            .render(body, buffer);
        if let Some(vp) = viewport(area) {
            let rect = Rect::new(vp.x(), vp.y(), vp.width(), vp.height());
            let reason = self.resource.unavailable.as_deref().unwrap_or(&self.status);
            if !reason.contains("Đang hiển thị (Sixel)") {
                Paragraph::new(reason)
                    .wrap(Wrap { trim: false })
                    .render(rect, buffer);
            }
        }
        for (rect, _, label) in self.controls(area) {
            Paragraph::new(label)
                .style(Style::default().add_modifier(Modifier::BOLD))
                .render(rect, buffer);
        }
        Paragraph::new(self.notice.as_str())
            .render(Rect::new(area.x, area.bottom() - 4, area.width, 1), buffer);
        let hint = if self.occurrence.is_some() {
            "←/→ Duyệt ảnh · G Đến lần xuất hiện đã chọn · F1 Giúp · Esc Trở về"
        } else {
            "←/→ Duyệt ảnh · O Mở thư mục · S Lưu bản sao · F1 Giúp · Esc Trở về"
        };
        Paragraph::new(hint).render(Rect::new(area.x, area.bottom() - 1, area.width, 1), buffer);
        if state.help_open() {
            let footer = Rect::new(area.x, area.bottom() - 1, area.width, 1);
            Clear.render(footer, buffer);
            Paragraph::new("Esc: Đóng trợ giúp · Ctrl+C: Thoát").render(footer, buffer);
            Clear.render(body, buffer);
            Paragraph::new("Xem ảnh EPUB\n\n←/→: ảnh trước/tiếp theo thứ tự toàn tập, giữ ở hai biên.\nEsc: trở về đúng control, hàng và vị trí nguyên tác nơi mở.\nO: mở thư mục chứa ảnh. S: lưu bản sao (hành động riêng).\nU: các vị trí trong nguyên tác. G: đến lần xuất hiện đã chọn.\n\nF1 mở trợ giúp; Esc đóng trợ giúp trước. Ctrl+C thoát ứng dụng.\nẢnh lỗi/terminal thiếu Sixel vẫn cho phép tiến/lùi và trở về.")
                .wrap(Wrap { trim: false }).block(Block::default().borders(Borders::ALL).title("Trợ giúp ảnh"))
                .render(body, buffer);
        }
    }

    fn shell_controls(
        &self,
        layout: ShellLayout,
        symbols: SymbolSet,
    ) -> Vec<(Rect, crate::book_browser::Action, &'static str)> {
        use crate::book_browser::Action;
        use crate::image_actions::ImageAction;
        let (lib_label, export_label) = image_head_labels(symbols.ascii);
        let (prev_label, next_label) = image_pager_labels(symbols.ascii);
        let mut buttons = vec![
            (layout.lib_btn, Action::GoLibrary, lib_label),
            (layout.export_btn, Action::GoExport, export_label),
            (layout.prev_btn, Action::PreviousImage, prev_label),
            (layout.next_btn, Action::NextImage, next_label),
        ];

        let mut items: Vec<(Action, &'static str)> = Vec::new();
        if let Some(image) = self.resource.image {
            items.extend([
                (Action::ImageAction(ImageAction::Reveal), "Mở thư mục (O)"),
                (
                    Action::ImageAction(ImageAction::SaveCopy),
                    "Lưu bản sao (S)",
                ),
                (Action::Uses(image), "Vị trí (U)"),
            ]);
        }
        if let Some(occ) = self.occurrence {
            items.push((Action::Occurrence(occ), "Đến vị trí (G)"));
        }
        let size_label = match (symbols.ascii, self.image_size) {
            (false, crate::theme::ImageSizePreset::Small) => "Cỡ: Nhỏ",
            (false, crate::theme::ImageSizePreset::Medium) => "Cỡ: Vừa",
            (false, crate::theme::ImageSizePreset::Large) => "Cỡ: Lớn",
            (true, crate::theme::ImageSizePreset::Small) => "Co: Nho",
            (true, crate::theme::ImageSizePreset::Medium) => "Co: Vua",
            (true, crate::theme::ImageSizePreset::Large) => "Co: Lon",
        };
        items.push((Action::CycleImageSize, size_label));
        items.push((Action::Back, "Quay lại (Esc)"));

        if items.iter().map(|(_, s)| s.cell_width()).sum::<u16>() + items.len() as u16 - 1
            > layout.stage.width
        {
            for (action, label) in &mut items {
                *label = match action {
                    Action::ImageAction(ImageAction::Reveal) => "O Mở",
                    Action::ImageAction(ImageAction::SaveCopy) => "S Lưu",
                    Action::Uses(_) => "U Vị trí",
                    Action::Occurrence(_) => "G Đến",
                    Action::Back => "Esc Lùi",
                    _ => *label,
                };
            }
        }
        type FittedControls = (Vec<(Action, &'static str, u16)>, u16);

        let fit_with_sep = |sep: u16| -> Option<FittedControls> {
            let mut fitted = Vec::new();
            let mut total_w = 0_u16;
            for (action, label) in &items {
                let w = label.cell_width();
                let add_w = if fitted.is_empty() {
                    w
                } else {
                    w.saturating_add(sep)
                };
                if total_w.saturating_add(add_w) <= layout.stage.width {
                    total_w = total_w.saturating_add(add_w);
                    fitted.push((action.clone(), *label, w));
                } else {
                    return None;
                }
            }
            Some((fitted, total_w))
        };

        let (sep_w, fitted_items, total_w) = fit_with_sep(3)
            .map(|(f, w)| (3_u16, f, w))
            .or_else(|| fit_with_sep(2).map(|(f, w)| (2_u16, f, w)))
            .or_else(|| fit_with_sep(1).map(|(f, w)| (1_u16, f, w)))
            .unwrap_or_else(|| {
                let sep = 2_u16;
                let mut fitted = Vec::new();
                let mut total_w = 0_u16;
                for (action, label) in items {
                    let w = label.cell_width();
                    let add_w = if fitted.is_empty() {
                        w
                    } else {
                        w.saturating_add(sep)
                    };
                    if total_w.saturating_add(add_w) <= layout.stage.width {
                        total_w = total_w.saturating_add(add_w);
                        fitted.push((action, label, w));
                    }
                }
                (sep, fitted, total_w)
            });

        let mut x = layout
            .stage
            .x
            .saturating_add(layout.stage.width.saturating_sub(total_w) / 2);
        for (action, label, w) in fitted_items {
            buttons.push((Rect::new(x, layout.actions_y, w, 1), action, label));
            x = x.saturating_add(w).saturating_add(sep_w);
        }
        buttons
    }

    pub(crate) fn hit_in_shell(
        &self,
        main_area: Rect,
        symbol_mode: crate::theme::SymbolMode,
        x: u16,
        y: u16,
    ) -> Option<crate::book_browser::Action> {
        let symbols = SymbolSet::for_mode(symbol_mode);
        let layout = viewer_shell_layout(
            main_area,
            symbol_mode,
            self.total,
            self.index,
            self.image_size,
        );
        if layout.container.is_empty() {
            return None;
        }
        if let Some((_, action, _)) = self
            .shell_controls(layout, symbols)
            .into_iter()
            .find(|(rect, _, _)| rect.contains((x, y).into()))
        {
            return Some(action);
        }
        if layout.list.contains((x, y).into()) {
            let visible_rows = usize::from(layout.list.height.saturating_sub(1));
            let scroll = list_scroll_offset(self.index, self.entries.len(), visible_rows);
            let row_offset = usize::from(y.saturating_sub(layout.list.y.saturating_add(1)));
            if y > layout.list.y
                && let Some((key, _, _)) = self.entries.get(scroll + row_offset)
            {
                return Some(crate::book_browser::Action::CatalogImage(*key));
            }
        }
        None
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn render_in_shell(
        &self,
        buffer: &mut Buffer,
        main_area: Rect,
        tokens: ThemeTokens,
        symbols: SymbolSet,
        no_color: bool,
    ) {
        let layout = viewer_shell_layout(
            main_area,
            if symbols.ascii {
                crate::theme::SymbolMode::Ascii
            } else {
                crate::theme::SymbolMode::Unicode
            },
            self.total,
            self.index,
            self.image_size,
        );
        if layout.container.is_empty() {
            return;
        }
        let divider = if symbols.ascii { "|" } else { "·" };
        let header_text = format!("Hình ảnh {divider} {}", self.title);
        Paragraph::new(Span::styled(
            header_text,
            Style::default()
                .fg(tokens.color(tokens.accent_primary, no_color))
                .add_modifier(Modifier::BOLD),
        ))
        .render(
            Rect::new(
                layout.container.x,
                layout.head_y,
                layout
                    .lib_btn
                    .x
                    .saturating_sub(layout.container.x.saturating_add(1)),
                1,
            ),
            buffer,
        );

        // Divider under image-browser header
        let div_char = if symbols.ascii { "-" } else { "─" };
        let rule: String =
            std::iter::repeat_n(div_char, usize::from(layout.container.width)).collect();
        Paragraph::new(Span::styled(
            rule,
            Style::default().fg(tokens.color(tokens.divider, no_color)),
        ))
        .render(
            Rect::new(
                layout.container.x,
                layout.head_y.saturating_add(1),
                layout.container.width,
                1,
            ),
            buffer,
        );

        // Left image catalog list (bg background + right divider │, surface highlight on active row)
        buffer.set_style(
            layout.list,
            Style::default().bg(tokens.color(tokens.bg, no_color)),
        );
        Paragraph::new(Span::styled(
            "Danh sách ảnh",
            Style::default()
                .fg(tokens.color(tokens.text_muted, no_color))
                .add_modifier(Modifier::BOLD),
        ))
        .render(
            Rect::new(layout.list.x, layout.list.y, layout.list.width, 1),
            buffer,
        );

        let visible_rows = usize::from(layout.list.height.saturating_sub(1));
        let scroll = list_scroll_offset(self.index, self.entries.len(), visible_rows);
        for (view_idx, (idx, (_, label, _))) in self
            .entries
            .iter()
            .enumerate()
            .skip(scroll)
            .take(visible_rows)
            .enumerate()
        {
            let selected = idx == self.index;
            let marker = if selected {
                symbols.active
            } else {
                symbols.inactive
            };
            let style = if selected {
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
                    .fg(tokens.color(tokens.text_secondary, no_color))
                    .bg(tokens.color(tokens.bg, no_color))
            };
            let row_rect = Rect::new(
                layout.list.x,
                layout
                    .list
                    .y
                    .saturating_add(1)
                    .saturating_add(view_idx as u16),
                layout.list.width,
                1,
            );
            buffer.set_style(row_rect, style);
            let title = if label.cell_width() + 3 > row_rect.width && label.starts_with("Ảnh bìa (")
            {
                "Ảnh bìa"
            } else {
                label.as_str()
            };
            let text = if title.cell_width() + 3 > row_rect.width {
                let mut short = String::new();
                for ch in title.chars() {
                    if short.cell_width() + ch.to_string().cell_width() + 6 > row_rect.width {
                        break;
                    }
                    short.push(ch);
                }
                format!("{short}...")
            } else {
                title.to_string()
            };
            Paragraph::new(Span::styled(format!(" {marker} {text}"), style))
                .render(row_rect, buffer);
        }

        let v_div = if symbols.ascii { "|" } else { "│" };
        for row_y in layout.list.y..layout.list.bottom() {
            if let Some(cell) = buffer.cell_mut((layout.divider_x, row_y)) {
                cell.set_symbol(v_div);
                cell.set_style(Style::default().fg(tokens.color(tokens.divider, no_color)));
            }
        }

        // Right Sixel / Fallback Stage (clean borderless canvas centered cleanly)
        if layout.viewport.is_some() {
            let reason = self.resource.unavailable.as_deref().unwrap_or(&self.status);
            if !reason.contains("Đang hiển thị (Sixel)") {
                let clean_reason = if symbols.ascii {
                    reason
                        .replace('·', "|")
                        .replace('…', "...")
                        .replace('–', "-")
                } else {
                    reason.to_owned()
                };
                let center_y = layout
                    .stage
                    .y
                    .saturating_add(layout.stage.height.saturating_sub(3) / 2);
                Paragraph::new(vec![
                    Line::from(Span::styled(
                        symbols.inactive,
                        Style::default().fg(tokens.color(tokens.accent_secondary, no_color)),
                    )),
                    Line::from(Span::styled(
                        self.resource.name.as_str(),
                        Style::default().fg(tokens.color(tokens.text_primary, no_color)),
                    )),
                    Line::from(Span::styled(
                        clean_reason,
                        Style::default().fg(tokens.color(tokens.text_muted, no_color)),
                    )),
                ])
                .alignment(ratatui::layout::Alignment::Center)
                .wrap(Wrap { trim: true })
                .render(
                    Rect::new(
                        layout.stage.x,
                        center_y,
                        layout.stage.width,
                        layout.stage.bottom().saturating_sub(center_y),
                    ),
                    buffer,
                );
            }
        }

        // Centered Meta, Pager, Phase 07 Details, and Quiet Actions
        let location = self
            .resource
            .canonical_path
            .as_deref()
            .unwrap_or("Không có đường dẫn nguồn hợp lệ");
        let meta = format!("{} {divider} {location}", self.resource.name);
        Paragraph::new(Span::styled(
            meta,
            Style::default().fg(tokens.color(tokens.text_muted, no_color)),
        ))
        .alignment(ratatui::layout::Alignment::Center)
        .render(
            Rect::new(layout.stage.x, layout.meta_y, layout.stage.width, 1),
            buffer,
        );

        if !layout.counter_rect.is_empty() {
            Paragraph::new(Span::styled(
                format!("{}/{}", self.index + 1, self.total.max(1)),
                Style::default().fg(tokens.color(tokens.text_secondary, no_color)),
            ))
            .render(layout.counter_rect, buffer);
        }

        let occ_note = if self.resource.occurrences.is_empty() {
            "Chưa gắn vị trí trong chương".to_owned()
        } else {
            format!("{} lần xuất hiện", self.resource.occurrences.len())
        };
        let details_h = layout.actions_y.saturating_sub(layout.details_y).max(1);
        let detail_lines = if details_h == 1 {
            vec![Line::from(Span::styled(
                format!("Chi tiết {divider} {occ_note} {divider} images/edit/: Phase 07"),
                Style::default().fg(tokens.color(tokens.text_secondary, no_color)),
            ))]
        } else {
            vec![
                Line::from(Span::styled(
                    format!("Chi tiết {divider} {occ_note}"),
                    Style::default().fg(tokens.color(tokens.text_secondary, no_color)),
                )),
                Line::from(Span::styled(
                    "Đối khớp images/edit/: Đang phát triển (Phase 07)",
                    Style::default().fg(tokens.color(tokens.info, no_color)),
                )),
            ]
        };
        Paragraph::new(detail_lines)
            .alignment(ratatui::layout::Alignment::Center)
            .render(
                Rect::new(
                    layout.stage.x,
                    layout.details_y,
                    layout.stage.width,
                    details_h,
                ),
                buffer,
            );

        for (rect, action, label) in self.shell_controls(layout, symbols) {
            let color = match action {
                crate::book_browser::Action::GoLibrary
                | crate::book_browser::Action::GoExport
                | crate::book_browser::Action::Back => tokens.text_muted,
                crate::book_browser::Action::CycleImageSize => tokens.text_secondary,
                _ => tokens.accent_primary,
            };
            Paragraph::new(Span::styled(
                label,
                Style::default().fg(tokens.color(color, no_color)),
            ))
            .render(rect, buffer);
        }

        if !self.notice.is_empty() {
            let notice = if symbols.ascii {
                self.notice
                    .replace('·', "|")
                    .replace('…', "...")
                    .replace('–', "-")
            } else {
                self.notice.clone()
            };
            Paragraph::new(Span::styled(
                notice,
                Style::default().fg(tokens.color(tokens.accent_secondary, no_color)),
            ))
            .alignment(ratatui::layout::Alignment::Center)
            .render(
                Rect::new(layout.stage.x, layout.notice_y, layout.stage.width, 1),
                buffer,
            );
        }
    }
}

fn list_scroll_offset(index: usize, total: usize, visible: usize) -> usize {
    if visible == 0 || total <= visible {
        return 0;
    }
    let max_scroll = total.saturating_sub(visible);
    index
        .saturating_sub(visible.saturating_sub(1))
        .min(max_scroll)
}

#[cfg(test)]
mod tests;
