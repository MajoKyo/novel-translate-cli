// Single-thread asynchronous cover worker with identity-only replaceable
// pending slot and strict stale-result rejection for P02-T20-T006.

use super::cache::CoverCache;
use super::decoder::decode_cover_source;
use super::encoder::{encode_kitty_frame, encode_sixel_frame};
use super::{
    CoverDimensions, CoverRequestKey, CoverSource, CoverUnavailableReason, ImageProtocol,
    MemoryLedger, SOURCE_CAPACITY_LIMIT, SixelFrame,
};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};

/// Source reader boundary executed only on the worker when a request becomes active.
#[allow(dead_code)]
pub(crate) trait CoverSourceProvider: Send {
    fn load_cover(&mut self, key: &CoverRequestKey) -> Result<CoverSource, CoverUnavailableReason>;
}

/// Completed output emitted by the worker for a matching `CoverRequestKey`.
#[allow(dead_code)]
#[derive(Debug, Eq, PartialEq)]
pub(crate) enum WorkerResult {
    Ready(SixelFrame),
    Unavailable {
        key: CoverRequestKey,
        reason: CoverUnavailableReason,
    },
}

impl WorkerResult {
    #[allow(dead_code)]
    pub(crate) fn request_key(&self) -> &CoverRequestKey {
        match self {
            Self::Ready(frame) => &frame.request_key,
            Self::Unavailable { key, .. } => key,
        }
    }
}

/// Replaceable unstarted slot holding strictly identity/output bounds (zero image bytes).
struct PendingRequest {
    key: CoverRequestKey,
    max_output: CoverDimensions,
    protocol: ImageProtocol,
}

struct WorkerShared {
    latest_key: Option<CoverRequestKey>,
    pending: Option<PendingRequest>,
    completed: Option<WorkerResult>,
    ledger: MemoryLedger,
    shutdown: bool,
}

impl WorkerShared {
    fn release_completed_weight(&mut self, weight: usize) {
        self.ledger
            .release_worker(weight)
            .expect("completed Sixel was reserved by encoder");
    }

    fn discard_completed(&mut self) {
        if let Some(WorkerResult::Ready(frame)) = self.completed.take() {
            let weight = frame.encoded_sixel.capacity();
            drop(frame);
            self.release_completed_weight(weight);
        }
    }
}

/// Non-blocking single-worker pipeline for cover decoding and Sixel encoding.
#[allow(dead_code)]
pub(crate) struct CoverWorker {
    shared: Arc<(Mutex<WorkerShared>, Condvar)>,
    handle: Option<JoinHandle<()>>,
}

