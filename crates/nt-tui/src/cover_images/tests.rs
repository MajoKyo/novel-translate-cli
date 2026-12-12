use super::{
    CACHE_CAPACITY_LIMIT, CAPABILITY_DEADLINE, CapabilityState, CapabilityStatus, CellPixelSize,
    CoverDimensions, CoverDisplayState, CoverLoadingStatus, CoverRequestKey, CoverSource,
    CoverSourceError, CoverUnavailableReason, DecodedCover, DecodedCoverError, DimensionError,
    DisplayTransitionError, HISTOGRAM_ENTRIES, MAX_QUANTIZER_PIXELS, MAX_RGBA_BYTES,
    MAX_SOURCE_PIXELS, MemoryLedger, PROTOCOL_CAPACITY, QuantizerStorage, ResourceLimitError,
    SOURCE_CAPACITY_LIMIT, SixelFrame, TASK_CAPACITY_LIMIT, ViewportRect, WORKER_CAPACITY_LIMIT,
};
use crate::book_reading::{BookImageId, BookImageUseId, BookReadContext};
use crate::{BookVersion, BookWorkspace};
use nt_application::volume_import::{GenerationId, SeriesId, VolumeId};
use std::path::PathBuf;
use std::time::{Duration, Instant};

mod fixtures {
    const WIDTH: usize = 4;
    const HEIGHT: usize = 4;

    pub(super) const TOP_LEFT: [u8; 4] = [255, 0, 0, 255];
    pub(super) const TOP_RIGHT: [u8; 4] = [0, 255, 0, 255];
    pub(super) const BOTTOM_LEFT: [u8; 4] = [0, 0, 255, 255];
    pub(super) const BOTTOM_RIGHT: [u8; 4] = [255, 255, 0, 255];

    pub(super) fn four_corner_png() -> Vec<u8> {
        let mut scanlines = Vec::with_capacity(HEIGHT * (1 + WIDTH * 4));

        for y in 0..HEIGHT {
            scanlines.push(0); // PNG filter: None.
            for x in 0..WIDTH {
                let rgba = match (x < WIDTH / 2, y < HEIGHT / 2) {
                    (true, true) => TOP_LEFT,
                    (false, true) => TOP_RIGHT,
                    (true, false) => BOTTOM_LEFT,
                    (false, false) => BOTTOM_RIGHT,
                };
                scanlines.extend_from_slice(&rgba);
            }
        }

        let mut zlib = vec![0x78, 0x01, 0x01]; // zlib header + final stored DEFLATE block.
        let raw_len = u16::try_from(scanlines.len()).expect("small fixture fits a stored block");
        zlib.extend_from_slice(&raw_len.to_le_bytes());
        zlib.extend_from_slice(&(!raw_len).to_le_bytes());
        zlib.extend_from_slice(&scanlines);
        zlib.extend_from_slice(&adler32(&scanlines).to_be_bytes());

        let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
        let mut ihdr = Vec::with_capacity(13);
        ihdr.extend_from_slice(&(WIDTH as u32).to_be_bytes());
        ihdr.extend_from_slice(&(HEIGHT as u32).to_be_bytes());
        ihdr.extend_from_slice(&[8, 6, 0, 0, 0]); // RGBA8, deflate, standard filter, no interlace.
        append_chunk(&mut png, *b"IHDR", &ihdr);
        append_chunk(&mut png, *b"IDAT", &zlib);
        append_chunk(&mut png, *b"IEND", &[]);
        png
    }

