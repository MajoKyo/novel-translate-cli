use crate::cover_images::{CoverController, ViewportRect};
use crate::{
    BookCatalog, BookChange, BookCoverData, BookCoverDeclaration, BookCoverResolution, BookEdit,
    BookError, BookPosition, BookView, BookWorkspace, VolumeCommands,
};
use nt_application::volume_import::VolumeId;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

struct BarrierVolumeCommands {
    barriers: Mutex<std::collections::VecDeque<(mpsc::Sender<()>, mpsc::Receiver<()>)>>,
    finished_tx: mpsc::Sender<()>,
    png_bytes: Vec<u8>,
}

impl VolumeCommands for BarrierVolumeCommands {
    fn choose_epub(&self) -> Result<Option<PathBuf>, BookError> {
        Ok(None)
    }
    fn import_epub(&self, _: &BookWorkspace, _: &Path) -> Result<BookChange, BookError> {
        Err(BookError::InvalidEdit)
    }
    fn catalog(&self, _: &BookWorkspace) -> Result<BookCatalog, BookError> {
        Err(BookError::InvalidEdit)
    }
    fn view(
        &self,
        _: &BookWorkspace,
        _: &VolumeId,
        _: BookPosition,
    ) -> Result<BookView, BookError> {
        Err(BookError::InvalidEdit)
    }
    fn preview(&self, _: &BookWorkspace, _: &VolumeId, _: &BookEdit) -> Result<String, BookError> {
        Err(BookError::InvalidEdit)
    }
    fn save(&self, _: &BookWorkspace, _: &VolumeId, _: &BookEdit) -> Result<BookChange, BookError> {
        Err(BookError::InvalidEdit)
    }
    fn read_declared_cover_bytes(
        &self,
        context: &crate::book_reading::BookReadContext,
        image: crate::book_reading::BookImageId,
    ) -> Result<BookCoverData, BookError> {
        let barrier = self.barriers.lock().unwrap().pop_front();
        if let Some((entered, release)) = barrier {
            let _ = entered.send(());
            let _ = release.recv_timeout(Duration::from_secs(5));
        }
        let _ = self.finished_tx.send(());
        Ok(BookCoverData {
            context: context.clone(),
            image,
            name: "cover.png".into(),
            media_type: "image/png".into(),
            bytes: self.png_bytes.clone(),
        })
    }
}

