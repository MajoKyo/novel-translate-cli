//! Read-only terminal image presentation for the versioned T19 catalog.
use crate::book_reading::{BookImageId, BookImageUseId, BookReadContext};
use crate::theme::{SymbolSet, ThemeTokens};
use crate::{BookCoverData, BookCoverDeclaration, BookCoverFailure, BookCoverResolution};
use ratatui::buffer::{Buffer, CellWidth};
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Paragraph, Widget, Wrap};
#[cfg(test)]
use ratatui::widgets::{Borders, Clear};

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
    head_y: u16,
    lib_btn: Rect,
    export_btn: Rect,
    list: Rect,
    stage: Rect,
    viewport: Option<crate::cover_images::ViewportRect>,
    meta_y: u16,
    pager_y: u16,
    prev_btn: Rect,
    next_btn: Rect,
    details_y: u16,
    actions_y: u16,
    notice_y: u16,
}

fn viewer_shell_layout(main_area: Rect, symbol_mode: crate::theme::SymbolMode) -> ShellLayout {
    let empty = ShellLayout {
        head_y: main_area.y,
        lib_btn: Rect::default(),
        export_btn: Rect::default(),
        list: Rect::default(),
        stage: Rect::default(),
        viewport: None,
        meta_y: main_area.y,
        pager_y: main_area.y,
        prev_btn: Rect::default(),
        next_btn: Rect::default(),
        details_y: main_area.y,
        actions_y: main_area.y,
        notice_y: main_area.y,
    };
    if main_area.width < 40 || main_area.height < 10 {
        return empty;
    }
    let symbols = SymbolSet::for_mode(symbol_mode);
    let lib_label = if symbols.ascii {
        "[< Thư viện]"
    } else {
        "[‹ Thư viện]"
    };
    let export_label = if symbols.ascii {
        "[Xuất EPUB >]"
    } else {
        "[Xuất EPUB ›]"
    };
    let lib_w = lib_label.cell_width();
    let exp_w = export_label.cell_width();
    let export_btn = Rect::new(
        main_area.right().saturating_sub(exp_w),
        main_area.y,
        exp_w,
        1,
    );
    let lib_btn = Rect::new(
        export_btn.x.saturating_sub(lib_w.saturating_add(1)),
        main_area.y,
        lib_w,
        1,
    );
    let list_w = if main_area.width >= 90 { 27 } else { 19 }.min(main_area.width / 3);
    let body_y = main_area.y.saturating_add(2);
    let body_h = main_area.height.saturating_sub(2);
    let list = Rect::new(main_area.x, body_y, list_w, body_h);
    let right_x = main_area.x.saturating_add(list_w).saturating_add(2);
    let right_w = main_area.right().saturating_sub(right_x);
    let reserved_bottom = 6_u16;
    let stage_h = body_h.saturating_sub(reserved_bottom).max(4);
    let stage = Rect::new(right_x, body_y, right_w, stage_h);
    let inner_w = stage.width.saturating_sub(2);
    let inner_h = stage.height.saturating_sub(2);
    let viewport = if inner_w >= 8 && inner_h >= 2 {
        crate::cover_images::ViewportRect::new(
            stage.x.saturating_add(1),
            stage.y.saturating_add(1),
            inner_w,
            inner_h,
        )
    } else {
        None
    };
    let meta_y = stage.bottom();
    let pager_y = meta_y
        .saturating_add(1)
        .min(main_area.bottom().saturating_sub(1));
    let details_y = pager_y
        .saturating_add(1)
        .min(main_area.bottom().saturating_sub(1));
    let actions_y = details_y
        .saturating_add(2)
        .min(main_area.bottom().saturating_sub(1));
    let notice_y = main_area.bottom().saturating_sub(1);
    let prev_label = if symbols.ascii {
        "[< Trước]"
    } else {
        "[‹ Trước]"
    };
    let next_label = if symbols.ascii {
        "[Sau >]"
    } else {
        "[Sau ›]"
    };
    let prev_btn = Rect::new(right_x, pager_y, prev_label.cell_width().min(right_w), 1);
    let next_btn = Rect::new(
        prev_btn
            .right()
            .saturating_add(8)
            .min(main_area.right().saturating_sub(next_label.cell_width())),
        pager_y,
        next_label.cell_width().min(right_w),
        1,
    );
    ShellLayout {
        head_y: main_area.y,
        lib_btn,
        export_btn,
        list,
        stage,
        viewport,
        meta_y,
        pager_y,
        prev_btn,
        next_btn,
        details_y,
        actions_y,
        notice_y,
    }
}

