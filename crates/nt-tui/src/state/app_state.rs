use crate::companion::{CompanionEvent, CompanionMode, ShaulaCompanion};
use crate::navigation::{Screen, TopbarGroup};
use crate::overlay::{FocusScope, OverlayKind, OverlayStack};
use crate::theme::{SymbolMode, ThemeId};

pub(crate) const MIN_TERMINAL_COLUMNS: u16 = 80;
pub(crate) const MIN_TERMINAL_ROWS: u16 = 24;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum FocusRegion {
    Navigation,
    Workspace,
    Exit,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ShellFocus {
    Topbar,
    Sidebar,
    Main,
    Inspector,
    StatusBar,
}

impl FocusRegion {
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Navigation => "Điều hướng",
            Self::Workspace => "Workspace",
            Self::Exit => "Thoát",
        }
    }

    #[cfg(test)]
    pub(crate) const fn next(self, reverse: bool, workspace: bool) -> Self {
        match (self, reverse, workspace) {
            (Self::Navigation, false, true) | (Self::Exit, true, true) => Self::Workspace,
            (Self::Navigation, _, _) | (Self::Workspace, false, _) => Self::Exit,
            _ => Self::Navigation,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct AppState {
    current_screen: Screen,
    selected_screen: Screen,
    settings_return_screen: Option<Screen>,
    workspace_return_screen: Option<Screen>,
    focus_region: FocusRegion,
    shell_focus: ShellFocus,
    active_group: TopbarGroup,
    sidebar_open: bool,
    small_sidebar_open: bool,
    inspector_open: bool,
    focus_mode: bool,
    theme: ThemeId,
    symbol_mode: SymbolMode,
    companion: ShaulaCompanion,
    settings_selection: u8,
    text_input_active: bool,
    overlays: OverlayStack,
    overlay_focus: FocusScope,
    workspace_open: bool,
    workspace_controls: bool,
    help_open: bool,
    image_viewer_active: bool,
    volume_hero_root: bool,
    terminal_width: u16,
    terminal_height: u16,
    scroll_offsets: [u16; Screen::ALL.len()],
    scroll_anchor_bytes: [usize; Screen::ALL.len()],
    scroll_limit: u16,
    scroll_page_lines: u16,
}

impl AppState {
    pub(crate) const fn new() -> Self {
        Self {
            current_screen: Screen::Welcome,
            selected_screen: Screen::Welcome,
            settings_return_screen: None,
            workspace_return_screen: None,
            focus_region: FocusRegion::Workspace,
            shell_focus: ShellFocus::Main,
            active_group: TopbarGroup::Library,
            sidebar_open: true,
            small_sidebar_open: false,
            inspector_open: false,
            focus_mode: false,
            theme: ThemeId::StarlightLibrary,
            symbol_mode: SymbolMode::Unicode,
            companion: ShaulaCompanion::new(CompanionMode::Compact),
            settings_selection: 0,
            text_input_active: false,
            overlays: OverlayStack::new(),
            overlay_focus: FocusScope::new(2),
            workspace_open: false,
            workspace_controls: false,
            help_open: false,
            image_viewer_active: false,
            volume_hero_root: false,
            terminal_width: MIN_TERMINAL_COLUMNS,
            terminal_height: MIN_TERMINAL_ROWS,
            scroll_offsets: [0; Screen::ALL.len()],
            scroll_anchor_bytes: [0; Screen::ALL.len()],
            scroll_limit: 0,
            scroll_page_lines: 1,
        }
    }

    pub(crate) const fn current_screen(self) -> Screen {
        self.current_screen
    }

    pub(crate) const fn selected_screen(self) -> Screen {
        self.selected_screen
    }

    pub(crate) const fn focus_region(self) -> FocusRegion {
        self.focus_region
    }

    pub(crate) const fn shell_focus(self) -> ShellFocus {
        self.shell_focus
    }

    pub(crate) const fn active_group(self) -> TopbarGroup {
        self.active_group
    }

    pub(crate) const fn sidebar_open(self) -> bool {
        self.sidebar_open
    }

    pub(crate) const fn small_sidebar_open(self) -> bool {
        self.small_sidebar_open
    }

    pub(crate) const fn inspector_open(self) -> bool {
        self.inspector_open
    }

    pub(crate) const fn focus_mode(self) -> bool {
        self.focus_mode
    }

    pub(crate) const fn theme(self) -> ThemeId {
        self.theme
    }

    pub(crate) const fn symbol_mode(self) -> SymbolMode {
        self.symbol_mode
    }

    pub(crate) const fn companion(self) -> ShaulaCompanion {
        self.companion
    }

    pub(crate) const fn effective_companion_mode(self) -> CompanionMode {
        if self.terminal_width < 96 {
            match self.companion.mode() {
                CompanionMode::Expanded => CompanionMode::Compact,
                mode => mode,
            }
        } else {
            self.companion.mode()
        }
    }

    pub(crate) const fn settings_selection(self) -> usize {
        self.settings_selection as usize
    }

    pub(crate) const fn text_input_active(self) -> bool {
        self.text_input_active
    }

    pub(crate) const fn overlays(self) -> OverlayStack {
        self.overlays
    }

    pub(crate) const fn overlay_focus(self) -> FocusScope {
        self.overlay_focus
    }

    pub(crate) const fn workspace_open(self) -> bool {
        self.workspace_open
    }

    pub(crate) const fn has_workspace_controls(self) -> bool {
        self.workspace_controls
    }

    pub(crate) const fn help_open(self) -> bool {
        self.help_open
    }

    pub(crate) const fn image_viewer_active(self) -> bool {
        self.image_viewer_active
    }

    pub(crate) const fn volume_hero_root(self) -> bool {
        self.volume_hero_root
    }

    pub(crate) fn set_image_viewer_active(&mut self, active: bool) {
        self.image_viewer_active = active;
        self.normalize_shell_focus();
    }

    pub(crate) fn set_volume_hero_root(&mut self, hero: bool) {
        self.volume_hero_root = hero;
    }

    pub(crate) const fn terminal_size_supported(self) -> bool {
        self.terminal_width >= MIN_TERMINAL_COLUMNS && self.terminal_height >= MIN_TERMINAL_ROWS
    }

    pub(crate) fn set_terminal_size(&mut self, width: u16, height: u16) {
        self.terminal_width = width;
        self.terminal_height = height;
        self.normalize_shell_focus();
    }

    pub(crate) const fn terminal_size(self) -> (u16, u16) {
        (self.terminal_width, self.terminal_height)
    }

    pub(crate) const fn scroll_offset(self) -> u16 {
        let offset = self.scroll_offsets[self.current_screen.index()];
        if offset < self.scroll_limit {
            offset
        } else {
            self.scroll_limit
        }
    }

    pub(crate) const fn can_scroll_up(self) -> bool {
        self.scroll_offset() > 0
    }

    pub(crate) const fn can_scroll_down(self) -> bool {
        self.scroll_offset() < self.scroll_limit
    }

    pub(crate) fn set_scroll_metrics(&mut self, page_lines: u16, limit: u16) {
        self.scroll_page_lines = page_lines.max(1);
        self.scroll_limit = limit;
    }

    pub(crate) const fn scroll_anchor_byte(self) -> usize {
        self.scroll_anchor_bytes[self.current_screen.index()]
    }

    pub(crate) fn set_scroll_anchor_byte(&mut self, byte: usize) {
        self.scroll_anchor_bytes[self.current_screen.index()] = byte;
    }

    pub(crate) fn set_scroll_offset(&mut self, offset: u16) {
        self.scroll_offsets[self.current_screen.index()] = offset;
    }

    pub(crate) fn scroll_page(&mut self, down: bool) {
        let offset = if down {
            self.scroll_offset()
                .saturating_add(self.scroll_page_lines)
                .min(self.scroll_limit)
        } else {
            self.scroll_offset().saturating_sub(self.scroll_page_lines)
        };
        self.scroll_offsets[self.current_screen.index()] = offset;
    }

    pub(crate) fn scroll_lines(&mut self, down: bool, lines: u16) -> bool {
        let before = self.scroll_offset();
        let next = if down {
            before.saturating_add(lines).min(self.scroll_limit)
        } else {
            before.saturating_sub(lines)
        };
        self.scroll_offsets[self.current_screen.index()] = next;
        next != before
    }

    pub(crate) fn open_help(&mut self) {
        self.help_open = true;
        if self.overlays.top() != Some(OverlayKind::Help) {
            let _ = self.overlays.push(OverlayKind::Help);
        }
        self.overlay_focus.set_controls(2);
    }

    pub(crate) fn close_help(&mut self) {
        self.help_open = false;
        if self.overlays.top() == Some(OverlayKind::Help) {
            let _ = self.overlays.pop();
        }
    }

    pub(crate) fn cycle_overlay_focus(&mut self, reverse: bool) {
        self.overlay_focus.cycle(reverse);
    }

    pub(crate) fn navigate_to(&mut self, screen: Screen) {
        self.current_screen = screen;
        self.selected_screen = screen;
        if let Some(group) = screen.topbar_group() {
            self.active_group = group;
        }
        self.set_shell_focus(ShellFocus::Main);
    }

    pub(crate) fn open_settings(&mut self) {
        if self.current_screen != Screen::SettingsReportsAndHelp {
            self.settings_return_screen = Some(self.current_screen);
        }
        self.navigate_to(Screen::SettingsReportsAndHelp);
    }

    pub(crate) fn close_settings(&mut self) {
        let fallback = if self.workspace_open {
            Screen::Overview
        } else {
            Screen::Welcome
        };
        let target = self
            .settings_return_screen
            .take()
            .filter(|screen| *screen != Screen::SettingsReportsAndHelp)
            .unwrap_or(fallback);
        self.navigate_to(target);
    }

    pub(crate) fn open_workspace_form(&mut self) {
        if self.current_screen != Screen::WorkspaceForm {
            self.workspace_return_screen = Some(self.current_screen);
        }
        self.navigate_to(Screen::WorkspaceForm);
    }

    pub(crate) fn close_workspace_form(&mut self) {
        let fallback = if self.workspace_open {
            Screen::Overview
        } else {
            Screen::Welcome
        };
        let target = self
            .workspace_return_screen
            .take()
            .filter(|screen| *screen != Screen::WorkspaceForm)
            .unwrap_or(fallback);
        self.navigate_to(target);
    }

    pub(crate) fn select_group(&mut self, group: TopbarGroup) {
        self.active_group = group;
        self.navigate_to(group.first_screen());
    }

    pub(crate) fn cycle_group(&mut self, forward: bool) {
        let keep_topbar_focus = self.shell_focus == ShellFocus::Topbar;
        let index = TopbarGroup::ALL
            .iter()
            .position(|group| *group == self.active_group)
            .unwrap_or(0);
        let next = if forward {
            (index + 1) % TopbarGroup::ALL.len()
        } else {
            (index + TopbarGroup::ALL.len() - 1) % TopbarGroup::ALL.len()
        };
        self.select_group(TopbarGroup::ALL[next]);
        if keep_topbar_focus {
            self.set_shell_focus(ShellFocus::Topbar);
        }
    }

    pub(crate) fn cycle_shell_focus(&mut self, reverse: bool, area_width: u16) {
        let chrome_visible = self.workspace_open
            && !self.focus_mode
            && !matches!(self.current_screen, Screen::Welcome | Screen::WorkspaceForm);
        let sidebar_available = (area_width >= 96 && self.sidebar_open
            || area_width < 96 && self.small_sidebar_open)
            && !self.focus_mode
            && !self.image_viewer_active
            && chrome_visible;
        let inspector_available =
            self.inspector_open && area_width >= 136 && !self.focus_mode && chrome_visible;
        let mut active = Vec::with_capacity(5);
        if chrome_visible {
            active.push(ShellFocus::Topbar);
        }
        if sidebar_available {
            active.push(ShellFocus::Sidebar);
        }
        active.push(ShellFocus::Main);
        if inspector_available {
            active.push(ShellFocus::Inspector);
        }
        if chrome_visible {
            active.push(ShellFocus::StatusBar);
        }
        if active.is_empty() {
            return;
        }
        let index = active
            .iter()
            .position(|focus| *focus == self.shell_focus)
            .unwrap_or(0);
        let next = if reverse {
            if index == 0 {
                active.len() - 1
            } else {
                index - 1
            }
        } else {
            (index + 1) % active.len()
        };
        self.shell_focus = active[next];
        match self.shell_focus {
            ShellFocus::Topbar | ShellFocus::Sidebar => self.focus_region = FocusRegion::Navigation,
            ShellFocus::Main | ShellFocus::Inspector => self.focus_region = FocusRegion::Workspace,
            ShellFocus::StatusBar => self.focus_region = FocusRegion::Exit,
        }
    }

    pub(crate) fn set_shell_focus(&mut self, focus: ShellFocus) {
        self.shell_focus = focus;
        match focus {
            ShellFocus::Topbar | ShellFocus::Sidebar => self.focus_region = FocusRegion::Navigation,
            ShellFocus::Main | ShellFocus::Inspector => self.focus_region = FocusRegion::Workspace,
            ShellFocus::StatusBar => self.focus_region = FocusRegion::Exit,
        }
        self.normalize_shell_focus();
    }

    pub(crate) fn toggle_sidebar(&mut self) {
        if self.terminal_width < 96 {
            self.small_sidebar_open = !self.small_sidebar_open;
        } else {
            self.sidebar_open = !self.sidebar_open;
        }
        self.normalize_shell_focus();
    }

    pub(crate) fn toggle_inspector(&mut self) {
        self.inspector_open = !self.inspector_open;
        self.normalize_shell_focus();
    }

    pub(crate) fn toggle_focus_mode(&mut self) {
        self.focus_mode = !self.focus_mode;
        self.normalize_shell_focus();
    }

    pub(crate) fn set_theme(&mut self, theme: ThemeId) {
        self.theme = theme;
    }

    pub(crate) fn set_symbol_mode(&mut self, mode: SymbolMode) {
        self.symbol_mode = mode;
    }

    pub(crate) fn toggle_symbol_mode(&mut self) {
        self.symbol_mode = match self.symbol_mode {
            SymbolMode::Unicode => SymbolMode::Ascii,
            SymbolMode::Ascii => SymbolMode::Unicode,
        };
    }

    pub(crate) fn set_companion_mode(&mut self, mode: CompanionMode) {
        self.companion.set_mode(mode);
    }

    pub(crate) fn cycle_companion_mode(&mut self) {
        self.companion.cycle_mode();
    }

    pub(crate) fn trigger_companion(&mut self, event: CompanionEvent) {
        self.companion.trigger(event);
    }

    pub(crate) fn clear_companion_event(&mut self) {
        self.companion.clear_event();
    }

    pub(crate) fn change_settings_selection(&mut self, down: bool) {
        self.settings_selection = if down {
            (self.settings_selection + 1) % 4
        } else {
            self.settings_selection.wrapping_add(3) % 4
        };
    }

    pub(crate) fn change_settings_value(&mut self, forward: bool) {
        match self.settings_selection {
            0 => {
                self.theme = if forward {
                    self.theme.next()
                } else {
                    self.theme.previous()
                }
            }
            1 => self.companion.set_mode(if forward {
                self.companion.mode().next()
            } else {
                self.companion.mode().previous()
            }),
            2 => self.toggle_symbol_mode(),
            _ => {}
        }
    }

    pub(crate) fn set_text_input_active(&mut self, active: bool) {
        self.text_input_active = active;
    }

    pub(crate) fn set_workspace_open(&mut self, open: bool) {
        self.workspace_open = open;
        self.normalize_shell_focus();
    }

    pub(crate) fn move_group_selection(&mut self, down: bool) {
        let routes = Screen::group_screens(self.active_group);
        if routes.is_empty() {
            return;
        }
        let index = routes
            .iter()
            .position(|screen| *screen == self.selected_screen)
            .unwrap_or(0);
        let next = if down {
            (index + 1) % routes.len()
        } else {
            (index + routes.len() - 1) % routes.len()
        };
        self.selected_screen = routes[next];
    }

    #[cfg(test)]
    pub(crate) fn move_selection(&mut self, down: bool) {
        let index = self.selected_screen.index();
        let next_index = if down {
            (index + 1).min(Screen::ALL.len() - 1)
        } else {
            index.saturating_sub(1)
        };
        self.selected_screen = Screen::ALL[next_index];
    }

    #[cfg(test)]
    pub(crate) fn cycle_focus(&mut self, reverse: bool) {
        self.focus_region = self.focus_region.next(reverse, self.workspace_controls);
    }

    pub(crate) fn set_workspace_controls(&mut self, available: bool) {
        self.workspace_controls = available;
        if !available && self.focus_region == FocusRegion::Workspace {
            self.focus_region = FocusRegion::Navigation;
        }
    }

    #[cfg(test)]
    pub(crate) fn focus_workspace(&mut self) {
        if self.workspace_controls {
            self.focus_region = FocusRegion::Workspace;
        }
    }

    fn normalize_shell_focus(&mut self) {
        if !self.terminal_size_supported() {
            self.shell_focus = ShellFocus::Main;
            self.focus_region = FocusRegion::Workspace;
            return;
        }
        let chrome_visible = self.workspace_open
            && !self.focus_mode
            && !matches!(self.current_screen, Screen::Welcome | Screen::WorkspaceForm);
        let sidebar_visible = chrome_visible
            && !self.focus_mode
            && !self.image_viewer_active
            && ((self.terminal_width >= 96 && self.sidebar_open)
                || (self.terminal_width < 96 && self.small_sidebar_open));
        let inspector_visible =
            chrome_visible && !self.focus_mode && self.inspector_open && self.terminal_width >= 136;
        let focus_visible = match self.shell_focus {
            ShellFocus::Topbar | ShellFocus::StatusBar => chrome_visible,
            ShellFocus::Sidebar => sidebar_visible,
            ShellFocus::Inspector => inspector_visible,
            ShellFocus::Main => true,
        };
        if !focus_visible {
            self.set_shell_focus_main();
        }
    }

    fn set_shell_focus_main(&mut self) {
        self.shell_focus = ShellFocus::Main;
        self.focus_region = FocusRegion::Workspace;
    }
}

impl Default for AppState {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::{AppState, ShellFocus};
    use crate::companion::CompanionMode;
    use crate::navigation::Screen;

    #[test]
    fn responsive_companion_keeps_hidden_and_event_only_preferences() {
        let mut state = AppState::default();
        state.set_terminal_size(80, 24);
        state.set_companion_mode(CompanionMode::Expanded);
        assert_eq!(state.effective_companion_mode(), CompanionMode::Compact);
        state.set_companion_mode(CompanionMode::EventOnly);
        assert_eq!(state.effective_companion_mode(), CompanionMode::EventOnly);
        state.set_companion_mode(CompanionMode::Hidden);
        assert_eq!(state.effective_companion_mode(), CompanionMode::Hidden);
    }

    #[test]
    fn hidden_shell_regions_cannot_keep_focus_after_toggle_or_resize() {
        let mut state = AppState::default();
        state.set_workspace_open(true);
        state.set_terminal_size(160, 45);
        state.navigate_to(Screen::Overview);
        state.toggle_inspector();
        state.set_shell_focus(ShellFocus::Inspector);
        state.set_terminal_size(120, 40);
        assert_eq!(state.shell_focus(), ShellFocus::Main);

        state.set_shell_focus(ShellFocus::Sidebar);
        state.toggle_sidebar();
        assert_eq!(state.shell_focus(), ShellFocus::Main);

        state.set_shell_focus(ShellFocus::Topbar);
        state.toggle_focus_mode();
        assert_eq!(state.shell_focus(), ShellFocus::Main);
    }

    #[test]
    fn workspace_switcher_returns_to_the_original_route_without_closing_workspace() {
        let mut state = AppState::default();
        state.set_workspace_open(true);
        state.navigate_to(Screen::VolumesAndChapters);
        state.open_workspace_form();
        assert!(state.workspace_open());
        assert_eq!(state.current_screen(), Screen::WorkspaceForm);
        state.close_workspace_form();
        assert!(state.workspace_open());
        assert_eq!(state.current_screen(), Screen::VolumesAndChapters);
    }
}
