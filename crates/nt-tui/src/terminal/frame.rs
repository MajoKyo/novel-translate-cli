use crossterm::Command;
use crossterm::cursor::{Hide, MoveTo, Show};
use crossterm::style::{
    Attribute, Colored, ContentStyle, Print, SetAttribute, SetAttributes, SetBackgroundColor,
    SetForegroundColor, SetUnderlineColor,
};
use crossterm::terminal::{Clear, ClearType};
use ratatui::backend::IntoCrossterm;
use ratatui::buffer::{Buffer, CellWidth};
use std::io::{self, Write};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct SixelOverlayMeta {
    pub(crate) x: u16,
    pub(crate) y: u16,
    pub(crate) width: u16,
    pub(crate) height: u16,
    pub(crate) draw_x: u16,
    pub(crate) draw_y: u16,
    pub(crate) serial: u64,
    pub(crate) source_sha256: [u8; 32],
    pub(crate) source_len: usize,
    pub(crate) cell_width: u16,
    pub(crate) cell_height: u16,
    pub(crate) protocol: crate::cover_images::ImageProtocol,
}

#[derive(Clone, Copy)]
pub(crate) struct SixelOverlay<'a> {
    pub(crate) meta: SixelOverlayMeta,
    pub(crate) payload: &'a [u8],
}

#[derive(Default)]
pub(super) struct FrameRenderer {
    previous: Option<Buffer>,
    previous_cursor: Option<Option<(u16, u16)>>,
    active_sixel: Option<SixelOverlayMeta>,
    pending_sixel_clear: Option<SixelOverlayMeta>,
    abort_partial_sixel: bool,
}

impl FrameRenderer {
    pub(super) fn invalidate(&mut self) {
        self.pending_sixel_clear =
            union_sixel_region(self.active_sixel.take(), self.pending_sixel_clear);
        self.previous = None;
        self.previous_cursor = None;
        self.abort_partial_sixel = false;
    }

    pub(super) fn clear_sixel<W: Write>(&mut self, writer: &mut W) -> io::Result<()> {
        let Some(prev) = self.active_sixel else {
            return Ok(());
        };
        let mut output = String::new();
        if self.abort_partial_sixel {
            match prev.protocol {
                crate::cover_images::ImageProtocol::Sixel => output.push('\x18'),
                crate::cover_images::ImageProtocol::Kitty => output.push_str("\x1b\\"),
            }
        }
        clear_sixel_rect(&mut output, prev, None)?;
        self.previous = None;
        self.previous_cursor = None;
        writer.write_all(output.as_bytes())?;
        writer.flush()?;
        self.active_sixel = None;
        self.abort_partial_sixel = false;
        Ok(())
    }

    pub(super) fn draw<W: Write>(&mut self, writer: &mut W, next: &Buffer) -> io::Result<()> {
        self.draw_with_cursor_and_sixel(writer, next, None, None)
    }

    pub(super) fn draw_with_cursor<W: Write>(
        &mut self,
        writer: &mut W,
        next: &Buffer,
        caret: Option<(u16, u16)>,
    ) -> io::Result<()> {
        self.draw_with_cursor_and_sixel(writer, next, caret, None)
    }

