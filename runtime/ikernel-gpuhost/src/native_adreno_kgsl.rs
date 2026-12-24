// SPDX-License-Identifier: GPL-3.0-or-later

//! Real Android `/dev/kgsl-3d0` implementation of [`KgslBackend`].
//!
//! Uses the same Qualcomm KGSL ioctl ABI verified in `xnuhost`'s
//! `gpu3d_kgsl_svm::uapi` module without adding external crate dependencies.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::c_void;
use std::io;
use std::mem::size_of;
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, FromRawFd, OwnedFd, RawFd};

use crate::backing_pool::{self, BackingPool};
use crate::native_adreno::{
    AbiBoAlloc, AbiBoImport, AbiBoMap, AbiDeviceInfo, AbiParams, AbiWaitFence, Ib, ABI_VERSION, DEVICE_CLIENT_IOVA,
    ENTRY_BYTES, FLEX_HEADER_BYTES, MANIFEST_FLAG_COMPLETE, MANIFEST_FLAG_HAS_MANIFEST, PAGE_BYTES, PARAMS_HOST_IMPORT,
    PARAMS_OWNED_COHERENT, PARAMS_SUBMIT_MANIFEST_FLEX,
};
use crate::native_adreno_backend::{BackendStatus, FenceWaiter, KgslBackend, NativeAdrenoSession};

const KGSL_DEVICE_NODE: &std::ffi::CStr = c"/dev/kgsl-3d0";
const DMA_HEAP_SYSTEM_NODE: &std::ffi::CStr = c"/dev/dma_heap/system";
const KGSL_IOC_TYPE: u32 = 0x09;
const PM4_CP_NOP: u32 = 0x10;
const PM4_CP_MEM_WRITE: u32 = 0x3d;
const KGSL_CALIBRATED_TIME_DOMAIN_DEVICE: u32 = 0;

#[repr(C)]
#[derive(Default)]
struct KgslCalibratedTimestamps {
    sources: u64,
    timestamps: u64,
    deviation: u64,
    count: u32,
    padding: u32,
}

const IOCTL_KGSL_READ_CALIBRATED_TIMESTAMPS: u32 = iowr(KGSL_IOC_TYPE, 0x60, size_of::<KgslCalibratedTimestamps>());

const KGSL_PROP_DEVICE_INFO: u32 = 0x01;
const KGSL_PROP_GPU_RESET_STAT: u32 = 0x09;
const KGSL_PROP_UCHE_GMEM_VADDR: u32 = 0x13;
const KGSL_PROP_HIGHEST_BANK_BIT: u32 = 0x17;
const KGSL_PROP_UCHE_TRAP_BASE: u32 = 0x2f;

const KGSL_CACHEMODE_WRITECOMBINE: u32 = 0 << 26;
const KGSL_CACHEMODE_WRITEBACK: u32 = 3 << 26;
const KGSL_MEMFLAGS_USE_CPU_MAP: u32 = 1 << 28;
const KGSL_MEMFLAGS_IOCOHERENT: u64 = 1 << 31;
const KGSL_MEMFLAGS_GPU_READ_ONLY: u64 = 1 << 24;
const KGSL_USER_MEM_TYPE_ADDR: u32 = 2;
const CPU_MAP_PAGE: u64 = 16 << 10;
const KGSL_TIMESTAMP_RETIRED: u32 = 2;
const MAX_FENCE_WAIT_NS: u64 = 2_000_000_000;
const MAX_UNCOMPACTED_FENCES: usize = 16384;
const KGSL_USER_MEM_TYPE_DMABUF: u32 = 3;
const KGSL_CMDLIST_IB: u32 = 1 << 0;
const KGSL_CMDBATCH_SUBMIT_IB_LIST: u64 = 0x004;

const KGSL_CONTEXT_SAVE_GMEM: u32 = 0x01;
const KGSL_CONTEXT_NO_GMEM_ALLOC: u32 = 0x02;
const KGSL_CONTEXT_PREAMBLE: u32 = 0x10;
const DEFAULT_CTX_FLAGS: u32 = KGSL_CONTEXT_SAVE_GMEM | KGSL_CONTEXT_NO_GMEM_ALLOC | KGSL_CONTEXT_PREAMBLE;

const FALLBACK_UCHE_TRAP_BASE: u64 = 0x0001_ffff_ffff_f000;
const DEFAULT_MAX_BO_BYTES: u64 = 512 << 20;
const MAP_FIXED_NOREPLACE: libc::c_int = 0x10_0000;

const fn ioc(dir: u32, kind: u32, nr: u32, size: usize) -> u32 {
    (dir << 30) | ((size as u32) << 16) | (kind << 8) | nr
}

const fn iow(kind: u32, nr: u32, size: usize) -> u32 {
    ioc(1, kind, nr, size)
}

const fn iowr(kind: u32, nr: u32, size: usize) -> u32 {
    ioc(3, kind, nr, size)
}

#[repr(C)]
#[derive(Default)]
struct KgslDeviceGetproperty {
    kind: u32,
    value: *mut c_void,
    sizebytes: usize,
}

#[repr(C)]
#[derive(Default)]
struct KgslDevinfo {
    device_id: u32,
    chip_id: u32,
    mmu_enabled: u32,
    gmem_gpubaseaddr: libc::c_ulong,
    gpu_id: u32,
    gmem_sizebytes: usize,
}

#[repr(C)]
#[derive(Default)]
struct KgslGpumemAllocId {
    id: u32,
    flags: u32,
    size: usize,
    mmapsize: usize,
    gpuaddr: libc::c_ulong,
    pad: [libc::c_ulong; 2],
}

#[repr(C)]
#[derive(Default)]
struct KgslGpumemFreeId {
    id: u32,
    pad: u32,
}

#[repr(C)]
#[derive(Default)]
struct KgslGpuobjFree {
    flags: u64,
    private: u64,
    id: u32,
    kind: u32,
    len: u32,
}

#[repr(C)]
#[derive(Default)]
struct KgslGpuobjInfo {
    gpuaddr: u64,
    flags: u64,
    size: u64,
    va_len: u64,
    va_addr: u64,
    id: u32,
}

#[repr(C)]
#[derive(Default)]
struct KgslGpuobjImport {
    private: u64,
    priv_len: u64,
    flags: u64,
    kind: u32,
    id: u32,
}

#[repr(C)]
#[derive(Default)]
struct KgslDrawctxtCreate {
    flags: u32,
    drawctxt_id: u32,
}

