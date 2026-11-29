use super::*;

#[test]
fn image_actions_keep_the_exact_resource_occurrence_and_friendly_volume_trail() {
    let mut model = ready();
    model.action(Action::ImageUse(BookImageUseId(0)));
    let before = model.place.clone();
    let rows = content::rows(&model, 200, model.place.mode);
    let labels: Vec<_> = rows.iter().map(|row| row.text.as_str()).collect();
    assert!(
        labels
            .iter()
            .any(|text| text.contains("Tập 1 ›") && text.contains("Ảnh 1"))
    );
    for action in [
        crate::image_actions::ImageAction::Reveal,
        crate::image_actions::ImageAction::SaveCopy,
    ] {
        let row = rows
            .iter()
            .find(|row| matches!(row.action, Some(Action::ImageAction(found)) if found == action))
            .unwrap();
        let Some(Action::ImageAction(found)) = row.action else {
            unreachable!()
        };
        let Effect::Image(selection, effect_action) = model.action(Action::ImageAction(found))
        else {
            panic!("missing image action")
        };
        assert_eq!(effect_action, action);
        assert_eq!(selection.context, context());
        assert_eq!(selection.image, BookImageId(0));
        assert_eq!(selection.occurrence, Some(BookImageUseId(0)));
        assert_eq!(model.place.mode, before.mode);
        assert_eq!(model.place.image_use, before.image_use);
    }
    model.action(Action::Back);
    assert!(model.image_selection().is_none());
}

#[test]
fn returning_to_a_volume_keeps_the_back_route_and_selected_occurrence() {
    let mut model = ready();
    let request = read(model.action(Action::Read(BookEntryId(0), 0)));
    model.accept(&request, Reply::Content(Ok(page(0, 0))));
    model.place.anchor = 4;
    model.action(Action::ImageUse(BookImageUseId(0)));
    let request = read(model.select(&workspace(), volume(2), "Tập 2".into(), false));
    let mut second = (*outline()).clone();
    second.context.as_mut().unwrap().volume = volume(2);
    model.accept(&request, Reply::Outline(Ok(Arc::new(second))));
    let request = read(model.select(&workspace(), volume(1), "Tập 1".into(), false));
    model.accept(&request, Reply::Outline(Ok(outline())));
    assert_eq!(model.place.mode, Mode::Image(BookImageId(0)));
    assert_eq!(model.place.image_use, Some(BookImageUseId(0)));
    let request = read(model.action(Action::Back));
    assert_eq!(model.place.mode, Mode::Read(BookEntryId(0)));
    assert_eq!(model.place.anchor, 4);
    assert!(matches!(
        request.kind,
        RequestKind::Content(_, BookEntryId(0), 0)
    ));
}
use crate::{BookPosition, BookVersion};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use nt_application::volume_import::{
    GenerationId, SeriesId, source_range::SourceBlockId, source_scope::ScopeMode,
};
use ratatui::buffer::{Buffer, CellWidth};
use ratatui::layout::Rect;

