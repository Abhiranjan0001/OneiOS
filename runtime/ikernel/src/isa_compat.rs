// SPDX-License-Identifier: GPL-3.0-or-later
// Ported from kernel/isa_compat.cpp and kernel/isa_compat.h in iDroid commit 2340844.

//! ARM64 instructions the guest uses that the host lacks or traps
//! (FJCVTZS, PACGA, address PAuth, LDAPR, LDAPUR/STLUR, DIT, SB, scalar FRINTTS and timer counters)
//! handled in the SIGILL frame.

use core::cell::UnsafeCell;
use core::ffi::c_void;
use core::mem::size_of;
use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use crate::pacga;
use crate::plain_forms::{self, CodeRanges, Lacks};
use crate::sys::*;
use crate::vm;

mod rcpc2;

static g_jscvt: AtomicBool = AtomicBool::new(false);
static g_address_pac: AtomicBool = AtomicBool::new(false);
static g_generic_pac: AtomicBool = AtomicBool::new(false);
static g_rcpc: AtomicBool = AtomicBool::new(false);
static g_dit: AtomicBool = AtomicBool::new(false);
static g_sb: AtomicBool = AtomicBool::new(false);
static g_frintts: AtomicBool = AtomicBool::new(false);
static g_sha3: AtomicBool = AtomicBool::new(false);
static g_cntpct: AtomicBool = AtomicBool::new(false);
static g_lse: AtomicBool = AtomicBool::new(false);
static g_ilrcpc: AtomicBool = AtomicBool::new(false);
static g_misc_v8: AtomicBool = AtomicBool::new(false);
static g_generic_key: [AtomicU64; 2] = [AtomicU64::new(0), AtomicU64::new(0)];
/// Striped spinlocks for 128-bit `CASP` emulation on ARMv8.0 CPUs without `HWCAP_ATOMICS`.
static CASP128_LOCKS: [AtomicBool; 64] = [const { AtomicBool::new(false) }; 64];

// ---- traps replaced by plain instructions (ported from iDroid isa_compat.cpp #1126, #1259) ----
//
// Each instruction the processor lacks costs a Linux signal and its return every time it executes.
// The shared cache has its plain forms already (`oneios-fwprep/src/cache.rs`); standalone binaries,
// frameworks, dyld, and the Metal bundle do not. On the first trap in a tracked Mach-O code page,
// we rewrite every plain-form instruction in that page once via `vm::write_code`, so all subsequent
// calls/returns/loads/timer reads run at full native speed with zero SIGILL traps.
struct RangesCell(UnsafeCell<CodeRanges>);
// SAFETY: guarded by `RANGES_LOCK` (fork-safe spinlock reset in `reset_after_fork`).
unsafe impl Sync for RangesCell {}
struct PageScratch(UnsafeCell<[u32; (vm::kPage / 4) as usize]>);
// SAFETY: accessed only while holding `RANGES_LOCK`.
unsafe impl Sync for PageScratch {}

static RANGES_LOCK: AtomicBool = AtomicBool::new(false);
static G_RANGES: RangesCell = RangesCell(UnsafeCell::new(CodeRanges::new()));
static PAGE_SCRATCH: PageScratch = PageScratch(UnsafeCell::new([0; (vm::kPage / 4) as usize]));

struct RangesGuard;
impl RangesGuard {
    fn lock() -> Self {
        while RANGES_LOCK.compare_exchange_weak(false, true, Ordering::Acquire, Ordering::Relaxed).is_err() {
            core::hint::spin_loop();
        }
        RangesGuard
    }
}
impl Drop for RangesGuard {
    fn drop(&mut self) {
        RANGES_LOCK.store(false, Ordering::Release);
    }
}

fn lacks() -> Lacks {
    Lacks {
        address_pac: g_address_pac.load(Ordering::Relaxed),
        rcpc: g_rcpc.load(Ordering::Relaxed),
        cntpct: g_cntpct.load(Ordering::Relaxed),
        misc_v8: g_misc_v8.load(Ordering::Relaxed),
    }
}

/// Register the executable Mach-O instruction sections of an image mapped at `[header, header + len)`.
pub fn note_image(header: u64, len: u64) {
    let _g = RangesGuard::lock();
    // SAFETY: guarded by `RANGES_LOCK`; `[header, header + len)` was just mapped readable by loader/mmap.
    unsafe {
        let ranges = &mut *G_RANGES.0.get();
        ranges.forget(header, header.saturating_add(len));
        plain_forms::each_code_section(header, len, |lo, hi| ranges.add(lo, hi));
    }
}

/// Mirror tracked Mach-O code ranges when memory is remapped/copied within the same process.
pub fn note_copy(src: u64, dst: u64, len: u64) {
    let _g = RangesGuard::lock();
    // SAFETY: guarded by `RANGES_LOCK`.
    unsafe { (*G_RANGES.0.get()).copy(src, dst, len) };
}

/// Drop tracked Mach-O code ranges for an unmapped or re-protected region.
pub fn forget(addr: u64, len: u64) {
    let _g = RangesGuard::lock();
    // SAFETY: guarded by `RANGES_LOCK`.
    unsafe { (*G_RANGES.0.get()).forget(addr, addr.saturating_add(len)) };
}

/// Clear the spinlock in the child right after `fork()` (a parent sibling thread may have held it).
pub fn reset_after_fork() {
    RANGES_LOCK.store(false, Ordering::Relaxed);
}

/// Clear all tracked Mach-O code ranges on `exec()`.
pub fn forget_all() {
    reset_after_fork();
    // SAFETY: single-threaded at exec.
    unsafe { (*G_RANGES.0.get()).count = 0 };
}

/// Rewrite all plain-form instructions on the guest page containing `pc`.
/// Returns `true` when `pc` was rewritten and the instruction should be re-executed immediately.
fn rewrite_page(pc: u64) -> bool {
    let l = lacks();
    if !l.address_pac && !l.rcpc && !l.cntpct && !l.misc_v8 {
        return false;
    }
    let _g = RangesGuard::lock();
    // SAFETY: guarded by `RANGES_LOCK`.
    unsafe {
        let ranges = &*G_RANGES.0.get();
        if !ranges.contains(pc) {
            return false;
        }
        let words = &mut *PAGE_SCRATCH.0.get();
        let page = vm::round_down(pc);
        let page_end = page + vm::kPage;
        let mut done = false;
        for i in 0..ranges.count {
            let r = ranges.ranges[i];
            let lo = r.lo.max(page);
            let hi = r.hi.min(page_end);
            if lo >= hi {
                continue;
            }
            let count = ((hi - lo) / 4) as usize;
            core::ptr::copy_nonoverlapping(lo as *const u32, words.as_mut_ptr(), count);
            let mut changed = false;
            for w in &mut words[..count] {
                let p = plain_forms::plain_form(*w, l);
                if p != 0 {
                    *w = p;
                    changed = true;
                }
            }
            if !changed {
                continue;
            }
            if !vm::write_code(lo, words.as_ptr().cast(), count * 4) {
                continue;
            }
            if pc >= lo && pc < hi {
                done = true;
            }
        }
        done
    }
}

/// True if another thread already rewrote the page containing `pc` before this thread handled its trap.
fn rewritten_meanwhile(pc: u64) -> bool {
    let l = lacks();
    if !l.address_pac && !l.rcpc && !l.cntpct && !l.misc_v8 {
        return false;
    }
    let _g = RangesGuard::lock();
    // SAFETY: guarded by `RANGES_LOCK`; `pc` is the mapped trapping instruction word.
    unsafe { (*G_RANGES.0.get()).contains(pc) && plain_forms::is_plain((pc as *const u32).read_unaligned()) }
}

