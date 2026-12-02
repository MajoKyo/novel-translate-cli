use std::ffi::CString;
use std::fs::{self, File, Metadata, OpenOptions};
use std::io::{self, ErrorKind};
use std::os::fd::AsRawFd;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use super::{ObjectStoreError, map_io_error};

pub(super) fn descriptor_path(file: &File) -> PathBuf {
    PathBuf::from(format!("/proc/self/fd/{}", file.as_raw_fd()))
}

pub(super) fn open_directory(path: &Path) -> Result<File, ObjectStoreError> {
    OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
        .open(path)
        .map_err(open_error)
}

pub(super) fn open_source(path: &Path) -> Result<File, ObjectStoreError> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
        .map_err(open_error)?;
    if !file.metadata().map_err(map_io_error)?.is_file() {
        return Err(ObjectStoreError::UnsupportedFilesystem);
    }
    Ok(file)
}

fn open_error(error: io::Error) -> ObjectStoreError {
    match error.raw_os_error() {
        Some(libc::ELOOP | libc::ENOTDIR) => ObjectStoreError::UnsupportedFilesystem,
        Some(libc::ENOENT) => ObjectStoreError::ObjectNotFound,
        _ => map_io_error(error),
    }
}

pub(super) fn create_directory(path: &Path) -> Result<(), ObjectStoreError> {
    match fs::create_dir(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == ErrorKind::AlreadyExists => Ok(()),
        Err(error) => Err(map_io_error(error)),
    }
}

pub(super) fn create_anonymous(directory: &Path) -> Result<File, ObjectStoreError> {
    OpenOptions::new()
        .read(true)
        .write(true)
        .mode(0o600)
        .custom_flags(libc::O_TMPFILE)
        .open(directory)
        .map_err(map_io_error)
}

pub(super) fn publish(file: &File, destination: &Path) -> io::Result<()> {
    let source = CString::new(descriptor_path(file).as_os_str().as_bytes())?;
    let target = CString::new(destination.as_os_str().as_bytes())?;
    // Follow the trusted descriptor link, then atomically create the target
    // name. The destination parent is held open by the caller.
    let result = unsafe {
        libc::linkat(
            libc::AT_FDCWD,
            source.as_ptr(),
            libc::AT_FDCWD,
            target.as_ptr(),
            libc::AT_SYMLINK_FOLLOW,
        )
    };
    if result == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

pub(super) fn require_bound_directories(
    root: &Path,
    relative: &str,
    identities: &[DirectoryIdentity],
) -> Result<(), ObjectStoreError> {
    let mut path = root.to_owned();
    for (part, expected) in std::iter::once("")
        .chain(relative.split('/'))
        .zip(identities)
    {
        path.push(part);
        require_directory_identity(&path, *expected)?;
    }
    Ok(())
}

pub(super) fn require_bound_directory(path: &Path, file: &File) -> Result<(), ObjectStoreError> {
    require_directory_identity(path, directory_identity(file)?)
}

pub(super) type DirectoryIdentity = (u64, u64);

pub(super) fn directory_identity(file: &File) -> Result<DirectoryIdentity, ObjectStoreError> {
    let metadata = file.metadata().map_err(map_io_error)?;
    Ok((metadata.dev(), metadata.ino()))
}

fn require_directory_identity(
    path: &Path,
    expected: DirectoryIdentity,
) -> Result<(), ObjectStoreError> {
    let actual = fs::symlink_metadata(path).map_err(open_error)?;
    if !actual.is_dir() || expected != (actual.dev(), actual.ino()) {
        return Err(ObjectStoreError::UnsupportedFilesystem);
    }
    Ok(())
}

pub(super) fn require_same_file(left: &Metadata, right: &Metadata) -> Result<(), ObjectStoreError> {
    if !left.is_file() {
        return Err(ObjectStoreError::ObjectConflict);
    }
    FileStamp::from_metadata(left).require(right)
}

#[derive(Eq, PartialEq)]
pub(super) struct FileStamp {
    identity: (u64, u64),
    size: u64,
    modified: (i64, i64),
    changed: (i64, i64),
}

impl FileStamp {
    pub(super) fn from_metadata(metadata: &Metadata) -> Self {
        Self {
            identity: (metadata.dev(), metadata.ino()),
            size: metadata.len(),
            modified: (metadata.mtime(), metadata.mtime_nsec()),
            changed: (metadata.ctime(), metadata.ctime_nsec()),
        }
    }

    pub(super) fn require(&self, metadata: &Metadata) -> Result<(), ObjectStoreError> {
        if !metadata.is_file() || *self != Self::from_metadata(metadata) {
            return Err(ObjectStoreError::ObjectConflict);
        }
        Ok(())
    }
}
