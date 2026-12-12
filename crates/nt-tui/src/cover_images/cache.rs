// Bounded 16 MiB byte-weighted LRU Sixel frame cache for P02-T20-T006.
//
// Keys entries using `Eq + PartialEq` over context, image, source SHA-256,
// source length, viewport, and cell pixel size (`serial` excluded on lookup
// and refreshed on zero-copy retrieval), synchronizing every byte against
// `MemoryLedger.cache_capacity`.

use super::{
    CACHE_CAPACITY_LIMIT, CellPixelSize, CoverRequestKey, MAX_RGBA_BYTES, MAX_SIXEL_BYTES,
    MemoryLedger, ResourceLimitError, SixelFrame, ViewportRect,
};
use crate::book_reading::{BookImageId, BookReadContext};
use std::collections::VecDeque;

/// Identity key for cached `SixelFrame`s (all `CoverRequestKey` fields except monotonic `serial`).
#[allow(dead_code)]
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct CoverCacheKey {
    pub(crate) context: BookReadContext,
    pub(crate) image: BookImageId,
    pub(crate) source_sha256: [u8; 32],
    pub(crate) source_len: usize,
    pub(crate) viewport: ViewportRect,
    pub(crate) cell_pixel_size: CellPixelSize,
    pub(crate) matte_rgb: (u8, u8, u8),
}

impl CoverCacheKey {
    /// Extracts the cache identity from a full request key.
    #[allow(dead_code)]
    pub(crate) fn from_request(key: &CoverRequestKey) -> Self {
        Self {
            context: key.context.clone(),
            image: key.image,
            source_sha256: key.source_sha256,
            source_len: key.source_len,
            viewport: key.viewport,
            cell_pixel_size: key.cell_pixel_size,
            matte_rgb: key.matte_rgb,
        }
    }
}

/// Failures when admitting a `SixelFrame` into `CoverCache`.
#[allow(dead_code)]
#[derive(Debug, Eq, PartialEq)]
pub(crate) enum CacheInsertError {
    ExceedsCapacity { weight: usize, limit: usize },
    TamperedWeight { declared: usize, actual: usize },
    FrameBounds,
    Ledger(ResourceLimitError),
}

/// Fixed-budget LRU cache moving `SixelFrame` values without copying payloads.
#[allow(dead_code)]
#[derive(Debug, Default)]
pub(crate) struct CoverCache {
    entries: VecDeque<(CoverCacheKey, SixelFrame)>,
    total_bytes: usize,
}

impl CoverCache {
    #[allow(dead_code)]
    pub(crate) const fn new() -> Self {
        Self {
            entries: VecDeque::new(),
            total_bytes: 0,
        }
    }

