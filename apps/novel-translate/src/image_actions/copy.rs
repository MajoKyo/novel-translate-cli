//! A user copy is published once; the selected destination is never truncated.
#[cfg(target_os = "linux")]
mod linux;
#[cfg(not(target_os = "linux"))]
mod transaction;
#[cfg(target_os = "linux")]
pub use linux::FileStamp;
#[cfg(target_os = "linux")]
pub(crate) use linux::save_copy;

use nt_tui::image_actions::ImageActionError as Error;
#[cfg(not(target_os = "linux"))]
use nt_tui::image_actions::OperationLease;
#[cfg(not(target_os = "linux"))]
use std::fs::{self, File, Metadata, OpenOptions};
use std::io;
#[cfg(not(target_os = "linux"))]
use std::io::{Read, Write};
#[cfg(not(target_os = "linux"))]
use std::path::Component;
use std::path::{Path, PathBuf};
#[cfg(not(target_os = "linux"))]
use std::sync::atomic::{AtomicU64, Ordering};

#[cfg(not(target_os = "linux"))]
static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);

#[cfg(not(target_os = "linux"))]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FileStamp {
    identity: [u32; 3],
    modified: [u32; 2],
    size: u64,
    links: u32,
}

#[derive(Clone, Debug)]
pub struct SaveDestination {
    pub path: PathBuf,
    pub(crate) replace: bool,
    pub(crate) observed: Option<FileStamp>,
}

impl SaveDestination {
    pub fn new_file(path: PathBuf) -> Self {
        Self {
            path,
            replace: false,
            observed: None,
        }
    }

    /// Call only after an explicit user confirmation for this existing file.
    pub fn confirmed_replacement(path: PathBuf) -> Result<Self, Error> {
        let observed = observe(&path)?.ok_or(Error::DestinationChanged)?;
        Ok(Self {
            path,
            replace: true,
            observed: Some(observed),
        })
    }

    #[cfg(target_os = "linux")]
    pub fn confirm_linux_replacement(
        path: PathBuf,
        confirm: impl FnOnce(&Path) -> Result<bool, Error>,
    ) -> Result<Option<Self>, Error> {
        linux::confirm_replacement(path, confirm)
    }
}

pub(crate) fn io_error(error: io::Error) -> Error {
    match error.kind() {
        io::ErrorKind::PermissionDenied => Error::PermissionDenied,
        io::ErrorKind::AlreadyExists => Error::DestinationChanged,
        _ => Error::Io,
    }
}

#[cfg(windows)]
fn reparse(metadata: &Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    metadata.file_attributes() & 0x400 != 0
}
#[cfg(not(any(windows, target_os = "linux")))]
fn reparse(metadata: &Metadata) -> bool {
    metadata.file_type().is_symlink()
}

#[cfg(windows)]
fn stamp(file: &File) -> Result<FileStamp, Error> {
    use std::os::windows::io::AsRawHandle;
    #[repr(C)]
    #[derive(Default)]
    struct Information {
        attributes: u32,
        creation: [u32; 2],
        access: [u32; 2],
        modified: [u32; 2],
        serial: u32,
        size_high: u32,
        size_low: u32,
        links: u32,
        index_high: u32,
        index_low: u32,
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetFileInformationByHandle(handle: *mut std::ffi::c_void, info: *mut Information)
        -> i32;
    }
    let mut info = Information::default();
    // The File owns the live handle; the repr(C) output matches the documented
    // BY_HANDLE_FILE_INFORMATION layout and is initialized before the call.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
        return Err(io_error(io::Error::last_os_error()));
    }
    Ok(FileStamp {
        identity: [info.serial, info.index_high, info.index_low],
        modified: info.modified,
        size: u64::from(info.size_high) << 32 | u64::from(info.size_low),
        links: info.links,
    })
}
#[cfg(not(any(windows, target_os = "linux")))]
fn stamp(_file: &File) -> Result<FileStamp, Error> {
    Err(Error::Unavailable)
}

#[cfg(target_os = "linux")]
use linux::observe;