fn fp_context(m: &mut mcontext_t) -> *mut fpsimd_context {
    let base = m.__reserved.as_mut_ptr();
    let len = m.__reserved.len();
    let mut off = 0usize;
    while len - off >= size_of::<_aarch64_ctx>() {
        // SAFETY: off + 8 <= len, inside __reserved.
        let header = unsafe { base.add(off).cast::<_aarch64_ctx>().read_unaligned() };
        if (header.size as usize) < size_of::<_aarch64_ctx>()
            || (header.size & 15) != 0
            || header.size as usize > len - off
        {
            break;
        }
        if header.magic == FPSIMD_MAGIC && header.size as usize == size_of::<fpsimd_context>() {
            // SAFETY: the record is inside __reserved; __reserved is 16-aligned and records are multiples of 16.
            return unsafe { base.add(off).cast::<fpsimd_context>() };
        }
        off += header.size as usize;
    }
    core::ptr::null_mut()
}

/// Scalar FRINT{32,64}{Z,X}. Operate on the saved bits so the handler
/// cannot change the host rounding mode or raise an FP exception itself.
fn frint_result(bits: u64, double: bool, wide: bool, mode: u32, flush: bool) -> (u64, u32) {
    let (frac, bias, sign_bit) = if double { (52, 1023, 1u64 << 63) } else { (23, 127, 1u64 << 31) };
    let sign = bits & sign_bit;
    let mag = bits & (sign_bit - 1);
    if mag == 0 {
        return (sign, 0);
    }
    let exp = (mag >> frac) as i32 - bias;
    if flush && exp == -bias {
        return (sign, 1 << 7); // input denormal
    }
    let rounded = if exp < frac {
        // Below 1.0, compare the entire encoding to 0.5. Above it the
        // exponent gives the bit of the significand worth one unit.
        let (floor, unit, part, half) = if exp < 0 {
            (0, (bias as u64) << frac, mag, ((bias - 1) as u64) << frac)
        } else {
            let step = 1u64 << (frac - exp);
            (mag & !(step - 1), step, mag & (step - 1), step >> 1)
        };
        let up = match mode {
            0 => part > half || (part == half && floor & unit != 0), // ties to even
            1 => part != 0 && sign == 0,
            2 => part != 0 && sign != 0,
            _ => false,
        };
        floor + if up { unit } else { 0 }
    } else {
        mag
    };
    let limit = ((bias + if wide { 63 } else { 31 }) as u64) << frac;
    if rounded > limit || (rounded == limit && sign == 0) {
        (sign_bit | limit, 1) // invalid, including infinities and NaNs
    } else {
        (sign | rounded, u32::from(rounded != mag) << 4)
    }
}

fn frintts(m: &mut mcontext_t, insn: u32) -> bool {
    // SAFETY: fp_context found a complete aligned record, or returned null.
    let Some(fp) = (unsafe { fp_context(m).as_mut() }) else { return false };
    if fp.fpcr & 3 != 0 {
        return false;
    }
    let mode = if insn & (1 << 15) == 0 { 3 } else { (fp.fpcr >> 22) & 3 };
    let (result, exception) = frint_result(
        fp.vregs[((insn >> 5) & 31) as usize] as u64,
        insn & (1 << 22) != 0,
        insn & (1 << 16) != 0,
        mode,
        fp.fpcr & (1 << 24) != 0,
    );
    if fp.fpcr & (exception << 8) != 0 {
        return false;
    }
    fp.fpsr |= exception;
    fp.vregs[(insn & 31) as usize] = result as u128;
    m.pc += 4;
    true
}

/// A CPU without DIT cannot promise data-independent timing. Report it
/// clear, including after a write. Never advertise it in the commpage.
fn armv8_compat(m: &mut mcontext_t, insn: u32, dit: bool, sb: bool, frint: bool) -> bool {
    let op = insn & 0xffffffe0;
    if dit && (matches!(op, 0xd53b42a0 | 0xd51b42a0) || matches!(insn, 0xd503405f | 0xd503415f)) {
        if op == 0xd53b42a0 && insn & 31 != 31 {
            m.regs[(insn & 31) as usize] = 0;
        }
    } else if sb && insn == 0xd50330ff {
        // SAFETY: both instructions are available at EL0 on baseline
        // AArch64. Complete earlier accesses before signal return.
        #[cfg(target_arch = "aarch64")]
        unsafe {
            core::arch::asm!("dsb sy", "isb", options(nostack, preserves_flags))
        };
    } else {
        return frint && (insn & 0xffbe7c00) == 0x1e284000 && frintts(m, insn);
    }
    m.pc += 4;
    true
}

/// FJCVTZS truncates toward zero modulo 2^32. The Z flag records whether the signed conversion was exact, with negative
/// zero treated as inexact.
fn jscvt(m: &mut mcontext_t, insn: u32) -> bool {
    let fp = fp_context(m);
    if fp.is_null() {
        return false;
    }
    // SAFETY: fp_context found the record inside m.
    let fp = unsafe { &mut *fp };
    if fp.fpcr & 3 != 0 {
        return false; // Alternate FP modes (AH/FIZ).
    }
    let bits = fp.vregs[((insn >> 5) & 31) as usize] as u64;
    let (result, exception, exact) = jscvt_result(bits, fp.fpcr);
    if fp.fpcr & (exception << 8) != 0 {
        return false; // Trapping FP exceptions.
    }
    fp.fpsr |= exception;
    if (insn & 31) != 31 {
        m.regs[(insn & 31) as usize] = result as u64;
    }
    m.pstate = (m.pstate & !0xf0000000u64) | if exact { 1u64 << 30 } else { 0 };
    m.pc += 4;
    true
}

fn jscvt_result(bits: u64, fpcr: u32) -> (u32, u32, bool) {
    let exponent = ((bits >> 52) & 0x7ff) as u32;
    let fraction = bits & ((1u64 << 52) - 1);
    let negative = (bits >> 63) != 0;
    const kInvalid: u32 = 1;
    const kInexact: u32 = 1 << 4;
    const kInputDenormal: u32 = 1 << 7;
    let mut result: u32 = 0;
    let mut exception: u32 = 0;
    let mut exact = bits == 0;

    if exponent == 0x7ff {
        exception = kInvalid;
    } else if exponent < 1023 {
        if exponent != 0 || fraction != 0 {
            exception = if exponent == 0 && (fpcr & (1u32 << 24)) != 0 { kInputDenormal } else { kInexact };
        }
    } else {
        let shift = exponent - 1023;
        let significand = (1u64 << 52) | fraction;
        let mut magnitude: u64 = 0;
        let mut integral = true;
        if shift < 52 {
            let right = 52 - shift;
            magnitude = significand >> right;
            integral = (significand & ((1u64 << right) - 1)) == 0;
        } else if shift < 84 {
            magnitude = significand << (shift - 52);
        }
        result = (if negative { 0u64.wrapping_sub(magnitude) } else { magnitude }) as u32;
        let in_range = shift <= 31 && magnitude <= if negative { 0x80000000u64 } else { 0x7fffffffu64 };
        exception = if !in_range {
            kInvalid
        } else if !integral {
            kInexact
        } else {
            0
        };
        exact = exception == 0;
    }
    (result, exception, exact)
}

/// Software PACGA's key, for the stubs that read it themselves. It is kept across guest forks, so related processes
/// compute the same code.
/// Whether the processor has no PACGA.
pub fn lacks_pacga() -> bool {
    g_generic_pac.load(Ordering::Relaxed)
}

