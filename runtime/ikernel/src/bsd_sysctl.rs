// SPDX-License-Identifier: GPL-3.0-or-later

//! kernel/bsd_sysctl.cpp (G1): sysctl, sysctlbyname, and copyin/copyout (namespace idroid::trap).
//!
//! sysctl: the values an iPhone 14 (iPhone14,7, D27AP, A15) on iOS 27.2.1 (24B156) reports,
//! with host counts for CPUs and memory, and the device and system of the root (identity.h).

use core::ffi::{c_int, c_void, CStr};
use core::sync::atomic::{AtomicBool, AtomicI32, AtomicI64, Ordering};

use crate::bsd_if::net_mib;
use crate::bsd_net::{dns4, resolve4};
use crate::commpage;
use crate::darwin as d;
use crate::global::Global;
use crate::identity;
use crate::loader;
use crate::memobj;
use crate::proc;
use crate::trap::{Ctx, Sys};
use crate::vm;

/// enum class T plus struct Value: what a getter returns.
#[derive(Clone, Copy)]
enum Value {
    Missing,
    Str(&'static CStr),
    I32(i64),
    I64(i64),
    Timeval(timeval32x),
    ClockInfo([i32; 5]),
}

type Getter = fn() -> Value;

struct Entry {
    name: &'static str,
    oid: [c_int; 4], // CTL_* numbers for the classic MIBs; {0} -> synthetic OID from the index
    get: Getter,
}

pub(crate) fn ncpu() -> c_int {
    static CPUS: AtomicI32 = AtomicI32::new(0);
    let cached = CPUS.load(Ordering::Relaxed);
    if cached > 0 {
        return cached;
    }
    // Not sysconf(_SC_NPROCESSORS_CONF): bionic reads it with fopen, under stdio's process-wide lock, and a process
    // forked while another thread held that lock waits on it forever. On the Tab S9 (2026-12-23) datamigrator's
    // xpcproxy hung so in posix_spawn's commpage install, and backboardd, bluetoothd and SpringBoard with it.
    let count = possible_cpus();
    if count > 0 {
        CPUS.store(count, Ordering::Relaxed);
    }
    count.max(1)
}
/// The count of /sys/devices/system/cpu/possible ("0-7", or a list "0-3,6"), read with open and read alone; 0 when
/// it cannot be read.
fn possible_cpus() -> c_int {
    let mut buf = [0u8; 128];
    // SAFETY: a NUL-terminated path; the fd is closed below.
    let fd = unsafe { libc::open(c"/sys/devices/system/cpu/possible".as_ptr(), libc::O_RDONLY | libc::O_CLOEXEC) };
    if fd < 0 {
        return 0;
    }
    // SAFETY: buf is writable for its length.
    let n = unsafe { libc::read(fd, buf.as_mut_ptr().cast(), buf.len()) };
    // SAFETY: fd is ours.
    unsafe { libc::close(fd) };
    if n <= 0 {
        return 0;
    }
    count_cpu_list(&buf[..n as usize])
}

/// Counts the CPUs of a kernel CPU list such as "0-7\n" or "0-3,6"; 0 for anything else.
fn count_cpu_list(list: &[u8]) -> c_int {
    let Ok(text) = core::str::from_utf8(list) else { return 0 };
    let mut count = 0;
    for part in text.trim().split(',') {
        let (lo, hi) = part.split_once('-').unwrap_or((part, part));
        match (lo.parse::<c_int>(), hi.parse::<c_int>()) {
            (Ok(lo), Ok(hi)) if hi >= lo => count += hi - lo + 1,
            _ => return 0,
        }
    }
    count
}

pub(crate) fn memsize() -> i64 {
    static RAM_BYTES: AtomicI64 = AtomicI64::new(0);
    let cached = RAM_BYTES.load(Ordering::Relaxed);
    if cached > 0 {
        return cached;
    }
    // SAFETY: sysinfo fills a valid stack allocation.
    let total = unsafe {
        let mut si: libc::sysinfo = core::mem::zeroed();
        libc::sysinfo(&mut si);
        si.totalram as i64 * si.mem_unit as i64
    };
    RAM_BYTES.store(total, Ordering::Relaxed);
    total
}

/// XNU's hw.memsize_physical: the installed DRAM (max_mem_actual), not the part the kernel can use.
/// Linux's total leaves out the firmware's carve-outs (the Tab S9's 8 GiB reads 7.04 GiB), and DRAM
/// comes in whole GiB, so the total rounds up to the next GiB. MobileGestalt's DeviceMemorySize reads
/// only this sysctl; an iPad below 8 GiB there gets MetalPerfLevelCapability 0, so no
/// iphone-performance-gaming-tier and the App Store refuses M-series games (Tab S9, 2027-01-01).
pub(crate) fn memsize_physical() -> i64 {
    installed_dram(memsize())
}

fn installed_dram(total: i64) -> i64 {
    const GIB: u64 = 1 << 30;
    if total <= 0 {
        return 0;
    }
    (total as u64).div_ceil(GIB).saturating_mul(GIB).min(i64::MAX as u64) as i64
}

fn str(s: &'static CStr) -> Value {
    Value::Str(s)
}
fn i32(v: i64) -> Value {
    Value::I32(v)
}
fn i64(v: i64) -> Value {
    Value::I64(v)
}

#[repr(C)]
#[derive(Clone, Copy)]
struct timeval32x {
    sec: i64,
    usec: i32,
    pad: i32,
}
static g_vmm_logged: AtomicBool = AtomicBool::new(false);
static kZeroTimeval: timeval32x = timeval32x { sec: 0, usec: 0, pad: 0 };

fn id() -> &'static identity::Identity {
    identity::get()
}

/// Per-process `kern.hv_vmm_present` policy for `ikernel` mode.
///
/// Native iKernel has no hosted owner-hide-vmm list. Only bluetoothd with a live bridge reads 1
/// (iOS 27 needs APPLE_VIRTUAL for Bluetooth). The other callers, including airplayd, read 0.
pub(crate) fn hv_vmm_present_for(exe: &CStr, bt_available: bool) -> i32 {
    i32::from(crate::bt::is_bluetoothd(exe) && bt_available)
}

fn should_log_vmm_query(exe: &CStr) -> bool {
    let base = exe.to_bytes().rsplit(|&c| c == b'/').next().unwrap_or(b"");
    matches!(
        base,
        b"bluetoothd"
            | b"airplayd"
            | b"AirPlayXPCHelper"
            | b"mediaremoted"
            | b"cameracaptured"
            | b"wifip2pd"
            | b"fairplayd.H2"
            | b"MobileGestaltHelper"
    )
}

fn trim_trailing_nul(mut s: &[u8]) -> &[u8] {
    while let Some(&0) = s.last() {
        s = &s[..s.len() - 1];
    }
    s
}

macro_rules! e {
    ($name:literal, [$($o:expr),*], $get:expr) => {
        Entry { name: $name, oid: oid(&[$($o),*]), get: $get }
    };
}

const fn oid(v: &[c_int]) -> [c_int; 4] {
    let mut o = [0; 4];
    let mut i = 0;
    while i < v.len() {
        o[i] = v[i];
        i += 1;
    }
    o
}

fn has_cap(vector: libc::c_ulong, bit: u64) -> i64 {
    // Test hosts have different auxiliary vector bit assignments.
    i64::from(cfg!(target_arch = "aarch64") && unsafe { libc::getauxval(vector) } as u64 & bit != 0)
}

// Expose the policy actually selected for launchd. A marker left on disk
// after an explicit opt-out must not reactivate the guest installer.
static BOOT_JAILBREAK: AtomicBool = AtomicBool::new(false);

pub(crate) fn set_boot_jailbreak(enabled: bool) {
    BOOT_JAILBREAK.store(enabled, Ordering::Release);
}