#[cfg(not(target_os = "linux"))]
pub(crate) fn observe(path: &Path) -> Result<Option<FileStamp>, Error> {
    match fs::symlink_metadata(path) {
        Ok(metadata) => {
            if !metadata.is_file() || reparse(&metadata) {
                return Err(Error::UnsafeDestination);
            }
            stamp(&File::open(path).map_err(io_error)?).map(Some)
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(io_error(error)),
    }
}

#[cfg(windows)]
fn pin_directory(path: &Path) -> Result<File, Error> {
    use std::os::windows::fs::OpenOptionsExt;
    let file = OpenOptions::new()
        .read(true)
        .share_mode(3)
        .custom_flags(0x0200_0000 | 0x0020_0000)
        .open(path)
        .map_err(io_error)?;
    let metadata = file.metadata().map_err(io_error)?;
    if !metadata.is_dir() || reparse(&metadata) {
        return Err(Error::UnsafeDestination);
    }
    Ok(file)
}
#[cfg(not(any(windows, target_os = "linux")))]
fn pin_directory(_path: &Path) -> Result<File, Error> {
    Err(Error::Unavailable)
}

fn managed(path: &Path, workspace: &Path) -> bool {
    let Ok(relative) = path.strip_prefix(workspace) else {
        return false;
    };
    let Some(first) = relative.components().next() else {
        return true;
    };
    let first = first.as_os_str().to_string_lossy().to_ascii_lowercase();
    first == "objects" || first == "volumes" || first.starts_with("series.sqlite3")
}

#[cfg(not(target_os = "linux"))]
struct Destination {
    path: PathBuf,
    observed: Option<FileStamp>,
    replace: bool,
    _pins: Vec<File>,
}

#[cfg(not(target_os = "linux"))]
impl Destination {
    fn validate(choice: &SaveDestination, source: &Path, workspace: &Path) -> Result<Self, Error> {
        if !choice.path.is_absolute()
            || choice
                .path
                .components()
                .any(|part| matches!(part, Component::ParentDir))
        {
            return Err(Error::UnsafeDestination);
        }
        let name = choice.path.file_name().ok_or(Error::UnsafeDestination)?;
        if name.to_string_lossy().contains([':', '\0']) {
            return Err(Error::UnsafeDestination);
        }
        let parent = choice.path.parent().ok_or(Error::UnsafeDestination)?;
        let mut pins = Vec::new();
        for directory in parent.ancestors().collect::<Vec<_>>().into_iter().rev() {
            if !directory.as_os_str().is_empty() {
                pins.push(pin_directory(directory)?);
            }
        }
        let path = fs::canonicalize(parent).map_err(io_error)?.join(name);
        let root = fs::canonicalize(workspace).map_err(io_error)?;
        let source = fs::canonicalize(source).map_err(|_| Error::InvalidSource)?;
        if managed(&path, &root) || path == source {
            return Err(Error::UnsafeDestination);
        }
        let observed = observe(&path)?;
        if let Some(target) = &observed {
            // Reject multiply-linked destinations, including aliases whose
            // original managed name lies outside the displayed target path.
            let original = stamp(&File::open(&source).map_err(|_| Error::InvalidSource)?)?;
            if target.links != 1 || target.identity == original.identity {
                return Err(Error::UnsafeDestination);
            }
        }
        if observed != choice.observed || (observed.is_some() && !choice.replace) {
            return Err(Error::DestinationChanged);
        }
        Ok(Self {
            path,
            observed,
            replace: choice.replace,
            _pins: pins,
        })
    }

    fn recheck(&self) -> Result<(), Error> {
        if observe(&self.path)? != self.observed {
            return Err(Error::DestinationChanged);
        }
        Ok(())
    }
}

#[cfg(not(target_os = "linux"))]
struct Temporary {
    path: PathBuf,
    file: Option<File>,
}
#[cfg(not(target_os = "linux"))]
impl Temporary {
    fn create(parent: &Path) -> Result<Self, Error> {
        for _ in 0..128 {
            let index = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
            let path = parent.join(format!(".nt-image-copy-{}-{index}.tmp", std::process::id()));
            match OpenOptions::new().write(true).create_new(true).open(&path) {
                Ok(file) => {
                    return Ok(Self {
                        path,
                        file: Some(file),
                    });
                }
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(io_error(error)),
            }
        }
        Err(Error::Io)
    }
}
#[cfg(not(target_os = "linux"))]
impl Drop for Temporary {
    fn drop(&mut self) {
        self.file.take();
        let _ = fs::remove_file(&self.path);
    }
}

#[cfg(windows)]
fn publish(from: &Path, to: &Path) -> Result<(), Error> {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn MoveFileExW(existing: *const u16, destination: *const u16, flags: u32) -> i32;
    }
    let from: Vec<u16> = from.as_os_str().encode_wide().chain(Some(0)).collect();
    let to: Vec<u16> = to.as_os_str().encode_wide().chain(Some(0)).collect();
    // Same-parent rename only. COPY_ALLOWED is deliberately absent: a fallback
    // copy could expose a partial destination and destroy an old file on error.
    if unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), 8) } == 0 {
        return Err(io_error(io::Error::last_os_error()));
    }
    Ok(())
}
#[cfg(not(any(windows, target_os = "linux")))]
fn publish(_from: &Path, _to: &Path) -> Result<(), Error> {
    Err(Error::Unavailable)
}

