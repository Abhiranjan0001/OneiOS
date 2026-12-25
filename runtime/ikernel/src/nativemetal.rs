// SPDX-License-Identifier: GPL-3.0-or-later

//! Opt-in UniXNU/NativeMetal (`NativeAdrenoABI` v2, open type `0x4147`) direct KGSL backend
//! for `ikernel` on supported Qualcomm Adreno 740 (SM8550) and Adreno 750 (SM8650) GPUs.
//!
//! When `--gpu-engine nativemetal` is enabled, `ikernel` advertises `AGXAccelerator`
//! (`MetalPluginName = "NativeAdrenoMetal"`, `MetalPluginClassName = "NativeAdrenoMetalDevice"`)
//! on `IOAcceleratorES` and services `NativeAdrenoABI` v2 tunnel calls (`0x4E544E4C` / `'NTNL'`)
//! directly against `/dev/kgsl-3d0`:
//! - Owned buffers (`BO_ALLOC`) allocate KGSL GPU objects (`IOCTL_KGSL_GPUOBJ_ALLOC`), bind at
//!   client-chosen IOVAs inside a per-client VBO (`IOCTL_KGSL_GPUMEM_BIND_RANGES`) with the
//!   32 GiB headroom check, and map directly into guest VA via `IOConnectMapMemory64`.
//! - Imported `IOSurface`s (`BO_IMPORT`) residing in `ikernel`'s shared sealable `surface_ram`
//!   memfd are imported zero-copy through `/dev/udmabuf` -> `IOCTL_KGSL_GPUOBJ_IMPORT`
//!   (`KGSL_USER_MEM_TYPE_DMABUF`) and bound into the VBO.
//! - Non-IOSurface user imports try `KGSL_USER_MEM_TYPE_ADDR` first and fall back to a shadow
//!   KGSL BO synchronized on submit/wait (split across parallel threads for buffers >= 256 KiB).
//! - Fence waits (`WAIT_FENCE`) release the client mutex before sleeping in
//!   `IOCTL_KGSL_DEVICE_WAITTIMESTAMP_CTXTID` so concurrent threads are never stalled.

use core::ffi::{c_int, c_void};
use core::mem::size_of;
use core::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU64, Ordering};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use crate::sys::errno;
use crate::{iosurface, vm};

pub const NATIVE_ADRENO_PLUGIN_OPEN_TYPE: u32 = 0x4147; // 'AG'
pub const NATIVE_ADRENO_TUNNEL_MAGIC: u32 = 0x4E54_4E4C; // 'NTNL'
pub const NATIVE_ADRENO_PROBE_METHOD: u32 = 0xFFFF_FFFF;
pub const NATIVE_ADRENO_ABI_VERSION: u32 = 2;

pub const ADRENO740_CHIP_ID: u32 = 0x4305_0A01;
pub const ADRENO750_CHIP_ID: u32 = 0x4305_1401;
pub const ADRENO_VENDOR_ID: u32 = 0x5143; // Qualcomm ('QC')
pub const ADRENO740_LINEAR_ROW_ALIGN: u32 = 256;

const MAX_BO_BYTES: u64 = 256 * 1024 * 1024;
const MAX_BOS: u32 = 1 << 20;
const PAGE_SIZE: u64 = 4096;
/// Sparse shared `surface_ram` memfd capacity (512 MiB; only touched pages consume RAM, and
/// `FALLOC_FL_PUNCH_HOLE` returns pages as surfaces retire).
pub const SURFACE_RAM_BYTES: u64 = 512 * 1024 * 1024;
/// Maximum size of one `/dev/udmabuf` chunk (matches Android 6.1 default `size_limit_mb=64`).
const UDMABUF_CHUNK_BYTES: u64 = 64 * 1024 * 1024;
/// Threshold above which shadow-BO fallback copies fan out across parallel threads.
const PARALLEL_COPY_THRESHOLD: usize = 256 * 1024;

const K_IORETURN_ERROR: i32 = 0xE000_02BCu32 as i32;
const K_IORETURN_NO_MEMORY: i32 = 0xE000_02BDu32 as i32;
const K_IORETURN_NO_RESOURCES: i32 = 0xE000_02BEu32 as i32;
const K_IORETURN_BAD_ARGUMENT: i32 = 0xE000_02C2u32 as i32;
const K_IORETURN_UNSUPPORTED: i32 = 0xE000_02C7u32 as i32;
const K_IORETURN_NOT_OPEN: i32 = 0xE000_02CDu32 as i32;
const K_IORETURN_BUSY: i32 = 0xE000_02D5u32 as i32;
const K_IORETURN_TIMEOUT: i32 = 0xE000_02D6u32 as i32;

// ---- NativeAdrenoABI v2 method IDs and wire structs ---------------------------------------------

pub mod method {
    pub const QUERY: u32 = 1;
    pub const BO_ALLOC: u32 = 2;
    pub const BO_MAP: u32 = 3;
    pub const BO_FREE: u32 = 4;
    pub const SUBMIT: u32 = 5;
    pub const WAIT_FENCE: u32 = 6;
    pub const GET_TIMESTAMP: u32 = 7;
    pub const GET_STATUS: u32 = 8;
    pub const SET_METADATA: u32 = 9;
    pub const GET_METADATA: u32 = 10;
    pub const CREATE_QUEUE: u32 = 11;
    pub const CLOSE_QUEUE: u32 = 12;
    pub const BO_CPU_MAP: u32 = 13;
    pub const BO_CPU_UNMAP: u32 = 14;
    pub const GET_DEVICE_INFO: u32 = 15;
    pub const BO_IMPORT: u32 = 16;
    pub const SET_PRIORITY: u32 = 17;
    pub const NOTE: u32 = 18;
}

mod params_flags {
    pub const HOST_IMPORT: u32 = 1;
    pub const OWNED_COHERENT: u32 = 2;
}

mod device_flags {
    pub const CLIENT_IOVA: u32 = 1;
    pub const CACHED_COHERENT: u32 = 2;
}

const ABI_MAX_BUFFERS: usize = 128;
const ABI_SCOPED_MAX_BUFFERS: usize = 160;
const ABI_METADATA_BYTES: usize = 64;

#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct AbiParams {
    pub abi_version: u32,
    pub input_bits: u32,
    pub output_bits: u32,
    pub flags: u32,
    pub max_bo_bytes: u64,
}

#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct AbiBoAlloc {
    pub bytes: u64,
    pub align_log2: u32,
    pub contiguous: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct AbiBoAllocReply {
    pub handle: u64,
}

#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct AbiBoImport {
    pub address: u64,
    pub bytes: u64,
}

#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct AbiBoMap {
    pub handle: u64,
    pub iova: u64,
    pub permissions: u32,
    pub writeback: u32,
    pub shareability: u32,
    pub reserved: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct AbiBoMapReply {
    pub iova: u64,
}

#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct AbiBoFree {
    pub handle: u64,
}

#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct AbiSubmitBuffer {
    pub handle: u64,
    pub iova: u64,
    pub bytes: u64,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AbiSubmit {
    pub buffer_count: u32,
    pub reserved: u32,
    pub queue: u64,
    pub wait_fence: u64,
    pub wait_timeout_ns: u64,
    pub buffers: [AbiSubmitBuffer; ABI_MAX_BUFFERS],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AbiSubmitScoped {
    pub buffer_count: u32,
    pub reserved: u32,
    pub queue: u64,
    pub wait_fence: u64,
    pub wait_timeout_ns: u64,
    pub buffers: [AbiSubmitBuffer; ABI_SCOPED_MAX_BUFFERS],
}

#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct AbiSubmitReply {
    pub fence: u64,
}

#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct AbiWaitFence {
    pub fence: u64,
    pub timeout_ns: u64,
}

#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct AbiTimestamp {
    pub ticks: u64,
}

#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct AbiBoCpuMap {
    pub handle: u64,
}

#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct AbiBoCpuMapReply {
    pub token: u32,
    pub reserved: u32,
    pub bytes: u64,
}

#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct AbiBoCpuUnmap {
    pub handle: u64,
    pub token: u32,
    pub reserved: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct AbiQueue {
    pub queue: u64,
}

#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct AbiQueueReply {
    pub queue: u64,
}

#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct AbiStatus {
    pub faults: u64,
    pub suspends: u64,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AbiMetadata {
    pub handle: u64,
    pub bytes: u32,
    pub reserved: u32,
    pub text: [u8; ABI_METADATA_BYTES],
}

#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct AbiDeviceInfo {
    pub chip_id: u32,
    pub gmem_bytes: u32,
    pub gmem_base: u64,
    pub uche_trap_base: u64,
    pub va_start: u64,
    pub va_size: u64,
    pub highest_bank_bit: u32,
    pub ubwc_swizzle: u32,
    pub macrotile_mode: u32,
    pub ubwc_version: u32,
    pub flags: u32,
    pub reserved: u32,
}

const _: () = {
    assert!(size_of::<AbiParams>() == 24);
    assert!(size_of::<AbiBoAlloc>() == 16);
    assert!(size_of::<AbiBoAllocReply>() == 8);
    assert!(size_of::<AbiBoImport>() == 16);
    assert!(size_of::<AbiBoMap>() == 32);
    assert!(size_of::<AbiBoMapReply>() == 8);
    assert!(size_of::<AbiBoFree>() == 8);
    assert!(size_of::<AbiSubmitBuffer>() == 24);
    assert!(size_of::<AbiSubmit>() == 3104);
    assert!(size_of::<AbiSubmitScoped>() == 3872);
    assert!(size_of::<AbiSubmitReply>() == 8);
    assert!(size_of::<AbiWaitFence>() == 16);
    assert!(size_of::<AbiTimestamp>() == 8);
    assert!(size_of::<AbiBoCpuMap>() == 8);
    assert!(size_of::<AbiBoCpuMapReply>() == 16);
    assert!(size_of::<AbiBoCpuUnmap>() == 16);
    assert!(size_of::<AbiQueue>() == 8);
    assert!(size_of::<AbiQueueReply>() == 8);
    assert!(size_of::<AbiStatus>() == 16);
    assert!(size_of::<AbiMetadata>() == 80);
    assert!(size_of::<AbiDeviceInfo>() == 64);
};

// ---- Linux KGSL & udmabuf UAPI ------------------------------------------------------------------

const IOC_WRITE: u32 = 1;
const IOC_READ: u32 = 2;

const fn ioc(dir: u32, ty: u8, nr: u8, size: usize) -> u32 {
    (dir << 30) | ((size as u32) << 16) | ((ty as u32) << 8) | (nr as u32)
}
const fn iow(ty: u8, nr: u8, size: usize) -> u32 {
    ioc(IOC_WRITE, ty, nr, size)
}
const fn iowr(ty: u8, nr: u8, size: usize) -> u32 {
    ioc(IOC_READ | IOC_WRITE, ty, nr, size)
}

const KGSL_IOC_TYPE: u8 = 0x09;

const KGSL_PROP_DEVICE_INFO: u32 = 0x01;
const KGSL_PROP_GPU_RESET_STAT: u32 = 0x09;
const KGSL_PROP_UCHE_GMEM_VADDR: u32 = 0x13;
const KGSL_PROP_HIGHEST_BANK_BIT: u32 = 0x17;
const KGSL_PROP_UBWC_MODE: u32 = 0x1B;
const KGSL_PROP_UCHE_TRAP_BASE: u32 = 0x2F;

const KGSL_CACHEMODE_WRITEBACK: u64 = 3u64 << 26;
const KGSL_MEMFLAGS_IOCOHERENT: u64 = 1u64 << 31;
const KGSL_MEMFLAGS_VBO: u64 = 1u64 << 34;
const KGSL_MEMFLAGS_VBO_NO_MAP_ZERO: u64 = 1u64 << 35;