#[repr(C)]
#[derive(Default)]
struct KgslDrawctxtDestroy {
    drawctxt_id: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct KgslCommandObject {
    offset: u64,
    gpuaddr: u64,
    size: u64,
    flags: u32,
    id: u32,
}

#[repr(C)]
#[derive(Default)]
struct KgslGpuCommand {
    flags: u64,
    cmdlist: u64,
    cmdsize: u32,
    numcmds: u32,
    objlist: u64,
    objsize: u32,
    numobjs: u32,
    synclist: u64,
    syncsize: u32,
    numsyncs: u32,
    context_id: u32,
    timestamp: u32,
}

#[repr(C)]
#[derive(Default)]
struct KgslDeviceWaittimestampCtxtid {
    context_id: u32,
    timestamp: u32,
    timeout: u32,
}

#[repr(C)]
struct KgslReadTimestamp {
    context_id: u32,
    kind: u32,
    timestamp: u32,
}

const IOCTL_KGSL_DEVICE_GETPROPERTY: u32 = iowr(KGSL_IOC_TYPE, 0x02, size_of::<KgslDeviceGetproperty>());
const IOCTL_KGSL_DEVICE_WAITTIMESTAMP_CTXTID: u32 =
    iow(KGSL_IOC_TYPE, 0x07, size_of::<KgslDeviceWaittimestampCtxtid>());
const IOCTL_KGSL_DRAWCTXT_CREATE: u32 = iowr(KGSL_IOC_TYPE, 0x13, size_of::<KgslDrawctxtCreate>());
const IOCTL_KGSL_DRAWCTXT_DESTROY: u32 = iow(KGSL_IOC_TYPE, 0x14, size_of::<KgslDrawctxtDestroy>());
const IOCTL_KGSL_READTIMESTAMP: u32 = iowr(KGSL_IOC_TYPE, 0x16, size_of::<KgslReadTimestamp>());
const IOCTL_KGSL_GPUMEM_ALLOC_ID: u32 = iowr(KGSL_IOC_TYPE, 0x34, size_of::<KgslGpumemAllocId>());
const IOCTL_KGSL_GPUMEM_FREE_ID: u32 = iowr(KGSL_IOC_TYPE, 0x35, size_of::<KgslGpumemFreeId>());
const IOCTL_KGSL_GPUOBJ_FREE: u32 = iow(KGSL_IOC_TYPE, 0x46, size_of::<KgslGpuobjFree>());
const IOCTL_KGSL_GPUOBJ_INFO: u32 = iowr(KGSL_IOC_TYPE, 0x47, size_of::<KgslGpuobjInfo>());
const IOCTL_KGSL_GPUOBJ_IMPORT: u32 = iowr(KGSL_IOC_TYPE, 0x48, size_of::<KgslGpuobjImport>());
const IOCTL_KGSL_GPU_COMMAND: u32 = iowr(KGSL_IOC_TYPE, 0x4a, size_of::<KgslGpuCommand>());

struct KgslBo {
    id: u32,
    /// Bytes mapped at the GPU address (and at the same host address): what the client allocated, 4 KiB pages.
    mmapsize: usize,
    /// Bytes of `backing`, rounded up to a 16 KiB guest page for the client's CPU view. Only the first
    /// `mmapsize` are mapped on the GPU, so a buffer never reaches into the GPU address of the next one.
    backing_bytes: u64,
    mapped_ptr: Option<*mut c_void>,
    gpuaddr: Option<u64>,
    backing: Option<OwnedFd>,
    surface_offset: Option<u64>,
    alignment: u64,
}

// SAFETY: RealKgslBackend holds exclusive ownership of the device fd and mappings via &mut self.
unsafe impl Send for KgslBo {}

/// A buffer the guest freed while GPU work submitted before the free (which may name it) was still running: its GPU
/// object and mapping go once every context has retired the timestamp it had reached at the free. Freeing used to
/// wait for all of it on the request thread (up to 5.5 ms on the Tab S9 in a Notification Centre drag, with
/// backboardd's caller blocked meanwhile).
struct PendingFree {
    id: u32,
    ptr: Option<*mut c_void>,
    bytes: usize,
    gpuaddr: Option<u64>,
    /// The CPU backing, closed after the mapping so that its pages go on the pool's thread ([`BackingPool::discard`]).
    backing: Option<OwnedFd>,
    /// (context, timestamp): the latest submission of each context at the free.
    waits: Vec<(u32, u32)>,
}

// SAFETY: as KgslBo: owned by the backend, used through &mut self.
unsafe impl Send for PendingFree {}

/// The latest submission of each context among the fences not yet retired.
fn latest_waits(fences: &BTreeMap<u64, (u32, u32)>) -> Vec<(u32, u32)> {
    let mut latest = BTreeMap::new();
    for &(ctx, ts) in fences.values() {
        latest.insert(ctx, ts); // fences ascend, so the last one of a context is its latest
    }
    latest.into_iter().collect()
}

/// Whether `[a, a + an)` and `[b, b + bn)` share a byte.
fn overlaps(a: u64, an: u64, b: u64, bn: u64) -> bool {
    a < b.saturating_add(bn) && b < a.saturating_add(an)
}

/// Convert nanoseconds to KGSL's millisecond wait timeout, rounding up nonzero waits.
pub fn timeout_ns_to_ms(timeout_ns: u64) -> u32 {
    if timeout_ns == 0 {
        0
    } else {
        timeout_ns.div_ceil(1_000_000).min(u64::from(u32::MAX)) as u32
    }
}

fn pack_command_objects(ibs: &[Ib]) -> Vec<KgslCommandObject> {
    ibs.iter()
        .map(|ib| KgslCommandObject { offset: 0, gpuaddr: ib.iova, size: ib.bytes, flags: KGSL_CMDLIST_IB, id: 0 })
        .collect()
}

/// Waits until KGSL context `context_id` on device `fd` retires `timestamp`, for at most `timeout_ns` (0 reads the
/// retired timestamp once, without waiting): the retired timestamp seen, `None` when it is not there yet. It needs
/// no backend, so a session's other channel can wait while its lock is free; `fd` must stay open meanwhile.
pub fn wait_timestamp(fd: RawFd, context_id: u32, timestamp: u32, timeout_ns: u64) -> io::Result<Option<u32>> {
    // SAFETY: The caller keeps `fd` open for the call (the session that owns it outlives the wait).
    let fd = unsafe { BorrowedFd::borrow_raw(fd) };
    let result = if timeout_ns == 0 {
        let mut read = KgslReadTimestamp { context_id, kind: KGSL_TIMESTAMP_RETIRED, timestamp: 0 };
        raw_kgsl_ioctl(fd, IOCTL_KGSL_READTIMESTAMP, &mut read).map(|()| read.timestamp)
    } else {
        let mut wait = KgslDeviceWaittimestampCtxtid {
            context_id,
            timestamp,
            timeout: timeout_ns_to_ms(timeout_ns.min(MAX_FENCE_WAIT_NS)),
        };
        raw_kgsl_ioctl(fd, IOCTL_KGSL_DEVICE_WAITTIMESTAMP_CTXTID, &mut wait).map(|()| timestamp)
    };
    match result {
        Ok(observed) => Ok(timestamp_reached(observed, timestamp).then_some(observed)),
        Err(e) if e.raw_os_error() == Some(libc::ETIMEDOUT) => Ok(None),
        Err(e) => Err(e),
    }
}

/// The last timestamp `context_id` has retired (one `IOCTL_KGSL_READTIMESTAMP`, no wait).
fn read_retired_timestamp(fd: &OwnedFd, context_id: u32) -> io::Result<u32> {
    let mut read = KgslReadTimestamp { context_id, kind: KGSL_TIMESTAMP_RETIRED, timestamp: 0 };
    raw_kgsl_ioctl(fd.as_fd(), IOCTL_KGSL_READTIMESTAMP, &mut read).map(|()| read.timestamp)
}

/// `struct kgsl_timestamp_event` (msm_kgsl.h): ask KGSL for an event when `context_id` retires `timestamp`.
#[repr(C)]
struct KgslTimestampEvent {
    kind: i32,
    timestamp: u32,
    context_id: u32,
    private: u64,
    len: u64,
}

/// `struct kgsl_timestamp_event_fence`: the sync_file KGSL returns for a `KGSL_TIMESTAMP_EVENT_FENCE`.
#[repr(C)]
struct KgslTimestampEventFence {
    fence_fd: i32,
}

const KGSL_TIMESTAMP_EVENT_FENCE: i32 = 2;
const IOCTL_KGSL_TIMESTAMP_EVENT: u32 = iowr(KGSL_IOC_TYPE, 0x33, size_of::<KgslTimestampEvent>());

/// A sync_file that signals once `context_id` has retired `timestamp`: the acquire fence of a KMS flip of what
/// that submission wrote, so no CPU thread waits for the GPU before the flip.
pub fn timestamp_fence(fd: BorrowedFd<'_>, context_id: u32, timestamp: u32) -> io::Result<OwnedFd> {
    let mut fence = KgslTimestampEventFence { fence_fd: -1 };
    let mut event = KgslTimestampEvent {
        kind: KGSL_TIMESTAMP_EVENT_FENCE,
        timestamp,
        context_id,
        private: (&mut fence as *mut KgslTimestampEventFence) as u64,
        len: size_of::<KgslTimestampEventFence>() as u64,
    };
    raw_kgsl_ioctl(fd, IOCTL_KGSL_TIMESTAMP_EVENT, &mut event)?;
    if fence.fence_fd < 0 {
        return Err(io::Error::other("KGSL gave no fence for the timestamp"));
    }
    // SAFETY: KGSL made this descriptor for us and nothing else owns it.
    Ok(unsafe { OwnedFd::from_raw_fd(fence.fence_fd) })
}

fn kgsl_ioctl<T>(fd: &OwnedFd, req: u32, arg: &mut T) -> io::Result<()> {
    raw_kgsl_ioctl(fd.as_fd(), req, arg)
}

fn raw_kgsl_ioctl<T>(fd: BorrowedFd<'_>, req: u32, arg: &mut T) -> io::Result<()> {
    // SAFETY: Caller passes a matching KGSL UAPI struct pointer for `req`.
    let rc = unsafe { libc::ioctl(fd.as_raw_fd(), req as _, arg as *mut T) };
    if rc < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

fn get_property<T: Default>(fd: &OwnedFd, kind: u32) -> io::Result<T> {
    let mut val = T::default();
    let mut prop = KgslDeviceGetproperty { kind, value: (&mut val as *mut T).cast(), sizebytes: size_of::<T>() };
    kgsl_ioctl(fd, IOCTL_KGSL_DEVICE_GETPROPERTY, &mut prop)?;
    Ok(val)
}

/// Real `/dev/kgsl-3d0` backend for [`NativeAdrenoSession`](crate::native_adreno_backend::NativeAdrenoSession).
/// A KGSL allocation the host writes PM4 into (the panel copy): mapped write-combined at a GPU address KGSL picks,
/// outside the client's own (SVM) addresses, and the fence of its last submission.
/// Where in a host IB the GPU writes the always-on counter before and after its words (two u64): the panel copy's
/// own GPU time, logged as `panel copy: ...` (a lasting line, every [`COPY_REPORT_EVERY`] copies).
const HOST_IB_TS_AT: usize = 3072;
const COPY_REPORT_EVERY: u64 = 1200;
const CP_WAIT_FOR_IDLE: u32 = 0x26;
const CP_REG_TO_MEM: u32 = 0x3e;
/// REG_A6XX_CP_ALWAYS_ON_COUNTER, 19.2 MHz on the A7xx (as V2's NM-PROF reads it).
const CP_ALWAYS_ON_COUNTER: u32 = 0x980;

fn pm4_odd_parity(v: u32) -> u32 {
    let mut v = v ^ (v >> 16);
    v ^= v >> 8;
    v ^= v >> 4;
    (!0x6996u32 >> (v & 0xf)) & 1
}

/// A type-7 PM4 packet header (Mesa's pm4_pkt7_hdr).
fn pkt7(opcode: u32, count: u32) -> u32 {
    0x7000_0000 | count | pm4_odd_parity(count) << 15 | (opcode & 0x7f) << 16 | pm4_odd_parity(opcode) << 23
}

/// Wait for idle, then the always-on counter's 64 bits to `va`.
fn timestamp_to(va: u64) -> [u32; 5] {
    let reg_to_mem = CP_ALWAYS_ON_COUNTER | 2 << 18 | 1 << 30;
    [pkt7(CP_WAIT_FOR_IDLE, 0), pkt7(CP_REG_TO_MEM, 3), reg_to_mem, va as u32, (va >> 32) as u32]
}

/// `words` between two timestamps written to `ts_va` and `ts_va + 8`.
fn timed_words(words: &[u32], ts_va: u64) -> Vec<u32> {
    let mut out = Vec::with_capacity(words.len() + 10);
    out.extend_from_slice(&timestamp_to(ts_va));
    out.extend_from_slice(words);
    out.extend_from_slice(&timestamp_to(ts_va + 8));
    out
}

struct HostIb {
    id: u32,
    gpuaddr: u64,
    ptr: *mut c_void,
    bytes: usize,
    fence: u64,
}

/// Host IBs per backend: a frame's copy is submitted every swap and retires within a frame, so a slot comes round
/// again only after three more swaps.
const HOST_IBS: usize = 4;
const HOST_IB_BYTES: usize = 4096;
/// How long a host IB slot may still be on the GPU when its turn comes round (a stalled GPU: refuse the copy).
const HOST_IB_WAIT_NS: u64 = 100_000_000;

fn alloc_host_ib(fd: &OwnedFd) -> io::Result<HostIb> {
    let mut alloc = KgslGpumemAllocId {
        id: 0,
        flags: KGSL_CACHEMODE_WRITECOMBINE,
        size: HOST_IB_BYTES,
        mmapsize: 0,
        gpuaddr: 0,
        pad: [0; 2],
    };
    kgsl_ioctl(fd, IOCTL_KGSL_GPUMEM_ALLOC_ID, &mut alloc)?;
    // SAFETY: a KGSL fd and the offset of the allocation just made; the kernel picks the address.
    let ptr = unsafe {
        libc::mmap(
            std::ptr::null_mut(),
            alloc.mmapsize,
            libc::PROT_READ | libc::PROT_WRITE,
            libc::MAP_SHARED,
            fd.as_raw_fd(),
            (i64::from(alloc.id)) << 12,
        )
    };
    if ptr == libc::MAP_FAILED || alloc.mmapsize < HOST_IB_BYTES || alloc.gpuaddr == 0 {
        let err = if ptr == libc::MAP_FAILED {
            io::Error::last_os_error()
        } else {
            // SAFETY: the mapping above succeeded.
            unsafe { libc::munmap(ptr, alloc.mmapsize) };
            io::Error::other("KGSL gave a host IB no usable mapping")
        };
        let mut free = KgslGpumemFreeId { id: alloc.id, pad: 0 };
        let _ = kgsl_ioctl(fd, IOCTL_KGSL_GPUMEM_FREE_ID, &mut free);
        return Err(err);
    }
    Ok(HostIb { id: alloc.id, gpuaddr: alloc.gpuaddr as u64, ptr, bytes: alloc.mmapsize, fence: 0 })
}

pub struct RealKgslBackend {
    fd: OwnedFd,
    info: AbiDeviceInfo,
    params: AbiParams,
    default_ctx: u32,
    contexts: Vec<u32>,
    bos: BTreeMap<u64, KgslBo>,
    next_handle: u64,
    next_fence: u64,
    fences: BTreeMap<u64, (u32, u32)>,
    retired: BTreeSet<u64>,
    retired_prefix: u64,
    faults: u64,
    fault_epoch: u32,
    faulted_submit: bool,
    host_ibs: Vec<HostIb>,
    /// The panel copies' GPU time since the last `panel copy:` line: (copies, ticks, longest).
    copy_ticks: (u64, u64, u64),
    next_host_ib: usize,
    /// Freed buffers waiting for the GPU work that may still name them ([`PendingFree`]), and their bytes.
    pending_frees: Vec<PendingFree>,
    pending_bytes: usize,
    /// Filled CPU backings made ahead for the sizes the client allocates ([`BackingPool`]); `None` with
    /// `IKERNEL_GPU_BACKING_POOL=0` or when its thread could not start.
    pool: Option<BackingPool>,
}

// SAFETY: the host IBs' mappings are this backend's alone, used through &mut self.
unsafe impl Send for HostIb {}

impl RealKgslBackend {
    /// Counts one panel copy's GPU time (always-on counter ticks, 19.2 MHz) and logs the mean and the longest every
    /// [`COPY_REPORT_EVERY`] copies.
    fn note_copy_ticks(&mut self, ticks: u64) {
        let (n, sum, max) = &mut self.copy_ticks;
        *n += 1;
        *sum += ticks;
        *max = (*max).max(ticks);
        if *n >= COPY_REPORT_EVERY {
            crate::host::say(&format!(
                "panel copy: {} copies, GPU {} us each, longest {} us",
                *n,
                *sum * 10 / 192 / *n,
                *max * 10 / 192
            ));
            self.copy_ticks = (0, 0, 0);
        }
    }
}

impl RealKgslBackend {
    /// Open `/dev/kgsl-3d0`, query device properties, and create the default draw context.
    pub fn open() -> io::Result<(Self, u64)> {
        // SAFETY: Valid NUL-terminated path and flags.
        let raw_fd = unsafe { libc::open(KGSL_DEVICE_NODE.as_ptr(), libc::O_RDWR | libc::O_CLOEXEC) };
        if raw_fd < 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: `raw_fd` was just returned by `open`.
        let fd = unsafe { OwnedFd::from_raw_fd(raw_fd) };
        let dev: KgslDevinfo = get_property(&fd, KGSL_PROP_DEVICE_INFO)?;
        let gmem_base: u64 = get_property(&fd, KGSL_PROP_UCHE_GMEM_VADDR).unwrap_or(dev.gmem_gpubaseaddr as u64);
        let highest_bank_bit: u32 = get_property(&fd, KGSL_PROP_HIGHEST_BANK_BIT).unwrap_or(15);
        let uche_trap_base: u64 = get_property(&fd, KGSL_PROP_UCHE_TRAP_BASE).unwrap_or(FALLBACK_UCHE_TRAP_BASE);

        let mut ctx = KgslDrawctxtCreate { flags: DEFAULT_CTX_FLAGS, drawctxt_id: 0 };
        kgsl_ioctl(&fd, IOCTL_KGSL_DRAWCTXT_CREATE, &mut ctx)?;
        let default_ctx = ctx.drawctxt_id;
        let (va_start, va_size) = probe_svm_range(&fd)?;
        if va_size < CPU_MAP_PAGE {
            return Err(io::Error::new(io::ErrorKind::Unsupported, "KGSL aperture is smaller than a guest page"));
        }
        verify_coherent_cpu_mapping(&fd, va_start)?;

        let info = AbiDeviceInfo {
            chip_id: dev.chip_id,
            gmem_bytes: dev.gmem_sizebytes.min(u32::MAX as usize) as u32,
            gmem_base,
            uche_trap_base,
            va_start,
            va_size,
            highest_bank_bit,
            ubwc_swizzle: 0x7,
            macrotile_mode: 1,
            ubwc_version: 4,
            flags: DEVICE_CLIENT_IOVA,
            reserved: 0,
        };
        let params = AbiParams {
            abi_version: ABI_VERSION,
            input_bits: (va_start + va_size - 1).ilog2() + 1,
            output_bits: 36,
            flags: PARAMS_HOST_IMPORT | PARAMS_OWNED_COHERENT | PARAMS_SUBMIT_MANIFEST_FLEX,
            max_bo_bytes: DEFAULT_MAX_BO_BYTES,
        };
        let backend = Self {
            fd,
            info,
            params,
            default_ctx,
            contexts: vec![default_ctx],
            bos: BTreeMap::new(),
            next_handle: 1,
            next_fence: 1,
            fences: BTreeMap::new(),
            retired: BTreeSet::new(),
            retired_prefix: 0,
            faults: 0,
            fault_epoch: 0,
            faulted_submit: false,
            host_ibs: Vec::new(),
            copy_ticks: (0, 0, 0),
            next_host_ib: 0,
            pending_frees: Vec::new(),
            pending_bytes: 0,
            pool: start_backing_pool(),
        };
        Ok((backend, u64::from(default_ctx)))
    }

    /// Import an existing Android `dma-buf` fd via `IOCTL_KGSL_GPUOBJ_IMPORT` and return `(handle, gpuaddr)`.
    pub fn import_dmabuf_fd(&mut self, dmabuf_fd: RawFd, io_coherent: bool) -> io::Result<(u64, u64)> {
        let fd = dmabuf_fd;
        let flags = if io_coherent { KGSL_MEMFLAGS_IOCOHERENT } else { 0 };
        let mut req = KgslGpuobjImport {
            private: (&fd as *const RawFd) as u64,
            priv_len: size_of::<RawFd>() as u64,
            flags,
            kind: KGSL_USER_MEM_TYPE_DMABUF,
            id: 0,
        };
        kgsl_ioctl(&self.fd, IOCTL_KGSL_GPUOBJ_IMPORT, &mut req)?;
        let mut info = KgslGpuobjInfo { id: req.id, ..Default::default() };
        if let Err(err) = kgsl_ioctl(&self.fd, IOCTL_KGSL_GPUOBJ_INFO, &mut info) {
            let mut free = KgslGpuobjFree { id: req.id, ..Default::default() };
            let _ = kgsl_ioctl(&self.fd, IOCTL_KGSL_GPUOBJ_FREE, &mut free);
            return Err(err);
        }
        let handle = self.next_handle;
        self.next_handle += 1;
        self.bos.insert(
            handle,
            KgslBo {
                id: req.id,
                mmapsize: info.size as usize,
                backing_bytes: 0,
                mapped_ptr: None,
                gpuaddr: Some(info.gpuaddr),
                backing: None,
                surface_offset: None,
                alignment: 4096,
            },
        );
        Ok((handle, info.gpuaddr))
    }

    fn poll_reset_stat(&mut self) {
        let mut stat: u32 = self.default_ctx;
        let mut prop = KgslDeviceGetproperty {
            kind: KGSL_PROP_GPU_RESET_STAT,
            value: (&mut stat as *mut u32).cast(),
            sizebytes: size_of::<u32>(),
        };
        if kgsl_ioctl(&self.fd, IOCTL_KGSL_DEVICE_GETPROPERTY, &mut prop).is_ok() && stat != 0 {
            self.faults += 1;
            self.fault_epoch = self.fault_epoch.wrapping_add(1);
        }
    }

    fn record_retirement(&mut self, ctx: u32, observed: u32) {
        self.fences.retain(|fence, (id, target)| {
            if *id == ctx && timestamp_reached(observed, *target) {
                self.retired.insert(*fence);
                false
            } else {
                true
            }
        });
        while self.retired.remove(&(self.retired_prefix + 1)) {
            self.retired_prefix += 1;
        }
    }
}

/// How long freeing a buffer or closing a queue waits for the GPU work already submitted to retire. Submits return
/// before the GPU runs them, so the GPU is usually still busy when the guest frees a buffer it used in the last frame.
const IDLE_WAIT_NS: u64 = 1_000_000_000;
/// Freed buffers held for running GPU work, in bytes, past which the next call waits for them as a free used to.
const PENDING_FREE_BYTES: usize = 256 << 20;

impl RealKgslBackend {
    /// Whether every (context, timestamp) has retired, waiting up to `timeout_ns` for each (0: one read each). A
    /// context closed since has retired all its work (`close_queue` waits for it).
    fn waits_retired(&mut self, waits: &[(u32, u32)], timeout_ns: u64) -> io::Result<bool> {
        for &(ctx, ts) in waits {
            if !self.contexts.contains(&ctx) {
                continue;
            }
            match wait_timestamp(self.fd.as_raw_fd(), ctx, ts, timeout_ns)? {
                Some(observed) => self.record_retirement(ctx, observed),
                None => return Ok(false),
            }
        }
        Ok(true)
    }

    /// Closes a freed buffer's CPU backing on the pool's thread when there is one: with the mapping gone it is the
    /// last reference, and closing it frees every page (p55: about 12% of the client thread's time in a drag).
    fn discard_backing(&self, backing: Option<OwnedFd>) {
        if let (Some(fd), Some(pool)) = (backing, self.pool.as_ref()) {
            pool.discard(fd);
        }
    }

    /// Frees a held buffer's GPU object and its host mapping.
    fn finish_free(&mut self, p: PendingFree) -> io::Result<()> {
        self.pending_bytes -= p.bytes;
        let freed = free_gpuobj(&self.fd, p.id);
        if let Some(ptr) = p.ptr {
            // SAFETY: the mapping of the freed BO, owned by this entry alone.
            unsafe { libc::munmap(ptr, p.bytes) };
        }
        self.discard_backing(p.backing);
        freed
    }

    /// Frees the held buffers whose GPU work has retired. Waits (as a free used to) only for a buffer whose GPU
    /// address `reuse` would map again, or for all of them past [`PENDING_FREE_BYTES`].
    ///
    /// Runs on every submit, so it reads each context's retired timestamp once (not once per held buffer and context,
    /// each read also walking the fence table), frees what has retired oldest first, and only then waits, oldest
    /// first, for what must still go.
    fn reap_frees(&mut self, reuse: Option<(u64, u64)>) -> io::Result<()> {
        let ctxs: BTreeSet<u32> = self.pending_frees.iter().flat_map(|p| p.waits.iter().map(|&(c, _)| c)).collect();
        let mut observed = BTreeMap::new();
        for ctx in ctxs {
            if self.contexts.contains(&ctx) {
                let obs = read_retired_timestamp(&self.fd, ctx)?;
                self.record_retirement(ctx, obs);
                observed.insert(ctx, obs);
            }
        }
        let contexts = &self.contexts;
        let retired = |p: &PendingFree| {
            p.waits
                .iter()
                .all(|&(c, ts)| !contexts.contains(&c) || observed.get(&c).is_some_and(|&o| timestamp_reached(o, ts)))
        };
        let (done, held): (Vec<_>, Vec<_>) = std::mem::take(&mut self.pending_frees).into_iter().partition(retired);
        self.pending_frees = held;
        let mut result = Ok(());
        for p in done {
            let freed = self.finish_free(p);
            if result.is_ok() {
                result = freed;
            }
        }
        result?;
        let mut i = 0;
        while i < self.pending_frees.len() {
            let p = &self.pending_frees[i];
            let must = self.pending_bytes > PENDING_FREE_BYTES
                || reuse.zip(p.gpuaddr).is_some_and(|((at, n), g)| overlaps(at, n, g, p.bytes as u64));
            if !must {
                i += 1;
                continue;
            }
            let waits = p.waits.clone();
            if !self.waits_retired(&waits, IDLE_WAIT_NS)? {
                return Err(io::Error::from_raw_os_error(libc::EBUSY));
            }
            let p = self.pending_frees.remove(i);
            self.finish_free(p)?;
        }
        Ok(())
    }

    /// Waits (up to `IDLE_WAIT_NS` for each context) until every submission so far, or `only_ctx`'s, has retired.
    fn ensure_idle(&mut self, only_ctx: Option<u32>) -> io::Result<()> {
        if self.faulted_submit {
            return Err(io::Error::from_raw_os_error(libc::EIO));
        }
        // PM4 may name buffers through command streams, even when its manifest is absent.
        let mut latest = BTreeMap::new();
        for (&fence, &(id, _)) in &self.fences {
            if only_ctx.is_none_or(|ctx| ctx == id) {
                latest.insert(id, fence);
            }
        }
        for fence in latest.into_values() {
            if !self.wait_fence(fence, IDLE_WAIT_NS)? {
                return Err(io::Error::from_raw_os_error(libc::EBUSY));
            }
        }
        Ok(())
    }
}

fn timestamp_reached(observed: u32, target: u32) -> bool {
    observed.wrapping_sub(target) <= i32::MAX as u32
}

#[repr(C)]
#[derive(Default)]
struct DmaHeapAllocationData {
    len: u64,
    fd: u32,
    fd_flags: u32,
    heap_flags: u64,
}

const IOCTL_DMA_HEAP_ALLOC: u32 = iowr(b'H' as u32, 0, size_of::<DmaHeapAllocationData>());

/// Build an Adreno A6xx/A7xx PM4 Type-7 packet header with odd-parity bits.
pub const fn pm4_pkt7_hdr(opcode: u32, count: u32) -> u32 {
    let op_parity = (!opcode.count_ones()) & 1;
    let cnt_parity = (!count.count_ones()) & 1;
    (7 << 28) | (op_parity << 23) | ((opcode & 0x7f) << 16) | (cnt_parity << 15) | (count & 0x7fff)
}

fn alloc_system_dmabuf(bytes: u64) -> io::Result<OwnedFd> {
    // SAFETY: NUL-terminated static path string.
    let heap_fd = unsafe { libc::open(DMA_HEAP_SYSTEM_NODE.as_ptr(), libc::O_RDWR | libc::O_CLOEXEC) };
    if heap_fd < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: Freshly opened descriptor owned here.
    let heap = unsafe { OwnedFd::from_raw_fd(heap_fd) };
    let mut alloc =
        DmaHeapAllocationData { len: bytes, fd: 0, fd_flags: (libc::O_RDWR | libc::O_CLOEXEC) as u32, heap_flags: 0 };
    kgsl_ioctl(&heap, IOCTL_DMA_HEAP_ALLOC, &mut alloc)?;
    // SAFETY: Kernel returned a fresh owned dma-buf fd on success.
    Ok(unsafe { OwnedFd::from_raw_fd(alloc.fd as RawFd) })
}

/// The backing size of a buffer of `bytes` while the pool is on: from [`backing_pool::MIN_BYTES`] up, a size class
/// one eighth of the next power of two apart (up to a quarter more just past a power of two, an eighth near the
/// next), so buffers of nearby sizes share ready backings.
/// p54 (2026-12-25): backboardd asks for a new size on nearly every frame of a Notification Centre pull (22.6,
/// 23.9, 25.1 ... 31.4 MiB as the sheet grows), which exact sizes never matched. The client maps the larger
/// backing (it takes any view at least its size); the GPU mapping stays the buffer's own size, and a backing made on
/// the spot leaves its tail unallocated.
fn backing_class(bytes: u64) -> u64 {
    let b = bytes.next_multiple_of(CPU_MAP_PAGE);
    if b < backing_pool::MIN_BYTES {
        return b;
    }
    b.next_multiple_of((b.next_power_of_two() / 8).max(CPU_MAP_PAGE))
}

/// The ready-backing pool, unless `IKERNEL_GPU_BACKING_POOL=0`.
fn start_backing_pool() -> Option<BackingPool> {
    if std::env::var_os("IKERNEL_GPU_BACKING_POOL").is_some_and(|v| v == "0") {
        return None;
    }
    BackingPool::new(Box::new(make_filled_cpu_backing)).ok()
}

/// A CPU backing with all its pages already allocated and zeroed (one `fallocate`), for [`BackingPool`]: KGSL's
/// import then pins pages that are there instead of faulting each one in.
fn make_filled_cpu_backing(bytes: u64) -> io::Result<OwnedFd> {
    make_backing(bytes, true)
}

fn make_cpu_backing(bytes: u64) -> io::Result<OwnedFd> {
    make_backing(bytes, false)
}

fn make_backing(bytes: u64, fill: bool) -> io::Result<OwnedFd> {
    // SAFETY: Valid memfd flags and static C string.
    let fd = unsafe {
        libc::syscall(
            libc::SYS_memfd_create,
            c"oneios-native-adreno-bo".as_ptr(),
            libc::MFD_CLOEXEC | libc::MFD_ALLOW_SEALING,
        )
    };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: Successful memfd_create returned a fresh descriptor.
    let fd = unsafe { OwnedFd::from_raw_fd(fd as RawFd) };
    // SAFETY: fd is owned. Size seals prevent either process changing the pages pinned by KGSL.
    let ok = unsafe {
        libc::ftruncate(fd.as_raw_fd(), bytes as libc::off_t) == 0
            && (!fill || libc::fallocate(fd.as_raw_fd(), 0, 0, bytes as libc::off_t) == 0)
            && libc::fcntl(
                fd.as_raw_fd(),
                libc::F_ADD_SEALS,
                libc::F_SEAL_GROW | libc::F_SEAL_SHRINK | libc::F_SEAL_SEAL,
            ) == 0
    };
    if !ok {
        return Err(io::Error::last_os_error());
    }
    Ok(fd)
}

fn free_gpuobj(fd: &OwnedFd, id: u32) -> io::Result<()> {
    let mut free = KgslGpuobjFree { id, ..Default::default() };
    kgsl_ioctl(fd, IOCTL_KGSL_GPUOBJ_FREE, &mut free)
}

fn checked_surface_backing(fd: BorrowedFd<'_>, offset: u64, bytes: u64) -> io::Result<OwnedFd> {
    let end = offset
        .checked_add(bytes)
        .filter(|_| bytes != 0 && (bytes | offset) & (PAGE_BYTES - 1) == 0)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "unaligned or overflowing IOSurface range"))?;
    // Check the shrink seal before reading size. File length cannot decrease after this check. iKernel's Mach memory
    // entry files cannot be sealed (they are files on disk) but are only ever grown, and KGSL pins the pages it maps.
    // SAFETY: The fd is borrowed and remains open throughout these calls.
    let seals = unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_GET_SEALS) };
    let mode = unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_GETFL) };
    let sealed = seals >= 0 && seals & libc::F_SEAL_SHRINK != 0;
    if !(sealed || is_memory_entry_file(fd)) || mode < 0 || mode & libc::O_ACCMODE != libc::O_RDWR {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "IOSurface backing must be writable and shrink-sealed",
        ));
    }
    // SAFETY: fstat initializes stat on success and its pointer is valid.
    let mut stat = unsafe { std::mem::zeroed::<libc::stat>() };
    if unsafe { libc::fstat(fd.as_raw_fd(), &mut stat) } != 0 {
        return Err(io::Error::last_os_error());
    }
    if stat.st_mode & libc::S_IFMT != libc::S_IFREG || !matches!(u64::try_from(stat.st_size), Ok(len) if end <= len) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "IOSurface range exceeds backing file"));
    }
    fd.try_clone_to_owned()
}