#[test]
fn t20_lifecycle_discards_in_flight_result_on_leave_and_caches_ready_frames_across_resize() {
    let png_bytes = super::layout_tests::four_corner_png();
    let sha = crate::cover_images::worker::sha256_bytes(&png_bytes);
    let (entered_tx, entered_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let (finished_tx, finished_rx) = mpsc::channel();
    let (new_entered_tx, new_entered_rx) = mpsc::channel();
    let (new_release_tx, new_release_rx) = mpsc::channel();
    let commands: Arc<dyn VolumeCommands> = Arc::new(BarrierVolumeCommands {
        barriers: Mutex::new([(entered_tx, release_rx), (new_entered_tx, new_release_rx)].into()),
        finished_tx,
        png_bytes: png_bytes.clone(),
    });

    let ctx = crate::book_browser::tests::context();
    let vp_small = ViewportRect::new(1, 7, 14, 6).unwrap();
    let vp_wide = ViewportRect::new(41, 7, 20, 8).unwrap();

    let mut ctrl = CoverController::new(Some(commands));
    let t0 = Instant::now();
    ctrl.begin_probe(t0);
    ctrl.apply_protocol_reply(b"\x1b[?62;4c", t0);
    ctrl.apply_protocol_reply(b"\x1b[6;16;8t", t0);
    ctrl.set_resolution(
        ctx.clone(),
        BookCoverResolution::Declared(Box::new(BookCoverDeclaration {
            context: ctx.clone(),
            image: crate::book_reading::BookImageId(0),
            name: "cover.png".into(),
            media_type: Some("image/png".into()),
            byte_len: Some(png_bytes.len() as u64),
            object_sha256: Some(sha),
        })),
    );

    // Start loading small viewport; pauses on barrier.
    assert!(ctrl.sync_ui(Some((ctx.clone(), vp_small)), t0));
    entered_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("worker blocked on barrier");

    let old_serial = ctrl.display.request_serial();
    assert_eq!(
        ctrl.worker
            .as_ref()
            .unwrap()
            .ledger_snapshot()
            .source_capacity,
        super::SOURCE_CAPACITY_LIMIT
    );
    // Re-enter the identical context and viewport before releasing the old provider.
    let resolution = match ctrl.resolution.take().unwrap() {
        super::CoverResolutionRecord::Resolved { resolution, .. } => *resolution,
        _ => panic!("declared cover"),
    };
    ctrl.clear_all();
    assert!(ctrl.display.request_serial() > old_serial);
    ctrl.set_resolution(ctx.clone(), resolution);
    assert!(ctrl.sync_ui(Some((ctx.clone(), vp_small)), t0));
    let current_serial = ctrl.display.request_serial();
    assert!(current_serial > old_serial);

    release_tx.send(()).expect("release old worker");
    finished_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("old provider returned");
    new_entered_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("new provider is blocked");
    assert!(!ctrl.poll());
    assert!(ctrl.active_sixel(vp_small).is_none());
    new_release_tx.send(()).expect("release current worker");
    finished_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("small viewport provider completes");
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline && !ctrl.poll() {
        thread::yield_now();
    }
    assert!(ctrl.active_sixel(vp_small).is_some());

    // Resize to wide -> invalidates old overlay immediately and computes wide frame.
    assert!(ctrl.sync_ui(Some((ctx.clone(), vp_wide)), t0));
    assert!(ctrl.active_sixel(vp_small).is_none());
    finished_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("wide viewport provider completes");
    let deadline = Instant::now() + Duration::from_secs(5);
    let (pending_capacity, pending) = loop {
        if let Some(admission) = ctrl.worker.as_ref().unwrap().pending_frame_admission() {
            break admission;
        }
        assert!(Instant::now() < deadline, "wide result stayed unpublished");
        thread::yield_now();
    };
    assert_eq!(pending.source_capacity, 0);
    assert_eq!(pending.worker_reserved, pending_capacity);
    assert!(pending_capacity > 0);
    assert_eq!(ctrl.ledger.cache_capacity, ctrl.cache.total_bytes());
    assert!(ctrl.ledger.cache_capacity > 0);
    assert!(pending.worker_reserved <= super::WORKER_CAPACITY_LIMIT);
    assert!(pending.task_total + ctrl.ledger.cache_capacity <= super::TASK_CAPACITY_LIMIT);
    while Instant::now() < deadline && !ctrl.poll() {
        thread::yield_now();
    }
    let super::CoverDisplayState::Ready { frame } = &ctrl.display else {
        panic!("wide frame ready");
    };
    let overlay = ctrl.active_sixel(vp_wide).unwrap();
    assert_eq!(overlay.payload.as_ptr(), frame.encoded_sixel.as_ptr());
    assert_eq!(
        ctrl.ledger.cache_capacity,
        ctrl.cache.total_bytes() + frame.cache_weight
    );
    assert!(ctrl.ledger.cache_capacity <= super::CACHE_CAPACITY_LIMIT);
    assert_eq!(
        ctrl.worker
            .as_ref()
            .unwrap()
            .ledger_snapshot()
            .worker_reserved,
        0
    );

    // Resize back to small -> instant cache hit with zero worker wait!
    assert!(ctrl.sync_ui(Some((ctx, vp_small)), t0));
    assert!(ctrl.active_sixel(vp_small).is_some());
    assert!(ctrl.display.request_serial() > current_serial);
    let super::CoverDisplayState::Ready { frame } = &ctrl.display else {
        panic!("small frame ready from cache");
    };
    assert_eq!(
        ctrl.ledger.cache_capacity,
        ctrl.cache.total_bytes() + frame.cache_weight
    );
    ctrl.clear_all();
    assert_eq!(ctrl.ledger.cache_capacity, 0);
}

#[test]
fn t20_exit_does_not_wait_for_a_blocked_cover_provider() {
    let png_bytes = super::layout_tests::four_corner_png();
    let (entered_tx, entered_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let (finished_tx, finished_rx) = mpsc::channel();
    let commands: Arc<dyn VolumeCommands> = Arc::new(BarrierVolumeCommands {
        barriers: Mutex::new([(entered_tx, release_rx)].into()),
        finished_tx,
        png_bytes: png_bytes.clone(),
    });
    let context = crate::book_browser::tests::context();
    let viewport = ViewportRect::new(1, 7, 14, 6).unwrap();
    let mut controller = CoverController::new(Some(commands));
    let now = Instant::now();
    controller.begin_probe(now);
    controller.apply_protocol_reply(b"\x1b[?62;4c", now);
    controller.apply_protocol_reply(b"\x1b[6;16;8t", now);
    controller.set_resolution(
        context.clone(),
        BookCoverResolution::Declared(Box::new(BookCoverDeclaration {
            context: context.clone(),
            image: crate::book_reading::BookImageId(0),
            name: "cover.png".into(),
            media_type: Some("image/png".into()),
            byte_len: Some(png_bytes.len() as u64),
            object_sha256: Some(crate::cover_images::worker::sha256_bytes(&png_bytes)),
        })),
    );

    assert!(controller.sync_ui(Some((context, viewport)), now));
    entered_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("provider is blocked before exit");

    let (dropped_tx, dropped_rx) = mpsc::channel();
    let drop_thread = thread::spawn(move || {
        drop(controller);
        let _ = dropped_tx.send(());
    });
    let dropped_before_release = dropped_rx.recv_timeout(Duration::from_secs(1)).is_ok();

    // Always release the worker before asserting, including on the old blocking implementation.
    release_tx.send(()).expect("release provider");
    let provider_finished = finished_rx.recv_timeout(Duration::from_secs(5)).is_ok();
    let dropped_after_release =
        dropped_before_release || dropped_rx.recv_timeout(Duration::from_secs(5)).is_ok();
    drop_thread.join().expect("controller drop thread exits");

    assert!(
        dropped_before_release,
        "controller drop waited for the provider"
    );
    assert!(
        provider_finished,
        "detached provider did not return after release"
    );
    assert!(dropped_after_release);
}
