// SPDX-License-Identifier: GPL-3.0-or-later

//! Stateful `NativeAdreno ABI v2` session adapter over a [`KgslBackend`].
//!
//! Enforces per-client BO ownership, aperture/bounds validation, queue lifetimes,
//! fence ordering, and `SharedStatus` seqlock updates before forwarding decoded
//! Method 5 (`Submit` / `SubmitScoped`) and Method 21 (`SubmitManifestFlex`)
//! payloads to a KGSL device implementation.

use std::collections::BTreeMap;
use std::io;
use std::os::fd::{BorrowedFd, OwnedFd, RawFd};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use crate::native_adreno::{
    self, AbiBoAlloc, AbiBoImport, AbiBoMap, AbiDeviceInfo, AbiParams, AbiWaitFence, Access, Ib, ScopedImport,
    SharedStatus, Submit, MAP_FLAG_REQUIRE_UNCACHED, PAGE_BYTES, STATUS_PAGE_MAGIC, STATUS_PAGE_VERSION,
};
use crate::{rotblit, rotblit_words};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BackendStatus {
    pub faults: u64,
    pub suspends: u64,
    pub fault_epoch: u32,
    pub recovery_epoch: u32,
    pub flags: u32,
}

/// How a fence's wait can run without the session's lock ([`NativeAdrenoSession::wait_fence_shared`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FenceWaiter {
    /// The fence has retired.
    Retired,
    /// Only [`KgslBackend::wait_fence`], under the lock.
    Locked,
    /// KGSL context `context_id` reaching `timestamp` on the device `fd`, which lives as long as the backend.
    Kgsl { fd: RawFd, context_id: u32, timestamp: u32 },
}

/// Host KGSL operations backing a [`NativeAdrenoSession`].
pub trait KgslBackend {
    fn device_info(&self) -> AbiDeviceInfo;
    fn params(&self) -> AbiParams;
    fn alloc_bo(&mut self, req: AbiBoAlloc) -> io::Result<u64>;
    fn import_bo(&mut self, req: AbiBoImport) -> io::Result<u64>;
    /// Import an Android `dma-buf` fd received over `SCM_RIGHTS`, returning `(backend_handle, gpuaddr)`.
    fn import_dmabuf_fd(&mut self, _fd: RawFd, _req: AbiBoImport) -> io::Result<(u64, u64)> {
        Err(io::Error::new(io::ErrorKind::Unsupported, "dma-buf fd import not supported by backend"))
    }
    /// Retain a shared IOSurface backing range until the buffer is freed.
    fn import_surface(&mut self, _fd: BorrowedFd<'_>, _offset: u64, _bytes: u64) -> io::Result<u64> {
        Err(io::Error::new(io::ErrorKind::Unsupported, "IOSurface fd import not supported by backend"))
    }
    fn map_bo(&mut self, backend_handle: u64, req: AbiBoMap) -> io::Result<u64>;
    fn cpu_backing(&self, _backend_handle: u64) -> io::Result<(OwnedFd, u64)> {
        Err(io::Error::new(io::ErrorKind::Unsupported, "CPU backing unavailable"))
    }
    fn free_bo(&mut self, backend_handle: u64) -> io::Result<()>;
    fn create_queue(&mut self) -> io::Result<u64>;
    fn close_queue(&mut self, backend_queue: u64) -> io::Result<()>;
    fn submit_ibs(&mut self, backend_queue: u64, ibs: &[Ib], wait_fence: u64) -> io::Result<u64>;
    /// Submit PM4 `words` the host wrote (the panel copy, panel_copy.rs) on `backend_queue`, from memory of the
    /// backend's own outside the client's addresses; the fence like [`Self::submit_ibs`]'s.
    fn submit_words(&mut self, _backend_queue: u64, _words: &[u32]) -> io::Result<u64> {
        Err(io::Error::new(io::ErrorKind::Unsupported, "host IBs not supported by backend"))
    }
    fn wait_fence(&mut self, fence: u64, timeout_ns: u64) -> io::Result<bool>;
    /// How to wait for `fence` without `&mut self`; `Locked` where only [`Self::wait_fence`] can.
    fn fence_waiter(&self, _fence: u64) -> io::Result<FenceWaiter> {
        Ok(FenceWaiter::Locked)
    }
    /// The end of a [`FenceWaiter::Kgsl`] wait made without the lock: the retired timestamp it saw (`None`: timed
    /// out) or its error. True once the fence retired.
    fn finish_unlocked_wait(&mut self, _context_id: u32, observed: io::Result<Option<u32>>) -> io::Result<bool> {
        observed.map(|seen| seen.is_some())
    }
    /// Detach all GPU contexts before the caller releases shared surface references.
    fn drain(&mut self) -> io::Result<()> {
        Ok(())
    }
    fn retired_prefix(&self) -> Option<u64> {
        None
    }
    /// The ready-backing pool's part of the summary line ([`crate::backing_pool`]); `None` without a pool or before
    /// it was used.
    fn backing_report(&self) -> Option<String> {
        None
    }
    fn timestamp(&self) -> io::Result<u64>;
    fn status(&self) -> BackendStatus;
}

#[derive(Clone, Copy, Debug)]
struct BoEntry {
    backend_handle: u64,
    bytes: u64,
    mapped_iova: Option<u64>,
    is_import: bool,
    last_fence: u64,
}

/// How often a busy client's `native-adreno client N:` summary line is written.
pub const STATS_REPORT_INTERVAL: Duration = Duration::from_secs(10);

/// A dependency wait at least this long counts as one that held up the submit.
const DEPENDENCY_BLOCKED_NS: u64 = 1_000_000;

/// Time spent in one kind of fence wait: how many, how many timed out, the total and the longest.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WaitStats {
    pub count: u64,
    pub timeouts: u64,
    pub total_ns: u64,
    pub max_ns: u64,
}

impl WaitStats {
    fn record(&mut self, ns: u64, done: bool) {
        self.count += 1;
        self.timeouts += u64::from(!done);
        self.total_ns = self.total_ns.saturating_add(ns);
        self.max_ns = self.max_ns.max(ns);
    }
}