const KGSL_USER_MEM_TYPE_ADDR: u32 = 2;
const KGSL_USER_MEM_TYPE_DMABUF: u32 = 3;

const KGSL_GPUMEM_RANGE_OP_BIND: u32 = 1;
const KGSL_GPUMEM_RANGE_OP_UNBIND: u32 = 2;

const KGSL_GPUMEM_CACHE_TO_GPU: u32 = 1 << 0;
const KGSL_GPUMEM_CACHE_FROM_GPU: u32 = 1 << 1;

const KGSL_CONTEXT_NO_GMEM_ALLOC: u32 = 0x02;
const KGSL_CONTEXT_PREAMBLE: u32 = 0x10;
const KGSL_CONTEXT_USER_GENERATED_TS: u32 = 0x80;

const KGSL_CMDLIST_IB: u32 = 1 << 0;
const KGSL_CMDBATCH_SUBMIT_IB_LIST: u64 = 0x004;

const FALLBACK_UCHE_TRAP_BASE: u64 = 0x0001_FFFF_FFFF_F000;
const VBO_HEADROOM_BYTES: u64 = 32u64 << 30;
const VBO_LADDER: [u64; 6] = [192 << 30, 128 << 30, 64 << 30, 32 << 30, 16 << 30, 4 << 30];

#[repr(C)]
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
struct KgslGpuobjAlloc {
    size: u64,
    flags: u64,
    va_len: u64,
    mmapsize: u64,
    id: u32,
    metadata_len: u32,
    metadata: u64,
}

#[repr(C)]
#[derive(Default)]
struct KgslGpuobjFree {
    flags: u64,
    priv_: u64,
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
    priv_: u64,
    priv_len: u64,
    flags: u64,
    kind: u32,
    id: u32,
}

#[repr(C)]
#[derive(Default)]
struct KgslGpuobjImportDmabuf {
    fd: c_int,
}

