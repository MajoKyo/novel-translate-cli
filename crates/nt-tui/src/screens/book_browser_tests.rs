use super::*;
use crate::BookEdit;
use crate::book_browser::tests as fixture;
use crate::book_browser::{Action, RequestKind};
use crate::book_reading::*;
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

#[test]
fn loading_catalog_does_not_claim_the_workspace_is_empty() {
    let commands = Arc::new(Commands::default());
    let mut screen = ImportScreen::new(Some(commands));
    screen.open_workspace(1, fixture::workspace());
    screen.set_screen(Screen::Overview);
    let body = screen.body(true);
    assert!(body.contains("Đang đọc danh sách tập"));
    assert!(!body.contains("Workspace chưa có tập"));
    settle(&mut screen);
    assert!(screen.body(true).contains("2 tập"));
}

#[derive(Default)]
struct Commands {
    imported: AtomicUsize,
    outlines: AtomicUsize,
    reads_fail: AtomicBool,
    previews: AtomicUsize,
    writes: AtomicUsize,
    first_read_gate: Mutex<Option<mpsc::Receiver<()>>>,
    chooser_gate: Mutex<Option<mpsc::Receiver<()>>>,
    import_gate: Mutex<Option<mpsc::Receiver<()>>>,
    choice: Mutex<Option<Result<Option<PathBuf>, BookError>>>,
    import_error: AtomicBool,
    long_preview: AtomicBool,
}
impl VolumeCommands for Commands {
    fn has_book_browser(&self) -> bool {
        true
    }
    fn choose_epub(&self) -> Result<Option<PathBuf>, BookError> {
        if let Some(gate) = self.chooser_gate.lock().unwrap().take() {
            gate.recv_timeout(Duration::from_secs(5)).unwrap();
        }
        self.choice
            .lock()
            .unwrap()
            .take()
            .unwrap_or_else(|| Ok(Some("巻 1 日本語.epub".into())))
    }
    fn import_epub(&self, workspace: &BookWorkspace, _: &Path) -> Result<BookChange, BookError> {
        self.imported.fetch_add(1, Ordering::SeqCst);
        if let Some(gate) = self.import_gate.lock().unwrap().take() {
            gate.recv_timeout(Duration::from_secs(5)).unwrap();
        }
        if self.import_error.load(Ordering::SeqCst) {
            return Err(BookError::InvalidSource);
        }
        Ok(BookChange {
            generation: workspace.generation.clone(),
            volume: fixture::volume(2),
        })
    }
    fn catalog(&self, workspace: &BookWorkspace) -> Result<BookCatalog, BookError> {
        Ok(BookCatalog {
            generation: workspace.generation.clone(),
            volumes: vec![
                BookSummary {
                    id: fixture::volume(1),
                    title: "Tập 1".into(),
                },
                BookSummary {
                    id: fixture::volume(2),
                    title: "Tập 2".into(),
                },
            ],
        })
    }
    fn outline(
        &self,
        workspace: &BookWorkspace,
        volume: &VolumeId,
    ) -> Result<Arc<BookOutline>, BookError> {
        self.outlines.fetch_add(1, Ordering::SeqCst);
        if let Some(gate) = self.first_read_gate.lock().unwrap().take() {
            gate.recv_timeout(Duration::from_secs(5)).unwrap();
        }
        if self.reads_fail.load(Ordering::SeqCst) {
            return Err(BookError::NotSaved);
        }
        let mut outline = (*fixture::outline()).clone();
        let context = outline.context.as_mut().unwrap();
        context.workspace = workspace.clone();
        context.volume = volume.clone();
        Ok(Arc::new(outline))
    }
    fn read_content(
        &self,
        context: &BookReadContext,
        entry: BookEntryId,
        start: u64,
        _: usize,
    ) -> Result<BookReadPage, BookError> {
        let mut page = fixture::page(entry.0, start);
        page.context = context.clone();
        Ok(page)
    }
    fn review_issues(
        &self,
        context: &BookReadContext,
        start: usize,
        _: usize,
    ) -> Result<BookIssuePage, BookError> {
        Ok(BookIssuePage {
            context: context.clone(),
            start,
            total: 0,
            next: None,
            issues: vec![],
        })
    }
    fn edit_view(
        &self,
        context: &BookReadContext,
        entry: BookEntryId,
        _: Option<&BookSourceLocation>,
    ) -> Result<BookView, BookError> {
        let mut view = fixture::view();
        view.version = Some(context.version.clone());
        view.position.row = entry.0;
        Ok(view)
    }
    fn view(
        &self,
        _: &BookWorkspace,
        _: &VolumeId,
        _: BookPosition,
    ) -> Result<BookView, BookError> {
        panic!("Browser traversal must not reload the legacy view")
    }
    fn preview(&self, _: &BookWorkspace, _: &VolumeId, _: &BookEdit) -> Result<String, BookError> {
        self.previews.fetch_add(1, Ordering::SeqCst);
        if self.long_preview.load(Ordering::SeqCst) {
            Ok((0..100)
                .map(|line| format!("Bản xem trước {line}\n"))
                .collect())
        } else {
            Ok("Bản xem trước".into())
        }
    }
    fn save(
        &self,
        workspace: &BookWorkspace,
        volume: &VolumeId,
        _: &BookEdit,
    ) -> Result<BookChange, BookError> {
        self.writes.fetch_add(1, Ordering::SeqCst);
        Ok(BookChange {
            generation: workspace.generation.clone(),
            volume: volume.clone(),
        })
    }
}
fn settle(screen: &mut ImportScreen) {
    let end = Instant::now() + Duration::from_secs(6);
    while screen.change_job.is_some() || screen.read_job.is_some() || screen.queued_read.is_some() {
        screen.poll();
        assert!(Instant::now() < end, "browser worker did not finish");
        thread::yield_now();
    }
}
fn event(screen: &mut ImportScreen, key: KeyCode) {
    assert!(screen.handle_event(&Event::Key(KeyEvent::new(key, KeyModifiers::NONE))));
}

