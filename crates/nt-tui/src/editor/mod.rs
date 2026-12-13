//! UI-04 Japanese-Vietnamese Editor screen, async revision saving, and 3-way Markdown sync.

mod commands;
mod render;
mod session;
mod state;

pub(crate) use commands::NoopEditorCommands;
pub use commands::{
    EditorChapterSeed, EditorCommands, EditorConfirmSyncRequest, EditorRubySpan, EditorSaveError,
    EditorSaveOutcome, EditorSaveRequest, EditorUnitView, EditorVolumeData,
};
pub(crate) use render::{handle_editor_click, render_editor_inspector, render_editor_main};
pub use session::{EditorSessionSnapshot, EditorShellSession};
pub(crate) use state::EditorController;
