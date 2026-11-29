//! Trusted image lookup for operating-system actions, without a storage change.
use super::*;
use nt_application::volume_import::{ObjectHash, ObjectReference};
use nt_storage::{FileImportSourceStore, FileObjectStore, PinnedImportSource};
use std::io::Read;
use std::path::{Path, PathBuf};

pub struct VerifiedBookImage {
    path: PathBuf,
    name: String,
    expected: ObjectReference,
    bytes: Box<dyn Read + Send>,
    _source: PinnedImportSource,
}

impl VerifiedBookImage {
    pub fn path(&self) -> &Path {
        &self.path
    }
    pub fn name(&self) -> &str {
        &self.name
    }
    pub fn byte_len(&self) -> u64 {
        self.expected.byte_len
    }
    pub fn bytes(&mut self) -> &mut (dyn Read + Send) {
        self.bytes.as_mut()
    }
}

impl BookReader {
    pub fn image_source(
        &self,
        context: &BookReadContext,
        image: BookImageId,
        occurrence: Option<BookImageUseId>,
    ) -> Result<VerifiedBookImage, BookError> {
        let book = self.for_context(context)?;
        let image = book
            .outline
            .images
            .get(image.0)
            .filter(|item| item.id == image)
            .ok_or(BookError::InvalidSource)?;
        if let Some(id) = occurrence {
            let usage = book
                .outline
                .occurrences
                .get(id.0)
                .filter(|usage| usage.id == id && usage.image == Some(image.id))
                .ok_or(BookError::InvalidSource)?;
            if !image.uses.contains(&usage.id) {
                return Err(BookError::InvalidSource);
            }
        }
        let expected = ObjectReference {
            hash: ObjectHash::from_bytes(image.object_sha256.ok_or(BookError::InvalidSource)?),
            byte_len: image.byte_len.ok_or(BookError::InvalidSource)?,
        };
        let root =
            std::fs::canonicalize(&context.workspace.path).map_err(|_| BookError::InvalidSource)?;
        let store = FileImportSourceStore::new(&root).map_err(|_| BookError::InvalidSource)?;
        let source = store
            .open_verified(
                &context.volume,
                context.version.epub_sha256,
                &image.canonical_path,
                expected,
            )
            .map_err(|_| BookError::InvalidSource)?;
        if image.source_relative_path.as_deref() != Some(source.relative_path.as_str()) {
            return Err(BookError::InvalidSource);
        }
        let path = root.join(&source.relative_path);
        let bytes = FileObjectStore::new(&root)
            .and_then(|store| store.open_import_object(expected))
            .map_err(|_| BookError::InvalidSource)?;
        // Publication may race with the verified reads; the returned identity
        // is accepted only while the exact workspace head remains current.
        self.current(&context.workspace)?;
        Ok(VerifiedBookImage {
            path,
            name: image.name.clone(),
            expected,
            bytes: Box::new(bytes),
            _source: source,
        })
    }

    pub fn check_image_context(&self, context: &BookReadContext) -> Result<(), BookError> {
        self.for_context(context).map(|_| ())
    }
}
