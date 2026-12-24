mod approval_store;
mod dependency_store;
mod generation;
mod immutable_store;
mod import;
mod markdown_sync;
mod migration;
mod outbox;
mod revision_codec;
mod revision_reader;
mod revision_writer;
mod skill_store;
mod source_reuse_store;
mod workspace;

pub use approval_store::SqliteApprovalRepository;
pub use dependency_store::SqliteDependencyRepository;
pub use generation::{CurrentGenerationSnapshot, SqliteGenerationReader, SqliteGenerationWriter};
pub use immutable_store::{FileImportSourceStore, FileObjectStore, PinnedImportSource};
pub use import::{
    ImportDigestSink, SqliteVolumeImportReader, VerifiedImportPayload, VolumeImportSnapshot,
    stage_import_payload,
};
pub use revision_reader::{
    RevisionSnapshot, SqliteRevisionReader, SqliteRevisionRepository, read_unit_history_at,
    read_unit_snapshot_at,
};
pub use skill_store::{FileSharedLibraryRegistry, SqliteSeriesSkillRepository};
pub use source_reuse_store::SqliteSourceReuseRepository;
pub use workspace::SqliteWorkspaceRepository;