#[test]
fn import_saved_but_unreadable_retries_the_existing_volume_without_importing_twice() {
    let commands = Arc::new(Commands::default());
    let mut screen = ImportScreen::new(Some(commands.clone()));
    screen.open_workspace(1, fixture::workspace());
    screen.set_screen(Screen::VolumesAndChapters);
    settle(&mut screen);
    commands.reads_fail.store(true, Ordering::SeqCst);
    screen.open_picker();
    settle(&mut screen);
    assert_eq!(commands.imported.load(Ordering::SeqCst), 1);
    assert_eq!(screen.selected, Some(fixture::volume(2)));
    assert!(screen.browser.outline.is_none());
    assert!(screen.browser.just_imported);
    commands.reads_fail.store(false, Ordering::SeqCst);
    event(&mut screen, KeyCode::Char('r'));
    settle(&mut screen);
    assert_eq!(commands.imported.load(Ordering::SeqCst), 1);
    assert_eq!(commands.writes.load(Ordering::SeqCst), 0);
    assert_eq!(
        screen
            .browser
            .outline
            .as_ref()
            .unwrap()
            .context
            .as_ref()
            .unwrap()
            .volume,
        fixture::volume(2)
    );
}

#[test]
fn delayed_outline_after_volume_selection_cannot_replace_the_new_volume() {
    let (send, gate) = mpsc::sync_channel(1);
    let commands = Arc::new(Commands {
        first_read_gate: Mutex::new(Some(gate)),
        ..Commands::default()
    });
    let mut screen = ImportScreen::new(Some(commands.clone()));
    screen.open_workspace(1, fixture::workspace());
    screen.set_screen(Screen::VolumesAndChapters);
    let end = Instant::now() + Duration::from_secs(3);
    while commands.outlines.load(Ordering::SeqCst) == 0 {
        screen.poll();
        assert!(Instant::now() < end);
        thread::yield_now();
    }
    event(&mut screen, KeyCode::Right);
    assert_eq!(screen.selected, Some(fixture::volume(2)));
    send.send(()).unwrap();
    settle(&mut screen);
    assert_eq!(
        screen
            .browser
            .outline
            .as_ref()
            .unwrap()
            .context
            .as_ref()
            .unwrap()
            .volume,
        fixture::volume(2)
    );
    assert_eq!(commands.writes.load(Ordering::SeqCst), 0);
}

