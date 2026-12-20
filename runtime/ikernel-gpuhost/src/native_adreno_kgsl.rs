// SPDX-License-Identifier: GPL-3.0-or-later

//! Real Android `/dev/kgsl-3d0` implementation of [`KgslBackend`].
//!
//! Uses the same Qualcomm KGSL ioctl ABI verified in `xnuhost`'s
//! `gpu3d_kgsl_svm::uapi` module without adding external crate dependencies.

use std::collections::BTreeMap;
use std::ffi::c_void;
use std::io;
use std::mem::size_of;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};

use crate::native_adreno::{
    AbiBoAlloc, AbiBoImport, AbiBoMap, AbiDeviceInfo, AbiParams, AbiWaitFence, Ib, ABI_VERSION, DEVICE_CLIENT_IOVA,
    ENTRY_BYTES, FLEX_HEADER_BYTES, MANIFEST_FLAG_COMPLETE, MANIFEST_FLAG_HAS_MANIFEST, PARAMS_STATUS_PAGE,
    PARAMS_SUBMIT_MANIFEST_FLEX,
};
use crate::native_adreno_backend::{BackendStatus, KgslBackend, NativeAdrenoSession};

const KGSL_DEVICE_NODE: &std::ffi::CStr = c"/dev/kgsl-3d0";
const DMA_HEAP_SYSTEM_NODE: &std::ffi::CStr = c"/dev/dma_heap/system";
const KGSL_IOC_TYPE: u32 = 0x09;
const PM4_CP_NOP: u32 = 0x10;
const PM4_CP_MEM_WRITE: u32 = 0x3d;

const KGSL_PROP_DEVICE_INFO: u32 = 0x01;
const KGSL_PROP_GPU_RESET_STAT: u32 = 0x09;
const KGSL_PROP_UCHE_GMEM_VADDR: u32 = 0x13;
const KGSL_PROP_HIGHEST_BANK_BIT: u32 = 0x17;
const KGSL_PROP_UCHE_TRAP_BASE: u32 = 0x2f;

const KGSL_CACHEMODE_WRITECOMBINE: u32 = 0 << 26;
const KGSL_CACHEMODE_WRITEBACK: u32 = 3 << 26;
const KGSL_MEMFLAGS_USE_CPU_MAP: u32 = 1 << 28;
const KGSL_MEMFLAGS_IOCOHERENT: u64 = 1 << 31;
const KGSL_USER_MEM_TYPE_DMABUF: u32 = 3;
const KGSL_CMDLIST_IB: u32 = 1 << 0;
const KGSL_CMDBATCH_SUBMIT_IB_LIST: u64 = 0x004;

const KGSL_CONTEXT_SAVE_GMEM: u32 = 0x01;
const KGSL_CONTEXT_NO_GMEM_ALLOC: u32 = 0x02;
const KGSL_CONTEXT_PREAMBLE: u32 = 0x10;
const DEFAULT_CTX_FLAGS: u32 = KGSL_CONTEXT_SAVE_GMEM | KGSL_CONTEXT_NO_GMEM_ALLOC | KGSL_CONTEXT_PREAMBLE;

const FALLBACK_UCHE_TRAP_BASE: u64 = 0x0001_ffff_ffff_f000;
const DEFAULT_VA_START: u64 = 0x1_0000_0000;
const DEFAULT_VA_SIZE: u64 = 0x1_0000_0000;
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

const IOCTL_KGSL_DEVICE_GETPROPERTY: u32 = iowr(KGSL_IOC_TYPE, 0x02, size_of::<KgslDeviceGetproperty>());
const IOCTL_KGSL_DEVICE_WAITTIMESTAMP_CTXTID: u32 =
    iow(KGSL_IOC_TYPE, 0x07, size_of::<KgslDeviceWaittimestampCtxtid>());
const IOCTL_KGSL_DRAWCTXT_CREATE: u32 = iowr(KGSL_IOC_TYPE, 0x13, size_of::<KgslDrawctxtCreate>());
const IOCTL_KGSL_DRAWCTXT_DESTROY: u32 = iow(KGSL_IOC_TYPE, 0x14, size_of::<KgslDrawctxtDestroy>());
const IOCTL_KGSL_GPUMEM_ALLOC_ID: u32 = iowr(KGSL_IOC_TYPE, 0x34, size_of::<KgslGpumemAllocId>());
const IOCTL_KGSL_GPUMEM_FREE_ID: u32 = iowr(KGSL_IOC_TYPE, 0x35, size_of::<KgslGpumemFreeId>());
const IOCTL_KGSL_GPUOBJ_FREE: u32 = iow(KGSL_IOC_TYPE, 0x46, size_of::<KgslGpuobjFree>());
const IOCTL_KGSL_GPUOBJ_INFO: u32 = iowr(KGSL_IOC_TYPE, 0x47, size_of::<KgslGpuobjInfo>());
const IOCTL_KGSL_GPUOBJ_IMPORT: u32 = iowr(KGSL_IOC_TYPE, 0x48, size_of::<KgslGpuobjImport>());
const IOCTL_KGSL_GPU_COMMAND: u32 = iowr(KGSL_IOC_TYPE, 0x4a, size_of::<KgslGpuCommand>());

