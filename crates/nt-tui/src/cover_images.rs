//! Task-owned cover image pipeline for P02-T20.

mod cache;
mod capability;
mod decoder;
mod encoder;
mod worker;

#[allow(unused_imports)]
pub(crate) use capability::ReplyOutcome;
pub(crate) use capability::UnixProbeOutcome;
#[cfg(all(
    target_os = "linux",
    any(
        target_arch = "x86_64",
        target_arch = "aarch64",
        target_arch = "x86",
        target_arch = "arm",
        target_arch = "riscv64"
    )
))]
pub(crate) use capability::{has_complete_da1_reply, parse_unix_probe_bytes};
use std::time::Duration;
use std::time::Instant;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum ImageProtocol {
    #[default]
    Sixel,
    Kitty,
}

use crate::book_reading::{BookImageId, BookImageUseId, BookReadContext};

pub(crate) const MIB: usize = 1024 * 1024;
pub(crate) const SOURCE_CAPACITY_LIMIT: usize = 64 * MIB;
pub(crate) const WORKER_CAPACITY_LIMIT: usize = 64 * MIB;
pub(crate) const CACHE_CAPACITY_LIMIT: usize = 16 * MIB;
pub(crate) const PROTOCOL_CAPACITY: usize = 96;
pub(crate) const TASK_CAPACITY_LIMIT: usize = 144 * MIB + PROTOCOL_CAPACITY;
pub(crate) const MAX_SOURCE_EDGE: u32 = 8_192;
pub(crate) const MAX_SOURCE_PIXELS: u64 = 4_194_304;
pub(crate) const MAX_OUTPUT_EDGE: u32 = 1_024;
pub(crate) const MAX_OUTPUT_PIXELS: u64 = 1_048_576;
pub(crate) const MAX_RGBA_BYTES: usize = 4 * MIB;
pub(crate) const MAX_SIXEL_BYTES: usize = 8 * MIB;
pub(crate) const MAX_QUANTIZER_PIXELS: usize = MIB;
pub(crate) const HISTOGRAM_ENTRIES: usize = 32_768;
pub(crate) const CAPABILITY_DEADLINE: Duration = Duration::from_millis(500);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ResourceLimitError {
    Exceeded,
    Overflow,
    Underflow,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct MemoryLedger {
    pub(crate) source_capacity: usize,
    pub(crate) worker_reserved: usize,
    pub(crate) cache_capacity: usize,
    pub(crate) protocol_capacity: usize,
    pub(crate) task_total: usize,
}

impl MemoryLedger {
    pub(crate) const fn new() -> Self {
        Self {
            source_capacity: 0,
            worker_reserved: 0,
            cache_capacity: 0,
            protocol_capacity: PROTOCOL_CAPACITY,
            task_total: PROTOCOL_CAPACITY,
        }
    }

    pub(crate) fn validate_source_capacity(bytes: usize) -> Result<(), ResourceLimitError> {
        (bytes <= SOURCE_CAPACITY_LIMIT)
            .then_some(())
            .ok_or(ResourceLimitError::Exceeded)
    }

    pub(crate) fn set_source_capacity(
        &mut self,
        capacity: usize,
    ) -> Result<(), ResourceLimitError> {
        Self::validate_source_capacity(capacity)?;
        self.update(capacity, self.worker_reserved, self.cache_capacity)
    }

    pub(crate) fn reserve_worker(&mut self, additional: usize) -> Result<(), ResourceLimitError> {
        let reserved = self
            .worker_reserved
            .checked_add(additional)
            .ok_or(ResourceLimitError::Overflow)?;
        if reserved > WORKER_CAPACITY_LIMIT {
            return Err(ResourceLimitError::Exceeded);
        }
        self.update(self.source_capacity, reserved, self.cache_capacity)
    }

    pub(crate) fn release_worker(&mut self, bytes: usize) -> Result<(), ResourceLimitError> {
        let reserved = self
            .worker_reserved
            .checked_sub(bytes)
            .ok_or(ResourceLimitError::Underflow)?;
        self.update(self.source_capacity, reserved, self.cache_capacity)
    }

    pub(crate) fn admit_cache(&mut self, additional: usize) -> Result<(), ResourceLimitError> {
        let capacity = self
            .cache_capacity
            .checked_add(additional)
            .ok_or(ResourceLimitError::Overflow)?;
        if capacity > CACHE_CAPACITY_LIMIT {
            return Err(ResourceLimitError::Exceeded);
        }
        self.update(self.source_capacity, self.worker_reserved, capacity)
    }

    pub(crate) fn release_cache(&mut self, bytes: usize) -> Result<(), ResourceLimitError> {
        let capacity = self
            .cache_capacity
            .checked_sub(bytes)
            .ok_or(ResourceLimitError::Underflow)?;
        self.update(self.source_capacity, self.worker_reserved, capacity)
    }

    pub(crate) fn checked_cache_weight(
        rgba_capacity: usize,
        sixel_capacity: usize,
    ) -> Result<usize, ResourceLimitError> {
        let weight = rgba_capacity
            .checked_add(sixel_capacity)
            .ok_or(ResourceLimitError::Overflow)?;
        if weight > CACHE_CAPACITY_LIMIT {
            return Err(ResourceLimitError::Exceeded);
        }
        Ok(weight)
    }

    fn update(
        &mut self,
        source_capacity: usize,
        worker_reserved: usize,
        cache_capacity: usize,
    ) -> Result<(), ResourceLimitError> {
        let task_total = source_capacity
            .checked_add(worker_reserved)
            .and_then(|value| value.checked_add(cache_capacity))
            .and_then(|value| value.checked_add(self.protocol_capacity))
            .ok_or(ResourceLimitError::Overflow)?;
        if task_total > TASK_CAPACITY_LIMIT {
            return Err(ResourceLimitError::Exceeded);
        }

        self.source_capacity = source_capacity;
        self.worker_reserved = worker_reserved;
        self.cache_capacity = cache_capacity;
        self.task_total = task_total;
        Ok(())
    }
}

impl Default for MemoryLedger {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug, Eq, PartialEq)]
pub(crate) enum CoverSourceError {
    SourceLimit,
}

pub(crate) struct CoverSource {
    context: BookReadContext,
    image: BookImageId,
    #[allow(dead_code)] // The parent model requires volume covers to retain this as None.
    occurrence: Option<BookImageUseId>,
    #[allow(dead_code)] // Safe catalog label retained for diagnostics; never a path.
    name: String,
    media_type: String,
    bytes: Vec<u8>,
}

