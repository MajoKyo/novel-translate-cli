//! Publish complete image bytes using a pinned Linux directory.

mod xfs;

use super::{Error, SaveDestination, io_error, managed};
use nt_tui::image_actions::OperationLease;
use std::ffi::{CString, OsStr};
use std::fs::{self, File, Metadata, OpenOptions};
use std::io::{self, ErrorKind, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Component, Path, PathBuf};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FileStamp {
    identity: (u64, u64),
    length: u64,
    links: u64,
    modified: (i64, i64),
    changed: (i64, i64),
}

impl FileStamp {
    fn new(metadata: &Metadata) -> Self {
        Self {
            identity: identity(metadata),
            length: metadata.len(),
            links: metadata.nlink(),
            modified: (metadata.mtime(), metadata.mtime_nsec()),
            changed: (metadata.ctime(), metadata.ctime_nsec()),
        }
    }
}

pub(super) fn observe(path: &Path) -> Result<Option<FileStamp>, Error> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_file() => Ok(Some(FileStamp::new(&metadata))),
        Ok(_) => Err(Error::UnsafeDestination),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(io_error(error)),
    }
}

struct Parent {
    directories: Vec<(PathBuf, File)>,
}

impl Parent {
    fn open(path: &Path) -> Result<Self, Error> {
        let mut directories = Vec::new();
        let mut absolute = PathBuf::new();
        for component in path.components() {
            absolute.push(component);
            let anchored = match (directories.last(), component) {
                (Some((_, directory)), Component::Normal(name)) => {
                    descriptor_path(directory).join(name)
                }
                (None, Component::RootDir) => absolute.clone(),
                _ => return Err(Error::UnsafeDestination),
            };
            let file = OpenOptions::new()
                .read(true)
                .custom_flags(libc::O_PATH | libc::O_DIRECTORY | libc::O_NOFOLLOW)
                .open(&anchored)
                .map_err(|error| match error.raw_os_error() {
                    Some(libc::ELOOP | libc::ENOTDIR) => Error::UnsafeDestination,
                    _ => io_error(error),
                })?;
            directories.push((absolute.clone(), file));
        }
        if directories.is_empty() {
            return Err(Error::UnsafeDestination);
        }
        let parent = Self { directories };
        parent.check_binding()?;
        Ok(parent)
    }

    fn directory(&self) -> &File {
        &self
            .directories
            .last()
            .expect("an absolute path has a root")
            .1
    }

    fn check_binding(&self) -> Result<(), Error> {
        for (path, directory) in &self.directories {
            let expected = directory.metadata().map_err(io_error)?;
            let actual = fs::symlink_metadata(path).map_err(|_| Error::DestinationChanged)?;
            if !actual.is_dir() || identity(&expected) != identity(&actual) {
                return Err(Error::DestinationChanged);
            }
        }
        Ok(())
    }

    fn require_stable_replacement_path(&self) -> Result<(), Error> {
        self.check_binding()?;
        // XFS owns the destination inode during a conditional exchange. It
        // does not lock ancestor names. Every directory containing one of
        // those names must exclude normal users from renaming its entries.
        if unsafe { libc::geteuid() } == 0 {
            return Err(Error::UnsupportedDestination);
        }
        for (_, directory) in &self.directories[..self.directories.len() - 1] {
            let metadata = directory.metadata().map_err(io_error)?;
            if metadata.uid() != 0 || metadata.mode() & 0o022 != 0 {
                return Err(Error::UnsupportedDestination);
            }
        }
        Ok(())
    }

    fn publish_at(
        &self,
        path: &Path,
        published_identity: (u64, u64),
        publish: impl FnOnce() -> Result<(), Error>,
    ) -> Result<PathBuf, Error> {
        publish()?;
        self.check_binding()
            .map_err(|_| Error::PublishedPathChanged)?;
        let metadata = fs::symlink_metadata(path).map_err(|_| Error::PublishedPathChanged)?;
        if !metadata.is_file() || identity(&metadata) != published_identity {
            return Err(Error::PublishedPathChanged);
        }
        Ok(path.to_path_buf())
    }
}

pub(super) fn confirm_replacement(
    path: PathBuf,
    confirm: impl FnOnce(&Path) -> Result<bool, Error>,
) -> Result<Option<SaveDestination>, Error> {
    let parent = Parent::open(path.parent().ok_or(Error::UnsafeDestination)?)?;
    parent.require_stable_replacement_path()?;
    let pinned =
        descriptor_path(parent.directory()).join(path.file_name().ok_or(Error::UnsafeDestination)?);
    let observed = observe(&pinned)?.ok_or(Error::DestinationChanged)?;
    target_for_exchange(&pinned, &observed)?;
    if !confirm(&path)? {
        return Ok(None);
    }
    parent.require_stable_replacement_path()?;
    if observe(&pinned)?.as_ref() != Some(&observed) {
        return Err(Error::DestinationChanged);
    }
    Ok(Some(SaveDestination {
        path,
        replace: true,
        observed: Some(observed),
    }))
}

