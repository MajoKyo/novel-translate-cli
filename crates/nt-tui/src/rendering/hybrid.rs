use std::path::PathBuf;

use nt_application::volume_import::VolumeId;
use ratatui::buffer::{Buffer, CellWidth};
use ratatui::layout::{Alignment, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Paragraph, Widget, Wrap};

use crate::companion::CompanionMode;
use crate::navigation::{Screen, TopbarGroup};
use crate::overlay::OverlayKind;
use crate::rendering::v04_panels::{
    ReportContext, SidebarCatalog, main_padded_area, render_help_overlay, render_help_screen,
    render_palette_overlay, render_reports_v04, render_settings_v04, render_status_v04,
};
use crate::screens::{
    WorkspaceFormSnapshot, coming_soon_info, empty_state, render_welcome_with_size,
    render_workspace_form, welcome_layout_with,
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
    Recent,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum WorkspaceHeaderAction {
    TerminalSize,
    OpenSwitcher,
    OpenSettings,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum SidebarAction {
    ToggleCollapse,
    Navigate(Screen),
    ManageWorkspace,
    SelectVolume(VolumeId),
    ToggleVolumeExpand(VolumeId),
    SelectChapter(VolumeId, usize),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum KeybarAction {
    BrowserKey(crossterm::event::KeyCode),
    CreateWorkspace,
    OpenWorkspace,
    Help,
    Continue,
    Companion,
    Settings,
    More,
    Palette,
    ToggleSidebar,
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
    let companion_mode = state.effective_companion_mode();
    if welcome {
        let keybar = Rect::new(
            area.x,
            area.bottom().saturating_sub(1),
            area.width,
            u16::from(area.height > 1),
        );
        let companion_visible = !state.focus_mode()
            && companion_is_visible(companion_mode, state.companion().event_pending())
            && keybar.y.saturating_sub(y) > companion_mode.rows().saturating_add(12);
        let companion = if companion_visible {
            take_row(area, &mut y, companion_mode.rows())
        } else {
            Rect::default()
        };
        let main = Rect::new(area.x, y, area.width, keybar.y.saturating_sub(y));
        return ShellAreas {
            header,
            companion,
            main,
            keybar,
            overlay: area,
            ..ShellAreas::default()
        };
    }
    if workspace_form {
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
    } else {
        state.sidebar_width(area.width)
    };
    let inspector_width = if chrome && !state.focus_mode() && state.inspector_visible(area.width) {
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
pub(crate) fn render_hybrid_with_reports_and_color_mode(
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
        if !areas.companion.is_empty() {
            render_companion(buffer, areas.companion, state, tokens, symbols, no_color);
        }
        render_welcome_with_size(
            buffer,
            areas.main,
            recent,
            symbols,
            tokens,
            no_color,
            state
                .welcome_choice
                .or_else(|| state.workspace_open().then_some(0)),
            workspace.and_then(WorkspaceFormSnapshot::first_label),
            state.image_size(),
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

    render_topbar(
        buffer,
        areas.topbar,
        area.width,
        state,
        tokens,
        symbols,
        no_color,
    );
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
        render_sidebar(
            buffer,
            areas.sidebar,
            state,
            reports,
            tokens,
            symbols,
            no_color,
        );
    }
    render_center(buffer, areas.main, tokens, symbols, no_color);
    if !areas.inspector.is_empty() {
        render_inspector(buffer, areas.inspector, state, reports, tokens, no_color);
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

fn header_inner_area(header: Rect) -> Rect {
    let pad = if header.width >= 12 { 2 } else { 0 };
    Rect::new(
        header.x.saturating_add(pad),
        header.y,
        header.width.saturating_sub(pad.saturating_mul(2)),
        header.height,
    )
}

fn size_button(inner: Rect, welcome: bool) -> Rect {
    let end = inner.right().saturating_sub(if welcome {
        0
    } else {
        ("Cài đặt".cell_width() + 2).min(inner.width)
    });
    let width = 15_u16.min(end.saturating_sub(inner.x));
    Rect::new(end.saturating_sub(width), inner.y, width, 1)
}
fn header_action_rects(
    area: Rect,
    state: &AppState,
    workspace: Option<&WorkspaceFormSnapshot>,
) -> (Option<Rect>, Option<Rect>) {
    let shell = shell_areas(area, state, state.workspace_open());
    let inner = header_inner_area(shell.header);
    if inner.is_empty() || state.current_screen() == Screen::Welcome {
        return (None, None);
    }
    let symbols = SymbolSet::for_mode(state.symbol_mode());
    let version = (area.width >= 96).then_some(concat!("v", env!("CARGO_PKG_VERSION")));
    let mut left_x = inner.x;
    left_x = left_x.saturating_add(format!("{} Novel Translate", symbols.star).cell_width());
    if let Some(ver) = version {
        left_x = left_x.saturating_add(format!("  {ver}").cell_width());
    }
    let bar = if symbols.ascii { "|" } else { "│" };
    left_x = left_x.saturating_add(format!("  {bar}  ").cell_width());
    let ws_name = workspace
        .and_then(WorkspaceFormSnapshot::workspace_label)
        .unwrap_or("[Chưa mở workspace]");
    let settings_label = "Cài đặt";
    let settings_w = settings_label.cell_width().min(inner.width);
    let settings_rect = Rect::new(
        inner.right().saturating_sub(settings_w),
        inner.y,
        settings_w,
        1,
    );
    let switcher_w = ws_name.cell_width().min(
        size_button(inner, false)
            .x
            .saturating_sub(left_x.saturating_add(1)),
    );
    let switcher_rect = (switcher_w > 0).then(|| Rect::new(left_x, inner.y, switcher_w, 1));
    (switcher_rect, Some(settings_rect))
}

fn topbar_tab_rects(
    bar: Rect,
    full_width: u16,
    state: &AppState,
    symbols: SymbolSet,
) -> Vec<(TopbarGroup, Rect, String)> {
    if bar.is_empty() {
        return Vec::new();
    }
    let pad_x = u16::from(bar.width >= 10);
    let max_right = if state.focus_mode() {
        let focus_hint = if symbols.ascii {
            "[FOCUS MODE - F11 thoat]"
        } else {
            "[FOCUS MODE — F11 thoát]"
        };
        bar.right()
            .saturating_sub(pad_x)
            .saturating_sub(focus_hint.cell_width().saturating_add(2))
    } else {
        bar.right().saturating_sub(pad_x)
    };
    let mut left = bar.x.saturating_add(pad_x);
    let mut out = Vec::new();
    for group in TopbarGroup::ALL {
        let selected = group == state.active_group();
        let marker = if selected {
            symbols.active
        } else {
            symbols.inactive
        };
        let label = if full_width < 96 {
            format!(" {marker} {} ", group.label())
        } else {
            format!(" {marker} {}:{} ", group.key(), group.label())
        };
        let width = label.cell_width();
        if left.saturating_add(width) <= max_right {
            out.push((group, Rect::new(left, bar.y, width, 1), label));
        }
        left = left.saturating_add(width).saturating_add(1);
    }
    out
}

pub(crate) fn topbar_hit(area: Rect, state: &AppState, x: u16, y: u16) -> Option<TopbarGroup> {
    let shell = shell_areas(area, state, state.workspace_open());
    let symbols = SymbolSet::for_mode(state.symbol_mode());
    topbar_tab_rects(shell.topbar, area.width, state, symbols)
        .into_iter()
        .find(|(_, rect, _)| rect.contains((x, y).into()))
        .map(|(group, _, _)| group)
}

pub(crate) fn workspace_header_hit(
    area: Rect,
    state: &AppState,
    workspace: Option<&WorkspaceFormSnapshot>,
    x: u16,
    y: u16,
) -> Option<WorkspaceHeaderAction> {
    if size_button(
        header_inner_area(area),
        state.current_screen() == Screen::Welcome,
    )
    .contains((x, y).into())
    {
        return Some(WorkspaceHeaderAction::TerminalSize);
    }
    let (switcher_rect, settings_rect) = header_action_rects(area, state, workspace);
    if settings_rect.is_some_and(|rect| rect.contains((x, y).into())) {
        return Some(WorkspaceHeaderAction::OpenSettings);
    }
    if switcher_rect.is_some_and(|rect| rect.contains((x, y).into())) {
        return Some(WorkspaceHeaderAction::OpenSwitcher);
    }
    None
}

pub(crate) fn companion_toggle_hit(area: Rect, state: &AppState, x: u16, y: u16) -> bool {
    let shell = shell_areas(area, state, state.workspace_open());
    if shell.companion.is_empty() {
        return false;
    }
    let inner = companion_inner_area(shell.companion);
    if inner.is_empty() {
        return false;
    }
    let btn_w = "F3".cell_width().min(inner.width);
    let btn = Rect::new(
        inner.right().saturating_sub(btn_w.saturating_add(1)),
        inner.y,
        btn_w,
        1,
    );
    btn.contains((x, y).into())
}

fn overview_empty_page(main: Rect) -> Rect {
    let page_w = main.width.saturating_sub(4).min(94);
    let page_x = main.x.saturating_add(main.width.saturating_sub(page_w) / 2);
    let top_pad = u16::from(main.height >= 12);
    Rect::new(
        page_x,
        main.y.saturating_add(top_pad),
        page_w,
        main.height.saturating_sub(top_pad),
    )
}

fn overview_import_rect(main: Rect, symbols: SymbolSet) -> Rect {
    let page = overview_empty_page(main);
    let y = page.y.saturating_add(5);
    if y >= page.bottom() || page.is_empty() {
        return Rect::default();
    }
    let label = format!(
        " {} ",
        crate::screens::picker_label(if symbols.ascii {
            SymbolMode::Ascii
        } else {
            SymbolMode::Unicode
        })
    );
    let width = label.cell_width().min(page.width);
    Rect::new(page.x, y, width, 1)
}

pub(crate) fn overview_import_hit(area: Rect, state: &AppState, x: u16, y: u16) -> bool {
    if state.current_screen() != Screen::Overview {
        return false;
    }
    let main = shell_areas(area, state, state.workspace_open()).main;
    let symbols = SymbolSet::for_mode(state.symbol_mode());
    overview_import_rect(main, symbols).contains((x, y).into())
}

fn coming_soon_back_rect(main: Rect, symbols: SymbolSet) -> Rect {
    let padded = main_padded_area(main);
    if padded.width < 12 || padded.height < 6 {
        return Rect::default();
    }
    let box_w = padded.width.min(56);
    let box_x = padded
        .x
        .saturating_add(padded.width.saturating_sub(box_w) / 2);
    let stack_h = 7_u16;
    let top_y = padded
        .y
        .saturating_add(padded.height.saturating_sub(stack_h) / 2);
    let back_y = top_y.saturating_add(6);
    if back_y >= padded.bottom() {
        return Rect::default();
    }
    let back_label = if symbols.ascii {
        "< Ve Thu vien (Esc)"
    } else {
        "‹ Về Thư viện (Esc)"
    };
    let w = back_label.cell_width().min(box_w);
    let x = box_x.saturating_add(box_w.saturating_sub(w) / 2);
    Rect::new(x, back_y, w, 1)
}

pub(crate) fn coming_soon_back_hit(area: Rect, state: &AppState, x: u16, y: u16) -> bool {
    if coming_soon_info(state.current_screen()).is_none() {
        return false;
    }
    let main = shell_areas(area, state, state.workspace_open()).main;
    let symbols = SymbolSet::for_mode(state.symbol_mode());
    coming_soon_back_rect(main, symbols).contains((x, y).into())
}

struct SidebarRow {
    label: String,
    badge: String,
    action: Option<SidebarAction>,
    active: bool,
    focused_cursor: bool,
    header: bool,
    divider: bool,
    accent: bool,
    badge_warn: bool,
}

fn collapsed_sidebar_items() -> [(&'static str, Screen); 8] {
    [
        ("TQ", Screen::Overview),
        ("TV", Screen::VolumesAndChapters),
        ("ED", Screen::JapaneseVietnameseEditor),
        ("RV", Screen::Reviewer),
        ("SK", Screen::SkillsAndContext),
        ("TN", Screen::Glossary),
        ("AN", Screen::ImagesAndExport),
        ("EX", Screen::Export),
    ]
}

fn truncate_sidebar(text: &str, max_width: u16, ascii: bool) -> String {
    if text.cell_width() <= max_width {
        return text.to_owned();
    }
    let ellipsis = if ascii {
        if max_width >= 3 { "..." } else { "." }
    } else {
        "…"
    };
    let ellipsis_w = ellipsis.cell_width();
    let mut out = String::new();
    let limit = max_width.saturating_sub(ellipsis_w);
    for ch in text.chars() {
        let mut buf = [0u8; 4];
        let s = ch.encode_utf8(&mut buf);
        if out.cell_width().saturating_add(s.cell_width()) > limit {
            break;
        }
        out.push(ch);
    }
    if max_width > 0 {
        out.push_str(ellipsis);
    }
    out
}

fn sidebar_entries(
    state: &AppState,
    catalog: Option<&SidebarCatalog>,
    symbols: SymbolSet,
    inner_width: u16,
) -> Vec<SidebarRow> {
    let mut rows = Vec::new();
    let sidebar_focused = state.shell_focus() == ShellFocus::Sidebar;
    let screen_cursor = state.selected_screen();
    let active_screen = state.current_screen();
    let h_line: String = std::iter::repeat_n(
        if symbols.ascii { '-' } else { '─' },
        usize::from(inner_width),
    )
    .collect();
    let volumes = catalog.map_or(&[][..], |cat| cat.volumes.as_slice());

    let push_header = |rows: &mut Vec<SidebarRow>, title: String| {
        rows.push(SidebarRow {
            label: title,
            badge: String::new(),
            action: None,
            active: false,
            focused_cursor: false,
            header: true,
            divider: false,
            accent: false,
            badge_warn: false,
        });
    };
    let push_divider = |rows: &mut Vec<SidebarRow>| {
        rows.push(SidebarRow {
            label: h_line.clone(),
            badge: String::new(),
            action: None,
            active: false,
            focused_cursor: false,
            header: false,
            divider: true,
            accent: false,
            badge_warn: false,
        });
    };
    let push_screen =
        |rows: &mut Vec<SidebarRow>, screen: Screen, label: &str, badge: String, accent: bool| {
            let active = active_screen == screen;
            let focused_cursor = sidebar_focused && screen_cursor == screen;
            let marker = if active {
                symbols.active
            } else {
                symbols.inactive
            };
            rows.push(SidebarRow {
                label: format!("{marker} {label}"),
                badge,
                action: Some(SidebarAction::Navigate(screen)),
                active,
                focused_cursor,
                header: false,
                divider: false,
                accent,
                badge_warn: false,
            });
        };

    match state.active_group() {
        TopbarGroup::Library => {
            push_header(&mut rows, "WORKSPACE".to_owned());
            push_screen(
                &mut rows,
                Screen::Overview,
                "Tổng quan",
                String::new(),
                false,
            );
            rows.push(SidebarRow {
                label: "  Quản lý Workspace".to_owned(),
                badge: String::new(),
                action: Some(SidebarAction::ManageWorkspace),
                active: active_screen == Screen::WorkspaceForm,
                focused_cursor: sidebar_focused && screen_cursor == Screen::WorkspaceForm,
                header: false,
                divider: false,
                accent: false,
                badge_warn: false,
            });
            push_divider(&mut rows);
            push_header(&mut rows, format!("TẬP TRUYỆN ({})", volumes.len()));
            if volumes.is_empty() {
                let empty_cursor = sidebar_focused && screen_cursor == Screen::VolumesAndChapters;
                let empty_active = active_screen == Screen::VolumesAndChapters;
                let prefix = if empty_cursor {
                    symbols.breadcrumb
                } else if empty_active {
                    symbols.active
                } else {
                    symbols.inactive
                };
                rows.push(SidebarRow {
                    label: format!("{prefix} Chưa có tập nào"),
                    badge: String::new(),
                    action: Some(SidebarAction::Navigate(Screen::VolumesAndChapters)),
                    active: empty_active,
                    focused_cursor: empty_cursor,
                    header: false,
                    divider: false,
                    accent: false,
                    badge_warn: false,
                });
            } else {
                for vol in volumes {
                    let tri = if vol.expanded {
                        if symbols.ascii { "v" } else { "▾" }
                    } else if symbols.ascii {
                        ">"
                    } else {
                        "▸"
                    };
                    let vol_active = vol.active
                        && matches!(active_screen, Screen::Overview | Screen::VolumesAndChapters);
                    let badge = vol
                        .chapter_count
                        .map(|n| format!("{n}ch"))
                        .unwrap_or_default();
                    let action = if vol.active {
                        SidebarAction::ToggleVolumeExpand(vol.volume_id.clone())
                    } else {
                        SidebarAction::SelectVolume(vol.volume_id.clone())
                    };
                    rows.push(SidebarRow {
                        label: format!("{tri} {}", vol.title),
                        badge,
                        action: Some(action),
                        active: vol_active,
                        focused_cursor: sidebar_focused
                            && vol.active
                            && screen_cursor == Screen::VolumesAndChapters,
                        header: false,
                        divider: false,
                        accent: false,
                        badge_warn: false,
                    });
                    if vol.expanded {
                        let ch_count = vol.chapters.len();
                        for (idx, ch) in vol.chapters.iter().enumerate() {
                            let branch = if idx + 1 == ch_count {
                                if symbols.ascii { "`-" } else { "└" }
                            } else if symbols.ascii {
                                "|-"
                            } else {
                                "├"
                            };
                            let st = if ch.selected {
                                symbols.active
                            } else {
                                symbols.inactive
                            };
                            let issue_badge = if ch.issues > 0 {
                                format!("{}{}", if symbols.ascii { "!" } else { "▲" }, ch.issues)
                            } else {
                                String::new()
                            };
                            rows.push(SidebarRow {
                                label: format!(" {branch} {st} {}", ch.title),
                                badge: issue_badge,
                                action: Some(SidebarAction::SelectChapter(
                                    vol.volume_id.clone(),
                                    ch.entry_index,
                                )),
                                active: ch.selected
                                    && matches!(
                                        active_screen,
                                        Screen::Overview | Screen::VolumesAndChapters
                                    ),
                                focused_cursor: false,
                                header: false,
                                divider: false,
                                accent: false,
                                badge_warn: ch.issues > 0,
                            });
                        }
                    }
                }
            }
            push_divider(&mut rows);
            let plus = if symbols.ascii { "+" } else { "＋" };
            rows.push(SidebarRow {
                label: format!("{plus} Nhập tập truyện"),
                badge: String::new(),
                action: Some(SidebarAction::Navigate(Screen::ImportEpub)),
                active: active_screen == Screen::ImportEpub,
                focused_cursor: sidebar_focused && screen_cursor == Screen::ImportEpub,
                header: false,
                divider: false,
                accent: true,
                badge_warn: false,
            });
        }
        TopbarGroup::Translation => {
            push_header(&mut rows, "CÔNG CỤ".to_owned());
            push_screen(
                &mut rows,
                Screen::JapaneseVietnameseEditor,
                if symbols.ascii {
                    "Editor Nhật-Việt"
                } else {
                    "Editor Nhật–Việt"
                },
                String::new(),
                false,
            );
            push_screen(
                &mut rows,
                Screen::Reviewer,
                "Reviewer",
                String::new(),
                false,
            );
            push_divider(&mut rows);
            if let Some(vol) = volumes
                .iter()
                .find(|v| v.active)
                .or_else(|| volumes.first())
            {
                push_header(&mut rows, vol.title.to_uppercase());
                for ch in &vol.chapters {
                    let st = if ch.selected {
                        symbols.active
                    } else {
                        symbols.inactive
                    };
                    rows.push(SidebarRow {
                        label: format!("{st} {}", ch.title),
                        badge: String::new(),
                        action: Some(SidebarAction::SelectChapter(
                            vol.volume_id.clone(),
                            ch.entry_index,
                        )),
                        active: ch.selected,
                        focused_cursor: false,
                        header: false,
                        divider: false,
                        accent: false,
                        badge_warn: false,
                    });
                }
            } else {
                push_header(&mut rows, "CHƯA CÓ TẬP".to_owned());
            }
        }
        TopbarGroup::Context => {
            push_header(&mut rows, "SKILLS".to_owned());
            push_screen(
                &mut rows,
                Screen::SkillsAndContext,
                "Quản lý Skills",
                String::new(),
                false,
            );
            push_divider(&mut rows);
            push_header(&mut rows, "STORY ARCHIVE".to_owned());
            push_screen(
                &mut rows,
                Screen::Glossary,
                "Thuật ngữ",
                String::new(),
                false,
            );
            push_screen(
                &mut rows,
                Screen::CharacterArchive,
                "Nhân vật & Xưng hô",
                String::new(),
                false,
            );
            push_screen(
                &mut rows,
                Screen::StoryContext,
                "Ngữ cảnh truyện",
                String::new(),
                false,
            );
        }
        TopbarGroup::Publishing => {
            push_header(&mut rows, "ASSETS".to_owned());
            push_screen(
                &mut rows,
                Screen::ImagesAndExport,
                "Ảnh bìa & Minh họa",
                String::new(),
                false,
            );
            push_divider(&mut rows);
            push_header(&mut rows, "PUBLICATION".to_owned());
            push_screen(
                &mut rows,
                Screen::Export,
                "Validation & Export EPUB",
                String::new(),
                false,
            );
        }
    }
    rows
}

pub(crate) fn sidebar_hit(
    area: Rect,
    state: &AppState,
    reports: ReportContext<'_>,
    x: u16,
    y: u16,
) -> Option<SidebarAction> {
    let shell = shell_areas(area, state, state.workspace_open());
    if !shell.sidebar.contains((x, y).into()) {
        return None;
    }
    if x >= shell.sidebar.right().saturating_sub(1) {
        return None;
    }
    if shell.sidebar.width <= 5 {
        let rel_y = usize::from(y.saturating_sub(shell.sidebar.y));
        if rel_y == 0 {
            return Some(SidebarAction::ToggleCollapse);
        }
        return collapsed_sidebar_items()
            .get(rel_y - 1)
            .map(|(_, screen)| SidebarAction::Navigate(*screen));
    }
    let rel_y = y.checked_sub(shell.sidebar.y.saturating_add(1))?;
    let symbols = SymbolSet::for_mode(state.symbol_mode());
    let inner_w = shell.sidebar.width.saturating_sub(3);
    let visible_rows = usize::from(shell.sidebar.height.saturating_sub(1));
    let rows = sidebar_entries(state, reports.sidebar, symbols, inner_w);
    let start = sidebar_scroll_start(&rows, visible_rows);
    rows.into_iter()
        .skip(start)
        .nth(usize::from(rel_y))
        .and_then(|row| row.action)
}

fn sidebar_scroll_start(rows: &[SidebarRow], visible_rows: usize) -> usize {
    if visible_rows == 0 || rows.len() <= visible_rows {
        return 0;
    }
    let anchor = rows
        .iter()
        .position(|row| row.focused_cursor)
        .or_else(|| rows.iter().rposition(|row| row.active))
        .unwrap_or(0);
    let half = visible_rows / 2;
    let max_start = rows.len().saturating_sub(visible_rows);
    anchor.saturating_sub(half).min(max_start)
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
    let layout = welcome_layout_with(shell.main, state.image_size(), None);
    let in_menu_x = x >= layout.menu_x && x < layout.menu_x.saturating_add(layout.menu_w);
    if in_menu_x && y == layout.continue_y && (recent_count > 0 || state.workspace_open()) {
        return Some(WelcomeHit::Continue);
    }
    if in_menu_x && y == layout.create_y {
        return Some(WelcomeHit::Create);
    }
    if in_menu_x && y == layout.open_y {
        return Some(WelcomeHit::Open);
    }
    if recent_count > 0 && in_menu_x && y == layout.recent_y {
        return Some(WelcomeHit::Recent);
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
    let bg = tokens.color(tokens.bg, no_color);
    buffer.set_style(area, Style::default().bg(bg));
    let inner = header_inner_area(area);
    if inner.is_empty() {
        return;
    }
    let bar = if symbols.ascii { "|" } else { "│" };
    let version = (area.width >= 96).then_some(concat!("v", env!("CARGO_PKG_VERSION")));

    let button = size_button(inner, state.current_screen() == Screen::Welcome);
    let (w, h) = state.terminal_size();
    let label = if state.fullscreen_hint && cfg!(windows) {
        String::from("[Alt+Enter v]")
    } else if symbols.ascii {
        format!("[{w}x{h} v]")
    } else {
        format!("[{w}×{h} ▾]")
    };
    Paragraph::new(label)
        .alignment(Alignment::Center)
        .style(
            Style::default()
                .fg(tokens.color(tokens.accent_secondary, no_color))
                .bg(tokens.color(tokens.surface, no_color)),
        )
        .render(button, buffer);
    if state.current_screen() == Screen::Welcome {
        let mut line = format!("{} Novel Translate", symbols.star);
        if let Some(ver) = version {
            line.push_str(&format!("  {ver}"));
        }
        line.push_str(&format!("  {bar}  [Chưa mở workspace]"));
        let dim_style = Style::default()
            .fg(tokens.color(tokens.text_muted, no_color))
            .bg(bg)
            .add_modifier(Modifier::DIM);
        let text_w = button.x.saturating_sub(inner.x + 1);
        if text_w > 0 {
            Paragraph::new(Span::styled(line, dim_style))
                .render(Rect::new(inner.x, inner.y, text_w, 1), buffer);
        }
        return;
    }

    let settings_label = "Cài đặt";
    let action_width = settings_label.cell_width().min(inner.width);
    let title_width = button.x.saturating_sub(inner.x + 1);

    let mut parts = vec![Span::styled(
        format!("{} Novel Translate", symbols.star),
        Style::default()
            .fg(tokens.color(tokens.accent_primary, no_color))
            .bg(bg)
            .add_modifier(Modifier::BOLD),
    )];
    if let Some(ver) = version {
        parts.push(Span::styled(
            format!("  {ver}"),
            Style::default()
                .fg(tokens.color(tokens.text_muted, no_color))
                .bg(bg),
        ));
    }
    parts.push(Span::styled(
        format!("  {bar}  "),
        Style::default()
            .fg(tokens.color(tokens.divider, no_color))
            .bg(bg),
    ));
    let (ws_label, ws_style) = match workspace.and_then(WorkspaceFormSnapshot::workspace_label) {
        Some(name) => (
            name,
            Style::default()
                .fg(tokens.color(tokens.accent_secondary, no_color))
                .bg(bg)
                .add_modifier(Modifier::BOLD),
        ),
        None => (
            "[Chưa mở workspace]",
            Style::default()
                .fg(tokens.color(tokens.text_muted, no_color))
                .bg(bg),
        ),
    };
    parts.push(Span::styled(ws_label, ws_style));

    Paragraph::new(Line::from(parts)).render(Rect::new(inner.x, inner.y, title_width, 1), buffer);
    Paragraph::new(settings_label)
        .alignment(Alignment::Right)
        .style(
            Style::default()
                .fg(tokens.color(tokens.text_secondary, no_color))
                .bg(bg),
        )
        .render(
            Rect::new(
                inner.right().saturating_sub(action_width),
                inner.y,
                action_width,
                1,
            ),
            buffer,
        );
}

fn render_topbar(
    buffer: &mut Buffer,
    area: Rect,
    full_width: u16,
    state: &AppState,
    tokens: ThemeTokens,
    symbols: SymbolSet,
    no_color: bool,
) {
    if area.is_empty() {
        return;
    }
    let bar_bg = tokens.color(tokens.surface, no_color);
    buffer.set_style(area, Style::default().bg(bar_bg));
    let tabs = topbar_tab_rects(area, full_width, state, symbols);
    for (group, rect, label) in tabs {
        let selected = group == state.active_group();
        let style = if selected && state.shell_focus() == ShellFocus::Topbar {
            if no_color {
                Style::default().add_modifier(Modifier::REVERSED | Modifier::BOLD)
            } else {
                Style::default()
                    .fg(tokens.color(tokens.selection_fg, false))
                    .bg(tokens.color(tokens.selection_bg, false))
                    .add_modifier(Modifier::BOLD)
            }
        } else if selected {
            if no_color {
                Style::default().add_modifier(Modifier::BOLD | Modifier::UNDERLINED)
            } else {
                Style::default()
                    .fg(tokens.color(tokens.accent_primary, false))
                    .bg(tokens.color(tokens.bg, false))
                    .add_modifier(Modifier::BOLD)
            }
        } else {
            Style::default()
                .fg(tokens.color(tokens.text_muted, no_color))
                .bg(bar_bg)
        };
        buffer.set_style(rect, style);
        Paragraph::new(Span::styled(label, style)).render(rect, buffer);
    }

    if state.focus_mode() {
        let pad_x = u16::from(area.width >= 10);
        let focus_hint = if symbols.ascii {
            "[FOCUS MODE - F11 thoat]"
        } else {
            "[FOCUS MODE — F11 thoát]"
        };
        let w = focus_hint
            .cell_width()
            .min(area.width.saturating_sub(pad_x.saturating_mul(2)));
        let rect = Rect::new(
            area.right().saturating_sub(pad_x).saturating_sub(w),
            area.y,
            w,
            1,
        );
        Paragraph::new(Span::styled(
            focus_hint,
            Style::default()
                .fg(tokens.color(tokens.accent_secondary, no_color))
                .bg(bar_bg),
        ))
        .render(rect, buffer);
    }
}

fn companion_inner_area(area: Rect) -> Rect {
    if area.width >= 10 {
        Rect::new(
            area.x.saturating_add(2),
            area.y,
            area.width.saturating_sub(4),
            area.height,
        )
    } else {
        area
    }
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
    let inner = companion_inner_area(area);
    let surface = tokens.color(tokens.surface, no_color);
    let style = Style::default()
        .bg(surface)
        .fg(tokens.color(tokens.text_primary, no_color));
    buffer.set_style(inner, style);
    let bar = if symbols.ascii { "|" } else { "│" };
    for y in inner.y..inner.bottom() {
        buffer[(inner.x, y)].set_symbol(bar);
        buffer[(inner.x, y)].set_style(
            Style::default()
                .fg(tokens.color(tokens.accent_primary, no_color))
                .bg(surface),
        );
    }
    let dialogue = if state.workspace_open()
        && state.companion().event() == crate::companion::CompanionEvent::NoWorkspace
    {
        if state.image_viewer_active() {
            "Master dùng phím trái và phải để chuyển ảnh nhé~"
        } else if state.volume_hero_root() {
            "Nhấn / để tìm chương, hoặc A để xem ảnh nhé Master~"
        } else {
            "Em ở đây nếu Master cần giúp nhé~"
        }
    } else {
        state.companion().dialogue()
    };
    let mode = state.effective_companion_mode();
    let content_x = inner.x.saturating_add(2);
    let right_limit = inner.right().saturating_sub(1);
    let hint = "F3";
    let hint_w = hint.cell_width().min(right_limit.saturating_sub(content_x));
    let hint_x = right_limit.saturating_sub(hint_w);

    if mode == CompanionMode::Expanded && inner.height >= 2 {
        let head_left = format!("{} Shaula", symbols.star);
        let status_label = format!("{} {}", symbols.active, state.companion().status());
        let status_and_hint = format!("{status_label}  {hint}");
        let status_w = status_and_hint
            .cell_width()
            .min(right_limit.saturating_sub(content_x));
        let status_x = right_limit.saturating_sub(status_w);
        let left_w = status_x.saturating_sub(content_x).saturating_sub(1);
        if left_w > 0 {
            Paragraph::new(Span::styled(
                head_left,
                Style::default()
                    .fg(tokens.color(tokens.accent_primary, no_color))
                    .bg(surface)
                    .add_modifier(Modifier::BOLD),
            ))
            .render(Rect::new(content_x, inner.y, left_w, 1), buffer);
        }
        if status_w > 0 {
            Paragraph::new(Line::from(vec![
                Span::styled(
                    status_label,
                    Style::default()
                        .fg(tokens.color(tokens.info, no_color))
                        .bg(surface),
                ),
                Span::styled(
                    format!("  {hint}"),
                    Style::default()
                        .fg(tokens.color(tokens.text_muted, no_color))
                        .bg(surface),
                ),
            ]))
            .render(Rect::new(status_x, inner.y, status_w, 1), buffer);
        }
        let body_w = right_limit.saturating_sub(content_x);
        if body_w > 0 {
            Paragraph::new(dialogue)
                .style(
                    Style::default()
                        .fg(tokens.color(tokens.text_primary, no_color))
                        .bg(surface),
                )
                .wrap(Wrap { trim: true })
                .render(
                    Rect::new(
                        content_x,
                        inner.y.saturating_add(1),
                        body_w,
                        inner.height.saturating_sub(1),
                    ),
                    buffer,
                );
        }
        return;
    }

    let head = format!("{} Shaula", symbols.star);
    let head_w = head.cell_width().min(hint_x.saturating_sub(content_x));
    if head_w > 0 {
        Paragraph::new(Span::styled(
            head,
            Style::default()
                .fg(tokens.color(tokens.accent_primary, no_color))
                .bg(surface)
                .add_modifier(Modifier::BOLD),
        ))
        .render(Rect::new(content_x, inner.y, head_w, 1), buffer);
    }
    let text_x = content_x.saturating_add(head_w).saturating_add(2);
    let text_w = hint_x.saturating_sub(text_x).saturating_sub(1);
    if text_w > 0 {
        Paragraph::new(Span::styled(
            truncate_sidebar(dialogue, text_w, symbols.ascii),
            Style::default()
                .fg(tokens.color(tokens.text_primary, no_color))
                .bg(surface),
        ))
        .render(Rect::new(text_x, inner.y, text_w, 1), buffer);
    }
    if hint_w > 0 {
        Paragraph::new(Span::styled(
            hint,
            Style::default()
                .fg(tokens.color(tokens.text_muted, no_color))
                .bg(surface),
        ))
        .render(Rect::new(hint_x, inner.y, hint_w, 1), buffer);
    }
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
    let pad_x = if area.width >= 12 { 2 } else { 0 };
    let inner = Rect::new(
        area.x.saturating_add(pad_x),
        area.y,
        area.width.saturating_sub(pad_x.saturating_mul(2)),
        area.height,
    );
    let series = workspace
        .and_then(WorkspaceFormSnapshot::workspace_label)
        .or_else(|| workspace.and_then(WorkspaceFormSnapshot::workspace_series_id))
        .unwrap_or("Series");
    let line = Line::from(vec![
        Span::styled(
            format!("{series} {} ", symbols.breadcrumb),
            Style::default().fg(tokens.color(tokens.text_muted, no_color)),
        ),
        Span::styled(
            state.current_screen().title(),
            Style::default().fg(tokens.color(tokens.text_secondary, no_color)),
        ),
    ]);
    Paragraph::new(line).render(inner, buffer);
}

#[allow(clippy::too_many_arguments)]
fn render_sidebar(
    buffer: &mut Buffer,
    area: Rect,
    state: &AppState,
    reports: ReportContext<'_>,
    tokens: ThemeTokens,
    symbols: SymbolSet,
    no_color: bool,
) {
    if area.is_empty() {
        return;
    }
    let bg = tokens.color(tokens.bg, no_color);
    buffer.set_style(area, Style::default().bg(bg));
    let focused = state.shell_focus() == ShellFocus::Sidebar;
    let border_char = if symbols.ascii { "|" } else { "│" };
    let border_x = area.right().saturating_sub(1);
    let border_style = if focused {
        Style::default()
            .fg(tokens.color(tokens.accent_primary, no_color))
            .bg(bg)
            .add_modifier(if no_color {
                Modifier::BOLD
            } else {
                Modifier::empty()
            })
    } else {
        Style::default()
            .fg(tokens.color(tokens.divider, no_color))
            .bg(bg)
    };
    for y in area.y..area.bottom() {
        buffer[(border_x, y)].set_symbol(border_char);
        buffer[(border_x, y)].set_style(border_style);
    }

    let content_w = area.width.saturating_sub(1);
    if content_w == 0 {
        return;
    }

    if area.width <= 5 {
        Paragraph::new(symbols.right)
            .alignment(Alignment::Center)
            .style(
                Style::default()
                    .fg(tokens.color(tokens.accent_primary, no_color))
                    .bg(bg),
            )
            .render(Rect::new(area.x, area.y, content_w, 1), buffer);
        for (idx, (code, screen)) in collapsed_sidebar_items().into_iter().enumerate() {
            let y = area.y.saturating_add(1 + idx as u16);
            if y >= area.bottom() {
                break;
            }
            let active = state.current_screen() == screen;
            let focus_match = focused && state.selected_screen() == screen;
            let style = if focus_match {
                if no_color {
                    Style::default().add_modifier(Modifier::REVERSED | Modifier::BOLD)
                } else {
                    Style::default()
                        .fg(tokens.color(tokens.selection_fg, false))
                        .bg(tokens.color(tokens.selection_bg, false))
                        .add_modifier(Modifier::BOLD)
                }
            } else if active {
                Style::default()
                    .fg(tokens.color(tokens.accent_primary, no_color))
                    .bg(tokens.color(tokens.surface, no_color))
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default()
                    .fg(tokens.color(tokens.text_secondary, no_color))
                    .bg(bg)
            };
            let row_rect = Rect::new(area.x, y, content_w, 1);
            buffer.set_style(row_rect, style);
            Paragraph::new(code)
                .alignment(Alignment::Center)
                .style(style)
                .render(row_rect, buffer);
        }
        return;
    }

    let inner_x = area.x.saturating_add(1);
    let inner_w = content_w.saturating_sub(2);
    let start_y = area.y.saturating_add(1);
    let visible_rows = usize::from(area.height.saturating_sub(1));
    let rows = sidebar_entries(state, reports.sidebar, symbols, inner_w);
    let start = sidebar_scroll_start(&rows, visible_rows);
    for (idx, row) in rows.into_iter().skip(start).enumerate() {
        let y = start_y.saturating_add(idx as u16);
        if y >= area.bottom() {
            break;
        }
        let row_rect = Rect::new(inner_x, y, inner_w, 1);
        if row.divider {
            Paragraph::new(Span::styled(
                row.label,
                Style::default()
                    .fg(tokens.color(tokens.divider, no_color))
                    .bg(bg),
            ))
            .render(row_rect, buffer);
            continue;
        }
        if row.header {
            Paragraph::new(Span::styled(
                truncate_sidebar(&row.label, inner_w, symbols.ascii),
                Style::default()
                    .fg(tokens.color(tokens.text_muted, no_color))
                    .bg(bg)
                    .add_modifier(Modifier::BOLD),
            ))
            .render(row_rect, buffer);
            continue;
        }
        let row_style = if row.focused_cursor {
            if no_color {
                Style::default().add_modifier(Modifier::REVERSED | Modifier::BOLD)
            } else {
                Style::default()
                    .fg(tokens.color(tokens.selection_fg, false))
                    .bg(tokens.color(tokens.selection_bg, false))
                    .add_modifier(Modifier::BOLD)
            }
        } else if row.active {
            if no_color {
                Style::default().add_modifier(Modifier::BOLD | Modifier::UNDERLINED)
            } else {
                Style::default()
                    .fg(tokens.color(tokens.accent_primary, false))
                    .bg(tokens.color(tokens.surface, false))
                    .add_modifier(Modifier::BOLD)
            }
        } else if row.accent {
            Style::default()
                .fg(tokens.color(tokens.accent_primary, no_color))
                .bg(bg)
        } else {
            Style::default()
                .fg(tokens.color(tokens.text_secondary, no_color))
                .bg(bg)
        };
        buffer.set_style(row_rect, row_style);
        let badge_w = row.badge.cell_width().min(inner_w / 3);
        let label_w = if badge_w > 0 {
            inner_w.saturating_sub(badge_w.saturating_add(1))
        } else {
            inner_w
        };
        Paragraph::new(Span::styled(
            truncate_sidebar(&row.label, label_w, symbols.ascii),
            row_style,
        ))
        .render(Rect::new(inner_x, y, label_w, 1), buffer);
        if badge_w > 0 {
            let badge_color = if row.focused_cursor {
                row_style
            } else if row.badge_warn {
                Style::default()
                    .fg(tokens.color(tokens.warning, no_color))
                    .bg(row_style.bg.unwrap_or(bg))
            } else {
                Style::default()
                    .fg(tokens.color(tokens.text_muted, no_color))
                    .bg(row_style.bg.unwrap_or(bg))
            };
            Paragraph::new(Span::styled(row.badge, badge_color)).render(
                Rect::new(row_rect.right().saturating_sub(badge_w), y, badge_w, 1),
                buffer,
            );
        }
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
    if screen == Screen::JapaneseVietnameseEditor
        && let Some(editor) = reports.editor
    {
        crate::editor::render_editor_main(buffer, area, state, editor, tokens, symbols, no_color);
        return;
    }
    let heading = screen.title();
    if let Some(info) = coming_soon_info(screen) {
        let padded = main_padded_area(area);
        let box_w = padded.width.min(56);
        let box_x = padded
            .x
            .saturating_add(padded.width.saturating_sub(box_w) / 2);
        let stack_h = 7_u16;
        let top_y = padded
            .y
            .saturating_add(padded.height.saturating_sub(stack_h) / 2);
        let badge = format!(
            "Đang phát triển {} {}",
            if symbols.ascii { "|" } else { "·" },
            info.phase
        );
        let back_label = if symbols.ascii {
            "< Ve Thu vien (Esc)"
        } else {
            "‹ Về Thư viện (Esc)"
        };
        Paragraph::new(Line::from(vec![
            Span::styled(
                format!("{}  ", symbols.star),
                Style::default().fg(tokens.color(tokens.accent_primary, no_color)),
            ),
            Span::styled(
                heading,
                Style::default()
                    .fg(tokens.color(tokens.text_primary, no_color))
                    .add_modifier(Modifier::BOLD),
            ),
        ]))
        .alignment(Alignment::Center)
        .render(Rect::new(box_x, top_y, box_w, 1), buffer);
        if top_y + 1 < padded.bottom() {
            Paragraph::new(Span::styled(
                badge,
                Style::default().fg(tokens.color(tokens.info, no_color)),
            ))
            .alignment(Alignment::Center)
            .render(Rect::new(box_x, top_y + 1, box_w, 1), buffer);
        }
        if top_y + 3 < padded.bottom() {
            Paragraph::new(Span::styled(
                info.summary,
                Style::default().fg(tokens.color(tokens.text_secondary, no_color)),
            ))
            .alignment(Alignment::Center)
            .wrap(Wrap { trim: true })
            .render(
                Rect::new(
                    box_x,
                    top_y + 3,
                    box_w,
                    2.min(padded.bottom().saturating_sub(top_y + 3)),
                ),
                buffer,
            );
        }
        let back_rect = coming_soon_back_rect(area, symbols);
        if !back_rect.is_empty() {
            Paragraph::new(Span::styled(
                back_label,
                Style::default().fg(tokens.color(tokens.accent_primary, no_color)),
            ))
            .render(back_rect, buffer);
        }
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
        let page = overview_empty_page(area);
        let ws_label = workspace
            .and_then(WorkspaceFormSnapshot::workspace_label)
            .unwrap_or("Workspace");
        if page.height >= 4 {
            Paragraph::new(Span::styled(
                ws_label,
                Style::default().fg(tokens.color(tokens.accent_secondary, no_color)),
            ))
            .render(Rect::new(page.x, page.y, page.width, 1), buffer);
            Paragraph::new(Span::styled(
                "Workspace đã sẵn sàng",
                Style::default()
                    .fg(tokens.color(tokens.text_primary, no_color))
                    .add_modifier(Modifier::BOLD),
            ))
            .render(Rect::new(page.x, page.y + 2, page.width, 1), buffer);
            Paragraph::new(Span::styled(
                body.unwrap_or(empty_state(screen).body),
                Style::default().fg(tokens.color(tokens.text_muted, no_color)),
            ))
            .wrap(Wrap { trim: true })
            .render(Rect::new(page.x, page.y + 3, page.width, 2), buffer);
        }
        let btn = overview_import_rect(area, symbols);
        if !btn.is_empty() {
            let mode = if symbols.ascii {
                SymbolMode::Ascii
            } else {
                SymbolMode::Unicode
            };
            let btn_text = format!(" {} ", crate::screens::picker_label(mode));
            let btn_style = if no_color {
                Style::default().add_modifier(Modifier::REVERSED | Modifier::BOLD)
            } else {
                Style::default()
                    .fg(tokens.color(tokens.accent_primary, false))
                    .bg(tokens.color(tokens.surface, false))
                    .add_modifier(Modifier::BOLD)
            };
            buffer.set_style(btn, btn_style);
            Paragraph::new(Span::styled(btn_text, btn_style)).render(btn, buffer);
        }
        return;
    }
    let padded = main_padded_area(area);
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
        .render(padded, buffer);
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
        .render(main_padded_area(area), buffer);
}

fn render_inspector(
    buffer: &mut Buffer,
    area: Rect,
    state: &AppState,
    reports: ReportContext<'_>,
    tokens: ThemeTokens,
    no_color: bool,
) {
    if area.is_empty() {
        return;
    }
    let bg = tokens.color(tokens.bg, no_color);
    buffer.set_style(area, Style::default().bg(bg));
    let line_x = area.x;
    for y in area.y..area.bottom() {
        buffer[(line_x, y)].set_symbol(if state.symbol_mode() == SymbolMode::Ascii {
            "|"
        } else {
            "│"
        });
        buffer[(line_x, y)].set_style(Style::default().fg(tokens.color(tokens.divider, no_color)));
    }
    let inner = Rect::new(
        area.x.saturating_add(2),
        area.y.saturating_add(1),
        area.width.saturating_sub(3),
        area.height.saturating_sub(1),
    );
    if state.current_screen() == Screen::JapaneseVietnameseEditor
        && let Some(editor) = reports.editor
    {
        let symbols = SymbolSet::for_mode(state.symbol_mode());
        crate::editor::render_editor_inspector(buffer, inner, editor, tokens, symbols, no_color);
        return;
    }
    let text = coming_soon_info(state.current_screen())
        .map_or("Chưa có ngữ cảnh bổ trợ cho màn này.", |info| {
            info.phase
        });
    Paragraph::new(text)
        .block(Block::new().title("Inspector"))
        .style(Style::default().fg(tokens.color(tokens.text_muted, no_color)))
        .wrap(Wrap { trim: true })
        .render(inner, buffer);
}

fn keybar_inner_area(keybar: Rect) -> Rect {
    let pad_x = if keybar.width >= 10 { 2 } else { 0 };
    Rect::new(
        keybar.x.saturating_add(pad_x),
        keybar.y,
        keybar.width.saturating_sub(pad_x.saturating_mul(2)),
        keybar.height,
    )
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
    let bg = tokens.color(tokens.bg, no_color);
    buffer.set_style(area, Style::default().bg(bg));
    let inner = keybar_inner_area(area);
    if inner.is_empty() {
        return;
    }
    let visible_count = if area.width < 96 {
        3
    } else if area.width < 116 {
        4
    } else {
        6
    };
    let chips = keybar_chips(state);
    let _ = symbols;
    let key_style = Style::default()
        .fg(tokens.color(tokens.accent_primary, no_color))
        .bg(bg)
        .add_modifier(Modifier::BOLD);
    let label_style = Style::default()
        .fg(tokens.color(tokens.text_muted, no_color))
        .bg(bg);
    let mut spans = Vec::new();
    for (idx, (key, label)) in chips.into_iter().take(visible_count).enumerate() {
        if idx > 0 {
            spans.push(Span::styled("   ", label_style));
        }
        spans.push(Span::styled(key, key_style));
        spans.push(Span::styled(format!(" {label}"), label_style));
    }
    Paragraph::new(Line::from(spans))
        .alignment(if state.current_screen() == Screen::Welcome {
            Alignment::Center
        } else {
            Alignment::Left
        })
        .render(inner, buffer);
}

fn keybar_chips(state: &AppState) -> Vec<(&'static str, &'static str)> {
    if state.image_viewer_active() {
        return vec![
            ("Esc", "Quay lại"),
            ("Left", "Ảnh trước"),
            ("Right", "Ảnh sau"),
            ("-", "Thu nhỏ"),
            ("+", "Phóng to"),
            ("F1", "Trợ giúp"),
        ];
    }
    if state.library_detail {
        return vec![
            ("Esc", "Quay lại"),
            ("Enter", "Mở"),
            ("F2", "Thao tác khác"),
            ("Ctrl+B", "Sidebar"),
            ("A", "Hình ảnh"),
            ("F1", "Trợ giúp"),
        ];
    }
    if state.volume_hero_root() && state.text_input_active() {
        return vec![("Enter", "Chọn"), ("Esc", "Hủy tìm"), ("F1", "Trợ giúp")];
    }
    if state.volume_hero_root() && !state.text_input_active() {
        return vec![
            ("F2", "Thao tác khác"),
            ("/", "Tìm chương"),
            ("Enter", "Mở"),
            ("Ctrl+B", "Sidebar"),
            ("A", "Hình ảnh"),
            ("I", "Nhập tập"),
        ];
    }
    match state.current_screen() {
        Screen::Welcome => vec![
            ("C", "Tạo"),
            ("O", "Mở"),
            ("F1", "Trợ giúp"),
            ("Enter", "Chọn"),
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
        _ => vec![
            ("Tab", "Đổi vùng Focus"),
            (
                if state.symbol_mode() == SymbolMode::Ascii {
                    "1-4"
                } else {
                    "1–4"
                },
                "Nhóm chính",
            ),
            ("Ctrl+P", "Command Palette"),
            ("Ctrl+B", "Sidebar"),
            ("F3", "Shaula"),
            ("F1", "Trợ giúp"),
        ],
    }
}

pub(crate) fn keybar_hit(area: Rect, state: &AppState, x: u16, y: u16) -> Option<KeybarAction> {
    let keybar = shell_areas(area, state, state.workspace_open()).keybar;
    let inner = keybar_inner_area(keybar);
    if !inner.contains((x, y).into()) {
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
    let separator = "   ";
    let widths = visible
        .iter()
        .map(|(key, label)| format!("{key} {label}").cell_width())
        .collect::<Vec<_>>();
    let total = widths.iter().copied().sum::<u16>()
        + separator
            .cell_width()
            .saturating_mul(widths.len().saturating_sub(1) as u16);
    let centered = state.current_screen() == Screen::Welcome;
    let mut left = inner.x.saturating_add(if centered {
        inner.width.saturating_sub(total) / 2
    } else {
        0
    });
    for (index, ((key, _), width)) in visible.iter().zip(widths).enumerate() {
        let right = left.saturating_add(width);
        if x >= left && x < right {
            use crossterm::event::KeyCode;
            if state.image_viewer_active() || state.library_detail || state.volume_hero_root() {
                return Some(match *key {
                    "Esc" if state.text_input_active() => KeybarAction::BrowserKey(KeyCode::Esc),
                    "Ctrl+B" => KeybarAction::ToggleSidebar,
                    "Esc" => KeybarAction::Back,
                    "Left" => KeybarAction::BrowserKey(KeyCode::Left),
                    "Right" => KeybarAction::BrowserKey(KeyCode::Right),
                    "F1" => KeybarAction::Help,
                    "F2" => KeybarAction::More,
                    "Enter" => KeybarAction::Continue,
                    _ => KeybarAction::BrowserKey(KeyCode::Char(key.chars().next()?)),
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
        _ => match key {
            "Tab" => KeybarAction::FocusNext,
            "Ctrl+P" => KeybarAction::Palette,
            "Ctrl+B" => KeybarAction::ToggleSidebar,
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
                state.navigate_to(Screen::Reviewer);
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
    fn welcome_targets_follow_art_size_and_never_open_invisible_rows() {
        let mut state = AppState::default();
        for (w, h) in [(80, 24), (100, 30), (120, 40), (160, 45)] {
            let area = Rect::new(0, 0, w, h);
            state.set_terminal_size(w, h);
            for size in [
                crate::theme::ImageSizePreset::Small,
                crate::theme::ImageSizePreset::Medium,
                crate::theme::ImageSizePreset::Large,
            ] {
                state.set_image_size(size);
                let mut buf = Buffer::empty(area);
                let recent = vec![std::path::PathBuf::from("books"); 3];
                let shell = render_hybrid(&mut buf, area, &state, None, &recent, None);
                for (label, target) in [
                    ("Tạo workspace mới", super::WelcomeHit::Create),
                    ("Mở workspace", super::WelcomeHit::Open),
                    ("Gần đây", super::WelcomeHit::Recent),
                ] {
                    let (x, y) = find_text_in_buffer(&buf, shell.main, label).unwrap();
                    assert_eq!(super::welcome_hit(area, &state, 3, x, y), Some(target));
                    if label == "Gần đây" {
                        assert_eq!(super::welcome_hit(area, &state, 3, x, y + 1), None);
                        assert_eq!(super::welcome_hit(area, &state, 3, 0, y), None);
                    }
                }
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
            assert!(
                !row.contains('[') && !row.contains(']'),
                "Keybar must stay bracket-free: {row}"
            );
            assert!(row.contains("Tab Đổi vùng Focus"));
            assert!(row.contains("Ctrl+P Command Palette"));
            match expected_chips {
                3 => {
                    assert!(!row.contains("Ctrl+B Sidebar"));
                    assert!(!row.contains("F3 Shaula"));
                }
                4 => {
                    assert!(row.contains("Ctrl+B Sidebar"));
                    assert!(!row.contains("F3 Shaula"));
                }
                6 => {
                    assert!(row.contains("Ctrl+B Sidebar"));
                    assert!(row.contains("F3 Shaula"));
                    assert!(row.contains("F1 Trợ giúp"));
                }
                _ => unreachable!(),
            }

            let can_hit = |action| {
                (keybar.x..keybar.right())
                    .any(|x| keybar_hit(area, &state, x, keybar.y) == Some(action))
            };
            assert!(can_hit(KeybarAction::FocusNext));
            assert!(can_hit(KeybarAction::Palette));
            assert_eq!(can_hit(KeybarAction::ToggleSidebar), width >= 96);
            assert_eq!(can_hit(KeybarAction::Companion), width >= 116);
            assert_eq!(can_hit(KeybarAction::Help), width >= 116);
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
        assert!(row.contains("C Tạo   O Mở   F1 Trợ giúp"), "row: {row}");
        assert!(!row.contains('[') && !row.contains(']'));
        assert!(!row.contains("Enter"));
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
            main.y + 6
        ));
        assert!(!super::overview_import_hit(
            area,
            &state,
            main.x + 40,
            main.y + 2
        ));
    }

    #[test]
    fn tc24_workspace_header_exposes_switcher_and_settings_hitboxes() {
        let area = Rect::new(0, 0, 120, 40);
        let mut state = AppState::default();
        state.set_workspace_open(true);
        state.navigate_to(Screen::Overview);
        state.set_terminal_size(120, 40);
        let header = shell_areas(area, &state, true).header;
        let switcher = (header.x..header.right()).find(|x| {
            super::workspace_header_hit(area, &state, None, *x, header.y)
                == Some(super::WorkspaceHeaderAction::OpenSwitcher)
        });
        let settings = (header.x..header.right()).find(|x| {
            super::workspace_header_hit(area, &state, None, *x, header.y)
                == Some(super::WorkspaceHeaderAction::OpenSettings)
        });
        assert!(switcher.is_some());
        assert!(settings.is_some());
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
        state.set_terminal_size(100, 30);
        state.toggle_inspector();
        assert_eq!(
            shell_areas(Rect::new(0, 0, 100, 30), &state, true)
                .inspector
                .width,
            34
        );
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
        state.navigate_to(Screen::JapaneseVietnameseEditor);
        let area = Rect::new(0, 0, 120, 40);
        let mut buffer = Buffer::empty(area);
        render_hybrid(&mut buffer, area, &state, None, &[], None);
        let rendered = text(&buffer, area);
        assert!(rendered.contains("Editor Nhật–Việt"));
        assert!(!rendered.contains("87%"));

        for screen in [Screen::Reviewer, Screen::Export] {
            state.navigate_to(screen);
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
                form.field_click(row, col, mode),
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

        // Also verify expanded Volume Hero chapter list + search bar in SymbolMode::Ascii (TP-B02).
        state.navigate_to(Screen::VolumesAndChapters);
        imports.set_screen(Screen::VolumesAndChapters);
        let lib_shell = shell_areas(area, &state, true);
        let lib_frame = imports
            .shell_browser_frame(lib_shell.main)
            .expect("Library Volume Hero frame must render in tc24_b11");
        let mut lib_buf = Buffer::empty(area);
        render_hybrid_with_main(
            &mut lib_buf,
            area,
            &state,
            None,
            &[],
            |b, main_area, tokens, symbols, no_color| {
                lib_frame.render_in_shell(
                    b,
                    main_area,
                    &state,
                    tokens,
                    symbols,
                    no_color,
                    lib_shell.sidebar.width >= 24,
                );
            },
        );
        let lib_text = text(&lib_buf, area);
        assert!(lib_text.contains("Tim chuong") || lib_text.contains("Tìm chương... (/)"));
        assert_no_unicode_ui("Library Hero expanded", &lib_text);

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
            viewer_text.contains("Hình ảnh | Tap 1")
                && viewer_text.contains("< Truoc   1/1   Sau >")
                && viewer_text.contains("Mở thư mục (O)"),
            "Quiet Image Viewer stage must actually render in tc24_b11:\n{viewer_text}"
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
            sidebar: None,
            editor: None,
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
        assert!(diag_out.contains("Editor UI-04 (Phase 03): Sẵn sàng"));
        assert!(diag_out.contains("tui.config_failed"));
        assert!(diag_out.contains("▲ 1   Thông báo"));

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

            // Tab 0 ASCII toggle and ImageSizePreset row
            let main = shell_areas(area, &state, true).main;
            let mut buf0 = Buffer::empty(area);
            render_hybrid(&mut buf0, area, &state, None, &[], None);
            let (cx, cy) = find_text_in_buffer(&buf0, main, "Bo ky tu: ASCII")
                .unwrap_or_else(|| panic!("missing Bo ky tu at {w}x{h}"));
            assert_eq!(
                crate::rendering::settings_hit(main, &state, cx, cy),
                Some(crate::rendering::SettingsHit::Option(0, 3)),
                "ASCII toggle hit missed at {w}x{h}"
            );
            let (sx, sy) = find_text_in_buffer(&buf0, main, "Kich thuoc anh:")
                .unwrap_or_else(|| panic!("missing Kich thuoc anh at {w}x{h}"));
            assert_eq!(
                crate::rendering::settings_hit(main, &state, sx, sy),
                Some(crate::rendering::SettingsHit::Option(0, 4)),
                "ImageSizePreset hit missed at {w}x{h}"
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

    #[test]
    fn visual_parity_seven_checklist_items_across_sizes_and_themes() {
        use super::render_hybrid_with_reports_and_color_mode;
        use crate::rendering::{SidebarCatalog, SidebarChapterItem, SidebarVolumeItem};
        use crate::theme::ThemeTokens;
        use nt_application::volume_import::VolumeId;

        // 1. Welcome: dimmed header without Cài đặt, Companion directly under header, 36ch vertical menu, centered keybar without duplicate in body.
        for (w, h) in [(80, 24), (100, 30), (120, 40), (160, 45)] {
            let area = Rect::new(0, 0, w, h);
            let mut state = AppState::default();
            state.set_terminal_size(w, h);
            let recent = vec![PathBuf::from("D:/novels/ws1")];
            let mut buf = Buffer::empty(area);
            let areas = render_hybrid(&mut buf, area, &state, None, &recent, None);
            let out = text(&buf, area);
            let header_row = out.lines().nth(usize::from(areas.header.y)).unwrap();
            assert!(header_row.contains("Novel Translate"));
            assert!(header_row.contains("[Chưa mở workspace]"));
            assert!(!header_row.contains("Cài đặt"));
            assert_eq!(header_row.contains("v0.1.0"), w >= 96);
            assert_eq!(areas.companion.y, areas.header.bottom());
            let comp_row = out.lines().nth(usize::from(areas.companion.y)).unwrap();
            assert!(comp_row.contains("✦ Shaula") && comp_row.contains("F3"));
            assert!(!comp_row.contains("· Sẵn sàng · Compact"));
            assert!(out.contains("◆ Tiếp tục hành trình"));
            assert!(out.contains("◇ Tạo workspace mới"));
            assert!(out.contains("◇ Mở workspace"));
            assert_eq!(out.matches("O Mở").count(), 1, "Keybar only:\n{out}");
        }

        // 2 & 3 & 6 & 7: Workspace header, cutout Topbar without │, bg Companion with surface & accent border,
        // contextual bg Sidebar with divider │ + expandable volume tree, left/right Status Bar, centered Coming Soon + back hit.
        let area = Rect::new(0, 0, 120, 40);
        let mut state = AppState::default();
        state.set_workspace_open(true);
        state.set_terminal_size(120, 40);
        state.navigate_to(Screen::Reviewer);
        let tokens = ThemeTokens::for_theme(ThemeId::StarlightLibrary);
        let vol_id = VolumeId::parse("00000000000000000000000000000001").unwrap();
        let vol2_id = VolumeId::parse("00000000000000000000000000000002").unwrap();
        let sidebar_catalog = SidebarCatalog {
            volumes: vec![
                SidebarVolumeItem {
                    volume_id: vol_id.clone(),
                    title: "Tap 01".to_owned(),
                    active: true,
                    expanded: true,
                    chapter_count: Some(2),
                    chapters: vec![
                        SidebarChapterItem {
                            entry_index: 0,
                            title: "Chuong 1".to_owned(),
                            issues: 0,
                            selected: true,
                        },
                        SidebarChapterItem {
                            entry_index: 1,
                            title: "Chuong 2".to_owned(),
                            issues: 1,
                            selected: false,
                        },
                    ],
                },
                SidebarVolumeItem {
                    volume_id: vol2_id.clone(),
                    title: "Tap 02".to_owned(),
                    active: false,
                    expanded: false,
                    chapter_count: None,
                    chapters: Vec::new(),
                },
            ],
        };
        let reports = crate::rendering::ReportContext {
            diagnostics: None,
            stats: None,
            sidebar: Some(&sidebar_catalog),
            editor: None,
        };
        let mut buf = Buffer::empty(area);
        let areas = render_hybrid_with_reports_and_color_mode(
            &mut buf,
            area,
            &state,
            None,
            &[],
            None,
            reports,
            false,
        );
        let out = text(&buf, area);
        let topbar_row = out.lines().nth(usize::from(areas.topbar.y)).unwrap();
        assert!(!topbar_row.contains('│'));
        assert!(topbar_row.contains("2:Dịch thuật"));
        let (tx, ty) = find_text_in_buffer(&buf, areas.topbar, "2:Dịch thuật").unwrap();
        assert_eq!(buf[(tx, ty)].bg, tokens.color(tokens.bg, false));
        assert_eq!(
            buf[(areas.companion.x + 2, areas.companion.y)].fg,
            tokens.color(tokens.accent_primary, false)
        );
        assert_eq!(
            buf[(areas.companion.x + 4, areas.companion.y)].bg,
            tokens.color(tokens.surface, false)
        );
        assert_eq!(
            buf[(areas.sidebar.x + 1, areas.sidebar.y + 1)].bg,
            tokens.color(tokens.bg, false)
        );
        assert_eq!(
            buf[(areas.sidebar.right() - 1, areas.sidebar.y)].symbol(),
            "│"
        );
        assert!(out.contains("Reviewer"));
        assert!(out.contains("‹ Về Thư viện (Esc)"));
        let (bx, by) = find_text_in_buffer(&buf, areas.main, "‹ Về Thư viện (Esc)").unwrap();
        assert!(super::coming_soon_back_hit(area, &state, bx, by));
        let status_row = out.lines().nth(usize::from(areas.status.y)).unwrap();
        assert!(status_row.contains("✦ No Workspace") && status_row.contains("▲ 0   Thông báo"));
        assert_eq!(
            buf[(areas.status.x + 2, areas.status.y)].bg,
            tokens.color(tokens.bg, false)
        );

        // Library sidebar volume/chapter clicks route real SidebarAction variants.
        state.navigate_to(Screen::Overview);
        let mut lib_buf = Buffer::empty(area);
        let lib_areas = render_hybrid_with_reports_and_color_mode(
            &mut lib_buf,
            area,
            &state,
            None,
            &[],
            None,
            reports,
            false,
        );
        let (vx, vy) = find_text_in_buffer(&lib_buf, lib_areas.sidebar, "Tap 01").unwrap();
        assert_eq!(
            super::sidebar_hit(area, &state, reports, vx, vy),
            Some(super::SidebarAction::ToggleVolumeExpand(vol_id.clone()))
        );
        let (v2x, v2y) = find_text_in_buffer(&lib_buf, lib_areas.sidebar, "Tap 02").unwrap();
        assert_eq!(
            super::sidebar_hit(area, &state, reports, v2x, v2y),
            Some(super::SidebarAction::SelectVolume(vol2_id))
        );
        let (cx, cy) = find_text_in_buffer(&lib_buf, lib_areas.sidebar, "Chuong 2").unwrap();
        assert_eq!(
            super::sidebar_hit(area, &state, reports, cx, cy),
            Some(super::SidebarAction::SelectChapter(vol_id, 1))
        );

        // TP-B02: Empty workspace still highlights Sidebar keyboard focus on "Chưa có tập nào" when pressing Down.
        let mut empty_ws = AppState::default();
        empty_ws.set_workspace_open(true);
        empty_ws.set_terminal_size(120, 40);
        empty_ws.navigate_to(Screen::Overview);
        empty_ws.set_shell_focus(crate::state::ShellFocus::Sidebar);
        empty_ws.move_group_selection(true);
        assert_eq!(empty_ws.selected_screen(), Screen::VolumesAndChapters);
        let mut empty_buf = Buffer::empty(area);
        let empty_areas = render_hybrid_with_reports_and_color_mode(
            &mut empty_buf,
            area,
            &empty_ws,
            None,
            &[],
            None,
            Default::default(),
            false,
        );
        let (ex, ey) =
            find_text_in_buffer(&empty_buf, empty_areas.sidebar, "Chưa có tập nào").unwrap();
        assert_eq!(
            empty_buf[(ex, ey)].bg,
            tokens.color(tokens.selection_bg, false)
        );
        assert_eq!(
            super::sidebar_hit(
                area,
                &empty_ws,
                crate::rendering::ReportContext::default(),
                ex,
                ey
            ),
            Some(super::SidebarAction::Navigate(Screen::VolumesAndChapters))
        );

        // C4: Unicode uses single-width ellipsis `…`; ASCII uses `...`.
        assert_eq!(
            super::truncate_sidebar("Chuong 01: Khoi hanh toi thanh pho", 10, false),
            "Chuong 01…"
        );
        assert_eq!(
            super::truncate_sidebar("Chuong 01: Khoi hanh toi thanh pho", 10, true),
            "Chuong ..."
        );
    }

    #[test]
    fn tui_aud_02_03_04_welcome_clipping_sidebar_scroll_and_unsaved_status() {
        use crate::editor::{
            EditorChapterSeed, EditorCommands, EditorConfirmSyncRequest, EditorSaveError,
            EditorSaveOutcome, EditorSaveRequest, EditorUnitView, EditorVolumeData,
        };
        use crate::input::EventLayer;
        use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
        use nt_application::revision::{
            BlockUnitRange, GenerationId, SeriesId, SourceScopeAnchor, TranslationUnitKey,
            TranslationUnitKind, VolumeId,
        };

        // TUI-AUD-02: Welcome header text clips safely before `[120×40 ▾]` at narrow width.
        let mut narrow_state = AppState::default();
        narrow_state.set_terminal_size(80, 24);
        let narrow = Rect::new(0, 0, 80, 24);
        let mut wbuf = Buffer::empty(narrow);
        render_hybrid(&mut wbuf, narrow, &narrow_state, None, &[], None);
        let top_row = text(&wbuf, Rect::new(0, 0, 80, 1));
        assert!(
            top_row.contains("80×24 ▾"),
            "top row missing size btn: {top_row}"
        );

        // TUI-AUD-04: Sidebar with 35 chapters scrolls deep active chapter into view and keeps click valid.
        let area = Rect::new(0, 0, 120, 24);
        let mut state = AppState::default();
        state.set_workspace_open(true);
        state.set_terminal_size(120, 24);
        state.navigate_to(Screen::Overview);
        let vol_id = VolumeId::parse("1".repeat(32)).unwrap();
        let chapters: Vec<crate::rendering::SidebarChapterItem> = (0..35)
            .map(|i| crate::rendering::SidebarChapterItem {
                title: format!("Chuong {:02}", i + 1),
                entry_index: i,
                selected: i == 30,
                issues: 0,
            })
            .collect();
        let catalog = crate::rendering::SidebarCatalog {
            volumes: vec![crate::rendering::SidebarVolumeItem {
                volume_id: vol_id.clone(),
                title: "Tap 01".to_owned(),
                active: true,
                expanded: true,
                chapter_count: Some(35),
                chapters,
            }],
        };
        let reports = crate::rendering::ReportContext {
            sidebar: Some(&catalog),
            ..Default::default()
        };
        let mut sbuf = Buffer::empty(area);
        let areas = super::render_hybrid_with_reports_and_color_mode(
            &mut sbuf,
            area,
            &state,
            None,
            &[],
            None,
            reports,
            false,
        );
        let (cx, cy) = find_text_in_buffer(&sbuf, areas.sidebar, "Chuong 31")
            .expect("deep active Chuong 31 must scroll into 80x24 sidebar");
        assert_eq!(
            super::sidebar_hit(area, &state, reports, cx, cy),
            Some(super::SidebarAction::SelectChapter(vol_id.clone(), 30))
        );

        // TUI-AUD-04: Status bar reflects `Unsaved` when EditorController has an unsaved dirty draft.
        struct StubBackend(EditorVolumeData);
        impl EditorCommands for StubBackend {
            fn load_volume(
                &self,
                _: &std::path::Path,
                _: &VolumeId,
            ) -> Result<EditorVolumeData, String> {
                Ok(self.0.clone())
            }
            fn load_history(
                &self,
                _: &std::path::Path,
                _: &VolumeId,
                _: &nt_application::revision::TranslationUnitId,
            ) -> Result<Vec<nt_application::revision::RevisionHistoryEntry>, String> {
                Ok(Vec::new())
            }
            fn save_revision(
                &self,
                _: EditorSaveRequest,
            ) -> Result<EditorSaveOutcome, EditorSaveError> {
                Err(EditorSaveError::Other("stub".to_owned()))
            }
            fn preview_markdown_sync(
                &self,
                _: &std::path::Path,
                _: &VolumeId,
                _: &str,
            ) -> Result<nt_application::revision::SyncMarkdownPreviewOutcome, String> {
                Err("stub".to_owned())
            }
            fn confirm_markdown_sync(
                &self,
                _: EditorConfirmSyncRequest,
            ) -> Result<nt_application::revision::SyncMarkdownConfirmOutcome, String> {
                Err("stub".to_owned())
            }
        }
        let series = SeriesId::parse("0".repeat(31) + "1").unwrap();
        let scope = SourceScopeAnchor {
            series_id: series.clone(),
            volume_id: vol_id.clone(),
            epub_sha256: [1; 32],
            parser_version: "p".to_owned(),
            mapping_version: [2; 32],
        };
        let key = TranslationUnitKey {
            scope,
            kind: TranslationUnitKind::Body,
            unit_ranges: vec![BlockUnitRange {
                canonical_path: "a.xhtml".to_owned(),
                block_id: nt_application::volume_import::source_range::SourceBlockId::from_bytes(
                    [1; 32],
                ),
                start: 0,
                end: 5,
            }],
        };
        let uid = key.derive_unit_id().unwrap();
        let data = EditorVolumeData {
            workspace_root: PathBuf::from("/tmp/ws"),
            series_id: series,
            generation_id: GenerationId::parse("d".repeat(32)).unwrap(),
            volume_id: vol_id.clone(),
            volume_title: "Tap".to_owned(),
            chapters: vec![EditorChapterSeed {
                volume_id: vol_id.clone(),
                chapter_anchor: "ch-0001".to_owned(),
                chapter_title: "Ch1".to_owned(),
                document_id: "doc1".to_owned(),
                default_markdown_path: None,
                units: vec![EditorUnitView {
                    unit_key: Some(key),
                    unit_id: Some(uid),
                    order_label: "Đoạn 1".to_owned(),
                    source_jp: "JP".to_owned(),
                    ruby_spans: Vec::new(),
                    current_revision_id: None,
                    current_vi: None,
                    state: None,
                    outbox_notice: None,
                    edit_blocked_reason: None,
                }],
            }],
        };
        let mut editor =
            crate::editor::EditorController::new(std::sync::Arc::new(StubBackend(data)));
        editor.ensure_active_volume(
            Some(std::path::Path::new("/tmp/ws")),
            Some(&vol_id),
            Some(0),
        );
        for _ in 0..40 {
            if editor.poll_worker() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(editor.enter_compose());
        editor.handle_event(&Event::Key(KeyEvent::new(
            KeyCode::Char('A'),
            KeyModifiers::NONE,
        )));
        assert!(editor.has_any_dirty_draft());

        let dirty_reports = crate::rendering::ReportContext {
            editor: Some(&editor),
            ..reports
        };
        let mut dbuf = Buffer::empty(area);
        let d_areas = super::render_hybrid_with_reports_and_color_mode(
            &mut dbuf,
            area,
            &state,
            None,
            &[],
            None,
            dirty_reports,
            false,
        );
        let status_line: String = (d_areas.status.x..d_areas.status.right())
            .map(|x| dbuf[(x, d_areas.status.y)].symbol())
            .collect();
        assert!(status_line.contains("Unsaved"), "STATUS:\n{status_line}");
    }
}