struct KgslBo {
    id: u32,
    mmapsize: usize,
    mapped_ptr: Option<*mut c_void>,
    gpuaddr: Option<u64>,
    is_gpuobj: bool,
}

// SAFETY: RealKgslBackend holds exclusive ownership of the device fd and mappings via &mut self.
unsafe impl Send for KgslBo {}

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

fn kgsl_ioctl<T>(fd: &OwnedFd, req: u32, arg: &mut T) -> io::Result<()> {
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
pub struct RealKgslBackend {
    fd: OwnedFd,
    info: AbiDeviceInfo,
    params: AbiParams,
    default_ctx: u32,
    contexts: Vec<u32>,
    bos: BTreeMap<u64, KgslBo>,
    next_fence: u64,
    fences: BTreeMap<u64, (u32, u32)>,
    faults: u64,
    fault_epoch: u32,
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
        let (va_start, va_size) = probe_svm_range(&fd).unwrap_or((DEFAULT_VA_START, DEFAULT_VA_SIZE));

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
            input_bits: 33,
            output_bits: 36,
            flags: PARAMS_STATUS_PAGE | PARAMS_SUBMIT_MANIFEST_FLEX,
            max_bo_bytes: DEFAULT_MAX_BO_BYTES,
        };
        let backend = Self {
            fd,
            info,
            params,
            default_ctx,
            contexts: vec![default_ctx],
            bos: BTreeMap::new(),
            next_fence: 1,
            fences: BTreeMap::new(),
            faults: 0,
            fault_epoch: 0,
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
        let handle = u64::from(req.id);
        self.bos.insert(
            handle,
            KgslBo {
                id: req.id,
                mmapsize: info.size as usize,
                mapped_ptr: None,
                gpuaddr: Some(info.gpuaddr),
                is_gpuobj: true,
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

// Allocate and map the BO at an exact address within the probed aperture.
fn selftest_bo(session: &mut NativeAdrenoSession<RealKgslBackend>, iova: u64) -> io::Result<(u64, *mut u32)> {
    let bo = session
        .bo_alloc(AbiBoAlloc { bytes: 4096, align_log2: 12, contiguous: 0 })
        .map_err(|e| step_err("bo_alloc", e))?;
    let mapped = session
        .bo_map(AbiBoMap { handle: bo, iova, permissions: 3, writeback: 0, shareability: 2, reserved: 0 })
        .map_err(|e| step_err(&format!("bo_map({iova:#x})"), e))?;
    if mapped != iova {
        return Err(io::Error::other("KGSL did not map the requested self-test IOVA"));
    }
    let ptr = session
        .backend()
        .bos
        .values()
        .find(|b| b.gpuaddr == Some(iova))
        .and_then(|b| b.mapped_ptr)
        .ok_or_else(|| io::Error::other("missing CPU mapping for self-test BO"))?;
    Ok((bo, ptr.cast()))
}

/// Check a fenced GPU write from an IB into a second BO and import a dma-buf.
pub fn selftest_native_adreno() -> io::Result<String> {
    let (backend, default_q) = RealKgslBackend::open().map_err(|e| step_err("open", e))?;
    let info = backend.device_info();
    if info.va_size < 8192 {
        return Err(io::Error::other("probed SVM aperture cannot hold two 4 KiB buffers"));
    }
    let mut session = NativeAdrenoSession::new(backend, default_q);
    let ib_iova = info.va_start;
    let dst_iova = info.va_start + info.va_size - 4096;
    let (bo, ib) = selftest_bo(&mut session, ib_iova)?;
    let (dst_bo, dst) = selftest_bo(&mut session, dst_iova)?;

    const EXPECTED: u32 = 0x1357_2468;
    let words = [
        pm4_pkt7_hdr(PM4_CP_NOP, 0),
        pm4_pkt7_hdr(PM4_CP_MEM_WRITE, 3),
        dst_iova as u32,
        (dst_iova >> 32) as u32,
        EXPECTED,
    ];
    // SAFETY: Both are live private 4 KiB KGSL mappings and the IB fits in its BO.
    unsafe {
        dst.write_volatile(0);
        for (i, word) in words.into_iter().enumerate() {
            ib.add(i).write_volatile(word);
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
    let retired =
        session.wait_fence(AbiWaitFence { fence, timeout_ns: 2_000_000_000 }).map_err(|e| step_err("wait_fence", e))?;
    if !retired {
        return Err(io::Error::new(io::ErrorKind::TimedOut, "CP_MEM_WRITE fence wait timed out"));
    }
    // SAFETY: The destination is still mapped and the GPU has retired the write.
    let readback = unsafe { dst.read_volatile() };
    if readback != EXPECTED {
        return Err(io::Error::other(format!("CP_MEM_WRITE readback {readback:#x}, expected {EXPECTED:#x}")));
    }

    let dmabuf = alloc_system_dmabuf(4096).map_err(|e| step_err("alloc_system_dmabuf", e))?;
    let (imp_bo, imp_gpuaddr) = session
        .bo_import_fd(dmabuf.as_raw_fd(), AbiBoImport { address: 0, bytes: 4096 })
        .map_err(|e| step_err("bo_import_fd", e))?;
    drop(dmabuf);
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

impl KgslBackend for RealKgslBackend {
    fn device_info(&self) -> AbiDeviceInfo {
        self.info
    }

    fn params(&self) -> AbiParams {
        self.params
    }

    fn alloc_bo(&mut self, req: AbiBoAlloc) -> io::Result<u64> {
        let mut alloc = KgslGpumemAllocId {
            id: 0,
            flags: KGSL_MEMFLAGS_USE_CPU_MAP | KGSL_CACHEMODE_WRITECOMBINE,
            size: req.bytes as usize,
            mmapsize: 0,
            gpuaddr: 0,
            pad: [0; 2],
        };
        kgsl_ioctl(&self.fd, IOCTL_KGSL_GPUMEM_ALLOC_ID, &mut alloc)?;
        let id = alloc.id;
        let handle = u64::from(id);
        self.bos
            .insert(handle, KgslBo { id, mmapsize: alloc.mmapsize, mapped_ptr: None, gpuaddr: None, is_gpuobj: false });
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

    fn map_bo(&mut self, backend_handle: u64, req: AbiBoMap) -> io::Result<u64> {
        let bo = self
            .bos
            .get_mut(&backend_handle)
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "unknown KGSL BO"))?;
        if let Some(addr) = bo.gpuaddr {
            return Ok(addr);
        }
        let cache = if req.writeback != 0 { KGSL_CACHEMODE_WRITEBACK } else { KGSL_CACHEMODE_WRITECOMBINE };
        let _ = cache;
        let offset = (i64::from(bo.id)) << 12;
        // SAFETY: `fd` is an open KGSL device and `offset` encodes the live BO id.
        let ptr = unsafe {
            libc::mmap(
                req.iova as *mut c_void,
                bo.mmapsize,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_SHARED | MAP_FIXED_NOREPLACE,
                self.fd.as_raw_fd(),
                offset,
            )
        };
        if ptr == libc::MAP_FAILED {
            return Err(io::Error::last_os_error());
        }
        let mapped = ptr as u64;
        bo.mapped_ptr = Some(ptr);
        bo.gpuaddr = Some(mapped);
        Ok(mapped)
    }

    fn free_bo(&mut self, backend_handle: u64) -> io::Result<()> {
        let bo = self
            .bos
            .remove(&backend_handle)
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "unknown KGSL BO"))?;
        if let Some(ptr) = bo.mapped_ptr {
            // SAFETY: `ptr` and `bo.mmapsize` come from a matching `mmap`.
            unsafe { libc::munmap(ptr, bo.mmapsize) };
        }
        if bo.is_gpuobj {
            let mut free = KgslGpuobjFree { id: bo.id, ..Default::default() };
            kgsl_ioctl(&self.fd, IOCTL_KGSL_GPUOBJ_FREE, &mut free)
        } else {
            let mut free = KgslGpumemFreeId { id: bo.id, pad: 0 };
            kgsl_ioctl(&self.fd, IOCTL_KGSL_GPUMEM_FREE_ID, &mut free)
        }
    }

    fn create_queue(&mut self) -> io::Result<u64> {
        let mut ctx = KgslDrawctxtCreate { flags: DEFAULT_CTX_FLAGS, drawctxt_id: 0 };
        kgsl_ioctl(&self.fd, IOCTL_KGSL_DRAWCTXT_CREATE, &mut ctx)?;
        self.contexts.push(ctx.drawctxt_id);
        Ok(u64::from(ctx.drawctxt_id))
    }

    fn close_queue(&mut self, backend_queue: u64) -> io::Result<()> {
        let ctx_id = backend_queue as u32;
        let mut destroy = KgslDrawctxtDestroy { drawctxt_id: ctx_id };
        kgsl_ioctl(&self.fd, IOCTL_KGSL_DRAWCTXT_DESTROY, &mut destroy)?;
        self.contexts.retain(|&id| id != ctx_id);
        Ok(())
    }

    fn submit_ibs(&mut self, backend_queue: u64, ibs: &[Ib], _wait_fence: u64) -> io::Result<u64> {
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
        kgsl_ioctl(&self.fd, IOCTL_KGSL_GPU_COMMAND, &mut cmd)?;
        let fence = self.next_fence;
        self.next_fence += 1;
        self.fences.insert(fence, (ctx_id, cmd.timestamp));
        Ok(fence)
    }

    fn wait_fence(&mut self, fence: u64, timeout_ns: u64) -> io::Result<bool> {
        let &(context_id, timestamp) =
            self.fences.get(&fence).ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "unknown fence"))?;
        let mut wait = KgslDeviceWaittimestampCtxtid { context_id, timestamp, timeout: timeout_ns_to_ms(timeout_ns) };
        match kgsl_ioctl(&self.fd, IOCTL_KGSL_DEVICE_WAITTIMESTAMP_CTXTID, &mut wait) {
            Ok(()) => {
                self.fences.remove(&fence);
                Ok(true)
            }
            Err(e) if e.raw_os_error() == Some(libc::ETIMEDOUT) => Ok(false),
            Err(e) => {
                self.poll_reset_stat();
                Err(e)
            }
        }
    }

    fn timestamp(&self) -> io::Result<u64> {
        let mut ts = libc::timespec { tv_sec: 0, tv_nsec: 0 };
        // SAFETY: Valid mutable timespec pointer.
        if unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut ts) } != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok((ts.tv_sec as u64).saturating_mul(1_000_000_000).saturating_add(ts.tv_nsec as u64))
    }

    fn status(&self) -> BackendStatus {
        BackendStatus { faults: self.faults, fault_epoch: self.fault_epoch, ..Default::default() }
    }
}