    pub(super) fn draw_with_cursor_and_sixel<W: Write>(
        &mut self,
        writer: &mut W,
        next: &Buffer,
        caret: Option<(u16, u16)>,
        sixel: Option<SixelOverlay<'_>>,
    ) -> io::Result<()> {
        let caret = caret.filter(|(x, y)| {
            *x >= next.area.x
                && *x < next.area.right()
                && *y >= next.area.y
                && *y < next.area.bottom()
        });
        let previous_cursor = self.previous_cursor.take();
        // Only a completely flushed frame may become the next comparison basis.
        let previous = self.previous.take();
        let previous_sixel = union_sixel_region(self.active_sixel, self.pending_sixel_clear.take());
        let empty;
        let prior = match previous.as_ref().filter(|old| old.area == next.area) {
            Some(prior) => prior,
            None => {
                empty = Buffer::empty(next.area);
                &empty
            }
        };
        let full_frame = previous.as_ref().is_none_or(|old| old.area != next.area);
        let mut changes = prior.diff(next);
        let sixel_unchanged = match (previous_sixel, sixel) {
            (None, None) => true,
            (Some(prev), Some(curr)) => prev == curr.meta,
            _ => false,
        };
        let diff_hits_prev_sixel = previous_sixel.is_some_and(|prev| {
            changes.iter().any(|&(cx, cy, _)| {
                cx >= prev.x
                    && cx < prev.x.saturating_add(prev.width)
                    && cy >= prev.y
                    && cy < prev.y.saturating_add(prev.height)
            })
        });
        if !full_frame && changes.is_empty() && previous_cursor == Some(caret) && sixel_unchanged {
            self.previous = Some(next.clone());
            self.previous_cursor = Some(caret);
            self.active_sixel = sixel.map(|s| s.meta);
            return Ok(());
        }

        let clear_prev_sixel =
            previous_sixel.filter(|_| !sixel_unchanged || full_frame || diff_hits_prev_sixel);
        let emit_next_sixel =
            sixel.filter(|_| !sixel_unchanged || full_frame || clear_prev_sixel.is_some());
        // Clearing graphics resets even unchanged styled spaces. Repaint whole
        // affected rows so wide glyphs straddling the boundary stay intact.
        if !full_frame && let Some(prev) = clear_prev_sixel {
            let rows =
                prev.y.max(next.area.y)..prev.y.saturating_add(prev.height).min(next.area.bottom());
            changes.retain(|(_, y, _)| !rows.contains(y));
            for y in rows {
                for x in next.area.x..next.area.right() {
                    let cell = &next[(x, y)];
                    if cell.diff_option != ratatui::buffer::CellDiffOption::Skip {
                        changes.push((x, y, cell));
                    }
                }
            }
        }

        let mut output = String::new();
        if self.abort_partial_sixel {
            match previous_sixel.map(|p| p.protocol) {
                Some(crate::cover_images::ImageProtocol::Kitty) => {
                    // Terminate an interrupted Kitty APC and delete its image placement.
                    output.push_str("\x1b\\\x1b_Ga=d,d=i,i=1,q=2\x1b\\");
                }
                _ => {
                    // CAN terminates an interrupted Sixel DCS before repaint commands.
                    output.push('\x18');
                }
            }
        }
        if let Some(prev) = clear_prev_sixel {
            clear_sixel_rect(&mut output, prev, Some(next.area))?;
        }
        if full_frame {
            encode(&mut output, Clear(ClearType::All))?;
        }
        let mut cursor = None;
        let mut last_style = None;
        for (x, y, cell) in changes {
            // A trailing clear emitted for VS16 must not erase the new wide
            // glyph already covering that column (P02-T14-F01).
            if cursor.is_some_and(|(end, row)| row == y && x < end) {
                continue;
            }
            if cursor != Some((x, y)) {
                encode(&mut output, MoveTo(x, y))?;
            }
            let mut style: ContentStyle = cell.style().into_crossterm();
            if Colored::ansi_color_disabled_memoized() {
                // Empty color parameters reset attributes too. Omit colors so
                // selected rows retain their non-color emphasis.
                style.foreground_color = None;
                style.background_color = None;
                style.underline_color = None;
            }
            if last_style != Some(style) {
                encode(&mut output, SetAttribute(Attribute::Reset))?;
                encode_style(&mut output, style)?;
                last_style = Some(style);
            }
            encode(&mut output, Print(cell.symbol()))?;
            cursor = Some((x.saturating_add(cell.symbol().cell_width().max(1)), y));
        }
        encode(&mut output, SetAttribute(Attribute::Reset))?;
        let mut trailer = String::new();
        match caret {
            Some((x, y)) => {
                encode(&mut trailer, MoveTo(x, y))?;
                encode(&mut trailer, Show)?;
            }
            None => {
                encode(&mut trailer, MoveTo(next.area.x, next.area.y))?;
                encode(&mut trailer, Hide)?;
            }
        }
        let write_result = if let Some(ov) = emit_next_sixel {
            (|| {
                writer.write_all(output.as_bytes())?;
                let mut position = String::new();
                encode(&mut position, MoveTo(ov.meta.draw_x, ov.meta.draw_y))?;
                writer.write_all(position.as_bytes())?;
                writer.write_all(ov.payload)?;
                writer.write_all(trailer.as_bytes())?;
                writer.flush()
            })()
        } else {
            output.push_str(&trailer);
            writer
                .write_all(output.as_bytes())
                .and_then(|()| writer.flush())
        };
        if let Err(error) = write_result {
            // A failed write or flush leaves terminal contents uncertain. Force
            // a full redraw and clear every region that could still contain a
            // Sixel image before the next frame is emitted.
            self.previous = None;
            self.previous_cursor = None;
            self.abort_partial_sixel |= emit_next_sixel.is_some();
            self.active_sixel =
                union_sixel_region(previous_sixel, emit_next_sixel.map(|overlay| overlay.meta));
            return Err(error);
        }
        self.previous = Some(next.clone());
        self.previous_cursor = Some(caret);
        self.active_sixel = sixel.map(|s| s.meta);
        self.abort_partial_sixel = false;
        Ok(())
    }
}