static kEntries: &[Entry] = &[
    e!("kern.ostype", [1, 1], || str(c"Darwin")),
    e!("kern.osrelease", [1, 2], || str(c"27.2.0")),
    e!("kern.osrevision", [1, 3], || i32(199506)),
    e!("kern.version", [1, 4], || {
        str(if loader::is_macos() {
            c"Darwin Kernel Version 27.2.0: Tue Oct 13 21:26:30 PDT 2026; root:xnu-13432.42.3~28/RELEASE_ARM64_T8103"
        } else {
            id().kern_version()
        })
    }),
    e!("kern.maxvnodes", [1, 5], || i32(150000)),
    e!("kern.maxproc", [1, 6], || i32(2000)),
    e!("kern.maxfiles", [1, 7], || i32(150000)),
    e!("kern.argmax", [1, 8], || i32(1048576)),
    e!("kern.securelevel", [1, 9], || i32(0)),
    e!("kern.hostname", [1, 10], || str(if loader::is_macos() { c"Mac" } else { id().hostname() })),
    e!("kern.hostid", [1, 11], || i32(0)),
    // hz, tick (us), tickadj, stathz and profhz are Darwin constants.
    e!("kern.clockrate", [1, 12], || Value::ClockInfo([100, 10000, 0, 100, 100])),
    e!("kern.boottime", [1, 21], || {
        let us = crate::commpage::boot_wall_us();
        Value::Timeval(timeval32x { sec: (us / 1_000_000) as i64, usec: (us % 1_000_000) as i32, pad: 0 })
    }),
    e!("kern.waketime", [0], || Value::Timeval(kZeroTimeval)),
    e!("kern.ipc.maxsockbuf", [0], || i32(i64::from(crate::bsd_net::SB_MAX))),
    e!("kern.maxfilesperproc", [1, 29], || i32(10240)),
    e!("kern.maxprocperuid", [1, 30], || i32(1000)),
    e!("kern.usrstack64", [1, 59], || i64(0x170000000)),
    e!("kern.osversion", [1, 65], || str(if loader::is_macos() { c"26B131" } else { id().os_build() })),
    e!("kern.osproductversion", [0], || str(id().os_version())),
    e!("kern.osproductversioncompat", [0], || str(id().os_version())),
    e!("kern.osreleasetype", [0], || str(c"User")),
    e!("kern.secure_kernel", [0], || i32(1)),
    e!("kern.hv_vmm_present", [0], || {
        // iOS 27 bluetoothd crashes with SIGSEGV at 0x350 outside VM mode; put only bluetoothd on APPLE_VIRTUAL.
        // Every other daemon (airplayd, mediaremoted, cameracaptured, fairplayd.H2, AppStore, Weather, ...) reads 0.
        let exe = crate::global::cbuf(unsafe { &*crate::g_exe_path.get() });
        let v = hv_vmm_present_for(exe, crate::bt::is_available());
        if should_log_vmm_query(exe) && !g_vmm_logged.swap(true, Ordering::Relaxed) {
            logf!("ikernel: sysctl: kern.hv_vmm_present -> %d (%s)", v, exe.as_ptr());
        }
        i32(i64::from(v))
    }),
    e!("kern.hv_support", [0], || i32(i64::from(loader::is_macos()))),
    e!("kern.safeboot", [0], || i32(0)),
    e!("kern.singleuser", [0], || i32(0)),
    e!("kern.willshutdown", [0], || i32(0)),
    e!("kern.development", [0], || i32(0)),
    e!("kern.num_tasks", [0], || i32(4096)),
    e!("kern.num_threads", [0], || i32(20480)),
    e!("kern.wq_max_threads", [0], || i32(512)),
    e!("kern.uuid", [0], || str(c"2E2AB47B-9C29-3D5B-9F11-2F6E6C2C1A27")),
    e!("kern.bootsessionuuid", [0], || str(crate::commpage::boot_session_uuid())),
    e!("kern.bootuuid", [0], || crate::iokit::boot_volume_uuid().map_or(Value::Missing, str)),
    e!("kern.osvariant_status", [0], || i64(0)),
    e!("kern.dyld_system_flags", [0], || i64(0)),
    e!("kern.monotonicclock", [0], || i32(1)),
    // The RTC's clock, as CoreTime reads it: microseconds, and its resolution.
    e!("kern.monotonicclock_usecs", [0], || {
        let mut ts = libc::timespec { tv_sec: 0, tv_nsec: 0 };
        // SAFETY: fills ts.
        unsafe { libc::clock_gettime(libc::CLOCK_REALTIME, &mut ts) };
        i64(ts.tv_sec as i64 * 1000000 + ts.tv_nsec as i64 / 1000)
    }),
    e!("kern.monotonicclock_rate_usecs", [0], || i32(1)),
    e!("kern.tcsm_available", [0], || i32(0)),
    e!("kern.exclaves_status", [0], || i32(0xFF)), // EXCLAVES_STATUS_NOT_SUPPORTED
    e!("kern.exclaves_relaxed_requirements", [0], || i32(1)),
    e!("kern.initproc_spawned", [0], || i32(1)),
    e!("kern.minimalboot", [0], || i32(0)),
    e!("kern.bootargs", [0], || {
        // The shared NativeMetal bundle's BacklightMode.inc forces legacy brightness
        // transactions for hosted XNU. On iKernel that skips handleCAWindowServerDisplay:
        // and CoreBrightness asserts on context.display (#597, #598). Use the bundle's
        // existing opt-out so BLControl makes the same display choice as with Reims.
        if crate::gpu::is_nativemetal() && !loader::is_macos() {
            // SAFETY: the guest executable path is fixed before its threads start.
            let exe = crate::global::cbuf(unsafe { &*crate::g_exe_path.get() });
            if matches!(exe.to_bytes(), b"/usr/libexec/backboardd" | b"backboardd") {
                return str(c"oneios-bl-sync=1");
            }
        }
        str(c"")
    }),
    e!("kern.osbuildconfig", [0], || str(c"user")),
    e!("kern.dyld_flags", [0], || i64(0)),
    e!("hw.osenvironment", [0], || str(c"")),
    e!("hw.target", [0], || str(if loader::is_macos() { c"J313AP" } else { id().board() })),
    e!("hw.jetsam_properties_product_type", [0], || {
        str(if loader::is_macos() { c"J313" } else { id().target_type() })
    }),
    e!("hw.ephemeral_storage", [0], || i32(0)),
    e!("hw.features.allows_security_research", [0], || i32(0)),
    // V2 compresses a display framebuffer in place when this is 2 (native_adreno::panel_ubwc).
    e!("hw.unixnu_dpu_ubwc_scanout", [0], || i32(if crate::native_adreno::panel_ubwc() { 2 } else { 0 })),
    e!("security.mac.lockdown_mode_state", [0], || i32(0)),
    e!("security.mac.lockdown_mode_state_public", [0], || i32(0)),
    e!("kern.prng.user_reseed_count", [0], || i64(0)),
    e!("vm.ecc.enabled", [0], || i32(0)),
    e!("kern.bootobjectspath", [0], || str(c"")),
    e!("kern.memorystatus_level", [0], || i32(proc::memorystatus_level() as i64)),
    e!("hw.machine", [6, 1], || str(if loader::is_macos() { c"arm64" } else { identity::displayed_model() })),
    e!("hw.model", [6, 2], || str(if loader::is_macos() { c"MacBookAir10,1" } else { id().board() })),
    e!("hw.ncpu", [6, 3], || i32(ncpu() as i64)),
    e!("hw.byteorder", [6, 4], || i32(1234)),
    e!("hw.physmem", [6, 5], || i32(memsize().min(0x7fffffff))),
    e!("hw.usermem", [6, 6], || i32(memsize().min(0x7fffffff))),
    e!("hw.pagesize", [6, 7], || i64(16384)),
    e!("hw.memsize", [6, 24], || i64(memsize())),
    e!("hw.memsize_physical", [0], || i64(memsize_physical())),
    e!("hw.availcpu", [6, 25], || i32(ncpu() as i64)),
    e!("hw.activecpu", [0], || i32(ncpu() as i64)),
    e!("hw.physicalcpu", [0], || i32(ncpu() as i64)),
    e!("hw.physicalcpu_max", [0], || i32(ncpu() as i64)),
    e!("hw.logicalcpu", [0], || i32(ncpu() as i64)),
    e!("hw.logicalcpu_max", [0], || i32(ncpu() as i64)),
    e!("hw.cputype", [0], || i32(0x0100000C)),
    e!("hw.cpusubtype", [0], || i32(2)),
    e!("hw.cpu64bit_capable", [0], || i32(1)),
    e!("hw.cpufamily", [0], || i32((if loader::is_macos() { 0x1b588bb3u32 } else { 0xda33d83du32 }) as i32 as i64)),
    e!("hw.cpusubfamily", [0], || i32(2)),
    e!("hw.cachelinesize", [0], || i64(128)),
    e!("hw.l1icachesize", [0], || i64(131072)),
    e!("hw.l1dcachesize", [0], || i64(65536)),
    e!("hw.l2cachesize", [0], || i64(4194304)),
    e!("hw.tbfrequency", [0], || i64(commpage::kFrequency as i64)),
    e!("hw.pagesize32", [0], || i64(16384)),
    e!("hw.targettype", [0], || str(if loader::is_macos() { c"J313" } else { id().target_type() })),
    e!("hw.platform", [0], || str(if loader::is_macos() { c"J313" } else { id().target_type() })),
    e!("hw.product", [0], || str(if loader::is_macos() { c"MacBookAir10,1" } else { identity::displayed_model() })),
    e!("hw.nperflevels", [0], || i32(1)),
    e!("hw.perflevel0.physicalcpu", [0], || i32(ncpu() as i64)),
    e!("hw.perflevel0.logicalcpu", [0], || i32(ncpu() as i64)),
    e!("hw.perflevel0.physicalcpu_max", [0], || i32(ncpu() as i64)),
    e!("hw.perflevel0.logicalcpu_max", [0], || i32(ncpu() as i64)),
    e!("hw.optional.AdvSIMD", [0], || i32(1)),
    e!("hw.optional.AdvSIMD_HPFPCvt", [0], || i32(has_cap(libc::AT_HWCAP, crate::sys::HWCAP_ASIMDHP))),
    e!("hw.optional.armv8_1_atomics", [0], || i32(has_cap(libc::AT_HWCAP, crate::sys::HWCAP_ATOMICS))),
    e!("hw.optional.armv8_2_fhm", [0], || i32(has_cap(libc::AT_HWCAP, crate::sys::HWCAP_ASIMDFHM))),
    e!("hw.optional.armv8_2_sha3", [0], || i32(has_cap(libc::AT_HWCAP, crate::sys::HWCAP_SHA3))),
    e!("hw.optional.armv8_2_sha512", [0], || i32(has_cap(libc::AT_HWCAP, crate::sys::HWCAP_SHA512))),
    e!("hw.optional.armv8_3_compnum", [0], || i32(has_cap(libc::AT_HWCAP, crate::sys::HWCAP_FCMA))),
    e!("hw.optional.arm.FEAT_FP", [0], || i32(1)),
    e!("hw.optional.arm.FEAT_AdvSIMD", [0], || i32(1)),
    e!("hw.optional.arm.FEAT_AES", [0], || i32(has_cap(libc::AT_HWCAP, crate::sys::HWCAP_AES))),
    e!("hw.optional.arm.FEAT_PMULL", [0], || i32(has_cap(libc::AT_HWCAP, crate::sys::HWCAP_PMULL))),
    e!("hw.optional.arm.FEAT_SHA1", [0], || i32(has_cap(libc::AT_HWCAP, crate::sys::HWCAP_SHA1))),
    e!("hw.optional.arm.FEAT_SHA256", [0], || i32(has_cap(libc::AT_HWCAP, crate::sys::HWCAP_SHA2))),
    e!("hw.optional.arm.FEAT_CRC32", [0], || i32(has_cap(libc::AT_HWCAP, crate::sys::HWCAP_CRC32))),
    e!("hw.optional.arm.FEAT_RDM", [0], || i32(has_cap(libc::AT_HWCAP, crate::sys::HWCAP_ASIMDRDM))),
    e!("hw.optional.arm.FEAT_LSE2", [0], || i32(has_cap(libc::AT_HWCAP, crate::sys::HWCAP_USCAT))),
    e!("hw.optional.arm.FEAT_FP16", [0], || i32(has_cap(libc::AT_HWCAP, crate::sys::HWCAP_FPHP))),
    e!("hw.optional.arm.FEAT_FHM", [0], || i32(has_cap(libc::AT_HWCAP, crate::sys::HWCAP_ASIMDFHM))),
    e!("hw.optional.arm.FEAT_DotProd", [0], || i32(has_cap(libc::AT_HWCAP, crate::sys::HWCAP_ASIMDDP))),
    e!("hw.optional.arm.FEAT_FCMA", [0], || i32(has_cap(libc::AT_HWCAP, crate::sys::HWCAP_FCMA))),
    e!("hw.optional.arm.FEAT_JSCVT", [0], || i32(has_cap(libc::AT_HWCAP, crate::sys::HWCAP_JSCVT))),
    e!("hw.optional.arm.FEAT_LRCPC", [0], || i32(has_cap(libc::AT_HWCAP, crate::sys::HWCAP_LRCPC))),
    e!("hw.optional.arm.FEAT_LRCPC2", [0], || i32(has_cap(libc::AT_HWCAP, crate::sys::HWCAP_ILRCPC))),
    e!("hw.optional.arm.FEAT_SHA3", [0], || i32(has_cap(libc::AT_HWCAP, crate::sys::HWCAP_SHA3))),
    e!("hw.optional.arm.FEAT_SHA512", [0], || i32(has_cap(libc::AT_HWCAP, crate::sys::HWCAP_SHA512))),
    e!("hw.optional.arm.FEAT_FlagM", [0], || i32(has_cap(libc::AT_HWCAP, crate::sys::HWCAP_FLAGM))),
    e!("hw.optional.arm.FEAT_FlagM2", [0], || i32(has_cap(libc::AT_HWCAP2, crate::sys::HWCAP2_FLAGM2))),
    e!("hw.optional.arm.FEAT_FRINTTS", [0], || i32(has_cap(libc::AT_HWCAP2, crate::sys::HWCAP2_FRINT))),
    e!("hw.optional.arm.FEAT_I8MM", [0], || i32(has_cap(libc::AT_HWCAP2, crate::sys::HWCAP2_I8MM))),
    e!("hw.optional.arm.FEAT_BF16", [0], || i32(has_cap(libc::AT_HWCAP2, crate::sys::HWCAP2_BF16))),
    e!("hw.optional.arm.FEAT_DIT", [0], || i32(has_cap(libc::AT_HWCAP, crate::sys::HWCAP_DIT))),
    e!("hw.optional.arm.FEAT_DPB", [0], || i32(has_cap(libc::AT_HWCAP, crate::sys::HWCAP_DCPOP))),
    e!("hw.optional.arm.FEAT_DPB2", [0], || i32(has_cap(libc::AT_HWCAP2, crate::sys::HWCAP2_DCPODP))),
    e!("hw.optional.arm.FEAT_SB", [0], || i32(has_cap(libc::AT_HWCAP, crate::sys::HWCAP_SB))),
    e!("hw.optional.arm.FEAT_BTI", [0], || i32(has_cap(libc::AT_HWCAP2, crate::sys::HWCAP2_BTI))),
    e!("hw.optional.arm64", [0], || i32(1)),
    e!("hw.optional.neon", [0], || i32(1)),
    e!("hw.optional.floatingpoint", [0], || i32(1)),
    e!("hw.optional.armv8_crc32", [0], || i32(1)),
    e!("hw.optional.arm.FEAT_LSE", [0], || i32(1)),
    e!("hw.optional.arm.FEAT_SME", [0], || i32(0)),
    e!("hw.optional.arm.FEAT_SME2", [0], || i32(0)),
    e!("hw.optional.arm.FEAT_PAuth", [0], || i32(1)),
    e!("hw.optional.amx_version", [0], || i32(0)),
    e!("vm.memory_pressure", [0], || i32(0)),
    e!("vm.page_free_count", [0], || i32(100000)),
    e!("vm.vm_page_free_target", [0], || i32(4000)),
    e!("vm.shared_region_pager_reclaimed", [0], || i32(0)),
    e!("vm.malloc_ranges", [0], || str(c"0x400000000:0x500000000 0x780000000:0xfc0000000")),
    e!("machdep.wake_abstime", [0], || i64(0)),
    e!("machdep.wake_conttime", [0], || i64(0)),
    e!("machdep.cpu.brand_string", [0], || { str(if loader::is_macos() { c"Apple M1" } else { c"Apple A15 Bionic" }) }),
    e!("machdep.cpu.core_count", [0], || i32(ncpu() as i64)),
    e!("machdep.cpu.thread_count", [0], || i32(ncpu() as i64)),
    e!("security.mac.amfi.developer_mode_status", [0], || i32(1)),
    e!("kern.oneios_jailbreak", [0], || i32(i64::from(BOOT_JAILBREAK.load(Ordering::Acquire)))),
    e!("security.mac.sandbox.sentinel", [0], || str(c".sb-00000000")),
];
const kCount: c_int = kEntries.len() as c_int;
const kSyntheticBase: c_int = 0x1000; // OIDs {kSyntheticBase + index}

