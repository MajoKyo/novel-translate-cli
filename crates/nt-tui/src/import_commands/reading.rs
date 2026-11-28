//! Read-only book projections. Every identifier belongs to the supplied version.
use super::{BookVersion, BookWorkspace};
use nt_application::volume_import::{VolumeId, source_range::SourceBlockId};
use std::sync::Arc;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BookReadContext {
    pub workspace: BookWorkspace,
    pub volume: VolumeId,
    pub version: BookVersion,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct BookEntryId(pub usize);

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct BookImageId(pub usize);

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct BookImageUseId(pub usize);

#[derive(Clone, Debug, Default)]
pub struct BookImageUses {
    values: Arc<[BookImageUseId]>,
    start: usize,
    end: usize,
}

impl From<Vec<BookImageUseId>> for BookImageUses {
    fn from(values: Vec<BookImageUseId>) -> Self {
        let end = values.len();
        Self {
            values: values.into(),
            start: 0,
            end,
        }
    }
}

impl BookImageUses {
    pub fn as_slice(&self) -> &[BookImageUseId] {
        &self.values[self.start..self.end]
    }
    pub fn len(&self) -> usize {
        self.end - self.start
    }
    pub fn is_empty(&self) -> bool {
        self.start == self.end
    }
    pub fn subrange(&self, start: usize, end: usize) -> Option<Self> {
        (start <= end && end <= self.len()).then(|| Self {
            values: Arc::clone(&self.values),
            start: self.start + start,
            end: self.start + end,
        })
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BookSourceLocation {
    pub path: String,
    pub block: Option<SourceBlockId>,
    pub start: Option<u32>,
    pub end: Option<u32>,
    pub line: Option<u32>,
    pub column: Option<u32>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BookEntryKind {
    Opening,
    Chapter,
    Ending,
    SideStory,
    Afterword,
    StorySection,
    Auxiliary,
    Unclassified,
    Part,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BookEvidenceStatus {
    Confirmed,
    SourceHint,
    Provisional,
    NeedsReview,
}

#[derive(Clone, Debug)]
pub struct BookEntry {
    pub id: BookEntryId,
    pub parent: Option<BookEntryId>,
    pub mapping_row: usize,
    pub chapter: Option<u32>,
    pub title: String,
    pub kind: BookEntryKind,
    pub role_status: BookEvidenceStatus,
    pub boundary_status: BookEvidenceStatus,
    pub evidence: String,
    pub source: Option<BookSourceLocation>,
    pub image_uses: BookImageUses,
    pub unit_count: u64,
}

#[derive(Clone, Debug)]
pub struct BookImage {
    pub id: BookImageId,
    pub name: String,
    pub canonical_path: String,
    pub object_sha256: Option<[u8; 32]>,
    pub byte_len: Option<u64>,
    pub source_relative_path: Option<String>,
    pub uses: Vec<BookImageUseId>,
    pub unassigned_reason: Option<String>,
}

#[derive(Clone, Debug)]
pub struct BookImageOccurrence {
    pub id: BookImageUseId,
    pub image: Option<BookImageId>,
    pub entry: Option<BookEntryId>,
    pub entry_offset: Option<u64>,
    pub source: BookSourceLocation,
    pub spine_positions: Vec<u64>,
    pub alt: Option<String>,
    pub reason: Option<String>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BookIssueKind {
    Source,
    Navigation,
    ImageReference,
    Mapping,
    Boundary,
    Classification,
    Relationship,
    DecisionComparison,
    NoteClassification,
    NoteDecisionComparison,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BookIssueCount {
    pub kind: BookIssueKind,
    pub records: usize,
}

#[derive(Clone, Debug)]
pub struct BookOutline {
    /// None means that the registered volume has no imported source yet.
    pub context: Option<BookReadContext>,
    pub entries: Vec<BookEntry>,
    pub images: Vec<BookImage>,
    pub occurrences: Vec<BookImageOccurrence>,
    pub main_chapters: usize,
    pub provisional_chapters: usize,
    pub issue_records: usize,
    pub issue_counts: Vec<BookIssueCount>,
}

#[derive(Clone, Debug)]
pub enum BookReadContent {
    Text { text: String, heading: bool },
    Ruby { base: String, annotation: String },
    Image { occurrence: BookImageUseId },
    LineBreak,
    SceneBreak,
    Marker { label: String },
}

#[derive(Clone, Debug)]
pub struct BookReadItem {
    pub source: BookSourceLocation,
    pub content: BookReadContent,
    pub paragraph_end: bool,
}

#[derive(Clone, Debug)]
pub struct BookReadPage {
    pub context: BookReadContext,
    pub entry: BookEntryId,
    pub start: u64,
    pub next: Option<u64>,
    pub items: Vec<BookReadItem>,
}

#[derive(Clone, Debug)]
pub struct BookReviewIssue {
    pub index: usize,
    pub kind: BookIssueKind,
    pub message: String,
    pub source: Option<BookSourceLocation>,
    pub entry: Option<BookEntryId>,
    pub entry_offset: Option<u64>,
    pub image: Option<BookImageId>,
    pub unlocated_reason: Option<String>,
}

#[derive(Clone, Debug)]
pub struct BookIssuePage {
    pub context: BookReadContext,
    pub start: usize,
    pub total: usize,
    pub next: Option<usize>,
    pub issues: Vec<BookReviewIssue>,
}