/// A Mach memory entry's backing file from iKernel (`<scratch>/.ikernel-shm/mem-<id>`), which iKernel never
/// shrinks.
fn is_memory_entry_file(fd: BorrowedFd<'_>) -> bool {
    std::fs::read_link(format!("/proc/self/fd/{}", fd.as_raw_fd()))
        .is_ok_and(|target| is_memory_entry_path(target.as_os_str().as_encoded_bytes()))
}

fn is_memory_entry_path(path: &[u8]) -> bool {
    const TAG: &[u8] = b"/.ikernel-shm/mem-";
    path.windows(TAG.len()).rposition(|w| w == TAG).is_some_and(|at| {
        let id = &path[at + TAG.len()..];
        !id.is_empty() && id.iter().all(u8::is_ascii_digit)
    })
}

fn import_cpu_backing(fd: &OwnedFd, va: u64, bytes: u64, read_only: bool) -> io::Result<u32> {
    let required = u64::from(KGSL_MEMFLAGS_USE_CPU_MAP | KGSL_CACHEMODE_WRITEBACK)
        | KGSL_MEMFLAGS_IOCOHERENT
        | if read_only { KGSL_MEMFLAGS_GPU_READ_ONLY } else { 0 };
    let mut import = KgslGpuobjImport {
        private: (&va as *const u64) as u64,
        priv_len: bytes,
        flags: required,
        kind: KGSL_USER_MEM_TYPE_ADDR,
        id: 0,
    };
    kgsl_ioctl(fd, IOCTL_KGSL_GPUOBJ_IMPORT, &mut import)?;
    let mut info = KgslGpuobjInfo { id: import.id, ..Default::default() };
    let result = kgsl_ioctl(fd, IOCTL_KGSL_GPUOBJ_INFO, &mut info).and_then(|()| {
        if info.gpuaddr != va || info.size != bytes || info.flags & required != required {
            Err(io::Error::new(io::ErrorKind::Unsupported, "KGSL could not guarantee exact coherent SVM mapping"))
        } else {
            Ok(import.id)
        }
    });
    if result.is_err() {
        let _ = free_gpuobj(fd, import.id);
    }
    result
}

