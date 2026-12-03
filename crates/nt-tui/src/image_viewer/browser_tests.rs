use super::tests as fixture;
use super::*;
use crate::image_viewer::{CatalogImageKey, ImageCatalog, ImageResource};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::{buffer::Buffer, layout::Rect};

fn request(effect: Effect) -> Request {
    if let Effect::Read(request) = effect {
        request
    } else {
        panic!("actual reader request expected")
    }
}

fn catalog() -> Arc<ImageCatalog> {
    let outline = fixture::outline();
    let mut entries: Vec<_> = [2, 0, 1]
        .into_iter()
        .enumerate()
        .map(|(index, id)| {
            let image = &outline.images[id];
            ImageResource {
                key: CatalogImageKey(index),
                image: Some(image.id),
                name: image.name.clone(),
                canonical_path: Some(image.canonical_path.clone()),
                occurrences: image.uses.clone(),
                media_type: Some("image/png".into()),
                byte_len: image.byte_len,
                object_sha256: image.object_sha256,
                unavailable: None,
            }
        })
        .collect();
    entries.push(ImageResource {
        key: CatalogImageKey(3),
        image: None,
        name: "missing.png".into(),
        canonical_path: None,
        occurrences: vec![],
        media_type: Some("image/png".into()),
        byte_len: None,
        object_sha256: None,
        unavailable: Some("Ảnh: Đường dẫn trong manifest không hợp lệ.".into()),
    });
    Arc::new(ImageCatalog {
        context: fixture::context(),
        cover: Some(CatalogImageKey(0)),
        entries,
    })
}

fn ready() -> Browser {
    let mut model = Browser::default();
    model.workspace(fixture::workspace());
    model.catalog_ready();
    let queued = request(model.select(
        &fixture::workspace(),
        fixture::volume(1),
        "Tập thử".into(),
        false,
    ));
    model.accept(&queued, Reply::Outline(Ok(fixture::outline())));
    model.set_image_catalog(catalog());
    model
}

fn press(model: &mut Browser, code: KeyCode, area: Rect) -> Option<Effect> {
    model.key(KeyEvent::new(code, KeyModifiers::NONE), area)
}

fn assert_place(actual: &Place, expected: &Place) {
    assert_eq!(actual.mode, expected.mode);
    assert_eq!(actual.cursor, expected.cursor);
    assert_eq!(actual.scroll, expected.scroll);
    assert_eq!(actual.tree_scroll, expected.tree_scroll);
    assert_eq!(actual.page, expected.page);
    assert_eq!(actual.anchor, expected.anchor);
    assert_eq!(actual.issue_page, expected.issue_page);
    assert_eq!(actual.tree, expected.tree);
    assert_eq!(actual.tree_focus, expected.tree_focus);
    assert_eq!(actual.cover_focus, expected.cover_focus);
    assert_eq!(actual.more_entry, expected.more_entry);
    assert_eq!(actual.source, expected.source);
    assert_eq!(actual.image_use, expected.image_use);
}

#[test]
fn catalog_rows_keep_t19_order_source_key_mapping_outside_spine_and_error_rows() {
    let mut model = ready();
    model.action(Action::Images(None));
    let rows = content::rows(&model, 78, Mode::Images(None));
    assert_eq!(rows.len(), 4);
    assert!(rows[0].text.starts_with("Images/B/same.png"));
    assert!(rows[1].text.starts_with("Images/shared.png"));
    assert!(rows[2].text.starts_with("Images/A/same.png"));
    assert!(rows[3].text.contains("manifest không hợp lệ"));
    for (index, row) in rows.iter().enumerate() {
        assert!(
            matches!(row.action,Some(Action::CatalogImage(CatalogImageKey(key))) if key==index)
        );
    }
    model.action(Action::CatalogImage(CatalogImageKey(0)));
    assert_eq!(model.image_selection().unwrap().image, BookImageId(2));
    let depth = model.back.len();
    let ctx = model.context().cloned();
    for _ in 0..9 {
        press(&mut model, KeyCode::Left, Rect::new(0, 0, 80, 24));
    }
    assert_eq!(model.viewer_frame().unwrap().index, 0);
    for _ in 0..9 {
        press(&mut model, KeyCode::Right, Rect::new(0, 0, 80, 24));
    }
    assert_eq!(model.viewer_frame().unwrap().index, 3);
    assert!(model.image_selection().is_none());
    assert_eq!(model.back.len(), depth);
    assert_eq!(model.context(), ctx.as_ref());
    press(&mut model, KeyCode::Left, Rect::new(0, 0, 80, 24));
    assert_eq!(model.image_selection().unwrap().image, BookImageId(1));
    press(&mut model, KeyCode::Esc, Rect::new(0, 0, 80, 24));
    assert_eq!(model.place.mode, Mode::Images(None));
}