pub(crate) fn workspace() -> BookWorkspace {
    BookWorkspace {
        path: "Bộ thử 日本語".into(),
        series: SeriesId::parse("11111111111111111111111111111111").unwrap(),
        generation: GenerationId::parse("g0").unwrap(),
    }
}
pub(crate) fn volume(index: u8) -> VolumeId {
    VolumeId::parse(format!("{index:032x}")).unwrap()
}
pub(crate) fn context() -> BookReadContext {
    BookReadContext {
        workspace: workspace(),
        volume: volume(1),
        version: BookVersion {
            epub_sha256: [1; 32],
            parser_version: "1.6.0".into(),
            mapping_version: [2; 32],
        },
    }
}
pub(crate) fn source(entry: usize, start: u32, end: u32) -> BookSourceLocation {
    BookSourceLocation {
        path: format!("Text/{}.xhtml", entry + 1),
        block: Some(SourceBlockId::from_bytes([entry as u8 + 7; 32])),
        start: Some(start),
        end: Some(end),
        line: None,
        column: None,
    }
}
pub(crate) fn outline() -> Arc<BookOutline> {
    let entries = (0..2)
        .map(|index| BookEntry {
            id: BookEntryId(index),
            parent: None,
            mapping_row: index,
            chapter: Some(index as u32 + 1),
            title: if index == 0 {
                "第一章　朝".into()
            } else {
                "第二章　夜".into()
            },
            kind: BookEntryKind::Chapter,
            role_status: BookEvidenceStatus::Provisional,
            boundary_status: BookEvidenceStatus::Provisional,
            evidence: "Ranh giới đầu/cuối cần đối chiếu.".into(),
            source: Some(source(index, 0, 1)),
            image_uses: vec![BookImageUseId(index)].into(),
            unit_count: 12,
        })
        .collect();
    let images = vec![
        BookImage {
            id: BookImageId(0),
            name: "shared.png".into(),
            canonical_path: "Images/shared.png".into(),
            object_sha256: Some([3; 32]),
            byte_len: Some(1),
            source_relative_path: None,
            uses: vec![BookImageUseId(0), BookImageUseId(1)],
            unassigned_reason: None,
        },
        BookImage {
            id: BookImageId(1),
            name: "same.png".into(),
            canonical_path: "Images/A/same.png".into(),
            object_sha256: Some([4; 32]),
            byte_len: Some(1),
            source_relative_path: None,
            uses: vec![],
            unassigned_reason: Some("Chưa có vị trí trong chương.".into()),
        },
        BookImage {
            id: BookImageId(2),
            name: "same.png".into(),
            canonical_path: "Images/B/same.png".into(),
            object_sha256: Some([5; 32]),
            byte_len: Some(1),
            source_relative_path: None,
            uses: vec![],
            unassigned_reason: Some("Chưa có vị trí trong chương.".into()),
        },
    ];
    let occurrences = (0..2)
        .map(|index| BookImageOccurrence {
            id: BookImageUseId(index),
            image: Some(BookImageId(0)),
            entry: Some(BookEntryId(index)),
            entry_offset: Some(4),
            source: source(index, 4, 5),
            spine_positions: vec![index as u64],
            alt: None,
            reason: None,
        })
        .collect();
    Arc::new(BookOutline {
        context: Some(context()),
        entries,
        images,
        occurrences,
        main_chapters: 2,
        provisional_chapters: 2,
        issue_records: 2,
        issue_counts: vec![BookIssueCount {
            kind: BookIssueKind::Mapping,
            records: 2,
        }],
    })
}

pub(crate) fn view() -> BookView {
    BookView {
        version: Some(context().version),
        mode: ScopeMode::Story,
        position: BookPosition::default(),
        rows: 2,
        ranges: 1,
        caption: "第一章".into(),
        review_count: 2,
        chapter: Some(1),
        previous_chapter: None,
        next_chapter: Some(2),
        source: None,
    }
}
pub(crate) fn page(entry: usize, start: u64) -> BookReadPage {
    let item = |content, from, to, paragraph_end| BookReadItem {
        source: source(entry, from, to),
        content,
        paragraph_end,
    };
    BookReadPage {
        context: context(),
        entry: BookEntryId(entry),
        start,
        next: Some(7),
        items: vec![
            item(
                BookReadContent::Text {
                    text: "前。".into(),
                    heading: false,
                },
                0,
                2,
                true,
            ),
            item(
                BookReadContent::Ruby {
                    base: "漢".into(),
                    annotation: "かん".into(),
                },
                2,
                3,
                false,
            ),
            item(
                BookReadContent::Text {
                    text: "字".into(),
                    heading: false,
                },
                3,
                4,
                true,
            ),
            item(
                BookReadContent::Image {
                    occurrence: BookImageUseId(entry),
                },
                4,
                5,
                true,
            ),
            item(
                BookReadContent::Text {
                    text: "後。".into(),
                    heading: false,
                },
                5,
                7,
                true,
            ),
        ],
    }
}
fn read(effect: Effect) -> Request {
    if let Effect::Read(request) = effect {
        request
    } else {
        panic!("Expected actual queued reader request")
    }
}
fn ready() -> Browser {
    let mut model = Browser::default();
    model.workspace(workspace());
    model.catalog_ready();
    let request = read(model.select(&workspace(), volume(1), "Tập 1".into(), false));
    assert!(matches!(
        model.accept(&request, Reply::Outline(Ok(outline()))),
        Effect::None
    ));
    model
}
fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}
fn row(buffer: &Buffer, y: u16) -> String {
    let mut text = String::new();
    let mut x = 0;
    while x < buffer.area.width {
        let symbol = buffer[(x, y)].symbol();
        text.push_str(symbol);
        x += symbol.cell_width().max(1);
    }
    text
}