#[repr(C)]
#[derive(Default)]
struct KgslGpuobjImportUseraddr {
    virtaddr: u64,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct KgslGpumemBindRange {
    child_offset: u64,
    target_offset: u64,
    length: u64,
    child_id: u32,
    op: u32,
}

#[repr(C)]
#[derive(Default)]
struct KgslGpumemBindRanges {
    ranges: u64,
    ranges_nents: u32,
    ranges_size: u32,
    id: u32,
    flags: u32,
    fence_id: c_int,
    padding: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct KgslGpuobjSyncObj {
    offset: u64,
    length: u64,
    id: u32,
    op: u32,
}

#[repr(C)]
#[derive(Default)]
struct KgslGpuobjSync {
    objs: u64,
    obj_len: u32,
    count: u32,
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
#[derive(Clone, Copy, Default)]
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
#[derive(Default)]
struct UdmabufCreate {
    memfd: u32,
    flags: u32,
    offset: u64,
    size: u64,
}

const IOCTL_KGSL_DEVICE_GETPROPERTY: u32 = iowr(KGSL_IOC_TYPE, 0x02, size_of::<KgslDeviceGetproperty>());
const IOCTL_KGSL_DEVICE_WAITTIMESTAMP_CTXTID: u32 =
    iow(KGSL_IOC_TYPE, 0x07, size_of::<KgslDeviceWaittimestampCtxtid>());
const IOCTL_KGSL_DRAWCTXT_CREATE: u32 = iowr(KGSL_IOC_TYPE, 0x13, size_of::<KgslDrawctxtCreate>());
const IOCTL_KGSL_DRAWCTXT_DESTROY: u32 = iow(KGSL_IOC_TYPE, 0x14, size_of::<KgslDrawctxtDestroy>());
const IOCTL_KGSL_GPUOBJ_ALLOC: u32 = iowr(KGSL_IOC_TYPE, 0x45, size_of::<KgslGpuobjAlloc>());
const IOCTL_KGSL_GPUOBJ_FREE: u32 = iow(KGSL_IOC_TYPE, 0x46, size_of::<KgslGpuobjFree>());
const IOCTL_KGSL_GPUOBJ_INFO: u32 = iowr(KGSL_IOC_TYPE, 0x47, size_of::<KgslGpuobjInfo>());
const IOCTL_KGSL_GPUOBJ_IMPORT: u32 = iowr(KGSL_IOC_TYPE, 0x48, size_of::<KgslGpuobjImport>());
const IOCTL_KGSL_GPUOBJ_SYNC: u32 = iow(KGSL_IOC_TYPE, 0x49, size_of::<KgslGpuobjSync>());
const IOCTL_KGSL_GPU_COMMAND: u32 = iowr(KGSL_IOC_TYPE, 0x4A, size_of::<KgslGpuCommand>());
const IOCTL_KGSL_GPUMEM_BIND_RANGES: u32 = iowr(KGSL_IOC_TYPE, 0x56, size_of::<KgslGpumemBindRanges>());
const IOCTL_UDMABUF_CREATE: u32 = iow(b'u', 0x42, size_of::<UdmabufCreate>());

// ---- Hardware probe & canonical chip matching ---------------------------------------------------

/// Normalize a raw KGSL `devinfo.chip_id` to a supported UniXNU/NativeMetal canonical chip ID.
pub fn supported_chip_id(raw: u32) -> Option<(u32, &'static str)> {
    match raw & 0xFFFF_FF00 {
        0x4305_0A00 => Some((ADRENO740_CHIP_ID, "Adreno 740")),
        0x4305_1400 => Some((ADRENO750_CHIP_ID, "Adreno 750")),
        _ => None,
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HardwareInfo {
    pub chip_id: u32,
    pub raw_chip_id: u32,
    pub gmem_bytes: u32,
    pub gmem_base: u64,
    pub uche_trap_base: u64,
    pub highest_bank_bit: u32,
    pub ubwc_swizzle: u32,
    pub macrotile_mode: u32,
    pub ubwc_version: u32,
}

impl HardwareInfo {
    pub fn model_name(&self) -> &'static [u8] {
        if self.chip_id == ADRENO750_CHIP_ID {
            b"Adreno 750"
        } else {
            b"Adreno 740"
        }
    }
}

/// Abstracted KGSL operations so unit tests exercise the full `NativeAdrenoABI` v2 + VBO +
/// import/submit/wait/map path on any host without `/dev/kgsl-3d0`.
pub trait KgslOps: Send + Sync {
    fn probe_hardware(&self) -> Result<HardwareInfo, i32>;
    fn alloc_vbo(&self, size: u64, no_map_zero: bool) -> Result<(u32, u64), i32>;
    fn alloc_bo(&self, size: u64, coherent: bool) -> Result<(u32, u64, bool), i32>;
    fn import_dmabuf(&self, fd: c_int, coherent: bool) -> Result<u32, i32>;
    fn import_useraddr(&self, addr: u64, len: u64, coherent: bool) -> Result<u32, i32>;
    fn create_udmabuf(&self, memfd: c_int, offset: u64, size: u64) -> Result<c_int, i32>;
    fn close_fd(&self, fd: c_int);
    fn bind_ranges(&self, vbo_id: u32, chunks: &[(u32, u64, u64)], bind: bool) -> Result<(), i32>;
    fn free_obj(&self, id: u32);
    fn sync_obj(&self, id: u32, len: u64, to_gpu: bool);
    fn mmap_bo(&self, id: u32, mmapsize: u64) -> Result<u64, i32>;
    fn munmap_bo(&self, addr: u64, mmapsize: u64);
    fn create_drawctxt(&self) -> Result<u32, i32>;
    fn destroy_drawctxt(&self, ctx_id: u32);
    fn submit_ibs(&self, ctx_id: u32, timestamp: u32, ibs: &[(u32, u64, u64, u64)]) -> Result<(), i32>;
    fn wait_timestamp(&self, ctx_id: u32, timestamp: u32, timeout_ms: u32) -> Result<(), i32>;
    fn reset_status(&self, ctx_id: u32) -> u32;
    fn uptime_ns(&self) -> u64;
    fn lookup_iosurface_ram(&self, addr: u64, bytes: u64) -> Option<(c_int, u64)>;
}

/// Internal NativeMetal descriptors (`/dev/kgsl-3d0`, `/dev/udmabuf`, `surface_ram` memfd) must sit above
/// `proc.rs`'s `POSIX_SPAWN_CLOEXEC_DEFAULT` `0..1024` sweep (same `2000+` band as `gpu::PLAIN_PRIVATE_FD`
/// and fileports) so `launchd` spawning `backboardd` / `cameracaptured` never closes `surface_ram` or KGSL.
const PRIVATE_FD_MIN: c_int = 2000;

fn move_private_fd(fd: c_int) -> c_int {
    if fd < 0 || fd >= PRIVATE_FD_MIN {
        return fd;
    }
    // SAFETY: `fd` is a freshly opened private descriptor owned exclusively by this function.
    let moved = unsafe { libc::fcntl(fd, libc::F_DUPFD_CLOEXEC, PRIVATE_FD_MIN) };
    if moved >= 0 {
        // SAFETY: `fd` was duplicated to `moved`; close the low descriptor.
        unsafe { libc::close(fd) };
        moved
    } else {
        fd
    }
}

/// Real Linux `/dev/kgsl-3d0` + `/dev/udmabuf` implementation for Android ARM64.
struct RealKgsl {
    fd: c_int,
    udmabuf_fd: AtomicI32,
}

impl RealKgsl {
    fn open() -> Result<Self, i32> {
        // SAFETY: NUL-terminated static device path.
        let raw = unsafe { libc::open(c"/dev/kgsl-3d0".as_ptr(), libc::O_RDWR | libc::O_CLOEXEC) };
        if raw < 0 {
            return Err(errno());
        }
        let fd = move_private_fd(raw);
        Ok(Self { fd, udmabuf_fd: AtomicI32::new(-1) })
    }

    fn getprop<T>(&self, kind: u32, out: &mut T) -> Result<(), i32> {
        let mut req =
            KgslDeviceGetproperty { kind, value: (out as *mut T).cast::<c_void>(), sizebytes: size_of::<T>() };
        // SAFETY: `self.fd` is an open KGSL descriptor and `req` points to `out`.
        let rc = unsafe { libc::ioctl(self.fd, IOCTL_KGSL_DEVICE_GETPROPERTY as _, &mut req) };
        if rc != 0 {
            Err(errno())
        } else {
            Ok(())
        }
    }

    fn udmabuf(&self) -> Result<c_int, i32> {
        let cur = self.udmabuf_fd.load(Ordering::Acquire);
        if cur >= 0 {
            return Ok(cur);
        }
        // SAFETY: static path.
        let raw = unsafe { libc::open(c"/dev/udmabuf".as_ptr(), libc::O_RDWR | libc::O_CLOEXEC) };
        if raw < 0 {
            return Err(errno());
        }
        let fd = move_private_fd(raw);
        match self.udmabuf_fd.compare_exchange(-1, fd, Ordering::AcqRel, Ordering::Acquire) {
            Ok(_) => Ok(fd),
            Err(existing) => {
                // SAFETY: `fd` is our duplicate descriptor.
                unsafe { libc::close(fd) };
                Ok(existing)
            }
        }
    }
}

impl Drop for RealKgsl {
    fn drop(&mut self) {
        let ufd = self.udmabuf_fd.swap(-1, Ordering::AcqRel);
        if ufd >= 0 {
            // SAFETY: owned descriptor.
            unsafe { libc::close(ufd) };
        }
        if self.fd >= 0 {
            // SAFETY: owned descriptor.
            unsafe { libc::close(self.fd) };
        }
    }
}

impl KgslOps for RealKgsl {
    fn probe_hardware(&self) -> Result<HardwareInfo, i32> {
        let mut devinfo = KgslDevinfo::default();
        self.getprop(KGSL_PROP_DEVICE_INFO, &mut devinfo)?;
        let Some((chip_id, _)) = supported_chip_id(devinfo.chip_id) else {
            return Err(libc::ENOTSUP);
        };
        let mut gmem_base: u64 = 0;
        let _ = self.getprop(KGSL_PROP_UCHE_GMEM_VADDR, &mut gmem_base);
        if gmem_base == 0 {
            gmem_base = devinfo.gmem_gpubaseaddr as u64;
        }
        let mut highest_bank_bit: u32 = 0;
        let _ = self.getprop(KGSL_PROP_HIGHEST_BANK_BIT, &mut highest_bank_bit);
        if highest_bank_bit == 0 {
            highest_bank_bit = 16;
        }
        let mut uche_trap_base: u64 = FALLBACK_UCHE_TRAP_BASE;
        if self.getprop(KGSL_PROP_UCHE_TRAP_BASE, &mut uche_trap_base).is_err() || uche_trap_base == 0 {
            uche_trap_base = FALLBACK_UCHE_TRAP_BASE;
        }
        let mut ubwc_mode: u32 = 4;
        let _ = self.getprop(KGSL_PROP_UBWC_MODE, &mut ubwc_mode);
        let ubwc_version = if ubwc_mode == 0 { 4 } else { ubwc_mode };
        Ok(HardwareInfo {
            chip_id,
            raw_chip_id: devinfo.chip_id,
            gmem_bytes: devinfo.gmem_sizebytes as u32,
            gmem_base,
            uche_trap_base,
            highest_bank_bit,
            ubwc_swizzle: 6,
            macrotile_mode: 1,
            ubwc_version,
        })
    }

    fn alloc_vbo(&self, size: u64, no_map_zero: bool) -> Result<(u32, u64), i32> {
        let mut flags = KGSL_MEMFLAGS_VBO;
        if no_map_zero {
            flags |= KGSL_MEMFLAGS_VBO_NO_MAP_ZERO;
        }
        let mut req = KgslGpuobjAlloc { size, flags, ..Default::default() };
        // SAFETY: `self.fd` is an open KGSL descriptor.
        if unsafe { libc::ioctl(self.fd, IOCTL_KGSL_GPUOBJ_ALLOC as _, &mut req) } != 0 {
            return Err(errno());
        }
        if no_map_zero {
            return Ok((req.id, 0));
        }
        let mut info = KgslGpuobjInfo { id: req.id, ..Default::default() };
        // SAFETY: `self.fd` is an open KGSL descriptor.
        if unsafe { libc::ioctl(self.fd, IOCTL_KGSL_GPUOBJ_INFO as _, &mut info) } != 0 || info.gpuaddr == 0 {
            let err = errno();
            self.free_obj(req.id);
            return Err(if err != 0 { err } else { libc::EINVAL });
        }
        Ok((req.id, info.gpuaddr))
    }

    fn alloc_bo(&self, size: u64, coherent: bool) -> Result<(u32, u64, bool), i32> {
        let mut flags = KGSL_CACHEMODE_WRITEBACK | if coherent { KGSL_MEMFLAGS_IOCOHERENT } else { 0 };
        let mut req = KgslGpuobjAlloc { size, flags, ..Default::default() };
        // SAFETY: `self.fd` is an open KGSL descriptor.
        let mut rc = unsafe { libc::ioctl(self.fd, IOCTL_KGSL_GPUOBJ_ALLOC as _, &mut req) };
        let mut used_coherent = coherent;
        if rc != 0 && coherent {
            flags = KGSL_CACHEMODE_WRITEBACK;
            req = KgslGpuobjAlloc { size, flags, ..Default::default() };
            // SAFETY: retry without IOCOHERENT if kernel refuses the bit.
            rc = unsafe { libc::ioctl(self.fd, IOCTL_KGSL_GPUOBJ_ALLOC as _, &mut req) };
            used_coherent = false;
        }
        if rc != 0 {
            return Err(errno());
        }
        let mmapsize = if req.mmapsize != 0 { req.mmapsize } else { size };
        Ok((req.id, mmapsize, used_coherent))
    }

    fn import_dmabuf(&self, dmabuf_fd: c_int, coherent: bool) -> Result<u32, i32> {
        let mut priv_data = KgslGpuobjImportDmabuf { fd: dmabuf_fd };
        let mut flags = KGSL_CACHEMODE_WRITEBACK | if coherent { KGSL_MEMFLAGS_IOCOHERENT } else { 0 };
        let mut req = KgslGpuobjImport {
            priv_: (&raw mut priv_data) as u64,
            priv_len: size_of::<KgslGpuobjImportDmabuf>() as u64,
            flags,
            kind: KGSL_USER_MEM_TYPE_DMABUF,
            id: 0,
        };
        // SAFETY: `self.fd` is an open KGSL descriptor and `priv_data` stays live during the ioctl.
        let mut rc = unsafe { libc::ioctl(self.fd, IOCTL_KGSL_GPUOBJ_IMPORT as _, &mut req) };
        if rc != 0 && coherent {
            flags = KGSL_CACHEMODE_WRITEBACK;
            req.flags = flags;
            rc = unsafe { libc::ioctl(self.fd, IOCTL_KGSL_GPUOBJ_IMPORT as _, &mut req) };
        }
        if rc != 0 {
            return Err(errno());
        }
        Ok(req.id)
    }

    fn import_useraddr(&self, addr: u64, _len: u64, coherent: bool) -> Result<u32, i32> {
        let mut priv_data = KgslGpuobjImportUseraddr { virtaddr: addr };
        let flags = KGSL_CACHEMODE_WRITEBACK | if coherent { KGSL_MEMFLAGS_IOCOHERENT } else { 0 };
        let mut req = KgslGpuobjImport {
            priv_: (&raw mut priv_data) as u64,
            priv_len: size_of::<KgslGpuobjImportUseraddr>() as u64,
            flags,
            kind: KGSL_USER_MEM_TYPE_ADDR,
            id: 0,
        };
        // SAFETY: `self.fd` is open and `priv_data` lives across the ioctl.
        if unsafe { libc::ioctl(self.fd, IOCTL_KGSL_GPUOBJ_IMPORT as _, &mut req) } != 0 {
            return Err(errno());
        }
        Ok(req.id)
    }

    fn create_udmabuf(&self, memfd: c_int, offset: u64, size: u64) -> Result<c_int, i32> {
        let ufd = self.udmabuf()?;
        let mut req = UdmabufCreate { memfd: memfd as u32, flags: libc::O_CLOEXEC as u32, offset, size };
        // SAFETY: `ufd` is an open `/dev/udmabuf` descriptor.
        let dmabuf = unsafe { libc::ioctl(ufd, IOCTL_UDMABUF_CREATE as _, &mut req) };
        if dmabuf < 0 {
            return Err(errno());
        }
        Ok(dmabuf)
    }

    fn close_fd(&self, fd: c_int) {
        if fd >= 0 {
            // SAFETY: caller owns `fd`.
            unsafe { libc::close(fd) };
        }
    }

    fn bind_ranges(&self, vbo_id: u32, chunks: &[(u32, u64, u64)], bind: bool) -> Result<(), i32> {
        let op = if bind { KGSL_GPUMEM_RANGE_OP_BIND } else { KGSL_GPUMEM_RANGE_OP_UNBIND };
        let mut ranges: Vec<KgslGpumemBindRange> = chunks
            .iter()
            .map(|&(child_id, target_offset, length)| KgslGpumemBindRange {
                child_offset: 0,
                target_offset,
                length,
                child_id,
                op,
            })
            .collect();
        let mut req = KgslGpumemBindRanges {
            ranges: ranges.as_mut_ptr() as u64,
            ranges_nents: ranges.len() as u32,
            ranges_size: size_of::<KgslGpumemBindRange>() as u32,
            id: vbo_id,
            flags: 0,
            fence_id: -1,
            padding: 0,
        };
        // SAFETY: `ranges` remains live across the synchronous ioctl.
        if unsafe { libc::ioctl(self.fd, IOCTL_KGSL_GPUMEM_BIND_RANGES as _, &mut req) } != 0 {
            return Err(errno());
        }
        Ok(())
    }

    fn free_obj(&self, id: u32) {
        if id == 0 {
            return;
        }
        let mut req = KgslGpuobjFree { id, ..Default::default() };
        // SAFETY: `self.fd` is an open KGSL descriptor.
        unsafe {
            libc::ioctl(self.fd, IOCTL_KGSL_GPUOBJ_FREE as _, &mut req);
        }
    }

    fn sync_obj(&self, id: u32, len: u64, to_gpu: bool) {
        if id == 0 || len == 0 {
            return;
        }
        let mut obj = KgslGpuobjSyncObj {
            offset: 0,
            length: len,
            id,
            op: if to_gpu { KGSL_GPUMEM_CACHE_TO_GPU } else { KGSL_GPUMEM_CACHE_FROM_GPU },
        };
        let mut req =
            KgslGpuobjSync { objs: (&raw mut obj) as u64, obj_len: size_of::<KgslGpuobjSyncObj>() as u32, count: 1 };
        // SAFETY: `obj` remains live across the ioctl.
        unsafe {
            libc::ioctl(self.fd, IOCTL_KGSL_GPUOBJ_SYNC as _, &mut req);
        }
    }

    fn mmap_bo(&self, id: u32, mmapsize: u64) -> Result<u64, i32> {
        let addr = vm::allocate_heap(mmapsize);
        if addr == 0 {
            return Err(libc::ENOMEM);
        }
        // SAFETY: MAP_FIXED into the guest VA range just reserved by `vm::allocate_heap`.
        let mapped = unsafe {
            libc::mmap(
                addr as *mut c_void,
                mmapsize as usize,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_SHARED | libc::MAP_FIXED,
                self.fd,
                ((id as u64) << 12) as libc::off_t,
            )
        };
        if mapped == libc::MAP_FAILED {
            let err = errno();
            vm::release(addr, mmapsize);
            return Err(err);
        }
        Ok(addr)
    }

    fn munmap_bo(&self, addr: u64, mmapsize: u64) {
        if addr != 0 && mmapsize != 0 {
            vm::release(addr, mmapsize);
        }
    }

    fn create_drawctxt(&self) -> Result<u32, i32> {
        let mut req = KgslDrawctxtCreate {
            flags: KGSL_CONTEXT_NO_GMEM_ALLOC | KGSL_CONTEXT_PREAMBLE | KGSL_CONTEXT_USER_GENERATED_TS,
            drawctxt_id: 0,
        };
        // SAFETY: `self.fd` is open.
        if unsafe { libc::ioctl(self.fd, IOCTL_KGSL_DRAWCTXT_CREATE as _, &mut req) } != 0 {
            return Err(errno());
        }
        Ok(req.drawctxt_id)
    }

    fn destroy_drawctxt(&self, ctx_id: u32) {
        if ctx_id == 0 {
            return;
        }
        let mut req = KgslDrawctxtDestroy { drawctxt_id: ctx_id };
        // SAFETY: `self.fd` is open.
        unsafe {
            libc::ioctl(self.fd, IOCTL_KGSL_DRAWCTXT_DESTROY as _, &mut req);
        }
    }

    fn submit_ibs(&self, ctx_id: u32, timestamp: u32, ibs: &[(u32, u64, u64, u64)]) -> Result<(), i32> {
        let mut cmds: Vec<KgslCommandObject> = ibs
            .iter()
            .map(|&(id, gpuaddr, offset, size)| KgslCommandObject { offset, gpuaddr, size, flags: KGSL_CMDLIST_IB, id })
            .collect();
        let mut req = KgslGpuCommand {
            flags: KGSL_CMDBATCH_SUBMIT_IB_LIST,
            cmdlist: cmds.as_mut_ptr() as u64,
            cmdsize: size_of::<KgslCommandObject>() as u32,
            numcmds: cmds.len() as u32,
            context_id: ctx_id,
            timestamp,
            ..Default::default()
        };
        // SAFETY: `cmds` stays live across the ioctl.
        if unsafe { libc::ioctl(self.fd, IOCTL_KGSL_GPU_COMMAND as _, &mut req) } != 0 {
            return Err(errno());
        }
        Ok(())
    }

    fn wait_timestamp(&self, ctx_id: u32, timestamp: u32, timeout_ms: u32) -> Result<(), i32> {
        let mut req = KgslDeviceWaittimestampCtxtid { context_id: ctx_id, timestamp, timeout: timeout_ms };
        // SAFETY: `self.fd` is open.
        if unsafe { libc::ioctl(self.fd, IOCTL_KGSL_DEVICE_WAITTIMESTAMP_CTXTID as _, &mut req) } != 0 {
            return Err(errno());
        }
        Ok(())
    }

    fn reset_status(&self, ctx_id: u32) -> u32 {
        let mut status: u32 = ctx_id;
        if self.getprop(KGSL_PROP_GPU_RESET_STAT, &mut status).is_ok() {
            status
        } else {
            0
        }
    }

    fn uptime_ns(&self) -> u64 {
        let mut ts = libc::timespec { tv_sec: 0, tv_nsec: 0 };
        // SAFETY: valid timespec pointer.
        unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut ts) };
        (ts.tv_sec as u64).saturating_mul(1_000_000_000).saturating_add(ts.tv_nsec as u64)
    }

