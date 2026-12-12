//! Capture preflight inputs without opening SQLite on the source workspace.

use std::ffi::{CString, OsStr, OsString};
use std::fs::{self, File, Metadata, OpenOptions};
use std::io::{self, ErrorKind, Write};
use std::mem::MaybeUninit;
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::Path;
use std::thread;

use nt_application::workspace::WorkspaceError;
use rusqlite::{Connection, MAIN_DB, OpenFlags, ffi};

use super::{map_linux_snapshot_error, map_sqlite_error};

// Lock positions from the bundled SQLite Unix VFS. Open-file-description
// locks also conflict with SQLite connections in the same process.
const DB_LOCK_START: libc::off_t = 0x4000_0000;
const DB_LOCK_LENGTH: libc::off_t = 512;
const WAL_WRITE_CHECKPOINT_RECOVERY_START: libc::off_t = 120;
const WAL_WRITE_CHECKPOINT_RECOVERY_LENGTH: libc::off_t = 3;
const SHM_DEADMAN_SWITCH: libc::off_t = 128;

pub(super) fn ensure_local_volume(path: &Path) -> io::Result<()> {
    let directory = open_directory(path)?;
    let mut stats = MaybeUninit::<libc::statfs>::uninit();
    // The directory owns the descriptor. fstatfs initializes stats on success.
    if unsafe { libc::fstatfs(directory.as_raw_fd(), stats.as_mut_ptr()) } == -1 {
        return Err(io::Error::last_os_error());
    }
    match unsafe { stats.assume_init() }.f_type {
        libc::EXT4_SUPER_MAGIC
        | libc::XFS_SUPER_MAGIC
        | libc::BTRFS_SUPER_MAGIC
        | libc::TMPFS_MAGIC => Ok(()),
        _ => Err(ErrorKind::Unsupported.into()),
    }
}

pub(super) fn check_snapshot_support() -> io::Result<()> {
    in_isolated_file_table(|| Ok(()))
}

pub(super) fn copy_validation_inputs(
    database: &Path,
    destination: &Path,
) -> io::Result<SnapshotSource> {
    in_isolated_file_table(|| copy_locked(database, destination))
}

fn in_isolated_file_table<T: Send>(work: impl FnOnce() -> io::Result<T> + Send) -> io::Result<T> {
    thread::scope(|scope| {
        let worker = thread::Builder::new().spawn_scoped(scope, move || {
            isolate_file_descriptors()?;
            work()
        })?;
        worker
            .join()
            .map_err(|_| io::Error::other("workspace snapshot worker failed"))?
    })
}

fn isolate_file_descriptors() -> io::Result<()> {
    // Closing a plain descriptor can release every POSIX lock on that inode
    // owned by the calling thread's file table, including another SQLite
    // connection's locks. Only this short-lived worker uses its private table.
    // The unsigned maximum is past every valid descriptor; no fd is closed.
    let result = unsafe {
        libc::syscall(
            libc::SYS_close_range,
            u32::MAX,
            u32::MAX,
            libc::CLOSE_RANGE_UNSHARE,
        )
    };
    if result == 0 {
        return Ok(());
    }
    let error = io::Error::last_os_error();
    match error.raw_os_error() {
        Some(libc::ENOSYS | libc::EINVAL | libc::EPERM) => Err(ErrorKind::Unsupported.into()),
        _ => Err(error),
    }
}