pub fn generic_key_address() -> u64 {
    (&raw const g_generic_key) as u64
}

/// PACGA Xd, Xn, Xm|SP in software.
fn generic_pac(m: &mut mcontext_t, rm: u32, rn: u32, rd: u32) {
    if rd != 31 {
        m.regs[rd as usize] = pacga::code(
            if rn == 31 { 0 } else { m.regs[rn as usize] },
            if rm == 31 { m.sp } else { m.regs[rm as usize] },
            [g_generic_key[0].load(Ordering::Relaxed), g_generic_key[1].load(Ordering::Relaxed)],
        );
    }
    m.pc += 4;
}

/// process_vm_readv of the calling process: reads guest memory without faulting in the signal handler. errno is kept.
fn read_guest(addr: u64, dst: *mut c_void, size: usize) -> bool {
    let local = libc::iovec { iov_base: dst, iov_len: size };
    let remote = libc::iovec { iov_base: addr as *mut c_void, iov_len: size };
    // A bad guest operand should fail without faulting in the host signal handler.
    let saved_errno = errno();
    // SAFETY: reads into dst, which holds size bytes; a bad remote address only fails the call.
    let bytes = unsafe { libc::process_vm_readv(libc::getpid(), &local, 1, &remote, 1, 0) };
    set_errno(saved_errno);
    bytes == size as isize
}

/// The cache already contains unsigned addresses and ikernel disables guest address-authentication keys on hosts that
/// implement them. The shared cache's authenticated branches, PAC/AUT, XPACD and most LDRAA are rewritten to plain
/// forms when it is prepared, and XPACI and the stubs' BRAA where fwprep ran on a host without PAuth
/// (tools/fwprep/cache.go: rewriteCode); what reaches here is the LDRAA whose offset no LDR takes, corecrypto, and code
/// outside the cache (dyld, the programs).
fn address_pac(m: &mut mcontext_t, insn: u32) -> bool {
    let op = insn & 0xffffe000;
    let unary = insn & 0xffffffe0;
    if op == 0xdac10000 || (op == 0xdac12000 && ((insn >> 5) & 31) == 31) || unary == 0xdac143e0 || unary == 0xdac147e0
    {
        m.pc += 4; // PAC/AUT, their zero-modifier variants, and XPAC.
        return true;
    }

    let branch = insn & 0xffdff800;
    let reg_branch = branch == 0xd71f0800 || (branch == 0xd61f0800 && (insn & 31) == 31);
    let ret = insn == 0xd65f0bff || insn == 0xd65f0fff;
    if reg_branch || ret {
        let reg = if ret { 30 } else { (insn >> 5) & 31 };
        if reg == 31 {
            return false;
        }
        let target = m.regs[reg as usize];
        if (target & 3) != 0 || !vm::range_in_guest(target, 4) {
            return false;
        }
        if !ret && (insn & (1u32 << 21)) != 0 {
            m.regs[30] = m.pc + 4;
        }
        m.pc = target;
        return true;
    }

    if (insn & 0xff200400) != 0xf8200400 {
        return false; // LDRAA/LDRAB.
    }
    let rn = (insn >> 5) & 31;
    let rt = insn & 31;
    let write_back = (insn & (1u32 << 11)) != 0;
    if write_back && rn == rt && rn != 31 {
        return false;
    }
    if rn == 31 && (m.sp & 15) != 0 {
        return false;
    }
    let imm = ((insn >> 12) & 0x1ff) as i32 - ((insn >> 13) & 0x200) as i32;
    let addr = (if rn == 31 { m.sp } else { m.regs[rn as usize] }).wrapping_add((imm as i64 * 8) as u64);
    let mut value: u64 = 0;
    if !vm::range_in_guest(addr, size_of::<u64>() as u64) {
        return false;
    }
    if !read_guest(addr, (&mut value as *mut u64).cast(), size_of::<u64>()) {
        return false;
    }
    if rt != 31 {
        m.regs[rt as usize] = value;
    }
    if write_back {
        if rn == 31 {
            m.sp = addr;
        } else {
            m.regs[rn as usize] = addr;
        }
    }
    m.pc += 4;
    true
}

/// LDAPR{B,H}: a load-acquire, done as LDAR's stronger one. The shared cache's are LDAR already where fwprep ran on a
/// host without RCpc (tools/fwprep/cache.go); this is for the rest (corecrypto, dyld, the programs).
fn ldapr(m: &mut mcontext_t, insn: u32) -> bool {
    let size = 1u32 << (insn >> 30);
    let rn = (insn >> 5) & 31;
    let rt = insn & 31;
    let addr = if rn == 31 { m.sp } else { m.regs[rn as usize] };
    // What the hardware would fault on faults here too: unaligned, or not readable (looked at without touching it, so
    // as not to fault in the signal handler).
    if (addr & (size as u64 - 1)) != 0 || !vm::range_in_guest(addr, size as u64) {
        return false;
    }
    let mut probe: u64 = 0;
    if !read_guest(addr, (&mut probe as *mut u64).cast(), size as usize) {
        return false;
    }
    use core::sync::atomic::{AtomicU16, AtomicU32, AtomicU8};
    // SAFETY: addr is aligned and readable guest memory (checked above).
    let value: u64 = unsafe {
        match size {
            1 => (*(addr as *const AtomicU8)).load(Ordering::Acquire) as u64,
            2 => (*(addr as *const AtomicU16)).load(Ordering::Acquire) as u64,
            4 => (*(addr as *const AtomicU32)).load(Ordering::Acquire) as u64,
            _ => (*(addr as *const AtomicU64)).load(Ordering::Acquire),
        }
    };
    if rt != 31 {
        m.regs[rt as usize] = value;
    }
    m.pc += 4;
    true
}

/// FEAT_SHA3 (EOR3, BCAX, RAX1, XAR): Apple Silicon arm64e binaries (such as macOS
/// Installer Progress and SecurityAgent) emit these without a runtime capability check.
fn sha3(m: &mut mcontext_t, insn: u32) -> bool {
    // SAFETY: fp_context returns a complete aligned fpsimd_context inside m, or null.
    let Some(fp) = (unsafe { fp_context(m).as_mut() }) else { return false };
    let rd = (insn & 31) as usize;
    let rn = ((insn >> 5) & 31) as usize;
    let rm = ((insn >> 16) & 31) as usize;
    if (insn & 0xffe0_8000) == 0xce00_0000 {
        // EOR3 Vd.16B, Vn.16B, Vm.16B, Va.16B
        let ra = ((insn >> 10) & 31) as usize;
        fp.vregs[rd] = fp.vregs[rn] ^ fp.vregs[rm] ^ fp.vregs[ra];
    } else if (insn & 0xffe0_8000) == 0xce20_0000 {
        // BCAX Vd.16B, Vn.16B, Vm.16B, Va.16B
        let ra = ((insn >> 10) & 31) as usize;
        fp.vregs[rd] = fp.vregs[rn] ^ (fp.vregs[rm] & !fp.vregs[ra]);
    } else if (insn & 0xffe0_fc00) == 0xce60_8c00 {
        // RAX1 Vd.2D, Vn.2D, Vm.2D
        let n_lo = fp.vregs[rn] as u64;
        let n_hi = (fp.vregs[rn] >> 64) as u64;
        let m_lo = fp.vregs[rm] as u64;
        let m_hi = (fp.vregs[rm] >> 64) as u64;
        let d_lo = n_lo ^ m_lo.rotate_left(1);
        let d_hi = n_hi ^ m_hi.rotate_left(1);
        fp.vregs[rd] = u128::from(d_lo) | (u128::from(d_hi) << 64);
    } else if (insn & 0xffe0_0000) == 0xce80_0000 {
        // XAR Vd.2D, Vn.2D, Vm.2D, #imm6
        let imm6 = (insn >> 10) & 63;
        let n_lo = fp.vregs[rn] as u64;
        let n_hi = (fp.vregs[rn] >> 64) as u64;
        let m_lo = fp.vregs[rm] as u64;
        let m_hi = (fp.vregs[rm] >> 64) as u64;
        let d_lo = (n_lo ^ m_lo).rotate_right(imm6);
        let d_hi = (n_hi ^ m_hi).rotate_right(imm6);
        fp.vregs[rd] = u128::from(d_lo) | (u128::from(d_hi) << 64);
    } else {
        return false;
    }
    m.pc += 4;
    true
}