    fn lookup_iosurface_ram(&self, addr: u64, bytes: u64) -> Option<(c_int, u64)> {
        let ram_fd = g_surface_ram_fd.load(Ordering::Acquire);
        if ram_fd < 0 {
            return None;
        }
        let ram_off = iosurface::find_ram_range(addr, bytes)?;
        Some((ram_fd, ram_off))
    }
}

// ---- Parallel copy helper for shadow fallback imports -------------------------------------------

/// Copies `len` bytes from `src` to `dst`, fanning out across up to 4 threads for buffers at or
/// above `PARALLEL_COPY_THRESHOLD` so large transfers never run single-threaded on the GPU path.
///
/// # Safety
/// `src` and `dst` must be valid, non-overlapping regions of at least `len` bytes.
unsafe fn parallel_copy(src: *const u8, dst: *mut u8, len: usize) {
    if len < PARALLEL_COPY_THRESHOLD {
        // SAFETY: caller guarantees valid non-overlapping buffers.
        unsafe { core::ptr::copy_nonoverlapping(src, dst, len) };
        return;
    }
    let workers = 4usize;
    let chunk = (len / workers).max(PAGE_SIZE as usize);
    let src_addr = src as usize;
    let dst_addr = dst as usize;
    std::thread::scope(|scope| {
        let mut off = 0usize;
        while off < len {
            let n = (len - off).min(chunk);
            let s = src_addr + off;
            let d = dst_addr + off;
            scope.spawn(move || {
                // SAFETY: disjoint slices within caller's non-overlapping buffers.
                unsafe { core::ptr::copy_nonoverlapping(s as *const u8, d as *mut u8, n) };
            });
            off += n;
        }
    });
}

// ---- Per-client NativeAdrenoABI v2 state machine ------------------------------------------------

#[derive(Clone, Debug)]
struct ChunkBacking {
    kgsl_id: u32,
    dmabuf_fd: c_int,
    size: u64,
}

#[derive(Clone, Debug)]
enum BoBacking {
    /// `BO_ALLOC`: KGSL-owned allocation, optionally mapped into guest VA via `IOConnectMapMemory64`.
    Owned { kgsl_id: u32, mmapsize: u64, coherent: bool, cpu_addr: u64 },
    /// `BO_IMPORT` over `surface_ram` `udmabuf` chunks (zero-copy `IOSurface`).
    Udmabuf { user_addr: u64, chunks: Vec<ChunkBacking>, coherent: bool },
    /// `BO_IMPORT` via `KGSL_USER_MEM_TYPE_ADDR` (zero-copy user pointer).
    UserAddr { user_addr: u64, kgsl_id: u32, coherent: bool },
    /// `BO_IMPORT` fallback when kernel refuses `KGSL_USER_MEM_TYPE_ADDR`: shadow KGSL BO synced on submit/wait.
    Shadow { user_addr: u64, kgsl_id: u32, mmapsize: u64, shadow_addr: u64, coherent: bool, writable: bool },
}

#[derive(Clone, Debug)]
struct BoEntry {
    size: u64,
    iova: u64,
    bound: bool,
    backing: BoBacking,
    metadata_bytes: u32,
    metadata: [u8; ABI_METADATA_BYTES],
}

impl BoEntry {
    fn primary_kgsl_id(&self) -> u32 {
        match &self.backing {
            BoBacking::Owned { kgsl_id, .. }
            | BoBacking::UserAddr { kgsl_id, .. }
            | BoBacking::Shadow { kgsl_id, .. } => *kgsl_id,
            BoBacking::Udmabuf { chunks, .. } => chunks.first().map_or(0, |c| c.kgsl_id),
        }
    }

    fn needs_cache_sync(&self) -> bool {
        match &self.backing {
            BoBacking::Owned { coherent, .. }
            | BoBacking::Udmabuf { coherent, .. }
            | BoBacking::UserAddr { coherent, .. }
            | BoBacking::Shadow { coherent, .. } => !*coherent,
        }
    }
}

struct ClientInner {
    hw: HardwareInfo,
    vbo_id: u32,
    va_start: u64,
    va_size: u64,
    io_coherent: bool,
    queue_id: u32,
    next_handle: u32,
    free_handles: Vec<u32>,
    next_timestamp: u32,
    bos: BTreeMap<u64, BoEntry>,
}

pub struct NativeMetalClient<K: KgslOps> {
    ops: Arc<K>,
    inner: Mutex<ClientInner>,
}

fn read_pod<T: Copy>(bytes: &[u8]) -> Option<T> {
    if bytes.len() < size_of::<T>() {
        return None;
    }
    let mut out = core::mem::MaybeUninit::<T>::zeroed();
    // SAFETY: checked `bytes.len() >= size_of::<T>()`.
    unsafe {
        core::ptr::copy_nonoverlapping(bytes.as_ptr(), out.as_mut_ptr().cast::<u8>(), size_of::<T>());
        Some(out.assume_init())
    }
}

fn pod_bytes<T: Copy>(val: &T) -> &[u8] {
    // SAFETY: `T` is `Copy` (`#[repr(C)]` wire struct).
    unsafe { core::slice::from_raw_parts((val as *const T).cast::<u8>(), size_of::<T>()) }
}

fn allocate_vbo_with_headroom<K: KgslOps>(ops: &K) -> Result<(u32, u64, u64), i32> {
    let mut last_err = libc::ENOMEM;
    for &size in &VBO_LADDER {
        // Headroom probe (matching drm2kgsl patch 0001): ensure 32 GiB remains beside the VBO
        // for KGSL's per-object GPU addresses (fixes S24 Ultra 256 GiB ENOMEM).
        if let Ok((probe_vbo, _)) = ops.alloc_vbo(size, true) {
            let fits = match ops.alloc_vbo(VBO_HEADROOM_BYTES, true) {
                Ok((probe_room, _)) => {
                    ops.free_obj(probe_room);
                    true
                }
                Err(_) => false,
            };
            ops.free_obj(probe_vbo);
            if !fits {
                continue;
            }
        }
        match ops.alloc_vbo(size, false) {
            Ok((vbo_id, va_start)) => return Ok((vbo_id, va_start, size)),
            Err(e) => last_err = e,
        }
    }
    Err(last_err)
}

impl<K: KgslOps> NativeMetalClient<K> {
    pub fn open(ops: Arc<K>) -> Result<Self, i32> {
        let hw = ops.probe_hardware()?;
        let (vbo_id, va_start, va_size) = allocate_vbo_with_headroom(ops.as_ref())?;
        // Probe whether this kernel accepts KGSL_MEMFLAGS_IOCOHERENT on a 4 KiB test BO.
        let io_coherent = match ops.alloc_bo(PAGE_SIZE, true) {
            Ok((id, _, coherent)) => {
                ops.free_obj(id);
                coherent
            }
            Err(_) => false,
        };
        Ok(Self {
            ops,
            inner: Mutex::new(ClientInner {
                hw,
                vbo_id,
                va_start,
                va_size,
                io_coherent,
                queue_id: 0,
                next_handle: 1,
                free_handles: Vec::new(),
                next_timestamp: 1,
                bos: BTreeMap::new(),
            }),
        })
    }

    fn alloc_handle(st: &mut ClientInner) -> Result<u64, i32> {
        if let Some(h) = st.free_handles.pop() {
            return Ok(u64::from(h));
        }
        if st.next_handle >= MAX_BOS {
            return Err(K_IORETURN_NO_RESOURCES);
        }
        let h = st.next_handle;
        st.next_handle += 1;
        Ok(u64::from(h))
    }

    fn unbind_and_release_bo(&self, vbo_id: u32, va_start: u64, bo: &mut BoEntry) {
        if bo.bound {
            let target_base = bo.iova.saturating_sub(va_start);
            match &bo.backing {
                BoBacking::Owned { kgsl_id, .. }
                | BoBacking::UserAddr { kgsl_id, .. }
                | BoBacking::Shadow { kgsl_id, .. } => {
                    let _ = self.ops.bind_ranges(vbo_id, &[(*kgsl_id, target_base, bo.size)], false);
                }
                BoBacking::Udmabuf { chunks, .. } => {
                    let mut off = 0u64;
                    let mut ranges = Vec::with_capacity(chunks.len());
                    for c in chunks {
                        ranges.push((c.kgsl_id, target_base + off, c.size));
                        off += c.size;
                    }
                    let _ = self.ops.bind_ranges(vbo_id, &ranges, false);
                }
            }
            bo.bound = false;
        }
        match &mut bo.backing {
            BoBacking::Owned { kgsl_id, mmapsize, cpu_addr, .. } => {
                if *cpu_addr != 0 {
                    self.ops.munmap_bo(*cpu_addr, *mmapsize);
                    *cpu_addr = 0;
                }
                self.ops.free_obj(*kgsl_id);
                *kgsl_id = 0;
            }
            BoBacking::Udmabuf { chunks, .. } => {
                for c in chunks.drain(..) {
                    self.ops.free_obj(c.kgsl_id);
                    self.ops.close_fd(c.dmabuf_fd);
                }
            }
            BoBacking::UserAddr { kgsl_id, .. } => {
                self.ops.free_obj(*kgsl_id);
                *kgsl_id = 0;
            }
            BoBacking::Shadow { kgsl_id, mmapsize, shadow_addr, .. } => {
                if *shadow_addr != 0 {
                    self.ops.munmap_bo(*shadow_addr, *mmapsize);
                    *shadow_addr = 0;
                }
                self.ops.free_obj(*kgsl_id);
                *kgsl_id = 0;
            }
        }
    }