#[test]
fn zero_images_is_a_real_empty_catalog_with_count_and_back() {
    let mut model = ready();
    model.set_image_catalog(Arc::new(ImageCatalog {
        context: fixture::context(),
        cover: None,
        entries: vec![],
    }));
    let before = model.place.clone();
    model.action(Action::Images(None));
    let rows = content::rows(&model, 78, Mode::Images(None));
    assert_eq!(rows.len(), 1);
    assert!(rows[0].text.contains("không có ảnh (0)"));
    let area = Rect::new(0, 0, 80, 24);
    let mut buffer = Buffer::empty(area);
    model
        .frame(area)
        .render(&mut buffer, area, &crate::state::AppState::new());
    let text: String = buffer.content.iter().map(|cell| cell.symbol()).collect();
    assert!(text.contains("Ảnh toàn tập (0)"));
    press(&mut model, KeyCode::Esc, area);
    assert_place(&model.place, &before);
}

#[test]
fn each_repeated_occurrence_returns_all_origin_fields_after_other_image_help_and_resize() {
    for usage in [BookImageUseId(0), BookImageUseId(1)] {
        let mut model = ready();
        let entry = BookEntryId(usage.0);
        let queued = request(model.action(Action::Read(entry, 0)));
        model.accept(&queued, Reply::Content(Ok(fixture::page(entry.0, 0))));
        model.frame(Rect::new(0, 0, 120, 30));
        model.place.cursor = 4;
        model.place.scroll = 2;
        model.place.tree_scroll = 1;
        model.place.anchor = 4;
        model.place.issue_page = 100;
        model.place.source = Some(fixture::source(entry.0, 4, 5));
        model.place.image_use = Some(usage);
        let before = model.place.clone();
        let ctx = model.context().cloned();
        let depth = model.back.len();
        model.action(Action::ImageUse(usage));
        assert_eq!(model.image_selection().unwrap().occurrence, Some(usage));
        model.action(Action::NextImage);
        let frame = model.frame(Rect::new(0, 0, 80, 24));
        let mut state = crate::state::AppState::new();
        state.open_help();
        let mut buffer = Buffer::empty(Rect::new(0, 0, 80, 24));
        frame.render(&mut buffer, Rect::new(0, 0, 80, 24), &state);
        assert!(
            buffer
                .content
                .iter()
                .map(|cell| cell.symbol())
                .collect::<String>()
                .contains("Trợ giúp ảnh")
        );
        assert_eq!(model.back.len(), depth + 1);
        state.close_help();
        press(&mut model, KeyCode::Esc, Rect::new(0, 0, 80, 24));
        assert_place(&model.place, &before);
        assert_eq!(model.context(), ctx.as_ref());
        assert_eq!(model.back.len(), depth);
    }
}