impl Drop for RealKgslBackend {
    fn drop(&mut self) {
        let bo_ids: Vec<KgslBo> = std::mem::take(&mut self.bos).into_values().collect();
        for bo in bo_ids {
            if let Some(ptr) = bo.mapped_ptr {
                // SAFETY: Matching `mmap` owned by this backend.
                unsafe { libc::munmap(ptr, bo.mmapsize) };
            }
            if bo.is_gpuobj {
                let mut free = KgslGpuobjFree { id: bo.id, ..Default::default() };
                let _ = kgsl_ioctl(&self.fd, IOCTL_KGSL_GPUOBJ_FREE, &mut free);
            } else {
                let mut free = KgslGpumemFreeId { id: bo.id, pad: 0 };
                let _ = kgsl_ioctl(&self.fd, IOCTL_KGSL_GPUMEM_FREE_ID, &mut free);
            }
        }
        for ctx_id in std::mem::take(&mut self.contexts) {
            let mut destroy = KgslDrawctxtDestroy { drawctxt_id: ctx_id };
            let _ = kgsl_ioctl(&self.fd, IOCTL_KGSL_DRAWCTXT_DESTROY, &mut destroy);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timeout_conversion_rounds_up_nonzero_waits() {
        assert_eq!(timeout_ns_to_ms(0), 0);
        assert_eq!(timeout_ns_to_ms(1), 1);
        assert_eq!(timeout_ns_to_ms(1_000_000), 1);
        assert_eq!(timeout_ns_to_ms(1_000_001), 2);
        assert_eq!(timeout_ns_to_ms(u64::MAX), u32::MAX);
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
        assert_eq!((IOCTL_KGSL_GPU_COMMAND >> 30) & 3, 3);
        assert_eq!((IOCTL_KGSL_GPU_COMMAND >> 8) & 0xff, KGSL_IOC_TYPE);
        assert_eq!(IOCTL_KGSL_GPU_COMMAND & 0xff, 0x4a);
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
