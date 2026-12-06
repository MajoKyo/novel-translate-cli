use crate::navigation::Screen;
use crate::navigation::TopbarGroup;
use crate::overlay::OverlayKind;
use crate::state::{AppState, ShellFocus};
use crossterm::event::{Event, KeyCode, KeyEventKind, KeyModifiers};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum UiAction {
    None,
    Shutdown,
}

/// A higher-priority interaction layer can consume an event before shell routing.
pub(crate) trait EventLayer {
    fn handle_event(&mut self, event: &Event) -> bool;
}

pub(crate) fn dispatch_event(
    state: &mut AppState,
    event: &Event,
    modal: Option<&mut dyn EventLayer>,
    focused_control: Option<&mut dyn EventLayer>,
) -> UiAction {
    if is_shutdown_request(event) {
        return UiAction::Shutdown;
    }

    if !state.terminal_size_supported() {
        return UiAction::None;
    }

    if let Some(top) = state.overlays().top() {
        match top {
            OverlayKind::Help => handle_help_overlay_event(state, event),
            OverlayKind::CommandPalette => handle_palette_overlay_event(state, event),
            OverlayKind::Modal => {}
        }
        return UiAction::None;
    }

    if let Some(modal) = modal {
        // An open modal owns the event even when it has no action for that key.
        modal.handle_event(event);
        return UiAction::None;
    }

    if let Event::Key(key) = event
        && key.kind == KeyEventKind::Press
        && key.code == KeyCode::F(1)
        && key.modifiers == KeyModifiers::NONE
    {
        state.open_help();
        return UiAction::None;
    }

    if let Event::Key(key) = event
        && key.kind == KeyEventKind::Press
        && (key.code == KeyCode::F(3) && key.modifiers == KeyModifiers::NONE
            || matches!(key.code, KeyCode::Char('c' | 'C')) && key.modifiers == KeyModifiers::ALT)
    {
        state.cycle_companion_mode();
        return UiAction::None;
    }

    if let Event::Key(key) = event
        && key.kind == KeyEventKind::Press
        && matches!(key.code, KeyCode::Char('p' | 'P'))
        && key.modifiers == KeyModifiers::CONTROL
    {
        state.open_command_palette();
        return UiAction::None;
    }

    if state.current_screen() == Screen::Help
        && state.help_search_focused()
        && let Event::Key(key) = event
        && matches!(key.kind, KeyEventKind::Press | KeyEventKind::Repeat)
    {
        match (key.code, key.modifiers) {
            (KeyCode::Esc, KeyModifiers::NONE) => {
                state.clear_help_query();
                state.set_help_search_focused(false);
            }
            (KeyCode::Enter, KeyModifiers::NONE) => state.set_help_search_focused(false),
            (KeyCode::Backspace, KeyModifiers::NONE) => {
                state.pop_help_char();
            }
            (KeyCode::Up, KeyModifiers::NONE) => state.scroll_help(false, 1),
            (KeyCode::Down, KeyModifiers::NONE) => state.scroll_help(true, 1),
            (KeyCode::Char(ch), KeyModifiers::NONE | KeyModifiers::SHIFT) => {
                state.push_help_char(ch);
            }
            _ => {}
        }
        return UiAction::None;
    }

    if let Some(control) = focused_control
        && control.handle_event(event)
    {
        return UiAction::None;
    }

    if state.text_input_active() {
        return UiAction::None;
    }

    if let Event::Key(key) = event
        && matches!(key.kind, KeyEventKind::Press | KeyEventKind::Repeat)
        && (key.modifiers == KeyModifiers::NONE
            || (state.has_workspace_controls() && key.modifiers == KeyModifiers::CONTROL))
    {
        match key.code {
            KeyCode::PageUp if state.can_scroll_up() => {
                state.scroll_page(false);
                return UiAction::None;
            }
            KeyCode::PageDown if state.can_scroll_down() => {
                state.scroll_page(true);
                return UiAction::None;
            }
            _ => {}
        }
    }

    let Event::Key(key) = event else {
        return UiAction::None;
    };

    if key.code == KeyCode::Tab || key.code == KeyCode::BackTab {
        if key.kind != KeyEventKind::Press
            || (key.modifiers != KeyModifiers::NONE && key.modifiers != KeyModifiers::SHIFT)
        {
            return UiAction::None;
        }
        let reverse = key.code == KeyCode::BackTab || key.modifiers == KeyModifiers::SHIFT;
        state.cycle_shell_focus(reverse, state.terminal_size().0);
        return UiAction::None;
    }

    if !matches!(key.kind, KeyEventKind::Press | KeyEventKind::Repeat) {
        return UiAction::None;
    }

    match (key.code, key.modifiers) {
        (KeyCode::F(10), KeyModifiers::NONE) => {
            if state.current_screen() == Screen::SettingsReportsAndHelp {
                state.close_settings();
            } else {
                state.open_settings();
            }
            return UiAction::None;
        }
        (KeyCode::F(11), KeyModifiers::NONE) => {
            state.toggle_focus_mode();
            return UiAction::None;
        }
        (KeyCode::Char('b' | 'B'), KeyModifiers::CONTROL) => {
            state.toggle_sidebar();
            return UiAction::None;
        }
        (KeyCode::Char('i' | 'I'), KeyModifiers::CONTROL) => {
            state.toggle_inspector();
            return UiAction::None;
        }
        (KeyCode::Char('t' | 'T'), KeyModifiers::CONTROL) => {
            state.navigate_to(Screen::Tasks);
            return UiAction::None;
        }
        (KeyCode::Char('d' | 'D'), KeyModifiers::CONTROL) => {
            state.navigate_to(Screen::Diagnostics);
            return UiAction::None;
        }
        (KeyCode::Char(digit @ '1'..='4'), KeyModifiers::NONE | KeyModifiers::ALT)
            if state.workspace_open() =>
        {
            let group = TopbarGroup::ALL[usize::from(digit as u8 - b'1')];
            state.select_group(group);
            return UiAction::None;
        }
        _ => {}
    }

    if key.code == KeyCode::Esc
        && key.modifiers == KeyModifiers::NONE
        && state.current_screen() == Screen::SettingsReportsAndHelp
    {
        state.close_settings();
        return UiAction::None;
    }

    if state.current_screen() == Screen::SettingsReportsAndHelp
        && state.shell_focus() == ShellFocus::Main
    {
        match (key.code, key.modifiers) {
            (KeyCode::Up, KeyModifiers::NONE) => state.change_settings_selection(false),
            (KeyCode::Down, KeyModifiers::NONE) => state.change_settings_selection(true),
            (KeyCode::Left, KeyModifiers::NONE) => state.change_settings_value(false),
            (KeyCode::Right, KeyModifiers::NONE) => {
                if !state.settings_options_focused() && state.settings_category() <= 1 {
                    state.enter_settings_pane(true);
                } else {
                    state.change_settings_value(true);
                }
            }
            (KeyCode::Enter, KeyModifiers::NONE) | (KeyCode::Char(' '), KeyModifiers::NONE) => {
                if !state.settings_options_focused() && state.settings_category() <= 1 {
                    state.enter_settings_pane(true);
                } else {
                    state.activate_settings_option();
                }
            }
            _ => return UiAction::None,
        }
        return UiAction::None;
    }

    if state.current_screen() == Screen::Diagnostics && state.shell_focus() == ShellFocus::Main {
        match (key.code, key.modifiers) {
            (KeyCode::Left, KeyModifiers::NONE) => {
                state.cycle_diagnostics_filter(false);
                return UiAction::None;
            }
            (KeyCode::Right, KeyModifiers::NONE)
            | (KeyCode::Char('f' | 'F'), KeyModifiers::NONE) => {
                state.cycle_diagnostics_filter(true);
                return UiAction::None;
            }
            (KeyCode::Up, KeyModifiers::NONE) => {
                state.scroll_diagnostics(false, 1);
                return UiAction::None;
            }
            (KeyCode::Down, KeyModifiers::NONE) => {
                state.scroll_diagnostics(true, 1);
                return UiAction::None;
            }
            (KeyCode::PageUp, KeyModifiers::NONE) => {
                state.scroll_diagnostics(false, 5);
                return UiAction::None;
            }
            (KeyCode::PageDown, KeyModifiers::NONE) => {
                state.scroll_diagnostics(true, 5);
                return UiAction::None;
            }
            _ => {}
        }
    }

    if state.current_screen() == Screen::Help && state.shell_focus() == ShellFocus::Main {
        match (key.code, key.modifiers) {
            (KeyCode::Char('/'), KeyModifiers::NONE) => {
                state.set_help_search_focused(true);
                return UiAction::None;
            }
            (KeyCode::Up, KeyModifiers::NONE) => {
                state.scroll_help(false, 1);
                return UiAction::None;
            }
            (KeyCode::Down, KeyModifiers::NONE) => {
                state.scroll_help(true, 1);
                return UiAction::None;
            }
            (KeyCode::PageUp, KeyModifiers::NONE) => {
                state.scroll_help(false, 5);
                return UiAction::None;
            }
            (KeyCode::PageDown, KeyModifiers::NONE) => {
                state.scroll_help(true, 5);
                return UiAction::None;
            }
            _ => {}
        }
    }

    if key.code == KeyCode::Esc && key.modifiers == KeyModifiers::NONE {
        if state.current_screen() == Screen::WorkspaceForm {
            state.close_workspace_form();
        } else {
            state.navigate_to(if state.workspace_open() {
                Screen::Overview
            } else {
                Screen::Welcome
            });
        }
        return UiAction::None;
    }

    match (state.shell_focus(), key.code, key.modifiers) {
        (ShellFocus::Topbar, KeyCode::Left, KeyModifiers::NONE) => state.cycle_group(false),
        (ShellFocus::Topbar, KeyCode::Right, KeyModifiers::NONE) => state.cycle_group(true),
        (ShellFocus::Sidebar, KeyCode::Up, KeyModifiers::NONE) => state.move_group_selection(false),
        (ShellFocus::Sidebar, KeyCode::Down, KeyModifiers::NONE) => {
            state.move_group_selection(true)
        }
        (ShellFocus::Sidebar, KeyCode::Enter, KeyModifiers::NONE) => {
            state.navigate_to(state.selected_screen());
        }
        (ShellFocus::Topbar, KeyCode::Enter, KeyModifiers::NONE) => {
            state.select_group(state.active_group());
        }
        (ShellFocus::StatusBar, KeyCode::Enter, KeyModifiers::NONE) => {
            state.navigate_to(Screen::Tasks);
        }
        (_, KeyCode::PageUp, KeyModifiers::NONE) if state.can_scroll_up() => {
            state.scroll_page(false)
        }
        (_, KeyCode::PageDown, KeyModifiers::NONE) if state.can_scroll_down() => {
            state.scroll_page(true)
        }
        _ => {}
    }
    UiAction::None
}