#[test]
fn narrow_and_wide_tree_mouse_and_keyboard_open_the_same_second_chapter() {
    for width in [80, 120, 160] {
        let area = Rect::new(0, 0, width, 24);
        let mut keyboard = ready();
        keyboard.key(key(KeyCode::Down), area);
        keyboard.key(key(KeyCode::Enter), area);
        assert_eq!(keyboard.place.mode, Mode::Entry(BookEntryId(1)));
        let mut mouse = ready();
        let frame = mouse.frame(area);
        let mut state = crate::state::AppState::default();
        state.set_workspace_controls(true);
        state.focus_workspace();
        let mut buffer = Buffer::empty(area);
        frame.render(&mut buffer, area, &state);
        let y = (6..23)
            .find(|y| row(&buffer, *y).contains("第二章　夜"))
            .expect("second chapter is directly visible");
        let action = frame.hit(area, 8, y).expect("visible chapter is clickable");
        mouse.action(action);
        assert_eq!(mouse.place.mode, keyboard.place.mode);
        mouse.title = "長い書名".repeat(30);
        mouse.frame(area).render(&mut buffer, area, &state);
        assert!(row(&buffer, 3).contains("2 chương chính"));
        assert!(row(&buffer, 3).contains("3 ảnh"));
        assert!(row(&buffer, 4).contains("điểm đầu/cuối"));
    }
}

#[test]
fn reading_keeps_inline_ruby_and_image_order_and_back_restores_the_source_position() {
    let mut model = ready();
    let request = read(model.action(Action::Read(BookEntryId(0), 0)));
    model.accept(&request, Reply::Content(Ok(page(0, 0))));
    let rows = content::rows(&model, 70, Mode::Read(BookEntryId(0)));
    let words: Vec<_> = rows.iter().map(|row| row.text.as_str()).collect();
    assert!(words.contains(&"漢〔かん〕字"));
    let image = rows
        .iter()
        .position(|row| matches!(row.action, Some(Action::ImageUse(BookImageUseId(0)))))
        .unwrap();
    assert!(words.iter().position(|text| *text == "前。").unwrap() < image);
    assert!(image < words.iter().position(|text| *text == "後。").unwrap());
    model.place.cursor = image;
    model.place.anchor = 4;
    model.action(rows[image].action.clone().unwrap());
    assert_eq!(model.place.mode, Mode::Image(BookImageId(0)));
    assert_eq!(model.place.image_use, Some(BookImageUseId(0)));
    let details = content::rows(&model, 70, model.place.mode);
    assert!(
        details
            .iter()
            .any(|row| matches!(row.action, Some(Action::Occurrence(BookImageUseId(0)))))
    );
    model.action(Action::Back);
    assert_eq!(model.place.mode, Mode::Read(BookEntryId(0)));
    assert_eq!(model.place.cursor, image);
    assert_eq!(model.place.anchor, 4);
    model.frame(Rect::new(0, 0, 120, 24));
    model.frame(Rect::new(0, 0, 80, 24));
    assert_eq!(model.place.anchor, 4);
    assert!(matches!(
        content::rows(&model, 76, model.place.mode)[model.place.cursor].action,
        Some(Action::ImageUse(BookImageUseId(0)))
    ));
}

#[test]
fn image_list_preserves_the_chosen_use_and_disambiguates_equal_basenames() {
    let mut model = ready();
    model.action(Action::Images(Some(BookEntryId(1))));
    let rows = content::rows(&model, 70, model.place.mode);
    assert!(matches!(
        rows[0].action,
        Some(Action::ImageUse(BookImageUseId(1)))
    ));
    model.action(rows[0].action.clone().unwrap());
    assert_eq!(model.place.image_use, Some(BookImageUseId(1)));
    let details = content::rows(&model, 70, model.place.mode);
    let request = read(
        model.action(
            details
                .iter()
                .find_map(|row| match row.action {
                    Some(Action::Occurrence(id)) if id == BookImageUseId(1) => {
                        Some(Action::Occurrence(id))
                    }
                    _ => None,
                })
                .unwrap(),
        ),
    );
    assert!(matches!(
        request.kind,
        RequestKind::Content(_, BookEntryId(1), 4)
    ));
    model.action(Action::Images(None));
    let rows = content::rows(&model, 70, model.place.mode);
    assert!(
        rows.iter()
            .any(|row| row.text.contains("Images/A/same.png"))
    );
    assert!(
        rows.iter()
            .any(|row| row.text.contains("Images/B/same.png"))
    );
    model.action(Action::Image(BookImageId(1)));
    assert!(model.place.image_use.is_none());
}