/// Per-client counters behind the `native-adreno client N:` summary line, reset at each report.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SessionStats {
    pub submits: u64,
    pub ibs: u64,
    pub submit_errors: u64,
    /// Waits the host makes on a submit's `wait_fence` before handing it to KGSL.
    pub dependency: WaitStats,
    /// Dependency waits of at least 1 ms: submits the CPU held back.
    pub dependency_blocked: u64,
    /// Method 6 waits the guest asked for.
    pub fence: WaitStats,
}

fn ms(ns: u64) -> f64 {
    ns as f64 / 1e6
}

impl SessionStats {
    /// One summary line for `secs` seconds of activity.
    pub fn summary(&self, secs: f64) -> String {
        let d = &self.dependency;
        let f = &self.fence;
        format!(
            "{secs:.1} s: {} submits ({} IBs, {} failed); submit dependencies {} waited, {} over 1 ms, \
             {} timed out, {:.1} ms total, {:.2} ms max; fence waits {} ({} timed out), {:.1} ms total, {:.2} ms max",
            self.submits,
            self.ibs,
            self.submit_errors,
            d.count,
            self.dependency_blocked,
            d.timeouts,
            ms(d.total_ns),
            ms(d.max_ns),
            f.count,
            f.timeouts,
            ms(f.total_ns),
            ms(f.max_ns),
        )
    }
}

fn elapsed_ns(start: Instant) -> u64 {
    u64::try_from(start.elapsed().as_nanos()).unwrap_or(u64::MAX)
}

/// Per-client `NativeAdreno ABI v2` state machine validating requests before calling [`KgslBackend`].
pub struct NativeAdrenoSession<B: KgslBackend> {
    backend: B,
    next_handle: u64,
    next_queue: u64,
    bos: BTreeMap<u64, BoEntry>,
    /// Client queue ID -> backend queue ID. Queue 0 is the implicit default queue opened with the session.
    queues: BTreeMap<u64, u64>,
    last_fence: u64,
    retired_fence: u64,
    shared_status: SharedStatus,
    stats: SessionStats,
    stats_since: Instant,
    /// Panel buffers (panel_copy.rs) imported into this session's GPU addresses: buffer id -> GPU address.
    panel_imports: BTreeMap<u64, u64>,
    /// BOs V2 compressed in place (UBWC 4, `UBW4` metadata) in the layout the panel copy reads ([`Self::note_ubwc`]).
    panel_ubwc: std::collections::BTreeSet<u64>,
}

/// A panel ring runs: V2 may compress the Tab S9 framebuffer in place (it does so only with `NM_V2_PANEL_UBWC=1`,
/// iKernel's `native_adreno::panel_ubwc`), as only the panel copy reads it.
fn panel_ubwc_enabled() -> bool {
    crate::panel_copy::ring().is_some()
}

fn invalid(msg: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, msg)
}

fn not_found(msg: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::NotFound, msg)
}

impl<B: KgslBackend> NativeAdrenoSession<B> {
    /// Open a new session with default queue `0` bound to `default_backend_queue`.
    pub fn new(backend: B, default_backend_queue: u64) -> Self {
        let mut queues = BTreeMap::new();
        queues.insert(0, default_backend_queue);
        let st = backend.status();
        let shared_status = SharedStatus {
            magic: STATUS_PAGE_MAGIC,
            version: STATUS_PAGE_VERSION,
            seq: 0,
            flags: st.flags,
            submitted: 0,
            global_retired: 0,
            ring_retired: [0, 0],
            fault_epoch: st.fault_epoch,
            suspends: st.suspends as u32,
            recovery_epoch: st.recovery_epoch,
            reserved: [0; 5],
        };
        Self {
            backend,
            next_handle: 1,
            next_queue: 1,
            bos: BTreeMap::new(),
            queues,
            last_fence: 0,
            retired_fence: 0,
            shared_status,
            stats: SessionStats::default(),
            stats_since: Instant::now(),
            panel_imports: BTreeMap::new(),
            panel_ubwc: std::collections::BTreeSet::new(),
        }
    }

    /// The counters since the last report.
    pub fn stats(&self) -> &SessionStats {
        &self.stats
    }

    /// The summary of the counters since the last report, once [`STATS_REPORT_INTERVAL`] has passed (or at once
    /// with `force`, at disconnect), then resets them. `None` when nothing was submitted or waited for.
    pub fn take_report(&mut self, now: Instant, force: bool) -> Option<String> {
        let window = now.saturating_duration_since(self.stats_since);
        if !force && window < STATS_REPORT_INTERVAL {
            return None;
        }
        let stats = std::mem::take(&mut self.stats);
        self.stats_since = now;
        (stats != SessionStats::default()).then(|| {
            let mut line = stats.summary(window.as_secs_f64());
            if let Some(pool) = self.backend.backing_report() {
                line.push_str("; ");
                line.push_str(&pool);
            }
            line
        })
    }

    pub fn backend(&self) -> &B {
        &self.backend
    }

    pub fn backend_mut(&mut self) -> &mut B {
        &mut self.backend
    }

    pub fn query_params(&self) -> AbiParams {
        self.backend.params()
    }

    pub fn device_info(&self) -> AbiDeviceInfo {
        self.backend.device_info()
    }

    pub fn shared_status(&self) -> SharedStatus {
        self.shared_status
    }

    pub fn timestamp(&self) -> io::Result<u64> {
        self.backend.timestamp()
    }

    pub fn bo_alloc(&mut self, req: AbiBoAlloc) -> io::Result<u64> {
        let max_bytes = self.backend.params().max_bo_bytes;
        if req.bytes == 0 || req.bytes & (PAGE_BYTES - 1) != 0 || req.bytes > max_bytes {
            return Err(invalid("invalid BO alloc size"));
        }
        if !(12..=24).contains(&req.align_log2) || req.contiguous > 1 {
            return Err(invalid("invalid BO alloc alignment or contiguous flag"));
        }
        let backend_handle = self.backend.alloc_bo(req)?;
        Ok(self.insert_bo(backend_handle, req.bytes, false))
    }

