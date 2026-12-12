use super::*;
use crate::image_viewer::ImageData;
use crate::{
    BookCatalog, BookChange, BookEdit, BookError, BookPosition, BookView, BookWorkspace,
    VolumeCommands,
};
use nt_application::volume_import::VolumeId;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, mpsc};

struct Images {
    bytes: Vec<Vec<u8>>,
    calls: Mutex<Vec<BookImageId>>,
    barrier: Mutex<Option<(mpsc::Sender<()>, mpsc::Receiver<()>)>>,
}

impl VolumeCommands for Images {
    fn choose_epub(&self) -> Result<Option<PathBuf>, BookError> {
        Ok(None)
    }
    fn import_epub(&self, _: &BookWorkspace, _: &Path) -> Result<BookChange, BookError> {
        Err(BookError::InvalidEdit)
    }
    fn catalog(&self, _: &BookWorkspace) -> Result<BookCatalog, BookError> {
        Err(BookError::InvalidEdit)
    }
    fn view(
        &self,
        _: &BookWorkspace,
        _: &VolumeId,
        _: BookPosition,
    ) -> Result<BookView, BookError> {
        Err(BookError::InvalidEdit)
    }
    fn preview(&self, _: &BookWorkspace, _: &VolumeId, _: &BookEdit) -> Result<String, BookError> {
        Err(BookError::InvalidEdit)
    }
    fn save(&self, _: &BookWorkspace, _: &VolumeId, _: &BookEdit) -> Result<BookChange, BookError> {
        panic!("viewing cannot save")
    }
    fn read_declared_cover_bytes(
        &self,
        _: &BookReadContext,
        _: BookImageId,
    ) -> Result<crate::BookCoverData, BookError> {
        panic!("general images must not weaken the declared-cover contract")
    }
    fn read_terminal_image_bytes(
        &self,
        context: &BookReadContext,
        image: BookImageId,
    ) -> Result<ImageData, BookError> {
        self.calls.lock().unwrap().push(image);
        if let Some((entered, release)) = self.barrier.lock().unwrap().take() {
            entered.send(()).unwrap();
            release.recv_timeout(Duration::from_secs(5)).unwrap();
        }
        Ok(ImageData {
            context: context.clone(),
            image,
            name: format!("{}.png", image.0),
            media_type: "image/png".into(),
            bytes: self.bytes[image.0].clone(),
        })
    }
}

fn large_png() -> Vec<u8> {
    let mut bytes = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut bytes, 1600, 800);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        let mut pixels = Vec::with_capacity(1600 * 800 * 3);
        for y in 0..800 {
            for x in 0..1600 {
                pixels.extend_from_slice(match (x < 800, y < 400) {
                    (true, true) => &[255, 0, 0],
                    (false, true) => &[0, 255, 0],
                    (true, false) => &[0, 0, 255],
                    (false, false) => &[255, 255, 0],
                });
            }
        }
        encoder
            .write_header()
            .unwrap()
            .write_image_data(&pixels)
            .unwrap();
    }
    bytes
}

fn ready(commands: Arc<dyn VolumeCommands>) -> CoverController {
    let mut ctrl = CoverController::new(Some(commands));
    let now = Instant::now();
    ctrl.begin_probe(now);
    ctrl.apply_protocol_reply(b"\x1b[?62;4c", now);
    ctrl.apply_protocol_reply(b"\x1b[6;16;8t", now);
    ctrl
}

fn select(
    ctrl: &mut CoverController,
    ctx: &BookReadContext,
    id: usize,
    bytes: &[u8],
    area: ratatui::layout::Rect,
) {
    ctrl.set_resolution(
        ctx.clone(),
        crate::BookCoverResolution::Declared(Box::new(crate::BookCoverDeclaration {
            context: ctx.clone(),
            image: BookImageId(id),
            name: format!("{id}.png"),
            media_type: Some("image/png".into()),
            byte_len: Some(bytes.len() as u64),
            object_sha256: Some(worker::sha256_bytes(bytes)),
        })),
    );
    assert!(ctrl.sync_ui(
        Some((ctx.clone(), crate::image_viewer::viewport(area).unwrap())),
        Instant::now()
    ));
}

