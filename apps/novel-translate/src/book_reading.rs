//! Read-only, version-bound projections over a verified saved import.
mod content;
mod edit_location;
mod image_catalog;
mod image_source;
mod issues;
mod projection;

pub use image_catalog::{
    BookImageCatalog, BookImageCatalogEntry, CatalogImageId, CoverFailure, CoverResolution,
    ImageUnavailableReason, MAX_SOURCE_IMAGE_BYTES, VersionedImageBytes,
};
pub use image_source::VerifiedBookImage;

use crate::import_codec::{StoredBlockRange, VolumeRecord};
use crate::import_workflow::{ReviewIssue, read_saved_volume};
use nt_application::volume_import::{SeriesId, VolumeId};
use nt_storage::SqliteGenerationReader;
use nt_tui::book_reading::*;
use nt_tui::{BookError, BookVersion, BookWorkspace};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

const MAX_PAGE_UNITS: usize = 512;
const MAX_PAGE_BYTES: usize = 1024 * 1024;
const MAX_ISSUE_PAGE: usize = 100;

#[derive(Default)]
pub struct BookReader {
    // One owner and one current volume. Outlines returned to the UI do not keep
    // the full record alive after the reader switches to another volume.
    cached: Mutex<Option<Arc<CachedBook>>>,
    head: Mutex<Option<HeadReader>>,
    #[cfg(test)]
    loads: std::sync::atomic::AtomicUsize,
    #[cfg(test)]
    head_opens: std::sync::atomic::AtomicUsize,
    #[cfg(test)]
    before_cache: Mutex<Option<Box<dyn FnOnce() + Send>>>,
}

struct HeadReader {
    path: std::path::PathBuf,
    series: SeriesId,
    reader: SqliteGenerationReader,
}

struct CachedBook {
    workspace: BookWorkspace,
    volume: VolumeId,
    record: Option<VolumeRecord>,
    malformed_cover_marker_count: usize,
    outline: Arc<BookOutline>,
    blocks: HashMap<[u8; 32], (usize, usize)>,
    spans: Vec<EntrySpan>,
    occurrences: HashMap<([u8; 32], u32), BookImageUseId>,
    owners: HashMap<[u8; 32], Vec<SourceOwner>>,
    issues: Vec<ReviewIssue>,
}

#[derive(Clone, Copy)]
struct EntrySpan {
    row: usize,
    start: u64,
    end: u64,
}

#[derive(Clone, Copy)]
struct SourceOwner {
    start: u32,
    end: u32,
    entry: BookEntryId,
    relative: u64,
}

impl CachedBook {
    fn owner(&self, source: &BookSourceLocation) -> Option<(BookEntryId, u64)> {
        let block = source.block?;
        let offset = source.start?;
        let owners = self.owners.get(block.as_bytes())?;
        let index = owners
            .partition_point(|owner| owner.start <= offset)
            .checked_sub(1)?;
        let owner = owners.get(index)?;
        (offset < owner.end).then_some((
            owner.entry,
            owner.relative + u64::from(offset - owner.start),
        ))
    }
}

impl BookReader {
    pub fn outline(
        &self,
        workspace: &BookWorkspace,
        volume: &VolumeId,
    ) -> Result<Arc<BookOutline>, BookError> {
        Ok(Arc::clone(&self.load(workspace, volume)?.outline))
    }

    pub fn read_content(
        &self,
        context: &BookReadContext,
        entry: BookEntryId,
        start: u64,
        limit: usize,
    ) -> Result<BookReadPage, BookError> {
        let book = self.for_context(context)?;
        content::page(&book, context, entry, start, limit)
    }

    pub fn review_issues(
        &self,
        context: &BookReadContext,
        start: usize,
        limit: usize,
    ) -> Result<BookIssuePage, BookError> {
        let book = self.for_context(context)?;
        issues::page(&book, context, start, limit)
    }

    fn for_context(&self, context: &BookReadContext) -> Result<Arc<CachedBook>, BookError> {
        let book = self.load(&context.workspace, &context.volume)?;
        if book.outline.context.as_ref() != Some(context) {
            return Err(BookError::Stale);
        }
        Ok(book)
    }

    fn load(
        &self,
        workspace: &BookWorkspace,
        volume: &VolumeId,
    ) -> Result<Arc<CachedBook>, BookError> {
        // A cheap current-snapshot check precedes every cache hit. The old
        // historical-generation reader keeps its original contract.
        self.current(workspace)?;
        let mut cached = self.cached.lock().map_err(|_| BookError::NotSaved)?;
        if let Some(book) = cached.as_ref()
            && book.workspace == *workspace
            && book.volume == *volume
        {
            return Ok(Arc::clone(book));
        }
        let saved = read_saved_volume(
            &workspace.path,
            &workspace.series,
            volume,
            Some(&workspace.generation),
        )
        .map_err(|_| BookError::InvalidSource)?;
        let malformed_cover_marker_count = saved.malformed_cover_marker_count;
        // A writer may publish while the expensive verified read is running.
        // Such a result must not become the current view or cache entry.
        self.current(workspace)?;
        #[cfg(test)]
        self.loads
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let mut issues = Vec::new();
        saved.for_each_review_issue(|issue| issues.push(issue));
        let book = Arc::new(projection::build(
            workspace,
            volume,
            saved.record,
            issues,
            malformed_cover_marker_count,
        )?);
        #[cfg(test)]
        if let Some(callback) = self
            .before_cache
            .lock()
            .map_err(|_| BookError::NotSaved)?
            .take()
        {
            callback();
        }
        self.current(workspace)?;
        *cached = Some(Arc::clone(&book));
        Ok(book)
    }

    fn current(&self, workspace: &BookWorkspace) -> Result<(), BookError> {
        let mut head = self.head.lock().map_err(|_| BookError::NotSaved)?;
        if head
            .as_ref()
            .is_none_or(|head| head.path != workspace.path || head.series != workspace.series)
        {
            let reader =
                SqliteGenerationReader::open(&workspace.path).map_err(|_| BookError::NotSaved)?;
            *head = Some(HeadReader {
                path: workspace.path.clone(),
                series: workspace.series.clone(),
                reader,
            });
            #[cfg(test)]
            self.head_opens
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
        let snapshot = head
            .as_mut()
            .ok_or(BookError::NotSaved)?
            .reader
            .begin_snapshot()
            .map_err(|_| BookError::NotSaved)?;
        let same = snapshot.generation_id() == &workspace.generation;
        snapshot.finish().map_err(|_| BookError::NotSaved)?;
        if !same {
            return Err(BookError::Stale);
        }
        Ok(())
    }
}

fn ranges(record: &VolumeRecord, row: usize) -> Result<&[StoredBlockRange], BookError> {
    if let Some(item) = record.mapping.volume.main_flow.get(row) {
        return Ok(item.ranges());
    }
    record
        .mapping
        .volume
        .auxiliary
        .get(row.saturating_sub(record.mapping.volume.main_flow.len()))
        .map(|item| item.ranges.as_slice())
        .ok_or(BookError::InvalidEdit)
}

fn location(range: &StoredBlockRange) -> BookSourceLocation {
    BookSourceLocation {
        path: range.canonical_path.clone(),
        block: Some(
            nt_application::volume_import::source_range::SourceBlockId::from_bytes(
                range.block_id.0,
            ),
        ),
        start: Some(range.start),
        end: Some(range.end),
        line: None,
        column: None,
    }
}

fn clean(text: &str) -> String {
    text.chars()
        .filter(|ch| !ch.is_control() || matches!(ch, '\n' | '\t'))
        .collect()
}

#[cfg(test)]
mod tests;