fn verify_coherent_cpu_mapping(fd: &OwnedFd, va: u64) -> io::Result<()> {
    let backing = make_cpu_backing(2 * CPU_MAP_PAGE)?;
    // SAFETY: Fresh memfd backed by a sealed 16 KiB mapping. NOREPLACE does not replace any other mapping.
    let ptr = unsafe {
        libc::mmap(
            va as *mut c_void,
            CPU_MAP_PAGE as usize,
            libc::PROT_READ | libc::PROT_WRITE,
            libc::MAP_SHARED | MAP_FIXED_NOREPLACE,
            backing.as_raw_fd(),
            CPU_MAP_PAGE as libc::off_t,
        )
    };
    if ptr == libc::MAP_FAILED {
        return Err(io::Error::last_os_error());
    }
    let result = if ptr as u64 == va {
        import_cpu_backing(fd, va, CPU_MAP_PAGE, false).and_then(|id| free_gpuobj(fd, id))
    } else {
        Err(io::Error::new(io::ErrorKind::Unsupported, "host did not honor exact SVM address"))
    };
    // SAFETY: The temporary mmap above succeeded and is owned by this probe.
    unsafe { libc::munmap(ptr, CPU_MAP_PAGE as usize) };
    result
}

fn probe_svm_bound(fd: &OwnedFd, hint: usize) -> io::Result<(u64, u64)> {
    let mut alloc = KgslGpumemAllocId {
        id: 0,
        flags: KGSL_MEMFLAGS_USE_CPU_MAP | KGSL_CACHEMODE_WRITECOMBINE,
        size: 4096,
        mmapsize: 0,
        gpuaddr: 0,
        pad: [0; 2],
    };
    kgsl_ioctl(fd, IOCTL_KGSL_GPUMEM_ALLOC_ID, &mut alloc)?;
    let off = (i64::from(alloc.id)) << 12;
    // SAFETY: Valid KGSL fd and freshly allocated BO offset with non-FIXED hint.
    let p = unsafe {
        libc::mmap(
            hint as *mut c_void,
            alloc.mmapsize,
            libc::PROT_READ | libc::PROT_WRITE,
            libc::MAP_SHARED,
            fd.as_raw_fd(),
            off,
        )
    };
    let res = if p == libc::MAP_FAILED {
        Err(io::Error::last_os_error())
    } else {
        let addr = p as u64;
        // SAFETY: Unmapping the temporary probe mapping created above.
        unsafe { libc::munmap(p, alloc.mmapsize) };
        Ok((addr, alloc.mmapsize as u64))
    };
    let mut free = KgslGpumemFreeId { id: alloc.id, pad: 0 };
    let _ = kgsl_ioctl(fd, IOCTL_KGSL_GPUMEM_FREE_ID, &mut free);
    res
}

