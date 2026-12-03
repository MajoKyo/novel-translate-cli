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