    pub(super) const fn safe_svg() -> &'static str {
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="4" height="4" viewBox="0 0 4 4"><rect x="0" y="0" width="2" height="2" fill="#ff0000"/><rect x="2" y="0" width="2" height="2" fill="#00ff00"/><rect x="0" y="2" width="2" height="2" fill="#0000ff"/><rect x="2" y="2" width="2" height="2" fill="#ffff00"/></svg>"##
    }

    pub(super) const fn unsafe_svg() -> &'static str {
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="4" height="4"><script>unsafe()</script><image href="https://example.invalid/image.png"/><rect width="4" height="4" onclick="unsafe()"/></svg>"##
    }

    pub(super) const fn malformed_image() -> &'static [u8] {
        b"\x89PNG\r\n\x1a\n\x00\x00truncated"
    }

    pub(super) const fn two_frame_gif() -> &'static [u8] {
        // GIF89a, 1×1 logical screen, global red/blue palette, two distinct frames.
        // The first LZW payload selects palette index 0 (red); the second selects 1 (blue).
        &[
            b'G', b'I', b'F', b'8', b'9', b'a', 1, 0, 1, 0, 0x80, 0, 0, 255, 0, 0, 0, 0, 255, 0x21,
            0xf9, 4, 0, 1, 0, 0, 0, 0x2c, 0, 0, 0, 0, 1, 0, 1, 0, 0, 2, 2, 0x44, 1, 0, 0x21, 0xf9,
            4, 0, 1, 0, 0, 0, 0x2c, 0, 0, 0, 0, 1, 0, 1, 0, 0, 2, 2, 0x4c, 1, 0, 0x3b,
        ]
    }

    pub(super) fn png_chunks(png: &[u8]) -> Vec<([u8; 4], &[u8])> {
        try_png_chunks(png).expect("valid PNG chunk stream")
    }

    pub(super) fn try_png_chunks(png: &[u8]) -> Option<Vec<([u8; 4], &[u8])>> {
        if !png.starts_with(b"\x89PNG\r\n\x1a\n") {
            return None;
        }

        let mut chunks = Vec::new();
        let mut offset = 8_usize;

        loop {
            let length_end = offset.checked_add(4)?;
            let length_bytes: [u8; 4] = png.get(offset..length_end)?.try_into().ok()?;
            let length = u32::from_be_bytes(length_bytes) as usize;
            let kind_start = length_end;
            let kind_end = kind_start.checked_add(4)?;
            let kind: [u8; 4] = png.get(kind_start..kind_end)?.try_into().ok()?;
            let data_end = kind_end.checked_add(length)?;
            let data = png.get(kind_end..data_end)?;
            let crc_end = data_end.checked_add(4)?;
            let crc_bytes: [u8; 4] = png.get(data_end..crc_end)?.try_into().ok()?;

            let mut crc_input = Vec::with_capacity(kind.len() + data.len());
            crc_input.extend_from_slice(&kind);
            crc_input.extend_from_slice(data);
            if u32::from_be_bytes(crc_bytes) != crc32(&crc_input) {
                return None;
            }
            chunks.push((kind, data));
            offset = crc_end;

            if kind == *b"IEND" {
                return (offset == png.len()).then_some(chunks);
            }
        }
    }

    pub(super) fn stored_rgba_scanlines(idat: &[u8]) -> Vec<u8> {
        assert_eq!(&idat[..2], &[0x78, 0x01]);
        assert_eq!(idat[2], 0x01, "fixture uses one final stored DEFLATE block");
        let length = u16::from_le_bytes([idat[3], idat[4]]);
        let inverse = u16::from_le_bytes([idat[5], idat[6]]);
        assert_eq!(length ^ inverse, u16::MAX);
        let length = usize::from(length);
        let data_end = 7 + length;
        let scanlines = idat.get(7..data_end).expect("stored scanlines");
        let checksum = u32::from_be_bytes(
            idat.get(data_end..data_end + 4)
                .expect("Adler-32")
                .try_into()
                .expect("four-byte Adler-32"),
        );
        assert_eq!(checksum, adler32(scanlines));
        assert_eq!(data_end + 4, idat.len());
        scanlines.to_vec()
    }

    fn append_chunk(png: &mut Vec<u8>, kind: [u8; 4], data: &[u8]) {
        let length = u32::try_from(data.len()).expect("fixture chunk fits PNG length");
        png.extend_from_slice(&length.to_be_bytes());
        png.extend_from_slice(&kind);
        png.extend_from_slice(data);

        let mut crc_input = Vec::with_capacity(kind.len() + data.len());
        crc_input.extend_from_slice(&kind);
        crc_input.extend_from_slice(data);
        png.extend_from_slice(&crc32(&crc_input).to_be_bytes());
    }

    fn crc32(bytes: &[u8]) -> u32 {
        let mut crc = u32::MAX;
        for byte in bytes {
            crc ^= u32::from(*byte);
            for _ in 0..8 {
                crc = if crc & 1 == 1 {
                    (crc >> 1) ^ 0xedb8_8320
                } else {
                    crc >> 1
                };
            }
        }
        !crc
    }

    fn adler32(bytes: &[u8]) -> u32 {
        const MODULUS: u32 = 65_521;
        let (mut a, mut b) = (1_u32, 0_u32);
        for byte in bytes {
            a = (a + u32::from(*byte)) % MODULUS;
            b = (b + a) % MODULUS;
        }
        (b << 16) | a
    }
}