fn by_name(n: &[u8]) -> Option<usize> {
    kEntries.iter().position(|e| e.name.as_bytes() == n)
}

const OID_NONE: u16 = u16::MAX;
const OID_TABLE: [[u16; 128]; 10] = {
    let mut tbl = [[OID_NONE; 128]; 10];
    let mut i = 0;
    while i < kEntries.len() {
        let o0 = kEntries[i].oid[0];
        let o1 = kEntries[i].oid[1];
        if o0 > 0 && o0 < 10 && o1 >= 0 && o1 < 128 && tbl[o0 as usize][o1 as usize] == OID_NONE {
            tbl[o0 as usize][o1 as usize] = i as u16;
        }
        i += 1;
    }
    tbl
};

fn by_oid(oid: &[c_int]) -> Option<usize> {
    let n = oid.len();
    if n == 1 && oid[0] >= kSyntheticBase && oid[0] < kSyntheticBase + kCount {
        return Some((oid[0] - kSyntheticBase) as usize);
    }
    if n != 2 {
        return None;
    }
    if oid[0] > 0 && oid[0] < 10 && oid[1] >= 0 && oid[1] < 128 {
        let idx = OID_TABLE[oid[0] as usize][oid[1] as usize];
        return (idx != OID_NONE).then_some(idx as usize);
    }
    kEntries.iter().position(|e| e.oid[0] == oid[0] && e.oid[1] == oid[1])
}

