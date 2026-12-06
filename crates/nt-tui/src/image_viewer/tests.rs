use super::*;
use ratatui::layout::Rect;

#[test]
fn large_viewport_stays_inside_the_frame_at_both_required_sizes() {
    for area in [Rect::new(0, 0, 80, 24), Rect::new(3, 2, 120, 32)] {
        let vp = viewport(area).unwrap();
        assert_eq!(vp.x(), area.x + 1);
        assert_eq!(vp.y(), area.y + 7);
        assert!(vp.x() + vp.width() < area.right());
        assert!(vp.y() + vp.height() < area.bottom() - 3);
        assert!(vp.width() > 20 && vp.height() > 8);
    }
    assert!(viewport(Rect::new(0, 0, 79, 24)).is_none());
    assert!(viewport(Rect::new(0, 0, 80, 23)).is_none());
}

#[test]
fn cp14_p3_left_image_list_scrolls_to_keep_selected_item_visible_and_clickable() {
    use crate::book_browser::Action;
    use crate::theme::{SymbolMode, SymbolSet, ThemeId, ThemeTokens};
    use ratatui::buffer::Buffer;

    let entries: Vec<(CatalogImageKey, String, bool)> = (0..25)
        .map(|i| (CatalogImageKey(i), format!("scene_{i:02}.png"), false))
        .collect();
    let frame = ViewerFrame {
        index: 20,
        total: 25,
        resource: ImageResource {
            key: CatalogImageKey(20),
            image: Some(BookImageId(20)),
            name: "scene_20.png".into(),
            canonical_path: Some("images/scene_20.png".into()),
            occurrences: vec![],
            media_type: Some("image/png".into()),
            byte_len: Some(64),
            object_sha256: None,
            unavailable: None,
        },
        entries,
        occurrence: None,
        status: "Sẵn sàng".into(),
        notice: String::new(),
        title: "Tap 01".into(),
    };

    let main_area = Rect::new(0, 3, 80, 19);
    let mut buf = Buffer::empty(Rect::new(0, 0, 80, 24));
    frame.render_in_shell(
        &mut buf,
        main_area,
        ThemeTokens::for_theme(ThemeId::StarlightLibrary),
        SymbolSet::for_mode(SymbolMode::Unicode),
        false,
    );
    let mut active_row = None;
    for y in main_area.y..main_area.bottom() {
        let mut line = String::new();
        for x in 0..25 {
            line.push_str(buf[(x, y)].symbol());
        }
        if line.contains("scene_20.png") {
            active_row = Some(y);
            break;
        }
    }
    let y = active_row.expect("selected scene_20.png must scroll into view at 80x24");
    assert!(
        matches!(
            frame.hit_in_shell(main_area, SymbolMode::Unicode, 2, y),
            Some(Action::CatalogImage(CatalogImageKey(20)))
        ),
        "clicking visible scrolled row must resolve to CatalogImage(20)"
    );
}