#[test]
fn cover_keyboard_and_mouse_open_same_source_and_return_to_cover_control() {
    for area in [Rect::new(0, 0, 80, 24), Rect::new(0, 0, 120, 30)] {
        let mut model = ready();
        press(&mut model, KeyCode::Tab, area);
        assert!(model.place.cover_focus);
        let before = model.place.clone();
        press(&mut model, KeyCode::Enter, area);
        assert_eq!(model.image_selection().unwrap().image, BookImageId(2));
        press(&mut model, KeyCode::Right, area);
        press(&mut model, KeyCode::Esc, area);
        assert_place(&model.place, &before);
        let vp = cover_viewport(area, true, Mode::Tree).unwrap();
        let action = model.frame(area).hit(area, vp.x(), vp.y()).unwrap();
        assert!(matches!(action, Action::Cover));
        model.action(action);
        assert_eq!(model.image_selection().unwrap().image, BookImageId(2));
        model.action(Action::Back);
        assert_place(&model.place, &before);
    }
}

#[test]
fn viewer_preserves_t18_as_separate_actions_and_no_edit_shortcut_escapes() {
    let area = Rect::new(0, 0, 80, 24);
    let mut model = ready();
    model.action(Action::ImageUse(BookImageUseId(1)));
    let before = model.place.clone();
    for key in ['p', 'b', 'n', 'm', 'd', 'k', 'i', 'r', 'a', 'v'] {
        assert!(matches!(
            press(&mut model, KeyCode::Char(key), area),
            Some(Effect::None)
        ));
        assert_place(&model.place, &before);
    }
    for (key, expected) in [('o', ImageAction::Reveal), ('s', ImageAction::SaveCopy)] {
        let Some(Effect::Image(selection, action)) = press(&mut model, KeyCode::Char(key), area)
        else {
            panic!("separate T18 action")
        };
        assert_eq!(action, expected);
        assert_eq!(selection.image, BookImageId(0));
        assert_eq!(selection.occurrence, Some(BookImageUseId(1)));
        assert_place(&model.place, &before);
    }
}

#[test]
fn mismatched_catalog_cannot_replace_the_current_version_or_source_mapping() {
    let mut model = ready();
    let before = model.image_catalog.clone().unwrap();
    let mut stale = (*catalog()).clone();
    stale.context.version.mapping_version = [99; 32];
    model.set_image_catalog(Arc::new(stale));
    assert!(Arc::ptr_eq(model.image_catalog.as_ref().unwrap(), &before));
    let mut invalid = (*catalog()).clone();
    invalid.entries[0].key = CatalogImageKey(20);
    model.set_image_catalog(Arc::new(invalid));
    assert!(Arc::ptr_eq(model.image_catalog.as_ref().unwrap(), &before));
    model.select(
        &fixture::workspace(),
        fixture::volume(2),
        "Tập 2".into(),
        false,
    );
    model.set_image_catalog(before);
    assert!(model.image_catalog.is_none());
    assert!(model.viewer_frame().is_none());
}