fn copy_locked(database: &Path, destination: &Path) -> io::Result<SnapshotSource> {
    let parent = database.parent().ok_or(ErrorKind::InvalidInput)?;
    let database_name = database.file_name().ok_or(ErrorKind::InvalidInput)?;
    let directory = open_directory(parent)?;
    let database = open_regular(&directory, database_name)?;
    lock_shared(&database, DB_LOCK_START, DB_LOCK_LENGTH)?;

    let shm_name = with_suffix(database_name, "-shm");
    let shm = open_optional(&directory, &shm_name)?;
    if let Some(shm) = &shm {
        lock_shared(
            shm,
            WAL_WRITE_CHECKPOINT_RECOVERY_START,
            WAL_WRITE_CHECKPOINT_RECOVERY_LENGTH,
        )?;
        lock_shared(shm, SHM_DEADMAN_SWITCH, 1)?;
    }
    let shm_id = shm
        .as_ref()
        .map(File::metadata)
        .transpose()?
        .as_ref()
        .map(identity);

    let mut inputs = [
        (database_name.to_owned(), Some(database)),
        (with_suffix(database_name, "-wal"), None),
        (with_suffix(database_name, "-journal"), None),
    ];
    for (name, source) in &mut inputs[1..] {
        *source = open_optional(&directory, name)?;
    }
    let before: Vec<_> = inputs
        .iter()
        .map(|(_, source)| file_stamp(source.as_ref()))
        .collect::<io::Result<_>>()?;
    let source = SnapshotSource {
        directory: identity(&directory.metadata()?),
        database: before[0].ok_or(ErrorKind::InvalidData)?,
        sidecars: [before[1], before[2]],
    };
    for (name, source) in &mut inputs {
        if let Some(source) = source {
            let mut copy = OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(destination.join(name))?;
            io::copy(source, &mut copy)?;
            copy.flush()?;
        }
    }

    // A new WAL connection can appear when there was no SHM to lock. Reject
    // that race, detached directory names, and changes outside SQLite's locks.
    if identity(&fs::symlink_metadata(parent)?) != source.directory
        || open_optional(&directory, &shm_name)?
            .as_ref()
            .map(File::metadata)
            .transpose()?
            .as_ref()
            .map(identity)
            != shm_id
    {
        return Err(ErrorKind::WouldBlock.into());
    }
    for ((name, source), expected) in inputs.iter().zip(before) {
        if file_stamp(source.as_ref())? != expected
            || file_stamp(open_optional(&directory, name)?.as_ref())? != expected
        {
            return Err(ErrorKind::WouldBlock.into());
        }
    }
    Ok(source)
}

#[derive(Clone, Copy)]
pub(super) struct SnapshotSource {
    directory: (u64, u64),
    database: FileStamp,
    sidecars: [Option<FileStamp>; 2],
}

impl SnapshotSource {
    pub(super) fn open_live_database(&self, path: &Path) -> Result<Connection, WorkspaceError> {
        self.require_current(path)
            .map_err(map_linux_snapshot_error)?;
        let connection = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_WRITE
                | OpenFlags::SQLITE_OPEN_NO_MUTEX
                | OpenFlags::SQLITE_OPEN_NOFOLLOW,
        )
        .map_err(map_sqlite_error)?;
        if connection.is_readonly(MAIN_DB).map_err(map_sqlite_error)? {
            return Err(WorkspaceError::PermissionDenied);
        }

        // Confirm the SQLite handle still names the database at the path we
        // captured, before configuring a writer or running migrations.
        let mut moved: libc::c_int = 0;
        let status = unsafe {
            ffi::sqlite3_file_control(
                connection.handle(),
                MAIN_DB.as_ptr(),
                ffi::SQLITE_FCNTL_HAS_MOVED,
                (&mut moved as *mut libc::c_int).cast(),
            )
        };
        if status != ffi::SQLITE_OK || moved != 0 {
            return Err(WorkspaceError::Busy);
        }
        self.require_current(path)
            .map_err(map_linux_snapshot_error)?;
        Ok(connection)
    }

    fn require_current(&self, path: &Path) -> io::Result<()> {
        let parent = path.parent().ok_or(ErrorKind::InvalidInput)?;
        let directory = fs::symlink_metadata(parent)?;
        let database = fs::symlink_metadata(path)?;
        if !directory.is_dir()
            || !database.is_file()
            || identity(&directory) != self.directory
            || FileStamp::from_metadata(&database) != self.database
        {
            return Err(ErrorKind::WouldBlock.into());
        }
        for (suffix, expected) in ["-wal", "-journal"].into_iter().zip(self.sidecars) {
            let actual = match fs::symlink_metadata(with_suffix(path.as_os_str(), suffix)) {
                Ok(metadata) if metadata.is_file() => Some(FileStamp::from_metadata(&metadata)),
                Ok(_) => return Err(ErrorKind::WouldBlock.into()),
                Err(error) if error.kind() == ErrorKind::NotFound => None,
                Err(error) => return Err(error),
            };
            if actual != expected {
                return Err(ErrorKind::WouldBlock.into());
            }
        }
        Ok(())
    }
}