    pub fn call_tunnel(&self, struct_in: &[u8], struct_out_max: u64, struct_out: &mut Vec<u8>) -> i32 {
        struct_out.clear();
        if struct_in.len() < 8 {
            return K_IORETURN_BAD_ARGUMENT;
        }
        let magic = u32::from_le_bytes(struct_in[0..4].try_into().unwrap());
        if magic != NATIVE_ADRENO_TUNNEL_MAGIC {
            return K_IORETURN_BAD_ARGUMENT;
        }
        let abi_method = u32::from_le_bytes(struct_in[4..8].try_into().unwrap());
        let payload = &struct_in[8..];

        if abi_method == NATIVE_ADRENO_PROBE_METHOD {
            return 0;
        }

        // WAIT_FENCE sleeps in KGSL outside the client mutex so concurrent threads never block.
        if abi_method == method::WAIT_FENCE {
            return self.handle_wait_fence(payload);
        }

        let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        match abi_method {
            method::QUERY => {
                if struct_out_max != size_of::<AbiParams>() as u64 {
                    return K_IORETURN_BAD_ARGUMENT;
                }
                let mut flags = params_flags::HOST_IMPORT;
                if st.io_coherent {
                    flags |= params_flags::OWNED_COHERENT;
                }
                let rep = AbiParams {
                    abi_version: NATIVE_ADRENO_ABI_VERSION,
                    input_bits: 48,
                    output_bits: 48,
                    flags,
                    max_bo_bytes: MAX_BO_BYTES,
                };
                struct_out.extend_from_slice(pod_bytes(&rep));
                0
            }
            method::GET_DEVICE_INFO => {
                if struct_out_max != size_of::<AbiDeviceInfo>() as u64 {
                    return K_IORETURN_BAD_ARGUMENT;
                }
                let rep = AbiDeviceInfo {
                    chip_id: st.hw.chip_id,
                    gmem_bytes: st.hw.gmem_bytes,
                    gmem_base: st.hw.gmem_base,
                    uche_trap_base: st.hw.uche_trap_base,
                    va_start: st.va_start,
                    va_size: st.va_size,
                    highest_bank_bit: st.hw.highest_bank_bit,
                    ubwc_swizzle: st.hw.ubwc_swizzle,
                    macrotile_mode: st.hw.macrotile_mode,
                    ubwc_version: st.hw.ubwc_version,
                    flags: device_flags::CLIENT_IOVA | if st.io_coherent { device_flags::CACHED_COHERENT } else { 0 },
                    reserved: 0,
                };
                struct_out.extend_from_slice(pod_bytes(&rep));
                0
            }
            method::CREATE_QUEUE => {
                if st.queue_id == 0 {
                    match self.ops.create_drawctxt() {
                        Ok(id) => st.queue_id = id,
                        Err(_) => return K_IORETURN_NO_RESOURCES,
                    }
                }
                if struct_out_max == size_of::<AbiQueueReply>() as u64 {
                    let rep = AbiQueueReply { queue: u64::from(st.queue_id) };
                    struct_out.extend_from_slice(pod_bytes(&rep));
                }
                0
            }
            method::CLOSE_QUEUE => {
                if st.queue_id != 0 {
                    let q = st.queue_id;
                    st.queue_id = 0;
                    self.ops.destroy_drawctxt(q);
                }
                0
            }
            method::BO_ALLOC => {
                let Some(req) = read_pod::<AbiBoAlloc>(payload) else {
                    return K_IORETURN_BAD_ARGUMENT;
                };
                if struct_out_max != size_of::<AbiBoAllocReply>() as u64
                    || req.bytes == 0
                    || (req.bytes & (PAGE_SIZE - 1)) != 0
                    || req.bytes > MAX_BO_BYTES
                {
                    return K_IORETURN_BAD_ARGUMENT;
                }
                let handle = match Self::alloc_handle(&mut st) {
                    Ok(h) => h,
                    Err(e) => return e,
                };
                let (kgsl_id, mmapsize, coherent) = match self.ops.alloc_bo(req.bytes, st.io_coherent) {
                    Ok(v) => v,
                    Err(_) => {
                        st.free_handles.push(handle as u32);
                        return K_IORETURN_NO_MEMORY;
                    }
                };
                st.bos.insert(
                    handle,
                    BoEntry {
                        size: req.bytes,
                        iova: 0,
                        bound: false,
                        backing: BoBacking::Owned { kgsl_id, mmapsize, coherent, cpu_addr: 0 },
                        metadata_bytes: 0,
                        metadata: [0u8; ABI_METADATA_BYTES],
                    },
                );
                let rep = AbiBoAllocReply { handle };
                struct_out.extend_from_slice(pod_bytes(&rep));
                0
            }
            method::BO_IMPORT => {
                let Some(req) = read_pod::<AbiBoImport>(payload) else {
                    return K_IORETURN_BAD_ARGUMENT;
                };
                if struct_out_max != size_of::<AbiBoAllocReply>() as u64
                    || req.address == 0
                    || req.bytes == 0
                    || ((req.address | req.bytes) & (PAGE_SIZE - 1)) != 0
                    || req.bytes > MAX_BO_BYTES
                {
                    return K_IORETURN_BAD_ARGUMENT;
                }
                let handle = match Self::alloc_handle(&mut st) {
                    Ok(h) => h,
                    Err(e) => return e,
                };
                let backing = match self.import_user_memory(req.address, req.bytes, st.io_coherent) {
                    Ok(b) => b,
                    Err(e) => {
                        st.free_handles.push(handle as u32);
                        return e;
                    }
                };
                st.bos.insert(
                    handle,
                    BoEntry {
                        size: req.bytes,
                        iova: 0,
                        bound: false,
                        backing,
                        metadata_bytes: 0,
                        metadata: [0u8; ABI_METADATA_BYTES],
                    },
                );
                let rep = AbiBoAllocReply { handle };
                struct_out.extend_from_slice(pod_bytes(&rep));
                0
            }
            method::BO_MAP => {
                let Some(req) = read_pod::<AbiBoMap>(payload) else {
                    return K_IORETURN_BAD_ARGUMENT;
                };
                if struct_out_max != size_of::<AbiBoMapReply>() as u64 || (req.iova & (PAGE_SIZE - 1)) != 0 {
                    return K_IORETURN_BAD_ARGUMENT;
                }
                let (vbo_id, va_start, va_end) = (st.vbo_id, st.va_start, st.va_start.saturating_add(st.va_size));
                let Some(bo) = st.bos.get_mut(&req.handle) else {
                    return K_IORETURN_BAD_ARGUMENT;
                };
                if bo.bound {
                    return K_IORETURN_BUSY;
                }
                let Some(req_end) = req.iova.checked_add(bo.size) else {
                    return K_IORETURN_BAD_ARGUMENT;
                };
                if req.iova < va_start || req_end > va_end {
                    return K_IORETURN_BAD_ARGUMENT;
                }
                let target_base = req.iova - va_start;
                if let BoBacking::Shadow { writable, .. } = &mut bo.backing {
                    *writable = (req.permissions & 2) != 0;
                }
                let bind_res = match &bo.backing {
                    BoBacking::Owned { kgsl_id, .. }
                    | BoBacking::UserAddr { kgsl_id, .. }
                    | BoBacking::Shadow { kgsl_id, .. } => {
                        self.ops.bind_ranges(vbo_id, &[(*kgsl_id, target_base, bo.size)], true)
                    }
                    BoBacking::Udmabuf { chunks, .. } => {
                        let mut off = 0u64;
                        let mut ranges = Vec::with_capacity(chunks.len());
                        for c in chunks {
                            ranges.push((c.kgsl_id, target_base + off, c.size));
                            off += c.size;
                        }
                        self.ops.bind_ranges(vbo_id, &ranges, true)
                    }
                };
                if bind_res.is_err() {
                    return K_IORETURN_NO_MEMORY;
                }
                bo.iova = req.iova;
                bo.bound = true;
                let rep = AbiBoMapReply { iova: req.iova };
                struct_out.extend_from_slice(pod_bytes(&rep));
                0
            }
            method::BO_CPU_MAP => {
                let Some(req) = read_pod::<AbiBoCpuMap>(payload) else {
                    return K_IORETURN_BAD_ARGUMENT;
                };
                if struct_out_max != size_of::<AbiBoCpuMapReply>() as u64 {
                    return K_IORETURN_BAD_ARGUMENT;
                }
                let Some(bo) = st.bos.get(&req.handle) else {
                    return K_IORETURN_BAD_ARGUMENT;
                };
                let rep = AbiBoCpuMapReply { token: req.handle as u32, reserved: 0, bytes: bo.size };
                struct_out.extend_from_slice(pod_bytes(&rep));
                0
            }
            method::BO_CPU_UNMAP => {
                let Some(req) = read_pod::<AbiBoCpuUnmap>(payload) else {
                    return K_IORETURN_BAD_ARGUMENT;
                };
                if let Some(bo) = st.bos.get_mut(&req.handle) {
                    if let BoBacking::Owned { mmapsize, cpu_addr, .. } = &mut bo.backing {
                        if *cpu_addr != 0 {
                            self.ops.munmap_bo(*cpu_addr, *mmapsize);
                            *cpu_addr = 0;
                        }
                    }
                }
                0
            }
            method::BO_FREE => {
                let Some(req) = read_pod::<AbiBoFree>(payload) else {
                    return K_IORETURN_BAD_ARGUMENT;
                };
                let (vbo_id, va_start) = (st.vbo_id, st.va_start);
                let Some(mut bo) = st.bos.remove(&req.handle) else {
                    return K_IORETURN_BAD_ARGUMENT;
                };
                self.unbind_and_release_bo(vbo_id, va_start, &mut bo);
                st.free_handles.push(req.handle as u32);
                0
            }
            method::SUBMIT => self.handle_submit(&mut st, payload, struct_out_max, struct_out),
            method::GET_TIMESTAMP => {
                if struct_out_max != size_of::<AbiTimestamp>() as u64 {
                    return K_IORETURN_BAD_ARGUMENT;
                }
                let ticks = (self.ops.uptime_ns() / 1000).saturating_mul(192) / 10;
                let rep = AbiTimestamp { ticks };
                struct_out.extend_from_slice(pod_bytes(&rep));
                0
            }
            method::GET_STATUS => {
                if struct_out_max != size_of::<AbiStatus>() as u64 {
                    return K_IORETURN_BAD_ARGUMENT;
                }
                let faults = if st.queue_id != 0 && self.ops.reset_status(st.queue_id) != 0 { 1 } else { 0 };
                let rep = AbiStatus { faults, suspends: 0 };
                struct_out.extend_from_slice(pod_bytes(&rep));
                0
            }
            method::SET_METADATA => {
                let Some(req) = read_pod::<AbiMetadata>(payload) else {
                    return K_IORETURN_BAD_ARGUMENT;
                };
                if req.bytes as usize > ABI_METADATA_BYTES {
                    return K_IORETURN_BAD_ARGUMENT;
                }
                let Some(bo) = st.bos.get_mut(&req.handle) else {
                    return K_IORETURN_BAD_ARGUMENT;
                };
                bo.metadata_bytes = req.bytes;
                bo.metadata[..req.bytes as usize].copy_from_slice(&req.text[..req.bytes as usize]);
                0
            }
            method::GET_METADATA => {
                let Some(req) = read_pod::<AbiMetadata>(payload) else {
                    return K_IORETURN_BAD_ARGUMENT;
                };
                if struct_out_max != size_of::<AbiMetadata>() as u64 {
                    return K_IORETURN_BAD_ARGUMENT;
                }
                let Some(bo) = st.bos.get(&req.handle) else {
                    return K_IORETURN_BAD_ARGUMENT;
                };
                let mut rep = AbiMetadata {
                    handle: req.handle,
                    bytes: bo.metadata_bytes,
                    reserved: 0,
                    text: [0u8; ABI_METADATA_BYTES],
                };
                rep.text[..bo.metadata_bytes as usize].copy_from_slice(&bo.metadata[..bo.metadata_bytes as usize]);
                struct_out.extend_from_slice(pod_bytes(&rep));
                0
            }
            method::SET_PRIORITY | method::NOTE => 0,
            _ => K_IORETURN_UNSUPPORTED,
        }
    }

