//! Terminal lifecycle and the Phase 01 presentation shell live here.

mod book_browser;
#[path = "import_commands/reading.rs"]
pub mod book_reading;
mod companion;
mod cover_images;
mod diagnostics;
pub mod editor;
mod error;
pub mod image_actions;
pub mod image_viewer;
mod import_commands;
mod input;
mod navigation;
mod overlay;
mod palette;
mod rendering;
mod screens;
mod state;
mod terminal;
mod theme;
mod ui_prefs;
#[cfg(windows)]
mod windows_input;
mod workspace;

pub use diagnostics::{
    DIAGNOSTIC_CAPACITY, DiagnosticComponent, DiagnosticEvent, DiagnosticFinalError,
    DiagnosticRecord, DiagnosticSeverity, DiagnosticSnapshot, DiagnosticStore,
};
pub use editor::{
    EditorChapterSeed, EditorCommands, EditorConfirmSyncRequest, EditorRubySpan, EditorSaveError,
    EditorSaveOutcome, EditorSaveRequest, EditorUnitView, EditorVolumeData,
};
pub use error::{TuiError, TuiErrorKind};
pub use import_commands::{
    BookCatalog, BookChange, BookCoverData, BookCoverDeclaration, BookCoverFailure,
    BookCoverResolution, BookEdit, BookError, BookPosition, BookSource, BookSummary, BookVersion,
    BookView, BookWorkspace, ClassificationTarget, VolumeCommands,
};
pub use terminal::run_shell;
pub use terminal::run_shell_with_editor_and_diagnostics;
pub use terminal::run_shell_with_images;
pub use terminal::run_shell_with_images_and_diagnostics;
pub use terminal::{run_shell_with_volumes, run_shell_with_workspace};
pub use workspace::{FolderPickerError, WorkspaceCommands};
