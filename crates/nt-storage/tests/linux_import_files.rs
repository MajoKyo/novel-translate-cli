#![cfg(target_os = "linux")]

use nt_application::object_store::{ImmutableObjectStore, ObjectStoreError};
use nt_domain::workspace::VolumeId;
use nt_storage::{FileImportSourceStore, FileObjectStore};
use std::fs;
use std::io::{self, Read};
use std::os::unix::fs::{MetadataExt, symlink};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "nt-linux-import-files-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn materialized_image_is_verified_and_case_conflicts_preserve_the_first_file() {
    let temp = Fixture::new();
    let volume = VolumeId::parse("11111111111111111111111111111111").unwrap();
    let snapshot = [2; 32];
    let sources = FileImportSourceStore::new(&temp.0).unwrap();
    let objects = FileObjectStore::new(&temp.0).unwrap();
    let bytes = b"image bytes";
    let expected = objects.put(&mut bytes.as_slice()).unwrap();
    let original = "OPS/Images/Ảnh Nhật.png";
    let pinned = sources
        .materialize(&volume, snapshot, original, expected, &mut bytes.as_slice())
        .unwrap();
    let materialized = temp.0.join(&pinned.relative_path);
    let object = temp
        .0
        .join("objects")
        .join(format!("{}.blob", expected.hash));
    assert_ne!(
        fs::metadata(&materialized).unwrap().ino(),
        fs::metadata(object).unwrap().ino()
    );
    assert_eq!(fs::read(&materialized).unwrap(), bytes);
    let reopened = sources
        .open_verified(&volume, snapshot, original, expected)
        .unwrap();
    assert_eq!(reopened.relative_path, pinned.relative_path);
    assert!(matches!(
        sources.materialize(
            &volume,
            snapshot,
            "OPS/Images/ảnh nhật.png",
            expected,
            &mut bytes.as_slice()
        ),
        Err(ObjectStoreError::ObjectConflict)
    ));
    assert_eq!(fs::read(materialized).unwrap(), bytes);
}

#[test]
fn a_failed_copy_or_linked_parent_does_not_publish_a_snapshot_image() {
    struct FailAfterFirstRead(bool);
    impl Read for FailAfterFirstRead {
        fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
            if self.0 {
                return Err(io::Error::other("injected copy failure"));
            }
            self.0 = true;
            output[0] = b'i';
            Ok(1)
        }
    }

    let temp = Fixture::new();
    let volume = VolumeId::parse("11111111111111111111111111111111").unwrap();
    let snapshot = [3; 32];
    let sources = FileImportSourceStore::new(&temp.0).unwrap();
    let expected = FileObjectStore::new(&temp.0)
        .unwrap()
        .put(&mut b"image".as_slice())
        .unwrap();
    let path = "OPS/Images/cover.png";
    let dest = temp
        .0
        .join(FileImportSourceStore::source_relative_path(&volume, snapshot, path).unwrap());
    assert!(matches!(
        sources.materialize(
            &volume,
            snapshot,
            path,
            expected,
            &mut FailAfterFirstRead(false)
        ),
        Err(ObjectStoreError::Io(_))
    ));
    let parent = dest.parent().unwrap();
    assert!(fs::read_dir(parent).unwrap().next().is_none());
    fs::remove_dir(parent).unwrap();
    let external = temp.0.join("unrelated");
    fs::create_dir(&external).unwrap();
    symlink(&external, parent).unwrap();
    assert!(matches!(
        sources.materialize(&volume, snapshot, path, expected, &mut b"image".as_slice()),
        Err(ObjectStoreError::UnsupportedFilesystem)
    ));
    assert!(fs::read_dir(external).unwrap().next().is_none());
}

#[test]
fn verified_sources_do_not_keep_open_descriptors() {
    let temp = Fixture::new();
    let root = fs::canonicalize(&temp.0).unwrap();
    let volume = VolumeId::parse("11111111111111111111111111111111").unwrap();
    let snapshot = [4; 32];
    let sources = FileImportSourceStore::new(&root).unwrap();
    let bytes = b"verified image";
    let expected = FileObjectStore::new(&root)
        .unwrap()
        .put(&mut bytes.as_slice())
        .unwrap();
    let verified: Vec<_> = (0..96)
        .map(|index| {
            let path = format!("OPS/Images/{index}.png");
            sources
                .materialize(&volume, snapshot, &path, expected, &mut bytes.as_slice())
                .unwrap();
            sources
                .open_verified(&volume, snapshot, &path, expected)
                .unwrap()
        })
        .collect();

    assert!(
        fs::read_dir("/proc/self/fd")
            .unwrap()
            .filter_map(Result::ok)
            .filter_map(|entry| fs::read_link(entry.path()).ok())
            .all(|path| !path.starts_with(&root))
    );
    assert_eq!(verified.len(), 96);
}