fn svm_addr_pins(fd: &OwnedFd, addr: u64) -> bool {
    let mut alloc = KgslGpumemAllocId {
        id: 0,
        flags: KGSL_MEMFLAGS_USE_CPU_MAP | KGSL_CACHEMODE_WRITECOMBINE,
        size: 4096,
        mmapsize: 0,
        gpuaddr: 0,
        pad: [0; 2],
    };
    if kgsl_ioctl(fd, IOCTL_KGSL_GPUMEM_ALLOC_ID, &mut alloc).is_err() {
        return false;
    }
    let off = (i64::from(alloc.id)) << 12;
    // SAFETY: Valid KGSL fd and freshly allocated BO offset pinned with MAP_FIXED_NOREPLACE.
    let p = unsafe {
        libc::mmap(
            addr as *mut c_void,
            alloc.mmapsize,
            libc::PROT_READ | libc::PROT_WRITE,
            libc::MAP_SHARED | MAP_FIXED_NOREPLACE,
            fd.as_raw_fd(),
            off,
        )
    };
    let pinned = if p == libc::MAP_FAILED {
        false
    } else {
        let ok = p as u64 == addr;
        // SAFETY: Unmapping the temporary probe mapping created above.
        unsafe { libc::munmap(p, alloc.mmapsize) };
        ok
    };
    let mut free = KgslGpumemFreeId { id: alloc.id, pad: 0 };
    let _ = kgsl_ioctl(fd, IOCTL_KGSL_GPUMEM_FREE_ID, &mut free);
    pinned
}

/// Walk down from `hi` in doubling steps for SM8550 kernels where `mmap(0x1000)` returns the top page.
fn find_svm_low_from_top(fd: &OwnedFd, hi: u64) -> Option<u64> {
    const PAGE: u64 = 4096;
    let mut good = hi.checked_sub(PAGE)?;
    if !svm_addr_pins(fd, good) {
        return None;
    }
    let mut step = PAGE;
    let mut bad = loop {
        step = step.saturating_mul(2);
        if step >= hi {
            break 0;
        }
        let addr = hi - step;
        if svm_addr_pins(fd, addr) {
            good = addr;
        } else {
            break addr;
        }
    };
    while good - bad > PAGE {
        let mid = bad + (((good - bad) / 2) & !(PAGE - 1));
        if mid <= bad || mid >= good {
            break;
        }
        if svm_addr_pins(fd, mid) {
            good = mid;
        } else {
            bad = mid;
        }
    }
    Some(good)
}

fn probe_svm_range(fd: &OwnedFd) -> io::Result<(u64, u64)> {
    // Use a fresh KGSL BO for each bound: KGSL rejects re-mapping a USE_CPU_MAP BO after munmap.
    let (lo_hint, _) = probe_svm_bound(fd, 0x1000)?;
    let (hi, hi_len) = probe_svm_bound(fd, 0x7f_0000_0000)?;
    let hi_end = hi.checked_add(hi_len).ok_or_else(|| io::Error::other("SVM high overflow"))?;
    let lo = if lo_hint.saturating_add(hi_len) >= hi_end {
        find_svm_low_from_top(fd, hi_end).unwrap_or(lo_hint)
    } else {
        lo_hint
    };
    if hi_end <= lo {
        return Err(io::Error::other("invalid probed SVM range"));
    }
    Ok((lo, hi_end - lo))
}

fn step_err(step: &str, err: io::Error) -> io::Error {
    io::Error::new(err.kind(), format!("{step}: {err}"))
}

struct SelftestCpuView(*mut u32, usize);

impl Drop for SelftestCpuView {
    fn drop(&mut self) {
        // SAFETY: This view owns its separate mmap.
        unsafe { libc::munmap(self.0.cast(), self.1) };
    }
}

// Map the BO for KGSL and access it via a second mapping of the exported fd.
fn selftest_bo(session: &mut NativeAdrenoSession<RealKgslBackend>, iova: u64) -> io::Result<(u64, SelftestCpuView)> {
    let bo = session
        .bo_alloc(AbiBoAlloc { bytes: 4096, align_log2: 12, contiguous: 0 })
        .map_err(|e| step_err("bo_alloc", e))?;
    let mapped = session
        .bo_map(AbiBoMap { handle: bo, iova, permissions: 3, writeback: 0, shareability: 2, reserved: 0 })
        .map_err(|e| step_err(&format!("bo_map({iova:#x})"), e))?;
    if mapped != iova {
        return Err(io::Error::other("KGSL did not map the requested self-test IOVA"));
    }
    let (fd, bytes) = session.cpu_backing(bo)?;
    if bytes != CPU_MAP_PAGE {
        return Err(io::Error::other("CPU backing was not padded to a guest page"));
    }
    Ok((bo, selftest_view(fd.as_fd(), 0, bytes)?))
}

fn selftest_view(fd: BorrowedFd<'_>, offset: u64, bytes: u64) -> io::Result<SelftestCpuView> {
    // SAFETY: Callers own a sealed backing file with enough space at the requested offset.
    let ptr = unsafe {
        libc::mmap(
            std::ptr::null_mut(),
            bytes as usize,
            libc::PROT_READ | libc::PROT_WRITE,
            libc::MAP_SHARED,
            fd.as_raw_fd(),
            offset as libc::off_t,
        )
    };
    if ptr == libc::MAP_FAILED {
        return Err(io::Error::last_os_error());
    }
    Ok(SelftestCpuView(ptr.cast(), bytes as usize))
}

/// Check a fenced GPU write from an IB into a second BO and import a dma-buf.
pub fn selftest_native_adreno() -> io::Result<String> {
    let (backend, default_q) = RealKgslBackend::open().map_err(|e| step_err("open", e))?;
    let info = backend.device_info();
    if info.va_size < 2 * CPU_MAP_PAGE {
        return Err(io::Error::other("probed SVM aperture cannot hold two 16 KiB CPU mappings"));
    }
    let mut session = NativeAdrenoSession::new(backend, default_q);
    let ib_iova = info.va_start;
    let dst_iova = info.va_start + info.va_size - CPU_MAP_PAGE;
    let (bo, ib) = selftest_bo(&mut session, ib_iova)?;
    let surface = make_cpu_backing(2 * CPU_MAP_PAGE).map_err(|e| step_err("create_surface", e))?;
    let dst_bo = session
        .import_surface(surface.as_fd(), CPU_MAP_PAGE, CPU_MAP_PAGE)
        .map_err(|e| step_err("import_surface", e))?;
    let mapped = session
        .bo_map(AbiBoMap { handle: dst_bo, iova: dst_iova, permissions: 3, writeback: 0, shareability: 2, reserved: 0 })
        .map_err(|e| step_err("map_surface", e))?;
    if mapped != dst_iova {
        return Err(io::Error::other("KGSL did not map the requested IOSurface IOVA"));
    }
    let dst = selftest_view(surface.as_fd(), CPU_MAP_PAGE, CPU_MAP_PAGE)?;

    const EXPECTED: u32 = 0x1357_2468;
    let words = [
        pm4_pkt7_hdr(PM4_CP_NOP, 0),
        pm4_pkt7_hdr(PM4_CP_MEM_WRITE, 3),
        dst_iova as u32,
        (dst_iova >> 32) as u32,
        EXPECTED,
    ];
    // SAFETY: Both are live CPU aliases and the IB fits in its BO.
    unsafe {
        dst.0.write_volatile(0);
        for (i, word) in words.into_iter().enumerate() {
            ib.0.add(i).write_volatile(word);
        }
    }

    let mut m21 = [0u8; FLEX_HEADER_BYTES + 2 * ENTRY_BYTES];
    m21[0..4].copy_from_slice(&1u32.to_le_bytes());
    m21[4..8].copy_from_slice(&1u32.to_le_bytes());
    m21[8..12].copy_from_slice(&(MANIFEST_FLAG_HAS_MANIFEST | MANIFEST_FLAG_COMPLETE).to_le_bytes());
    m21[48..56].copy_from_slice(&bo.to_le_bytes());
    m21[56..64].copy_from_slice(&ib_iova.to_le_bytes());
    m21[64..72].copy_from_slice(&((words.len() * 4) as u64).to_le_bytes());
    m21[72..80].copy_from_slice(&dst_bo.to_le_bytes());
    m21[84..88].copy_from_slice(&(1u32 | (1 << 31)).to_le_bytes());
    let fence = session.submit_method_21(&m21).map_err(|e| step_err("submit_method_21", e))?;
    let _ = session.wait_fence(AbiWaitFence { fence, timeout_ns: 0 }).map_err(|e| step_err("poll_fence", e))?;
    let retired =
        session.wait_fence(AbiWaitFence { fence, timeout_ns: 2_000_000_000 }).map_err(|e| step_err("wait_fence", e))?;
    if !retired {
        return Err(io::Error::new(io::ErrorKind::TimedOut, "CP_MEM_WRITE fence wait timed out"));
    }
    // SAFETY: The destination is still mapped and the GPU has retired the write.
    let readback = unsafe { dst.0.read_volatile() };
    if readback != EXPECTED {
        return Err(io::Error::other(format!("CP_MEM_WRITE readback {readback:#x}, expected {EXPECTED:#x}")));
    }

    let dmabuf = alloc_system_dmabuf(4096).map_err(|e| step_err("alloc_system_dmabuf", e))?;
    let (imp_bo, imp_gpuaddr) = session
        .bo_import_fd(dmabuf.as_raw_fd(), AbiBoImport { address: 0, bytes: 4096 })
        .map_err(|e| step_err("bo_import_fd", e))?;
    drop(dmabuf);
    drop((ib, dst));
    let faults = session.backend().status().faults;
    session.bo_free(imp_bo).map_err(|e| step_err("bo_free(import)", e))?;
    session.bo_free(dst_bo).map_err(|e| step_err("bo_free(destination)", e))?;
    session.bo_free(bo).map_err(|e| step_err("bo_free(ib)", e))?;
    Ok(format!(
        "NativeAdreno selftest OK: chip_id={:#x} va={:#x}+{:#x} ib_fence={} retired={} readback={:#x} dmabuf_gpuaddr={:#x} faults={}",
        info.chip_id, info.va_start, info.va_size, fence, retired, readback, imp_gpuaddr, faults
    ))
}