pub(crate) fn save_copy(
    source: &Path,
    workspace: &Path,
    reader: &mut dyn Read,
    length: u64,
    choice: &SaveDestination,
    lease: &OperationLease,
    mut current: impl FnMut() -> Result<(), Error>,
) -> Result<PathBuf, Error> {
    lease.check()?;
    current()?;
    let destination = &choice.path;
    if !destination.is_absolute()
        || destination
            .components()
            .any(|part| part == Component::ParentDir)
    {
        return Err(Error::UnsafeDestination);
    }
    let name = destination.file_name().ok_or(Error::UnsafeDestination)?;
    if name.as_bytes().contains(&0) {
        return Err(Error::UnsafeDestination);
    }
    let parent = Parent::open(destination.parent().ok_or(Error::UnsafeDestination)?)?;
    let workspace = fs::canonicalize(workspace).map_err(io_error)?;
    let source = fs::canonicalize(source).map_err(|_| Error::InvalidSource)?;
    if managed(destination, &workspace) || destination == &source {
        return Err(Error::UnsafeDestination);
    }
    let anchored = descriptor_path(parent.directory());
    let target = anchored.join(name);
    if observe(&target)? != choice.observed {
        return Err(Error::DestinationChanged);
    }
    let exchange = if choice.replace {
        parent.require_stable_replacement_path()?;
        let expected = choice.observed.as_ref().ok_or(Error::DestinationChanged)?;
        let source = FileStamp::new(&source.metadata().map_err(|_| Error::InvalidSource)?);
        if expected.links != 1 || expected.identity == source.identity {
            return Err(Error::UnsafeDestination);
        }
        Some(target_for_exchange(&target, expected)?)
    } else {
        None
    };

    lease.begin_writing()?;
    let mut temporary = OpenOptions::new()
        .read(true)
        .write(true)
        .mode(0o600)
        .custom_flags(libc::O_TMPFILE)
        .open(&anchored)
        .map_err(|error| match error.raw_os_error() {
            Some(libc::EOPNOTSUPP | libc::EINVAL) => Error::UnsupportedDestination,
            _ => io_error(error),
        })?;
    let mut buffer = [0; 64 * 1024];
    let mut remaining = length;
    loop {
        lease.check()?;
        let count = reader.read(&mut buffer).map_err(io_error)?;
        if count == 0 {
            break;
        }
        remaining = remaining
            .checked_sub(count as u64)
            .ok_or(Error::InvalidSource)?;
        temporary.write_all(&buffer[..count]).map_err(io_error)?;
    }
    if remaining != 0 {
        return Err(Error::InvalidSource);
    }
    temporary.sync_all().map_err(io_error)?;
    current()?;
    parent.check_binding()?;
    let published_identity = if let Some(exchange) = &exchange {
        parent.require_stable_replacement_path()?;
        if observe(&target)? != choice.observed {
            return Err(Error::DestinationChanged);
        }
        // The exchange updates the existing inode, whereas a link publishes
        // the anonymous inode under a new name.
        identity(&exchange.metadata()?)
    } else {
        identity(&temporary.metadata().map_err(io_error)?)
    };
    lease.commit(|| {
        parent.publish_at(destination, published_identity, || match exchange {
            Some(exchange) => exchange.commit(&temporary),
            None => publish(&temporary, parent.directory(), name),
        })
    })
}

fn target_for_exchange(path: &Path, expected: &FileStamp) -> Result<xfs::Exchange, Error> {
    if expected.links != 1 {
        return Err(Error::UnsafeDestination);
    }
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
        .map_err(|error| match error.raw_os_error() {
            Some(libc::ENOENT | libc::ELOOP) => Error::DestinationChanged,
            _ => io_error(error),
        })?;
    let metadata = file.metadata().map_err(io_error)?;
    if !metadata.is_file() || FileStamp::new(&metadata) != *expected {
        return Err(Error::DestinationChanged);
    }
    let exchange = xfs::Exchange::start(file)?;
    if FileStamp::new(&exchange.metadata()?) != *expected
        || observe(path)?.as_ref() != Some(expected)
    {
        return Err(Error::DestinationChanged);
    }
    Ok(exchange)
}

fn identity(metadata: &Metadata) -> (u64, u64) {
    (metadata.dev(), metadata.ino())
}

fn descriptor_path(file: &File) -> PathBuf {
    PathBuf::from(format!("/proc/self/fd/{}", file.as_raw_fd()))
}