impl CoverWorker {
    #[allow(dead_code)]
    pub(crate) fn spawn<P: CoverSourceProvider + 'static>(
        mut provider: P,
    ) -> std::io::Result<Self> {
        let shared = Arc::new((
            Mutex::new(WorkerShared {
                latest_key: None,
                pending: None,
                completed: None,
                ledger: MemoryLedger::new(),
                shutdown: false,
            }),
            Condvar::new(),
        ));
        let thread_shared = Arc::clone(&shared);
        let handle = thread::Builder::new()
            .name("nt-cover-worker".to_owned())
            .spawn(move || worker_loop(&thread_shared, &mut provider))?;
        Ok(Self {
            shared,
            handle: Some(handle),
        })
    }

    /// Replaces any unstarted pending identity and marks `key` as the sole current target.
    #[allow(dead_code)]
    pub(crate) fn submit(&self, key: CoverRequestKey, max_output: CoverDimensions) {
        self.submit_with_protocol(key, max_output, ImageProtocol::Sixel);
    }

    pub(crate) fn submit_with_protocol(
        &self,
        key: CoverRequestKey,
        max_output: CoverDimensions,
        protocol: ImageProtocol,
    ) {
        let (lock, cvar) = &*self.shared;
        let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        guard.latest_key = Some(key.clone());
        guard.pending = Some(PendingRequest {
            key,
            max_output,
            protocol,
        });
        guard.discard_completed();
        cvar.notify_one();
    }

    /// Cancels all pending and completed work and rejects in-flight worker completion.
    #[allow(dead_code)]
    pub(crate) fn cancel_all(&self) {
        let (lock, cvar) = &*self.shared;
        let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        guard.latest_key = None;
        guard.pending = None;
        guard.discard_completed();
        cvar.notify_one();
    }

    /// Moves a current result directly from the worker reservation into display admission.
    pub(crate) fn try_poll(
        &self,
        expected_key: &CoverRequestKey,
        cache: &mut CoverCache,
        display_ledger: &mut MemoryLedger,
    ) -> Option<WorkerResult> {
        let (lock, _) = &*self.shared;
        let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        if !guard
            .latest_key
            .as_ref()
            .is_some_and(|key| key.matches(expected_key))
            || !guard
                .completed
                .as_ref()
                .is_some_and(|result| result.request_key().matches(expected_key))
        {
            return None;
        }
        let result = guard.completed.take()?;
        if let WorkerResult::Ready(frame) = result {
            let worker_weight = frame.encoded_sixel.capacity();
            if cache
                .admit_display(frame.cache_weight, display_ledger)
                .is_err()
            {
                drop(frame);
                guard.release_completed_weight(worker_weight);
                return Some(WorkerResult::Unavailable {
                    key: expected_key.clone(),
                    reason: CoverUnavailableReason::WorkerLimit,
                });
            }
            guard.release_completed_weight(worker_weight);
            Some(WorkerResult::Ready(frame))
        } else {
            Some(result)
        }
    }

    #[cfg(test)]
    pub(super) fn pending_frame_admission(&self) -> Option<(usize, MemoryLedger)> {
        let guard = self.shared.0.lock().unwrap_or_else(|e| e.into_inner());
        let WorkerResult::Ready(frame) = guard.completed.as_ref()? else {
            return None;
        };
        Some((frame.encoded_sixel.capacity(), guard.ledger))
    }

    #[allow(dead_code)]
    pub(crate) fn ledger_snapshot(&self) -> MemoryLedger {
        let (lock, _) = &*self.shared;
        let guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        guard.ledger
    }
}

impl Drop for CoverWorker {
    fn drop(&mut self) {
        let (lock, cvar) = &*self.shared;
        {
            let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
            guard.shutdown = true;
            guard.latest_key = None;
            guard.pending = None;
            guard.discard_completed();
            cvar.notify_one();
        }
        // A provider or decoder can be inside a synchronous call that cannot
        // observe `shutdown` until it returns. Detach instead of joining so
        // leaving the TUI never waits for that in-flight operation. The worker
        // owns its shared state and exits after the call returns and observes
        // the shutdown flag.
        drop(self.handle.take());
    }
}

fn worker_loop<P: CoverSourceProvider>(shared: &(Mutex<WorkerShared>, Condvar), provider: &mut P) {
    let (lock, cvar) = shared;
    loop {
        let job = {
            let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
            while !guard.shutdown && guard.pending.is_none() {
                guard = cvar.wait(guard).unwrap_or_else(|e| e.into_inner());
            }
            if guard.shutdown {
                return;
            }
            guard.pending.take()
        };

        let Some(PendingRequest {
            key,
            max_output,
            protocol,
        }) = job
        else {
            continue;
        };
        process_job(shared, provider, key, max_output, protocol);
    }
}

fn is_current(shared: &(Mutex<WorkerShared>, Condvar), key: &CoverRequestKey) -> bool {
    let (lock, _) = shared;
    let guard = lock.lock().unwrap_or_else(|e| e.into_inner());
    !guard.shutdown && guard.latest_key.as_ref().is_some_and(|k| k.matches(key))
}

fn sync_ledger(shared: &(Mutex<WorkerShared>, Condvar), ledger: MemoryLedger) {
    let (lock, _) = shared;
    let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
    guard.ledger = ledger;
}