/// Receive a datagram/packet together with an optional `SCM_RIGHTS` fd (closing any extra fds).
pub fn recv_fd_msg(sock: RawFd, buf: &mut [u8]) -> io::Result<(usize, Option<OwnedFd>)> {
    let mut iov = libc::iovec { iov_base: buf.as_mut_ptr().cast(), iov_len: buf.len() };
    // Room for up to 4 fds in ancillary data so extras can be safely closed.
    let mut cmsg_buf = [0u64; 16];
    let mut msg: libc::msghdr = unsafe { std::mem::zeroed() };
    msg.msg_iov = &mut iov;
    msg.msg_iovlen = 1;
    msg.msg_control = cmsg_buf.as_mut_ptr().cast();
    msg.msg_controllen = size_of::<[u64; 16]>() as _;
    // SAFETY: Valid socket fd, iovec, and zeroed control buffer.
    let n = unsafe { libc::recvmsg(sock, &mut msg, libc::MSG_CMSG_CLOEXEC) };
    if n < 0 {
        return Err(io::Error::last_os_error());
    }
    let mut received: Option<OwnedFd> = None;
    // SAFETY: Walking kernel-populated ancillary control messages inside `cmsg_buf`.
    unsafe {
        let mut c = libc::CMSG_FIRSTHDR(&msg);
        while !c.is_null() {
            if (*c).cmsg_level == libc::SOL_SOCKET && (*c).cmsg_type == libc::SCM_RIGHTS {
                let hdr_len = libc::CMSG_LEN(0) as usize;
                let data_len = ((*c).cmsg_len as usize).saturating_sub(hdr_len);
                let data = libc::CMSG_DATA(c);
                let count = data_len / size_of::<RawFd>();
                for i in 0..count {
                    let mut fd: RawFd = -1;
                    std::ptr::copy_nonoverlapping(
                        data.add(i * size_of::<RawFd>()),
                        (&mut fd as *mut RawFd).cast(),
                        size_of::<RawFd>(),
                    );
                    if fd >= 0 {
                        if received.is_none() {
                            received = Some(OwnedFd::from_raw_fd(fd));
                        } else {
                            libc::close(fd);
                        }
                    }
                }
            }
            c = libc::CMSG_NXTHDR(&msg, c);
        }
    }
    Ok((n as usize, received))
}

// SAFETY: The raw pointers are this backend's own mappings of its BOs; the session that owns it (one lock across the
// client's channels) is the only way to them, so moving it to the thread that serves the channel is sound.
unsafe impl Send for RealKgslBackend {}

impl KgslBackend for RealKgslBackend {
    fn device_info(&self) -> AbiDeviceInfo {
        self.info
    }

    fn params(&self) -> AbiParams {
        self.params
    }

    fn alloc_bo(&mut self, req: AbiBoAlloc) -> io::Result<u64> {
        if req.contiguous != 0 {
            return Err(io::Error::new(io::ErrorKind::Unsupported, "CPU backing cannot promise contiguous pages"));
        }
        let backing_bytes = match self.pool {
            Some(_) => backing_class(req.bytes),
            None => req.bytes.next_multiple_of(CPU_MAP_PAGE),
        };
        let backing = match self.pool.as_ref().and_then(|pool| pool.take(backing_bytes)) {
            Some(ready) => ready,
            None => make_cpu_backing(backing_bytes)?,
        };
        let handle = self.next_handle;
        self.next_handle += 1;
        self.bos.insert(
            handle,
            KgslBo {
                id: 0,
                mmapsize: req.bytes as usize,
                backing_bytes,
                gpuaddr: None,
                mapped_ptr: None,
                backing: Some(backing),
                surface_offset: None,
                alignment: 1 << req.align_log2,
            },
        );
        Ok(handle)
    }

