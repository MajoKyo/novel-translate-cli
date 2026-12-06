use std::path::PathBuf;

use ratatui::buffer::{Buffer, CellWidth};
use ratatui::layout::{Alignment, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span, Text};
use ratatui::widgets::{Block, List, ListItem, Paragraph, Widget, Wrap};

use crate::companion::CompanionMode;
use crate::navigation::{Screen, TopbarGroup};
use crate::overlay::OverlayKind;
use crate::rendering::v04_panels::{
    ReportContext, render_help_overlay, render_help_screen, render_palette_overlay,
    render_reports_v04, render_settings_v04, render_status_v04,
};
use crate::screens::{
    WorkspaceFormSnapshot, coming_soon_info, empty_state, render_welcome, render_workspace_form,
};
use crate::state::{AppState, MIN_TERMINAL_COLUMNS, MIN_TERMINAL_ROWS, ShellFocus};
use crate::theme::{SymbolMode, SymbolSet, ThemeTokens};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct ShellAreas {
    pub(crate) header: Rect,
    pub(crate) topbar: Rect,
    pub(crate) companion: Rect,
    pub(crate) breadcrumb: Rect,
    pub(crate) sidebar: Rect,
    pub(crate) main: Rect,
    pub(crate) inspector: Rect,
    pub(crate) status: Rect,
    pub(crate) keybar: Rect,
    pub(crate) overlay: Rect,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum WelcomeHit {
    Continue,
    Create,
    Open,
    Recent(usize),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum WorkspaceHeaderAction {
    Create,
    Open,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum KeybarAction {
    CreateWorkspace,
    OpenWorkspace,
    Help,
    Continue,
    Companion,
    Settings,
    Import,
    More,
    FocusNext,
    Back,
    SettingsNext,
    SettingsToggle,
    Shutdown,
}

pub(crate) fn shell_areas(area: Rect, state: &AppState, workspace_open: bool) -> ShellAreas {
    let welcome = state.current_screen() == Screen::Welcome;
    let workspace_form = state.current_screen() == Screen::WorkspaceForm;
    let chrome = workspace_open && !welcome && !workspace_form;
    let mut y = area.y;
    let header = take_row(area, &mut y, 1);
    if welcome || workspace_form {
        let keybar = Rect::new(
            area.x,
            area.bottom().saturating_sub(1),
            area.width,
            u16::from(area.height > 1),
        );
        let main = Rect::new(area.x, y, area.width, keybar.y.saturating_sub(y));
        return ShellAreas {
            header,
            main,
            keybar,
            overlay: area,
            ..ShellAreas::default()
        };
    }

    let topbar = if chrome {
        take_row(area, &mut y, 1)
    } else {
        Rect::default()
    };
    let companion_mode = state.effective_companion_mode();
    let companion_visible = chrome
        && !state.focus_mode()
        && companion_is_visible(companion_mode, state.companion().event_pending());
    let companion = if companion_visible {
        take_row(area, &mut y, companion_mode.rows())
    } else {
        Rect::default()
    };
    let breadcrumb = if chrome && !state.volume_hero_root() && !state.image_viewer_active() {
        take_row(area, &mut y, 1)
    } else {
        Rect::default()
    };
    let keybar = Rect::new(
        area.x,
        area.bottom().saturating_sub(1),
        area.width,
        u16::from(area.height > 1),
    );
    let status = if chrome {
        Rect::new(
            area.x,
            keybar.y.saturating_sub(1),
            area.width,
            u16::from(keybar.y > y),
        )
    } else {
        Rect::default()
    };
    let content_bottom = if chrome { status.y } else { keybar.y };
    let content = Rect::new(
        area.x,
        y.min(content_bottom),
        area.width,
        content_bottom.saturating_sub(y),
    );

    let sidebar_width = if state.focus_mode() || state.image_viewer_active() || !chrome {
        0
    } else if area.width >= 116 && state.sidebar_open() {
        24
    } else if ((96..116).contains(&area.width) && state.sidebar_open())
        || (area.width < 96 && state.small_sidebar_open())
    {
        5
    } else {
        0
    };
    let inspector_width =
        if chrome && !state.focus_mode() && state.inspector_open() && area.width >= 136 {
            34
        } else {
            0
        };
    let center_width = content
        .width
        .saturating_sub(sidebar_width)
        .saturating_sub(inspector_width);
    let sidebar = if sidebar_width > 0 {
        Rect::new(content.x, content.y, sidebar_width, content.height)
    } else {
        Rect::default()
    };
    let main = Rect::new(
        content.x.saturating_add(sidebar_width),
        content.y,
        center_width,
        content.height,
    );
    let inspector = if inspector_width > 0 {
        Rect::new(main.right(), content.y, inspector_width, content.height)
    } else {
        Rect::default()
    };

    ShellAreas {
        header,
        topbar,
        companion,
        breadcrumb,
        sidebar,
        main,
        inspector,
        status,
        keybar,
        overlay: area,
    }
}

fn take_row(area: Rect, y: &mut u16, height: u16) -> Rect {
    let height = height.min(area.bottom().saturating_sub(*y));
    let row = Rect::new(area.x, *y, area.width, height);
    *y = y.saturating_add(height);
    row
}

fn companion_is_visible(mode: CompanionMode, event_pending: bool) -> bool {
    match mode {
        CompanionMode::Hidden => false,
        CompanionMode::EventOnly => event_pending,
        CompanionMode::Compact | CompanionMode::Expanded => true,
    }
}

pub(crate) fn render_hybrid(
    buffer: &mut Buffer,
    area: Rect,
    state: &AppState,
    workspace: Option<&WorkspaceFormSnapshot>,
    recent: &[PathBuf],
    body: Option<&str>,
) -> ShellAreas {
    render_hybrid_with_reports(
        buffer,
        area,
        state,
        workspace,
        recent,
        body,
        ReportContext::default(),
    )
}

pub(crate) fn render_hybrid_with_reports(
    buffer: &mut Buffer,
    area: Rect,
    state: &AppState,
    workspace: Option<&WorkspaceFormSnapshot>,
    recent: &[PathBuf],
    body: Option<&str>,
    reports: ReportContext<'_>,
) -> ShellAreas {
    render_hybrid_with_reports_and_color_mode(
        buffer,
        area,
        state,
        workspace,
        recent,
        body,
        reports,
        std::env::var_os("NO_COLOR").is_some(),
    )
}

#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn render_hybrid_with_main(
    buffer: &mut Buffer,
    area: Rect,
    state: &AppState,
    workspace: Option<&WorkspaceFormSnapshot>,
    recent: &[PathBuf],
    render_center: impl FnOnce(&mut Buffer, Rect, ThemeTokens, SymbolSet, bool),
) -> ShellAreas {
    render_hybrid_with_main_and_reports(
        buffer,
        area,
        state,
        workspace,
        recent,
        ReportContext::default(),
        render_center,
    )
}

pub(crate) fn render_hybrid_with_main_and_reports(
    buffer: &mut Buffer,
    area: Rect,
    state: &AppState,
    workspace: Option<&WorkspaceFormSnapshot>,
    recent: &[PathBuf],
    reports: ReportContext<'_>,
    render_center: impl FnOnce(&mut Buffer, Rect, ThemeTokens, SymbolSet, bool),
) -> ShellAreas {
    render_hybrid_with_main_reports_and_color_mode(
        buffer,
        area,
        state,
        workspace,
        recent,
        reports,
        std::env::var_os("NO_COLOR").is_some(),
        render_center,
    )
}

#[cfg_attr(not(test), allow(dead_code))]
fn render_hybrid_with_color_mode(
    buffer: &mut Buffer,
    area: Rect,
    state: &AppState,
    workspace: Option<&WorkspaceFormSnapshot>,
    recent: &[PathBuf],
    body: Option<&str>,
    no_color: bool,
) -> ShellAreas {
    render_hybrid_with_reports_and_color_mode(
        buffer,
        area,
        state,
        workspace,
        recent,
        body,
        ReportContext::default(),
        no_color,
    )
}

#[allow(clippy::too_many_arguments)]
fn render_hybrid_with_reports_and_color_mode(
    buffer: &mut Buffer,
    area: Rect,
    state: &AppState,
    workspace: Option<&WorkspaceFormSnapshot>,
    recent: &[PathBuf],
    body: Option<&str>,
    reports: ReportContext<'_>,
    no_color: bool,
) -> ShellAreas {
    render_hybrid_with_main_reports_and_color_mode(
        buffer,
        area,
        state,
        workspace,
        recent,
        reports,
        no_color,
        |buf, main_area, tokens, symbols, no_color| {
            render_main(
                buf, main_area, state, workspace, body, reports, tokens, symbols, no_color,
            );
        },
    )
}

#[cfg_attr(not(test), allow(dead_code))]
fn render_hybrid_with_main_and_color_mode(
    buffer: &mut Buffer,
    area: Rect,
    state: &AppState,
    workspace: Option<&WorkspaceFormSnapshot>,
    recent: &[PathBuf],
    no_color: bool,
    render_center: impl FnOnce(&mut Buffer, Rect, ThemeTokens, SymbolSet, bool),
) -> ShellAreas {
    render_hybrid_with_main_reports_and_color_mode(
        buffer,
        area,
        state,
        workspace,
        recent,
        ReportContext::default(),
        no_color,
        render_center,
    )
}

#[allow(clippy::too_many_arguments)]
fn render_hybrid_with_main_reports_and_color_mode(
    buffer: &mut Buffer,
    area: Rect,
    state: &AppState,
    workspace: Option<&WorkspaceFormSnapshot>,
    recent: &[PathBuf],
    reports: ReportContext<'_>,
    no_color: bool,
    render_center: impl FnOnce(&mut Buffer, Rect, ThemeTokens, SymbolSet, bool),
) -> ShellAreas {
    let workspace_open =
        workspace.is_some_and(WorkspaceFormSnapshot::has_workspace) || state.workspace_open();
    let areas = shell_areas(area, state, workspace_open);
    if area.width == 0 || area.height == 0 {
        return areas;
    }

    let tokens = ThemeTokens::for_theme(state.theme());
    let symbols = SymbolSet::for_mode(state.symbol_mode());
    buffer.set_style(
        area,
        Style::default()
            .bg(tokens.color(tokens.bg, no_color))
            .fg(tokens.color(tokens.text_primary, no_color)),
    );

    if area.width < MIN_TERMINAL_COLUMNS || area.height < MIN_TERMINAL_ROWS {
        render_too_small(buffer, area, no_color, symbols.ascii);
        return areas;
    }

    let screen = state.current_screen();
    render_header(
        buffer,
        areas.header,
        state,
        workspace,
        tokens,
        symbols,
        no_color,
    );
    if screen == Screen::Welcome {
        let mode = state.effective_companion_mode();
        let companion = (mode != CompanionMode::Hidden
            && !state.focus_mode()
            && (mode != CompanionMode::EventOnly || state.companion().event_pending()))
        .then(|| state.companion().dialogue());
        render_welcome(
            buffer, areas.main, recent, symbols, tokens, no_color, companion,
        );
        render_keybar(buffer, areas.keybar, state, tokens, symbols, no_color);
        if state.overlays().top().is_some() {
            render_overlay(
                buffer,
                area,
                areas.overlay,
                state,
                workspace,
                tokens,
                symbols,
                no_color,
            );
        }
        return areas;
    }
    if screen == Screen::WorkspaceForm {
        if let Some(form) = workspace {
            render_workspace_form(buffer, areas.main, form, tokens, symbols, no_color);
        } else {
            render_message(
                buffer,
                areas.main,
                "Workspace",
                "Workspace service is not available in this host.",
                tokens,
                no_color,
            );
        }
        render_keybar(buffer, areas.keybar, state, tokens, symbols, no_color);
        if state.overlays().top().is_some() {
            render_overlay(
                buffer,
                area,
                areas.overlay,
                state,
                workspace,
                tokens,
                symbols,
                no_color,
            );
        }
        return areas;
    }

    render_topbar(buffer, areas.topbar, state, tokens, symbols, no_color);
    if !areas.companion.is_empty() {
        render_companion(buffer, areas.companion, state, tokens, symbols, no_color);
    }
    render_breadcrumb(
        buffer,
        areas.breadcrumb,
        state,
        workspace,
        symbols,
        tokens,
        no_color,
    );
    if !areas.sidebar.is_empty() {
        render_sidebar(buffer, areas.sidebar, state, tokens, symbols, no_color);
    }
    render_center(buffer, areas.main, tokens, symbols, no_color);
    if !areas.inspector.is_empty() {
        render_inspector(buffer, areas.inspector, state, tokens, no_color);
    }
    if !areas.status.is_empty() {
        render_status_v04(
            buffer,
            areas.status,
            state,
            workspace,
            reports,
            tokens,
            symbols,
            no_color,
        );
    }
    render_keybar(buffer, areas.keybar, state, tokens, symbols, no_color);
    if state.overlays().top().is_some() {
        render_overlay(
            buffer,
            area,
            areas.overlay,
            state,
            workspace,
            tokens,
            symbols,
            no_color,
        );
    }
    areas
}

pub(crate) fn topbar_hit(area: Rect, state: &AppState, x: u16, y: u16) -> Option<TopbarGroup> {
    let shell = shell_areas(area, state, state.workspace_open());
    if !shell.topbar.contains((x, y).into()) {
        return None;
    }
    let mut left = shell.topbar.x;
    for (index, group) in TopbarGroup::ALL.into_iter().enumerate() {
        if index > 0 {
            left = left.saturating_add(if state.symbol_mode() == SymbolMode::Ascii {
                "  |  ".cell_width()
            } else {
                "  │  ".cell_width()
            });
        }
        let symbols = SymbolSet::for_mode(state.symbol_mode());
        let marker = if group == state.active_group() {
            symbols.active
        } else {
            symbols.inactive
        };
        let width = format!("{marker}{} {}", group.key(), group.label()).cell_width();
        if x >= left && x < left.saturating_add(width) {
            return Some(group);
        }
        left = left.saturating_add(width);
    }
    None
}

pub(crate) fn workspace_header_hit(
    area: Rect,
    state: &AppState,
    x: u16,
    y: u16,
) -> Option<WorkspaceHeaderAction> {
    if !state.workspace_open()
        || matches!(
            state.current_screen(),
            Screen::Welcome | Screen::WorkspaceForm
        )
    {
        return None;
    }
    let header = shell_areas(area, state, true).header;
    if !header.contains((x, y).into()) {
        return None;
    }
    let create = "[C] Tạo";
    let open = "[O] Mở";
    let total = create
        .cell_width()
        .saturating_add(2)
        .saturating_add(open.cell_width());
    let left = header.right().saturating_sub(total);
    let column = x.checked_sub(left)?;
    if column < create.cell_width() {
        Some(WorkspaceHeaderAction::Create)
    } else if column >= create.cell_width().saturating_add(2) && column < total {
        Some(WorkspaceHeaderAction::Open)
    } else {
        None
    }
}

pub(crate) fn overview_import_hit(area: Rect, state: &AppState, x: u16, y: u16) -> bool {
    if state.current_screen() != Screen::Overview {
        return false;
    }
    let main = shell_areas(area, state, state.workspace_open()).main;
    let row = main.y.saturating_add(2);
    if y != row || !main.contains((x, y).into()) {
        return false;
    }
    let label = crate::screens::picker_label(state.symbol_mode());
    let width = format!("  [{}]", label).cell_width() as u16;
    x < main.x.saturating_add(width)
}

pub(crate) fn sidebar_hit(area: Rect, state: &AppState, x: u16, y: u16) -> Option<Screen> {
    let shell = shell_areas(area, state, state.workspace_open());
    if !shell.sidebar.contains((x, y).into()) {
        return None;
    }
    Screen::group_screens(state.active_group())
        .get(usize::from(y.saturating_sub(shell.sidebar.y)))
        .copied()
}

pub(crate) fn welcome_hit(
    area: Rect,
    state: &AppState,
    recent_count: usize,
    x: u16,
    y: u16,
) -> Option<WelcomeHit> {
    let shell = shell_areas(area, state, false);
    if !shell.main.contains((x, y).into()) {
        return None;
    }
    let art = crate::screens::welcome_artwork_area(shell.main);
    let title_y = art.bottom().saturating_add(1);
    let companion_y = title_y.saturating_add(2);
    let mode = state.effective_companion_mode();
    let companion_visible = mode != CompanionMode::Hidden
        && !state.focus_mode()
        && (mode != CompanionMode::EventOnly || state.companion().event_pending());
    let action_y = companion_y.saturating_add(if companion_visible { 2 } else { 1 });
    if y == action_y {
        return Some(WelcomeHit::Continue);
    }
    if y == action_y.saturating_add(1) {
        return Some(if x < shell.main.x + shell.main.width / 2 {
            WelcomeHit::Create
        } else {
            WelcomeHit::Open
        });
    }
    let recent_y = action_y.saturating_add(4);
    if recent_count > 0 && y > recent_y {
        let index = usize::from(y.saturating_sub(recent_y).saturating_sub(1));
        if index < recent_count.min(3) {
            return Some(WelcomeHit::Recent(index));
        }
    }
    None
}

pub(crate) fn workspace_form_hit(area: Rect, x: u16, y: u16) -> Option<(u16, u16)> {
    if !area.contains((x, y).into()) {
        return None;
    }
    let panel = crate::screens::workspace_form_panel(area);
    let inner = crate::screens::workspace_form_inner(panel);
    let column = x.checked_sub(inner.x)?;
    let row = y.checked_sub(inner.y)?;
    (column < inner.width && row < inner.height).then_some((row, column))
}

fn render_too_small(buffer: &mut Buffer, area: Rect, no_color: bool, ascii: bool) {
    let times = if ascii { "x" } else { "×" };
    let message = format!(
        "Terminal {}{times}{} quá nhỏ; cần ít nhất {}{times}{}. Mở rộng cửa sổ để tiếp tục. Ctrl+C: Thoát.",
        area.width, area.height, MIN_TERMINAL_COLUMNS, MIN_TERMINAL_ROWS
    );
    Paragraph::new(message)
        .style(Style::default().fg(if no_color {
            Color::Reset
        } else {
            Color::Yellow
        }))
        .alignment(Alignment::Center)
        .wrap(Wrap { trim: true })
        .render(area, buffer);
}

fn render_header(
    buffer: &mut Buffer,
    area: Rect,
    state: &AppState,
    workspace: Option<&WorkspaceFormSnapshot>,
    tokens: ThemeTokens,
    symbols: SymbolSet,
    no_color: bool,
) {
    if area.is_empty() {
        return;
    }
    let mut parts = vec![Span::styled(
        format!("{} Novel Translate", symbols.star),
        Style::default()
            .fg(tokens.color(tokens.accent_primary, no_color))
            .add_modifier(Modifier::BOLD),
    )];
    if let Some(name) = workspace.and_then(WorkspaceFormSnapshot::workspace_label) {
        parts.push(Span::styled(
            format!("  {}  {name}", if symbols.ascii { "|" } else { "│" }),
            Style::default().fg(tokens.color(tokens.text_secondary, no_color)),
        ));
    }
    if state.focus_mode() {
        parts.push(Span::styled(
            if symbols.ascii {
                "  [FOCUS MODE | F11 thoát]"
            } else {
                "  [FOCUS MODE · F11 thoát]"
            },
            Style::default().fg(tokens.color(tokens.warning, no_color)),
        ));
    }
    let has_workspace_actions = workspace.is_some_and(WorkspaceFormSnapshot::has_workspace)
        && !matches!(
            state.current_screen(),
            Screen::Welcome | Screen::WorkspaceForm
        );
    let actions = if has_workspace_actions {
        "[C] Tạo  [O] Mở"
    } else {
        "F10 Cài đặt"
    };
    let action_width = actions.cell_width().min(area.width);
    let title_area = Rect::new(
        area.x,
        area.y,
        area.width.saturating_sub(action_width),
        area.height,
    );
    Paragraph::new(Line::from(parts)).render(title_area, buffer);
    Paragraph::new(actions)
        .alignment(Alignment::Right)
        .style(Style::default().fg(tokens.color(tokens.text_muted, no_color)))
        .render(
            Rect::new(
                area.right().saturating_sub(action_width),
                area.y,
                action_width,
                area.height,
            ),
            buffer,
        );
}

fn render_topbar(
    buffer: &mut Buffer,
    area: Rect,
    state: &AppState,
    tokens: ThemeTokens,
    symbols: SymbolSet,
    no_color: bool,
) {
    if area.is_empty() {
        return;
    }
    let mut spans = Vec::new();
    for (index, group) in TopbarGroup::ALL.into_iter().enumerate() {
        if index > 0 {
            spans.push(Span::styled(
                if symbols.ascii { "  |  " } else { "  │  " },
                Style::default().fg(tokens.color(tokens.divider, no_color)),
            ));
        }
        let selected = group == state.active_group();
        let marker = if selected {
            symbols.active
        } else {
            symbols.inactive
        };
        let style = if selected {
            Style::default()
                .fg(tokens.color(tokens.accent_primary, no_color))
                .add_modifier(
                    Modifier::BOLD
                        | if state.shell_focus() == ShellFocus::Topbar {
                            Modifier::UNDERLINED
                        } else {
                            Modifier::empty()
                        },
                )
        } else {
            Style::default().fg(tokens.color(tokens.text_secondary, no_color))
        };
        spans.push(Span::styled(
            format!("{marker}{} {}", group.key(), group.label()),
            style,
        ));
    }
    Paragraph::new(Line::from(spans))
        .style(Style::default().bg(tokens.color(tokens.surface, no_color)))
        .render(area, buffer);
}

fn render_companion(
    buffer: &mut Buffer,
    area: Rect,
    state: &AppState,
    tokens: ThemeTokens,
    symbols: SymbolSet,
    no_color: bool,
) {
    if area.is_empty() {
        return;
    }
    let style = Style::default()
        .bg(tokens.color(tokens.surface_elevated, no_color))
        .fg(tokens.color(tokens.text_primary, no_color));
    buffer.set_style(area, style);
    for y in area.y..area.bottom() {
        buffer[(area.x, y)].set_symbol(if state.symbol_mode() == SymbolMode::Unicode {
            "│"
        } else {
            "|"
        });
        buffer[(area.x, y)].set_style(
            Style::default()
                .fg(tokens.color(tokens.accent_primary, no_color))
                .bg(tokens.color(tokens.surface_elevated, no_color)),
        );
    }
    let mode = state.effective_companion_mode();
    let divider = if symbols.ascii { "|" } else { "·" };
    let title = format!(
        "{} Shaula {divider} {} {divider} {}",
        symbols.star,
        state.companion().status(),
        mode.label()
    );
    let text = if mode == CompanionMode::EventOnly {
        title
    } else {
        format!("{title}  {}", state.companion().dialogue())
    };
    Paragraph::new(text)
        .style(
            Style::default()
                .fg(tokens.color(tokens.text_secondary, no_color))
                .bg(tokens.color(tokens.surface_elevated, no_color)),
        )
        .wrap(Wrap { trim: true })
        .render(
            Rect::new(
                area.x.saturating_add(2),
                area.y,
                area.width.saturating_sub(2),
                area.height,
            ),
            buffer,
        );
}

fn render_breadcrumb(
    buffer: &mut Buffer,
    area: Rect,
    state: &AppState,
    workspace: Option<&WorkspaceFormSnapshot>,
    symbols: SymbolSet,
    tokens: ThemeTokens,
    no_color: bool,
) {
    if area.is_empty() {
        return;
    }
    let series = workspace
        .and_then(WorkspaceFormSnapshot::workspace_series_id)
        .unwrap_or("Series");
    let path = format!(
        "{series} {} {}",
        symbols.breadcrumb,
        state.current_screen().title()
    );
    Paragraph::new(path)
        .style(Style::default().fg(tokens.color(tokens.text_muted, no_color)))
        .render(area, buffer);
}

fn render_sidebar(
    buffer: &mut Buffer,
    area: Rect,
    state: &AppState,
    tokens: ThemeTokens,
    symbols: SymbolSet,
    no_color: bool,
) {
    if area.is_empty() {
        return;
    }
    buffer.set_style(
        area,
        Style::default().bg(tokens.color(tokens.surface, no_color)),
    );
    let compact = area.width <= 5;
    let items = Screen::group_screens(state.active_group())
        .iter()
        .map(|screen| {
            let selected = *screen
                == if state.shell_focus() == ShellFocus::Sidebar {
                    state.selected_screen()
                } else {
                    state.current_screen()
                };
            let marker = if selected {
                symbols.active
            } else {
                symbols.inactive
            };
            let label = if compact {
                format!("{marker}{}", screen.index() % 10)
            } else {
                format!("{marker} {}", screen.title())
            };
            let style = if selected {
                Style::default()
                    .fg(tokens.color(tokens.selection_fg, no_color))
                    .bg(tokens.color(tokens.selection_bg, no_color))
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(tokens.color(tokens.text_secondary, no_color))
            };
            ListItem::new(label).style(style)
        });
    List::new(items).render(area, buffer);
    if state.shell_focus() == ShellFocus::Sidebar && area.height > 0 {
        let style = buffer[(area.x, area.y)]
            .style()
            .add_modifier(Modifier::UNDERLINED);
        buffer[(area.x, area.y)].set_style(style);
    }
}

#[allow(clippy::too_many_arguments)] // Per-frame shell inputs remain explicit at this render boundary.
fn render_main(
    buffer: &mut Buffer,
    area: Rect,
    state: &AppState,
    workspace: Option<&WorkspaceFormSnapshot>,
    body: Option<&str>,
    reports: ReportContext<'_>,
    tokens: ThemeTokens,
    symbols: SymbolSet,
    no_color: bool,
) {
    if area.is_empty() {
        return;
    }
    let screen = state.current_screen();
    let heading = screen.title();
    if let Some(info) = coming_soon_info(screen) {
        Paragraph::new(Text::from(vec![
            Line::from(Span::styled(
                format!("{}  Đang phát triển", symbols.info),
                Style::default()
                    .fg(tokens.color(tokens.info, no_color))
                    .add_modifier(Modifier::BOLD),
            )),
            Line::from(Span::styled(
                info.phase,
                Style::default().fg(tokens.color(tokens.text_muted, no_color)),
            )),
            Line::from(""),
            Line::from(Span::styled(
                info.summary,
                Style::default().fg(tokens.color(tokens.text_primary, no_color)),
            )),
        ]))
        .block(Block::new().title(heading))
        .wrap(Wrap { trim: true })
        .render(area, buffer);
        return;
    }
    if screen == Screen::SettingsReportsAndHelp {
        render_settings_v04(buffer, area, state, workspace, tokens, symbols, no_color);
        return;
    }
    if screen == Screen::Help {
        render_help_screen(buffer, area, state, workspace, tokens, symbols, no_color);
        return;
    }
    if screen == Screen::Diagnostics {
        render_reports_v04(buffer, area, state, reports, tokens, symbols, no_color);
        return;
    }
    if screen == Screen::Overview {
        Paragraph::new(Span::styled(
            heading,
            Style::default()
                .fg(tokens.color(tokens.text_primary, no_color))
                .add_modifier(Modifier::BOLD),
        ))
        .render(Rect::new(area.x, area.y, area.width, 1), buffer);
        let content = Rect::new(
            area.x,
            area.y.saturating_add(2),
            area.width,
            area.height.saturating_sub(2),
        );
        Paragraph::new(body.unwrap_or(empty_state(screen).body))
            .style(Style::default().fg(tokens.color(tokens.text_primary, no_color)))
            .wrap(Wrap { trim: true })
            .render(content, buffer);
        return;
    }
    let empty = empty_state(screen);
    let title = workspace
        .and_then(WorkspaceFormSnapshot::workspace_label)
        .map_or(heading, |_| empty.heading);
    let text = body.unwrap_or(empty.body);
    let (title, text) = if symbols.ascii {
        (
            title
                .replace('·', "|")
                .replace('…', "...")
                .replace('–', "-"),
            text.replace('·', "|").replace('…', "...").replace('–', "-"),
        )
    } else {
        (title.to_owned(), text.to_owned())
    };
    Paragraph::new(text)
        .block(Block::new().title(title))
        .style(Style::default().fg(tokens.color(tokens.text_primary, no_color)))
        .wrap(Wrap { trim: true })
        .render(area, buffer);
}

fn render_message(
    buffer: &mut Buffer,
    area: Rect,
    title: &str,
    message: &str,
    tokens: ThemeTokens,
    no_color: bool,
) {
    Paragraph::new(message)
        .block(Block::new().title(title))
        .style(Style::default().fg(tokens.color(tokens.text_primary, no_color)))
        .wrap(Wrap { trim: true })
        .render(area, buffer);
}

fn render_inspector(
    buffer: &mut Buffer,
    area: Rect,
    state: &AppState,
    tokens: ThemeTokens,
    no_color: bool,
) {
    if area.is_empty() {
        return;
    }
    buffer.set_style(
        area,
        Style::default().bg(tokens.color(tokens.surface, no_color)),
    );
    let text = coming_soon_info(state.current_screen())
        .map_or("Chưa có ngữ cảnh bổ trợ cho màn này.", |info| {
            info.phase
        });
    Paragraph::new(text)
        .block(Block::new().title("Inspector"))
        .style(Style::default().fg(tokens.color(tokens.text_muted, no_color)))
        .wrap(Wrap { trim: true })
        .render(area, buffer);
}

fn render_keybar(
    buffer: &mut Buffer,
    area: Rect,
    state: &AppState,
    tokens: ThemeTokens,
    symbols: SymbolSet,
    no_color: bool,
) {
    if area.is_empty() {
        return;
    }
    let visible_count = if area.width < 96 {
        3
    } else if area.width < 116 {
        4
    } else {
        6
    };
    let separator = if symbols.ascii { "  |  " } else { "  ·  " };
    let text = keybar_chips(state)
        .into_iter()
        .take(visible_count)
        .map(|(key, label)| format!("[{key}] {label}"))
        .collect::<Vec<_>>()
        .join(separator);
    let color = if state.shell_focus() == ShellFocus::Main {
        tokens.accent_primary
    } else {
        tokens.text_muted
    };
    Paragraph::new(text)
        .alignment(if state.current_screen() == Screen::Welcome {
            Alignment::Center
        } else {
            Alignment::Left
        })
        .style(Style::default().fg(tokens.color(color, no_color)))
        .render(area, buffer);
}

fn keybar_chips(state: &AppState) -> Vec<(&'static str, &'static str)> {
    match state.current_screen() {
        Screen::Welcome => vec![
            ("C", "Tạo"),
            ("O", "Mở"),
            ("F1", "Trợ giúp"),
            ("Enter", "Tiếp tục"),
            ("F10", "Cài đặt"),
            ("Ctrl+C", "Thoát"),
        ],
        Screen::WorkspaceForm => vec![
            ("Tab", "Điều khiển"),
            ("Enter", "Xác nhận"),
            ("Esc", "Trở lại"),
            ("F3", "Shaula"),
            ("F1", "Trợ giúp"),
            ("Ctrl+C", "Thoát"),
        ],
        Screen::SettingsReportsAndHelp if state.symbol_mode() == SymbolMode::Ascii => vec![
            ("Up/Down", "Chọn"),
            ("Left/Right", "Đổi"),
            ("Esc", "Quay lại"),
            ("F3", "Shaula"),
            ("F1", "Trợ giúp"),
            ("F10", "Cài đặt"),
        ],
        Screen::SettingsReportsAndHelp => vec![
            ("↑/↓", "Chọn"),
            ("←/→", "Đổi"),
            ("Esc", "Quay lại"),
            ("F3", "Shaula"),
            ("F1", "Trợ giúp"),
            ("F10", "Cài đặt"),
        ],
        Screen::VolumesAndChapters => vec![
            ("F2", "Thao tác khác"),
            ("F3", "Shaula"),
            ("F1", "Trợ giúp"),
            ("Enter", "Mở"),
            ("Tab", "Focus"),
            ("Ctrl+C", "Thoát"),
        ],
        Screen::Overview => vec![
            ("I/Enter", "Nhập tập"),
            ("C/O", "Workspace"),
            ("F3", "Shaula"),
            ("F1", "Trợ giúp"),
            ("F10", "Cài đặt"),
            ("Ctrl+C", "Thoát"),
        ],
        _ => vec![
            ("Tab", "Focus"),
            ("F3", "Shaula"),
            ("F1", "Trợ giúp"),
            ("F10", "Cài đặt"),
            (
                if state.symbol_mode() == SymbolMode::Ascii {
                    "1-4"
                } else {
                    "1–4"
                },
                "Nhóm",
            ),
            ("Ctrl+C", "Thoát"),
        ],
    }
}

pub(crate) fn keybar_hit(area: Rect, state: &AppState, x: u16, y: u16) -> Option<KeybarAction> {
    let keybar = shell_areas(area, state, state.workspace_open()).keybar;
    if !keybar.contains((x, y).into()) {
        return None;
    }
    let visible_count = if keybar.width < 96 {
        3
    } else if keybar.width < 116 {
        4
    } else {
        6
    };
    let chips = keybar_chips(state);
    let visible = chips.into_iter().take(visible_count).collect::<Vec<_>>();
    let separator = if state.symbol_mode() == SymbolMode::Ascii {
        "  |  "
    } else {
        "  ·  "
    };
    let widths = visible
        .iter()
        .map(|(key, label)| format!("[{key}] {label}").cell_width())
        .collect::<Vec<_>>();
    let total = widths.iter().copied().sum::<u16>()
        + separator
            .cell_width()
            .saturating_mul(widths.len().saturating_sub(1) as u16);
    let centered = state.current_screen() == Screen::Welcome;
    let mut left = keybar.x.saturating_add(if centered {
        keybar.width.saturating_sub(total) / 2
    } else {
        0
    });
    for (index, ((key, _), width)) in visible.iter().zip(widths).enumerate() {
        let right = left.saturating_add(width);
        if x >= left && x < right {
            if state.current_screen() == Screen::Overview && index == 1 {
                return Some(if x.saturating_sub(left) < right.saturating_sub(left) / 2 {
                    KeybarAction::CreateWorkspace
                } else {
                    KeybarAction::OpenWorkspace
                });
            }
            return keybar_action(state.current_screen(), index, key);
        }
        left = right;
        if index + 1 < visible.len() {
            left = left.saturating_add(separator.cell_width());
        }
    }
    None
}

fn keybar_action(screen: Screen, index: usize, key: &str) -> Option<KeybarAction> {
    Some(match screen {
        Screen::Welcome => match index {
            0 => KeybarAction::CreateWorkspace,
            1 => KeybarAction::OpenWorkspace,
            2 => KeybarAction::Help,
            3 => KeybarAction::Continue,
            4 => KeybarAction::Settings,
            5 => KeybarAction::Shutdown,
            _ => return None,
        },
        Screen::WorkspaceForm => match index {
            0 => KeybarAction::FocusNext,
            1 => KeybarAction::Continue,
            2 => KeybarAction::Back,
            3 => KeybarAction::Companion,
            4 => KeybarAction::Help,
            5 => KeybarAction::Shutdown,
            _ => return None,
        },
        Screen::SettingsReportsAndHelp => match index {
            0 => KeybarAction::SettingsNext,
            1 => KeybarAction::SettingsToggle,
            2 => KeybarAction::Back,
            3 => KeybarAction::Companion,
            4 => KeybarAction::Help,
            5 => KeybarAction::Settings,
            _ => return None,
        },
        Screen::VolumesAndChapters => match index {
            0 => KeybarAction::More,
            1 => KeybarAction::Companion,
            2 => KeybarAction::Help,
            3 => KeybarAction::Continue,
            4 => KeybarAction::FocusNext,
            5 => KeybarAction::Shutdown,
            _ => return None,
        },
        Screen::Overview => match index {
            0 => KeybarAction::Import,
            2 => KeybarAction::Companion,
            3 => KeybarAction::Help,
            4 => KeybarAction::Settings,
            5 => KeybarAction::Shutdown,
            _ => return None,
        },
        _ => match key {
            "Tab" => KeybarAction::FocusNext,
            "F3" => KeybarAction::Companion,
            "F1" => KeybarAction::Help,
            "F10" => KeybarAction::Settings,
            "Ctrl+C" => KeybarAction::Shutdown,
            _ => return None,
        },
    })
}

#[allow(clippy::too_many_arguments)] // Overlay rendering receives the complete frame and focus context.
fn render_overlay(
    buffer: &mut Buffer,
    screen: Rect,
    _overlay_area: Rect,
    state: &AppState,
    workspace: Option<&WorkspaceFormSnapshot>,
    tokens: ThemeTokens,
    symbols: SymbolSet,
    no_color: bool,
) {
    match state.overlays().top() {
        Some(OverlayKind::Help) => {
            render_help_overlay(buffer, screen, state, workspace, tokens, symbols, no_color);
        }
        Some(OverlayKind::CommandPalette) => {
            render_palette_overlay(buffer, screen, state, tokens, symbols, no_color);
        }
        Some(OverlayKind::Modal) | None => {}
    }
}

#[cfg(test)]
mod tests {
    use super::{
        KeybarAction, keybar_hit, render_hybrid, render_hybrid_with_color_mode,
        render_hybrid_with_main, render_hybrid_with_main_and_color_mode, shell_areas,
        workspace_form_hit,
    };
    use crate::navigation::Screen;
    use crate::screens::{WorkspaceForm, workspace_form_inner, workspace_form_panel};
    use crate::state::{AppState, ShellFocus};
    use crate::theme::{SymbolMode, ThemeId};
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use ratatui::buffer::Buffer;
    use ratatui::layout::Rect;
    use std::path::{Path, PathBuf};
    use std::sync::Arc;

    struct FailingWorkspaceCommands;

    impl crate::WorkspaceCommands for FailingWorkspaceCommands {
        fn create_workspace(
            &self,
            _path: &Path,
        ) -> Result<
            nt_application::workspace::WorkspaceMetadata,
            nt_application::workspace::WorkspaceError,
        > {
            Err(nt_application::workspace::WorkspaceError::StorageFailure)
        }

        fn open_workspace(
            &self,
            _path: &Path,
        ) -> Result<
            nt_application::workspace::WorkspaceMetadata,
            nt_application::workspace::WorkspaceError,
        > {
            Err(nt_application::workspace::WorkspaceError::NotFound)
        }
    }

    fn text(buffer: &Buffer, area: Rect) -> String {
        (0..area.height)
            .map(|y| {
                (0..area.width)
                    .map(|x| buffer[(x, y)].symbol())
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn tc24_shell_breakpoints_keep_the_order_and_main_content_nonnegative() {
        let mut state = AppState::default();
        state.set_workspace_open(true);
        state.navigate_to(Screen::Overview);
        for (width, height) in [(72, 20), (80, 24), (100, 30), (120, 40), (160, 45)] {
            state.set_terminal_size(width, height);
            let areas = shell_areas(Rect::new(0, 0, width, height), &state, true);
            assert!(areas.header.height == 1);
            assert!(areas.main.right() <= width);
            assert!(areas.main.bottom() <= areas.status.y);
            assert_eq!(
                areas.sidebar.width,
                if width >= 116 {
                    24
                } else if width >= 96 {
                    5
                } else {
                    0
                }
            );
        }
    }

    #[test]
    fn tc24_test_backend_renders_the_shell_at_each_approved_terminal_size() {
        for (width, height) in [(72, 20), (80, 24), (100, 30), (120, 40), (160, 45)] {
            let mut state = AppState::default();
            state.set_workspace_open(true);
            state.navigate_to(Screen::Overview);
            state.set_terminal_size(width, height);
            if width == 160 {
                state.toggle_inspector();
            }
            let area = Rect::new(0, 0, width, height);
            let expected = shell_areas(area, &state, true);
            let mut terminal =
                Terminal::new(TestBackend::new(width, height)).expect("test backend");
            terminal
                .draw(|frame| {
                    let area = frame.area();
                    render_hybrid(frame.buffer_mut(), area, &state, None, &[], None);
                })
                .expect("render shell");
            let rendered = text(terminal.backend().buffer(), area);

            if width < 80 || height < 24 {
                assert!(rendered.contains("quá nhỏ"));
                continue;
            }
            assert!(rendered.contains("Novel Translate"));
            assert!(expected.header.y < expected.topbar.y);
            assert!(expected.topbar.y < expected.companion.y);
            assert!(expected.companion.y < expected.breadcrumb.y);
            assert!(expected.breadcrumb.bottom() <= expected.main.y);
            assert!(expected.main.bottom() <= expected.status.y);
            assert!(expected.status.y < expected.keybar.y);
            if width >= 116 {
                assert_eq!(expected.sidebar.width, 24);
            }
            if width == 160 {
                assert_eq!(expected.inspector.width, 34);
            }
        }
    }

    #[test]
    fn tc24_welcome_hides_workspace_chrome_and_shows_calm_welcome_actions() {
        let state = AppState::default();
        let area = Rect::new(0, 0, 80, 24);
        let areas = shell_areas(area, &state, false);
        assert!(
            areas.topbar.is_empty()
                && areas.sidebar.is_empty()
                && areas.breadcrumb.is_empty()
                && areas.status.is_empty()
        );
        let mut buffer = Buffer::empty(area);
        render_hybrid(&mut buffer, area, &state, None, &[], None);
        let rendered = text(&buffer, area);
        assert!(rendered.contains("Novel Translate"));
        assert!(rendered.contains("Tạo workspace mới"));
        assert!(rendered.contains("Mở workspace"));
    }

    #[test]
    fn tc24_keybar_breakpoints_render_and_hit_only_visible_chips() {
        for (width, height, expected_chips) in [(80, 24, 3), (100, 30, 4), (120, 40, 6)] {
            let mut state = AppState::default();
            state.set_workspace_open(true);
            state.navigate_to(Screen::Overview);
            state.set_terminal_size(width, height);
            let area = Rect::new(0, 0, width, height);
            let keybar = shell_areas(area, &state, true).keybar;
            let mut terminal =
                Terminal::new(TestBackend::new(width, height)).expect("test backend");
            terminal
                .draw(|frame| {
                    render_hybrid(frame.buffer_mut(), area, &state, None, &[], None);
                })
                .expect("render responsive keybar");
            let rendered = text(terminal.backend().buffer(), area);
            let row = rendered
                .lines()
                .nth(usize::from(keybar.y))
                .unwrap_or_default();
            assert_eq!(row.matches('[').count(), expected_chips);

            let can_hit = |action| {
                (keybar.x..keybar.right())
                    .any(|x| keybar_hit(area, &state, x, keybar.y) == Some(action))
            };
            assert!(can_hit(KeybarAction::Import));
            assert_eq!(can_hit(KeybarAction::Help), width >= 96);
            assert_eq!(can_hit(KeybarAction::Settings), width >= 116);
        }

        let mut welcome = AppState::default();
        welcome.set_terminal_size(80, 24);
        let area = Rect::new(0, 0, 80, 24);
        let keybar = shell_areas(area, &welcome, false).keybar;
        let mut terminal = Terminal::new(TestBackend::new(80, 24)).expect("test backend");
        terminal
            .draw(|frame| {
                render_hybrid(frame.buffer_mut(), area, &welcome, None, &[], None);
            })
            .expect("render welcome keybar");
        let row = text(terminal.backend().buffer(), area)
            .lines()
            .nth(usize::from(keybar.y))
            .unwrap_or_default()
            .to_owned();
        assert!(row.contains("[C] Tạo"));
        assert!(row.contains("[O] Mở"));
        assert!(row.contains("[F1] Trợ giúp"));
        assert!(!row.contains("[Enter]"));
    }

    #[test]
    fn tc24_workspace_form_mouse_hitbox_matches_rendered_border_and_padding() {
        let area = Rect::new(0, 0, 120, 40);
        let mut state = AppState::default();
        state.navigate_to(Screen::WorkspaceForm);
        let form = WorkspaceForm::new(None).snapshot();
        let main = shell_areas(area, &state, false).main;
        let panel = workspace_form_panel(main);
        let inner = workspace_form_inner(panel);
        let mut terminal = Terminal::new(TestBackend::new(120, 40)).expect("test backend");
        terminal
            .draw(|frame| {
                render_hybrid(frame.buffer_mut(), area, &state, Some(&form), &[], None);
            })
            .expect("render workspace form");
        let rendered = text(terminal.backend().buffer(), area);
        assert!(
            rendered
                .lines()
                .nth(usize::from(inner.y))
                .unwrap()
                .contains("Tạo workspace")
        );
        assert_eq!(workspace_form_hit(main, inner.x, inner.y), Some((0, 0)));
        assert_eq!(workspace_form_hit(main, panel.x + 1, panel.y + 1), None);
    }

    #[test]
    fn tc24_overview_import_entry_has_a_matching_mouse_hitbox() {
        let area = Rect::new(0, 0, 120, 40);
        let mut state = AppState::default();
        state.set_workspace_open(true);
        state.navigate_to(Screen::Overview);
        state.set_terminal_size(120, 40);
        let main = shell_areas(area, &state, true).main;
        assert!(super::overview_import_hit(
            area,
            &state,
            main.x + 2,
            main.y + 2
        ));
        assert!(!super::overview_import_hit(
            area,
            &state,
            main.x + 40,
            main.y + 2
        ));
    }

    #[test]
    fn tc24_workspace_header_exposes_create_and_open_switcher_hitboxes() {
        let area = Rect::new(0, 0, 120, 40);
        let mut state = AppState::default();
        state.set_workspace_open(true);
        state.navigate_to(Screen::Overview);
        state.set_terminal_size(120, 40);
        let header = shell_areas(area, &state, true).header;
        let create = (header.x..header.right()).find(|x| {
            super::workspace_header_hit(area, &state, *x, header.y)
                == Some(super::WorkspaceHeaderAction::Create)
        });
        let open = (header.x..header.right()).find(|x| {
            super::workspace_header_hit(area, &state, *x, header.y)
                == Some(super::WorkspaceHeaderAction::Open)
        });
        assert!(create.is_some());
        assert!(open.is_some());
    }

    #[test]
    fn tc24_ascii_workspace_form_and_help_replace_ui_glyphs() {
        let form_area = Rect::new(0, 0, 120, 40);
        let mut form_state = AppState::default();
        form_state.set_symbol_mode(SymbolMode::Ascii);
        form_state.navigate_to(Screen::WorkspaceForm);
        let mut form = WorkspaceForm::new(Some(Arc::new(FailingWorkspaceCommands)));
        form.start_open();
        let snapshot = form.snapshot();
        let mut form_terminal = Terminal::new(TestBackend::new(120, 40)).expect("test backend");
        form_terminal
            .draw(|frame| {
                render_hybrid(
                    frame.buffer_mut(),
                    form_area,
                    &form_state,
                    Some(&snapshot),
                    &[],
                    None,
                );
            })
            .expect("render ASCII workspace form");
        let form_text = text(form_terminal.backend().buffer(), form_area);
        assert!(form_text.contains("Chọn workspace..."));
        assert_ascii_decorations(&form_text);

        let help_area = Rect::new(0, 0, 120, 40);
        let mut help_state = AppState::default();
        help_state.set_workspace_open(true);
        help_state.set_symbol_mode(SymbolMode::Ascii);
        help_state.navigate_to(Screen::Help);
        help_state.open_help();
        let mut help_terminal = Terminal::new(TestBackend::new(120, 40)).expect("test backend");
        help_terminal
            .draw(|frame| {
                render_hybrid(frame.buffer_mut(), help_area, &help_state, None, &[], None);
            })
            .expect("render ASCII help overlay");
        let help_text = text(help_terminal.backend().buffer(), help_area);
        assert!(help_text.contains("Trợ giúp |"));
        assert_ascii_decorations(&help_text);
    }

    #[test]
    fn tc23_event_only_companion_hides_after_the_event_is_cleared() {
        let area = Rect::new(0, 0, 120, 40);
        let mut state = AppState::default();
        state.set_workspace_open(true);
        state.navigate_to(Screen::Overview);
        state.set_terminal_size(120, 40);
        state.set_companion_mode(crate::companion::CompanionMode::EventOnly);
        assert!(shell_areas(area, &state, true).companion.is_empty());
        state.trigger_companion(crate::companion::CompanionEvent::Warning);
        assert_eq!(shell_areas(area, &state, true).companion.height, 1);
        state.clear_companion_event();
        assert!(shell_areas(area, &state, true).companion.is_empty());
    }

    fn assert_ascii_decorations(rendered: &str) {
        for glyph in [
            '┌', '─', '│', '└', '┘', '›', '◆', '◇', '·', '…', '↑', '↓', '←', '→',
        ] {
            assert!(
                !rendered.contains(glyph),
                "ASCII mode emitted {glyph:?}: {rendered}"
            );
        }
    }

    #[test]
    fn tc23_test_backend_applies_rgb_dim_and_no_color_dim_behind_the_top_overlay() {
        let mut state = AppState::default();
        state.set_workspace_open(true);
        state.navigate_to(Screen::Overview);
        state.open_help();

        let mut color_terminal = Terminal::new(TestBackend::new(80, 24)).expect("test backend");
        color_terminal
            .draw(|frame| {
                let area = frame.area();
                render_hybrid_with_color_mode(
                    frame.buffer_mut(),
                    area,
                    &state,
                    None,
                    &[],
                    None,
                    false,
                );
            })
            .expect("render RGB overlay");
        let colored = color_terminal.backend().buffer();
        assert_ne!(
            colored[(0, 0)].fg,
            crate::theme::ThemeTokens::for_theme(state.theme()).accent_primary
        );

        let mut no_color_terminal = Terminal::new(TestBackend::new(80, 24)).expect("test backend");
        no_color_terminal
            .draw(|frame| {
                let area = frame.area();
                render_hybrid_with_color_mode(
                    frame.buffer_mut(),
                    area,
                    &state,
                    None,
                    &[],
                    None,
                    true,
                );
            })
            .expect("render monochrome overlay");
        let monochrome = no_color_terminal.backend().buffer();
        assert!(
            monochrome[(0, 0)]
                .modifier
                .contains(ratatui::style::Modifier::DIM)
        );
        assert!(
            !monochrome[(5, 7)]
                .modifier
                .contains(ratatui::style::Modifier::DIM)
        );
    }

    #[test]
    fn tc24_text_only_welcome_has_unicode_and_ascii_symbol_fallbacks() {
        let area = Rect::new(0, 0, 80, 24);
        let unicode = AppState::default();
        let mut terminal = Terminal::new(TestBackend::new(80, 24)).expect("test backend");
        terminal
            .draw(|frame| {
                let area = frame.area();
                render_hybrid(frame.buffer_mut(), area, &unicode, None, &[], None);
            })
            .expect("render Unicode fallback");
        let unicode_text = text(terminal.backend().buffer(), area);
        assert!(unicode_text.contains("✦"));

        let mut ascii = AppState::default();
        ascii.set_symbol_mode(SymbolMode::Ascii);
        let mut terminal = Terminal::new(TestBackend::new(80, 24)).expect("test backend");
        terminal
            .draw(|frame| {
                let area = frame.area();
                render_hybrid(frame.buffer_mut(), area, &ascii, None, &[], None);
            })
            .expect("render ASCII fallback");
        let ascii_text = text(terminal.backend().buffer(), area);
        assert!(ascii_text.contains('*'));
        assert!(!ascii_text.contains("✦"));
    }

    #[test]
    fn tc24_focus_mode_and_inspector_are_responsive() {
        let mut state = AppState::default();
        state.set_workspace_open(true);
        state.navigate_to(Screen::Reviewer);
        state.toggle_inspector();
        let area = Rect::new(0, 0, 160, 45);
        let wide = shell_areas(area, &state, true);
        assert_eq!(wide.inspector.width, 34);
        state.toggle_focus_mode();
        let focus = shell_areas(area, &state, true);
        assert!(
            focus.sidebar.is_empty() && focus.inspector.is_empty() && focus.companion.is_empty()
        );
        assert_eq!(state.shell_focus(), ShellFocus::Main);
    }

    #[test]
    fn tc24_future_screens_remain_truthful_without_translation_or_review_data() {
        let mut state = AppState::default();
        state.set_workspace_open(true);
        for screen in [
            Screen::JapaneseVietnameseEditor,
            Screen::Reviewer,
            Screen::Export,
        ] {
            state.navigate_to(screen);
            let area = Rect::new(0, 0, 120, 40);
            let mut buffer = Buffer::empty(area);
            render_hybrid(&mut buffer, area, &state, None, &[], None);
            let rendered = text(&buffer, area);
            assert!(rendered.contains("Đang phát triển"));
            assert!(!rendered.contains("87%"));
        }

        state.navigate_to(Screen::ImagesAndExport);
        let area = Rect::new(0, 0, 120, 40);
        let mut buffer = Buffer::empty(area);
        render_hybrid(&mut buffer, area, &state, None, &[], None);
        let rendered = text(&buffer, area);
        assert!(rendered.contains("Đang phát triển"));
        assert!(rendered.contains("Phase 07"));
        assert!(rendered.contains("images/edit/"));

        state.navigate_to(Screen::SettingsReportsAndHelp);
        let mut buffer = Buffer::empty(area);
        render_hybrid(&mut buffer, area, &state, None, &[], None);
        let rendered = text(&buffer, area);
        assert!(rendered.contains("AI Provider & Budget"));
        assert!(rendered.contains("Đang phát triển · Phase 05"));
    }

    #[test]
    fn tc23_companion_modes_change_only_the_non_focus_shell_row() {
        let mut state = AppState::default();
        state.set_workspace_open(true);
        state.navigate_to(Screen::Overview);
        state.set_terminal_size(160, 45);
        let area = Rect::new(0, 0, 160, 45);
        for (mode, expected_rows) in [
            (crate::companion::CompanionMode::Compact, 1),
            (crate::companion::CompanionMode::Expanded, 3),
            (crate::companion::CompanionMode::EventOnly, 1),
            (crate::companion::CompanionMode::Hidden, 0),
        ] {
            state.set_companion_mode(mode);
            state.trigger_companion(crate::companion::CompanionEvent::Warning);
            let areas = shell_areas(area, &state, true);
            assert_eq!(areas.companion.height, expected_rows, "mode={mode:?}");
            assert_eq!(areas.main.x, areas.sidebar.right());
            assert!(
                !areas
                    .companion
                    .contains((areas.main.x, areas.main.y).into())
            );
        }
    }

    fn find_text_in_buffer(buffer: &Buffer, area: Rect, needle: &str) -> Option<(u16, u16)> {
        for y in area.y..area.bottom() {
            let mut row = String::new();
            let mut col_starts = Vec::new();
            for x in area.x..area.right() {
                col_starts.push((row.len(), x));
                row.push_str(buffer[(x, y)].symbol());
            }
            if let Some(byte_idx) = row.find(needle) {
                let col = col_starts
                    .iter()
                    .rev()
                    .find(|(byte, _)| *byte <= byte_idx)
                    .map(|(_, column)| *column)?;
                return Some((col, y));
            }
        }
        None
    }

    #[test]
    fn tc24_b04_workspace_form_rendered_cancel_button_clicks_when_path_is_focused() {
        use crate::input::EventLayer;
        use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};

        let area = Rect::new(0, 0, 80, 24);
        let mut state = AppState::default();
        state.set_terminal_size(80, 24);
        state.navigate_to(Screen::WorkspaceForm);
        let main = shell_areas(area, &state, false).main;

        for mode in [SymbolMode::Unicode, SymbolMode::Ascii] {
            state.set_symbol_mode(mode);
            let mut form = WorkspaceForm::new(Some(Arc::new(FailingWorkspaceCommands)));
            form.start_open();
            assert!(
                form.handle_event(&Event::Key(
                    KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE,)
                ))
            );
            assert!(form.text_input_focused());

            let snapshot = form.snapshot();
            let mut terminal = Terminal::new(TestBackend::new(80, 24)).expect("test backend");
            terminal
                .draw(|frame| {
                    render_hybrid(frame.buffer_mut(), area, &state, Some(&snapshot), &[], None);
                })
                .expect("render workspace form");

            let (cancel_x, cancel_y) =
                find_text_in_buffer(terminal.backend().buffer(), area, "[Hủy]")
                    .expect("rendered [Hủy] button");
            let (row, col) =
                workspace_form_hit(main, cancel_x, cancel_y).expect("[Hủy] sits inside form");
            assert!(
                form.click_with_symbols(row, col, mode),
                "mode={mode:?} rendered ({cancel_x},{cancel_y}) -> ({row},{col}) must dismiss form"
            );
            assert!(!form.is_active_form());
        }
    }

    #[test]
    fn tc24_b11_ascii_mode_emits_no_unicode_ui_glyphs_across_all_screens_and_states() {
        use crate::import_commands::{
            BookCatalog, BookChange, BookEdit, BookError, BookPosition, BookSummary, BookView,
            BookWorkspace, VolumeCommands,
        };
        use crate::screens::ImportScreen;
        use nt_application::volume_import::{GenerationId, SeriesId, VolumeId};
        use std::sync::{Mutex, mpsc};

        struct AsciiVolumes;
        impl VolumeCommands for AsciiVolumes {
            fn has_book_browser(&self) -> bool {
                true
            }
            fn choose_epub(&self) -> Result<Option<PathBuf>, BookError> {
                Ok(None)
            }
            fn import_epub(&self, _: &BookWorkspace, _: &Path) -> Result<BookChange, BookError> {
                Err(BookError::InvalidEdit)
            }
            fn catalog(&self, ws: &BookWorkspace) -> Result<BookCatalog, BookError> {
                Ok(BookCatalog {
                    generation: ws.generation.clone(),
                    volumes: vec![BookSummary {
                        id: VolumeId::parse("00000000000000000000000000000001").unwrap(),
                        title: "Tap 1".into(),
                    }],
                })
            }
            fn outline(
                &self,
                ws: &BookWorkspace,
                vol: &VolumeId,
            ) -> Result<Arc<crate::book_reading::BookOutline>, BookError> {
                use crate::book_reading::{
                    BookEntry, BookEntryId, BookEntryKind, BookEvidenceStatus, BookImage,
                    BookImageId, BookImageUses, BookOutline, BookReadContext,
                };
                let ctx = BookReadContext {
                    workspace: ws.clone(),
                    volume: vol.clone(),
                    version: crate::import_commands::BookVersion {
                        epub_sha256: [1; 32],
                        parser_version: "p".into(),
                        mapping_version: [2; 32],
                    },
                };
                Ok(Arc::new(BookOutline {
                    context: Some(ctx),
                    entries: vec![BookEntry {
                        id: BookEntryId(0),
                        parent: None,
                        mapping_row: 0,
                        chapter: Some(1),
                        title: "Chuong 1".into(),
                        kind: BookEntryKind::Chapter,
                        role_status: BookEvidenceStatus::Confirmed,
                        boundary_status: BookEvidenceStatus::Confirmed,
                        evidence: String::new(),
                        source: None,
                        image_uses: BookImageUses::default(),
                        unit_count: 10,
                    }],
                    images: vec![BookImage {
                        id: BookImageId(0),
                        name: "cover.png".into(),
                        canonical_path: "images/cover.png".into(),
                        object_sha256: Some([3; 32]),
                        byte_len: Some(128),
                        source_relative_path: Some("images/cover.png".into()),
                        uses: vec![],
                        unassigned_reason: None,
                    }],
                    occurrences: vec![],
                    main_chapters: 1,
                    provisional_chapters: 0,
                    issue_records: 0,
                    issue_counts: vec![],
                }))
            }
            fn terminal_image_catalog(
                &self,
                ctx: &crate::book_reading::BookReadContext,
            ) -> Result<Option<Arc<crate::image_viewer::ImageCatalog>>, BookError> {
                Ok(Some(Arc::new(crate::image_viewer::ImageCatalog {
                    context: ctx.clone(),
                    cover: Some(crate::image_viewer::CatalogImageKey(0)),
                    entries: vec![crate::image_viewer::ImageResource {
                        key: crate::image_viewer::CatalogImageKey(0),
                        image: Some(crate::book_reading::BookImageId(0)),
                        name: "cover.png".into(),
                        canonical_path: Some("images/cover.png".into()),
                        occurrences: vec![],
                        media_type: Some("image/png".into()),
                        byte_len: Some(128),
                        object_sha256: Some([3; 32]),
                        unavailable: None,
                    }],
                })))
            }
            fn view(
                &self,
                _: &BookWorkspace,
                _: &VolumeId,
                _: BookPosition,
            ) -> Result<BookView, BookError> {
                Err(BookError::NotSaved)
            }
            fn preview(
                &self,
                _: &BookWorkspace,
                _: &VolumeId,
                _: &BookEdit,
            ) -> Result<String, BookError> {
                Err(BookError::InvalidEdit)
            }
            fn save(
                &self,
                _: &BookWorkspace,
                _: &VolumeId,
                _: &BookEdit,
            ) -> Result<BookChange, BookError> {
                Err(BookError::InvalidEdit)
            }
        }

        struct PendingWorkspaceCommands(Mutex<Option<mpsc::Receiver<()>>>);
        impl crate::WorkspaceCommands for PendingWorkspaceCommands {
            fn create_workspace(
                &self,
                _path: &Path,
            ) -> Result<
                nt_application::workspace::WorkspaceMetadata,
                nt_application::workspace::WorkspaceError,
            > {
                Err(nt_application::workspace::WorkspaceError::StorageFailure)
            }
            fn open_workspace(
                &self,
                _path: &Path,
            ) -> Result<
                nt_application::workspace::WorkspaceMetadata,
                nt_application::workspace::WorkspaceError,
            > {
                if let Some(rx) = self.0.lock().unwrap().take() {
                    let _ = rx.recv_timeout(std::time::Duration::from_secs(2));
                }
                Err(nt_application::workspace::WorkspaceError::NotFound)
            }
        }

        let forbidden = [
            '┌', '┐', '─', '│', '└', '┘', '›', '◆', '◇', '·', '…', '↑', '↓', '←', '→', '＋', '–',
            '✦', '✓', 'ℹ', '▸', '×',
        ];
        let assert_no_unicode_ui = |label: &str, rendered: &str| {
            let found: Vec<char> = forbidden
                .iter()
                .copied()
                .filter(|glyph| rendered.contains(*glyph))
                .collect();
            assert!(
                found.is_empty(),
                "ASCII mode emitted {found:?} on {label}:\n{rendered}"
            );
        };

        let area = Rect::new(0, 0, 120, 40);
        let mut state = AppState::default();
        state.set_symbol_mode(SymbolMode::Ascii);
        state.set_terminal_size(120, 40);
        let mut buf = Buffer::empty(area);
        render_hybrid(&mut buf, area, &state, None, &[], None);
        assert_no_unicode_ui("Welcome", &text(&buf, area));

        state.set_workspace_open(true);
        for screen in Screen::ALL {
            state.navigate_to(screen);
            let mut buf = Buffer::empty(area);
            render_hybrid(&mut buf, area, &state, None, &[], None);
            assert_no_unicode_ui(&format!("{screen:?}"), &text(&buf, area));
        }

        let mut imports = ImportScreen::new(Some(Arc::new(AsciiVolumes)));
        imports.open_workspace(
            1,
            BookWorkspace {
                path: PathBuf::from("ws"),
                series: SeriesId::parse("00000000000000000000000000000001").unwrap(),
                generation: GenerationId::parse("g0").unwrap(),
            },
        );
        imports.set_screen(Screen::Overview);
        let body_loading = imports.body_with_symbols(true, SymbolMode::Ascii);
        state.navigate_to(Screen::Overview);
        let mut buf = Buffer::empty(area);
        render_hybrid(&mut buf, area, &state, None, &[], Some(&body_loading));
        assert_no_unicode_ui("Overview loading", &text(&buf, area));

        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        let mut ready_polls = 0usize;
        while std::time::Instant::now() < deadline {
            if imports.poll().0 {
                ready_polls += 1;
                if ready_polls >= 2 {
                    break;
                }
            }
            std::thread::yield_now();
        }
        assert!(
            ready_polls >= 2,
            "Catalog and Outline+ImageCatalog must finish cleanly"
        );
        let body_loaded = imports.body_with_symbols(true, SymbolMode::Ascii);
        let mut buf = Buffer::empty(area);
        render_hybrid(&mut buf, area, &state, None, &[], Some(&body_loaded));
        assert_no_unicode_ui("Overview loaded", &text(&buf, area));

        let (tx, rx) = mpsc::channel();
        let mut pending_form = WorkspaceForm::new(Some(Arc::new(PendingWorkspaceCommands(
            Mutex::new(Some(rx)),
        ))));
        pending_form.open_recent(Path::new("D:/pending-ws"));
        let pending_snapshot = pending_form.snapshot();
        state.navigate_to(Screen::WorkspaceForm);
        let mut buf = Buffer::empty(area);
        render_hybrid(&mut buf, area, &state, Some(&pending_snapshot), &[], None);
        assert_no_unicode_ui("WorkspaceForm Pending", &text(&buf, area));
        let _ = tx.send(());

        state.open_help();
        let mut buf = Buffer::empty(area);
        render_hybrid(&mut buf, area, &state, None, &[], None);
        assert_no_unicode_ui("Help overlay", &text(&buf, area));

        let small_area = Rect::new(0, 0, 72, 20);
        let mut small_buf = Buffer::empty(small_area);
        render_hybrid(&mut small_buf, small_area, &state, None, &[], None);
        assert_no_unicode_ui("Undersized 72x20", &text(&small_buf, small_area));

        // Shell-hosted Volume Hero, Import EPUB, and Quiet Image Viewer in ASCII mode.
        state.close_help();
        state.set_terminal_size(120, 40);
        state.navigate_to(Screen::Overview);
        imports.set_screen(Screen::Overview);
        imports.set_shell_context(true, true);
        let shell_full = shell_areas(area, &state, true);
        state.set_volume_hero_root(imports.is_hero_root());
        let hero_frame = imports
            .shell_browser_frame(shell_full.main)
            .expect("Overview Hero must be active once catalog loaded");
        let mut hero_buf = Buffer::empty(area);
        render_hybrid_with_main(
            &mut hero_buf,
            area,
            &state,
            None,
            &[],
            |buf, main_area, tokens, symbols, no_color| {
                hero_frame.render_in_shell(buf, main_area, &state, tokens, symbols, no_color, true);
            },
        );
        let hero_text = text(&hero_buf, area);
        assert!(hero_text.contains("Đang phát triển (Phase 03-04)"));
        assert_no_unicode_ui("Volume Hero populated", &hero_text);

        state.set_volume_hero_root(false);
        state.navigate_to(Screen::ImportEpub);
        imports.set_screen(Screen::ImportEpub);
        let mut import_buf = Buffer::empty(area);
        render_hybrid_with_main(
            &mut import_buf,
            area,
            &state,
            None,
            &[],
            |buf, main_area, tokens, symbols, no_color| {
                imports.render_import_epub_in_shell(buf, main_area, tokens, symbols, no_color);
            },
        );
        assert_no_unicode_ui("Import EPUB v0.4", &text(&import_buf, area));

        state.navigate_to(Screen::ImagesAndExport);
        imports.set_screen(Screen::ImagesAndExport);
        imports.set_shell_context(true, false);
        assert!(imports.viewer_active());
        state.set_image_viewer_active(imports.viewer_active());
        let shell_viewer = shell_areas(area, &state, true);
        let viewer_frame = imports
            .shell_browser_frame(shell_viewer.main)
            .expect("Quiet Image Viewer must be active on ImagesAndExport");
        let mut viewer_buf = Buffer::empty(area);
        render_hybrid_with_main(
            &mut viewer_buf,
            area,
            &state,
            None,
            &[],
            |buf, main_area, tokens, symbols, no_color| {
                viewer_frame
                    .render_in_shell(buf, main_area, &state, tokens, symbols, no_color, false);
            },
        );
        let viewer_text = text(&viewer_buf, area);
        assert!(
            viewer_text.contains("Sân khấu ảnh nguyên tác"),
            "Viewer stage must actually render in tc24_b11:\n{viewer_text}"
        );
        assert_no_unicode_ui("Quiet Image Viewer", &viewer_text);
    }

    #[test]
    fn tc25_five_breakpoints_three_themes_no_color_and_focus_mode() {
        let mut state = AppState::default();
        state.set_workspace_open(true);
        state.navigate_to(Screen::Overview);

        for (w, h, expect_supported, expect_sidebar) in [
            (72, 20, false, false),
            (80, 24, true, false),
            (100, 30, true, true),
            (120, 40, true, true),
            (160, 45, true, true),
        ] {
            state.set_terminal_size(w, h);
            let area = Rect::new(0, 0, w, h);
            let shell = shell_areas(area, &state, true);
            assert_eq!(state.terminal_size_supported(), expect_supported, "{w}x{h}");
            assert_eq!(shell.sidebar.width > 0, expect_sidebar, "{w}x{h}");

            for theme in ThemeId::ALL {
                state.set_theme(theme);
                let mut buf = Buffer::empty(area);
                render_hybrid_with_main_and_color_mode(
                    &mut buf,
                    area,
                    &state,
                    None,
                    &[],
                    false,
                    |b, main_area, tokens, symbols, no_color| {
                        let line = if symbols.ascii {
                            "Hero ASCII"
                        } else {
                            "Hero Unicode"
                        };
                        b.set_string(
                            main_area.x,
                            main_area.y,
                            line,
                            ratatui::style::Style::default().fg(tokens.accent_primary),
                        );
                        let _ = no_color;
                    },
                );
                let out = text(&buf, area);
                if expect_supported {
                    assert!(out.contains("Hero Unicode"), "{theme:?} {w}x{h}:\n{out}");
                } else {
                    assert!(out.contains("quá nhỏ"), "{w}x{h}:\n{out}");
                }
            }

            // NO_COLOR resets all colors cleanly.
            let mut no_color_buf = Buffer::empty(area);
            render_hybrid_with_main_and_color_mode(
                &mut no_color_buf,
                area,
                &state,
                None,
                &[],
                true,
                |_, _, _, _, _| {},
            );
            for cell in &no_color_buf.content {
                assert_eq!(cell.fg, ratatui::style::Color::Reset, "{w}x{h} fg");
                assert_eq!(cell.bg, ratatui::style::Color::Reset, "{w}x{h} bg");
            }
        }

        // F11 Focus Mode hides Companion, Sidebar, and Inspector while preserving main_area and shell chrome.
        state.set_terminal_size(120, 40);
        state.toggle_focus_mode();
        assert!(state.focus_mode());
        let focus_shell = shell_areas(Rect::new(0, 0, 120, 40), &state, true);
        assert_eq!(focus_shell.header.height, 1);
        assert_eq!(focus_shell.topbar.height, 1);
        assert_eq!(focus_shell.companion.height, 0);
        assert_eq!(focus_shell.sidebar.width, 0);
        assert_eq!(focus_shell.inspector.width, 0);
        assert!(focus_shell.main.height >= 35);
    }

    #[test]
    fn tc27_palette_settings_reports_and_help_render_and_hit_test_cleanly() {
        let store = crate::diagnostics::DiagnosticStore::default();
        store.record(
            crate::diagnostics::DiagnosticSeverity::Info,
            crate::diagnostics::DiagnosticComponent::Application,
            crate::diagnostics::DiagnosticEvent::ArgumentsInvalid,
        );
        store.record(
            crate::diagnostics::DiagnosticSeverity::Warn,
            crate::diagnostics::DiagnosticComponent::Tui,
            crate::diagnostics::DiagnosticEvent::ConfigurationFailed,
        );
        let snapshot = store.snapshot();
        let stats = crate::rendering::WorkspaceReportStats {
            volumes: 2,
            active_volume: Some("Tập 01".to_owned()),
            chapters: 12,
            images: 5,
            issues: 1,
        };
        let reports = crate::rendering::ReportContext {
            diagnostics: Some(&snapshot),
            stats: Some(&stats),
        };

        let area = Rect::new(0, 0, 120, 40);
        let mut state = AppState::default();
        state.set_workspace_open(true);
        state.navigate_to(Screen::Diagnostics);
        let mut diag_buf = Buffer::empty(area);
        crate::rendering::render_hybrid_with_reports(
            &mut diag_buf,
            area,
            &state,
            None,
            &[],
            None,
            reports,
        );
        let diag_out = text(&diag_buf, area);
        assert!(diag_out.contains("Tập: 2"));
        assert!(diag_out.contains("Tập 01"));
        assert!(diag_out.contains("Ảnh nguồn: 5"));
        assert!(diag_out.contains("Đang phát triển (Phase 03-04"));
        assert!(diag_out.contains("tui.config_failed"));
        assert!(diag_out.contains("▲ 1 (Ctrl+D)"));

        // Verify filter hit-testing on Diagnostics.
        let main = shell_areas(area, &state, true).main;
        let (warn_x, warn_y) = find_text_in_buffer(&diag_buf, area, "WARN").expect("WARN chip");
        assert_eq!(
            crate::rendering::reports_hit(main, &state, warn_x, warn_y),
            Some(crate::rendering::ReportsHit::Filter(
                crate::diagnostics::DiagnosticFilter::Warn
            ))
        );

        // Verify Command Palette backdrop dim + ASCII compliance + backdrop absorption.
        state.set_symbol_mode(SymbolMode::Ascii);
        state.open_command_palette();
        state.push_palette_char('h');
        let mut palette_buf = Buffer::empty(area);
        super::render_hybrid_with_reports_and_color_mode(
            &mut palette_buf,
            area,
            &state,
            None,
            &[],
            None,
            reports,
            false,
        );
        let palette_out = text(&palette_buf, area);
        assert!(palette_out.contains("* COMMAND PALETTE"));
        assert_ascii_decorations(&palette_out);
        assert_eq!(
            crate::rendering::palette_hit(area, &state, 0, 0),
            crate::rendering::PaletteHit::Backdrop
        );
        state.close_command_palette();

        // Verify Help overlay displays both F2 Thao tác khác and F3 Companion accurately.
        state.set_symbol_mode(SymbolMode::Unicode);
        state.open_help();
        let mut help_buf = Buffer::empty(area);
        render_hybrid(&mut help_buf, area, &state, None, &[], None);
        let help_out = text(&help_buf, area);
        assert!(help_out.contains("F2"));
        assert!(help_out.contains("Thao tác khác"));
        assert!(help_out.contains("F3 / Alt+C"));
        assert!(help_out.contains("Shaula Companion"));
        assert_eq!(
            crate::rendering::help_overlay_hit(area, &state, 0, 0),
            crate::rendering::HelpHit::Backdrop
        );
    }

    #[test]
    fn tc28_five_breakpoints_preserve_palette_settings_reports_and_help_state() {
        let mut state = AppState::default();
        state.set_workspace_open(true);
        state.navigate_to(Screen::SettingsReportsAndHelp);
        state.select_settings_option(0, 1); // Sakura Dream
        state.open_command_palette();
        state.push_palette_char('t');

        for (w, h) in [(72, 20), (80, 24), (100, 30), (120, 40), (160, 45)] {
            state.set_terminal_size(w, h);
            let area = Rect::new(0, 0, w, h);
            let mut buf = Buffer::empty(area);
            render_hybrid(&mut buf, area, &state, None, &[], None);
            let rendered = text(&buf, area);
            if w < 80 {
                assert!(rendered.contains("quá nhỏ"), "{w}x{h}");
            } else {
                assert!(rendered.contains("COMMAND PALETTE"), "{w}x{h}:\n{rendered}");
            }
        }
        assert_eq!(state.theme(), ThemeId::SakuraDream);
        assert_eq!(state.palette_query(), "t");
        assert!(state.command_palette_open());
    }

    #[test]
    fn cp15_b01_overlay_close_buttons_hit_exact_rendered_text_across_sizes() {
        for (w, h) in [(80, 24), (100, 30), (120, 40), (160, 45)] {
            for mode in [SymbolMode::Unicode, SymbolMode::Ascii] {
                let area = Rect::new(0, 0, w, h);
                let mut state = AppState::default();
                state.set_terminal_size(w, h);
                state.set_workspace_open(true);
                state.set_symbol_mode(mode);

                // Command Palette close button
                state.open_command_palette();
                let mut pbuf = Buffer::empty(area);
                render_hybrid(&mut pbuf, area, &state, None, &[], None);
                let palette_label = if mode == SymbolMode::Unicode {
                    "[Esc Đóng]"
                } else {
                    "[Esc Dong]"
                };
                let (px, py) = find_text_in_buffer(&pbuf, area, palette_label)
                    .unwrap_or_else(|| panic!("missing {palette_label} at {w}x{h}"));
                assert_eq!(
                    crate::rendering::palette_hit(area, &state, px, py),
                    crate::rendering::PaletteHit::Close,
                    "Palette close start col missed at {w}x{h} {mode:?}"
                );
                assert_eq!(
                    crate::rendering::palette_hit(area, &state, px + 4, py),
                    crate::rendering::PaletteHit::Close,
                    "Palette close mid col missed at {w}x{h} {mode:?}"
                );
                state.close_command_palette();

                // Help Overlay close button
                state.open_help();
                let mut hbuf = Buffer::empty(area);
                render_hybrid(&mut hbuf, area, &state, None, &[], None);
                let help_label = if mode == SymbolMode::Unicode {
                    "Esc đóng trợ giúp"
                } else {
                    "Esc dong tro giup"
                };
                let (hx, hy) = find_text_in_buffer(&hbuf, area, help_label)
                    .unwrap_or_else(|| panic!("missing {help_label} at {w}x{h}"));
                assert_eq!(
                    crate::rendering::help_overlay_hit(area, &state, hx, hy),
                    crate::rendering::HelpHit::Close,
                    "Help close start col missed at {w}x{h} {mode:?}"
                );
                assert_eq!(
                    crate::rendering::help_overlay_hit(area, &state, hx + 6, hy),
                    crate::rendering::HelpHit::Close,
                    "Help close mid col missed at {w}x{h} {mode:?}"
                );
            }
        }
    }

    #[test]
    fn cp15_b02_settings_hit_test_matches_rendered_rows_at_80x24_and_140x40_ascii() {
        for (w, h, inspector) in [(80, 24, false), (140, 40, true)] {
            let area = Rect::new(0, 0, w, h);
            let mut state = AppState::default();
            state.set_workspace_open(true);
            state.set_terminal_size(w, h);
            if inspector {
                state.toggle_inspector();
            }
            state.navigate_to(Screen::SettingsReportsAndHelp);
            state.set_symbol_mode(SymbolMode::Ascii);

            // Tab 0 ASCII toggle [Chuyen]
            let main = shell_areas(area, &state, true).main;
            let mut buf0 = Buffer::empty(area);
            render_hybrid(&mut buf0, area, &state, None, &[], None);
            let (cx, cy) = find_text_in_buffer(&buf0, main, "[Chuyen]")
                .unwrap_or_else(|| panic!("missing [Chuyen] at {w}x{h}"));
            assert_eq!(
                crate::rendering::settings_hit(main, &state, cx, cy),
                Some(crate::rendering::SettingsHit::Option(0, 3)),
                "ASCII toggle hit missed at {w}x{h}"
            );

            // Tab 1 all 4 Shaula Companion modes
            state.select_settings_category(1);
            let mut buf1 = Buffer::empty(area);
            render_hybrid(&mut buf1, area, &state, None, &[], None);
            for (expected_opt, needle) in [
                (0u8, "Expanded"),
                (1u8, "Compact"),
                (2u8, "Event-only"),
                (3u8, "Hidden"),
            ] {
                let (ox, oy) = find_text_in_buffer(&buf1, main, needle)
                    .unwrap_or_else(|| panic!("missing {needle} at {w}x{h}"));
                assert_eq!(
                    crate::rendering::settings_hit(main, &state, ox, oy),
                    Some(crate::rendering::SettingsHit::Option(1, expected_opt)),
                    "Companion option {needle} hit missed at {w}x{h}"
                );
            }
        }
    }

    #[test]
    fn cp15_b04_no_color_distinguishes_focused_from_checked_in_settings_and_reports() {
        let area = Rect::new(0, 0, 120, 40);
        let mut state = AppState::default();
        state.set_workspace_open(true);
        state.set_terminal_size(120, 40);
        state.navigate_to(Screen::SettingsReportsAndHelp);
        // Active theme = Starlight (option 0 checked), focus options column on Sakura (option 1 focused).
        state.enter_settings_pane(true);
        state.change_settings_selection(true);
        assert_eq!(state.settings_selection(), 1);

        let mut sbuf = Buffer::empty(area);
        super::render_hybrid_with_reports_and_color_mode(
            &mut sbuf,
            area,
            &state,
            None,
            &[],
            None,
            crate::rendering::ReportContext::default(),
            true,
        );
        let (ax, ay) = find_text_in_buffer(&sbuf, area, "Theme A").expect("Theme A row");
        let (bx, by) = find_text_in_buffer(&sbuf, area, "Theme B").expect("Theme B row");
        assert!(
            !sbuf[(ax, ay)]
                .modifier
                .contains(ratatui::style::Modifier::REVERSED),
            "Checked but unfocused option must not use REVERSED under NO_COLOR"
        );
        assert!(
            sbuf[(bx, by)]
                .modifier
                .contains(ratatui::style::Modifier::REVERSED),
            "Focused option must use REVERSED under NO_COLOR"
        );

        // Reports active filter chip under NO_COLOR uses REVERSED while inactive does not.
        state.navigate_to(Screen::Diagnostics);
        state.set_diagnostics_filter(crate::diagnostics::DiagnosticFilter::Warn);
        let mut rbuf = Buffer::empty(area);
        super::render_hybrid_with_reports_and_color_mode(
            &mut rbuf,
            area,
            &state,
            None,
            &[],
            None,
            crate::rendering::ReportContext::default(),
            true,
        );
        let (wx, wy) = find_text_in_buffer(&rbuf, area, "WARN").expect("WARN chip");
        let (ex, ey) = find_text_in_buffer(&rbuf, area, "ERROR").expect("ERROR chip");
        assert!(
            rbuf[(wx, wy)]
                .modifier
                .contains(ratatui::style::Modifier::REVERSED)
        );
        assert!(
            !rbuf[(ex, ey)]
                .modifier
                .contains(ratatui::style::Modifier::REVERSED)
        );
    }
}
