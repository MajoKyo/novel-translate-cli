//! Read-only terminal image presentation for the versioned T19 catalog.
use crate::book_reading::{BookImageId, BookImageUseId, BookReadContext};
use crate::{BookCoverData, BookCoverDeclaration, BookCoverFailure, BookCoverResolution};
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::widgets::{Block, Borders, Clear, Paragraph, Widget, Wrap};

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

pub(crate) struct ViewerFrame {
    pub(crate) index: usize,
    pub(crate) total: usize,
    pub(crate) resource: ImageResource,
    pub(crate) occurrence: Option<BookImageUseId>,
    pub(crate) status: String,
    pub(crate) notice: String,
    pub(crate) title: String,
}

impl ViewerFrame {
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

    pub(crate) fn hit(&self, area: Rect, x: u16, y: u16) -> Option<crate::book_browser::Action> {
        self.controls(area)
            .into_iter()
            .find(|(rect, _, _)| rect.contains((x, y).into()))
            .map(|(_, action, _)| action)
    }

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
}

#[cfg(test)]
mod tests;
