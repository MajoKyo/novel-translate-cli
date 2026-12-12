use super::*;
use crate::book_browser::{Action, tests as fixture};
use crate::book_reading::*;
use crate::image_viewer::{CatalogImageKey, ImageCatalog, ImageResource};
use std::{
    path::Path,
    sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

#[derive(Default)]
struct Commands {
    catalog_fail: bool,
    catalogs: AtomicUsize,
    reads: AtomicUsize,
    writes: AtomicUsize,
    gate: Mutex<Option<(mpsc::Sender<()>, mpsc::Receiver<()>)>>,
}
impl VolumeCommands for Commands {
    fn has_book_browser(&self) -> bool {
        true
    }
    fn choose_epub(&self) -> Result<Option<PathBuf>, BookError> {
        Ok(None)
    }
    fn import_epub(&self, _: &BookWorkspace, _: &Path) -> Result<BookChange, BookError> {
        panic!("view must not import")
    }
    fn catalog(&self, w: &BookWorkspace) -> Result<BookCatalog, BookError> {
        Ok(BookCatalog {
            generation: w.generation.clone(),
            volumes: vec![
                BookSummary {
                    id: fixture::volume(1),
                    title: "Tập1".into(),
                },
                BookSummary {
                    id: fixture::volume(2),
                    title: "Tập2".into(),
                },
            ],
        })
    }
    fn view(
        &self,
        _: &BookWorkspace,
        _: &VolumeId,
        _: BookPosition,
    ) -> Result<BookView, BookError> {
        panic!("viewer must not call legacy reader")
    }
    fn preview(
        &self,
        _: &BookWorkspace,
        _: &VolumeId,
        _: &crate::BookEdit,
    ) -> Result<String, BookError> {
        panic!("viewer must not edit")
    }
    fn save(
        &self,
        _: &BookWorkspace,
        _: &VolumeId,
        _: &crate::BookEdit,
    ) -> Result<BookChange, BookError> {
        self.writes.fetch_add(1, Ordering::SeqCst);
        Err(BookError::InvalidEdit)
    }
    fn outline(&self, w: &BookWorkspace, v: &VolumeId) -> Result<Arc<BookOutline>, BookError> {
        let mut o = (*fixture::outline()).clone();
        let c = o.context.as_mut().unwrap();
        c.workspace = w.clone();
        c.volume = v.clone();
        Ok(Arc::new(o))
    }
    fn terminal_image_catalog(
        &self,
        c: &BookReadContext,
    ) -> Result<Option<Arc<ImageCatalog>>, BookError> {
        self.catalogs.fetch_add(1, Ordering::SeqCst);
        if let Some((entered, release)) = self.gate.lock().unwrap().take() {
            entered.send(()).unwrap();
            release.recv_timeout(Duration::from_secs(5)).unwrap();
        }
        if self.catalog_fail {
            return Err(BookError::SourcePermission);
        }
        Ok(Some(Arc::new(ImageCatalog {
            context: c.clone(),
            cover: Some(CatalogImageKey(0)),
            entries: (0..3)
                .map(|id| ImageResource {
                    key: CatalogImageKey(id),
                    image: Some(BookImageId(id)),
                    name: format!("{id}.png"),
                    canonical_path: Some(format!("Images/{id}.png")),
                    occurrences: vec![],
                    media_type: Some("image/png".into()),
                    byte_len: Some(1),
                    object_sha256: Some([3; 32]),
                    unavailable: None,
                })
                .collect(),
        })))
    }
    fn read_terminal_image_bytes(
        &self,
        _: &BookReadContext,
        _: BookImageId,
    ) -> Result<crate::image_viewer::ImageData, BookError> {
        self.reads.fetch_add(1, Ordering::SeqCst);
        Err(BookError::SourcePermission)
    }
}

fn settle(screen: &mut ImportScreen) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while screen.read_job.is_some() || screen.queued_read.is_some() {
        screen.poll();
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(1));
    }
}
fn ready(commands: Arc<Commands>) -> ImportScreen {
    let mut s = ImportScreen::new(Some(commands));
    s.open_workspace(1, fixture::workspace());
    s.set_screen(Screen::VolumesAndChapters);
    settle(&mut s);
    s.mark_cover_probe_unsupported();
    s
}