fn table_request(e: &Entry, a: &[u64]) -> Sys {
    if a[4] != 0 {
        // XNU hvg_sysctl.c registers this integer without CTLFLAG_WR. Boot policy is read-only.
        return if matches!(e.name, "kern.hv_vmm_present" | "kern.oneios_jailbreak") {
            Sys::fail(d::EPERM_)
        } else {
            Sys::ok(0)
        };
    }
    let (oldp, oldlenp) = (a[2], a[3]);
    let v = (e.get)();
    let iv = match v {
        Value::I32(i) | Value::I64(i) => i,
        _ => 0,
    };
    let i32v = iv as i32;
    let i32b = i32v.to_ne_bytes();
    let i64b = iv.to_ne_bytes();
    let is_str = matches!(v, Value::Str(_));
    let mut src: *const u8;
    let mut len: usize;
    match v {
        Value::Missing => return Sys::fail(d::ENOENT_),
        Value::Str(s) => {
            src = s.as_ptr().cast();
            len = s.to_bytes().len() + 1;
        }
        Value::I32(_) => {
            src = i32b.as_ptr();
            len = 4;
        }
        Value::I64(_) => {
            src = i64b.as_ptr();
            len = 8;
        }
        Value::ClockInfo(ref rates) => {
            src = rates.as_ptr().cast();
            len = core::mem::size_of_val(rates);
        }
        Value::Timeval(ref tv) => {
            src = (tv as *const timeval32x).cast();
            len = core::mem::size_of::<timeval32x>();
        }
    }
    if oldlenp == 0 {
        return Sys::ok(0);
    }
    let mut cap = 0u64;
    if oldp != 0 && !copy_in(core::ptr::from_mut(&mut cap).cast(), oldlenp, 8) {
        return Sys::fail(d::EFAULT_);
    }
    // Darwin permits a 64-bit number to be read as an int if the value fits.
    if matches!(v, Value::I64(_)) && cap == 4 && iv == i32v as i64 {
        src = i32b.as_ptr();
        len = 4;
    }
    if oldp != 0 {
        if cap < len as u64 && !is_str {
            return Sys::fail(d::ENOMEM_);
        }
        let n = len.min(cap as usize);
        if n != 0 && !copy_out(oldp, src.cast(), n) {
            return Sys::fail(d::EFAULT_);
        }
        if n < len {
            return Sys::fail(if copy_out_val(oldlenp, &(n as u64)) { d::ENOMEM_ } else { d::EFAULT_ });
        }
    }
    if !copy_out_val(oldlenp, &(len as u64)) {
        return Sys::fail(d::EFAULT_);
    }
    Sys::ok(0)
}

/// Values the guest sets for names this table does not know (hw.mempath, ...): kept so
/// that a later read returns them.
#[repr(C)]
#[derive(Clone, Copy)]
struct Dyn {
    name: [u8; 96],
    val: [u8; 256],
    len: u32,
    set: bool,
}
const kDynBase: c_int = 0x2000; // OIDs {kDynBase + index} for these
const kIfCountName: &[u8] = b"net.link.generic.system.ifcount";
const kIfCountOid: [c_int; 5] = [4, 18, 0, 1, 1]; // Darwin net/if_mib.h
const kResolve4Oid: c_int = 0x1fff; // net.idroid.resolve4 (bypassing g_dyn)
const kResolve4Name: &[u8] = b"net.idroid.resolve4";
const kDns4Oid: c_int = 0x1ffa; // net.idroid.dns4 (bypassing g_dyn)
const kDns4Name: &[u8] = b"net.idroid.dns4";
static g_dyn: Global<[Dyn; 64]> = Global::new([Dyn { name: [0; 96], val: [0; 256], len: 0, set: false }; 64]);
static g_ndyn: Global<c_int> = Global::new(0);

/// The table, as the C++ reaches its plain globals (no lock in the C++ either).
fn dyns() -> &'static mut [Dyn; 64] {
    // SAFETY: as the C++ global.
    unsafe { &mut *g_dyn.get() }
}
fn ndyn() -> &'static mut c_int {
    // SAFETY: as the C++ global.
    unsafe { &mut *g_ndyn.get() }
}

fn dyn_find(n: &[u8]) -> Option<usize> {
    let g = dyns();
    (0..*ndyn() as usize).find(|&i| crate::global::cbuf(&g[i].name).to_bytes() == n)
}

fn dyn_read(dv: &Dyn, oldp: u64, oldlenp: u64) -> Sys {
    if oldlenp == 0 {
        return Sys::ok(0);
    }
    read_blob(dv.val.as_ptr().cast(), dv.len as u64, oldp, oldlenp)
}

fn dyn_input(a: &[u64]) -> Result<([u8; 256], u32), Sys> {
    let mut buf = [0u8; 256];
    let n = buf.len().min(a[5] as usize);
    if n != 0 && !copy_in(buf.as_mut_ptr().cast(), a[4], n) {
        return Err(Sys::fail(d::EFAULT_));
    }
    Ok((buf, n as u32))
}

fn copy_name(buf: &mut [u8; 256], addr: u64, len: u64, too_long: c_int) -> Result<&[u8], Sys> {
    if len > buf.len() as u64 {
        return Err(Sys::fail(too_long));
    }
    if len != 0 && !copy_in(buf.as_mut_ptr().cast(), addr, len as usize) {
        return Err(Sys::fail(d::EFAULT_));
    }
    Ok(trim_trailing_nul(&buf[..len as usize]))
}

/// Adds a dynamic entry named n (n.len() < sizeof name), or None if the table is full.
fn dyn_add(n: &[u8]) -> Option<usize> {
    let cnt = ndyn();
    if *cnt >= 64 {
        return None;
    }
    let i = *cnt as usize;
    *cnt += 1;
    let dv = &mut dyns()[i];
    dv.name[..n.len()].copy_from_slice(n);
    dv.name[n.len()] = 0;
    Some(i)
}

/// The guest's memory as XNU's copyin/copyout reach it: an address not mapped (writable, for
/// a write) is EFAULT for the caller, not a fault in ikernel. A copy-on-write snapshot is
/// write-protected until written (memobj::prepare_write).
/// Only the guest's range counts: ikernel's own memory is mapped in the same process.
pub fn copy_in(dst: *mut c_void, src: u64, n: usize) -> bool {
    if !vm::range_in_guest(src, n as u64) {
        return false;
    }
    #[cfg(all(target_arch = "aarch64", target_os = "android"))]
    if !crate::signals::current_thread().is_null() {
        // SAFETY: dst is the caller's output. The guest access is within
        // the recoverable range in entry.S on a registered signal stack.
        return unsafe { crate::signals::idroid_guest_write(dst.cast(), src as *const u8, n) == 0 };
    }
    let local = libc::iovec { iov_base: dst, iov_len: n };
    let remote = libc::iovec { iov_base: src as usize as *mut c_void, iov_len: n };
    // SAFETY: process_vm_readv on this process: a fault is an error return, not a signal.
    unsafe { libc::process_vm_readv(libc::getpid(), &local, 1, &remote, 1, 0) == n as isize }
}