    fn import_bo(&mut self, _req: AbiBoImport) -> io::Result<u64> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "host BO import requires dma-buf fd passing via KGSL_GPUOBJ_IMPORT",
        ))
    }

    fn import_dmabuf_fd(&mut self, fd: RawFd, req: AbiBoImport) -> io::Result<(u64, u64)> {
        let _ = req;
        RealKgslBackend::import_dmabuf_fd(self, fd, true)
    }

    fn import_surface(&mut self, fd: BorrowedFd<'_>, offset: u64, bytes: u64) -> io::Result<u64> {
        if bytes > self.params.max_bo_bytes {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "IOSurface range exceeds maximum BO size"));
        }
        let backing = checked_surface_backing(fd, offset, bytes)?;
        let handle = self.next_handle;
        self.next_handle += 1;
        self.bos.insert(
            handle,
            KgslBo {
                id: 0,
                mmapsize: bytes as usize,
                backing_bytes: bytes,
                gpuaddr: None,
                mapped_ptr: None,
                backing: Some(backing),
                surface_offset: Some(offset),
                alignment: PAGE_BYTES,
            },
        );
        Ok(handle)
    }

    fn map_bo(&mut self, backend_handle: u64, req: AbiBoMap) -> io::Result<u64> {
        // A freed buffer still held at this address must go first: KGSL and the host mapping both need the range.
        let unmapped = self.bos.get(&backend_handle).filter(|b| b.gpuaddr.is_none()).map(|b| b.mmapsize as u64);
        if let (Some(bytes), false) = (unmapped, self.pending_frees.is_empty()) {
            self.reap_frees(Some((req.iova, bytes)))?;
        }
        let bo = self
            .bos
            .get_mut(&backend_handle)
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "unknown KGSL BO"))?;
        if let Some(addr) = bo.gpuaddr {
            if addr == req.iova {
                return Ok(addr);
            }
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "KGSL BO is already mapped at another address"));
        }
        let backing = bo.backing.as_ref().ok_or_else(|| io::Error::other("unmapped BO has no CPU backing"))?;
        let limit = self.info.va_start + self.info.va_size;
        if req.iova % bo.alignment != 0 || req.iova > limit.saturating_sub(bo.mmapsize as u64) {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "misaligned or oversized CPU backing"));
        }
        if req.reserved != 0 {
            return Err(io::Error::new(io::ErrorKind::Unsupported, "shared backing uses coherent cached pages"));
        }
        // SAFETY: Sealed memfd sized to the requested map. NOREPLACE preserves existing process mappings.
        let ptr = unsafe {
            libc::mmap(
                req.iova as *mut c_void,
                bo.mmapsize,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_SHARED | MAP_FIXED_NOREPLACE,
                backing.as_raw_fd(),
                bo.surface_offset.unwrap_or(0) as libc::off_t,
            )
        };
        if ptr == libc::MAP_FAILED {
            return Err(io::Error::last_os_error());
        }
        let result = if ptr as u64 == req.iova {
            import_cpu_backing(&self.fd, req.iova, bo.mmapsize as u64, req.permissions & 2 == 0)
        } else {
            Err(io::Error::other("host mapping returned a different address"))
        };
        match result {
            Ok(id) => {
                bo.id = id;
                bo.mapped_ptr = Some(ptr);
                bo.gpuaddr = Some(req.iova);
                Ok(req.iova)
            }
            Err(error) => {
                // SAFETY: Undo our successful mmap on every import failure.
                unsafe { libc::munmap(ptr, bo.mmapsize) };
                Err(error)
            }
        }
    }

    fn cpu_backing(&self, backend_handle: u64) -> io::Result<(OwnedFd, u64)> {
        let bo =
            self.bos.get(&backend_handle).ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "unknown KGSL BO"))?;
        let backing = bo
            .backing
            .as_ref()
            .filter(|_| bo.surface_offset.is_none())
            .ok_or_else(|| io::Error::new(io::ErrorKind::Unsupported, "BO has no shareable CPU mapping"))?;
        Ok((backing.try_clone()?, bo.backing_bytes))
    }

    fn free_bo(&mut self, backend_handle: u64) -> io::Result<()> {
        let bo =
            self.bos.get(&backend_handle).ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "unknown KGSL BO"))?;
        let id = bo.id;
        if id != 0 {
            if self.faulted_submit {
                return Err(io::Error::from_raw_os_error(libc::EIO));
            }
            // PM4 may name buffers through command streams, even when its manifest is absent: the buffer stays until
            // the work submitted before this free retires, without holding up the caller.
            let waits = latest_waits(&self.fences);
            let bo = self.bos.remove(&backend_handle).unwrap();
            self.pending_bytes += bo.mmapsize;
            self.pending_frees.push(PendingFree {
                id,
                ptr: bo.mapped_ptr,
                bytes: bo.mmapsize,
                gpuaddr: bo.gpuaddr,
                backing: bo.backing,
                waits,
            });
            return self.reap_frees(None);
        }
        let bo = self.bos.remove(&backend_handle).unwrap();
        if let Some(ptr) = bo.mapped_ptr {
            // SAFETY: Matching mmap owned by the removed BO.
            unsafe { libc::munmap(ptr, bo.mmapsize) };
        }
        self.discard_backing(bo.backing);
        Ok(())
    }

    fn create_queue(&mut self) -> io::Result<u64> {
        let mut ctx = KgslDrawctxtCreate { flags: DEFAULT_CTX_FLAGS, drawctxt_id: 0 };
        kgsl_ioctl(&self.fd, IOCTL_KGSL_DRAWCTXT_CREATE, &mut ctx)?;
        self.contexts.push(ctx.drawctxt_id);
        Ok(u64::from(ctx.drawctxt_id))
    }

    fn close_queue(&mut self, backend_queue: u64) -> io::Result<()> {
        let ctx_id = backend_queue as u32;
        self.ensure_idle(Some(ctx_id))?;
        let mut destroy = KgslDrawctxtDestroy { drawctxt_id: ctx_id };
        kgsl_ioctl(&self.fd, IOCTL_KGSL_DRAWCTXT_DESTROY, &mut destroy)?;
        self.contexts.retain(|&id| id != ctx_id);
        Ok(())
    }

    fn submit_ibs(&mut self, backend_queue: u64, ibs: &[Ib], _wait_fence: u64) -> io::Result<u64> {
        if !self.pending_frees.is_empty() {
            // Each frame gives the held buffers back as their work retires (one timestamp read each).
            let _ = self.reap_frees(None);
        }
        if self.next_fence > u64::from(u32::MAX) || self.fences.len() + self.retired.len() >= MAX_UNCOMPACTED_FENCES {
            return Err(io::Error::from_raw_os_error(libc::EBUSY));
        }
        let cmds = pack_command_objects(ibs);
        let ctx_id = backend_queue as u32;
        let mut cmd = KgslGpuCommand {
            flags: KGSL_CMDBATCH_SUBMIT_IB_LIST,
            cmdlist: cmds.as_ptr() as u64,
            cmdsize: size_of::<KgslCommandObject>() as u32,
            numcmds: cmds.len() as u32,
            objlist: 0,
            objsize: 0,
            numobjs: 0,
            synclist: 0,
            syncsize: 0,
            numsyncs: 0,
            context_id: ctx_id,
            timestamp: 0,
        };
        if self.faulted_submit {
            return Err(io::Error::from_raw_os_error(libc::EIO));
        }
        if let Err(err) = kgsl_ioctl(&self.fd, IOCTL_KGSL_GPU_COMMAND, &mut cmd) {
            // KGSL can enqueue a command before reporting the context's earlier fault.
            // Preserve the buffers until Drop destroys the context.
            if err.raw_os_error() == Some(libc::EPROTO) {
                self.faulted_submit = true;
                self.poll_reset_stat();
            }
            return Err(err);
        }
        let fence = self.next_fence;
        self.next_fence += 1;
        self.fences.insert(fence, (ctx_id, cmd.timestamp));
        Ok(fence)
    }

    fn submit_words(&mut self, backend_queue: u64, words: &[u32]) -> io::Result<u64> {
        if words.is_empty() || std::mem::size_of_val(words) + 40 > HOST_IB_TS_AT {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "host IB too large"));
        }
        while self.host_ibs.len() < HOST_IBS {
            let ib = alloc_host_ib(&self.fd)?;
            self.host_ibs.push(ib);
        }
        let at = self.next_host_ib % HOST_IBS;
        let last = self.host_ibs[at].fence;
        if last != 0 && !self.wait_fence(last, HOST_IB_WAIT_NS)? {
            return Err(io::Error::from_raw_os_error(libc::EBUSY));
        }
        let (ptr, gpuaddr) = (self.host_ibs[at].ptr, self.host_ibs[at].gpuaddr);
        // SAFETY: the two counters at HOST_IB_TS_AT (< HOST_IB_BYTES - 16) of this backend's own mapping, which the
        // GPU wrote when the slot's last submission ran (retired above); zeroed for the next.
        let (start, end) = unsafe {
            let ts = ptr.cast::<u8>().add(HOST_IB_TS_AT).cast::<u64>();
            let seen = (ts.read_volatile(), ts.add(1).read_volatile());
            ts.write_volatile(0);
            ts.add(1).write_volatile(0);
            seen
        };
        if start != 0 && end > start {
            self.note_copy_ticks(end - start);
        }
        let words = timed_words(words, gpuaddr + HOST_IB_TS_AT as u64);
        let bytes = std::mem::size_of_val(words.as_slice());
        // SAFETY: `ptr` maps `ib.bytes` >= HOST_IB_BYTES > HOST_IB_TS_AT >= `bytes` of this backend's own
        // allocation, which the GPU no longer reads (its last submission retired above).
        unsafe { std::ptr::copy_nonoverlapping(words.as_ptr(), ptr.cast::<u32>(), words.len()) };
        let iova = gpuaddr;
        let fence = self.submit_ibs(backend_queue, &[Ib { handle: 0, iova, bytes: bytes as u64 }], 0)?;
        self.host_ibs[at].fence = fence;
        self.next_host_ib += 1;
        Ok(fence)
    }

    fn wait_fence(&mut self, fence: u64, timeout_ns: u64) -> io::Result<bool> {
        match self.fence_waiter(fence)? {
            FenceWaiter::Kgsl { fd, context_id, timestamp } => {
                let observed = wait_timestamp(fd, context_id, timestamp, timeout_ns);
                self.finish_unlocked_wait(context_id, observed)
            }
            _ => Ok(true),
        }
    }

    fn fence_waiter(&self, fence: u64) -> io::Result<FenceWaiter> {
        if fence != 0 && (fence <= self.retired_prefix || self.retired.contains(&fence)) {
            return Ok(FenceWaiter::Retired);
        }
        let &(context_id, timestamp) =
            self.fences.get(&fence).ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "unknown fence"))?;
        Ok(FenceWaiter::Kgsl { fd: self.fd.as_raw_fd(), context_id, timestamp })
    }

    fn finish_unlocked_wait(&mut self, context_id: u32, observed: io::Result<Option<u32>>) -> io::Result<bool> {
        match observed {
            Ok(Some(observed)) => {
                self.record_retirement(context_id, observed);
                Ok(true)
            }
            Ok(None) => Ok(false),
            Err(e) => {
                self.poll_reset_stat();
                Err(e)
            }
        }
    }

    fn retired_prefix(&self) -> Option<u64> {
        Some(self.retired_prefix)
    }

    fn backing_report(&self) -> Option<String> {
        let pool = self.pool.as_ref()?;
        let (taken, missed) = pool.counts();
        (taken + missed != 0).then(|| {
            format!("ready backings {taken} taken, {missed} made on the spot (session), kept: {}", pool.sizes())
        })
    }

    fn timestamp(&self) -> io::Result<u64> {
        let mut ts = 0u64;
        let source = KGSL_CALIBRATED_TIME_DOMAIN_DEVICE;
        let mut req = KgslCalibratedTimestamps {
            sources: (&source as *const u32) as u64,
            timestamps: (&mut ts as *mut u64) as u64,
            count: 1,
            ..Default::default()
        };
        match kgsl_ioctl(&self.fd, IOCTL_KGSL_READ_CALIBRATED_TIMESTAMPS, &mut req) {
            Ok(()) => Ok(ts),
            Err(e) if matches!(e.raw_os_error(), Some(libc::ENOTTY | libc::EOPNOTSUPP)) => {
                Err(io::Error::new(io::ErrorKind::Unsupported, "KGSL device clock unavailable"))
            }
            Err(e) => Err(e),
        }
    }

    fn status(&self) -> BackendStatus {
        BackendStatus { faults: self.faults, fault_epoch: self.fault_epoch, ..Default::default() }
    }

    fn drain(&mut self) -> io::Result<()> {
        while let Some(&ctx_id) = self.contexts.last() {
            // KGSL context detach discards queued work and waits for work already
            // dispatched to the ring before releasing the context.
            let mut destroy = KgslDrawctxtDestroy { drawctxt_id: ctx_id };
            kgsl_ioctl(&self.fd, IOCTL_KGSL_DRAWCTXT_DESTROY, &mut destroy)?;
            self.contexts.pop();
        }
        // No context is left, so nothing can still name a held buffer.
        for p in std::mem::take(&mut self.pending_frees) {
            self.finish_free(p)?;
        }
        Ok(())
    }
}