#[test]
fn old_or_wrong_version_replies_never_become_the_current_tree_or_page() {
    let mut model = Browser::default();
    model.workspace(workspace());
    model.catalog_ready();
    let old = read(model.select(&workspace(), volume(1), "old".into(), false));
    let latest = read(model.select(&workspace(), volume(2), "new".into(), false));
    model.accept(&old, Reply::Outline(Ok(outline())));
    assert!(model.outline.is_none());
    let mut value = (*outline()).clone();
    value.context.as_mut().unwrap().volume = volume(2);
    model.accept(&latest, Reply::Outline(Ok(Arc::new(value))));
    let request = read(model.action(Action::Read(BookEntryId(0), 0)));
    let mut value = page(0, 0);
    value.context.volume = volume(2);
    value.context.version.mapping_version = [9; 32];
    model.accept(&request, Reply::Content(Ok(value)));
    assert_eq!(model.error, Some(BookError::Stale));
    assert!(model.page.is_none());
    assert!(
        !content::rows(&model, 70, model.place.mode)
            .iter()
            .any(|row| row.text.contains("Đang đọc"))
    );
    assert!(matches!(model.action(Action::Retry), Effect::ReloadCatalog));
    assert!(model.outline.is_none());
}

#[test]
fn a_published_read_failure_is_not_an_empty_source_or_a_forever_loading_message() {
    let mut model = Browser::default();
    model.workspace(workspace());
    model.catalog_ready();
    let request = read(model.select(&workspace(), volume(1), "Tập mới".into(), true));
    model.accept(&request, Reply::Outline(Err(BookError::NotSaved)));
    let area = Rect::new(0, 0, 80, 24);
    let frame = model.frame(area);
    let mut buffer = Buffer::empty(area);
    let mut state = crate::state::AppState::default();
    state.set_workspace_controls(true);
    state.focus_workspace();
    frame.render(&mut buffer, area, &state);
    assert!(row(&buffer, 3).contains("Đã nhập tập · Chưa đọc lại được"));
    assert!(!row(&buffer, 3).contains("Đang đọc"));
    assert!(
        !content::rows(&model, 70, Mode::Tree)
            .iter()
            .any(|row| row.text.contains("Chưa có nguồn"))
    );
    assert!(matches!(model.action(Action::Retry), Effect::ReloadCatalog));
}

#[test]
fn more_menu_uses_the_current_source_and_only_offers_supported_edit_actions() {
    let mut model = ready();
    let request = read(model.action(Action::Read(BookEntryId(0), 0)));
    model.accept(&request, Reply::Content(Ok(page(0, 0))));
    model.frame(Rect::new(0, 0, 80, 24));
    let rows = content::rows(&model, 76, model.place.mode);
    let image = rows
        .iter()
        .position(|row| row.unit == 4 && row.action.is_some())
        .unwrap();
    model.action(Action::Select(image));
    let request = read(model.action(Action::More));
    assert!(
        matches!(&request.kind,RequestKind::Edit(_,BookEntryId(0),Some(source),None)if source.start==Some(4))
    );
    model.accept(&request, Reply::Edit(Ok(view())));
    let rows = content::rows(&model, 70, Mode::More);
    assert!(
        rows.iter()
            .any(|row| matches!(row.action, Some(Action::Edit('n'))))
    );
    assert!(
        !rows
            .iter()
            .any(|row| matches!(row.action, Some(Action::Edit('k' | 's' | 'd'))))
    );
    assert!(matches!(
        model.action(Action::Edit('n')),
        Effect::BeginEdit(_, 'n')
    ));
}

#[test]
fn wrapped_reading_resize_keeps_the_containing_row_and_exact_edit_source() {
    let mut model = ready();
    let request = read(model.action(Action::Read(BookEntryId(0), 0)));
    let mut value = page(0, 0);
    value.items = vec![BookReadItem {
        source: source(0, 0, 200),
        content: BookReadContent::Text {
            text: "あ".repeat(200),
            heading: false,
        },
        paragraph_end: true,
    }];
    value.next = None;
    model.accept(&request, Reply::Content(Ok(value)));
    model.frame(Rect::new(0, 0, 80, 24));
    model.key(key(KeyCode::Down), Rect::new(0, 0, 80, 24));
    let anchor = model.place.anchor;
    assert_eq!(anchor, 38);
    model.frame(Rect::new(0, 0, 160, 24));
    let rows = content::rows(&model, model.width, model.place.mode);
    assert!(rows[model.place.cursor].unit <= anchor);
    assert!(rows[model.place.cursor + 1].unit > anchor);
    let request = read(model.action(Action::More));
    assert!(
        matches!(request.kind, RequestKind::Edit(_, _, Some(source), None) if source.start == Some(38))
    );
}

