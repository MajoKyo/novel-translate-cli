// Bounded image preflight and decoding for P02-T20-T005.
//
// Uses only the direct audited crates approved in T501 r02 (`zune-jpeg`,
// `png`, `gif`, `image-webp::vp8` only, `roxmltree`, `usvg`, `resvg` with
// `default-features = false`) plus task-owned `ANMF`/`ALPH`/bounded `VP8L`
// and bounded box/bilinear downsampling, enforcing a strict 64 MiB worker
// reservation ceiling across all seven `DecoderBound` fields before any
// backend invocation.

use super::{
    CoverDimensions, CoverSource, CoverUnavailableReason, DecodedCover, DecodedCoverError,
    DimensionError, MAX_RGBA_BYTES, MAX_SOURCE_EDGE, MAX_SOURCE_PIXELS, MIB, MemoryLedger,
    ResourceLimitError, SOURCE_CAPACITY_LIMIT, WORKER_CAPACITY_LIMIT,
};
use gif::{ColorOutput, DecodeOptions, MemoryLimit};
use image_webp::vp8::Vp8Decoder;
use png::{ColorType, Decoder as PngDecoder, Limits as PngLimits, Transformations};
use resvg::render as resvg_render;
use resvg::tiny_skia::{PixmapMut, Transform};
use roxmltree::{Document as XmlDocument, Node as XmlNode, ParsingOptions};
use std::io::{self, Cursor, Read};
use std::num::NonZeroU64;
use usvg::{BlendMode, Node as UsvgNode, Opacity, Options as UsvgOptions, Paint, Tree as UsvgTree};
use zune_jpeg::JpegDecoder;
use zune_jpeg::zune_core::bytestream::ZCursor;
use zune_jpeg::zune_core::colorspace::ColorSpace;
use zune_jpeg::zune_core::options::DecoderOptions;

const SVG_SOURCE_LIMIT: usize = MIB;
const SVG_MAX_DEPTH: usize = 64;
const SVG_MAX_ELEMENTS: usize = 4_096;
const SVG_MAX_ATTRIBUTES: usize = 32_768;
const SVG_MAX_PATH_SEGMENTS: usize = 16_384;
const SVG_RESERVED_BUDGET: usize = 16 * MIB;

const PNG_STREAM_LIMIT: usize = 4 * MIB;
const PNG_UNFILTER_AND_SCRATCH_BOUND: usize = 278_530;
const PNG_INTERLACED_EXTRA_INTERNAL: usize = 1_500_000;

const GIF_EXTENSION_LIMIT: usize = MIB;
const GIF_INTERNAL_SCRATCH_BOUND: usize = 65_536;

const DOWNSAMPLER_SCRATCH_LIMIT: usize = 128 * 1024;
const VP8_MACROBLOCK_BYTES: usize = 30;
const VP8L_MAX_HUFF_GROUPS_RESERVED: usize = 512;
const VP8L_DEFAULT_INTERNAL_RESERVE: usize = 7 * MIB;

const CRATE_GRAPH_JPEG: &str = "zune-jpeg@0.5.15, zune-core@0.5.4";
const SOURCE_ID_JPEG: &str = "zune-jpeg-0.5.15/src/{decoder.rs,headers.rs,mcu.rs,mcu_prog.rs}";

const CRATE_GRAPH_PNG: &str =
    "png@0.18.1, fdeflate@0.3.7, crc32fast@1.5.5, flate2@1.1.11, miniz_oxide@0.8.9";
const SOURCE_ID_PNG: &str =
    "png-0.18.1/src/decoder/{mod.rs,stream.rs,unfiltering_buffer.rs,zlib.rs}; fdeflate-0.3.7";

const CRATE_GRAPH_GIF: &str = "gif@0.14.2, weezl@0.1.12";
const SOURCE_ID_GIF: &str = "gif-0.14.2/src/reader/{decoder.rs,converter.rs,mod.rs}; weezl-0.1.12";

const CRATE_GRAPH_WEBP_VP8: &str = "image-webp@0.2.5 (pub mod vp8 only)";
const SOURCE_ID_WEBP_VP8: &str =
    "image-webp-0.2.5/src/{lib.rs:34,lossy/mod.rs,lossy/arithmetic_decoder.rs}; task decoder.rs";

const CRATE_GRAPH_WEBP_VP8L: &str = "task-owned (decoder.rs bounded VP8L/ALPH/ANMF)";
const SOURCE_ID_WEBP_VP8L: &str = "crates/nt-tui/src/cover_images/decoder.rs::vp8l";

const CRATE_GRAPH_SVG: &str = "roxmltree@0.21.2, usvg@0.50.0, resvg@0.50.0, tiny-skia@0.12.0";
const SOURCE_ID_SVG: &str =
    "roxmltree-0.21.2/src/lib.rs, usvg-0.50.0/src/{parser/mod.rs,tree/mod.rs}, resvg-0.50.0";

/// Format identified purely from bounded source bytes.
#[allow(dead_code)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum DetectedFormat {
    Jpeg,
    Png,
    Gif,
    WebpVp8,
    WebpVp8Alpha,
    WebpVp8l,
    WebpAnimVp8,
    WebpAnimVp8Alpha,
    WebpAnimVp8l,
    Svg,
}

impl DetectedFormat {
    #[allow(dead_code)]
    pub(crate) const fn canonical_media_type(self) -> &'static str {
        match self {
            Self::Jpeg => "image/jpeg",
            Self::Png => "image/png",
            Self::Gif => "image/gif",
            Self::WebpVp8
            | Self::WebpVp8Alpha
            | Self::WebpVp8l
            | Self::WebpAnimVp8
            | Self::WebpAnimVp8Alpha
            | Self::WebpAnimVp8l => "image/webp",
            Self::Svg => "image/svg+xml",
        }
    }
}

/// Diagnostic comparison between declared OPF media type and actual signature.
#[allow(dead_code)]
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct MediaTypeDiagnostic {
    pub(crate) declared: String,
    pub(crate) detected: &'static str,
    pub(crate) mismatched: bool,
}

/// Audited pre-invocation worker memory bound with all seven required fields.
#[allow(dead_code)]
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct DecoderBound {
    pub(crate) format: DetectedFormat,
    pub(crate) crate_graph: &'static str,
    pub(crate) source_identity: &'static str,
    pub(crate) operation: &'static str,
    pub(crate) caller_output_bytes: usize,
    pub(crate) internal_peak_bytes: usize,
    pub(crate) total_additional_bytes: usize,
}

impl DecoderBound {
    fn new_checked(
        format: DetectedFormat,
        crate_graph: &'static str,
        source_identity: &'static str,
        operation: &'static str,
        caller_output_bytes: usize,
        internal_peak_bytes: usize,
    ) -> Result<Self, DecodeError> {
        let total_additional_bytes = caller_output_bytes
            .checked_add(internal_peak_bytes)
            .ok_or(DecodeError::BudgetOverflow)?;
        if total_additional_bytes == 0 {
            return Err(DecodeError::UnknownBound);
        }
        Ok(Self {
            format,
            crate_graph,
            source_identity,
            operation,
            caller_output_bytes,
            internal_peak_bytes,
            total_additional_bytes,
        })
    }
}

/// Typed preflight and decode rejection reasons.
#[allow(dead_code)]
#[derive(Debug, Eq, PartialEq)]
pub(crate) enum DecodeError {
    SourceLimit,
    UnsupportedFormat,
    MalformedHeader,
    InvalidDimensions(DimensionError),
    UnsafeSvg(&'static str),
    UnknownBound,
    BudgetOverflow,
    WorkerBudgetExceeded { required: usize, remaining: usize },
    DecodeFailure(&'static str),
    OutputValidation(DecodedCoverError),
}

impl DecodeError {
    #[allow(dead_code)]
    pub(crate) const fn unavailable_reason(&self) -> CoverUnavailableReason {
        match self {
            Self::SourceLimit => CoverUnavailableReason::SourceLimit,
            Self::UnsupportedFormat => CoverUnavailableReason::UnsupportedFormat,
            Self::MalformedHeader | Self::InvalidDimensions(_) => {
                CoverUnavailableReason::InvalidSource
            }
            Self::UnsafeSvg(_) => CoverUnavailableReason::UnsafeSvg,
            Self::UnknownBound => CoverUnavailableReason::UnboundedCodec,
            Self::BudgetOverflow | Self::WorkerBudgetExceeded { .. } => {
                CoverUnavailableReason::WorkerLimit
            }
            Self::DecodeFailure(_) | Self::OutputValidation(_) => {
                CoverUnavailableReason::DecodeFailure
            }
        }
    }
}

/// Verified decoded output plus exact admission bound and diagnostic metadata.
#[allow(dead_code)]
pub(crate) struct DecodeOutcome {
    pub(crate) decoded: DecodedCover,
    pub(crate) bound: DecoderBound,
    pub(crate) media_type_diagnostic: MediaTypeDiagnostic,
}

impl std::fmt::Debug for DecodeOutcome {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DecodeOutcome")
            .field("source_dimensions", &self.decoded.source_dimensions)
            .field("output_dimensions", &self.decoded.output_dimensions)
            .field("rgba_len", &self.decoded.rgba.len())
            .field("worker_reservation", &self.decoded.worker_reservation)
            .field("bound", &self.bound)
            .field("media_type_diagnostic", &self.media_type_diagnostic)
            .finish()
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum AlphaFilter {
    None,
    Horizontal,
    Vertical,
    Gradient,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct WebpPreflight {
    format: DetectedFormat,
    dimensions: CoverDimensions,
    vp8_slice: Option<(usize, usize)>,
    vp8l_slice: Option<(usize, usize)>,
    alph_slice: Option<(usize, usize)>,
    alph_compressed: bool,
    alph_filter: AlphaFilter,
    is_opaque_vp8: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
enum PreflightPlan {
    Jpeg {
        dimensions: CoverDimensions,
        progressive: bool,
        scanned_app_bytes: usize,
        coeff_bytes: usize,
        components: u8,
    },
    Png {
        dimensions: CoverDimensions,
        interlaced: bool,
        row_bytes: usize,
        full_frame_bytes: usize,
    },
    Gif {
        dimensions: CoverDimensions,
        frame_dimensions: CoverDimensions,
        frame_left: u16,
        frame_top: u16,
        full_canvas_copy_needed: bool,
        extension_bytes: usize,
    },
    Webp(WebpPreflight),
    Svg {
        declared_dimensions: Option<CoverDimensions>,
    },
}

impl PreflightPlan {
    const fn format(&self) -> DetectedFormat {
        match self {
            Self::Jpeg { .. } => DetectedFormat::Jpeg,
            Self::Png { .. } => DetectedFormat::Png,
            Self::Gif { .. } => DetectedFormat::Gif,
            Self::Webp(webp) => webp.format,
            Self::Svg { .. } => DetectedFormat::Svg,
        }
    }
}

/// Decodes and resizes one validated `CoverSource` within `MemoryLedger` caps.
#[allow(dead_code)]
pub(crate) fn decode_cover_source(
    source: &CoverSource,
    max_output: CoverDimensions,
    ledger: &mut MemoryLedger,
) -> Result<DecodeOutcome, DecodeError> {
    let mut backend = RealDecoderBackend;
    decode_cover_source_with_backend(source, max_output, ledger, None, &mut backend)
}

#[allow(dead_code)]
fn decode_cover_source_with_backend(
    source: &CoverSource,
    max_output: CoverDimensions,
    ledger: &mut MemoryLedger,
    bound_override: Option<Result<DecoderBound, DecodeError>>,
    backend: &mut dyn DecoderBackend,
) -> Result<DecodeOutcome, DecodeError> {
    let bytes = source.bytes();
    if bytes.len() > SOURCE_CAPACITY_LIMIT {
        return Err(DecodeError::SourceLimit);
    }
    if MemoryLedger::validate_source_capacity(bytes.len()).is_err() {
        return Err(DecodeError::SourceLimit);
    }
    max_output
        .output_rgba_bytes()
        .map_err(DecodeError::InvalidDimensions)?;

    let detected_guess = detect_format_from_bytes(bytes)?;
    let diagnostic = diagnose_media_type(source.media_type(), detected_guess);

    let plan = match detected_guess {
        DetectedFormat::Jpeg => preflight_jpeg(bytes)?,
        DetectedFormat::Png => preflight_png(bytes)?,
        DetectedFormat::Gif => preflight_gif(bytes)?,
        DetectedFormat::WebpVp8 => preflight_webp(bytes)?,
        DetectedFormat::Svg => preflight_svg_bytes(bytes)?,
        _ => return Err(DecodeError::UnsupportedFormat),
    };

    let mut diagnostic = diagnostic;
    diagnostic.detected = plan.format().canonical_media_type();
    diagnostic.mismatched = !media_type_matches(&diagnostic.declared, diagnostic.detected);

    let bound = match bound_override {
        Some(custom) => custom?,
        None => build_decoder_bound(&plan, max_output)?,
    };

    if bound.format != plan.format() {
        return Err(DecodeError::UnknownBound);
    }

    let remaining = WORKER_CAPACITY_LIMIT.saturating_sub(ledger.worker_reserved);
    if bound.total_additional_bytes > remaining {
        return Err(DecodeError::WorkerBudgetExceeded {
            required: bound.total_additional_bytes,
            remaining,
        });
    }

    match ledger.reserve_worker(bound.total_additional_bytes) {
        Ok(()) => {}
        Err(ResourceLimitError::Overflow) => return Err(DecodeError::BudgetOverflow),
        Err(ResourceLimitError::Exceeded | ResourceLimitError::Underflow) => {
            return Err(DecodeError::WorkerBudgetExceeded {
                required: bound.total_additional_bytes,
                remaining,
            });
        }
    }

    let execution = backend.execute(bytes, &plan, max_output, &bound);
    let mut decoded = match execution {
        Ok(decoded) => decoded,
        Err(err) => {
            let _ = ledger.release_worker(bound.total_additional_bytes);
            return Err(err);
        }
    };

    if decoded.worker_reservation != bound.total_additional_bytes {
        decoded.worker_reservation = bound.total_additional_bytes;
    }

    if let Err(validation_err) = decoded.validate() {
        let _ = ledger.release_worker(bound.total_additional_bytes);
        return Err(DecodeError::OutputValidation(validation_err));
    }

    Ok(DecodeOutcome {
        decoded,
        bound,
        media_type_diagnostic: diagnostic,
    })
}

trait DecoderBackend {
    fn execute(
        &mut self,
        bytes: &[u8],
        plan: &PreflightPlan,
        max_output: CoverDimensions,
        bound: &DecoderBound,
    ) -> Result<DecodedCover, DecodeError>;
}

struct RealDecoderBackend;

impl DecoderBackend for RealDecoderBackend {
    fn execute(
        &mut self,
        bytes: &[u8],
        plan: &PreflightPlan,
        max_output: CoverDimensions,
        bound: &DecoderBound,
    ) -> Result<DecodedCover, DecodeError> {
        match plan {
            PreflightPlan::Jpeg {
                dimensions,
                components,
                ..
            } => execute_jpeg(
                bytes,
                *dimensions,
                *components,
                max_output,
                bound.total_additional_bytes,
            ),
            PreflightPlan::Png {
                dimensions,
                interlaced,
                ..
            } => execute_png(
                bytes,
                *dimensions,
                *interlaced,
                max_output,
                bound.total_additional_bytes,
            ),
            PreflightPlan::Gif {
                dimensions,
                frame_dimensions,
                frame_left,
                frame_top,
                full_canvas_copy_needed,
                ..
            } => execute_gif(
                bytes,
                *dimensions,
                *frame_dimensions,
                *frame_left,
                *frame_top,
                *full_canvas_copy_needed,
                max_output,
                bound.total_additional_bytes,
            ),
            PreflightPlan::Webp(webp) => {
                execute_webp(bytes, webp, max_output, bound.total_additional_bytes)
            }
            PreflightPlan::Svg { .. } => execute_svg(bytes, max_output, bound),
        }
    }
}

fn detect_format_from_bytes(bytes: &[u8]) -> Result<DetectedFormat, DecodeError> {
    if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        return Ok(DetectedFormat::Jpeg);
    }
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Ok(DetectedFormat::Png);
    }
    if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        return Ok(DetectedFormat::Gif);
    }
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return Ok(DetectedFormat::WebpVp8);
    }
    if looks_like_svg(bytes) {
        return Ok(DetectedFormat::Svg);
    }
    Err(DecodeError::UnsupportedFormat)
}

fn looks_like_svg(bytes: &[u8]) -> bool {
    let trimmed = trim_leading_xml_bom_and_ws(bytes);
    if trimmed.is_empty() {
        return false;
    }
    let Ok(prefix) = std::str::from_utf8(&trimmed[..trimmed.len().min(4096)]) else {
        return false;
    };
    let lower = prefix.to_ascii_lowercase();
    lower.contains("<svg") || lower.starts_with("<?xml") || lower.starts_with("<!doctype")
}

fn trim_leading_xml_bom_and_ws(mut bytes: &[u8]) -> &[u8] {
    if let Some(rest) = bytes.strip_prefix(b"\xef\xbb\xbf") {
        bytes = rest;
    }
    while let Some(&b) = bytes.first() {
        if b.is_ascii_whitespace() {
            bytes = &bytes[1..];
        } else {
            break;
        }
    }
    bytes
}

fn diagnose_media_type(declared: &str, detected: DetectedFormat) -> MediaTypeDiagnostic {
    let detected_str = detected.canonical_media_type();
    MediaTypeDiagnostic {
        declared: declared.to_owned(),
        detected: detected_str,
        mismatched: !media_type_matches(declared, detected_str),
    }
}

fn media_type_matches(declared: &str, canonical: &str) -> bool {
    let normalized = declared.trim().to_ascii_lowercase();
    if normalized == canonical {
        return true;
    }
    canonical == "image/jpeg" && normalized == "image/jpg"
}

fn compute_output_dimensions(
    source: CoverDimensions,
    max_output: CoverDimensions,
) -> Result<CoverDimensions, DecodeError> {
    source
        .validate_source()
        .map_err(DecodeError::InvalidDimensions)?;
    max_output
        .output_rgba_bytes()
        .map_err(DecodeError::InvalidDimensions)?;

    if source.width <= max_output.width && source.height <= max_output.height {
        return Ok(source);
    }

    let sw = u64::from(source.width);
    let sh = u64::from(source.height);
    let mw = u64::from(max_output.width);
    let mh = u64::from(max_output.height);

    let (out_w, out_h) = if sw * mh >= mw * sh {
        let h = ((sh * mw) / sw).max(1);
        (mw, h)
    } else {
        let w = ((sw * mh) / sh).max(1);
        (w, mh)
    };

    let out = CoverDimensions::new(
        u32::try_from(out_w)
            .map_err(|_| DecodeError::InvalidDimensions(DimensionError::Overflow))?,
        u32::try_from(out_h)
            .map_err(|_| DecodeError::InvalidDimensions(DimensionError::Overflow))?,
    );
    out.output_rgba_bytes()
        .map_err(DecodeError::InvalidDimensions)?;
    Ok(out)
}

fn build_decoder_bound(
    plan: &PreflightPlan,
    max_output: CoverDimensions,
) -> Result<DecoderBound, DecodeError> {
    match plan {
        PreflightPlan::Jpeg {
            dimensions,
            progressive,
            scanned_app_bytes,
            coeff_bytes,
            ..
        } => {
            let output_dims = compute_output_dimensions(*dimensions, max_output)?;
            let target_bytes = output_dims
                .output_rgba_bytes()
                .map_err(DecodeError::InvalidDimensions)?;
            let source_px = usize::try_from(
                dimensions
                    .validate_source()
                    .map_err(DecodeError::InvalidDimensions)?,
            )
            .map_err(|_| DecodeError::BudgetOverflow)?;
            let decoded_rgba_bytes = source_px
                .checked_mul(4)
                .ok_or(DecodeError::BudgetOverflow)?;
            let caller_output_bytes = decoded_rgba_bytes
                .checked_add(target_bytes)
                .ok_or(DecodeError::BudgetOverflow)?;
            let upsampler_and_mcu_scratch = 2_097_152_usize;
            let internal_decode = scanned_app_bytes
                .checked_add(if *progressive { *coeff_bytes } else { 0 })
                .and_then(|v| v.checked_add(upsampler_and_mcu_scratch))
                .ok_or(DecodeError::BudgetOverflow)?;
            let internal_peak_bytes = internal_decode.max(DOWNSAMPLER_SCRATCH_LIMIT);
            DecoderBound::new_checked(
                DetectedFormat::Jpeg,
                CRATE_GRAPH_JPEG,
                SOURCE_ID_JPEG,
                "JPEG marker pre-scan -> zune-jpeg ZCursor decode -> task downsample",
                caller_output_bytes,
                internal_peak_bytes,
            )
        }
        PreflightPlan::Png {
            dimensions,
            interlaced,
            row_bytes,
            full_frame_bytes,
        } => {
            let output_dims = compute_output_dimensions(*dimensions, max_output)?;
            let target_bytes = output_dims
                .output_rgba_bytes()
                .map_err(DecodeError::InvalidDimensions)?;
            if *interlaced {
                let caller_output_bytes = full_frame_bytes
                    .checked_add(target_bytes)
                    .ok_or(DecodeError::BudgetOverflow)?;
                let internal_peak_bytes = PNG_STREAM_LIMIT
                    .checked_add(PNG_INTERLACED_EXTRA_INTERNAL)
                    .ok_or(DecodeError::BudgetOverflow)?;
                DecoderBound::new_checked(
                    DetectedFormat::Png,
                    CRATE_GRAPH_PNG,
                    SOURCE_ID_PNG,
                    "PNG pre-scan -> png interlaced next_frame -> task downsample",
                    caller_output_bytes,
                    internal_peak_bytes,
                )
            } else {
                let caller_output_bytes = row_bytes
                    .checked_add(target_bytes)
                    .ok_or(DecodeError::BudgetOverflow)?;
                let internal_peak_bytes = PNG_STREAM_LIMIT
                    .checked_add(PNG_UNFILTER_AND_SCRATCH_BOUND)
                    .and_then(|v| v.checked_add(DOWNSAMPLER_SCRATCH_LIMIT))
                    .ok_or(DecodeError::BudgetOverflow)?;
                DecoderBound::new_checked(
                    DetectedFormat::Png,
                    CRATE_GRAPH_PNG,
                    SOURCE_ID_PNG,
                    "PNG pre-scan -> png streaming read_row -> task downsample",
                    caller_output_bytes,
                    internal_peak_bytes,
                )
            }
        }
        PreflightPlan::Gif {
            dimensions,
            frame_dimensions,
            full_canvas_copy_needed,
            extension_bytes,
            ..
        } => {
            let output_dims = compute_output_dimensions(*dimensions, max_output)?;
            let target_bytes = output_dims
                .output_rgba_bytes()
                .map_err(DecodeError::InvalidDimensions)?;
            let frame_px = usize::try_from(
                frame_dimensions
                    .validate_source()
                    .map_err(DecodeError::InvalidDimensions)?,
            )
            .map_err(|_| DecodeError::BudgetOverflow)?;
            let frame_rgba = frame_px.checked_mul(4).ok_or(DecodeError::BudgetOverflow)?;
            let canvas_rgba = if *full_canvas_copy_needed {
                let canvas_px = usize::try_from(
                    dimensions
                        .validate_source()
                        .map_err(DecodeError::InvalidDimensions)?,
                )
                .map_err(|_| DecodeError::BudgetOverflow)?;
                canvas_px
                    .checked_mul(4)
                    .ok_or(DecodeError::BudgetOverflow)?
            } else {
                0
            };
            let caller_output_bytes = frame_rgba
                .checked_add(canvas_rgba)
                .and_then(|v| v.checked_add(target_bytes))
                .ok_or(DecodeError::BudgetOverflow)?;
            let internal_peak_bytes = extension_bytes
                .checked_add(GIF_INTERNAL_SCRATCH_BOUND)
                .and_then(|v| v.checked_add(DOWNSAMPLER_SCRATCH_LIMIT))
                .ok_or(DecodeError::BudgetOverflow)?;
            DecoderBound::new_checked(
                DetectedFormat::Gif,
                CRATE_GRAPH_GIF,
                SOURCE_ID_GIF,
                "GIF pre-scan -> gif first-frame RGBA -> task downsample",
                caller_output_bytes,
                internal_peak_bytes,
            )
        }
        PreflightPlan::Webp(webp) => {
            let output_dims = compute_output_dimensions(webp.dimensions, max_output)?;
            let target_bytes = output_dims
                .output_rgba_bytes()
                .map_err(DecodeError::InvalidDimensions)?;
            let source_px = usize::try_from(
                webp.dimensions
                    .validate_source()
                    .map_err(DecodeError::InvalidDimensions)?,
            )
            .map_err(|_| DecodeError::BudgetOverflow)?;
            let source_rgba = source_px
                .checked_mul(4)
                .ok_or(DecodeError::BudgetOverflow)?;

            if let Some((start, end)) = webp.vp8_slice {
                let vp8_len = end.checked_sub(start).ok_or(DecodeError::MalformedHeader)?;
                let vp8_internal = vp8_frame_storage_bound(webp.dimensions)
                    .and_then(|frame| vp8_partition_storage_bound(vp8_len)?.checked_add(frame))
                    .ok_or(DecodeError::BudgetOverflow)?;
                let alph_stage_internal = if webp.alph_slice.is_some() && webp.alph_compressed {
                    source_rgba
                        .checked_add(VP8L_DEFAULT_INTERNAL_RESERVE)
                        .ok_or(DecodeError::BudgetOverflow)?
                } else {
                    0
                };
                let peak_internal = vp8_internal
                    .max(alph_stage_internal)
                    .max(DOWNSAMPLER_SCRATCH_LIMIT);
                let caller_output_bytes = source_rgba
                    .checked_add(target_bytes)
                    .ok_or(DecodeError::BudgetOverflow)?;
                let crate_graph = if webp.alph_slice.is_some() {
                    "image-webp@0.2.5 (pub mod vp8 only), task-owned ALPH"
                } else {
                    CRATE_GRAPH_WEBP_VP8
                };
                DecoderBound::new_checked(
                    webp.format,
                    crate_graph,
                    SOURCE_ID_WEBP_VP8,
                    "RIFF/ANMF pre-scan -> Vp8Decoder::decode_frame -> task ALPH/downsample",
                    caller_output_bytes,
                    peak_internal,
                )
            } else {
                let caller_output_bytes = source_rgba
                    .checked_add(target_bytes)
                    .ok_or(DecodeError::BudgetOverflow)?;
                DecoderBound::new_checked(
                    webp.format,
                    CRATE_GRAPH_WEBP_VP8L,
                    SOURCE_ID_WEBP_VP8L,
                    "RIFF/ANMF pre-scan -> task-owned bounded VP8L decode -> task downsample",
                    caller_output_bytes,
                    VP8L_DEFAULT_INTERNAL_RESERVE.max(DOWNSAMPLER_SCRATCH_LIMIT),
                )
            }
        }
        PreflightPlan::Svg {
            declared_dimensions,
        } => {
            let target_dims = match declared_dimensions {
                Some(dims) => compute_output_dimensions(*dims, max_output)?,
                None => max_output,
            };
            let target_bytes = target_dims
                .output_rgba_bytes()
                .map_err(DecodeError::InvalidDimensions)?;
            let internal_peak_bytes = SVG_RESERVED_BUDGET
                .checked_sub(target_bytes)
                .ok_or(DecodeError::BudgetOverflow)?;
            DecoderBound::new_checked(
                DetectedFormat::Svg,
                CRATE_GRAPH_SVG,
                SOURCE_ID_SVG,
                "Static SVG pre-scan -> roxmltree -> usvg::Tree guard -> resvg::render",
                target_bytes,
                internal_peak_bytes,
            )
        }
    }
}

fn preflight_jpeg(bytes: &[u8]) -> Result<PreflightPlan, DecodeError> {
    if bytes.len() < 4 || bytes[0] != 0xff || bytes[1] != 0xd8 {
        return Err(DecodeError::MalformedHeader);
    }

    let mut pos = 2_usize;
    let mut scanned_app_bytes = 0_usize;
    let mut sof_info: Option<(CoverDimensions, bool, usize, u8)> = None;

    while pos < bytes.len() {
        while pos < bytes.len() && bytes[pos] != 0xff {
            pos += 1;
        }
        while pos < bytes.len() && bytes[pos] == 0xff {
            pos += 1;
        }
        if pos >= bytes.len() {
            break;
        }
        let marker = bytes[pos];
        pos += 1;

        match marker {
            0x00 | 0x01 | 0xd0..=0xd7 => continue,
            0xd8 => return Err(DecodeError::MalformedHeader),
            0xd9 | 0xda => break,
            0xc0..=0xfe => {
                let len_bytes = bytes
                    .get(pos..pos + 2)
                    .ok_or(DecodeError::MalformedHeader)?;
                let seg_len = usize::from(u16::from_be_bytes([len_bytes[0], len_bytes[1]]));
                if seg_len < 2 || pos.checked_add(seg_len).is_none_or(|end| end > bytes.len()) {
                    return Err(DecodeError::MalformedHeader);
                }
                let payload = &bytes[pos + 2..pos + seg_len];

                if (0xe0..=0xef).contains(&marker) {
                    scanned_app_bytes = scanned_app_bytes
                        .checked_add(seg_len)
                        .ok_or(DecodeError::BudgetOverflow)?;
                } else if matches!(marker, 0xc3 | 0xc5..=0xc7 | 0xc9..=0xcb | 0xcd..=0xcf) {
                    return Err(DecodeError::UnsupportedFormat);
                } else if matches!(marker, 0xc0..=0xc2) {
                    if sof_info.is_some() || payload.len() < 6 {
                        return Err(DecodeError::MalformedHeader);
                    }
                    let precision = payload[0];
                    if precision != 8 {
                        return Err(DecodeError::UnsupportedFormat);
                    }
                    let height = u32::from(u16::from_be_bytes([payload[1], payload[2]]));
                    let width = u32::from(u16::from_be_bytes([payload[3], payload[4]]));
                    let components = payload[5];
                    if !matches!(components, 1 | 3 | 4)
                        || payload.len() != 6 + usize::from(components) * 3
                    {
                        return Err(DecodeError::MalformedHeader);
                    }
                    let dimensions = CoverDimensions::new(width, height);
                    dimensions
                        .validate_source()
                        .map_err(DecodeError::InvalidDimensions)?;

                    let mut max_h = 1_u32;
                    let mut max_v = 1_u32;
                    let mut comp_hv = [(1_u32, 1_u32); 4];
                    for idx in 0..usize::from(components) {
                        let hv = payload[6 + idx * 3 + 1];
                        let h = u32::from(hv >> 4);
                        let v = u32::from(hv & 0x0f);
                        if h == 0 || h > 4 || v == 0 || v > 4 {
                            return Err(DecodeError::MalformedHeader);
                        }
                        max_h = max_h.max(h);
                        max_v = max_v.max(v);
                        comp_hv[idx] = (h, v);
                    }
                    let mcu_px_w = max_h * 8;
                    let mcu_px_h = max_v * 8;
                    let mcu_w = width.div_ceil(mcu_px_w) as usize;
                    let mcu_h = height.div_ceil(mcu_px_h) as usize;
                    let mut coeff_bytes = 0_usize;
                    for &(h, v) in &comp_hv[..usize::from(components)] {
                        let comp_bytes = mcu_w
                            .checked_mul(mcu_h)
                            .and_then(|m| m.checked_mul(usize::from(h as u16)))
                            .and_then(|m| m.checked_mul(usize::from(v as u16)))
                            .and_then(|m| m.checked_mul(64 * 2))
                            .ok_or(DecodeError::BudgetOverflow)?;
                        coeff_bytes = coeff_bytes
                            .checked_add(comp_bytes)
                            .ok_or(DecodeError::BudgetOverflow)?;
                    }
                    sof_info = Some((dimensions, marker == 0xc2, coeff_bytes, components));
                }

                pos += seg_len;
            }
            _ => return Err(DecodeError::MalformedHeader),
        }
    }

    let (dimensions, progressive, coeff_bytes, components) =
        sof_info.ok_or(DecodeError::MalformedHeader)?;

    Ok(PreflightPlan::Jpeg {
        dimensions,
        progressive,
        scanned_app_bytes,
        coeff_bytes,
        components,
    })
}

fn preflight_png(bytes: &[u8]) -> Result<PreflightPlan, DecodeError> {
    if !bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Err(DecodeError::MalformedHeader);
    }