/// Clear ARM64 TBI0 top byte (bits 63:56) when bit 55 == 0 so user pointers stay canonical.
#[inline]
fn strip_tbi0(va: u64) -> u64 {
    if (va & (1u64 << 55)) == 0 {
        va & 0x00ff_ffff_ffff_ffff
    } else {
        va
    }
}

/// Probe guest address for read (and optionally write via zero-op/readback) without faulting in the signal handler.
fn probe_guest_readable(addr: u64, size: usize) -> bool {
    let mut buf = [0u8; 16];
    size <= buf.len() && read_guest(addr, buf.as_mut_ptr().cast(), size)
}

#[cfg(not(test))]
#[inline]
fn guest_addr_ok(addr: u64, size: u64) -> bool {
    vm::range_in_guest(addr, size)
}

#[cfg(test)]
#[inline]
fn guest_addr_ok(addr: u64, size: u64) -> bool {
    addr != 0 && addr.checked_add(size).is_some()
}

/// Write bytes into guest memory via `process_vm_writev` (fails cleanly on read-only pages without SIGSEGV in handler).
fn write_guest(addr: u64, src: *const c_void, size: usize) -> bool {
    let local = libc::iovec { iov_base: src as *mut c_void, iov_len: size };
    let remote = libc::iovec { iov_base: addr as *mut c_void, iov_len: size };
    let saved_errno = errno();
    // SAFETY: reads `size` bytes from `src`; bad remote address or RO page fails cleanly with EFAULT.
    let bytes = unsafe { libc::process_vm_writev(libc::getpid(), &local, 1, &remote, 1, 0) };
    set_errno(saved_errno);
    bytes == size as isize
}

fn check_guest_rw(addr: u64, size: usize) -> bool {
    let mut buf = [0u8; 16];
    if size > buf.len() || !read_guest(addr, buf.as_mut_ptr().cast(), size) {
        return false;
    }
    // Probe writability without altering bytes (only called before atomic RMW/CAS on aligned address).
    write_guest(addr, buf.as_ptr().cast(), 0)
}

fn lse_alu(op: u32, old: u64, arg: u64, bits: u32) -> u64 {
    let mask = if bits == 64 { u64::MAX } else { (1u64 << bits) - 1 };
    let o = old & mask;
    let a = arg & mask;
    let sign_ext = |v: u64| -> i64 {
        let shift = 64 - bits;
        ((v << shift) as i64) >> shift
    };
    let res = match op {
        0 => o.wrapping_add(a),                   // LDADD / STADD
        1 => o & !a,                              // LDCLR / STCLR
        2 => o ^ a,                               // LDEOR / STEOR
        3 => o | a,                               // LDSET / STSET
        4 => sign_ext(o).max(sign_ext(a)) as u64, // LDSMAX
        5 => sign_ext(o).min(sign_ext(a)) as u64, // LDSMIN
        6 => o.max(a),                            // LDUMAX
        7 => o.min(a),                            // LDUMIN
        8 => a,                                   // SWP
        _ => o,
    };
    res & mask
}