#[test]
fn mouse_text_selection_updates_the_resize_anchor() {
    let mut model = ready();
    let request = read(model.action(Action::Read(BookEntryId(0), 0)));
    model.accept(&request, Reply::Content(Ok(page(0, 0))));
    model.frame(Rect::new(0, 0, 80, 24));
    let rows = content::rows(&model, model.width, model.place.mode);
    let after = rows.iter().position(|row| row.text == "後。").unwrap();
    model.action(Action::Select(after));
    assert_eq!(model.place.anchor, 5);
    model.frame(Rect::new(0, 0, 160, 24));
    assert_eq!(
        content::rows(&model, model.width, model.place.mode)[model.place.cursor].text,
        "後。"
    );
}

#[test]
fn returning_to_a_nested_part_makes_its_ancestors_visible() {
    let mut value = (*outline()).clone();
    for (id, parent) in [(2, 0), (3, 2)] {
        let mut child = value.entries[0].clone();
        child.id = BookEntryId(id);
        child.parent = Some(BookEntryId(parent));
        child.kind = BookEntryKind::Part;
        child.title = format!("Phần {id}");
        value.entries.push(child);
    }
    let first = Arc::new(value);
    let mut model = Browser::default();
    model.workspace(workspace());
    model.catalog_ready();
    let request = read(model.select(&workspace(), volume(1), "Tập 1".into(), false));
    model.accept(&request, Reply::Outline(Ok(Arc::clone(&first))));
    model.action(Action::Entry(BookEntryId(0)));
    model.action(Action::Entry(BookEntryId(2)));
    model.action(Action::Entry(BookEntryId(3)));
    let request = read(model.select(&workspace(), volume(2), "Tập 2".into(), false));
    let mut second = (*outline()).clone();
    second.context.as_mut().unwrap().volume = volume(2);
    model.accept(&request, Reply::Outline(Ok(Arc::new(second))));
    let request = read(model.select(&workspace(), volume(1), "Tập 1".into(), false));
    model.accept(&request, Reply::Outline(Ok(first)));
    assert_eq!(model.place.tree, Some(BookEntryId(3)));
    assert!(content::tree(&model).contains(&BookEntryId(3)));
}

#[test]
fn issue_categories_locations_and_pages_remain_reachable() {
    let mut model = ready();
    let request = read(model.action(Action::Issues));
    let first = BookIssuePage {
        context: context(),
        start: 0,
        total: 101,
        next: Some(100),
        issues: vec![BookReviewIssue {
            index: 0,
            kind: BookIssueKind::Navigation,
            message: "Hai nhãn mục lục cần đối chiếu.".into(),
            source: Some(source(0, 2, 3)),
            entry: Some(BookEntryId(0)),
            entry_offset: Some(2),
            image: None,
            unlocated_reason: None,
        }],
    };
    model.accept(&request, Reply::Issues(Ok(first)));
    model.action(Action::Issue(0));
    let rows = content::rows(&model, 76, model.place.mode);
    assert!(rows.iter().any(|row| row.text == "Loại: Mục lục"));
    assert!(
        rows.iter()
            .any(|row| matches!(row.action, Some(Action::Read(BookEntryId(0), 2))))
    );
    model.action(Action::Back);
    let request = read(model.action(Action::Next));
    assert!(matches!(request.kind, RequestKind::Issues(_, 100)));
    model.accept(
        &request,
        Reply::Issues(Ok(BookIssuePage {
            context: context(),
            start: 100,
            total: 101,
            next: None,
            issues: vec![BookReviewIssue {
                index: 100,
                kind: BookIssueKind::ImageReference,
                message: "Ảnh chưa có vị trí.".into(),
                source: None,
                entry: None,
                entry_offset: None,
                image: Some(BookImageId(1)),
                unlocated_reason: Some("Chưa gắn được vào một chương.".into()),
            }],
        })),
    );
    model.action(Action::Issue(100));
    let rows = content::rows(&model, 76, model.place.mode);
    assert!(rows.iter().any(|row| row.text.contains("Chưa gắn được")));
    assert!(
        !rows
            .iter()
            .any(|row| matches!(row.action, Some(Action::Read(..))))
    );
    model.action(Action::Back);
    assert!(matches!(
        read(model.action(Action::Previous)).kind,
        RequestKind::Issues(_, 0)
    ));
}

#[test]
fn advanced_shortcuts_cannot_start_an_unavailable_action() {
    let mut model = ready();
    model.action(Action::Entry(BookEntryId(0)));
    let request = read(model.action(Action::More));
    let mut value = view();
    value.previous_chapter = Some(1);
    value.next_chapter = None;
    model.accept(&request, Reply::Edit(Ok(value)));
    for action in ['k', 's', 'd', 'm'] {
        assert!(matches!(model.action(Action::Edit(action)), Effect::None));
    }
}