    let mut pos = 8_usize;
    let mut ihdr_seen: Option<(CoverDimensions, bool, usize)> = None;
    let mut idat_seen = false;
    let mut iend_seen = false;
    let mut plte_bytes = 0_usize;

    while pos < bytes.len() {
        let len_end = pos.checked_add(4).ok_or(DecodeError::MalformedHeader)?;
        let kind_end = len_end.checked_add(4).ok_or(DecodeError::MalformedHeader)?;
        let len_slice = bytes
            .get(pos..len_end)
            .ok_or(DecodeError::MalformedHeader)?;
        let kind: [u8; 4] = bytes
            .get(len_end..kind_end)
            .ok_or(DecodeError::MalformedHeader)?
            .try_into()
            .map_err(|_| DecodeError::MalformedHeader)?;
        let chunk_len = usize::try_from(u32::from_be_bytes([
            len_slice[0],
            len_slice[1],
            len_slice[2],
            len_slice[3],
        ]))
        .map_err(|_| DecodeError::BudgetOverflow)?;
        let data_end = kind_end
            .checked_add(chunk_len)
            .ok_or(DecodeError::BudgetOverflow)?;
        let crc_end = data_end.checked_add(4).ok_or(DecodeError::BudgetOverflow)?;
        let data = bytes
            .get(kind_end..data_end)
            .ok_or(DecodeError::MalformedHeader)?;
        let _crc = bytes
            .get(data_end..crc_end)
            .ok_or(DecodeError::MalformedHeader)?;

        if ihdr_seen.is_none() {
            if &kind != b"IHDR" || chunk_len != 13 {
                return Err(DecodeError::MalformedHeader);
            }
            let width = u32::from_be_bytes([data[0], data[1], data[2], data[3]]);
            let height = u32::from_be_bytes([data[4], data[5], data[6], data[7]]);
            let bit_depth = data[8];
            let color_type = data[9];
            let compression = data[10];
            let filter = data[11];
            let interlace = data[12];
            if !matches!(bit_depth, 1 | 2 | 4 | 8 | 16)
                || !matches!(color_type, 0 | 2 | 3 | 4 | 6)
                || compression != 0
                || filter != 0
                || !matches!(interlace, 0 | 1)
            {
                return Err(DecodeError::MalformedHeader);
            }
            let dimensions = CoverDimensions::new(width, height);
            let pixels = usize::try_from(
                dimensions
                    .validate_source()
                    .map_err(DecodeError::InvalidDimensions)?,
            )
            .map_err(|_| DecodeError::BudgetOverflow)?;
            let out_bpp = match color_type {
                0 | 4 => 2_usize,
                2 | 3 | 6 => 4_usize,
                _ => return Err(DecodeError::MalformedHeader),
            };
            let row_bytes = usize::try_from(width)
                .ok()
                .and_then(|w| w.checked_mul(out_bpp))
                .ok_or(DecodeError::BudgetOverflow)?;
            let full_frame_bytes = pixels
                .checked_mul(out_bpp)
                .ok_or(DecodeError::BudgetOverflow)?;
            ihdr_seen = Some((dimensions, interlace == 1, row_bytes.max(full_frame_bytes)));
        } else if &kind == b"PLTE" {
            if chunk_len > 768 || chunk_len % 3 != 0 {
                return Err(DecodeError::MalformedHeader);
            }
            plte_bytes = chunk_len;
        } else if &kind == b"IDAT" {
            idat_seen = true;
        } else if &kind == b"tRNS" && chunk_len > 256 {
            return Err(DecodeError::MalformedHeader);
        } else if &kind == b"IEND" {
            iend_seen = true;
            pos = crc_end;
            break;
        } else if matches!(&kind, b"eXIf" | b"pHYs" | b"sRGB" | b"gAMA" | b"cHRM")
            && chunk_len > PNG_STREAM_LIMIT
        {
            return Err(DecodeError::SourceLimit);
        }

        pos = crc_end;
    }

    if pos != bytes.len() && !iend_seen {
        return Err(DecodeError::MalformedHeader);
    }
    let Some((dimensions, interlaced, frame_or_row)) = ihdr_seen else {
        return Err(DecodeError::MalformedHeader);
    };
    if !idat_seen || !iend_seen {
        return Err(DecodeError::MalformedHeader);
    }
    let _ = plte_bytes;

    let row_bytes = usize::try_from(dimensions.width)
        .ok()
        .and_then(|w| w.checked_mul(4))
        .ok_or(DecodeError::BudgetOverflow)?;

    Ok(PreflightPlan::Png {
        dimensions,
        interlaced,
        row_bytes,
        full_frame_bytes: frame_or_row,
    })
}

fn preflight_gif(bytes: &[u8]) -> Result<PreflightPlan, DecodeError> {
    if bytes.len() < 13 || (!bytes.starts_with(b"GIF87a") && !bytes.starts_with(b"GIF89a")) {
        return Err(DecodeError::MalformedHeader);
    }

    let lsd_w = u16::from_le_bytes([bytes[6], bytes[7]]);
    let lsd_h = u16::from_le_bytes([bytes[8], bytes[9]]);
    let dimensions = CoverDimensions::new(u32::from(lsd_w), u32::from(lsd_h));
    dimensions
        .validate_source()
        .map_err(DecodeError::InvalidDimensions)?;

    let packed = bytes[10];
    let mut pos = 13_usize;
    if packed & 0x80 != 0 {
        let gct_entries = 1_usize << ((packed & 0x07) + 1);
        pos = pos
            .checked_add(gct_entries * 3)
            .ok_or(DecodeError::BudgetOverflow)?;
        if pos > bytes.len() {
            return Err(DecodeError::MalformedHeader);
        }
    }

    let mut extension_bytes = 0_usize;
    while pos < bytes.len() {
        let block = bytes[pos];
        pos += 1;
        match block {
            0x21 => {
                if pos >= bytes.len() {
                    return Err(DecodeError::MalformedHeader);
                }
                pos += 1; // extension label
                loop {
                    let sub_len = usize::from(*bytes.get(pos).ok_or(DecodeError::MalformedHeader)?);
                    pos += 1;
                    if sub_len == 0 {
                        break;
                    }
                    extension_bytes = extension_bytes
                        .checked_add(sub_len)
                        .ok_or(DecodeError::BudgetOverflow)?;
                    if extension_bytes > GIF_EXTENSION_LIMIT {
                        return Err(DecodeError::WorkerBudgetExceeded {
                            required: extension_bytes,
                            remaining: GIF_EXTENSION_LIMIT,
                        });
                    }
                    pos = pos
                        .checked_add(sub_len)
                        .ok_or(DecodeError::MalformedHeader)?;
                    if pos > bytes.len() {
                        return Err(DecodeError::MalformedHeader);
                    }
                }
            }
            0x2c => {
                let desc = bytes
                    .get(pos..pos + 9)
                    .ok_or(DecodeError::MalformedHeader)?;
                let left = u16::from_le_bytes([desc[0], desc[1]]);
                let top = u16::from_le_bytes([desc[2], desc[3]]);
                let fw = u16::from_le_bytes([desc[4], desc[5]]);
                let fh = u16::from_le_bytes([desc[6], desc[7]]);
                let frame_dimensions = CoverDimensions::new(u32::from(fw), u32::from(fh));
                frame_dimensions
                    .validate_source()
                    .map_err(DecodeError::InvalidDimensions)?;
                if u32::from(left) + u32::from(fw) > dimensions.width
                    || u32::from(top) + u32::from(fh) > dimensions.height
                {
                    return Err(DecodeError::MalformedHeader);
                }
                let full_canvas_copy_needed = left != 0 || top != 0 || fw != lsd_w || fh != lsd_h;
                return Ok(PreflightPlan::Gif {
                    dimensions,
                    frame_dimensions,
                    frame_left: left,
                    frame_top: top,
                    full_canvas_copy_needed,
                    extension_bytes,
                });
            }
            0x3b => return Err(DecodeError::MalformedHeader),
            _ => return Err(DecodeError::MalformedHeader),
        }
    }

    Err(DecodeError::MalformedHeader)
}