pub fn copy_out(dst: u64, src: *const c_void, n: usize) -> bool {
    if !vm::range_in_guest(dst, n as u64) {
        return false;
    }
    #[cfg(all(target_arch = "aarch64", target_os = "android"))]
    if !crate::signals::current_thread().is_null() {
        // SAFETY: as for copy_in. The fault handler first prepares lazy or
        // copy-on-write memory, then recovers an unsupported access.
        return unsafe { crate::signals::idroid_guest_write(dst as *mut u8, src.cast(), n) == 0 };
    }
    let local = libc::iovec { iov_base: src as *mut c_void, iov_len: n };
    let remote = libc::iovec { iov_base: dst as usize as *mut c_void, iov_len: n };
    // SAFETY: as copy_in.
    let write = || unsafe { libc::process_vm_writev(libc::getpid(), &local, 1, &remote, 1, 0) == n as isize };
    write() || (memobj::prepare_write(dst, n as u64) && write())
}

fn copy_out_val<T>(dst: u64, v: &T) -> bool {
    copy_out(dst, v as *const T as *const c_void, core::mem::size_of::<T>())
}

/// Fixed-size sysctl replies, including size-only queries and short output buffers.
pub(crate) fn read_blob(data: *const c_void, len: u64, oldp: u64, oldlenp: u64) -> Sys {
    if oldlenp == 0 {
        return if oldp != 0 { Sys::fail(d::EFAULT_) } else { Sys::ok(0) };
    }
    let mut cap: u64 = 0;
    if oldp != 0 && !copy_in(core::ptr::from_mut(&mut cap).cast(), oldlenp, size_of::<u64>()) {
        return Sys::fail(d::EFAULT_);
    }
    if !copy_out_val(oldlenp, &len) {
        return Sys::fail(d::EFAULT_);
    }
    if oldp != 0 && cap < len {
        return Sys::fail(d::ENOMEM_);
    }
    if oldp != 0 && len != 0 && !copy_out(oldp, data, len as usize) {
        return Sys::fail(d::EFAULT_);
    }
    Sys::ok(0)
}

/// KERN_PROC_PID: struct kinfo_proc (LP64, 648 bytes on arm64).
/// Layout: XNU bsd/sys/sysctl.h (kinfo_proc, eproc) and bsd/sys/proc.h (extern_proc),
/// as used by the Darwin 27.2 (xnu-13432.42.3) guest. Fill the fields programs read:
/// the pid, the name (powerlogd runs only if its parent's is launchd's), the parent, the ids.
/// A pid not in the table reads as no process: length 0.
fn kern_proc_pid(pid: i32, oldp: u64, oldlenp: u64) -> Sys {
    if oldlenp == 0 {
        return if oldp != 0 { Sys::fail(d::EFAULT_) } else { Sys::ok(0) };
    }
    const kSize: usize = kKinfoProcSize;
    let mut info = proc::Info::default();
    let mut len: u64 = if proc::info_of_pid(pid, &mut info) { kSize as u64 } else { 0 };
    if oldp != 0 && len != 0 {
        let mut cap: u64 = 0;
        if !copy_in(&mut cap as *mut u64 as *mut c_void, oldlenp, 8) {
            return Sys::fail(d::EFAULT_);
        }
        if cap < kSize as u64 {
            len = 0;
            if !copy_out_val(oldlenp, &len) {
                return Sys::fail(d::EFAULT_);
            }
            return Sys::fail(d::ENOMEM_);
        }
        if !copy_out(oldp, kinfo_proc(&info).as_ptr().cast(), kSize) {
            return Sys::fail(d::EFAULT_);
        }
    }
    if !copy_out_val(oldlenp, &len) {
        return Sys::fail(d::EFAULT_);
    }
    Sys::ok(0)
}

const kKinfoProcSize: usize = 648;

fn kinfo_proc(info: &proc::Info) -> [u8; kKinfoProcSize] {
    let mut b = [0u8; kKinfoProcSize];
    b[..8].copy_from_slice(&(info.started_us / 1_000_000).to_ne_bytes());
    b[8..12].copy_from_slice(&((info.started_us % 1_000_000) as u32).to_ne_bytes());
    let mut put = |off: usize, v: u32| b[off..off + 4].copy_from_slice(&v.to_ne_bytes());
    put(32, 0x4); // p_flag: P_LP64
    put(40, info.pid as u32);
    let cr = info.cred;
    put(392, cr.ruid); // e_pcred
    put(396, cr.svuid);
    put(400, cr.rgid);
    put(404, cr.svgid);
    put(420, cr.euid); // e_ucred.cr_uid
    put(428, cr.egid); // e_ucred.cr_groups[0]
    put(560, info.ppid as u32); // e_ppid
    put(564, info.pgid as u32); // e_pgid
    b[36] = if info.exited { 5 } else { 2 }; // p_stat: SZOMB until its parent reaps it, else SRUN
    b[243..243 + info.comm.len()].copy_from_slice(&info.comm); // p_comm
    let group_count: u16 = 1;
    b[424..426].copy_from_slice(&group_count.to_ne_bytes()); // e_ucred.cr_ngroups
    b
}

/// KERN_PROC_ALL, _PGRP, _UID and _RUID: a kinfo_proc for each process that matches, as XNU's sysctl_prochandle
/// gives them, unreaped ones included. Without a buffer the answer is the list's length with room for five more
/// processes (KERN_PROCSLOP); a buffer too small for all of them is ENOMEM with a length of 0. The session and
/// terminal selections match none here. A process that is not root sees itself alone, as iOS has it.
fn kern_proc_list(op: c_int, arg: u32, oldp: u64, oldlenp: u64) -> Sys {
    if oldlenp == 0 {
        return Sys::fail(d::EFAULT_);
    }
    let (me, root) = (proc::self_pid(), proc::cred_copy().euid == 0);
    let procs = proc::infos(|info| {
        (root || info.pid == me)
            && match op {
                0 => true,
                2 => info.pgid as u32 == arg,
                5 => info.cred.euid == arg,
                6 => info.cred.ruid == arg,
                _ => false,
            }
    });
    let mut len = (procs.len() * kKinfoProcSize) as u64;
    let mut short = false;
    if oldp == 0 {
        len += 5 * kKinfoProcSize as u64;
    } else {
        let mut cap = 0u64;
        if !copy_in((&raw mut cap).cast(), oldlenp, 8) {
            return Sys::fail(d::EFAULT_);
        }
        let room = (cap / kKinfoProcSize as u64) as usize;
        short = room < procs.len();
        for (i, info) in procs.iter().take(room).enumerate() {
            if !copy_out(oldp + (i * kKinfoProcSize) as u64, kinfo_proc(info).as_ptr().cast(), kKinfoProcSize) {
                return Sys::fail(d::EFAULT_);
            }
        }
        if short {
            len = 0;
        }
    }
    if !copy_out_val(oldlenp, &len) {
        return Sys::fail(d::EFAULT_);
    }
    if short {
        Sys::fail(d::ENOMEM_)
    } else {
        Sys::ok(0)
    }
}

/// Darwin KERN_PROCARGS2. The caller may request just a prefix of the
/// argument block. The path including its NUL is padded to eight bytes.
fn kern_procargs2(pid: i32, oldp: u64, oldlenp: u64, newp: u64) -> Sys {
    if newp != 0 {
        return Sys::fail(d::EPERM_);
    }
    if oldlenp == 0 {
        return if oldp == 0 { Sys::ok(0) } else { Sys::fail(d::EFAULT_) };
    }
    let mut cap = 0u64;
    if oldp != 0 {
        if !copy_in(core::ptr::addr_of_mut!(cap).cast(), oldlenp, 8) {
            return Sys::fail(d::EFAULT_);
        }
        if !(5..=1_048_580).contains(&cap) {
            return Sys::fail(d::EINVAL_);
        }
    }
    let Some((path, saved)) = proc::exec_snapshot(pid) else { return Sys::fail(d::EINVAL_) };
    let path = crate::global::cbuf(&path).to_bytes_with_nul();
    let (argc, args) = if saved.argc == 0 { (1, path) } else { (saved.argc, saved.bytes()) };
    let start = 4 + path.len().next_multiple_of(8);
    let mut data = [0u8; 4 + 512 + 1024 + 1];
    data[..4].copy_from_slice(&argc.to_ne_bytes());
    data[4..4 + path.len()].copy_from_slice(path);
    data[start..start + args.len()].copy_from_slice(args);
    let mut size = (start + args.len() + 1) as u64;
    if oldp != 0 {
        size = size.min(cap);
        if !copy_out(oldp, data.as_ptr().cast(), size as usize) {
            return Sys::fail(d::EFAULT_);
        }
    }
    if !copy_out_val(oldlenp, &size) {
        return Sys::fail(d::EFAULT_);
    }
    Sys::ok(0)
}