#[test]
fn too_small_browser_controls_are_not_clickable() {
    let mut model = ready();
    for area in [Rect::new(0, 0, 79, 24), Rect::new(0, 0, 80, 23)] {
        let frame = model.frame(area);
        for y in 0..area.height {
            for x in 0..area.width {
                assert!(frame.hit(area, x, y).is_none());
            }
        }
    }
}

#[test]
fn mouse_image_use_returns_to_the_clicked_row_like_keyboard() {
    for width in [80, 120] {
        let area = Rect::new(0, 0, width, 30);
        for mouse in [false, true] {
            let mut model = ready();
            model.action(Action::Uses(BookImageId(0)));
            let frame = model.frame(area);
            let effect = if mouse {
                let action = frame.hit(area, width - 10, 8).unwrap();
                model.action(action)
            } else {
                model.key(key(KeyCode::Down), area);
                model.key(key(KeyCode::Enter), area).unwrap()
            };
            let request = read(effect);
            assert!(matches!(
                request.kind,
                RequestKind::Content(_, BookEntryId(1), 4)
            ));
            model.action(Action::Back);
            model.frame(area);
            assert_eq!(model.place.mode, Mode::Uses(BookImageId(0)));
            assert_eq!(
                model.place.cursor, 1,
                "return must select the second image use at width {width}, mouse={mouse}"
            );
        }
    }
}

#[test]
fn mouse_image_details_return_to_the_selected_global_resource() {
    for width in [80, 120] {
        let area = Rect::new(0, 0, width, 30);
        let mut model = ready();
        model.action(Action::Images(None));
        let action = model.frame(area).hit(area, width - 10, 8).unwrap();
        model.action(action);
        assert_eq!(model.place.mode, Mode::Image(BookImageId(1)));
        model.action(Action::Back);
        model.frame(area);
        assert_eq!(model.place.mode, Mode::Images(None));
        assert_eq!(model.place.cursor, 1);
        assert!(
            content::rows(&model, model.width, model.place.mode)[model.place.cursor]
                .text
                .contains("Images/A/same.png")
        );
    }
}

fn long_source(next: Option<u64>) -> Browser {
    let mut model = ready();
    let request = read(model.action(Action::Read(BookEntryId(0), 0)));
    let mut value = page(0, 0);
    value.next = next;
    value.items = (0..50)
        .map(|index| BookReadItem {
            source: source(0, index * 8, index * 8 + 8),
            content: BookReadContent::Text {
                text: format!("Line{index:04}"),
                heading: false,
            },
            paragraph_end: true,
        })
        .collect();
    model.accept(&request, Reply::Content(Ok(value)));
    model
}

fn browser_buffer(model: &mut Browser, area: Rect) -> Buffer {
    let mut state = crate::state::AppState::default();
    state.set_workspace_controls(true);
    state.focus_workspace();
    let mut buffer = Buffer::empty(area);
    model.frame(area).render(&mut buffer, area, &state);
    buffer
}

#[test]
fn page_keys_scroll_one_viewport_without_changing_data_page_or_selection() {
    for width in [80, 120] {
        for next in [None, Some(400)] {
            let area = Rect::new(0, 0, width, 24);
            let mut model = long_source(next);
            let original = browser_buffer(&mut model, area);
            let selected = model.place.cursor;
            let entry = model.place.tree;
            assert!(row(&original, 7).contains("Line0000"));
            assert!(matches!(
                model.key(key(KeyCode::PageDown), area),
                Some(Effect::None)
            ));
            let scrolled = browser_buffer(&mut model, area);
            assert!(
                row(&scrolled, 8).contains("Line0008"),
                "one15-row viewport must scroll, width={width}, next={next:?}"
            );
            assert_eq!(model.place.cursor, selected);
            assert_eq!(model.place.tree, entry);
            assert_eq!(model.place.mode, Mode::Read(BookEntryId(0)));
            assert_eq!(model.place.page, 0);
            assert!(model.pending.is_none());
            assert!(matches!(
                model.key(key(KeyCode::PageUp), area),
                Some(Effect::None)
            ));
            let returned = browser_buffer(&mut model, area);
            assert_eq!(row(&returned, 7), row(&original, 7));
            model.key(key(KeyCode::PageUp), area);
            assert_eq!(model.place.mode, Mode::Read(BookEntryId(0)));
            assert_eq!(model.place.tree, entry);
        }
    }
}