fn preflight_webp(bytes: &[u8]) -> Result<PreflightPlan, DecodeError> {
    if bytes.len() < 20 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WEBP" {
        return Err(DecodeError::MalformedHeader);
    }

    let riff_size = usize::try_from(u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]))
        .map_err(|_| DecodeError::BudgetOverflow)?;
    let riff_end = riff_size
        .checked_add(8)
        .ok_or(DecodeError::BudgetOverflow)?;
    if riff_end > bytes.len() {
        return Err(DecodeError::MalformedHeader);
    }

    let first_tag = &bytes[12..16];
    let first_len = usize::try_from(u32::from_le_bytes([
        bytes[16], bytes[17], bytes[18], bytes[19],
    ]))
    .map_err(|_| DecodeError::BudgetOverflow)?;
    let first_start = 20_usize;
    let first_end = first_start
        .checked_add(first_len)
        .ok_or(DecodeError::BudgetOverflow)?;
    if first_end > riff_end {
        return Err(DecodeError::MalformedHeader);
    }

    match first_tag {
        b"VP8 " => {
            let dimensions = parse_vp8_dimensions(&bytes[first_start..first_end])?;
            Ok(PreflightPlan::Webp(WebpPreflight {
                format: DetectedFormat::WebpVp8,
                dimensions,
                vp8_slice: Some((first_start, first_end)),
                vp8l_slice: None,
                alph_slice: None,
                alph_compressed: false,
                alph_filter: AlphaFilter::None,
                is_opaque_vp8: true,
            }))
        }
        b"VP8L" => {
            let dimensions = parse_vp8l_dimensions(&bytes[first_start..first_end])?;
            Ok(PreflightPlan::Webp(WebpPreflight {
                format: DetectedFormat::WebpVp8l,
                dimensions,
                vp8_slice: None,
                vp8l_slice: Some((first_start, first_end)),
                alph_slice: None,
                alph_compressed: false,
                alph_filter: AlphaFilter::None,
                is_opaque_vp8: false,
            }))
        }
        b"VP8X" => preflight_webp_extended(bytes, riff_end, first_start, first_end),
        _ => Err(DecodeError::UnsupportedFormat),
    }
}

fn preflight_webp_extended(
    bytes: &[u8],
    riff_end: usize,
    vp8x_start: usize,
    vp8x_end: usize,
) -> Result<PreflightPlan, DecodeError> {
    if vp8x_end - vp8x_start != 10 {
        return Err(DecodeError::MalformedHeader);
    }
    let vp8x = &bytes[vp8x_start..vp8x_end];
    let flags = vp8x[0];
    let is_anim = (flags & 0x02) != 0;
    let canvas_w = u32::from(vp8x[4]) | (u32::from(vp8x[5]) << 8) | (u32::from(vp8x[6]) << 16);
    let canvas_h = u32::from(vp8x[7]) | (u32::from(vp8x[8]) << 8) | (u32::from(vp8x[9]) << 16);
    let canvas_dims = CoverDimensions::new(
        canvas_w.checked_add(1).ok_or(DecodeError::BudgetOverflow)?,
        canvas_h.checked_add(1).ok_or(DecodeError::BudgetOverflow)?,
    );
    canvas_dims
        .validate_source()
        .map_err(DecodeError::InvalidDimensions)?;

    let mut pos = vp8x_end + (vp8x_end & 1);
    let mut alph_slice: Option<(usize, usize)> = None;

    while pos + 8 <= riff_end {
        let tag = &bytes[pos..pos + 4];
        let len = usize::try_from(u32::from_le_bytes([
            bytes[pos + 4],
            bytes[pos + 5],
            bytes[pos + 6],
            bytes[pos + 7],
        ]))
        .map_err(|_| DecodeError::BudgetOverflow)?;
        let payload_start = pos + 8;
        let payload_end = payload_start
            .checked_add(len)
            .ok_or(DecodeError::BudgetOverflow)?;
        if payload_end > riff_end {
            return Err(DecodeError::MalformedHeader);
        }

        match tag {
            b"ANIM" => {
                if !is_anim || len < 6 {
                    return Err(DecodeError::MalformedHeader);
                }
            }
            b"ANMF" if is_anim => {
                if len < 16 {
                    return Err(DecodeError::MalformedHeader);
                }
                return parse_anmf_first_frame(bytes, payload_start, payload_end);
            }
            b"ALPH" if !is_anim => {
                alph_slice = Some((payload_start, payload_end));
            }
            b"VP8 " if !is_anim => {
                let dimensions = parse_vp8_dimensions(&bytes[payload_start..payload_end])?;
                let (alph_compressed, alph_filter, is_opaque_vp8) =
                    if let Some((a0, a1)) = alph_slice {
                        let (comp, filter) = parse_alph_header(&bytes[a0..a1], dimensions)?;
                        (comp, filter, false)
                    } else {
                        (false, AlphaFilter::None, true)
                    };
                let format = if alph_slice.is_some() {
                    DetectedFormat::WebpVp8Alpha
                } else {
                    DetectedFormat::WebpVp8
                };
                return Ok(PreflightPlan::Webp(WebpPreflight {
                    format,
                    dimensions,
                    vp8_slice: Some((payload_start, payload_end)),
                    vp8l_slice: None,
                    alph_slice,
                    alph_compressed,
                    alph_filter,
                    is_opaque_vp8,
                }));
            }
            b"VP8L" if !is_anim => {
                let dimensions = parse_vp8l_dimensions(&bytes[payload_start..payload_end])?;
                return Ok(PreflightPlan::Webp(WebpPreflight {
                    format: DetectedFormat::WebpVp8l,
                    dimensions,
                    vp8_slice: None,
                    vp8l_slice: Some((payload_start, payload_end)),
                    alph_slice: None,
                    alph_compressed: false,
                    alph_filter: AlphaFilter::None,
                    is_opaque_vp8: false,
                }));
            }
            _ => {}
        }

        pos = payload_end + (payload_end & 1);
    }

    Err(DecodeError::MalformedHeader)
}

fn parse_anmf_first_frame(
    bytes: &[u8],
    anmf_start: usize,
    anmf_end: usize,
) -> Result<PreflightPlan, DecodeError> {
    if anmf_end - anmf_start < 16 {
        return Err(DecodeError::MalformedHeader);
    }
    let header = &bytes[anmf_start..anmf_start + 16];
    let fw_m1 = u32::from(header[6]) | (u32::from(header[7]) << 8) | (u32::from(header[8]) << 16);
    let fh_m1 = u32::from(header[9]) | (u32::from(header[10]) << 8) | (u32::from(header[11]) << 16);
    let frame_dims = CoverDimensions::new(
        fw_m1.checked_add(1).ok_or(DecodeError::BudgetOverflow)?,
        fh_m1.checked_add(1).ok_or(DecodeError::BudgetOverflow)?,
    );
    frame_dims
        .validate_source()
        .map_err(DecodeError::InvalidDimensions)?;

    let mut pos = anmf_start + 16;
    let mut alph_slice: Option<(usize, usize)> = None;
    while pos + 8 <= anmf_end {
        let tag = &bytes[pos..pos + 4];
        let len = usize::try_from(u32::from_le_bytes([
            bytes[pos + 4],
            bytes[pos + 5],
            bytes[pos + 6],
            bytes[pos + 7],
        ]))
        .map_err(|_| DecodeError::BudgetOverflow)?;
        let payload_start = pos + 8;
        let payload_end = payload_start
            .checked_add(len)
            .ok_or(DecodeError::BudgetOverflow)?;
        if payload_end > anmf_end {
            return Err(DecodeError::MalformedHeader);
        }

        match tag {
            b"ALPH" => alph_slice = Some((payload_start, payload_end)),
            b"VP8 " => {
                let dims = parse_vp8_dimensions(&bytes[payload_start..payload_end])?;
                if dims != frame_dims {
                    return Err(DecodeError::MalformedHeader);
                }
                let (alph_compressed, alph_filter, is_opaque_vp8) =
                    if let Some((a0, a1)) = alph_slice {
                        let (comp, filter) = parse_alph_header(&bytes[a0..a1], dims)?;
                        (comp, filter, false)
                    } else {
                        (false, AlphaFilter::None, true)
                    };
                let format = if alph_slice.is_some() {
                    DetectedFormat::WebpAnimVp8Alpha
                } else {
                    DetectedFormat::WebpAnimVp8
                };
                return Ok(PreflightPlan::Webp(WebpPreflight {
                    format,
                    dimensions: dims,
                    vp8_slice: Some((payload_start, payload_end)),
                    vp8l_slice: None,
                    alph_slice,
                    alph_compressed,
                    alph_filter,
                    is_opaque_vp8,
                }));
            }
            b"VP8L" => {
                let dims = parse_vp8l_dimensions(&bytes[payload_start..payload_end])?;
                if dims != frame_dims {
                    return Err(DecodeError::MalformedHeader);
                }
                return Ok(PreflightPlan::Webp(WebpPreflight {
                    format: DetectedFormat::WebpAnimVp8l,
                    dimensions: dims,
                    vp8_slice: None,
                    vp8l_slice: Some((payload_start, payload_end)),
                    alph_slice: None,
                    alph_compressed: false,
                    alph_filter: AlphaFilter::None,
                    is_opaque_vp8: false,
                }));
            }
            _ => {}
        }
        pos = payload_end + (payload_end & 1);
    }

    Err(DecodeError::MalformedHeader)
}

fn parse_vp8_dimensions(payload: &[u8]) -> Result<CoverDimensions, DecodeError> {
    if payload.len() < 10 {
        return Err(DecodeError::MalformedHeader);
    }
    let tag = u32::from(payload[0]) | (u32::from(payload[1]) << 8) | (u32::from(payload[2]) << 16);
    let is_keyframe = (tag & 1) == 0;
    if !is_keyframe
        || payload[3..6] != [0x9d, 0x01, 0x2a]
        || (tag >> 5) as usize > payload.len() - 10
    {
        return Err(DecodeError::MalformedHeader);
    }
    let width = u32::from(u16::from_le_bytes([payload[6], payload[7]]) & 0x3fff);
    let height = u32::from(u16::from_le_bytes([payload[8], payload[9]]) & 0x3fff);
    let dims = CoverDimensions::new(width, height);
    dims.validate_source()
        .map_err(DecodeError::InvalidDimensions)?;
    Ok(dims)
}

// image-webp 0.2.5 keeps padded planes, one top macroblock row, the decoded
// macroblock vector, and the prediction borders. Include both vector buffers
// at growth and both old/new left border rows at replacement.
fn vp8_frame_storage_bound(dimensions: CoverDimensions) -> Option<usize> {
    let width = usize::try_from(dimensions.width).ok()?;
    let height = usize::try_from(dimensions.height).ok()?;
    let columns = width.div_ceil(16);
    let blocks = columns.checked_mul(height.div_ceil(16))?;
    let planes = blocks.checked_mul(16 * 16 + 2 * 8 * 8)?;
    let capacity = blocks.max(4).checked_next_power_of_two()?;
    let macroblocks = capacity
        .checked_add(capacity / 2)?
        .checked_add(columns)?
        .checked_mul(VP8_MACROBLOCK_BYTES)?;
    let borders = width
        .checked_add(columns.checked_mul(2 * 8)?)?
        .checked_add(4 + 16 + 2 * (17 + 9 + 9))?;
    planes.checked_add(macroblocks)?.checked_add(borders)
}

fn vp8_partition_storage_bound(payload_len: usize) -> Option<usize> {
    // Successful partition bytes consume the payload. Allow the final bytes
    // to coexist as the input Vec, padded words and a shrinking boxed slice.
    let copying = payload_len.checked_mul(3)?;
    // An explicit u24 partition allocates padded words before read_exact.
    // An oversized declaration can coexist with the already-read prefix.
    let invalid_length = payload_len.checked_add(1 << 24)?;
    // Up to nine padded buffers (header plus eight coefficient partitions),
    // and up to seven three-byte partition lengths in the size table.
    copying.max(invalid_length).checked_add(9 * 3 + 7 * 3)
}

struct Vp8Input<'a>(&'a [u8]);

impl Read for Vp8Input<'_> {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        self.0.read(out)
    }

    fn read_exact(&mut self, out: &mut [u8]) -> io::Result<()> {
        self.0.read_exact(out)
    }

    fn read_to_end(&mut self, out: &mut Vec<u8>) -> io::Result<usize> {
        // The pinned codec passes a fresh Vec for the final partition. Allocate
        // its exact requested size once, independent of std's growth policy.
        if out.capacity() != 0 {
            return Err(io::Error::from(io::ErrorKind::InvalidInput));
        }
        let bytes = std::mem::take(&mut self.0);
        *out = bytes.to_vec();
        Ok(bytes.len())
    }
}

fn parse_vp8l_dimensions(payload: &[u8]) -> Result<CoverDimensions, DecodeError> {
    if payload.len() < 5 || payload[0] != 0x2f {
        return Err(DecodeError::MalformedHeader);
    }
    let packed = u32::from_le_bytes([payload[1], payload[2], payload[3], payload[4]]);
    let width = (packed & 0x3fff) + 1;
    let height = ((packed >> 14) & 0x3fff) + 1;
    let version = (packed >> 29) & 0x07;
    if version != 0 {
        return Err(DecodeError::MalformedHeader);
    }
    let dims = CoverDimensions::new(width, height);
    dims.validate_source()
        .map_err(DecodeError::InvalidDimensions)?;
    Ok(dims)
}

fn parse_alph_header(
    payload: &[u8],
    dimensions: CoverDimensions,
) -> Result<(bool, AlphaFilter), DecodeError> {
    let flags = *payload.first().ok_or(DecodeError::MalformedHeader)?;
    let preprocessing = (flags >> 4) & 0x03;
    let filtering = (flags >> 2) & 0x03;
    let compression = flags & 0x03;
    if preprocessing > 1 || compression > 1 {
        return Err(DecodeError::MalformedHeader);
    }
    let filter = match filtering {
        0 => AlphaFilter::None,
        1 => AlphaFilter::Horizontal,
        2 => AlphaFilter::Vertical,
        3 => AlphaFilter::Gradient,
        _ => return Err(DecodeError::MalformedHeader),
    };
    let compressed = compression == 1;
    if !compressed {
        let expected_pixels = usize::try_from(
            dimensions
                .validate_source()
                .map_err(DecodeError::InvalidDimensions)?,
        )
        .map_err(|_| DecodeError::BudgetOverflow)?;
        if payload.len() - 1 < expected_pixels {
            return Err(DecodeError::MalformedHeader);
        }
    }
    Ok((compressed, filter))
}

fn preflight_svg_bytes(bytes: &[u8]) -> Result<PreflightPlan, DecodeError> {
    if bytes.len() > SVG_SOURCE_LIMIT {
        return Err(DecodeError::SourceLimit);
    }
    let trimmed = trim_leading_xml_bom_and_ws(bytes);
    let text = std::str::from_utf8(trimmed).map_err(|_| DecodeError::MalformedHeader)?;
    let lower = text.to_ascii_lowercase();
    if lower.contains("<!doctype") || lower.contains("<!entity") {
        return Err(DecodeError::UnsafeSvg("doctype or entity rejected"));
    }
    if lower.contains("<script") || lower.contains("<image") || lower.contains("<text") {
        return Err(DecodeError::UnsafeSvg(
            "active, image, or text tag rejected",
        ));
    }

    let doc = XmlDocument::parse_with_options(
        text,
        ParsingOptions {
            allow_dtd: false,
            nodes_limit: SVG_MAX_ELEMENTS as u32,
            ..Default::default()
        },
    )
    .map_err(|err| match err {
        roxmltree::Error::DtdDetected => DecodeError::UnsafeSvg("xml dtd detected"),
        roxmltree::Error::NodesLimitReached | roxmltree::Error::AttributesLimitReached => {
            DecodeError::SourceLimit
        }
        _ => DecodeError::MalformedHeader,
    })?;

    let root = doc.root_element();
    if !root.tag_name().name().eq_ignore_ascii_case("svg") {
        return Err(DecodeError::UnsupportedFormat);
    }

    let mut element_count = 0_usize;
    let mut attr_count = 0_usize;
    validate_xml_svg_node(root, 1, &mut element_count, &mut attr_count)?;

    let declared_dimensions = parse_svg_root_dimensions(root)?;
    Ok(PreflightPlan::Svg {
        declared_dimensions,
    })
}

fn validate_xml_svg_node(
    node: XmlNode<'_, '_>,
    depth: usize,
    element_count: &mut usize,
    attr_count: &mut usize,
) -> Result<(), DecodeError> {
    if depth > SVG_MAX_DEPTH {
        return Err(DecodeError::UnsafeSvg("svg nesting depth exceeds 64"));
    }
    if node.is_element() {
        *element_count += 1;
        if *element_count > SVG_MAX_ELEMENTS {
            return Err(DecodeError::SourceLimit);
        }

        let tag = node.tag_name().name();
        validate_svg_tag(tag)?;

        if tag.eq_ignore_ascii_case("style") {
            let css = node.text().unwrap_or("");
            validate_svg_css_snippet(css)?;
        }

        for attr in node.attributes() {
            *attr_count += 1;
            if *attr_count > SVG_MAX_ATTRIBUTES {
                return Err(DecodeError::SourceLimit);
            }
            validate_svg_attribute(attr.name(), attr.value())?;
        }

        for child in node.children() {
            validate_xml_svg_node(child, depth + 1, element_count, attr_count)?;
        }
    }
    Ok(())
}

fn validate_svg_tag(tag: &str) -> Result<(), DecodeError> {
    let lower = tag.to_ascii_lowercase();
    match lower.as_str() {
        "svg" | "g" | "defs" | "title" | "desc" | "metadata" | "path" | "rect" | "circle"
        | "ellipse" | "line" | "polyline" | "polygon" | "lineargradient" | "radialgradient"
        | "stop" | "style" | "switch" | "symbol" => Ok(()),
        "script" => Err(DecodeError::UnsafeSvg("script element rejected")),
        "image" => Err(DecodeError::UnsafeSvg("image element rejected")),
        "text" | "tspan" | "textpath" | "tref" => {
            Err(DecodeError::UnsafeSvg("text element rejected"))
        }
        "filter" => Err(DecodeError::UnsafeSvg("filter element rejected")),
        "mask" => Err(DecodeError::UnsafeSvg("mask element rejected")),
        "clippath" => Err(DecodeError::UnsafeSvg("clipPath element rejected")),
        "pattern" => Err(DecodeError::UnsafeSvg("pattern element rejected")),
        "use" => Err(DecodeError::UnsafeSvg("use element rejected")),
        "a" | "foreignobject" => Err(DecodeError::UnsafeSvg("active/foreign element rejected")),
        _ if lower.starts_with("fe") => Err(DecodeError::UnsafeSvg("filter primitive rejected")),
        _ if lower.starts_with("animate") || lower == "set" || lower == "mpath" => {
            Err(DecodeError::UnsafeSvg("animation element rejected"))
        }
        _ => Err(DecodeError::UnsafeSvg("unsupported svg element")),
    }
}

fn validate_svg_attribute(name: &str, value: &str) -> Result<(), DecodeError> {
    let lower_name = name.to_ascii_lowercase();
    let lower_val = value.trim().to_ascii_lowercase();

    if lower_name.starts_with("on") {
        return Err(DecodeError::UnsafeSvg("event handler attribute rejected"));
    }
    if lower_name == "href" {
        return Err(DecodeError::UnsafeSvg("href attribute rejected"));
    }
    if lower_val.contains("http:")
        || lower_val.contains("https:")
        || lower_val.contains("file:")
        || lower_val.contains("data:")
        || lower_val.contains("javascript:")
        || lower_val.contains("//")
    {
        return Err(DecodeError::UnsafeSvg("external or data URL rejected"));
    }
    if lower_name == "opacity" || lower_name == "mix-blend-mode" || lower_name == "isolation" {
        if lower_name == "opacity" && !is_opaque_css_value(&lower_val) {
            return Err(DecodeError::UnsafeSvg("non-opaque group opacity rejected"));
        }
        if lower_name == "mix-blend-mode" && lower_val != "normal" {
            return Err(DecodeError::UnsafeSvg("non-normal mix-blend-mode rejected"));
        }
        if lower_name == "isolation" && lower_val == "isolate" {
            return Err(DecodeError::UnsafeSvg("isolation isolate rejected"));
        }
    }
    if matches!(
        lower_name.as_str(),
        "filter" | "mask" | "clip-path" | "mask-image"
    ) && lower_val != "none"
    {
        return Err(DecodeError::UnsafeSvg(
            "compositing layer attribute rejected",
        ));
    }
    if lower_name == "style" {
        validate_svg_css_snippet(&lower_val)?;
    }
    Ok(())
}

