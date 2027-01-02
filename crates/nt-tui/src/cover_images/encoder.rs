// Bounded deterministic RGB555 quantizer and Sixel encoder for P02-T20-T006.
//
// Pre-reserves the complete worst-case histogram (32,768 u32 bins = 128 KiB),
// pixel-index plane (<= 1 MiB), and DCS/RLE Sixel byte buffer (<= 8 MiB) in
// `MemoryLedger.worker_reserved` before heap allocation, never calls `icy_sixel`
// or unbounded `String` growth, and releases all transient reservations on
// error or completion.

use super::{
    CoverDimensions, CoverRequestKey, CoverUnavailableReason, DecodedCover, DecodedCoverError,
    DimensionError, HISTOGRAM_ENTRIES, ImageProtocol, MAX_SIXEL_BYTES, MemoryLedger,
    QuantizerStorage, ResourceLimitError, SixelFrame, SixelFrameError, ViewportRect,
    WORKER_CAPACITY_LIMIT,
};

const MAX_SIXEL_COLORS: usize = 256;
const SIXEL_COLOR_TIERS: [usize; 4] = [256, 128, 64, 32];
const SIXEL_HEADER_BOUND_BYTES: usize = 24;
const SIXEL_PALETTE_ENTRY_BOUND_BYTES: usize = 17;
const SIXEL_COLOR_SELECTOR_BOUND_BYTES: usize = 4;
const SIXEL_TRAILER_BOUND_BYTES: usize = 2;

/// Checked worst-case reservation record computed before encoding begins.
#[allow(dead_code)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct EncoderBound {
    pub(crate) quantizer_bytes: usize,
    pub(crate) encoded_capacity_bytes: usize,
    pub(crate) total_additional_bytes: usize,
    pub(crate) quantizer_storage: QuantizerStorage,
    pub(crate) max_output_bytes: usize,
    pub(crate) max_colors: usize,
}

/// Validated encoded Sixel frame plus the held output capacity reservation.
#[allow(dead_code)]
#[derive(Debug, Eq, PartialEq)]
pub(crate) struct EncodeOutcome {
    pub(crate) frame: SixelFrame,
    pub(crate) worker_reservation: usize,
}

impl EncodeOutcome {
    /// Releases the encoded-buffer reservation still held in `MemoryLedger.worker_reserved`.
    #[allow(dead_code)]
    pub(crate) fn release_worker_reservation(
        &self,
        ledger: &mut MemoryLedger,
    ) -> Result<(), ResourceLimitError> {
        ledger.release_worker(self.worker_reservation)
    }
}

/// Typed failure returned by preflight or bounded Sixel encoding.
#[allow(dead_code)]
#[derive(Debug, Eq, PartialEq)]
pub(crate) enum EncodeError {
    InvalidDecodedCover(DecodedCoverError),
    Dimensions(DimensionError),
    WorkerBudgetExceeded { required: usize, remaining: usize },
    BudgetOverflow,
    AllocationFailed,
    EncodeLimit,
    FrameValidation(SixelFrameError),
}

impl EncodeError {
    /// Maps encoder failures to the shared unavailable status enum.
    #[allow(dead_code)]
    pub(crate) const fn unavailable_reason(&self) -> CoverUnavailableReason {
        match self {
            Self::InvalidDecodedCover(_) | Self::Dimensions(_) => {
                CoverUnavailableReason::DecodeFailure
            }
            Self::WorkerBudgetExceeded { .. } | Self::BudgetOverflow | Self::AllocationFailed => {
                CoverUnavailableReason::WorkerLimit
            }
            Self::EncodeLimit | Self::FrameValidation(_) => CoverUnavailableReason::EncodeLimit,
        }
    }
}

/// Computes the exact worst-case quantizer and Sixel output memory bound.
const fn dither_scratch_bytes(width: usize) -> Option<usize> {
    let Some(row_channels) = width.checked_mul(2) else {
        return None;
    };
    let Some(slots) = row_channels.checked_mul(3) else {
        return None;
    };
    slots.checked_mul(std::mem::size_of::<i16>())
}

fn encoder_bound_bytes_for_colors(
    dimensions: CoverDimensions,
    max_colors: usize,
) -> Result<EncoderBound, EncodeError> {
    let quantizer_storage =
        QuantizerStorage::for_dimensions(dimensions).map_err(EncodeError::Dimensions)?;
    let histogram_bytes = quantizer_storage
        .histogram_bytes()
        .ok_or(EncodeError::BudgetOverflow)?;
    let width = usize::try_from(dimensions.width).map_err(|_| EncodeError::BudgetOverflow)?;
    let height = usize::try_from(dimensions.height).map_err(|_| EncodeError::BudgetOverflow)?;
    let dither_bytes = dither_scratch_bytes(width).ok_or(EncodeError::BudgetOverflow)?;
    let quantizer_bytes = histogram_bytes
        .checked_add(quantizer_storage.pixel_index_capacity)
        .and_then(|v| v.checked_add(dither_bytes))
        .ok_or(EncodeError::BudgetOverflow)?;

    let bands = height.div_ceil(6);
    let color_pass_bytes = SIXEL_COLOR_SELECTOR_BOUND_BYTES
        .checked_add(width)
        .and_then(|v| v.checked_add(1))
        .ok_or(EncodeError::BudgetOverflow)?;
    let per_band_bytes = max_colors
        .checked_mul(color_pass_bytes)
        .and_then(|v| v.checked_add(1))
        .ok_or(EncodeError::BudgetOverflow)?;
    let encoded_capacity_bytes = SIXEL_HEADER_BOUND_BYTES
        .checked_add(
            max_colors
                .checked_mul(SIXEL_PALETTE_ENTRY_BOUND_BYTES)
                .ok_or(EncodeError::BudgetOverflow)?,
        )
        .and_then(|v| v.checked_add(bands.checked_mul(per_band_bytes)?))
        .and_then(|v| v.checked_add(SIXEL_TRAILER_BOUND_BYTES))
        .ok_or(EncodeError::BudgetOverflow)?;

    if encoded_capacity_bytes > MAX_SIXEL_BYTES {
        return Err(EncodeError::EncodeLimit);
    }

    let total_additional_bytes = quantizer_bytes
        .checked_add(encoded_capacity_bytes)
        .ok_or(EncodeError::BudgetOverflow)?;

    Ok(EncoderBound {
        quantizer_bytes,
        encoded_capacity_bytes,
        total_additional_bytes,
        quantizer_storage,
        max_output_bytes: encoded_capacity_bytes,
        max_colors,
    })
}