fn with_suffix(name: &OsStr, suffix: &str) -> OsString {
    let mut result = name.to_owned();
    result.push(suffix);
    result
}

fn open_directory(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
        .open(path)
}

fn open_optional(directory: &File, name: &OsStr) -> io::Result<Option<File>> {
    match open_regular(directory, name) {
        Ok(file) => Ok(Some(file)),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

fn open_regular(directory: &File, name: &OsStr) -> io::Result<File> {
    let name = CString::new(name.as_bytes()).map_err(|_| ErrorKind::InvalidInput)?;
    let flags = libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_CLOEXEC | libc::O_NONBLOCK;
    // name is a single component owned by CString and directory pins its parent.
    let fd = unsafe { libc::openat(directory.as_raw_fd(), name.as_ptr(), flags) };
    if fd == -1 {
        let error = io::Error::last_os_error();
        return if error.raw_os_error() == Some(libc::ELOOP) {
            Err(ErrorKind::InvalidData.into())
        } else {
            Err(error)
        };
    }
    // A successful openat returns an owned descriptor.
    let file = unsafe { File::from_raw_fd(fd) };
    if file.metadata()?.is_file() {
        Ok(file)
    } else {
        Err(ErrorKind::InvalidData.into())
    }
}

fn lock_shared(file: &File, start: libc::off_t, length: libc::off_t) -> io::Result<()> {
    let lock = libc::flock {
        l_type: libc::F_RDLCK as libc::c_short,
        l_whence: libc::SEEK_SET as libc::c_short,
        l_start: start,
        l_len: length,
        l_pid: 0,
    };
    // fcntl reads this initialized flock and the descriptor remains alive.
    match unsafe { libc::fcntl(file.as_raw_fd(), libc::F_OFD_SETLK, &lock) } {
        -1 => {
            let error = io::Error::last_os_error();
            match error.raw_os_error() {
                Some(libc::EACCES | libc::EAGAIN) => Err(ErrorKind::WouldBlock.into()),
                Some(libc::EINVAL | libc::ENOSYS) => Err(ErrorKind::Unsupported.into()),
                _ => Err(error),
            }
        }
        _ => Ok(()),
    }
}

fn identity(metadata: &Metadata) -> (u64, u64) {
    (metadata.dev(), metadata.ino())
}

#[derive(Clone, Copy, Eq, PartialEq)]
struct FileStamp {
    identity: (u64, u64),
    size: u64,
    modified: (i64, i64),
    changed: (i64, i64),
}

impl FileStamp {
    fn from_metadata(metadata: &Metadata) -> Self {
        Self {
            identity: identity(metadata),
            size: metadata.len(),
            modified: (metadata.mtime(), metadata.mtime_nsec()),
            changed: (metadata.ctime(), metadata.ctime_nsec()),
        }
    }
}

fn file_stamp(file: Option<&File>) -> io::Result<Option<FileStamp>> {
    file.map(|file| {
        file.metadata()
            .map(|metadata| FileStamp::from_metadata(&metadata))
    })
    .transpose()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn live_open_rejects_changed_inputs_after_snapshot() {
        let root = super::super::create_validation_directory().unwrap();
        let database = root.join(super::super::DATABASE_FILE);
        let snapshot = root.join("snapshot");
        fs::create_dir(&snapshot).unwrap();
        Connection::open(&database)
            .unwrap()
            .execute_batch("CREATE TABLE fixture (id INTEGER);")
            .unwrap();
        let source = copy_validation_inputs(&database, &snapshot).unwrap();
        drop(source.open_live_database(&database).unwrap());

        let wal = with_suffix(database.as_os_str(), "-wal");
        fs::write(&wal, b"new WAL file").unwrap();
        assert!(matches!(
            source.open_live_database(&database),
            Err(WorkspaceError::Busy)
        ));
        fs::remove_file(wal).unwrap();

        let previous = root.join("previous.sqlite3");
        fs::rename(&database, &previous).unwrap();
        fs::copy(&previous, &database).unwrap();
        let result = source.open_live_database(&database);
        fs::remove_dir_all(root).unwrap();
        assert!(matches!(result, Err(WorkspaceError::Busy)));
    }
}
