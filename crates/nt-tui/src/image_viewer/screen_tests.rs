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
