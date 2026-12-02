//! Version-bound image actions. The render loop only exchanges owned requests.
use crate::book_reading::{BookImageId, BookImageUseId, BookReadContext};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread::{self, JoinHandle};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ImageSelection {
    pub context: BookReadContext,
    pub image: BookImageId,
    pub occurrence: Option<BookImageUseId>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ImageAction {
    Reveal,
    SaveCopy,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ImageActionError {
    Cancelled,
    Stale,
    InvalidSource,
    UnsafeDestination,
    DestinationChanged,
    #[cfg(target_os = "linux")]
    PublishedPathChanged,
    UnsupportedDestination,
    PermissionDenied,
    Unavailable,
    Io,
}

impl ImageActionError {
    pub fn message(self) -> &'static str {
        match self {
            Self::Cancelled => "Đã hủy thao tác ảnh. Có thể chọn lại ảnh để thử tiếp.",
            Self::Stale => "Nguồn hoặc tập đã đổi. Mở lại ảnh rồi thử tiếp.",
            Self::InvalidSource => {
                "Ảnh nguồn thiếu hoặc không còn đúng bản đã lưu. Kiểm tra lại nguồn đã nhập."
            }
            Self::UnsafeDestination => {
                "Không thể ghi vào nguồn hoặc vùng dữ liệu được quản lý. Chọn thư mục khác."
            }
            Self::DestinationChanged => {
                "Tệp đích đã đổi hoặc chưa được phép thay thế. Chọn tên khác rồi thử lại."
            }
            #[cfg(target_os = "linux")]
            Self::PublishedPathChanged => {
                "Đã ghi bản sao nhưng đường dẫn đã thay đổi. Kiểm tra lại thư mục trước khi thử tiếp."
            }
            Self::UnsupportedDestination => {
                "Nơi lưu này chưa hỗ trợ thay thế tệp an toàn. Chọn tên mới hoặc thư mục khác."
            }
            Self::PermissionDenied => {
                "Không có quyền mở hoặc lưu tại đây. Chọn thư mục khác rồi thử lại."
            }
            #[cfg(target_os = "linux")]
            Self::Unavailable => {
                "Không mở được hộp thoại hoặc trình quản lý tệp. Kiểm tra phiên desktop rồi thử lại."
            }
            #[cfg(not(target_os = "linux"))]
            Self::Unavailable => "Không mở được hộp thoại hoặc Explorer. Thử lại trên Windows.",
            Self::Io => {
                "Không thể hoàn tất thao tác ảnh. Tệp đích cũ được giữ; chọn nơi khác rồi thử lại."
            }
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ImageOutcome {
    Opened,
    Saved(PathBuf),
    Cancelled,
}

#[derive(Clone, Debug)]
pub struct ImageRequest {
    pub serial: u64,
    pub selection: ImageSelection,
    pub action: ImageAction,
    pub lease: OperationLease,
}

pub trait ImageCommands: Send + Sync {
    fn execute(&self, request: &ImageRequest) -> Result<ImageOutcome, ImageActionError>;
}

const ACTIVE: u8 = 0;
const CANCELLED: u8 = 1;
const COMMITTING: u8 = 2;
const DONE: u8 = 3;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Phase {
    Choosing,
    Writing,
    Finished,
}

#[derive(Debug)]
struct Lifecycle {
    phase: Phase,
    shutdown: bool,
}

#[derive(Debug)]
struct LeaseInner {
    state: AtomicU8,
    lifecycle: Mutex<Lifecycle>,
}

/// Each request has one lease. Cancellation and publication have one winner.
#[derive(Clone, Debug)]
pub struct OperationLease(Arc<LeaseInner>);

impl Default for OperationLease {
    fn default() -> Self {
        Self(Arc::new(LeaseInner {
            state: AtomicU8::new(ACTIVE),
            lifecycle: Mutex::new(Lifecycle {
                phase: Phase::Choosing,
                shutdown: false,
            }),
        }))
    }
}

impl OperationLease {
    pub fn check(&self) -> Result<(), ImageActionError> {
        if self.0.state.load(Ordering::Acquire) == ACTIVE {
            Ok(())
        } else {
            Err(ImageActionError::Cancelled)
        }
    }

    pub fn cancel(&self) {
        let _ =
            self.0
                .state
                .compare_exchange(ACTIVE, CANCELLED, Ordering::AcqRel, Ordering::Acquire);
    }

    /// The worker must call this before it creates any output file. Shutdown
    /// either prevents this transition or joins the already-writing worker.
    pub fn begin_writing(&self) -> Result<(), ImageActionError> {
        let mut lifecycle = self
            .0
            .lifecycle
            .lock()
            .map_err(|_| ImageActionError::Unavailable)?;
        self.check()?;
        if lifecycle.shutdown {
            return Err(ImageActionError::Cancelled);
        }
        lifecycle.phase = Phase::Writing;
        Ok(())
    }

    /// The closure is the final OS effect, after source and target rechecks.
    /// A context change after this CAS cannot undo a completed file, but its
    /// result still must never be attached to a different current selection.
    pub fn commit<T>(
        &self,
        effect: impl FnOnce() -> Result<T, ImageActionError>,
    ) -> Result<T, ImageActionError> {
        self.0
            .state
            .compare_exchange(ACTIVE, COMMITTING, Ordering::AcqRel, Ordering::Acquire)
            .map_err(|_| ImageActionError::Cancelled)?;
        let result = effect();
        self.0.state.store(DONE, Ordering::Release);
        result
    }

    fn cancelled(&self) -> bool {
        self.0.state.load(Ordering::Acquire) == CANCELLED
    }

    fn finish(&self) {
        if let Ok(mut lifecycle) = self.0.lifecycle.lock() {
            lifecycle.phase = Phase::Finished;
        }
    }

    fn shutdown(&self) -> bool {
        self.cancel();
        match self.0.lifecycle.lock() {
            Ok(mut lifecycle) => {
                lifecycle.shutdown = true;
                lifecycle.phase != Phase::Choosing
            }
            // A poisoned writing handshake must not skip the cleanup join.
            Err(_) => true,
        }
    }
}

struct ImageJob {
    request: ImageRequest,
    receiver: mpsc::Receiver<Result<ImageOutcome, ImageActionError>>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for ImageJob {
    fn drop(&mut self) {
        if self.request.lease.shutdown()
            && let Some(thread) = self.thread.take()
        {
            let _ = thread.join();
        }
    }
}

#[derive(Default)]
pub(crate) struct ImageController {
    commands: Option<Arc<dyn ImageCommands>>,
    job: Option<ImageJob>,
    serial: u64,
}

impl ImageController {
    pub fn set_commands(&mut self, commands: Option<Arc<dyn ImageCommands>>) {
        self.commands = commands;
    }

    pub fn cancel(&self) {
        if let Some(job) = &self.job {
            job.request.lease.cancel();
        }
    }

    pub fn sync(&self, selection: Option<&ImageSelection>) {
        if let Some(job) = &self.job
            && selection != Some(&job.request.selection)
        {
            job.request.lease.cancel();
        }
    }

    pub fn start(&mut self, selection: ImageSelection, action: ImageAction) -> String {
        self.sync(Some(&selection));
        if self.job.is_some() {
            return "Hộp thoại ảnh trước vẫn đang chờ. Đóng hộp thoại đó rồi thử lại.".into();
        }
        let Some(commands) = self.commands.clone() else {
            return ImageActionError::Unavailable.message().into();
        };
        let Some(serial) = self.serial.checked_add(1) else {
            return ImageActionError::Unavailable.message().into();
        };
        self.serial = serial;
        let request = ImageRequest {
            serial,
            selection,
            action,
            lease: OperationLease::default(),
        };
        let worker_request = request.clone();
        let (sender, receiver) = mpsc::sync_channel(1);
        let thread = thread::Builder::new()
            .name("image-action".into())
            .spawn(move || {
                let result = commands.execute(&worker_request);
                worker_request.lease.finish();
                let _ = sender.send(result);
            });
        let Ok(thread) = thread else {
            return ImageActionError::Unavailable.message().into();
        };
        self.job = Some(ImageJob {
            request,
            receiver,
            thread: Some(thread),
        });
        "Đang xử lý ảnh… Có thể tiếp tục xem hoặc đổi tập.".into()
    }

    pub fn poll(&mut self, selection: Option<&ImageSelection>) -> Option<String> {
        self.sync(selection);
        let job = self.job.as_ref()?;
        let result = match job.receiver.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => return None,
            Err(mpsc::TryRecvError::Disconnected) => Err(ImageActionError::Unavailable),
        };
        let job = self.job.take()?;
        if job.request.serial != self.serial
            || selection != Some(&job.request.selection)
            || job.request.lease.cancelled()
        {
            return None;
        }
        Some(match result {
            Ok(ImageOutcome::Opened) => "Đã yêu cầu Explorer chọn đúng ảnh nguồn.".into(),
            Ok(ImageOutcome::Saved(path)) => format!("Đã lưu bản sao: {}", path.display()),
            Ok(ImageOutcome::Cancelled) => "Đã hủy lưu bản sao. Có thể thử lại.".into(),
            Err(error) => error.message().into(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicBool;

    #[test]
    fn cancellation_wins_before_publish_and_never_runs_the_os_effect() {
        let lease = OperationLease::default();
        lease.cancel();
        let effect = AtomicBool::new(false);
        assert_eq!(
            lease.commit(|| {
                effect.store(true, Ordering::Relaxed);
                Ok(())
            }),
            Err(ImageActionError::Cancelled)
        );
        assert!(!effect.load(Ordering::Relaxed));
        assert_eq!(lease.begin_writing(), Err(ImageActionError::Cancelled));
    }

    #[test]
    fn commit_wins_before_cancel_and_is_never_reused() {
        let lease = OperationLease::default();
        assert_eq!(lease.commit(|| Ok(23)), Ok(23));
        lease.cancel();
        assert!(!lease.cancelled());
        assert_eq!(lease.commit(|| Ok(99)), Err(ImageActionError::Cancelled));
    }

    #[test]
    fn shutdown_before_chooser_returns_cannot_start_output_io() {
        let lease = OperationLease::default();
        assert!(!lease.shutdown(), "chooser may detach without file writes");
        assert_eq!(lease.begin_writing(), Err(ImageActionError::Cancelled));
    }

    #[test]
    fn writing_phase_requires_join_on_shutdown() {
        let lease = OperationLease::default();
        lease.begin_writing().unwrap();
        assert!(lease.shutdown());
        assert!(lease.cancelled());
    }

    struct WaitingCommands {
        entered: mpsc::SyncSender<OperationLease>,
        resume: Mutex<mpsc::Receiver<()>>,
        writes: Arc<std::sync::atomic::AtomicUsize>,
    }
    impl ImageCommands for WaitingCommands {
        fn execute(&self, request: &ImageRequest) -> Result<ImageOutcome, ImageActionError> {
            self.entered.send(request.lease.clone()).unwrap();
            self.resume
                .lock()
                .unwrap()
                .recv_timeout(std::time::Duration::from_secs(5))
                .unwrap();
            request.lease.begin_writing()?;
            request.lease.commit(|| {
                self.writes.fetch_add(1, Ordering::Relaxed);
                Ok(ImageOutcome::Saved("copy.png".into()))
            })
        }
    }

    fn selection() -> ImageSelection {
        ImageSelection {
            context: crate::book_browser::tests::context(),
            image: BookImageId(0),
            occurrence: Some(BookImageUseId(0)),
        }
    }

    #[test]
    fn chooser_invalidated_by_every_context_dimension_never_writes_or_shows_old_success() {
        for change in 0..9 {
            let old = selection();
            let mut new = old.clone();
            match change {
                0 => new.context.workspace.path.push("other"),
                1 => {
                    new.context.workspace.series = nt_application::volume_import::SeriesId::parse(
                        "22222222222222222222222222222222",
                    )
                    .unwrap()
                }
                2 => {
                    new.context.workspace.generation =
                        nt_application::volume_import::GenerationId::parse(
                            "22222222222222222222222222222222",
                        )
                        .unwrap()
                }
                3 => new.context.volume = crate::book_browser::tests::volume(2),
                4 => new.context.version.epub_sha256 = [9; 32],
                5 => new.context.version.parser_version = "next".into(),
                6 => new.context.version.mapping_version = [9; 32],
                7 => new.image = BookImageId(1),
                _ => new.occurrence = None,
            }
            let (entered, receiver) = mpsc::sync_channel(1);
            let (resume, wait) = mpsc::sync_channel(1);
            let writes = Arc::new(std::sync::atomic::AtomicUsize::new(0));
            let mut controller = ImageController::default();
            controller.set_commands(Some(Arc::new(WaitingCommands {
                entered,
                resume: Mutex::new(wait),
                writes: writes.clone(),
            })));
            controller.start(old, ImageAction::SaveCopy);
            let lease = receiver
                .recv_timeout(std::time::Duration::from_secs(5))
                .unwrap();
            controller.sync(Some(&new));
            assert!(lease.cancelled());
            assert!(
                controller
                    .start(new.clone(), ImageAction::SaveCopy)
                    .contains("trước vẫn đang chờ")
            );
            resume.send(()).unwrap();
            let end = std::time::Instant::now() + std::time::Duration::from_secs(5);
            while controller.job.is_some() {
                assert!(
                    controller.poll(Some(&new)).is_none(),
                    "old result attached to new image/context"
                );
                assert!(std::time::Instant::now() < end);
                std::thread::yield_now();
            }
            assert_eq!(writes.load(Ordering::Relaxed), 0);
        }
    }

    #[test]
    fn closing_while_chooser_waits_detaches_without_later_starting_writes() {
        let (entered, receiver) = mpsc::sync_channel(1);
        let (resume, wait) = mpsc::sync_channel(1);
        let writes = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let mut controller = ImageController::default();
        controller.set_commands(Some(Arc::new(WaitingCommands {
            entered,
            resume: Mutex::new(wait),
            writes: writes.clone(),
        })));
        controller.start(selection(), ImageAction::SaveCopy);
        let lease = receiver
            .recv_timeout(std::time::Duration::from_secs(5))
            .unwrap();
        drop(controller); // Must not wait for the still-open chooser.
        assert_eq!(lease.check(), Err(ImageActionError::Cancelled));
        resume.send(()).unwrap();
        assert_eq!(lease.begin_writing(), Err(ImageActionError::Cancelled));
        assert_eq!(writes.load(Ordering::Relaxed), 0);
    }
}