fn publish(file: &File, directory: &File, name: &OsStr) -> Result<(), Error> {
    let from = CString::new(descriptor_path(file).as_os_str().as_bytes())
        .map_err(|_| Error::UnsafeDestination)?;
    let to = CString::new(name.as_bytes()).map_err(|_| Error::UnsafeDestination)?;
    // Only the verified, anonymous file can be linked. linkat refuses any
    // concurrent creation of the destination name instead of replacing it.
    let result = unsafe {
        libc::linkat(
            libc::AT_FDCWD,
            from.as_ptr(),
            directory.as_raw_fd(),
            to.as_ptr(),
            libc::AT_SYMLINK_FOLLOW,
        )
    };
    if result == 0 {
        Ok(())
    } else {
        Err(io_error(io::Error::last_os_error()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct Fixture {
        directory: PathBuf,
        workspace: PathBuf,
        source: PathBuf,
    }

    impl Fixture {
        fn new(parent: &Path) -> Self {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let directory = fs::canonicalize(parent).unwrap().join(format!(
                "nt-linux-copy-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            let workspace = directory.join("workspace");
            let source = directory.join("source.png");
            fs::create_dir(&directory).unwrap();
            fs::create_dir_all(workspace.join("objects")).unwrap();
            fs::write(&source, b"original source bytes").unwrap();
            Self {
                directory,
                workspace,
                source,
            }
        }

        fn save(
            &self,
            choice: &SaveDestination,
            current: impl FnMut() -> Result<(), Error>,
        ) -> Result<PathBuf, Error> {
            let bytes = b"verified image bytes";
            save_copy(
                &self.source,
                &self.workspace,
                &mut bytes.as_slice(),
                bytes.len() as u64,
                choice,
                &OperationLease::default(),
                current,
            )
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.directory);
        }
    }

    #[test]
    fn late_creation_cannot_be_replaced_and_leaves_no_part_file() {
        let fixture = Fixture::new(&std::env::temp_dir());
        let path = fixture.directory.join("Bản sao 日本語.png");
        let mut checks = 0;
        assert_eq!(
            fixture.save(&SaveDestination::new_file(path.clone()), || {
                checks += 1;
                if checks == 2 {
                    fs::write(&path, b"another process owns this file").unwrap();
                }
                Ok(())
            }),
            Err(Error::DestinationChanged)
        );
        assert_eq!(fs::read(&path).unwrap(), b"another process owns this file");
        assert_eq!(fs::read_dir(&fixture.directory).unwrap().count(), 3);
    }

    #[test]
    fn moved_parent_linked_parent_and_managed_path_are_rejected() {
        let fixture = Fixture::new(&std::env::temp_dir());
        let moved = fixture.directory.join("moved");
        let parent = fixture.directory.join("save");
        let path = parent.join("copy.png");
        fs::create_dir(&parent).unwrap();
        let mut checks = 0;
        assert_eq!(
            fixture.save(&SaveDestination::new_file(path.clone()), || {
                checks += 1;
                if checks == 2 {
                    fs::rename(&parent, &moved).unwrap();
                    fs::create_dir(&parent).unwrap();
                }
                Ok(())
            }),
            Err(Error::DestinationChanged)
        );
        assert!(!path.exists() && !moved.join("copy.png").exists());

        let alias = fixture.directory.join("alias");
        symlink(&parent, &alias).unwrap();
        for path in [
            alias.join("copy.png"),
            fixture.workspace.join("objects/extra.png"),
        ] {
            assert_eq!(
                fixture.save(&SaveDestination::new_file(path.clone()), || Ok(())),
                Err(Error::UnsafeDestination)
            );
            assert!(!path.exists());
        }
    }

    #[test]
    fn copy_can_use_a_searchable_ancestor_without_read_permission() {
        use std::os::unix::fs::PermissionsExt;

        let fixture = Fixture::new(&std::env::temp_dir());
        let ancestor = fixture.directory.join("searchable");
        let directory = ancestor.join("save");
        fs::create_dir_all(&directory).unwrap();
        let destination = directory.join("copy.png");
        fs::set_permissions(&ancestor, fs::Permissions::from_mode(0o100)).unwrap();
        let result = fixture.save(&SaveDestination::new_file(destination.clone()), || Ok(()));
        fs::set_permissions(&ancestor, fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(result, Ok(destination.clone()));
        assert_eq!(fs::read(destination).unwrap(), b"verified image bytes");
    }

    #[test]
    fn move_during_publication_reports_a_saved_copy_at_a_changed_path() {
        let fixture = Fixture::new(&std::env::temp_dir());
        let directory = fixture.directory.join("save");
        let moved = fixture.directory.join("moved");
        let destination = directory.join("copy.png");
        let name = destination.file_name().unwrap();
        fs::create_dir(&directory).unwrap();
        let parent = Parent::open(&directory).unwrap();
        let mut temporary = OpenOptions::new()
            .read(true)
            .write(true)
            .mode(0o600)
            .custom_flags(libc::O_TMPFILE)
            .open(descriptor_path(parent.directory()))
            .unwrap();
        temporary.write_all(b"published image bytes").unwrap();
        let expected = identity(&temporary.metadata().unwrap());

        parent.check_binding().unwrap();
        assert_eq!(
            parent.publish_at(&destination, expected, || {
                fs::rename(&directory, &moved).unwrap();
                fs::create_dir(&directory).unwrap();
                fs::write(&destination, b"unrelated file").unwrap();
                publish(&temporary, parent.directory(), name)
            }),
            Err(Error::PublishedPathChanged)
        );
        assert_eq!(fs::read(&destination).unwrap(), b"unrelated file");
        assert_eq!(
            fs::read(moved.join(name)).unwrap(),
            b"published image bytes"
        );
    }

    #[test]
    #[ignore = "requires an unprivileged user on a disposable XFS with exchange enabled and stable ancestors"]
    fn xfs_save_requires_consent_and_preserves_concurrent_or_moved_targets() {
        let root = PathBuf::from(
            std::env::var_os("NT_TEST_XFS_ROOT").expect("set disposable XFS directory"),
        );
        let fixture = Fixture::new(&root);
        let leaf = fixture.directory.file_name().unwrap().to_string_lossy();
        let target = root.join(format!("{leaf}-save.png"));
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&target)
            .unwrap()
            .write_all(b"old")
            .unwrap();
        assert!(
            confirm_replacement(target.clone(), |_| Ok(false))
                .unwrap()
                .is_none()
        );
        assert_eq!(fs::read(&target).unwrap(), b"old");
        let accepted = confirm_replacement(target.clone(), |_| Ok(true))
            .unwrap()
            .unwrap();
        assert_eq!(fixture.save(&accepted, || Ok(())).unwrap(), target);
        assert_eq!(fs::read(&target).unwrap(), b"verified image bytes");

        let active = confirm_replacement(target.clone(), |_| Ok(true))
            .unwrap()
            .unwrap();
        let mut checks = 0;
        assert_eq!(
            fixture.save(&active, || {
                checks += 1;
                if checks == 2 {
                    fs::write(&target, b"someone else changed the file").unwrap();
                }
                Ok(())
            }),
            Err(Error::DestinationChanged)
        );
        assert_eq!(fs::read(&target).unwrap(), b"someone else changed the file");

        // Exercise the native comparison after all user-space observations.
        let exchange = target_for_exchange(&target, &observe(&target).unwrap().unwrap()).unwrap();
        let previous = fixture.directory.join("renamed-by-another-writer.png");
        fs::rename(&target, &previous).unwrap();
        fs::write(&target, b"new unrelated file").unwrap();
        let staged = OpenOptions::new()
            .read(true)
            .write(true)
            .open(&fixture.source)
            .unwrap();
        assert_eq!(exchange.commit(&staged), Err(Error::DestinationChanged));
        assert_eq!(fs::read(&target).unwrap(), b"new unrelated file");
        assert_eq!(
            fs::read(&previous).unwrap(),
            b"someone else changed the file"
        );

        let inside_movable = fixture.directory.join("copy.png");
        fs::write(&inside_movable, b"keep this").unwrap();
        assert!(matches!(
            confirm_replacement(inside_movable.clone(), |_| panic!("must not ask")),
            Err(Error::UnsupportedDestination)
        ));
        assert_eq!(fs::read(inside_movable).unwrap(), b"keep this");
        fs::remove_file(target).unwrap();
    }

    #[test]
    #[ignore = "requires an unprivileged user on a disposable XFS with exchange disabled and stable ancestors"]
    fn xfs_without_exchange_skips_the_replacement_prompt() {
        let root = PathBuf::from(
            std::env::var_os("NT_TEST_XFS_ROOT").expect("set disposable XFS directory"),
        );
        let fixture = Fixture::new(&root);
        let leaf = fixture.directory.file_name().unwrap().to_string_lossy();
        let target = root.join(format!("{leaf}-save.png"));
        fs::write(&target, b"keep this image").unwrap();
        let observed = observe(&target).unwrap().unwrap();
        Parent::open(&root)
            .unwrap()
            .require_stable_replacement_path()
            .unwrap();
        assert!(matches!(
            target_for_exchange(&target, &observed),
            Err(Error::UnsupportedDestination)
        ));
        assert!(matches!(
            confirm_replacement(target.clone(), |_| panic!("must not ask")),
            Err(Error::UnsupportedDestination)
        ));
        assert_eq!(fs::read(&target).unwrap(), b"keep this image");
        fs::remove_file(target).unwrap();
    }
}