pub(crate) fn is_shutdown_request(event: &Event) -> bool {
    let Event::Key(key) = event else {
        return false;
    };
    key.kind == KeyEventKind::Press
        && matches!(key.code, KeyCode::Char('c') | KeyCode::Char('C'))
        && key.modifiers.contains(KeyModifiers::CONTROL)
        && !key.modifiers.contains(KeyModifiers::ALT)
}

fn handle_help_overlay_event(state: &mut AppState, event: &Event) {
    let Event::Key(key) = event else {
        return;
    };
    if !matches!(key.kind, KeyEventKind::Press | KeyEventKind::Repeat) {
        return;
    }
    match (key.code, key.modifiers) {
        (KeyCode::Esc, KeyModifiers::NONE) | (KeyCode::F(1), KeyModifiers::NONE)
            if key.kind == KeyEventKind::Press =>
        {
            state.close_help();
        }
        (KeyCode::Tab, KeyModifiers::NONE) if key.kind == KeyEventKind::Press => {
            state.cycle_overlay_focus(false);
        }
        (KeyCode::BackTab, KeyModifiers::NONE | KeyModifiers::SHIFT)
        | (KeyCode::Tab, KeyModifiers::SHIFT)
            if key.kind == KeyEventKind::Press =>
        {
            state.cycle_overlay_focus(true);
        }
        (KeyCode::Enter, KeyModifiers::NONE)
            if key.kind == KeyEventKind::Press && state.overlay_focus().focused() == 2 =>
        {
            state.close_help();
        }
        (KeyCode::Up, KeyModifiers::NONE) => state.scroll_help(false, 1),
        (KeyCode::Down, KeyModifiers::NONE) => state.scroll_help(true, 1),
        (KeyCode::PageUp, KeyModifiers::NONE) => state.scroll_help(false, 5),
        (KeyCode::PageDown, KeyModifiers::NONE) => state.scroll_help(true, 5),
        (KeyCode::Backspace, KeyModifiers::NONE) => {
            state.pop_help_char();
        }
        (KeyCode::Char(ch), KeyModifiers::NONE | KeyModifiers::SHIFT) => {
            state.push_help_char(ch);
        }
        _ => {}
    }
}