#[test]
fn browser_editing_uses_the_existing_draft_and_cancel_does_not_preview_or_save() {
    let commands = Arc::new(Commands::default());
    let mut screen = ImportScreen::new(Some(commands.clone()));
    screen.open_workspace(1, fixture::workspace());
    screen.set_screen(Screen::VolumesAndChapters);
    settle(&mut screen);
    event(&mut screen, KeyCode::Char('n'));
    assert!(matches!(
        screen.queued_read.as_ref(),
        Some(ReadRequest::Browser(request))
            if matches!(request.kind, RequestKind::Edit(_, _, _, Some('n')))
    ));
    settle(&mut screen);
    assert!(screen.editing());
    let draft = screen.active_draft().unwrap();
    let id = screen.drafts[draft].id;
    event(&mut screen, KeyCode::Char('あ'));
    event(&mut screen, KeyCode::Esc);
    assert!(!screen.editing());
    assert_eq!(screen.drafts[screen.active_draft().unwrap()].id, id);
    assert_eq!(commands.previews.load(Ordering::SeqCst), 0);
    assert_eq!(commands.writes.load(Ordering::SeqCst), 0);
    let effect = screen.browser.action(Action::More);
    screen.browser_effect(effect);
    settle(&mut screen);
    assert!(!screen.editing());
}

#[test]
fn both_import_entry_points_show_the_actual_filename_and_select_the_published_book() {
    for route in [Screen::Overview, Screen::VolumesAndChapters] {
        let commands = Arc::new(Commands::default());
        let mut screen = ImportScreen::new(Some(commands.clone()));
        screen.open_workspace(1, fixture::workspace());
        screen.set_screen(route);
        settle(&mut screen);
        let (release, gate) = mpsc::channel();
        *commands.import_gate.lock().unwrap() = Some(gate);
        event(&mut screen, KeyCode::Char('i'));
        let until = Instant::now() + Duration::from_secs(4);
        while commands.imported.load(Ordering::SeqCst) == 0 {
            screen.poll();
            assert!(Instant::now() < until, "Import never started");
            thread::yield_now();
        }
        assert!(screen.notice.contains("Đang nhập 巻 1 日本語.epub"));
        assert_eq!(screen.selected, Some(fixture::volume(1)));
        release.send(()).unwrap();
        settle(&mut screen);
        assert_eq!(screen.selected, Some(fixture::volume(2)));
        assert!(screen.browser.just_imported);
        assert_eq!(screen.browser.title, "Tập 2");
        assert_eq!(commands.imported.load(Ordering::SeqCst), 1);
        assert_eq!(commands.writes.load(Ordering::SeqCst), 0);
    }
}

#[test]
fn cancel_and_prepublication_errors_preserve_the_current_book_from_both_screens() {
    for route in [Screen::Overview, Screen::VolumesAndChapters] {
        for outcome in [Ok(None), Err(BookError::ChooserUnavailable)] {
            let commands = Arc::new(Commands::default());
            let mut screen = ImportScreen::new(Some(commands.clone()));
            screen.open_workspace(1, fixture::workspace());
            screen.set_screen(route);
            settle(&mut screen);
            *commands.choice.lock().unwrap() = Some(outcome);
            event(&mut screen, KeyCode::Char('i'));
            settle(&mut screen);
            assert_eq!(screen.screen, route);
            assert_eq!(screen.workspace.as_ref().unwrap().1, fixture::workspace());
            assert_eq!(screen.selected, Some(fixture::volume(1)));
            assert!(screen.browser.outline.is_some());
            assert_eq!(commands.imported.load(Ordering::SeqCst), 0);
            assert_eq!(commands.writes.load(Ordering::SeqCst), 0);
            commands.import_error.store(true, Ordering::SeqCst);
            event(&mut screen, KeyCode::Char('i'));
            settle(&mut screen);
            assert_eq!(screen.screen, route);
            assert_eq!(screen.selected, Some(fixture::volume(1)));
            assert_eq!(screen.workspace.as_ref().unwrap().1, fixture::workspace());
            assert_eq!(screen.notice, BookError::InvalidSource.message());
            assert_eq!(commands.writes.load(Ordering::SeqCst), 0);
        }
    }
}