#[test]
fn paging_hints_follow_the_actual_viewport_limits() {
    let area = Rect::new(0, 0, 80, 24);
    let mut model = long_source(None);
    let first = browser_buffer(&mut model, area);
    assert!(!row(&first, 23).contains("PgUp"));
    assert!(row(&first, 23).contains("PgDn"));
    for _ in 0..20 {
        model.key(key(KeyCode::PageDown), area);
    }
    let last = browser_buffer(&mut model, area);
    assert!(!row(&last, 23).contains("PgDn"));
    assert!(row(&last, 23).contains("PgUp"));
    model.key(key(KeyCode::PageDown), area);
    assert_eq!(last, browser_buffer(&mut model, area));

    let mut short = ready();
    short.action(Action::Images(None));
    let fitted = browser_buffer(&mut short, area);
    assert!(!row(&fitted, 23).contains("PgUp"));
    assert!(!row(&fitted, 23).contains("PgDn"));
}

#[test]
fn explicit_source_controls_fetch_chunks_and_previous_never_leaves_the_entry() {
    let area = Rect::new(0, 0, 80, 24);
    let mut model = long_source(Some(400));
    for _ in 0..10 {
        model.key(key(KeyCode::PageDown), area);
    }
    assert!(matches!(
        model.key(key(KeyCode::Enter), area),
        Some(Effect::None)
    ));
    let next = content::rows(&model, model.width, model.place.mode)
        .iter()
        .position(|row| row.text == "Phần nguyên tác tiếp")
        .unwrap();
    for _ in 0..20 {
        if model.place.cursor == next {
            break;
        }
        model.key(key(KeyCode::Down), area);
    }
    assert_eq!(model.place.cursor, next);
    let request = read(model.key(key(KeyCode::Enter), area).unwrap());
    assert!(matches!(
        request.kind,
        RequestKind::Content(_, BookEntryId(0), 400)
    ));
    let mut second = page(0, 400);
    second.next = None;
    model.accept(&request, Reply::Content(Ok(second)));
    model.frame(area);
    let previous = content::rows(&model, model.width, model.place.mode)
        .iter()
        .position(|row| row.text == "Phần nguyên tác trước")
        .unwrap();
    model.action(Action::Select(previous));
    let request = read(model.key(key(KeyCode::Enter), area).unwrap());
    assert!(matches!(
        request.kind,
        RequestKind::Content(_, BookEntryId(0), 0)
    ));
    assert_eq!(model.place.mode, Mode::Read(BookEntryId(0)));

    let mut direct = ready();
    let request = read(direct.action(Action::Read(BookEntryId(1), 4)));
    direct.accept(&request, Reply::Content(Ok(page(1, 4))));
    assert!(matches!(
        read(direct.action(Action::Previous)).kind,
        RequestKind::Content(_, BookEntryId(1), 0)
    ));
    assert_eq!(direct.place.mode, Mode::Read(BookEntryId(1)));
}

#[test]
fn scrolled_hit_testing_uses_the_visible_row_and_back_keeps_its_viewport() {
    for width in [80, 120] {
        let area = Rect::new(0, 0, width, 24);
        let mut model = ready();
        let mut value = (*model.outline.clone().unwrap()).clone();
        let image_template = value.images[0].clone();
        value.images = (0..40)
            .map(|id| BookImage {
                id: BookImageId(id),
                name: format!("image-{id}.png"),
                canonical_path: format!("Images/image-{id}.png"),
                uses: vec![],
                ..image_template.clone()
            })
            .collect();
        model.outline = Some(Arc::new(value));
        model.action(Action::Images(None));
        model.key(key(KeyCode::PageDown), area);
        assert_eq!(model.place.cursor, 0);
        assert_eq!(model.place.scroll, 15);
        assert!(matches!(
            model.key(key(KeyCode::Enter), area),
            Some(Effect::None)
        ));
        let action = model.frame(area).hit(area, width - 10, 7).unwrap();
        model.action(action);
        assert_eq!(model.place.mode, Mode::Image(BookImageId(15)));
        model.action(Action::Back);
        let shown = browser_buffer(&mut model, area);
        assert_eq!(model.place.cursor, 15);
        assert_eq!(model.place.scroll, 15);
        assert!(row(&shown, 7).contains("image-15.png"));
    }
}