fn validate_svg_css_snippet(css: &str) -> Result<(), DecodeError> {
    let lower = css.to_ascii_lowercase();
    if lower.contains("@import")
        || lower.contains("javascript:")
        || lower.contains("data:")
        || lower.contains("http:")
        || lower.contains("https:")
        || lower.contains("file:")
    {
        return Err(DecodeError::UnsafeSvg("unsafe css url or import rejected"));
    }
    Ok(())
}

fn is_opaque_css_value(value: &str) -> bool {
    if value == "1" || value == "1.0" || value == "100%" {
        return true;
    }
    value
        .parse::<f32>()
        .is_ok_and(|num| (num - 1.0).abs() < 1e-6)
}

fn parse_svg_root_dimensions(
    root: XmlNode<'_, '_>,
) -> Result<Option<CoverDimensions>, DecodeError> {
    let width_attr = root.attribute("width").and_then(parse_svg_px_len);
    let height_attr = root.attribute("height").and_then(parse_svg_px_len);
    if let (Some(w), Some(h)) = (width_attr, height_attr) {
        return Ok(Some(validate_f32_svg_size(w, h)?));
    }
    if let Some(view_box) = root.attribute("viewBox") {
        let nums: Vec<f32> = view_box
            .split(|c: char| c.is_ascii_whitespace() || c == ',')
            .filter(|part| !part.is_empty())
            .filter_map(|part| part.parse::<f32>().ok())
            .collect();
        if nums.len() == 4 {
            return Ok(Some(validate_f32_svg_size(nums[2], nums[3])?));
        }
    }
    Ok(None)
}

fn parse_svg_px_len(raw: &str) -> Option<f32> {
    let trimmed = raw.trim();
    if trimmed.ends_with('%') {
        return None;
    }
    let numeric = trimmed.strip_suffix("px").unwrap_or(trimmed).trim();
    numeric.parse::<f32>().ok()
}

fn validate_f32_svg_size(width: f32, height: f32) -> Result<CoverDimensions, DecodeError> {
    if !width.is_finite() || !height.is_finite() || width <= 0.0 || height <= 0.0 {
        return Err(DecodeError::InvalidDimensions(DimensionError::Empty));
    }
    if width.ceil() > MAX_SOURCE_EDGE as f32 || height.ceil() > MAX_SOURCE_EDGE as f32 {
        return Err(DecodeError::InvalidDimensions(DimensionError::EdgeLimit));
    }
    let dims = CoverDimensions::new(width.ceil() as u32, height.ceil() as u32);
    dims.validate_source()
        .map_err(DecodeError::InvalidDimensions)?;
    Ok(dims)
}

fn execute_jpeg(
    bytes: &[u8],
    source_dimensions: CoverDimensions,
    components: u8,
    max_output: CoverDimensions,
    worker_reservation: usize,
) -> Result<DecodedCover, DecodeError> {
    let target_cs = if components == 4 {
        ColorSpace::CMYK
    } else {
        ColorSpace::RGBA
    };
    let options = DecoderOptions::default()
        .set_max_width(usize::try_from(MAX_SOURCE_EDGE).unwrap_or(8_192))
        .set_max_height(usize::try_from(MAX_SOURCE_EDGE).unwrap_or(8_192))
        .jpeg_set_out_colorspace(target_cs);

    let mut decoder = JpegDecoder::new_with_options(ZCursor::new(bytes), options);
    decoder
        .decode_headers()
        .map_err(|_| DecodeError::DecodeFailure("jpeg header decode failed"))?;

    let info = decoder
        .info()
        .ok_or(DecodeError::DecodeFailure("missing jpeg info"))?;
    let actual_dims = CoverDimensions::new(u32::from(info.width), u32::from(info.height));
    if actual_dims != source_dimensions {
        return Err(DecodeError::MalformedHeader);
    }

    let raw_len = decoder
        .output_buffer_size()
        .ok_or(DecodeError::BudgetOverflow)?;
    let mut raw = vec![0_u8; raw_len];
    decoder
        .decode_into(&mut raw)
        .map_err(|_| DecodeError::DecodeFailure("jpeg decode_into failed"))?;

    let actual_cs = decoder.output_colorspace().unwrap_or(target_cs);
    drop(decoder);

    let full_rgba = normalize_jpeg_pixels_to_rgba(raw, actual_cs, source_dimensions)?;
    let output_dimensions = compute_output_dimensions(source_dimensions, max_output)?;
    let rgba = downsample_rgba_exact(&full_rgba, source_dimensions, output_dimensions)?;

    Ok(DecodedCover {
        source_dimensions,
        output_dimensions,
        rgba,
        worker_reservation,
    })
}

fn normalize_jpeg_pixels_to_rgba(
    raw: Vec<u8>,
    colorspace: ColorSpace,
    dimensions: CoverDimensions,
) -> Result<Vec<u8>, DecodeError> {
    let pixel_count = usize::try_from(
        dimensions
            .validate_source()
            .map_err(DecodeError::InvalidDimensions)?,
    )
    .map_err(|_| DecodeError::BudgetOverflow)?;
    let expected_rgba = pixel_count
        .checked_mul(4)
        .ok_or(DecodeError::BudgetOverflow)?;

    match colorspace {
        ColorSpace::RGBA if raw.len() == expected_rgba => Ok(raw),
        ColorSpace::RGB if raw.len() == pixel_count * 3 => {
            let mut out = Vec::with_capacity(expected_rgba);
            for rgb in raw.as_chunks::<3>().0 {
                out.extend_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
            }
            Ok(out)
        }
        ColorSpace::Luma if raw.len() == pixel_count => {
            let mut out = Vec::with_capacity(expected_rgba);
            for &y in &raw {
                out.extend_from_slice(&[y, y, y, 255]);
            }
            Ok(out)
        }
        ColorSpace::CMYK if raw.len() == expected_rgba => {
            let mut out = raw;
            for px in out.as_chunks_mut::<4>().0 {
                let c = u16::from(px[0]);
                let m = u16::from(px[1]);
                let y = u16::from(px[2]);
                let k = u16::from(px[3]);
                px[0] = ((c * k) / 255) as u8;
                px[1] = ((m * k) / 255) as u8;
                px[2] = ((y * k) / 255) as u8;
                px[3] = 255;
            }
            Ok(out)
        }
        _ => Err(DecodeError::DecodeFailure(
            "unexpected jpeg colorspace output",
        )),
    }
}

fn execute_png(
    bytes: &[u8],
    source_dimensions: CoverDimensions,
    interlaced: bool,
    max_output: CoverDimensions,
    worker_reservation: usize,
) -> Result<DecodedCover, DecodeError> {
    let mut decoder = PngDecoder::new_with_limits(
        Cursor::new(bytes),
        PngLimits {
            bytes: PNG_STREAM_LIMIT,
        },
    );
    decoder.set_ignore_text_chunk(true);
    decoder.set_ignore_iccp_chunk(true);
    decoder.set_transformations(
        Transformations::EXPAND | Transformations::STRIP_16 | Transformations::ALPHA,
    );

    let mut reader = decoder
        .read_info()
        .map_err(|_| DecodeError::DecodeFailure("png read_info failed"))?;
    let info = reader.info();
    let actual_dims = CoverDimensions::new(info.width, info.height);
    if actual_dims != source_dimensions {
        return Err(DecodeError::MalformedHeader);
    }

    let output_dimensions = compute_output_dimensions(source_dimensions, max_output)?;
    let (color_type, bit_depth) = reader.output_color_type();
    if bit_depth != png::BitDepth::Eight {
        return Err(DecodeError::DecodeFailure("png unexpected bit depth"));
    }

    let rgba = if interlaced {
        let frame_len = reader
            .output_buffer_size()
            .ok_or(DecodeError::BudgetOverflow)?;
        let mut frame = vec![0_u8; frame_len];
        let out_info = reader
            .next_frame(&mut frame)
            .map_err(|_| DecodeError::DecodeFailure("png interlaced frame decode failed"))?;
        drop(reader);

        let expected = usize::try_from(out_info.width)
            .ok()
            .and_then(|w| w.checked_mul(usize::try_from(out_info.height).ok()?))
            .and_then(|px| px.checked_mul(color_type.samples()))
            .ok_or(DecodeError::BudgetOverflow)?;
        if frame.len() < expected {
            return Err(DecodeError::DecodeFailure("png short interlaced frame"));
        }

        if color_type == ColorType::Rgba
            && source_dimensions == output_dimensions
            && frame.len() == expected
            && frame.capacity() == expected
        {
            frame
        } else {
            let mut downsampler =
                StreamingRowDownsampler::new(source_dimensions, output_dimensions)?;
            let src_row_stride = source_dimensions.width as usize * color_type.samples();
            if color_type == ColorType::Rgba {
                for src_row in frame[..expected].chunks_exact(src_row_stride) {
                    downsampler.push_row(src_row);
                }
            } else {
                let mut rgba_row = vec![0_u8; source_dimensions.width as usize * 4];
                for src_row in frame[..expected].chunks_exact(src_row_stride) {
                    expand_png_row_to_rgba(src_row, color_type, &mut rgba_row)?;
                    downsampler.push_row(&rgba_row);
                }
            }
            drop(frame);
            downsampler.finish_exact()?
        }
    } else {
        let mut downsampler = StreamingRowDownsampler::new(source_dimensions, output_dimensions)?;
        let src_row_len = reader
            .output_line_size(source_dimensions.width)
            .ok_or(DecodeError::BudgetOverflow)?;
        let mut row_scratch = vec![0_u8; src_row_len];
        let mut rgba_row = vec![0_u8; source_dimensions.width as usize * 4];
        for _y in 0..source_dimensions.height {
            let status = reader
                .read_row(&mut row_scratch)
                .map_err(|_| DecodeError::DecodeFailure("png row decode failed"))?;
            if status.is_none() {
                return Err(DecodeError::DecodeFailure("png ended before expected rows"));
            }
            expand_png_row_to_rgba(&row_scratch, color_type, &mut rgba_row)?;
            downsampler.push_row(&rgba_row);
        }
        downsampler.finish_exact()?
    };

    Ok(DecodedCover {
        source_dimensions,
        output_dimensions,
        rgba,
        worker_reservation,
    })
}

