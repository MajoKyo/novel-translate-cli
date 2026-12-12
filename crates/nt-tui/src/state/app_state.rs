use crate::companion::{CompanionEvent, CompanionMode, ShaulaCompanion};
use crate::diagnostics::DiagnosticFilter;
use crate::navigation::{Screen, TopbarGroup};
use crate::overlay::{FocusScope, OverlayKind, OverlayStack};
use crate::theme::{ImageSizePreset, SymbolMode, ThemeId};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct FixedQuery<const N: usize> {
    bytes: [u8; N],
    len: u8,
}

impl<const N: usize> FixedQuery<N> {
    pub(crate) const fn new() -> Self {
        Self {
            bytes: [0; N],
            len: 0,
        }
    }

    pub(crate) fn as_str(&self) -> &str {
        std::str::from_utf8(&self.bytes[..usize::from(self.len)]).unwrap_or("")
    }

    pub(crate) fn clear(&mut self) {
        self.len = 0;
    }

    pub(crate) fn push(&mut self, ch: char) -> bool {
        if ch.is_control() {
            return false;
        }
        let mut encoded = [0u8; 4];
        let slice = ch.encode_utf8(&mut encoded).as_bytes();
        let current = usize::from(self.len);
        if current + slice.len() > N || current + slice.len() > usize::from(u8::MAX) {
            return false;
        }
        self.bytes[current..current + slice.len()].copy_from_slice(slice);
        self.len = (current + slice.len()) as u8;
        true
    }

    pub(crate) fn pop(&mut self) -> bool {
        let current = usize::from(self.len);
        if current == 0 {
            return false;
        }
        let text = std::str::from_utf8(&self.bytes[..current]).unwrap_or("");
        if let Some((last_idx, _)) = text.char_indices().next_back() {
            self.len = last_idx as u8;
            true
        } else {
            self.len = 0;
            false
        }
    }
}

