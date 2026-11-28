//! Operating-system actions for verified saved images. No import is performed.
mod copy;
mod windows;

pub use copy::{FileStamp, SaveDestination};
pub use windows::WindowsImages;

use crate::book_reading::BookReader;
use nt_tui::BookError;
use nt_tui::image_actions::{ImageAction, ImageActionError, ImageOutcome, ImageRequest};
use std::path::Path;

pub trait ImagePlatform: Send + Sync {
    fn reveal(&self, source: &Path) -> Result<(), ImageActionError>;
    fn choose_save(&self, name: &str) -> Result<Option<SaveDestination>, ImageActionError>;
}

fn source_error(error: BookError) -> ImageActionError {
    if matches!(error, BookError::Stale) {
        ImageActionError::Stale
    } else {
        ImageActionError::InvalidSource
    }
}

pub fn execute(
    reader: &BookReader,
    platform: &dyn ImagePlatform,
    request: &ImageRequest,
) -> Result<ImageOutcome, ImageActionError> {
    request.lease.check()?;
    let selection = &request.selection;
    let mut image = reader
        .image_source(&selection.context, selection.image, selection.occurrence)
        .map_err(source_error)?;
    request.lease.check()?;
    match request.action {
        ImageAction::Reveal => {
            reader
                .check_image_context(&selection.context)
                .map_err(source_error)?;
            request.lease.commit(|| platform.reveal(image.path()))?;
            Ok(ImageOutcome::Opened)
        }
        ImageAction::SaveCopy => {
            let Some(destination) = platform.choose_save(image.name())? else {
                return Ok(ImageOutcome::Cancelled);
            };
            request.lease.check()?;
            let path = image.path().to_path_buf();
            let length = image.byte_len();
            let saved = copy::save_copy(
                &path,
                &selection.context.workspace.path,
                image.bytes(),
                length,
                &destination,
                &request.lease,
                || {
                    reader
                        .check_image_context(&selection.context)
                        .map_err(source_error)
                },
            )?;
            Ok(ImageOutcome::Saved(saved))
        }
    }
}