fn handle_palette_overlay_event(state: &mut AppState, event: &Event) {
    let Event::Key(key) = event else {
        return;
    };
    if !matches!(key.kind, KeyEventKind::Press | KeyEventKind::Repeat) {
        return;
    }
    match (key.code, key.modifiers) {
        (KeyCode::Esc, KeyModifiers::NONE) if key.kind == KeyEventKind::Press => {
            state.close_command_palette();
        }
        (KeyCode::Char('p' | 'P'), KeyModifiers::CONTROL) if key.kind == KeyEventKind::Press => {
            state.close_command_palette();
        }
        (KeyCode::Tab, KeyModifiers::NONE) if key.kind == KeyEventKind::Press => {
            state.cycle_overlay_focus(false);
        }
        (KeyCode::BackTab, KeyModifiers::NONE | KeyModifiers::SHIFT)
        | (KeyCode::Tab, KeyModifiers::SHIFT)
            if key.kind == KeyEventKind::Press =>
        {
            state.cycle_overlay_focus(true);
        }
        (KeyCode::Up, KeyModifiers::NONE) => state.move_palette_selection(false, 1),
        (KeyCode::Down, KeyModifiers::NONE) => state.move_palette_selection(true, 1),
        (KeyCode::PageUp, KeyModifiers::NONE) => state.move_palette_selection(false, 5),
        (KeyCode::PageDown, KeyModifiers::NONE) => state.move_palette_selection(true, 5),
        (KeyCode::Backspace, KeyModifiers::NONE) => {
            state.pop_palette_char();
        }
        (KeyCode::Enter, KeyModifiers::NONE) if key.kind == KeyEventKind::Press => {
            if state.overlay_focus().focused() == 2 {
                state.close_command_palette();
                return;
            }
            let matches =
                crate::palette::filter_commands(state.palette_query(), state.workspace_open());
            if let Some(entry) = matches.get(state.palette_selected())
                && entry.enabled
            {
                crate::palette::apply_palette_command(state, entry.command.id);
            }
        }
        (KeyCode::Char(ch), KeyModifiers::NONE | KeyModifiers::SHIFT) => {
            state.push_palette_char(ch);
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::{EventLayer, UiAction, dispatch_event};
    use crate::companion::CompanionMode;
    use crate::navigation::Screen;
    use crate::state::{AppState, ShellFocus};
    use crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

    fn key(code: KeyCode, modifiers: KeyModifiers) -> Event {
        Event::Key(KeyEvent::new_with_kind(
            code,
            modifiers,
            KeyEventKind::Press,
        ))
    }

    fn repeated_key(code: KeyCode, modifiers: KeyModifiers) -> Event {
        Event::Key(KeyEvent::new_with_kind(
            code,
            modifiers,
            KeyEventKind::Repeat,
        ))
    }

    fn workspace_state(screen: Screen) -> AppState {
        let mut state = AppState::default();
        state.set_workspace_open(true);
        state.set_terminal_size(160, 45);
        state.navigate_to(screen);
        state
    }

    #[test]
    fn sidebar_arrows_select_and_enter_opens_a_route() {
        let mut state = workspace_state(Screen::Overview);
        state.set_shell_focus(ShellFocus::Sidebar);
        dispatch_event(
            &mut state,
            &key(KeyCode::Down, KeyModifiers::NONE),
            None,
            None,
        );
        assert_eq!(state.selected_screen(), Screen::VolumesAndChapters);
        assert_eq!(state.current_screen(), Screen::Overview);
        dispatch_event(
            &mut state,
            &key(KeyCode::Enter, KeyModifiers::NONE),
            None,
            None,
        );
        assert_eq!(state.current_screen(), Screen::VolumesAndChapters);
    }

    #[test]
    fn number_keys_switch_the_four_topbar_groups() {
        let mut state = workspace_state(Screen::Overview);
        for (key_code, expected_screen) in [
            ('1', Screen::Overview),
            ('2', Screen::JapaneseVietnameseEditor),
            ('3', Screen::SkillsAndContext),
            ('4', Screen::ImagesAndExport),
        ] {
            dispatch_event(
                &mut state,
                &key(KeyCode::Char(key_code), KeyModifiers::NONE),
                None,
                None,
            );
            assert_eq!(state.current_screen(), expected_screen);
        }
    }

    #[test]
    fn sidebar_selection_wraps_within_the_active_group() {
        let mut state = workspace_state(Screen::Overview);
        state.set_shell_focus(ShellFocus::Sidebar);
        dispatch_event(
            &mut state,
            &key(KeyCode::Up, KeyModifiers::NONE),
            None,
            None,
        );
        assert_eq!(state.selected_screen(), Screen::ImportEpub);
        dispatch_event(
            &mut state,
            &key(KeyCode::Down, KeyModifiers::NONE),
            None,
            None,
        );
        assert_eq!(state.selected_screen(), Screen::Overview);
    }

    #[test]
    fn tab_and_shift_tab_cycle_only_visible_shell_regions() {
        let mut state = workspace_state(Screen::Overview);
        assert_eq!(state.shell_focus(), ShellFocus::Main);
        dispatch_event(
            &mut state,
            &key(KeyCode::Tab, KeyModifiers::NONE),
            None,
            None,
        );
        assert_eq!(state.shell_focus(), ShellFocus::StatusBar);
        dispatch_event(
            &mut state,
            &key(KeyCode::Tab, KeyModifiers::NONE),
            None,
            None,
        );
        assert_eq!(state.shell_focus(), ShellFocus::Topbar);
        dispatch_event(
            &mut state,
            &key(KeyCode::BackTab, KeyModifiers::SHIFT),
            None,
            None,
        );
        assert_eq!(state.shell_focus(), ShellFocus::StatusBar);
        dispatch_event(
            &mut state,
            &key(KeyCode::Esc, KeyModifiers::NONE),
            None,
            None,
        );
        assert_eq!(state.current_screen(), Screen::Overview);
    }

    #[test]
    fn focus_cycles_preserve_the_open_route_and_selected_position() {
        let mut state = workspace_state(Screen::VolumesAndChapters);
        state.set_shell_focus(ShellFocus::Sidebar);
        state.move_group_selection(true);
        let selected = state.selected_screen();
        dispatch_event(
            &mut state,
            &key(KeyCode::Tab, KeyModifiers::NONE),
            None,
            None,
        );
        dispatch_event(
            &mut state,
            &key(KeyCode::Tab, KeyModifiers::NONE),
            None,
            None,
        );
        assert_eq!(state.current_screen(), Screen::VolumesAndChapters);
        assert_eq!(state.selected_screen(), selected);
        assert_eq!(state.shell_focus(), ShellFocus::StatusBar);
    }

    #[test]
    fn f3_and_alt_c_cycle_companion_without_claiming_f2() {
        let mut state = workspace_state(Screen::VolumesAndChapters);
        assert_eq!(state.companion().mode(), CompanionMode::Compact);
        dispatch_event(
            &mut state,
            &key(KeyCode::F(3), KeyModifiers::NONE),
            None,
            None,
        );
        assert_eq!(state.companion().mode(), CompanionMode::Expanded);
        dispatch_event(
            &mut state,
            &key(KeyCode::Char('c'), KeyModifiers::ALT),
            None,
            None,
        );
        assert_eq!(state.companion().mode(), CompanionMode::EventOnly);
        dispatch_event(
            &mut state,
            &key(KeyCode::F(2), KeyModifiers::NONE),
            None,
            None,
        );
        assert_eq!(state.companion().mode(), CompanionMode::EventOnly);
        dispatch_event(
            &mut state,
            &key(KeyCode::F(3), KeyModifiers::NONE),
            None,
            None,
        );
        assert_eq!(state.companion().mode(), CompanionMode::Hidden);
        dispatch_event(
            &mut state,
            &key(KeyCode::F(3), KeyModifiers::NONE),
            None,
            None,
        );
        assert_eq!(state.companion().mode(), CompanionMode::Compact);

        struct Consume;
        impl EventLayer for Consume {
            fn handle_event(&mut self, _event: &Event) -> bool {
                true
            }
        }
        let mut focused_control = Consume;
        dispatch_event(
            &mut state,
            &key(KeyCode::F(3), KeyModifiers::NONE),
            None,
            Some(&mut focused_control),
        );
        assert_eq!(state.companion().mode(), CompanionMode::Expanded);
    }

    #[test]
    fn settings_escape_restores_the_route_that_opened_settings() {
        let mut state = workspace_state(Screen::VolumesAndChapters);
        dispatch_event(
            &mut state,
            &key(KeyCode::F(10), KeyModifiers::NONE),
            None,
            None,
        );
        assert_eq!(state.current_screen(), Screen::SettingsReportsAndHelp);
        dispatch_event(
            &mut state,
            &key(KeyCode::F(10), KeyModifiers::NONE),
            None,
            None,
        );
        assert_eq!(state.current_screen(), Screen::VolumesAndChapters);
        dispatch_event(
            &mut state,
            &key(KeyCode::F(10), KeyModifiers::NONE),
            None,
            None,
        );
        assert_eq!(state.current_screen(), Screen::SettingsReportsAndHelp);
        dispatch_event(
            &mut state,
            &key(KeyCode::Esc, KeyModifiers::NONE),
            None,
            None,
        );
        assert_eq!(state.current_screen(), Screen::VolumesAndChapters);
    }

    #[test]
    fn topbar_arrows_keep_focus_on_the_topbar_while_groups_cycle() {
        let mut state = workspace_state(Screen::Overview);
        state.set_shell_focus(ShellFocus::Topbar);
        for _ in 0..3 {
            dispatch_event(
                &mut state,
                &key(KeyCode::Right, KeyModifiers::NONE),
                None,
                None,
            );
            assert_eq!(state.shell_focus(), ShellFocus::Topbar);
        }
        assert_eq!(
            state.active_group(),
            crate::navigation::TopbarGroup::Publishing
        );
    }

    #[test]
    fn tc24_text_input_guard_keeps_global_routes_behind_the_focused_field() {
        let mut state = workspace_state(Screen::Overview);
        state.set_text_input_active(true);
        dispatch_event(
            &mut state,
            &key(KeyCode::F(10), KeyModifiers::NONE),
            None,
            None,
        );
        assert_eq!(state.current_screen(), Screen::Overview);

        dispatch_event(
            &mut state,
            &key(KeyCode::F(3), KeyModifiers::NONE),
            None,
            None,
        );
        assert_eq!(state.companion().mode(), CompanionMode::Expanded);
        state.set_text_input_active(false);
        dispatch_event(
            &mut state,
            &key(KeyCode::F(10), KeyModifiers::NONE),
            None,
            None,
        );
        assert_eq!(state.current_screen(), Screen::SettingsReportsAndHelp);
    }

    #[test]
    fn ctrl_alt_c_is_not_a_global_shutdown_request() {
        let mut state = AppState::default();

        assert_eq!(
            dispatch_event(
                &mut state,
                &key(
                    KeyCode::Char('c'),
                    KeyModifiers::CONTROL | KeyModifiers::ALT,
                ),
                None,
                None,
            ),
            UiAction::None
        );
        assert_eq!(state.current_screen(), Screen::Welcome);
    }

    #[test]
    fn ctrl_c_is_still_a_global_shutdown_request() {
        let mut state = AppState::default();
        assert_eq!(
            dispatch_event(
                &mut state,
                &key(KeyCode::Char('c'), KeyModifiers::CONTROL),
                None,
                None,
            ),
            UiAction::Shutdown
        );
    }

    #[test]
    fn f1_opens_context_help_and_escape_restores_route_selection_and_focus() {
        let mut state = AppState::default();
        dispatch_event(
            &mut state,
            &key(KeyCode::Down, KeyModifiers::NONE),
            None,
            None,
        );
        dispatch_event(
            &mut state,
            &key(KeyCode::Enter, KeyModifiers::NONE),
            None,
            None,
        );
        dispatch_event(
            &mut state,
            &key(KeyCode::Tab, KeyModifiers::NONE),
            None,
            None,
        );
        let before = state;
        let mut control = ProbeLayer {
            consumes: true,
            ..ProbeLayer::default()
        };

        assert_eq!(
            dispatch_event(
                &mut state,
                &key(KeyCode::F(1), KeyModifiers::NONE),
                None,
                Some(&mut control)
            ),
            UiAction::None
        );
        assert_eq!(control.calls, 0);
        assert!(state.help_open());
        assert_eq!(state.current_screen(), before.current_screen());
        assert_eq!(state.selected_screen(), before.selected_screen());
        assert_eq!(state.focus_region(), before.focus_region());

        dispatch_event(
            &mut state,
            &key(KeyCode::Tab, KeyModifiers::NONE),
            None,
            Some(&mut control),
        );
        assert_eq!(state.overlay_focus().focused(), 1);
        dispatch_event(
            &mut state,
            &key(KeyCode::BackTab, KeyModifiers::SHIFT),
            None,
            Some(&mut control),
        );
        assert_eq!(state.overlay_focus().focused(), 0);

        assert_eq!(
            dispatch_event(
                &mut state,
                &repeated_key(KeyCode::F(1), KeyModifiers::NONE),
                None,
                Some(&mut control),
            ),
            UiAction::None
        );
        assert!(state.help_open());
        dispatch_event(
            &mut state,
            &repeated_key(KeyCode::Esc, KeyModifiers::NONE),
            None,
            Some(&mut control),
        );
        assert!(state.help_open());

        assert_eq!(
            dispatch_event(
                &mut state,
                &key(KeyCode::Esc, KeyModifiers::NONE),
                None,
                Some(&mut control)
            ),
            UiAction::None
        );
        assert!(!state.help_open());
        assert_eq!(state.current_screen(), before.current_screen());
        assert_eq!(state.selected_screen(), before.selected_screen());
        assert_eq!(state.focus_region(), before.focus_region());
        assert_eq!(control.calls, 0);
    }

    #[test]
    fn help_owns_events_and_prevents_leak_to_focused_control() {
        let mut state = AppState::default();
        state.navigate_to(Screen::VolumesAndChapters);
        dispatch_event(
            &mut state,
            &key(KeyCode::F(1), KeyModifiers::NONE),
            None,
            None,
        );
        let mut control = ProbeLayer {
            consumes: true,
            ..ProbeLayer::default()
        };

        for event in [
            key(KeyCode::Enter, KeyModifiers::NONE),
            key(KeyCode::PageDown, KeyModifiers::NONE),
            key(KeyCode::Char('x'), KeyModifiers::NONE),
            Event::Resize(120, 30),
            Event::Mouse(crossterm::event::MouseEvent {
                kind: crossterm::event::MouseEventKind::Down(crossterm::event::MouseButton::Left),
                column: 2,
                row: 2,
                modifiers: KeyModifiers::NONE,
            }),
            repeated_key(KeyCode::Esc, KeyModifiers::NONE),
        ] {
            assert_eq!(
                dispatch_event(&mut state, &event, None, Some(&mut control)),
                UiAction::None
            );
            assert!(state.help_open());
            assert_eq!(state.current_screen(), Screen::VolumesAndChapters);
        }
        assert_eq!(control.calls, 0);

        dispatch_event(
            &mut state,
            &key(KeyCode::Esc, KeyModifiers::NONE),
            None,
            Some(&mut control),
        );
        assert!(!state.help_open());
        assert_eq!(state.current_screen(), Screen::VolumesAndChapters);
        assert_eq!(control.calls, 0);
    }

    #[test]
    fn page_up_and_page_down_scroll_without_changing_route_focus_or_selection() {
        let mut state = AppState::default();
        state.navigate_to(Screen::VolumesAndChapters);
        state.move_selection(true);
        state.cycle_focus(false);
        state.set_scroll_metrics(5, 12);
        let before = state;

        assert_eq!(
            dispatch_event(
                &mut state,
                &key(KeyCode::PageDown, KeyModifiers::NONE),
                None,
                None,
            ),
            UiAction::None
        );
        assert_eq!(state.scroll_offset(), 5);
        assert_eq!(state.current_screen(), before.current_screen());
        assert_eq!(state.selected_screen(), before.selected_screen());
        assert_eq!(state.focus_region(), before.focus_region());

        dispatch_event(
            &mut state,
            &repeated_key(KeyCode::PageDown, KeyModifiers::NONE),
            None,
            None,
        );
        assert_eq!(state.scroll_offset(), 10);
        dispatch_event(
            &mut state,
            &key(KeyCode::PageDown, KeyModifiers::NONE),
            None,
            None,
        );
        assert_eq!(state.scroll_offset(), 12);
        assert!(!state.can_scroll_down());

        dispatch_event(
            &mut state,
            &key(KeyCode::PageUp, KeyModifiers::NONE),
            None,
            None,
        );
        assert_eq!(state.scroll_offset(), 7);
        assert!(state.can_scroll_up());

        state.set_scroll_metrics(4, 3);
        assert_eq!(state.scroll_offset(), 3);
        state.set_scroll_metrics(4, 20);
        assert_eq!(state.scroll_offset(), 7);
        state.set_scroll_metrics(4, 0);
        assert_eq!(state.scroll_offset(), 0);
        assert!(!state.can_scroll_up());
        assert!(!state.can_scroll_down());
        dispatch_event(
            &mut state,
            &key(KeyCode::PageDown, KeyModifiers::NONE),
            None,
            None,
        );
        assert_eq!(state.scroll_offset(), 0);
        state.set_scroll_metrics(4, 20);
        assert_eq!(state.scroll_offset(), 7);

        state.set_scroll_metrics(4, 8);
        state.scroll_page(true);
        let route_offset = state.scroll_offset();
        state.navigate_to(Screen::Tasks);
        state.set_scroll_metrics(4, 0);
        assert_eq!(state.scroll_offset(), 0);
        state.navigate_to(Screen::VolumesAndChapters);
        state.set_scroll_metrics(3, 20);
        assert_eq!(state.scroll_offset(), route_offset);
    }

    #[test]
    fn undersized_terminal_suppresses_controls_but_keeps_global_shutdown() {
        for (width, height) in [(79, 24), (80, 23), (1, 1)] {
            let mut state = AppState::default();
            state.set_terminal_size(width, height);

            assert_eq!(
                dispatch_event(
                    &mut state,
                    &key(KeyCode::Down, KeyModifiers::NONE),
                    None,
                    None,
                ),
                UiAction::None
            );
            assert_eq!(state.selected_screen(), Screen::Welcome);
            assert!(!state.help_open());

            assert_eq!(
                dispatch_event(
                    &mut state,
                    &key(KeyCode::F(1), KeyModifiers::NONE),
                    None,
                    None,
                ),
                UiAction::None
            );
            assert!(!state.help_open());
            assert_eq!(
                dispatch_event(
                    &mut state,
                    &key(KeyCode::Char('c'), KeyModifiers::CONTROL),
                    None,
                    None,
                ),
                UiAction::Shutdown
            );

            state.set_terminal_size(80, 24);
            assert_eq!(
                dispatch_event(
                    &mut state,
                    &key(KeyCode::Down, KeyModifiers::NONE),
                    None,
                    None,
                ),
                UiAction::None
            );
            assert_eq!(state.selected_screen(), Screen::Welcome);
        }
    }

    #[derive(Default)]
    struct ProbeLayer {
        calls: usize,
        consumes: bool,
    }

    impl EventLayer for ProbeLayer {
        fn handle_event(&mut self, _event: &Event) -> bool {
            self.calls += 1;
            self.consumes
        }
    }

    #[test]
    fn modal_precedes_input_and_blocks_route_dispatch() {
        let mut state = AppState::default();
        dispatch_event(
            &mut state,
            &key(KeyCode::Down, KeyModifiers::NONE),
            None,
            None,
        );
        let mut modal = ProbeLayer::default();
        let mut input = ProbeLayer {
            consumes: true,
            ..ProbeLayer::default()
        };

        let action = dispatch_event(
            &mut state,
            &key(KeyCode::Enter, KeyModifiers::NONE),
            Some(&mut modal),
            Some(&mut input),
        );

        assert_eq!(action, UiAction::None);
        assert_eq!(modal.calls, 1);
        assert_eq!(input.calls, 0);
        assert_eq!(state.current_screen(), Screen::Welcome);
    }

    #[test]
    fn modal_consumes_f1_without_opening_nested_shell_help() {
        let mut state = AppState::default();
        let mut modal = ProbeLayer {
            consumes: true,
            ..ProbeLayer::default()
        };

        assert_eq!(
            dispatch_event(
                &mut state,
                &key(KeyCode::F(1), KeyModifiers::NONE),
                Some(&mut modal),
                None,
            ),
            UiAction::None
        );
        assert_eq!(modal.calls, 1);
        assert!(!state.help_open());
    }

    #[test]
    fn focused_input_can_consume_enter_without_opening_the_route_behind_it() {
        let mut state = AppState::default();
        dispatch_event(
            &mut state,
            &key(KeyCode::Down, KeyModifiers::NONE),
            None,
            None,
        );
        let mut input = ProbeLayer {
            consumes: true,
            ..ProbeLayer::default()
        };

        for event in [
            key(KeyCode::Char(' '), KeyModifiers::NONE),
            key(KeyCode::Enter, KeyModifiers::NONE),
            key(KeyCode::Char('x'), KeyModifiers::NONE),
        ] {
            let action = dispatch_event(&mut state, &event, None, Some(&mut input));

            assert_eq!(action, UiAction::None);
            assert_eq!(state.current_screen(), Screen::Welcome);
        }
        assert_eq!(input.calls, 3);
    }

    #[test]
    fn tc27_command_palette_traps_focus_input_and_executes_commands() {
        let mut state = workspace_state(Screen::Overview);
        dispatch_event(
            &mut state,
            &key(KeyCode::Char('p'), KeyModifiers::CONTROL),
            None,
            None,
        );
        assert!(state.command_palette_open());
        assert!(state.text_input_active());

        // Single-key shortcuts and Tab must stay inside the Command Palette overlay.
        dispatch_event(
            &mut state,
            &key(KeyCode::Char('1'), KeyModifiers::NONE),
            None,
            None,
        );
        assert_eq!(state.palette_query(), "1");
        assert_eq!(state.current_screen(), Screen::Overview);

        dispatch_event(
            &mut state,
            &key(KeyCode::Backspace, KeyModifiers::NONE),
            None,
            None,
        );
        for ch in "bao cao".chars() {
            dispatch_event(
                &mut state,
                &key(KeyCode::Char(ch), KeyModifiers::NONE),
                None,
                None,
            );
        }
        assert_eq!(state.palette_query(), "bao cao");
        dispatch_event(
            &mut state,
            &key(KeyCode::Tab, KeyModifiers::NONE),
            None,
            None,
        );
        assert_eq!(state.overlay_focus().focused(), 1);
        dispatch_event(
            &mut state,
            &key(KeyCode::Enter, KeyModifiers::NONE),
            None,
            None,
        );
        assert!(!state.command_palette_open());
        assert_eq!(state.current_screen(), Screen::Diagnostics);
    }

    #[test]
    fn tc27_help_overlay_filters_shortcuts_without_leaking_keys_underneath() {
        let mut state = workspace_state(Screen::VolumesAndChapters);
        dispatch_event(
            &mut state,
            &key(KeyCode::F(1), KeyModifiers::NONE),
            None,
            None,
        );
        assert!(state.help_open());
        assert!(state.text_input_active());

        dispatch_event(
            &mut state,
            &key(KeyCode::Char('F'), KeyModifiers::SHIFT),
            None,
            None,
        );
        dispatch_event(
            &mut state,
            &key(KeyCode::Char('2'), KeyModifiers::NONE),
            None,
            None,
        );
        assert_eq!(state.help_query(), "F2");
        assert_eq!(state.current_screen(), Screen::VolumesAndChapters);

        dispatch_event(
            &mut state,
            &key(KeyCode::Tab, KeyModifiers::NONE),
            None,
            None,
        );
        assert_eq!(state.overlay_focus().focused(), 1);
        dispatch_event(
            &mut state,
            &key(KeyCode::Esc, KeyModifiers::NONE),
            None,
            None,
        );
        assert!(!state.help_open());
        assert_eq!(state.current_screen(), Screen::VolumesAndChapters);
    }

    #[test]
    fn tc27_settings_two_column_and_diagnostics_filter_work_cleanly() {
        let mut state = workspace_state(Screen::VolumesAndChapters);
        dispatch_event(
            &mut state,
            &key(KeyCode::F(10), KeyModifiers::NONE),
            None,
            None,
        );
        assert_eq!(state.current_screen(), Screen::SettingsReportsAndHelp);
        // Move down to Shaula Companion category, enter right pane, pick Event-only.
        dispatch_event(
            &mut state,
            &key(KeyCode::Down, KeyModifiers::NONE),
            None,
            None,
        );
        assert_eq!(state.settings_category(), 1);
        dispatch_event(
            &mut state,
            &key(KeyCode::Enter, KeyModifiers::NONE),
            None,
            None,
        );
        assert!(state.settings_options_focused());
        dispatch_event(
            &mut state,
            &key(KeyCode::Down, KeyModifiers::NONE),
            None,
            None,
        );
        dispatch_event(
            &mut state,
            &key(KeyCode::Enter, KeyModifiers::NONE),
            None,
            None,
        );
        assert_eq!(state.companion().mode(), CompanionMode::EventOnly);
        dispatch_event(
            &mut state,
            &key(KeyCode::Esc, KeyModifiers::NONE),
            None,
            None,
        );
        assert_eq!(state.current_screen(), Screen::VolumesAndChapters);

        dispatch_event(
            &mut state,
            &key(KeyCode::Char('d'), KeyModifiers::CONTROL),
            None,
            None,
        );
        assert_eq!(state.current_screen(), Screen::Diagnostics);
        assert_eq!(
            state.diagnostics_filter(),
            crate::diagnostics::DiagnosticFilter::All
        );
        dispatch_event(
            &mut state,
            &key(KeyCode::Char('f'), KeyModifiers::NONE),
            None,
            None,
        );
        assert_eq!(
            state.diagnostics_filter(),
            crate::diagnostics::DiagnosticFilter::Info
        );
    }

    #[test]
    fn cp15_b03_topbar_and_sidebar_navigation_work_from_settings_diagnostics_and_help() {
        for screen in [
            Screen::SettingsReportsAndHelp,
            Screen::Diagnostics,
            Screen::Help,
        ] {
            let mut state = workspace_state(screen);
            let before_filter = state.diagnostics_filter();
            state.set_shell_focus(ShellFocus::Topbar);
            let group_before = state.active_group();
            dispatch_event(
                &mut state,
                &key(KeyCode::Left, KeyModifiers::NONE),
                None,
                None,
            );
            assert_eq!(
                state.diagnostics_filter(),
                before_filter,
                "Topbar Left from {screen:?} must never mutate Diagnostics filter"
            );
            assert_ne!(
                state.active_group(),
                group_before,
                "Topbar Left from {screen:?} must cycle TopbarGroup"
            );

            // Restore and verify Sidebar Up/Down + Enter navigation still works cleanly.
            state.navigate_to(screen);
            state.set_shell_focus(ShellFocus::Sidebar);
            state.select_group(crate::navigation::TopbarGroup::Library);
            state.set_shell_focus(ShellFocus::Sidebar);
            dispatch_event(
                &mut state,
                &key(KeyCode::Down, KeyModifiers::NONE),
                None,
                None,
            );
            dispatch_event(
                &mut state,
                &key(KeyCode::Enter, KeyModifiers::NONE),
                None,
                None,
            );
            assert_ne!(state.current_screen(), Screen::Diagnostics);
            assert_eq!(state.shell_focus(), ShellFocus::Main);
        }
    }
}