impl<const N: usize> Default for FixedQuery<N> {
    fn default() -> Self {
        Self::new()
    }
}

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
    sidebar_override: Option<bool>,
    inspector_override: Option<bool>,
    pub(crate) welcome_choice: Option<u8>,
    pub(crate) fullscreen_hint: bool,
    pub(crate) fullscreen_requested: bool,
    pub(crate) resize_request: Option<(u16, u16)>,
    focus_mode: bool,
    theme: ThemeId,
    symbol_mode: SymbolMode,
    image_size: ImageSizePreset,
    companion: ShaulaCompanion,
    settings_category: u8,
    settings_selection: u8,
    settings_options_focused: bool,
    diagnostics_filter: DiagnosticFilter,
    diagnostics_scroll: usize,
    help_query: FixedQuery<160>,
    help_scroll: usize,
    help_search_focused: bool,
    palette_query: FixedQuery<160>,
    palette_selected: usize,
    text_input_active: bool,
    overlays: OverlayStack,
    overlay_focus: FocusScope,
    workspace_open: bool,
    workspace_controls: bool,
    help_open: bool,
    image_viewer_active: bool,
    pub(crate) library_detail: bool,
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
            sidebar_override: None,
            inspector_override: None,
            welcome_choice: None,
            fullscreen_requested: false,
            fullscreen_hint: false,
            resize_request: None,
            focus_mode: false,
            theme: ThemeId::StarlightLibrary,
            symbol_mode: SymbolMode::Unicode,
            image_size: ImageSizePreset::Medium,
            companion: ShaulaCompanion::new(CompanionMode::Compact),
            settings_category: 0,
            settings_selection: 0,
            settings_options_focused: false,
            diagnostics_filter: DiagnosticFilter::All,
            diagnostics_scroll: 0,
            help_query: FixedQuery::new(),
            help_scroll: 0,
            help_search_focused: false,
            palette_query: FixedQuery::new(),
            palette_selected: 0,
            text_input_active: false,
            overlays: OverlayStack::new(),
            overlay_focus: FocusScope::new(2),
            workspace_open: false,
            workspace_controls: false,
            help_open: false,
            image_viewer_active: false,
            library_detail: false,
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

    pub(crate) fn sidebar_width(&self, width: u16) -> u16 {
        match self.sidebar_override {
            Some(true) => 24,
            Some(false) => 0,
            None if width >= 116 => 24,
            None if width >= 96 => 5,
            None => 0,
        }
    }
    pub(crate) fn inspector_visible(&self, width: u16) -> bool {
        matches!(
            self.current_screen,
            Screen::JapaneseVietnameseEditor
                | Screen::Reviewer
                | Screen::Glossary
                | Screen::CharacterArchive
                | Screen::Export
        ) && width >= 95
            && self.inspector_override.unwrap_or(width >= 136)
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

    pub(crate) const fn image_size(self) -> ImageSizePreset {
        self.image_size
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

    pub(crate) const fn settings_category(self) -> usize {
        self.settings_category as usize
    }

    pub(crate) const fn settings_selection(self) -> usize {
        self.settings_selection as usize
    }

    pub(crate) const fn settings_options_focused(self) -> bool {
        self.settings_options_focused
    }

    pub(crate) const fn diagnostics_filter(self) -> DiagnosticFilter {
        self.diagnostics_filter
    }

    pub(crate) const fn diagnostics_scroll(self) -> usize {
        self.diagnostics_scroll
    }

    pub(crate) fn help_query(&self) -> &str {
        self.help_query.as_str()
    }

    pub(crate) const fn help_scroll(self) -> usize {
        self.help_scroll
    }

    pub(crate) const fn help_search_focused(self) -> bool {
        self.help_search_focused
    }

    pub(crate) fn palette_query(&self) -> &str {
        self.palette_query.as_str()
    }

    pub(crate) const fn palette_selected(self) -> usize {
        self.palette_selected
    }

    #[cfg(test)]
    pub(crate) const fn command_palette_open(self) -> bool {
        matches!(self.overlays.top(), Some(OverlayKind::CommandPalette))
    }

    pub(crate) const fn text_input_active(self) -> bool {
        self.text_input_active
            || matches!(
                self.overlays.top(),
                Some(OverlayKind::CommandPalette | OverlayKind::Help)
            )
            || (matches!(self.current_screen, Screen::Help) && self.help_search_focused)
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
        self.help_query.clear();
        self.help_scroll = 0;
        if self.overlays.top() != Some(OverlayKind::Help) {
            let _ = self.overlays.push(OverlayKind::Help);
        }
        self.overlay_focus.set_controls(3);
    }

    pub(crate) fn close_help(&mut self) {
        self.help_open = false;
        self.help_search_focused = false;
        if self.overlays.top() == Some(OverlayKind::Help) {
            let _ = self.overlays.pop();
        }
    }

    pub(crate) fn open_command_palette(&mut self) {
        self.palette_query.clear();
        let initial = crate::palette::filter_commands("", self.workspace_open);
        self.palette_selected = crate::palette::first_enabled_index(&initial).unwrap_or(0);
        if self.overlays.top() != Some(OverlayKind::CommandPalette) {
            let _ = self.overlays.push(OverlayKind::CommandPalette);
        }
        self.overlay_focus.set_controls(3);
    }

    pub(crate) fn close_command_palette(&mut self) {
        if self.overlays.top() == Some(OverlayKind::CommandPalette) {
            let _ = self.overlays.pop();
        }
    }

    pub(crate) fn push_palette_char(&mut self, ch: char) -> bool {
        if self.palette_query.push(ch) {
            let matches =
                crate::palette::filter_commands(self.palette_query.as_str(), self.workspace_open);
            self.palette_selected = crate::palette::first_enabled_index(&matches).unwrap_or(0);
            true
        } else {
            false
        }
    }

    pub(crate) fn pop_palette_char(&mut self) -> bool {
        if self.palette_query.pop() {
            let matches =
                crate::palette::filter_commands(self.palette_query.as_str(), self.workspace_open);
            self.palette_selected = crate::palette::first_enabled_index(&matches).unwrap_or(0);
            true
        } else {
            false
        }
    }

    pub(crate) fn move_palette_selection(&mut self, down: bool, step: usize) {
        let matches =
            crate::palette::filter_commands(self.palette_query.as_str(), self.workspace_open);
        for _ in 0..step.max(1) {
            self.palette_selected =
                crate::palette::next_enabled_index(&matches, self.palette_selected, down);
        }
    }

    pub(crate) fn select_palette_index(&mut self, index: usize) {
        self.palette_selected = index;
    }

    pub(crate) fn push_help_char(&mut self, ch: char) -> bool {
        if self.help_query.push(ch) {
            self.help_scroll = 0;
            true
        } else {
            false
        }
    }

    pub(crate) fn pop_help_char(&mut self) -> bool {
        if self.help_query.pop() {
            self.help_scroll = 0;
            true
        } else {
            false
        }
    }

    pub(crate) fn clear_help_query(&mut self) {
        self.help_query.clear();
        self.help_scroll = 0;
    }

    pub(crate) fn scroll_help(&mut self, down: bool, lines: usize) {
        let max_scroll =
            crate::screens::filter_shortcuts(self.help_query.as_str(), self.current_screen)
                .len()
                .saturating_sub(1);
        self.help_scroll = if down {
            self.help_scroll.saturating_add(lines).min(max_scroll)
        } else {
            self.help_scroll.saturating_sub(lines).min(max_scroll)
        };
    }

    pub(crate) fn set_help_search_focused(&mut self, focused: bool) {
        self.help_search_focused = focused;
    }

    pub(crate) fn cycle_diagnostics_filter(&mut self, forward: bool) {
        self.diagnostics_filter = self.diagnostics_filter.next(forward);
        self.diagnostics_scroll = 0;
    }

    pub(crate) fn set_diagnostics_filter(&mut self, filter: DiagnosticFilter) {
        self.diagnostics_filter = filter;
        self.diagnostics_scroll = 0;
    }

    pub(crate) fn scroll_diagnostics(&mut self, down: bool, lines: usize) {
        let max_scroll = crate::diagnostics::DIAGNOSTIC_CAPACITY.saturating_sub(1);
        self.diagnostics_scroll = if down {
            self.diagnostics_scroll
                .saturating_add(lines)
                .min(max_scroll)
        } else {
            self.diagnostics_scroll
                .saturating_sub(lines)
                .min(max_scroll)
        };
    }

    pub(crate) fn clamp_diagnostics_scroll(&mut self, filtered_count: usize) {
        self.diagnostics_scroll = self
            .diagnostics_scroll
            .min(filtered_count.saturating_sub(1));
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
        let sidebar_available = self.sidebar_width(area_width) > 0
            && !self.focus_mode
            && !self.image_viewer_active
            && chrome_visible;
        let inspector_available =
            self.inspector_visible(area_width) && !self.focus_mode && chrome_visible;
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
        self.sidebar_override = Some(self.sidebar_width(self.terminal_width) == 0);
        self.normalize_shell_focus();
    }

    pub(crate) fn toggle_inspector(&mut self) {
        self.inspector_override = Some(
            !self
                .inspector_override
                .unwrap_or(self.terminal_width >= 136),
        );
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

    pub(crate) fn set_image_size(&mut self, size: ImageSizePreset) {
        self.image_size = size;
    }

    pub(crate) fn cycle_image_size(&mut self, forward: bool) {
        self.image_size = if forward {
            self.image_size.next()
        } else {
            self.image_size.previous()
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
        if self.settings_options_focused {
            let count = settings_option_count(self.settings_category);
            if count > 0 {
                self.settings_selection = if down {
                    (self.settings_selection + 1) % count
                } else {
                    (self.settings_selection + count - 1) % count
                };
            }
        } else {
            self.settings_category = if down {
                (self.settings_category + 1) % 4
            } else {
                (self.settings_category + 3) % 4
            };
            self.settings_selection = default_settings_option(self);
        }
    }

    pub(crate) fn enter_settings_pane(&mut self, into_options: bool) {
        if into_options && settings_option_count(self.settings_category) > 0 {
            self.settings_options_focused = true;
            self.settings_selection = self
                .settings_selection
                .min(settings_option_count(self.settings_category) - 1);
        } else {
            self.settings_options_focused = false;
        }
    }

    pub(crate) fn select_settings_category(&mut self, category: u8) {
        self.settings_category = category.min(3);
        self.settings_options_focused = false;
        self.settings_selection = default_settings_option(self);
    }

    pub(crate) fn select_settings_option(&mut self, category: u8, option: u8) {
        self.settings_category = category.min(3);
        let count = settings_option_count(self.settings_category);
        if count > 0 {
            self.settings_selection = option.min(count - 1);
            self.settings_options_focused = true;
            self.activate_settings_option();
        }
    }

    pub(crate) fn activate_settings_option(&mut self) {
        match self.settings_category {
            0 => match self.settings_selection {
                0 => self.theme = ThemeId::StarlightLibrary,
                1 => self.theme = ThemeId::SakuraDream,
                2 => self.theme = ThemeId::MoonlightArchive,
                3 => self.toggle_symbol_mode(),
                4 => self.cycle_image_size(true),
                _ => {}
            },
            1 => match self.settings_selection {
                0 => self.companion.set_mode(CompanionMode::Expanded),
                1 => self.companion.set_mode(CompanionMode::Compact),
                2 => self.companion.set_mode(CompanionMode::EventOnly),
                3 => self.companion.set_mode(CompanionMode::Hidden),
                _ => {}
            },
            _ => {}
        }
    }

    pub(crate) fn change_settings_value(&mut self, forward: bool) {
        if self.settings_category == 0
            && self.settings_options_focused
            && self.settings_selection == 4
        {
            self.cycle_image_size(forward);
            return;
        }
        if self.settings_options_focused {
            if !forward {
                self.settings_options_focused = false;
            } else {
                self.activate_settings_option();
            }
            return;
        }
        match self.settings_category {
            0 => match self.settings_selection {
                3 => self.toggle_symbol_mode(),
                4 => self.cycle_image_size(forward),
                _ => {
                    self.theme = if forward {
                        self.theme.next()
                    } else {
                        self.theme.previous()
                    };
                    self.settings_selection = default_settings_option(self);
                }
            },
            1 => {
                self.companion.set_mode(if forward {
                    self.companion.mode().next()
                } else {
                    self.companion.mode().previous()
                });
                self.settings_selection = default_settings_option(self);
            }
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
            && self.sidebar_width(self.terminal_width) > 0;
        let inspector_visible =
            chrome_visible && !self.focus_mode && self.inspector_visible(self.terminal_width);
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

const fn settings_option_count(category: u8) -> u8 {
    match category {
        0 => 5,
        1 => 4,
        _ => 0,
    }
}

const fn default_settings_option(state: &AppState) -> u8 {
    match state.settings_category {
        0 => match state.theme {
            ThemeId::StarlightLibrary => 0,
            ThemeId::SakuraDream => 1,
            ThemeId::MoonlightArchive => 2,
        },
        1 => match state.companion.mode() {
            CompanionMode::Expanded => 0,
            CompanionMode::Compact => 1,
            CompanionMode::EventOnly => 2,
            CompanionMode::Hidden => 3,
        },
        _ => 0,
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
        state.navigate_to(Screen::Reviewer);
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

    #[test]
    fn settings_image_size_preset_cycles_through_all_presets() {
        let mut state = AppState::default();
        assert_eq!(state.image_size(), crate::theme::ImageSizePreset::Medium);
        state.navigate_to(Screen::SettingsReportsAndHelp);
        state.select_settings_option(0, 4);
        assert_eq!(state.image_size(), crate::theme::ImageSizePreset::Large);
        state.change_settings_value(true);
        assert_eq!(state.image_size(), crate::theme::ImageSizePreset::Small);
        state.change_settings_value(false);
        assert_eq!(state.image_size(), crate::theme::ImageSizePreset::Large);
        state.change_settings_value(false);
        assert_eq!(state.image_size(), crate::theme::ImageSizePreset::Medium);
    }
}