    pub fn bo_import(&mut self, req: AbiBoImport) -> io::Result<u64> {
        let max_bytes = self.backend.params().max_bo_bytes;
        if req.address == 0 || req.address & (PAGE_BYTES - 1) != 0 {
            return Err(invalid("invalid BO import address"));
        }
        if req.bytes == 0 || req.bytes & (PAGE_BYTES - 1) != 0 || req.bytes > max_bytes {
            return Err(invalid("invalid BO import size"));
        }
        let backend_handle = self.backend.import_bo(req)?;
        Ok(self.insert_bo(backend_handle, req.bytes, true))
    }

    pub fn bo_import_fd(&mut self, fd: RawFd, req: AbiBoImport) -> io::Result<(u64, u64)> {
        let max_bytes = self.backend.params().max_bo_bytes;
        if fd < 0 {
            return Err(invalid("invalid dma-buf fd"));
        }
        if req.bytes == 0 || req.bytes & (PAGE_BYTES - 1) != 0 || req.bytes > max_bytes {
            return Err(invalid("invalid BO import size"));
        }
        let (backend_handle, gpuaddr) = self.backend.import_dmabuf_fd(fd, req)?;
        let handle = self.next_handle;
        self.next_handle += 1;
        self.bos.insert(
            handle,
            BoEntry { backend_handle, bytes: req.bytes, mapped_iova: Some(gpuaddr), is_import: true, last_fence: 0 },
        );
        Ok((handle, gpuaddr))
    }

    pub fn import_surface(&mut self, fd: BorrowedFd<'_>, offset: u64, bytes: u64) -> io::Result<u64> {
        if bytes == 0
            || bytes > self.backend.params().max_bo_bytes
            || (offset | bytes) & (PAGE_BYTES - 1) != 0
            || offset.checked_add(bytes).is_none()
        {
            return Err(invalid("invalid IOSurface backing range"));
        }
        let backend_handle = self.backend.import_surface(fd, offset, bytes)?;
        Ok(self.insert_bo(backend_handle, bytes, true))
    }

    fn insert_bo(&mut self, backend_handle: u64, bytes: u64, is_import: bool) -> u64 {
        let handle = self.next_handle;
        self.next_handle += 1;
        self.bos.insert(handle, BoEntry { backend_handle, bytes, mapped_iova: None, is_import, last_fence: 0 });
        handle
    }

    pub fn bo_map(&mut self, req: AbiBoMap) -> io::Result<u64> {
        let info = self.backend.device_info();
        if req.permissions & 1 == 0 || req.permissions & !3 != 0 {
            return Err(invalid("BO map requires read permission and no unknown bits"));
        }
        if req.writeback > 1 || !(2..=3).contains(&req.shareability) {
            return Err(invalid("invalid BO map cacheability or shareability"));
        }
        if req.reserved != 0 && req.reserved != MAP_FLAG_REQUIRE_UNCACHED {
            return Err(invalid("unknown BO map reserved flag"));
        }
        if req.iova & (PAGE_BYTES - 1) != 0 {
            return Err(invalid("BO map IOVA must be 4 KiB aligned"));
        }
        let entry = self.bos.get_mut(&req.handle).ok_or_else(|| not_found("unknown BO handle"))?;
        let end = req.iova.checked_add(entry.bytes).ok_or_else(|| invalid("BO map IOVA overflows"))?;
        let va_end = info.va_start.checked_add(info.va_size).ok_or_else(|| invalid("aperture overflows"))?;
        if req.iova < info.va_start || end > va_end {
            return Err(invalid("BO map range lies outside GPU aperture"));
        }
        let iova = self.backend.map_bo(entry.backend_handle, req)?;
        entry.mapped_iova = Some(iova);
        Ok(iova)
    }

    /// An owned BO's pages, mapped or not yet: UniXNU's driver takes the CPU view before `BO_MAP`, and both views
    /// share the backing made at `BO_ALLOC` (the client's lease keeps `BO_FREE` away).
    pub fn cpu_backing(&self, handle: u64) -> io::Result<(OwnedFd, u64)> {
        let bo = self.bos.get(&handle).ok_or_else(|| not_found("unknown BO handle"))?;
        if bo.is_import {
            return Err(invalid("CPU backing needs an owned BO"));
        }
        self.backend.cpu_backing(bo.backend_handle)
    }

    pub fn has_bo(&self, handle: u64) -> bool {
        self.bos.contains_key(&handle)
    }

    pub fn drain(&mut self) -> io::Result<()> {
        self.backend.drain()
    }

    pub fn bo_free(&mut self, handle: u64) -> io::Result<()> {
        let entry = self.bos.get(&handle).ok_or_else(|| not_found("unknown BO handle"))?;
        self.backend.free_bo(entry.backend_handle)?;
        self.bos.remove(&handle);
        self.panel_ubwc.remove(&handle);
        Ok(())
    }

    pub fn create_queue(&mut self) -> io::Result<u64> {
        let backend_queue = self.backend.create_queue()?;
        let id = self.next_queue;
        self.next_queue += 1;
        self.queues.insert(id, backend_queue);
        Ok(id)
    }

    pub fn close_queue(&mut self, queue: u64) -> io::Result<()> {
        if queue == 0 {
            return Err(invalid("cannot close default queue 0"));
        }
        let backend_queue = *self.queues.get(&queue).ok_or_else(|| not_found("unknown queue"))?;
        self.backend.close_queue(backend_queue)?;
        self.queues.remove(&queue);
        Ok(())
    }

    /// Decode and submit a Method 5 (`Submit` / `SubmitScoped`) record.
    pub fn submit_method_5(&mut self, body: &[u8]) -> io::Result<u64> {
        let result = native_adreno::decode_submit(body).and_then(|submit| self.dispatch_submit(&submit));
        self.count_submit(result)
    }

    /// Decode and submit a Method 21 (`SubmitManifestFlex`) record.
    pub fn submit_method_21(&mut self, body: &[u8]) -> io::Result<u64> {
        let result = native_adreno::decode_manifest_flex(body).and_then(|submit| self.dispatch_submit(&submit));
        self.count_submit(result)
    }

