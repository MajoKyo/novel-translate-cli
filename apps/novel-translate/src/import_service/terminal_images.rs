//! Explicit T19 catalog/source-key bridge for the current terminal viewer.
use super::*;
use novel_translate::book_reading::{BookReader, CoverResolution, ImageUnavailableReason};
use nt_tui::book_reading::{BookImageId, BookReadContext};
use nt_tui::image_viewer::{CatalogImageKey, ImageCatalog, ImageData, ImageResource};
use std::sync::Arc;

pub(super) fn catalog(
    reader: &BookReader,
    context: &BookReadContext,
) -> Result<Arc<ImageCatalog>, BookError> {
    let source = reader.image_catalog(context)?;
    let outline = reader.outline(&context.workspace, &context.volume)?;
    if &source.context != context || outline.context.as_ref() != Some(context) {
        return Err(BookError::Stale);
    }
    let cover = match source.cover {
        CoverResolution::Declared { entry } => Some(CatalogImageKey(entry.0)),
        CoverResolution::Unavailable(_) => None,
    };
    let mut entries = Vec::with_capacity(source.entries.len());
    for entry in source.entries {
        let image = entry
            .image
            .and_then(|id| outline.images.get(id.0).filter(|item| item.id == id));
        let unavailable = match entry.unavailable {
            Some(ImageUnavailableReason::MissingPath) => {
                Some("Ảnh: Đường dẫn trong manifest không hợp lệ.")
            }
            Some(ImageUnavailableReason::SourceUnavailable) => {
                Some("Ảnh: Nguồn ảnh bị thiếu hoặc không đọc được.")
            }
            Some(ImageUnavailableReason::ConflictingMediaTypes) => {
                Some("Ảnh: Khai báo định dạng mâu thuẫn.")
            }
            Some(ImageUnavailableReason::ExceedsByteLimit) => {
                Some("Ảnh: Vượt giới hạn nguồn 64 MiB.")
            }
            None if image.is_none() => Some("Ảnh: Không có tài nguyên nguồn đã xác minh."),
            None => None,
        }
        .map(str::to_owned);
        entries.push(ImageResource {
            key: CatalogImageKey(entry.id.0),
            image: entry.image,
            name: entry.name,
            canonical_path: entry.canonical_path,
            occurrences: entry.occurrences,
            media_type: entry.media_types.first().cloned(),
            byte_len: image.and_then(|item| item.byte_len),
            object_sha256: image.and_then(|item| item.object_sha256),
            unavailable,
        });
    }
    Ok(Arc::new(ImageCatalog {
        context: context.clone(),
        cover,
        entries,
    }))
}

pub(super) fn bytes(
    reader: &BookReader,
    context: &BookReadContext,
    image: BookImageId,
) -> Result<ImageData, BookError> {
    let catalog = reader.image_catalog(context)?;
    if &catalog.context != context {
        return Err(BookError::Stale);
    }
    let entry = catalog
        .entries
        .iter()
        .find(|entry| entry.image == Some(image))
        .ok_or(BookError::InvalidSource)?;
    if entry.unavailable.is_some() {
        return Err(BookError::InvalidSource);
    }
    let name = entry.name.clone();
    let media_type = entry
        .media_types
        .first()
        .cloned()
        .ok_or(BookError::InvalidSource)?;
    let data = reader.read_image_bytes(context, image, None)?;
    if &data.context != context || data.image != image {
        return Err(BookError::Stale);
    }
    Ok(ImageData {
        context: context.clone(),
        image,
        name,
        media_type,
        bytes: data.into_bytes(),
    })
}
