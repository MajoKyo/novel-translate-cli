//! Compare a consented target while holding transactional write ownership.
//! An unsupported capability never falls back to an unchecked replacing rename.
use super::{Error, FileStamp, OperationLease, Step};
use std::io;
use std::path::Path;

#[cfg(not(windows))]
pub(super) fn replace(
    _from: &Path,
    _to: &Path,
    _expected: &FileStamp,
    _lease: &OperationLease,
    _current: &mut impl FnMut() -> Result<(), Error>,
    _hook: &mut impl FnMut(Step) -> io::Result<()>,
) -> Result<(), Error> {
    Err(Error::UnsupportedDestination)
}

#[cfg(windows)]
pub(super) use native::replace;

#[cfg(windows)]
mod native {
    use super::*;
    use crate::image_actions::copy::{io_error, reparse, stamp};
    use std::ffi::c_void;
    use std::fs::File;
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use std::ptr::null_mut;

    type Handle = *mut c_void;
    const INVALID: Handle = -1_isize as Handle;

    #[link(name = "KtmW32")]
    unsafe extern "system" {
        fn CreateTransaction(
            attributes: Handle,
            guid: Handle,
            options: u32,
            isolation: u32,
            isolation_flags: u32,
            timeout: u32,
            description: *const u16,
        ) -> Handle;
        fn CommitTransaction(transaction: Handle) -> i32;
        fn RollbackTransaction(transaction: Handle) -> i32;
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateFileTransactedW(
            name: *const u16,
            access: u32,
            sharing: u32,
            attributes: Handle,
            creation: u32,
            flags: u32,
            template: Handle,
            transaction: Handle,
            mini_version: Handle,
            extended: Handle,
        ) -> Handle;
        fn MoveFileTransactedW(
            from: *const u16,
            to: *const u16,
            callback: Handle,
            data: Handle,
            flags: u32,
            transaction: Handle,
        ) -> i32;
    }

    fn native_error(error: io::Error) -> Error {
        match error.raw_os_error() {
            Some(2 | 3 | 32 | 33 | 6800) => Error::DestinationChanged,
            // Invalid function/not supported/not implemented/remote TxF.
            Some(1 | 50 | 120 | 6805) => Error::UnsupportedDestination,
            _ => io_error(error),
        }
    }
    fn wide(path: &Path) -> Result<Vec<u16>, Error> {
        let name: Vec<_> = path.as_os_str().encode_wide().collect();
        if name.is_empty() || name.contains(&0) {
            return Err(Error::UnsafeDestination);
        }
        Ok(name.into_iter().chain(Some(0)).collect())
    }

    struct DestinationTransaction {
        handle: OwnedHandle,
        committed: bool,
    }
    impl DestinationTransaction {
        fn new() -> Result<Self, Error> {
            // No dialog/large copy runs in this bounded publication transaction.
            let description: Vec<u16> = "Save a verified image copy\0".encode_utf16().collect();
            let raw = unsafe {
                CreateTransaction(null_mut(), null_mut(), 0, 0, 0, 5_000, description.as_ptr())
            };
            if raw == INVALID || raw.is_null() {
                return Err(native_error(io::Error::last_os_error()));
            }
            // Successful CreateTransaction returns one newly owned kernel handle.
            Ok(Self {
                handle: unsafe { OwnedHandle::from_raw_handle(raw) },
                committed: false,
            })
        }
        fn compare(&self, path: &Path, expected: &FileStamp) -> Result<(), Error> {
            let name = wide(path)?;
            let raw = unsafe {
                CreateFileTransactedW(
                    name.as_ptr(),
                    0xC001_0000,
                    7,
                    null_mut(),
                    3,
                    0x0020_0000,
                    null_mut(),
                    self.handle.as_raw_handle(),
                    null_mut(),
                    null_mut(),
                )
            };
            // GENERIC_READ|GENERIC_WRITE|DELETE, OPEN_EXISTING, OPEN_REPARSE_POINT.
            // Write ownership is obtained before the consent stamp is examined.
            if raw == INVALID || raw.is_null() {
                return Err(native_error(io::Error::last_os_error()));
            }
            let file = unsafe { File::from_raw_handle(raw) };
            let metadata = file.metadata().map_err(io_error)?;
            if !metadata.is_file() || reparse(&metadata) {
                return Err(Error::UnsafeDestination);
            }
            let actual = stamp(&file)?;
            if actual.links != 1 {
                return Err(Error::UnsafeDestination);
            }
            if &actual != expected {
                return Err(Error::DestinationChanged);
            }
            // Transaction ownership persists after closing this handle, until
            // commit/rollback. Close all transacted file handles before either.
            drop(file);
            Ok(())
        }
        fn stage(&self, from: &Path, to: &Path) -> Result<(), Error> {
            let from = wide(from)?;
            let to = wide(to)?;
            // Same pinned parent, no COPY_ALLOWED. This rename stays private.
            if unsafe {
                MoveFileTransactedW(
                    from.as_ptr(),
                    to.as_ptr(),
                    null_mut(),
                    null_mut(),
                    1,
                    self.handle.as_raw_handle(),
                )
            } == 0
            {
                return Err(native_error(io::Error::last_os_error()));
            }
            Ok(())
        }
        fn commit(&mut self) -> Result<(), Error> {
            if unsafe { CommitTransaction(self.handle.as_raw_handle()) } == 0 {
                return Err(native_error(io::Error::last_os_error()));
            }
            self.committed = true;
            Ok(())
        }
    }
    impl Drop for DestinationTransaction {
        fn drop(&mut self) {
            if !self.committed {
                // The target/temp file handles have already closed. Closing
                // the transaction handle also aborts an uncommitted operation.
                let _ = unsafe { RollbackTransaction(self.handle.as_raw_handle()) };
            }
        }
    }