    fn count_submit(&mut self, result: io::Result<u64>) -> io::Result<u64> {
        match result {
            Ok(_) => self.stats.submits += 1,
            Err(_) => self.stats.submit_errors += 1,
        }
        result
    }

    /// The panel copy (panel_copy.rs): the quarter-turn copy of client buffer `src` (an iOS display framebuffer the
    /// client mapped) into the panel buffer at GPU address `dst`, on the KGSL context of `after` (the last
    /// submission that wrote `src`), so the GPU runs it right behind that frame and before the client's next one.
    /// Returns the copy's fence and a sync_file that signals with it.
    pub fn panel_copy(&mut self, src: u64, after: u64, dst: u64, turn: rotblit::Turn) -> io::Result<(u64, OwnedFd)> {
        let entry = self.bos.get(&src).ok_or_else(|| not_found("panel copy of an unknown BO"))?;
        let src_iova = entry.mapped_iova.ok_or_else(|| invalid("panel copy of an unmapped BO"))?;
        let ubwc = self.panel_ubwc.contains(&src);
        let frame_bytes = if ubwc {
            rotblit_words::UBWC_BYTES
        } else {
            u64::from(rotblit_words::SRC_STRIDE) * u64::from(rotblit_words::SRC_HEIGHT)
        };
        if entry.bytes < frame_bytes || after > self.last_fence {
            return Err(invalid("panel copy of a buffer too small or after an unissued fence"));
        }
        // The frame's own context; once that frame retired any context will do, so the default queue's.
        let queue = match (after != 0).then(|| self.backend.fence_waiter(after)) {
            Some(Ok(FenceWaiter::Kgsl { context_id, .. })) => u64::from(context_id),
            _ => *self.queues.get(&0).ok_or_else(|| not_found("no default queue"))?,
        };
        let words = if ubwc { rotblit::words_ubwc(src_iova, dst, turn) } else { rotblit::words(src_iova, dst, turn) };
        let submitted = self.backend.submit_words(queue, &words);
        let fence = self.count_submit(submitted)?;
        self.last_fence = self.last_fence.max(fence);
        let FenceWaiter::Kgsl { fd, context_id, timestamp } = self.backend.fence_waiter(fence)? else {
            return Err(io::Error::new(io::ErrorKind::Unsupported, "the panel copy's fence is no KGSL timestamp"));
        };
        if fd < 0 {
            return Err(io::Error::from_raw_os_error(libc::EBADF));
        }
        // SAFETY: the backend keeps its KGSL fd open for as long as it lives, past this call.
        let sync =
            crate::native_adreno_kgsl::timestamp_fence(unsafe { BorrowedFd::borrow_raw(fd) }, context_id, timestamp)?;
        Ok((fence, sync))
    }

    /// Records whether V2 compressed BO `handle` in place (`UBW4` metadata: pixel offset, pixel pitch, flag pitch,
    /// total bytes). Only the panel copy's layout is taken, and only while a panel ring runs; the link refuses
    /// the rest as before. `None` (the metadata removed or replaced) forgets it.
    pub fn note_ubwc(&mut self, handle: u64, layout: Option<(u32, u32, u32, u32)>) -> bool {
        self.panel_ubwc.remove(&handle);
        let Some(layout) = layout else { return true };
        let ours =
            (rotblit_words::UBWC_PIXELS as u32, rotblit_words::SRC_STRIDE, 128, rotblit_words::UBWC_BYTES as u32);
        let big_enough = self.bos.get(&handle).is_some_and(|e| e.bytes >= rotblit_words::UBWC_BYTES);
        if layout != ours || !big_enough || !panel_ubwc_enabled() {
            return false;
        }
        self.panel_ubwc.insert(handle);
        true
    }

    /// The GPU address of panel buffer `id` (panel_copy.rs) in this session, importing its `dmabuf` the first time.
    pub fn panel_buffer(&mut self, id: u64, dmabuf: RawFd) -> io::Result<u64> {
        if let Some(&gpuaddr) = self.panel_imports.get(&id) {
            return Ok(gpuaddr);
        }
        let (_, gpuaddr) = self.backend.import_dmabuf_fd(dmabuf, AbiBoImport::default())?;
        self.panel_imports.insert(id, gpuaddr);
        Ok(gpuaddr)
    }

    /// A Method 6 wait the guest asked for; counted in the summary's fence waits.
    pub fn wait_fence(&mut self, req: AbiWaitFence) -> io::Result<bool> {
        let start = Instant::now();
        let done = self.wait_fence_uncounted(req)?;
        self.stats.fence.record(elapsed_ns(start), done);
        Ok(done)
    }

    /// [`Self::wait_fence`] for a session its client's channels share: the KGSL wait itself runs without the lock,
    /// so the client's submits and allocations go on while one of its threads waits for the GPU.
    pub fn wait_fence_shared(session: &Mutex<Self>, req: AbiWaitFence) -> io::Result<bool> {
        let start = Instant::now();
        let lock = || session.lock().unwrap_or_else(PoisonError::into_inner);
        let waiter = {
            let mut s = lock();
            if req.fence == 0 || req.fence > s.last_fence {
                return Err(invalid("unknown or future fence"));
            }
            match s.backend.fence_waiter(req.fence)? {
                FenceWaiter::Locked => return s.wait_fence(req),
                waiter => waiter,
            }
        };
        let observed = match waiter {
            FenceWaiter::Kgsl { fd, context_id, timestamp } => {
                Some((context_id, crate::native_adreno_kgsl::wait_timestamp(fd, context_id, timestamp, req.timeout_ns)))
            }
            _ => None,
        };
        let mut s = lock();
        let done = match observed {
            Some((context_id, observed)) => s.backend.finish_unlocked_wait(context_id, observed)?,
            None => true,
        };
        if done {
            s.retired_fence = s.backend.retired_prefix().unwrap_or(s.retired_fence.max(req.fence));
            s.refresh_status();
        }
        s.stats.fence.record(elapsed_ns(start), done);
        Ok(done)
    }