/// ARMv8.1 LSE atomics (`CAS`, `CASP`, `LDADD`/`LDCLR`/`LDEOR`/`LDSET`/`LDSMAX`/`LDSMIN`/`LDUMAX`/`LDUMIN`, `SWP`)
/// for ARMv8.0 CPUs without `HWCAP_ATOMICS` (e.g. Qualcomm SM6125 / Xiaomi Mi A3).
fn emulate_lse(m: &mut mcontext_t, insn: u32) -> bool {
    use core::sync::atomic::{AtomicU16, AtomicU32, AtomicU8};

    // 1. CASB / CASH / CAS (and A/L/AL variants): mask 0x3fa0_7c00 == 0x08a0_7c00
    if (insn & 0x3fa0_7c00) == 0x08a0_7c00 {
        let size = (insn >> 30) & 3;
        let rs = ((insn >> 16) & 31) as usize;
        let rn = ((insn >> 5) & 31) as usize;
        let rt = (insn & 31) as usize;
        let bytes = 1usize << size;
        let addr = strip_tbi0(if rn == 31 { m.sp } else { m.regs[rn] });
        if (addr & (bytes as u64 - 1)) != 0 || !guest_addr_ok(addr, bytes as u64) || !check_guest_rw(addr, bytes) {
            return false;
        }
        let cmp = if rs == 31 { 0 } else { m.regs[rs] };
        let new = if rt == 31 { 0 } else { m.regs[rt] };
        // SAFETY: `addr` is naturally aligned, inside guest memory, and probed readable/writable.
        let old: u64 = unsafe {
            match size {
                0 => match (*(addr as *const AtomicU8)).compare_exchange(
                    cmp as u8,
                    new as u8,
                    Ordering::AcqRel,
                    Ordering::Acquire,
                ) {
                    Ok(v) | Err(v) => v as u64,
                },
                1 => match (*(addr as *const AtomicU16)).compare_exchange(
                    cmp as u16,
                    new as u16,
                    Ordering::AcqRel,
                    Ordering::Acquire,
                ) {
                    Ok(v) | Err(v) => v as u64,
                },
                2 => match (*(addr as *const AtomicU32)).compare_exchange(
                    cmp as u32,
                    new as u32,
                    Ordering::AcqRel,
                    Ordering::Acquire,
                ) {
                    Ok(v) | Err(v) => v as u64,
                },
                _ => {
                    match (*(addr as *const AtomicU64)).compare_exchange(cmp, new, Ordering::AcqRel, Ordering::Acquire)
                    {
                        Ok(v) | Err(v) => v,
                    }
                }
            }
        };
        if rs != 31 {
            m.regs[rs] = old;
        }
        m.pc += 4;
        return true;
    }

    // 2. CASP / CASPA / CASPL / CASPAL: mask 0xbfa0_7c00 == 0x0820_7c00 (Rs and Rt must be even)
    if (insn & 0xbfa0_7c00) == 0x0820_7c00 {
        let is_64 = (insn & (1 << 30)) != 0;
        let rs = ((insn >> 16) & 31) as usize;
        let rn = ((insn >> 5) & 31) as usize;
        let rt = (insn & 31) as usize;
        if (rs & 1) != 0 || (rt & 1) != 0 {
            return false;
        }
        let bytes = if is_64 { 16usize } else { 8usize };
        let addr = strip_tbi0(if rn == 31 { m.sp } else { m.regs[rn] });
        if (addr & (bytes as u64 - 1)) != 0 || !guest_addr_ok(addr, bytes as u64) || !check_guest_rw(addr, bytes) {
            return false;
        }
        if !is_64 {
            let cmp = (m.regs[rs] as u32 as u64) | ((m.regs[rs + 1] as u32 as u64) << 32);
            let new = (m.regs[rt] as u32 as u64) | ((m.regs[rt + 1] as u32 as u64) << 32);
            // SAFETY: 8-byte aligned writable guest address.
            let old = unsafe {
                match (*(addr as *const AtomicU64)).compare_exchange(cmp, new, Ordering::AcqRel, Ordering::Acquire) {
                    Ok(v) | Err(v) => v,
                }
            };
            m.regs[rs] = old as u32 as u64;
            m.regs[rs + 1] = (old >> 32) as u32 as u64;
        } else {
            let cmp0 = m.regs[rs];
            let cmp1 = m.regs[rs + 1];
            let new0 = m.regs[rt];
            let new1 = m.regs[rt + 1];
            let lock = &CASP128_LOCKS[((addr >> 4) as usize) & 63];
            while lock.compare_exchange_weak(false, true, Ordering::Acquire, Ordering::Relaxed).is_err() {
                core::hint::spin_loop();
            }
            // SAFETY: 16-byte aligned writable guest address guarded by striped spinlock.
            let (old0, old1) = unsafe {
                let p0 = addr as *const AtomicU64;
                let p1 = (addr + 8) as *const AtomicU64;
                let cur0 = (*p0).load(Ordering::Acquire);
                let cur1 = (*p1).load(Ordering::Acquire);
                if cur0 == cmp0 && cur1 == cmp1 {
                    (*p0).store(new0, Ordering::Release);
                    (*p1).store(new1, Ordering::Release);
                }
                (cur0, cur1)
            };
            lock.store(false, Ordering::Release);
            m.regs[rs] = old0;
            m.regs[rs + 1] = old1;
        }
        m.pc += 4;
        return true;
    }

    // 3. LDADD / LDCLR / LDEOR / LDSET / LDSMAX / LDSMIN / LDUMAX / LDUMIN / SWP (and ST* when Rt == 31)
    //    mask 0x3f20_0c00 == 0x3820_0000
    if (insn & 0x3f20_0c00) == 0x3820_0000 {
        let op = (insn >> 12) & 0xf;
        if op > 8 {
            return false;
        }
        let size = (insn >> 30) & 3;
        let rs = ((insn >> 16) & 31) as usize;
        let rn = ((insn >> 5) & 31) as usize;
        let rt = (insn & 31) as usize;
        let bytes = 1usize << size;
        let bits = 8u32 << size;
        let addr = strip_tbi0(if rn == 31 { m.sp } else { m.regs[rn] });
        if (addr & (bytes as u64 - 1)) != 0 || !guest_addr_ok(addr, bytes as u64) || !check_guest_rw(addr, bytes) {
            return false;
        }
        let arg = if rs == 31 { 0 } else { m.regs[rs] };
        // SAFETY: naturally aligned writable guest address.
        let old: u64 = unsafe {
            match size {
                0 => {
                    let a = &*(addr as *const AtomicU8);
                    let mut cur = a.load(Ordering::Acquire);
                    loop {
                        let next = lse_alu(op, cur as u64, arg, bits) as u8;
                        match a.compare_exchange_weak(cur, next, Ordering::AcqRel, Ordering::Acquire) {
                            Ok(_) => break cur as u64,
                            Err(actual) => cur = actual,
                        }
                    }
                }
                1 => {
                    let a = &*(addr as *const AtomicU16);
                    let mut cur = a.load(Ordering::Acquire);
                    loop {
                        let next = lse_alu(op, cur as u64, arg, bits) as u16;
                        match a.compare_exchange_weak(cur, next, Ordering::AcqRel, Ordering::Acquire) {
                            Ok(_) => break cur as u64,
                            Err(actual) => cur = actual,
                        }
                    }
                }
                2 => {
                    let a = &*(addr as *const AtomicU32);
                    let mut cur = a.load(Ordering::Acquire);
                    loop {
                        let next = lse_alu(op, cur as u64, arg, bits) as u32;
                        match a.compare_exchange_weak(cur, next, Ordering::AcqRel, Ordering::Acquire) {
                            Ok(_) => break cur as u64,
                            Err(actual) => cur = actual,
                        }
                    }
                }
                _ => {
                    let a = &*(addr as *const AtomicU64);
                    let mut cur = a.load(Ordering::Acquire);
                    loop {
                        let next = lse_alu(op, cur, arg, bits);
                        match a.compare_exchange_weak(cur, next, Ordering::AcqRel, Ordering::Acquire) {
                            Ok(_) => break cur,
                            Err(actual) => cur = actual,
                        }
                    }
                }
            }
        };
        if rt != 31 {
            m.regs[rt] = old;
        }
        m.pc += 4;
        return true;
    }

    false
}

/// ARMv8.4 RCpc2 unscaled acquire/release loads & stores (`LDAPUR{B,H,SB,SH,SW,}` and `STLUR{B,H,}`).
fn emulate_ilrcpc(m: &mut mcontext_t, insn: u32) -> bool {
    // Encoding: size 011001 0 opc 0 imm9 00 Rn Rt  (mask 0x3f20_0c00 == 0x1900_0000)
    if (insn & 0x3f20_0c00) != 0x1900_0000 {
        return false;
    }
    let size = (insn >> 30) & 3;
    let opc = (insn >> 22) & 3;
    let imm9 = (((insn >> 12) & 0x1ff) as i32) << 23 >> 23;
    let rn = ((insn >> 5) & 31) as usize;
    let rt = (insn & 31) as usize;
    let bytes = 1usize << size;
    let base = if rn == 31 { m.sp } else { m.regs[rn] };
    let addr = strip_tbi0(base.wrapping_add(imm9 as i64 as u64));
    if !guest_addr_ok(addr, bytes as u64) {
        return false;
    }
    if opc == 0 {
        // STLUR{B,H,}
        let val = if rt == 31 { 0u64 } else { m.regs[rt] }.to_le_bytes();
        core::sync::atomic::fence(Ordering::Release);
        if !write_guest(addr, val.as_ptr().cast(), bytes) {
            return false;
        }
        m.pc += 4;
        return true;
    }
    // LDAPUR{B,H,SB,SH,SW,}
    if !probe_guest_readable(addr, bytes) {
        return false;
    }
    let mut raw = [0u8; 8];
    if !read_guest(addr, raw.as_mut_ptr().cast(), bytes) {
        return false;
    }
    core::sync::atomic::fence(Ordering::Acquire);
    let val = match (size, opc) {
        (0, 1) => raw[0] as u64,                                                        // LDAPURB
        (0, 2) => (raw[0] as i8 as i64) as u64,                                         // LDAPURSB X
        (0, 3) => (raw[0] as i8 as i32 as u32) as u64,                                  // LDAPURSB W
        (1, 1) => u16::from_le_bytes([raw[0], raw[1]]) as u64,                          // LDAPURH
        (1, 2) => (i16::from_le_bytes([raw[0], raw[1]]) as i64) as u64,                 // LDAPURSH X
        (1, 3) => (i16::from_le_bytes([raw[0], raw[1]]) as i32 as u32) as u64,          // LDAPURSH W
        (2, 1) => u32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]) as u64,          // LDAPUR W
        (2, 2) => (i32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]) as i64) as u64, // LDAPURSW
        (3, 1) => u64::from_le_bytes(raw),                                              // LDAPUR X
        _ => return false,
    };
    if rt != 31 {
        m.regs[rt] = val;
    }
    m.pc += 4;
    true
}

