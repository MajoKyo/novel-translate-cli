//! Capture one stable, descriptor-backed EPUB from the user's selection.

use std::fs::{self, File, Metadata, OpenOptions};
use std::io::{self, Read};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::Path;

use nt_application::object_store::ImmutableObjectStore;
use nt_application::volume_import::ObjectReference;
use nt_storage::FileObjectStore;

use super::CaptureError;

pub fn capture_epub(store: &FileObjectStore, path: &Path) -> Result<ObjectReference, CaptureError> {
    let source = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
        .map_err(source_error)?;
    capture_open_source(store, path, source)
}

fn capture_open_source(
    store: &impl ImmutableObjectStore,
    path: &Path,
    source: File,
) -> Result<ObjectReference, CaptureError> {
    let stamp = SourceStamp::new(&source.metadata().map_err(source_error)?)?;
    require_current(path, &source, &stamp)?;

    // Read a bounded stream so continuous growth cannot prolong the capture.
    let mut reader = source.take(stamp.length + 1);
    let object = store.put(&mut reader).map_err(CaptureError::Storage)?;
    require_current(path, reader.get_ref(), &stamp)?;
    if object.byte_len != stamp.length {
        return Err(CaptureError::SourceChanged);
    }
    Ok(object)
}

fn require_current(path: &Path, source: &File, expected: &SourceStamp) -> Result<(), CaptureError> {
    let from_name = fs::symlink_metadata(path)
        .map_err(|_| CaptureError::SourceChanged)
        .and_then(|metadata| SourceStamp::new(&metadata))
        .map_err(|_| CaptureError::SourceChanged)?;
    let from_handle = SourceStamp::new(&source.metadata().map_err(source_error)?)?;
    if &from_name != expected || &from_handle != expected {
        return Err(CaptureError::SourceChanged);
    }
    Ok(())
}

#[derive(Eq, PartialEq)]
struct SourceStamp {
    device: u64,
    inode: u64,
    length: u64,
    mtime: (i64, i64),
    ctime: (i64, i64),
}

impl SourceStamp {
    fn new(metadata: &Metadata) -> Result<Self, CaptureError> {
        let length = metadata.len();
        if !metadata.is_file() || length == 0 || length > i64::MAX as u64 {
            return Err(CaptureError::InvalidSource);
        }
        Ok(Self {
            device: metadata.dev(),
            inode: metadata.ino(),
            length,
            mtime: (metadata.mtime(), metadata.mtime_nsec()),
            ctime: (metadata.ctime(), metadata.ctime_nsec()),
        })
    }
}

fn source_error(error: io::Error) -> CaptureError {
    match error.raw_os_error() {
        Some(libc::ELOOP) => CaptureError::InvalidSource,
        _ if error.kind() == io::ErrorKind::PermissionDenied => CaptureError::PermissionDenied,
        _ => CaptureError::SourceUnavailable,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nt_application::object_store::{ObjectInventory, ObjectStoreError};
    use nt_application::volume_import::ObjectHash;
    use std::collections::BTreeSet;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{Duration, UNIX_EPOCH};

    struct Fixture(PathBuf);

    impl Fixture {
        fn new() -> Self {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let root = std::env::temp_dir().join(format!(
                "nt-linux-capture-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&root).unwrap();
            Self(root)
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    struct RacingStore<F> {
        inner: FileObjectStore,
        mutate_source: F,
    }

    impl<F: Fn() + Send + Sync> ImmutableObjectStore for RacingStore<F> {
        fn put(&self, source: &mut dyn Read) -> Result<ObjectReference, ObjectStoreError> {
            let mut first = [0];
            source
                .read_exact(&mut first)
                .map_err(ObjectStoreError::Io)?;
            (self.mutate_source)();
            self.inner.put(&mut first.as_slice().chain(source))
        }

        fn open_verified(
            &self,
            hash: ObjectHash,
        ) -> Result<Box<dyn Read + Send>, ObjectStoreError> {
            self.inner.open_verified(hash)
        }

        fn inventory(
            &self,
            referenced: &BTreeSet<ObjectHash>,
        ) -> Result<ObjectInventory, ObjectStoreError> {
            self.inner.inventory(referenced)
        }
    }

    #[test]
    fn rejects_same_length_edit_or_rename_after_capture_starts() {
        for rename in [false, true] {
            let fixture = Fixture::new();
            let selected = fixture.0.join("Tập 01 巻.epub");
            let moved = fixture.0.join("Đã chuyển.epub");
            fs::write(&selected, b"old bytes").unwrap();
            let file = File::open(&selected).unwrap();
            file.set_modified(UNIX_EPOCH + Duration::from_secs(1))
                .unwrap();
            let store = RacingStore {
                inner: FileObjectStore::new(&fixture.0).unwrap(),
                mutate_source: || {
                    if rename {
                        fs::rename(&selected, &moved).unwrap();
                    }
                    fs::write(&selected, b"new bytes").unwrap();
                },
            };
            assert!(matches!(
                capture_open_source(&store, &selected, file),
                Err(CaptureError::SourceChanged)
            ));
            assert_eq!(fs::read(&selected).unwrap(), b"new bytes");
            if rename {
                assert_eq!(fs::read(&moved).unwrap(), b"old bytes");
            }
        }
    }
}
