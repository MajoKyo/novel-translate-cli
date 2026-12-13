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
        image_size: crate::theme::ImageSizePreset::Medium,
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

#[test]
fn image_viewer_presets_scale_centered_stage_and_render_clickable_size_indicator() {
    use crate::book_browser::Action;
    use crate::theme::{ImageSizePreset, SymbolMode, SymbolSet, ThemeId, ThemeTokens};
    use ratatui::buffer::Buffer;

    let main_area = Rect::new(4, 3, 116, 35);
    let vp_small = shell_viewport_with(main_area, ImageSizePreset::Small).expect("small");
    let vp_medium = shell_viewport_with(main_area, ImageSizePreset::Medium).expect("medium");
    let vp_large = shell_viewport_with(main_area, ImageSizePreset::Large).expect("large");
    assert!(vp_small.width() < vp_medium.width() && vp_medium.width() < vp_large.width());
    assert!(vp_small.height() < vp_medium.height() && vp_medium.height() < vp_large.height());
    assert!(vp_small.x() > vp_medium.x() && vp_medium.x() > vp_large.x());

    let frame = ViewerFrame {
        index: 0,
        total: 1,
        resource: ImageResource {
            key: CatalogImageKey(0),
            image: Some(BookImageId(0)),
            name: "cover.png".into(),
            canonical_path: Some("images/cover.png".into()),
            occurrences: vec![],
            media_type: Some("image/png".into()),
            byte_len: Some(64),
            object_sha256: None,
            unavailable: None,
        },
        entries: vec![(CatalogImageKey(0), "cover.png".into(), false)],
        occurrence: None,
        status: "Sẵn sàng".into(),
        notice: String::new(),
        title: "Tap 01".into(),
        image_size: ImageSizePreset::Medium,
    };
    let mut buf = Buffer::empty(Rect::new(0, 0, 120, 40));
    frame.render_in_shell(
        &mut buf,
        main_area,
        ThemeTokens::for_theme(ThemeId::StarlightLibrary),
        SymbolSet::for_mode(SymbolMode::Unicode),
        false,
    );
    let mut size_pos = None;
    for y in main_area.y..main_area.bottom() {
        let line: String = (0..120).map(|x| buf[(x, y)].symbol()).collect();
        if let Some(byte) = line.find("Cỡ: Vừa") {
            let col = line[..byte].chars().count() as u16;
            size_pos = Some((col, y));
            break;
        }
    }
    let (sx, sy) = size_pos.expect("`Cỡ: Vừa` must appear in 120x40 Image Viewer action bar");
    assert!(
        matches!(
            frame.hit_in_shell(main_area, SymbolMode::Unicode, sx + 1, sy),
            Some(Action::CycleImageSize)
        ),
        "clicking `Cỡ: Vừa` must emit Action::CycleImageSize"
    );
}

#[test]
fn tui_aud_04_80x24_viewer_separates_meta_pager_details_actions_and_notice() {
    use crate::theme::{ImageSizePreset, SymbolMode, SymbolSet, ThemeId, ThemeTokens};
    use ratatui::buffer::Buffer;

    let frame = ViewerFrame {
        index: 1,
        total: 8,
        resource: ImageResource {
            key: CatalogImageKey(1),
            image: Some(BookImageId(1)),
            name: "scene_02.png".into(),
            canonical_path: Some("images/scene_02.png".into()),
            occurrences: vec![],
            media_type: Some("image/png".into()),
            byte_len: Some(1024),
            object_sha256: None,
            unavailable: None,
        },
        entries: (0..8)
            .map(|i| (CatalogImageKey(i), format!("scene_{i:02}.png"), false))
            .collect(),
        occurrence: None,
        status: "Terminal chưa hỗ trợ Sixel".into(),
        notice: "Lưu ý kiểm tra ảnh gốc".into(),
        title: "Tap 01".into(),
        image_size: ImageSizePreset::Medium,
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
    let rows: Vec<String> = (main_area.y..main_area.bottom())
        .map(|y| (0..80).map(|x| buf[(x, y)].symbol()).collect())
        .collect();
    let find_row = |needle: &str| rows.iter().position(|r| r.contains(needle));
    let meta_y = find_row("images/scene_02.png").expect("meta row");
    let pager_y = find_row("2/8").expect("pager row");
    let details_y = find_row("Chi tiết").expect("details row");
    let action_y = find_row("O Mở").expect("actions row");
    let notice_y = find_row("Lưu ý kiểm tra ảnh gốc").expect("notice row");
    assert!(
        meta_y < pager_y,
        "meta({meta_y}) must sit above pager({pager_y})"
    );
    assert!(
        pager_y < details_y,
        "pager({pager_y}) must sit above details({details_y})"
    );
    assert!(
        details_y < action_y,
        "details({details_y}) must sit above actions({action_y})"
    );
    assert!(
        action_y < notice_y,
        "actions({action_y}) must sit above notice({notice_y})"
    );
}