/// sysctl(int* name, u_int namelen, void* oldp, size_t* oldlenp, void* newp, size_t newlen)
pub fn sysctl(_c: &mut Ctx, a: &[u64]) -> Sys {
    let mut mib = [0i32; 12];
    let n = a[1] as u32;
    if n as usize > mib.len() {
        return Sys::fail(d::EINVAL_);
    }
    if n != 0 && !copy_in(mib.as_mut_ptr().cast(), a[0], n as usize * 4) {
        return Sys::fail(d::EFAULT_);
    }
    let name = |i: usize| mib[i];
    if n >= 3 && name(0) == 3 {
        return crate::bsd_fs::vfs_mib(&mib[..n as usize], a[2], a[3], a[4]);
    }
    if n == 4 && mib[..4] == [0, 4, 1, 12] {
        // CTL_SYSCTL, OIDFMT, CTL_KERN, KERN_CLOCKRATE
        let mut info = [0u8; 16];
        info[..4].copy_from_slice(&0x80000005u32.to_ne_bytes()); // CTLFLAG_RD | CTLTYPE_OPAQUE
        info[4..].copy_from_slice(b"S,clockinfo\0");
        return read_blob(info.as_ptr().cast(), info.len() as u64, a[2], a[3]);
    }
    if n >= 2 && name(0) == 0 && name(1) == 3 {
        // sysctl.name2oid: newp = name, oldp = int[]
        let mut buf = [0u8; 256];
        let nm = match copy_name(&mut buf, a[4], a[5], d::EINVAL_) {
            Ok(s) => s,
            Err(e) => return e,
        };
        let nmp = nm.as_ptr();
        let nl = nm.len();
        let reply = |oid: &[c_int]| read_blob(oid.as_ptr().cast(), core::mem::size_of_val(oid) as u64, a[2], a[3]);
        if nm == kIfCountName {
            return reply(&kIfCountOid);
        }
        if nm == kResolve4Name {
            return reply(&[kResolve4Oid]);
        }
        if nm == kDns4Name {
            return reply(&[kDns4Oid]);
        }
        let e = by_name(nm);
        ilog!(kTrap, "  name2oid %.*s", nl as c_int, nmp);
        if e.is_none() && nl < 96 {
            // Unknown: an OID that reads ENOENT until the guest writes a value.
            let dv = dyn_find(nm).or_else(|| dyn_add(nm));
            if let Some(dv) = dv {
                ilog!(kMissing, "sysctl name2oid %.*s (unknown: settable)", nl as c_int, nmp);
                return reply(&[kDynBase + dv as c_int]);
            }
        }
        let Some(e) = e else {
            ilog!(kMissing, "sysctl name2oid %.*s", nl as c_int, nmp);
            return Sys::fail(d::ENOENT_);
        };
        let oid = &kEntries[e].oid;
        return if oid[0] != 0 { reply(&oid[..2]) } else { reply(&[kSyntheticBase + e as c_int]) };
    }
    if n == 1 && name(0) == kResolve4Oid {
        return resolve4(a);
    }
    if n == 1 && name(0) == kDns4Oid {
        return dns4(a);
    }
    if n == 1 && name(0) >= kDynBase && name(0) < kDynBase + *ndyn() {
        let dv = &mut dyns()[(name(0) - kDynBase) as usize];
        if a[4] != 0 {
            let (bytes, len) = match dyn_input(a) {
                Ok(v) => v,
                Err(e) => return e,
            };
            dv.val = bytes;
            dv.len = len;
            dv.set = true;
            return Sys::ok(0);
        }
        if !dv.set {
            return Sys::fail(d::ENOENT_);
        }
        return dyn_read(dv, a[2], a[3]);
    }
    let oid_slice = &mib[..n as usize];
    let e = if n > 2 { None } else { by_oid(oid_slice) };
    let Some(e) = e else {
        if n >= 2 && name(0) == 4 && (name(1) == 17 || name(1) == 18) {
            return net_mib(oid_slice, a[2], a[3]);
        }
        if n == 3 && name(0) == 1 && name(1) == 49 {
            return kern_procargs2(name(2), a[2], a[3], a[4]);
        }
        if n == 4 && name(0) == 1 && name(1) == 14 && name(2) == 1 {
            // KERN_PROC, KERN_PROC_PID
            return kern_proc_pid(name(3), a[2], a[3]);
        }
        if n >= 3 && name(0) == 1 && name(1) == 14 {
            return kern_proc_list(name(2), if n > 3 { name(3) as u32 } else { 0 }, a[2], a[3]);
        }
        if n >= 2 && name(0) == 1 && name(1) == 14 {
            // KERN_PROC with no selection
            ilog!(kMissing, "sysctl kern.proc %d", -1);
            if a[3] != 0 && !copy_out_val(a[3], &0u64) {
                return Sys::fail(d::EFAULT_);
            }
            return Sys::ok(0);
        }
        ilog!(kMissing, "sysctl oid %d.%d (%u)", if n > 0 { name(0) } else { -1 }, if n > 1 { name(1) } else { -1 }, n);
        return Sys::fail(d::ENOENT_);
    };
    table_request(&kEntries[e], a)
}