    fn wait_fence_uncounted(&mut self, req: AbiWaitFence) -> io::Result<bool> {
        if req.fence == 0 || req.fence > self.last_fence {
            return Err(invalid("unknown or future fence"));
        }
        let done = self.backend.wait_fence(req.fence, req.timeout_ns)?;
        if done {
            self.retired_fence = self.backend.retired_prefix().unwrap_or(self.retired_fence.max(req.fence));
            self.refresh_status();
        }
        Ok(done)
    }

    fn dispatch_submit(&mut self, submit: &Submit) -> io::Result<u64> {
        let backend_queue = *self.queues.get(&submit.queue).ok_or_else(|| not_found("unknown queue"))?;
        if submit.wait_fence > self.last_fence {
            return Err(invalid("wait_fence refers to an unissued fence"));
        }
        let mut resolved_ibs = Vec::with_capacity(submit.buffers.len());
        for ib in &submit.buffers {
            let entry = self.bos.get(&ib.handle).ok_or_else(|| not_found("IB references unknown BO"))?;
            let base = entry.mapped_iova.ok_or_else(|| invalid("IB references unmapped BO"))?;
            if ib.iova < base {
                return Err(invalid("IB IOVA below BO mapping base"));
            }
            let off = ib.iova - base;
            let end = off.checked_add(ib.bytes).ok_or_else(|| invalid("IB range overflows"))?;
            if end > entry.bytes {
                return Err(invalid("IB range exceeds BO size"));
            }
            resolved_ibs.push(Ib { handle: entry.backend_handle, iova: ib.iova, bytes: ib.bytes });
        }
        self.validate_scoped(&submit.scoped)?;
        self.validate_accesses(&submit.accesses)?;

        if submit.wait_fence != 0 {
            let dependency = AbiWaitFence { fence: submit.wait_fence, timeout_ns: submit.wait_timeout_ns };
            let start = Instant::now();
            let done = self.wait_fence_uncounted(dependency)?;
            let ns = elapsed_ns(start);
            self.stats.dependency.record(ns, done);
            self.stats.dependency_blocked += u64::from(ns >= DEPENDENCY_BLOCKED_NS);
            if !done {
                return Err(io::Error::new(io::ErrorKind::TimedOut, "submit dependency has not retired"));
            }
        }
        let fence = self.backend.submit_ibs(backend_queue, &resolved_ibs, submit.wait_fence)?;
        if fence == 0 {
            return Err(io::Error::other("backend returned zero fence"));
        }
        self.last_fence = self.last_fence.max(fence);
        self.stats.ibs += submit.buffers.len() as u64;
        for ib in &submit.buffers {
            if let Some(entry) = self.bos.get_mut(&ib.handle) {
                entry.last_fence = fence;
            }
        }
        for s in &submit.scoped {
            if let Some(entry) = self.bos.get_mut(&s.handle) {
                entry.last_fence = fence;
            }
        }
        for a in &submit.accesses {
            if let Some(entry) = self.bos.get_mut(&a.handle) {
                entry.last_fence = fence;
            }
        }
        self.refresh_status();
        Ok(fence)
    }

    fn validate_scoped(&self, scoped: &[ScopedImport]) -> io::Result<()> {
        for s in scoped {
            let entry = self.bos.get(&s.handle).ok_or_else(|| not_found("scoped import references unknown BO"))?;
            if !entry.is_import {
                return Err(invalid("scoped import references an owned BO"));
            }
            let base = entry.mapped_iova.ok_or_else(|| invalid("scoped import references unmapped BO"))?;
            // UniXNU's driver sends 0 here (the BO's own base); Adreno740's header sends the base itself.
            if s.iova != 0 && s.iova != base {
                return Err(invalid("scoped import IOVA does not match BO mapping base"));
            }
        }
        Ok(())
    }

    fn validate_accesses(&self, accesses: &[Access]) -> io::Result<()> {
        for a in accesses {
            let entry = self.bos.get(&a.handle).ok_or_else(|| not_found("manifest access references unknown BO"))?;
            let end = a.offset.checked_add(a.bytes).ok_or_else(|| invalid("manifest access overflows"))?;
            if end > entry.bytes {
                return Err(invalid("manifest access exceeds BO size"));
            }
        }
        Ok(())
    }

