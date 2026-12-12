//! The XFS kernel compares the consented inode's freshness during publication.

use super::{Error, io_error};
use std::fs::{File, Metadata};
use std::io;
use std::os::fd::AsRawFd;

const XFS: u32 = b'X' as u32;
const EXCHANGE_RANGE: u32 = 1 << 24;
const TO_EOF_AND_SYNC: u64 = (1 << 0) | (1 << 1);

// The XFS_IOC_FSGEOMETRY ABI is 256 bytes with flags at byte 92.
#[repr(C)]
#[derive(Default)]
struct Geometry {
    prefix: [u32; 23],
    flags: u32,
    suffix: [u64; 20],
}

const _: () = assert!(size_of::<Geometry>() == 256 && std::mem::offset_of!(Geometry, flags) == 92);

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

type LegacyCommitRange = [u8; size_of::<CommitRange>() - size_of::<u64>()];
const EXCHANGE_COMMANDS: [(libc::Ioctl, libc::Ioctl); 2] = [
    (
        libc::_IOR::<CommitRange>(XFS, 130),
        libc::_IOW::<CommitRange>(XFS, 131),
    ),
    (
        libc::_IOR::<LegacyCommitRange>(XFS, 130),
        libc::_IOW::<LegacyCommitRange>(XFS, 131),
    ),
];

pub(super) struct Exchange {
    target: File,
    request: CommitRange,
    commit_command: libc::Ioctl,
}

impl Exchange {
    pub(super) fn start(target: File) -> Result<Self, Error> {
        let mut geometry = Geometry::default();
        ioctl(&target, libc::_IOR::<Geometry>(XFS, 126), &mut geometry).map_err(exchange_error)?;
        if geometry.flags & EXCHANGE_RANGE == 0 {
            return Err(Error::UnsupportedDestination);
        }
        // XFS kernels have provided both five- and six-word freshness tokens.
        // Only an unsupported ioctl number allows trying the older ABI.
        for (start_command, commit_command) in EXCHANGE_COMMANDS {
            let mut request = CommitRange::default();
            match ioctl(&target, start_command, &mut request) {
                Ok(()) => {
                    return Ok(Self {
                        target,
                        request,
                        commit_command,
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
        ioctl(&self.target, self.commit_command, &mut self.request).map_err(exchange_error)
    }
}

fn ioctl<T>(target: &File, command: libc::Ioctl, request: &mut T) -> io::Result<()> {
    // Each command fits the initialized request, including the shorter
    // legacy exchange commands that use a prefix of CommitRange.
    if unsafe { libc::ioctl(target.as_raw_fd(), command, request as *mut T) } == -1 {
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