    fn import_user_memory(&self, address: u64, bytes: u64, io_coherent: bool) -> Result<BoBacking, i32> {
        // 1. Zero-copy IOSurface fast path: create chunked udmabufs over `surface_ram` memfd.
        if let Some((ram_fd, ram_off)) = self.ops.lookup_iosurface_ram(address, bytes) {
            let mut chunks = Vec::new();
            let mut done = 0u64;
            let mut failed = false;
            while done < bytes {
                let len = (bytes - done).min(UDMABUF_CHUNK_BYTES);
                match self.ops.create_udmabuf(ram_fd, ram_off + done, len) {
                    Ok(dmabuf_fd) => match self.ops.import_dmabuf(dmabuf_fd, io_coherent) {
                        Ok(kgsl_id) => {
                            chunks.push(ChunkBacking { kgsl_id, dmabuf_fd, size: len });
                            done += len;
                        }
                        Err(_) => {
                            self.ops.close_fd(dmabuf_fd);
                            failed = true;
                            break;
                        }
                    },
                    Err(_) => {
                        failed = true;
                        break;
                    }
                }
            }
            if !failed && !chunks.is_empty() {
                return Ok(BoBacking::Udmabuf { user_addr: address, chunks, coherent: io_coherent });
            }
            for c in chunks {
                self.ops.free_obj(c.kgsl_id);
                self.ops.close_fd(c.dmabuf_fd);
            }
        }

        // 2. Direct userptr import when the kernel allows `KGSL_USER_MEM_TYPE_ADDR`.
        if let Ok(kgsl_id) = self.ops.import_useraddr(address, bytes, io_coherent) {
            return Ok(BoBacking::UserAddr { user_addr: address, kgsl_id, coherent: io_coherent });
        }

        // 3. Shadow KGSL BO fallback for non-IOSurface user memory on kernels restricting userptr.
        let (kgsl_id, mmapsize, coherent) = self.ops.alloc_bo(bytes, io_coherent).map_err(|_| K_IORETURN_NO_MEMORY)?;
        let shadow_addr = match self.ops.mmap_bo(kgsl_id, mmapsize) {
            Ok(a) => a,
            Err(_) => {
                self.ops.free_obj(kgsl_id);
                return Err(K_IORETURN_NO_MEMORY);
            }
        };
        Ok(BoBacking::Shadow { user_addr: address, kgsl_id, mmapsize, shadow_addr, coherent, writable: true })
    }

    fn handle_submit(
        &self,
        st: &mut ClientInner,
        payload: &[u8],
        struct_out_max: u64,
        struct_out: &mut Vec<u8>,
    ) -> i32 {
        if struct_out_max != size_of::<AbiSubmitReply>() as u64 {
            return K_IORETURN_BAD_ARGUMENT;
        }
        let is_plain = payload.len() == size_of::<AbiSubmit>();
        let is_scoped = payload.len() == size_of::<AbiSubmitScoped>();
        if !is_plain && !is_scoped {
            return K_IORETURN_BAD_ARGUMENT;
        }
        let buffer_count = u32::from_le_bytes(payload[0..4].try_into().unwrap()) as usize;
        if buffer_count == 0 || buffer_count > ABI_MAX_BUFFERS {
            return K_IORETURN_BAD_ARGUMENT;
        }
        if st.queue_id == 0 {
            match self.ops.create_drawctxt() {
                Ok(id) => st.queue_id = id,
                Err(_) => return K_IORETURN_NO_RESOURCES,
            }
        }

        // Upload any shadow-backed imports and clean CPU caches for non-coherent BOs before GPU read.
        for bo in st.bos.values() {
            if !bo.bound {
                continue;
            }
            if let BoBacking::Shadow { user_addr, shadow_addr, kgsl_id, coherent, .. } = bo.backing {
                // SAFETY: `user_addr` and `shadow_addr` are valid guest/shadow mappings of `bo.size`.
                unsafe { parallel_copy(user_addr as *const u8, shadow_addr as *mut u8, bo.size as usize) };
                if !coherent {
                    self.ops.sync_obj(kgsl_id, bo.size, true);
                }
            } else if bo.needs_cache_sync() {
                let id = bo.primary_kgsl_id();
                if id != 0 {
                    self.ops.sync_obj(id, bo.size, true);
                }
            }
        }

        let mut ibs = Vec::with_capacity(buffer_count);
        let stride = size_of::<AbiSubmitBuffer>();
        for i in 0..buffer_count {
            let off = 32 + i * stride;
            let Some(buf) = read_pod::<AbiSubmitBuffer>(&payload[off..off + stride]) else {
                return K_IORETURN_BAD_ARGUMENT;
            };
            let Some(bo) = st.bos.get(&buf.handle) else {
                return K_IORETURN_BAD_ARGUMENT;
            };
            let Some(end) = buf.iova.checked_add(buf.bytes) else {
                return K_IORETURN_BAD_ARGUMENT;
            };
            let Some(bo_end) = bo.iova.checked_add(bo.size) else {
                return K_IORETURN_BAD_ARGUMENT;
            };
            if !bo.bound || buf.iova < bo.iova || end > bo_end {
                return K_IORETURN_BAD_ARGUMENT;
            }
            ibs.push((bo.primary_kgsl_id(), buf.iova, buf.iova - bo.iova, buf.bytes));
        }

        let ts = st.next_timestamp;
        st.next_timestamp = st.next_timestamp.wrapping_add(1).max(1);
        if self.ops.submit_ibs(st.queue_id, ts, &ibs).is_err() {
            return K_IORETURN_ERROR;
        }
        let rep = AbiSubmitReply { fence: u64::from(ts) };
        struct_out.extend_from_slice(pod_bytes(&rep));
        0
    }

    fn handle_wait_fence(&self, payload: &[u8]) -> i32 {
        let Some(req) = read_pod::<AbiWaitFence>(payload) else {
            return K_IORETURN_BAD_ARGUMENT;
        };
        let queue_id = {
            let st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            st.queue_id
        };
        if queue_id == 0 {
            return 0;
        }
        let timeout_ms = if req.timeout_ns == 0 {
            0
        } else {
            ((req.timeout_ns.saturating_add(999_999)) / 1_000_000).min(u64::from(u32::MAX)) as u32
        };
        if let Err(err) = self.ops.wait_timestamp(queue_id, req.fence as u32, timeout_ms) {
            return if err == libc::ETIMEDOUT { K_IORETURN_TIMEOUT } else { K_IORETURN_ERROR };
        }
        // Invalidate caches on non-coherent BOs and download writable shadow imports.
        let st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        for bo in st.bos.values() {
            if !bo.bound {
                continue;
            }
            if let BoBacking::Shadow { user_addr, shadow_addr, kgsl_id, coherent, writable, .. } = bo.backing {
                if !coherent {
                    self.ops.sync_obj(kgsl_id, bo.size, false);
                }
                if writable {
                    // SAFETY: valid shadow and user buffers of `bo.size` bytes.
                    unsafe { parallel_copy(shadow_addr as *const u8, user_addr as *mut u8, bo.size as usize) };
                }
            } else if bo.needs_cache_sync() {
                let id = bo.primary_kgsl_id();
                if id != 0 {
                    self.ops.sync_obj(id, bo.size, false);
                }
            }
        }
        0
    }

    pub fn map_memory(&self, token: u32) -> Result<(u64, u64), i32> {
        let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let Some(bo) = st.bos.get_mut(&u64::from(token)) else {
            return Err(K_IORETURN_BAD_ARGUMENT);
        };
        let size = bo.size;
        match &mut bo.backing {
            BoBacking::Owned { kgsl_id, mmapsize, cpu_addr, .. } => {
                if *cpu_addr == 0 {
                    let addr = self.ops.mmap_bo(*kgsl_id, *mmapsize).map_err(|_| K_IORETURN_NO_MEMORY)?;
                    *cpu_addr = addr;
                }
                Ok((*cpu_addr, size))
            }
            BoBacking::Udmabuf { user_addr, .. }
            | BoBacking::UserAddr { user_addr, .. }
            | BoBacking::Shadow { user_addr, .. } => Ok((*user_addr, size)),
        }
    }

    pub fn unmap_memory(&self, token: u32) -> i32 {
        let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(bo) = st.bos.get_mut(&u64::from(token)) {
            if let BoBacking::Owned { mmapsize, cpu_addr, .. } = &mut bo.backing {
                if *cpu_addr != 0 {
                    self.ops.munmap_bo(*cpu_addr, *mmapsize);
                    *cpu_addr = 0;
                }
            }
        }
        0
    }
}

impl<K: KgslOps> Drop for NativeMetalClient<K> {
    fn drop(&mut self) {
        let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let (vbo_id, va_start) = (st.vbo_id, st.va_start);
        let mut bos = core::mem::take(&mut st.bos);
        for (_, mut bo) in bos.iter_mut() {
            self.unbind_and_release_bo(vbo_id, va_start, &mut bo);
        }
        if st.queue_id != 0 {
            self.ops.destroy_drawctxt(st.queue_id);
            st.queue_id = 0;
        }
        if st.vbo_id != 0 {
            self.ops.free_obj(st.vbo_id);
            st.vbo_id = 0;
        }
    }
}

// ---- Global ikernel process integration ---------------------------------------------------------

static g_active: AtomicBool = AtomicBool::new(false);
static g_chip_id: AtomicU32 = AtomicU32::new(0);
static g_surface_ram_fd: AtomicI32 = AtomicI32::new(-1);
static g_surface_ram_size: AtomicU64 = AtomicU64::new(0);

static g_client_lock: Mutex<Option<Arc<NativeMetalClient<RealKgsl>>>> = Mutex::new(None);
static g_client_opens: AtomicU32 = AtomicU32::new(0);

fn create_sealable_surface_ram() -> Option<(c_int, u64)> {
    // SAFETY: Linux `memfd_create` + `ftruncate` + `F_ADD_SEALS(F_SEAL_SHRINK)` so `/dev/udmabuf`
    // accepts zero-copy slices of any IOSurface allocated from this file. Moved above the 0..1024
    // `POSIX_SPAWN_CLOEXEC_DEFAULT` sweep so child processes (`backboardd`, `cameracaptured`) keep it.
    unsafe {
        let raw = libc::syscall(
            libc::SYS_memfd_create,
            c"oneios-nm-surfaces".as_ptr(),
            (libc::MFD_CLOEXEC | libc::MFD_ALLOW_SEALING) as libc::c_uint,
        ) as c_int;
        if raw < 0 {
            return None;
        }
        let fd = move_private_fd(raw);
        if libc::ftruncate(fd, SURFACE_RAM_BYTES as libc::off_t) != 0 {
            libc::close(fd);
            return None;
        }
        let _ = libc::fcntl(fd, libc::F_ADD_SEALS, libc::F_SEAL_SHRINK);
        Some((fd, SURFACE_RAM_BYTES))
    }
}

/// Initialize the NativeMetal backend before the first fork. Probes `/dev/kgsl-3d0` for a
/// supported Adreno 740/750 GPU and creates the shared `surface_ram` memfd.
pub fn init() -> Option<HardwareInfo> {
    let probe = match RealKgsl::open() {
        Ok(kgsl) => kgsl,
        Err(err) => {
            logf!("ikernel: --gpu-engine nativemetal: cannot open /dev/kgsl-3d0 (errno %d)", err);
            return None;
        }
    };
    let hw = match probe.probe_hardware() {
        Ok(hw) => hw,
        Err(err) => {
            logf!("ikernel: --gpu-engine nativemetal: unsupported GPU or KGSL probe failed (errno %d)", err);
            return None;
        }
    };
    drop(probe);

    if let Some((fd, size)) = create_sealable_surface_ram() {
        g_surface_ram_fd.store(fd, Ordering::Release);
        g_surface_ram_size.store(size, Ordering::Release);
    } else {
        logf!("ikernel: nativemetal: could not create sealable surface_ram memfd; falling back to per-surface files");
    }
    g_chip_id.store(hw.chip_id, Ordering::Release);
    g_active.store(true, Ordering::Release);
    let model = hw.model_name();
    logf!(
        "ikernel: gpu engine nativemetal ready (%.*s, chip_id=0x%08x, raw=0x%08x, gmem=%u KiB)",
        model.len() as c_int,
        model.as_ptr() as *const core::ffi::c_char,
        hw.chip_id,
        hw.raw_chip_id,
        hw.gmem_bytes >> 10
    );
    Some(hw)
}

pub fn active() -> bool {
    g_active.load(Ordering::Acquire)
}

pub fn chip_id() -> u32 {
    g_chip_id.load(Ordering::Acquire)
}

pub fn model_name() -> &'static [u8] {
    if chip_id() == ADRENO750_CHIP_ID {
        b"Adreno 750"
    } else {
        b"Adreno 740"
    }
}

pub fn surface_ram(fd: &mut c_int, size: &mut u64) -> bool {
    let f = g_surface_ram_fd.load(Ordering::Acquire);
    let s = g_surface_ram_size.load(Ordering::Acquire);
    if f >= 0 && s > 0 {
        *fd = f;
        *size = s;
        true
    } else {
        false
    }
}

pub fn open_client() -> i32 {
    if !active() {
        return K_IORETURN_UNSUPPORTED;
    }
    let mut guard = g_client_lock.lock().unwrap_or_else(|e| e.into_inner());
    if guard.is_none() {
        let Ok(kgsl) = RealKgsl::open() else {
            return K_IORETURN_NO_RESOURCES;
        };
        let Ok(client) = NativeMetalClient::open(Arc::new(kgsl)) else {
            return K_IORETURN_NO_RESOURCES;
        };
        *guard = Some(Arc::new(client));
    }
    g_client_opens.fetch_add(1, Ordering::AcqRel);
    0
}

pub fn close_client() {
    let mut guard = g_client_lock.lock().unwrap_or_else(|e| e.into_inner());
    let cur = g_client_opens.load(Ordering::Acquire);
    let left = if cur > 0 {
        let next = cur - 1;
        g_client_opens.store(next, Ordering::Release);
        next
    } else {
        0
    };
    if left == 0 {
        *guard = None;
    }
}

pub fn reset_process() {
    let mut guard = g_client_lock.lock().unwrap_or_else(|e| e.into_inner());
    g_client_opens.store(0, Ordering::Release);
    *guard = None;
}

pub fn reset_after_fork() {
    // In a forked child, drop the parent's Arc cleanly if uncontended; never reuse parent's KGSL fd.
    g_client_opens.store(0, Ordering::Release);
    if let Ok(mut guard) = g_client_lock.try_lock() {
        if let Some(client) = guard.take() {
            // Leak the parent's client handle in the child so we don't issue KGSL ioctls on the
            // parent's inherited descriptor before exec (the descriptor is O_CLOEXEC).
            core::mem::forget(client);
        }
    }
}

pub fn call_method(struct_in: &[u8], struct_out_max: u64, struct_out: &mut Vec<u8>) -> i32 {
    let client = {
        let guard = g_client_lock.lock().unwrap_or_else(|e| e.into_inner());
        guard.clone()
    };
    let Some(client) = client else {
        return K_IORETURN_NOT_OPEN;
    };
    client.call_tunnel(struct_in, struct_out_max, struct_out)
}

pub fn map_memory(token: u32) -> Result<(u64, u64), i32> {
    let client = {
        let guard = g_client_lock.lock().unwrap_or_else(|e| e.into_inner());
        guard.clone()
    };
    let Some(client) = client else {
        return Err(K_IORETURN_NOT_OPEN);
    };
    client.map_memory(token)
}

pub fn unmap_memory(token: u32) -> i32 {
    let client = {
        let guard = g_client_lock.lock().unwrap_or_else(|e| e.into_inner());
        guard.clone()
    };
    let Some(client) = client else {
        return K_IORETURN_NOT_OPEN;
    };
    client.unmap_memory(token)
}

#[cfg(test)]
pub(crate) fn set_active_for_test(on: bool, chip: u32) -> (bool, u32) {
    let prev = (g_active.swap(on, Ordering::AcqRel), g_chip_id.swap(chip, Ordering::AcqRel));
    prev
}

#[cfg(test)]
mod tests {
    use super::*;