/// sysctlbyname(const char* name, size_t namelen, void* oldp, size_t* oldlenp, void* newp, size_t newlen)
pub fn sysctlbyname(_c: &mut Ctx, a: &[u64]) -> Sys {
    let mut buf = [0u8; 256];
    let nm = match copy_name(&mut buf, a[0], a[1], d::ENAMETOOLONG_) {
        Ok(s) => s,
        Err(e) => return e,
    };
    let nmp = nm.as_ptr();
    if nm == kIfCountName {
        return net_mib(&kIfCountOid, a[2], a[3]);
    }
    if nm == kResolve4Name {
        return resolve4(a);
    }
    if nm == kDns4Name {
        return dns4(a);
    }
    let Some(e) = by_name(nm) else {
        let mut dv = dyn_find(nm);
        if a[4] != 0 && a[1] < 96 {
            let (bytes, len) = match dyn_input(a) {
                Ok(v) => v,
                Err(e) => return e,
            };
            if dv.is_none() {
                dv = dyn_add(nm);
            }
            if let Some(i) = dv {
                let dv = &mut dyns()[i];
                dv.val = bytes;
                dv.len = len;
                dv.set = true;
            }
            ilog!(kMissing, "sysctlbyname %.*s set (kept)", a[1] as c_int, nmp);
            return Sys::ok(0);
        }
        if let Some(i) = dv {
            let dv = &dyns()[i];
            if dv.set {
                return dyn_read(dv, a[2], a[3]);
            }
        }
        ilog!(kMissing, "sysctlbyname %.*s", a[1] as c_int, nmp);
        return Sys::fail(d::ENOENT_);
    };
    table_request(&kEntries[e], a)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cpu_lists_are_counted() {
        assert_eq!(count_cpu_list(b"0-7\n"), 8);
        assert_eq!(count_cpu_list(b"0-3,6\n"), 5);
        assert_eq!(count_cpu_list(b"0\n"), 1);
        assert_eq!(count_cpu_list(b""), 0);
        assert_eq!(count_cpu_list(b"7-0"), 0);
        assert!(possible_cpus() > 0);
    }

    #[test]
    fn physical_memory_is_the_installed_dram_in_whole_gib() {
        const GIB: i64 = 1 << 30;
        // The Tab S9 (SM-X710): Linux's MemTotal 7386724 kB of its 8 GiB.
        assert_eq!(installed_dram(7_386_724 * 1024), 8 * GIB);
        assert_eq!(installed_dram(8 * GIB), 8 * GIB);
        assert_eq!(installed_dram(11 * GIB + 1), 12 * GIB);
        assert_eq!(installed_dram(0), 0);
        assert_eq!(installed_dram(-1), 0);
        let i = by_name(b"hw.memsize_physical").expect("hw.memsize_physical is answered");
        match ((kEntries[i].get)(), (kEntries[by_name(b"hw.memsize").unwrap()].get)()) {
            (Value::I64(physical), Value::I64(usable)) => {
                assert!(physical >= usable && physical - usable < GIB && physical % GIB == 0)
            }
            _ => panic!("hw.memsize and hw.memsize_physical are 64-bit"),
        }
    }

    #[test]
    fn optional_cpu_features_match_the_host_masks() {
        let read = |key: &[u8]| match (kEntries[by_name(key).unwrap()].get)() {
            Value::I32(v) => v,
            _ => panic!("expected a feature flag"),
        };
        assert_eq!(read(b"hw.optional.AdvSIMD"), 1);
        assert_eq!(read(b"hw.optional.arm.FEAT_FP"), 1);
        assert_eq!(read(b"hw.optional.arm.FEAT_RDM"), has_cap(libc::AT_HWCAP, crate::sys::HWCAP_ASIMDRDM));
        assert_eq!(read(b"hw.optional.arm.FEAT_FHM"), read(b"hw.optional.armv8_2_fhm"));
        assert_eq!(read(b"hw.optional.arm.FEAT_BTI"), has_cap(libc::AT_HWCAP2, crate::sys::HWCAP2_BTI));
    }
    #[test]
    fn kern_clockrate_matches_darwin_clockinfo() {
        let mut ctx = Ctx { uc: core::ptr::null_mut(), th: core::ptr::null_mut() };
        assert_eq!(by_name(b"kern.clockrate"), by_oid(&[1, 12]));
        let page = vm::test_guest_page();
        unsafe {
            let size = (page + 32) as *mut u64;
            let values = (page + 64) as *const i32;
            (page as *mut [i32; 4]).write([0, 4, 1, 12]);
            let mut query = [page + 8, 2, values as u64, size as u64, 0, 0];
            size.write(16);
            assert_eq!(sysctl(&mut ctx, &query), Sys::fail(d::ENOMEM_));
            size.write(20);
            assert_eq!(sysctl(&mut ctx, &query), Sys::ok(0));
            assert_eq!(core::slice::from_raw_parts(values, 5), &[100, 10000, 0, 100, 100]);
            query[0] = page;
            query[1] = 4;
            assert_eq!(sysctl(&mut ctx, &query), Sys::ok(0));
            assert_eq!(values.read() as u32, 0x80000005);
            assert_eq!(CStr::from_ptr(values.add(1).cast()), c"S,clockinfo");
            libc::munmap(page as *mut _, vm::kPage as usize);
        }
    }

    #[test]
    fn vfs_queries_report_mounted_types_and_darwin_layout() {
        let mut ctx = Ctx { uc: core::ptr::null_mut(), th: core::ptr::null_mut() };
        let page = vm::test_guest_page();
        let len = page + 64;
        let dst = page + 128;
        let mut query = |oid: &[i32], new| {
            assert!(copy_out(page, oid.as_ptr().cast(), core::mem::size_of_val(oid)));
            assert!(copy_out_val(len, &40u64));
            sysctl(&mut ctx, &[page, oid.len() as u64, dst, len, new, 0])
        };
        assert_eq!(query(&[3, 0, 1], 0), Sys::ok(0));
        // SAFETY: len and dst point to aligned records in this test's fresh guest page.
        unsafe {
            assert_eq!(*(dst as *const i32), 27);
            assert_eq!(*(len as *const u64), 4);
            for (ty, name, flags) in [(26, c"apfs", 0x1000), (19, c"devfs", 0x4000000)] {
                assert_eq!(query(&[3, 0, 2, ty], 0), Sys::ok(0));
                assert_eq!(*(len as *const u64), 40);
                assert_eq!(CStr::from_ptr((dst + 4) as *const _), name);
                assert_eq!(*((dst + 20) as *const i32), ty);
                assert!(*((dst + 24) as *const i32) > 0);
                assert_eq!(*((dst + 28) as *const i32), flags);
            }
        }
        assert_eq!(query(&[3, 0, 2, 0], 0), Sys::fail(d::ENOTSUP_));
        assert_eq!(query(&[3, 0, 1], page), Sys::fail(d::EPERM_));
    }

    #[test]
    fn checked_guest_copy_rejects_inaccessible_boundaries() {
        let page = crate::vm::test_guest_page();
        let mut word = 0xdeadbeef_u32;
        assert!(copy_out(page + 1, (&raw const word).cast(), 4));
        word = 0;
        assert!(copy_in((&raw mut word).cast(), page + 1, 4));
        assert_eq!(word, 0xdeadbeef);
        // SAFETY: test_guest_page provided this private mapping.
        unsafe {
            assert_eq!(libc::mprotect(page as *mut c_void, vm::kPage as usize, libc::PROT_NONE), 0);
            assert!(!copy_in((&raw mut word).cast(), page, 4));
            assert!(!copy_out(page, (&raw const word).cast(), 4));
            assert_eq!(libc::munmap(page as *mut c_void, vm::kPage as usize), 0);
        }
    }
    #[test]
    fn sysctl_faults_do_not_publish_partial_values() {
        let mut ctx = Ctx { uc: core::ptr::null_mut(), th: core::ptr::null_mut() };
        assert_eq!(sysctl(&mut ctx, &[1, 2, 0, 0, 0, 0]), Sys::fail(d::EFAULT_));
        assert_eq!(sysctl(&mut ctx, &[1, 13, 0, 0, 0, 0]), Sys::fail(d::EINVAL_));
        assert_eq!(sysctlbyname(&mut ctx, &[1, 4, 0, 0, 0, 0]), Sys::fail(d::EFAULT_));
        assert_eq!(sysctlbyname(&mut ctx, &[1, 257, 0, 0, 0, 0]), Sys::fail(d::ENAMETOOLONG_));
        let page = vm::test_guest_page();
        let name = b"test.fault";
        unsafe {
            core::ptr::copy_nonoverlapping(name.as_ptr(), page as *mut u8, name.len());
        }
        let query = [page, name.len() as u64, 0, 0, 1, 1];
        assert_eq!(sysctlbyname(&mut ctx, &query), Sys::fail(d::EFAULT_));
        assert!(dyn_find(name).is_none());
        let e = &kEntries[by_name(b"hw.machine").unwrap()];
        assert_eq!(table_request(e, &[0, 0, page, 1, 0, 0]), Sys::fail(d::EFAULT_));
        unsafe {
            libc::munmap(page as *mut _, vm::kPage as usize);
        }
    }

    #[test]
    fn sysctl_reads_the_shared_commpage_epoch_and_session_id() {
        let read = |name| (kEntries.iter().find(|e| e.name == name).unwrap().get)();
        let Value::Timeval(boot) = read("kern.boottime") else { panic!("missing boot epoch") };
        assert!((0..1_000_000).contains(&boot.usec));
        assert_eq!(boot.sec as u64 * 1_000_000 + boot.usec as u64, crate::commpage::boot_wall_us());
        let Value::Str(uuid) = read("kern.bootsessionuuid") else { panic!("missing boot uuid") };
        assert_eq!(uuid, crate::commpage::boot_session_uuid());
    }

    #[test]
    fn native_metal_preserves_corebrightness_display_selection_only_in_backboardd() {
        // The executable name and GPU engine are process-wide. Exercise the actual sysctlbyname
        // call made by the installed bundle without changing other tests' view of the registry.
        if !proc::tests::isolated_guest_root(std::thread::current().name().unwrap()) {
            return;
        }
        let check = |exe: &CStr, expected: &CStr| {
            // SAFETY: this isolated process has no other guest threads.
            unsafe { crate::global::copy_cstr(&mut *crate::g_exe_path.get(), exe.to_bytes()) };
            let mut ctx = Ctx { uc: core::ptr::null_mut(), th: core::ptr::null_mut() };
            let name = c"kern.bootargs";
            let page = vm::test_guest_page();
            unsafe {
                core::ptr::copy_nonoverlapping(name.as_ptr().cast::<u8>(), page as *mut u8, name.to_bytes().len());
                let size = (page + 64) as *mut usize;
                size.write(1023);
                let query = [page, name.to_bytes().len() as u64, page + 128, size as u64, 0, 0];
                assert_eq!(sysctlbyname(&mut ctx, &query), Sys::ok(0));
                assert_eq!(
                    core::slice::from_raw_parts((page + 128) as *const u8, size.read()),
                    expected.to_bytes_with_nul(),
                    "{exe:?}"
                );
                libc::munmap(page as *mut _, vm::kPage as usize);
            }
        };

        check(c"/usr/libexec/backboardd", c"");
        for chip in [crate::nativemetal::ADRENO740_CHIP_ID, crate::nativemetal::ADRENO750_CHIP_ID] {
            crate::nativemetal::set_active_for_test(true, chip);
            check(c"/usr/libexec/backboardd", c"oneios-bl-sync=1");
            check(c"backboardd", c"oneios-bl-sync=1");
            check(c"/System/Library/CoreServices/SpringBoard.app/SpringBoard", c"");
            check(c"/usr/libexec/backboardd-helper", c"");
            check(c"/Applications/Other.app/backboardd", c"");
        }
        loader::g_platform.store(1, Ordering::Relaxed);
        check(c"/usr/libexec/backboardd", c"");
        loader::g_platform.store(2, Ordering::Relaxed);
        crate::nativemetal::set_active_for_test(false, 0);
        check(c"/usr/libexec/backboardd", c"");
    }

    #[test]
    fn hv_vmm_present_hides_vmm_from_airplay_and_normal_daemons_keeping_bluetoothd_only() {
        // bluetoothd requires APPLE_VIRTUAL (1) when Bluetooth is available, and 0 if unavailable.
        assert_eq!(hv_vmm_present_for(c"/usr/sbin/bluetoothd", true), 1);
        assert_eq!(hv_vmm_present_for(c"bluetoothd", true), 1);
        assert_eq!(hv_vmm_present_for(c"/usr/sbin/bluetoothd", false), 0);

        // AirPlay, MediaRemote, FairPlay, Camera, AWDL, Sharing, Audio, and apps must see real hardware (0).
        for exe in [
            c"/usr/libexec/airplayd",
            c"/usr/libexec/AirPlayXPCHelper",
            c"/System/Library/PrivateFrameworks/MediaRemote.framework/Support/mediaremoted",
            c"/usr/libexec/mediaplaybackd",
            c"/usr/libexec/audiomxd",
            c"/usr/libexec/cameracaptured",
            c"/usr/libexec/wifip2pd",
            c"/usr/libexec/sharingd",
            c"/usr/libexec/rapportd",
            c"/usr/sbin/fairplayd.H2",
            c"/usr/libexec/MobileGestaltHelper",
            c"/Applications/AppStore.app/AppStore",
            c"/Applications/Weather.app/Weather",
            c"/System/Library/CoreServices/SpringBoard.app/SpringBoard",
            c"",
        ] {
            assert_eq!(hv_vmm_present_for(exe, true), 0, "expected VMM hidden for {:?}", exe);
            assert_eq!(hv_vmm_present_for(exe, false), 0, "expected VMM hidden for {:?}", exe);
        }
    }

    #[test]
    fn installer_policy_is_read_only_and_defaults_off() {
        let e = &kEntries[by_name(b"kern.oneios_jailbreak").unwrap()];
        assert!(matches!((e.get)(), Value::I32(0)));
        assert_eq!(table_request(e, &[0, 0, 0, 0, 1, 4]), Sys::fail(d::EPERM_));
        set_boot_jailbreak(true);
        let on = (e.get)();
        set_boot_jailbreak(false);
        assert!(matches!(on, Value::I32(1)));
    }

    #[test]
    fn vmm_named_and_numeric_syscalls_agree_and_respect_output_sizes() {
        let mut ctx = Ctx { uc: core::ptr::null_mut(), th: core::ptr::null_mut() };
        let name = b"kern.hv_vmm_present\0";
        let lookup = [0i32, 3]; // CTL_SYSCTL, NAME2OID

        // SAFETY: private page in the guest range for Darwin's output buffers and size_t.
        unsafe {
            let page = libc::mmap(
                (vm::kGuestLo + 0x800000) as *mut c_void,
                vm::kPage as usize,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_PRIVATE | libc::MAP_ANONYMOUS,
                -1,
                0,
            );
            assert!(vm::range_in_guest(page as u64, vm::kPage));
            let oid = page.cast::<i32>();
            let size = oid.add(16).cast::<u64>();
            let value = oid.add(18);
            let key = oid.add(20).cast::<u8>();
            let mib = oid.add(32);
            core::ptr::copy_nonoverlapping(name.as_ptr(), key, name.len());
            core::ptr::copy_nonoverlapping(lookup.as_ptr(), mib, lookup.len());
            for len in [name.len() - 1, name.len()] {
                let mut args = [mib as u64, 2, oid as u64, size as u64, key as u64, len as u64];
                oid.write(-1);
                size.write(1);
                assert_eq!(crate::bsd::bsd(&mut ctx, 202, &args), Sys::fail(d::ENOMEM_));
                assert_eq!(oid.read(), -1);
                args[2] = 0;
                assert_eq!(crate::bsd::bsd(&mut ctx, 202, &args), Sys::ok(0));
                let oid_len = size.read();
                assert!((4..=64).contains(&oid_len) && oid_len % 4 == 0);
                args[2] = oid as u64;
                assert_eq!(crate::bsd::bsd(&mut ctx, 202, &args), Sys::ok(0));
                assert_eq!(size.read(), oid_len);
                for (call, input, n) in [(274, key as u64, len as u64), (202, oid as u64, oid_len / 4)] {
                    value.write(1);
                    let write = [input, n, 0, 0, value as u64, 4];
                    assert_eq!(crate::bsd::bsd(&mut ctx, call, &write), Sys::fail(d::EPERM_));
                    let mut query = [input, n, 0, size as u64, 0, 0];
                    size.write(0);
                    assert_eq!(crate::bsd::bsd(&mut ctx, call, &query), Sys::ok(0));
                    assert_eq!(size.read(), 4);
                    value.write(-1);
                    query[2] = value as u64;
                    size.write(1);
                    assert_eq!(crate::bsd::bsd(&mut ctx, call, &query), Sys::fail(d::ENOMEM_));
                    assert_eq!(value.read(), -1);
                    size.write(4);
                    assert_eq!(crate::bsd::bsd(&mut ctx, call, &query), Sys::ok(0));
                    assert_eq!((value.read(), size.read()), (0, 4));
                }
            }
            libc::munmap(page, vm::kPage as usize);
        }
    }

    #[test]
    fn virtualization_and_hardware_sysctls_report_real_iphone_identity() {
        let get_i32 = |name: &[u8]| -> i64 {
            let idx = by_name(name).expect("sysctl present");
            match (kEntries[idx].get)() {
                Value::I32(v) | Value::I64(v) => v,
                _ => panic!("expected integer sysctl"),
            }
        };
        let get_str = |name: &[u8]| -> &'static str {
            let idx = by_name(name).expect("sysctl present");
            match (kEntries[idx].get)() {
                Value::Str(s) => s.to_str().unwrap(),
                _ => panic!("expected string sysctl"),
            }
        };

        assert_eq!(get_i32(b"kern.hv_support"), 0);
        assert_eq!(get_i32(b"kern.development"), 0);
        assert_eq!(get_i32(b"kern.secure_kernel"), 1);
        assert_eq!(get_i32(b"kern.safeboot"), 0);
        assert_eq!(get_i32(b"kern.singleuser"), 0);
        assert_eq!(get_i32(b"hw.ephemeral_storage"), 0);
        assert_eq!(get_i32(b"hw.features.allows_security_research"), 0);
        // No NM_V2_PANEL_UBWC=1 guest variable: V2 keeps the framebuffer linear.
        assert_eq!(get_i32(b"hw.unixnu_dpu_ubwc_scanout"), 0);
        assert!(get_i32(b"machdep.cpu.core_count") >= 1);
        assert!(get_i32(b"machdep.cpu.thread_count") >= 1);

        assert_eq!(get_str(b"kern.bootargs"), "");
        assert_eq!(get_str(b"kern.osreleasetype"), "User");
        assert_eq!(get_str(b"kern.osbuildconfig"), "user");
        assert_eq!(get_str(b"hw.osenvironment"), "");
        assert_eq!(get_str(b"hw.machine"), "iPhone14,7");
        assert_eq!(get_str(b"hw.model"), "D27AP");
        assert_eq!(get_str(b"hw.target"), "D27AP");
        assert_eq!(get_str(b"hw.platform"), "D27");
        assert_eq!(get_str(b"machdep.cpu.brand_string"), "Apple A15 Bionic");

        assert_eq!(trim_trailing_nul(b"kern.hv_vmm_present\0\0"), b"kern.hv_vmm_present");
        assert_eq!(trim_trailing_nul(b"kern.hv_vmm_present"), b"kern.hv_vmm_present");
        assert!(by_name(trim_trailing_nul(b"kern.hv_vmm_present\0")).is_some());
        assert!(should_log_vmm_query(c"/usr/libexec/airplayd"));
        assert!(should_log_vmm_query(c"/usr/sbin/bluetoothd"));
        assert!(!should_log_vmm_query(c"/Applications/Weather.app/Weather"));

        // Verify compile-time O(1) OID_TABLE matches linear search for every 2-element OID.
        for e in kEntries {
            if e.oid[0] != 0 {
                let linear = kEntries.iter().position(|x| x.oid[0] == e.oid[0] && x.oid[1] == e.oid[1]);
                assert_eq!(by_oid(&[e.oid[0], e.oid[1]]), linear, "oid mismatch for {}", e.name);
            }
        }
    }
}
