use crate::book_browser::{Browser, Effect, Mode, Reply};
use crate::cover_images::{decoder::decode_cover_source, encoder::encode_sixel_frame};
use crate::state::AppState;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;

type SixelColor = (usize, usize, usize);

struct DecodedSixel {
    width: usize,
    height: usize,
    pixels: Vec<Option<SixelColor>>,
}

struct SixelRaster {
    width: usize,
    height: usize,
    pixels: Vec<Option<SixelColor>>,
    palette: [Option<SixelColor>; 32],
    selected_color: Option<usize>,
    x: usize,
    y: usize,
}

impl SixelRaster {
    fn new(width: usize, height: usize) -> Self {
        Self {
            width,
            height,
            pixels: vec![None; width * height],
            palette: [None; 32],
            selected_color: None,
            x: 0,
            y: 0,
        }
    }

    fn draw_selected_pattern(&mut self, pattern: u8) {
        let color = self.selected_color.expect("color selected before drawing");
        let value = self.palette[color].expect("selected color is defined");
        let mask = pattern - 0x3f;
        for row in 0..6 {
            if mask & (1 << row) != 0 && self.x < self.width && self.y + row < self.height {
                self.pixels[(self.y + row) * self.width + self.x] = Some(value);
            }
        }
        self.x += 1;
    }
}

fn decode_emitted_sixel(bytes: &[u8]) -> DecodedSixel {
    let prefix = b"\x1bP0;1q\"1;1;";
    assert!(bytes.starts_with(prefix), "missing Sixel raster header");
    let mut cursor = prefix.len();
    let header_end = bytes[cursor..]
        .iter()
        .position(|byte| *byte == b'#')
        .map(|offset| cursor + offset)
        .expect("Sixel payload has a palette");
    let (width, height) = std::str::from_utf8(&bytes[cursor..header_end])
        .expect("ASCII raster dimensions")
        .split_once(';')
        .expect("width and height separator");
    let width = width.parse::<usize>().expect("raster width");
    let height = height.parse::<usize>().expect("raster height");
    cursor = header_end;
    assert!(width > 0 && height > 0, "non-empty Sixel raster");

    let mut raster = SixelRaster::new(width, height);

    while cursor < bytes.len() {
        match bytes[cursor] {
            b'#' => {
                cursor += 1;
                let color = parse_sixel_decimal(bytes, &mut cursor);
                assert!(
                    color < raster.palette.len(),
                    "palette index is within the encoder cap"
                );
                if bytes.get(cursor..cursor + 3) == Some(b";2;") {
                    cursor += 3;
                    let red = parse_sixel_decimal(bytes, &mut cursor);
                    assert_eq!(bytes.get(cursor), Some(&b';'));
                    cursor += 1;
                    let green = parse_sixel_decimal(bytes, &mut cursor);
                    assert_eq!(bytes.get(cursor), Some(&b';'));
                    cursor += 1;
                    let blue = parse_sixel_decimal(bytes, &mut cursor);
                    raster.palette[color] = Some((red, green, blue));
                    assert!(bytes.get(cursor) == Some(&b'#') || is_sixel_paint(bytes, cursor));
                } else {
                    raster.selected_color = Some(color);
                }
            }
            b'!' => {
                cursor += 1;
                let repeat = parse_sixel_decimal(bytes, &mut cursor);
                let pattern = *bytes.get(cursor).expect("repeated Sixel pattern");
                cursor += 1;
                for _ in 0..repeat {
                    raster.draw_selected_pattern(pattern);
                }
            }
            b'$' => {
                cursor += 1;
                raster.x = 0;
            }
            b'-' => {
                cursor += 1;
                raster.x = 0;
                raster.y += 6;
            }
            b'\x1b' => {
                assert_eq!(
                    &bytes[cursor..],
                    b"\x1b\\",
                    "complete Sixel string terminator"
                );
                cursor += 2;
                break;
            }
            pattern if (0x3f..=0x7e).contains(&pattern) => {
                cursor += 1;
                raster.draw_selected_pattern(pattern);
            }
            other => panic!("unexpected Sixel byte {other:#04x} at {cursor}"),
        }
    }
    assert_eq!(cursor, bytes.len(), "all Sixel bytes were consumed");
    DecodedSixel {
        width,
        height,
        pixels: raster.pixels,
    }
}

fn parse_sixel_decimal(bytes: &[u8], cursor: &mut usize) -> usize {
    let start = *cursor;
    while bytes.get(*cursor).is_some_and(|byte| byte.is_ascii_digit()) {
        *cursor += 1;
    }
    assert!(*cursor > start, "expected a decimal value");
    std::str::from_utf8(&bytes[start..*cursor])
        .expect("ASCII decimal")
        .parse()
        .expect("decimal value fits usize")
}