#[test]
fn generated_raster_fixture_is_valid_png_with_four_corner_markers() {
    let png = fixtures::four_corner_png();
    let chunks = fixtures::png_chunks(&png);
    assert_eq!(
        chunks.iter().map(|(kind, _)| kind).collect::<Vec<_>>(),
        [b"IHDR", b"IDAT", b"IEND"]
    );

    let ihdr = chunks[0].1;
    assert_eq!(u32::from_be_bytes(ihdr[0..4].try_into().unwrap()), 4);
    assert_eq!(u32::from_be_bytes(ihdr[4..8].try_into().unwrap()), 4);
    assert_eq!(&ihdr[8..13], &[8, 6, 0, 0, 0]);

    let scanlines = fixtures::stored_rgba_scanlines(chunks[1].1);
    let pixel = |x: usize, y: usize| {
        let offset = y * (1 + 4 * 4) + 1 + x * 4;
        &scanlines[offset..offset + 4]
    };
    assert_eq!(pixel(0, 0), fixtures::TOP_LEFT);
    assert_eq!(pixel(3, 0), fixtures::TOP_RIGHT);
    assert_eq!(pixel(0, 3), fixtures::BOTTOM_LEFT);
    assert_eq!(pixel(3, 3), fixtures::BOTTOM_RIGHT);
}