#[test]
fn actual_screen_routes_general_image_in_one_layer_and_fallback_keeps_actions() {
    let commands = Arc::new(Commands::default());
    let mut screen = ready(commands.clone());
    let area = Rect::new(0, 0, 80, 24);
    screen.browser.action(Action::Images(None));
    screen
        .browser
        .action(Action::CatalogImage(CatalogImageKey(1)));
    screen.sync_cover(area, false, Instant::now());
    let frame = screen.browser_frame(area).unwrap();
    let mut buffer = ratatui::buffer::Buffer::empty(area);
    frame.render(&mut buffer, area, &crate::state::AppState::new());
    let text: String = buffer.content.iter().map(|cell| cell.symbol()).collect();
    assert!(text.contains("Ảnh 2 / 3"));
    assert!(text.contains("Terminal chưa hỗ trợ Sixel"));
    assert!(text.contains("O Mở thư mục"));
    assert!(text.contains("S Lưu bản sao"));
    assert_eq!(
        screen.active_image_selection().unwrap().image,
        BookImageId(1)
    );
    assert!(screen.handle_event(&Event::Key(KeyEvent::new(
        KeyCode::Right,
        KeyModifiers::NONE
    ))));
    assert_eq!(
        screen.active_image_selection().unwrap().image,
        BookImageId(2)
    );
    screen.sync_cover(area, true, Instant::now());
    assert!(screen.active_sixel(area, true).is_none());
    assert!(screen.handle_event(&Event::Key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE))));
    assert!(screen.active_image_selection().is_none());
    assert_eq!(
        commands.reads.load(Ordering::SeqCst),
        0,
        "unsupported host must not allocate image source"
    );
    assert_eq!(commands.writes.load(Ordering::SeqCst), 0);
}

#[test]
fn catalog_permission_error_is_visible_instead_of_silently_reusing_old_order() {
    let commands = Arc::new(Commands {
        catalog_fail: true,
        ..Commands::default()
    });
    let mut screen = ready(commands);
    screen.browser.action(Action::Images(None));
    let area = Rect::new(0, 0, 80, 24);
    let mut buffer = ratatui::buffer::Buffer::empty(area);
    screen
        .browser_frame(area)
        .unwrap()
        .render(&mut buffer, area, &crate::state::AppState::new());
    let text: String = buffer.content.iter().map(|cell| cell.symbol()).collect();
    assert!(text.contains("Chưa đọc được danh sách ảnh"));
    assert!(text.contains("quyền"));
    assert!(text.contains("Đọc lại nguồn đã lưu"));
}

#[test]
fn old_catalog_reply_cannot_install_images_after_switching_volume_while_loading() {
    let (entered_tx, entered_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let commands = Arc::new(Commands {
        gate: Mutex::new(Some((entered_tx, release_rx))),
        ..Commands::default()
    });
    let mut screen = ImportScreen::new(Some(commands));
    screen.open_workspace(1, fixture::workspace());
    screen.set_screen(Screen::VolumesAndChapters);
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        screen.poll();
        if entered_rx.try_recv().is_ok() {
            break;
        }
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(1));
    }
    let effect = screen.browser.select(
        &fixture::workspace(),
        fixture::volume(2),
        "Tập2".into(),
        false,
    );
    screen.selected = Some(fixture::volume(2));
    screen.browser_effect(effect);
    release_tx.send(()).unwrap();
    settle(&mut screen);
    assert_eq!(screen.browser.context().unwrap().volume, fixture::volume(2));
    screen
        .browser
        .action(Action::CatalogImage(CatalogImageKey(1)));
    assert_eq!(
        screen.active_image_selection().unwrap().context.volume,
        fixture::volume(2)
    );
}