#[test]
fn long_scrolled_read_page_restores_selected_repeat_locator_after_browsing_another_resource() {
    let area = Rect::new(0, 0, 120, 30);
    for chosen in [BookImageUseId(0), BookImageUseId(1)] {
        let mut model = ready();
        let mut outline = (*fixture::outline()).clone();
        outline.entries[0].unit_count = 2000;
        outline.entries[0].image_uses = vec![BookImageUseId(0), BookImageUseId(1)].into();
        outline.occurrences[1].entry = Some(BookEntryId(0));
        model.outline = Some(Arc::new(outline));
        let queued = request(model.action(Action::Read(BookEntryId(0), 1000)));
        let mut items = Vec::new();
        for index in 0..80 {
            let mut source = fixture::source(0, index * 4, index * 4 + 4);
            source.block = Some(
                nt_application::volume_import::source_range::SourceBlockId::from_bytes(
                    [index as u8; 32],
                ),
            );
            items.push(BookReadItem {
                source: source.clone(),
                content: BookReadContent::Text {
                    text: format!("段{index:03}"),
                    heading: false,
                },
                paragraph_end: true,
            });
            if let Some(occurrence) = match index {
                37 => Some(BookImageUseId(0)),
                70 => Some(BookImageUseId(1)),
                _ => None,
            } {
                source.start = Some(index * 4 + 4);
                source.end = Some(index * 4 + 5);
                items.push(BookReadItem {
                    source,
                    content: BookReadContent::Image { occurrence },
                    paragraph_end: true,
                });
            }
        }
        model.accept(
            &queued,
            Reply::Content(Ok(BookReadPage {
                context: fixture::context(),
                entry: BookEntryId(0),
                start: 1000,
                next: Some(1512),
                items,
            })),
        );
        model.frame(area);
        let rows = content::rows(&model, model.width, Mode::Read(BookEntryId(0)));
        let at = rows
            .iter()
            .position(|row| matches!(row.action,Some(Action::ImageUse(id)) if id==chosen))
            .unwrap();
        model.action(Action::Select(at));
        model.place.scroll = at - 4;
        model.frame(area);
        assert!(
            model.place.scroll > 50,
            "actual origin is beyond many screenfuls"
        );
        let source = model.selected_source();
        assert!(source.is_some());
        let before = model.place.clone();
        let context = model.context().cloned();
        press(&mut model, KeyCode::Enter, area);
        assert_eq!(model.image_selection().unwrap().occurrence, Some(chosen));
        press(&mut model, KeyCode::Right, area);
        assert_ne!(model.image_selection().unwrap().image, BookImageId(0));
        model.frame(Rect::new(0, 0, 80, 24));
        press(&mut model, KeyCode::Esc, Rect::new(0, 0, 80, 24));
        assert_place(&model.place, &before);
        assert_eq!(model.context(), context.as_ref());
        model.frame(Rect::new(0, 0, 80, 24));
        assert_eq!(
            model.selected_source(),
            source,
            "reflow returns to exact source locator"
        );
        assert!(
            matches!(content::rows(&model,model.width,model.place.mode)[model.place.cursor].action,Some(Action::ImageUse(id)) if id==chosen)
        );
    }
}

#[test]
fn cover_is_the_only_highlighted_control_after_escape_and_loses_highlight_outside_workspace() {
    use ratatui::style::Modifier;
    for area in [Rect::new(0, 0, 80, 24), Rect::new(0, 0, 120, 30)] {
        let mut model = ready();
        press(&mut model, KeyCode::Char('c'), area);
        let before = model.place.clone();
        press(&mut model, KeyCode::Enter, area);
        press(&mut model, KeyCode::Right, area);
        press(&mut model, KeyCode::Esc, area);
        assert_place(&model.place, &before);
        let vp = cover_viewport(area, true, model.effective_mode(area.width)).unwrap();
        let metadata_x = vp.x() + vp.width() + 1;
        let mut state = crate::state::AppState::new();
        state.set_workspace_controls(true);
        state.focus_workspace();
        let mut buffer = Buffer::empty(area);
        model.frame(area).render(&mut buffer, area, &state);
        let highlighted: Vec<_> = buffer
            .content
            .iter()
            .enumerate()
            .filter(|(_, cell)| cell.modifier.contains(Modifier::REVERSED))
            .map(|(index, _)| (index as u16 % area.width, index as u16 / area.width))
            .collect();
        assert!(!highlighted.is_empty(), "cover focus is visible");
        assert!(
            highlighted
                .iter()
                .all(|(x, y)| *x >= metadata_x && *y >= vp.y() && *y < vp.y() + vp.height()),
            "no inactive detail/chapter row claims Enter focus"
        );
        state.cycle_focus(true);
        let mut buffer = Buffer::empty(area);
        model.frame(area).render(&mut buffer, area, &state);
        assert!(
            !buffer
                .content
                .iter()
                .any(|cell| cell.modifier.contains(Modifier::REVERSED)),
            "cover focus must disappear when Navigation owns input"
        );
    }
}