#[test]
fn generated_svg_fixtures_cover_safe_unsafe_and_malformed_inputs() {
    let safe = fixtures::safe_svg();
    assert!(safe.starts_with("<svg "));
    assert_eq!(safe.matches("<rect ").count(), 4);
    assert!(!safe.contains("href=") && !safe.contains("script") && !safe.contains("onload="));

    let unsafe_svg = fixtures::unsafe_svg();
    assert!(unsafe_svg.contains("<script>"));
    assert!(unsafe_svg.contains("href=\"https://"));
    assert!(unsafe_svg.contains("onclick="));

    let malformed = fixtures::malformed_image();
    assert!(malformed.starts_with(b"\x89PNG\r\n\x1a\n"));
    assert!(fixtures::try_png_chunks(malformed).is_none());
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct DimensionVector {
    name: &'static str,
    width: u32,
    height: u32,
    source_accepted: bool,
    output_accepted: bool,
}

const DIMENSION_VECTORS: &[DimensionVector] = &[
    DimensionVector {
        name: "zero",
        width: 0,
        height: 1,
        source_accepted: false,
        output_accepted: false,
    },
    DimensionVector {
        name: "source pixel limit",
        width: 8_192,
        height: 512,
        source_accepted: true,
        output_accepted: false,
    },
    DimensionVector {
        name: "source edge limit",
        width: 8_192,
        height: 1,
        source_accepted: true,
        output_accepted: false,
    },
    DimensionVector {
        name: "source edge above limit",
        width: 8_193,
        height: 1,
        source_accepted: false,
        output_accepted: false,
    },
    DimensionVector {
        name: "source pixels above limit",
        width: 4_096,
        height: 1_025,
        source_accepted: false,
        output_accepted: false,
    },
    DimensionVector {
        name: "output edge limit",
        width: 1_024,
        height: 1_024,
        source_accepted: true,
        output_accepted: true,
    },
    DimensionVector {
        name: "output edge above limit",
        width: 1_025,
        height: 1,
        source_accepted: true,
        output_accepted: false,
    },
    DimensionVector {
        name: "checked multiplication overflow",
        width: u32::MAX,
        height: u32::MAX,
        source_accepted: false,
        output_accepted: false,
    },
];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct BudgetVector {
    name: &'static str,
    limit: u64,
    below: u64,
    exact: u64,
    above: u64,
}

const MIB: u64 = 1024 * 1024;
const BUDGET_VECTORS: &[BudgetVector] = &[
    BudgetVector {
        name: "source",
        limit: 64 * MIB,
        below: 64 * MIB - 1,
        exact: 64 * MIB,
        above: 64 * MIB + 1,
    },
    BudgetVector {
        name: "worker",
        limit: 64 * MIB,
        below: 64 * MIB - 1,
        exact: 64 * MIB,
        above: 64 * MIB + 1,
    },
    BudgetVector {
        name: "cache",
        limit: 16 * MIB,
        below: 16 * MIB - 1,
        exact: 16 * MIB,
        above: 16 * MIB + 1,
    },
    BudgetVector {
        name: "protocol",
        limit: 96,
        below: 95,
        exact: 96,
        above: 97,
    },
    BudgetVector {
        name: "task total",
        limit: 144 * MIB + 96,
        below: 144 * MIB + 95,
        exact: 144 * MIB + 96,
        above: 144 * MIB + 97,
    },
];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct ProtocolVector {
    name: &'static str,
    has_sixel_da1: bool,
    cell_width: u16,
    cell_height: u16,
    late: bool,
    expected: &'static str,
}

const PROTOCOL_VECTORS: &[ProtocolVector] = &[
    ProtocolVector {
        name: "supported",
        has_sixel_da1: true,
        cell_width: 8,
        cell_height: 16,
        late: false,
        expected: "supported",
    },
    ProtocolVector {
        name: "late supported reply",
        has_sixel_da1: true,
        cell_width: 8,
        cell_height: 16,
        late: true,
        expected: "consumed as protocol",
    },
    ProtocolVector {
        name: "missing Sixel",
        has_sixel_da1: false,
        cell_width: 8,
        cell_height: 16,
        late: false,
        expected: "unsupported",
    },
    ProtocolVector {
        name: "zero cell width",
        has_sixel_da1: true,
        cell_width: 0,
        cell_height: 16,
        late: false,
        expected: "query error",
    },
    ProtocolVector {
        name: "zero cell height",
        has_sixel_da1: true,
        cell_width: 8,
        cell_height: 0,
        late: false,
        expected: "query error",
    },
];

const REQUEST_IDENTITY_FIELDS: &[&str] = &[
    "workspace",
    "series",
    "volume",
    "generation",
    "epub hash",
    "parser version",
    "mapping version",
    "image id",
    "source hash",
    "source length",
    "viewport",
    "cell pixel size",
    "request serial",
];

const CLEANUP_EVENTS: &[&str] = &[
    "replacement",
    "context change",
    "viewport change",
    "help",
    "error",
    "screen exit",
    "task exit",
];

#[test]
fn t002_identity_and_cleanup_vectors_cover_each_stale_or_exit_trigger() {
    let identities = REQUEST_IDENTITY_FIELDS
        .iter()
        .copied()
        .collect::<std::collections::HashSet<_>>();
    assert_eq!(identities.len(), REQUEST_IDENTITY_FIELDS.len());
    assert!(REQUEST_IDENTITY_FIELDS.contains(&"generation"));
    assert!(REQUEST_IDENTITY_FIELDS.contains(&"source hash"));
    assert!(REQUEST_IDENTITY_FIELDS.contains(&"viewport"));
    assert!(REQUEST_IDENTITY_FIELDS.contains(&"request serial"));

    let cleanup = CLEANUP_EVENTS
        .iter()
        .copied()
        .collect::<std::collections::HashSet<_>>();
    assert_eq!(cleanup.len(), CLEANUP_EVENTS.len());
    assert!(CLEANUP_EVENTS.contains(&"help"));
    assert!(CLEANUP_EVENTS.contains(&"task exit"));
}

#[test]
fn t002_dimension_vectors_cover_frozen_source_and_output_boundaries() {
    let names = DIMENSION_VECTORS
        .iter()
        .map(|case| case.name)
        .collect::<std::collections::HashSet<_>>();
    assert_eq!(names.len(), DIMENSION_VECTORS.len());
    assert!(
        DIMENSION_VECTORS
            .iter()
            .any(|case| case.width == 8_192 && case.height == 512 && case.source_accepted)
    );
    assert!(
        DIMENSION_VECTORS
            .iter()
            .any(|case| case.width == 8_193 && !case.source_accepted)
    );
    assert!(
        DIMENSION_VECTORS
            .iter()
            .any(|case| case.width == u32::MAX && !case.source_accepted)
    );
    assert!(
        DIMENSION_VECTORS
            .iter()
            .any(|case| case.width == 1_024 && case.height == 1_024 && case.output_accepted)
    );
    assert!(
        DIMENSION_VECTORS
            .iter()
            .any(|case| case.width == 1_025 && !case.output_accepted)
    );
}

#[test]
fn t002_budget_vectors_include_below_exact_and_above_each_cap() {
    assert_eq!(BUDGET_VECTORS.len(), 5);
    for case in BUDGET_VECTORS {
        assert!(
            case.below < case.limit,
            "{} below-boundary vector",
            case.name
        );
        assert_eq!(
            case.exact, case.limit,
            "{} exact-boundary vector",
            case.name
        );
        assert!(
            case.above > case.limit,
            "{} above-boundary vector",
            case.name
        );
    }
}

#[test]
fn t002_protocol_vectors_cover_supported_late_and_invalid_replies() {
    assert!(
        PROTOCOL_VECTORS
            .iter()
            .any(|case| case.has_sixel_da1 && !case.late && case.expected == "supported")
    );
    assert!(
        PROTOCOL_VECTORS
            .iter()
            .any(|case| case.has_sixel_da1 && case.late && case.expected == "consumed as protocol")
    );
    assert!(
        PROTOCOL_VECTORS
            .iter()
            .any(|case| !case.has_sixel_da1 && case.expected == "unsupported")
    );
    assert!(
        PROTOCOL_VECTORS
            .iter()
            .filter(|case| case.cell_width == 0 || case.cell_height == 0)
            .count()
            == 2
    );
}

#[test]
fn t002_multiframe_gif_fixture_has_distinct_first_and_later_frame_oracles() {
    let gif = fixtures::two_frame_gif();
    assert!(gif.starts_with(b"GIF89a"));
    assert_eq!(u16::from_le_bytes([gif[6], gif[7]]), 1);
    assert_eq!(u16::from_le_bytes([gif[8], gif[9]]), 1);
    assert_eq!(&gif[13..19], &[255, 0, 0, 0, 0, 255]);
    assert_eq!(gif.iter().filter(|byte| **byte == 0x2c).count(), 2);
    assert!(gif.windows(4).any(|window| window == [2, 0x44, 1, 0]));
    assert!(gif.windows(4).any(|window| window == [2, 0x4c, 1, 0]));
}

fn test_context(seed: u8) -> BookReadContext {
    let id = |offset: u128| format!("{:032x}", offset + u128::from(seed));
    BookReadContext {
        workspace: BookWorkspace {
            path: PathBuf::from(format!("workspace-{seed}")),
            series: SeriesId::parse(id(1)).expect("valid series ID"),
            generation: GenerationId::parse(id(2)).expect("valid generation ID"),
        },
        volume: VolumeId::parse(id(3)).expect("valid volume ID"),
        version: BookVersion {
            epub_sha256: [seed; 32],
            parser_version: format!("parser-{seed}"),
            mapping_version: [seed.wrapping_add(1); 32],
        },
    }
}

fn test_viewport() -> ViewportRect {
    ViewportRect::new(4, 7, 20, 12).expect("non-empty viewport")
}

fn test_key(seed: u8) -> CoverRequestKey {
    CoverRequestKey {
        context: test_context(seed),
        image: BookImageId(usize::from(seed)),
        source_sha256: [seed; 32],
        source_len: usize::from(seed) + 1,
        viewport: test_viewport(),
        cell_pixel_size: CellPixelSize::new(8, 16).expect("positive cell size"),
        matte_rgb: (0, 0, 0),
        serial: u64::from(seed),
    }
}

fn test_frame(key: CoverRequestKey) -> SixelFrame {
    let dims = CoverDimensions::new(2, 2);
    SixelFrame::new(
        key,
        test_viewport(),
        dims,
        vec![0x90, 0x9c],
        2 * super::MIB,
        QuantizerStorage::for_dimensions(dims).expect("small quantizer canvas"),
    )
    .expect("valid bounded frame")
}

#[test]
fn t003_memory_ledger_enforces_each_cap_and_checked_total() {
    let mut ledger = MemoryLedger::new();
    assert_eq!(ledger.task_total, PROTOCOL_CAPACITY);
    assert_eq!(
        MemoryLedger::validate_source_capacity(SOURCE_CAPACITY_LIMIT),
        Ok(())
    );
    assert_eq!(
        MemoryLedger::validate_source_capacity(SOURCE_CAPACITY_LIMIT + 1),
        Err(ResourceLimitError::Exceeded)
    );

    ledger
        .set_source_capacity(SOURCE_CAPACITY_LIMIT)
        .expect("source at cap");
    ledger
        .reserve_worker(WORKER_CAPACITY_LIMIT)
        .expect("worker at cap");
    ledger
        .admit_cache(CACHE_CAPACITY_LIMIT)
        .expect("cache at cap");
    assert_eq!(ledger.task_total, TASK_CAPACITY_LIMIT);

    let before = ledger;
    assert_eq!(ledger.reserve_worker(1), Err(ResourceLimitError::Exceeded));
    assert_eq!(ledger.admit_cache(1), Err(ResourceLimitError::Exceeded));
    assert_eq!(ledger, before, "failed reservations must be atomic");

    ledger.release_worker(WORKER_CAPACITY_LIMIT).unwrap();
    ledger.release_cache(CACHE_CAPACITY_LIMIT).unwrap();
    assert_eq!(ledger.release_worker(1), Err(ResourceLimitError::Underflow));
    assert_eq!(ledger.release_cache(1), Err(ResourceLimitError::Underflow));
    assert_eq!(
        MemoryLedger::checked_cache_weight(usize::MAX, 1),
        Err(ResourceLimitError::Overflow)
    );
}

#[test]
fn t003_cover_source_preserves_identity_without_cloning_bytes() {
    let context = test_context(1);
    let source = CoverSource::new(
        context.clone(),
        BookImageId(7),
        Some(BookImageUseId(9)),
        "cover.png".into(),
        "image/png".into(),
        vec![1, 2, 3, 4],
    )
    .expect("small source");

    assert_eq!(source.context(), &context);
    assert_eq!(source.image(), BookImageId(7));
    assert_eq!(source.occurrence(), Some(BookImageUseId(9)));
    assert_eq!(source.name(), "cover.png");
    assert_eq!(source.media_type(), "image/png");
    assert_eq!(source.bytes(), &[1, 2, 3, 4]);
    assert_eq!(source.into_bytes(), vec![1, 2, 3, 4]);

    let oversized = Vec::with_capacity(SOURCE_CAPACITY_LIMIT + 1);
    assert!(matches!(
        CoverSource::new(
            test_context(2),
            BookImageId(1),
            None,
            "too-large".into(),
            "application/octet-stream".into(),
            oversized,
        ),
        Err(CoverSourceError::SourceLimit)
    ));
}

#[test]
fn t003_capability_contract_has_fixed_buffer_deadline_and_positive_cell_size() {
    let started = Instant::now();
    let capability = CapabilityState::pending(started).expect("deadline within Instant range");
    assert_eq!(capability.state, CapabilityStatus::Pending);
    assert_eq!(capability.protocol_buffer.len(), PROTOCOL_CAPACITY);
    assert_eq!(capability.protocol_len, 0);
    assert_eq!(
        capability.deadline.duration_since(started),
        Duration::from_millis(500)
    );
    assert_eq!(
        capability
            .deadline
            .duration_since(capability.query_started_at),
        CAPABILITY_DEADLINE
    );
    assert_eq!(CellPixelSize::new(0, 16), None);
    assert_eq!(CellPixelSize::new(8, 0), None);
    assert_eq!(CellPixelSize::new(8, 16).map(CellPixelSize::width), Some(8));
    assert_eq!(
        CellPixelSize::new(8, 16).map(CellPixelSize::height),
        Some(16)
    );
}

#[test]
fn t003_request_key_equality_covers_context_source_viewport_and_serial() {
    let base = test_key(1);
    assert!(base.matches(&base.clone()));

    macro_rules! assert_stale_after {
        ($label:literal, $mutation:expr) => {{
            let mut changed = base.clone();
            ($mutation)(&mut changed);
            assert!(!base.matches(&changed), "key omitted {}", $label);
        }};
    }

    assert_stale_after!("workspace path", |key: &mut CoverRequestKey| key
        .context
        .workspace
        .path
        .push("-other"));
    assert_stale_after!("series", |key: &mut CoverRequestKey| key
        .context
        .workspace
        .series =
        SeriesId::parse("00000000000000000000000000000010").unwrap());
    assert_stale_after!("generation", |key: &mut CoverRequestKey| key
        .context
        .workspace
        .generation =
        GenerationId::parse("00000000000000000000000000000011").unwrap());
    assert_stale_after!("volume", |key: &mut CoverRequestKey| key.context.volume =
        VolumeId::parse("00000000000000000000000000000012").unwrap());
    assert_stale_after!("EPUB version", |key: &mut CoverRequestKey| key
        .context
        .version
        .epub_sha256 =
        [2; 32]);
    assert_stale_after!("parser version", |key: &mut CoverRequestKey| key
        .context
        .version
        .parser_version =
        "parser-next".into());
    assert_stale_after!("mapping version", |key: &mut CoverRequestKey| key
        .context
        .version
        .mapping_version =
        [3; 32]);
    assert_stale_after!("image identity", |key: &mut CoverRequestKey| key.image =
        BookImageId(2));
    assert_stale_after!("source hash", |key: &mut CoverRequestKey| key
        .source_sha256 =
        [4; 32]);
    assert_stale_after!("source length", |key: &mut CoverRequestKey| key
        .source_len +=
        1);
    assert_stale_after!("viewport", |key: &mut CoverRequestKey| key.viewport =
        ViewportRect::new(4, 7, 21, 12).unwrap());
    assert_stale_after!("cell pixel size", |key: &mut CoverRequestKey| key
        .cell_pixel_size =
        CellPixelSize::new(9, 16).unwrap());
    assert_stale_after!("request serial", |key: &mut CoverRequestKey| key.serial +=
        1);
}

#[test]
fn t003_dimensions_and_decoded_rgba_obey_source_and_output_limits() {
    assert_eq!(
        CoverDimensions::new(8192, 512).validate_source(),
        Ok(MAX_SOURCE_PIXELS)
    );
    assert_eq!(
        CoverDimensions::new(0, 1).validate_source(),
        Err(DimensionError::Empty)
    );
    assert_eq!(
        CoverDimensions::new(8193, 1).validate_source(),
        Err(DimensionError::EdgeLimit)
    );
    assert_eq!(
        CoverDimensions::new(2049, 2048).validate_source(),
        Err(DimensionError::PixelLimit)
    );
    assert_eq!(
        CoverDimensions::new(1024, 1024).output_rgba_bytes(),
        Ok(MAX_RGBA_BYTES)
    );
    assert_eq!(
        CoverDimensions::new(1025, 1).output_rgba_bytes(),
        Err(DimensionError::EdgeLimit)
    );

    let valid = DecodedCover {
        source_dimensions: CoverDimensions::new(2048, 2048),
        output_dimensions: CoverDimensions::new(2, 2),
        rgba: vec![255; 16],
        worker_reservation: 4 * super::MIB,
    };
    assert_eq!(valid.validate(), Ok(()));

    let wrong_length = DecodedCover {
        source_dimensions: valid.source_dimensions,
        output_dimensions: valid.output_dimensions,
        rgba: vec![0; 15],
        worker_reservation: valid.worker_reservation,
    };
    assert_eq!(wrong_length.validate(), Err(DecodedCoverError::RgbaLength));

    let mut oversized_rgba = Vec::with_capacity(5);
    oversized_rgba.resize(4, 0);
    let too_much_capacity = DecodedCover {
        source_dimensions: CoverDimensions::new(2, 2),
        output_dimensions: CoverDimensions::new(1, 1),
        rgba: oversized_rgba,
        worker_reservation: 4,
    };
    assert_eq!(
        too_much_capacity.validate(),
        Err(DecodedCoverError::RgbaCapacity)
    );

    let oversized_worker = DecodedCover {
        source_dimensions: CoverDimensions::new(2, 2),
        output_dimensions: CoverDimensions::new(2, 2),
        rgba: vec![0; 16],
        worker_reservation: WORKER_CAPACITY_LIMIT + 1,
    };
    assert_eq!(
        oversized_worker.validate(),
        Err(DecodedCoverError::WorkerReservation)
    );

    let under_reserved_worker = DecodedCover {
        source_dimensions: CoverDimensions::new(2, 2),
        output_dimensions: CoverDimensions::new(2, 2),
        rgba: vec![0; 16],
        worker_reservation: 15,
    };
    assert_eq!(
        under_reserved_worker.validate(),
        Err(DecodedCoverError::WorkerReservation)
    );
}

#[test]
fn t003_sixel_metadata_accounts_quantizer_and_cache_capacity() {
    let quantizer = QuantizerStorage::for_dimensions(CoverDimensions::new(1024, 1024))
        .expect("bounded output canvas");
    assert_eq!(quantizer.histogram_entries, HISTOGRAM_ENTRIES);
    assert_eq!(quantizer.histogram_bytes(), Some(HISTOGRAM_ENTRIES * 4));
    assert_eq!(quantizer.pixel_index_capacity, MAX_QUANTIZER_PIXELS);
    assert_eq!(
        QuantizerStorage::for_dimensions(CoverDimensions::new(1025, 1)),
        Err(DimensionError::EdgeLimit)
    );

    let frame = test_frame(test_key(1));
    assert_eq!(frame.encoded_sixel.as_slice(), [0x90, 0x9c]);
    assert_eq!(frame.rgba_capacity(), 2 * super::MIB);
    assert_eq!(
        frame.cache_weight,
        2 * super::MIB + frame.encoded_sixel.capacity()
    );
    assert!(frame.cache_weight <= CACHE_CAPACITY_LIMIT);

    assert!(matches!(
        SixelFrame::new(
            test_key(1),
            test_viewport(),
            CoverDimensions::new(2, 2),
            vec![0],
            MAX_RGBA_BYTES + 1,
            quantizer,
        ),
        Err(super::SixelFrameError::RgbaLimit)
    ));
    assert!(matches!(
        SixelFrame::new(
            test_key(1),
            test_viewport(),
            CoverDimensions::new(2, 2),
            vec![0],
            1,
            QuantizerStorage {
                histogram_entries: HISTOGRAM_ENTRIES - 1,
                pixel_index_capacity: 1,
            },
        ),
        Err(super::SixelFrameError::QuantizerLimit)
    ));
}

#[test]
fn t003_display_state_rejects_stale_results_and_invalidates_ready_frames() {
    let mut display = CoverDisplayState::empty();
    assert_eq!(display.request_serial(), 0);
    display
        .begin_loading(test_key(1), CoverLoadingStatus::ReadingSource)
        .unwrap();
    let current_key = match &display {
        CoverDisplayState::Loading { key, .. } => key.clone(),
        state => panic!("expected Loading, got {state:?}"),
    };
    assert_eq!(current_key.serial, 1);

    let mut stale_key = current_key.clone();
    stale_key.serial += 1;
    assert!(!display.accept_frame(test_frame(stale_key)));
    assert!(display.accept_frame(test_frame(current_key.clone())));
    assert!(matches!(&display, CoverDisplayState::Ready { .. }));

    display.invalidate().unwrap();
    assert!(matches!(
        &display,
        CoverDisplayState::Empty { request_serial: 2 }
    ));
    assert!(!display.accept_frame(test_frame(current_key)));
}

#[test]
fn t003_display_state_tracks_unavailable_and_checks_serial_overflow() {
    let mut display = CoverDisplayState::empty();
    display
        .begin_loading(test_key(2), CoverLoadingStatus::WaitingForCapability)
        .unwrap();
    let current_key = match &display {
        CoverDisplayState::Loading { key, .. } => key.clone(),
        state => panic!("expected Loading, got {state:?}"),
    };
    let mut stale_key = current_key.clone();
    stale_key.serial += 1;
    assert!(!display.mark_unavailable(&stale_key, CoverUnavailableReason::CapabilityUnavailable));
    assert!(display.mark_unavailable(&current_key, CoverUnavailableReason::CapabilityUnavailable));
    assert!(matches!(
        &display,
        CoverDisplayState::Unavailable {
            reason: CoverUnavailableReason::CapabilityUnavailable,
            ..
        }
    ));

    let mut exhausted = CoverDisplayState::Empty {
        request_serial: u64::MAX,
    };
    assert_eq!(
        exhausted.invalidate(),
        Err(DisplayTransitionError::SerialOverflow)
    );
    assert_eq!(exhausted.request_serial(), u64::MAX);
}