    struct MockState {
        raw_chip_id: u32,
        vbo_limit: u64,
        io_coherent: bool,
        allow_useraddr: bool,
        wait_timeout: bool,
        next_obj_id: u32,
        next_ctx_id: u32,
        next_fd: c_int,
        allocated_objs: BTreeMap<u32, u64>,
        bound_ranges: Vec<(u32, u64, u64, bool)>,
        submitted: Vec<(u32, u32, Vec<(u32, u64, u64, u64)>)>,
        waited: Vec<(u32, u32, u32)>,
        iosurface_ram: Option<(u64, u64, c_int, u64)>,
        heap_buffers: BTreeMap<u64, Vec<u8>>,
    }

    struct MockKgsl {
        st: Mutex<MockState>,
    }

    impl MockKgsl {
        fn new(raw_chip_id: u32) -> Arc<Self> {
            Arc::new(Self {
                st: Mutex::new(MockState {
                    raw_chip_id,
                    vbo_limit: 192 << 30,
                    io_coherent: true,
                    allow_useraddr: false,
                    wait_timeout: false,
                    next_obj_id: 10,
                    next_ctx_id: 1,
                    next_fd: 100,
                    allocated_objs: BTreeMap::new(),
                    bound_ranges: Vec::new(),
                    submitted: Vec::new(),
                    waited: Vec::new(),
                    iosurface_ram: None,
                    heap_buffers: BTreeMap::new(),
                }),
            })
        }
    }

    impl KgslOps for MockKgsl {
        fn probe_hardware(&self) -> Result<HardwareInfo, i32> {
            let st = self.st.lock().unwrap();
            let Some((chip_id, _)) = supported_chip_id(st.raw_chip_id) else {
                return Err(libc::ENOTSUP);
            };
            Ok(HardwareInfo {
                chip_id,
                raw_chip_id: st.raw_chip_id,
                gmem_bytes: 3 * 1024 * 1024,
                gmem_base: 0x0100_0000,
                uche_trap_base: FALLBACK_UCHE_TRAP_BASE,
                highest_bank_bit: 16,
                ubwc_swizzle: 6,
                macrotile_mode: 1,
                ubwc_version: 4,
            })
        }

        fn alloc_vbo(&self, size: u64, no_map_zero: bool) -> Result<(u32, u64), i32> {
            let mut st = self.st.lock().unwrap();
            let active_vbo_bytes: u64 = st.allocated_objs.values().sum();
            if active_vbo_bytes + size > st.vbo_limit + VBO_HEADROOM_BYTES {
                return Err(libc::ENOMEM);
            }
            let id = st.next_obj_id;
            st.next_obj_id += 1;
            st.allocated_objs.insert(id, size);
            Ok((id, if no_map_zero { 0 } else { 0x40_0000_0000 }))
        }

        fn alloc_bo(&self, size: u64, coherent: bool) -> Result<(u32, u64, bool), i32> {
            let mut st = self.st.lock().unwrap();
            let id = st.next_obj_id;
            st.next_obj_id += 1;
            st.allocated_objs.insert(id, size);
            Ok((id, size, coherent && st.io_coherent))
        }

        fn import_dmabuf(&self, _fd: c_int, _coherent: bool) -> Result<u32, i32> {
            let mut st = self.st.lock().unwrap();
            let id = st.next_obj_id;
            st.next_obj_id += 1;
            st.allocated_objs.insert(id, PAGE_SIZE);
            Ok(id)
        }

        fn import_useraddr(&self, _addr: u64, len: u64, _coherent: bool) -> Result<u32, i32> {
            let mut st = self.st.lock().unwrap();
            if !st.allow_useraddr {
                return Err(libc::EINVAL);
            }
            let id = st.next_obj_id;
            st.next_obj_id += 1;
            st.allocated_objs.insert(id, len);
            Ok(id)
        }

        fn create_udmabuf(&self, _memfd: c_int, _offset: u64, _size: u64) -> Result<c_int, i32> {
            let mut st = self.st.lock().unwrap();
            let fd = st.next_fd;
            st.next_fd += 1;
            Ok(fd)
        }

        fn close_fd(&self, _fd: c_int) {}

        fn bind_ranges(&self, _vbo_id: u32, chunks: &[(u32, u64, u64)], bind: bool) -> Result<(), i32> {
            let mut st = self.st.lock().unwrap();
            for &(id, off, len) in chunks {
                st.bound_ranges.push((id, off, len, bind));
            }
            Ok(())
        }

        fn free_obj(&self, id: u32) {
            self.st.lock().unwrap().allocated_objs.remove(&id);
        }

        fn sync_obj(&self, _id: u32, _len: u64, _to_gpu: bool) {}

        fn mmap_bo(&self, _id: u32, mmapsize: u64) -> Result<u64, i32> {
            let mut buf = vec![0u8; mmapsize as usize];
            let addr = buf.as_mut_ptr() as u64;
            self.st.lock().unwrap().heap_buffers.insert(addr, buf);
            Ok(addr)
        }

        fn munmap_bo(&self, addr: u64, _mmapsize: u64) {
            self.st.lock().unwrap().heap_buffers.remove(&addr);
        }

        fn create_drawctxt(&self) -> Result<u32, i32> {
            let mut st = self.st.lock().unwrap();
            let id = st.next_ctx_id;
            st.next_ctx_id += 1;
            Ok(id)
        }

        fn destroy_drawctxt(&self, _ctx_id: u32) {}

        fn submit_ibs(&self, ctx_id: u32, timestamp: u32, ibs: &[(u32, u64, u64, u64)]) -> Result<(), i32> {
            self.st.lock().unwrap().submitted.push((ctx_id, timestamp, ibs.to_vec()));
            Ok(())
        }

        fn wait_timestamp(&self, ctx_id: u32, timestamp: u32, timeout_ms: u32) -> Result<(), i32> {
            let mut st = self.st.lock().unwrap();
            st.waited.push((ctx_id, timestamp, timeout_ms));
            if st.wait_timeout {
                Err(libc::ETIMEDOUT)
            } else {
                Ok(())
            }
        }

        fn reset_status(&self, _ctx_id: u32) -> u32 {
            0
        }

        fn uptime_ns(&self) -> u64 {
            1_000_000_000
        }

        fn lookup_iosurface_ram(&self, addr: u64, bytes: u64) -> Option<(c_int, u64)> {
            let st = self.st.lock().unwrap();
            let (base, len, fd, ram_at) = st.iosurface_ram?;
            if addr >= base && addr.checked_add(bytes)? <= base.checked_add(len)? {
                Some((fd, ram_at + (addr - base)))
            } else {
                None
            }
        }
    }

    fn tunnel(method_id: u32, payload: &[u8]) -> Vec<u8> {
        let mut req = Vec::with_capacity(8 + payload.len());
        req.extend_from_slice(&NATIVE_ADRENO_TUNNEL_MAGIC.to_le_bytes());
        req.extend_from_slice(&method_id.to_le_bytes());
        req.extend_from_slice(payload);
        req
    }

    #[test]
    fn chip_id_filter_accepts_only_adreno_740_and_750() {
        assert_eq!(supported_chip_id(0x4305_0A00), Some((ADRENO740_CHIP_ID, "Adreno 740")));
        assert_eq!(supported_chip_id(0x4305_0A01), Some((ADRENO740_CHIP_ID, "Adreno 740")));
        assert_eq!(supported_chip_id(0x4305_1400), Some((ADRENO750_CHIP_ID, "Adreno 750")));
        assert_eq!(supported_chip_id(0x4305_1401), Some((ADRENO750_CHIP_ID, "Adreno 750")));
        assert_eq!(supported_chip_id(0x4405_0001), None); // Adreno 830
        assert_eq!(supported_chip_id(0x4405_0A01), None); // Adreno 840
        assert_eq!(supported_chip_id(0x0703_0001), None); // Adreno 730
        assert_eq!(supported_chip_id(0x0601_0000), None); // Adreno 610

        let bad = MockKgsl::new(0x4405_0001);
        assert_eq!(NativeMetalClient::open(bad).err(), Some(libc::ENOTSUP));
    }