fn encoder_bound_bytes_within(
    dimensions: CoverDimensions,
    max_worker_budget: usize,
) -> Result<EncoderBound, EncodeError> {
    let mut lowest_fitting_encode: Option<EncoderBound> = None;
    for max_colors in SIXEL_COLOR_TIERS {
        match encoder_bound_bytes_for_colors(dimensions, max_colors) {
            Ok(bound) => {
                if bound.total_additional_bytes <= max_worker_budget {
                    return Ok(bound);
                }
                lowest_fitting_encode = Some(bound);
            }
            Err(EncodeError::EncodeLimit) => continue,
            Err(err) => return Err(err),
        }
    }
    if let Some(bound) = lowest_fitting_encode {
        return Err(EncodeError::WorkerBudgetExceeded {
            required: bound.total_additional_bytes,
            remaining: max_worker_budget,
        });
    }
    Err(EncodeError::EncodeLimit)
}

#[allow(dead_code)]
pub(crate) fn encoder_bound_bytes(
    dimensions: CoverDimensions,
) -> Result<EncoderBound, EncodeError> {
    encoder_bound_bytes_within(dimensions, WORKER_CAPACITY_LIMIT)
}

/// Encodes `decoded` as a bounded PNG payload wrapped in Kitty Graphics Protocol
/// APC chunks (`a=T,t=d,f=100,i=1,C=1,q=2`) for Kitty, Ghostty, and WezTerm.
pub(crate) fn encode_kitty_frame(
    request_key: CoverRequestKey,
    viewport_rectangle: ViewportRect,
    decoded: &DecodedCover,
    ledger: &mut MemoryLedger,
) -> Result<EncodeOutcome, EncodeError> {
    decoded
        .validate()
        .map_err(EncodeError::InvalidDecodedCover)?;
    let quantizer_storage = QuantizerStorage::for_dimensions(decoded.output_dimensions)
        .map_err(EncodeError::Dimensions)?;
    let remaining = WORKER_CAPACITY_LIMIT.saturating_sub(ledger.worker_reserved);
    // Reserve worst-case PNG budget (max raw RGBA + small header) capped by MAX_SIXEL_BYTES.
    let max_png_bytes = (MAX_SIXEL_BYTES * 3 / 4).saturating_sub(4096);
    let mut png_writer = BoundedVecWriter::new(max_png_bytes.min(remaining));
    {
        let mut encoder = png::Encoder::new(
            &mut png_writer,
            decoded.output_dimensions.width,
            decoded.output_dimensions.height,
        );
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_compression(png::Compression::Fast);
        let mut writer = encoder
            .write_header()
            .map_err(|_| EncodeError::EncodeLimit)?;
        writer
            .write_image_data(&decoded.rgba)
            .map_err(|_| EncodeError::EncodeLimit)?;
        writer.finish().map_err(|_| EncodeError::EncodeLimit)?;
    }
    let png_bytes = png_writer.into_inner();
    let encoded = build_kitty_graphics_chunks(&png_bytes)?;
    drop(png_bytes);

    let cap = encoded.capacity();
    if cap > MAX_SIXEL_BYTES {
        return Err(EncodeError::EncodeLimit);
    }
    match ledger.reserve_worker(cap) {
        Ok(()) => {}
        Err(ResourceLimitError::Overflow) => return Err(EncodeError::BudgetOverflow),
        Err(ResourceLimitError::Exceeded | ResourceLimitError::Underflow) => {
            return Err(EncodeError::WorkerBudgetExceeded {
                required: cap,
                remaining,
            });
        }
    }

    let rgba_cap = decoded.rgba.capacity();
    match SixelFrame::with_protocol(
        request_key,
        viewport_rectangle,
        decoded.output_dimensions,
        encoded,
        rgba_cap,
        quantizer_storage,
        ImageProtocol::Kitty,
    ) {
        Ok(frame) => Ok(EncodeOutcome {
            frame,
            worker_reservation: cap,
        }),
        Err(err) => {
            let _ = ledger.release_worker(cap);
            Err(EncodeError::FrameValidation(err))
        }
    }
}

struct BoundedVecWriter {
    buf: Vec<u8>,
    limit: usize,
}

impl BoundedVecWriter {
    fn new(limit: usize) -> Self {
        Self {
            buf: Vec::new(),
            limit,
        }
    }

    fn into_inner(self) -> Vec<u8> {
        self.buf
    }
}