/// ARMv8.2-v8.5 misc barrier/hint/cache-clean instructions (`SB`, `DIT`, `DC CVAP`) on ARMv8.0 hosts.
fn emulate_misc_v8(m: &mut mcontext_t, insn: u32) -> bool {
    // SB (Speculation Barrier): 0xd503_30ff
    if insn == 0xd503_30ff {
        core::sync::atomic::fence(Ordering::SeqCst);
        m.pc += 4;
        return true;
    }
    // MSR DIT, #imm (0xd503_405f mask 0xffff_f0ff), MSR DIT, Xt (0xd51b_42a0 mask 0xffff_ffe0)
    if (insn & 0xffff_f0ff) == 0xd503_405f || (insn & 0xffff_ffe0) == 0xd51b_42a0 {
        m.pc += 4;
        return true;
    }
    // MRS Xt, DIT (0xd53b_42a0 mask 0xffff_ffe0) -> 0
    if (insn & 0xffff_ffe0) == 0xd53b_42a0 {
        let rt = (insn & 31) as usize;
        if rt != 31 {
            m.regs[rt] = 0;
        }
        m.pc += 4;
        return true;
    }
    // DC CVAP, Xt (sys #3, c7, c12, #1, Xt -> 0xd50b_7c20 mask 0xffff_ffe0)
    if (insn & 0xffff_ffe0) == 0xd50b_7c20 {
        core::sync::atomic::fence(Ordering::Release);
        m.pc += 4;
        return true;
    }
    false
}

pub fn init() {
    // SAFETY: getauxval has no precondition.
    let hwcap = unsafe { libc::getauxval(libc::AT_HWCAP) } as u64;
    g_jscvt.store(hwcap & HWCAP_JSCVT == 0, Ordering::Relaxed);
    g_address_pac.store(hwcap & HWCAP_PACA == 0, Ordering::Relaxed);
    g_generic_pac.store(hwcap & HWCAP_PACG == 0, Ordering::Relaxed);
    g_rcpc.store(hwcap & HWCAP_LRCPC == 0, Ordering::Relaxed);
    let rcpc2_ = rcpc2::init(hwcap);
    let sha3_ = hwcap & HWCAP_SHA3 == 0;
    g_sha3.store(sha3_, Ordering::Relaxed);
    // SAFETY: getauxval has no precondition.
    let hw2 = unsafe { libc::getauxval(libc::AT_HWCAP2) } as u64;
    let (dit, sb, frint) = (hwcap & HWCAP_DIT == 0, hwcap & HWCAP_SB == 0, hw2 & HWCAP2_FRINT == 0);
    g_dit.store(dit, Ordering::Relaxed);
    g_sb.store(sb, Ordering::Relaxed);
    g_frintts.store(frint, Ordering::Relaxed);
    g_lse.store(hwcap & HWCAP_ATOMICS == 0, Ordering::Relaxed);
    g_ilrcpc.store(hwcap & HWCAP_ILRCPC == 0, Ordering::Relaxed);
    g_misc_v8
        .store(hwcap & (HWCAP_DIT | HWCAP_SB | HWCAP_DCPOP) != (HWCAP_DIT | HWCAP_SB | HWCAP_DCPOP), Ordering::Relaxed);
    let (jscvt_, address_pac_, generic_pac_, rcpc_, sha3_, lse_, ilrcpc_, misc_v8_) = flags();
    // (also where the processor has PACGA: the shared cache's may be ours all the same, see pacga.rs)
    let mut key = [0u64; 2];
    // SAFETY: fills key.
    let n = unsafe { libc::getrandom(key.as_mut_ptr().cast(), size_of::<[u64; 2]>(), 0) };
    if n != size_of::<[u64; 2]>() as isize {
        fatal!("cannot initialize software PACGA key");
    }
    g_generic_key[0].store(key[0], Ordering::Relaxed);
    g_generic_key[1].store(key[1], Ordering::Relaxed);
    if jscvt_ || address_pac_ || generic_pac_ || rcpc_ || rcpc2_ || sha3_ || dit || sb || frint || lse_ || ilrcpc_ || misc_v8_ {
        ilog!(
            kLoad,
            "software ARM64 instructions:%s%s%s%s%s%s%s%s%s%s%s",
            if jscvt_ { c" JSCVT" } else { c"" }.as_ptr(),
            if address_pac_ { c" address PAuth" } else { c"" }.as_ptr(),
            if generic_pac_ { c" PACGA" } else { c"" }.as_ptr(),
            if rcpc_ { c" RCpc" } else { c"" }.as_ptr(),
            if rcpc2_ || ilrcpc_ { c" RCpc2" } else { c"" }.as_ptr(),
            if sha3_ { c" SHA3" } else { c"" }.as_ptr(),
            if dit { c" DIT" } else { c"" }.as_ptr(),
            if sb { c" SB" } else { c"" }.as_ptr(),
            if frint { c" FRINTTS" } else { c"" }.as_ptr(),
            if lse_ { c" LSE" } else { c"" }.as_ptr(),
            if misc_v8_ { c" DIT/SB/CVAP" } else { c"" }.as_ptr()
        );
    }
}

fn flags() -> (bool, bool, bool, bool, bool, bool, bool, bool) {
    (
        g_jscvt.load(Ordering::Relaxed),
        g_address_pac.load(Ordering::Relaxed),
        g_generic_pac.load(Ordering::Relaxed),
        g_rcpc.load(Ordering::Relaxed),
        g_sha3.load(Ordering::Relaxed),
        g_lse.load(Ordering::Relaxed),
        g_ilrcpc.load(Ordering::Relaxed),
        g_misc_v8.load(Ordering::Relaxed),
    )
}

// The host lets a guest read these counters only where its kernel enables them at EL0 (CNTKCTL_EL1), and Android
// leaves the physical counter off: a guest that times its frames reads CNTPCT_EL0 and takes SIGILL. Both counters
// count the same ticks at the same rate, so the physical one answers with the virtual one's reading, and CNTFRQ_EL0
// with the host's rate.
#[cfg(target_arch = "aarch64")]
fn host_counter() -> u64 {
    let v: u64;
    // SAFETY: reads a register EL0 may read.
    unsafe { core::arch::asm!("isb", "mrs {}, cntvct_el0", out(reg) v, options(nomem, nostack)) };
    v
}

#[cfg(target_arch = "aarch64")]
fn host_frequency() -> u64 {
    let f: u64;
    // SAFETY: as host_counter.
    unsafe { core::arch::asm!("mrs {}, cntfrq_el0", out(reg) f, options(nomem, nostack)) };
    f
}

// Host unit tests (x86_64) only.
#[cfg(not(target_arch = "aarch64"))]
fn host_counter() -> u64 {
    0
}

#[cfg(not(target_arch = "aarch64"))]
fn host_frequency() -> u64 {
    0
}