    pub(in crate::image_actions::copy) fn replace(
        from: &Path,
        to: &Path,
        expected: &FileStamp,
        lease: &OperationLease,
        current: &mut impl FnMut() -> Result<(), Error>,
        hook: &mut impl FnMut(Step) -> io::Result<()>,
    ) -> Result<(), Error> {
        lease.check()?;
        let mut transaction = DestinationTransaction::new()?;
        transaction.compare(to, expected)?;
        hook(Step::Locked).map_err(io_error)?;
        lease.check()?;
        current()?;
        transaction.stage(from, to)?;
        hook(Step::Staged).map_err(io_error)?;
        lease.check()?;
        current()?;
        lease.commit(|| transaction.commit())
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn kernel_aborted_transaction_cannot_commit_a_staged_replacement() {
            let index = crate::image_actions::copy::NEXT_TEMP
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let directory =
                std::env::temp_dir().join(format!("nt-tx-abort-{}-{index}", std::process::id()));
            std::fs::create_dir(&directory).unwrap();
            struct OwnedDirectory(std::path::PathBuf);
            impl Drop for OwnedDirectory {
                fn drop(&mut self) {
                    std::fs::remove_dir_all(&self.0).unwrap();
                }
            }
            let owned = OwnedDirectory(directory);
            let target = owned.0.join("old.png");
            let complete = owned.0.join("complete.tmp");
            std::fs::write(&target, b"old user data").unwrap();
            std::fs::write(&complete, b"complete new data").unwrap();
            let expected = crate::image_actions::copy::observe(&target)
                .unwrap()
                .unwrap();
            let mut transaction = DestinationTransaction::new().unwrap();
            transaction.compare(&target, &expected).unwrap();
            transaction.stage(&complete, &target).unwrap();
            assert_eq!(std::fs::read(&target).unwrap(), b"old user data");
            assert_ne!(
                unsafe { RollbackTransaction(transaction.handle.as_raw_handle()) },
                0
            );
            assert!(
                transaction.commit().is_err(),
                "aborted transaction must not claim publication"
            );
            assert!(!transaction.committed);
            drop(transaction);
            assert_eq!(std::fs::read(&target).unwrap(), b"old user data");
            assert_eq!(std::fs::read(&complete).unwrap(), b"complete new data");
        }
        #[test]
        fn unavailable_capabilities_conflicts_and_permissions_have_distinct_recovery() {
            for code in [1, 50, 120, 6805] {
                assert_eq!(
                    native_error(io::Error::from_raw_os_error(code)),
                    Error::UnsupportedDestination
                );
            }
            for code in [2, 3, 32, 33, 6800] {
                assert_eq!(
                    native_error(io::Error::from_raw_os_error(code)),
                    Error::DestinationChanged
                );
            }
            assert_eq!(
                native_error(io::Error::from_raw_os_error(5)),
                Error::PermissionDenied
            );
        }
    }
}