impl std::io::Write for BoundedVecWriter {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        if self.buf.len().saturating_add(data.len()) > self.limit {
            return Err(std::io::Error::other("kitty PNG buffer limit exceeded"));
        }
        self.buf.extend_from_slice(data);
        Ok(data.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn build_kitty_graphics_chunks(png_bytes: &[u8]) -> Result<Vec<u8>, EncodeError> {
    const CHUNK_LEN: usize = 4096;
    const HEADER_FIRST: &[u8] = b"\x1b_Ga=T,t=d,f=100,i=1,C=1,q=2";
    let b64 = encode_base64(png_bytes);
    let chunk_count = b64.len().div_ceil(CHUNK_LEN).max(1);
    let est = b64
        .len()
        .checked_add(chunk_count.saturating_mul(48))
        .ok_or(EncodeError::BudgetOverflow)?;
    if est > MAX_SIXEL_BYTES {
        return Err(EncodeError::EncodeLimit);
    }

    let mut out = Vec::new();
    out.try_reserve_exact(est)
        .map_err(|_| EncodeError::AllocationFailed)?;

    if b64.len() <= CHUNK_LEN {
        out.extend_from_slice(HEADER_FIRST);
        out.push(b';');
        out.extend_from_slice(&b64);
        out.extend_from_slice(b"\x1b\\");
    } else {
        for (idx, chunk) in b64.chunks(CHUNK_LEN).enumerate() {
            let is_last = idx + 1 == chunk_count;
            if idx == 0 {
                out.extend_from_slice(HEADER_FIRST);
                out.extend_from_slice(b",m=1;");
            } else if is_last {
                out.extend_from_slice(b"\x1b_Gm=0;");
            } else {
                out.extend_from_slice(b"\x1b_Gm=1;");
            }
            out.extend_from_slice(chunk);
            out.extend_from_slice(b"\x1b\\");
        }
    }

    if out.capacity() > MAX_SIXEL_BYTES {
        return Err(EncodeError::EncodeLimit);
    }
    Ok(out)
}

fn encode_base64(input: &[u8]) -> Vec<u8> {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = Vec::with_capacity(input.len().div_ceil(3) * 4);
    let (chunks, remainder) = input.as_chunks::<3>();
    for chunk in chunks {
        let n = (u32::from(chunk[0]) << 16) | (u32::from(chunk[1]) << 8) | u32::from(chunk[2]);
        out.push(TABLE[((n >> 18) & 0x3f) as usize]);
        out.push(TABLE[((n >> 12) & 0x3f) as usize]);
        out.push(TABLE[((n >> 6) & 0x3f) as usize]);
        out.push(TABLE[(n & 0x3f) as usize]);
    }
    match remainder {
        [a] => {
            let n = u32::from(*a) << 16;
            out.push(TABLE[((n >> 18) & 0x3f) as usize]);
            out.push(TABLE[((n >> 12) & 0x3f) as usize]);
            out.push(b'=');
            out.push(b'=');
        }
        [a, b] => {
            let n = (u32::from(*a) << 16) | (u32::from(*b) << 8);
            out.push(TABLE[((n >> 18) & 0x3f) as usize]);
            out.push(TABLE[((n >> 12) & 0x3f) as usize]);
            out.push(TABLE[((n >> 6) & 0x3f) as usize]);
            out.push(b'=');
        }
        _ => {}
    }
    out
}

/// Quantizes `decoded` to `<= 256` colors (adapting down dynamically under size/budget ceilings)
/// with bounded Floyd-Steinberg dithering and emits a transparent-mode (`P2=1`) Sixel payload.
#[allow(dead_code)]
pub(crate) fn encode_sixel_frame(
    request_key: CoverRequestKey,
    viewport_rectangle: ViewportRect,
    decoded: &DecodedCover,
    ledger: &mut MemoryLedger,
) -> Result<EncodeOutcome, EncodeError> {
    encode_sixel_frame_with_cap(request_key, viewport_rectangle, decoded, ledger, None)
}

fn encode_sixel_frame_with_cap(
    request_key: CoverRequestKey,
    viewport_rectangle: ViewportRect,
    decoded: &DecodedCover,
    ledger: &mut MemoryLedger,
    write_limit_override: Option<usize>,
) -> Result<EncodeOutcome, EncodeError> {
    decoded
        .validate()
        .map_err(EncodeError::InvalidDecodedCover)?;
    let remaining = WORKER_CAPACITY_LIMIT.saturating_sub(ledger.worker_reserved);
    let bound = encoder_bound_bytes_within(decoded.output_dimensions, remaining)?;

    if bound.total_additional_bytes > remaining {
        return Err(EncodeError::WorkerBudgetExceeded {
            required: bound.total_additional_bytes,
            remaining,
        });
    }

    match ledger.reserve_worker(bound.total_additional_bytes) {
        Ok(()) => {}
        Err(ResourceLimitError::Overflow) => return Err(EncodeError::BudgetOverflow),
        Err(ResourceLimitError::Exceeded | ResourceLimitError::Underflow) => {
            return Err(EncodeError::WorkerBudgetExceeded {
                required: bound.total_additional_bytes,
                remaining,
            });
        }
    }

    let rgba_cap = decoded.rgba.capacity();
    let result = encode_admitted(
        request_key,
        viewport_rectangle,
        decoded,
        &bound,
        rgba_cap,
        write_limit_override.unwrap_or(bound.encoded_capacity_bytes),
    );

    match result {
        Ok(frame) => {
            // Transient quantizer tables are dropped before return; keep only
            // the returned Sixel vector capacity reserved in worker_reserved.
            let _ = ledger.release_worker(bound.quantizer_bytes);
            let cap = frame.encoded_sixel.capacity();
            if cap < bound.encoded_capacity_bytes {
                let _ = ledger.release_worker(bound.encoded_capacity_bytes - cap);
            }
            Ok(EncodeOutcome {
                frame,
                worker_reservation: cap,
            })
        }
        Err(err) => {
            let _ = ledger.release_worker(bound.total_additional_bytes);
            Err(err)
        }
    }
}

fn encode_admitted(
    request_key: CoverRequestKey,
    viewport_rectangle: ViewportRect,
    decoded: &DecodedCover,
    bound: &EncoderBound,
    rgba_cap: usize,
    write_limit: usize,
) -> Result<SixelFrame, EncodeError> {
    let pixel_count = bound.quantizer_storage.pixel_index_capacity;
    let width = usize::try_from(decoded.output_dimensions.width)
        .map_err(|_| EncodeError::BudgetOverflow)?;
    let height = usize::try_from(decoded.output_dimensions.height)
        .map_err(|_| EncodeError::BudgetOverflow)?;

    let mut histogram = Vec::<u32>::new();
    histogram
        .try_reserve_exact(HISTOGRAM_ENTRIES)
        .map_err(|_| EncodeError::AllocationFailed)?;
    histogram.resize(HISTOGRAM_ENTRIES, 0);

    let mut indices = Vec::<u8>::new();
    indices
        .try_reserve_exact(pixel_count)
        .map_err(|_| EncodeError::AllocationFailed)?;
    indices.resize(pixel_count, 0);

    let err_len = width.checked_mul(3).ok_or(EncodeError::BudgetOverflow)?;
    let mut curr_err = Vec::<i16>::new();
    curr_err
        .try_reserve_exact(err_len)
        .map_err(|_| EncodeError::AllocationFailed)?;
    curr_err.resize(err_len, 0);

    let mut next_err = Vec::<i16>::new();
    next_err
        .try_reserve_exact(err_len)
        .map_err(|_| EncodeError::AllocationFailed)?;
    next_err.resize(err_len, 0);

    let mut encoded = Vec::<u8>::new();
    encoded
        .try_reserve_exact(bound.encoded_capacity_bytes)
        .map_err(|_| EncodeError::AllocationFailed)?;
    if encoded.capacity() > MAX_SIXEL_BYTES {
        return Err(EncodeError::EncodeLimit);
    }

    let matte = request_key.matte_rgb;
    for px in decoded.rgba.as_chunks::<4>().0 {
        if px[3] > 0 {
            let bin = rgb555_bin(composite_over_matte(px[0], px[1], px[2], px[3], matte));
            histogram[bin] = histogram[bin].saturating_add(1);
        }
    }

    let max_colors = bound.max_colors.clamp(1, MAX_SIXEL_COLORS);
    let (palette, palette_len) = quantize_rgb555(&histogram, max_colors, matte);
    let active_palette = &palette[..palette_len];

    for y in 0..height {
        if y > 0 {
            std::mem::swap(&mut curr_err, &mut next_err);
            next_err.fill(0);
        }
        let row_offset = y * width;
        for x in 0..width {
            let px_idx = row_offset + x;
            let p = &decoded.rgba[px_idx * 4..px_idx * 4 + 4];
            if p[3] == 0 {
                indices[px_idx] = 0;
                continue;
            }
            let (br, bg, bb) = composite_over_matte(p[0], p[1], p[2], p[3], matte);
            let rr = (i16::from(br) + div16_round(curr_err[x * 3])).clamp(0, 255) as u8;
            let gg = (i16::from(bg) + div16_round(curr_err[x * 3 + 1])).clamp(0, 255) as u8;
            let bb = (i16::from(bb) + div16_round(curr_err[x * 3 + 2])).clamp(0, 255) as u8;

            let best_idx = nearest_palette_index((rr, gg, bb), active_palette);
            indices[px_idx] = best_idx as u8;
            let (pr, pg, pb) = active_palette[best_idx];

            let errs = [
                i16::from(rr) - i16::from(pr),
                i16::from(gg) - i16::from(pg),
                i16::from(bb) - i16::from(pb),
            ];
            if errs[0] != 0 || errs[1] != 0 || errs[2] != 0 {
                if x + 1 < width {
                    for c in 0..3 {
                        let dst = &mut curr_err[(x + 1) * 3 + c];
                        *dst = dst.saturating_add(errs[c] * 7);
                    }
                }
                if y + 1 < height {
                    if x > 0 {
                        for c in 0..3 {
                            let dst = &mut next_err[(x - 1) * 3 + c];
                            *dst = dst.saturating_add(errs[c] * 3);
                        }
                    }
                    for c in 0..3 {
                        let dst = &mut next_err[x * 3 + c];
                        *dst = dst.saturating_add(errs[c] * 5);
                    }
                    if x + 1 < width {
                        for c in 0..3 {
                            let dst = &mut next_err[(x + 1) * 3 + c];
                            *dst = dst.saturating_add(errs[c]);
                        }
                    }
                }
            }
        }
    }

    let capped_limit = write_limit.min(encoded.capacity()).min(MAX_SIXEL_BYTES);
    write_sixel_payload(
        &mut encoded,
        capped_limit,
        width,
        height,
        active_palette,
        &decoded.rgba,
        &indices,
    )?;

    SixelFrame::new(
        request_key,
        viewport_rectangle,
        decoded.output_dimensions,
        encoded,
        rgba_cap,
        bound.quantizer_storage,
    )
    .map_err(EncodeError::FrameValidation)
}

#[inline]
const fn div16_round(v: i16) -> i16 {
    if v >= 0 { (v + 8) / 16 } else { (v - 8) / 16 }
}

fn nearest_palette_index(rgb: (u8, u8, u8), palette: &[(u8, u8, u8)]) -> usize {
    let mut best_idx = 0usize;
    let mut best_dist = u32::MAX;
    let r8 = i32::from(rgb.0);
    let g8 = i32::from(rgb.1);
    let b8 = i32::from(rgb.2);
    for (idx, &(pr, pg, pb)) in palette.iter().enumerate() {
        let dr = r8 - i32::from(pr);
        let dg = g8 - i32::from(pg);
        let db = b8 - i32::from(pb);
        let dist = (dr * dr + dg * dg + db * db) as u32;
        if dist < best_dist {
            best_dist = dist;
            best_idx = idx;
            if dist == 0 {
                break;
            }
        }
    }
    best_idx
}

const fn composite_over_matte(r: u8, g: u8, b: u8, a: u8, matte: (u8, u8, u8)) -> (u8, u8, u8) {
    if a == 255 {
        (r, g, b)
    } else if a == 0 {
        matte
    } else {
        let a16 = a as u16;
        let inv = 255 - a16;
        (
            ((r as u16 * a16 + matte.0 as u16 * inv + 127) / 255) as u8,
            ((g as u16 * a16 + matte.1 as u16 * inv + 127) / 255) as u8,
            ((b as u16 * a16 + matte.2 as u16 * inv + 127) / 255) as u8,
        )
    }
}

const fn rgb555_bin(rgb: (u8, u8, u8)) -> usize {
    (((rgb.0 as usize) >> 3) << 10) | (((rgb.1 as usize) >> 3) << 5) | ((rgb.2 as usize) >> 3)
}

const fn bin_to_rgb8(r5: usize, g5: usize, b5: usize) -> (u8, u8, u8) {
    (
        ((r5 << 3) | (r5 >> 2)) as u8,
        ((g5 << 3) | (g5 >> 2)) as u8,
        ((b5 << 3) | (b5 >> 2)) as u8,
    )
}

#[derive(Clone, Copy)]
struct ColorBox {
    r_min: u8,
    r_max: u8,
    g_min: u8,
    g_max: u8,
    b_min: u8,
    b_max: u8,
    total_pixels: u64,
    active_bins: usize,
}

impl ColorBox {
    const fn empty() -> Self {
        Self {
            r_min: 31,
            r_max: 0,
            g_min: 31,
            g_max: 0,
            b_min: 31,
            b_max: 0,
            total_pixels: 0,
            active_bins: 0,
        }
    }

    const fn max_spread(self) -> u8 {
        if self.active_bins <= 1 {
            return 0;
        }
        let dr = self.r_max - self.r_min;
        let dg = self.g_max - self.g_min;
        let db = self.b_max - self.b_min;
        if dr >= dg && dr >= db {
            dr
        } else if dg >= db {
            dg
        } else {
            db
        }
    }
}

fn shrink_box(
    histogram: &[u32],
    r_lo: u8,
    r_hi: u8,
    g_lo: u8,
    g_hi: u8,
    b_lo: u8,
    b_hi: u8,
) -> ColorBox {
    let mut b = ColorBox::empty();
    for r in usize::from(r_lo)..=usize::from(r_hi) {
        let r_base = r << 10;
        for g in usize::from(g_lo)..=usize::from(g_hi) {
            let rg_base = r_base | (g << 5);
            for bl in usize::from(b_lo)..=usize::from(b_hi) {
                let count = histogram[rg_base | bl];
                if count > 0 {
                    b.r_min = b.r_min.min(r as u8);
                    b.r_max = b.r_max.max(r as u8);
                    b.g_min = b.g_min.min(g as u8);
                    b.g_max = b.g_max.max(g as u8);
                    b.b_min = b.b_min.min(bl as u8);
                    b.b_max = b.b_max.max(bl as u8);
                    b.total_pixels += u64::from(count);
                    b.active_bins += 1;
                }
            }
        }
    }
    b
}

fn split_box(histogram: &[u32], src: ColorBox) -> Option<(ColorBox, ColorBox)> {
    if src.active_bins <= 1 {
        return None;
    }
    let dr = src.r_max - src.r_min;
    let dg = src.g_max - src.g_min;
    let db = src.b_max - src.b_min;
    let axis = if dr >= dg && dr >= db {
        0u8
    } else if dg >= db {
        1u8
    } else {
        2u8
    };
    let (lo, hi) = match axis {
        0 => (src.r_min, src.r_max),
        1 => (src.g_min, src.g_max),
        _ => (src.b_min, src.b_max),
    };
    if lo >= hi {
        return None;
    }

    let mut slices = [0u64; 32];
    for r in usize::from(src.r_min)..=usize::from(src.r_max) {
        let r_base = r << 10;
        for g in usize::from(src.g_min)..=usize::from(src.g_max) {
            let rg_base = r_base | (g << 5);
            for bl in usize::from(src.b_min)..=usize::from(src.b_max) {
                let count = histogram[rg_base | bl];
                if count > 0 {
                    let bucket = match axis {
                        0 => r,
                        1 => g,
                        _ => bl,
                    };
                    slices[bucket] += u64::from(count);
                }
            }
        }
    }

    let target = src.total_pixels / 2;
    let mut cumulative = 0u64;
    let mut split_at = lo;
    for plane in lo..hi {
        cumulative += slices[usize::from(plane)];
        split_at = plane;
        if cumulative >= target {
            break;
        }
    }

    let (left, right) = match axis {
        0 => (
            shrink_box(
                histogram, src.r_min, split_at, src.g_min, src.g_max, src.b_min, src.b_max,
            ),
            shrink_box(
                histogram,
                split_at + 1,
                src.r_max,
                src.g_min,
                src.g_max,
                src.b_min,
                src.b_max,
            ),
        ),
        1 => (
            shrink_box(
                histogram, src.r_min, src.r_max, src.g_min, split_at, src.b_min, src.b_max,
            ),
            shrink_box(
                histogram,
                src.r_min,
                src.r_max,
                split_at + 1,
                src.g_max,
                src.b_min,
                src.b_max,
            ),
        ),
        _ => (
            shrink_box(
                histogram, src.r_min, src.r_max, src.g_min, src.g_max, src.b_min, split_at,
            ),
            shrink_box(
                histogram,
                src.r_min,
                src.r_max,
                src.g_min,
                src.g_max,
                split_at + 1,
                src.b_max,
            ),
        ),
    };

    if left.active_bins == 0 || right.active_bins == 0 {
        None
    } else {
        Some((left, right))
    }
}

fn box_average_rgb(histogram: &[u32], b: ColorBox) -> (u8, u8, u8) {
    let mut r_sum = 0u64;
    let mut g_sum = 0u64;
    let mut b_sum = 0u64;
    let mut count_sum = 0u64;
    for r in usize::from(b.r_min)..=usize::from(b.r_max) {
        let r_base = r << 10;
        for g in usize::from(b.g_min)..=usize::from(b.g_max) {
            let rg_base = r_base | (g << 5);
            for bl in usize::from(b.b_min)..=usize::from(b.b_max) {
                let count = u64::from(histogram[rg_base | bl]);
                if count > 0 {
                    let (r8, g8, b8) = bin_to_rgb8(r, g, bl);
                    r_sum += u64::from(r8) * count;
                    g_sum += u64::from(g8) * count;
                    b_sum += u64::from(b8) * count;
                    count_sum += count;
                }
            }
        }
    }
    if count_sum == 0 {
        return (0, 0, 0);
    }
    (
        ((r_sum + count_sum / 2) / count_sum) as u8,
        ((g_sum + count_sum / 2) / count_sum) as u8,
        ((b_sum + count_sum / 2) / count_sum) as u8,
    )
}

fn quantize_rgb555(
    histogram: &[u32],
    max_colors: usize,
    matte_rgb: (u8, u8, u8),
) -> ([(u8, u8, u8); MAX_SIXEL_COLORS], usize) {
    let mut boxes = [ColorBox::empty(); MAX_SIXEL_COLORS];
    let root = shrink_box(histogram, 0, 31, 0, 31, 0, 31);
    if root.active_bins == 0 {
        return ([matte_rgb; MAX_SIXEL_COLORS], 1);
    }
    boxes[0] = root;
    let mut box_count = 1usize;
    let limit = max_colors.clamp(1, MAX_SIXEL_COLORS);

    while box_count < limit {
        let mut best_idx = None;
        let mut best_score = 0u64;
        for (idx, item) in boxes[..box_count].iter().enumerate() {
            let spread = u64::from(item.max_spread());
            if spread == 0 {
                continue;
            }
            let score = item.total_pixels.saturating_mul(spread);
            if best_idx.is_none() || score > best_score {
                best_idx = Some(idx);
                best_score = score;
            }
        }
        let Some(target_idx) = best_idx else {
            break;
        };
        let Some((left, right)) = split_box(histogram, boxes[target_idx]) else {
            break;
        };
        boxes[target_idx] = left;
        boxes[box_count] = right;
        box_count += 1;
    }

    let mut palette = [matte_rgb; MAX_SIXEL_COLORS];
    for (idx, b) in boxes[..box_count].iter().enumerate() {
        palette[idx] = box_average_rgb(histogram, *b);
    }

    (palette, box_count)
}

struct BoundedSixelWriter<'a> {
    buf: &'a mut Vec<u8>,
    limit: usize,
}

impl<'a> BoundedSixelWriter<'a> {
    fn new(buf: &'a mut Vec<u8>, limit: usize) -> Self {
        Self { buf, limit }
    }

