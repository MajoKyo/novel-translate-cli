//! Pure domain rules are introduced when a current phase has a concrete consumer.

pub mod addressing;
pub mod approval;
pub mod chapter_map;
pub mod context_resolver;
pub mod dependency;
pub mod draft_sync;
pub mod draft_template;
pub mod object;
pub mod revision;
mod sha256;
pub mod skills;

pub mod source_range;
pub mod source_reuse;
pub mod source_scope;
pub mod volume_import;
pub mod workspace;