fn is_sixel_paint(bytes: &[u8], cursor: usize) -> bool {
    bytes
        .get(cursor)
        .is_some_and(|byte| (0x3f..=0x7e).contains(byte) || matches!(*byte, b'!' | b'$' | b'-'))
}

pub(super) fn four_corner_png() -> Vec<u8> {
    let mut out = Vec::new();
    let mut enc = png::Encoder::new(&mut out, 4, 4);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut writer = enc.write_header().expect("png header");
    let mut rgba = Vec::with_capacity(4 * 4 * 4);
    for y in 0..4 {
        for x in 0..4 {
            let px = match (x < 2, y < 2) {
                (true, true) => [255, 0, 0, 255],
                (false, true) => [0, 255, 0, 255],
                (true, false) => [0, 0, 255, 255],
                (false, false) => [255, 255, 0, 255],
            };
            rgba.extend_from_slice(&px);
        }
    }
    writer.write_image_data(&rgba).expect("png pixels");
    drop(writer);
    out
}

#[test]
fn t20_layout_places_cover_upper_left_without_obscuring_chapters_at_80x24_and_120_cols() {
    for (w, h) in [(80, 24), (120, 32)] {
        let mut browser = Browser::default();
        let ws = crate::book_browser::tests::workspace();
        let vol = crate::book_browser::tests::volume(1);
        let Effect::Read(req) = browser.select(&ws, vol, "Tập 1".into(), false) else {
            panic!("expected outline request");
        };
        browser.accept(
            &req,
            Reply::Outline(Ok(crate::book_browser::tests::outline())),
        );
        browser.cover_status = "Bìa: Đang hiển thị (Sixel)".into();

        let area = Rect::new(0, 0, w, h);
        let mode = browser.effective_mode(area.width);
        let vp = crate::book_browser::cover_viewport(area, true, mode)
            .expect("cover viewport active on detail");
        assert!(vp.x() >= 1);
        assert!(vp.y() >= 7);
        assert!(vp.width() >= 14);
        assert!(vp.height() >= 6);

        let frame = browser.frame(area);
        let mut buf = Buffer::empty(area);
        let state = AppState::default();
        frame.render(&mut buf, area, &state);

        // Cover cell box stays free of non-space text glyphs.
        for row in vp.y()..vp.y() + vp.height() {
            for col in vp.x()..vp.x() + vp.width() {
                assert_eq!(buf[(col, row)].symbol(), " ");
            }
        }

        // Metadata renders to the right of the cover box, never overlapping it.
        let mut meta_text = String::new();
        for col in (vp.x() + vp.width() + 1)..area.width {
            meta_text.push_str(buf[(col, vp.y())].symbol());
        }
        assert!(meta_text.contains("Tập: Tập 1"));

        // The first actionable chapter/detail row begins below the cover and
        // its hit target agrees with the row rendered at that location.
        let action = frame
            .hit(area, vp.x(), vp.y() + vp.height())
            .expect("chapter/detail row remains reachable below cover");
        assert!(matches!(action, crate::book_browser::Action::Activate(0)));
        let _ = browser.action(action);

        // Leaving detail (Mode::Images) removes the active cover viewport.
        assert!(crate::book_browser::cover_viewport(area, true, Mode::Images(None)).is_none());
    }
}

