//! Screen-specific, truthful empty states for the initial shell.

mod coming_soon;
mod empty_state;
mod help;
mod import_screen;
mod welcome;
mod workspace_form;

pub(crate) use coming_soon::info as coming_soon_info;
pub(crate) use empty_state::empty_state;
pub(crate) use help::{ShortcutStatus, filter_shortcuts, help_summary_with_symbols};
pub(crate) use import_screen::{ImportScreen, picker_label};
#[cfg(windows)]
pub(crate) use welcome::artwork_area_with as welcome_artwork_area_with;
#[cfg(any(windows, test))]
pub(crate) use welcome::artwork_bytes as welcome_artwork_bytes;
pub(crate) use welcome::{
    render_with_size as render_welcome_with_size, render_workspace_form, welcome_layout_with,
    workspace_form_inner, workspace_form_panel,
};
#[cfg(test)]
pub(crate) use workspace_form::OpenedWorkspace;
pub(crate) use workspace_form::{WorkspaceForm, WorkspaceFormSnapshot};