#[cfg(not(target_os = "linux"))]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Step {
    Write,
    Sync,
    Publish,
    Observed,
    Locked,
    Staged,
}

#[cfg(not(target_os = "linux"))]
pub(crate) fn save_copy(
    source: &Path,
    workspace: &Path,
    reader: &mut dyn Read,
    length: u64,
    choice: &SaveDestination,
    lease: &OperationLease,
    current: impl FnMut() -> Result<(), Error>,
) -> Result<PathBuf, Error> {
    copy_with_hook(
        source,
        workspace,
        reader,
        length,
        choice,
        lease,
        current,
        |_| Ok(()),
    )
}

#[cfg(not(target_os = "linux"))]
#[allow(clippy::too_many_arguments)]
fn copy_with_hook(
    source: &Path,
    workspace: &Path,
    reader: &mut dyn Read,
    length: u64,
    choice: &SaveDestination,
    lease: &OperationLease,
    mut current: impl FnMut() -> Result<(), Error>,
    mut hook: impl FnMut(Step) -> io::Result<()>,
) -> Result<PathBuf, Error> {
    lease.check()?;
    current()?;
    let destination = Destination::validate(choice, source, workspace)?;
    lease.begin_writing()?;
    let mut temporary =
        Temporary::create(destination.path.parent().ok_or(Error::UnsafeDestination)?)?;
    let mut buffer = [0; 64 * 1024];
    let mut written = 0_u64;
    loop {
        lease.check()?;
        let size = reader.read(&mut buffer).map_err(io_error)?;
        if size == 0 {
            break;
        }
        written = written
            .checked_add(size as u64)
            .filter(|&size| size <= length)
            .ok_or(Error::InvalidSource)?;
        hook(Step::Write).map_err(io_error)?;
        temporary
            .file
            .as_mut()
            .ok_or(Error::Io)?
            .write_all(&buffer[..size])
            .map_err(io_error)?;
    }
    if written != length {
        return Err(Error::InvalidSource);
    }
    hook(Step::Sync).map_err(io_error)?;
    let mut file = temporary.file.take().ok_or(Error::Io)?;
    file.flush().map_err(io_error)?;
    file.sync_all().map_err(io_error)?;
    drop(file);
    lease.check()?;
    current()?;
    hook(Step::Publish).map_err(io_error)?;
    destination.recheck()?;
    hook(Step::Observed).map_err(io_error)?;
    if destination.replace {
        let expected = destination
            .observed
            .as_ref()
            .ok_or(Error::DestinationChanged)?;
        transaction::replace(
            &temporary.path,
            &destination.path,
            expected,
            lease,
            &mut current,
            &mut hook,
        )?;
    } else {
        lease.commit(|| publish(&temporary.path, &destination.path))?;
    }
    // Return the user's verified choice for display, keeping the internal
    // canonical filesystem namespace out of the success notice.
    Ok(choice.path.clone())
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::io::Cursor;
    struct Temp(PathBuf);
    impl Temp {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!(
                "nt-image-copy-tests-{}-{}",
                std::process::id(),
                NEXT_TEMP.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&path).unwrap();
            fs::create_dir(path.join("workspace")).unwrap();
            fs::write(path.join("source.png"), b"verified image bytes").unwrap();
            Self(path)
        }
        fn run(
            &self,
            choice: &SaveDestination,
            lease: &OperationLease,
            hook: impl FnMut(Step) -> io::Result<()>,
        ) -> Result<PathBuf, Error> {
            copy_with_hook(
                &self.0.join("source.png"),
                &self.0.join("workspace"),
                &mut Cursor::new(b"verified image bytes"),
                20,
                choice,
                lease,
                || Ok(()),
                hook,
            )
        }
        fn no_partial(&self) {
            assert!(!fs::read_dir(&self.0).unwrap().any(|entry| {
                entry
                    .unwrap()
                    .file_name()
                    .to_string_lossy()
                    .starts_with(".nt-image-copy-")
            }));
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn f01_full_copy_rejects_an_external_write_after_its_last_ordinary_observation() {
        let temp = Temp::new();
        let path = temp.0.join("consented.png");
        fs::write(&path, b"consented destination").unwrap();
        let choice = SaveDestination::confirmed_replacement(path.clone()).unwrap();
        let result = temp.run(&choice, &OperationLease::default(), |step| {
            if step == Step::Observed {
                fs::write(&path, b"unconsented newer user destination")?;
            }
            Ok(())
        });
        assert_eq!(result, Err(Error::DestinationChanged));
        assert_eq!(
            fs::read(path).unwrap(),
            b"unconsented newer user destination"
        );
        temp.no_partial();
    }

    #[test]
    fn f01_full_copy_rejects_an_external_path_swap_after_last_ordinary_observation() {
        let temp = Temp::new();
        let path = temp.0.join("consented.png");
        let displaced = temp.0.join("user-renamed.png");
        fs::write(&path, b"consented destination").unwrap();
        let choice = SaveDestination::confirmed_replacement(path.clone()).unwrap();
        let result = temp.run(&choice, &OperationLease::default(), |step| {
            if step == Step::Observed {
                fs::rename(&path, &displaced)?;
                fs::write(&path, b"different user file at the same name")?;
            }
            Ok(())
        });
        assert_eq!(result, Err(Error::DestinationChanged));
        assert_eq!(
            fs::read(path).unwrap(),
            b"different user file at the same name"
        );
        assert_eq!(fs::read(displaced).unwrap(), b"consented destination");
        temp.no_partial();
    }

    #[test]
    fn transaction_ownership_blocks_outside_writes_and_path_swaps_until_complete_publication() {
        let temp = Temp::new();
        let path = temp.0.join("consented.png");
        let swapped = temp.0.join("external-swap.png");
        fs::write(&path, b"old destination").unwrap();
        let choice = SaveDestination::confirmed_replacement(path.clone()).unwrap();
        let mut locked = false;
        let mut staged = false;
        temp.run(&choice, &OperationLease::default(), |step| {
            if step == Step::Locked || step == Step::Staged {
                assert!(
                    OpenOptions::new().write(true).open(&path).is_err(),
                    "external writer must not gain access"
                );
                assert!(
                    fs::rename(&path, &swapped).is_err(),
                    "external path swap must not break ownership"
                );
                assert_eq!(
                    fs::read(&path).unwrap(),
                    b"old destination",
                    "private staged rename cannot expose a partial or new public file"
                );
                if step == Step::Locked {
                    locked = true;
                } else {
                    staged = true;
                }
            }
            Ok(())
        })
        .unwrap();
        assert!(locked && staged);
        assert_eq!(fs::read(path).unwrap(), b"verified image bytes");
        assert!(!swapped.exists());
        temp.no_partial();
    }

    #[test]
    fn already_open_writer_causes_safe_conflict_without_replacing_its_file() {
        let temp = Temp::new();
        let path = temp.0.join("busy.png");
        fs::write(&path, b"existing user data").unwrap();
        let choice = SaveDestination::confirmed_replacement(path.clone()).unwrap();
        let writer = OpenOptions::new().write(true).open(&path).unwrap();
        let result = temp.run(&choice, &OperationLease::default(), |_| Ok(()));
        drop(writer);
        assert_eq!(result, Err(Error::DestinationChanged));
        assert_eq!(fs::read(path).unwrap(), b"existing user data");
        temp.no_partial();
    }

    #[test]
    fn failure_or_cancellation_after_private_rename_rolls_back_and_removes_owned_temp() {
        for cancel in [false, true] {
            let temp = Temp::new();
            let path = temp.0.join("old.png");
            fs::write(&path, b"old destination").unwrap();
            let choice = SaveDestination::confirmed_replacement(path.clone()).unwrap();
            let lease = OperationLease::default();
            let mut staged = false;
            let result = temp.run(&choice, &lease, |step| {
                if step == Step::Staged {
                    staged = true;
                    assert_eq!(fs::read(&path).unwrap(), b"old destination");
                    if cancel {
                        lease.cancel();
                    } else {
                        return Err(io::Error::other("injected after private rename"));
                    }
                }
                Ok(())
            });
            assert!(staged);
            assert_eq!(
                result,
                Err(if cancel { Error::Cancelled } else { Error::Io })
            );
            assert_eq!(fs::read(path).unwrap(), b"old destination");
            temp.no_partial();
        }
    }

    #[test]
    fn unicode_copy_and_explicit_replacement_preserve_exact_bytes() {
        let temp = Temp::new();
        let path = temp.0.join("bản sao 日本語.png");
        assert_eq!(
            temp.run(
                &SaveDestination::new_file(path.clone()),
                &OperationLease::default(),
                |_| Ok(()),
            )
            .unwrap(),
            path,
            "success displays the exact chosen path, not an internal namespace"
        );
        assert_eq!(fs::read(&path).unwrap(), b"verified image bytes");
        fs::write(&path, b"old destination").unwrap();
        let choice = SaveDestination::confirmed_replacement(path.clone()).unwrap();
        temp.run(&choice, &OperationLease::default(), |_| Ok(()))
            .unwrap();
        assert_eq!(fs::read(path).unwrap(), b"verified image bytes");
        temp.no_partial();
    }

    #[test]
    fn collision_without_consent_or_changed_after_consent_is_rejected() {
        let temp = Temp::new();
        let path = temp.0.join("old.png");
        fs::write(&path, b"old").unwrap();
        assert_eq!(
            temp.run(
                &SaveDestination::new_file(path.clone()),
                &OperationLease::default(),
                |_| Ok(())
            ),
            Err(Error::DestinationChanged)
        );
        let choice = SaveDestination::confirmed_replacement(path.clone()).unwrap();
        fs::write(&path, b"changed by another writer").unwrap();
        assert_eq!(
            temp.run(&choice, &OperationLease::default(), |_| Ok(())),
            Err(Error::DestinationChanged)
        );
        assert_eq!(fs::read(path).unwrap(), b"changed by another writer");
        temp.no_partial();
    }

    #[test]
    fn write_sync_publish_and_permission_failures_keep_old_destination_and_clean_temp() {
        for failed in [Step::Write, Step::Sync, Step::Publish] {
            for kind in [io::ErrorKind::PermissionDenied, io::ErrorKind::Other] {
                let temp = Temp::new();
                let path = temp.0.join("old.png");
                fs::write(&path, b"old destination").unwrap();
                let choice = SaveDestination::confirmed_replacement(path.clone()).unwrap();
                let result = temp.run(&choice, &OperationLease::default(), |step| {
                    if step == failed {
                        Err(io::Error::from(kind))
                    } else {
                        Ok(())
                    }
                });
                assert_eq!(
                    result,
                    Err(if kind == io::ErrorKind::PermissionDenied {
                        Error::PermissionDenied
                    } else {
                        Error::Io
                    })
                );
                assert_eq!(fs::read(path).unwrap(), b"old destination");
                temp.no_partial();
            }
        }
    }

    #[test]
    fn cancel_after_partial_write_does_not_replace_old_file() {
        let temp = Temp::new();
        let path = temp.0.join("old.png");
        fs::write(&path, b"old").unwrap();
        let choice = SaveDestination::confirmed_replacement(path.clone()).unwrap();
        let lease = OperationLease::default();
        assert_eq!(
            temp.run(&choice, &lease, |step| {
                if step == Step::Write {
                    lease.cancel();
                }
                Ok(())
            }),
            Err(Error::Cancelled)
        );
        assert_eq!(fs::read(path).unwrap(), b"old");
        temp.no_partial();
    }

    #[test]
    fn source_hardlink_managed_database_object_and_snapshot_are_rejected() {
        let temp = Temp::new();
        let source = temp.0.join("source.png");
        let alias = temp.0.join("alias.png");
        fs::hard_link(&source, &alias).unwrap();
        for path in [&source, &alias] {
            let choice = SaveDestination::confirmed_replacement(path.clone()).unwrap();
            assert_eq!(
                temp.run(&choice, &OperationLease::default(), |_| Ok(())),
                Err(Error::UnsafeDestination)
            );
        }
        for name in [
            "series.sqlite3",
            "series.sqlite3-wal",
            "series.sqlite3.backup-1",
        ] {
            let path = temp.0.join("workspace").join(name);
            assert_eq!(
                temp.run(
                    &SaveDestination::new_file(path),
                    &OperationLease::default(),
                    |_| Ok(())
                ),
                Err(Error::UnsafeDestination)
            );
        }
        for directory in ["objects", "volumes"] {
            let folder = temp.0.join("workspace").join(directory);
            fs::create_dir(&folder).unwrap();
            assert_eq!(
                temp.run(
                    &SaveDestination::new_file(folder.join("copy.png")),
                    &OperationLease::default(),
                    |_| Ok(())
                ),
                Err(Error::UnsafeDestination)
            );
        }
        assert_eq!(fs::read(source).unwrap(), b"verified image bytes");
        temp.no_partial();
    }

    #[test]
    fn read_error_after_a_real_partial_write_preserves_old_bytes_and_removes_temp() {
        struct FailingRead {
            first: bool,
        }
        impl Read for FailingRead {
            fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
                if !self.first {
                    return Err(io::Error::other("injected after 64KiB"));
                }
                self.first = false;
                bytes.fill(7);
                Ok(bytes.len())
            }
        }
        let temp = Temp::new();
        let path = temp.0.join("old.png");
        fs::write(&path, b"old").unwrap();
        let choice = SaveDestination::confirmed_replacement(path.clone()).unwrap();
        let mut writes = 0;
        let result = copy_with_hook(
            &temp.0.join("source.png"),
            &temp.0.join("workspace"),
            &mut FailingRead { first: true },
            128 * 1024,
            &choice,
            &OperationLease::default(),
            || Ok(()),
            |step| {
                if step == Step::Write {
                    writes += 1;
                }
                Ok(())
            },
        );
        assert_eq!(result, Err(Error::Io));
        assert_eq!(
            writes, 1,
            "one full chunk actually reached the temporary file before read failure"
        );
        assert_eq!(fs::read(path).unwrap(), b"old");
        temp.no_partial();
    }

    #[test]
    fn collision_appearing_during_copy_and_stale_version_before_publish_are_not_overwritten() {
        let temp = Temp::new();
        let path = temp.0.join("race.png");
        let result = temp.run(
            &SaveDestination::new_file(path.clone()),
            &OperationLease::default(),
            |step| {
                if step == Step::Publish {
                    fs::write(&path, b"another file")?;
                }
                Ok(())
            },
        );
        assert_eq!(result, Err(Error::DestinationChanged));
        assert_eq!(fs::read(&path).unwrap(), b"another file");
        let choice = SaveDestination::confirmed_replacement(path.clone()).unwrap();
        let mut checks = 0;
        let result = save_copy(
            &temp.0.join("source.png"),
            &temp.0.join("workspace"),
            &mut Cursor::new(b"verified image bytes"),
            20,
            &choice,
            &OperationLease::default(),
            || {
                checks += 1;
                if checks > 1 {
                    Err(Error::Stale)
                } else {
                    Ok(())
                }
            },
        );
        assert_eq!(result, Err(Error::Stale));
        assert_eq!(checks, 2);
        assert_eq!(fs::read(path).unwrap(), b"another file");
        temp.no_partial();
    }
}