    fn push_byte(&mut self, byte: u8) -> Result<(), EncodeError> {
        if self.buf.len() >= self.limit {
            return Err(EncodeError::EncodeLimit);
        }
        self.buf.push(byte);
        Ok(())
    }

    fn push_bytes(&mut self, bytes: &[u8]) -> Result<(), EncodeError> {
        let next_len = self
            .buf
            .len()
            .checked_add(bytes.len())
            .ok_or(EncodeError::EncodeLimit)?;
        if next_len > self.limit {
            return Err(EncodeError::EncodeLimit);
        }
        self.buf.extend_from_slice(bytes);
        Ok(())
    }

    fn write_fmt(&mut self, args: std::fmt::Arguments<'_>) -> Result<(), EncodeError> {
        struct Adapter<'w, 'b> {
            inner: &'w mut BoundedSixelWriter<'b>,
            failed: bool,
        }
        impl std::fmt::Write for Adapter<'_, '_> {
            fn write_str(&mut self, data: &str) -> std::fmt::Result {
                if self.inner.push_bytes(data.as_bytes()).is_err() {
                    self.failed = true;
                    return Err(std::fmt::Error);
                }
                Ok(())
            }
        }
        let mut adapter = Adapter {
            inner: self,
            failed: false,
        };
        if std::fmt::write(&mut adapter, args).is_err() || adapter.failed {
            return Err(EncodeError::EncodeLimit);
        }
        Ok(())
    }
}

fn write_sixel_payload(
    encoded: &mut Vec<u8>,
    limit: usize,
    width: usize,
    height: usize,
    palette: &[(u8, u8, u8)],
    rgba: &[u8],
    indices: &[u8],
) -> Result<(), EncodeError> {
    let mut writer = BoundedSixelWriter::new(encoded, limit);
    writer.write_fmt(format_args!("\x1bP0;1q\"1;1;{width};{height}"))?;

    for (idx, &(r, g, b)) in palette.iter().enumerate() {
        let rp = (u16::from(r) * 100 + 127) / 255;
        let gp = (u16::from(g) * 100 + 127) / 255;
        let bp = (u16::from(b) * 100 + 127) / 255;
        writer.write_fmt(format_args!("#{idx};2;{rp};{gp};{bp}"))?;
    }

    let mut band_y = 0usize;
    while band_y < height {
        let band_rows = (height - band_y).min(6);
        let mut active_mask = [0u64; 4];
        for row_off in 0..band_rows {
            let row_start = (band_y + row_off) * width;
            for px_idx in row_start..row_start + width {
                if rgba[px_idx * 4 + 3] > 0 {
                    let color_idx = usize::from(indices[px_idx]);
                    active_mask[color_idx >> 6] |= 1u64 << (color_idx & 63);
                }
            }
        }

        let mut first_in_band = true;
        for color_idx in 0..palette.len() {
            if (active_mask[color_idx >> 6] & (1u64 << (color_idx & 63))) == 0 {
                continue;
            }
            let target = color_idx as u8;
            let mut last_nonzero = None;
            for x in (0..width).rev() {
                for row_off in 0..band_rows {
                    let px_idx = (band_y + row_off) * width + x;
                    if rgba[px_idx * 4 + 3] > 0 && indices[px_idx] == target {
                        last_nonzero = Some(x);
                        break;
                    }
                }
                if last_nonzero.is_some() {
                    break;
                }
            }
            let Some(active_end) = last_nonzero else {
                continue;
            };

            if !first_in_band {
                writer.push_byte(b'$')?;
            }
            first_in_band = false;
            writer.write_fmt(format_args!("#{color_idx}"))?;

            let mut run_char = 0u8;
            let mut run_len = 0usize;
            for x in 0..=active_end {
                let mut mask = 0u8;
                for row_off in 0..band_rows {
                    let px_idx = (band_y + row_off) * width + x;
                    if rgba[px_idx * 4 + 3] > 0 && indices[px_idx] == target {
                        mask |= 1u8 << row_off;
                    }
                }
                let ch = 0x3f + mask;
                if run_len == 0 {
                    run_char = ch;
                    run_len = 1;
                } else if ch == run_char {
                    run_len += 1;
                } else {
                    flush_sixel_run(&mut writer, run_char, run_len)?;
                    run_char = ch;
                    run_len = 1;
                }
            }
            if run_len > 0 {
                flush_sixel_run(&mut writer, run_char, run_len)?;
            }
        }

        band_y += 6;
        if band_y < height {
            writer.push_byte(b'-')?;
        }
    }

    writer.push_bytes(b"\x1b\\")
}

fn flush_sixel_run(
    writer: &mut BoundedSixelWriter<'_>,
    ch: u8,
    run_len: usize,
) -> Result<(), EncodeError> {
    if run_len >= 4 {
        writer.write_fmt(format_args!("!{run_len}{}", ch as char))
    } else {
        for _ in 0..run_len {
            writer.push_byte(ch)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::book_reading::{BookImageId, BookReadContext};
    use crate::cover_images::CellPixelSize;
    use crate::{BookVersion, BookWorkspace};
    use nt_application::volume_import::{GenerationId, SeriesId, VolumeId};
    use std::path::PathBuf;

    fn sample_context() -> BookReadContext {
        BookReadContext {
            workspace: BookWorkspace {
                path: PathBuf::from("workspace-test"),
                series: SeriesId::parse("11111111111111111111111111111111").unwrap(),
                generation: GenerationId::parse("g0").unwrap(),
            },
            volume: VolumeId::parse("00000000000000000000000000000001").unwrap(),
            version: BookVersion {
                epub_sha256: [1u8; 32],
                parser_version: "test".to_owned(),
                mapping_version: [2u8; 32],
            },
        }
    }

    fn sample_request() -> (CoverRequestKey, ViewportRect) {
        let viewport = ViewportRect::new(2, 1, 24, 12).expect("non-zero viewport");
        let cell = CellPixelSize::new(8, 16).expect("non-zero cell");
        let key = CoverRequestKey {
            context: sample_context(),
            image: BookImageId(7),
            source_sha256: [9u8; 32],
            source_len: 128,
            viewport,
            cell_pixel_size: cell,
            matte_rgb: (20, 19, 33),
            serial: 3,
        };
        (key, viewport)
    }

    fn gradient_decoded_cover(width: u32, height: u32) -> DecodedCover {
        let pixels = usize::try_from(u64::from(width) * u64::from(height)).expect("pixel count");
        let mut rgba = Vec::new();
        rgba.try_reserve_exact(pixels * 4).expect("rgba reserve");
        for y in 0..height {
            for x in 0..width {
                let r = ((x * 255) / width.max(1)) as u8;
                let g = ((y * 255) / height.max(1)) as u8;
                let b = (((x + y) * 127) / (width + height).max(1)) as u8;
                rgba.extend_from_slice(&[r, g, b, 255]);
            }
        }
        let worker_reservation = rgba.capacity();
        DecodedCover {
            source_dimensions: CoverDimensions::new(width, height),
            output_dimensions: CoverDimensions::new(width, height),
            rgba,
            worker_reservation,
        }
    }

    fn solid_decoded_cover(width: u32, height: u32, palette_seed: usize) -> DecodedCover {
        let pixels = usize::try_from(u64::from(width) * u64::from(height)).expect("pixel count");
        let mut rgba = Vec::new();
        rgba.try_reserve_exact(pixels * 4).expect("rgba reserve");
        for i in 0..pixels {
            let color_idx = i % palette_seed.max(1);
            let r = ((color_idx * 37) % 256) as u8;
            let g = ((color_idx * 73) % 256) as u8;
            let b = ((color_idx * 139) % 256) as u8;
            rgba.extend_from_slice(&[r, g, b, 255]);
        }
        let worker_reservation = rgba.capacity();
        DecodedCover {
            source_dimensions: CoverDimensions::new(width, height),
            output_dimensions: CoverDimensions::new(width, height),
            rgba,
            worker_reservation,
        }
    }

    #[test]
    fn encoder_quantizes_over_32_colors_and_emits_bounded_sixel_without_reallocation() {
        let (key, viewport) = sample_request();
        let decoded = gradient_decoded_cover(64, 32);
        let bound = encoder_bound_bytes(decoded.output_dimensions).expect("bound");
        assert_eq!(bound.max_colors, MAX_SIXEL_COLORS);
        assert!(bound.encoded_capacity_bytes <= MAX_SIXEL_BYTES);
        assert_eq!(bound.quantizer_storage.histogram_entries, HISTOGRAM_ENTRIES);
        assert_eq!(bound.quantizer_storage.pixel_index_capacity, 64 * 32);

        let mut ledger = MemoryLedger::new();
        ledger
            .reserve_worker(decoded.worker_reservation)
            .expect("reserve rgba");
        let outcome = encode_sixel_frame(key.clone(), viewport, &decoded, &mut ledger)
            .expect("encode outcome");

        assert!(
            outcome
                .frame
                .encoded_sixel
                .starts_with(b"\x1bP0;1q\"1;1;64;32")
        );
        assert!(outcome.frame.encoded_sixel.ends_with(b"\x1b\\"));
        assert!(outcome.frame.encoded_sixel.capacity() <= bound.encoded_capacity_bytes);
        assert!(outcome.frame.encoded_sixel.len() <= outcome.frame.encoded_sixel.capacity());

        // Rich gradient preserves >32 colors (up to 256).
        let s = std::str::from_utf8(&outcome.frame.encoded_sixel).expect("ascii sixel");
        let reg_defs = s.matches(";2;").count();
        assert!(
            reg_defs > 32 && reg_defs <= MAX_SIXEL_COLORS,
            "expected 33..=256 palette defs, got {reg_defs}"
        );
        assert_eq!(
            ledger.worker_reserved,
            decoded.worker_reservation + outcome.worker_reservation
        );

        // Deterministic repeat produces identical Sixel bytes.
        let mut ledger2 = MemoryLedger::new();
        ledger2
            .reserve_worker(decoded.worker_reservation)
            .expect("reserve rgba");
        let outcome2 =
            encode_sixel_frame(key, viewport, &decoded, &mut ledger2).expect("repeat encode");
        assert_eq!(outcome.frame.encoded_sixel, outcome2.frame.encoded_sixel);

        outcome
            .release_worker_reservation(&mut ledger)
            .expect("release encoded");
        ledger
            .release_worker(decoded.worker_reservation)
            .expect("release rgba");
        assert_eq!(ledger.worker_reserved, 0);

        outcome2
            .release_worker_reservation(&mut ledger2)
            .expect("release encoded 2");
        ledger2
            .release_worker(decoded.worker_reservation)
            .expect("release rgba 2");
        assert_eq!(ledger2.worker_reserved, 0);
    }

    #[test]
    fn encoder_transparent_alpha_uses_theme_matte_and_p2_transparent_mode() {
        let (mut key, viewport) = sample_request();
        key.matte_rgb = (20, 19, 33);
        let rgba = vec![
            0, 0, 0, 0, // fully transparent (not painted; P2=1 preserves bg)
            200, 100, 50, 128, // half transparent -> blended over (20, 19, 33)
        ];
        let worker_reservation = rgba.capacity();
        let decoded = DecodedCover {
            source_dimensions: CoverDimensions::new(2, 1),
            output_dimensions: CoverDimensions::new(2, 1),
            rgba,
            worker_reservation,
        };
        let mut ledger = MemoryLedger::new();
        ledger
            .reserve_worker(decoded.worker_reservation)
            .expect("reserve rgba");
        let outcome =
            encode_sixel_frame(key, viewport, &decoded, &mut ledger).expect("encode alpha");
        let s = std::str::from_utf8(&outcome.frame.encoded_sixel).expect("ascii");
        assert!(s.starts_with("\x1bP0;1q\"1;1;2;1"));
        assert!(
            s.contains("?@"),
            "pixel 0 should remain unpainted '?' before pixel 1 '@'"
        );
        outcome
            .release_worker_reservation(&mut ledger)
            .expect("release");
        ledger
            .release_worker(decoded.worker_reservation)
            .expect("release rgba");
        assert_eq!(ledger.worker_reserved, 0);
    }

    #[test]
    fn encoder_respects_worker_budget_boundary_and_releases_on_encode_limit() {
        let (key, viewport) = sample_request();
        let decoded = solid_decoded_cover(16, 12, 8);
        let min_bound =
            encoder_bound_bytes_for_colors(decoded.output_dimensions, 32).expect("32-color bound");

        // 1 byte short of minimum 32-color bound -> fail before any allocation, ledger unchanged.
        let mut short_ledger = MemoryLedger::new();
        let pre_reserve = WORKER_CAPACITY_LIMIT - min_bound.total_additional_bytes + 1;
        short_ledger
            .reserve_worker(pre_reserve)
            .expect("pre-reserve");
        let err = encode_sixel_frame(key.clone(), viewport, &decoded, &mut short_ledger)
            .expect_err("must reject 1 byte short");
        assert_eq!(
            err,
            EncodeError::WorkerBudgetExceeded {
                required: min_bound.total_additional_bytes,
                remaining: min_bound.total_additional_bytes - 1,
            }
        );
        assert_eq!(short_ledger.worker_reserved, pre_reserve);

        // Exact fit for 32-color tier at 64 MiB boundary -> dynamically adapts tier & succeeds.
        let mut exact_ledger = MemoryLedger::new();
        let exact_pre = WORKER_CAPACITY_LIMIT - min_bound.total_additional_bytes;
        exact_ledger
            .reserve_worker(exact_pre)
            .expect("exact pre-reserve");
        let ok = encode_sixel_frame(key.clone(), viewport, &decoded, &mut exact_ledger)
            .expect("exact minimum tier boundary must succeed");
        let s = std::str::from_utf8(&ok.frame.encoded_sixel).expect("ascii sixel");
        assert!(s.matches(";2;").count() <= 32);
        ok.release_worker_reservation(&mut exact_ledger)
            .expect("release");
        assert_eq!(exact_ledger.worker_reserved, exact_pre);

        // Simulated write ceiling violation -> EncodeLimit + complete reservation rollback.
        let mut limit_ledger = MemoryLedger::new();
        let limit_err =
            encode_sixel_frame_with_cap(key, viewport, &decoded, &mut limit_ledger, Some(8))
                .expect_err("small write cap must fail");
        assert_eq!(limit_err, EncodeError::EncodeLimit);
        assert_eq!(
            limit_err.unavailable_reason(),
            CoverUnavailableReason::EncodeLimit
        );
        assert_eq!(limit_ledger.worker_reserved, 0);
    }

    #[test]
    fn encoder_max_1024_worst_case_bound_fits_under_max_sixel_bytes() {
        let bound = encoder_bound_bytes(CoverDimensions::new(1024, 1024)).expect("1024x1024 bound");
        assert_eq!(bound.max_colors, 32);
        assert!(bound.encoded_capacity_bytes <= MAX_SIXEL_BYTES);
        assert_eq!(bound.quantizer_storage.histogram_bytes(), Some(131_072));
        assert_eq!(bound.quantizer_storage.pixel_index_capacity, 1_048_576);
        assert!(bound.total_additional_bytes <= 8 * 1024 * 1024);
    }

    #[test]
    fn kitty_encoder_emits_valid_chunked_png_apc_and_tracks_ledger() {
        let width = 64u32;
        let height = 48u32;
        let mut rgba = Vec::with_capacity((width * height * 4) as usize);
        for y in 0..height {
            for x in 0..width {
                rgba.extend_from_slice(&[
                    ((x * 4) & 0xff) as u8,
                    ((y * 5) & 0xff) as u8,
                    (((x ^ y) * 7) & 0xff) as u8,
                    if (x + y) % 11 == 0 { 128 } else { 255 },
                ]);
            }
        }
        let worker_reservation = rgba.capacity();
        let decoded = DecodedCover {
            source_dimensions: CoverDimensions::new(width, height),
            output_dimensions: CoverDimensions::new(width, height),
            rgba,
            worker_reservation,
        };
        let (key, viewport) = sample_request();
        let mut ledger = MemoryLedger::new();
        ledger
            .reserve_worker(decoded.worker_reservation)
            .expect("reserve rgba");
        let outcome =
            encode_kitty_frame(key, viewport, &decoded, &mut ledger).expect("encode kitty PNG");
        assert_eq!(outcome.frame.protocol, ImageProtocol::Kitty);
        assert_eq!(
            ledger.worker_reserved,
            decoded.worker_reservation + outcome.worker_reservation
        );
        assert_eq!(
            outcome.worker_reservation,
            outcome.frame.encoded_sixel.capacity()
        );

        let payload = std::str::from_utf8(&outcome.frame.encoded_sixel).expect("ASCII Kitty APC");
        assert!(payload.starts_with("\x1b_Ga=T,t=d,f=100,i=1,C=1,q=2"));
        assert!(payload.ends_with("\x1b\\"));

        // Reassemble base64 chunks and verify decoded PNG matches original RGBA pixels.
        let mut b64 = String::new();
        for chunk in payload.split("\x1b\\").filter(|s| !s.is_empty()) {
            let (_, data) = chunk
                .split_once(';')
                .expect("every Kitty APC chunk has header;data");
            b64.push_str(data);
        }
        let png_bytes = decode_test_base64(b64.as_bytes());
        let decoder = png::Decoder::new(std::io::Cursor::new(png_bytes));
        let mut reader = decoder.read_info().expect("valid PNG header");
        let mut roundtrip = vec![0u8; reader.output_buffer_size().expect("PNG buffer size")];
        let info = reader.next_frame(&mut roundtrip).expect("decode PNG frame");
        assert_eq!(info.width, width);
        assert_eq!(info.height, height);
        assert_eq!(&roundtrip[..info.buffer_size()], decoded.rgba.as_slice());

        outcome
            .release_worker_reservation(&mut ledger)
            .expect("release reservation");
        ledger
            .release_worker(decoded.worker_reservation)
            .expect("release rgba");
        assert_eq!(ledger.worker_reserved, 0);
    }

    fn decode_test_base64(input: &[u8]) -> Vec<u8> {
        let val = |b: u8| -> u8 {
            match b {
                b'A'..=b'Z' => b - b'A',
                b'a'..=b'z' => b - b'a' + 26,
                b'0'..=b'9' => b - b'0' + 52,
                b'+' => 62,
                b'/' => 63,
                _ => panic!("invalid base64 byte {b}"),
            }
        };
        let mut out = Vec::new();
        let (quads, rem) = input.as_chunks::<4>();
        assert!(rem.is_empty());
        for quad in quads {
            let a = val(quad[0]);
            let b = val(quad[1]);
            out.push((a << 2) | (b >> 4));
            if quad[2] != b'=' {
                let c = val(quad[2]);
                out.push((b << 4) | (c >> 2));
                if quad[3] != b'=' {
                    let d = val(quad[3]);
                    out.push((c << 6) | d);
                }
            }
        }
        out
    }
}