// Independent 8x4 RGB fixtures and source hashes exercise the actual screen/worker.
const RED_PNG: &[u8] = &[
    137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 8, 0, 0, 0, 4, 8, 2, 0,
    0, 0, 60, 175, 233, 167, 0, 0, 0, 17, 73, 68, 65, 84, 120, 156, 99, 184, 35, 162, 129, 21, 49,
    80, 79, 2, 0, 237, 62, 35, 1, 27, 111, 253, 109, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
];
const RED_SHA256: [u8; 32] = [
    70, 197, 17, 102, 22, 211, 6, 246, 201, 53, 250, 66, 4, 71, 110, 37, 201, 250, 219, 139, 93,
    171, 205, 151, 109, 202, 101, 88, 239, 10, 219, 18,
];
const CYAN_PNG: &[u8] = &[
    137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 8, 0, 0, 0, 4, 8, 2, 0,
    0, 0, 60, 175, 233, 167, 0, 0, 0, 16, 73, 68, 65, 84, 120, 156, 99, 96, 184, 243, 12, 59, 162,
    158, 4, 0, 224, 186, 56, 65, 7, 124, 120, 251, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
];
const CYAN_SHA256: [u8; 32] = [
    66, 210, 238, 51, 202, 154, 201, 165, 174, 242, 76, 65, 42, 230, 198, 83, 95, 26, 40, 81, 68,
    151, 200, 131, 125, 68, 69, 95, 7, 234, 102, 18,
];
const YELLOW_PNG: &[u8] = &[
    137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 8, 0, 0, 0, 4, 8, 2, 0,
    0, 0, 60, 175, 233, 167, 0, 0, 0, 18, 73, 68, 65, 84, 120, 156, 99, 248, 176, 133, 1, 43, 194,
    46, 74, 150, 4, 0, 95, 250, 52, 129, 132, 115, 143, 221, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66,
    96, 130,
];
const YELLOW_SHA256: [u8; 32] = [
    83, 255, 95, 209, 41, 243, 13, 186, 109, 251, 211, 24, 43, 57, 12, 15, 19, 124, 31, 248, 176,
    95, 97, 186, 143, 159, 123, 190, 218, 125, 66, 151,
];