    #[allow(dead_code)]
    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }

    #[allow(dead_code)]
    pub(crate) fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    #[allow(dead_code)]
    pub(crate) const fn total_bytes(&self) -> usize {
        self.total_bytes
    }

    #[allow(dead_code)]
    pub(crate) fn contains(&self, key: &CoverRequestKey) -> bool {
        let target = CoverCacheKey::from_request(key);
        self.entries.iter().any(|(k, _)| k == &target)
    }

    /// Admits `frame` into the LRU cache, evicting older entries if needed so
    /// `total_bytes <= CACHE_CAPACITY_LIMIT` and `ledger.cache_capacity` stays exact.
    #[allow(dead_code)]
    pub(crate) fn insert(
        &mut self,
        frame: SixelFrame,
        ledger: &mut MemoryLedger,
    ) -> Result<(), CacheInsertError> {
        if frame.encoded_sixel.capacity() > MAX_SIXEL_BYTES
            || frame.rgba_capacity() > MAX_RGBA_BYTES
        {
            return Err(CacheInsertError::FrameBounds);
        }
        let expected_weight = MemoryLedger::checked_cache_weight(
            frame.rgba_capacity(),
            frame.encoded_sixel.capacity(),
        )
        .map_err(|err| match err {
            ResourceLimitError::Exceeded => CacheInsertError::ExceedsCapacity {
                weight: frame
                    .rgba_capacity()
                    .saturating_add(frame.encoded_sixel.capacity()),
                limit: CACHE_CAPACITY_LIMIT,
            },
            other => CacheInsertError::Ledger(other),
        })?;
        if frame.cache_weight != expected_weight {
            return Err(CacheInsertError::TamperedWeight {
                declared: frame.cache_weight,
                actual: expected_weight,
            });
        }
        if expected_weight > CACHE_CAPACITY_LIMIT {
            return Err(CacheInsertError::ExceedsCapacity {
                weight: expected_weight,
                limit: CACHE_CAPACITY_LIMIT,
            });
        }

        self.remove_duplicate(&frame, ledger);
        self.admit_display(expected_weight, ledger)?;
        self.park_display(frame, ledger);
        Ok(())
    }

    pub(super) fn admit_display(
        &mut self,
        weight: usize,
        ledger: &mut MemoryLedger,
    ) -> Result<(), CacheInsertError> {
        // Reject if even evicting every inactive frame cannot fit the result.
        let active = ledger.cache_capacity - self.total_bytes;
        if active
            .checked_add(weight)
            .is_none_or(|sum| sum > CACHE_CAPACITY_LIMIT)
        {
            return Err(CacheInsertError::ExceedsCapacity {
                weight,
                limit: CACHE_CAPACITY_LIMIT,
            });
        }
        while ledger.cache_capacity + weight > CACHE_CAPACITY_LIMIT {
            let (_, evicted) = self
                .entries
                .pop_front()
                .expect("inactive cache can be evicted");
            self.drop_cached(evicted, ledger);
        }
        ledger.admit_cache(weight).map_err(CacheInsertError::Ledger)
    }

    /// Moves an already admitted display frame to the LRU without charging it again.
    pub(super) fn park_display(&mut self, frame: SixelFrame, ledger: &mut MemoryLedger) {
        self.remove_duplicate(&frame, ledger);
        let cache_key = CoverCacheKey::from_request(&frame.request_key);
        self.total_bytes += frame.cache_weight;
        self.entries.push_back((cache_key, frame));
    }

    fn remove_duplicate(&mut self, frame: &SixelFrame, ledger: &mut MemoryLedger) {
        let cache_key = CoverCacheKey::from_request(&frame.request_key);
        if let Some(pos) = self.entries.iter().position(|(key, _)| key == &cache_key)
            && let Some((_, old)) = self.entries.remove(pos)
        {
            self.drop_cached(old, ledger);
        }
    }

    fn drop_cached(&mut self, frame: SixelFrame, ledger: &mut MemoryLedger) {
        let weight = frame.cache_weight;
        drop(frame);
        self.total_bytes -= weight;
        ledger
            .release_cache(weight)
            .expect("cached frame was admitted");
    }

    /// Moves a matching cached frame to Ready without changing its admission.
    pub(crate) fn take_matching(&mut self, key: &CoverRequestKey) -> Option<SixelFrame> {
        let target = CoverCacheKey::from_request(key);
        let pos = self.entries.iter().position(|(k, _)| k == &target)?;
        let (_, mut frame) = self.entries.remove(pos)?;
        self.total_bytes = self.total_bytes.saturating_sub(frame.cache_weight);
        frame.request_key.serial = key.serial;
        Some(frame)
    }

    /// Removes all entries belonging to `context`, releasing their weights from `ledger`.
    #[allow(dead_code)]
    pub(crate) fn invalidate_context(
        &mut self,
        context: &BookReadContext,
        ledger: &mut MemoryLedger,
    ) -> usize {
        let mut removed = 0usize;
        let mut idx = 0usize;
        while idx < self.entries.len() {
            if &self.entries[idx].0.context == context {
                if let Some((_, evicted)) = self.entries.remove(idx) {
                    self.drop_cached(evicted, ledger);
                    removed += 1;
                }
            } else {
                idx += 1;
            }
        }
        removed
    }

    /// Evicts every cached frame and releases all bytes from `ledger.cache_capacity`.
    #[allow(dead_code)]
    pub(crate) fn clear(&mut self, ledger: &mut MemoryLedger) {
        while let Some((_, evicted)) = self.entries.pop_front() {
            self.drop_cached(evicted, ledger);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cover_images::{CoverDimensions, MIB, QuantizerStorage};
    use crate::{BookVersion, BookWorkspace};
    use nt_application::volume_import::{GenerationId, SeriesId, VolumeId};
    use std::path::PathBuf;

    fn hex32(tag: &str) -> String {
        let h = tag.bytes().fold(1u128, |acc, b| {
            acc.wrapping_mul(131).wrapping_add(u128::from(b))
        });
        format!("{h:032x}")
    }

    fn test_context(series: &str, vol: &str, generation: u64) -> BookReadContext {
        let gen_id = if generation == 0 {
            GenerationId::parse("g0").unwrap()
        } else {
            GenerationId::parse(format!("{generation:032x}")).unwrap()
        };
        BookReadContext {
            workspace: BookWorkspace {
                path: PathBuf::from("ws"),
                series: SeriesId::parse(hex32(series)).unwrap(),
                generation: gen_id,
            },
            volume: VolumeId::parse(hex32(vol)).unwrap(),
            version: BookVersion {
                epub_sha256: [3u8; 32],
                parser_version: "1".to_owned(),
                mapping_version: [4u8; 32],
            },
        }
    }

    fn make_frame(
        ctx: BookReadContext,
        image_id: usize,
        serial: u64,
        rgba_cap: usize,
        sixel_cap: usize,
    ) -> SixelFrame {
        let viewport = ViewportRect::new(0, 0, 20, 10).expect("viewport");
        let cell = CellPixelSize::new(8, 16).expect("cell");
        let mut encoded = Vec::new();
        encoded.try_reserve_exact(sixel_cap).expect("sixel reserve");
        encoded.extend_from_slice(b"\x1bPq#0;2;0;0;0#0~\x1b\\");
        assert_eq!(encoded.capacity(), sixel_cap);

        let key = CoverRequestKey {
            context: ctx,
            image: BookImageId(image_id),
            source_sha256: [image_id as u8; 32],
            source_len: 100 + image_id,
            viewport,
            cell_pixel_size: cell,
            matte_rgb: (0, 0, 0),
            serial,
        };
        let dims = CoverDimensions::new(16, 16);
        let quant = QuantizerStorage::for_dimensions(dims).expect("quant");
        SixelFrame::new(key, viewport, dims, encoded, rgba_cap, quant).expect("valid frame")
    }

    #[test]
    fn cache_enforces_16_mib_lru_eviction_and_updates_ledger() {
        let mut cache = CoverCache::new();
        let mut ledger = MemoryLedger::new();
        let ctx = test_context("s", "v1", 1);

        // Three 6 MiB frames: inserting the 3rd evicts frame 1 (6 + 6 + 6 > 16 MiB).
        let f1 = make_frame(ctx.clone(), 1, 1, 2 * MIB, 4 * MIB);
        let f2 = make_frame(ctx.clone(), 2, 2, 2 * MIB, 4 * MIB);
        let f3 = make_frame(ctx.clone(), 3, 3, 2 * MIB, 4 * MIB);

        cache.insert(f1, &mut ledger).expect("insert f1");
        cache.insert(f2, &mut ledger).expect("insert f2");
        assert_eq!(cache.len(), 2);
        assert_eq!(cache.total_bytes(), 12 * MIB);
        assert_eq!(ledger.cache_capacity, 12 * MIB);

        let key1 = CoverRequestKey {
            context: ctx.clone(),
            image: BookImageId(1),
            source_sha256: [1u8; 32],
            source_len: 101,
            viewport: ViewportRect::new(0, 0, 20, 10).unwrap(),
            cell_pixel_size: CellPixelSize::new(8, 16).unwrap(),
            matte_rgb: (0, 0, 0),
            serial: 99,
        };
        let key2 = CoverRequestKey {
            image: BookImageId(2),
            source_sha256: [2u8; 32],
            source_len: 102,
            ..key1.clone()
        };

        cache.insert(f3, &mut ledger).expect("insert f3 evicts f1");
        assert!(!cache.contains(&key1));
        assert!(cache.contains(&key2));
        assert_eq!(cache.len(), 2);
        assert_eq!(cache.total_bytes(), 12 * MIB);
        assert_eq!(ledger.cache_capacity, 12 * MIB);

        // Taking key2 with a newer serial keeps the frame admitted while it is displayed.
        let taken = cache
            .take_matching(&key2)
            .expect("hit despite serial change");
        assert_eq!(taken.request_key.serial, key2.serial);
        assert_eq!(cache.total_bytes(), 6 * MIB);
        assert_eq!(ledger.cache_capacity, 12 * MIB);
        cache.park_display(taken, &mut ledger);
        assert_eq!(cache.total_bytes(), 12 * MIB);
        assert_eq!(ledger.cache_capacity, 12 * MIB);

        cache.clear(&mut ledger);
        assert!(cache.is_empty());
        assert_eq!(cache.total_bytes(), 0);
        assert_eq!(ledger.cache_capacity, 0);
    }

    #[test]
    fn cache_rejects_tampered_or_oversized_frame_without_evicting_existing() {
        let mut cache = CoverCache::new();
        let mut ledger = MemoryLedger::new();
        let ctx = test_context("s", "v1", 1);

        let f1 = make_frame(ctx.clone(), 1, 1, 2 * MIB, 4 * MIB);
        cache.insert(f1, &mut ledger).expect("insert f1");

        // Tamper declared cache_weight -> must reject without mutating f1.
        let mut tampered = make_frame(ctx.clone(), 2, 2, 2 * MIB, 2 * MIB);
        tampered.cache_weight = 123;
        assert_eq!(
            cache.insert(tampered, &mut ledger),
            Err(CacheInsertError::TamperedWeight {
                declared: 123,
                actual: 4 * MIB,
            })
        );
        assert_eq!(cache.len(), 1);
        assert_eq!(cache.total_bytes(), 6 * MIB);
        assert_eq!(ledger.cache_capacity, 6 * MIB);

        // Invalidate context clears matching entries.
        let other = test_context("s", "v2", 1);
        let f2 = make_frame(other, 9, 5, MIB, MIB);
        cache.insert(f2, &mut ledger).expect("insert other ctx");
        assert_eq!(cache.invalidate_context(&ctx, &mut ledger), 1);
        assert_eq!(cache.len(), 1);
        assert_eq!(ledger.cache_capacity, 2 * MIB);
        cache.clear(&mut ledger);
        assert_eq!(ledger.cache_capacity, 0);
    }

    #[test]
    fn cache_replace_promotes_mru_and_external_ledger_shortfall_rejects_atomically() {
        let mut cache = CoverCache::new();
        let mut ledger = MemoryLedger::new();
        let ctx = test_context("s", "v1", 1);

        let f1 = make_frame(ctx.clone(), 1, 1, 2 * MIB, 4 * MIB);
        let f2 = make_frame(ctx.clone(), 2, 2, 2 * MIB, 4 * MIB);
        cache.insert(f1, &mut ledger).expect("insert f1");
        cache.insert(f2, &mut ledger).expect("insert f2");

        // Replacing f1 updates its weight (6 MiB -> 4 MiB) and promotes f1 to MRU tail,
        // so the subsequent 8 MiB insert evicts f2 (now LRU) rather than f1.
        let f1_replacement = make_frame(ctx.clone(), 1, 10, 2 * MIB, 2 * MIB);
        cache
            .insert(f1_replacement, &mut ledger)
            .expect("replace f1");
        assert_eq!(cache.total_bytes(), 10 * MIB);
        assert_eq!(ledger.cache_capacity, 10 * MIB);

        let f3 = make_frame(ctx.clone(), 3, 11, 4 * MIB, 4 * MIB);
        cache
            .insert(f3, &mut ledger)
            .expect("insert f3 evicts LRU f2");
        let key1 = make_frame(ctx.clone(), 1, 99, MIB, MIB).request_key;
        let key2 = make_frame(ctx.clone(), 2, 99, MIB, MIB).request_key;
        let key3 = make_frame(ctx, 3, 99, MIB, MIB).request_key;
        assert!(cache.contains(&key1));
        assert!(!cache.contains(&key2));
        assert!(cache.contains(&key3));
        assert_eq!(cache.total_bytes(), 12 * MIB);
        assert_eq!(ledger.cache_capacity, 12 * MIB);

        // Keep inactive entries when the active share makes admission impossible.
        cache.clear(&mut ledger);
        ledger.admit_cache(12 * MIB).expect("external cache share");
        let existing = make_frame(test_context("s", "v3", 1), 7, 1, MIB, MIB);
        cache.insert(existing, &mut ledger).expect("fits in 14 MiB");
        let too_large = make_frame(test_context("s", "v4", 1), 8, 2, 2 * MIB, 3 * MIB);
        let err = cache
            .insert(too_large, &mut ledger)
            .expect_err("must reject when external ledger leaves < 5 MiB");
        assert_eq!(
            err,
            CacheInsertError::ExceedsCapacity {
                weight: 5 * MIB,
                limit: CACHE_CAPACITY_LIMIT,
            }
        );
        assert_eq!(cache.len(), 1);
        assert_eq!(cache.total_bytes(), 2 * MIB);
        assert_eq!(ledger.cache_capacity, 14 * MIB);
        cache.clear(&mut ledger);
        ledger.release_cache(12 * MIB).expect("cleanup external");
    }
}
