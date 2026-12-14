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
fn shell_chapter_click_and_enter_read_the_same_entry() {
    for width in [80, 120, 174] {
        let area = Rect::new(0, 0, width, 40);
        let mut model = ready();
        model.set_shell_context(true, false);
        assert!(model.chapters_expanded());
        model.key(key(KeyCode::Down), area);
        let frame = model.frame(area);
        let hit = (0..area.height).find_map(|y| {
            (0..width).find_map(|x| {
                frame
                    .hit_in_shell(area, crate::theme::SymbolMode::Unicode, false, x, y)
                    .filter(|a| matches!(a, Action::Read(BookEntryId(1), 0)) && y < area.height - 2)
            })
        });
        assert!(hit.is_some(), "{width}");
        model.key(key(KeyCode::Enter), area);
        assert_eq!(model.place.mode, Mode::Read(BookEntryId(1)));
    }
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

#[test]
fn tc22a_wide_mode_tree_clicks_right_detail_rows_volume_buttons_and_footer() {
    let area = Rect::new(0, 0, 120, 24);
    let mut model = ready();
    model.volume_count = 2;
    assert_eq!(model.place.mode, Mode::Tree);

    // At 120 cols in Mode::Tree, the right pane renders Mode::Entry(0).
    let frame = model.frame(area);
    let buf = browser_buffer(&mut model, area);
    let tree_w = (area.width / 3).clamp(28, 42);
    let detail_x = tree_w + 4;
    let first_detail_row = (6..23)
        .find(|&y| row(&buf, y).contains("Đọc chương"))
        .expect("Đọc chương row must be visible on right detail pane");
    let action = frame.hit(area, detail_x, first_detail_row).unwrap();
    let request = read(model.action(action));
    assert!(matches!(
        request.kind,
        RequestKind::Content(_, BookEntryId(0), 0)
    ));
    assert_eq!(model.place.mode, Mode::Read(BookEntryId(0)));

    // Volume switcher buttons [◀ Tập] / [Tập ▶] on row 1.
    let row1 = row(&buf, 1);
    assert!(row1.contains("[◀ Tập]"));
    assert!(row1.contains("[Tập ▶]"));
    let prev_x = area.right() - 12;
    let next_x = area.right() - 3;
    assert!(matches!(
        model
            .frame(area)
            .hit(area, prev_x, 1)
            .map(|a| model.action(a)),
        Some(Effect::ShiftVolume(false))
    ));
    assert!(matches!(
        model
            .frame(area)
            .hit(area, next_x, 1)
            .map(|a| model.action(a)),
        Some(Effect::ShiftVolume(true))
    ));

    // Footer "Esc Lùi" and "F1 Giúp" clicks.
    let footer_row = row(&browser_buffer(&mut model, area), 23);
    let help_col = footer_row[..footer_row.find("F1 Giúp").unwrap()].cell_width();
    assert!(matches!(
        model
            .frame(area)
            .hit(area, help_col, 23)
            .map(|a| model.action(a)),
        Some(Effect::Help)
    ));
    let back_col = footer_row[..footer_row.find("Esc Lùi").unwrap()].cell_width();
    let back_action = model.frame(area).hit(area, back_col, 23).unwrap();
    model.action(back_action);
    assert_eq!(model.place.mode, Mode::Tree);
    // At root Mode::Tree with empty back stack, "Esc Lùi" leaves focus.
    let root_footer = row(&browser_buffer(&mut model, area), 23);
    let root_back_col = root_footer[..root_footer.find("Esc Lùi").unwrap()].cell_width();
    let root_back = model.frame(area).hit(area, root_back_col, 23).unwrap();
    assert!(matches!(model.action(root_back), Effect::LeaveFocus));
}

#[test]
fn tc22b_mouse_wheel_scrolls_only_pane_under_pointer_and_clamps() {
    let area = Rect::new(0, 0, 120, 24);
    let mut model = long_source(Some(400));
    let mut big_outline = (*model.outline.clone().unwrap()).clone();
    let template = big_outline.entries[0].clone();
    big_outline.entries = (0..35)
        .map(|id| BookEntry {
            id: BookEntryId(id),
            mapping_row: id,
            chapter: Some(id as u32 + 1),
            title: format!("Chương dài {id:02} · 日本語テスト"),
            ..template.clone()
        })
        .collect();
    model.outline = Some(Arc::new(big_outline));
    let tree_w = (area.width / 3).clamp(28, 42);

    // Wheel over tree pane only updates tree_scroll, leaving detail scroll and selection intact.
    let initial_tree = model.place.tree;
    let initial_cursor = model.place.cursor;
    assert!(model.scroll_wheel(area, 4, 10, true));
    assert_eq!(model.place.tree_scroll, 3);
    assert_eq!(model.place.scroll, 0);
    assert_eq!(model.place.tree, initial_tree);
    assert_eq!(model.place.cursor, initial_cursor);
    for _ in 0..30 {
        model.scroll_wheel(area, 4, 10, true);
    }
    let tree_max = 35usize.saturating_sub(usize::from(area.height.saturating_sub(9)));
    assert_eq!(model.place.tree_scroll, tree_max);
    assert!(!model.scroll_wheel(area, 4, 10, true));

    // Wheel over detail pane only updates detail scroll, leaving tree_scroll and cursor intact.
    assert!(model.scroll_wheel(area, tree_w + 5, 10, true));
    assert_eq!(model.place.scroll, 3);
    assert_eq!(model.place.tree_scroll, tree_max);
    assert_eq!(model.place.cursor, initial_cursor);

    // Wheel outside scrollable panes (header / toolbar / footer / border) does nothing.
    assert!(!model.scroll_wheel(area, 5, 0, true));
    assert!(!model.scroll_wheel(area, 5, 5, true));
    assert!(!model.scroll_wheel(area, 5, 23, true));
    assert!(!model.scroll_wheel(area, 0, 10, true));

    // Scroll to end of reading page and click "Phần nguyên tác tiếp".
    for _ in 0..40 {
        model.scroll_wheel(area, tree_w + 5, 10, true);
    }
    let buf = browser_buffer(&mut model, area);
    let next_row = (7..23)
        .find(|&y| row(&buf, y).contains("Phần nguyên tác tiếp"))
        .expect("Phần nguyên tác tiếp visible at bottom");
    let action = model.frame(area).hit(area, tree_w + 5, next_row).unwrap();
    let req = read(model.action(action));
    assert!(matches!(
        req.kind,
        RequestKind::Content(_, BookEntryId(0), 400)
    ));
}

#[test]
fn tc22c_deep_scroll_and_resize_hit_test_with_long_japanese_vietnamese_names() {
    let mut model = ready();
    let mut value = (*model.outline.clone().unwrap()).clone();
    let template = value.entries[0].clone();
    value.entries = (0..45)
        .map(|id| BookEntry {
            id: BookEntryId(id),
            mapping_row: id,
            chapter: Some(id as u32 + 1),
            title: format!(
                "第{id:02}章 · 異世界転生の長い日本語タイトル · Chương tiếng Việt dài {id:02}"
            ),
            ..template.clone()
        })
        .collect();
    model.outline = Some(Arc::new(value));

    let narrow = Rect::new(0, 0, 80, 24);
    let wide = Rect::new(0, 0, 120, 30);
    // Scroll down several screens in narrow Mode::Tree (list_rect starts below cover_panel at y=13).
    for _ in 0..10 {
        assert!(model.scroll_wheel(narrow, 10, 15, true) || model.place.tree_scroll > 0);
    }
    let expected_first = model.place.tree_scroll;
    assert!(expected_first >= 20);
    let buf_narrow = browser_buffer(&mut model, narrow);
    assert!(row(&buf_narrow, 13).contains(&format!("第{expected_first:02}章")));
    let hit_narrow = model.frame(narrow).hit(narrow, 10, 14).unwrap();
    assert!(matches!(hit_narrow, Action::Activate(idx) if idx == expected_first + 1));

    // Resize narrow -> wide -> narrow and click visible tree row (tree inner starts at y=7).
    model.frame(wide);
    let buf_wide = browser_buffer(&mut model, wide);
    let wide_top = model.place.tree_scroll;
    assert!(row(&buf_wide, 7).contains(&format!("第{wide_top:02}章")));
    let hit_wide = model.frame(wide).hit(wide, 8, 8).unwrap();
    assert!(matches!(hit_wide, Action::Entry(id) if id == BookEntryId(wide_top + 1)));

    model.frame(narrow);
    let back_top = model.place.tree_scroll;
    let hit_back = model.frame(narrow).hit(narrow, 10, 13).unwrap();
    assert!(matches!(hit_back, Action::Activate(idx) if idx == back_top));
    model.action(hit_back);
    assert_eq!(model.place.mode, Mode::Entry(BookEntryId(back_top)));
}

#[test]
fn tc22d_cover_catalog_and_repeated_inline_markers_click_viewer_and_return() {
    use crate::image_viewer::{CatalogImageKey, ImageCatalog, ImageResource};
    let area = Rect::new(0, 0, 120, 28);
    let mut model = ready();
    let outline_ref = model.outline.clone().unwrap();
    let entries = vec![
        ImageResource {
            key: CatalogImageKey(0),
            image: Some(BookImageId(2)),
            name: "cover.png".into(),
            canonical_path: Some("Images/B/same.png".into()),
            occurrences: vec![],
            media_type: Some("image/png".into()),
            byte_len: Some(1),
            object_sha256: Some([5; 32]),
            unavailable: None,
        },
        ImageResource {
            key: CatalogImageKey(1),
            image: Some(BookImageId(0)),
            name: "shared.png".into(),
            canonical_path: Some("Images/shared.png".into()),
            occurrences: vec![BookImageUseId(0), BookImageUseId(1)],
            media_type: Some("image/png".into()),
            byte_len: Some(1),
            object_sha256: Some([3; 32]),
            unavailable: None,
        },
        ImageResource {
            key: CatalogImageKey(2),
            image: None,
            name: "broken.png".into(),
            canonical_path: None,
            occurrences: vec![],
            media_type: Some("image/png".into()),
            byte_len: None,
            object_sha256: None,
            unavailable: Some("Ảnh hỏng".into()),
        },
    ];
    let catalog = Arc::new(ImageCatalog {
        context: context(),
        cover: Some(CatalogImageKey(0)),
        entries: entries.clone(),
    });
    model.set_image_catalog(catalog);

    // Clicking the cover viewport opens the cover in the viewer.
    let vp = cover_viewport(area, true, Mode::Entry(BookEntryId(0))).unwrap();
    let cover_hit = model.frame(area).hit(area, vp.x() + 1, vp.y() + 1).unwrap();
    assert!(matches!(cover_hit, Action::Cover));
    model.action(cover_hit);
    assert_eq!(model.viewer_frame().unwrap().index, 0);

    // Click [→ Tiếp] to reach shared.png, then [→ Tiếp] to broken.png, click [F1 Giúp], then [Esc Trở về].
    let viewer_buf = browser_buffer(&mut model, area);
    let btn_y = area.bottom() - 3;
    let btn_row = row(&viewer_buf, btn_y);
    let col_of = |label: &str| btn_row[..btn_row.find(label).unwrap()].cell_width();
    let next_x = col_of("[→ Tiếp]");
    let help_x = col_of("[F1 Giúp]");
    let back_x = col_of("[Esc Trở về]");
    let next_act = model.frame(area).hit(area, next_x + 1, btn_y).unwrap();
    model.action(next_act);
    assert_eq!(model.viewer_frame().unwrap().index, 1);
    let next_act = model.frame(area).hit(area, next_x + 1, btn_y).unwrap();
    model.action(next_act);
    assert_eq!(model.viewer_frame().unwrap().index, 2);
    assert_eq!(model.place.mode, Mode::UnavailableImage(CatalogImageKey(2)));
    let help_act = model.frame(area).hit(area, help_x + 1, btn_y).unwrap();
    assert!(matches!(model.action(help_act), Effect::Help));
    let back_act = model.frame(area).hit(area, back_x + 1, btn_y).unwrap();
    model.action(back_act);
    assert_eq!(model.place.mode, Mode::Tree);

    // Open two chapters with repeated inline image markers referencing the same BookImageId(0).
    for (entry_idx, use_id) in [(0usize, BookImageUseId(0)), (1usize, BookImageUseId(1))] {
        let req = read(model.action(Action::Read(BookEntryId(entry_idx), 0)));
        model.accept(&req, Reply::Content(Ok(page(entry_idx, 0))));
        let buf = browser_buffer(&mut model, area);
        let tree_w = (area.width / 3).clamp(28, 42);
        let marker_y = (7..area.bottom() - 1)
            .find(|&y| row(&buf, y).contains("[Ảnh 1 · shared.png]"))
            .expect("inline image marker visible");
        let click_marker = model.frame(area).hit(area, tree_w + 5, marker_y).unwrap();
        model.action(click_marker);
        assert_eq!(model.place.mode, Mode::Image(BookImageId(0)));
        assert_eq!(model.place.image_use, Some(use_id));
        let v_back = model.frame(area).hit(area, back_x + 1, btn_y).unwrap();
        model.action(v_back);
        assert_eq!(model.place.mode, Mode::Read(BookEntryId(entry_idx)));
    }

    // Without declared cover, clicking cover viewport returns None.
    model.set_image_catalog(Arc::new(ImageCatalog {
        context: context(),
        cover: None,
        entries,
    }));
    let _ = outline_ref;
    model.action(Action::Entry(BookEntryId(0)));
    assert!(
        model
            .frame(area)
            .hit(area, vp.x() + 1, vp.y() + 1)
            .is_none()
    );
}

#[test]
fn tc22e_blank_disabled_and_too_small_browser_clicks_do_nothing() {
    let mut model = ready();
    let area = Rect::new(0, 0, 120, 24);
    let frame = model.frame(area);
    // Header, notice, borders, blank right margin on toolbar.
    assert!(frame.hit(area, 2, 0).is_none());
    assert!(frame.hit(area, 2, 4).is_none());
    assert!(frame.hit(area, 118, 5).is_none());
    assert!(frame.hit(area, 0, 6).is_none());

    // Below minimum size 80x24: hit returns None and scroll_wheel returns false.
    let too_small = Rect::new(0, 0, 79, 23);
    assert!(model.frame(too_small).hit(too_small, 10, 10).is_none());
    assert!(!model.scroll_wheel(too_small, 10, 10, true));
}

#[test]
fn tui_aud_03_hero_cover_viewport_insets_only_when_focused() {
    let main_area = Rect::new(0, 0, 96, 30);
    let unfocused = render::shell_cover_viewport_with(
        main_area,
        true,
        Mode::Tree,
        1,
        true,
        false,
        crate::theme::ImageSizePreset::Medium,
        false,
    )
    .expect("unfocused viewport");
    let focused = render::shell_cover_viewport_with(
        main_area,
        true,
        Mode::Tree,
        1,
        true,
        false,
        crate::theme::ImageSizePreset::Medium,
        true,
    )
    .expect("focused viewport");
    assert_eq!(focused.x(), unfocused.x() + 1);
    assert_eq!(focused.y(), unfocused.y() + 1);
    assert_eq!(focused.width(), unfocused.width() - 2);
    assert_eq!(focused.height(), unfocused.height() - 2);
}