fn publish_unavailable(
    shared: &(Mutex<WorkerShared>, Condvar),
    key: CoverRequestKey,
    reason: CoverUnavailableReason,
) {
    let (lock, _) = shared;
    let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
    if !guard.shutdown && guard.latest_key.as_ref().is_some_and(|k| k.matches(&key)) {
        guard.completed = Some(WorkerResult::Unavailable { key, reason });
    }
}

fn process_job<P: CoverSourceProvider>(
    shared: &(Mutex<WorkerShared>, Condvar),
    provider: &mut P,
    key: CoverRequestKey,
    max_output: CoverDimensions,
    protocol: ImageProtocol,
) {
    let mut local_ledger = MemoryLedger::new();
    {
        let (lock, _) = shared;
        let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        if guard.shutdown
            || !guard
                .latest_key
                .as_ref()
                .is_some_and(|current| current.matches(&key))
        {
            return;
        }
        local_ledger
            .set_source_capacity(SOURCE_CAPACITY_LIMIT)
            .expect("source limit fits the ledger");
        guard.discard_completed();
        guard.ledger = local_ledger;
    }
    let source = match provider.load_cover(&key) {
        Ok(src) => src,
        Err(reason) => {
            sync_ledger(shared, MemoryLedger::new());
            publish_unavailable(shared, key, reason);
            return;
        }
    };

    if source.context() != &key.context
        || source.image() != key.image
        || source.bytes().len() != key.source_len
        || sha256_bytes(source.bytes()) != key.source_sha256
    {
        drop(source);
        sync_ledger(shared, MemoryLedger::new());
        publish_unavailable(shared, key, CoverUnavailableReason::InvalidSource);
        return;
    }

    let source_capacity = source.bytes.capacity();
    if local_ledger.set_source_capacity(source_capacity).is_err() {
        drop(source);
        sync_ledger(shared, MemoryLedger::new());
        publish_unavailable(shared, key, CoverUnavailableReason::SourceLimit);
        return;
    }
    sync_ledger(shared, local_ledger);

    let decode_res = decode_cover_source(&source, max_output, &mut local_ledger);
    drop(source);
    let _ = local_ledger.set_source_capacity(0);
    sync_ledger(shared, local_ledger);

    let mut decoded = match decode_res {
        Ok(outcome) => outcome.decoded,
        Err(err) => {
            sync_ledger(shared, MemoryLedger::new());
            publish_unavailable(shared, key, err.unavailable_reason());
            return;
        }
    };

    let rgba_cap = decoded.rgba.capacity();
    let freed_scratch = decoded.worker_reservation.saturating_sub(rgba_cap);
    if freed_scratch > 0 {
        let _ = local_ledger.release_worker(freed_scratch);
    }
    decoded.worker_reservation = rgba_cap;
    sync_ledger(shared, local_ledger);

    if !is_current(shared, &key) {
        drop(decoded);
        let _ = local_ledger.release_worker(rgba_cap);
        sync_ledger(shared, local_ledger);
        return;
    }

    let encode_res = match protocol {
        ImageProtocol::Sixel => {
            encode_sixel_frame(key.clone(), key.viewport, &decoded, &mut local_ledger)
        }
        ImageProtocol::Kitty => {
            encode_kitty_frame(key.clone(), key.viewport, &decoded, &mut local_ledger)
        }
    };
    drop(decoded);
    let _ = local_ledger.release_worker(rgba_cap);

    let outcome = match encode_res {
        Ok(outcome) => outcome,
        Err(err) => {
            sync_ledger(shared, local_ledger);
            publish_unavailable(shared, key, err.unavailable_reason());
            return;
        }
    };

    let (lock, _) = shared;
    let mut guard = lock.lock().unwrap_or_else(|e| e.into_inner());
    if !guard.shutdown && guard.latest_key.as_ref().is_some_and(|k| k.matches(&key)) {
        guard.completed = Some(WorkerResult::Ready(outcome.frame));
    } else {
        drop(outcome.frame);
        local_ledger = MemoryLedger::new();
    }
    guard.ledger = local_ledger;
}