fn finish(ctrl: &mut CoverController) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while matches!(ctrl.display, CoverDisplayState::Loading { .. }) {
        ctrl.poll();
        assert!(Instant::now() < deadline, "bounded pipeline completion");
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn large_viewer_uses_the_one_bounded_worker_and_bad_middle_does_not_poison_next() {
    let png = large_png();
    let bad = b"only middle image invalid".to_vec();
    let bad_source = CoverSource::new(
        crate::book_browser::tests::context(),
        BookImageId(1),
        None,
        "bad-middle.png".into(),
        "image/png".into(),
        bad.clone(),
    )
    .unwrap();
    assert!(
        matches!(
            decoder::decode_cover_source(
                &bad_source,
                CoverDimensions::new(624, 192),
                &mut MemoryLedger::new()
            ),
            Err(decoder::DecodeError::UnsupportedFormat)
        ),
        "non-PNG payload is rejected at format detection before codec allocation"
    );
    let images = Arc::new(Images {
        bytes: vec![png.clone(), bad.clone(), png.clone()],
        calls: Mutex::new(vec![]),
        barrier: Mutex::new(None),
    });
    let mut ctrl = ready(images.clone());
    let ctx = crate::book_browser::tests::context();
    for area in [
        ratatui::layout::Rect::new(0, 0, 80, 24),
        ratatui::layout::Rect::new(0, 0, 120, 32),
    ] {
        select(&mut ctrl, &ctx, 0, &png, area);
        finish(&mut ctrl);
        let vp = crate::image_viewer::viewport(area).unwrap();
        let overlay = ctrl.active_sixel(vp).unwrap();
        assert_eq!(overlay.meta.source_sha256, worker::sha256_bytes(&png));
        let raster = decode_emitted_sixel(overlay.payload);
        assert!(
            raster.width <= usize::from(vp.width()) * 8
                && raster.height <= usize::from(vp.height()) * 16
        );
        assert_eq!(
            raster.width,
            2 * raster.height,
            "source aspect 1600:800 stays exact"
        );
        for (x, y, color) in [
            (0, 0, (100, 0, 0)),
            (raster.width - 1, 0, (0, 100, 0)),
            (0, raster.height - 1, (0, 0, 100)),
            (raster.width - 1, raster.height - 1, (100, 100, 0)),
        ] {
            assert_eq!(raster.pixels[y * raster.width + x], Some(color));
        }
        assert!(ctrl.ledger.task_total <= TASK_CAPACITY_LIMIT);
        assert!(ctrl.worker.as_ref().unwrap().ledger_snapshot().task_total <= TASK_CAPACITY_LIMIT);
        select(&mut ctrl, &ctx, 1, &bad, area);
        finish(&mut ctrl);
        assert!(matches!(
            ctrl.display,
            CoverDisplayState::Unavailable {
                reason: CoverUnavailableReason::UnsupportedFormat,
                ..
            }
        ));
        assert!(ctrl.active_sixel(vp).is_none());
        select(&mut ctrl, &ctx, 2, &png, area);
        finish(&mut ctrl);
        assert!(ctrl.active_sixel(vp).is_some());
        ctrl.sync_ui(None, Instant::now());
        assert!(ctrl.active_sixel(vp).is_none());
    }
    assert_eq!(
        *images.calls.lock().unwrap(),
        vec![
            BookImageId(0),
            BookImageId(1),
            BookImageId(2),
            BookImageId(0),
            BookImageId(1),
            BookImageId(2)
        ]
    );
}

#[test]
fn cancel_help_resize_context_switch_and_late_source_never_restore_old_overlay() {
    let png = large_png();
    let (entered_tx, entered_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let images = Arc::new(Images {
        bytes: vec![png.clone(), png.clone()],
        calls: Mutex::new(vec![]),
        barrier: Mutex::new(Some((entered_tx, release_rx))),
    });
    let mut ctrl = ready(images);
    let ctx = crate::book_browser::tests::context();
    let area = ratatui::layout::Rect::new(0, 0, 80, 24);
    select(&mut ctrl, &ctx, 0, &png, area);
    entered_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    let serial = ctrl.display.request_serial();
    ctrl.sync_ui(None, Instant::now());
    assert!(ctrl.display.request_serial() > serial);
    assert!(
        ctrl.active_sixel(crate::image_viewer::viewport(area).unwrap())
            .is_none()
    );
    let mut next = ctx.clone();
    next.volume = crate::book_browser::tests::volume(2);
    let wide = ratatui::layout::Rect::new(0, 0, 120, 32);
    select(&mut ctrl, &next, 1, &png, wide);
    release_tx.send(()).unwrap();
    finish(&mut ctrl);
    let CoverDisplayState::Ready { frame } = &ctrl.display else {
        panic!("new source ready")
    };
    assert_eq!(frame.request_key.context, next);
    assert_eq!(frame.request_key.image, BookImageId(1));
    assert!(frame.request_key.serial > serial);
    assert!(
        ctrl.active_sixel(crate::image_viewer::viewport(area).unwrap())
            .is_none()
    );
    assert!(
        ctrl.active_sixel(crate::image_viewer::viewport(wide).unwrap())
            .is_some()
    );
    ctrl.clear_all();
    assert!(ctrl.cache.is_empty());
    assert_eq!(ctrl.ledger.cache_capacity, 0);
}

// Independent pixel oracle inherited from accepted TC20 test.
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
    let mut terminated = false;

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
                terminated = true;
                break;
            }
            pattern if (0x3f..=0x7e).contains(&pattern) => {
                cursor += 1;
                raster.draw_selected_pattern(pattern);
            }
            other => panic!("unexpected Sixel byte {other:#04x} at {cursor}"),
        }
    }
    assert!(terminated, "missing Sixel string terminator");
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

#[test]
fn sixel_pixel_oracle_rejects_missing_string_terminator() {
    let complete = b"\x1bP0;1q\"1;1;1;1#0;2;100;0;0#0@\x1b\\";
    let decoded = decode_emitted_sixel(complete);
    assert_eq!((decoded.width, decoded.height), (1, 1));
    assert_eq!(decoded.pixels, vec![Some((100, 0, 0))]);
    let mut trailing_data = complete.to_vec();
    trailing_data.push(b'?');
    for malformed in [
        &complete[..complete.len() - 2],
        &complete[..complete.len() - 1],
        trailing_data.as_slice(),
    ] {
        assert!(
            std::panic::catch_unwind(|| decode_emitted_sixel(malformed)).is_err(),
            "pixel oracle accepted a missing/truncated string terminator or trailing data"
        );
    }
}