pub(crate) fn shell_viewport(main_area: Rect) -> Option<crate::cover_images::ViewportRect> {
    viewer_shell_layout(main_area, crate::theme::SymbolMode::Unicode).viewport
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
        let mut buttons = Vec::new();
        buttons.push((
            layout.lib_btn,
            Action::GoLibrary,
            if symbols.ascii {
                "[< Thư viện]"
            } else {
                "[‹ Thư viện]"
            },
        ));
        buttons.push((
            layout.export_btn,
            Action::GoExport,
            if symbols.ascii {
                "[Xuất EPUB >]"
            } else {
                "[Xuất EPUB ›]"
            },
        ));
        buttons.push((
            layout.prev_btn,
            Action::PreviousImage,
            if symbols.ascii {
                "[< Trước]"
            } else {
                "[‹ Trước]"
            },
        ));
        buttons.push((
            layout.next_btn,
            Action::NextImage,
            if symbols.ascii {
                "[Sau >]"
            } else {
                "[Sau ›]"
            },
        ));
        let mut x = layout.stage.x;
        let max_right = layout.stage.right();
        let row_y = layout.actions_y;
        let mut items: Vec<(Action, &'static str)> = vec![(Action::Back, "[Esc Trở về]")];
        if let Some(image) = self.resource.image {
            items.extend([
                (Action::ImageAction(ImageAction::Reveal), "[O Mở thư mục]"),
                (
                    Action::ImageAction(ImageAction::SaveCopy),
                    "[S Lưu bản sao]",
                ),
                (Action::Uses(image), "[U Vị trí]"),
            ]);
        }
        if let Some(occ) = self.occurrence {
            items.push((Action::Occurrence(occ), "[G Đến vị trí]"));
        }
        for (action, label) in items {
            let width = label.cell_width();
            if x.saturating_add(width) <= max_right {
                buttons.push((Rect::new(x, row_y, width, 1), action, label));
            }
            x = x.saturating_add(width.saturating_add(1));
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
        let layout = viewer_shell_layout(main_area, symbol_mode);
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
        if main_area.width < 40 || main_area.height < 10 {
            return;
        }
        let layout = viewer_shell_layout(
            main_area,
            if symbols.ascii {
                crate::theme::SymbolMode::Ascii
            } else {
                crate::theme::SymbolMode::Unicode
            },
        );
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
                main_area.x,
                layout.head_y,
                layout
                    .lib_btn
                    .x
                    .saturating_sub(main_area.x.saturating_add(1)),
                1,
            ),
            buffer,
        );

        // Divider under image-browser header
        let div_char = if symbols.ascii { "-" } else { "─" };
        let rule: String = std::iter::repeat_n(div_char, usize::from(main_area.width)).collect();
        Paragraph::new(Span::styled(
            rule,
            Style::default().fg(tokens.color(tokens.divider, no_color)),
        ))
        .render(
            Rect::new(
                main_area.x,
                layout.head_y.saturating_add(1),
                main_area.width,
                1,
            ),
            buffer,
        );

        // Left image catalog list
        buffer.set_style(
            layout.list,
            Style::default().bg(tokens.color(tokens.surface, no_color)),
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
                Style::default()
                    .fg(tokens.color(tokens.selection_fg, no_color))
                    .bg(tokens.color(tokens.selection_bg, no_color))
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(tokens.color(tokens.text_secondary, no_color))
            };
            let line_text = format!("{marker} {label}");
            Paragraph::new(Span::styled(line_text, style)).render(
                Rect::new(
                    layout.list.x,
                    layout
                        .list
                        .y
                        .saturating_add(1)
                        .saturating_add(view_idx as u16),
                    layout.list.width,
                    1,
                ),
                buffer,
            );
        }

        // Right Sixel / Fallback Stage
        let stage_block = Block::bordered()
            .border_set(symbols.border_set())
            .border_style(Style::default().fg(tokens.color(tokens.border, no_color)))
            .style(Style::default().bg(tokens.color(tokens.surface, no_color)))
            .title("Sân khấu ảnh nguyên tác");
        stage_block.render(layout.stage, buffer);
        if let Some(vp) = layout.viewport {
            let rect = Rect::new(vp.x(), vp.y(), vp.width(), vp.height());
            let reason = self.resource.unavailable.as_deref().unwrap_or(&self.status);
            if !reason.contains("Đang hiển thị (Sixel)") {
                let fallback = format!(
                    "{}  {}\n{}",
                    symbols.inactive,
                    self.resource.name,
                    if symbols.ascii {
                        reason
                            .replace('·', "|")
                            .replace('…', "...")
                            .replace('–', "-")
                    } else {
                        reason.to_owned()
                    }
                );
                Paragraph::new(fallback)
                    .style(Style::default().fg(tokens.color(tokens.text_muted, no_color)))
                    .wrap(Wrap { trim: true })
                    .render(rect, buffer);
            }
        }

        // Meta & Pager & Phase 07 Details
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
        .render(
            Rect::new(layout.stage.x, layout.meta_y, layout.stage.width, 1),
            buffer,
        );

        let counter_x = layout.prev_btn.right().saturating_add(1);
        let counter_w = layout.next_btn.x.saturating_sub(counter_x);
        if counter_w > 0 {
            Paragraph::new(Span::styled(
                format!("{}/{}", self.index + 1, self.total.max(1)),
                Style::default().fg(tokens.color(tokens.text_secondary, no_color)),
            ))
            .render(Rect::new(counter_x, layout.pager_y, counter_w, 1), buffer);
        }

        let occ_note = if self.resource.occurrences.is_empty() {
            "Chưa gắn vị trí trong chương".to_owned()
        } else {
            format!("{} lần xuất hiện", self.resource.occurrences.len())
        };
        let detail_lines = vec![
            Line::from(Span::styled(
                format!("Chi tiết {divider} {occ_note}"),
                Style::default().fg(tokens.color(tokens.text_secondary, no_color)),
            )),
            Line::from(Span::styled(
                "Đối khớp images/edit/: Đang phát triển (Phase 07)",
                Style::default().fg(tokens.color(tokens.info, no_color)),
            )),
        ];
        Paragraph::new(detail_lines).render(
            Rect::new(layout.stage.x, layout.details_y, layout.stage.width, 2),
            buffer,
        );

        for (rect, _, label) in self.shell_controls(layout, symbols) {
            Paragraph::new(Span::styled(
                label,
                Style::default()
                    .fg(tokens.color(tokens.accent_primary, no_color))
                    .add_modifier(Modifier::BOLD),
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