#[test]
fn resizing_a_scrolled_image_list_preserves_its_visible_resource_and_selection() {
    for next_width in [100, 120, 160] {
        let mut model = ready();
        let mut value = (*model.outline.clone().unwrap()).clone();
        let image_template = value.images[0].clone();
        value.images = (0..40)
            .map(|id| BookImage {
                id: BookImageId(id),
                name: format!("image-{id}.png"),
                canonical_path: format!("Images/image-{id}.png"),
                uses: vec![],
                ..image_template.clone()
            })
            .collect();
        model.outline = Some(Arc::new(value));
        model.action(Action::Images(None));
        let narrow = Rect::new(0, 0, 80, 24);
        model.key(key(KeyCode::PageDown), narrow);
        let before = browser_buffer(&mut model, narrow);
        assert!(row(&before, 7).contains("image-15.png"));
        assert_eq!(model.place.cursor, 0);
        let after = browser_buffer(&mut model, Rect::new(0, 0, next_width, 24));
        assert!(
            row(&after, 7).contains("image-15.png"),
            "resize80→{next_width} lost the visible image even though every row still fits"
        );
        assert_eq!(model.place.cursor, 0);
        assert_eq!(model.place.mode, Mode::Images(None));
    }
}

fn cp09_chapter_view(entry: usize) -> BookView {
    let mut value = view();
    value.position.row = entry;
    value.chapter = Some(entry as u32 + 1);
    value.caption = format!("Chapter {}", entry + 1);
    value
}

#[test]
fn cp09_f01_more_uses_the_reading_chapter_when_tree_focus_moved() {
    let area = Rect::new(0, 0, 120, 24);
    let mut model = ready();
    let request = read(model.action(Action::Read(BookEntryId(0), 0)));
    model.accept(&request, Reply::Content(Ok(page(0, 0))));
    model.place.anchor = 4;
    model.frame(area);
    model.key(key(KeyCode::BackTab), area);
    model.key(key(KeyCode::Down), area);
    assert_eq!(model.place.tree, Some(BookEntryId(1)));
    assert_eq!(model.place.mode, Mode::Read(BookEntryId(0)));
    model.key(key(KeyCode::Tab), area);
    assert!(!model.place.tree_focus);

    let request = read(model.key(key(KeyCode::F(2)), area).unwrap());
    let RequestKind::Edit(_, entry, requested_source, None) = request.kind else {
        panic!("F2 should request the actions for the reading target")
    };
    assert_eq!(requested_source, Some(source(0, 4, 5)));
    assert_eq!(entry, BookEntryId(0));
}

#[test]
fn cp09_f02_back_restores_the_original_more_target_before_starting_a_draft() {
    let area = Rect::new(0, 0, 120, 24);
    let mut model = ready();
    model.action(Action::Entry(BookEntryId(0)));
    let request = read(model.action(Action::More));
    model.accept(&request, Reply::Edit(Ok(cp09_chapter_view(0))));

    let action = model.frame(area).hit(area, 8, 8).unwrap();
    model.action(action);
    assert_eq!(model.place.mode, Mode::Entry(BookEntryId(1)));
    let request = read(model.action(Action::More));
    model.accept(&request, Reply::Edit(Ok(cp09_chapter_view(1))));

    model.key(key(KeyCode::Esc), area);
    let restored = model.key(key(KeyCode::Esc), area).unwrap();
    assert_eq!(model.place.mode, Mode::More);
    if let Effect::Read(request) = restored {
        let RequestKind::Edit(_, entry, _, None) = request.kind else {
            panic!("Back must reload the menu for its saved target")
        };
        assert_eq!(entry, BookEntryId(0));
        model.accept(&request, Reply::Edit(Ok(cp09_chapter_view(0))));
    }

    let Effect::BeginEdit(draft, 'n') = model.key(key(KeyCode::Char('n')), area).unwrap() else {
        panic!("the restored Rename action should start from chapter A")
    };
    assert_eq!(draft.chapter, Some(1));
    assert_eq!(draft.position.row, 0);
    assert_eq!(draft.caption, "Chapter 1");
}

#[test]
fn cp09_f03_unavailable_shortcut_keeps_the_pending_menu_request() {
    let area = Rect::new(0, 0, 80, 24);
    let mut model = ready();
    let menu = read(model.action(Action::More));

    let effect = model.key(key(KeyCode::Char('k')), area).unwrap();
    assert!(matches!(effect, Effect::None));
    assert_eq!(model.pending.as_ref(), Some(&menu));

    model.accept(&menu, Reply::Edit(Ok(cp09_chapter_view(0))));
    assert!(model.menu.is_some());
    assert!(
        !content::rows(&model, 76, Mode::More)
            .iter()
            .any(|row| row.text.contains("Đang đọc các thao tác"))
    );
}
