//! The XFS kernel compares the consented inode's freshness during publication.

use super::{Error, io_error};
use std::fs::{File, Metadata};
use std::io;
use std::os::fd::AsRawFd;

const START_COMMIT: u8 = 130;
const COMMIT_RANGE: u8 = 131;
const IOCTL_WRITE: usize = 1;
const IOCTL_READ: usize = 2;
const TO_EOF_AND_SYNC: u64 = (1 << 0) | (1 << 1);

#[repr(C)]
#[derive(Default)]
struct CommitRange {
    staged_fd: i32,
    padding: u32,
    staged_offset: u64,
    target_offset: u64,
    length: u64,
    flags: u64,
    freshness: [u64; 6],
}

pub(super) struct Exchange {
    target: File,
    request: CommitRange,
    abi_size: usize,
}

impl Exchange {
    pub(super) fn start(target: File) -> Result<Self, Error> {
        // XFS kernels have provided both five- and six-word freshness tokens.
        // Only an unsupported ioctl number allows trying the older ABI.
        let size = std::mem::size_of::<CommitRange>();
        for abi_size in [size, size - std::mem::size_of::<u64>()] {
            let mut request = CommitRange::default();
            match run(&target, IOCTL_READ, START_COMMIT, abi_size, &mut request) {
                Ok(()) => {
                    return Ok(Self {
                        target,
                        request,
                        abi_size,
                    });
                }
                Err(error) if error.raw_os_error() == Some(libc::ENOTTY) => {}
                Err(error) => return Err(exchange_error(error)),
            }
        }
        Err(Error::UnsupportedDestination)
    }

    pub(super) fn metadata(&self) -> Result<Metadata, Error> {
        self.target.metadata().map_err(io_error)
    }

    pub(super) fn commit(mut self, staged: &File) -> Result<(), Error> {
        self.request.staged_fd = staged.as_raw_fd();
        self.request.flags = TO_EOF_AND_SYNC;
        run(
            &self.target,
            IOCTL_WRITE,
            COMMIT_RANGE,
            self.abi_size,
            &mut self.request,
        )
        .map_err(exchange_error)
    }
}

fn run(
    target: &File,
    direction: usize,
    operation: u8,
    size: usize,
    request: &mut CommitRange,
) -> io::Result<()> {
    // The generic Linux ioctl layout packs direction, struct size, type and
    // operation. Both accepted ABI sizes fit inside the initialized buffer.
    let command =
        (direction << 30) | (size << 16) | (usize::from(b'X') << 8) | usize::from(operation);
    if unsafe { libc::ioctl(target.as_raw_fd(), command as _, request) } == -1 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

fn exchange_error(error: io::Error) -> Error {
    match error.raw_os_error() {
        Some(libc::EBUSY | libc::EAGAIN) => Error::DestinationChanged,
        Some(libc::ENOTTY | libc::EOPNOTSUPP | libc::EXDEV) => Error::UnsupportedDestination,
        Some(libc::EPERM) => Error::PermissionDenied,
        _ => io_error(error),
    }
}