#[test]
fn t20_four_corner_fixture_preserves_colors_and_aspect_through_decode_and_sixel() {
    let png_bytes = four_corner_png();
    let ctx = crate::book_browser::tests::context();
    let image = crate::book_reading::BookImageId(0);
    let source = crate::cover_images::CoverSource::new(
        ctx.clone(),
        image,
        None,
        "four-corner.png".into(),
        "image/png".into(),
        png_bytes.clone(),
    )
    .expect("source");
    let mut ledger = crate::cover_images::MemoryLedger::new();
    ledger
        .set_source_capacity(source.bytes().len())
        .expect("source ledger");
    let max_out = crate::cover_images::aspect_fit_max_output(
        crate::cover_images::ViewportRect::new(1, 7, 14, 6).unwrap(),
        crate::cover_images::CellPixelSize::new(8, 16).unwrap(),
    );
    let outcome = decode_cover_source(&source, max_out, &mut ledger).expect("decode four-corner");
    assert_eq!(
        outcome.decoded.source_dimensions,
        crate::cover_images::CoverDimensions::new(4, 4)
    );
    assert_eq!(
        outcome.decoded.output_dimensions.width,
        outcome.decoded.output_dimensions.height
    );

    let key = crate::cover_images::CoverRequestKey {
        context: ctx,
        image,
        source_sha256: crate::cover_images::worker::sha256_bytes(&png_bytes),
        source_len: png_bytes.len(),
        viewport: crate::cover_images::ViewportRect::new(1, 7, 14, 6).unwrap(),
        cell_pixel_size: crate::cover_images::CellPixelSize::new(8, 16).unwrap(),
        matte_rgb: (0, 0, 0),
        serial: 1,
    };
    let viewport = key.viewport;
    let sixel = encode_sixel_frame(key, viewport, &outcome.decoded, &mut ledger).expect("sixel");
    let raster = decode_emitted_sixel(&sixel.frame.encoded_sixel);
    assert_eq!(
        raster.width,
        outcome.decoded.output_dimensions.width as usize
    );
    assert_eq!(
        raster.height,
        outcome.decoded.output_dimensions.height as usize
    );
    assert!(
        raster.pixels.iter().all(Option::is_some),
        "every raster pixel is painted"
    );
    let at =
        |x: usize, y: usize| raster.pixels[y * raster.width + x].expect("corner pixel was painted");
    assert_eq!(at(0, 0), (100, 0, 0), "top-left pixel is red");
    assert_eq!(
        at(raster.width - 1, 0),
        (0, 100, 0),
        "top-right pixel is green"
    );
    assert_eq!(
        at(0, raster.height - 1),
        (0, 0, 100),
        "bottom-left pixel is blue"
    );
    assert_eq!(
        at(raster.width - 1, raster.height - 1),
        (100, 100, 0),
        "bottom-right pixel is yellow"
    );
    sixel
        .release_worker_reservation(&mut ledger)
        .expect("release encode");
    ledger
        .release_worker(outcome.decoded.worker_reservation)
        .expect("release decode");
}
#[test]
fn t20_fallback_shows_complete_host_guidance_and_keeps_detail_actions() {
    let mut missing_grids = Vec::new();
    for (width, height) in [(80, 24), (120, 30)] {
        let mut browser = Browser::default();
        let workspace = crate::book_browser::tests::workspace();
        let volume = crate::book_browser::tests::volume(1);
        let Effect::Read(request) = browser.select(&workspace, volume, "Tập 1".into(), false)
        else {
            panic!("expected outline request");
        };
        browser.accept(
            &request,
            Reply::Outline(Ok(crate::book_browser::tests::outline())),
        );
        browser.cover_status = crate::cover_images::localized_unavailable_reason(
            crate::cover_images::CoverUnavailableReason::CapabilityUnavailable,
        )
        .into();

        let area = Rect::new(0, 0, width, height);
        let mode = browser.effective_mode(width);
        let viewport = crate::book_browser::cover_viewport(area, true, mode).unwrap();
        let expected_size = if width < 120 { (14, 6) } else { (20, 8) };
        assert_eq!((viewport.width(), viewport.height()), expected_size);
        let frame = browser.frame(area);
        let mut buffer = Buffer::empty(area);
        frame.render(&mut buffer, area, &AppState::default());

        let image_right = viewport.x() + viewport.width();
        let chapter_y = viewport.y() + viewport.height();
        let mut metadata_rows = Vec::new();
        for y in viewport.y()..chapter_y {
            for x in viewport.x()..=image_right {
                assert_eq!(buffer[(x, y)].symbol(), " ", "{width}×{height}: ({x}, {y})");
            }
            assert_eq!(buffer[(width - 1, y)].symbol(), "│");
            metadata_rows.push(
                ((image_right + 1)..(width - 1))
                    .map(|x| buffer[(x, y)].symbol())
                    .collect::<String>(),
            );
        }
        let visible = metadata_rows
            .iter()
            .flat_map(|row| row.split_whitespace())
            .collect::<Vec<_>>()
            .join(" ");
        let expected = concat!(
            "Bìa: Terminal chưa hỗ trợ Sixel (hãy dùng Windows Terminal có bật Sixel). ",
            "Các thao tác chữ và lưu ảnh vẫn dùng được."
        );
        if !visible.contains(expected) {
            missing_grids.push((width, height, visible.clone()));
        }
        assert!(visible.contains("[A] Ảnh toàn tập · Esc Lùi"));
        assert!(matches!(
            frame.hit(area, viewport.x(), chapter_y),
            Some(crate::book_browser::Action::Activate(0))
        ));
        let chapter = (viewport.x()..(width - 1))
            .map(|x| buffer[(x, chapter_y)].symbol())
            .collect::<String>();
        assert!(!chapter.trim().is_empty());
        let toolbar = (0..width)
            .map(|x| buffer[(x, 5)].symbol())
            .collect::<Vec<_>>();
        let image_action_x = toolbar
            .windows(14)
            .position(|cells| cells.concat() == "[Ảnh toàn tập]")
            .expect("image-list toolbar action stays visible");
        assert!(matches!(
            frame.hit(area, image_action_x as u16, 5),
            Some(crate::book_browser::Action::Images(None))
        ));
    }
    assert!(
        missing_grids.is_empty(),
        "full fallback guidance missing: {missing_grids:?}"
    );
}
