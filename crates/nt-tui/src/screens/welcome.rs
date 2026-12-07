use std::path::PathBuf;

use ratatui::buffer::{Buffer, CellWidth};
use ratatui::layout::{Alignment, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::Span;
use ratatui::widgets::{Block, Padding, Paragraph, Widget, Wrap};

use crate::screens::WorkspaceFormSnapshot;
use crate::theme::{SymbolSet, ThemeTokens};

#[cfg(any(windows, test))]
pub(crate) const ARTWORK_BYTES: &[u8] = include_bytes!("../../assets/welcome-art.webp");

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct WelcomeLayout {
    pub(crate) artwork: Rect,
    pub(crate) title_y: u16,
    pub(crate) subtitle_y: u16,
    pub(crate) menu_x: u16,
    pub(crate) menu_w: u16,
    pub(crate) continue_y: u16,
    pub(crate) create_y: u16,
    pub(crate) open_y: u16,
    pub(crate) recent_y: u16,
}

pub(crate) fn welcome_layout(area: Rect) -> WelcomeLayout {
    let available_w = area.width.saturating_sub(2);
    let max_art_h = area.height.saturating_sub(9).max(3);
    let target_art_h = (u32::from(area.height) * 38 / 100) as u16;
    let art_h = target_art_h.clamp(6, 14).min(max_art_h).max(1);
    let art_w = (art_h.saturating_mul(2).saturating_add(2))
        .min(available_w.max(1))
        .max(1);
    let stack_h = art_h.saturating_add(9);
    let stack_top = area
        .y
        .saturating_add(area.height.saturating_sub(stack_h) / 2);
    let artwork = Rect::new(
        area.x.saturating_add(area.width.saturating_sub(art_w) / 2),
        stack_top,
        art_w,
        art_h,
    );
    let title_y = artwork.bottom().saturating_add(1);
    let subtitle_y = title_y.saturating_add(1);
    let continue_y = subtitle_y.saturating_add(2);
    let create_y = continue_y.saturating_add(1);
    let open_y = create_y.saturating_add(1);
    let recent_y = open_y.saturating_add(2);
    let menu_w = 36_u16.min(area.width.saturating_sub(4).max(1));
    let menu_x = area.x.saturating_add(area.width.saturating_sub(menu_w) / 2);

    WelcomeLayout {
        artwork,
        title_y,
        subtitle_y,
        menu_x,
        menu_w,
        continue_y,
        create_y,
        open_y,
        recent_y,
    }
}

#[cfg(any(windows, test))]
pub(crate) fn artwork_area(area: Rect) -> Rect {
    welcome_layout(area).artwork
}

pub(crate) fn render(
    buffer: &mut Buffer,
    area: Rect,
    recent: &[PathBuf],
    symbols: SymbolSet,
    tokens: ThemeTokens,
    no_color: bool,
    _companion: Option<&str>,
) {
    if area.width == 0 || area.height == 0 {
        return;
    }
    let layout = welcome_layout(area);
    let star_y = layout
        .artwork
        .y
        .saturating_add(layout.artwork.height.saturating_sub(1) / 2);
    if star_y < area.bottom() {
        Paragraph::new(symbols.star)
            .alignment(Alignment::Center)
            .style(
                Style::default()
                    .fg(tokens.color(tokens.accent_primary, no_color))
                    .add_modifier(Modifier::BOLD),
            )
            .render(
                Rect::new(layout.artwork.x, star_y, layout.artwork.width, 1),
                buffer,
            );
    }

    if layout.title_y < area.bottom() {
        Paragraph::new("Novel Translate")
            .alignment(Alignment::Center)
            .style(
                Style::default()
                    .fg(tokens.color(tokens.accent_primary, no_color))
                    .add_modifier(Modifier::BOLD),
            )
            .render(Rect::new(area.x, layout.title_y, area.width, 1), buffer);
    }
    if layout.subtitle_y < area.bottom() {
        Paragraph::new("A journey beyond languages")
            .alignment(Alignment::Center)
            .style(Style::default().fg(tokens.color(tokens.text_secondary, no_color)))
            .render(Rect::new(area.x, layout.subtitle_y, area.width, 1), buffer);
    }

    let primary_style = if recent.is_empty() {
        Style::default()
            .fg(tokens.color(tokens.text_muted, no_color))
            .bg(tokens.color(tokens.bg, no_color))
    } else if no_color {
        Style::default().add_modifier(Modifier::REVERSED | Modifier::BOLD)
    } else {
        Style::default()
            .fg(tokens.color(tokens.accent_primary, false))
            .bg(tokens.color(tokens.surface, false))
            .add_modifier(Modifier::BOLD)
    };
    let primary_right_style = if recent.is_empty() {
        Style::default()
            .fg(tokens.color(tokens.text_muted, no_color))
            .bg(tokens.color(tokens.bg, no_color))
    } else {
        primary_style
    };
    draw_menu_row(
        buffer,
        area,
        layout.menu_x,
        layout.continue_y,
        layout.menu_w,
        &format!("{} Tiếp tục hành trình", symbols.active),
        symbols.right,
        primary_style,
        primary_right_style,
    );

    let secondary_style = Style::default()
        .fg(tokens.color(tokens.text_primary, no_color))
        .bg(tokens.color(tokens.bg, no_color));
    let key_style = Style::default()
        .fg(tokens.color(tokens.accent_primary, no_color))
        .bg(tokens.color(tokens.bg, no_color))
        .add_modifier(Modifier::BOLD);
    draw_menu_row(
        buffer,
        area,
        layout.menu_x,
        layout.create_y,
        layout.menu_w,
        &format!("{} Tạo workspace mới", symbols.inactive),
        "C",
        secondary_style,
        key_style,
    );
    draw_menu_row(
        buffer,
        area,
        layout.menu_x,
        layout.open_y,
        layout.menu_w,
        &format!("{} Mở workspace", symbols.inactive),
        "O",
        secondary_style,
        key_style,
    );

    let dot = if symbols.ascii { "|" } else { "·" };
    if recent.is_empty() {
        if layout.recent_y < area.bottom() {
            Paragraph::new("Chưa có workspace gần đây")
                .alignment(Alignment::Center)
                .style(Style::default().fg(tokens.color(tokens.text_muted, no_color)))
                .render(Rect::new(area.x, layout.recent_y, area.width, 1), buffer);
        }
    } else {
        let rows = area.bottom().saturating_sub(layout.recent_y).min(3);
        for (index, path) in recent.iter().take(usize::from(rows)).enumerate() {
            let row = layout.recent_y.saturating_add(index as u16);
            let label = path
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("Workspace");
            let line = format!("Workspace gần đây {dot} {label} {dot} {}", path.display());
            Paragraph::new(line)
                .alignment(Alignment::Center)
                .style(Style::default().fg(tokens.color(tokens.text_muted, no_color)))
                .render(Rect::new(area.x, row, area.width, 1), buffer);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_menu_row(
    buffer: &mut Buffer,
    bounds: Rect,
    x: u16,
    y: u16,
    width: u16,
    left: &str,
    right: &str,
    style: Style,
    right_style: Style,
) {
    if y >= bounds.bottom() || width == 0 {
        return;
    }
    let row_rect = Rect::new(x, y, width, 1);
    buffer.set_style(row_rect, style);
    let right_w = right.cell_width().min(width.saturating_sub(2));
    let left_x = x.saturating_add(1).min(row_rect.right());
    let right_x = row_rect.right().saturating_sub(right_w.saturating_add(1));
    let left_w = right_x.saturating_sub(left_x).saturating_sub(1);
    if left_w > 0 {
        Paragraph::new(Span::styled(left, style)).render(Rect::new(left_x, y, left_w, 1), buffer);
    }
    if right_w > 0 {
        Paragraph::new(Span::styled(right, right_style))
            .render(Rect::new(right_x, y, right_w, 1), buffer);
    }
}

pub(crate) fn render_workspace_form(
    buffer: &mut Buffer,
    area: Rect,
    form: &WorkspaceFormSnapshot,
    tokens: ThemeTokens,
    symbols: SymbolSet,
    no_color: bool,
) {
    let panel = workspace_form_panel(area);
    let block = Block::bordered()
        .border_set(symbols.border_set())
        .title(form.heading())
        .border_style(Style::default().fg(tokens.color(tokens.border_focused, no_color)))
        .style(
            Style::default()
                .fg(tokens.color(tokens.text_primary, no_color))
                .bg(tokens.color(tokens.surface_elevated, no_color)),
        )
        .padding(Padding::uniform(1));
    let inner = workspace_form_inner(panel);
    block.render(panel, buffer);
    Paragraph::new(form.body_with_symbols(symbols))
        .style(
            Style::default()
                .fg(tokens.color(tokens.text_primary, no_color))
                .bg(tokens.color(tokens.surface_elevated, no_color)),
        )
        .wrap(Wrap { trim: false })
        .render(inner, buffer);
}

pub(crate) fn workspace_form_panel(area: Rect) -> Rect {
    let width = area.width.min(72);
    let height = area.height.min(15);
    Rect::new(
        area.x.saturating_add(area.width.saturating_sub(width) / 2),
        area.y
            .saturating_add(area.height.saturating_sub(height) / 2),
        width,
        height,
    )
}

pub(crate) fn workspace_form_inner(panel: Rect) -> Rect {
    Block::bordered().padding(Padding::uniform(1)).inner(panel)
}

#[cfg(any(windows, test))]
pub(crate) fn artwork_bytes() -> &'static [u8] {
    ARTWORK_BYTES
}

#[cfg(test)]
mod tests {
    use super::artwork_area;
    use ratatui::layout::Rect;

    #[test]
    fn tc24_welcome_artwork_area_stays_inside_the_content_at_all_required_sizes() {
        for (width, height) in [(72, 20), (80, 24), (100, 30), (120, 40), (160, 45)] {
            let area = Rect::new(0, 0, width, height);
            let art = artwork_area(area);
            assert!(art.width > 0 && art.height > 0);
            assert!(art.x >= area.x && art.y >= area.y);
            assert!(art.right() <= area.right() && art.bottom() <= area.bottom());
        }
    }
}