/// # Safety
/// `uc` is the ucontext_t of a SIGILL on a guest instruction at uc_mcontext.pc.
pub unsafe fn emulate(uc: *mut ucontext_t) -> bool {
    // SAFETY: the caller's.
    let m = unsafe { &mut (*uc).uc_mcontext };
    // SAFETY: the faulting instruction is mapped (it was fetched).
    let insn = unsafe { (m.pc as *const u32).read_unaligned() };
    // Before the feature flags: a host that has all of JSCVT, PAuth and RCpc still traps these.
    let op = insn & 0xffffffe0;
    if op == 0xd53be020 {
        // mrs xN, CNTPCT_EL0: rewrite this Mach-O code page to CNTVCT_EL0 once so frame timers never trap again.
        g_cntpct.store(true, Ordering::Relaxed);
        if rewrite_page(m.pc) {
            return true;
        }
    }
    if op == 0xd53be000 || // mrs xN, CNTFRQ_EL0
        op == 0xd53be020 || // mrs xN, CNTPCT_EL0
        op == 0xd53be040
    {
        // mrs xN, CNTVCT_EL0
        let rt = insn & 31;
        if rt != 31 {
            m.regs[rt as usize] = if op == 0xd53be000 { host_frequency() } else { host_counter() };
        }
        m.pc += 4;
        return true;
    }
    // A PACGA of the shared cache that is ours to answer and has no stub within reach.
    if pacga::is_udf(insn) && (vm::kSharedRegionBase..vm::kNestingStart).contains(&m.pc) {
        generic_pac(m, (insn >> 10) & 31, (insn >> 5) & 31, insn & 31);
        return true;
    }
    // Fast path (iDroid #1126): rewrite all plain-form instructions in this Mach-O code page on first trap.
    if plain_forms::plain_form(insn, lacks()) != 0 && rewrite_page(m.pc) {
        return true;
    }
    // CPUs with the original RCpc instructions can still lack the unscaled forms.
    if rcpc2::emulate(m, insn) {
        return true;
    }
    if armv8_compat(
        m,
        insn,
        g_dit.load(Ordering::Relaxed),
        g_sb.load(Ordering::Relaxed),
        g_frintts.load(Ordering::Relaxed),
    ) {
        return true;
    }
    let (jscvt_, address_pac_, generic_pac_, rcpc_, sha3_, lse_, ilrcpc_, misc_v8_) = flags();
    if !jscvt_ && !address_pac_ && !generic_pac_ && !rcpc_ && !sha3_ && !lse_ && !ilrcpc_ && !misc_v8_ {
        return rewritten_meanwhile(m.pc);
    }
    if lse_ && emulate_lse(m, insn) {
        return true;
    }
    if jscvt_ && (insn & 0xfffffc00) == 0x1e7e0000 {
        return jscvt(m, insn);
    }
    if sha3_ && (insn & 0xff00_0000) == 0xce00_0000 {
        return sha3(m, insn);
    }
    if generic_pac_ && pacga::is_pacga(insn) {
        generic_pac(m, (insn >> 16) & 31, (insn >> 5) & 31, insn & 31);
        return true;
    }
    if rcpc_ && (insn & 0x3ffffc00) == 0x38bfc000 {
        return ldapr(m, insn);
    }
    if ilrcpc_ && emulate_ilrcpc(m, insn) {
        return true;
    }
    if misc_v8_ && emulate_misc_v8(m, insn) {
        return true;
    }
    if address_pac_ && address_pac(m, insn) {
        return true;
    }
    rewritten_meanwhile(m.pc)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_missing_extensions_are_handled() {
        // SAFETY: the saved context is plain integers.
        let mut m: mcontext_t = unsafe { core::mem::zeroed() };
        m.regs[19] = u64::MAX;
        m.sp = 0x1000;
        for op in [0xd51b42b3, 0xd503405f, 0xd503415f, 0xd53b42bf, 0xd50330ff, 0xd53b42b3] {
            let pc = m.pc;
            assert!(!armv8_compat(&mut m, op, false, false, true));
            assert_eq!(m.pc, pc);
            assert!(armv8_compat(&mut m, op, true, true, false));
            assert_eq!(m.pc, pc + 4);
            assert_eq!(m.sp, 0x1000);
            assert_eq!(m.regs[19], if op == 0xd53b42b3 { 0 } else { u64::MAX });
        }
        assert!(!armv8_compat(&mut m, 0xd503425f, true, true, true));
        assert!(!armv8_compat(&mut m, 0x1e68401f, true, true, true)); // no FP context
    }

    #[test]
    fn scalar_rounding_matches_reference_at_limits_and_across_exponents() {
        let mut seed = 277;
        let verify = |raw, double: bool| {
            let value = if double { f64::from_bits(raw) } else { f32::from_bits(raw as u32) as f64 };
            for wide in [false, true] {
                let limit = if wide { 2f64.powi(63) } else { 2f64.powi(31) };
                for (mode, result) in
                    [value.round_ties_even(), value.ceil(), value.floor(), value.trunc()].into_iter().enumerate()
                {
                    let (r, flags) = if (-limit..limit).contains(&result) {
                        (result, u32::from(result != value) << 4)
                    } else {
                        (-limit, 1)
                    };
                    let want = if double { r.to_bits() } else { (r as f32).to_bits() as u64 };
                    assert_eq!(
                        frint_result(raw, double, wide, mode as u32, false),
                        (want, flags),
                        "{value} {wide} {mode}"
                    );
                }
            }
        };
        for v in [
            0f64,
            -0.,
            0.5,
            -0.5,
            1.5,
            -1.5,
            2.5,
            3.5,
            2147483647.5,
            -2147483648.5,
            2f64.powi(63),
            -2f64.powi(63),
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NAN,
        ] {
            verify(v.to_bits(), true);
            verify((v as f32).to_bits() as u64, false);
        }
        for _ in 0..10000 {
            seed = 6364136223846793005u64.wrapping_mul(seed).wrapping_add(1);
            verify(seed, true);
            verify(seed, false);
        }
        assert_eq!(frint_result(1, true, true, 1, true), (0, 1 << 7));
        assert_eq!(frint_result(0x80000001, false, false, 2, true), (0x80000000, 1 << 7));
    }

    #[test]
    fn javascriptcore_scalar_forms_use_the_saved_fp_frame_and_respect_traps() {
        // SAFETY: m is all integer fields and __reserved starts on a 16-byte
        // boundary with room for an entire FPSIMD record.
        let mut m: mcontext_t = unsafe { core::mem::zeroed() };
        let fp = m.__reserved.as_mut_ptr().cast::<fpsimd_context>();
        unsafe {
            (*fp).head = _aarch64_ctx { magic: FPSIMD_MAGIC, size: size_of::<fpsimd_context>() as u32 };
            (*fp).fpcr = 1 << 22;
            (*fp).fpsr = 2;
            (*fp).vregs[0] = 1.75f64.to_bits() as u128;
            (*fp).vregs[31] = u128::MAX;
        }
        assert!(!armv8_compat(&mut m, 0x1e68401f, true, true, false));
        assert!(armv8_compat(&mut m, 0x1e68401f, false, false, true)); // frint32z d31,d0
                                                                       // SAFETY: refresh the pointer to the same record after mutable access to m.
        let fp = unsafe { &mut *fp_context(&mut m) };
        assert_eq!(fp.vregs[31], 1f64.to_bits() as u128);
        assert_eq!(fp.fpsr, 18);
        fp.vregs[1] = ((u64::MAX as u128) << 32) | 1.5f32.to_bits() as u128;
        assert!(armv8_compat(&mut m, 0x1e29c021, false, false, true)); // frint64x s1,s1
                                                                       // SAFETY: same record.
        let fp = unsafe { &mut *fp_context(&mut m) };
        assert_eq!(fp.vregs[1], 2f32.to_bits() as u128);
        fp.vregs[0] = f64::NAN.to_bits() as u128;
        fp.fpcr = 1 << 8;
        assert!(!armv8_compat(&mut m, 0x1e68401f, false, false, true));
        assert_eq!(m.pc, 8);
        // SAFETY: same record, untouched by the invalid operation trap.
        let fp = unsafe { &mut *fp_context(&mut m) };
        assert_eq!((fp.fpsr, fp.vregs[31]), (18, 1f64.to_bits() as u128));
        fp.fpcr = 1;
        assert!(!armv8_compat(&mut m, 0x1e68401f, false, false, true));
    }

    #[test]
    fn jscvt_preserves_exactness_and_wraps_to_32_bits() {
        assert_eq!(jscvt_result(0.0f64.to_bits(), 0), (0, 0, true));
        assert_eq!(jscvt_result((-0.0f64).to_bits(), 0), (0, 0, false));
        assert_eq!(jscvt_result((-1.5f64).to_bits(), 0), (u32::MAX, 1 << 4, false));
        assert_eq!(jscvt_result((-2_147_483_648.0f64).to_bits(), 0), (0x80000000, 0, true));
        assert_eq!(jscvt_result(4_294_967_297.0f64.to_bits(), 0), (1, 1, false));
    }

    #[test]
    fn jscvt_reports_fp_exceptions() {
        assert_eq!(jscvt_result(f64::NAN.to_bits(), 0), (0, 1, false));
        assert_eq!(jscvt_result(1, 0), (0, 1 << 4, false));
        assert_eq!(jscvt_result(1, 1 << 24), (0, 1 << 7, false));
    }

    #[test]
    fn software_pacga_takes_its_operands_from_the_frame() {
        // SAFETY: plain integers.
        let mut m: mcontext_t = unsafe { core::mem::zeroed() };
        (m.regs[1], m.sp, m.pc) = (0x1234, 0x7000, 0x1000);
        generic_pac(&mut m, 31, 1, 2);
        assert_eq!(m.regs[2], pacga::code(0x1234, 0x7000, [0, 0]), "Xm 31 is the stack pointer");
        generic_pac(&mut m, 1, 31, 3);
        assert_eq!(m.regs[3], pacga::code(0, 0x1234, [0, 0]), "Xn 31 is zero");
        let before = m.regs;
        generic_pac(&mut m, 1, 1, 31);
        assert_eq!((m.regs, m.pc), (before, 0x100c));
    }
    #[test]
    fn sha3_emulates_eor3_bcax_rax1_and_xar() {
        // SAFETY: m is plain integer fields with 16-byte aligned __reserved holding fpsimd_context.
        let mut m: mcontext_t = unsafe { core::mem::zeroed() };
        let fp = m.__reserved.as_mut_ptr().cast::<fpsimd_context>();
        let vn: u128 = 0x0123_4567_89ab_cdef_fedc_ba98_7654_3210;
        let vm: u128 = 0xf0e1_d2c3_b4a5_9687_1122_3344_5566_7788;
        let va: u128 = 0x0f0f_0f0f_f0f0_f0f0_aaaa_5555_cccc_3333;
        unsafe {
            (*fp).head = _aarch64_ctx { magic: FPSIMD_MAGIC, size: size_of::<fpsimd_context>() as u32 };
            (*fp).vregs[1] = vn;
            (*fp).vregs[2] = vm;
            (*fp).vregs[3] = va;
        }
        // EOR3 v0.16b, v1.16b, v2.16b, v3.16b -> 0xce00_0000 | (rm=2 << 16) | (ra=3 << 10) | (rn=1 << 5) | rd=0
        let eor3 = 0xce00_0000 | (2 << 16) | (3 << 10) | (1 << 5);
        assert!(sha3(&mut m, eor3));
        assert_eq!(m.pc, 4);
        assert_eq!(unsafe { (*fp_context(&mut m)).vregs[0] }, vn ^ vm ^ va);

        // BCAX v4.16b, v1.16b, v2.16b, v3.16b
        let bcax = 0xce20_0000 | (2 << 16) | (3 << 10) | (1 << 5) | 4;
        assert!(sha3(&mut m, bcax));
        assert_eq!(m.pc, 8);
        assert_eq!(unsafe { (*fp_context(&mut m)).vregs[4] }, vn ^ (vm & !va));

        // RAX1 v5.2d, v1.2d, v2.2d
        let rax1 = 0xce60_8c00 | (2 << 16) | (1 << 5) | 5;
        assert!(sha3(&mut m, rax1));
        assert_eq!(m.pc, 12);
        let want_rax_lo = (vn as u64) ^ (vm as u64).rotate_left(1);
        let want_rax_hi = ((vn >> 64) as u64) ^ ((vm >> 64) as u64).rotate_left(1);
        assert_eq!(
            unsafe { (*fp_context(&mut m)).vregs[5] },
            u128::from(want_rax_lo) | (u128::from(want_rax_hi) << 64)
        );

        // XAR v6.2d, v1.2d, v2.2d, #13
        let xar = 0xce80_0000 | (2 << 16) | (13 << 10) | (1 << 5) | 6;
        assert!(sha3(&mut m, xar));
        assert_eq!(m.pc, 16);
        let want_xar_lo = ((vn as u64) ^ (vm as u64)).rotate_right(13);
        let want_xar_hi = (((vn >> 64) as u64) ^ ((vm >> 64) as u64)).rotate_right(13);
        assert_eq!(
            unsafe { (*fp_context(&mut m)).vregs[6] },
            u128::from(want_xar_lo) | (u128::from(want_xar_hi) << 64)
        );

        // Unallocated encoding under 0xce.. is rejected.
        assert!(!sha3(&mut m, 0xce40_0000));
        assert_eq!(m.pc, 16);
    }

    #[test]
    fn armv8_0_lse_atomics_and_misc_emulate_cleanly() {
        // SAFETY: plain integer test state.
        let mut m: mcontext_t = unsafe { core::mem::zeroed() };
        let mut cell: u64 = 10;
        let ptr = (&mut cell as *mut u64) as u64;
        m.regs[0] = ptr;
        m.regs[1] = 10; // cmp / arg
        m.regs[2] = 42; // new
        m.pc = 0x2000;

        // CASAL x1, x2, [x0] -> size=3, L=1, o0=1, Rs=1, Rn=0, Rt=2 => 0xc8e1_fc02
        assert!(emulate_lse(&mut m, 0xc8e1_fc02));
        assert_eq!(cell, 42);
        assert_eq!(m.regs[1], 10);
        assert_eq!(m.pc, 0x2004);

        // LDADDAL x1, x3, [x0] -> size=3, A=1, R=1, Rs=1(10), op=0, Rn=0, Rt=3 => 0xf8e1_0003
        assert!(emulate_lse(&mut m, 0xf8e1_0003));
        assert_eq!(cell, 52);
        assert_eq!(m.regs[3], 42);
        assert_eq!(m.pc, 0x2008);

        // SWPAL x2, x4, [x0] -> size=3, A=1, R=1, Rs=2(42), op=8, Rn=0, Rt=4 => 0xf8e2_8004
        assert!(emulate_lse(&mut m, 0xf8e2_8004));
        assert_eq!(cell, 42);
        assert_eq!(m.regs[4], 52);

        // CASPAL x6, x7, x8, x9, [x5] (128-bit)
        #[repr(C, align(16))]
        struct Pair(u64, u64);
        let mut pair = Pair(100, 200);
        m.regs[5] = (&mut pair as *mut Pair) as u64;
        m.regs[6] = 100;
        m.regs[7] = 200;
        m.regs[8] = 300;
        m.regs[9] = 400;
        // 0 sz=1 001000 0 L=1 1 Rs=6 o0=1 11111 Rn=5 Rt=8 => 0x4866_fca8
        assert!(emulate_lse(&mut m, 0x4866_fca8));
        assert_eq!((pair.0, pair.1), (300, 400));
        assert_eq!((m.regs[6], m.regs[7]), (100, 200));

        // SB + MRS DIT
        m.regs[10] = 99;
        assert!(emulate_misc_v8(&mut m, 0xd503_30ff));
        assert!(emulate_misc_v8(&mut m, 0xd53b_42aa)); // mrs x10, DIT
        assert_eq!(m.regs[10], 0);
    }
}
