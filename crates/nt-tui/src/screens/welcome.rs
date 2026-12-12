use std::path::PathBuf;

use ratatui::buffer::{Buffer, CellWidth};
use ratatui::layout::{Alignment, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::Span;
use ratatui::widgets::{Block, Padding, Paragraph, Widget, Wrap};

use crate::screens::WorkspaceFormSnapshot;
use crate::theme::{ImageSizePreset, SymbolSet, ThemeTokens};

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

pub(crate) fn welcome_layout_with(
    area: Rect,
    image_size: ImageSizePreset,
    cell_pixel_size: Option<(u16, u16)>,
) -> WelcomeLayout {
    let available_w = area.width.saturating_sub(2);
    let max_art_h = area.height.saturating_sub(9).max(1);
    let (pct, min_h, max_h) = match image_size {
        ImageSizePreset::Small => (26_u32, 5_u16, 9_u16),
        ImageSizePreset::Medium => (38_u32, 7_u16, 13_u16),
        ImageSizePreset::Large => (51_u32, 10_u16, 18_u16),
    };
    let target_art_h = (u32::from(area.height) * pct / 100) as u16;
    let art_h = target_art_h.clamp(min_h, max_h).min(max_art_h).max(1);
    let (cell_w, cell_h) = cell_pixel_size.map_or((8_u32, 16_u32), |(cw, ch)| {
        (u32::from(cw.max(1)), u32::from(ch.max(1)))
    });
    let ideal_w = (u32::from(art_h) * cell_h).div_ceil(cell_w).max(1);
    let art_w = u16::try_from(ideal_w)
        .unwrap_or(available_w)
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
pub(crate) fn artwork_area_with(
    area: Rect,
    image_size: ImageSizePreset,
    cell_pixel_size: Option<(u16, u16)>,
) -> Rect {
    welcome_layout_with(area, image_size, cell_pixel_size).artwork
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn render_with_size(
    buffer: &mut Buffer,
    area: Rect,
    recent: &[PathBuf],
    symbols: SymbolSet,
    tokens: ThemeTokens,
    no_color: bool,
    choice: Option<u8>,
    recent_label: Option<&str>,
    image_size: ImageSizePreset,
) {
    if area.width == 0 || area.height == 0 {
        return;
    }
    let layout = welcome_layout_with(area, image_size, None);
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

    let choice = choice.unwrap_or(u8::from(recent.is_empty()));
    let primary_style = if choice != 0 && !recent.is_empty() {
        Style::default()
            .fg(tokens.color(tokens.text_primary, no_color))
            .bg(tokens.color(tokens.bg, no_color))
    } else if choice != 0 {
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
    let primary_right_style = if choice != 0 {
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
        if choice == 1 {
            key_style.add_modifier(Modifier::REVERSED)
        } else {
            secondary_style
        },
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
        if choice == 2 {
            key_style.add_modifier(Modifier::REVERSED)
        } else {
            secondary_style
        },
        key_style,
    );

    let dot = if symbols.ascii { "|" } else { "·" };
    if layout.recent_y < area.bottom() {
        let line = if let Some(path) = recent.first() {
            let label = recent_label
                .or_else(|| path.file_name().and_then(|name| name.to_str()))
                .unwrap_or("Workspace");
            let extra = recent.len().saturating_sub(1);
            if extra > 0 {
                format!("Gần đây {dot} {label} (+{extra})")
            } else {
                format!("Gần đây {dot} {label}")
            }
        } else {
            "Chưa có workspace gần đây".to_owned()
        };
        Paragraph::new(line)
            .alignment(Alignment::Center)
            .style(Style::default().fg(tokens.color(tokens.text_muted, no_color)))
            .render(
                Rect::new(layout.menu_x, layout.recent_y, layout.menu_w, 1),
                buffer,
            );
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
    if form.render_fields(buffer, inner, tokens, symbols, no_color) {
        return;
    }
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
    use super::{artwork_area_with, render_with_size, welcome_layout_with};
    use crate::theme::{ImageSizePreset, SymbolMode, SymbolSet, ThemeId, ThemeTokens};
    use ratatui::buffer::Buffer;
    use ratatui::layout::Rect;
    use std::path::PathBuf;

    #[test]
    fn tc24_welcome_artwork_area_stays_inside_the_content_at_all_required_sizes() {
        for preset in ImageSizePreset::ALL {
            for (width, height) in [(72, 20), (80, 24), (100, 30), (120, 40), (160, 45)] {
                let area = Rect::new(0, 0, width, height);
                let art = artwork_area_with(area, preset, Some((8, 16)));
                assert!(art.width > 0 && art.height > 0);
                assert!(art.x >= area.x && art.y >= area.y);
                assert!(art.right() <= area.right() && art.bottom() <= area.bottom());
            }
        }
    }

    #[test]
    fn welcome_presets_scale_square_and_recent_is_single_quiet_line() {
        let area = Rect::new(0, 0, 120, 35);
        let small = welcome_layout_with(area, ImageSizePreset::Small, Some((8, 16)));
        let medium = welcome_layout_with(area, ImageSizePreset::Medium, Some((8, 16)));
        let large = welcome_layout_with(area, ImageSizePreset::Large, Some((8, 16)));
        assert!(small.artwork.height < medium.artwork.height);
        assert!(medium.artwork.height < large.artwork.height);
        assert_eq!(medium.artwork.width, medium.artwork.height * 2);

        let parent = PathBuf::from("workspace-parent");
        let recent = vec![
            parent.join("my-novel-ws"),
            parent.join("second-ws"),
            parent.join("third-ws"),
        ];
        let mut buf = Buffer::empty(area);
        render_with_size(
            &mut buf,
            area,
            &recent,
            SymbolSet::for_mode(SymbolMode::Unicode),
            ThemeTokens::for_theme(ThemeId::StarlightLibrary),
            false,
            None,
            None,
            ImageSizePreset::Medium,
        );
        let row: String = (0..area.width)
            .map(|x| buf[(x, medium.recent_y)].symbol())
            .collect();
        assert!(row.contains("Gần đây · my-novel-ws (+2)"));
        assert!(!row.contains("workspace-parent"));
        if medium.recent_y + 1 < area.bottom() {
            let next_row: String = (0..area.width)
                .map(|x| buf[(x, medium.recent_y + 1)].symbol())
                .collect();
            assert!(!next_row.contains("second-ws"));
        }
    }
}
