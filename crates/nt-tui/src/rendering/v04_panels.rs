use ratatui::buffer::{Buffer, CellWidth};
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span, Text};
use ratatui::widgets::{Block, Clear, Paragraph, Widget, Wrap};

use crate::companion::CompanionMode;
use crate::diagnostics::{
    DIAGNOSTIC_CAPACITY, DiagnosticFilter, DiagnosticSnapshot, count_attention_records,
    diagnostic_component_label, diagnostic_event_info, diagnostic_severity_label,
    redact_diagnostic_text,
};
use crate::overlay::dim_backdrop;
use crate::palette::{PaletteMatch, filter_commands};
use crate::screens::{
    ShortcutStatus, WorkspaceFormSnapshot, filter_shortcuts, help_summary_with_symbols,
};
use crate::state::AppState;
use crate::theme::{ImageSizePreset, SymbolMode, SymbolSet, ThemeId, ThemeTokens};

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct WorkspaceReportStats {
    pub(crate) volumes: usize,
    pub(crate) active_volume: Option<String>,
    pub(crate) chapters: usize,
    pub(crate) images: usize,
    pub(crate) issues: usize,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct SidebarChapterItem {
    pub(crate) entry_index: usize,
    pub(crate) title: String,
    pub(crate) issues: usize,
    pub(crate) selected: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct SidebarVolumeItem {
    pub(crate) volume_id: nt_application::volume_import::VolumeId,
    pub(crate) title: String,
    pub(crate) active: bool,
    pub(crate) expanded: bool,
    pub(crate) chapter_count: Option<usize>,
    pub(crate) chapters: Vec<SidebarChapterItem>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct SidebarCatalog {
    pub(crate) volumes: Vec<SidebarVolumeItem>,
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct ReportContext<'a> {
    pub(crate) diagnostics: Option<&'a DiagnosticSnapshot>,
    pub(crate) stats: Option<&'a WorkspaceReportStats>,
    pub(crate) sidebar: Option<&'a SidebarCatalog>,
    pub(crate) editor: Option<&'a crate::editor::EditorController>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum SettingsHit {
    Category(u8),
    Option(u8, u8),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ReportsHit {
    Filter(DiagnosticFilter),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum PaletteHit {
    Input,
    Row(usize),
    Close,
    Backdrop,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum HelpHit {
    Input,
    Close,
    Inside,
    Backdrop,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum StatusHit {
    Tasks,
    Diagnostics,
}

struct SettingsLayout {
    categories_rect: Rect,
    divider_x: Option<u16>,
    details_rect: Rect,
}

fn settings_layout(area: Rect) -> SettingsLayout {
    if area.width >= 56 {
        let left_width = (area.width * 28 / 100).clamp(26, 32);
        let categories_rect = Rect::new(area.x, area.y, left_width, area.height);
        let divider_x = area.x.saturating_add(left_width);
        let details_x = divider_x.saturating_add(1);
        let details_rect = Rect::new(
            details_x,
            area.y,
            area.right().saturating_sub(details_x),
            area.height,
        );
        SettingsLayout {
            categories_rect,
            divider_x: Some(divider_x),
            details_rect,
        }
    } else {
        let top_height = 7.min(area.height);
        SettingsLayout {
            categories_rect: Rect::new(area.x, area.y, area.width, top_height),
            divider_x: None,
            details_rect: Rect::new(
                area.x,
                area.y.saturating_add(top_height),
                area.width,
                area.height.saturating_sub(top_height),
            ),
        }
    }
}

const SETTINGS_CATEGORIES: [&str; 4] = [
    "Giao diện & Theme",
    "Shaula Companion",
    "Chung & Phím tắt",
    "AI Provider & Budget",
];

pub(crate) fn main_padded_area(area: Rect) -> Rect {
    let pad_x = if area.width >= 12 { 2 } else { 0 };
    let pad_top = u16::from(area.height >= 4);
    Rect::new(
        area.x.saturating_add(pad_x),
        area.y.saturating_add(pad_top),
        area.width.saturating_sub(pad_x.saturating_mul(2)),
        area.height.saturating_sub(pad_top),
    )
}

pub(crate) fn help_screen_search_hit(main_area: Rect, y: u16) -> bool {
    let padded = main_padded_area(main_area);
    padded.height > 1 && y == padded.y.saturating_add(1)
}

pub(crate) fn settings_hit(area: Rect, state: &AppState, x: u16, y: u16) -> Option<SettingsHit> {
    let area = main_padded_area(area);
    if !area.contains((x, y).into()) {
        return None;
    }
    let layout = settings_layout(area);
    if layout.categories_rect.contains((x, y).into()) {
        let row = y.checked_sub(layout.categories_rect.y.saturating_add(1))?;
        if usize::from(row) < SETTINGS_CATEGORIES.len() {
            return Some(SettingsHit::Category(row as u8));
        }
        return None;
    }
    if layout.details_rect.contains((x, y).into()) {
        let rel_y = y.checked_sub(layout.details_rect.y)?;
        let category = state.settings_category().min(3) as u8;
        match category {
            0 => match rel_y {
                2..=4 => return Some(SettingsHit::Option(0, (rel_y - 2) as u8)),
                6 => return Some(SettingsHit::Option(0, 3)),
                7 => return Some(SettingsHit::Option(0, 4)),
                _ => {}
            },
            1 => {
                if let 2..=5 = rel_y {
                    return Some(SettingsHit::Option(1, (rel_y - 2) as u8));
                }
            }
            _ => {}
        }
    }
    None
}

fn selection_style(tokens: ThemeTokens, no_color: bool) -> Style {
    if no_color {
        Style::default().add_modifier(Modifier::REVERSED | Modifier::BOLD)
    } else {
        Style::default()
            .fg(tokens.color(tokens.selection_fg, false))
            .bg(tokens.color(tokens.selection_bg, false))
            .add_modifier(Modifier::BOLD)
    }
}

pub(crate) fn render_settings_v04(
    buffer: &mut Buffer,
    area: Rect,
    state: &AppState,
    workspace: Option<&WorkspaceFormSnapshot>,
    tokens: ThemeTokens,
    symbols: SymbolSet,
    no_color: bool,
) {
    let area = main_padded_area(area);
    if area.is_empty() {
        return;
    }
    let layout = settings_layout(area);
    let divider_char = if symbols.ascii { "|" } else { "│" };
    let h_rule = if symbols.ascii { "-" } else { "─" };
    let bullet_on = if symbols.ascii { "*" } else { "●" };
    let bullet_off = if symbols.ascii { "o" } else { "○" };
    let dot = if symbols.ascii { "|" } else { "·" };
    let dash = if symbols.ascii { "-" } else { "—" };

    let left_rect = layout.categories_rect;
    Paragraph::new(Span::styled(
        "DANH MỤC CÀI ĐẶT",
        Style::default()
            .fg(tokens.color(tokens.accent_secondary, no_color))
            .add_modifier(Modifier::BOLD),
    ))
    .render(
        Rect::new(left_rect.x, left_rect.y, left_rect.width, 1),
        buffer,
    );

    for (index, label) in SETTINGS_CATEGORIES.iter().enumerate() {
        let row_y = left_rect.y.saturating_add(1 + index as u16);
        if row_y >= left_rect.bottom() {
            break;
        }
        let active = index == state.settings_category();
        let marker = if active {
            symbols.active
        } else {
            symbols.inactive
        };
        let style = if active && !state.settings_options_focused() {
            selection_style(tokens, no_color)
        } else if active {
            Style::default()
                .fg(tokens.color(tokens.accent_primary, no_color))
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(tokens.color(tokens.text_secondary, no_color))
        };
        let row_rect = Rect::new(left_rect.x, row_y, left_rect.width, 1);
        buffer.set_style(row_rect, style);
        Paragraph::new(format!("{marker} {label}"))
            .style(style)
            .render(row_rect, buffer);
    }
    let note_y = left_rect.y.saturating_add(6);
    if note_y < left_rect.bottom() {
        Paragraph::new(Span::styled(
            format!("Đang phát triển {dot} Phase 05"),
            Style::default().fg(tokens.color(tokens.text_muted, no_color)),
        ))
        .render(Rect::new(left_rect.x, note_y, left_rect.width, 1), buffer);
    }

    if let Some(div_x) = layout.divider_x {
        for y in area.y..area.bottom() {
            if let Some(cell) = buffer.cell_mut((div_x, y)) {
                cell.set_symbol(divider_char);
                cell.set_style(Style::default().fg(tokens.color(tokens.divider, no_color)));
            }
        }
    }

    let detail = layout.details_rect;
    if detail.is_empty() {
        return;
    }
    let cat_title = SETTINGS_CATEGORIES
        .get(state.settings_category())
        .copied()
        .unwrap_or("CÀI ĐẶT")
        .to_uppercase();
    Paragraph::new(Span::styled(
        cat_title,
        Style::default()
            .fg(tokens.color(tokens.accent_primary, no_color))
            .add_modifier(Modifier::BOLD),
    ))
    .render(Rect::new(detail.x, detail.y, detail.width, 1), buffer);

    let max_body_y = detail.bottom().saturating_sub(1);
    let draw_single_row = |buf: &mut Buffer, rel_y: u16, content: String, style: Style| {
        let y = detail.y.saturating_add(rel_y);
        if y < max_body_y {
            let rect = Rect::new(detail.x, y, detail.width, 1);
            buf.set_style(rect, style);
            Paragraph::new(content).style(style).render(rect, buf);
        }
    };

    match state.settings_category() {
        0 => {
            draw_single_row(
                buffer,
                1,
                "CHỌN BỘ THEME (Áp dụng tức thời)".to_owned(),
                Style::default().fg(tokens.color(tokens.text_secondary, no_color)),
            );
            let themes = [
                (
                    ThemeId::StarlightLibrary,
                    format!("Theme A {dash} Starlight Library (#c9a6ff)"),
                ),
                (
                    ThemeId::SakuraDream,
                    format!("Theme B {dash} Sakura Dream (#ffb9d3)"),
                ),
                (
                    ThemeId::MoonlightArchive,
                    format!("Theme C {dash} Moonlight Archive (#89c9f4)"),
                ),
            ];
            for (index, (theme_id, label)) in themes.into_iter().enumerate() {
                let checked = state.theme() == theme_id;
                let focused =
                    state.settings_options_focused() && state.settings_selection() == index;
                let style = settings_option_style(checked, focused, tokens, no_color);
                let marker = if checked { bullet_on } else { bullet_off };
                draw_single_row(buffer, 2 + index as u16, format!("{marker} {label}"), style);
            }
            draw_single_row(
                buffer,
                5,
                h_rule.repeat(detail.width.min(36) as usize),
                Style::default().fg(tokens.color(tokens.divider, no_color)),
            );
            let ascii_focused = state.settings_options_focused() && state.settings_selection() == 3;
            let symbol_text = match state.symbol_mode() {
                SymbolMode::Unicode => "Bộ ký tự: Unicode (◆ ✓)  · Đổi".to_owned(),
                SymbolMode::Ascii => "Bo ky tu: ASCII (+-|)  | Doi".to_owned(),
            };
            draw_single_row(
                buffer,
                6,
                symbol_text,
                settings_option_style(true, ascii_focused, tokens, no_color),
            );
            let size_focused = state.settings_options_focused() && state.settings_selection() == 4;
            let size_row_y = detail.y.saturating_add(7);
            if size_row_y < max_body_y {
                let row_rect = Rect::new(detail.x, size_row_y, detail.width, 1);
                let active_size = state.image_size();
                if size_focused {
                    let row_style = selection_style(tokens, no_color);
                    buffer.set_style(row_rect, row_style);
                    let mut spans = vec![Span::styled(
                        if symbols.ascii {
                            "Kich thuoc anh: "
                        } else {
                            "Kích thước ảnh: "
                        },
                        row_style,
                    )];
                    for (idx, preset) in [
                        ImageSizePreset::Small,
                        ImageSizePreset::Medium,
                        ImageSizePreset::Large,
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        if idx > 0 {
                            spans.push(Span::styled("  ", row_style));
                        }
                        let mark = if preset == active_size {
                            symbols.active
                        } else {
                            symbols.inactive
                        };
                        let name = if symbols.ascii {
                            preset.ascii_label()
                        } else {
                            preset.label()
                        };
                        spans.push(Span::styled(format!("{mark} {name}"), row_style));
                    }
                    spans.push(Span::styled(
                        if symbols.ascii {
                            "  | Doi"
                        } else {
                            "  · Đổi"
                        },
                        row_style,
                    ));
                    Paragraph::new(Line::from(spans)).render(row_rect, buffer);
                } else {
                    let base = Style::default()
                        .fg(tokens.color(tokens.text_secondary, no_color))
                        .bg(tokens.color(tokens.surface, no_color));
                    let muted = Style::default()
                        .fg(tokens.color(tokens.text_muted, no_color))
                        .bg(tokens.color(tokens.surface, no_color));
                    let active_style = Style::default()
                        .fg(tokens.color(tokens.accent_primary, no_color))
                        .bg(tokens.color(tokens.surface, no_color))
                        .add_modifier(Modifier::BOLD);
                    buffer.set_style(row_rect, base);
                    let mut spans = vec![Span::styled(
                        if symbols.ascii {
                            "Kich thuoc anh: "
                        } else {
                            "Kích thước ảnh: "
                        },
                        base,
                    )];
                    for (idx, preset) in [
                        ImageSizePreset::Small,
                        ImageSizePreset::Medium,
                        ImageSizePreset::Large,
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        if idx > 0 {
                            spans.push(Span::styled("  ", muted));
                        }
                        let is_sel = preset == active_size;
                        let mark = if is_sel {
                            symbols.active
                        } else {
                            symbols.inactive
                        };
                        let name = if symbols.ascii {
                            preset.ascii_label()
                        } else {
                            preset.label()
                        };
                        spans.push(Span::styled(
                            format!("{mark} {name}"),
                            if is_sel { active_style } else { muted },
                        ));
                    }
                    spans.push(Span::styled(
                        if symbols.ascii {
                            "  | Doi"
                        } else {
                            "  · Đổi"
                        },
                        muted,
                    ));
                    Paragraph::new(Line::from(spans)).render(row_rect, buffer);
                }
            }
        }
        1 => {
            draw_single_row(
                buffer,
                1,
                "CHẾ ĐỘ SHAULA COMPANION (Không avatar / focus)".to_owned(),
                Style::default().fg(tokens.color(tokens.text_secondary, no_color)),
            );
            let modes = [
                (
                    CompanionMode::Expanded,
                    format!("Expanded {dash} Hộp thoại đầy đủ"),
                ),
                (
                    CompanionMode::Compact,
                    format!("Compact {dash} Gọn 1-2 dòng (Mặc định)"),
                ),
                (
                    CompanionMode::EventOnly,
                    format!("Event-only {dash} Chỉ hiện khi có sự kiện"),
                ),
                (
                    CompanionMode::Hidden,
                    format!("Hidden {dash} Ẩn hoàn toàn Companion"),
                ),
            ];
            for (index, (mode, label)) in modes.into_iter().enumerate() {
                let checked = state.companion().mode() == mode;
                let focused =
                    state.settings_options_focused() && state.settings_selection() == index;
                let style = settings_option_style(checked, focused, tokens, no_color);
                let marker = if checked { bullet_on } else { bullet_off };
                draw_single_row(buffer, 2 + index as u16, format!("{marker} {label}"), style);
            }
            let footer_y = detail.y.saturating_add(7);
            if footer_y < max_body_y {
                Paragraph::new(
                    "Companion không che soạn thảo và không thay thế chẩn đoán lỗi kỹ thuật.",
                )
                .style(Style::default().fg(tokens.color(tokens.text_muted, no_color)))
                .wrap(Wrap { trim: true })
                .render(
                    Rect::new(
                        detail.x,
                        footer_y,
                        detail.width,
                        max_body_y.saturating_sub(footer_y),
                    ),
                    buffer,
                );
            }
        }
        2 => {
            let ws_name = workspace
                .and_then(WorkspaceFormSnapshot::workspace_label)
                .unwrap_or("Chưa mở workspace");
            let info_lines = vec![
                Line::from(format!("Workspace hiện tại   : {ws_name}")),
                Line::from(format!("Theme đang dùng      : {}", state.theme().label())),
                Line::from("Ngôn ngữ giao diện   : Tiếng Việt"),
                Line::from(format!(
                    "Lưu nguyên tác       : {} Bất biến (chỉ đọc gốc EPUB)",
                    symbols.check
                )),
                Line::from(format!(
                    "Phím tắt nhanh       : Ctrl+P Palette {dot} Ctrl+D Diagnostics {dot} F1 Trợ giúp"
                )),
                Line::from(format!(
                    "Phiên bản lõi        : Novel Translate v{} (Rust + Ratatui)",
                    env!("CARGO_PKG_VERSION")
                )),
            ];
            if detail.y + 1 < max_body_y {
                Paragraph::new(Text::from(info_lines))
                    .wrap(Wrap { trim: true })
                    .render(
                        Rect::new(
                            detail.x,
                            detail.y + 1,
                            detail.width,
                            max_body_y.saturating_sub(detail.y + 1),
                        ),
                        buffer,
                    );
            }
        }
        _ => {
            let ai_lines = vec![
                Line::from(Span::styled(
                    format!("{}  Đang phát triển {dot} Phase 05", symbols.info),
                    Style::default()
                        .fg(tokens.color(tokens.info, no_color))
                        .add_modifier(Modifier::BOLD),
                )),
                Line::from(""),
                Line::from(
                    "Kết nối AI Provider, Model Dịch/Review và Giới hạn ngân sách thuộc Phase 05.",
                ),
                Line::from(
                    "Không lưu API key hay cấu hình nhà cung cấp giả bên trong thư mục workspace.",
                ),
            ];
            if detail.y + 1 < max_body_y {
                Paragraph::new(Text::from(ai_lines))
                    .wrap(Wrap { trim: true })
                    .render(
                        Rect::new(
                            detail.x,
                            detail.y + 1,
                            detail.width,
                            max_body_y.saturating_sub(detail.y + 1),
                        ),
                        buffer,
                    );
            }
        }
    }

    let hint = if symbols.ascii {
        "Up/Down chon | Right/Enter tuy chon | Left danh muc | F3 Companion | Esc quay lai"
    } else {
        "↑/↓ chọn · →/Enter tùy chọn · ← danh mục · F3 Companion · Esc quay lại"
    };
    if detail.height > 1 {
        Paragraph::new(hint)
            .style(Style::default().fg(tokens.color(tokens.text_muted, no_color)))
            .render(
                Rect::new(detail.x, detail.bottom() - 1, detail.width, 1),
                buffer,
            );
    }
}

fn settings_option_style(
    checked: bool,
    focused: bool,
    tokens: ThemeTokens,
    no_color: bool,
) -> Style {
    if focused {
        selection_style(tokens, no_color)
    } else if checked {
        Style::default()
            .fg(tokens.color(tokens.accent_primary, no_color))
            .add_modifier(Modifier::BOLD)
    } else {
        Style::default().fg(tokens.color(tokens.text_primary, no_color))
    }
}

fn reports_filter_rects(area: Rect, state: &AppState) -> [(DiagnosticFilter, Rect); 4] {
    let row_y = area.y.saturating_add(4);
    let mut x = area.x;
    let mut out = [(DiagnosticFilter::All, Rect::default()); 4];
    for (idx, filter) in DiagnosticFilter::ALL.into_iter().enumerate() {
        let marker = if filter == state.diagnostics_filter() {
            if state.symbol_mode() == SymbolMode::Ascii {
                "*"
            } else {
                "◆"
            }
        } else if state.symbol_mode() == SymbolMode::Ascii {
            "-"
        } else {
            "◇"
        };
        let label = format!("{marker} {}", filter.label());
        let width = label.cell_width().min(area.right().saturating_sub(x));
        out[idx] = (filter, Rect::new(x, row_y, width, 1));
        x = x.saturating_add(width).saturating_add(2);
    }
    out
}

pub(crate) fn reports_hit(area: Rect, state: &AppState, x: u16, y: u16) -> Option<ReportsHit> {
    let area = main_padded_area(area);
    if !area.contains((x, y).into()) || area.height < 5 {
        return None;
    }
    for (filter, rect) in reports_filter_rects(area, state) {
        if rect.contains((x, y).into()) {
            return Some(ReportsHit::Filter(filter));
        }
    }
    None
}

pub(crate) fn render_reports_v04(
    buffer: &mut Buffer,
    area: Rect,
    state: &AppState,
    reports: ReportContext<'_>,
    tokens: ThemeTokens,
    symbols: SymbolSet,
    no_color: bool,
) {
    let area = main_padded_area(area);
    if area.is_empty() {
        return;
    }
    let dot = if symbols.ascii { "|" } else { "·" };
    let dash = if symbols.ascii { "-" } else { "─" };
    let stats = reports.stats.cloned().unwrap_or_default();
    let active_vol = stats.active_volume.as_deref().unwrap_or("Chưa chọn tập");
    let snapshot = reports.diagnostics;

    Paragraph::new(Span::styled(
        format!("Chẩn đoán {dot} Báo cáo hệ thống (DiagnosticStore {dot} Không lộ bí mật)"),
        Style::default()
            .fg(tokens.color(tokens.accent_primary, no_color))
            .add_modifier(Modifier::BOLD),
    ))
    .render(Rect::new(area.x, area.y, area.width, 1), buffer);

    if area.height > 1 {
        Paragraph::new(format!(
            "Tập: {} {dot} Đang chọn: {} {dot} Mục/chương: {} {dot} Ảnh nguồn: {} {dot} Xem lại: {}",
            stats.volumes, active_vol, stats.chapters, stats.images, stats.issues
        ))
        .style(Style::default().fg(tokens.color(tokens.text_primary, no_color)))
        .render(Rect::new(area.x, area.y + 1, area.width, 1), buffer);
    }

    if area.height > 2 {
        Paragraph::new(format!(
            "Editor UI-04 (Phase 03): Sẵn sàng {dot} Review / Tác vụ: Đang phát triển (Phase 04 & 05)"
        ))
        .style(Style::default().fg(tokens.color(tokens.text_muted, no_color)))
        .render(Rect::new(area.x, area.y + 2, area.width, 1), buffer);
    }

    if area.height > 3 {
        Paragraph::new(dash.repeat(area.width.min(72) as usize))
            .style(Style::default().fg(tokens.color(tokens.divider, no_color)))
            .render(Rect::new(area.x, area.y + 3, area.width, 1), buffer);
    }

    if area.height > 4 {
        let chips = reports_filter_rects(area, state);
        let mut right_edge = area.x;
        for (filter, rect) in chips {
            let active = filter == state.diagnostics_filter();
            let marker = if active {
                symbols.active
            } else {
                symbols.inactive
            };
            let text = format!("{marker} {}", filter.label());
            let style = if active {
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
            Paragraph::new(text).style(style).render(rect, buffer);
            right_edge = rect.right().saturating_add(2);
        }
        if right_edge < area.right() {
            let total = snapshot.map_or(0, |s| s.records.len());
            let dropped = snapshot.map_or(0, |s| s.dropped_count);
            let counter = if dropped > 0 {
                format!("Ring buffer: {total}/{DIAGNOSTIC_CAPACITY} {dot} Đã lược: {dropped}")
            } else {
                format!("Ring buffer: {total}/{DIAGNOSTIC_CAPACITY}")
            };
            Paragraph::new(counter)
                .style(Style::default().fg(tokens.color(tokens.text_muted, no_color)))
                .render(
                    Rect::new(
                        right_edge,
                        area.y + 4,
                        area.right().saturating_sub(right_edge),
                        1,
                    ),
                    buffer,
                );
        }
    }

    let mut table_top = area.y.saturating_add(5);
    if let Some(final_err) = snapshot.and_then(|s| s.final_error)
        && table_top < area.bottom().saturating_sub(1)
    {
        let comp = diagnostic_component_label(final_err.primary_component);
        let (code, msg) = diagnostic_event_info(final_err.primary_event);
        let safe_msg = redact_diagnostic_text(msg);
        Paragraph::new(format!(
            "{} Lỗi cuối [{comp}] {code}: {safe_msg}",
            symbols.warning
        ))
        .style(
            Style::default()
                .fg(tokens.color(tokens.error, no_color))
                .add_modifier(Modifier::BOLD),
        )
        .render(Rect::new(area.x, table_top, area.width, 1), buffer);
        table_top = table_top.saturating_add(1);
    }

    let table_bottom = area.bottom().saturating_sub(1);
    if table_top < table_bottom {
        let header = format!(
            "{:<5} {:<7} {:<12} {:<40} {}",
            "STT", "Mức", "Thành phần", "Sự kiện (đã redaction)", "Lần"
        );
        Paragraph::new(header)
            .style(
                Style::default()
                    .fg(tokens.color(tokens.accent_secondary, no_color))
                    .add_modifier(Modifier::BOLD),
            )
            .render(Rect::new(area.x, table_top, area.width, 1), buffer);

        let rows_start = table_top.saturating_add(1);
        let max_rows = usize::from(table_bottom.saturating_sub(rows_start));
        let filtered: Vec<_> = snapshot
            .map(|s| {
                s.records
                    .iter()
                    .rev()
                    .filter(|record| state.diagnostics_filter().matches(record.severity))
                    .collect()
            })
            .unwrap_or_default();

        if filtered.is_empty() && max_rows > 0 {
            Paragraph::new("Chưa có bản ghi chẩn đoán khớp bộ lọc.")
                .style(Style::default().fg(tokens.color(tokens.text_muted, no_color)))
                .render(Rect::new(area.x, rows_start, area.width, 1), buffer);
        } else {
            let max_scroll = filtered.len().saturating_sub(max_rows);
            let scroll = state.diagnostics_scroll().min(max_scroll);
            for (row_offset, record) in filtered.iter().skip(scroll).take(max_rows).enumerate() {
                let y = rows_start + row_offset as u16;
                let sev = diagnostic_severity_label(record.severity);
                let comp = diagnostic_component_label(record.component);
                let (code, msg) = diagnostic_event_info(record.event);
                let safe = redact_diagnostic_text(&format!("{code} {dash} {msg}"));
                let line_style = match record.severity {
                    crate::diagnostics::DiagnosticSeverity::Error => {
                        Style::default().fg(tokens.color(tokens.error, no_color))
                    }
                    crate::diagnostics::DiagnosticSeverity::Warn => {
                        Style::default().fg(tokens.color(tokens.warning, no_color))
                    }
                    _ => Style::default().fg(tokens.color(tokens.info, no_color)),
                };
                let line = format!(
                    "#{:<4} {:<7} {:<12} {:<40} x{}",
                    record.sequence, sev, comp, safe, record.occurrences
                );
                Paragraph::new(line)
                    .style(line_style)
                    .render(Rect::new(area.x, y, area.width, 1), buffer);
            }
        }
    }

    if area.height > 6 {
        let hint = if symbols.ascii {
            "f hoặc Left/Right loc muc | Up/Down cuon | Esc quay lai"
        } else {
            "f hoặc ←/→ lọc mức · ↑/↓ cuộn · Esc quay lại"
        };
        Paragraph::new(hint)
            .style(Style::default().fg(tokens.color(tokens.text_muted, no_color)))
            .render(Rect::new(area.x, area.bottom() - 1, area.width, 1), buffer);
    }
}

fn status_inner_area(area: Rect) -> Rect {
    let pad_x = if area.width >= 12 { 2 } else { 0 };
    Rect::new(
        area.x.saturating_add(pad_x),
        area.y,
        area.width.saturating_sub(pad_x.saturating_mul(2)),
        area.height,
    )
}

fn status_labels(
    workspace: Option<&WorkspaceFormSnapshot>,
    reports: ReportContext<'_>,
    symbols: SymbolSet,
) -> (String, String, String, String, String) {
    let warn_icon = if symbols.ascii { "!" } else { "▲" };
    let ready_word = if workspace.is_some_and(WorkspaceFormSnapshot::has_workspace) {
        "Ready"
    } else {
        "No Workspace"
    };
    let attention = reports.diagnostics.map_or(0, count_attention_records);
    let has_dirty = reports
        .editor
        .is_some_and(crate::editor::EditorController::has_any_dirty_draft);
    let saved_label = if has_dirty {
        if symbols.ascii {
            "* Unsaved".to_owned()
        } else {
            "• Unsaved".to_owned()
        }
    } else {
        format!("{} Saved", symbols.check)
    };
    (
        format!("{} {ready_word}", symbols.star),
        saved_label,
        "Tasks: 0".to_owned(),
        format!("{warn_icon} {attention}"),
        "Thông báo".to_owned(),
    )
}

pub(crate) fn status_hit(
    status_area: Rect,
    state: &AppState,
    workspace: Option<&WorkspaceFormSnapshot>,
    reports: ReportContext<'_>,
    x: u16,
    y: u16,
) -> Option<StatusHit> {
    let inner = status_inner_area(status_area);
    if !inner.contains((x, y).into()) {
        return None;
    }
    let symbols = SymbolSet::for_mode(state.symbol_mode());
    let (ready, saved, tasks, diag, notif) = status_labels(workspace, reports, symbols);
    let diag_w = diag.cell_width();
    let notif_w = notif.cell_width();
    let right_w = diag_w.saturating_add(3).saturating_add(notif_w);
    let right_x = inner.right().saturating_sub(right_w);
    if x >= right_x {
        return Some(StatusHit::Diagnostics);
    }
    let tasks_x = inner
        .x
        .saturating_add(ready.cell_width())
        .saturating_add(3)
        .saturating_add(saved.cell_width())
        .saturating_add(3);
    let tasks_end = tasks_x.saturating_add(tasks.cell_width());
    if x >= tasks_x && x < tasks_end.min(right_x) {
        return Some(StatusHit::Tasks);
    }
    None
}

#[allow(clippy::too_many_arguments)] // Renders status bar from current shell, workspace, diagnostic counts, and theme tokens.
pub(crate) fn render_status_v04(
    buffer: &mut Buffer,
    area: Rect,
    state: &AppState,
    workspace: Option<&WorkspaceFormSnapshot>,
    reports: ReportContext<'_>,
    tokens: ThemeTokens,
    symbols: SymbolSet,
    no_color: bool,
) {
    if area.is_empty() {
        return;
    }
    let bg = tokens.color(tokens.bg, no_color);
    buffer.set_style(
        area,
        Style::default()
            .bg(bg)
            .fg(tokens.color(tokens.text_secondary, no_color)),
    );
    let inner = status_inner_area(area);
    if inner.is_empty() {
        return;
    }
    let (ready, saved, tasks, diag, notif) = status_labels(workspace, reports, symbols);
    let attention = reports.diagnostics.map_or(0, count_attention_records);
    let focus_mod = if state.shell_focus() == crate::state::ShellFocus::StatusBar {
        Modifier::UNDERLINED
    } else {
        Modifier::empty()
    };

    let diag_w = diag.cell_width();
    let notif_w = notif.cell_width();
    let right_w = diag_w
        .saturating_add(3)
        .saturating_add(notif_w)
        .min(inner.width);
    let right_x = inner.right().saturating_sub(right_w);
    let left_w = right_x.saturating_sub(inner.x).saturating_sub(1);
    if left_w > 0 {
        let left_line = Line::from(vec![
            Span::styled(
                ready,
                Style::default()
                    .fg(tokens.color(tokens.accent_secondary, no_color))
                    .bg(bg),
            ),
            Span::raw("   "),
            Span::styled(
                saved,
                Style::default()
                    .fg(tokens.color(tokens.success, no_color))
                    .bg(bg),
            ),
            Span::raw("   "),
            Span::styled(
                tasks,
                Style::default()
                    .fg(tokens.color(tokens.text_secondary, no_color))
                    .bg(bg)
                    .add_modifier(focus_mod),
            ),
        ]);
        Paragraph::new(left_line).render(Rect::new(inner.x, inner.y, left_w, 1), buffer);
    }
    if right_w > 0 {
        let diag_color = if attention > 0 {
            tokens.warning
        } else {
            tokens.success
        };
        let right_line = Line::from(vec![
            Span::styled(
                diag,
                Style::default()
                    .fg(tokens.color(diag_color, no_color))
                    .bg(bg)
                    .add_modifier(focus_mod),
            ),
            Span::raw("   "),
            Span::styled(
                notif,
                Style::default()
                    .fg(tokens.color(tokens.text_secondary, no_color))
                    .bg(bg),
            ),
        ]);
        Paragraph::new(right_line).render(Rect::new(right_x, inner.y, right_w, 1), buffer);
    }
}

pub(crate) fn palette_rect(screen: Rect) -> Rect {
    let width = screen
        .width
        .saturating_sub(6)
        .clamp(50, 74)
        .min(screen.width);
    let height = screen
        .height
        .saturating_sub(4)
        .clamp(12, 18)
        .min(screen.height);
    Rect::new(
        screen.x + screen.width.saturating_sub(width) / 2,
        screen.y + screen.height.saturating_sub(height) / 2,
        width,
        height,
    )
}

fn palette_close_label(mode: SymbolMode) -> &'static str {
    match mode {
        SymbolMode::Unicode => "[Esc Đóng]",
        SymbolMode::Ascii => "[Esc Dong]",
    }
}

fn palette_close_rect(inner: Rect, mode: SymbolMode) -> Rect {
    if inner.height <= 2 || inner.is_empty() {
        return Rect::default();
    }
    let width = palette_close_label(mode).cell_width().min(inner.width);
    Rect::new(
        inner.right().saturating_sub(width),
        inner.bottom() - 1,
        width,
        1,
    )
}

pub(crate) fn palette_hit(screen: Rect, state: &AppState, x: u16, y: u16) -> PaletteHit {
    let popup = palette_rect(screen);
    if !popup.contains((x, y).into()) {
        return PaletteHit::Backdrop;
    }
    let inner = Block::bordered().inner(popup);
    if y == inner.y {
        return PaletteHit::Input;
    }
    if palette_close_rect(inner, state.symbol_mode()).contains((x, y).into()) {
        return PaletteHit::Close;
    }
    let list_start = inner.y.saturating_add(2);
    let list_end = inner.bottom().saturating_sub(1);
    if y >= list_start && y < list_end {
        let matches = filter_commands(state.palette_query(), state.workspace_open());
        let visible_rows = usize::from(list_end.saturating_sub(list_start));
        let offset = palette_scroll_offset(matches.len(), visible_rows, state.palette_selected());
        let idx = offset + usize::from(y - list_start);
        if idx < matches.len() {
            return PaletteHit::Row(idx);
        }
    }
    PaletteHit::Input
}

pub(crate) fn render_palette_overlay(
    buffer: &mut Buffer,
    screen: Rect,
    state: &AppState,
    tokens: ThemeTokens,
    symbols: SymbolSet,
    no_color: bool,
) {
    dim_backdrop(buffer, screen, tokens.overlay_backdrop, no_color);
    let popup = palette_rect(screen);
    Clear.render(popup, buffer);
    let divider = if symbols.ascii { "|" } else { "·" };
    let cmd_badge = if symbols.ascii { "*" } else { "⌘" };
    let title = format!(
        "{cmd_badge} COMMAND PALETTE {divider} Tab {} / {} {divider} [Esc] Đóng",
        state.overlay_focus().focused() + 1,
        state.overlay_focus().controls()
    );
    let block = if no_color {
        Block::bordered()
            .border_set(symbols.border_set())
            .title(title)
    } else {
        Block::bordered()
            .border_set(symbols.border_set())
            .title(title)
            .border_style(Style::default().fg(tokens.color(tokens.border_focused, false)))
            .style(
                Style::default()
                    .fg(tokens.color(tokens.text_primary, false))
                    .bg(tokens.color(tokens.surface_elevated, false)),
            )
    };
    let inner = block.inner(popup);
    block.render(popup, buffer);
    if inner.is_empty() {
        return;
    }

    let query = state.palette_query();
    let input_line = if query.is_empty() {
        "Tìm: _  Gõ để lọc lệnh (vd: theme, hình ảnh, báo cáo)..."
    } else {
        ""
    };
    let input_text = if query.is_empty() {
        input_line.to_owned()
    } else {
        format!("Tìm: {query}_")
    };
    Paragraph::new(input_text)
        .style(
            Style::default()
                .fg(tokens.color(
                    if query.is_empty() {
                        tokens.text_muted
                    } else {
                        tokens.accent_primary
                    },
                    no_color,
                ))
                .add_modifier(if state.overlay_focus().focused() == 0 {
                    Modifier::BOLD
                } else {
                    Modifier::empty()
                }),
        )
        .render(Rect::new(inner.x, inner.y, inner.width, 1), buffer);

    if inner.height > 1 {
        let h_rule = if symbols.ascii { "-" } else { "─" };
        Paragraph::new(h_rule.repeat(inner.width as usize))
            .style(Style::default().fg(tokens.color(tokens.divider, no_color)))
            .render(Rect::new(inner.x, inner.y + 1, inner.width, 1), buffer);
    }

    let matches: Vec<PaletteMatch> = filter_commands(query, state.workspace_open());
    let list_start = inner.y.saturating_add(2);
    let list_end = inner.bottom().saturating_sub(1);
    let visible_rows = usize::from(list_end.saturating_sub(list_start));

    if matches.is_empty() && visible_rows > 0 {
        Paragraph::new("Không tìm thấy lệnh phù hợp.")
            .style(Style::default().fg(tokens.color(tokens.text_muted, no_color)))
            .render(Rect::new(inner.x, list_start, inner.width, 1), buffer);
    } else if visible_rows > 0 {
        let offset = palette_scroll_offset(matches.len(), visible_rows, state.palette_selected());
        for (row_idx, matched) in matches.iter().enumerate().skip(offset).take(visible_rows) {
            let y = list_start + (row_idx - offset) as u16;
            let selected = row_idx == state.palette_selected() && matched.enabled;
            let left = format!("[{}] {}", matched.command.category, matched.command.label);
            let right = if !matched.enabled {
                "[Cần mở WS]".to_owned()
            } else if matched.command.key_hint.is_empty() {
                String::new()
            } else {
                format!("[{}]", matched.command.key_hint)
            };
            let style = if !matched.enabled {
                Style::default().fg(tokens.color(tokens.disabled, no_color))
            } else if selected {
                selection_style(tokens, no_color)
            } else {
                Style::default().fg(tokens.color(tokens.text_primary, no_color))
            };
            let right_w = right.cell_width().min(inner.width);
            let left_w = inner.width.saturating_sub(right_w);
            let row_rect = Rect::new(inner.x, y, inner.width, 1);
            buffer.set_style(row_rect, style);
            Paragraph::new(left)
                .style(style)
                .render(Rect::new(inner.x, y, left_w, 1), buffer);
            if right_w > 0 {
                Paragraph::new(right).style(style).render(
                    Rect::new(inner.right().saturating_sub(right_w), y, right_w, 1),
                    buffer,
                );
            }
        }
    }

    if inner.height > 2 {
        let nav = if symbols.ascii {
            "Up/Down chon | Enter chay | Tab focus"
        } else {
            "↑/↓ chọn · Enter chạy · Tab focus"
        };
        let close_rect = palette_close_rect(inner, state.symbol_mode());
        let left_width = close_rect.x.saturating_sub(inner.x).saturating_sub(1);
        Paragraph::new(format!("{} lệnh {divider} {nav}", matches.len()))
            .style(Style::default().fg(tokens.color(tokens.text_muted, no_color)))
            .render(
                Rect::new(inner.x, inner.bottom() - 1, left_width, 1),
                buffer,
            );
        let close_style = if state.overlay_focus().focused() == 2 {
            selection_style(tokens, no_color)
        } else {
            Style::default().fg(tokens.color(tokens.text_secondary, no_color))
        };
        buffer.set_style(close_rect, close_style);
        Paragraph::new(palette_close_label(state.symbol_mode()))
            .style(close_style)
            .render(close_rect, buffer);
    }
}

fn palette_scroll_offset(total: usize, visible: usize, selected: usize) -> usize {
    if visible == 0 || total <= visible {
        return 0;
    }
    let clamped = selected.min(total - 1);
    if clamped < visible {
        0
    } else {
        (clamped + 1 - visible).min(total - visible)
    }
}

pub(crate) fn help_overlay_rect(screen: Rect) -> Rect {
    let width = screen
        .width
        .saturating_sub(4)
        .clamp(64, 88)
        .min(screen.width);
    let height = screen
        .height
        .saturating_sub(4)
        .clamp(14, 22)
        .min(screen.height);
    Rect::new(
        screen.x + screen.width.saturating_sub(width) / 2,
        screen.y + screen.height.saturating_sub(height) / 2,
        width,
        height,
    )
}

fn help_close_label(mode: SymbolMode) -> &'static str {
    match mode {
        SymbolMode::Unicode => "Esc đóng trợ giúp",
        SymbolMode::Ascii => "Esc dong tro giup",
    }
}

fn help_overlay_close_rect(inner: Rect, mode: SymbolMode) -> Rect {
    if inner.height <= 4 || inner.is_empty() {
        return Rect::default();
    }
    let width = help_close_label(mode).cell_width().min(inner.width);
    Rect::new(
        inner.right().saturating_sub(width),
        inner.bottom() - 1,
        width,
        1,
    )
}

pub(crate) fn help_overlay_hit(screen: Rect, state: &AppState, x: u16, y: u16) -> HelpHit {
    let popup = help_overlay_rect(screen);
    if !popup.contains((x, y).into()) {
        return HelpHit::Backdrop;
    }
    let inner = Block::bordered().inner(popup);
    if y == inner.y.saturating_add(1) {
        return HelpHit::Input;
    }
    if help_overlay_close_rect(inner, state.symbol_mode()).contains((x, y).into()) {
        return HelpHit::Close;
    }
    HelpHit::Inside
}

pub(crate) fn render_help_overlay(
    buffer: &mut Buffer,
    screen: Rect,
    state: &AppState,
    workspace: Option<&WorkspaceFormSnapshot>,
    tokens: ThemeTokens,
    symbols: SymbolSet,
    no_color: bool,
) {
    dim_backdrop(buffer, screen, tokens.overlay_backdrop, no_color);
    let popup = help_overlay_rect(screen);
    Clear.render(popup, buffer);
    let divider = if symbols.ascii { "|" } else { "·" };
    let title = format!(
        "{} Trợ giúp {divider} {} {divider} Tab {} / {}",
        symbols.info,
        state.current_screen().title(),
        state.overlay_focus().focused() + 1,
        state.overlay_focus().controls()
    );
    let block = if no_color {
        Block::bordered()
            .border_set(symbols.border_set())
            .title(title)
    } else {
        Block::bordered()
            .border_set(symbols.border_set())
            .title(title)
            .border_style(Style::default().fg(tokens.color(tokens.border_focused, false)))
            .style(
                Style::default()
                    .fg(tokens.color(tokens.text_primary, false))
                    .bg(tokens.color(tokens.surface_elevated, false)),
            )
    };
    let inner = block.inner(popup);
    block.render(popup, buffer);
    render_help_body(
        buffer, inner, state, workspace, tokens, symbols, no_color, true,
    );
}

pub(crate) fn render_help_screen(
    buffer: &mut Buffer,
    area: Rect,
    state: &AppState,
    workspace: Option<&WorkspaceFormSnapshot>,
    tokens: ThemeTokens,
    symbols: SymbolSet,
    no_color: bool,
) {
    render_help_body(
        buffer,
        main_padded_area(area),
        state,
        workspace,
        tokens,
        symbols,
        no_color,
        false,
    );
}

#[allow(clippy::too_many_arguments)]
fn render_help_body(
    buffer: &mut Buffer,
    area: Rect,
    state: &AppState,
    workspace: Option<&WorkspaceFormSnapshot>,
    tokens: ThemeTokens,
    symbols: SymbolSet,
    no_color: bool,
    is_overlay: bool,
) {
    if area.is_empty() {
        return;
    }
    let divider = if symbols.ascii { "|" } else { "·" };
    let dash = if symbols.ascii { "-" } else { "─" };
    let summary = if state.current_screen() == crate::navigation::Screen::WorkspaceForm {
        workspace
            .map(WorkspaceFormSnapshot::help_summary)
            .unwrap_or_else(|| {
                help_summary_with_symbols(state.current_screen(), state.symbol_mode())
            })
    } else {
        help_summary_with_symbols(state.current_screen(), state.symbol_mode())
    };
    let summary = if symbols.ascii {
        summary
            .replace('·', "|")
            .replace("↑/↓", "Up/Down")
            .replace("←/→", "Left/Right")
            .replace("–", "-")
    } else {
        summary
    };

    Paragraph::new(summary)
        .style(Style::default().fg(tokens.color(tokens.text_secondary, no_color)))
        .render(Rect::new(area.x, area.y, area.width, 1), buffer);

    if area.height > 1 {
        let q = state.help_query();
        let search_line = if q.is_empty() {
            if is_overlay || state.help_search_focused() {
                "Tìm (/): _  Gõ từ khóa (vd: F2, Companion, Palette, Viewer)...".to_owned()
            } else {
                "Tìm (/): [Nhấn / để lọc phím tắt theo từ khóa]".to_owned()
            }
        } else {
            format!("Tìm (/): {q}_")
        };
        Paragraph::new(search_line)
            .style(Style::default().fg(tokens.color(
                if !q.is_empty() || state.help_search_focused() {
                    tokens.accent_primary
                } else {
                    tokens.text_muted
                },
                no_color,
            )))
            .render(Rect::new(area.x, area.y + 1, area.width, 1), buffer);
    }

    if area.height > 2 {
        Paragraph::new(dash.repeat(area.width.min(80) as usize))
            .style(Style::default().fg(tokens.color(tokens.divider, no_color)))
            .render(Rect::new(area.x, area.y + 2, area.width, 1), buffer);
    }

    let entries = filter_shortcuts(state.help_query(), state.current_screen());
    let table_top = area.y.saturating_add(3);
    let table_bottom = area.bottom().saturating_sub(1);
    if table_top < table_bottom {
        let header = format!(
            "{:<16} {:<18} {:<34} {}",
            "Phím tắt", "Ngữ cảnh", "Mô tả", "Trạng thái"
        );
        Paragraph::new(header)
            .style(
                Style::default()
                    .fg(tokens.color(tokens.accent_secondary, no_color))
                    .add_modifier(Modifier::BOLD),
            )
            .render(Rect::new(area.x, table_top, area.width, 1), buffer);

        let rows_start = table_top.saturating_add(1);
        let max_rows = usize::from(table_bottom.saturating_sub(rows_start));
        if entries.is_empty() && max_rows > 0 {
            Paragraph::new("Không tìm thấy phím tắt khớp bộ lọc.")
                .style(Style::default().fg(tokens.color(tokens.text_muted, no_color)))
                .render(Rect::new(area.x, rows_start, area.width, 1), buffer);
        } else {
            let max_scroll = entries.len().saturating_sub(max_rows);
            let scroll = state.help_scroll().min(max_scroll);
            for (row_idx, entry) in entries.iter().skip(scroll).take(max_rows).enumerate() {
                let y = rows_start + row_idx as u16;
                let keys = entry.display_keys(state.symbol_mode());
                let desc = entry.display_description(state.symbol_mode());
                let status = format!("[{}]", entry.status.label());
                let style = if matches!(entry.status, ShortcutStatus::Ready) {
                    Style::default().fg(tokens.color(tokens.text_primary, no_color))
                } else {
                    Style::default().fg(tokens.color(tokens.text_muted, no_color))
                };
                let status_w = status.cell_width().min(area.width);
                let left_w = area.width.saturating_sub(status_w.saturating_add(1));
                let left = format!("{:<14} {:<16} {}", keys, entry.context, desc);
                Paragraph::new(left)
                    .style(style)
                    .render(Rect::new(area.x, y, left_w, 1), buffer);
                if status_w > 0 {
                    Paragraph::new(status).style(style).render(
                        Rect::new(area.right().saturating_sub(status_w), y, status_w, 1),
                        buffer,
                    );
                }
            }
        }
    }

    if area.height > 4 {
        if is_overlay {
            let left_hint = if symbols.ascii {
                format!("F2 Thao tac khac {divider} F3/Alt+C Companion {divider} Up/Down cuon")
            } else {
                format!("F2 Thao tác khác {divider} F3/Alt+C Companion {divider} ↑/↓ cuộn")
            };
            let close_rect = help_overlay_close_rect(area, state.symbol_mode());
            let left_width = close_rect.x.saturating_sub(area.x).saturating_sub(1);
            Paragraph::new(left_hint)
                .style(Style::default().fg(tokens.color(tokens.text_muted, no_color)))
                .render(Rect::new(area.x, area.bottom() - 1, left_width, 1), buffer);
            let close_style = if state.overlay_focus().focused() == 2 {
                selection_style(tokens, no_color)
            } else {
                Style::default().fg(tokens.color(tokens.text_secondary, no_color))
            };
            buffer.set_style(close_rect, close_style);
            Paragraph::new(help_close_label(state.symbol_mode()))
                .style(close_style)
                .render(close_rect, buffer);
        } else {
            let footer = if symbols.ascii {
                format!(
                    "{} muc {divider} / tim | Up/Down cuon | Esc quay lai",
                    entries.len()
                )
            } else {
                format!(
                    "{} mục {divider} / tìm · ↑/↓ cuộn · Esc quay lại",
                    entries.len()
                )
            };
            Paragraph::new(footer)
                .style(Style::default().fg(tokens.color(tokens.text_muted, no_color)))
                .render(Rect::new(area.x, area.bottom() - 1, area.width, 1), buffer);
        }
    }
}