fn union_sixel_region(
    first: Option<SixelOverlayMeta>,
    second: Option<SixelOverlayMeta>,
) -> Option<SixelOverlayMeta> {
    let (Some(first), Some(second)) = (first, second) else {
        return first.or(second);
    };
    let x = first.x.min(second.x);
    let y = first.y.min(second.y);
    let right = first
        .x
        .saturating_add(first.width)
        .max(second.x.saturating_add(second.width));
    let bottom = first
        .y
        .saturating_add(first.height)
        .max(second.y.saturating_add(second.height));
    Some(SixelOverlayMeta {
        x,
        y,
        width: right.saturating_sub(x),
        height: bottom.saturating_sub(y),
        ..first
    })
}

fn clear_sixel_rect(
    output: &mut String,
    rect: SixelOverlayMeta,
    bounds: Option<ratatui::layout::Rect>,
) -> io::Result<()> {
    if rect.protocol == crate::cover_images::ImageProtocol::Kitty {
        output.push_str("\x1b_Ga=d,d=i,i=1,q=2\x1b\\");
    }
    let max_x = bounds.map_or(u16::MAX, |b| b.right());
    let max_y = bounds.map_or(u16::MAX, |b| b.bottom());
    let cols = rect.width.min(max_x.saturating_sub(rect.x));
    if cols == 0 {
        return Ok(());
    }
    encode(output, SetAttribute(Attribute::Reset))?;
    let blank = " ".repeat(usize::from(cols));
    for row in rect.y..rect.y.saturating_add(rect.height).min(max_y) {
        encode(output, MoveTo(rect.x, row))?;
        output.push_str(&blank);
    }
    Ok(())
}

fn encode_style(output: &mut String, style: ContentStyle) -> io::Result<()> {
    // SetStyle itself dispatches through execute_fmt. Encode primitive commands
    // directly so both colors and attributes stay inside the output batch.
    if let Some(color) = style.background_color {
        encode(output, SetBackgroundColor(color))?;
    }
    if let Some(color) = style.foreground_color {
        encode(output, SetForegroundColor(color))?;
    }
    if let Some(color) = style.underline_color {
        encode(output, SetUnderlineColor(color))?;
    }
    encode(output, SetAttributes(style.attributes))
}

fn encode(output: &mut String, command: impl Command) -> io::Result<()> {
    // Serialize directly, avoiding Windows console side effects before the
    // single batch write, including when the caller is an offline recorder.
    command
        .write_ansi(output)
        .map_err(|_| io::Error::other("terminal command encoding failed"))
}

#[cfg(test)]
mod recovery_tests {
    use super::*;

    #[derive(Default)]
    struct FaultWriter {
        bytes: Vec<u8>,
        fail_write_at: Option<usize>,
        writes: usize,
        fail_flush: bool,
    }

