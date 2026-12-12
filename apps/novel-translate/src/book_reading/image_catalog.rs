//! Version-bound, read-only inventory of declared EPUB image resources.
use super::*;
use crate::import_codec::{
    ReferenceIssue, ReferenceTarget, ResourceRole, ResourceUse, UnresolvedReference, VolumeRecord,
};
use nt_tui::book_reading::{BookImageId, BookImageUseId};
use std::collections::{HashMap, HashSet};
use std::io::Read;

pub const MAX_SOURCE_IMAGE_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct CatalogImageId(pub usize);

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub enum CoverFailure {
    NotDeclared,
    MalformedDeclaration,
    AmbiguousDeclaration,
    MissingTarget,
    NonImageTarget,
    ExternalTarget,
    SourceUnavailable,
    ExceedsByteLimit,
    UnsupportedPackageVersion,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum CoverResolution {
    Declared { entry: CatalogImageId },
    Unavailable(CoverFailure),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ImageUnavailableReason {
    MissingPath,
    SourceUnavailable,
    ConflictingMediaTypes,
    ExceedsByteLimit,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BookImageCatalogEntry {
    pub id: CatalogImageId,
    pub image: Option<BookImageId>,
    pub name: String,
    pub canonical_path: Option<String>,
    pub manifest_ids: Vec<String>,
    pub media_types: Vec<String>,
    pub occurrences: Vec<BookImageUseId>,
    pub unavailable: Option<ImageUnavailableReason>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BookImageCatalog {
    pub context: BookReadContext,
    pub cover: CoverResolution,
    pub entries: Vec<BookImageCatalogEntry>,
}

#[derive(Clone, Debug)]
pub struct VersionedImageBytes {
    pub context: BookReadContext,
    pub image: BookImageId,
    pub occurrence: Option<BookImageUseId>,
    bytes: Vec<u8>,
}

impl VersionedImageBytes {
    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes
    }

    pub fn into_bytes(self) -> Vec<u8> {
        self.bytes
    }
}

impl BookReader {
    /// Lists manifest images for one saved version without opening or changing the EPUB.
    pub fn image_catalog(&self, context: &BookReadContext) -> Result<BookImageCatalog, BookError> {
        let book = self.for_context(context)?;
        build_catalog(&book)
    }

    /// Reads one verified local image, bounded before opening and revalidated after reading.
    pub fn read_image_bytes(
        &self,
        context: &BookReadContext,
        image_id: BookImageId,
        occurrence: Option<BookImageUseId>,
    ) -> Result<VersionedImageBytes, BookError> {
        let book = self.for_context(context)?;
        let image = book
            .outline
            .images
            .get(image_id.0)
            .filter(|item| item.id == image_id)
            .ok_or(BookError::InvalidSource)?;
        let expected_len = image.byte_len.ok_or(BookError::InvalidSource)?;
        check_image_limit(expected_len)?;
        if occurrence.is_some_and(|id| !image.uses.contains(&id)) {
            return Err(BookError::InvalidSource);
        }

        let mut source = self.image_source(context, image_id, occurrence)?;
        if source.byte_len() != expected_len {
            return Err(BookError::InvalidSource);
        }
        let capacity = usize::try_from(expected_len).map_err(|_| BookError::ReadLimit)?;
        let mut bytes = Vec::with_capacity(capacity);
        source
            .bytes()
            .take(MAX_SOURCE_IMAGE_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| BookError::InvalidSource)?;
        if u64::try_from(bytes.len()).map_err(|_| BookError::ReadLimit)? != expected_len {
            return Err(BookError::InvalidSource);
        }

        // The generation can change while local bytes are being read.
        self.check_image_context(context)?;
        Ok(VersionedImageBytes {
            context: context.clone(),
            image: image_id,
            occurrence,
            bytes,
        })
    }
}

fn check_image_limit(byte_len: u64) -> Result<(), BookError> {
    if byte_len > MAX_SOURCE_IMAGE_BYTES {
        Err(BookError::ReadLimit)
    } else {
        Ok(())
    }
}

fn build_catalog(book: &CachedBook) -> Result<BookImageCatalog, BookError> {
    let context = book
        .outline
        .context
        .clone()
        .ok_or(BookError::InvalidSource)?;
    let record = book.record.as_ref().ok_or(BookError::InvalidSource)?;

    let mut entries = Vec::<BookImageCatalogEntry>::new();
    let mut entry_by_path = HashMap::<String, CatalogImageId>::new();
    let mut manifest_entries = vec![None; record.inventory.resources.len()];

    for (manifest_index, resource) in record.inventory.resources.iter().enumerate() {
        if !resource.media_type.starts_with("image/") {
            continue;
        }

        let existing = resource
            .path
            .as_ref()
            .and_then(|path| entry_by_path.get(path).copied());
        let id = if let Some(id) = existing {
            let entry = &mut entries[id.0];
            if !entry.manifest_ids.contains(&resource.id) {
                entry.manifest_ids.push(resource.id.clone());
            }
            if !entry.media_types.contains(&resource.media_type) {
                entry.media_types.push(resource.media_type.clone());
                entry
                    .media_types
                    .sort_by(|left, right| left.as_bytes().cmp(right.as_bytes()));
            }
            if entry.media_types.len() > 1 {
                entry.unavailable = Some(ImageUnavailableReason::ConflictingMediaTypes);
            }
            id
        } else {
            let id = CatalogImageId(entries.len());
            let image = resource.path.as_deref().and_then(|path| {
                book.outline
                    .images
                    .iter()
                    .find(|item| item.canonical_path == path)
                    .map(|item| item.id)
            });
            let occurrences = image
                .and_then(|image_id| book.outline.images.get(image_id.0))
                .map(|item| item.uses.clone())
                .unwrap_or_default();
            let unavailable =
                image_unavailable(record, resource.path.as_deref(), resource.available, image);
            let name = resource.path.as_deref().map(filename).unwrap_or_else(|| {
                let id = clean(&resource.id);
                if id.is_empty() {
                    "Ảnh chưa có đường dẫn".to_owned()
                } else {
                    id
                }
            });
            entries.push(BookImageCatalogEntry {
                id,
                image,
                name,
                canonical_path: resource.path.clone(),
                manifest_ids: vec![resource.id.clone()],
                media_types: vec![resource.media_type.clone()],
                occurrences,
                unavailable,
            });
            if let Some(path) = resource.path.as_ref() {
                entry_by_path.insert(path.clone(), id);
            }
            id
        };
        manifest_entries[manifest_index] = Some(id);
    }

    let cover = resolve_cover(
        record,
        &manifest_entries,
        &entries,
        book.malformed_cover_marker_count,
    );
    entries.sort_by(|left, right| compare_entries(left, right, &cover, &book.outline));
    let resolved_cover = match &cover {
        CoverResolution::Declared { entry } => entries
            .iter()
            .position(|candidate| candidate.id == *entry)
            .map(CatalogImageId),
        CoverResolution::Unavailable(_) => None,
    };
    for (index, entry) in entries.iter_mut().enumerate() {
        entry.id = CatalogImageId(index);
    }
    let cover = match (cover, resolved_cover) {
        (CoverResolution::Declared { .. }, Some(entry)) => CoverResolution::Declared { entry },
        (CoverResolution::Declared { .. }, None) => {
            CoverResolution::Unavailable(CoverFailure::MissingTarget)
        }
        (unavailable, _) => unavailable,
    };

    Ok(BookImageCatalog {
        context,
        cover,
        entries,
    })
}

fn image_unavailable(
    record: &VolumeRecord,
    path: Option<&str>,
    available: bool,
    image_id: Option<BookImageId>,
) -> Option<ImageUnavailableReason> {
    let Some(path) = path else {
        return Some(ImageUnavailableReason::MissingPath);
    };
    if !available || image_id.is_none() {
        return Some(ImageUnavailableReason::SourceUnavailable);
    }
    let Some(image) = record
        .resources
        .iter()
        .find(|resource| resource.canonical_path == path)
    else {
        return Some(ImageUnavailableReason::SourceUnavailable);
    };
    if image.source_relative_path.is_none()
        || image.byte_len == 0
        || image.role != ResourceRole::Image
    {
        return Some(ImageUnavailableReason::SourceUnavailable);
    }
    if check_image_limit(image.byte_len).is_err() {
        return Some(ImageUnavailableReason::ExceedsByteLimit);
    }
    None
}

fn resolve_cover(
    record: &VolumeRecord,
    manifest_entries: &[Option<CatalogImageId>],
    entries: &[BookImageCatalogEntry],
    malformed_cover_marker_count: usize,
) -> CoverResolution {
    let Some(version) = record.inventory.package_version.as_deref() else {
        return CoverResolution::Unavailable(CoverFailure::UnsupportedPackageVersion);
    };
    if version.starts_with("3.") || version == "3" {
        return resolve_epub3_cover(record, manifest_entries, entries);
    }
    if version.starts_with("2.") || version == "2" {
        return resolve_epub2_cover(
            record,
            manifest_entries,
            entries,
            malformed_cover_marker_count,
        );
    }
    CoverResolution::Unavailable(CoverFailure::UnsupportedPackageVersion)
}

fn resolve_epub3_cover(
    record: &VolumeRecord,
    manifest_entries: &[Option<CatalogImageId>],
    entries: &[BookImageCatalogEntry],
) -> CoverResolution {
    let candidates: Vec<_> = record
        .inventory
        .resources
        .iter()
        .enumerate()
        .filter(|(_, resource)| {
            resource
                .properties
                .iter()
                .any(|property| property == "cover-image")
        })
        .map(|(index, _)| index)
        .collect();
    if candidates.is_empty() {
        return CoverResolution::Unavailable(CoverFailure::NotDeclared);
    }
    let mut targets = HashSet::<CatalogImageId>::new();
    let mut failures = HashSet::<CoverFailure>::new();
    for index in &candidates {
        let resource = &record.inventory.resources[*index];
        if !resource.media_type.starts_with("image/") {
            failures.insert(CoverFailure::NonImageTarget);
            continue;
        }
        if !resource.available {
            failures.insert(CoverFailure::SourceUnavailable);
            continue;
        }
        if resource.path.is_none() {
            failures.insert(CoverFailure::MissingTarget);
            continue;
        }
        let Some(entry) = manifest_entries.get(*index).copied().flatten() else {
            failures.insert(CoverFailure::MissingTarget);
            continue;
        };
        match entries
            .get(entry.0)
            .and_then(|item| item.unavailable.as_ref())
        {
            Some(ImageUnavailableReason::MissingPath) => {
                failures.insert(CoverFailure::MissingTarget);
            }
            Some(ImageUnavailableReason::ExceedsByteLimit) => {
                failures.insert(CoverFailure::ExceedsByteLimit);
            }
            Some(_) => {
                failures.insert(CoverFailure::SourceUnavailable);
            }
            None => {
                targets.insert(entry);
            }
        }
    }
    cover_from_candidates(candidates.len(), targets, failures)
}

fn resolve_epub2_cover(
    record: &VolumeRecord,
    manifest_entries: &[Option<CatalogImageId>],
    entries: &[BookImageCatalogEntry],
    malformed_cover_marker_count: usize,
) -> CoverResolution {
    let Some(package_path) = record.inventory.package_path.as_deref() else {
        return CoverResolution::Unavailable(CoverFailure::MalformedDeclaration);
    };
    let mut references = Vec::<ResourceUse>::new();
    for resource in &record.resources {
        references.extend(
            resource
                .uses
                .iter()
                .filter(|usage| is_epub2_cover_content(usage, package_path))
                .cloned(),
        );
    }
    for unresolved in &record.diagnostics.unresolved_resource_uses {
        if let UnresolvedReference::Reference(usage) = unresolved
            && is_epub2_cover_content(usage, package_path)
        {
            references.push(usage.clone());
        }
    }
    if references.is_empty() {
        return CoverResolution::Unavailable(if malformed_cover_marker_count == 0 {
            CoverFailure::NotDeclared
        } else {
            CoverFailure::MalformedDeclaration
        });
    }

    let mut targets = HashSet::<CatalogImageId>::new();
    let mut failures = HashSet::<CoverFailure>::new();
    if malformed_cover_marker_count > 0 {
        failures.insert(CoverFailure::MalformedDeclaration);
    }
    for reference in &references {
        let manifest_index = record
            .inventory
            .resources
            .iter()
            .position(|resource| resource.id == reference.raw_reference.trim());
        let Some(index) = manifest_index else {
            failures.insert(match &reference.target {
                ReferenceTarget::Missing { .. } => CoverFailure::MissingTarget,
                ReferenceTarget::Ambiguous {} => CoverFailure::AmbiguousDeclaration,
                ReferenceTarget::External { .. } => CoverFailure::ExternalTarget,
                ReferenceTarget::Invalid {
                    reason: ReferenceIssue::Missing {},
                } => CoverFailure::MissingTarget,
                ReferenceTarget::Invalid { .. } => CoverFailure::MalformedDeclaration,
                ReferenceTarget::Internal { .. } => CoverFailure::MissingTarget,
            });
            continue;
        };
        let resource = &record.inventory.resources[index];
        match &reference.target {
            ReferenceTarget::Internal { path, .. } => {
                if !resource.media_type.starts_with("image/") {
                    failures.insert(CoverFailure::NonImageTarget);
                    continue;
                }
                if resource.path.as_deref() != Some(path.as_str()) {
                    failures.insert(CoverFailure::MalformedDeclaration);
                    continue;
                }
                if !resource.available {
                    failures.insert(CoverFailure::SourceUnavailable);
                    continue;
                }
                let Some(entry) = manifest_entries.get(index).copied().flatten() else {
                    failures.insert(CoverFailure::MissingTarget);
                    continue;
                };
                match entries
                    .get(entry.0)
                    .and_then(|item| item.unavailable.as_ref())
                {
                    Some(ImageUnavailableReason::MissingPath) => {
                        failures.insert(CoverFailure::MissingTarget);
                    }
                    Some(ImageUnavailableReason::ExceedsByteLimit) => {
                        failures.insert(CoverFailure::ExceedsByteLimit);
                    }
                    Some(_) => {
                        failures.insert(CoverFailure::SourceUnavailable);
                    }
                    None => {
                        targets.insert(entry);
                    }
                }
            }
            ReferenceTarget::Missing { .. } => {
                failures.insert(CoverFailure::MissingTarget);
            }
            ReferenceTarget::Ambiguous {} => {
                failures.insert(CoverFailure::AmbiguousDeclaration);
            }
            ReferenceTarget::External { .. } => {
                failures.insert(CoverFailure::ExternalTarget);
            }
            ReferenceTarget::Invalid {
                reason: ReferenceIssue::Missing {},
            } => {
                failures.insert(CoverFailure::MissingTarget);
            }
            ReferenceTarget::Invalid { .. } => {
                failures.insert(CoverFailure::MalformedDeclaration);
            }
        }
    }
    cover_from_candidates(
        references
            .len()
            .saturating_add(malformed_cover_marker_count),
        targets,
        failures,
    )
}

fn is_epub2_cover_content(usage: &ResourceUse, package_path: &str) -> bool {
    usage.source_path == package_path
        && usage.location.attribute_local_name.as_deref() == Some("content")
}

fn cover_from_candidates(
    candidate_count: usize,
    targets: HashSet<CatalogImageId>,
    failures: HashSet<CoverFailure>,
) -> CoverResolution {
    if candidate_count > 1 {
        return CoverResolution::Unavailable(CoverFailure::AmbiguousDeclaration);
    }
    if !failures.is_empty() {
        if targets.is_empty() && failures.len() == 1 {
            return CoverResolution::Unavailable(
                failures.into_iter().next().expect("one failure kind"),
            );
        }
        return CoverResolution::Unavailable(CoverFailure::AmbiguousDeclaration);
    }
    if targets.len() != 1 {
        return CoverResolution::Unavailable(CoverFailure::AmbiguousDeclaration);
    }
    CoverResolution::Declared {
        entry: *targets.iter().next().expect("one target"),
    }
}

fn compare_entries(
    left: &BookImageCatalogEntry,
    right: &BookImageCatalogEntry,
    cover: &CoverResolution,
    outline: &BookOutline,
) -> std::cmp::Ordering {
    let left_is_cover = matches!(cover, CoverResolution::Declared { entry } if *entry == left.id);
    let right_is_cover = matches!(cover, CoverResolution::Declared { entry } if *entry == right.id);
    if left_is_cover != right_is_cover {
        return right_is_cover.cmp(&left_is_cover);
    }

    let left_use = first_read_order(left, outline);
    let right_use = first_read_order(right, outline);
    match (&left_use, &right_use) {
        (Some(left), Some(right)) => {
            let order = left.cmp(right);
            if order != std::cmp::Ordering::Equal {
                return order;
            }
        }
        (Some(_), None) => return std::cmp::Ordering::Less,
        (None, Some(_)) => return std::cmp::Ordering::Greater,
        (None, None) => {}
    }

    let left_path = left
        .canonical_path
        .as_deref()
        .map(str::as_bytes)
        .unwrap_or_else(|| left.manifest_ids.first().map_or(&[], |id| id.as_bytes()));
    let right_path = right
        .canonical_path
        .as_deref()
        .map(str::as_bytes)
        .unwrap_or_else(|| right.manifest_ids.first().map_or(&[], |id| id.as_bytes()));
    left_path
        .cmp(right_path)
        .then_with(|| left.id.0.cmp(&right.id.0))
}

fn first_read_order(entry: &BookImageCatalogEntry, outline: &BookOutline) -> Option<(u64, usize)> {
    let _image = outline.images.get(entry.image?.0)?;
    entry
        .occurrences
        .iter()
        .filter_map(|id| {
            let occurrence = outline.occurrences.get(id.0)?;
            let position = occurrence.spine_positions.iter().copied().min()?;
            // Occurrence IDs are assigned while walking source documents,
            // blocks, and runs in reading order. The locator offset resets at
            // each block, so it cannot order occurrences across blocks.
            Some((position, occurrence.id.0))
        })
        .min()
}

fn filename(path: &str) -> String {
    clean(path.rsplit('/').next().unwrap_or(path))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_image_limit_is_inclusive_and_checked_before_opening() {
        assert!(check_image_limit(MAX_SOURCE_IMAGE_BYTES).is_ok());
        assert_eq!(
            check_image_limit(MAX_SOURCE_IMAGE_BYTES + 1),
            Err(BookError::ReadLimit)
        );
        assert_eq!(check_image_limit(u64::MAX), Err(BookError::ReadLimit));
    }
}