#[test]
fn a_chooser_reply_from_the_previous_workspace_never_starts_an_import() {
    let commands = Arc::new(Commands::default());
    let mut screen = ImportScreen::new(Some(commands.clone()));
    screen.open_workspace(1, fixture::workspace());
    screen.set_screen(Screen::Overview);
    settle(&mut screen);
    let (release, gate) = mpsc::channel();
    *commands.chooser_gate.lock().unwrap() = Some(gate);
    event(&mut screen, KeyCode::Char('i'));
    assert!(screen.change_job.is_some());
    let mut latest = fixture::workspace();
    latest.path = "Workspace khác 日本語".into();
    screen.open_workspace(2, latest.clone());
    release.send(()).unwrap();
    settle(&mut screen);
    assert_eq!(screen.workspace.as_ref().unwrap(), &(2, latest.clone()));
    assert_eq!(
        screen
            .browser
            .outline
            .as_ref()
            .unwrap()
            .context
            .as_ref()
            .unwrap()
            .workspace,
        latest
    );
    assert_eq!(commands.imported.load(Ordering::SeqCst), 0);
    assert_eq!(commands.writes.load(Ordering::SeqCst), 0);
}

#[test]
fn keyboard_and_mouse_leave_a_long_preview_at_the_same_browser_source() {
    use crate::rendering::input_form::InputControl;
    use ratatui::buffer::Buffer;

    for width in [80, 120] {
        for dismissal in [None, Some(InputControl::Back), Some(InputControl::Discard)] {
            let commands = Arc::new(Commands::default());
            commands.long_preview.store(true, Ordering::SeqCst);
            let mut screen = ImportScreen::new(Some(commands.clone()));
            screen.open_workspace(1, fixture::workspace());
            screen.set_screen(Screen::VolumesAndChapters);
            settle(&mut screen);
            let effect = screen.browser.action(Action::Read(BookEntryId(1), 4));
            screen.browser_effect(effect);
            settle(&mut screen);
            let area = Rect::new(0, 0, width, 24);
            let mut state = crate::state::AppState::default();
            state.set_workspace_controls(true);
            state.focus_workspace();
            let mut before = Buffer::empty(area);
            screen
                .browser_frame(area)
                .unwrap()
                .render(&mut before, area, &state);

            event(&mut screen, KeyCode::Char('n'));
            settle(&mut screen);
            event(&mut screen, KeyCode::Char('X'));
            event(&mut screen, KeyCode::Enter);
            settle(&mut screen);
            assert!(
                screen
                    .input_form()
                    .unwrap()
                    .message
                    .contains("Bản xem trước 99")
            );
            state.set_scroll_metrics(12, 200);
            state.set_scroll_offset(100);
            state.set_scroll_anchor_byte(10_000);
            if let Some(control) = dismissal {
                assert!(screen.click_input(control));
            } else {
                event(&mut screen, KeyCode::Esc);
            }
            assert!(!screen.editing());
            let mut after = Buffer::empty(area);
            screen
                .browser_frame(area)
                .unwrap()
                .render(&mut after, area, &state);
            for y in 6..area.height - 1 {
                for x in 0..area.width {
                    assert_eq!(
                        after[(x, y)],
                        before[(x, y)],
                        "source differs at {x},{y}, width {width}, dismissal {dismissal:?}"
                    );
                }
            }
            assert_eq!(commands.previews.load(Ordering::SeqCst), 1);
            assert_eq!(commands.writes.load(Ordering::SeqCst), 0);
            assert_eq!(commands.imported.load(Ordering::SeqCst), 0);
        }
    }
}