    impl Write for FaultWriter {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.writes += 1;
            if self.fail_write_at == Some(self.writes) {
                return Err(io::Error::other("injected write failure"));
            }
            self.bytes.extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            if std::mem::take(&mut self.fail_flush) {
                return Err(io::Error::other("injected flush failure"));
            }
            Ok(())
        }
    }

    fn overlay<'a>(payload: &'a [u8], serial: u64) -> SixelOverlay<'a> {
        SixelOverlay {
            meta: SixelOverlayMeta {
                x: 2,
                y: 1,
                width: 3,
                height: 2,
                draw_x: 2,
                draw_y: 1,
                serial,
                source_sha256: [serial as u8; 32],
                source_len: payload.len(),
                cell_width: 3,
                cell_height: 2,
                protocol: crate::cover_images::ImageProtocol::Sixel,
            },
            payload,
        }
    }

    #[test]
    fn failed_clear_repaints_text_and_restores_cursor_on_the_next_shell_draw() {
        let area = ratatui::layout::Rect::new(0, 0, 80, 24);
        let state = super::super::AppState::default();
        let buffer = super::super::render_shell_buffer(area, &state);
        let payload = b"\x1bPqimage\x1b\\";
        let mut expected = FaultWriter::default();
        super::super::draw_shell_to(&mut expected, &mut FrameRenderer::default(), area, &state)
            .unwrap();

        for mut clear_attempt in [
            FaultWriter {
                fail_write_at: Some(1),
                ..FaultWriter::default()
            },
            FaultWriter {
                fail_flush: true,
                ..FaultWriter::default()
            },
        ] {
            let mut renderer = FrameRenderer::default();
            renderer
                .draw_with_cursor_and_sixel(
                    &mut FaultWriter::default(),
                    &buffer,
                    Some((4, 1)),
                    Some(overlay(payload, 1)),
                )
                .unwrap();

            assert!(renderer.clear_sixel(&mut clear_attempt).is_err());
            let mut recovery = FaultWriter::default();
            super::super::draw_shell_to(&mut recovery, &mut renderer, area, &state).unwrap();
            assert!(recovery.bytes.ends_with(&expected.bytes));
            let clear_len = recovery.bytes.len() - expected.bytes.len();
            assert!(
                recovery.bytes[..clear_len]
                    .windows(3)
                    .any(|window| window == b"   ")
            );
            assert_eq!(renderer.active_sixel, None);
            assert_eq!(renderer.previous_cursor, Some(None));

            recovery.bytes.clear();
            super::super::draw_shell_to(&mut recovery, &mut renderer, area, &state).unwrap();
            assert!(recovery.bytes.is_empty());
        }
    }

    #[test]
    fn failed_overlay_write_tracks_region_for_full_redraw_and_retry() {
        let mut renderer = FrameRenderer::default();
        let buffer = Buffer::empty(ratatui::layout::Rect::new(0, 0, 8, 4));
        let payload = b"\x1bPqimage\x1b\\";
        let mut failed = FaultWriter {
            fail_write_at: Some(3), // prefix, Sixel cursor, then payload
            ..FaultWriter::default()
        };
        assert!(
            renderer
                .draw_with_cursor_and_sixel(&mut failed, &buffer, None, Some(overlay(payload, 7)))
                .is_err()
        );
        assert_eq!(renderer.previous, None);
        assert_eq!(renderer.active_sixel, Some(overlay(payload, 7).meta));

        let mut retry = FaultWriter::default();
        renderer
            .draw_with_cursor_and_sixel(&mut retry, &buffer, None, Some(overlay(payload, 7)))
            .unwrap();
        assert_eq!(retry.bytes.first(), Some(&0x18));
        assert!(retry.bytes.windows(4).any(|window| window == b"\x1b[2J"));
        assert!(
            retry
                .bytes
                .windows(payload.len())
                .any(|window| window == payload)
        );
    }

    #[test]
    fn tui_aud_03_invalidate_preserves_pending_sixel_clear_until_next_draw() {
        let mut renderer = FrameRenderer::default();
        let buffer = Buffer::empty(ratatui::layout::Rect::new(0, 0, 16, 8));
        let payload = b"\x1bPq#0;2;0;0;0~-\x1b\\";
        renderer
            .draw_with_cursor_and_sixel(
                &mut FaultWriter::default(),
                &buffer,
                None,
                Some(overlay(payload, 3)),
            )
            .unwrap();
        renderer.invalidate();
        assert!(renderer.active_sixel.is_none());
        assert!(renderer.pending_sixel_clear.is_some());

        let mut writer = FaultWriter::default();
        renderer
            .draw_with_cursor_and_sixel(&mut writer, &buffer, None, None)
            .unwrap();
        assert!(renderer.pending_sixel_clear.is_none());
        // Clearing Sixel emits spaces over the old rect on the next draw:
        assert!(writer.bytes.windows(3).any(|w| w == b"   "));
    }
}

#[cfg(test)]
#[path = "frame_tests.rs"]
mod tests;