    #[test]
    fn vbo_headroom_ladder_steps_down_when_top_rung_leaves_no_room() {
        let mock = MockKgsl::new(0x4305_1401);
        mock.st.lock().unwrap().vbo_limit = 128 << 30;
        let client = NativeMetalClient::open(mock).unwrap();
        let mut out = Vec::new();
        assert_eq!(
            client.call_tunnel(&tunnel(method::GET_DEVICE_INFO, &[]), size_of::<AbiDeviceInfo>() as u64, &mut out),
            0
        );
        let info = read_pod::<AbiDeviceInfo>(&out).unwrap();
        assert_eq!(info.chip_id, ADRENO750_CHIP_ID);
        assert_eq!(info.va_start, 0x40_0000_0000);
        assert_eq!(info.va_size, 128 << 30);
    }

    #[test]
    fn full_abi_v2_lifecycle_alloc_map_submit_wait_free() {
        let mock = MockKgsl::new(0x4305_1401);
        let client = NativeMetalClient::open(Arc::clone(&mock)).unwrap();
        let mut out = Vec::new();

        // Probe
        assert_eq!(client.call_tunnel(&tunnel(NATIVE_ADRENO_PROBE_METHOD, &[]), 0, &mut out), 0);

        // Query
        assert_eq!(client.call_tunnel(&tunnel(method::QUERY, &[]), size_of::<AbiParams>() as u64, &mut out), 0);
        let params = read_pod::<AbiParams>(&out).unwrap();
        assert_eq!(params.abi_version, NATIVE_ADRENO_ABI_VERSION);
        assert_ne!(params.flags & params_flags::HOST_IMPORT, 0);
        assert_ne!(params.flags & params_flags::OWNED_COHERENT, 0);

        // Queue
        let q_req = AbiQueue { queue: 0 };
        assert_eq!(
            client.call_tunnel(
                &tunnel(method::CREATE_QUEUE, pod_bytes(&q_req)),
                size_of::<AbiQueueReply>() as u64,
                &mut out
            ),
            0
        );
        let q_rep = read_pod::<AbiQueueReply>(&out).unwrap();
        assert_eq!(q_rep.queue, 1);

        // Allocate BO, map GPU IOVA, map CPU view, set/get metadata
        let alloc = AbiBoAlloc { bytes: 16384, align_log2: 12, contiguous: 0 };
        assert_eq!(
            client.call_tunnel(
                &tunnel(method::BO_ALLOC, pod_bytes(&alloc)),
                size_of::<AbiBoAllocReply>() as u64,
                &mut out
            ),
            0
        );
        let handle = read_pod::<AbiBoAllocReply>(&out).unwrap().handle;
        assert_eq!(handle, 1);

        let iova = 0x40_0001_0000u64;
        let map = AbiBoMap { handle, iova, permissions: 3, writeback: 1, shareability: 3, reserved: 0 };
        assert_eq!(
            client.call_tunnel(&tunnel(method::BO_MAP, pod_bytes(&map)), size_of::<AbiBoMapReply>() as u64, &mut out),
            0
        );
        assert_eq!(read_pod::<AbiBoMapReply>(&out).unwrap().iova, iova);

        let cmap = AbiBoCpuMap { handle };
        assert_eq!(
            client.call_tunnel(
                &tunnel(method::BO_CPU_MAP, pod_bytes(&cmap)),
                size_of::<AbiBoCpuMapReply>() as u64,
                &mut out
            ),
            0
        );
        let cmap_rep = read_pod::<AbiBoCpuMapReply>(&out).unwrap();
        let (cpu_addr, cpu_len) = client.map_memory(cmap_rep.token).unwrap();
        assert_ne!(cpu_addr, 0);
        assert_eq!(cpu_len, 16384);

        let mut meta = AbiMetadata { handle, bytes: 4, reserved: 0, text: [0; ABI_METADATA_BYTES] };
        meta.text[..4].copy_from_slice(b"IB01");
        assert_eq!(client.call_tunnel(&tunnel(method::SET_METADATA, pod_bytes(&meta)), 0, &mut out), 0);
        assert_eq!(
            client.call_tunnel(
                &tunnel(method::GET_METADATA, pod_bytes(&meta)),
                size_of::<AbiMetadata>() as u64,
                &mut out
            ),
            0
        );
        assert_eq!(&read_pod::<AbiMetadata>(&out).unwrap().text[..4], b"IB01");

        // Submit IB and wait fence
        let mut sub = AbiSubmit {
            buffer_count: 1,
            reserved: 0,
            queue: q_rep.queue,
            wait_fence: 0,
            wait_timeout_ns: 0,
            buffers: [AbiSubmitBuffer::default(); ABI_MAX_BUFFERS],
        };
        sub.buffers[0] = AbiSubmitBuffer { handle, iova: iova + 256, bytes: 128 };
        assert_eq!(
            client.call_tunnel(&tunnel(method::SUBMIT, pod_bytes(&sub)), size_of::<AbiSubmitReply>() as u64, &mut out),
            0
        );
        let fence = read_pod::<AbiSubmitReply>(&out).unwrap().fence;
        assert_eq!(fence, 1);

        let wait = AbiWaitFence { fence, timeout_ns: 5_000_000 };
        assert_eq!(client.call_tunnel(&tunnel(method::WAIT_FENCE, pod_bytes(&wait)), 0, &mut out), 0);

        {
            let st = mock.st.lock().unwrap();
            assert_eq!(st.submitted.len(), 1);
            assert_eq!(st.submitted[0].2[0].1, iova + 256);
            assert_eq!(st.submitted[0].2[0].2, 256);
            assert_eq!(st.submitted[0].2[0].3, 128);
            assert_eq!(st.waited, vec![(1, 1, 5)]);
        }

        // Timeout maps to kIOReturnTimeout
        mock.st.lock().unwrap().wait_timeout = true;
        assert_eq!(client.call_tunnel(&tunnel(method::WAIT_FENCE, pod_bytes(&wait)), 0, &mut out), K_IORETURN_TIMEOUT);

        // Unmap and free
        assert_eq!(client.unmap_memory(cmap_rep.token), 0);
        let free = AbiBoFree { handle };
        assert_eq!(client.call_tunnel(&tunnel(method::BO_FREE, pod_bytes(&free)), 0, &mut out), 0);
        assert_eq!(client.call_tunnel(&tunnel(method::CLOSE_QUEUE, pod_bytes(&q_req)), 0, &mut out), 0);
    }

    #[test]
    fn iosurface_bo_import_uses_chunked_zero_copy_udmabuf() {
        let mock = MockKgsl::new(0x4305_0A01);
        let surf_base = 0x1_0000_0000u64;
        let surf_size = 96 * 1024 * 1024u64; // 96 MiB -> 64 MiB + 32 MiB udmabuf chunks
        mock.st.lock().unwrap().iosurface_ram = Some((surf_base, surf_size, 42, 0x4000));
        let client = NativeMetalClient::open(Arc::clone(&mock)).unwrap();
        let mut out = Vec::new();

        let imp = AbiBoImport { address: surf_base, bytes: surf_size };
        assert_eq!(
            client.call_tunnel(
                &tunnel(method::BO_IMPORT, pod_bytes(&imp)),
                size_of::<AbiBoAllocReply>() as u64,
                &mut out
            ),
            0
        );
        let handle = read_pod::<AbiBoAllocReply>(&out).unwrap().handle;
        let iova = 0x40_1000_0000u64;
        let map = AbiBoMap { handle, iova, permissions: 3, writeback: 1, shareability: 3, reserved: 0 };
        assert_eq!(
            client.call_tunnel(&tunnel(method::BO_MAP, pod_bytes(&map)), size_of::<AbiBoMapReply>() as u64, &mut out),
            0
        );

        let bound = mock.st.lock().unwrap().bound_ranges.clone();
        assert_eq!(bound.len(), 2);
        assert_eq!(bound[0].1, iova - 0x40_0000_0000);
        assert_eq!(bound[0].2, 64 * 1024 * 1024);
        assert_eq!(bound[1].1, (iova - 0x40_0000_0000) + 64 * 1024 * 1024);
        assert_eq!(bound[1].2, 32 * 1024 * 1024);
        assert!(bound[0].3 && bound[1].3);

        // map_memory returns the caller's existing IOSurface VA directly.
        assert_eq!(client.map_memory(handle as u32), Ok((surf_base, surf_size)));
    }

    #[test]
    fn non_iosurface_bo_import_shadow_fallback_syncs_on_submit_and_wait() {
        let mock = MockKgsl::new(0x4305_1401);
        let client = NativeMetalClient::open(Arc::clone(&mock)).unwrap();
        let mut out = Vec::new();

        // Page-aligned user buffer (not in iosurface_ram, allow_useraddr = false -> shadow fallback)
        let mut backing = vec![0u8; 2 * PAGE_SIZE as usize];
        let base_raw = backing.as_mut_ptr() as usize;
        let aligned = (base_raw + (PAGE_SIZE as usize - 1)) & !(PAGE_SIZE as usize - 1);
        let user_slice = unsafe { core::slice::from_raw_parts_mut(aligned as *mut u8, PAGE_SIZE as usize) };
        user_slice[0..4].copy_from_slice(&[0xDE, 0xAD, 0xBE, 0xEF]);

        let imp = AbiBoImport { address: aligned as u64, bytes: PAGE_SIZE };
        assert_eq!(
            client.call_tunnel(
                &tunnel(method::BO_IMPORT, pod_bytes(&imp)),
                size_of::<AbiBoAllocReply>() as u64,
                &mut out
            ),
            0
        );
        let handle = read_pod::<AbiBoAllocReply>(&out).unwrap().handle;
        let iova = 0x40_0020_0000u64;
        let map = AbiBoMap { handle, iova, permissions: 3, writeback: 1, shareability: 3, reserved: 0 };
        assert_eq!(
            client.call_tunnel(&tunnel(method::BO_MAP, pod_bytes(&map)), size_of::<AbiBoMapReply>() as u64, &mut out),
            0
        );

        let mut sub = AbiSubmit {
            buffer_count: 1,
            reserved: 0,
            queue: 1,
            wait_fence: 0,
            wait_timeout_ns: 0,
            buffers: [AbiSubmitBuffer::default(); ABI_MAX_BUFFERS],
        };
        sub.buffers[0] = AbiSubmitBuffer { handle, iova, bytes: 64 };
        assert_eq!(
            client.call_tunnel(&tunnel(method::SUBMIT, pod_bytes(&sub)), size_of::<AbiSubmitReply>() as u64, &mut out),
            0
        );

        // Verify shadow buffer received the uploaded bytes, then simulate GPU writing back.
        {
            let mut st = mock.st.lock().unwrap();
            let shadow = st.heap_buffers.values_mut().next().unwrap();
            assert_eq!(&shadow[0..4], &[0xDE, 0xAD, 0xBE, 0xEF]);
            shadow[0..4].copy_from_slice(&[0xCA, 0xFE, 0xBA, 0xBE]);
        }

        let wait = AbiWaitFence { fence: 1, timeout_ns: 1_000_000 };
        assert_eq!(client.call_tunnel(&tunnel(method::WAIT_FENCE, pod_bytes(&wait)), 0, &mut out), 0);
        assert_eq!(&user_slice[0..4], &[0xCA, 0xFE, 0xBA, 0xBE]);
    }

    #[test]
    fn sealable_surface_ram_uses_private_fd_above_spawn_cloexec_sweep() {
        let (fd, size) = create_sealable_surface_ram().expect("memfd_create should succeed on Linux host");
        assert_eq!(size, SURFACE_RAM_BYTES);
        assert!(
            fd >= PRIVATE_FD_MIN,
            "surface_ram fd {fd} must sit at >= {PRIVATE_FD_MIN} above 0..1024 CLOEXEC sweep"
        );
        // SAFETY: `fd` is a valid descriptor created by `create_sealable_surface_ram()`.
        let flags = unsafe { libc::fcntl(fd, libc::F_GETFD) };
        assert!(flags >= 0 && (flags & libc::FD_CLOEXEC) != 0);
        // SAFETY: clean up our test memfd.
        unsafe { libc::close(fd) };
    }
}