    fn refresh_status(&mut self) {
        let st = self.backend.status();
        self.shared_status.seq = self.shared_status.seq.wrapping_add(1);
        self.shared_status.flags = st.flags;
        self.shared_status.submitted = self.last_fence as u32;
        self.shared_status.global_retired = self.retired_fence as u32;
        self.shared_status.fault_epoch = st.fault_epoch;
        self.shared_status.suspends = st.suspends as u32;
        self.shared_status.recovery_epoch = st.recovery_epoch;
        self.shared_status.seq = self.shared_status.seq.wrapping_add(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::native_adreno::{
        ABI_VERSION, ACCESS_FLAG_READ, ACCESS_FLAG_WRITE, ENTRY_BYTES, FLEX_HEADER_BYTES, MANIFEST_FLAG_COMPLETE,
        MANIFEST_FLAG_HAS_MANIFEST, PARAMS_HOST_IMPORT, PARAMS_STATUS_PAGE, PARAMS_SUBMIT_MANIFEST_FLEX,
        SCOPED_IMPORTS_FLAG, SCOPED_IMPORT_READ_WRITE, SUBMIT_SCOPED_BYTES,
    };

    struct MockKgsl {
        next_bo: u64,
        next_q: u64,
        next_fence: u64,
        freed: Vec<u64>,
        closed_queues: Vec<u64>,
        submitted: Vec<(u64, usize, u64)>,
        /// Where set, every issued fence is a KGSL timestamp on this context (fd -1: no sync_file can be made).
        frame_ctx: Option<u32>,
        /// What submit_words was given: (queue, words).
        words: Vec<(u64, Vec<u32>)>,
    }

    impl Default for MockKgsl {
        fn default() -> Self {
            Self {
                next_bo: 100,
                next_q: 10,
                next_fence: 1,
                freed: Vec::new(),
                closed_queues: Vec::new(),
                submitted: Vec::new(),
                frame_ctx: None,
                words: Vec::new(),
            }
        }
    }

    impl KgslBackend for MockKgsl {
        fn device_info(&self) -> AbiDeviceInfo {
            AbiDeviceInfo {
                chip_id: 0x4305_0a01,
                va_start: 0x1_0000_0000,
                va_size: 0x1_0000_0000,
                ..Default::default()
            }
        }

        fn params(&self) -> AbiParams {
            AbiParams {
                abi_version: ABI_VERSION,
                input_bits: 33,
                output_bits: 36,
                flags: PARAMS_HOST_IMPORT | PARAMS_STATUS_PAGE | PARAMS_SUBMIT_MANIFEST_FLEX,
                max_bo_bytes: 256 << 20,
            }
        }

        fn alloc_bo(&mut self, _req: AbiBoAlloc) -> io::Result<u64> {
            let h = self.next_bo;
            self.next_bo += 1;
            Ok(h)
        }

        fn import_bo(&mut self, _req: AbiBoImport) -> io::Result<u64> {
            let h = self.next_bo;
            self.next_bo += 1;
            Ok(h)
        }

        fn import_dmabuf_fd(&mut self, _fd: RawFd, _req: AbiBoImport) -> io::Result<(u64, u64)> {
            let h = self.next_bo;
            self.next_bo += 1;
            Ok((h, 0x1_0002_0000))
        }

        fn map_bo(&mut self, _backend_handle: u64, req: AbiBoMap) -> io::Result<u64> {
            Ok(req.iova)
        }

        fn free_bo(&mut self, backend_handle: u64) -> io::Result<()> {
            self.freed.push(backend_handle);
            Ok(())
        }

        fn create_queue(&mut self) -> io::Result<u64> {
            let q = self.next_q;
            self.next_q += 1;
            Ok(q)
        }

        fn close_queue(&mut self, backend_queue: u64) -> io::Result<()> {
            self.closed_queues.push(backend_queue);
            Ok(())
        }

        fn submit_ibs(&mut self, backend_queue: u64, ibs: &[Ib], wait_fence: u64) -> io::Result<u64> {
            let f = self.next_fence;
            self.next_fence += 1;
            self.submitted.push((backend_queue, ibs.len(), wait_fence));
            Ok(f)
        }

        fn submit_words(&mut self, backend_queue: u64, words: &[u32]) -> io::Result<u64> {
            let f = self.next_fence;
            self.next_fence += 1;
            self.words.push((backend_queue, words.to_vec()));
            Ok(f)
        }

        fn wait_fence(&mut self, _fence: u64, _timeout_ns: u64) -> io::Result<bool> {
            Ok(true)
        }

        fn fence_waiter(&self, fence: u64) -> io::Result<FenceWaiter> {
            if let (Some(context_id), true) = (self.frame_ctx, fence < self.next_fence) {
                return Ok(FenceWaiter::Kgsl { fd: -1, context_id, timestamp: fence as u32 });
            }
            Ok(if fence < self.next_fence { FenceWaiter::Retired } else { FenceWaiter::Locked })
        }

        fn timestamp(&self) -> io::Result<u64> {
            Ok(123_456)
        }

        fn status(&self) -> BackendStatus {
            BackendStatus { fault_epoch: 1, recovery_epoch: 2, ..Default::default() }
        }
    }

    fn write_ib(buf: &mut [u8], handle: u64, iova: u64, bytes: u64) {
        buf[0..8].copy_from_slice(&handle.to_le_bytes());
        buf[8..16].copy_from_slice(&iova.to_le_bytes());
        buf[16..24].copy_from_slice(&bytes.to_le_bytes());
    }

    fn write_access(buf: &mut [u8], handle: u64, offset_pages: u32, pages_and_flags: u32, cpu_tag: u64) {
        buf[0..8].copy_from_slice(&handle.to_le_bytes());
        buf[8..12].copy_from_slice(&offset_pages.to_le_bytes());
        buf[12..16].copy_from_slice(&pages_and_flags.to_le_bytes());
        buf[16..24].copy_from_slice(&cpu_tag.to_le_bytes());
    }

    /// A session with a mapped 1600x2560 framebuffer at 0x1_0000_0000 and one frame (fence 1) that wrote it.
    fn session_with_a_frame(frame_ctx: Option<u32>) -> (NativeAdrenoSession<MockKgsl>, u64, u64) {
        let mut s = NativeAdrenoSession::new(MockKgsl { frame_ctx, ..MockKgsl::default() }, 9);
        let bytes = u64::from(rotblit_words::SRC_STRIDE) * u64::from(rotblit_words::SRC_HEIGHT);
        let fb = s.bo_import(AbiBoImport { address: 0x2000_0000, bytes }).unwrap();
        let map =
            AbiBoMap { handle: fb, iova: 0x1_0000_0000, permissions: 3, writeback: 0, shareability: 2, reserved: 0 };
        s.bo_map(map).unwrap();
        let ib = s.bo_alloc(AbiBoAlloc { bytes: 8192, align_log2: 12, contiguous: 0 }).unwrap();
        let ib_map =
            AbiBoMap { handle: ib, iova: 0x1_1000_0000, permissions: 1, writeback: 0, shareability: 2, reserved: 0 };
        s.bo_map(ib_map).unwrap();
        let mut m5 = vec![0u8; SUBMIT_SCOPED_BYTES];
        m5[0..4].copy_from_slice(&1u32.to_le_bytes());
        m5[4..8].copy_from_slice(&(SCOPED_IMPORTS_FLAG | 1).to_le_bytes());
        write_ib(&mut m5[32..56], ib, 0x1_1000_0000, 64);
        // The frame writes the framebuffer (a scoped import), as V2's frames do.
        write_ib(&mut m5[56..80], fb, 0x1_0000_0000, SCOPED_IMPORT_READ_WRITE);
        let frame = s.submit_method_5(&m5).unwrap();
        (s, fb, frame)
    }

    #[test]
    fn the_panel_copy_runs_on_the_frames_own_context_with_its_addresses() {
        let (mut s, fb, frame) = session_with_a_frame(Some(7));
        let dst = s.panel_buffer(42, -1).unwrap();
        assert_eq!(s.panel_buffer(42, -1).unwrap(), dst, "a panel buffer is imported once");
        // The mock's fence has no KGSL fd behind it, so no sync_file: the copy was submitted all the same.
        assert!(s.panel_copy(fb, frame, dst, rotblit::Turn::Quarter).is_err());
        let (queue, words) = s.backend().words.last().unwrap().clone();
        assert_eq!(queue, 7, "on the context of the frame it copies");
        assert_eq!(words, rotblit::words(0x1_0000_0000, dst, rotblit::Turn::Quarter));
        assert!(s.last_fence > frame);
    }

    #[test]
    fn a_panel_copy_after_a_retired_frame_goes_to_the_default_queue() {
        let (mut s, fb, frame) = session_with_a_frame(None);
        let default = *s.queues.get(&0).unwrap();
        let _ = s.panel_copy(fb, frame, 0x1_0002_0000, rotblit::Turn::ThreeQuarters);
        assert_eq!(s.backend().words.last().unwrap().0, default);
    }

    #[test]
    fn the_panel_copy_refuses_unknown_unmapped_small_buffers_and_future_fences() {
        let (mut s, fb, frame) = session_with_a_frame(Some(7));
        let turn = rotblit::Turn::Quarter;
        assert_eq!(s.panel_copy(999, frame, 0x1_0002_0000, turn).unwrap_err().kind(), io::ErrorKind::NotFound);
        let unmapped = s.bo_import(AbiBoImport { address: 0x3000_0000, bytes: 1 << 24 }).unwrap();
        assert_eq!(s.panel_copy(unmapped, frame, 0x1_0002_0000, turn).unwrap_err().kind(), io::ErrorKind::InvalidInput);
        let small = s.bo_import(AbiBoImport { address: 0x4000_0000, bytes: 4096 }).unwrap();
        let map =
            AbiBoMap { handle: small, iova: 0x1_2000_0000, permissions: 3, writeback: 0, shareability: 2, reserved: 0 };
        s.bo_map(map).unwrap();
        assert_eq!(s.panel_copy(small, frame, 0x1_0002_0000, turn).unwrap_err().kind(), io::ErrorKind::InvalidInput);
        assert_eq!(s.panel_copy(fb, frame + 100, 0x1_0002_0000, turn).unwrap_err().kind(), io::ErrorKind::InvalidInput);
        assert!(s.backend().words.is_empty(), "nothing was submitted for a refused copy");
    }

    #[test]
    fn full_session_lifecycle_validates_and_tracks_fences() {
        let mut s = NativeAdrenoSession::new(MockKgsl::default(), 9);
        let q = s.create_queue().unwrap();
        let ib_bo = s.bo_alloc(AbiBoAlloc { bytes: 8192, align_log2: 12, contiguous: 0 }).unwrap();
        let tex_bo = s.bo_import(AbiBoImport { address: 0x2000_0000, bytes: 16384 }).unwrap();
        let ib_iova = s
            .bo_map(AbiBoMap {
                handle: ib_bo,
                iova: 0x1_0000_0000,
                permissions: 1,
                writeback: 0,
                shareability: 2,
                reserved: 0,
            })
            .unwrap();
        let tex_iova = s
            .bo_map(AbiBoMap {
                handle: tex_bo,
                iova: 0x1_0001_0000,
                permissions: 3,
                writeback: 0,
                shareability: 2,
                reserved: 0,
            })
            .unwrap();

        // Method 5 scoped submit
        let mut m5 = vec![0u8; SUBMIT_SCOPED_BYTES];
        m5[0..4].copy_from_slice(&1u32.to_le_bytes());
        m5[4..8].copy_from_slice(&(SCOPED_IMPORTS_FLAG | 1).to_le_bytes());
        m5[8..16].copy_from_slice(&q.to_le_bytes());
        write_ib(&mut m5[32..56], ib_bo, ib_iova + 64, 128);
        write_ib(&mut m5[56..80], tex_bo, tex_iova, SCOPED_IMPORT_READ_WRITE);
        let f1 = s.submit_method_5(&m5).unwrap();
        assert_eq!(f1, 1);

        // Method 21 flex submit referencing f1
        let mut m21 = vec![0u8; FLEX_HEADER_BYTES + 2 * ENTRY_BYTES];
        m21[0..4].copy_from_slice(&1u32.to_le_bytes());
        m21[4..8].copy_from_slice(&1u32.to_le_bytes());
        m21[8..12].copy_from_slice(&(MANIFEST_FLAG_HAS_MANIFEST | MANIFEST_FLAG_COMPLETE).to_le_bytes());
        m21[16..24].copy_from_slice(&0u64.to_le_bytes()); // default queue 0
        m21[24..32].copy_from_slice(&f1.to_le_bytes());
        write_ib(&mut m21[48..72], ib_bo, ib_iova, 64);
        write_access(&mut m21[72..96], tex_bo, 1, 2 | ACCESS_FLAG_READ | ACCESS_FLAG_WRITE, 0);
        let f2 = s.submit_method_21(&m21).unwrap();
        assert_eq!(f2, 2);

        assert!(s.wait_fence(AbiWaitFence { fence: f2, timeout_ns: 0 }).unwrap());
        let st = s.shared_status();
        assert_eq!(st.magic, STATUS_PAGE_MAGIC);
        assert_eq!(st.seq & 1, 0);
        assert_eq!((st.submitted, st.global_retired), (2, 2));

        // The summary counts both submits, f2's wait on f1 as a dependency and the guest's own wait.
        let stats = *s.stats();
        assert_eq!((stats.submits, stats.ibs, stats.submit_errors), (2, 2, 0));
        assert_eq!((stats.dependency.count, stats.dependency.timeouts, stats.fence.count), (1, 0, 1));
        assert!(s.submit_method_21(&[0u8; 4]).is_err());
        assert_eq!(s.stats().submit_errors, 1);
        let now = Instant::now();
        assert_eq!(s.take_report(now, false), None, "not due before the interval");
        let line = s.take_report(now, true).unwrap();
        assert!(line.contains("2 submits (2 IBs, 1 failed)"), "{line}");
        assert!(line.contains("submit dependencies 1 waited, 0 over 1 ms, 0 timed out"), "{line}");
        assert!(line.contains("fence waits 1 (0 timed out)"), "{line}");
        assert_eq!(*s.stats(), SessionStats::default());
        assert_eq!(s.take_report(now + STATS_REPORT_INTERVAL, false), None, "an idle window writes nothing");

        // The client's two channels share the session: a retired fence's wait needs no KGSL call, and an unissued
        // fence is refused before any.
        let shared = Mutex::new(s);
        assert!(NativeAdrenoSession::wait_fence_shared(&shared, AbiWaitFence { fence: f2, timeout_ns: 1 }).unwrap());
        assert!(NativeAdrenoSession::wait_fence_shared(&shared, AbiWaitFence { fence: f2 + 1, timeout_ns: 0 }).is_err());
        let mut s = shared.into_inner().unwrap();
        assert_eq!((s.stats().fence.count, s.stats().fence.timeouts), (1, 0));
        assert_eq!(s.shared_status().global_retired, 2);

        s.bo_free(tex_bo).unwrap();
        s.bo_free(ib_bo).unwrap();
        s.close_queue(q).unwrap();
        assert_eq!(s.backend().freed, vec![101, 100]);
        assert_eq!(s.backend().closed_queues, vec![10]);
        assert_eq!(s.backend().submitted, vec![(10, 1, 0), (9, 1, 1)]);
    }

    #[test]
    fn scoped_import_takes_its_mapping_base_or_zero() {
        let mut s = NativeAdrenoSession::new(MockKgsl::default(), 9);
        let ib_bo = s.bo_alloc(AbiBoAlloc { bytes: 8192, align_log2: 12, contiguous: 0 }).unwrap();
        let tex_bo = s.bo_import(AbiBoImport { address: 0x2000_0000, bytes: 16384 }).unwrap();
        let map = |handle, iova| AbiBoMap { handle, iova, permissions: 3, writeback: 0, shareability: 2, reserved: 0 };
        let ib_iova = s.bo_map(map(ib_bo, 0x1_0000_0000)).unwrap();
        let tex_iova = s.bo_map(map(tex_bo, 0x1_0001_0000)).unwrap();
        let mut m5 = vec![0u8; SUBMIT_SCOPED_BYTES];
        m5[0..4].copy_from_slice(&1u32.to_le_bytes());
        m5[4..8].copy_from_slice(&(SCOPED_IMPORTS_FLAG | 1).to_le_bytes());
        write_ib(&mut m5[32..56], ib_bo, ib_iova, 128);
        // Another address inside the import is refused.
        write_ib(&mut m5[56..80], tex_bo, tex_iova + 4096, SCOPED_IMPORT_READ_WRITE);
        assert!(s.submit_method_5(&m5).is_err());
        // UniXNU/NativeMetal V2 names the import by handle alone (IOVA 0); Adreno740 sends the base.
        for iova in [0, tex_iova] {
            write_ib(&mut m5[56..80], tex_bo, iova, SCOPED_IMPORT_READ_WRITE);
            assert!(s.submit_method_5(&m5).is_ok(), "scoped import at {iova:#x}");
        }
    }

    #[test]
    fn rejects_ownership_bounds_and_queue_violations() {
        let mut s = NativeAdrenoSession::new(MockKgsl::default(), 9);
        assert!(s.close_queue(0).is_err());
        assert!(s.bo_free(999).is_err());
        assert!(s.wait_fence(AbiWaitFence { fence: 1, timeout_ns: 0 }).is_err());

        let bo = s.bo_alloc(AbiBoAlloc { bytes: 4096, align_log2: 12, contiguous: 0 }).unwrap();
        // Outside GPU aperture
        assert!(s
            .bo_map(AbiBoMap { handle: bo, iova: 0x1000, permissions: 1, writeback: 0, shareability: 2, reserved: 0 })
            .is_err());
        // Missing read permission
        assert!(s
            .bo_map(AbiBoMap {
                handle: bo,
                iova: 0x1_0000_0000,
                permissions: 2,
                writeback: 0,
                shareability: 2,
                reserved: 0
            })
            .is_err());

        // Submit with unmapped BO fails
        let mut m21 = vec![0u8; FLEX_HEADER_BYTES + ENTRY_BYTES];
        m21[0..4].copy_from_slice(&1u32.to_le_bytes());
        write_ib(&mut m21[48..72], bo, 0x1_0000_0000, 64);
        assert!(s.submit_method_21(&m21).is_err());

        // Map then exceed BO size
        s.bo_map(AbiBoMap {
            handle: bo,
            iova: 0x1_0000_0000,
            permissions: 1,
            writeback: 0,
            shareability: 2,
            reserved: 0,
        })
        .unwrap();
        write_ib(&mut m21[48..72], bo, 0x1_0000_0ff0, 32);
        assert!(s.submit_method_21(&m21).is_err());

        // Double free rejected
        s.bo_free(bo).unwrap();
        assert!(s.bo_free(bo).is_err());
    }

    #[test]
    fn bo_import_fd_validates_and_records_mapping() {
        let mut s = NativeAdrenoSession::new(MockKgsl::default(), 9);
        assert!(s.bo_import_fd(-1, AbiBoImport { address: 0, bytes: 4096 }).is_err());
        assert!(s.bo_import_fd(3, AbiBoImport { address: 0, bytes: 0 }).is_err());
        assert!(s.bo_import_fd(3, AbiBoImport { address: 0, bytes: 5000 }).is_err());
        assert!(s.bo_import_fd(3, AbiBoImport { address: 0, bytes: 512 << 20 }).is_err());

        let (handle, gpuaddr) = s.bo_import_fd(3, AbiBoImport { address: 0, bytes: 8192 }).unwrap();
        assert_eq!(gpuaddr, 0x1_0002_0000);
        s.bo_free(handle).unwrap();
        assert_eq!(s.backend().freed, vec![100]);
    }
}