pub(crate) fn sha256_bytes(data: &[u8]) -> [u8; 32] {
    const K: [u32; 64] = [
        0x428a_2f98,
        0x7137_4491,
        0xb5c0_fbcf,
        0xe9b5_dba5,
        0x3956_c25b,
        0x59f1_11f1,
        0x923f_82a4,
        0xab1c_5ed5,
        0xd807_aa98,
        0x1283_5b01,
        0x2431_85be,
        0x550c_7dc3,
        0x72be_5d74,
        0x80de_b1fe,
        0x9bdc_06a7,
        0xc19b_f174,
        0xe49b_69c1,
        0xefbe_4786,
        0x0fc1_9dc6,
        0x240c_a1cc,
        0x2de9_2c6f,
        0x4a74_84aa,
        0x5cb0_a9dc,
        0x76f9_88da,
        0x983e_5152,
        0xa831_c66d,
        0xb003_27c8,
        0xbf59_7fc7,
        0xc6e0_0bf3,
        0xd5a7_9147,
        0x06ca_6351,
        0x1429_2967,
        0x27b7_0a85,
        0x2e1b_2138,
        0x4d2c_6dfc,
        0x5338_0d13,
        0x650a_7354,
        0x766a_0abb,
        0x81c2_c92e,
        0x9272_2c85,
        0xa2bf_e8a1,
        0xa81a_664b,
        0xc24b_8b70,
        0xc76c_51a3,
        0xd192_e819,
        0xd699_0624,
        0xf40e_3585,
        0x106a_a070,
        0x19a4_c116,
        0x1e37_6c08,
        0x2748_774c,
        0x34b0_bcb5,
        0x391c_0cb3,
        0x4ed8_aa4a,
        0x5b9c_ca4f,
        0x682e_6ff3,
        0x748f_82ee,
        0x78a5_636f,
        0x84c8_7814,
        0x8cc7_0208,
        0x90be_fffa,
        0xa450_6ceb,
        0xbef9_a3f7,
        0xc671_78f2,
    ];

    let mut state: [u32; 8] = [
        0x6a09_e667,
        0xbb67_ae85,
        0x3c6e_f372,
        0xa54f_f53a,
        0x510e_527f,
        0x9b05_688c,
        0x1f83_d9ab,
        0x5be0_cd19,
    ];

    let bit_len = (data.len() as u64).wrapping_mul(8);
    let full_blocks = data.len() / 64;
    let mut w = [0u32; 64];

    for block_idx in 0..full_blocks {
        let block = &data[block_idx * 64..(block_idx + 1) * 64];
        compress_block(&mut state, block, &mut w, &K);
    }

    let rem = &data[full_blocks * 64..];
    let mut tail = [0u8; 128];
    tail[..rem.len()].copy_from_slice(rem);
    tail[rem.len()] = 0x80;
    let total_tail_bytes = if rem.len() < 56 { 64 } else { 128 };
    tail[total_tail_bytes - 8..total_tail_bytes].copy_from_slice(&bit_len.to_be_bytes());

    compress_block(&mut state, &tail[..64], &mut w, &K);
    if total_tail_bytes == 128 {
        compress_block(&mut state, &tail[64..128], &mut w, &K);
    }

    let mut out = [0u8; 32];
    for (idx, word) in state.iter().enumerate() {
        out[idx * 4..(idx + 1) * 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}

fn compress_block(state: &mut [u32; 8], block: &[u8], w: &mut [u32; 64], k: &[u32; 64]) {
    for (i, chunk) in block.as_chunks::<4>().0.iter().enumerate() {
        w[i] = u32::from_be_bytes(*chunk);
    }
    for i in 16..64 {
        let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
        let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
        w[i] = w[i - 16]
            .wrapping_add(s0)
            .wrapping_add(w[i - 7])
            .wrapping_add(s1);
    }

    let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = *state;
    for i in 0..64 {
        let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
        let ch = (e & f) ^ ((!e) & g);
        let temp1 = h
            .wrapping_add(s1)
            .wrapping_add(ch)
            .wrapping_add(k[i])
            .wrapping_add(w[i]);
        let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
        let maj = (a & b) ^ (a & c) ^ (b & c);
        let temp2 = s0.wrapping_add(maj);

        h = g;
        g = f;
        f = e;
        e = d.wrapping_add(temp1);
        d = c;
        c = b;
        b = a;
        a = temp1.wrapping_add(temp2);
    }

    state[0] = state[0].wrapping_add(a);
    state[1] = state[1].wrapping_add(b);
    state[2] = state[2].wrapping_add(c);
    state[3] = state[3].wrapping_add(d);
    state[4] = state[4].wrapping_add(e);
    state[5] = state[5].wrapping_add(f);
    state[6] = state[6].wrapping_add(g);
    state[7] = state[7].wrapping_add(h);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::book_reading::{BookImageId, BookReadContext};
    use crate::cover_images::{CellPixelSize, PROTOCOL_CAPACITY, ViewportRect};
    use crate::{BookVersion, BookWorkspace};
    use nt_application::volume_import::{GenerationId, SeriesId, VolumeId};
    use std::path::PathBuf;
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    fn test_context(vol: &str) -> BookReadContext {
        let h = vol.bytes().fold(1u128, |acc, b| {
            acc.wrapping_mul(131).wrapping_add(u128::from(b))
        });
        BookReadContext {
            workspace: BookWorkspace {
                path: PathBuf::from("ws-worker"),
                series: SeriesId::parse("11111111111111111111111111111111").unwrap(),
                generation: GenerationId::parse("g0").unwrap(),
            },
            volume: VolumeId::parse(format!("{h:032x}")).unwrap(),
            version: BookVersion {
                epub_sha256: [7u8; 32],
                parser_version: "1".to_owned(),
                mapping_version: [8u8; 32],
            },
        }
    }

    fn minimal_svg_cover(color: &str) -> Vec<u8> {
        format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"16\" height=\"12\" viewBox=\"0 0 16 12\"><rect width=\"16\" height=\"12\" fill=\"{color}\"/></svg>"
        )
        .into_bytes()
    }

    fn make_key(
        ctx: BookReadContext,
        image: usize,
        serial: u64,
        bytes: &[u8],
    ) -> (CoverRequestKey, ViewportRect) {
        let viewport = ViewportRect::new(1, 1, 20, 10).unwrap();
        let cell = CellPixelSize::new(8, 16).unwrap();
        let key = CoverRequestKey {
            context: ctx,
            image: BookImageId(image),
            source_sha256: sha256_bytes(bytes),
            source_len: bytes.len(),
            viewport,
            cell_pixel_size: cell,
            matte_rgb: (0, 0, 0),
            serial,
        };
        (key, viewport)
    }

    struct BarrierProvider {
        entered_a_tx: mpsc::Sender<()>,
        release_a_rx: mpsc::Receiver<()>,
        load_log_tx: mpsc::Sender<(usize, u64)>,
        svg_a: Vec<u8>,
        svg_c: Vec<u8>,
    }

    impl CoverSourceProvider for BarrierProvider {
        fn load_cover(
            &mut self,
            key: &CoverRequestKey,
        ) -> Result<CoverSource, CoverUnavailableReason> {
            let _ = self.load_log_tx.send((key.image.0, key.serial));
            if key.serial == 1 {
                let _ = self.entered_a_tx.send(());
                let _ = self.release_a_rx.recv_timeout(Duration::from_secs(5));
            }
            let bytes = if key.image.0 == 1 {
                self.svg_a.clone()
            } else {
                self.svg_c.clone()
            };
            CoverSource::new(
                key.context.clone(),
                key.image,
                None,
                format!("cover-{}.svg", key.image.0),
                "image/svg+xml".to_owned(),
                bytes,
            )
            .map_err(|_| CoverUnavailableReason::SourceLimit)
        }
    }

    fn poll(worker: &CoverWorker, key: &CoverRequestKey) -> Option<WorkerResult> {
        worker.try_poll(key, &mut CoverCache::new(), &mut MemoryLedger::new())
    }

    fn wait_for_poll(worker: &CoverWorker, key: &CoverRequestKey) -> WorkerResult {
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            if let Some(res) = poll(worker, key) {
                return res;
            }
            thread::sleep(Duration::from_millis(5));
        }
        panic!(
            "timed out waiting for worker result on serial {}",
            key.serial
        );
    }

    #[test]
    fn worker_replaces_pending_identity_rejects_stale_a_and_completes_c() {
        let svg_a = minimal_svg_cover("#ff0000");
        let svg_b = minimal_svg_cover("#00ff00");
        let svg_c = minimal_svg_cover("#0000ff");

        let (entered_a_tx, entered_a_rx) = mpsc::channel();
        let (release_a_tx, release_a_rx) = mpsc::channel();
        let (load_log_tx, load_log_rx) = mpsc::channel();

        let provider = BarrierProvider {
            entered_a_tx,
            release_a_rx,
            load_log_tx,
            svg_a: svg_a.clone(),
            svg_c: svg_c.clone(),
        };
        let worker = CoverWorker::spawn(provider).expect("spawn worker");
        let max_out = CoverDimensions::new(64, 64);

        let (key_a, _) = make_key(test_context("vA"), 1, 1, &svg_a);
        let (key_b, _) = make_key(test_context("vB"), 2, 2, &svg_b);
        let (key_c, _) = make_key(test_context("vC"), 3, 3, &svg_c);

        // Submit A and wait until worker enters provider barrier on A.
        worker.submit(key_a.clone(), max_out);
        entered_a_rx
            .recv_timeout(Duration::from_secs(5))
            .expect("worker entered A");

        // While A is blocked in provider, submit B then C without blocking UI caller.
        // Single identity-only pending slot replaces B with C cleanly.
        worker.submit(key_b.clone(), max_out);
        worker.submit(key_c.clone(), max_out);
        assert!(poll(&worker, &key_a).is_none());

        // Release A: A finishes decode/encode inside worker, detects stale key != C, discards A,
        // and advances straight to C (never loading B).
        release_a_tx.send(()).expect("release A");

        let res_c = wait_for_poll(&worker, &key_c);
        match res_c {
            WorkerResult::Ready(frame) => {
                assert_eq!(frame.request_key, key_c);
                assert!(frame.encoded_sixel.starts_with(b"\x1bP0;1q"));
                assert!(frame.encoded_sixel.ends_with(b"\x1b\\"));
            }
            other => panic!("expected Ready(C), got {other:?}"),
        }

        // Stale key A and replaced key B must never poll successfully.
        assert!(poll(&worker, &key_a).is_none());
        assert!(poll(&worker, &key_b).is_none());

        // Verify load log saw ONLY A(1) then C(3) — never B(2).
        let loads: Vec<(usize, u64)> = load_log_rx.try_iter().collect();
        assert_eq!(loads, vec![(1, 1), (3, 3)]);

        // Idle ledger must have zero held source or worker bytes.
        let ledger = worker.ledger_snapshot();
        assert_eq!(ledger.source_capacity, 0);
        assert_eq!(ledger.worker_reserved, 0);
        assert_eq!(ledger.task_total, PROTOCOL_CAPACITY);
    }

    #[test]
    fn worker_rejects_mismatched_sha256_and_supports_cancel_all() {
        struct StaticProvider(Vec<u8>);
        impl CoverSourceProvider for StaticProvider {
            fn load_cover(
                &mut self,
                key: &CoverRequestKey,
            ) -> Result<CoverSource, CoverUnavailableReason> {
                CoverSource::new(
                    key.context.clone(),
                    key.image,
                    None,
                    "bad.svg".to_owned(),
                    "image/svg+xml".to_owned(),
                    self.0.clone(),
                )
                .map_err(|_| CoverUnavailableReason::SourceLimit)
            }
        }

        let svg = minimal_svg_cover("#123456");
        let worker = CoverWorker::spawn(StaticProvider(svg.clone())).expect("spawn");
        let (mut bad_key, _) = make_key(test_context("v1"), 1, 1, &svg);
        bad_key.source_sha256[0] ^= 0xff;

        worker.submit(bad_key.clone(), CoverDimensions::new(64, 64));
        let res = wait_for_poll(&worker, &bad_key);
        assert_eq!(
            res,
            WorkerResult::Unavailable {
                key: bad_key.clone(),
                reason: CoverUnavailableReason::InvalidSource,
            }
        );

        let (good_key, _) = make_key(test_context("v2"), 2, 2, &svg);
        worker.submit(good_key.clone(), CoverDimensions::new(64, 64));
        worker.cancel_all();
        thread::sleep(Duration::from_millis(50));
        assert!(poll(&worker, &good_key).is_none());
        let ledger = worker.ledger_snapshot();
        assert_eq!(ledger.source_capacity, 0);
        assert_eq!(ledger.worker_reserved, 0);
    }

    #[test]
    fn sha256_matches_nist_abc_vector() {
        let digest = sha256_bytes(b"abc");
        assert_eq!(
            digest,
            [
                0xba, 0x78, 0x16, 0xbf, 0x8f, 0x01, 0xcf, 0xea, 0x41, 0x41, 0x40, 0xde, 0x5d, 0xae,
                0x22, 0x23, 0xb0, 0x03, 0x61, 0xa3, 0x96, 0x17, 0x7a, 0x9c, 0xb4, 0x10, 0xff, 0x61,
                0xf2, 0x00, 0x15, 0xad,
            ]
        );
    }

    #[test]
    fn worker_decodes_real_png_cover_end_to_end_and_joins_on_drop() {
        struct PngProvider(Vec<u8>);
        impl CoverSourceProvider for PngProvider {
            fn load_cover(
                &mut self,
                key: &CoverRequestKey,
            ) -> Result<CoverSource, CoverUnavailableReason> {
                CoverSource::new(
                    key.context.clone(),
                    key.image,
                    None,
                    "cover.png".to_owned(),
                    "image/png".to_owned(),
                    self.0.clone(),
                )
                .map_err(|_| CoverUnavailableReason::SourceLimit)
            }
        }

        let mut png_bytes = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut png_bytes, 8, 8);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            let mut writer = enc.write_header().expect("png header");
            let mut pixels = Vec::with_capacity(8 * 8 * 4);
            for y in 0..8 {
                for x in 0..8 {
                    let pixel = match (x < 4, y < 4) {
                        (true, true) => [255, 0, 0, 255],
                        (false, true) => [0, 255, 0, 255],
                        (true, false) => [0, 0, 255, 255],
                        (false, false) => [255, 255, 0, 255],
                    };
                    pixels.extend_from_slice(&pixel);
                }
            }
            writer.write_image_data(&pixels).expect("write png pixels");
        }

        let (key, viewport) = make_key(test_context("v-png"), 11, 5, &png_bytes);
        let worker = CoverWorker::spawn(PngProvider(png_bytes)).expect("spawn png worker");
        worker.submit(key.clone(), CoverDimensions::new(64, 64));

        match wait_for_poll(&worker, &key) {
            WorkerResult::Ready(frame) => {
                assert_eq!(frame.request_key, key);
                assert_eq!(frame.viewport_rectangle, viewport);
                assert!(frame.encoded_sixel.starts_with(b"\x1bP0;1q\"1;1;8;8"));
                assert!(frame.encoded_sixel.ends_with(b"\x1b\\"));
                assert_eq!(frame.quantizer_storage.pixel_index_capacity, 64);
            }
            other => panic!("expected Ready PNG SixelFrame, got {other:?}"),
        }

        let ledger = worker.ledger_snapshot();
        assert_eq!(ledger.source_capacity, 0);
        assert_eq!(ledger.worker_reserved, 0);
        drop(worker);
    }
}