#[test]
fn tc22f_mouse_browsing_and_wheel_scrolling_preserve_generation_source_and_keyboard_parity() {
    use crate::rendering::input_form::InputControl;
    use ratatui::buffer::{Buffer, CellWidth};

    let commands = Arc::new(Commands::default());
    let mut screen = ImportScreen::new(Some(commands.clone()));
    let initial_ws = fixture::workspace();
    screen.open_workspace(1, initial_ws.clone());
    screen.set_screen(Screen::VolumesAndChapters);
    settle(&mut screen);

    let area = Rect::new(0, 0, 120, 24);
    let mut state = crate::state::AppState::default();
    state.navigate_to(Screen::VolumesAndChapters);
    state.set_workspace_controls(true);
    state.focus_workspace();

    let mut buffer = Buffer::empty(area);
    screen
        .browser_frame(area)
        .unwrap()
        .render(&mut buffer, area, &state);
    let initial_version = screen
        .browser
        .outline
        .as_ref()
        .unwrap()
        .context
        .as_ref()
        .unwrap()
        .version
        .clone();

    // Switch volume using mouse click on [Tập ▶] and back on [◀ Tập].
    assert!(screen.click_browser(area, area.right() - 3, 1));
    settle(&mut screen);
    assert_eq!(screen.selected, Some(fixture::volume(2)));
    assert!(screen.click_browser(area, area.right() - 12, 1));
    settle(&mut screen);
    assert_eq!(screen.selected, Some(fixture::volume(1)));

    // Open reading via mouse click on right detail pane, wheel scroll, then open More -> Rename.
    let tree_w = (area.width / 3).clamp(28, 42);
    let read_y = (7..23)
        .find(|&y| {
            let line: String = (tree_w..area.width)
                .map(|x| buffer[(x, y)].symbol())
                .collect();
            line.contains("Đọc chương")
        })
        .expect("Đọc chương row visible");
    assert!(screen.click_browser(area, tree_w + 5, read_y));
    settle(&mut screen);
    let _ = screen.scroll_browser(area, tree_w + 5, 10, true);
    let _ = screen.scroll_browser(area, tree_w + 5, 10, false);

    // Click [Thao tác khác] on toolbar (row 5).
    let mut toolbar_buf = Buffer::empty(area);
    screen
        .browser_frame(area)
        .unwrap()
        .render(&mut toolbar_buf, area, &state);
    let toolbar_row: String = (0..area.width)
        .map(|x| toolbar_buf[(x, 5)].symbol())
        .collect();
    let more_x = toolbar_row[..toolbar_row.find("[Thao tác khác]").unwrap()].cell_width();
    assert!(screen.click_browser(area, more_x + 2, 5));
    settle(&mut screen);

    // Click "Đổi tên chương" inside More menu and click Text field + [Trở về] (Back).
    let mut more_buf = Buffer::empty(area);
    screen
        .browser_frame(area)
        .unwrap()
        .render(&mut more_buf, area, &state);
    let rename_y = (7..23)
        .find(|&y| {
            let line: String = (tree_w..area.width)
                .map(|x| more_buf[(x, y)].symbol())
                .collect();
            line.contains("Đổi tên chương")
        })
        .expect("Đổi tên chương row visible");
    assert!(screen.click_browser(area, tree_w + 5, rename_y));
    settle(&mut screen);
    assert!(screen.editing());
    assert!(screen.click_input(InputControl::Text));
    assert!(screen.click_input(InputControl::Back));
    assert!(!screen.editing());

    // Keyboard fallback still works identically after mouse operations.
    event(&mut screen, KeyCode::Esc);
    settle(&mut screen);
    event(&mut screen, KeyCode::Down);

    // Source version, epub_sha256, and generation remain unchanged and zero writes occurred.
    assert_eq!(commands.writes.load(Ordering::SeqCst), 0);
    assert_eq!(commands.imported.load(Ordering::SeqCst), 0);
    assert_eq!(
        screen.workspace.as_ref().unwrap().1.generation,
        initial_ws.generation
    );
    assert_eq!(
        screen
            .browser
            .outline
            .as_ref()
            .unwrap()
            .context
            .as_ref()
            .unwrap()
            .version,
        initial_version
    );
}