impl CoverSource {
    pub(crate) fn new(
        context: BookReadContext,
        image: BookImageId,
        occurrence: Option<BookImageUseId>,
        name: String,
        media_type: String,
        bytes: Vec<u8>,
    ) -> Result<Self, CoverSourceError> {
        if bytes.len() > SOURCE_CAPACITY_LIMIT || bytes.capacity() > SOURCE_CAPACITY_LIMIT {
            return Err(CoverSourceError::SourceLimit);
        }
        Ok(Self {
            context,
            image,
            occurrence,
            name,
            media_type,
            bytes,
        })
    }

    pub(crate) fn context(&self) -> &BookReadContext {
        &self.context
    }

    pub(crate) const fn image(&self) -> BookImageId {
        self.image
    }

    #[allow(dead_code)] // Kept with CoverSource identity for the parent data-model contract.
    pub(crate) const fn occurrence(&self) -> Option<BookImageUseId> {
        self.occurrence
    }

    #[allow(dead_code)] // Kept with CoverSource identity for diagnostics.
    pub(crate) fn name(&self) -> &str {
        &self.name
    }

    pub(crate) fn media_type(&self) -> &str {
        &self.media_type
    }

    pub(crate) fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    #[allow(dead_code)] // Available to move the one source allocation into a future consumer.
    pub(crate) fn into_bytes(self) -> Vec<u8> {
        self.bytes
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum CapabilityStatus {
    Pending,
    SixelSupported,
    KittySupported,
    Unsupported,
    TimedOut,
    QueryError,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct CellPixelSize {
    width: u16,
    height: u16,
}

impl CellPixelSize {
    pub(crate) const fn new(width: u16, height: u16) -> Option<Self> {
        if width == 0 || height == 0 {
            None
        } else {
            Some(Self { width, height })
        }
    }

    pub(crate) const fn width(self) -> u16 {
        self.width
    }

    pub(crate) const fn height(self) -> u16 {
        self.height
    }
}

#[derive(Debug, Eq, PartialEq)]
pub(crate) struct CapabilityState {
    pub(crate) state: CapabilityStatus,
    pub(crate) cell_pixel_size: Option<CellPixelSize>,
    pub(crate) protocol_buffer: [u8; PROTOCOL_CAPACITY],
    pub(crate) protocol_len: usize,
    pub(crate) query_started_at: Instant,
    pub(crate) deadline: Instant,
    pub(crate) late_reply: bool,
}

impl CapabilityState {
    pub(crate) fn pending(query_started_at: Instant) -> Option<Self> {
        let deadline = query_started_at.checked_add(CAPABILITY_DEADLINE)?;
        Some(Self {
            state: CapabilityStatus::Pending,
            cell_pixel_size: None,
            protocol_buffer: [0; PROTOCOL_CAPACITY],
            protocol_len: 0,
            query_started_at,
            deadline,
            late_reply: false,
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct ViewportRect {
    x: u16,
    y: u16,
    width: u16,
    height: u16,
}

impl ViewportRect {
    pub(crate) const fn new(x: u16, y: u16, width: u16, height: u16) -> Option<Self> {
        if width == 0 || height == 0 {
            None
        } else {
            Some(Self {
                x,
                y,
                width,
                height,
            })
        }
    }

    pub(crate) const fn x(self) -> u16 {
        self.x
    }

    pub(crate) const fn y(self) -> u16 {
        self.y
    }

    pub(crate) const fn width(self) -> u16 {
        self.width
    }

    pub(crate) const fn height(self) -> u16 {
        self.height
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct CoverRequestKey {
    pub(crate) context: BookReadContext,
    pub(crate) image: BookImageId,
    pub(crate) source_sha256: [u8; 32],
    pub(crate) source_len: usize,
    pub(crate) viewport: ViewportRect,
    pub(crate) cell_pixel_size: CellPixelSize,
    pub(crate) matte_rgb: (u8, u8, u8),
    pub(crate) serial: u64,
}

impl CoverRequestKey {
    pub(crate) fn matches(&self, other: &Self) -> bool {
        self == other
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct CoverDimensions {
    pub(crate) width: u32,
    pub(crate) height: u32,
}

impl CoverDimensions {
    pub(crate) const fn new(width: u32, height: u32) -> Self {
        Self { width, height }
    }

    pub(crate) fn validate_source(self) -> Result<u64, DimensionError> {
        if self.width == 0 || self.height == 0 {
            return Err(DimensionError::Empty);
        }
        if self.width > MAX_SOURCE_EDGE || self.height > MAX_SOURCE_EDGE {
            return Err(DimensionError::EdgeLimit);
        }
        let pixels = u64::from(self.width)
            .checked_mul(u64::from(self.height))
            .ok_or(DimensionError::Overflow)?;
        if pixels > MAX_SOURCE_PIXELS {
            return Err(DimensionError::PixelLimit);
        }
        Ok(pixels)
    }

    pub(crate) fn output_rgba_bytes(self) -> Result<usize, DimensionError> {
        if self.width == 0 || self.height == 0 {
            return Err(DimensionError::Empty);
        }
        if self.width > MAX_OUTPUT_EDGE || self.height > MAX_OUTPUT_EDGE {
            return Err(DimensionError::EdgeLimit);
        }
        let pixels = u64::from(self.width)
            .checked_mul(u64::from(self.height))
            .ok_or(DimensionError::Overflow)?;
        if pixels > MAX_OUTPUT_PIXELS {
            return Err(DimensionError::PixelLimit);
        }
        let bytes = pixels.checked_mul(4).ok_or(DimensionError::Overflow)?;
        usize::try_from(bytes).map_err(|_| DimensionError::Overflow)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum DimensionError {
    Empty,
    EdgeLimit,
    PixelLimit,
    Overflow,
}

#[derive(Debug, Eq, PartialEq)]
pub(crate) enum DecodedCoverError {
    SourceDimensions(DimensionError),
    OutputDimensions(DimensionError),
    RgbaLength,
    RgbaCapacity,
    WorkerReservation,
}

pub(crate) struct DecodedCover {
    pub(crate) source_dimensions: CoverDimensions,
    pub(crate) output_dimensions: CoverDimensions,
    pub(crate) rgba: Vec<u8>,
    pub(crate) worker_reservation: usize,
}

impl DecodedCover {
    pub(crate) fn validate(&self) -> Result<(), DecodedCoverError> {
        self.source_dimensions
            .validate_source()
            .map_err(DecodedCoverError::SourceDimensions)?;
        let output_bytes = self
            .output_dimensions
            .output_rgba_bytes()
            .map_err(DecodedCoverError::OutputDimensions)?;
        if self.rgba.len() != output_bytes {
            return Err(DecodedCoverError::RgbaLength);
        }
        if self.rgba.capacity() > output_bytes || self.rgba.capacity() > MAX_RGBA_BYTES {
            return Err(DecodedCoverError::RgbaCapacity);
        }
        if self.worker_reservation > WORKER_CAPACITY_LIMIT
            || self.worker_reservation < self.rgba.capacity()
        {
            return Err(DecodedCoverError::WorkerReservation);
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct QuantizerStorage {
    pub(crate) histogram_entries: usize,
    pub(crate) pixel_index_capacity: usize,
}

impl QuantizerStorage {
    pub(crate) fn for_dimensions(dimensions: CoverDimensions) -> Result<Self, DimensionError> {
        let pixels = dimensions.output_rgba_bytes()? / 4;
        if pixels > MAX_QUANTIZER_PIXELS {
            return Err(DimensionError::PixelLimit);
        }
        Ok(Self {
            histogram_entries: HISTOGRAM_ENTRIES,
            pixel_index_capacity: pixels,
        })
    }

    pub(crate) const fn histogram_bytes(self) -> Option<usize> {
        self.histogram_entries
            .checked_mul(std::mem::size_of::<u32>())
    }
}

#[derive(Debug, Eq, PartialEq)]
pub(crate) enum SixelFrameError {
    EncodedLimit,
    RgbaLimit,
    QuantizerLimit,
    CacheWeight(ResourceLimitError),
}

#[derive(Debug, Eq, PartialEq)]
pub(crate) struct SixelFrame {
    pub(crate) request_key: CoverRequestKey,
    pub(crate) viewport_rectangle: ViewportRect,
    pub(crate) output_dimensions: CoverDimensions,
    pub(crate) encoded_sixel: Vec<u8>,
    pub(crate) quantizer_storage: QuantizerStorage,
    pub(crate) cache_weight: usize,
    pub(crate) protocol: ImageProtocol,
    rgba_capacity: usize,
}

impl SixelFrame {
    pub(crate) fn new(
        request_key: CoverRequestKey,
        viewport_rectangle: ViewportRect,
        output_dimensions: CoverDimensions,
        encoded_sixel: Vec<u8>,
        rgba_capacity: usize,
        quantizer_storage: QuantizerStorage,
    ) -> Result<Self, SixelFrameError> {
        Self::with_protocol(
            request_key,
            viewport_rectangle,
            output_dimensions,
            encoded_sixel,
            rgba_capacity,
            quantizer_storage,
            ImageProtocol::Sixel,
        )
    }

    pub(crate) fn with_protocol(
        request_key: CoverRequestKey,
        viewport_rectangle: ViewportRect,
        output_dimensions: CoverDimensions,
        encoded_sixel: Vec<u8>,
        rgba_capacity: usize,
        quantizer_storage: QuantizerStorage,
        protocol: ImageProtocol,
    ) -> Result<Self, SixelFrameError> {
        if encoded_sixel.capacity() > MAX_SIXEL_BYTES {
            return Err(SixelFrameError::EncodedLimit);
        }
        if rgba_capacity > MAX_RGBA_BYTES {
            return Err(SixelFrameError::RgbaLimit);
        }
        if quantizer_storage.histogram_entries != HISTOGRAM_ENTRIES
            || quantizer_storage.pixel_index_capacity > MAX_QUANTIZER_PIXELS
        {
            return Err(SixelFrameError::QuantizerLimit);
        }
        let cache_weight =
            MemoryLedger::checked_cache_weight(rgba_capacity, encoded_sixel.capacity())
                .map_err(SixelFrameError::CacheWeight)?;
        Ok(Self {
            request_key,
            viewport_rectangle,
            output_dimensions,
            encoded_sixel,
            quantizer_storage,
            cache_weight,
            protocol,
            rgba_capacity,
        })
    }

    pub(crate) fn overlay_meta(&self) -> crate::terminal::SixelOverlayMeta {
        let vp = self.viewport_rectangle;
        let cell_w = self.request_key.cell_pixel_size.width().max(1);
        let cell_h = self.request_key.cell_pixel_size.height().max(1);
        let out_w = u16::try_from(self.output_dimensions.width).unwrap_or(u16::MAX);
        let out_h = u16::try_from(self.output_dimensions.height).unwrap_or(u16::MAX);
        let img_cols = out_w.div_ceil(cell_w).min(vp.width());
        let img_rows = out_h.div_ceil(cell_h).min(vp.height());
        let draw_x = vp
            .x()
            .saturating_add(vp.width().saturating_sub(img_cols) / 2);
        let draw_y = vp
            .y()
            .saturating_add(vp.height().saturating_sub(img_rows) / 2);
        crate::terminal::SixelOverlayMeta {
            x: vp.x(),
            y: vp.y(),
            width: vp.width(),
            height: vp.height(),
            draw_x,
            draw_y,
            serial: self.request_key.serial,
            source_sha256: self.request_key.source_sha256,
            source_len: self.request_key.source_len,
            cell_width: cell_w,
            cell_height: cell_h,
            protocol: self.protocol,
        }
    }

    pub(crate) const fn rgba_capacity(&self) -> usize {
        self.rgba_capacity
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum CoverLoadingStatus {
    #[allow(dead_code)] // Explicit model state retained for the source-loading transition.
    ReadingSource,
    #[allow(dead_code)] // Explicit model state retained for the capability-query transition.
    WaitingForCapability,
    Decoding,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum CoverUnavailableReason {
    NoDeclaredCover,
    InvalidSource,
    UnsupportedFormat,
    UnsafeSvg,
    SourceLimit,
    WorkerLimit,
    UnboundedCodec,
    EncodeLimit,
    DecodeFailure,
    CapabilityUnavailable,
}

#[derive(Debug, Eq, PartialEq)]
pub(crate) enum CoverDisplayState {
    Empty {
        request_serial: u64,
    },
    Loading {
        key: CoverRequestKey,
        status: CoverLoadingStatus,
    },
    Ready {
        frame: SixelFrame,
    },
    Unavailable {
        key: CoverRequestKey,
        reason: CoverUnavailableReason,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum DisplayTransitionError {
    SerialOverflow,
}

impl CoverDisplayState {
    pub(crate) const fn empty() -> Self {
        Self::Empty { request_serial: 0 }
    }

    pub(crate) fn request_serial(&self) -> u64 {
        match self {
            Self::Empty { request_serial } => *request_serial,
            Self::Loading { key, .. } | Self::Unavailable { key, .. } => key.serial,
            Self::Ready { frame } => frame.request_key.serial,
        }
    }

    pub(crate) fn begin_loading(
        &mut self,
        mut key: CoverRequestKey,
        status: CoverLoadingStatus,
    ) -> Result<(), DisplayTransitionError> {
        key.serial = self
            .request_serial()
            .checked_add(1)
            .ok_or(DisplayTransitionError::SerialOverflow)?;
        *self = Self::Loading { key, status };
        Ok(())
    }

    pub(crate) fn accept_frame(&mut self, frame: SixelFrame) -> bool {
        match self {
            Self::Loading { key, .. } if key.matches(&frame.request_key) => {
                *self = Self::Ready { frame };
                true
            }
            _ => false,
        }
    }

    pub(crate) fn mark_unavailable(
        &mut self,
        key: &CoverRequestKey,
        reason: CoverUnavailableReason,
    ) -> bool {
        match self {
            Self::Loading { key: current, .. } if current.matches(key) => {
                *self = Self::Unavailable {
                    key: current.clone(),
                    reason,
                };
                true
            }
            _ => false,
        }
    }

    pub(crate) fn invalidate(&mut self) -> Result<(), DisplayTransitionError> {
        let request_serial = self
            .request_serial()
            .checked_add(1)
            .ok_or(DisplayTransitionError::SerialOverflow)?;
        *self = Self::Empty { request_serial };
        Ok(())
    }
}

pub(crate) fn aspect_fit_max_output(
    viewport: ViewportRect,
    cell_pixel_size: CellPixelSize,
) -> CoverDimensions {
    let px_w = u32::from(viewport.width())
        .saturating_mul(u32::from(cell_pixel_size.width()))
        .clamp(1, MAX_OUTPUT_EDGE);
    let raw_h = u32::from(viewport.height())
        .saturating_mul(u32::from(cell_pixel_size.height()))
        .clamp(1, MAX_OUTPUT_EDGE);
    // Sixel encodes vertical 6-pixel bands; round height down to a multiple of 6
    // so the final band never overflows into the row below `viewport.bottom()`.
    let px_h = if raw_h >= 6 { (raw_h / 6) * 6 } else { raw_h };
    CoverDimensions::new(px_w, px_h)
}

pub(crate) const fn localized_unavailable_reason(reason: CoverUnavailableReason) -> &'static str {
    match reason {
        CoverUnavailableReason::NoDeclaredCover => "Bìa: Tập này chưa khai báo ảnh bìa.",
        CoverUnavailableReason::InvalidSource => "Bìa: Ảnh bìa không hợp lệ hoặc đã thay đổi.",
        CoverUnavailableReason::UnsupportedFormat => "Bìa: Định dạng ảnh bìa chưa được hỗ trợ.",
        CoverUnavailableReason::UnsafeSvg => "Bìa: SVG vượt quá tập vector tĩnh an toàn.",
        CoverUnavailableReason::SourceLimit => "Bìa: Ảnh vượt giới hạn nguồn 64 MiB.",
        CoverUnavailableReason::WorkerLimit => "Bìa: Ảnh vượt ngân sách xử lý 64 MiB.",
        CoverUnavailableReason::UnboundedCodec => {
            "Bìa: Bộ giải mã không giới hạn được bộ nhớ nên bị từ chối."
        }
        CoverUnavailableReason::EncodeLimit => "Bìa: Khung Sixel vượt giới hạn 8 MiB.",
        CoverUnavailableReason::DecodeFailure => "Bìa: Không giải mã được dữ liệu ảnh bìa.",
        CoverUnavailableReason::CapabilityUnavailable => {
            "Bìa: Terminal chưa hỗ trợ Sixel (hãy dùng Windows Terminal có bật Sixel). Các thao tác chữ và lưu ảnh vẫn dùng được."
        }
    }
}

pub(crate) const fn localized_cover_failure(
    failure: crate::BookCoverFailure,
) -> (CoverUnavailableReason, &'static str) {
    use crate::BookCoverFailure;
    match failure {
        BookCoverFailure::NotDeclared => (
            CoverUnavailableReason::NoDeclaredCover,
            "Bìa: Tập này chưa khai báo ảnh bìa.",
        ),
        BookCoverFailure::MalformedDeclaration => (
            CoverUnavailableReason::InvalidSource,
            "Bìa: Khai báo ảnh bìa trong OPF không hợp lệ.",
        ),
        BookCoverFailure::AmbiguousDeclaration => (
            CoverUnavailableReason::InvalidSource,
            "Bìa: Khai báo ảnh bìa bị trùng lặp.",
        ),
        BookCoverFailure::MissingTarget => (
            CoverUnavailableReason::InvalidSource,
            "Bìa: Thiếu tệp ảnh bìa đã khai báo.",
        ),
        BookCoverFailure::NonImageTarget => (
            CoverUnavailableReason::UnsupportedFormat,
            "Bìa: Mục khai báo bìa không phải tệp ảnh.",
        ),
        BookCoverFailure::ExternalTarget => (
            CoverUnavailableReason::InvalidSource,
            "Bìa: Từ chối liên kết ảnh bìa ngoài gói EPUB.",
        ),
        BookCoverFailure::SourceUnavailable => (
            CoverUnavailableReason::InvalidSource,
            "Bìa: Nguồn ảnh bìa không khả dụng.",
        ),
        BookCoverFailure::ExceedsByteLimit => (
            CoverUnavailableReason::SourceLimit,
            "Bìa: Ảnh bìa vượt giới hạn nguồn 64 MiB.",
        ),
        BookCoverFailure::UnsupportedPackageVersion => (
            CoverUnavailableReason::UnsupportedFormat,
            "Bìa: Phiên bản gói EPUB không hỗ trợ đọc bìa.",
        ),
    }
}

struct VolumeCoverProvider {
    commands: std::sync::Arc<dyn crate::VolumeCommands>,
}

impl worker::CoverSourceProvider for VolumeCoverProvider {
    fn load_cover(&mut self, key: &CoverRequestKey) -> Result<CoverSource, CoverUnavailableReason> {
        let data = self
            .commands
            .read_terminal_image_bytes(&key.context, key.image)
            .map_err(|_| CoverUnavailableReason::InvalidSource)?;
        if data.context != key.context || data.image != key.image {
            return Err(CoverUnavailableReason::InvalidSource);
        }
        CoverSource::new(
            data.context,
            data.image,
            None,
            data.name,
            data.media_type,
            data.bytes,
        )
        .map_err(|_| CoverUnavailableReason::SourceLimit)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
enum CoverResolutionRecord {
    Pending(BookReadContext),
    Resolved {
        context: BookReadContext,
        resolution: Box<crate::BookCoverResolution>,
    },
}

pub(crate) struct CoverController {
    commands: Option<std::sync::Arc<dyn crate::VolumeCommands>>,
    capability: Option<CapabilityState>,
    probe_sent: bool,
    cache: cache::CoverCache,
    ledger: MemoryLedger,
    display: CoverDisplayState,
    worker: Option<worker::CoverWorker>,
    resolution: Option<CoverResolutionRecord>,
    status_override: Option<&'static str>,
    matte_rgb: (u8, u8, u8),
}

impl CoverController {
    pub(crate) fn new(commands: Option<std::sync::Arc<dyn crate::VolumeCommands>>) -> Self {
        Self {
            commands,
            capability: None,
            probe_sent: false,
            cache: cache::CoverCache::new(),
            ledger: MemoryLedger::new(),
            display: CoverDisplayState::empty(),
            worker: None,
            resolution: None,
            status_override: None,
            matte_rgb: (0, 0, 0),
        }
    }

    pub(crate) fn set_matte_rgb(&mut self, matte_rgb: (u8, u8, u8)) {
        self.matte_rgb = matte_rgb;
    }

    pub(crate) fn should_send_probe(&mut self) -> bool {
        if self.probe_sent {
            false
        } else {
            self.probe_sent = true;
            true
        }
    }

    pub(crate) fn cell_pixel_size(&self) -> Option<CellPixelSize> {
        let capability = self
            .capability
            .as_ref()
            .filter(|state| capability::is_ready(state))?;
        capability.cell_pixel_size
    }

    pub(crate) fn active_protocol(&self) -> Option<ImageProtocol> {
        self.capability
            .as_ref()
            .and_then(capability::active_protocol)
    }

    #[cfg(any(windows, test))]
    pub(crate) fn begin_probe(&mut self, started_at: Instant) {
        self.capability = CapabilityState::pending(started_at);
    }

    #[cfg_attr(windows, allow(dead_code))]
    pub(crate) fn apply_unix_probe(&mut self, outcome: UnixProbeOutcome, now: Instant) {
        let Some(mut cap) = CapabilityState::pending(now) else {
            self.mark_probe_error();
            return;
        };
        cap.cell_pixel_size = outcome.cell_pixel_size;
        cap.state = match (outcome.protocol, outcome.cell_pixel_size) {
            (Some(ImageProtocol::Kitty), Some(_)) => CapabilityStatus::KittySupported,
            (Some(ImageProtocol::Sixel), Some(_)) => CapabilityStatus::SixelSupported,
            (Some(_), None) | (None, _) => {
                if outcome.saw_da1 || outcome.protocol.is_some() {
                    CapabilityStatus::Unsupported
                } else {
                    CapabilityStatus::TimedOut
                }
            }
        };
        self.capability = Some(cap);
    }

    #[cfg(any(not(windows), test))]
    pub(crate) fn mark_probe_unsupported(&mut self) {
        let now = Instant::now();
        let mut cap = CapabilityState::pending(now).unwrap_or(CapabilityState {
            state: CapabilityStatus::Unsupported,
            cell_pixel_size: None,
            protocol_buffer: [0; PROTOCOL_CAPACITY],
            protocol_len: 0,
            query_started_at: now,
            deadline: now,
            late_reply: false,
        });
        cap.state = CapabilityStatus::Unsupported;
        self.capability = Some(cap);
    }

    pub(crate) fn mark_probe_error(&mut self) {
        let now = Instant::now();
        let mut cap = CapabilityState::pending(now).unwrap_or(CapabilityState {
            state: CapabilityStatus::QueryError,
            cell_pixel_size: None,
            protocol_buffer: [0; PROTOCOL_CAPACITY],
            protocol_len: 0,
            query_started_at: now,
            deadline: now,
            late_reply: false,
        });
        cap.state = CapabilityStatus::QueryError;
        self.capability = Some(cap);
    }

    #[cfg(test)]
    pub(crate) fn apply_protocol_reply(
        &mut self,
        reply: &[u8],
        now: Instant,
    ) -> capability::ReplyOutcome {
        let Some(cap) = &mut self.capability else {
            return capability::ReplyOutcome::Rejected;
        };
        capability::apply_reply(cap, reply, now)
    }

    #[cfg(windows)]
    pub(crate) fn start_protocol_sequence(&mut self) -> bool {
        let Some(capability) = self.capability.as_mut() else {
            return false;
        };
        capability.protocol_len = 0;
        true
    }

    #[cfg(windows)]
    pub(crate) fn append_protocol_byte(&mut self, byte: u8) -> Option<usize> {
        let capability = self.capability.as_mut()?;
        let index = capability.protocol_len;
        if index >= PROTOCOL_CAPACITY {
            return None;
        }
        capability.protocol_buffer[index] = byte;
        capability.protocol_len = index + 1;
        Some(index + 1)
    }

    #[cfg(windows)]
    pub(crate) fn apply_buffered_protocol_reply(
        &mut self,
        now: Instant,
    ) -> capability::ReplyOutcome {
        let Some(capability) = self.capability.as_mut() else {
            return capability::ReplyOutcome::Rejected;
        };
        capability::apply_buffered_reply(capability, now)
    }

    #[cfg(windows)]
    pub(crate) fn buffered_protocol_byte(&self, index: usize) -> Option<u8> {
        let capability = self.capability.as_ref()?;
        (index < capability.protocol_len).then(|| capability.protocol_buffer[index])
    }

    #[cfg(windows)]
    pub(crate) fn clear_protocol_sequence(&mut self) {
        if let Some(capability) = self.capability.as_mut() {
            capability.protocol_len = 0;
        }
    }

    #[cfg(all(windows, test))]
    pub(crate) fn capability_ready(&self) -> bool {
        self.capability.as_ref().is_some_and(capability::is_ready)
    }

    pub(crate) fn check_deadline(&mut self, now: Instant) -> bool {
        let Some(cap) = &mut self.capability else {
            return false;
        };
        if !capability::is_ready(cap)
            && matches!(
                cap.state,
                CapabilityStatus::Pending
                    | CapabilityStatus::SixelSupported
                    | CapabilityStatus::KittySupported
            )
            && now >= cap.deadline
        {
            cap.state = CapabilityStatus::TimedOut;
            return true;
        }
        false
    }

    pub(crate) fn set_resolution(
        &mut self,
        context: BookReadContext,
        resolution: crate::BookCoverResolution,
    ) {
        self.resolution = Some(CoverResolutionRecord::Resolved {
            context,
            resolution: Box::new(resolution),
        });
    }

    pub(crate) fn clear_resolution_for_pending(&mut self, context: Option<BookReadContext>) {
        self.resolution = context.map(CoverResolutionRecord::Pending);
    }

    fn park_ready_frame(&mut self) {
        let request_serial = self.display.request_serial();
        let prev = std::mem::replace(
            &mut self.display,
            CoverDisplayState::Empty { request_serial },
        );
        // At exhaustion Empty retains the last serial and no future request can start.
        let _ = self.display.invalidate();
        if let CoverDisplayState::Ready { frame } = prev {
            self.cache.park_display(frame, &mut self.ledger);
        }
    }

    pub(crate) fn clear_all(&mut self) {
        if let Some(worker) = &self.worker {
            worker.cancel_all();
        }
        self.park_ready_frame();
        self.cache.clear(&mut self.ledger);
        self.resolution = None;
        self.status_override = None;
    }

    pub(crate) fn sync_ui(
        &mut self,
        active: Option<(BookReadContext, ViewportRect)>,
        now: Instant,
    ) -> bool {
        let deadline_changed = self.check_deadline(now);
        let Some((ctx, viewport)) = active else {
            let was_active = !matches!(self.display, CoverDisplayState::Empty { .. });
            if let Some(worker) = &self.worker {
                worker.cancel_all();
            }
            if was_active {
                self.park_ready_frame();
                self.status_override = None;
                return true;
            }
            return deadline_changed;
        };

        let resolution = match &self.resolution {
            Some(CoverResolutionRecord::Resolved {
                context,
                resolution,
            }) if context == &ctx => (**resolution).clone(),
            _ => {
                if let Some(worker) = &self.worker {
                    worker.cancel_all();
                }
                if !matches!(self.display, CoverDisplayState::Empty { .. }) {
                    self.park_ready_frame();
                }
                self.status_override = None;
                return deadline_changed;
            }
        };

        match resolution {
            crate::BookCoverResolution::Unavailable(failure) => {
                if let Some(worker) = &self.worker {
                    worker.cancel_all();
                }
                let (_, msg) = localized_cover_failure(failure);
                let changed = self.status_override != Some(msg)
                    || matches!(
                        self.display,
                        CoverDisplayState::Ready { .. } | CoverDisplayState::Loading { .. }
                    );
                if !matches!(self.display, CoverDisplayState::Empty { .. }) {
                    self.park_ready_frame();
                }
                self.status_override = Some(msg);
                changed || deadline_changed
            }
            crate::BookCoverResolution::Declared(decl) => {
                let Some(cap) = &self.capability else {
                    return deadline_changed;
                };
                if !capability::is_ready(cap) {
                    if matches!(
                        cap.state,
                        CapabilityStatus::Unsupported
                            | CapabilityStatus::TimedOut
                            | CapabilityStatus::QueryError
                    ) {
                        let msg = localized_unavailable_reason(
                            CoverUnavailableReason::CapabilityUnavailable,
                        );
                        let changed = self.status_override != Some(msg);
                        self.status_override = Some(msg);
                        return changed || deadline_changed;
                    }
                    self.status_override = Some("Bìa: Đang kiểm tra khả năng hiển thị terminal…");
                    return deadline_changed;
                }

                let Some(cell_pixel_size) = cap.cell_pixel_size else {
                    return deadline_changed;
                };
                let protocol = capability::active_protocol(cap).unwrap_or(ImageProtocol::Sixel);
                let Some(sha256) = decl.object_sha256 else {
                    self.status_override = Some(localized_unavailable_reason(
                        CoverUnavailableReason::InvalidSource,
                    ));
                    return deadline_changed;
                };
                let Some(byte_len_u64) = decl.byte_len else {
                    self.status_override = Some(localized_unavailable_reason(
                        CoverUnavailableReason::InvalidSource,
                    ));
                    return deadline_changed;
                };
                let Ok(source_len) = usize::try_from(byte_len_u64) else {
                    self.status_override = Some(localized_unavailable_reason(
                        CoverUnavailableReason::SourceLimit,
                    ));
                    return deadline_changed;
                };
                if source_len > SOURCE_CAPACITY_LIMIT {
                    self.status_override = Some(localized_unavailable_reason(
                        CoverUnavailableReason::SourceLimit,
                    ));
                    return deadline_changed;
                }

                let candidate_same = |k: &CoverRequestKey| {
                    k.context == ctx
                        && k.image == decl.image
                        && k.source_sha256 == sha256
                        && k.source_len == source_len
                        && k.viewport == viewport
                        && k.cell_pixel_size == cell_pixel_size
                        && k.matte_rgb == self.matte_rgb
                };

                match &self.display {
                    CoverDisplayState::Ready { frame } if candidate_same(&frame.request_key) => {
                        self.status_override = None;
                        return deadline_changed;
                    }
                    CoverDisplayState::Loading { key, .. } if candidate_same(key) => {
                        return deadline_changed;
                    }
                    CoverDisplayState::Unavailable { key, .. } if candidate_same(key) => {
                        return deadline_changed;
                    }
                    _ => {}
                }

                if matches!(self.display, CoverDisplayState::Ready { .. }) {
                    self.park_ready_frame();
                }

                if let Some(worker) = &self.worker {
                    worker.cancel_all();
                }
                let Some(next_serial) = self.display.request_serial().checked_add(1) else {
                    self.park_ready_frame();
                    let msg = localized_unavailable_reason(CoverUnavailableReason::WorkerLimit);
                    let changed = self.status_override != Some(msg);
                    self.status_override = Some(msg);
                    return changed || deadline_changed;
                };
                let target_key = CoverRequestKey {
                    context: ctx,
                    image: decl.image,
                    source_sha256: sha256,
                    source_len,
                    viewport,
                    cell_pixel_size,
                    matte_rgb: self.matte_rgb,
                    serial: next_serial,
                };

                if let Some(frame) = self.cache.take_matching(&target_key) {
                    let _ = self
                        .display
                        .begin_loading(target_key, CoverLoadingStatus::Decoding);
                    let _ = self.display.accept_frame(frame);
                    self.status_override = None;
                    return true;
                }

                let Some(commands) = self.commands.as_ref().map(std::sync::Arc::clone) else {
                    self.status_override = Some(localized_unavailable_reason(
                        CoverUnavailableReason::InvalidSource,
                    ));
                    return deadline_changed;
                };
                if self.worker.is_none() {
                    match worker::CoverWorker::spawn(VolumeCoverProvider { commands }) {
                        Ok(worker) => self.worker = Some(worker),
                        Err(_) => {
                            self.status_override = Some(localized_unavailable_reason(
                                CoverUnavailableReason::WorkerLimit,
                            ));
                            return true;
                        }
                    }
                }
                let max_output = aspect_fit_max_output(viewport, cell_pixel_size);
                if self
                    .display
                    .begin_loading(target_key.clone(), CoverLoadingStatus::Decoding)
                    .is_ok()
                {
                    if let Some(worker) = &self.worker {
                        worker.submit_with_protocol(target_key, max_output, protocol);
                    }
                    self.status_override = None;
                    return true;
                }
                deadline_changed
            }
        }
    }

    pub(crate) fn poll(&mut self) -> bool {
        let CoverDisplayState::Loading { ref key, .. } = self.display else {
            return false;
        };
        let Some(worker) = &self.worker else {
            return false;
        };
        let Some(result) = worker.try_poll(key, &mut self.cache, &mut self.ledger) else {
            return false;
        };
        match result {
            worker::WorkerResult::Ready(frame) => {
                // Poll returns only a result matching the current Loading key.
                let accepted = self.display.accept_frame(frame);
                assert!(accepted, "polled result matches current display key");
                self.status_override = None;
                return true;
            }
            worker::WorkerResult::Unavailable { key, reason } => {
                if self.display.mark_unavailable(&key, reason) {
                    self.status_override = Some(localized_unavailable_reason(reason));
                    return true;
                }
            }
        }
        false
    }

    pub(crate) fn status_line(&self) -> String {
        if let Some(msg) = self.status_override {
            return msg.to_owned();
        }
        match &self.display {
            CoverDisplayState::Empty { .. } => String::new(),
            CoverDisplayState::Loading { .. } => "Bìa: Đang chuẩn bị ảnh bìa…".to_owned(),
            CoverDisplayState::Ready { frame } => match frame.protocol {
                ImageProtocol::Sixel => "Bìa: Đang hiển thị (Sixel)".to_owned(),
                ImageProtocol::Kitty => "Bìa: Đang hiển thị (Kitty)".to_owned(),
            },
            CoverDisplayState::Unavailable { reason, .. } => {
                localized_unavailable_reason(*reason).to_owned()
            }
        }
    }

    pub(crate) fn active_sixel(
        &self,
        expected_viewport: ViewportRect,
    ) -> Option<crate::terminal::SixelOverlay<'_>> {
        let cap = self
            .capability
            .as_ref()
            .filter(|c| capability::is_ready(c))?;
        let _cell = cap.cell_pixel_size?;
        let CoverDisplayState::Ready { frame } = &self.display else {
            return None;
        };
        if frame.viewport_rectangle != expected_viewport {
            return None;
        }
        Some(crate::terminal::SixelOverlay {
            meta: frame.overlay_meta(),
            payload: &frame.encoded_sixel,
        })
    }
}

/// Asynchronously prepares the built-in Welcome WebP through the same bounded
/// decoder and image worker used for EPUB cover images.
pub(crate) struct WelcomeArtwork {
    worker: Option<worker::CoverWorker>,
    key: Option<CoverRequestKey>,
    cache: cache::CoverCache,
    ledger: MemoryLedger,
    frame: Option<SixelFrame>,
    status: Option<&'static str>,
    next_serial: u64,
}

impl WelcomeArtwork {
    pub(crate) fn new() -> Self {
        Self {
            worker: None,
            key: None,
            cache: cache::CoverCache::new(),
            ledger: MemoryLedger::new(),
            frame: None,
            status: None,
            next_serial: 1,
        }
    }

    #[cfg(test)]
    pub(crate) fn sync(
        &mut self,
        viewport: Option<ViewportRect>,
        cell_pixel_size: Option<CellPixelSize>,
        matte_rgb: (u8, u8, u8),
    ) -> bool {
        self.sync_with_protocol(viewport, cell_pixel_size, ImageProtocol::Sixel, matte_rgb)
    }

    pub(crate) fn sync_with_protocol(
        &mut self,
        viewport: Option<ViewportRect>,
        cell_pixel_size: Option<CellPixelSize>,
        protocol: ImageProtocol,
        matte_rgb: (u8, u8, u8),
    ) -> bool {
        let (Some(viewport), Some(cell_pixel_size)) = (viewport, cell_pixel_size) else {
            let changed = self.frame.is_some() || self.key.is_some();
            self.pause_display();
            return changed;
        };
        let Some(key) = welcome_request_key(viewport, cell_pixel_size, matte_rgb, self.next_serial)
        else {
            self.status = Some("Ảnh chào mừng không khả dụng.");
            return false;
        };
        if let Some(active) = &self.key
            && active.context == key.context
            && active.image == key.image
            && active.source_sha256 == key.source_sha256
            && active.source_len == key.source_len
            && active.viewport == key.viewport
            && active.cell_pixel_size == key.cell_pixel_size
            && active.matte_rgb == key.matte_rgb
        {
            return self.poll();
        }

        self.park_active_frame_in_cache();
        self.status = Some("Đang chuẩn bị ảnh chào mừng…");
        self.key = Some(key.clone());
        self.next_serial = self.next_serial.saturating_add(1).max(1);
        if let Some(hit) = self.cache.take_matching(&key) {
            self.frame = Some(hit);
            self.status = None;
            return true;
        }
        if self.worker.is_none() {
            match worker::CoverWorker::spawn(WelcomeArtworkProvider) {
                Ok(worker) => self.worker = Some(worker),
                Err(_) => {
                    self.status = Some("Ảnh chào mừng không khả dụng trên terminal này.");
                    return true;
                }
            }
        }
        if let Some(worker) = &self.worker {
            worker.submit_with_protocol(
                key.clone(),
                aspect_fit_max_output(viewport, cell_pixel_size),
                protocol,
            );
        }
        true
    }

    pub(crate) fn poll(&mut self) -> bool {
        let (Some(worker), Some(key)) = (&self.worker, &self.key) else {
            return false;
        };
        let Some(result) = worker.try_poll(key, &mut self.cache, &mut self.ledger) else {
            return false;
        };
        match result {
            worker::WorkerResult::Ready(frame) => {
                self.frame = Some(frame);
                self.status = None;
            }
            worker::WorkerResult::Unavailable { .. } => {
                self.status = Some("Ảnh chào mừng không khả dụng; dùng biểu tượng thay thế.");
            }
        }
        true
    }

    pub(crate) fn active_sixel(
        &self,
        expected_viewport: ViewportRect,
    ) -> Option<crate::terminal::SixelOverlay<'_>> {
        let frame = self.frame.as_ref()?;
        if frame.viewport_rectangle != expected_viewport {
            return None;
        }
        Some(crate::terminal::SixelOverlay {
            meta: frame.overlay_meta(),
            payload: &frame.encoded_sixel,
        })
    }

    #[allow(dead_code)] // The star fallback remains visible; retain the status for future diagnostics.
    pub(crate) fn status(&self) -> Option<&'static str> {
        self.status
    }

    fn pause_display(&mut self) {
        if let Some(worker) = &self.worker {
            worker.cancel_all();
        }
        self.park_active_frame_in_cache();
        self.key = None;
        self.status = None;
    }

    fn park_active_frame_in_cache(&mut self) {
        if let Some(frame) = self.frame.take() {
            self.cache.park_display(frame, &mut self.ledger);
        }
    }

    pub(crate) fn clear(&mut self) {
        if let Some(worker) = &self.worker {
            worker.cancel_all();
        }
        self.clear_frame();
        self.key = None;
        self.status = None;
    }

    fn clear_frame(&mut self) {
        self.cache.clear(&mut self.ledger);
        if let Some(frame) = self.frame.take() {
            let _ = self.ledger.release_cache(frame.cache_weight);
            drop(frame);
        }
    }
}

impl Drop for WelcomeArtwork {
    fn drop(&mut self) {
        self.clear();
    }
}

fn welcome_request_key(
    viewport: ViewportRect,
    cell_pixel_size: CellPixelSize,
    matte_rgb: (u8, u8, u8),
    serial: u64,
) -> Option<CoverRequestKey> {
    use nt_application::volume_import::{GenerationId, SeriesId, VolumeId};
    let bytes = crate::screens::welcome_artwork_bytes();
    let series = SeriesId::parse("00000000000000000000000000000000").ok()?;
    let generation = GenerationId::parse("g0").ok()?;
    let volume = VolumeId::parse("00000000000000000000000000000000").ok()?;
    Some(CoverRequestKey {
        context: BookReadContext {
            workspace: crate::BookWorkspace {
                path: std::path::PathBuf::from("builtin://welcome-art"),
                series,
                generation,
            },
            volume,
            version: crate::BookVersion {
                epub_sha256: [0; 32],
                parser_version: "welcome-art-v1".to_owned(),
                mapping_version: [0; 32],
            },
        },
        image: BookImageId(0),
        source_sha256: worker::sha256_bytes(bytes),
        source_len: bytes.len(),
        viewport,
        cell_pixel_size,
        matte_rgb,
        serial,
    })
}

struct WelcomeArtworkProvider;

impl worker::CoverSourceProvider for WelcomeArtworkProvider {
    fn load_cover(&mut self, key: &CoverRequestKey) -> Result<CoverSource, CoverUnavailableReason> {
        CoverSource::new(
            key.context.clone(),
            key.image,
            None,
            "welcome-art.webp".to_owned(),
            "image/webp".to_owned(),
            crate::screens::welcome_artwork_bytes().to_vec(),
        )
        .map_err(|_| CoverUnavailableReason::SourceLimit)
    }
}

#[cfg(test)]
mod fallback_tests;
#[cfg(test)]
mod layout_tests;
#[cfg(test)]
mod lifecycle_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
#[path = "image_viewer/pipeline_tests.rs"]
mod viewer_pipeline_tests;

#[cfg(test)]
mod welcome_artwork_tests {
    use super::{CellPixelSize, ViewportRect, WelcomeArtwork};
    use std::time::Duration;
    use std::time::Instant;

    #[test]
    fn tc24_builtin_webp_runs_through_the_bounded_sixel_pipeline() {
        let viewport = ViewportRect::new(4, 5, 16, 8).expect("non-empty viewport");
        let pixels = CellPixelSize::new(8, 16).expect("non-zero cell size");
        let mut artwork = WelcomeArtwork::new();
        assert!(artwork.sync(Some(viewport), Some(pixels), (20, 19, 33)));

        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline && artwork.active_sixel(viewport).is_none() {
            artwork.poll();
            std::thread::sleep(Duration::from_millis(10));
        }

        let sixel = artwork
            .active_sixel(viewport)
            .expect("built-in WebP should encode as Sixel");
        assert!(!sixel.payload.is_empty());
        assert_eq!(sixel.meta.x, viewport.x());
        assert_eq!(sixel.meta.y, viewport.y());
        assert_eq!(sixel.meta.width, viewport.width());
        assert_eq!(sixel.meta.height, viewport.height());
        assert!(sixel.meta.draw_x >= viewport.x());
        assert!(sixel.meta.draw_y >= viewport.y());
        assert_eq!(
            sixel.meta.source_len,
            crate::screens::welcome_artwork_bytes().len()
        );
        assert_eq!(
            sixel.meta.source_sha256,
            super::worker::sha256_bytes(crate::screens::welcome_artwork_bytes())
        );
        assert!(artwork.sync(None, None, (20, 19, 33)));
        assert!(artwork.active_sixel(viewport).is_none());
        // Overlay hide preserves cache in ledger for instant reopen, while clear() returns to 0.
        assert!(artwork.ledger.cache_capacity > 0);
        assert!(artwork.sync(Some(viewport), Some(pixels), (20, 19, 33)));
        assert!(artwork.active_sixel(viewport).is_some());
        artwork.clear();
        assert_eq!(artwork.ledger.cache_capacity, 0);
    }

    #[test]
    fn tui_aud_03_aspect_fit_rounds_pixel_height_to_multiple_of_6() {
        let vp = ViewportRect::new(0, 0, 20, 11).unwrap();
        let cell = CellPixelSize::new(10, 20).unwrap();
        let fitted = super::aspect_fit_max_output(vp, cell);
        assert_eq!(fitted.height % 6, 0);
        assert!(fitted.width <= 200);
        assert!(fitted.height <= 220);
    }

    #[test]
    fn builtin_webp_encodes_with_kitty_graphics_protocol() {
        let viewport = ViewportRect::new(4, 5, 16, 8).expect("non-empty viewport");
        let pixels = CellPixelSize::new(10, 20).expect("non-zero cell size");
        let mut artwork = WelcomeArtwork::new();
        assert!(artwork.sync_with_protocol(
            Some(viewport),
            Some(pixels),
            super::ImageProtocol::Kitty,
            (20, 19, 33),
        ));

        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline && artwork.active_sixel(viewport).is_none() {
            artwork.poll();
            std::thread::sleep(Duration::from_millis(10));
        }

        let overlay = artwork
            .active_sixel(viewport)
            .expect("built-in WebP should encode as Kitty PNG");
        assert_eq!(overlay.meta.protocol, super::ImageProtocol::Kitty);
        assert!(
            overlay
                .payload
                .starts_with(b"\x1b_Ga=T,t=d,f=100,i=1,C=1,q=2")
        );
        artwork.clear();
        assert_eq!(artwork.ledger.cache_capacity, 0);
    }

    #[test]
    fn cover_controller_applies_unix_kitty_probe_cleanly() {
        let mut ctrl = super::CoverController::new(None);
        let now = Instant::now();
        ctrl.apply_unix_probe(
            super::UnixProbeOutcome {
                protocol: Some(super::ImageProtocol::Kitty),
                cell_pixel_size: CellPixelSize::new(10, 20),
                saw_da1: true,
            },
            now,
        );
        assert_eq!(ctrl.active_protocol(), Some(super::ImageProtocol::Kitty));
        assert_eq!(ctrl.cell_pixel_size(), CellPixelSize::new(10, 20));
    }
}