impl Drop for RealKgslBackend {
    fn drop(&mut self) {
        for ctx_id in std::mem::take(&mut self.contexts) {
            let mut destroy = KgslDrawctxtDestroy { drawctxt_id: ctx_id };
            let _ = kgsl_ioctl(&self.fd, IOCTL_KGSL_DRAWCTXT_DESTROY, &mut destroy);
        }
        for ib in std::mem::take(&mut self.host_ibs) {
            // SAFETY: the mapping alloc_host_ib made; the contexts that could read it are gone.
            unsafe { libc::munmap(ib.ptr, ib.bytes) };
            let mut free = KgslGpumemFreeId { id: ib.id, pad: 0 };
            let _ = kgsl_ioctl(&self.fd, IOCTL_KGSL_GPUMEM_FREE_ID, &mut free);
        }
        for p in std::mem::take(&mut self.pending_frees) {
            let _ = self.finish_free(p);
        }
        let bo_ids: Vec<KgslBo> = std::mem::take(&mut self.bos).into_values().collect();
        for bo in bo_ids {
            if let Some(ptr) = bo.mapped_ptr {
                // SAFETY: Matching `mmap` owned by this backend.
                unsafe { libc::munmap(ptr, bo.mmapsize) };
            }
            if bo.id != 0 {
                let _ = free_gpuobj(&self.fd, bo.id);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn large_backings_come_in_size_classes() {
        const MIB: u64 = 1 << 20;
        // Small ones keep their own (16 KiB-rounded) size.
        assert_eq!(backing_class(1), CPU_MAP_PAGE);
        assert_eq!(backing_class(MIB - CPU_MAP_PAGE), MIB - CPU_MAP_PAGE);
        // p54's Notification Centre sizes fall into three classes.
        let sizes = [22.6, 23.9, 25.1, 26.4, 27.6, 28.9, 30.1, 31.4].map(|m: f64| (m * MIB as f64) as u64);
        let classes: BTreeSet<u64> = sizes.iter().map(|&b| backing_class(b)).collect();
        assert_eq!(classes, BTreeSet::from([24 * MIB, 28 * MIB, 32 * MIB]));
        for b in sizes.iter().copied().chain([MIB, 3 * MIB + 1, 100 * MIB]) {
            let c = backing_class(b);
            assert!(c >= b && c % CPU_MAP_PAGE == 0, "{b} -> {c}");
            assert!(c - b < b / 4, "less than a quarter more: {b} -> {c}");
        }
        assert_eq!(backing_class(32 * MIB), 32 * MIB, "a power of two is its own class");
    }

    #[test]
    fn the_copy_is_timed_with_the_packets_v2_emits() {
        // Words V2's A740 emitter wrote in the copy (rotblit_words.rs): CP_WAIT_FOR_IDLE and a 1-word CP_EVENT_WRITE.
        assert_eq!(pkt7(0x26, 0), 0x7026_8000);
        assert_eq!(pkt7(0x46, 1), 0x7046_0001);
        assert!(crate::rotblit_words::WORDS.contains(&pkt7(0x26, 0)));
        let words = timed_words(&[0xdead_beef], 0x1_2345_6000);
        assert_eq!(words.len(), 11);
        assert_eq!(words[0], 0x7026_8000);
        assert_eq!(words[2], 0x980 | 2 << 18 | 1 << 30);
        assert_eq!((words[3], words[4]), (0x2345_6000, 1));
        assert_eq!(words[5], 0xdead_beef);
        assert_eq!((words[9], words[10]), (0x2345_6008, 1));
        assert!(std::mem::size_of_val(crate::rotblit_words::WORDS.as_slice()) + 40 <= HOST_IB_TS_AT);
    }

    #[test]
    fn surface_import_keeps_a_shared_offset_and_checks_its_range() {
        let correct = make_cpu_backing(2 * CPU_MAP_PAGE).unwrap();
        assert!(checked_surface_backing(correct.as_fd(), 1, CPU_MAP_PAGE).is_err());
        assert!(checked_surface_backing(correct.as_fd(), CPU_MAP_PAGE, 2 * CPU_MAP_PAGE).is_err());
        assert!(checked_surface_backing(correct.as_fd(), u64::MAX, CPU_MAP_PAGE).is_err());
        let regular = std::fs::File::open("/dev/zero").unwrap();
        assert!(checked_surface_backing(regular.as_fd(), 0, CPU_MAP_PAGE).is_err());
        let retained = checked_surface_backing(correct.as_fd(), CPU_MAP_PAGE, CPU_MAP_PAGE).unwrap();
        let original = selftest_view(correct.as_fd(), CPU_MAP_PAGE, CPU_MAP_PAGE).unwrap();
        // SAFETY: The alias is an owned, writable 16 KiB mapping.
        unsafe { original.0.write_volatile(0x1357_2468) };
        drop(correct);
        let alias = selftest_view(retained.as_fd(), CPU_MAP_PAGE, CPU_MAP_PAGE).unwrap();
        // SAFETY: Both views refer to the same live file slice and this test runs on one thread.
        assert_eq!(unsafe { alias.0.read_volatile() }, 0x1357_2468);
    }

    #[test]
    fn only_ikernel_memory_entry_files_may_be_unsealed() {
        assert!(is_memory_entry_path(b"/data/data/ikernel-scratch/.ikernel-shm/mem-694"));
        assert!(!is_memory_entry_path(b"/data/data/ikernel-scratch/.ikernel-shm/mem-"));
        assert!(!is_memory_entry_path(b"/data/data/ikernel-scratch/.ikernel-shm/mem-6 (deleted)"));
        assert!(!is_memory_entry_path(b"/data/local/tmp/mem-694"));
        let dir = std::env::temp_dir().join(format!("gpuhost-entry-{}", std::process::id())).join(".ikernel-shm");
        std::fs::create_dir_all(&dir).unwrap();
        let open = |name: &str| {
            let file = std::fs::OpenOptions::new().read(true).write(true).create(true).open(dir.join(name)).unwrap();
            file.set_len(2 * CPU_MAP_PAGE).unwrap();
            file
        };
        let entry = open("mem-7");
        assert!(checked_surface_backing(entry.as_fd(), CPU_MAP_PAGE, CPU_MAP_PAGE).is_ok());
        assert!(checked_surface_backing(entry.as_fd(), CPU_MAP_PAGE, 2 * CPU_MAP_PAGE).is_err());
        assert!(checked_surface_backing(open("other").as_fd(), 0, CPU_MAP_PAGE).is_err());
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }

    #[test]
    fn timestamp_retirement_survives_kgsl_counter_wrap() {
        assert_eq!(IOCTL_KGSL_READTIMESTAMP, 0xc00c_0916);
        assert!(timestamp_reached(7, 7));
        assert!(!timestamp_reached(6, 7));
        assert!(timestamp_reached(1, u32::MAX));
        assert!(!timestamp_reached(u32::MAX, 1));
    }

    #[test]
    fn timeout_conversion_rounds_up_nonzero_waits() {
        assert_eq!(timeout_ns_to_ms(0), 0);
        assert_eq!(timeout_ns_to_ms(1), 1);
        assert_eq!(timeout_ns_to_ms(1_000_000), 1);
        assert_eq!(timeout_ns_to_ms(1_000_001), 2);
        assert_eq!(timeout_ns_to_ms(u64::MAX), u32::MAX);
    }

    #[test]
    fn a_free_holds_for_the_latest_work_of_each_context() {
        let fences = BTreeMap::from([(3, (7, 10)), (4, (9, 2)), (5, (7, 11)), (6, (9, 3))]);
        assert_eq!(latest_waits(&fences), [(7, 11), (9, 3)]);
        assert!(latest_waits(&BTreeMap::new()).is_empty(), "all retired: freed at once");
    }

    #[test]
    fn a_held_buffer_blocks_only_a_mapping_over_its_range() {
        assert!(overlaps(0x1000, 0x1000, 0x1fff, 1));
        assert!(!overlaps(0x1000, 0x1000, 0x2000, 0x1000), "adjacent");
        assert!(overlaps(0x2000, 0x4000, 0x3000, 0x10));
        assert!(!overlaps(u64::MAX - 4, 8, 0, 4), "no wrap");
    }

    #[test]
    fn command_object_packing_preserves_ib_fields() {
        let ibs = [Ib { handle: 5, iova: 0x1_0000_2000, bytes: 128 }];
        let objs = pack_command_objects(&ibs);
        assert_eq!(
            objs,
            vec![KgslCommandObject { offset: 0, gpuaddr: 0x1_0000_2000, size: 128, flags: KGSL_CMDLIST_IB, id: 0 }]
        );
    }

    #[test]
    fn ioctl_numbers_encode_direction_type_and_nr() {
        assert_eq!(IOCTL_KGSL_READ_CALIBRATED_TIMESTAMPS, 0xc020_0960);
        assert_eq!((IOCTL_KGSL_GPU_COMMAND >> 30) & 3, 3);
        assert_eq!((IOCTL_KGSL_GPU_COMMAND >> 8) & 0xff, KGSL_IOC_TYPE);
        assert_eq!(IOCTL_KGSL_GPU_COMMAND & 0xff, 0x4a);
        // msm_kgsl.h: struct kgsl_timestamp_event is 32 bytes on arm64, _IOWR(0x09, 0x33).
        assert_eq!(size_of::<KgslTimestampEvent>(), 32);
        assert_eq!(std::mem::offset_of!(KgslTimestampEvent, private), 16);
        assert_eq!(IOCTL_KGSL_TIMESTAMP_EVENT, 0xc020_0933);
        assert_eq!((IOCTL_KGSL_DEVICE_WAITTIMESTAMP_CTXTID >> 30) & 3, 1);
        assert_eq!(IOCTL_KGSL_DEVICE_WAITTIMESTAMP_CTXTID & 0xff, 0x07);
        assert_eq!(size_of::<KgslGpuobjImport>(), 32);
        assert_eq!((IOCTL_KGSL_GPUOBJ_IMPORT >> 30) & 3, 3);
        assert_eq!(IOCTL_KGSL_GPUOBJ_IMPORT & 0xff, 0x48);
        assert_eq!((IOCTL_KGSL_GPUOBJ_INFO >> 30) & 3, 3);
        assert_eq!(IOCTL_KGSL_GPUOBJ_INFO & 0xff, 0x47);
        assert_eq!((IOCTL_KGSL_GPUOBJ_FREE >> 30) & 3, 1);
        assert_eq!(IOCTL_KGSL_GPUOBJ_FREE & 0xff, 0x46);
        assert_eq!(size_of::<DmaHeapAllocationData>(), 24);
        assert_eq!((IOCTL_DMA_HEAP_ALLOC >> 30) & 3, 3);
        assert_eq!((IOCTL_DMA_HEAP_ALLOC >> 8) & 0xff, b'H' as u32);
        assert_eq!(IOCTL_DMA_HEAP_ALLOC & 0xff, 0);
        assert_eq!(pm4_pkt7_hdr(PM4_CP_NOP, 0), 0x7010_8000);
        assert_eq!(pm4_pkt7_hdr(PM4_CP_NOP, 1), 0x7010_0001);
    }

    #[test]
    fn recv_fd_msg_receives_payload_and_scm_rights_fd() {
        let mut socks = [-1 as RawFd; 2];
        // SAFETY: Valid 2-element fd array.
        assert_eq!(unsafe { libc::socketpair(libc::AF_UNIX, libc::SOCK_STREAM, 0, socks.as_mut_ptr()) }, 0);
        // SAFETY: Fresh fds owned by this test.
        let (tx, rx) = unsafe { (OwnedFd::from_raw_fd(socks[0]), OwnedFd::from_raw_fd(socks[1])) };

        let mut pipe_fds = [-1 as RawFd; 2];
        // SAFETY: Valid 2-element fd array.
        assert_eq!(unsafe { libc::pipe(pipe_fds.as_mut_ptr()) }, 0);
        // SAFETY: Fresh fds owned by this test.
        let (p_read, p_write) = unsafe { (OwnedFd::from_raw_fd(pipe_fds[0]), OwnedFd::from_raw_fd(pipe_fds[1])) };

        let payload = b"dmabuf";
        let mut iov = libc::iovec { iov_base: payload.as_ptr() as *mut _, iov_len: payload.len() };
        let mut cmsg_buf = [0u64; 8];
        let mut msg: libc::msghdr = unsafe { std::mem::zeroed() };
        msg.msg_iov = &mut iov;
        msg.msg_iovlen = 1;
        msg.msg_control = cmsg_buf.as_mut_ptr().cast();
        // SAFETY: Valid control buffer length calculation for one RawFd.
        msg.msg_controllen = unsafe { libc::CMSG_SPACE(size_of::<RawFd>() as u32) } as _;
        // SAFETY: Control buffer is large enough and properly aligned (`[u64; 8]`).
        unsafe {
            let cmsg = libc::CMSG_FIRSTHDR(&msg);
            (*cmsg).cmsg_level = libc::SOL_SOCKET;
            (*cmsg).cmsg_type = libc::SCM_RIGHTS;
            (*cmsg).cmsg_len = libc::CMSG_LEN(size_of::<RawFd>() as u32) as _;
            let wfd = p_write.as_raw_fd();
            std::ptr::copy_nonoverlapping(&wfd as *const RawFd as *const u8, libc::CMSG_DATA(cmsg), size_of::<RawFd>());
            assert_eq!(libc::sendmsg(tx.as_raw_fd(), &msg, 0), payload.len() as isize);
        }

        let mut buf = [0u8; 16];
        let (n, got_fd) = recv_fd_msg(rx.as_raw_fd(), &mut buf).unwrap();
        assert_eq!(&buf[..n], payload);
        let dup_write = got_fd.expect("expected SCM_RIGHTS fd");
        let ping = b"ok";
        // SAFETY: Valid owned pipe fds and slice buffers.
        unsafe {
            assert_eq!(libc::write(dup_write.as_raw_fd(), ping.as_ptr().cast(), ping.len()), 2);
            let mut out = [0u8; 2];
            assert_eq!(libc::read(p_read.as_raw_fd(), out.as_mut_ptr().cast(), out.len()), 2);
            assert_eq!(&out, ping);
        }
    }
}