struct ImageCommands {
    inner: Commands,
    cover_error: bool,
}
impl VolumeCommands for ImageCommands {
    fn has_book_browser(&self) -> bool {
        true
    }
    fn choose_epub(&self) -> Result<Option<PathBuf>, BookError> {
        self.inner.choose_epub()
    }
    fn import_epub(&self, w: &BookWorkspace, p: &Path) -> Result<BookChange, BookError> {
        self.inner.import_epub(w, p)
    }
    fn catalog(&self, w: &BookWorkspace) -> Result<BookCatalog, BookError> {
        self.inner.catalog(w)
    }
    fn view(
        &self,
        w: &BookWorkspace,
        v: &VolumeId,
        p: BookPosition,
    ) -> Result<BookView, BookError> {
        self.inner.view(w, v, p)
    }
    fn preview(
        &self,
        w: &BookWorkspace,
        v: &VolumeId,
        e: &crate::BookEdit,
    ) -> Result<String, BookError> {
        self.inner.preview(w, v, e)
    }
    fn save(
        &self,
        w: &BookWorkspace,
        v: &VolumeId,
        e: &crate::BookEdit,
    ) -> Result<BookChange, BookError> {
        self.inner.save(w, v, e)
    }
    fn outline(&self, w: &BookWorkspace, v: &VolumeId) -> Result<Arc<BookOutline>, BookError> {
        self.inner.outline(w, v)
    }
    fn resolve_declared_cover(
        &self,
        c: &BookReadContext,
    ) -> Result<crate::BookCoverResolution, BookError> {
        if self.cover_error {
            return Err(BookError::NotSaved);
        }
        Ok(crate::BookCoverResolution::Declared(Box::new(
            crate::BookCoverDeclaration {
                context: c.clone(),
                image: BookImageId(0),
                name: "cover-red.png".into(),
                media_type: Some("image/png".into()),
                byte_len: Some(RED_PNG.len() as u64),
                object_sha256: Some(RED_SHA256),
            },
        )))
    }
    fn terminal_image_catalog(
        &self,
        c: &BookReadContext,
    ) -> Result<Option<Arc<ImageCatalog>>, BookError> {
        let old = self.inner.terminal_image_catalog(c)?.unwrap();
        let mut result = (*old).clone();
        for entry in &mut result.entries {
            let (bytes, sha) = match entry.key.0 {
                0 => (RED_PNG, RED_SHA256),
                1 => (CYAN_PNG, CYAN_SHA256),
                _ => (YELLOW_PNG, YELLOW_SHA256),
            };
            entry.byte_len = Some(bytes.len() as u64);
            entry.object_sha256 = Some(sha);
        }
        Ok(Some(Arc::new(result)))
    }
    fn read_terminal_image_bytes(
        &self,
        c: &BookReadContext,
        id: BookImageId,
    ) -> Result<crate::image_viewer::ImageData, BookError> {
        let data = match id.0 {
            0 => RED_PNG,
            1 => CYAN_PNG,
            _ => YELLOW_PNG,
        };
        Ok(crate::image_viewer::ImageData {
            context: c.clone(),
            image: id,
            name: format!("image-{}.png", id.0),
            media_type: "image/png".into(),
            bytes: data.to_vec(),
        })
    }
}
fn image_screen(cover_error: bool) -> ImportScreen {
    let commands = Arc::new(ImageCommands {
        inner: Commands::default(),
        cover_error,
    });
    let mut s = ImportScreen::new(Some(commands));
    s.open_workspace(1, fixture::workspace());
    s.set_screen(Screen::VolumesAndChapters);
    settle(&mut s);
    let now = Instant::now();
    s.begin_cover_probe(now);
    s.cover_controller_mut()
        .apply_protocol_reply(b"\x1b[?62;4c", now);
    s.cover_controller_mut()
        .apply_protocol_reply(b"\x1b[6;16;8t", now);
    s
}
fn wait_image_source(s: &mut ImportScreen, area: Rect) -> [u8; 32] {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        s.poll();
        if let Some(overlay) = s.active_sixel(area, false) {
            return overlay.meta.source_sha256;
        }
        assert!(
            Instant::now() < deadline,
            "actual worker emitted no overlay: {}",
            s.cover_controller_mut().status_line()
        );
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn returning_from_general_image_after_cover_error_clears_overlay() {
    for area in [Rect::new(0, 0, 80, 24), Rect::new(0, 0, 120, 30)] {
        let mut screen = image_screen(true);
        assert!(screen.cover_resolution.is_none());
        screen.sync_cover(area, false, Instant::now());
        assert!(screen.active_sixel(area, false).is_none());

        screen.browser.action(Action::Cover);
        screen.sync_cover(area, false, Instant::now());
        assert_eq!(wait_image_source(&mut screen, area), RED_SHA256);
        assert!(screen.handle_event(&Event::Key(KeyEvent::new(
            KeyCode::Right,
            KeyModifiers::NONE
        ))));
        screen.sync_cover(area, false, Instant::now());
        assert_eq!(wait_image_source(&mut screen, area), CYAN_SHA256);

        assert!(screen.handle_event(&Event::Key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE))));
        assert!(screen.browser.image_resolution().is_none());
        assert!(screen.active_image_selection().is_none());
        assert_eq!(
            screen.browser.image_viewport(area),
            crate::book_browser::cover_viewport(area, true, crate::book_browser::Mode::Tree)
        );
        screen.sync_cover(area, false, Instant::now());
        // Wait for an asynchronous frame unless the controller has already removed it.
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            screen.poll();
            if screen.cover_controller_mut().status_line().is_empty()
                || screen.active_sixel(area, false).is_some()
            {
                break;
            }
            assert!(Instant::now() < deadline, "cover return did not settle");
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(
            screen.active_sixel(area, false).is_none(),
            "failed cover lookup must not reuse the general image after Escape at {}x{}",
            area.width,
            area.height
        );
        assert!(screen.cover_controller_mut().status_line().is_empty());
    }
}

#[test]
fn returning_from_general_image_restores_matching_cached_cover() {
    for area in [Rect::new(0, 0, 80, 24), Rect::new(0, 0, 120, 30)] {
        let mut screen = image_screen(false);
        assert!(screen.cover_resolution.is_some());
        screen.browser.action(Action::Cover);
        screen.sync_cover(area, false, Instant::now());
        assert_eq!(wait_image_source(&mut screen, area), RED_SHA256);
        assert!(screen.handle_event(&Event::Key(KeyEvent::new(
            KeyCode::Right,
            KeyModifiers::NONE
        ))));
        screen.sync_cover(area, false, Instant::now());
        assert_eq!(wait_image_source(&mut screen, area), CYAN_SHA256);
        assert!(screen.handle_event(&Event::Key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE))));
        assert!(screen.browser.image_resolution().is_none());
        assert!(screen.active_image_selection().is_none());
        screen.sync_cover(area, false, Instant::now());
        assert_eq!(wait_image_source(&mut screen, area), RED_SHA256);
    }
}