fn expand_png_row_to_rgba(
    src: &[u8],
    color_type: ColorType,
    dst: &mut [u8],
) -> Result<(), DecodeError> {
    match color_type {
        ColorType::Rgba => {
            if src.len() != dst.len() {
                return Err(DecodeError::DecodeFailure("png rgba row mismatch"));
            }
            dst.copy_from_slice(src);
        }
        ColorType::Rgb => {
            for (s, d) in src
                .as_chunks::<3>()
                .0
                .iter()
                .zip(dst.as_chunks_mut::<4>().0)
            {
                d[..3].copy_from_slice(s);
                d[3] = 255;
            }
        }
        ColorType::GrayscaleAlpha => {
            for (s, d) in src
                .as_chunks::<2>()
                .0
                .iter()
                .zip(dst.as_chunks_mut::<4>().0)
            {
                d[0] = s[0];
                d[1] = s[0];
                d[2] = s[0];
                d[3] = s[1];
            }
        }
        ColorType::Grayscale => {
            for (&g, d) in src.iter().zip(dst.as_chunks_mut::<4>().0) {
                d[0] = g;
                d[1] = g;
                d[2] = g;
                d[3] = 255;
            }
        }
        ColorType::Indexed => return Err(DecodeError::DecodeFailure("unexpanded indexed png")),
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn execute_gif(
    bytes: &[u8],
    source_dimensions: CoverDimensions,
    frame_dimensions: CoverDimensions,
    frame_left: u16,
    frame_top: u16,
    full_canvas_copy_needed: bool,
    max_output: CoverDimensions,
    worker_reservation: usize,
) -> Result<DecodedCover, DecodeError> {
    let mut opts = DecodeOptions::new();
    opts.set_color_output(ColorOutput::RGBA);
    opts.check_frame_consistency(true);
    opts.set_memory_limit(MemoryLimit::Bytes(
        NonZeroU64::new(MAX_SOURCE_PIXELS * 4).expect("non-zero limit"),
    ));

    let mut decoder = opts
        .read_info(Cursor::new(bytes))
        .map_err(|_| DecodeError::DecodeFailure("gif header decode failed"))?;
    let frame = decoder
        .read_next_frame()
        .map_err(|_| DecodeError::DecodeFailure("gif frame decode failed"))?
        .ok_or(DecodeError::DecodeFailure("gif missing first frame"))?;

    if u32::from(frame.width) != frame_dimensions.width
        || u32::from(frame.height) != frame_dimensions.height
    {
        return Err(DecodeError::MalformedHeader);
    }

    let expected_frame_len = usize::from(frame.width) * usize::from(frame.height) * 4;
    if frame.buffer.len() != expected_frame_len {
        return Err(DecodeError::DecodeFailure("gif unexpected frame length"));
    }

    let output_dimensions = compute_output_dimensions(source_dimensions, max_output)?;
    let rgba = if !full_canvas_copy_needed {
        downsample_rgba_exact(&frame.buffer, source_dimensions, output_dimensions)?
    } else {
        let canvas_len = source_dimensions.width as usize * source_dimensions.height as usize * 4;
        let mut canvas = vec![0_u8; canvas_len];
        let src_stride = usize::from(frame.width) * 4;
        let dst_stride = source_dimensions.width as usize * 4;
        for row_idx in 0..usize::from(frame.height) {
            let src_start = row_idx * src_stride;
            let dst_y = usize::from(frame_top) + row_idx;
            let dst_start = dst_y * dst_stride + usize::from(frame_left) * 4;
            canvas[dst_start..dst_start + src_stride]
                .copy_from_slice(&frame.buffer[src_start..src_start + src_stride]);
        }
        downsample_rgba_exact(&canvas, source_dimensions, output_dimensions)?
    };

    Ok(DecodedCover {
        source_dimensions,
        output_dimensions,
        rgba,
        worker_reservation,
    })
}

fn execute_webp(
    bytes: &[u8],
    webp: &WebpPreflight,
    max_output: CoverDimensions,
    worker_reservation: usize,
) -> Result<DecodedCover, DecodeError> {
    let source_dimensions = webp.dimensions;
    let output_dimensions = compute_output_dimensions(source_dimensions, max_output)?;
    let source_pixels = usize::try_from(
        source_dimensions
            .validate_source()
            .map_err(DecodeError::InvalidDimensions)?,
    )
    .map_err(|_| DecodeError::BudgetOverflow)?;
    let rgba_len = source_pixels
        .checked_mul(4)
        .ok_or(DecodeError::BudgetOverflow)?;

    let mut full_rgba = if let Some((v0, v1)) = webp.vp8_slice {
        let vp8_bytes = &bytes[v0..v1];
        let mut rgba = vec![0_u8; rgba_len];
        {
            let frame = Vp8Decoder::decode_frame(Vp8Input(vp8_bytes))
                .map_err(|_| DecodeError::DecodeFailure("webp vp8 decode failed"))?;
            if u32::from(frame.width) != source_dimensions.width
                || u32::from(frame.height) != source_dimensions.height
            {
                return Err(DecodeError::MalformedHeader);
            }
            yuv_frame_to_rgba(
                &frame.ybuf,
                &frame.ubuf,
                &frame.vbuf,
                usize::from(frame.width),
                usize::from(frame.height),
                &mut rgba,
            )?;
        }

        if let Some((a0, a1)) = webp.alph_slice {
            apply_alph_chunk(
                &bytes[a0..a1],
                source_dimensions.width as usize,
                source_dimensions.height as usize,
                webp.alph_filter,
                webp.alph_compressed,
                &mut rgba,
            )?;
        }
        rgba
    } else if let Some((l0, l1)) = webp.vp8l_slice {
        vp8l::decode_vp8l_full(
            &bytes[l0..l1],
            source_dimensions.width as u16,
            source_dimensions.height as u16,
            VP8L_DEFAULT_INTERNAL_RESERVE,
        )?
    } else {
        return Err(DecodeError::MalformedHeader);
    };

    if webp.is_opaque_vp8 {
        for px in full_rgba.as_chunks_mut::<4>().0 {
            px[3] = 255;
        }
    }

    let rgba = downsample_rgba_exact(&full_rgba, source_dimensions, output_dimensions)?;
    Ok(DecodedCover {
        source_dimensions,
        output_dimensions,
        rgba,
        worker_reservation,
    })
}

fn yuv_frame_to_rgba(
    ybuf: &[u8],
    ubuf: &[u8],
    vbuf: &[u8],
    width: usize,
    height: usize,
    out: &mut [u8],
) -> Result<(), DecodeError> {
    let buffer_width = width.next_multiple_of(16);
    let chroma_buffer_width = buffer_width / 2;
    let chroma_height = height.div_ceil(2);
    if ybuf.len() < height * buffer_width
        || ubuf.len() < chroma_height * chroma_buffer_width
        || vbuf.len() < chroma_height * chroma_buffer_width
        || out.len() != width * height * 4
    {
        return Err(DecodeError::DecodeFailure("vp8 yuv buffer size mismatch"));
    }

    for y in 0..height {
        let cy = y / 2;
        for x in 0..width {
            let cx = x / 2;
            let luma = i32::from(ybuf[y * buffer_width + x]);
            let u = i32::from(ubuf[cy * chroma_buffer_width + cx]);
            let v = i32::from(vbuf[cy * chroma_buffer_width + cx]);

            let c = luma - 16;
            let d = u - 128;
            let e = v - 128;

            let r = ((298 * c + 409 * e + 128) >> 8).clamp(0, 255) as u8;
            let g = ((298 * c - 100 * d - 208 * e + 128) >> 8).clamp(0, 255) as u8;
            let b = ((298 * c + 516 * d + 128) >> 8).clamp(0, 255) as u8;

            let idx = (y * width + x) * 4;
            out[idx] = r;
            out[idx + 1] = g;
            out[idx + 2] = b;
            out[idx + 3] = 255;
        }
    }
    Ok(())
}

fn apply_alph_chunk(
    payload: &[u8],
    width: usize,
    height: usize,
    filter: AlphaFilter,
    compressed: bool,
    rgba: &mut [u8],
) -> Result<(), DecodeError> {
    if payload.is_empty() || rgba.len() != width * height * 4 {
        return Err(DecodeError::MalformedHeader);
    }
    let data = &payload[1..];
    if !compressed {
        if data.len() < width * height {
            return Err(DecodeError::MalformedHeader);
        }
        apply_alpha_samples(width, height, filter, rgba, |idx| data[idx]);
    } else {
        let w16 = u16::try_from(width).map_err(|_| DecodeError::BudgetOverflow)?;
        let h16 = u16::try_from(height).map_err(|_| DecodeError::BudgetOverflow)?;
        let argb = vp8l::decode_vp8l_implicit(data, w16, h16, VP8L_DEFAULT_INTERNAL_RESERVE)?;
        if argb.len() != width * height * 4 {
            return Err(DecodeError::DecodeFailure("alph vp8l output mismatch"));
        }
        apply_alpha_samples(width, height, filter, rgba, |idx| argb[idx * 4 + 1]);
    }
    Ok(())
}

fn apply_alpha_samples<F: Fn(usize) -> u8>(
    width: usize,
    height: usize,
    filter: AlphaFilter,
    rgba: &mut [u8],
    raw_alpha_at: F,
) {
    for y in 0..height {
        for x in 0..width {
            let idx = y * width + x;
            let predictor = match filter {
                AlphaFilter::None => 0_u8,
                AlphaFilter::Horizontal => {
                    if x == 0 && y == 0 {
                        0
                    } else if x == 0 {
                        rgba[((y - 1) * width) * 4 + 3]
                    } else {
                        rgba[(idx - 1) * 4 + 3]
                    }
                }
                AlphaFilter::Vertical => {
                    if x == 0 && y == 0 {
                        0
                    } else if y == 0 {
                        rgba[(idx - 1) * 4 + 3]
                    } else {
                        rgba[((y - 1) * width + x) * 4 + 3]
                    }
                }
                AlphaFilter::Gradient => {
                    let (left, top, top_left) = match (x, y) {
                        (0, 0) => (0_i16, 0_i16, 0_i16),
                        (0, y) => {
                            let v = i16::from(rgba[((y - 1) * width) * 4 + 3]);
                            (v, v, v)
                        }
                        (x, 0) => {
                            let v = i16::from(rgba[(x - 1) * 4 + 3]);
                            (v, v, v)
                        }
                        (x, y) => (
                            i16::from(rgba[(y * width + x - 1) * 4 + 3]),
                            i16::from(rgba[((y - 1) * width + x) * 4 + 3]),
                            i16::from(rgba[((y - 1) * width + x - 1) * 4 + 3]),
                        ),
                    };
                    (left + top - top_left).clamp(0, 255) as u8
                }
            };
            rgba[idx * 4 + 3] = raw_alpha_at(idx).wrapping_add(predictor);
        }
    }
}

fn execute_svg(
    bytes: &[u8],
    max_output: CoverDimensions,
    bound: &DecoderBound,
) -> Result<DecodedCover, DecodeError> {
    let trimmed = trim_leading_xml_bom_and_ws(bytes);
    let text = std::str::from_utf8(trimmed).map_err(|_| DecodeError::MalformedHeader)?;
    let doc = XmlDocument::parse_with_options(
        text,
        ParsingOptions {
            allow_dtd: false,
            nodes_limit: SVG_MAX_ELEMENTS as u32,
            ..Default::default()
        },
    )
    .map_err(|_| DecodeError::MalformedHeader)?;

    let opts = UsvgOptions {
        max_depth: SVG_MAX_DEPTH as u32,
        ..UsvgOptions::default()
    };
    let tree = UsvgTree::from_xmltree(&doc, &opts)
        .map_err(|_| DecodeError::DecodeFailure("usvg failed"))?;
    drop(doc);

    verify_usvg_tree_static_subset(&tree)?;

    let size = tree.size();
    let source_dimensions = validate_f32_svg_size(size.width(), size.height())?;
    let output_dimensions = compute_output_dimensions(source_dimensions, max_output)?;
    let out_bytes = output_dimensions
        .output_rgba_bytes()
        .map_err(DecodeError::InvalidDimensions)?;
    if out_bytes > bound.caller_output_bytes {
        return Err(DecodeError::WorkerBudgetExceeded {
            required: out_bytes,
            remaining: bound.caller_output_bytes,
        });
    }

    let mut rgba = vec![0; out_bytes];
    {
        let mut pixmap =
            PixmapMut::from_bytes(&mut rgba, output_dimensions.width, output_dimensions.height)
                .ok_or(DecodeError::DecodeFailure("svg pixmap alloc mismatch"))?;
        let scale_x = output_dimensions.width as f32 / size.width();
        let scale_y = output_dimensions.height as f32 / size.height();
        resvg_render(&tree, Transform::from_scale(scale_x, scale_y), &mut pixmap);
    }

    unpremultiply_rgba(&mut rgba);

    Ok(DecodedCover {
        source_dimensions,
        output_dimensions,
        rgba,
        worker_reservation: bound.total_additional_bytes,
    })
}

fn verify_usvg_tree_static_subset(tree: &UsvgTree) -> Result<(), DecodeError> {
    if !tree.patterns().is_empty()
        || !tree.clip_paths().is_empty()
        || !tree.masks().is_empty()
        || !tree.filters().is_empty()
        || tree.has_text_nodes()
    {
        return Err(DecodeError::UnsafeSvg(
            "usvg defs, pattern, filter, mask, clip, or text rejected",
        ));
    }

    let mut total_segments = 0_usize;
    verify_usvg_group(tree.root(), 0, &mut total_segments)
}

fn verify_usvg_group(
    group: &usvg::Group,
    depth: usize,
    total_segments: &mut usize,
) -> Result<(), DecodeError> {
    if depth > SVG_MAX_DEPTH {
        return Err(DecodeError::UnsafeSvg("usvg depth exceeds 64"));
    }
    if group.should_isolate()
        || group.isolate()
        || group.opacity() != Opacity::ONE
        || group.blend_mode() != BlendMode::Normal
        || group.clip_path().is_some()
        || group.mask().is_some()
        || !group.filters().is_empty()
    {
        return Err(DecodeError::UnsafeSvg("usvg isolated group rejected"));
    }

    for child in group.children() {
        match child {
            UsvgNode::Group(inner) => verify_usvg_group(inner, depth + 1, total_segments)?,
            UsvgNode::Path(path) => {
                *total_segments = total_segments
                    .checked_add(path.data().verbs().len())
                    .ok_or(DecodeError::SourceLimit)?;
                if *total_segments > SVG_MAX_PATH_SEGMENTS {
                    return Err(DecodeError::SourceLimit);
                }
                if path
                    .fill()
                    .is_some_and(|fill| matches!(fill.paint(), Paint::Pattern(_)))
                    || path
                        .stroke()
                        .is_some_and(|stroke| matches!(stroke.paint(), Paint::Pattern(_)))
                {
                    return Err(DecodeError::UnsafeSvg("usvg pattern paint rejected"));
                }
            }
            UsvgNode::Image(_) => return Err(DecodeError::UnsafeSvg("usvg image node rejected")),
            UsvgNode::Text(_) => return Err(DecodeError::UnsafeSvg("usvg text node rejected")),
        }
    }
    Ok(())
}

fn unpremultiply_rgba(rgba: &mut [u8]) {
    for px in rgba.as_chunks_mut::<4>().0 {
        let a = px[3];
        if a == 0 {
            px[0] = 0;
            px[1] = 0;
            px[2] = 0;
        } else if a < 255 {
            let a16 = u16::from(a);
            px[0] = ((u16::from(px[0]) * 255 + a16 / 2) / a16).min(255) as u8;
            px[1] = ((u16::from(px[1]) * 255 + a16 / 2) / a16).min(255) as u8;
            px[2] = ((u16::from(px[2]) * 255 + a16 / 2) / a16).min(255) as u8;
        }
    }
}

fn downsample_rgba_exact(
    src: &[u8],
    src_dims: CoverDimensions,
    dst_dims: CoverDimensions,
) -> Result<Vec<u8>, DecodeError> {
    let out_bytes = dst_dims
        .output_rgba_bytes()
        .map_err(DecodeError::InvalidDimensions)?;
    if src_dims == dst_dims {
        if src.len() != out_bytes {
            return Err(DecodeError::DecodeFailure("source rgba len mismatch"));
        }
        let mut exact = Vec::with_capacity(out_bytes);
        exact.extend_from_slice(src);
        return Ok(exact);
    }

    let mut downsampler = StreamingRowDownsampler::new(src_dims, dst_dims)?;
    let row_len = src_dims.width as usize * 4;
    if src.len() != row_len * src_dims.height as usize {
        return Err(DecodeError::DecodeFailure("source rgba len mismatch"));
    }
    for row in src.chunks_exact(row_len) {
        downsampler.push_row(row);
    }
    downsampler.finish_exact()
}

struct StreamingRowDownsampler {
    src_w: usize,
    src_h: usize,
    dst_w: usize,
    dst_h: usize,
    accum_rgba_cnt: Vec<[u64; 5]>,
    current_src_y: usize,
    current_dst_y: usize,
    out: Vec<u8>,
}

impl StreamingRowDownsampler {
    fn new(src_dims: CoverDimensions, dst_dims: CoverDimensions) -> Result<Self, DecodeError> {
        let out_bytes = dst_dims
            .output_rgba_bytes()
            .map_err(DecodeError::InvalidDimensions)?;
        if out_bytes > MAX_RGBA_BYTES {
            return Err(DecodeError::InvalidDimensions(DimensionError::PixelLimit));
        }
        let dst_w = dst_dims.width as usize;
        let scratch_bytes = dst_w
            .checked_mul(std::mem::size_of::<[u64; 5]>())
            .ok_or(DecodeError::BudgetOverflow)?;
        if scratch_bytes > DOWNSAMPLER_SCRATCH_LIMIT {
            return Err(DecodeError::WorkerBudgetExceeded {
                required: scratch_bytes,
                remaining: DOWNSAMPLER_SCRATCH_LIMIT,
            });
        }
        let out = vec![0; out_bytes];
        let accum_rgba_cnt = vec![[0; 5]; dst_w];

        Ok(Self {
            src_w: src_dims.width as usize,
            src_h: src_dims.height as usize,
            dst_w,
            dst_h: dst_dims.height as usize,
            accum_rgba_cnt,
            current_src_y: 0,
            current_dst_y: 0,
            out,
        })
    }

    fn push_row(&mut self, row_rgba: &[u8]) {
        if self.current_src_y >= self.src_h {
            return;
        }
        for dst_x in 0..self.dst_w {
            let x0 = (dst_x * self.src_w) / self.dst_w;
            let x1 = (((dst_x + 1) * self.src_w) / self.dst_w)
                .max(x0 + 1)
                .min(self.src_w);
            let slot = &mut self.accum_rgba_cnt[dst_x];
            for src_x in x0..x1 {
                let p = &row_rgba[src_x * 4..src_x * 4 + 4];
                let a = u64::from(p[3]);
                slot[0] += u64::from(p[0]) * a;
                slot[1] += u64::from(p[1]) * a;
                slot[2] += u64::from(p[2]) * a;
                slot[3] += a;
                slot[4] += 1;
            }
        }
        self.current_src_y += 1;

        while self.current_dst_y < self.dst_h {
            let end_y = (((self.current_dst_y + 1) * self.src_h) / self.dst_h)
                .max((self.current_dst_y * self.src_h) / self.dst_h + 1)
                .min(self.src_h);
            if self.current_src_y < end_y {
                break;
            }
            self.flush_dst_row(self.current_dst_y);
            self.current_dst_y += 1;
        }
    }

    fn flush_dst_row(&mut self, dst_y: usize) {
        let row_offset = dst_y * self.dst_w * 4;
        for (dst_x, slot) in self.accum_rgba_cnt.iter_mut().enumerate() {
            let cnt = slot[4].max(1);
            let sum_a = slot[3];
            let half_a = sum_a / 2;
            let out_px = &mut self.out[row_offset + dst_x * 4..row_offset + dst_x * 4 + 4];
            for ch in 0..3 {
                out_px[ch] = (slot[ch] + half_a).checked_div(sum_a).unwrap_or(0).min(255) as u8;
            }
            out_px[3] = ((sum_a + cnt / 2) / cnt).min(255) as u8;
            *slot = [0; 5];
        }
    }

    fn finish_exact(mut self) -> Result<Vec<u8>, DecodeError> {
        while self.current_dst_y < self.dst_h {
            self.flush_dst_row(self.current_dst_y);
            self.current_dst_y += 1;
        }
        Ok(self.out)
    }
}

mod vp8l {
    use super::{DecodeError, MAX_SOURCE_PIXELS, VP8L_MAX_HUFF_GROUPS_RESERVED};

    const CODE_LENGTH_CODES: usize = 19;
    const CODE_LENGTH_ORDER: [usize; CODE_LENGTH_CODES] = [
        17, 18, 0, 1, 2, 3, 4, 5, 16, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15,
    ];
    const ALPHABET_BASE: [u16; 5] = [280, 256, 256, 256, 40];
    const DISTANCE_MAP: [(i8, i8); 120] = [
        (0, 1),
        (1, 0),
        (1, 1),
        (-1, 1),
        (0, 2),
        (2, 0),
        (1, 2),
        (-1, 2),
        (2, 1),
        (-2, 1),
        (2, 2),
        (-2, 2),
        (0, 3),
        (3, 0),
        (1, 3),
        (-1, 3),
        (3, 1),
        (-3, 1),
        (2, 3),
        (-2, 3),
        (3, 2),
        (-3, 2),
        (0, 4),
        (4, 0),
        (1, 4),
        (-1, 4),
        (4, 1),
        (-4, 1),
        (3, 3),
        (-3, 3),
        (2, 4),
        (-2, 4),
        (4, 2),
        (-4, 2),
        (0, 5),
        (3, 4),
        (-3, 4),
        (4, 3),
        (-4, 3),
        (5, 0),
        (1, 5),
        (-1, 5),
        (5, 1),
        (-5, 1),
        (2, 5),
        (-2, 5),
        (5, 2),
        (-5, 2),
        (4, 4),
        (-4, 4),
        (3, 5),
        (-3, 5),
        (5, 3),
        (-5, 3),
        (0, 6),
        (6, 0),
        (1, 6),
        (-1, 6),
        (6, 1),
        (-6, 1),
        (2, 6),
        (-2, 6),
        (6, 2),
        (-6, 2),
        (4, 5),
        (-4, 5),
        (5, 4),
        (-5, 4),
        (3, 6),
        (-3, 6),
        (6, 3),
        (-6, 3),
        (0, 7),
        (7, 0),
        (1, 7),
        (-1, 7),
        (5, 5),
        (-5, 5),
        (7, 1),
        (-7, 1),
        (4, 6),
        (-4, 6),
        (6, 4),
        (-6, 4),
        (2, 7),
        (-2, 7),
        (7, 2),
        (-7, 2),
        (3, 7),
        (-3, 7),
        (7, 3),
        (-7, 3),
        (5, 6),
        (-5, 6),
        (6, 5),
        (-6, 5),
        (8, 0),
        (4, 7),
        (-4, 7),
        (7, 4),
        (-7, 4),
        (8, 1),
        (8, 2),
        (6, 6),
        (-6, 6),
        (8, 3),
        (5, 7),
        (-5, 7),
        (7, 5),
        (-7, 5),
        (8, 4),
        (6, 7),
        (-6, 7),
        (7, 6),
        (-7, 6),
        (8, 5),
        (7, 7),
        (-7, 7),
        (8, 6),
        (8, 7),
    ];

    struct BudgetTracker {
        limit: usize,
        used: usize,
    }

    impl BudgetTracker {
        fn reserve(&mut self, bytes: usize) -> Result<(), DecodeError> {
            let next = self
                .used
                .checked_add(bytes)
                .ok_or(DecodeError::BudgetOverflow)?;
            if next > self.limit {
                return Err(DecodeError::WorkerBudgetExceeded {
                    required: next,
                    remaining: self.limit.saturating_sub(self.used),
                });
            }
            self.used = next;
            Ok(())
        }
    }

    struct BitReader<'a> {
        data: &'a [u8],
        byte_pos: usize,
        bit_buf: u64,
        bit_count: u8,
    }

    impl<'a> BitReader<'a> {
        const fn new(data: &'a [u8]) -> Self {
            Self {
                data,
                byte_pos: 0,
                bit_buf: 0,
                bit_count: 0,
            }
        }

        fn fill(&mut self) {
            while self.bit_count <= 56 && self.byte_pos < self.data.len() {
                self.bit_buf |= u64::from(self.data[self.byte_pos]) << self.bit_count;
                self.bit_count += 8;
                self.byte_pos += 1;
            }
        }

        fn read_bits(&mut self, n: u8) -> Result<u32, DecodeError> {
            if n == 0 {
                return Ok(0);
            }
            if self.bit_count < n {
                self.fill();
            }
            if self.bit_count < n {
                return Err(DecodeError::DecodeFailure("vp8l truncated bitstream"));
            }
            let val = (self.bit_buf & ((1_u64 << n) - 1)) as u32;
            self.bit_buf >>= n;
            self.bit_count -= n;
            Ok(val)
        }
    }

    const LEAF_FLAG: u16 = 0x8000;
    const UNSET_SLOT: u16 = 0x7FFF;

    #[derive(Clone, Copy, Debug)]
    pub(super) struct BranchNode {
        zero: u16,
        one: u16,
    }

    const _: () = assert!(std::mem::size_of::<BranchNode>() == 4);

    #[derive(Clone, Debug)]
    enum HuffTree {
        Single(u16),
        Nodes(Vec<BranchNode>),
    }

    const fn huff_group_worst_bytes(color_cache_bits: Option<u8>) -> usize {
        let cache_syms = match color_cache_bits {
            Some(bits) => 1_usize << bits,
            None => 0,
        };
        let green_internal = (280 + cache_syms) - 1;
        let other_internal = (256 - 1) * 3 + (40 - 1);
        let heap_bytes = (green_internal + other_internal) * std::mem::size_of::<BranchNode>();
        std::mem::size_of::<[HuffTree; 5]>() + heap_bytes
    }

    impl HuffTree {
        fn from_code_lengths(lengths: &[u16]) -> Result<Self, DecodeError> {
            let mut count = [0_u32; 16];
            let mut nonzero = 0_usize;
            let mut single_sym = 0_u16;
            let mut max_len = 0_usize;
            for (sym, &len) in lengths.iter().enumerate() {
                if len > 15 {
                    return Err(DecodeError::DecodeFailure("vp8l huffman length > 15"));
                }
                if len > 0 {
                    count[usize::from(len)] += 1;
                    nonzero += 1;
                    single_sym = sym as u16;
                    max_len = max_len.max(usize::from(len));
                }
            }
            if nonzero == 0 {
                return Err(DecodeError::DecodeFailure("vp8l empty huffman"));
            }
            if nonzero == 1 {
                return Ok(Self::Single(single_sym));
            }
            if lengths.len() > usize::from(UNSET_SLOT) {
                return Err(DecodeError::DecodeFailure("vp8l huffman alphabet overflow"));
            }

            let mut next_code = [0_u32; 16];
            let mut code = 0_u32;
            for bits in 1..=max_len {
                next_code[bits] = code;
                code = (code + count[bits]) << 1;
            }
            if code != (1_u32 << (max_len + 1)) {
                return Err(DecodeError::DecodeFailure("vp8l invalid canonical huffman"));
            }

            let max_internal = nonzero - 1;
            let mut nodes = Vec::with_capacity(max_internal);
            nodes.push(BranchNode {
                zero: UNSET_SLOT,
                one: UNSET_SLOT,
            });

            for (sym, &len) in lengths.iter().enumerate() {
                if len == 0 {
                    continue;
                }
                let canonical = next_code[usize::from(len)];
                next_code[usize::from(len)] += 1;
                let mut idx = 0_usize;
                for shift in (1..len).rev() {
                    let bit = (canonical >> shift) & 1;
                    let slot = if bit == 0 {
                        nodes[idx].zero
                    } else {
                        nodes[idx].one
                    };
                    if slot == UNSET_SLOT {
                        let next_idx = nodes.len();
                        if next_idx >= max_internal {
                            return Err(DecodeError::DecodeFailure(
                                "vp8l huffman internal overflow",
                            ));
                        }
                        nodes.push(BranchNode {
                            zero: UNSET_SLOT,
                            one: UNSET_SLOT,
                        });
                        let encoded = next_idx as u16;
                        if bit == 0 {
                            nodes[idx].zero = encoded;
                        } else {
                            nodes[idx].one = encoded;
                        }
                        idx = next_idx;
                    } else if slot & LEAF_FLAG != 0 {
                        return Err(DecodeError::DecodeFailure("vp8l huffman collision"));
                    } else {
                        idx = usize::from(slot);
                    }
                }
                let final_bit = canonical & 1;
                let leaf = LEAF_FLAG | (sym as u16);
                let target = if final_bit == 0 {
                    &mut nodes[idx].zero
                } else {
                    &mut nodes[idx].one
                };
                if *target != UNSET_SLOT {
                    return Err(DecodeError::DecodeFailure("vp8l huffman leaf collision"));
                }
                *target = leaf;
            }

            Ok(Self::Nodes(nodes))
        }

        fn read_symbol(&self, br: &mut BitReader<'_>) -> Result<u16, DecodeError> {
            match self {
                Self::Single(sym) => Ok(*sym),
                Self::Nodes(nodes) => {
                    let mut idx = 0_usize;
                    loop {
                        let bit = br.read_bits(1)?;
                        let entry = if bit == 0 {
                            nodes[idx].zero
                        } else {
                            nodes[idx].one
                        };
                        if entry == UNSET_SLOT {
                            return Err(DecodeError::DecodeFailure("vp8l huffman empty node"));
                        }
                        if entry & LEAF_FLAG != 0 {
                            return Ok(entry & !LEAF_FLAG);
                        }
                        idx = usize::from(entry);
                    }
                }
            }
        }

        const fn is_single(&self) -> bool {
            matches!(self, Self::Single(_))
        }
    }

    enum Transform {
        Predictor { size_bits: u8, data: Vec<u8> },
        Color { size_bits: u8, data: Vec<u8> },
        SubtractGreen,
        ColorIndexing { table_size: u16, data: Vec<u8> },
    }

    pub(super) fn decode_vp8l_full(
        payload: &[u8],
        expected_w: u16,
        expected_h: u16,
        internal_limit: usize,
    ) -> Result<Vec<u8>, DecodeError> {
        let mut br = BitReader::new(payload);
        if br.read_bits(8)? != 0x2f {
            return Err(DecodeError::MalformedHeader);
        }
        let w = (br.read_bits(14)? + 1) as u16;
        let h = (br.read_bits(14)? + 1) as u16;
        let _alpha = br.read_bits(1)?;
        let version = br.read_bits(3)?;
        if version != 0 || w != expected_w || h != expected_h {
            return Err(DecodeError::MalformedHeader);
        }
        decode_vp8l_body(&mut br, w, h, internal_limit)
    }

    pub(super) fn decode_vp8l_implicit(
        payload: &[u8],
        width: u16,
        height: u16,
        internal_limit: usize,
    ) -> Result<Vec<u8>, DecodeError> {
        let mut br = BitReader::new(payload);
        decode_vp8l_body(&mut br, width, height, internal_limit)
    }

    fn decode_vp8l_body(
        br: &mut BitReader<'_>,
        width: u16,
        height: u16,
        internal_limit: usize,
    ) -> Result<Vec<u8>, DecodeError> {
        if u64::from(width) * u64::from(height) > MAX_SOURCE_PIXELS {
            return Err(DecodeError::BudgetOverflow);
        }
        let mut budget = BudgetTracker {
            limit: internal_limit,
            used: 0,
        };
        let mut seen = [false; 4];
        let mut transforms = Vec::new();
        let mut cur_w = width;

        while br.read_bits(1)? == 1 {
            let kind = br.read_bits(2)? as usize;
            if seen[kind] {
                return Err(DecodeError::DecodeFailure("vp8l duplicate transform"));
            }
            seen[kind] = true;
            match kind {
                0 => {
                    let size_bits = (br.read_bits(3)? + 2) as u8;
                    let bw = subsample(cur_w, size_bits);
                    let bh = subsample(height, size_bits);
                    let bytes = usize::from(bw) * usize::from(bh) * 4;
                    budget.reserve(bytes)?;
                    let mut data = vec![0_u8; bytes];
                    decode_image_stream(br, bw, bh, false, &mut data, &mut budget)?;
                    transforms.push(Transform::Predictor { size_bits, data });
                }
                1 => {
                    let size_bits = (br.read_bits(3)? + 2) as u8;
                    let bw = subsample(cur_w, size_bits);
                    let bh = subsample(height, size_bits);
                    let bytes = usize::from(bw) * usize::from(bh) * 4;
                    budget.reserve(bytes)?;
                    let mut data = vec![0_u8; bytes];
                    decode_image_stream(br, bw, bh, false, &mut data, &mut budget)?;
                    transforms.push(Transform::Color { size_bits, data });
                }
                2 => transforms.push(Transform::SubtractGreen),
                3 => {
                    let table_size = (br.read_bits(8)? + 1) as u16;
                    let bytes = usize::from(table_size) * 4;
                    budget.reserve(bytes)?;
                    let mut map = vec![0_u8; bytes];
                    decode_image_stream(br, table_size, 1, false, &mut map, &mut budget)?;
                    for i in 4..map.len() {
                        map[i] = map[i].wrapping_add(map[i - 4]);
                    }
                    let bits = if table_size <= 2 {
                        3
                    } else if table_size <= 4 {
                        2
                    } else if table_size <= 16 {
                        1
                    } else {
                        0
                    };
                    cur_w = subsample(cur_w, bits);
                    transforms.push(Transform::ColorIndexing {
                        table_size,
                        data: map,
                    });
                }
                _ => return Err(DecodeError::DecodeFailure("vp8l unknown transform")),
            }
        }

        let mut out = vec![0_u8; usize::from(width) * usize::from(height) * 4];
        let transformed_len = usize::from(cur_w) * usize::from(height) * 4;
        decode_image_stream(
            br,
            cur_w,
            height,
            true,
            &mut out[..transformed_len],
            &mut budget,
        )?;

        let mut active_w = cur_w;
        let mut active_len = transformed_len;
        for tf in transforms.iter().rev() {
            match tf {
                Transform::Predictor { size_bits, data } => {
                    apply_predictor_inverse(
                        &mut out[..active_len],
                        active_w,
                        height,
                        *size_bits,
                        data,
                    );
                }
                Transform::Color { size_bits, data } => {
                    apply_color_inverse(&mut out[..active_len], active_w, *size_bits, data);
                }
                Transform::SubtractGreen => apply_subtract_green_inverse(&mut out[..active_len]),
                Transform::ColorIndexing { table_size, data } => {
                    active_w = width;
                    active_len = usize::from(width) * usize::from(height) * 4;
                    apply_color_indexing_inverse(
                        &mut out[..active_len],
                        width,
                        height,
                        *table_size,
                        data,
                    );
                }
            }
        }
        Ok(out)
    }

    fn decode_image_stream(
        br: &mut BitReader<'_>,
        xsize: u16,
        ysize: u16,
        is_primary: bool,
        out: &mut [u8],
        budget: &mut BudgetTracker,
    ) -> Result<(), DecodeError> {
        let color_cache_bits = if br.read_bits(1)? == 1 {
            let bits = br.read_bits(4)? as u8;
            if !(1..=11).contains(&bits) {
                return Err(DecodeError::DecodeFailure("vp8l invalid color cache bits"));
            }
            let cache_bytes = (1_usize << bits) * 4;
            budget.reserve(cache_bytes)?;
            Some(bits)
        } else {
            None
        };
        let mut color_cache = color_cache_bits.map(|bits| vec![[0_u8; 4]; 1_usize << bits]);

        let mut huff_bits = 0_u8;
        let mut huff_xsize = 1_u16;
        let mut entropy_indices = Vec::new();
        let mut num_groups = 1_usize;

        if is_primary && br.read_bits(1)? == 1 {
            huff_bits = (br.read_bits(3)? + 2) as u8;
            huff_xsize = subsample(xsize, huff_bits);
            let huff_ysize = subsample(ysize, huff_bits);
            let ent_bytes = usize::from(huff_xsize) * usize::from(huff_ysize) * 4;
            budget.reserve(ent_bytes)?;
            let mut ent_rgba = vec![0_u8; ent_bytes];
            decode_image_stream(br, huff_xsize, huff_ysize, false, &mut ent_rgba, budget)?;
            let ent_idx_bytes = (ent_bytes / 4)
                .checked_mul(std::mem::size_of::<u16>())
                .ok_or(DecodeError::BudgetOverflow)?;
            budget.reserve(ent_idx_bytes)?;
            entropy_indices.reserve(ent_bytes / 4);
            for px in ent_rgba.as_chunks::<4>().0 {
                let code = (u16::from(px[0]) << 8) | u16::from(px[1]);
                num_groups = num_groups.max(usize::from(code) + 1);
                entropy_indices.push(code);
            }
        }

        let group_bytes = huff_group_worst_bytes(color_cache_bits);
        if num_groups > VP8L_MAX_HUFF_GROUPS_RESERVED {
            return Err(DecodeError::WorkerBudgetExceeded {
                required: num_groups.saturating_mul(group_bytes),
                remaining: budget.limit.saturating_sub(budget.used),
            });
        }
        let huff_bytes = num_groups
            .checked_mul(group_bytes)
            .ok_or(DecodeError::BudgetOverflow)?;
        budget.reserve(huff_bytes)?;

        let mut groups = Vec::with_capacity(num_groups);
        for _ in 0..num_groups {
            let mut g_lens = Vec::with_capacity(5);
            for (j, &base_alpha) in ALPHABET_BASE.iter().enumerate() {
                let cache_extra = if j == 0 {
                    color_cache_bits.map_or(0, |bits| 1_u16 << bits)
                } else {
                    0
                };
                let alphabet = base_alpha + cache_extra;
                g_lens.push(read_huffman_tree(br, alphabet)?);
            }
            groups.push([
                g_lens[0].clone(),
                g_lens[1].clone(),
                g_lens[2].clone(),
                g_lens[3].clone(),
                g_lens[4].clone(),
            ]);
        }

        let mask = if huff_bits == 0 {
            usize::MAX
        } else {
            (1_usize << huff_bits) - 1
        };
        let w = usize::from(xsize);
        let num_pixels = w * usize::from(ysize);
        let mut idx = 0_usize;
        let mut next_block = 0_usize;
        let mut group_idx = 0_usize;

        while idx < num_pixels {
            if idx >= next_block {
                let x = idx % w;
                let y = idx / w;
                next_block = (x | mask).min(w - 1) + y * w + 1;
                group_idx = if huff_bits == 0 {
                    0
                } else {
                    usize::from(
                        entropy_indices
                            [(y >> huff_bits) * usize::from(huff_xsize) + (x >> huff_bits)],
                    )
                };
                if groups[group_idx][..4].iter().all(HuffTree::is_single) {
                    let g = groups[group_idx][0].read_symbol(br)?;
                    if g < 256 {
                        let fill_n = if huff_bits == 0 {
                            num_pixels - idx
                        } else {
                            next_block - idx
                        };
                        let r = groups[group_idx][1].read_symbol(br)? as u8;
                        let b = groups[group_idx][2].read_symbol(br)? as u8;
                        let a = groups[group_idx][3].read_symbol(br)? as u8;
                        let px = [r, g as u8, b, a];
                        for i in 0..fill_n {
                            out[(idx + i) * 4..(idx + i) * 4 + 4].copy_from_slice(&px);
                        }
                        if let (Some(bits), Some(cache)) = (color_cache_bits, color_cache.as_mut())
                        {
                            cache[color_hash(px, bits)] = px;
                        }
                        idx += fill_n;
                        continue;
                    }
                }
            }

            let tree = &groups[group_idx];
            let code = tree[0].read_symbol(br)?;
            if code < 256 {
                let g = code as u8;
                let r = tree[1].read_symbol(br)? as u8;
                let b = tree[2].read_symbol(br)? as u8;
                let a = tree[3].read_symbol(br)? as u8;
                let px = [r, g, b, a];
                out[idx * 4..idx * 4 + 4].copy_from_slice(&px);
                if let (Some(bits), Some(cache)) = (color_cache_bits, color_cache.as_mut()) {
                    cache[color_hash(px, bits)] = px;
                }
                idx += 1;
            } else if code < 280 {
                let len = read_copy_val(br, code - 256)?;
                let dist_sym = tree[4].read_symbol(br)?;
                let dist_code = read_copy_val(br, dist_sym)?;
                let dist = plane_code_to_dist(xsize, dist_code);
                if idx < dist || num_pixels - idx < len {
                    return Err(DecodeError::DecodeFailure("vp8l lz77 out of range"));
                }
                for step in 0..len {
                    let src_idx = (idx + step - dist) * 4;
                    let px = [
                        out[src_idx],
                        out[src_idx + 1],
                        out[src_idx + 2],
                        out[src_idx + 3],
                    ];
                    let dst_idx = (idx + step) * 4;
                    out[dst_idx..dst_idx + 4].copy_from_slice(&px);
                    if let (Some(bits), Some(cache)) = (color_cache_bits, color_cache.as_mut()) {
                        cache[color_hash(px, bits)] = px;
                    }
                }
                idx += len;
            } else {
                let cache = color_cache
                    .as_ref()
                    .ok_or(DecodeError::DecodeFailure("vp8l missing color cache"))?;
                let cache_idx = usize::from(code - 280);
                let px = *cache
                    .get(cache_idx)
                    .ok_or(DecodeError::DecodeFailure("vp8l invalid cache index"))?;
                out[idx * 4..idx * 4 + 4].copy_from_slice(&px);
                idx += 1;
            }
        }
        Ok(())
    }

    fn read_huffman_tree(br: &mut BitReader<'_>, alphabet: u16) -> Result<HuffTree, DecodeError> {
        if br.read_bits(1)? == 1 {
            let num_symbols = br.read_bits(1)? + 1;
            let first_8 = br.read_bits(1)?;
            let sym0 = br.read_bits(1 + 7 * (first_8 as u8))? as u16;
            if sym0 >= alphabet {
                return Err(DecodeError::DecodeFailure("vp8l simple huffman sym0"));
            }
            if num_symbols == 1 {
                Ok(HuffTree::Single(sym0))
            } else {
                let sym1 = br.read_bits(8)? as u16;
                if sym1 >= alphabet {
                    return Err(DecodeError::DecodeFailure("vp8l simple huffman sym1"));
                }
                let mut lens = vec![0_u16; usize::from(alphabet)];
                lens[usize::from(sym0)] = 1;
                lens[usize::from(sym1)] = 1;
                HuffTree::from_code_lengths(&lens)
            }
        } else {
            let num_cl = 4 + br.read_bits(4)? as usize;
            if num_cl > CODE_LENGTH_CODES {
                return Err(DecodeError::DecodeFailure("vp8l code length count"));
            }
            let mut cl_lens = [0_u16; CODE_LENGTH_CODES];
            for &ord in CODE_LENGTH_ORDER.iter().take(num_cl) {
                cl_lens[ord] = br.read_bits(3)? as u16;
            }
            let cl_tree = HuffTree::from_code_lengths(&cl_lens)?;
            let max_sym = if br.read_bits(1)? == 1 {
                let nbits = (2 + 2 * br.read_bits(3)?) as u8;
                let max_m2 = br.read_bits(nbits)? as u16;
                if max_m2 > alphabet - 2 {
                    return Err(DecodeError::DecodeFailure("vp8l max_symbol"));
                }
                2 + max_m2
            } else {
                alphabet
            };
            let mut lens = vec![0_u16; usize::from(alphabet)];
            let mut sym = 0_u16;
            let mut prev = 8_u16;
            let mut rem = max_sym;
            while sym < alphabet && rem > 0 {
                rem -= 1;
                let cl = cl_tree.read_symbol(br)?;
                if cl < 16 {
                    lens[usize::from(sym)] = cl;
                    sym += 1;
                    if cl != 0 {
                        prev = cl;
                    }
                } else {
                    let (extra, base, val) = match cl {
                        16 => (2, 3, prev),
                        17 => (3, 3, 0),
                        18 => (7, 11, 0),
                        _ => return Err(DecodeError::DecodeFailure("vp8l bad repeat code")),
                    };
                    let rep = br.read_bits(extra)? as u16 + base;
                    if sym + rep > alphabet {
                        return Err(DecodeError::DecodeFailure("vp8l repeat overflow"));
                    }
                    for _ in 0..rep {
                        lens[usize::from(sym)] = val;
                        sym += 1;
                    }
                }
            }
            HuffTree::from_code_lengths(&lens)
        }
    }

    fn read_copy_val(br: &mut BitReader<'_>, prefix: u16) -> Result<usize, DecodeError> {
        if prefix < 4 {
            return Ok(usize::from(prefix + 1));
        }
        let extra = ((prefix - 2) >> 1) as u8;
        let offset = (2 + usize::from(prefix & 1)) << extra;
        let bits = br.read_bits(extra)? as usize;
        Ok(offset + bits + 1)
    }

    fn plane_code_to_dist(xsize: u16, plane_code: usize) -> usize {
        if plane_code > 120 {
            plane_code - 120
        } else {
            let (dx, dy) = DISTANCE_MAP[plane_code - 1];
            let dist = i32::from(dx) + i32::from(dy) * i32::from(xsize);
            dist.max(1) as usize
        }
    }

    fn color_hash(px: [u8; 4], bits: u8) -> usize {
        let argb = (u32::from(px[3]) << 24)
            | (u32::from(px[0]) << 16)
            | (u32::from(px[1]) << 8)
            | u32::from(px[2]);
        (0x1e35_a7bd_u32.wrapping_mul(argb) >> (32 - bits)) as usize
    }

    const fn subsample(size: u16, bits: u8) -> u16 {
        (((size as u32) + (1_u32 << bits) - 1) >> bits) as u16
    }

    fn apply_subtract_green_inverse(data: &mut [u8]) {
        for px in data.as_chunks_mut::<4>().0 {
            px[0] = px[0].wrapping_add(px[1]);
            px[2] = px[2].wrapping_add(px[1]);
        }
    }

    fn apply_color_inverse(data: &mut [u8], width: u16, size_bits: u8, tf_data: &[u8]) {
        let bw = usize::from(subsample(width, size_bits));
        let w = usize::from(width);
        for (y, row) in data.chunks_exact_mut(w * 4).enumerate() {
            let tf_row = &tf_data[(y >> size_bits) * bw * 4..];
            for (block, tf) in row
                .chunks_mut(4 << size_bits)
                .zip(tf_row.as_chunks::<4>().0)
            {
                let r2b = tf[0] as i8;
                let g2b = tf[1] as i8;
                let g2r = tf[2] as i8;
                for px in block.as_chunks_mut::<4>().0 {
                    let g = px[1] as i8;
                    let r = px[0].wrapping_add(((i32::from(g2r) * i32::from(g)) >> 5) as u8);
                    let b = px[2]
                        .wrapping_add(((i32::from(g2b) * i32::from(g)) >> 5) as u8)
                        .wrapping_add(((i32::from(r2b) * i32::from(r as i8)) >> 5) as u8);
                    px[0] = r;
                    px[2] = b;
                }
            }
        }
    }

    fn apply_predictor_inverse(
        data: &mut [u8],
        width: u16,
        height: u16,
        size_bits: u8,
        pred_data: &[u8],
    ) {
        let bw = usize::from(subsample(width, size_bits));
        let w = usize::from(width);
        let h = usize::from(height);
        data[3] = data[3].wrapping_add(255);
        for i in 4..w * 4 {
            data[i] = data[i].wrapping_add(data[i - 4]);
        }
        for y in 1..h {
            for c in 0..4 {
                let idx = y * w * 4 + c;
                data[idx] = data[idx].wrapping_add(data[idx - w * 4]);
            }
            for x in 1..w {
                let mode = pred_data[((y >> size_bits) * bw + (x >> size_bits)) * 4 + 1];
                let idx = (y * w + x) * 4;
                let left = [data[idx - 4], data[idx - 3], data[idx - 2], data[idx - 1]];
                let top_off = idx - w * 4;
                let top = [
                    data[top_off],
                    data[top_off + 1],
                    data[top_off + 2],
                    data[top_off + 3],
                ];
                let tl = [
                    data[top_off - 4],
                    data[top_off - 3],
                    data[top_off - 2],
                    data[top_off - 1],
                ];
                let tr = [
                    data[top_off + 4],
                    data[top_off + 5],
                    data[top_off + 6],
                    data[top_off + 7],
                ];
                let pred = predict_pixel(mode, left, top, tl, tr);
                for c in 0..4 {
                    data[idx + c] = data[idx + c].wrapping_add(pred[c]);
                }
            }
        }
    }

    fn predict_pixel(mode: u8, l: [u8; 4], t: [u8; 4], tl: [u8; 4], tr: [u8; 4]) -> [u8; 4] {
        let avg = |a: u8, b: u8| ((u16::from(a) + u16::from(b)) / 2) as u8;
        match mode {
            0 => [0, 0, 0, 255],
            1 => l,
            2 => t,
            3 => tr,
            4 => tl,
            5 => [
                avg(avg(l[0], tr[0]), t[0]),
                avg(avg(l[1], tr[1]), t[1]),
                avg(avg(l[2], tr[2]), t[2]),
                avg(avg(l[3], tr[3]), t[3]),
            ],
            6 => [
                avg(l[0], tl[0]),
                avg(l[1], tl[1]),
                avg(l[2], tl[2]),
                avg(l[3], tl[3]),
            ],
            7 => [
                avg(l[0], t[0]),
                avg(l[1], t[1]),
                avg(l[2], t[2]),
                avg(l[3], t[3]),
            ],
            8 => [
                avg(tl[0], t[0]),
                avg(tl[1], t[1]),
                avg(tl[2], t[2]),
                avg(tl[3], t[3]),
            ],
            9 => [
                avg(t[0], tr[0]),
                avg(t[1], tr[1]),
                avg(t[2], tr[2]),
                avg(t[3], tr[3]),
            ],
            10 => [
                avg(avg(l[0], tl[0]), avg(t[0], tr[0])),
                avg(avg(l[1], tl[1]), avg(t[1], tr[1])),
                avg(avg(l[2], tl[2]), avg(t[2], tr[2])),
                avg(avg(l[3], tl[3]), avg(t[3], tr[3])),
            ],
            11 => {
                let mut pl = 0_i32;
                let mut pt = 0_i32;
                for i in 0..4 {
                    let p = i32::from(l[i]) + i32::from(t[i]) - i32::from(tl[i]);
                    pl += (p - i32::from(l[i])).abs();
                    pt += (p - i32::from(t[i])).abs();
                }
                if pl < pt { l } else { t }
            }
            12 => [
                (i16::from(l[0]) + i16::from(t[0]) - i16::from(tl[0])).clamp(0, 255) as u8,
                (i16::from(l[1]) + i16::from(t[1]) - i16::from(tl[1])).clamp(0, 255) as u8,
                (i16::from(l[2]) + i16::from(t[2]) - i16::from(tl[2])).clamp(0, 255) as u8,
                (i16::from(l[3]) + i16::from(t[3]) - i16::from(tl[3])).clamp(0, 255) as u8,
            ],
            13 => {
                let clamp_half = |a: i16, b: i16| (a + (a - b) / 2).clamp(0, 255) as u8;
                [
                    clamp_half((i16::from(l[0]) + i16::from(t[0])) / 2, i16::from(tl[0])),
                    clamp_half((i16::from(l[1]) + i16::from(t[1])) / 2, i16::from(tl[1])),
                    clamp_half((i16::from(l[2]) + i16::from(t[2])) / 2, i16::from(tl[2])),
                    clamp_half((i16::from(l[3]) + i16::from(t[3])) / 2, i16::from(tl[3])),
                ]
            }
            _ => [0; 4],
        }
    }

    fn apply_color_indexing_inverse(
        data: &mut [u8],
        width: u16,
        height: u16,
        table_size: u16,
        table_data: &[u8],
    ) {
        let lookup = |k: usize| -> [u8; 4] {
            if k < usize::from(table_size) {
                [
                    table_data[k * 4],
                    table_data[k * 4 + 1],
                    table_data[k * 4 + 2],
                    table_data[k * 4 + 3],
                ]
            } else {
                [0; 4]
            }
        };
        if table_size > 16 {
            for px in data.as_chunks_mut::<4>().0 {
                let idx = usize::from(px[1]);
                *px = lookup(idx);
            }
            return;
        }
        let bits = if table_size <= 2 {
            3_u8
        } else if table_size <= 4 {
            2_u8
        } else {
            1_u8
        };
        let per_byte = 1_usize << bits;
        let bpe = 8 / per_byte;
        let mask = (1_u8 << bpe) - 1;
        let packed_w = usize::from(subsample(width, bits));
        let w = usize::from(width);
        let mut packed_row = vec![0_u8; packed_w];

        for y in (0..usize::from(height)).rev() {
            let row_start = y * packed_w * 4;
            for (dst, chunk) in packed_row
                .iter_mut()
                .zip(data[row_start..row_start + packed_w * 4].as_chunks::<4>().0)
            {
                *dst = chunk[1];
            }
            let out_row = &mut data[y * w * 4..(y + 1) * w * 4];
            for (x, out_px) in out_row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                let byte = packed_row[x / per_byte];
                let idx = (byte >> ((x % per_byte) * bpe)) & mask;
                out_px.copy_from_slice(&lookup(usize::from(idx)));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::book_reading::{BookImageId, BookImageUseId, BookReadContext};
    use crate::{BookVersion, BookWorkspace};
    use nt_application::volume_import::{GenerationId, SeriesId, VolumeId};
    use std::path::PathBuf;

    fn sample_context() -> BookReadContext {
        BookReadContext {
            workspace: BookWorkspace {
                path: PathBuf::from("D:/tmp/test-ws"),
                series: SeriesId::parse("11111111111111111111111111111111").unwrap(),
                generation: GenerationId::parse("g0").unwrap(),
            },
            volume: VolumeId::parse("00000000000000000000000000000001").unwrap(),
            version: BookVersion {
                epub_sha256: [7_u8; 32],
                parser_version: "p02-t19".to_owned(),
                mapping_version: [3_u8; 32],
            },
        }
    }

    fn make_source(media_type: &str, bytes: Vec<u8>) -> CoverSource {
        CoverSource::new(
            sample_context(),
            BookImageId(99),
            Some(BookImageUseId(5)),
            "cover".to_owned(),
            media_type.to_owned(),
            bytes,
        )
        .expect("source fits 64 MiB limit")
    }

    struct CountingBackend {
        calls: usize,
        force_error: Option<DecodeError>,
        inner: RealDecoderBackend,
    }

    impl CountingBackend {
        fn new() -> Self {
            Self {
                calls: 0,
                force_error: None,
                inner: RealDecoderBackend,
            }
        }
    }

    impl DecoderBackend for CountingBackend {
        fn execute(
            &mut self,
            bytes: &[u8],
            plan: &PreflightPlan,
            max_output: CoverDimensions,
            bound: &DecoderBound,
        ) -> Result<DecodedCover, DecodeError> {
            self.calls += 1;
            if let Some(err) = self.force_error.take() {
                return Err(err);
            }
            self.inner.execute(bytes, plan, max_output, bound)
        }
    }

    fn crc32(bytes: &[u8]) -> u32 {
        let mut crc = u32::MAX;
        for &b in bytes {
            crc ^= u32::from(b);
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
        let (mut a, mut b) = (1_u32, 0_u32);
        for &byte in bytes {
            a = (a + u32::from(byte)) % 65_521;
            b = (b + a) % 65_521;
        }
        (b << 16) | a
    }

    fn push_png_chunk(png: &mut Vec<u8>, kind: [u8; 4], data: &[u8]) {
        png.extend_from_slice(&(data.len() as u32).to_be_bytes());
        png.extend_from_slice(&kind);
        png.extend_from_slice(data);
        let mut body = Vec::with_capacity(4 + data.len());
        body.extend_from_slice(&kind);
        body.extend_from_slice(data);
        png.extend_from_slice(&crc32(&body).to_be_bytes());
    }

    fn build_stored_png(width: u32, height: u32, pixels: &[[u8; 4]]) -> Vec<u8> {
        let mut scanlines = Vec::with_capacity((height as usize) * (1 + width as usize * 4));
        for y in 0..height as usize {
            scanlines.push(0);
            for x in 0..width as usize {
                scanlines.extend_from_slice(&pixels[y * width as usize + x]);
            }
        }
        let mut zlib = vec![0x78, 0x01, 0x01];
        let len = scanlines.len() as u16;
        zlib.extend_from_slice(&len.to_le_bytes());
        zlib.extend_from_slice(&(!len).to_le_bytes());
        zlib.extend_from_slice(&scanlines);
        zlib.extend_from_slice(&adler32(&scanlines).to_be_bytes());

        let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
        let mut ihdr = Vec::with_capacity(13);
        ihdr.extend_from_slice(&width.to_be_bytes());
        ihdr.extend_from_slice(&height.to_be_bytes());
        ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
        push_png_chunk(&mut png, *b"IHDR", &ihdr);
        push_png_chunk(&mut png, *b"IDAT", &zlib);
        push_png_chunk(&mut png, *b"IEND", &[]);
        png
    }

    fn build_interlaced_1x1_png(rgba: [u8; 4]) -> Vec<u8> {
        let scanline = [0_u8, rgba[0], rgba[1], rgba[2], rgba[3]];
        let mut zlib = vec![0x78, 0x01, 0x01];
        let len = scanline.len() as u16;
        zlib.extend_from_slice(&len.to_le_bytes());
        zlib.extend_from_slice(&(!len).to_le_bytes());
        zlib.extend_from_slice(&scanline);
        zlib.extend_from_slice(&adler32(&scanline).to_be_bytes());

        let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
        let mut ihdr = Vec::with_capacity(13);
        ihdr.extend_from_slice(&1_u32.to_be_bytes());
        ihdr.extend_from_slice(&1_u32.to_be_bytes());
        ihdr.extend_from_slice(&[8, 6, 0, 0, 1]);
        push_png_chunk(&mut png, *b"IHDR", &ihdr);
        push_png_chunk(&mut png, *b"IDAT", &zlib);
        push_png_chunk(&mut png, *b"IEND", &[]);
        png
    }

    fn build_interlaced_1x1_gray_png(gray: u8) -> Vec<u8> {
        let scanline = [0_u8, gray];
        let mut zlib = vec![0x78, 0x01, 0x01];
        let len = scanline.len() as u16;
        zlib.extend_from_slice(&len.to_le_bytes());
        zlib.extend_from_slice(&(!len).to_le_bytes());
        zlib.extend_from_slice(&scanline);
        zlib.extend_from_slice(&adler32(&scanline).to_be_bytes());

        let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
        let mut ihdr = Vec::with_capacity(13);
        ihdr.extend_from_slice(&1_u32.to_be_bytes());
        ihdr.extend_from_slice(&1_u32.to_be_bytes());
        ihdr.extend_from_slice(&[8, 0, 0, 0, 1]);
        push_png_chunk(&mut png, *b"IHDR", &ihdr);
        push_png_chunk(&mut png, *b"IDAT", &zlib);
        push_png_chunk(&mut png, *b"IEND", &[]);
        png
    }

    struct LsbBitWriter {
        bytes: Vec<u8>,
        buf: u64,
        bits: u8,
    }

    impl LsbBitWriter {
        fn new() -> Self {
            Self {
                bytes: Vec::new(),
                buf: 0,
                bits: 0,
            }
        }

        fn push_bits(&mut self, val: u32, count: u8) {
            self.buf |= u64::from(val & ((1_u32 << count) - 1)) << self.bits;
            self.bits += count;
            while self.bits >= 8 {
                self.bytes.push((self.buf & 0xff) as u8);
                self.buf >>= 8;
                self.bits -= 8;
            }
        }

        fn finish(mut self) -> Vec<u8> {
            if self.bits > 0 {
                self.bytes.push((self.buf & 0xff) as u8);
            }
            self.bytes
        }
    }

    fn build_solid_vp8l_chunk(
        width: u16,
        height: u16,
        rgba: [u8; 4],
        with_header: bool,
    ) -> Vec<u8> {
        let mut bw = LsbBitWriter::new();
        if with_header {
            bw.push_bits(0x2f, 8);
            bw.push_bits(u32::from(width - 1), 14);
            bw.push_bits(u32::from(height - 1), 14);
            bw.push_bits(1, 1);
            bw.push_bits(0, 3);
        }
        bw.push_bits(0, 1); // no transforms
        bw.push_bits(0, 1); // no color cache
        bw.push_bits(0, 1); // no meta huffman (both standalone VP8L and implicit ALPH)
        // G, R, B, A simple single-symbol trees + Dist single-symbol tree
        let channels = [rgba[1], rgba[0], rgba[2], rgba[3], 0];
        for (idx, val) in channels.iter().enumerate() {
            let _ = idx;
            bw.push_bits(1, 1); // simple code
            bw.push_bits(0, 1); // num_symbols - 1 = 0 -> 1 symbol
            bw.push_bits(1, 1); // 8-bit symbol
            bw.push_bits(u32::from(*val), 8);
        }
        bw.finish()
    }

    fn wrap_riff_chunk(tag: &[u8; 4], payload: &[u8]) -> Vec<u8> {
        let mut chunk = Vec::with_capacity(8 + payload.len() + (payload.len() & 1));
        chunk.extend_from_slice(tag);
        chunk.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        chunk.extend_from_slice(payload);
        if payload.len() & 1 == 1 {
            chunk.push(0);
        }
        chunk
    }

    fn wrap_webp_riff(chunks: Vec<u8>) -> Vec<u8> {
        let mut out = Vec::with_capacity(12 + chunks.len());
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&((4 + chunks.len()) as u32).to_le_bytes());
        out.extend_from_slice(b"WEBP");
        out.extend_from_slice(&chunks);
        out
    }

    fn two_frame_gif_bytes() -> Vec<u8> {
        vec![
            b'G', b'I', b'F', b'8', b'9', b'a', 1, 0, 1, 0, 0x80, 0, 0, 255, 0, 0, 0, 0, 255, 0x21,
            0xf9, 4, 0, 1, 0, 0, 0, 0x2c, 0, 0, 0, 0, 1, 0, 1, 0, 0, 2, 2, 0x44, 1, 0, 0x21, 0xf9,
            4, 0, 1, 0, 0, 0, 0x2c, 0, 0, 0, 0, 1, 0, 1, 0, 0, 2, 2, 0x4c, 1, 0, 0x3b,
        ]
    }

    // Minimal valid 2x2 JPEG generated from standard Huffman tables.
    fn minimal_2x2_jpeg() -> Vec<u8> {
        vec![
            0xff, 0xd8, 0xff, 0xe0, 0x00, 0x10, 0x4a, 0x46, 0x49, 0x46, 0x00, 0x01, 0x01, 0x01,
            0x00, 0x48, 0x00, 0x48, 0x00, 0x00, 0xff, 0xdb, 0x00, 0x43, 0x00, 0x03, 0x02, 0x02,
            0x03, 0x02, 0x02, 0x03, 0x03, 0x03, 0x03, 0x04, 0x03, 0x03, 0x04, 0x05, 0x08, 0x05,
            0x05, 0x04, 0x04, 0x05, 0x0a, 0x07, 0x07, 0x06, 0x08, 0x0c, 0x0a, 0x0c, 0x0c, 0x0b,
            0x0a, 0x0b, 0x0b, 0x0d, 0x0e, 0x12, 0x10, 0x0d, 0x0e, 0x11, 0x0e, 0x0b, 0x0b, 0x10,
            0x16, 0x10, 0x11, 0x13, 0x14, 0x15, 0x15, 0x15, 0x0c, 0x0f, 0x17, 0x18, 0x16, 0x14,
            0x18, 0x12, 0x14, 0x15, 0x14, 0xff, 0xc0, 0x00, 0x0b, 0x08, 0x00, 0x02, 0x00, 0x02,
            0x01, 0x01, 0x11, 0x00, 0xff, 0xc4, 0x00, 0x14, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x09, 0xff, 0xc4,
            0x00, 0x14, 0x10, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xff, 0xda, 0x00, 0x08, 0x01, 0x01, 0x00, 0x00,
            0x3f, 0x00, 0x52, 0xbf, 0xff, 0xd9,
        ]
    }

    // Minimal valid 2x2 lossy VP8 keyframe (all-zero bool-coded partitions -> EOB DC/AC blocks).
    fn minimal_2x2_vp8_payload() -> Vec<u8> {
        let first_partition_size: u32 = 160;
        let tag = (first_partition_size << 5).to_le_bytes();
        let mut out = vec![
            tag[0], tag[1], tag[2], 0x9d, 0x01, 0x2a, 0x02, 0x00, 0x02, 0x00,
        ];
        out.resize(10 + first_partition_size as usize + 64, 0);
        out
    }

    #[test]
    fn vp8_worker_rejects_oversized_partition_before_codec_and_recovers() {
        const WORKER_CAP: usize = 67_108_864;
        const CHUNK_LEN: usize = 36 * 1024 * 1024;
        let mut source_bytes = wrap_webp_riff(wrap_riff_chunk(b"VP8 ", &minimal_2x2_vp8_payload()));
        source_bytes.resize(20 + CHUNK_LEN, 0);
        source_bytes[4..8].copy_from_slice(&((CHUNK_LEN + 12) as u32).to_le_bytes());
        source_bytes[16..20].copy_from_slice(&(CHUNK_LEN as u32).to_le_bytes());
        let source = make_source("image/webp", source_bytes);
        let known_live_partition_bytes = 2 * (CHUNK_LEN - 10 - 160);
        assert!(known_live_partition_bytes > WORKER_CAP);
        let dimensions = CoverDimensions::new(2, 2);
        let mut ledger = MemoryLedger::new();
        ledger.set_source_capacity(source.bytes().len()).unwrap();
        let mut backend = CountingBackend::new();
        let result =
            decode_cover_source_with_backend(&source, dimensions, &mut ledger, None, &mut backend);
        assert!(
            matches!(result, Err(DecodeError::WorkerBudgetExceeded { required, remaining })
            if required >= known_live_partition_bytes && remaining == WORKER_CAP)
        );
        assert_eq!(backend.calls, 0);
        assert_eq!(ledger.worker_reserved, 0);
        drop(source);

        let normal = make_source(
            "image/webp",
            wrap_webp_riff(wrap_riff_chunk(b"VP8 ", &minimal_2x2_vp8_payload())),
        );
        ledger.set_source_capacity(normal.bytes().len()).unwrap();
        assert!(decode_cover_source(&normal, dimensions, &mut ledger).is_ok());
    }

    #[test]
    fn vp8_partition_admission_accounts_for_malformed_sizes_and_exact_remaining_budget() {
        let dimensions = CoverDimensions::new(2, 2);
        let mut payload = minimal_2x2_vp8_payload();
        payload[11] = 1; // Select multiple coefficient partitions.
        payload[170..173].fill(0xff); // First declared coefficient partition is 0xff_ffff bytes.
        assert!(matches!(
            Vp8Decoder::decode_frame(Vp8Input(&payload)),
            Err(image_webp::DecodingError::IoError(error))
                if error.kind() == io::ErrorKind::UnexpectedEof
        ));
        let source = make_source(
            "image/webp",
            wrap_webp_riff(wrap_riff_chunk(b"VP8 ", &payload)),
        );
        const REQUIRED: usize = (1 << 24) + 234 + 48 + 702 + 32;
        let mut ledger = MemoryLedger::new();
        let mut backend = CountingBackend::new();
        ledger
            .reserve_worker(WORKER_CAPACITY_LIMIT - REQUIRED + 1)
            .unwrap();
        assert!(matches!(
            decode_cover_source_with_backend(&source, dimensions, &mut ledger, None, &mut backend),
            Err(DecodeError::WorkerBudgetExceeded { required: REQUIRED, remaining })
                if remaining == REQUIRED - 1
        ));
        assert_eq!(backend.calls, 0);
        ledger.release_worker(1).unwrap();
        assert!(matches!(
            decode_cover_source_with_backend(&source, dimensions, &mut ledger, None, &mut backend),
            Err(DecodeError::DecodeFailure("webp vp8 decode failed"))
        ));
        assert_eq!(backend.calls, 1);
        assert_eq!(ledger.worker_reserved, WORKER_CAPACITY_LIMIT - REQUIRED);

        payload[..3].fill(0xfe); // Keyframe claims a first partition beyond its payload.
        let truncated = make_source(
            "image/webp",
            wrap_webp_riff(wrap_riff_chunk(b"VP8 ", &payload)),
        );
        assert!(matches!(
            decode_cover_source_with_backend(
                &truncated,
                dimensions,
                &mut ledger,
                None,
                &mut backend
            ),
            Err(DecodeError::MalformedHeader)
        ));
        assert_eq!(backend.calls, 1);
    }

    #[test]
    fn vp8_final_partition_reader_allocates_once_and_bound_checks_overflow() {
        let mut input = Vp8Input(b"headerfinal");
        input.read_exact(&mut [0; 6]).unwrap();
        let mut out = Vec::new();
        assert_eq!(input.read_to_end(&mut out).unwrap(), 5);
        assert_eq!(out, b"final");
        assert_eq!(out.capacity(), out.len());
        assert_eq!(input.read(&mut [0]).unwrap(), 0);
        assert!(input.read_to_end(&mut out).is_err());
        assert_eq!(vp8_partition_storage_bound(usize::MAX), None);
        assert_eq!(
            vp8_partition_storage_bound(36 << 20),
            Some(3 * (36 << 20) + 48)
        );
    }

    #[test]
    fn t503_decodes_png_gif_jpeg_webp_and_static_svg_preserving_source_identity() {
        let max_out = CoverDimensions::new(64, 64);

        // 1. PNG (mismatched declared media type + 4x4 streaming downsample to 2x2)
        let png_bytes = build_stored_png(
            2,
            2,
            &[
                [255, 0, 0, 255],
                [0, 255, 0, 255],
                [0, 0, 255, 255],
                [255, 255, 0, 255],
            ],
        );
        let src_png = make_source("image/jpeg", png_bytes);
        let mut ledger = MemoryLedger::new();
        let out = decode_cover_source(&src_png, max_out, &mut ledger).expect("png decode");
        assert_eq!(out.bound.format, DetectedFormat::Png);
        assert!(out.media_type_diagnostic.mismatched);
        assert_eq!(out.media_type_diagnostic.detected, "image/png");
        assert_eq!(src_png.image(), BookImageId(99));
        assert_eq!(src_png.context(), &sample_context());
        assert_eq!(out.decoded.source_dimensions, CoverDimensions::new(2, 2));
        assert_eq!(out.decoded.output_dimensions, CoverDimensions::new(2, 2));
        assert!(out.decoded.validate().is_ok());

        let r = [255, 0, 0, 255];
        let g = [0, 255, 0, 255];
        let b = [0, 0, 255, 255];
        let y = [255, 255, 0, 255];
        let png_4x4 = build_stored_png(4, 4, &[r, r, g, g, r, r, g, g, b, b, y, y, b, b, y, y]);
        let mut ds_ledger = MemoryLedger::new();
        let out_ds = decode_cover_source(
            &make_source("image/png", png_4x4),
            CoverDimensions::new(2, 2),
            &mut ds_ledger,
        )
        .expect("4x4 png downsample");
        assert_eq!(out_ds.decoded.source_dimensions, CoverDimensions::new(4, 4));
        assert_eq!(out_ds.decoded.output_dimensions, CoverDimensions::new(2, 2));
        assert_eq!(out_ds.decoded.rgba.capacity(), 16);
        assert_eq!(&out_ds.decoded.rgba[0..4], &r);
        assert_eq!(&out_ds.decoded.rgba[4..8], &g);
        assert_eq!(&out_ds.decoded.rgba[8..12], &b);
        assert_eq!(&out_ds.decoded.rgba[12..16], &y);

        // 2. Interlaced PNG (RGBA direct move + Grayscale row-stream expansion without full_rgba clone)
        let interlaced_png = build_interlaced_1x1_png([12, 34, 56, 255]);
        let src_int = make_source("image/png", interlaced_png);
        let mut ledger = MemoryLedger::new();
        let out_int = decode_cover_source(&src_int, max_out, &mut ledger).expect("interlaced png");
        assert_eq!(out_int.decoded.rgba, vec![12, 34, 56, 255]);
        assert!(out_int.decoded.validate().is_ok());

        let interlaced_gray = build_interlaced_1x1_gray_png(77);
        let src_int_g = make_source("image/png", interlaced_gray);
        let mut ledger = MemoryLedger::new();
        let out_int_g =
            decode_cover_source(&src_int_g, max_out, &mut ledger).expect("interlaced gray png");
        assert_eq!(out_int_g.decoded.rgba, vec![77, 77, 77, 255]);
        assert!(out_int_g.decoded.validate().is_ok());

        // 3. Multi-frame GIF picks frame 1 only (red)
        let src_gif = make_source("image/gif", two_frame_gif_bytes());
        let mut ledger = MemoryLedger::new();
        let out_gif = decode_cover_source(&src_gif, max_out, &mut ledger).expect("gif frame 1");
        assert_eq!(out_gif.bound.format, DetectedFormat::Gif);
        assert_eq!(out_gif.decoded.rgba, vec![255, 0, 0, 255]);

        // 4. JPEG
        let src_jpg = make_source("image/jpeg", minimal_2x2_jpeg());
        let mut ledger = MemoryLedger::new();
        let out_jpg = decode_cover_source(&src_jpg, max_out, &mut ledger).expect("jpeg");
        assert_eq!(out_jpg.bound.format, DetectedFormat::Jpeg);
        assert_eq!(
            out_jpg.decoded.source_dimensions,
            CoverDimensions::new(2, 2)
        );

        // 5. WebP VP8 + VP8L + VP8+ALPH(comp 0 & 1) + ANIM(VP8L frame 1)
        let vp8_riff = wrap_webp_riff(wrap_riff_chunk(b"VP8 ", &minimal_2x2_vp8_payload()));
        let mut ledger = MemoryLedger::new();
        let out_vp8 =
            decode_cover_source(&make_source("image/webp", vp8_riff), max_out, &mut ledger)
                .expect("webp vp8");
        assert_eq!(out_vp8.bound.format, DetectedFormat::WebpVp8);

        let vp8l_payload = build_solid_vp8l_chunk(2, 2, [10, 20, 30, 200], true);
        let vp8l_riff = wrap_webp_riff(wrap_riff_chunk(b"VP8L", &vp8l_payload));
        let mut ledger = MemoryLedger::new();
        let out_vp8l =
            decode_cover_source(&make_source("image/webp", vp8l_riff), max_out, &mut ledger)
                .expect("webp vp8l");
        assert_eq!(out_vp8l.bound.format, DetectedFormat::WebpVp8l);
        assert_eq!(&out_vp8l.decoded.rgba[..4], &[10, 20, 30, 200]);

        // VP8 + ALPH compression 0 & compression 1
        let mut vp8x_data = vec![0x10, 0, 0, 0, 1, 0, 0, 1, 0, 0];
        let alph0 = vec![0x00_u8, 40, 80, 120, 160];
        let mut c0 = wrap_riff_chunk(b"VP8X", &vp8x_data);
        c0.extend_from_slice(&wrap_riff_chunk(b"ALPH", &alph0));
        c0.extend_from_slice(&wrap_riff_chunk(b"VP8 ", &minimal_2x2_vp8_payload()));
        let mut ledger = MemoryLedger::new();
        let out_a0 = decode_cover_source(
            &make_source("image/webp", wrap_webp_riff(c0)),
            max_out,
            &mut ledger,
        )
        .expect("vp8+alph comp 0");
        assert_eq!(out_a0.bound.format, DetectedFormat::WebpVp8Alpha);
        assert_eq!(
            [
                out_a0.decoded.rgba[3],
                out_a0.decoded.rgba[7],
                out_a0.decoded.rgba[11],
                out_a0.decoded.rgba[15]
            ],
            [40, 80, 120, 160]
        );

        let mut alph1 = vec![0x01_u8];
        alph1.extend_from_slice(&build_solid_vp8l_chunk(2, 2, [0, 77, 0, 255], false));
        vp8x_data[0] = 0x10;
        let mut c1 = wrap_riff_chunk(b"VP8X", &vp8x_data);
        c1.extend_from_slice(&wrap_riff_chunk(b"ALPH", &alph1));
        c1.extend_from_slice(&wrap_riff_chunk(b"VP8 ", &minimal_2x2_vp8_payload()));
        let mut ledger = MemoryLedger::new();
        let out_a1 = decode_cover_source(
            &make_source("image/webp", wrap_webp_riff(c1)),
            max_out,
            &mut ledger,
        )
        .expect("vp8+alph comp 1");
        assert_eq!(out_a1.bound.format, DetectedFormat::WebpVp8Alpha);
        assert_eq!(out_a1.decoded.rgba[3], 77);

        // ANIM first frame VP8L (blue frame 1, ignored frame 2)
        let mut anmf1 = vec![0_u8; 16];
        anmf1[6] = 1; // width-1 = 1 -> 2
        anmf1[9] = 1; // height-1 = 1 -> 2
        anmf1.extend_from_slice(&wrap_riff_chunk(
            b"VP8L",
            &build_solid_vp8l_chunk(2, 2, [9, 8, 7, 255], true),
        ));
        let mut anim_chunks = wrap_riff_chunk(b"VP8X", &[0x02, 0, 0, 0, 1, 0, 0, 1, 0, 0]);
        anim_chunks.extend_from_slice(&wrap_riff_chunk(b"ANIM", &[0; 6]));
        anim_chunks.extend_from_slice(&wrap_riff_chunk(b"ANMF", &anmf1));
        let mut ledger = MemoryLedger::new();
        let out_anim = decode_cover_source(
            &make_source("image/webp", wrap_webp_riff(anim_chunks)),
            max_out,
            &mut ledger,
        )
        .expect("webp anim frame 1");
        assert_eq!(out_anim.bound.format, DetectedFormat::WebpAnimVp8l);
        assert_eq!(&out_anim.decoded.rgba[..4], &[9, 8, 7, 255]);

        // 6. Safe static vector SVG
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="4" height="4" viewBox="0 0 4 4"><rect x="0" y="0" width="4" height="4" fill="#ff0000"/></svg>"##;
        let mut ledger = MemoryLedger::new();
        let out_svg = decode_cover_source(
            &make_source("image/svg+xml", svg.as_bytes().to_vec()),
            max_out,
            &mut ledger,
        )
        .expect("safe svg");
        assert_eq!(out_svg.bound.format, DetectedFormat::Svg);
        assert_eq!(&out_svg.decoded.rgba[..4], &[255, 0, 0, 255]);
    }

    #[test]
    fn t503_t504_rejects_unsafe_svg_and_malformed_inputs_with_zero_backend_calls() {
        let max_out = CoverDimensions::new(64, 64);

        let unsafe_svgs = [
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="4" height="4"><script>alert(1)</script></svg>"##,
            r##"<!DOCTYPE svg PUBLIC "-//W3C//DTD SVG 1.1//EN" "http://invalid"><svg xmlns="http://www.w3.org/2000/svg" width="4" height="4"/>"##,
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="4" height="4"><text x="0" y="2">hi</text></svg>"##,
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="4" height="4"><image href="https://example.invalid/a.png" width="4" height="4"/></svg>"##,
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="4" height="4" onclick="x()"><rect width="4" height="4"/></svg>"##,
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="4" height="4"><g style="opacity:0.5"><rect width="4" height="4"/></g></svg>"##,
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="4" height="4"><style>.iso { isolation: isolate; }</style><g class="iso"><rect width="4" height="4"/></g></svg>"##,
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="4" height="4"><defs><pattern id="p" width="2" height="2" patternUnits="userSpaceOnUse"><rect width="2" height="2"/></pattern></defs><rect width="4" height="4" fill="url(#p)"/></svg>"##,
        ];

        for bad_svg in unsafe_svgs {
            let mut backend = CountingBackend::new();
            let mut ledger = MemoryLedger::new();
            let err = decode_cover_source_with_backend(
                &make_source("image/svg+xml", bad_svg.as_bytes().to_vec()),
                max_out,
                &mut ledger,
                None,
                &mut backend,
            )
            .expect_err("unsafe svg must be rejected");
            assert_eq!(err.unavailable_reason(), CoverUnavailableReason::UnsafeSvg);
            assert_eq!(ledger.worker_reserved, 0);
            if !bad_svg.contains("opacity:0.5") && !bad_svg.contains("<style>") {
                assert_eq!(
                    backend.calls, 0,
                    "pre-scan rejection must make 0 backend calls"
                );
            }
        }

        // SVG size > 1 MiB rejected before parsing
        let oversized_svg = format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="4" height="4">{}</svg>"##,
            " ".repeat(SVG_SOURCE_LIMIT + 1)
        );
        let mut backend = CountingBackend::new();
        let mut ledger = MemoryLedger::new();
        let err = decode_cover_source_with_backend(
            &make_source("image/svg+xml", oversized_svg.into_bytes()),
            max_out,
            &mut ledger,
            None,
            &mut backend,
        )
        .expect_err("svg > 1 MiB rejected");
        assert_eq!(err, DecodeError::SourceLimit);
        assert_eq!(backend.calls, 0);

        // Unknown signature & malformed/over-cap dimensions (8193x1, 4096x1025) rejected with 0 calls
        let build_ihdr_only_png = |w: u32, h: u32| {
            let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
            let mut ihdr = Vec::new();
            ihdr.extend_from_slice(&w.to_be_bytes());
            ihdr.extend_from_slice(&h.to_be_bytes());
            ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
            push_png_chunk(&mut png, *b"IHDR", &ihdr);
            push_png_chunk(&mut png, *b"IEND", &[]);
            png
        };
        for bad_bytes in [
            b"not-an-image".to_vec(),
            b"\x89PNG\r\n\x1a\n\x00\x00truncated".to_vec(),
            build_ihdr_only_png(8_193, 1),
            build_ihdr_only_png(4_096, 1_025),
        ] {
            let mut backend = CountingBackend::new();
            let mut ledger = MemoryLedger::new();
            assert!(
                decode_cover_source_with_backend(
                    &make_source("image/png", bad_bytes),
                    max_out,
                    &mut ledger,
                    None,
                    &mut backend,
                )
                .is_err()
            );
            assert_eq!(backend.calls, 0);
        }
    }

    #[test]
    fn t504_enforces_seven_field_bounds_budget_boundaries_and_error_release() {
        let max_out = CoverDimensions::new(64, 64);
        let png = build_stored_png(
            2,
            2,
            &[
                [1, 2, 3, 255],
                [4, 5, 6, 255],
                [7, 8, 9, 255],
                [10, 11, 12, 255],
            ],
        );
        let src = make_source("image/png", png);

        let baseline_plan = preflight_png(src.bytes()).expect("png preflight");
        let bound = build_decoder_bound(&baseline_plan, max_out).expect("png bound");
        assert_eq!(bound.format, DetectedFormat::Png);
        assert!(!bound.crate_graph.is_empty());
        assert!(!bound.source_identity.is_empty());
        assert!(!bound.operation.is_empty());
        assert_eq!(
            bound.total_additional_bytes,
            bound.caller_output_bytes + bound.internal_peak_bytes
        );

        // 1 byte over remaining budget -> 0 calls
        let mut ledger = MemoryLedger::new();
        ledger
            .reserve_worker(WORKER_CAPACITY_LIMIT - bound.total_additional_bytes + 1)
            .expect("setup remaining budget");
        let mut backend = CountingBackend::new();
        let over_err =
            decode_cover_source_with_backend(&src, max_out, &mut ledger, None, &mut backend)
                .expect_err("1 byte over must fail");
        assert!(matches!(over_err, DecodeError::WorkerBudgetExceeded { .. }));
        assert_eq!(backend.calls, 0);

        // 1 byte under remaining budget -> 1 call
        let mut ledger = MemoryLedger::new();
        ledger
            .reserve_worker(WORKER_CAPACITY_LIMIT - bound.total_additional_bytes - 1)
            .expect("setup 1 byte under remaining budget");
        let mut backend = CountingBackend::new();
        let under_out =
            decode_cover_source_with_backend(&src, max_out, &mut ledger, None, &mut backend)
                .expect("1 byte under must succeed");
        assert_eq!(backend.calls, 1);
        assert_eq!(
            under_out.decoded.worker_reservation,
            bound.total_additional_bytes
        );

        // Exact fit -> 1 call
        let mut ledger = MemoryLedger::new();
        ledger
            .reserve_worker(WORKER_CAPACITY_LIMIT - bound.total_additional_bytes)
            .expect("setup exact budget");
        let mut backend = CountingBackend::new();
        let exact_out =
            decode_cover_source_with_backend(&src, max_out, &mut ledger, None, &mut backend)
                .expect("exact fit must succeed");
        assert_eq!(backend.calls, 1);
        assert_eq!(
            exact_out.decoded.worker_reservation,
            bound.total_additional_bytes
        );

        // Unknown bound and checked overflow -> 0 calls
        let mut backend = CountingBackend::new();
        let mut ledger = MemoryLedger::new();
        assert_eq!(
            decode_cover_source_with_backend(
                &src,
                max_out,
                &mut ledger,
                Some(Err(DecodeError::UnknownBound)),
                &mut backend,
            )
            .expect_err("unknown bound"),
            DecodeError::UnknownBound
        );
        assert_eq!(
            DecoderBound::new_checked(
                DetectedFormat::Png,
                CRATE_GRAPH_PNG,
                SOURCE_ID_PNG,
                "overflow",
                usize::MAX,
                1,
            )
            .expect_err("overflow checked"),
            DecodeError::BudgetOverflow
        );
        assert_eq!(backend.calls, 0);

        // Admitted error releases reservation cleanly
        let mut backend = CountingBackend::new();
        backend.force_error = Some(DecodeError::DecodeFailure("simulated error"));
        let mut ledger = MemoryLedger::new();
        let err = decode_cover_source_with_backend(&src, max_out, &mut ledger, None, &mut backend)
            .expect_err("admitted failure");
        assert_eq!(err, DecodeError::DecodeFailure("simulated error"));
        assert_eq!(backend.calls, 1);
        assert_eq!(ledger.worker_reserved, 0);

        // VP8L over-budget meta-Huffman (> VP8L_MAX_HUFF_GROUPS_RESERVED groups) rejected before allocating groups
        let vp8l_over_huff =
            wrap_webp_riff(wrap_riff_chunk(b"VP8L", &build_over_huff_vp8l_payload()));
        let mut ledger = MemoryLedger::new();
        let err = decode_cover_source(
            &make_source("image/webp", vp8l_over_huff),
            max_out,
            &mut ledger,
        )
        .expect_err("vp8l meta-huffman > budget rejected");
        assert!(matches!(err, DecodeError::WorkerBudgetExceeded { .. }));
        assert_eq!(ledger.worker_reserved, 0);

        // SRC-F02: Verify compact 4-byte BranchNode + color_cache_bits=11 multi-group budget enforcement
        assert_eq!(std::mem::size_of::<vp8l::BranchNode>(), 4);
        let cache11_group_payload = build_cache11_multi_group_vp8l_payload(1, 250); // 507 groups (<= 512 cap), 507 * 12,644 B
        let err_tight = vp8l::decode_vp8l_full(&cache11_group_payload, 4, 4, 6_000_000).expect_err(
            "color_cache_bits=11 507-group stream must fail 6 MiB internal cap before group alloc",
        );
        assert!(matches!(
            err_tight,
            DecodeError::WorkerBudgetExceeded { .. }
        ));
    }

    fn build_cache11_multi_group_vp8l_payload(ent_r: u8, ent_g: u8) -> Vec<u8> {
        let mut bw = LsbBitWriter::new();
        bw.push_bits(0x2f, 8);
        bw.push_bits(3, 14); // width = 4
        bw.push_bits(3, 14); // height = 4
        bw.push_bits(0, 1);
        bw.push_bits(0, 3);
        bw.push_bits(0, 1); // no transforms
        bw.push_bits(1, 1); // enable primary color cache
        bw.push_bits(11, 4); // color_cache_bits = 11 (2048 cache entries)
        bw.push_bits(1, 1); // use meta huffman
        bw.push_bits(0, 3); // huff_bits = 2 -> 1x1 entropy image
        // Entropy image stream: no color cache, 1 simple tree per channel -> group index = (ent_r<<8)|ent_g
        bw.push_bits(0, 1);
        for val in [ent_g, ent_r, 0, 255, 0] {
            bw.push_bits(1, 1);
            bw.push_bits(0, 1);
            bw.push_bits(1, 1);
            bw.push_bits(u32::from(val), 8);
        }
        bw.finish()
    }

    fn build_over_huff_vp8l_payload() -> Vec<u8> {
        // 4x4 VP8L with meta-huffman block_size=4 (1x1 entropy pixel whose R=3,G=0 -> group 768 > 512 cap)
        let mut bw = LsbBitWriter::new();
        bw.push_bits(0x2f, 8);
        bw.push_bits(3, 14); // width = 4
        bw.push_bits(3, 14); // height = 4
        bw.push_bits(0, 1);
        bw.push_bits(0, 3);
        bw.push_bits(0, 1); // no transforms
        bw.push_bits(0, 1); // no primary color cache
        bw.push_bits(1, 1); // use meta huffman
        bw.push_bits(0, 3); // huff_bits = 2 (4x4 block -> 1x1 entropy image)
        // Entropy image stream: no color cache, 1 simple tree per channel -> pixel R=3, G=0, B=0, A=255
        bw.push_bits(0, 1);
        for val in [0_u32, 3, 0, 255, 0] {
            bw.push_bits(1, 1);
            bw.push_bits(0, 1);
            bw.push_bits(1, 1);
            bw.push_bits(val, 8);
        }
        bw.finish()
    }

    #[test]
    fn streaming_downsampler_uses_premultiplied_alpha_without_dark_fringes() {
        // 2x2 source downsampled to 1x1: 3 transparent black pixels + 1 white opaque pixel.
        // Un-premultiplied averaging would yield gray RGB=(64,64,64), causing dark halo edges.
        // Premultiplied box averaging preserves pure RGB=(255,255,255) with averaged alpha=64.
        let src = [
            0, 0, 0, 0, // transparent
            0, 0, 0, 0, // transparent
            0, 0, 0, 0, // transparent
            255, 255, 255, 255, // opaque white
        ];
        let mut ds =
            StreamingRowDownsampler::new(CoverDimensions::new(2, 2), CoverDimensions::new(1, 1))
                .expect("downsampler");
        ds.push_row(&src[0..8]);
        ds.push_row(&src[8..16]);
        let out = ds.finish_exact().expect("finish");
        assert_eq!(out, vec![255, 255, 255, 64]);

        // All-transparent block remains [0, 0, 0, 0].
        let mut ds_empty =
            StreamingRowDownsampler::new(CoverDimensions::new(2, 2), CoverDimensions::new(1, 1))
                .expect("downsampler empty");
        let empty = [0u8; 8];
        ds_empty.push_row(&empty);
        ds_empty.push_row(&empty);
        assert_eq!(
            ds_empty.finish_exact().expect("finish empty"),
            vec![0, 0, 0, 0]
        );
    }
}
