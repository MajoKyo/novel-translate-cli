use std::path::PathBuf;

use ratatui::buffer::Buffer;
use ratatui::layout::{Alignment, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span, Text};
use ratatui::widgets::{Block, Padding, Paragraph, Widget, Wrap};

use crate::screens::WorkspaceFormSnapshot;
use crate::theme::{SymbolSet, ThemeTokens};

const ART_HEIGHT: u16 = 8;
const ART_WIDTH: u16 = 16;

#[cfg(any(windows, test))]
pub(crate) const ARTWORK_BYTES: &[u8] = include_bytes!("../../assets/welcome-art.webp");

pub(crate) fn artwork_area(area: Rect) -> Rect {
    let width = ART_WIDTH.min(area.width.saturating_sub(2));
    let height = ART_HEIGHT.min(area.height.saturating_sub(4));
    let top = area.y.saturating_add(1);
    let y = top.saturating_add(area.height.saturating_sub(height).saturating_sub(3) / 2);
    Rect::new(
        area.x.saturating_add(area.width.saturating_sub(width) / 2),
        y,
        width,
        height,
    )
}

pub(crate) fn render(
    buffer: &mut Buffer,
    area: Rect,
    recent: &[PathBuf],
    symbols: SymbolSet,
    tokens: ThemeTokens,
    no_color: bool,
    companion: Option<&str>,
) {
    if area.width == 0 || area.height == 0 {
        return;
    }
    let art = artwork_area(area);
    Paragraph::new(symbols.star)
        .alignment(Alignment::Center)
        .style(
            Style::default()
                .fg(tokens.color(tokens.accent_primary, no_color))
                .add_modifier(Modifier::BOLD),
        )
        .render(art, buffer);

    let title_y = art.bottom().saturating_add(1);
    let title_area = Rect::new(area.x, title_y, area.width, 1);
    Paragraph::new("Novel Translate")
        .alignment(Alignment::Center)
        .style(
            Style::default()
                .fg(tokens.color(tokens.text_primary, no_color))
                .add_modifier(Modifier::BOLD),
        )
        .render(title_area, buffer);
    let subtitle_area = Rect::new(area.x, title_y.saturating_add(1), area.width, 1);
    Paragraph::new("A journey beyond languages")
        .alignment(Alignment::Center)
        .style(Style::default().fg(tokens.color(tokens.text_muted, no_color)))
        .render(subtitle_area, buffer);

    let companion_y = title_y.saturating_add(2);
    if let Some(dialogue) = companion.filter(|_| companion_y < area.bottom()) {
        Paragraph::new(dialogue)
            .alignment(Alignment::Center)
            .style(Style::default().fg(tokens.color(tokens.text_secondary, no_color)))
            .wrap(Wrap { trim: true })
            .render(
                Rect::new(
                    area.x,
                    companion_y,
                    area.width,
                    2.min(area.bottom().saturating_sub(companion_y)),
                ),
                buffer,
            );
    }

    let action_y = companion_y.saturating_add(if companion.is_some() { 2 } else { 1 });
    let action_area = Rect::new(
        area.x,
        action_y,
        area.width,
        4.min(area.bottom().saturating_sub(action_y)),
    );
    let separator = if symbols.ascii { " | " } else { " · " };
    let actions = Text::from(vec![
        Line::from(action("[Tiếp tục hành trình]".to_owned(), tokens, no_color)),
        Line::from(vec![
            action(format!("[Tạo workspace mới{separator}C]"), tokens, no_color),
            Span::raw("   "),
            action(format!("[Mở workspace{separator}O]"), tokens, no_color),
        ]),
        Line::from(Span::styled(
            if symbols.ascii {
                "C Tạo  |  O Mở  |  F1 Trợ giúp"
            } else {
                "C Tạo  ·  O Mở  ·  F1 Trợ giúp"
            },
            Style::default().fg(tokens.color(tokens.text_muted, no_color)),
        )),
    ]);
    Paragraph::new(actions)
        .alignment(Alignment::Center)
        .wrap(Wrap { trim: true })
        .render(action_area, buffer);

    if !recent.is_empty() {
        let recent_y = action_y.saturating_add(4);
        if recent_y < area.bottom() {
            let heading_area = Rect::new(area.x, recent_y, area.width, 1);
            Paragraph::new("Workspace gần đây")
                .alignment(Alignment::Center)
                .style(Style::default().fg(tokens.color(tokens.text_secondary, no_color)))
                .render(heading_area, buffer);
            let rows = area
                .bottom()
                .saturating_sub(recent_y.saturating_add(1))
                .min(3);
            for (index, path) in recent.iter().take(usize::from(rows)).enumerate() {
                let row = recent_y.saturating_add(1).saturating_add(index as u16);
                let label = path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or("Workspace");
                let line = format!(
                    "{} {}  {}  {}",
                    symbols.right,
                    label,
                    if symbols.ascii { "|" } else { "·" },
                    path.display()
                );
                Paragraph::new(line)
                    .alignment(Alignment::Center)
                    .style(Style::default().fg(tokens.color(tokens.text_muted, no_color)))
                    .render(Rect::new(area.x, row, area.width, 1), buffer);
            }
        }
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

fn action(label: String, tokens: ThemeTokens, no_color: bool) -> Span<'static> {
    Span::styled(
        label,
        Style::default()
            .fg(tokens.color(tokens.accent_primary, no_color))
            .add_modifier(Modifier::BOLD),
    )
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
