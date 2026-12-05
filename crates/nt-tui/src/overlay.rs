use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier};

const MAX_OVERLAYS: usize = 8;
const BACKDROP_MIX: f32 = 0.82;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[allow(dead_code)] // The generic stack reserves palette and modal layers for CP14 overlays.
pub(crate) enum OverlayKind {
    Help,
    Modal,
    CommandPalette,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct OverlayStack {
    items: [Option<OverlayKind>; MAX_OVERLAYS],
    len: u8,
}

impl OverlayStack {
    pub(crate) const fn new() -> Self {
        Self {
            items: [None; MAX_OVERLAYS],
            len: 0,
        }
    }

    pub(crate) fn push(&mut self, kind: OverlayKind) -> bool {
        let index = usize::from(self.len);
        if index == MAX_OVERLAYS {
            return false;
        }
        self.items[index] = Some(kind);
        self.len += 1;
        true
    }

    pub(crate) fn pop(&mut self) -> Option<OverlayKind> {
        if self.len == 0 {
            return None;
        }
        self.len -= 1;
        let index = usize::from(self.len);
        self.items[index].take()
    }

    pub(crate) const fn top(self) -> Option<OverlayKind> {
        if self.len == 0 {
            None
        } else {
            self.items[self.len as usize - 1]
        }
    }

    pub(crate) const fn contains(self, kind: OverlayKind) -> bool {
        let mut index = 0;
        while index < self.len as usize {
            if matches!(self.items[index], Some(value) if value as u8 == kind as u8) {
                return true;
            }
            index += 1;
        }
        false
    }

    #[cfg(test)]
    pub(crate) const fn is_empty(self) -> bool {
        self.len == 0
    }
}

impl Default for OverlayStack {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct FocusScope {
    focused: usize,
    controls: usize,
}

impl FocusScope {
    pub(crate) const fn new(controls: usize) -> Self {
        Self {
            focused: 0,
            controls,
        }
    }

    pub(crate) const fn focused(self) -> usize {
        self.focused
    }
    pub(crate) const fn controls(self) -> usize {
        self.controls
    }

    pub(crate) fn set_controls(&mut self, controls: usize) {
        self.controls = controls;
        if controls == 0 {
            self.focused = 0;
        } else {
            self.focused %= controls;
        }
    }

    pub(crate) fn cycle(&mut self, reverse: bool) {
        if self.controls == 0 {
            return;
        }
        self.focused = if reverse {
            (self.focused + self.controls - 1) % self.controls
        } else {
            (self.focused + 1) % self.controls
        };
    }

    #[cfg(test)]
    pub(crate) const fn contains(self, rect: Rect, x: u16, y: u16) -> bool {
        x >= rect.x && x < rect.right() && y >= rect.y && y < rect.bottom()
    }

    /// A topmost overlay owns all mouse events, including clicks outside its rect.
    pub(crate) const fn absorbs_mouse(self, _rect: Rect, _x: u16, _y: u16) -> bool {
        true
    }
}

pub(crate) fn dim_backdrop(buf: &mut Buffer, area: Rect, backdrop: Color, no_color: bool) {
    let bounds = buf.area;
    let x0 = area.x.max(bounds.x);
    let y0 = area.y.max(bounds.y);
    let x1 = area.right().min(bounds.right());
    let y1 = area.bottom().min(bounds.bottom());
    for y in y0..y1 {
        for x in x0..x1 {
            let Some(cell) = buf.cell_mut((x, y)) else {
                continue;
            };
            let mut style = cell.style();
            if no_color {
                style = style.add_modifier(Modifier::DIM);
            } else {
                let mut changed = false;
                if let Some(color) = style.fg
                    && let Some(mixed) = mix_color(color, backdrop)
                {
                    style.fg = Some(mixed);
                    changed = true;
                }
                if let Some(color) = style.bg
                    && let Some(mixed) = mix_color(color, backdrop)
                {
                    style.bg = Some(mixed);
                    changed = true;
                }
                if !changed {
                    style = style.add_modifier(Modifier::DIM);
                }
            }
            cell.set_style(style);
        }
    }
}

fn mix_color(from: Color, to: Color) -> Option<Color> {
    let (Color::Rgb(fr, fg, fb), Color::Rgb(tr, tg, tb)) = (from, to) else {
        return None;
    };
    Some(Color::Rgb(
        mix_channel(fr, tr),
        mix_channel(fg, tg),
        mix_channel(fb, tb),
    ))
}

fn mix_channel(from: u8, to: u8) -> u8 {
    (f32::from(from) * (1.0 - BACKDROP_MIX) + f32::from(to) * BACKDROP_MIX).round() as u8
}

#[cfg(test)]
mod tests {
    use super::{FocusScope, OverlayKind, OverlayStack, dim_backdrop};
    use ratatui::buffer::Buffer;
    use ratatui::layout::Rect;
    use ratatui::style::{Color, Modifier, Style};

    #[test]
    fn tc23_overlay_stack_preserves_order_and_pops_only_the_top_layer() {
        let mut stack = OverlayStack::new();
        assert!(stack.push(OverlayKind::Help));
        assert!(stack.push(OverlayKind::Modal));
        assert_eq!(stack.top(), Some(OverlayKind::Modal));
        assert_eq!(stack.pop(), Some(OverlayKind::Modal));
        assert_eq!(stack.top(), Some(OverlayKind::Help));
        assert_eq!(stack.pop(), Some(OverlayKind::Help));
        assert!(stack.is_empty());
    }

    #[test]
    fn tc23_rgb_backdrop_blends_buffer_cells_toward_the_theme_color() {
        let area = Rect::new(0, 0, 1, 1);
        let mut buffer = Buffer::empty(area);
        buffer[(0, 0)].set_style(
            Style::default()
                .fg(Color::Rgb(255, 255, 255))
                .bg(Color::Rgb(100, 100, 100)),
        );
        dim_backdrop(&mut buffer, area, Color::Rgb(0, 0, 0), false);
        assert_eq!(buffer[(0, 0)].fg, Color::Rgb(46, 46, 46));
        assert_eq!(buffer[(0, 0)].bg, Color::Rgb(18, 18, 18));
        assert!(!buffer[(0, 0)].modifier.contains(Modifier::DIM));
    }

    #[test]
    fn tc23_no_color_backdrop_uses_dim_modifier_without_rgb_output() {
        let area = Rect::new(0, 0, 1, 1);
        let mut buffer = Buffer::empty(area);
        buffer[(0, 0)].set_style(Style::default().fg(Color::Reset));
        dim_backdrop(&mut buffer, area, Color::Rgb(0, 0, 0), true);
        assert_eq!(buffer[(0, 0)].fg, Color::Reset);
        assert!(buffer[(0, 0)].modifier.contains(Modifier::DIM));
    }

    #[test]
    fn tc23_focus_scope_cycles_and_absorbs_clicks_outside_the_modal() {
        let rect = Rect::new(5, 5, 10, 4);
        let mut focus = FocusScope::new(3);
        focus.cycle(false);
        assert_eq!(focus.focused(), 1);
        focus.cycle(true);
        assert_eq!(focus.focused(), 0);
        assert!(focus.contains(rect, 5, 5));
        assert!(!focus.contains(rect, 4, 5));
        assert!(focus.absorbs_mouse(rect, 4, 5));
    }
}
