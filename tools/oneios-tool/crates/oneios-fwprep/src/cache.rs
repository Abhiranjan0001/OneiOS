// SPDX-License-Identifier: GPL-3.0-or-later

//! Dyld shared cache preparation and code patching from iDroid's cache.go.

use std::collections::{HashMap, HashSet};
use std::fs::{self, OpenOptions};
use std::os::unix::fs::{FileExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

use memmap2::{Mmap, MmapMut};
use sha2::{Digest, Sha256};

use crate::flags::FlagSet;
use crate::util::{
    chmod, copy_file, errorf, exists, hex, mkdir_all, num_cpu, path_err, read_file, remove, stat, write_file_atomic,
    Error, Result,
};

const PAGE_ATTR_NO_REBASE: u16 = 0xffff;
const MRS_TPIDRRO_MASK: u32 = 0xffff_ffe0;
const MRS_TPIDRRO: u32 = 0xd53b_d060;
const MOV_FROM_X18: u32 = 0xaa12_03e0;

#[derive(Clone, Debug)]
pub(crate) struct CodePatch {
    pub(crate) addr: u64,
    pub(crate) expect: &'static [u32],
    pub(crate) sum: &'static str,
    pub(crate) words: &'static [u32],
}

const fn branch(from: u64, to: u64) -> u32 {
    0x1400_0000 | (((to.wrapping_sub(from)) >> 2) as u32 & 0x03ff_ffff)
}

// cbz64 is `cbz xN, to` at from (to within ±1 MiB).
const fn cbz64(from: u64, n: u32, to: u64) -> u32 {
    0xb400_0000 | ((((to.wrapping_sub(from)) >> 2) as u32 & 0x7ffff) << 5) | (n & 0x1f)
}

// QuartzCore CPU fallback for watchOS 27.2 (24S118, Watch7,1). The words this
// list replaces are kept beside the cache (RESTORE_FILE), and ikernel puts them back at load
// where the GPU's host runs.
const WATCH_CODE_PATCHES: &[CodePatch] = &[
    CodePatch { addr: 0x183aca964, expect: &[0xd503_237f], sum: "", words: &[branch(0x183aca964, 0x183db7730)] },
    CodePatch { addr: 0x183e08b14, expect: &[], sum: "", words: &[0xd280_0000, 0xd65f_03c0] },
    // NanoTimeKit: empty face gallery when no Metal device exists.
    CodePatch { addr: 0x1c3c03cfc, expect: &[0xd503_237f], sum: "", words: &[0xd65f_03c0] },
];

// macOS 27.2.1 (26B131, MacBookAir10,1):
// 1. libsystem_malloc xzone KERN_NO_SPACE fallback (required with and without a GPU, never restored).
// 2. CoreUI metric-centred symbol glyphs: use the native-size rasterizer for small glyphs too
//    (mov w26, #0) so IconServices does not cache transparent downsampled glyphs on the guest Metal path.
pub(crate) const MAC_NATIVE_GLYPH_ADDR: u64 = 0x18f2_f57ec;
const MAC_VIBRANT_TEXT_ADDR: u64 = 0x1_8deb_6e6c;
pub(crate) const MAC_CODE_PATCHES: &[CodePatch] = &[
    CodePatch { addr: 0x181e8c00c, expect: &[0x3955_6108], sum: "", words: &[0x5280_0008] },
    CodePatch {
        addr: MAC_NATIVE_GLYPH_ADDR,
        expect: &[],
        sum: "e10ae31aa3d6786c60df39869a99d9d07b89b7a79a6041fd6940598a83edd1a0",
        words: &[0x5280_001a],
    },
    // QuartzCore restores the layer's opacity from the graphics state after
    // copying the backdrop. Otherwise unfocused sidebar labels stay bright.
    CodePatch {
        addr: MAC_VIBRANT_TEXT_ADDR,
        expect: &[],
        sum: "8827bb009e0a8b6285424166efa0775023ce98505b067fdfddf8131cb9ad65ca",
        words: &[0xf941_6e68, 0xfd40_1101],
    },
];

// iOS 27.2.1 (24B156, iPhone18,2 / V54AP): shares QuartzCore's AccelServer::renderer and
// CAMetalContextCreate addresses with iPhone14,7 and iPad14,1 (24B156) — restored in memory by ikernel's
// restore_metal_compositor() when --gpu runs — plus OneiOS's hosted SCALE_FIXUPS_3X
// -[CADisplayMode preferredScale] @3x fixup (subcache .01 mapped at 0x180400000, offsets
// 0x3f9d744 and 0x3f9d758), which stays active with and without a GPU.
pub const IPHONE18_2_24B156_CACHE_UUID: &str = "78b55cff20f43a3981afb6530b7e9789";
pub(crate) const IPHONE18_2_24B156_CODE_PATCHES: &[CodePatch] = &[
    // QuartzCore CPU fallback when --gpu is absent (undone in memory by restore_metal_compositor()).
    CodePatch { addr: 0x184301bb4, expect: &[0xd503_237f], sum: "", words: &[branch(0x184301bb4, 0x1846713d8)] },
    CodePatch { addr: 0x1846ba540, expect: &[0xd503_237f, 0xa9be_4ff4], sum: "", words: &[0xd280_0000, 0xd65f_03c0] },
    // -[CADisplayMode preferredScale] @3x fixup: mov w9, #2 -> mov w9, #3
    CodePatch { addr: 0x1_8439_d744, expect: &[0x5280_0049], sum: "", words: &[0x5280_0069] },
    // mov w8, #1; cinc x8, x8, hi -> mov w8, #3; nop
    CodePatch { addr: 0x1_8439_d758, expect: &[0x5280_0028, 0x9a88_9508], sum: "", words: &[0x5280_0068, INSN_NOP] },
];

// The D27 24B156 SpringBoard and PosterBoard layouts differ from the V54 and iPad builds.
const D27_CACHE_UUID: &str = "2031cc2ca338374fac86d04d7e4b2b5c";
const D27_CACHE_PATCH_VERSION: &str = "d27-2\n";
const FULL_SCREEN_PC: u64 = 0x2_26a1_9290;
const CLASSIC_MODE: u64 = 0x2_26a1_92e8;
const POSTER_URL: u64 = 0x2_22ce_8d74;
const POSTER_CLASS: u64 = 0x2_6812_7068;
const D27_CODE_PATCHES: &[CodePatch] = &[
    // Fall through to the screen's own size only for a launch storyboard,
    // a panel SpringBoard does not recognize and an app supporting safe areas.
    CodePatch {
        addr: FULL_SCREEN_PC,
        expect: &[],
        sum: "7dd1a1ecdefa542f95b57739ec0c4ff80484e6ac6420cb9f3661f1f22c81fe0f",
        words: &[
            0xf940_5800,                                             // application info
            branch(FULL_SCREEN_PC + 4, 0x2_2811_92d0) | 0x8000_0000, // uses SplashBoard
            cbz64(FULL_SCREEN_PC + 8, 0, CLASSIC_MODE) & 0x7fff_ffff,
            0xaa13_03e0,
            branch(FULL_SCREEN_PC + 16, 0x2_280c_7630) | 0x8000_0000, // type of this screen
            cbz64(FULL_SCREEN_PC + 20, 0, CLASSIC_MODE) | 0x0100_0000,
            0xaa13_03e0,
            0x5280_0802,                                              // all-screen iPhone type 0x40
            branch(FULL_SCREEN_PC + 32, 0x2_280c_7640) | 0x8000_0000, // supports application type
            cbz64(FULL_SCREEN_PC + 36, 0, CLASSIC_MODE) & 0x7fff_ffff,
        ],
    },
    // PosterBoard's temporary directory may have no contents URL. Initialize
    // both cleanup slots and keep identity.version across the URL getter, so
    // a nil result can take the existing directory creation error path (-3328).
    CodePatch {
        addr: 0x2_22ce_8d14,
        expect: &[],
        sum: "ba7ef13376bccb3cffc875ad6f3ca93a1961eb9d58191c47644edea30b60e4fd",
        words: &[0xa904_03ff],
    },
    CodePatch {
        addr: 0x2_22ce_8d5c,
        expect: &[],
        sum: "6cb1199c087fd67b398df7d1a01dc09e044374d3fac276f288a05f135982fc0e",
        words: &[0xa903_03ff, branch(0x2_22ce_8d60, 0x2_2801_7650) | 0x8000_0000, 0xaa00_03f4],
    },
    CodePatch {
        addr: POSTER_URL,
        expect: &[],
        sum: "4016c19e20f56c5571faea667b17d63589fd470b059861d2f56b9a815c1b288f",
        words: &[
            cbz64(POSTER_URL, 0, 0x2_22ce_903c),
            0xaa00_03f3, // retained URL for cleanup
            0xaa00_03e2, // contentsURL
            0xaa14_03e3, // version
            adrp_add(POSTER_URL + 16, 8, POSTER_CLASS).0,
            0xf940_0100 | (((POSTER_CLASS as u32 & 4095) / 8) << 10),
        ],
    },
];

const WATCH_CACHE_UUID: &str = "5d2c3c24243038ad87c8de1e45cab89c";
pub(crate) const MAC_CACHE_UUID: &str = "c208f2eb29b03d9eba5645fd90e37b16";

fn patches_by_cache(id: &str) -> Option<&'static [CodePatch]> {
    match id {
        WATCH_CACHE_UUID => Some(WATCH_CODE_PATCHES),
        MAC_CACHE_UUID => Some(MAC_CODE_PATCHES),
        IPHONE18_2_24B156_CACHE_UUID => Some(IPHONE18_2_24B156_CODE_PATCHES),
        _ => None,
    }
}

fn restore_for_gpu_by_cache(id: &str) -> bool {
    id == WATCH_CACHE_UUID
}

pub const RESTORE_FILE: &str = "idroid-restore";
pub const APPS_RESTORE_FILE: &str = "idroid-restore-apps";
const WINDOW_SERVER_PATCHES: usize = 2;

fn u16_le(b: &[u8], off: usize) -> u16 {
    u16::from_le_bytes(b[off..off + 2].try_into().unwrap())
}

fn u32_le(b: &[u8], off: usize) -> u32 {
    u32::from_le_bytes(b[off..off + 4].try_into().unwrap())
}

fn u64_le(b: &[u8], off: usize) -> u64 {
    u64::from_le_bytes(b[off..off + 8].try_into().unwrap())
}

fn put_u32_le(b: &mut [u8], off: usize, v: u32) {
    b[off..off + 4].copy_from_slice(&v.to_le_bytes());
}

fn put_u64_le(b: &mut [u8], off: usize, v: u64) {
    b[off..off + 8].copy_from_slice(&v.to_le_bytes());
}

#[derive(Clone, Copy, Debug, Default)]
struct Mapping {
    addr: u64,
    size: u64,
    foff: u64,
    sfoff: u64,
    sfsize: u64,
    initp: u32,
}

impl Mapping {
    // in_file says whether a mapping's contents and slide info are in the cache file b.
    fn in_file(&self, b: &[u8]) -> bool {
        let len = b.len() as u64;
        self.foff <= len
            && self.size <= len - self.foff
            && (self.sfsize == 0 || (self.sfoff <= len && self.sfsize <= len - self.sfoff))
    }
}

// mapping_table is a cache's mapping table: count entries of entry_size bytes at off.
fn mapping_table(b: &[u8], off_pos: usize, count_pos: usize, entry_size: usize) -> Result<(u32, u32)> {
    if b.len() < count_pos + 4 {
        return Err(errorf!("cache header is too short"));
    }
    let off = u32_le(b, off_pos);
    let count = u32_le(b, count_pos);
    if u64::from(off) + u64::from(count) * (entry_size as u64) > b.len() as u64 {
        return Err(errorf!("mapping table out of range: {count} entries at {off:#x} in {} bytes", b.len()));
    }
    Ok((off, count))
}

fn slide_mappings(b: &[u8]) -> Result<Vec<Mapping>> {
    let (off, count) = mapping_table(b, 0x138, 0x13c, 56)?;
    if off == 0 {
        return Ok(Vec::new());
    }
    let mut out = Vec::with_capacity(count as usize);
    for i in 0..count {
        let p = (off as usize) + (i as usize) * 56;
        let m = Mapping {
            addr: u64_le(b, p),
            size: u64_le(b, p + 8),
            foff: u64_le(b, p + 16),
            sfoff: u64_le(b, p + 24),
            sfsize: u64_le(b, p + 32),
            initp: u32_le(b, p + 52),
        };
        if !m.in_file(b) {
            return Err(errorf!("cache mapping {i} (at {:#x}) is out of range", m.addr));
        }
        out.push(m);
    }
    Ok(out)
}

fn plain_mappings(b: &[u8]) -> Result<Vec<Mapping>> {
    let (off, count) = mapping_table(b, 0x10, 0x14, 32)?;
    let mut out = Vec::with_capacity(count as usize);
    for i in 0..count {
        let p = (off as usize) + (i as usize) * 32;
        let m = Mapping {
            addr: u64_le(b, p),
            size: u64_le(b, p + 8),
            foff: u64_le(b, p + 16),
            sfoff: 0,
            sfsize: 0,
            initp: u32_le(b, p + 28),
        };
        if !m.in_file(b) {
            return Err(errorf!("cache mapping {i} (at {:#x}) is out of range", m.addr));
        }
        out.push(m);
    }
    Ok(out)
}

fn apply_slide_v5(b: &mut [u8], m: Mapping) -> Result<usize> {
    if !m.in_file(b) {
        return Err(errorf!("slide info out of range (mapping at {:#x})", m.addr));
    }
    let s_off = m.sfoff as usize;
    let s_len = m.sfsize;
    if s_len < 24 {
        return Err(errorf!("short slide info (mapping at {:#x})", m.addr));
    }
    let version = u32_le(b, s_off);
    let page_size = u32_le(b, s_off + 4);
    let count = u32_le(b, s_off + 8);
    if version != 5 {
        return Err(errorf!("slide info v{version} not handled (mapping at {:#x})", m.addr));
    }
    if page_size == 0 {
        return Err(errorf!("slide info page size is zero (mapping at {:#x})", m.addr));
    }
    if u64::from(count) * 2 + 24 > s_len {
        return Err(errorf!("slide info page table out of range (mapping at {:#x})", m.addr));
    }
    let value_add = u64_le(b, s_off + 16);
    // A malformed chain must never write through to the next mapping or slide table.
    let end = m.foff + m.size;
    let mut fixed = 0usize;
    for page in 0..count {
        let start = u16_le(b, s_off + 24 + (page as usize) * 2);
        if start == PAGE_ATTR_NO_REBASE {
            continue;
        }
        let Some(mut loc) =
            m.foff.checked_add(u64::from(page) * u64::from(page_size)).and_then(|v| v.checked_add(u64::from(start)))
        else {
            return Err(errorf!("rebase chain out of range (mapping at {:#x})", m.addr));
        };
        loop {
            if loc > end || end - loc < 8 {
                return Err(errorf!("rebase chain out of range (mapping at {:#x})", m.addr));
            }
            let raw = u64_le(b, loc as usize);
            let offset = raw & ((1u64 << 34) - 1);
            let next = (raw >> 52) & 0x7ff;
            let value = if raw >> 63 != 0 {
                value_add.wrapping_add(offset)
            } else {
                value_add.wrapping_add(offset) | (((raw >> 34) & 0xff) << 56)
            };
            put_u64_le(b, loc as usize, value);
            fixed += 1;
            if next == 0 {
                break;
            }
            loc = loc.saturating_add(next * 8);
        }
    }
    Ok(fixed)
}

fn rewrite_tpidrro(b: &mut [u8], m: Mapping) -> usize {
    let mut n = 0;
    let mut off = m.foff as usize;
    let end = (m.foff + m.size) as usize;
    while off + 4 <= end {
        let w = u32_le(b, off);
        if w & MRS_TPIDRRO_MASK == MRS_TPIDRRO {
            put_u32_le(b, off, MOV_FROM_X18 | (w & 0x1f));
            n += 1;
        }
        off += 4;
    }
    n
}

const MACH_MAGIC_64: u32 = 0xfeed_facf;
const CPU_TYPE_ARM64: u32 = 0x0100_000c;
const LC_SEGMENT_64: u32 = 0x19;
const LC_ID_DYLIB: u32 = 0x0d;
const SECT_INSTR_PURE: u32 = 0x8000_0000;
const SECT_INSTR_SOME: u32 = 0x0000_0400;
const INSN_NOP: u32 = 0xd503_201f;
const INSN_RET: u32 = 0xd65f_03c0;
const INSN_RETAA: u32 = 0xd65f_0bff;
const INSN_RETAB: u32 = 0xd65f_0fff;
const INSN_BR: u32 = 0xd61f_0000; // BLR: | 1<<21
const AUTH_BRANCH_MASK: u32 = 0xffdf_f800;
const AUTH_BRANCH_REG: u32 = 0xd71f_0800; // BRAA/BRAB/BLRAA/BLRAB Xn, Xm
const AUTH_BRANCH_ZERO: u32 = 0xd61f_0800; // BRAAZ/BRABZ/BLRAAZ/BLRABZ Xn (Rm = 31)
const PAC_AUT_MASK: u32 = 0xffff_e000;
const PAC_AUT: u32 = 0xdac1_0000; // PACIA..AUTDB Xd, Xn
const PAC_AUT_ZERO: u32 = 0xdac1_2000; // PACIZA..AUTDZB Xd (Rn = 31)
const XPACD_MASK: u32 = 0xffff_ffe0;
const XPACD: u32 = 0xdac1_47e0; // XPACD Xd
const XPACI: u32 = 0xdac1_43e0; // XPACI Xd
const STUB_LOAD: u32 = 0xf940_0230; // LDR X16, [X17]
const STUB_BRANCH: u32 = 0xd71f_0a11; // BRAA X16, X17
const LDRAA_MASK: u32 = 0xff20_0400;
const LDRAA: u32 = 0xf820_0400; // LDRAA/LDRAB Xt, [Xn, #imm]{!}
const LDR_UNSIGNED_OFF: u32 = 0xf940_0000; // LDR Xt, [Xn, #imm12*8]
const LDUR_UNSCALED: u32 = 0xf840_0000; // LDUR Xt, [Xn, #imm9]
const LDR_PRE_INDEX: u32 = 0xf840_0c00; // LDR Xt, [Xn, #imm9]!
const LDAPR_MASK: u32 = 0x3fff_fc00;
const LDAPR: u32 = 0x38bf_c000; // LDAPR{B,H} Wt/Xt, [Xn] (size in bits 31:30)
const LDAR: u32 = 0x08df_fc00; // LDAR{B,H} Wt/Xt, [Xn]
const BUCKET_LOAD: u32 = 0xa8ff_25b1; // LDP X17, X9, [X13], #-16
const BUCKET_COMPARE: u32 = 0xeb01_013f; // CMP X9, X1
const BUCKET_SIGN: u32 = 0xca01_014a; // EOR X10, X10, X1
const BRANCH_COND_MASK: u32 = 0xff00_001f;
const BRANCH_NE: u32 = 0x5400_0001; // B.NE label
const CBZ_X9: u32 = 0xb400_0009; // CBZ X9, label

// empty_slot_check is what the word at off becomes on a host without LSE2, or 0 where it stays.
// A method cache's entry is 16 bytes (IMP + SEL). libobjc fills an empty entry with STP and
// objc_msgSend reads it with LDP without a lock: without Armv8.4 LSE2 the two 8-byte halves can
// tear, reading the new selector with IMP == 0. Replace the dead PAuth discriminator setup
// (`eor x10, x10, x1`) with `cbz x17, miss`.
fn empty_slot_check(b: &[u8], off: usize, start: usize, end: usize) -> u32 {
    if u32_le(b, off) != BUCKET_SIGN
        || off < start + 12
        || u32_le(b, off - 12) != BUCKET_LOAD
        || u32_le(b, off - 8) != BUCKET_COMPARE
    {
        return 0;
    }
    let target = |at: usize, w: u32| -> Option<usize> {
        let delta = i64::from(((w << 8) as i32) >> 13) * 4; // imm19
        usize::try_from((at as i64).checked_add(delta)?).ok()
    };
    let bne = u32_le(b, off - 4);
    if bne & BRANCH_COND_MASK != BRANCH_NE {
        return 0;
    }
    let Some(next) = target(off - 4, bne) else {
        return 0;
    };
    if next < start || next + 4 > end {
        return 0;
    }
    let cbz = u32_le(b, next);
    if cbz & BRANCH_COND_MASK != CBZ_X9 {
        return 0;
    }
    let Some(miss) = target(next, cbz) else {
        return 0;
    };
    let rel = (miss as i64 - off as i64) >> 2;
    if !(-(1 << 18)..(1 << 18)).contains(&rel) {
        return 0;
    }
    cbz64(off as u64, 17, miss as u64)
}

// plain_ldapr is LDAPR's LDAR, or 0 where w is no LDAPR.
fn plain_ldapr(w: u32) -> u32 {
    if w & LDAPR_MASK != LDAPR {
        return 0;
    }
    LDAR | (w & 0xc000_03ff)
}

// plain_pauth is w's plain form, or 0 where w is none of the rewritten ones.
fn plain_pauth(w: u32) -> u32 {
    if w == INSN_RETAA || w == INSN_RETAB {
        return INSN_RET;
    }
    if w & AUTH_BRANCH_MASK == AUTH_BRANCH_REG || (w & AUTH_BRANCH_MASK == AUTH_BRANCH_ZERO && w & 0x1f == 0x1f) {
        return INSN_BR | (w & (1 << 21)) | (w & (0x1f << 5));
    }
    if w & PAC_AUT_MASK == PAC_AUT
        || (w & PAC_AUT_MASK == PAC_AUT_ZERO && (w >> 5) & 0x1f == 0x1f)
        || w & XPACD_MASK == XPACD
    {
        return INSN_NOP;
    }
    if w & LDRAA_MASK == LDRAA {
        let rn = (w >> 5) & 0x1f;
        let rt = w & 0x1f;
        let off = (((w >> 12) & 0x1ff) as i32 - ((w >> 13) & 0x200) as i32) * 8;
        if w & (1 << 11) != 0 {
            if rn == rt || !(-256..=255).contains(&off) {
                return 0;
            }
            return LDR_PRE_INDEX | (((off as u32) & 0x1ff) << 12) | (rn << 5) | rt;
        }
        if off >= 0 {
            return LDR_UNSIGNED_OFF | (((off / 8) as u32) << 10) | (rn << 5) | rt;
        }
        if off >= -256 {
            return LDUR_UNSCALED | (((off as u32) & 0x1ff) << 12) | (rn << 5) | rt;
        }
    }
    0
}

// Images whose code checks itself: corecrypto's FIPS self-test hashes its own __TEXT.
fn is_code_keep(name: &str) -> bool {
    name == "/usr/lib/system/libcorecrypto.dylib"
}

fn rewrite_stubs(b: &mut [u8], m: Mapping) -> usize {
    let mut n = 0;
    let mut off = m.foff as usize;
    let end = (m.foff + m.size) as usize;
    while off + 8 <= end {
        if u32_le(b, off) == STUB_LOAD && u32_le(b, off + 4) == STUB_BRANCH {
            put_u32_le(b, off + 4, plain_pauth(STUB_BRANCH));
            n += 1;
        }
        off += 4;
    }
    n
}

fn install_name(b: &[u8], cmds: &[[u64; 3]]) -> String {
    for &[lc, cmd, size] in cmds {
        if cmd != u64::from(LC_ID_DYLIB) || size < 24 {
            continue;
        }
        let at = u64::from(u32_le(b, (lc + 8) as usize));
        if at >= size {
            return String::new();
        }
        let mut name = &b[(lc + at) as usize..(lc + size) as usize];
        if let Some(i) = name.iter().position(|&c| c == 0) {
            name = &name[..i];
        }
        return String::from_utf8_lossy(name).into_owned();
    }
    String::new()
}

// The reads of TPIDRRO_EL0 in pure code, as (address << 5 | register), go into `tsd`: after rewrite_tpidrro nothing
// tells them from the cache's own moves.
fn rewrite_code(b: &mut [u8], m: Mapping, o: Options, tsd: &mut Vec<u64>) -> usize {
    let mut n = 0;
    let mut images = 0usize;
    let end = m.foff + m.size;
    let mut h = m.foff;
    while h + 32 <= end {
        if u32_le(b, h as usize) != MACH_MAGIC_64 || u32_le(b, (h + 4) as usize) != CPU_TYPE_ARM64 {
            h += 0x1000;
            continue;
        }
        images += 1;
        let ncmds = u32_le(b, (h + 16) as usize);
        let cmds_end = h + 32 + u64::from(u32_le(b, (h + 20) as usize));
        if cmds_end > end {
            h += 0x1000;
            continue;
        }
        let mut cmds = Vec::new();
        let mut lc = h + 32;
        for _ in 0..ncmds {
            if lc + 8 > cmds_end {
                break;
            }
            let cmd = u32_le(b, lc as usize);
            let size = u64::from(u32_le(b, (lc + 4) as usize));
            if size < 8 || lc + size > cmds_end {
                break;
            }
            cmds.push([lc, u64::from(cmd), size]);
            lc += size;
        }
        if is_code_keep(&install_name(b, &cmds)) {
            h += 0x1000;
            continue;
        }
        for &[lc, cmd, size] in &cmds {
            if cmd != u64::from(LC_SEGMENT_64) || size < 72 {
                continue;
            }
            let seg = u64_le(b, (lc + 24) as usize);
            let seg_size = u64_le(b, (lc + 32) as usize);
            let executable = u32_le(b, (lc + 60) as usize) & 4 != 0;
            let mut nsects = u64::from(u32_le(b, (lc + 64) as usize));
            let mut s = lc + 72;
            while s + 80 <= lc + size && nsects > 0 {
                let addr = u64_le(b, (s + 32) as usize);
                let ssize = u64_le(b, (s + 40) as usize);
                let flags = u32_le(b, (s + 64) as usize);
                if flags & (SECT_INSTR_PURE | SECT_INSTR_SOME) != 0
                    && addr >= m.addr
                    && addr.checked_add(ssize).is_some_and(|e| e <= m.addr + m.size)
                {
                    let record = executable
                        && flags & SECT_INSTR_PURE != 0
                        && addr & 3 == 0
                        && addr.checked_sub(seg).is_some_and(|at| at <= seg_size && ssize <= seg_size - at);
                    let from = (m.foff + addr - m.addr) as usize;
                    let sect_end = from + ssize as usize;
                    let mut off = from;
                    while off + 4 <= sect_end {
                        let w = u32_le(b, off);
                        if record && w & MRS_TPIDRRO_MASK == MRS_TPIDRRO && w & 0x1f != 0x1f {
                            tsd.push((addr + (off - from) as u64) << 5 | u64::from(w & 0x1f));
                        }
                        let mut p = plain_pauth(w);
                        if p == 0 && o.no_pauth && w & XPACD_MASK == XPACI {
                            p = INSN_NOP;
                        }
                        if p == 0 && o.ldar {
                            p = plain_ldapr(w);
                        }
                        if p == 0 && o.no_lse2 {
                            p = empty_slot_check(b, off, from, sect_end);
                        }
                        if p != 0 {
                            put_u32_le(b, off, p);
                            n += 1;
                        }
                        off += 4;
                    }
                }
                s += 80;
                nsects -= 1;
            }
        }
        h += 0x1000;
    }
    if images == 0 && o.no_pauth {
        n += rewrite_stubs(b, m);
    }
    n
}

struct Replaced {
    uuid: String,
    words: HashMap<u64, u32>,
}

const MAC_BLUETOOTH_AUDIO: &str =
    "/System/Library/PrivateFrameworks/BluetoothAudio.framework/Versions/A/BluetoothAudio";
const HFP_DIAGNOSTIC: &[u8] = b"Error getting controller info to determine HFP support\0";
const HFP_SECOND: &[u32] = &[0x5280_0001 | ((1_000_000_000 & 0xffff) << 5), 0x72a0_0001 | ((1_000_000_000 >> 16) << 5)];
// Round down to 65536 ns so the longer interval fits the same two instructions.
const HFP_MINUTE: &[u32] = &[
    0xd2a0_0001 | (((60_000_000_000u64 >> 16) as u32 & 0xffff) << 5),
    0xf2c0_0001 | (((60_000_000_000u64 >> 32) as u32) << 5),
];

const fn adrp_add(pc: u64, register: u32, address: u64) -> (u32, u32) {
    let delta = (address >> 12).wrapping_sub(pc >> 12) as u32;
    (
        0x9000_0000 | ((delta & 3) << 29) | (((delta >> 2) & 0x7ffff) << 5) | register,
        0x9100_0000 | (((address as u32) & 4095) << 10) | (register << 5) | register,
    )
}

// Change only BluetoothAudio's controller lookup failure path. Match the
// diagnostic, its logger, the call and the retry edge in the same executable
// mapping. A missing or ambiguous match leaves the framework untouched.
fn mac_hfp_delay(text: &[u8], base: u64, bluetoothd_disabled: bool) -> Option<CodePatch> {
    base.checked_add(text.len() as u64)?;
    let mut diagnostics = text.windows(HFP_DIAGNOSTIC.len()).enumerate().filter(|(_, s)| *s == HFP_DIAGNOSTIC);
    let (at, _) = diagnostics.next()?;
    if diagnostics.next().is_some() {
        return None;
    }
    let (expect, words) = if bluetoothd_disabled { (HFP_SECOND, HFP_MINUTE) } else { (HFP_MINUTE, HFP_SECOND) };
    let mut result = None;
    for i in (0..=at.checked_sub(16)?).step_by(4) {
        if u32_le(text, i) != 0xd280_0000 || u32_le(text, i + 12) >> 26 != 0x25 {
            continue;
        }
        let delay = [u32_le(text, i + 4), u32_le(text, i + 8)];
        if delay != expect && delay != words {
            continue;
        }
        for j in (i + 16..=at.min(i + 1024) - 8).step_by(4) {
            let call = u32_le(text, j);
            if call >> 26 != 0x25 || u32_le(text, j + 4) != branch((j + 4) as u64, i as u64) {
                continue;
            }
            let Some(logger) = j.checked_add_signed(((call << 6) as i32 >> 4) as isize) else { continue };
            if logger + 28 > at {
                continue;
            }
            let (page, add) = adrp_add(base + logger as u64 + 20, 3, base + at as u64);
            if u32_le(text, logger + 20) == page && u32_le(text, logger + 24) == add {
                if result.is_some() {
                    return None;
                }
                result = Some(CodePatch { addr: base + i as u64 + 4, expect, words, sum: "" });
            }
        }
    }
    result
}

struct PatchContext {
    patches: &'static [CodePatch],
    // Keep these separate from the installer's model/build-checked compositor list.
    d27_patches: &'static [CodePatch],
    mac_bluetooth_audio: Option<u64>,
    replaced: Mutex<Replaced>,
}

impl PatchContext {
    fn select_code_patches(dir: &Path) -> Self {
        // An unrecognized cache still gets normal slide and host instruction
        // preparation. It must never inherit another cache's fixed addresses.
        let mut patches: &[CodePatch] = &[];
        let mut d27_patches: &[CodePatch] = &[];
        let mut mac_bluetooth_audio = None;
        let mut uuid = String::new();
        if let Ok(f) =
            OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW).open(dir.join("dyld_shared_cache_arm64e"))
        {
            let mut header = [0u8; 0x68];
            if f.read_exact_at(&mut header, 0).is_ok() && header.starts_with(b"dyld_v1") {
                let id = hex(&header[0x58..]);
                if id == D27_CACHE_UUID {
                    d27_patches = D27_CODE_PATCHES;
                }
                if let Some(p) = patches_by_cache(&id) {
                    patches = p;
                    if id == MAC_CACHE_UUID {
                        // SAFETY: read-only mapping of the stopped guest's cache, dropped before any writes.
                        if let Ok(main) = unsafe { Mmap::map(&f) } {
                            if let Ok([addr]) = cache_image_addresses::<1>(&main, |_, name| name == MAC_BLUETOOTH_AUDIO)
                            {
                                mac_bluetooth_audio = addr.filter(|&address| address != 0);
                            }
                        }
                    }
                    if restore_for_gpu_by_cache(&id) {
                        uuid = id;
                    }
                }
            }
        }
        Self {
            patches,
            d27_patches,
            mac_bluetooth_audio,
            replaced: Mutex::new(Replaced { uuid, words: HashMap::new() }),
        }
    }

    fn apply_code_patches(&self, b: &mut [u8]) -> Result<usize> {
        let maps = plain_mappings(b)?;
        let mut todo: Vec<(&CodePatch, usize)> = Vec::new();
        let mut done = 0usize;
        let hfp = self.mac_bluetooth_audio.and_then(|addr| {
            let mut mapping = maps.iter().filter(|m| addr >= m.addr && addr - m.addr < m.size);
            let map = mapping.next()?;
            if map.initp & 4 == 0 || mapping.next().is_some() {
                return None;
            }
            let start = (map.foff + (addr - map.addr)) as usize;
            let end = ((map.foff + map.size) as usize).min(start.saturating_add(65536));
            mac_hfp_delay(&b[start..end], addr, crate::macos::MAC_DISABLED_DAEMONS.contains(&"com.apple.bluetoothd"))
        });
        let mut poster_sites = 0;
        for p in self.patches.iter().chain(self.d27_patches).chain(hfp.iter()) {
            for m in &maps {
                let Some(delta) = p.addr.checked_sub(m.addr).filter(|offset| *offset < m.size) else {
                    continue;
                };
                let off = (m.foff + delta) as usize;
                let need = p.words.len().max(p.expect.len()) * 4;
                if m.size - delta < need as u64 {
                    return Err(errorf!("patch at {:#x} is out of range", p.addr));
                }
                let same = p.words.iter().enumerate().all(|(i, &w)| u32_le(b, off + i * 4) == w);
                if !same {
                    for (i, &w) in p.expect.iter().enumerate() {
                        let have = u32_le(b, off + i * 4);
                        if have != w {
                            return Err(errorf!("patch at {:#x}: found {have:#x}, not {w:#x}", p.addr));
                        }
                    }
                    if !p.sum.is_empty() {
                        let have = hex(&Sha256::digest(&b[off..off + p.words.len() * 4]));
                        if have != p.sum {
                            return Err(errorf!("patch at {:#x}: not the code it was made for", p.addr));
                        }
                    }
                    todo.push((p, off));
                }
                if matches!(p.addr, 0x2_22ce_8d14 | 0x2_22ce_8d5c | POSTER_URL) {
                    poster_sites += 1;
                }
                done += 1;
                break;
            }
        }
        if !matches!(poster_sites, 0 | 3) {
            return Err(errorf!("incomplete PosterBoard staging method"));
        }
        let mut replaced = self.replaced.lock().unwrap();
        for (p, off) in todo {
            for (i, &w) in p.words.iter().enumerate() {
                if !replaced.uuid.is_empty() {
                    let orig = u32_le(b, off + i * 4);
                    replaced.words.insert(p.addr + (i as u64) * 4, orig);
                }
                put_u32_le(b, off + i * 4, w);
            }
        }
        Ok(done)
    }

    fn save_replaced(&self, dir: &Path) -> Result<()> {
        let replaced = self.replaced.lock().unwrap();
        if replaced.uuid.is_empty() || replaced.words.is_empty() {
            return Ok(());
        }
        let path = dir.join(RESTORE_FILE);
        let mut words = replaced.words.clone();
        if let Ok(b) = read_file(&path) {
            let text = String::from_utf8_lossy(&b);
            let mut lines = text.split('\n');
            if lines.next() == Some(format!("uuid {}", replaced.uuid).as_str()) {
                for l in lines {
                    if let Some((a, w)) = parse_restore_line(l) {
                        words.insert(a, w);
                    }
                }
            }
        }
        let mut addrs: Vec<u64> = words.keys().copied().collect();
        addrs.sort_unstable();
        let mut out = format!("uuid {}\n", replaced.uuid);
        for a in addrs {
            out.push_str(&format!("{a:x} {:08x}\n", words[&a]));
        }
        write_file_atomic(path, out.as_bytes())
    }

    fn save_restore_files(&self, dir: &Path) -> Result<()> {
        self.save_replaced(dir)?;
        save_apps_restore(dir)
    }
}

fn parse_restore_line(line: &str) -> Option<(u64, u32)> {
    let mut parts = line.split_whitespace();
    let a = u64::from_str_radix(parts.next()?, 16).ok()?;
    let w = u32::from_str_radix(parts.next()?, 16).ok()?;
    Some((a, w))
}

// save_apps_restore writes dir's APPS_RESTORE_FILE from its RESTORE_FILE, where there is one for
// a cache with a list of its own.
fn save_apps_restore(dir: &Path) -> Result<()> {
    let Ok(b) = read_file(dir.join(RESTORE_FILE)) else {
        return Ok(());
    };
    let text = String::from_utf8_lossy(&b);
    let trimmed = text.trim_end_matches('\n');
    let mut lines = trimmed.split('\n');
    let Some(first) = lines.next() else {
        return Ok(());
    };
    let Some(id) = first.strip_prefix("uuid ") else {
        return Ok(());
    };
    let Some(patches) = patches_by_cache(id) else {
        return Ok(());
    };
    if !restore_for_gpu_by_cache(id) || patches.len() < WINDOW_SERVER_PATCHES {
        return Ok(());
    }
    let mut server = HashSet::new();
    for p in &patches[..WINDOW_SERVER_PATCHES] {
        for i in 0..p.words.len() {
            server.insert(p.addr + (i as u64) * 4);
        }
    }
    let mut out = format!("{first}\n");
    for l in lines {
        if let Some((a, _)) = parse_restore_line(l) {
            if !server.contains(&a) {
                out.push_str(l);
                out.push('\n');
            }
        }
    }
    let path = dir.join(APPS_RESTORE_FILE);
    if let Ok(old) = read_file(&path) {
        if old == out.as_bytes() {
            return Ok(());
        }
    }
    write_file_atomic(path, out.as_bytes())
}

/// Options are the host-dependent parts of the preparation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Options {
    /// LDAPR to LDAR: for a host without RCpc.
    pub ldar: bool,
    /// XPACI to NOP, the stubs' BRAA to BR: for a host without PAuth.
    pub no_pauth: bool,
    /// objc_msgSend checks for an entry read in halves: for a host without LSE2.
    pub no_lse2: bool,
}

const AT_HWCAP: u64 = 16;
const HWCAP_LRCPC: u64 = 1 << 15;
const HWCAP_USCAT: u64 = 1 << 25;
const HWCAP_PACA: u64 = 1 << 30;

fn host_options_for(os: &str, arch: &str, hwcap: impl Fn(u64) -> bool) -> Options {
    let linux = matches!(os, "linux" | "android");
    let arm64 = arch == "aarch64";
    Options {
        ldar: linux && arm64 && !hwcap(HWCAP_LRCPC),
        no_pauth: linux && arm64 && !hwcap(HWCAP_PACA),
        no_lse2: linux && arm64 && !hwcap(HWCAP_USCAT),
    }
}

/// HostOptions are the options for the machine fwprep runs on.
pub fn host_options() -> Options {
    host_options_for(std::env::consts::OS, std::env::consts::ARCH, host_hw_cap)
}

// host_hw_cap reports whether AT_HWCAP has bit; true where the auxiliary vector cannot be read.
fn host_hw_cap(bit: u64) -> bool {
    let Ok(aux) = fs::read("/proc/self/auxv") else {
        return true;
    };
    let mut i = 0;
    while i + 16 <= aux.len() {
        if u64_le(&aux, i) == AT_HWCAP {
            return u64_le(&aux, i + 8) & bit != 0;
        }
        i += 16;
    }
    true
}

pub(crate) fn is_cache_file_name(name: &str) -> bool {
    let Some(rest) = name.strip_prefix("dyld_shared_cache_arm64e") else {
        return false;
    };
    if rest.is_empty() {
        return true;
    }
    let Some(rest) = rest.strip_prefix('.') else {
        return false;
    };
    let digits_len = rest.bytes().take_while(|b| b.is_ascii_digit()).count();
    if digits_len == 0 {
        return false;
    }
    let tail = &rest[digits_len..];
    if tail.is_empty() {
        return true;
    }
    let Some(suffix) = tail.strip_prefix(".dyld") else {
        return false;
    };
    !suffix.is_empty() && suffix.bytes().all(|b| b.is_ascii_lowercase())
}

fn glob_cache_files(dir: &Path) -> Result<Vec<PathBuf>> {
    let rd = match fs::read_dir(dir) {
        Ok(rd) => rd,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(path_err("open", dir)(e)),
    };
    let mut all = Vec::new();
    for entry in rd {
        let entry = entry.map_err(path_err("readdirent", dir))?;
        let name = entry.file_name();
        if name.to_string_lossy().starts_with("dyld_shared_cache_arm64e") {
            all.push(entry.path());
        }
    }
    all.sort();
    Ok(all)
}

/// An install can leave these out before unpacking. The standalone cache command
/// also accepts a directory that already contains them.
pub(crate) fn discard_cache_file(name: &str) -> bool {
    if !name.starts_with("dyld_shared_cache_arm64e") {
        return false;
    }
    matches!(Path::new(name).extension().and_then(|e| e.to_str()), Some("atlas" | "symbols" | "map"))
}

/// prepare_cache prepares the cache files in dir in place and deletes what the device has no
/// use for (the symbols, the atlas).
pub fn prepare_cache<F>(dir: &Path, o: Options, progress: F) -> Result<()>
where
    F: FnMut(usize, usize) + Send,
{
    let ctx = PatchContext::select_code_patches(dir);
    let all = glob_cache_files(dir)?;
    let mut files = Vec::new();
    for p in all {
        let base = p.file_name().map(|n| n.to_string_lossy()).unwrap_or_default();
        if discard_cache_file(&base) {
            remove(&p)?;
        } else {
            files.push(p);
        }
    }
    let total = files.len();
    let workers = num_cpu().max(1).min(total.max(1));
    let cursor = AtomicUsize::new(0);
    let done = AtomicUsize::new(0);
    let state: Mutex<(Option<Error>, F)> = Mutex::new((None, progress));

    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| loop {
                let idx = cursor.fetch_add(1, Ordering::Relaxed);
                if idx >= files.len() {
                    break;
                }
                let p = &files[idx];
                let res = prepare_cache_file_with(p, o, Some(&ctx));
                let mut guard = state.lock().unwrap();
                if let Err(err) = res {
                    if guard.0.is_none() {
                        let base = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                        guard.0 = Some(err.wrap(base));
                    }
                }
                let n = done.fetch_add(1, Ordering::Relaxed) + 1;
                (guard.1)(n, total);
            });
        }
    });

    let failure = state.into_inner().unwrap().0;
    if let Some(err) = failure {
        return Err(err);
    }
    ctx.save_restore_files(dir)
}

/// The standalone cache command knows the UUID before any worker starts. During
/// install a subcache may be unpacked before the main file, so leave the small
/// UUID-dependent patch list for `patch_cache` once all files are present.
pub fn prepare_cache_file(path: &Path, o: Options, patch: bool) -> Result<()> {
    if !patch {
        return prepare_cache_file_with(path, o, None);
    }
    let dir = path.parent().ok_or_else(|| errorf!("missing cache directory"))?;
    let ctx = PatchContext::select_code_patches(dir);
    prepare_cache_file_with(path, o, Some(&ctx))?;
    ctx.save_restore_files(dir)
}

fn prepare_cache_file_with(path: &Path, o: Options, ctx: Option<&PatchContext>) -> Result<()> {
    map_file(path, |b| {
        if !b.starts_with(b"dyld_v1") {
            return Ok(());
        }
        let slide = slide_mappings(b)?;
        for m in slide {
            if m.sfsize == 0 {
                continue;
            }
            apply_slide_v5(b, m)?;
        }
        let plain = plain_mappings(b)?;
        for m in plain {
            if m.initp & 4 != 0 {
                let mut sites = Vec::new();
                rewrite_code(b, m, o, &mut sites);
                write_tsd_index(path.parent().unwrap_or(Path::new(".")), &b[0x58..0x68], m.addr, sites)?;
                rewrite_tpidrro(b, m);
            }
        }
        if let Some(ctx) = ctx {
            ctx.apply_code_patches(b)?;
        }
        Ok(())
    })
}

// The index of an executable mapping's TPIDRRO_EL0 reads, for iKernel (runtime/ikernel/src/loader/tsd.rs): "TSD1", the
// count, the subcache's own UUID (its files are prepared in any order), the mapping's address, and the sorted entries.
// A mapping without reads has one too: then no move from x18 in it is a read. A cache prepared already has no MRS left
// and keeps the index it has.
fn write_tsd_index(dir: &Path, uuid: &[u8], addr: u64, mut sites: Vec<u64>) -> Result<()> {
    let path = dir.join(format!("idroid-tsd-{addr:x}"));
    if sites.is_empty() && read_file(&path).is_ok_and(|old| old.len() > 32 && old[8..24] == *uuid) {
        return Ok(());
    }
    sites.sort_unstable();
    sites.dedup();
    let mut buf = Vec::with_capacity(32 + 8 * sites.len());
    buf.extend_from_slice(b"TSD1");
    buf.extend_from_slice(&(sites.len() as u32).to_le_bytes());
    buf.extend_from_slice(uuid);
    buf.extend_from_slice(&addr.to_le_bytes());
    sites.iter().for_each(|site| buf.extend_from_slice(&site.to_le_bytes()));
    write_file_atomic(path, &buf)
}

// map_file gives fn the file, mapped shared and writable: what fn changes is the file's.
// Sealed read-only cache files are made temporarily owner-writable and restored once unmapped.
fn map_file(path: &Path, f: impl FnOnce(&mut [u8]) -> Result<()>) -> Result<()> {
    struct RestoreMode {
        file: fs::File,
        permissions: fs::Permissions,
    }
    impl Drop for RestoreMode {
        fn drop(&mut self) {
            let _ = self.file.set_permissions(self.permissions.clone());
        }
    }

    let mut restore = None;
    let open = |writable| OpenOptions::new().read(true).write(writable).custom_flags(libc::O_NOFOLLOW).open(path);
    let file = match open(true) {
        Ok(file) => file,
        Err(err) if err.kind() == std::io::ErrorKind::PermissionDenied => {
            let file = open(false).map_err(path_err("open", path))?;
            let info = file.metadata().map_err(path_err("stat", path))?;
            let perm = info.permissions().mode() & 0o777;
            if !info.is_file() || perm & 0o200 != 0 {
                return Err(path_err("open", path)(err));
            }
            file.set_permissions(fs::Permissions::from_mode(perm | 0o200)).map_err(path_err("chmod", path))?;
            restore = Some(RestoreMode { file, permissions: info.permissions() });
            open(true).map_err(path_err("open", path))?
        }
        Err(err) => return Err(path_err("open", path)(err)),
    };
    let info = file.metadata().map_err(path_err("stat", path))?;
    if info.len() < 0x200 {
        return Ok(());
    }
    // SAFETY: exclusive in-process writable mapping over a valid open file descriptor.
    let mut mmap = unsafe { MmapMut::map_mut(&file) }.map_err(path_err("mmap", path))?;
    let res = f(&mut mmap);
    drop(mmap);
    drop(file);
    drop(restore);
    res
}

/// patch_cache makes the code patches alone, in a prepared cache: for a patch added since.
pub fn patch_cache(dir: &Path) -> Result<()> {
    patch_cache_with(dir, PatchContext::select_code_patches(dir))
}

/// The original phone and tablet profiles also use this QuartzCore layout.
/// Only the installer has their model and SystemVersion. Require both there,
/// and check every original word before writing, just as for the V54 cache.
pub(crate) fn patch_installed_cache(dir: &Path, device: &str, root: &Path) -> Result<()> {
    let mut ctx = PatchContext::select_code_patches(dir);
    if ctx.patches.is_empty()
        && matches!(device, crate::install::PHONE_DEVICE | "iPad14,1")
        && crate::install::root_build(root)? == "24B156"
    {
        ctx.patches = &IPHONE18_2_24B156_CODE_PATCHES[..WINDOW_SERVER_PATCHES];
    }
    patch_cache_with(dir, ctx)
}

// Discover only the two methods whose complete local control-flow signatures were
// audited. Only the immediate bits of the BL at -4 are masked; register setup,
// method-specific surrounding instructions and the target instruction are exact.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NativeDualSimPatch {
    CoreTelephony,
    SystemStatus,
}

impl NativeDualSimPatch {
    fn index(self) -> usize {
        match self {
            Self::CoreTelephony => 0,
            Self::SystemStatus => 1,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::CoreTelephony => "CoreTelephonyClient.getDualSimCapability",
            Self::SystemStatus => "STTelephonyStateProvider.isDualSIMEnabled",
        }
    }

    fn original(self) -> u32 {
        match self {
            Self::CoreTelephony => 0x3600_0a00, // tbz w0, #0, ENODEV path
            Self::SystemStatus => 0xfa42_0aa0,  // ccmp x21, #2, #0, eq
        }
    }

    fn patched(self) -> u32 {
        match self {
            Self::CoreTelephony => INSN_NOP,
            // ccmp x21, x21, #0, eq keeps the preceding successful-query check.
            Self::SystemStatus => 0xfa55_02a0,
        }
    }

    fn trailing_bytes(self) -> usize {
        match self {
            Self::CoreTelephony => 0,
            Self::SystemStatus => 4, // cset w9, eq
        }
    }

    fn marker(self) -> &'static str {
        match self {
            Self::CoreTelephony => "oneios-native-cellular-dual-sim.patch",
            Self::SystemStatus => "oneios-native-cellular-status-dual-sim.patch",
        }
    }

    fn marker_prefix(self) -> &'static [u8] {
        match self {
            Self::CoreTelephony => {
                b"oneios native cellular dual-sim patch v2\nmethod CoreTelephonyClient.getDualSimCapability\n"
            }
            Self::SystemStatus => {
                b"oneios native cellular status dual-sim patch v2\nmethod STTelephonyStateProvider.isDualSIMEnabled\n"
            }
        }
    }
    fn image_name_matches(self, name: &str) -> bool {
        match self {
            Self::CoreTelephony => name.ends_with("/CoreTelephony.framework/CoreTelephony"),
            Self::SystemStatus => name.ends_with("/SystemStatusServer.framework/SystemStatusServer"),
        }
    }

    fn legacy_uuid(self) -> &'static str {
        "5ecb950532b932afbb5beee0ff200944"
    }

    fn legacy_address(self) -> u64 {
        match self {
            Self::CoreTelephony => 0x19e9_bf404,
            Self::SystemStatus => 0x2bcc_5321c,
        }
    }

    fn matches(self, bytes: &[u8], at: usize) -> bool {
        if at < 20 || at.checked_add(4).map_or(true, |end| end > bytes.len()) {
            return false;
        }
        let word = u32_le(bytes, at);
        if word != self.original() && word != self.patched() {
            return false;
        }
        match self {
            Self::CoreTelephony => {
                // add x29, sp, #224; mov x19,x2; mov x20,x0; mov x2,x1;
                // bl <capability query>; tbz w0,#0,<ENODEV>. This method setup
                // anchors the branch without depending on the relocated BL target.
                u32_le(bytes, at - 20) == 0x9103_83fd
                    && u32_le(bytes, at - 16) == 0xaa02_03f3
                    && u32_le(bytes, at - 12) == 0xaa00_03f4
                    && u32_le(bytes, at - 8) == 0xaa01_03e2
                    && u32_le(bytes, at - 4) & 0xfc00_0000 == 0x9400_0000
            }
            Self::SystemStatus => {
                // ldr x8,[x19,#40]; cbz x8,+136; ldr x0,[x8,#32];
                // cmp x20,#0; ccmp x21,x21,#0,eq; cset w9,eq.
                at.checked_add(8).is_some_and(|end| end <= bytes.len())
                    && u32_le(bytes, at - 16) == 0xf940_1668
                    && u32_le(bytes, at - 12) == 0xb400_0448
                    && u32_le(bytes, at - 8) == 0xf940_1100
                    && u32_le(bytes, at - 4) == 0xf100_029f
                    && u32_le(bytes, at + 4) == 0x1a9f_17e9
            }
        }
    }
}

struct NativeDualSimSite {
    cache_dir: PathBuf,
    file: PathBuf,
    offset: usize,
    address: u64,
    uuid: String,
}
#[derive(Clone, Copy)]
struct V54DualSimMarker {
    mode: u32,
    applied: bool,
    legacy: bool,
}

fn native_dual_sim_marker_prefix(patch: NativeDualSimPatch, site: &NativeDualSimSite) -> Vec<u8> {
    let mut prefix = patch.marker_prefix().to_vec();
    prefix.extend_from_slice(format!("uuid {}\naddress {:x}\nmode ", site.uuid, site.address).as_bytes());
    prefix
}

fn v54_patch_marker_contents(prefix: &[u8], mode: u32, applied: bool) -> Vec<u8> {
    let mut contents = prefix.to_vec();
    contents.extend_from_slice(format!("{mode:03o} {}\n", if applied { "applied" } else { "pending" }).as_bytes());
    contents
}

fn v54_patch_marker_fields(fields: &[u8], path: &Path, legacy: bool) -> Result<V54DualSimMarker> {
    let fields =
        fields.strip_suffix(b"\n").ok_or_else(|| errorf!("{} has a malformed patch marker", path.display()))?;
    let fields = std::str::from_utf8(fields).map_err(|_| errorf!("{} has a malformed patch marker", path.display()))?;
    let mut fields = fields.split_ascii_whitespace();
    let mode = fields
        .next()
        .filter(|mode| mode.len() == 3 && mode.bytes().all(|byte| (b'0'..=b'7').contains(&byte)))
        .and_then(|mode| u32::from_str_radix(mode, 8).ok())
        .filter(|mode| *mode & !0o777 == 0)
        .ok_or_else(|| errorf!("{} has a malformed patch mode", path.display()))?;
    let applied = match fields.next() {
        Some("applied") => true,
        Some("pending") => false,
        _ => return Err(errorf!("{} has a malformed patch state", path.display())),
    };
    if fields.next().is_some() {
        return Err(errorf!("{} has a malformed patch marker", path.display()));
    }
    Ok(V54DualSimMarker { mode, applied, legacy })
}

fn native_dual_sim_cache_dirs(root: &Path) -> Result<Vec<PathBuf>> {
    let candidates = [
        root.join("private/preboot/Cryptexes/OS").join(crate::install::IOS_CACHE_DIR),
        root.join(crate::install::IOS_CACHE_DIR),
    ];
    let mut dirs = Vec::new();
    let mut identities = HashSet::new();
    for dir in candidates {
        let main = dir.join("dyld_shared_cache_arm64e");
        match fs::metadata(&main) {
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => return Err(path_err("stat", &main)(err)),
            Ok(metadata) if !metadata.is_file() => {
                return Err(errorf!("{} is not a regular dyld cache", main.display()));
            }
            Ok(metadata) if identities.insert((metadata.dev(), metadata.ino())) => dirs.push(dir),
            Ok(_) => {}
        }
    }
    if dirs.is_empty() {
        return Err(errorf!("native dual-SIM patch requires an iOS dyld cache"));
    }
    Ok(dirs)
}
fn cache_image_addresses<const N: usize>(
    main: &[u8],
    matches: impl Fn(usize, &str) -> bool,
) -> Result<[Option<u64>; N]> {
    if main.len() < 0x20 {
        return Err(errorf!("short dyld cache header"));
    }
    let modern = (main.len() >= 0x1c8).then(|| (u32_le(main, 0x1c0), u32_le(main, 0x1c4)));
    let (offset, count) = match modern {
        Some((offset, count)) if offset != 0 || count != 0 => (offset as usize, count as usize),
        _ => (u32_le(main, 0x18) as usize, u32_le(main, 0x1c) as usize),
    };
    let end = count
        .checked_mul(32)
        .and_then(|size| offset.checked_add(size))
        .filter(|end| *end <= main.len())
        .ok_or_else(|| errorf!("dyld cache image table is out of range"))?;
    let mut found = [None; N];
    let mut ambiguous = [false; N];
    for entry in (offset..end).step_by(32) {
        let address = u64_le(main, entry);
        let path_offset = u32_le(main, entry + 24) as usize;
        if path_offset >= main.len() {
            return Err(errorf!("dyld cache image path is out of range"));
        }
        let path_end = main[path_offset..]
            .iter()
            .position(|byte| *byte == 0)
            .map(|size| path_offset + size)
            .ok_or_else(|| errorf!("unterminated dyld cache image path"))?;
        let name =
            std::str::from_utf8(&main[path_offset..path_end]).map_err(|_| errorf!("invalid dyld cache image path"))?;
        for index in 0..N {
            if matches(index, name) {
                if found[index].replace(address).is_some() {
                    ambiguous[index] = true;
                }
            }
        }
    }
    Ok(std::array::from_fn(|index| (!ambiguous[index]).then_some(found[index]).flatten()))
}

fn native_dual_sim_sections(
    b: &[u8],
    mapping: Mapping,
    image_addr: u64,
    patch: NativeDualSimPatch,
) -> Result<Vec<(u64, u64)>> {
    let map_end = mapping
        .foff
        .checked_add(mapping.size)
        .filter(|end| *end <= b.len() as u64)
        .ok_or_else(|| errorf!("cache mapping is outside its file"))?;
    if image_addr < mapping.addr || image_addr >= mapping.addr.saturating_add(mapping.size) {
        return Ok(Vec::new());
    }
    let header = mapping
        .foff
        .checked_add(image_addr - mapping.addr)
        .and_then(|offset| usize::try_from(offset).ok())
        .ok_or_else(|| errorf!("dyld image header offset overflow"))?;
    if header.checked_add(32).map_or(true, |end| end as u64 > map_end)
        || u32_le(b, header) != MACH_MAGIC_64
        || u32_le(b, header + 4) != CPU_TYPE_ARM64
    {
        return Err(errorf!("{} dyld image header is invalid", patch.label()));
    }
    let command_count = u32_le(b, header + 16) as usize;
    let commands_size = u32_le(b, header + 20) as usize;
    let commands_end = header
        .checked_add(32)
        .and_then(|at| at.checked_add(commands_size))
        .filter(|end| *end as u64 <= map_end)
        .ok_or_else(|| errorf!("{} Mach-O commands are out of range", patch.label()))?;
    let mut commands = Vec::new();
    let mut command = header + 32;
    for _ in 0..command_count {
        if command.checked_add(8).map_or(true, |end| end > commands_end) {
            return Err(errorf!("{} Mach-O command table is malformed", patch.label()));
        }
        let size = u64::from(u32_le(b, command + 4));
        if size < 8 || command as u64 + size > commands_end as u64 {
            return Err(errorf!("{} Mach-O command size is malformed", patch.label()));
        }
        commands.push([command as u64, u64::from(u32_le(b, command)), size]);
        command += size as usize;
    }
    let embedded_name = install_name(b, &commands);
    if !embedded_name.is_empty() && !patch.image_name_matches(&embedded_name) {
        return Err(errorf!("dyld image metadata and Mach-O identity disagree for {}", patch.label()));
    }

    let mut sections = Vec::new();
    for &[lc, cmd, size] in &commands {
        if cmd != u64::from(LC_SEGMENT_64) || size < 72 {
            continue;
        }
        let lc = lc as usize;
        let segment_vm = u64_le(b, lc + 24);
        let segment_size = u64_le(b, lc + 32);
        let executable = u32_le(b, lc + 60) & 4 != 0;
        let section_count = u32_le(b, lc + 64) as usize;
        let mut section = lc + 72;
        for _ in 0..section_count {
            if section.checked_add(80).map_or(true, |end| end as u64 > lc as u64 + size) {
                return Err(errorf!("malformed {} section table", patch.label()));
            }
            let address = u64_le(b, section + 32);
            let section_size = u64_le(b, section + 40);
            let flags = u32_le(b, section + 64);
            let segment_offset = address.checked_sub(segment_vm);
            if executable
                && flags & (SECT_INSTR_PURE | SECT_INSTR_SOME) != 0
                && segment_offset.is_some_and(|offset| offset <= segment_size && section_size <= segment_size - offset)
            {
                sections.push((address, section_size));
            }
            section += 80;
        }
    }
    Ok(sections)
}

fn native_dual_sim_sites(root: &Path) -> Result<[Option<NativeDualSimSite>; 2]> {
    let patches = [NativeDualSimPatch::CoreTelephony, NativeDualSimPatch::SystemStatus];
    let mut found: [Option<NativeDualSimSite>; 2] = [None, None];
    let mut ambiguous = [false; 2];

    for cache_dir in native_dual_sim_cache_dirs(root)? {
        let main = cache_dir.join("dyld_shared_cache_arm64e");
        let main_file = fs::File::open(&main).map_err(path_err("open", &main))?;
        // SAFETY: read-only mapping of the regular main dyld cache.
        let main_map = unsafe { Mmap::map(&main_file) }.map_err(path_err("mmap", &main))?;
        if !main_map.starts_with(b"dyld_v1") || main_map.len() < 0x68 {
            return Err(errorf!("{} is not a dyld shared cache", main.display()));
        }
        let uuid = hex(&main_map[0x58..0x68]);
        let image_addrs = cache_image_addresses::<2>(&main_map, |index, name| patches[index].image_name_matches(name))?;
        if image_addrs.iter().all(Option::is_none) {
            continue;
        }

        let cache_files = glob_cache_files(&cache_dir)?
            .into_iter()
            .filter(|path| path.file_name().and_then(|s| s.to_str()).is_some_and(is_cache_file_name))
            .collect::<Vec<_>>();
        let mut file_mappings = Vec::with_capacity(cache_files.len());
        let mut sections: [Option<Vec<(u64, u64)>>; 2] = [None, None];

        // Find both image headers while each cache file is mapped only once.
        for path in cache_files {
            let metadata = fs::symlink_metadata(&path).map_err(path_err("lstat", &path))?;
            if !metadata.file_type().is_file() {
                return Err(errorf!("{} is not a regular dyld cache file", path.display()));
            }
            let file = fs::File::open(&path).map_err(path_err("open", &path))?;
            // SAFETY: read-only mapping of this regular dyld cache file.
            let mapped = unsafe { Mmap::map(&file) }.map_err(path_err("mmap", &path))?;
            let mappings = plain_mappings(&mapped)?;
            for patch in patches {
                let index = patch.index();
                let Some(image_addr) = image_addrs[index] else {
                    continue;
                };
                if sections[index].is_some() {
                    continue;
                }
                for mapping in &mappings {
                    let mapping_end = mapping
                        .addr
                        .checked_add(mapping.size)
                        .ok_or_else(|| errorf!("cache mapping address overflow"))?;
                    if image_addr >= mapping.addr && image_addr < mapping_end {
                        sections[index] = Some(native_dual_sim_sections(&mapped, *mapping, image_addr, patch)?);
                        break;
                    }
                }
            }
            file_mappings.push((path, mappings));
        }

        // Only cache files containing executable sections need to be mapped again.
        for (path, mappings) in &file_mappings {
            let relevant = patches.iter().any(|patch| {
                sections[patch.index()].as_ref().is_some_and(|sections| {
                    sections.iter().any(|&(address, size)| {
                        address.checked_add(size).is_some_and(|end| {
                            mappings.iter().any(|mapping| {
                                mapping.addr <= address
                                    && mapping.addr.checked_add(mapping.size).is_some_and(|map_end| end <= map_end)
                            })
                        })
                    })
                })
            });
            if !relevant {
                continue;
            }
            let file = fs::File::open(path).map_err(path_err("open", path))?;
            // SAFETY: read-only mapping of this regular dyld cache file.
            let mapped = unsafe { Mmap::map(&file) }.map_err(path_err("mmap", path))?;
            for patch in patches {
                let index = patch.index();
                if ambiguous[index] {
                    continue;
                }
                let Some(sections) = sections[index].as_ref() else {
                    continue;
                };
                for &(section_addr, section_size) in sections {
                    let section_end = section_addr
                        .checked_add(section_size)
                        .ok_or_else(|| errorf!("{} executable section address overflow", patch.label()))?;
                    let Some(mapping) = mappings.iter().find(|mapping| {
                        mapping.addr <= section_addr
                            && mapping.addr.checked_add(mapping.size).is_some_and(|end| section_end <= end)
                    }) else {
                        continue;
                    };
                    let start = mapping
                        .foff
                        .checked_add(section_addr - mapping.addr)
                        .and_then(|offset| usize::try_from(offset).ok())
                        .ok_or_else(|| errorf!("cache section file offset overflow"))?;
                    let end = start
                        .checked_add(usize::try_from(section_size).map_err(|_| errorf!("cache section size overflow"))?)
                        .filter(|end| *end <= mapped.len())
                        .ok_or_else(|| errorf!("{} executable section is outside its cache file", patch.label()))?;
                    let context = match patch {
                        NativeDualSimPatch::CoreTelephony => 20,
                        NativeDualSimPatch::SystemStatus => 16,
                    };
                    let mut offset = start.saturating_add(context);
                    while offset
                        .checked_add(4 + patch.trailing_bytes())
                        .is_some_and(|signature_end| signature_end <= end)
                    {
                        if patch.matches(&mapped, offset) {
                            let address = section_addr
                                .checked_add((offset - start) as u64)
                                .ok_or_else(|| errorf!("native dual-SIM address overflow"))?;
                            if found[index].is_some() {
                                ambiguous[index] = true;
                                found[index] = None;
                                break;
                            }
                            found[index] = Some(NativeDualSimSite {
                                cache_dir: cache_dir.clone(),
                                file: path.clone(),
                                offset,
                                address,
                                uuid: uuid.clone(),
                            });
                        }
                        offset += 4;
                    }
                }
            }
        }
    }

    for index in 0..found.len() {
        if ambiguous[index] {
            found[index] = None;
        }
    }
    Ok(found)
}

fn native_dual_sim_word(site: &NativeDualSimSite) -> Result<u32> {
    let file = fs::File::open(&site.file).map_err(path_err("open", &site.file))?;
    // SAFETY: read-only mapping of the regular cache file found above.
    let mapped = unsafe { Mmap::map(&file) }.map_err(path_err("mmap", &site.file))?;
    if site.offset.checked_add(4).map_or(true, |end| end > mapped.len()) {
        return Err(errorf!("native dual-SIM patch is outside {}", site.file.display()));
    }
    Ok(u32_le(&mapped, site.offset))
}

fn native_dual_sim_marker(site: &NativeDualSimSite, patch: NativeDualSimPatch) -> Result<Option<V54DualSimMarker>> {
    let path = site.cache_dir.join(patch.marker());
    let contents = match fs::symlink_metadata(&path) {
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(path_err("lstat", &path)(err)),
        Ok(metadata) if !metadata.file_type().is_file() => {
            return Err(errorf!("{} is not a regular patch marker", path.display()));
        }
        Ok(_) => fs::read(&path).map_err(path_err("read", &path))?,
    };
    let prefix = native_dual_sim_marker_prefix(patch, site);
    if let Some(fields) = contents.strip_prefix(prefix.as_slice()) {
        return v54_patch_marker_fields(fields, &path, false).map(Some);
    }

    let mut legacy_prefix = match patch {
        NativeDualSimPatch::CoreTelephony => b"oneios native cellular dual-sim patch v1\n".to_vec(),
        NativeDualSimPatch::SystemStatus => b"oneios native cellular status dual-sim patch v1\n".to_vec(),
    };
    legacy_prefix.extend_from_slice(
        format!(
            "uuid {}\naddress {:x}\noriginal {:08x}\npatched {:08x}\nmode ",
            patch.legacy_uuid(),
            patch.legacy_address(),
            patch.original(),
            patch.patched()
        )
        .as_bytes(),
    );
    let fields = contents
        .strip_prefix(legacy_prefix.as_slice())
        .ok_or_else(|| errorf!("{} is not a recognized OneiOS native cellular marker", path.display()))?;
    let word = native_dual_sim_word(site)?;
    if site.uuid != patch.legacy_uuid()
        || site.address != patch.legacy_address()
        || (word != patch.original() && word != patch.patched())
    {
        return Err(errorf!("{} does not own the current native cellular patch site", path.display()));
    }
    v54_patch_marker_fields(fields, &path, true).map(Some)
}

fn native_dual_sim_current_at(
    site: &NativeDualSimSite,
    patch: NativeDualSimPatch,
    owner: Option<V54DualSimMarker>,
    enabled: bool,
) -> Result<bool> {
    let word = native_dual_sim_word(site)?;
    let mode = stat(&site.file)?.permissions().mode() & 0o777;
    match (enabled, owner, word) {
        (true, Some(marker), word) if word == patch.patched() => {
            Ok(marker.applied && !marker.legacy && marker.mode == mode)
        }
        (false, None, word) if word == patch.original() => Ok(true),
        (true, Some(_), word) | (true, None, word) if word == patch.original() => Ok(false),
        (false, Some(_), word) if word == patch.patched() || word == patch.original() => Ok(false),
        (_, None, word) if word == patch.patched() => {
            Err(errorf!("unowned native dual-SIM patch at {:#x}", site.address))
        }
        (_, _, word) => Err(errorf!("unexpected {} instruction {word:#010x}", patch.label())),
    }
}

fn sync_native_dual_sim_patch(
    site: &NativeDualSimSite,
    patch: NativeDualSimPatch,
    owner: Option<V54DualSimMarker>,
    enabled: bool,
) -> Result<()> {
    let word = native_dual_sim_word(site)?;
    let marker = site.cache_dir.join(patch.marker());
    let marker_prefix = native_dual_sim_marker_prefix(patch, site);
    if enabled {
        if word == patch.patched() && owner.is_none() {
            return Err(errorf!("unowned native dual-SIM patch at {:#x}", site.address));
        }
        if let Some(owner) = owner {
            let mode = stat(&site.file)?.permissions().mode() & 0o777;
            if word == patch.patched() && owner.applied && !owner.legacy && owner.mode == mode {
                return Ok(());
            }
            if mode != owner.mode {
                chmod(&site.file, owner.mode)?;
            }
            map_file(&site.file, |mapped| {
                if u32_le(mapped, site.offset) != patch.original() && u32_le(mapped, site.offset) != patch.patched() {
                    return Err(errorf!("unexpected {} instruction", patch.label()));
                }
                put_u32_le(mapped, site.offset, patch.patched());
                Ok(())
            })?;
            fs::File::open(&site.file).and_then(|file| file.sync_all()).map_err(path_err("sync", &site.file))?;
            write_file_atomic(&marker, &v54_patch_marker_contents(&marker_prefix, owner.mode, true))
        } else {
            let mode = stat(&site.file)?.permissions().mode() & 0o777;
            write_file_atomic(&marker, &v54_patch_marker_contents(&marker_prefix, mode, false))?;
            map_file(&site.file, |mapped| {
                if u32_le(mapped, site.offset) != patch.original() {
                    return Err(errorf!("unexpected {} instruction", patch.label()));
                }
                put_u32_le(mapped, site.offset, patch.patched());
                Ok(())
            })?;
            fs::File::open(&site.file).and_then(|file| file.sync_all()).map_err(path_err("sync", &site.file))?;
            write_file_atomic(&marker, &v54_patch_marker_contents(&marker_prefix, mode, true))
        }
    } else if let Some(owner) = owner {
        if stat(&site.file)?.permissions().mode() & 0o777 != owner.mode {
            chmod(&site.file, owner.mode)?;
        }
        if word == patch.patched() {
            map_file(&site.file, |mapped| {
                if u32_le(mapped, site.offset) != patch.patched() {
                    return Err(errorf!("native dual-SIM instruction changed during restore"));
                }
                put_u32_le(mapped, site.offset, patch.original());
                Ok(())
            })?;
            fs::File::open(&site.file).and_then(|file| file.sync_all()).map_err(path_err("sync", &site.file))?;
        } else if word != patch.original() {
            return Err(errorf!("unexpected {} instruction {word:#010x}", patch.label()));
        }
        fs::remove_file(&marker).map_err(path_err("remove", &marker))
    } else if word == patch.original() {
        Ok(())
    } else {
        Err(errorf!("unowned native dual-SIM patch at {:#x}", site.address))
    }
}

/// Synchronize the verified CoreTelephony and SystemStatus method adaptations.
/// Returns false when the optional signature adaptation is unsupported; unknown
/// code is never modified and does not block otherwise-valid guest preparation.
fn native_dual_sim_marker_present(root: &Path, patch: NativeDualSimPatch) -> Result<bool> {
    for cache_dir in native_dual_sim_cache_dirs(root)? {
        let marker = cache_dir.join(patch.marker());
        match fs::symlink_metadata(&marker) {
            Ok(_) => return Ok(true),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => return Err(path_err("lstat", &marker)(err)),
        }
    }
    Ok(false)
}

pub fn sync_v54_native_cellular_dual_sim_patch(root: &Path, enabled: bool) -> Result<bool> {
    let patches = [NativeDualSimPatch::CoreTelephony, NativeDualSimPatch::SystemStatus];
    let sites = native_dual_sim_sites(root)?;
    if !enabled {
        for patch in patches.into_iter().rev() {
            if let Some(site) = sites[patch.index()].as_ref() {
                if let Some(owner) = native_dual_sim_marker(site, patch)? {
                    sync_native_dual_sim_patch(site, patch, Some(owner), false)?;
                }
            } else if native_dual_sim_marker_present(root, patch)? {
                return Err(errorf!("owned {} patch has no verified method signature", patch.label()));
            }
        }
        return Ok(true);
    }

    let mut supported = true;
    let mut owners = [None, None];
    for patch in patches {
        let Some(site) = sites[patch.index()].as_ref() else {
            if native_dual_sim_marker_present(root, patch)? {
                return Err(errorf!("owned {} patch has no verified method signature", patch.label()));
            }
            supported = false;
            continue;
        };
        let owner = native_dual_sim_marker(site, patch)?;
        let word = native_dual_sim_word(site)?;
        if (owner.is_none() && word != patch.original())
            || (owner.is_some() && word != patch.original() && word != patch.patched())
        {
            return Err(errorf!("unexpected {} patch state", patch.label()));
        }
        owners[patch.index()] = owner;
    }
    if !supported {
        for patch in patches.into_iter().rev() {
            if let (Some(site), Some(owner)) = (sites[patch.index()].as_ref(), owners[patch.index()]) {
                sync_native_dual_sim_patch(site, patch, Some(owner), false)?;
            }
        }
        return Ok(false);
    }
    for patch in patches {
        let site = sites[patch.index()].as_ref().expect("supported patch has a verified site");
        sync_native_dual_sim_patch(site, patch, owners[patch.index()], true)?;
    }
    Ok(true)
}

pub fn v54_native_cellular_dual_sim_patch_is_current(root: &Path, enabled: bool) -> Result<bool> {
    let patches = [NativeDualSimPatch::CoreTelephony, NativeDualSimPatch::SystemStatus];
    let sites = native_dual_sim_sites(root)?;
    if enabled && sites.iter().any(Option::is_none) {
        for patch in patches {
            if native_dual_sim_marker_present(root, patch)? {
                return Err(errorf!("owned native dual-SIM patch has no verified method signature"));
            }
        }
        // This read-only eligibility check is part of prepare-v54 --check's
        // single-line status protocol (stdout + stderr). The installer
        // reports an unsupported adaptation when it actually syncs the kit.
        return Ok(true);
    }
    for patch in patches {
        let Some(site) = sites[patch.index()].as_ref() else {
            if native_dual_sim_marker_present(root, patch)? {
                return Err(errorf!("owned {} patch has no verified method signature", patch.label()));
            }
            continue;
        };
        let owner = native_dual_sim_marker(site, patch)?;
        if !enabled && owner.is_none() {
            continue;
        }
        if !native_dual_sim_current_at(site, patch, owner, enabled)? {
            return Ok(false);
        }
    }
    Ok(true)
}

fn patch_cache_with(dir: &Path, ctx: PatchContext) -> Result<()> {
    let all = glob_cache_files(dir)?;
    let mut applied = 0;
    for p in all {
        let base = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if !is_cache_file_name(&base) {
            continue;
        }
        map_file(&p, |b| {
            if !b.starts_with(b"dyld_v1") {
                return Ok(());
            }
            applied += ctx.apply_code_patches(b)?;
            Ok(())
        })
        .map_err(|err| err.wrap(base))?;
    }
    if !ctx.d27_patches.is_empty() && applied != ctx.patches.len() + ctx.d27_patches.len() {
        return Err(errorf!("incomplete D27 shared cache patch set"));
    }
    ctx.save_restore_files(dir)
}

/// Refresh the stopped D27 guest only when its exact cache is installed.
pub(crate) fn refresh_d27_cache_patches(root: &Path) -> Result<()> {
    let state = root.join("System/Library/Caches/idroid");
    let stamp = state.join("cache-patches.version");
    for rel in ["private/preboot/Cryptexes/OS/System/Library/Caches/com.apple.dyld", crate::install::IOS_CACHE_DIR] {
        let Some(dir) = crate::identity::real_dir(root, rel) else { continue };
        if !dir.join("dyld_shared_cache_arm64e").symlink_metadata().is_ok_and(|m| m.is_file()) {
            continue;
        }
        let ctx = PatchContext::select_code_patches(&dir);
        if ctx.d27_patches.is_empty() {
            return Ok(());
        }
        crate::install::mkdir_in_root(root, &state)?;
        if stamp.symlink_metadata().is_ok_and(|m| m.is_file())
            && read_file(&stamp)? == D27_CACHE_PATCH_VERSION.as_bytes()
        {
            return Ok(());
        }
        patch_cache_with(&dir, ctx)?;
        return write_file_atomic(stamp, D27_CACHE_PATCH_VERSION.as_bytes());
    }
    Ok(())
}

const WATCH_CACHE_PATCH_VERSION: &str = "2\n"; // 1: the empty face gallery; 2: appsRestoreFile

pub fn refresh_watch_cache_patches(root: &Path) -> Result<()> {
    if !crate::launchd::is_watch(root) {
        return Ok(());
    }
    let dir = root.join("System/Library/Caches/com.apple.dyld");
    if !exists(dir.join("dyld_shared_cache_arm64e")) {
        return Ok(()); // no cache yet: an install prepares it with this list
    }
    let stamp = root.join("System/Library/Caches/idroid/cache-patches.version");
    if let Ok(b) = read_file(&stamp) {
        if b == WATCH_CACHE_PATCH_VERSION.as_bytes() {
            return Ok(());
        }
    }
    patch_cache(&dir)?;
    if let Some(parent) = stamp.parent() {
        mkdir_all(parent, 0o755)?;
    }
    write_file_atomic(stamp, WATCH_CACHE_PATCH_VERSION.as_bytes())
}

// mac-1: libmalloc fallback; mac-2: .resolve/33, umask perms, 8-bit FB, LaunchAgents prune;
// mac-3: display/cursor prefs; mac-4: admin group darwin; mac-5: native-size CoreUI symbols.
// mac-6: opacity of vibrant text in inactive windows.
// mac-7: reduce BluetoothAudio controller retries while bluetoothd is pruned.
pub(crate) const MAC_CACHE_PATCH_VERSION: &str = "mac-7\n";

const MAC_ICON_RETRY: &str = "System/Library/Caches/idroid/mac-icon-index-retry.json";

fn icon_index_identity(relative: &str, info: &fs::Metadata) -> serde_json::Value {
    serde_json::json!({
        "path": relative, "dev": info.dev(), "ino": info.ino(), "size": info.len(),
        "mtime": info.mtime().saturating_mul(1_000_000_000).saturating_add(info.mtime_nsec()),
    })
}

/// Discover only regular IconServices indexes in the guest. Paths from retry
/// state are never used for filesystem access, even if the state is corrupt.
fn mac_icon_indexes(root: &Path) -> Result<Vec<(PathBuf, serde_json::Value)>> {
    let mut indexes = Vec::new();
    let Some(folders) = crate::identity::real_dir(root, "private/var/folders") else {
        return Ok(indexes);
    };
    for bucket in fs::read_dir(&folders).map_err(path_err("open", &folders))? {
        let bucket = bucket.map_err(path_err("readdir", &folders))?;
        if !bucket.file_name().to_str().is_some_and(|s| s.chars().count() == 2)
            || !bucket.file_type().is_ok_and(|ty| ty.is_dir())
        {
            continue;
        }
        let path = bucket.path();
        for sub in fs::read_dir(&path).map_err(path_err("open", &path))? {
            let sub = sub.map_err(path_err("readdir", &path))?;
            let Some(dir) = crate::identity::real_dir(&sub.path(), "C/com.apple.iconservices") else { continue };
            let index = dir.join("store.index");
            let Some(rel) = index.strip_prefix(root).ok().and_then(Path::to_str) else { continue };
            match index.symlink_metadata() {
                Ok(info) if info.is_file() => {
                    let identity = icon_index_identity(rel, &info);
                    indexes.push((index, identity));
                }
                Ok(_) => (),
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => (),
                Err(err) => return Err(path_err("lstat", &index)(err)),
            }
        }
    }
    Ok(indexes)
}

fn write_icon_retries(state: &Path, pending: &[serde_json::Value]) -> Result<()> {
    if pending.is_empty() {
        return match fs::remove_file(state) {
            Ok(()) => Ok(()),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(err) => Err(path_err("unlink", state)(err)),
        };
    }
    mkdir_all(state.parent().unwrap(), 0o755)?;
    let bytes = serde_json::to_vec(pending).map_err(|e| errorf!("icon index retry state: {e}"))?;
    write_file_atomic(state, &bytes)
}

/// After the glyph upgrade, retry only an index that still has the same
/// path, device, inode, size and modification time as the failed removal.
fn refresh_mac_icon_indexes(root: &Path, discover: bool) -> Result<()> {
    let state = root.join(MAC_ICON_RETRY);
    let saved = match state.symlink_metadata() {
        Ok(info) if info.is_file() => read_file(&state).and_then(|raw| {
            serde_json::from_slice::<Vec<serde_json::Value>>(&raw).map_err(|e| errorf!("icon index retry state: {e}"))
        }),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound && !discover => return Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(err) => Err(path_err("lstat", &state)(err)),
        Ok(_) => Err(errorf!("{}: not an icon retry file", state.display())),
    };
    let mut failure = None;
    let saved = match saved {
        Ok(items) => items,
        Err(err) if !discover => return Err(err),
        Err(err) => {
            failure = Some(err);
            Vec::new()
        }
    };
    let mut indexes = mac_icon_indexes(root)?;
    indexes.retain(|(_, id)| match saved.iter().find(|old| old["path"] == id["path"]) {
        Some(old) => old == id,
        None => discover,
    });
    // Snapshot before unlink. If persisting the state fails, still invalidate
    // stale indexes this time and let the cache stamp advance.
    if discover {
        let pending: Vec<_> = indexes.iter().map(|(_, id)| id.clone()).collect();
        if let Err(err) = write_icon_retries(&state, &pending) {
            failure.get_or_insert(err);
        }
    }
    let mut pending = Vec::new();
    for (path, id) in indexes {
        if let Err(err) = fs::remove_file(&path) {
            if err.kind() != std::io::ErrorKind::NotFound {
                failure.get_or_insert_with(|| path_err("unlink", &path)(err));
                pending.push(id);
            }
        }
    }
    write_icon_retries(&state, &pending)?;
    failure.map_or(Ok(()), Err)
}

/// Drop only generated IconServices indexes after the native-size glyph fix.
pub fn clear_mac_icon_indexes(root: &Path) -> Result<()> {
    refresh_mac_icon_indexes(root, true)
}

pub fn refresh_mac_cache_patches(root: &Path) -> Result<()> {
    if !crate::launchd::is_mac(root) {
        return Ok(());
    }
    let mut dir = None;
    for rel in ["System/Volumes/Preboot/Cryptexes/OS/System/Library/dyld", "System/Library/dyld"] {
        let cand = root.join(rel);
        if exists(cand.join("dyld_shared_cache_arm64e")) {
            dir = Some(cand);
            break;
        }
    }
    let Some(dir) = dir else {
        return Ok(());
    };
    let stamp = root.join("System/Library/Caches/idroid/cache-patches.version");
    let previous = read_file(&stamp).unwrap_or_default();
    if previous == MAC_CACHE_PATCH_VERSION.as_bytes() {
        if let Err(err) = refresh_mac_icon_indexes(root, false) {
            eprintln!("fwprep: cannot retry macOS icon indexes: {err}");
        }
        return Ok(());
    }
    let ctx = PatchContext::select_code_patches(&dir);
    let has_glyph_fix = ctx.patches.iter().any(|p| p.addr == MAC_NATIVE_GLYPH_ADDR);
    patch_cache_with(&dir, ctx)?;
    // mac-4 already has the data repairs. Later code-only upgrades need not
    // rewrite preferences or rebuild the launchd directories a second time.
    if !matches!(previous.as_slice(), b"mac-4\n" | b"mac-5\n" | b"mac-6\n") {
        crate::macos::repair_macos_data(root)?;
    }
    if matches!(previous.as_slice(), b"" | b"mac-1\n" | b"mac-2\n" | b"mac-3\n" | b"mac-4\n") && has_glyph_fix {
        if let Err(err) = clear_mac_icon_indexes(root) {
            eprintln!("fwprep: cannot refresh macOS icon indexes: {err}");
        }
    } else if matches!(previous.as_slice(), b"mac-5\n" | b"mac-6\n") {
        if let Err(err) = refresh_mac_icon_indexes(root, false) {
            eprintln!("fwprep: cannot retry macOS icon indexes: {err}");
        }
    }
    if let Some(parent) = stamp.parent() {
        mkdir_all(parent, 0o755)?;
    }
    write_file_atomic(stamp, MAC_CACHE_PATCH_VERSION.as_bytes())
}

/// clone_cache puts the firmware's cache files from src into dir, as clones where the file
/// system has them (APFS), for prepare_cache to prepare.
pub fn clone_cache(src: &Path, dir: &Path) -> Result<()> {
    if dir.as_os_str().is_empty() {
        return Err(errorf!("missing cache destination directory"));
    }
    let all = glob_cache_files(src)?;
    if all.is_empty() {
        return Err(errorf!("no dyld_shared_cache_arm64e* in {}", src.display()));
    }
    mkdir_all(dir, 0o755)?;
    // Different spelling, symlinks and bind mounts can all name the source.
    // Compare the directories before unlinking even the first destination.
    let from = stat(src)?;
    let dest = stat(dir)?;
    if (from.dev(), from.ino()) == (dest.dev(), dest.ino()) {
        return Err(errorf!("cache -from requires a separate destination directory"));
    }
    for p in all {
        let Some(base) = p.file_name() else {
            continue;
        };
        let base_str = base.to_string_lossy();
        if !is_cache_file_name(&base_str) {
            continue;
        }
        let to = dir.join(base);
        if let Err(err) = fs::remove_file(&to) {
            if err.kind() != std::io::ErrorKind::NotFound {
                return Err(path_err("remove", &to)(err));
            }
        }
        if cfg!(target_os = "macos")
            && Command::new("cp").arg("-c").arg(&p).arg(&to).status().is_ok_and(|s| s.success())
        {
            continue;
        }
        copy_file(&p, &to)?;
    }
    Ok(())
}

pub fn cache_cmd(args: &[String]) -> Result<()> {
    let mut fl = FlagSet::new("cache");
    fl.string("from", "", "the firmware's cache directory, copied into DIR first (DIR is otherwise prepared in place)");
    fl.bool("patch-only", false, "only the code patches, in a prepared DIR");
    let mut o = host_options();
    fl.bool("ldar", o.ldar, "rewrite LDAPR to LDAR, for a device without RCpc (the default on such a device)");
    fl.bool(
        "nopauth",
        o.no_pauth,
        "rewrite XPACI and the stubs' BRAA, for a device without PAuth (the default on such a device)",
    );
    fl.bool(
        "nolse2",
        o.no_lse2,
        "guard objc_msgSend against torn 16-byte reads, for a device without LSE2 (the default on such a device)",
    );
    fl.parse(args)?;
    let from = fl.get_str("from");
    let patch_only = fl.get_bool("patch-only");
    o.ldar = fl.get_bool("ldar");
    o.no_pauth = fl.get_bool("nopauth");
    o.no_lse2 = fl.get_bool("nolse2");
    if fl.narg() != 1 || (!from.is_empty() && patch_only) {
        return Err(Error::Usage);
    }
    let dir_arg = fl.arg(0);
    let dir = Path::new(&dir_arg);
    if patch_only {
        return patch_cache(dir);
    }
    if !from.is_empty() {
        clone_cache(Path::new(&from), dir)?;
    }
    prepare_cache(dir, o, |done, total| println!("progress {done} {total}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::util::testutil::TempDir;
    use crate::util::write_file;

    #[test]
    fn writable_cache_mapping_refuses_a_symlink() {
        let tmp = TempDir::new();
        let original = tmp.join("original");
        let link = tmp.join("cache");
        fs::write(&original, [0; 512]).unwrap();
        chmod(&original, 0o444).unwrap();
        std::os::unix::fs::symlink(&original, &link).unwrap();
        assert!(map_file(&link, |_| panic!("mapped the link target")).is_err());
        assert_eq!(stat(&original).unwrap().permissions().mode() & 0o777, 0o444);
    }

    #[test]
    fn clone_cache_never_unlinks_the_source_through_an_alias() {
        let tmp = TempDir::new();
        let source = tmp.join("cache[1]");
        let alias = tmp.join("alias");
        let dest = tmp.join("copy");
        fs::create_dir(&source).unwrap();
        std::os::unix::fs::symlink(&source, &alias).unwrap();
        let name = "dyld_shared_cache_arm64e";
        fs::write(source.join(name), b"original").unwrap();
        for path in [&source, &alias, &source.join("."), Path::new("")] {
            assert!(clone_cache(&source, path).is_err());
            assert_eq!(fs::read(source.join(name)).unwrap(), b"original");
        }
        fs::create_dir_all(dest.join(name)).unwrap();
        assert!(clone_cache(&source, &dest).is_err());
        fs::remove_dir(dest.join(name)).unwrap();
        fs::hard_link(source.join(name), dest.join(name)).unwrap();
        clone_cache(&source, &dest).unwrap();
        assert_eq!(fs::read(dest.join(name)).unwrap(), b"original");
        fs::write(dest.join(name), b"patched").unwrap();
        assert_eq!(fs::read(source.join(name)).unwrap(), b"original");
    }

    #[test]
    fn slide_v5_stays_inside_its_mapping_and_slide_table() {
        // Both mappings and extra table bytes are inside the file. The first
        // mapping must never treat any of those neighbouring bytes as its own.
        let m = Mapping { foff: 32, size: 16, sfoff: 0, sfsize: 26, ..Mapping::default() };
        let mut file = [0u8; 80];
        put_u32_le(&mut file, 0, 5);
        put_u32_le(&mut file, 4, 16);
        put_u32_le(&mut file, 8, 1);
        put_u64_le(&mut file, 16, 0x1000);
        put_u64_le(&mut file, 32, (1 << 52) | 5);
        put_u64_le(&mut file, 40, (1 << 63) | 12);
        file[48..].fill(0xff);
        let mut valid = file;
        assert_eq!(apply_slide_v5(&mut valid, m).unwrap(), 2);
        assert_eq!(u64_le(&valid, 32), 0x1005);
        assert_eq!(u64_le(&valid, 40), 0x100c);
        for (field, value) in [(4, 0), (8, 2), (24, 9), (24, 16)] {
            let mut bad = file;
            put_u32_le(&mut bad, field, value);
            let before = bad;
            assert!(apply_slide_v5(&mut bad, m).is_err());
            assert_eq!(bad, before);
        }
        let mut jumped = file;
        put_u64_le(&mut jumped, 32, 2 << 52);
        assert!(apply_slide_v5(&mut jumped, m).is_err());
        assert_eq!(jumped[48..], file[48..]);
        let mut page = file;
        put_u32_le(&mut page, 8, 2);
        put_u32_le(&mut page, 24, u32::from(PAGE_ATTR_NO_REBASE));
        assert!(apply_slide_v5(&mut page, Mapping { sfsize: 28, ..m }).is_err());
        assert_eq!(page[32..], file[32..]);
    }

    // Encodings from the assembler (clang -arch arm64e).
    const PAUTH_CASES: &[(&str, u32, u32)] = &[
        ("retab", 0xd65f_0fff, 0xd65f_03c0),
        ("retaa", 0xd65f_0bff, 0xd65f_03c0),
        ("braa x9, x13 -> br x9", 0xd71f_092d, 0xd61f_0120),
        ("blrab x1, x2 -> blr x1", 0xd73f_0c22, 0xd63f_0020),
        ("braaz x3 -> br x3", 0xd61f_087f, 0xd61f_0060),
        ("blrabz x4 -> blr x4", 0xd63f_0c9f, 0xd63f_0080),
        ("pacia x9, x13", 0xdac1_01a9, INSN_NOP),
        ("autdb x1, x2", 0xdac1_1c41, INSN_NOP),
        ("paciza x5", 0xdac1_23e5, INSN_NOP),
        ("autdzb x6", 0xdac1_3fe6, INSN_NOP),
        ("ldraa x0, [x1, #8] -> ldr", 0xf820_1420, 0xf940_0420),
        ("ldrab x2, [sp, #4088] -> ldr", 0xf8bf_f7e2, 0xf947_ffe2),
        ("ldraa x0, [x1, #-8] -> ldur", 0xf87f_f420, 0xf85f_8020),
        ("ldrab x0, [sp, #-256] -> ldur", 0xf8fe_07e0, 0xf850_03e0),
        ("ldraa x0, [x1, #-264]: no LDR takes it", 0xf87d_f420, 0),
        ("ldraa x0, [x1, #-4096]: no LDR takes it", 0xf860_0420, 0),
        ("ldraa x0, [x1, #8]! -> ldr pre-index", 0xf820_1c20, 0xf840_8c20),
        ("ldraa x0, [x1, #-256]! -> ldr pre-index", 0xf87e_0c20, 0xf850_0c20),
        ("ldraa x0, [x1, #248]! -> ldr pre-index", 0xf821_fc20, 0xf84f_8c20),
        ("ldraa x0, [x1, #256]!: no LDR takes it", 0xf822_0c20, 0),
        ("xpacd x17", 0xdac1_47f1, INSN_NOP),
        ("xpaci x0: left (Options.NoPauth)", 0xdac1_43e0, 0),
        ("pacga x0, x1, x2: left", 0x9ac2_3020, 0),
        ("fjcvtzs w0, d1: left", 0x1e7e_0020, 0),
        ("pacibsp: a hint, left", 0xd503_237f, 0),
        ("ret", 0xd65f_03c0, 0),
    ];

    #[test]
    fn test_plain_pauth() {
        for &(name, input, want) in PAUTH_CASES {
            let got = plain_pauth(input);
            assert_eq!(got, want, "{name}: {input:#010x} -> {got:#010x}, want {want:#010x}");
        }
    }

    // One image in an executable mapping, named `name` (LC_ID_DYLIB): a retab and a pacia in its
    // __text, data that looks like a pacia in its __const.
    fn pauth_image(name: &str) -> (Vec<u8>, Mapping) {
        const BASE: u64 = 0x1_8000_0000;
        const FOFF: usize = 0x4000;
        let mut b = vec![0u8; FOFF + 0x3000];
        const SEG_SIZE: usize = 72 + 2 * 80;
        const ID_SIZE: usize = 24 + 64;
        let h = FOFF;
        put_u32_le(&mut b, h, MACH_MAGIC_64);
        put_u32_le(&mut b, h + 4, CPU_TYPE_ARM64);
        put_u32_le(&mut b, h + 16, 2); // ncmds
        put_u32_le(&mut b, h + 20, (SEG_SIZE + ID_SIZE) as u32);
        let lc = h + 32;
        put_u32_le(&mut b, lc, LC_SEGMENT_64);
        put_u32_le(&mut b, lc + 4, SEG_SIZE as u32);
        b[lc + 8..lc + 8 + 6].copy_from_slice(b"__TEXT");
        put_u32_le(&mut b, lc + 64, 2); // nsects
        let mut sect = |s: usize, sname: &[u8], addr: u64, size: u64, flags: u32| {
            b[s..s + sname.len()].copy_from_slice(sname);
            b[s + 16..s + 16 + 6].copy_from_slice(b"__TEXT");
            put_u64_le(&mut b, s + 32, addr);
            put_u64_le(&mut b, s + 40, size);
            put_u32_le(&mut b, s + 64, flags);
        };
        sect(lc + 72, b"__text", BASE + 0x1000, 8, SECT_INSTR_PURE | SECT_INSTR_SOME);
        sect(lc + 152, b"__const", BASE + 0x2000, 4, 0);
        let id = lc + SEG_SIZE;
        put_u32_le(&mut b, id, LC_ID_DYLIB);
        put_u32_le(&mut b, id + 4, ID_SIZE as u32);
        put_u32_le(&mut b, id + 8, 24);
        b[id + 24..id + 24 + name.len()].copy_from_slice(name.as_bytes());
        put_u32_le(&mut b, FOFF + 0x1000, 0xd65f_0fff); // retab
        put_u32_le(&mut b, FOFF + 0x1004, 0xdac1_01a9); // pacia
        put_u32_le(&mut b, FOFF + 0x2000, 0xdac1_01a9); // data that looks like pacia
        (b, Mapping { addr: BASE, size: 0x3000, foff: FOFF as u64, sfoff: 0, sfsize: 0, initp: 5 })
    }

    fn words(b: &[u8], offs: &[usize]) -> Vec<u32> {
        offs.iter().map(|&o| u32_le(b, o)).collect()
    }

    #[test]
    fn test_rewrite_pauth_sections() {
        let (mut b, m) = pauth_image("/usr/lib/libobjc.A.dylib");
        assert_eq!(rewrite_code(&mut b, m, Options::default(), &mut Vec::new()), 2);
        let foff = m.foff as usize;
        assert_eq!(words(&b, &[foff + 0x1000, foff + 0x1004, foff + 0x2000]), vec![INSN_RET, INSN_NOP, 0xdac1_01a9]);
        assert_eq!(rewrite_code(&mut b, m, Options::default(), &mut Vec::new()), 0);
    }

    #[test]
    fn the_index_has_the_thread_pointer_reads_and_no_other_move() {
        const PC: u64 = 0x1_8000_1000;
        let uuid = *b"0123456789abcdef";
        let example = "/usr/lib/libexample.dylib";
        for (case, lib, want) in [
            ("reads", example, vec![PC << 5 | 8, (PC + 8) << 5 | 18]),
            ("ordinary moves", example, vec![]),
            ("self-checked", "/usr/lib/system/libcorecrypto.dylib", vec![]),
            ("non-executable", example, vec![]),
            ("short segment", example, vec![]),
            ("overflow", example, vec![]),
        ] {
            let (mut b, m) = pauth_image(lib);
            b[..15].copy_from_slice(b"dyld_v1  arm64e");
            b[0x58..0x68].copy_from_slice(&uuid);
            put_u32_le(&mut b, 0x10, 0x200);
            put_u32_le(&mut b, 0x14, 1);
            put_u64_le(&mut b, 0x200, m.addr);
            put_u64_le(&mut b, 0x208, m.size);
            put_u64_le(&mut b, 0x210, m.foff);
            put_u32_le(&mut b, 0x21c, m.initp);
            let seg = m.foff as usize + 32;
            put_u64_le(&mut b, seg + 24, m.addr);
            put_u64_le(&mut b, seg + 32, if case == "short segment" { 0x1004 } else { m.size });
            put_u32_le(&mut b, seg + 60, if case == "non-executable" { 1 } else { m.initp });
            put_u64_le(&mut b, seg + 72 + 40, if case == "overflow" { u64::MAX } else { 16 });
            put_u32_le(&mut b, seg + 152 + 64, SECT_INSTR_SOME); // code and data
            put_u32_le(&mut b, m.foff as usize + 0x2000, MRS_TPIDRRO | 9);
            let op = if case == "ordinary moves" { MOV_FROM_X18 } else { MRS_TPIDRRO };
            let at = m.foff as usize + 0x1000;
            for (i, w) in [op | 8, MOV_FROM_X18 | 8, op | 18, op | 31].into_iter().enumerate() {
                put_u32_le(&mut b, at + 4 * i, w);
            }
            let dir = TempDir::new();
            let path = dir.path().join("dyld_shared_cache_arm64e.01");
            write_file(&path, &b, 0o644).unwrap();
            let index = dir.path().join("idroid-tsd-180000000");
            // The second pass finds a prepared cache.
            for _ in 0..2 {
                prepare_cache_file(&path, Options::default(), false).unwrap();
                let idx = read_file(&index).unwrap();
                assert_eq!((&idx[..4], u32_le(&idx, 4) as usize), (&b"TSD1"[..], want.len()), "{case}");
                assert_eq!((&idx[8..24], u64_le(&idx, 24), idx.len()), (&uuid[..], m.addr, 32 + 8 * want.len()));
                assert_eq!((0..want.len()).map(|i| u64_le(&idx, 32 + 8 * i)).collect::<Vec<_>>(), want, "{case}");
            }
            if !want.is_empty() {
                let got = words(&read_file(&path).unwrap(), &[at, at + 4, at + 8]);
                assert_eq!(got, [MOV_FROM_X18 | 8, MOV_FROM_X18 | 8, MOV_FROM_X18 | 18]);
            }
        }
    }

    #[test]
    fn test_rewrite_stubs() {
        const FOFF: usize = 0x4000;
        let mut b = vec![0u8; FOFF + 0x1000];
        let initial = [
            0xb02c_f191,
            0x9139_a231,
            STUB_LOAD,
            STUB_BRANCH, // adrp x17; add x17; ldr x16, [x17]; braa x16, x17
            STUB_BRANCH, // the branch's bits alone: data
            0xdac1_43f1,
            0xd65f_0fff, // xpaci, retab: not a stub's
            STUB_LOAD,
            0xd61f_0200, // rewritten already
        ];
        for (i, &w) in initial.iter().enumerate() {
            put_u32_le(&mut b, FOFF + 0x800 + i * 4, w);
        }
        let m = Mapping { addr: 0x1_8813_4000, size: 0x1000, foff: FOFF as u64, sfoff: 0, sfsize: 0, initp: 5 };
        let stubs = vec![
            0xb02c_f191,
            0x9139_a231,
            STUB_LOAD,
            0xd61f_0200,
            STUB_BRANCH,
            0xdac1_43f1,
            0xd65f_0fff,
            STUB_LOAD,
            0xd61f_0200,
        ];
        let mut unchanged = stubs.clone();
        unchanged[3] = STUB_BRANCH;
        let read9 = |b: &[u8]| (0..9).map(|i| u32_le(b, FOFF + 0x800 + i * 4)).collect::<Vec<_>>();

        assert_eq!(rewrite_code(&mut b, m, Options::default(), &mut Vec::new()), 0);
        assert_eq!(read9(&b), unchanged);
        assert_eq!(rewrite_code(&mut b, m, Options { ldar: true, ..Options::default() }, &mut Vec::new()), 0);
        assert_eq!(read9(&b), unchanged);
        assert_eq!(rewrite_code(&mut b, m, Options { no_pauth: true, ..Options::default() }, &mut Vec::new()), 1);
        assert_eq!(read9(&b), stubs);
        assert_eq!(rewrite_code(&mut b, m, Options { no_pauth: true, ..Options::default() }, &mut Vec::new()), 0);
        assert_eq!(read9(&b), stubs);
    }

    #[test]
    fn test_rewrite_code_xpaci() {
        for o in [Options::default(), Options { no_pauth: true, ..Options::default() }] {
            let (mut b, m) = pauth_image("/usr/lib/libobjc.A.dylib");
            let foff = m.foff as usize;
            put_u32_le(&mut b, foff + 0x1000, 0xdac1_43f1); // xpaci x17
            put_u32_le(&mut b, foff + 0x1004, 0xd503_20ff); // xpaclri
            rewrite_code(&mut b, m, o, &mut Vec::new());
            let want = if o.no_pauth { vec![INSN_NOP, 0xd503_20ff] } else { vec![0xdac1_43f1, 0xd503_20ff] };
            assert_eq!(words(&b, &[foff + 0x1000, foff + 0x1004]), want);
        }
    }

    #[test]
    fn test_rewrite_stubs_not_in_images() {
        let (mut b, m) = pauth_image("/usr/lib/libobjc.A.dylib");
        let foff = m.foff as usize;
        put_u32_le(&mut b, foff + 0x2000, STUB_LOAD);
        put_u32_le(&mut b, foff + 0x2004, STUB_BRANCH);
        assert_eq!(rewrite_code(&mut b, m, Options { no_pauth: true, ..Options::default() }, &mut Vec::new()), 2);
        assert_eq!(words(&b, &[foff + 0x2000, foff + 0x2004]), vec![STUB_LOAD, STUB_BRANCH]);
    }

    #[test]
    fn test_plain_ldapr() {
        let cases = [
            ("ldapr x0, [x1]", 0xf8bf_c020u32, 0xc8df_fc20u32),
            ("ldapr w5, [x6]", 0xb8bf_c0c5, 0x88df_fcc5),
            ("ldaprb w2, [x3]", 0x38bf_c062, 0x08df_fc62),
            ("ldaprh w4, [sp]", 0x78bf_c3e4, 0x48df_ffe4),
            ("ldapr xzr, [x7]", 0xf8bf_c0ff, 0xc8df_fcff),
            ("ldar x0, [x1]: left", 0xc8df_fc20, 0),
            ("retab: not this one's", 0xd65f_0fff, 0),
        ];
        for (name, input, want) in cases {
            assert_eq!(plain_ldapr(input), want, "{name}");
        }
    }

    #[test]
    fn test_rewrite_code_ldar() {
        for o in [Options::default(), Options { ldar: true, ..Options::default() }] {
            let (mut b, m) = pauth_image("/usr/lib/libobjc.A.dylib");
            let foff = m.foff as usize;
            put_u32_le(&mut b, foff + 0x1004, 0xf8bf_c020); // ldapr x0, [x1]
            rewrite_code(&mut b, m, o, &mut Vec::new());
            let want = if o.ldar { 0xc8df_fc20 } else { 0xf8bf_c020 };
            assert_eq!(u32_le(&b, foff + 0x1004), want);
        }
    }

    #[test]
    fn test_rewrite_pauth_keeps_corecrypto() {
        let (mut b, m) = pauth_image("/usr/lib/system/libcorecrypto.dylib");
        assert_eq!(rewrite_code(&mut b, m, Options { ldar: true, ..Options::default() }, &mut Vec::new()), 0);
    }

    #[test]
    fn test_host_options() {
        let cases: &[(&str, &str, &str, &[u64], Options)] = &[
            (
                "Android without RCpc, PAuth or LSE2",
                "android",
                "aarch64",
                &[],
                Options { ldar: true, no_pauth: true, no_lse2: true },
            ),
            ("Android with all", "android", "aarch64", &[HWCAP_LRCPC, HWCAP_PACA, HWCAP_USCAT], Options::default()),
            (
                "Android without RCpc",
                "android",
                "aarch64",
                &[HWCAP_PACA, HWCAP_USCAT],
                Options { ldar: true, no_pauth: false, no_lse2: false },
            ),
            (
                "Android without PAuth",
                "android",
                "aarch64",
                &[HWCAP_LRCPC, HWCAP_USCAT],
                Options { ldar: false, no_pauth: true, no_lse2: false },
            ),
            (
                "Android without LSE2",
                "android",
                "aarch64",
                &[HWCAP_LRCPC, HWCAP_PACA],
                Options { ldar: false, no_pauth: false, no_lse2: true },
            ),
            (
                "Linux without RCpc, PAuth or LSE2",
                "linux",
                "aarch64",
                &[],
                Options { ldar: true, no_pauth: true, no_lse2: true },
            ),
            ("macOS keeps defaults", "macos", "aarch64", &[], Options::default()),
            ("non-arm64 Android", "android", "x86_64", &[], Options::default()),
        ];
        for &(name, os, arch, bits, want) in cases {
            let got = host_options_for(os, arch, |b| bits.contains(&b));
            assert_eq!(got, want, "{name}");
        }
    }

    #[test]
    fn test_rewrite_method_lookup_empty_slot_check() {
        let lookup: &[u32] = &[
            0xa8ff_25b1, //    ldp  x17, x9, [x13], #-16
            0xeb01_013f, //    cmp  x9, x1
            0x5400_0081, //    b.ne 1f
            0xca01_014a, // 2: eor  x10, x10, x1
            0xca10_014a, //    eor  x10, x10, x16
            0xd61f_0220, //    br   x17
            0xb400_0089, // 1: cbz  x9, 3f
            0xeb0a_01bf, //    cmp  x13, x10
            0x54ff_ff02, //    b.hs to the ldp
            0xd503_201f, //    nop
            0xd503_201f, // 3: the miss
        ];
        const EOR: usize = 3;
        const NEXT: usize = 6;
        let with = |i: usize, w: u32| -> Vec<u32> {
            let mut l = lookup.to_vec();
            l[i] = w;
            l
        };
        let run = |code: &[u32], o: Options| -> (Vec<u32>, usize) {
            let (mut b, m) = pauth_image("/usr/lib/libobjc.A.dylib");
            let foff = m.foff as usize;
            put_u64_le(&mut b, foff + 32 + 72 + 40, (code.len() * 4) as u64);
            for (i, &w) in code.iter().enumerate() {
                put_u32_le(&mut b, foff + 0x1000 + i * 4, w);
            }
            let n = rewrite_code(&mut b, m, o, &mut Vec::new());
            assert_eq!(rewrite_code(&mut b, m, o, &mut Vec::new()), 0, "second pass must be idempotent");
            let got = (0..code.len()).map(|i| u32_le(&b, foff + 0x1000 + i * 4)).collect();
            (got, n)
        };

        let (got, n) = run(lookup, Options { no_lse2: true, ..Options::default() });
        assert_eq!(n, 1);
        assert_eq!(got, with(EOR, 0xb400_00f1)); // cbz x17, 3f

        let unchanged_cases: &[(&str, Vec<u32>, Options)] = &[
            ("a host with LSE2", lookup.to_vec(), Options { ldar: true, no_pauth: true, no_lse2: false }),
            ("another load", with(0, 0xa940_2511), Options { no_lse2: true, ..Options::default() }),
            ("another compare", with(1, 0xeb02_013f), Options { no_lse2: true, ..Options::default() }),
            ("b.eq", with(2, 0x5400_0080), Options { no_lse2: true, ..Options::default() }),
            ("b.ne out of the section", with(2, 0x5400_1001), Options { no_lse2: true, ..Options::default() }),
            ("b.ne before the section", with(2, 0x54ff_f001), Options { no_lse2: true, ..Options::default() }),
            ("no cbz x9 there", with(NEXT, 0xb400_008a), Options { no_lse2: true, ..Options::default() }),
            ("the section's start", lookup[EOR..].to_vec(), Options { no_lse2: true, ..Options::default() }),
        ];
        for (name, code, o) in unchanged_cases {
            let (got, n) = run(code, *o);
            assert_eq!((n, &got), (0, code), "{name}");
        }
    }

    #[test]
    fn test_malformed_cache_header() {
        let build = |mutate: fn(&mut [u8])| {
            let mut b = vec![0u8; 0x200];
            b[..15].copy_from_slice(b"dyld_v1  arm64e");
            mutate(&mut b);
            b
        };
        let cases: &[(&str, fn(&mut [u8]))] = &[
            ("slide mapping table", |b| {
                put_u32_le(b, 0x138, 0x10000);
                put_u32_le(b, 0x13c, 1);
            }),
            ("plain mapping table", |b| {
                put_u32_le(b, 0x10, 0x10000);
                put_u32_le(b, 0x14, 1);
            }),
            ("mapping out of the file", |b| {
                put_u32_le(b, 0x10, 0x40);
                put_u32_le(b, 0x14, 1);
                put_u64_le(b, 0x40 + 8, 0x1000);
                put_u64_le(b, 0x40 + 16, 0x1000);
            }),
            ("slide info out of the file", |b| {
                put_u32_le(b, 0x138, 0x40);
                put_u32_le(b, 0x13c, 1);
                put_u64_le(b, 0x40 + 24, 0x2000);
                put_u64_le(b, 0x40 + 32, 0x100);
            }),
            ("rebase chain out of the file", |b| {
                put_u32_le(b, 0x138, 0x80);
                put_u32_le(b, 0x13c, 1);
                put_u64_le(b, 0x80 + 8, 0x100);
                put_u64_le(b, 0x80 + 24, 0x180);
                put_u64_le(b, 0x80 + 32, 0x40);
                put_u32_le(b, 0x180, 5);
                put_u32_le(b, 0x180 + 4, 0x1000);
                put_u32_le(b, 0x180 + 8, 1);
                b[0x180 + 24..0x180 + 26].copy_from_slice(&0x01f8u16.to_le_bytes());
                put_u64_le(b, 0x1f8, 1u64 << 52);
            }),
        ];
        for &(name, mutate) in cases {
            let dir = TempDir::new();
            let path = dir.join("dyld_shared_cache_arm64e");
            write_file(&path, &build(mutate), 0o644).unwrap();
            assert!(prepare_cache_file(&path, Options::default(), true).is_err(), "{name}: malformed cache accepted");
        }
    }

    fn patch_cache_file(second_size: usize) -> Vec<u8> {
        let mut b = vec![0u8; 0x2000 + second_size];
        b[..15].copy_from_slice(b"dyld_v1  arm64e");
        let tbl = 0x40usize;
        put_u32_le(&mut b, 0x10, tbl as u32);
        put_u32_le(&mut b, 0x14, 2);
        let maps = [(0x10000u64, 0x1000u64, 0x1000u64), (0x20000u64, second_size as u64, 0x2000u64)];
        for (i, (addr, size, foff)) in maps.into_iter().enumerate() {
            let p = tbl + i * 32;
            put_u64_le(&mut b, p, addr);
            put_u64_le(&mut b, p + 8, size);
            put_u64_le(&mut b, p + 16, foff);
        }
        put_u32_le(&mut b, 0x1040, 0x1111_1111);
        put_u32_le(&mut b, 0x2040, 0x2222_2222);
        if second_size >= 0x48 {
            put_u32_le(&mut b, 0x2044, 0x3333_3333);
        }
        b
    }

    #[test]
    fn test_apply_code_patches() {
        static TEST_PATCHES: &[CodePatch] = &[
            CodePatch { addr: 0x10040, expect: &[0x1111_1111], sum: "", words: &[0xaaaa_aaaa] },
            CodePatch {
                addr: 0x20040,
                expect: &[0x2222_2222, 0x3333_3333],
                sum: "",
                words: &[0xbbbb_bbbb, 0xcccc_cccc],
            },
        ];
        let ctx_with = |uuid: &str| PatchContext {
            d27_patches: &[],
            mac_bluetooth_audio: None,
            patches: TEST_PATCHES,
            replaced: Mutex::new(Replaced { uuid: uuid.to_string(), words: HashMap::new() }),
        };

        let ctx = ctx_with("");
        let mut b = patch_cache_file(0x48);
        assert_eq!(ctx.apply_code_patches(&mut b).unwrap(), 2);
        assert_eq!(words(&b, &[0x1040, 0x2040, 0x2044]), vec![0xaaaa_aaaa, 0xbbbb_bbbb, 0xcccc_cccc]);
        assert_eq!(ctx.apply_code_patches(&mut b).unwrap(), 2);

        // A patch that does not fit in the file: earlier patches stay untouched and nothing recorded.
        let ctx = ctx_with(WATCH_CACHE_UUID);
        let mut b = patch_cache_file(0x44);
        assert!(ctx.apply_code_patches(&mut b).is_err());
        assert_eq!(u32_le(&b, 0x1040), 0x1111_1111);
        assert_eq!(ctx.replaced.lock().unwrap().words.len(), 0);

        // A patch whose expect is not there: nothing is made.
        let ctx = ctx_with("");
        let mut b = patch_cache_file(0x48);
        put_u32_le(&mut b, 0x2044, 0x4444_4444);
        assert!(ctx.apply_code_patches(&mut b).is_err());
        assert_eq!(u32_le(&b, 0x1040), 0x1111_1111);

        // What a cache with a list of its own replaced, for ikernel to put back for a GPU.
        let ctx = ctx_with(WATCH_CACHE_UUID);
        let mut b = patch_cache_file(0x48);
        ctx.apply_code_patches(&mut b).unwrap();
        let want = HashMap::from([(0x10040u64, 0x1111_1111u32), (0x20040, 0x2222_2222), (0x20044, 0x3333_3333)]);
        assert_eq!(ctx.replaced.lock().unwrap().words, want);
    }

    fn decode_hex(s: &str) -> Vec<u8> {
        (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
    }

    #[test]
    fn test_mac_code_patches_applied_and_not_restored() {
        let dir_guard = TempDir::new();
        let dir = dir_guard.path();
        let uuid_bytes = decode_hex(MAC_CACHE_UUID);
        let mut b = vec![0u8; 0x2000];
        b[..15].copy_from_slice(b"dyld_v1  arm64e");
        b[0x58..0x58 + uuid_bytes.len()].copy_from_slice(&uuid_bytes);
        const TBL: usize = 0x100;
        put_u32_le(&mut b, 0x10, TBL as u32);
        put_u32_le(&mut b, 0x14, 1);
        const MAP_ADDR: u64 = 0x1_81e8_c000;
        const MAP_OFF: u64 = 0x1000;
        put_u64_le(&mut b, TBL, MAP_ADDR);
        put_u64_le(&mut b, TBL + 8, 0x1000);
        put_u64_le(&mut b, TBL + 16, MAP_OFF);
        let patch_off = (MAP_OFF + (MAC_CODE_PATCHES[0].addr - MAP_ADDR)) as usize;
        put_u32_le(&mut b, patch_off, MAC_CODE_PATCHES[0].expect[0]);

        let cache_path = dir.join("dyld_shared_cache_arm64e");
        write_file(&cache_path, &b, 0o555).unwrap();
        chmod(&cache_path, 0o555).unwrap();

        // Patch a sealed (0555) cache twice: word is patched, mode stays 0555, no restore files.
        for pass in 1..=2 {
            patch_cache(dir).unwrap_or_else(|e| panic!("pass {pass}: patch_cache: {e}"));
        }
        let got_bytes = read_file(&cache_path).unwrap();
        assert_eq!(u32_le(&got_bytes, patch_off), MAC_CODE_PATCHES[0].words[0]);
        assert_eq!(stat(&cache_path).unwrap().permissions().mode() & 0o777, 0o555);
        for rf in [RESTORE_FILE, APPS_RESTORE_FILE] {
            assert!(!dir.join(rf).exists(), "macOS cache unexpectedly wrote {rf}");
        }

        // Defense in depth: even if a stray idroid-restore exists with macUUID, save_apps_restore
        // must neither panic nor write idroid-restore-apps.
        write_file(dir.join(RESTORE_FILE), format!("uuid {MAC_CACHE_UUID}\n181e8c00c 39556108\n").as_bytes(), 0o644)
            .unwrap();
        save_apps_restore(dir).unwrap();
        assert!(!dir.join(APPS_RESTORE_FILE).exists(), "save_apps_restore wrote apps restore file for macOS cache");
    }

    // launchd_test.go's cache tests (they test cache.go's functions).

    #[test]
    fn test_watch_cache_patches_are_refreshed_once() {
        let _umask_lock = crate::util::testutil::lock_umask();
        let mk = |product: &str, cache: bool| -> TempDir {
            let root = TempDir::new();
            let cs = root.join("System/Library/CoreServices");
            mkdir_all(&cs, 0o755).unwrap();
            let b =
                crate::plistx::marshal_xml(&crate::plistx::dict([("ProductName", crate::plistx::s(product))])).unwrap();
            write_file(cs.join("SystemVersion.plist"), &b, 0o644).unwrap();
            if cache {
                let dir = root.join("System/Library/Caches/com.apple.dyld");
                mkdir_all(&dir, 0o755).unwrap();
                // Not a cache's header: patch_cache leaves such a file alone.
                write_file(dir.join("dyld_shared_cache_arm64e"), &[0u8; 4096], 0o644).unwrap();
            }
            root
        };
        let stamp = |root: &Path| -> String {
            std::fs::read(root.join("System/Library/Caches/idroid/cache-patches.version"))
                .map(|b| String::from_utf8_lossy(&b).into_owned())
                .unwrap_or_default()
        };
        for (product, cache, want) in
            [("iPhone OS", true, ""), ("Watch OS", false, ""), ("Watch OS", true, WATCH_CACHE_PATCH_VERSION)]
        {
            let root = mk(product, cache);
            for _ in 0..2 {
                refresh_watch_cache_patches(root.path()).unwrap_or_else(|e| panic!("{product} cache={cache}: {e}"));
            }
            assert_eq!(stamp(root.path()), want, "{product} cache={cache}");
        }

        // macOS roots refresh cache patches under System/Volumes/Preboot/Cryptexes/OS/System/Library/dyld.
        for has_cache in [false, true] {
            let root = mk("macOS", false);
            if has_cache {
                let dir = root.join("System/Volumes/Preboot/Cryptexes/OS/System/Library/dyld");
                mkdir_all(&dir, 0o755).unwrap();
                write_file(dir.join("dyld_shared_cache_arm64e"), &[0u8; 4096], 0o555).unwrap();
            }
            for _ in 0..2 {
                refresh_mac_cache_patches(root.path()).unwrap_or_else(|e| panic!("macOS cache={has_cache}: {e}"));
            }
            let want = if has_cache { MAC_CACHE_PATCH_VERSION } else { "" };
            assert_eq!(stamp(root.path()), want, "macOS cache={has_cache}");
        }
    }

    fn ctx_of(uuid: &str, words: &[(u64, u32)]) -> PatchContext {
        PatchContext {
            d27_patches: &[],
            mac_bluetooth_audio: None,
            patches: &[],
            replaced: Mutex::new(Replaced { uuid: uuid.to_string(), words: words.iter().copied().collect() }),
        }
    }

    fn read_text(path: &Path) -> String {
        std::fs::read(path).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default()
    }

    #[test]
    fn test_replaced_words_are_kept_beside_the_cache() {
        let dir_guard = TempDir::new();
        let dir = dir_guard.path();
        let read = || read_text(&dir.join(RESTORE_FILE));

        ctx_of("", &[(0x1000, 1)]).save_replaced(dir).unwrap();
        assert_eq!(read(), "", "a cache without a list of its own");
        ctx_of("aa", &[(0x2000, 0x22), (0x1000, 0x11)]).save_replaced(dir).unwrap();
        assert_eq!(read(), "uuid aa\n1000 00000011\n2000 00000022\n");
        // A later run that patches one more place, and finds 0x1000 already patched by itself.
        ctx_of("aa", &[(0x3000, 0x33)]).save_replaced(dir).unwrap();
        assert_eq!(read(), "uuid aa\n1000 00000011\n2000 00000022\n3000 00000033\n");
        // The same address again: the file's word is the firmware's and stays.
        ctx_of("aa", &[(0x1000, 0x99)]).save_replaced(dir).unwrap();
        assert_eq!(read(), "uuid aa\n1000 00000011\n2000 00000022\n3000 00000033\n", "the kept word was replaced");
        // Another cache in the same place: its words alone.
        ctx_of("bb", &[(0x1000, 0x44)]).save_replaced(dir).unwrap();
        assert_eq!(read(), "uuid bb\n1000 00000044\n");
    }

    #[test]
    fn test_the_apps_restore_file_leaves_out_the_window_server() {
        let dir_guard = TempDir::new();
        let dir = dir_guard.path();
        let read = || read_text(&dir.join(APPS_RESTORE_FILE));
        save_apps_restore(dir).unwrap();
        assert_eq!(read(), "", "without the first file");
        const UUID: &str = "uuid 5d2c3c24243038ad87c8de1e45cab89c\n";
        let all = format!("{UUID}183aca964 00000001\n183e08b14 00000002\n183e08b18 00000003\n1c3c03cfc 00000004\n");
        write_file(dir.join(RESTORE_FILE), all.as_bytes(), 0o644).unwrap();
        save_apps_restore(dir).unwrap();
        assert_eq!(read(), format!("{UUID}1c3c03cfc 00000004\n"));
        let other = TempDir::new();
        write_file(other.join(RESTORE_FILE), b"uuid aa\n1000 00000011\n", 0o644).unwrap();
        save_apps_restore(other.path()).unwrap();
        assert!(!other.join(APPS_RESTORE_FILE).exists(), "a cache without a list of its own got the second file");
    }

    #[test]
    fn test_both_restore_files_are_written_together() {
        const UUID: &str = "5d2c3c24243038ad87c8de1e45cab89c";
        assert!(patches_by_cache(UUID).is_some(), "no patches listed for {UUID}");
        let dir_guard = TempDir::new();
        let dir = dir_guard.path();
        ctx_of(UUID, &[(0x1_83ac_a964, 1), (0x1_c3c0_3cfc, 4)]).save_restore_files(dir).unwrap();
        assert_eq!(
            read_text(&dir.join(RESTORE_FILE)),
            format!("uuid {UUID}\n183aca964 00000001\n1c3c03cfc 00000004\n")
        );
        assert_eq!(read_text(&dir.join(APPS_RESTORE_FILE)), format!("uuid {UUID}\n1c3c03cfc 00000004\n"));
    }

    fn write_main_cache(dir: &Path, uuid: &str) {
        let mut main = vec![0u8; 0x200];
        main[..15].copy_from_slice(b"dyld_v1  arm64e");
        main[0x58..0x68].copy_from_slice(&u128::from_str_radix(uuid, 16).unwrap().to_be_bytes());
        write_file(dir.join("dyld_shared_cache_arm64e"), &main, 0o644).unwrap();
    }

    fn quartzcore_subcache() -> Vec<u8> {
        let mut sub = patch_cache_file(0x48);
        for (i, patch) in IPHONE18_2_24B156_CODE_PATCHES[..WINDOW_SERVER_PATCHES].iter().enumerate() {
            put_u64_le(&mut sub, 0x40 + i * 32, patch.addr - 0x40);
            for (j, &word) in patch.expect.iter().enumerate() {
                put_u32_le(&mut sub, (i + 1) * 0x1000 + 0x40 + j * 4, word);
            }
        }
        sub
    }

    #[test]
    fn d27_cache_refresh_needs_exact_uuid_and_all_complete_patches() {
        for prefix in ["", "private/preboot/Cryptexes/OS"] {
            let root = TempDir::new();
            let dir = root.join(prefix).join(crate::install::IOS_CACHE_DIR);
            fs::create_dir_all(&dir).unwrap();
            let stamp = root.join("System/Library/Caches/idroid/cache-patches.version");
            let path = dir.join("dyld_shared_cache_arm64e.01");
            let mut sub = vec![0u8; (D27_CODE_PATCHES.len() + 1) * 0x1000];
            sub[..15].copy_from_slice(b"dyld_v1  arm64e");
            put_u32_le(&mut sub, 0x10, 0x200);
            put_u32_le(&mut sub, 0x14, D27_CODE_PATCHES.len() as u32);
            for (i, patch) in D27_CODE_PATCHES.iter().enumerate() {
                let table = 0x200 + i * 32;
                let data = (i + 1) * 0x1000;
                put_u64_le(&mut sub, table, patch.addr);
                put_u64_le(&mut sub, table + 8, (patch.words.len() * 4) as u64);
                put_u64_le(&mut sub, table + 16, data as u64);
                for (j, word) in patch.words.iter().enumerate() {
                    put_u32_le(&mut sub, data + j * 4, *word);
                }
            }
            fs::write(&path, &sub).unwrap();
            for uuid in [IPHONE18_2_24B156_CACHE_UUID, "a9b5c49dec3a39079f126fb734da05a1", WATCH_CACHE_UUID] {
                write_main_cache(&dir, uuid);
                refresh_d27_cache_patches(root.path()).unwrap();
                assert!(!stamp.exists());
                assert!(PatchContext::select_code_patches(&dir).d27_patches.is_empty());
            }
            write_main_cache(&dir, D27_CACHE_UUID);
            let mut invalid = sub.clone();
            put_u32_le(&mut invalid, 0x14, D27_CODE_PATCHES.len() as u32 - 1);
            fs::write(&path, invalid).unwrap();
            assert!(refresh_d27_cache_patches(root.path()).is_err());
            assert!(!stamp.exists());
            for i in 1..=D27_CODE_PATCHES.len() {
                let mut bad = sub.clone();
                bad[i * 0x1000] ^= 1;
                fs::write(&path, &bad).unwrap();
                assert!(refresh_d27_cache_patches(root.path()).is_err());
                assert_eq!(fs::read(&path).unwrap(), bad);
                assert!(!stamp.exists());
            }
            fs::write(&path, &sub).unwrap();
            refresh_d27_cache_patches(root.path()).unwrap();
            assert_eq!(fs::read(&stamp).unwrap(), D27_CACHE_PATCH_VERSION.as_bytes());
            assert_eq!(fs::read(&path).unwrap(), sub);
        }
    }

    #[test]
    fn d27_poster_staging_uses_the_existing_failure_path() {
        let patch = D27_CODE_PATCHES.iter().find(|p| p.addr == POSTER_URL).unwrap();
        let code = patch.words;
        assert_eq!(code[0] & 0xff00_001f, 0xb400_0000); // cbz x0
        assert_eq!(POSTER_URL + u64::from((code[0] >> 5) & 0x7ffff) * 4, 0x2_22ce_903c);
        assert_eq!(&code[1..4], &[0xaa00_03f3, 0xaa00_03e2, 0xaa14_03e3]);
        let pages = ((code[4] >> 29) & 3) | (((code[4] >> 5) & 0x7ffff) << 2);
        let offset = u64::from((code[5] >> 10) & 4095) * 8;
        assert_eq!(((POSTER_URL + 16) & !4095) + (u64::from(pages) << 12) + offset, POSTER_CLASS);
        let dir = TempDir::new();
        write_main_cache(dir.path(), D27_CACHE_UUID);
        let ctx = PatchContext::select_code_patches(dir.path());
        let mut partial = patch_cache_file(0x48);
        put_u64_le(&mut partial, 0x40, POSTER_URL);
        for (i, &word) in code.iter().enumerate() {
            put_u32_le(&mut partial, 0x1000 + 4 * i, word);
        }
        assert!(ctx.apply_code_patches(&mut partial).is_err());
    }

    #[test]
    fn d27_full_screen_only_for_modern_apps_on_unknown_screens() {
        let instructions = D27_CODE_PATCHES.iter().find(|p| p.addr == FULL_SCREEN_PC).unwrap().words;
        assert_eq!(FULL_SCREEN_PC + 4 * instructions.len() as u64, 0x2_26a1_92b8);
        let fills = |storyboard: bool, screen: u64, app_types: u64| {
            let mut receiver = 1;
            let mut arg = 0;
            for (i, &word) in instructions.iter().enumerate() {
                let pc = FULL_SCREEN_PC + 4 * i as u64;
                match word {
                    0xf940_5800 => {
                        assert_eq!(receiver, 1);
                        receiver = 2;
                    }
                    0xaa13_03e0 => receiver = 1,
                    0x5280_0802 => arg = 0x40,
                    w if w >> 26 == 0x25 => {
                        let target = pc.wrapping_add_signed(((w << 6) as i32 >> 4) as i64);
                        receiver = match (target, receiver) {
                            (0x2_2811_92d0, 2) => u64::from(storyboard),
                            (0x2_280c_7630, 1) => screen,
                            (0x2_280c_7640, 1) => u64::from(app_types & arg != 0),
                            _ => panic!("unexpected SpringBoard call"),
                        };
                        arg = 0;
                    }
                    w if w & 0x7e00_001f == 0x3400_0000 => {
                        let value = if w >> 31 == 0 { receiver & 0xffff_ffff } else { receiver };
                        if (value != 0) == (w & 0x0100_0000 != 0) {
                            assert_eq!(pc + u64::from((w >> 5) & 0x7ffff) * 4, CLASSIC_MODE);
                            return false;
                        }
                    }
                    _ => panic!("unexpected SpringBoard instruction"),
                }
            }
            true
        };
        assert!(fills(true, 0, 0x5d));
        assert!(fills(true, 0, 0x7ffd | 1 << 32));
        assert!(!fills(true, 0, 0x1d));
        assert!(!fills(false, 0, 0x7ffd));
        assert!(!fills(true, 0, 1 << 32 | 2));
        assert!(!fills(true, 0x20, 0x7ffd));
        assert!(!fills(true, 1 << 32, 0x7ffd));
    }

    #[test]
    fn unrecognized_cache_preserves_metal_at_old_quartzcore_addresses() {
        let dir = TempDir::new();
        // Both addresses are mapped and all three words even match the old
        // version. That is insufficient to identify a new V54 cache.
        let sub = quartzcore_subcache();
        let path = dir.join("dyld_shared_cache_arm64e.01");
        write_file(&path, &sub, 0o644).unwrap();
        prepare_cache_file(&path, Options::default(), true).unwrap();
        assert_eq!(read_file(&path).unwrap(), sub);
        write_main_cache(dir.path(), "0123456789abcdef0123456789abcdef");
        prepare_cache_file(&path, Options::default(), true).unwrap();
        prepare_cache(dir.path(), Options::default(), |_, _| {}).unwrap();
        patch_cache(dir.path()).unwrap();
        patch_installed_cache(dir.path(), crate::install::PHONE_V54_DEVICE, dir.path()).unwrap();
        assert_eq!(read_file(&path).unwrap(), sub);
        assert!(!dir.join(RESTORE_FILE).exists());
    }

    #[test]
    fn legacy_compositor_requires_the_original_system_and_both_function_signatures() {
        let dir = TempDir::new();
        let cs = dir.join("System/Library/CoreServices");
        mkdir_all(&cs, 0o755).unwrap();
        let set_build = |build: &str| {
            let value = crate::plistx::dict([("ProductBuildVersion", crate::plistx::s(build))]);
            write_file(cs.join("SystemVersion.plist"), &crate::plistx::marshal_xml(&value).unwrap(), 0o644).unwrap();
        };
        write_main_cache(dir.path(), "0123456789abcdef0123456789abcdef");
        let path = dir.join("dyld_shared_cache_arm64e.01");
        for device in [crate::install::PHONE_DEVICE, "iPad14,1"] {
            let mut sub = quartzcore_subcache();
            write_file(&path, &sub, 0o644).unwrap();
            set_build("99Z123");
            patch_installed_cache(dir.path(), device, dir.path()).unwrap();
            assert_eq!(read_file(&path).unwrap(), sub);
            set_build("24B156");
            patch_installed_cache(dir.path(), device, dir.path()).unwrap();
            let patched = read_file(&path).unwrap();
            assert_eq!(words(&patched, &[0x1040, 0x2040, 0x2044]), vec![0x140d_be09, 0xd280_0000, 0xd65f_03c0]);
            put_u32_le(&mut sub, 0x2044, 0);
            write_file(&path, &sub, 0o644).unwrap();
            assert!(patch_installed_cache(dir.path(), device, dir.path()).is_err());
            assert_eq!(read_file(&path).unwrap(), sub);
        }
    }

    #[test]
    fn test_iphone18_2_24b156_preferred_scale_3x_patch_is_idempotent() {
        let dir_guard = TempDir::new();
        let dir = dir_guard.path();
        write_main_cache(dir, IPHONE18_2_24B156_CACHE_UUID);

        // Subcache .01 with one mapping covering 0x18439d000..0x18439e000 at file offset 0x1000.
        let mut sub = vec![0u8; 0x2000];
        sub[..15].copy_from_slice(b"dyld_v1  arm64e");
        put_u32_le(&mut sub, 0x10, 0x238);
        put_u32_le(&mut sub, 0x14, 1);
        put_u64_le(&mut sub, 0x238, 0x1_8439_d000);
        put_u64_le(&mut sub, 0x240, 0x1000);
        put_u64_le(&mut sub, 0x248, 0x1000);
        put_u32_le(&mut sub, 0x254, 5);
        put_u32_le(&mut sub, 0x1744, 0x5280_0049);
        put_u32_le(&mut sub, 0x1758, 0x5280_0028);
        put_u32_le(&mut sub, 0x175c, 0x9a88_9508);
        let sub_path = dir.join("dyld_shared_cache_arm64e.01");
        write_file(&sub_path, &sub, 0o644).unwrap();

        patch_cache(dir).unwrap();
        patch_cache(dir).unwrap(); // idempotent on second pass
        let patched = std::fs::read(&sub_path).unwrap();
        assert_eq!(u32_le(&patched, 0x1744), 0x5280_0069);
        assert_eq!(u32_le(&patched, 0x1758), 0x5280_0068);
        assert_eq!(u32_le(&patched, 0x175c), INSN_NOP);
        assert!(!dir.join(RESTORE_FILE).exists(), "preferredScale @3x patch must not be undone for GPU");
    }

    #[test]
    fn icon_retries_only_clear_the_original_index() {
        let tmp = TempDir::new();
        let root = tmp.path();
        let state = root.join(MAC_ICON_RETRY);
        let index = root.join("private/var/folders/ab/user/C/com.apple.iconservices/store.index");
        fs::create_dir_all(index.parent().unwrap()).unwrap();
        fs::write(&index, b"stale").unwrap();
        let other = root.join("unrelated");
        fs::write(&other, b"keep").unwrap();
        let saved = mac_icon_indexes(root).unwrap().pop().unwrap().1;
        write_icon_retries(&state, &[saved, icon_index_identity("unrelated", &other.metadata().unwrap())]).unwrap();
        fs::rename(&index, index.with_extension("old")).unwrap();
        fs::write(&index, b"fresh").unwrap();
        refresh_mac_icon_indexes(root, false).unwrap();
        assert_eq!(fs::read(&index).unwrap(), b"fresh");
        assert_eq!(fs::read(&other).unwrap(), b"keep");
        assert!(!state.exists());
        let saved = mac_icon_indexes(root).unwrap().pop().unwrap().1;
        write_icon_retries(&state, &[saved]).unwrap();
        refresh_mac_icon_indexes(root, false).unwrap();
        assert!(!index.exists());
        assert!(!state.exists());
    }

    #[test]
    fn mac_hfp_retry_matches_only_controller_errors_in_the_expected_framework() {
        const BASE: u64 = 0x10f40;
        let mut text = [0u8; 512];
        put_u32_le(&mut text, 0, 0xd280_0000);
        put_u32_le(&mut text, 4, HFP_SECOND[0]);
        put_u32_le(&mut text, 8, HFP_SECOND[1]);
        put_u32_le(&mut text, 12, 0x9400_0000);
        put_u32_le(&mut text, 64, branch(64, 128) | 0x8000_0000);
        put_u32_le(&mut text, 68, branch(68, 0));
        let (page, add) = adrp_add(BASE + 148, 3, BASE + 256);
        put_u32_le(&mut text, 148, page);
        put_u32_le(&mut text, 152, add);
        text[256..256 + HFP_DIAGNOSTIC.len()].copy_from_slice(HFP_DIAGNOSTIC);
        let patch = mac_hfp_delay(&text, BASE, true).unwrap();
        assert_eq!(patch.addr, BASE + 4);
        let ns = |index: usize| u64::from((patch.words[index] >> 5) & 0xffff);
        assert_eq!((ns(0) << 16) | (ns(1) << 32), 60_000_000_000u64 & !65535);
        for offset in [0, 4, 8, 68, 148, 152, 256] {
            text[offset] ^= 1;
            assert!(mac_hfp_delay(&text, BASE, true).is_none());
            text[offset] ^= 1;
        }
        let mut ambiguous = text;
        ambiguous[384..384 + HFP_DIAGNOSTIC.len()].copy_from_slice(HFP_DIAGNOSTIC);
        assert!(mac_hfp_delay(&ambiguous, BASE, true).is_none());
        let mut ambiguous = text;
        put_u32_le(&mut ambiguous, 80, branch(80, 128) | 0x8000_0000);
        put_u32_le(&mut ambiguous, 84, branch(84, 0));
        assert!(mac_hfp_delay(&ambiguous, BASE, true).is_none());

        let dir = TempDir::new();
        let path = dir.join("dyld_shared_cache_arm64e");
        let mut cache = vec![0u8; 4096];
        cache[..15].copy_from_slice(b"dyld_v1  arm64e");
        cache[0x58..0x68].copy_from_slice(&decode_hex(MAC_CACHE_UUID));
        put_u32_le(&mut cache, 0x10, 0x200);
        put_u32_le(&mut cache, 0x14, 1);
        put_u64_le(&mut cache, 0x200, BASE);
        put_u64_le(&mut cache, 0x208, text.len() as u64);
        put_u64_le(&mut cache, 0x210, 4096);
        put_u32_le(&mut cache, 0x21c, 5);
        put_u32_le(&mut cache, 0x1c0, 0x300);
        put_u32_le(&mut cache, 0x1c4, 1);
        put_u64_le(&mut cache, 0x300, BASE);
        put_u32_le(&mut cache, 0x318, 0x400);
        cache[0x400..0x400 + MAC_BLUETOOTH_AUDIO.len()].copy_from_slice(MAC_BLUETOOTH_AUDIO.as_bytes());
        cache.extend_from_slice(&text);
        for offset in [0x58, 0x400, 0x21c] {
            let mut decoy = cache.clone();
            decoy[offset] ^= 4;
            fs::write(&path, &decoy).unwrap();
            patch_cache(dir.path()).unwrap();
            assert_eq!(fs::read(&path).unwrap(), decoy);
        }
        fs::write(&path, &cache).unwrap();
        put_u32_le(&mut cache, 4100, patch.words[0]);
        put_u32_le(&mut cache, 4104, patch.words[1]);
        for _ in 0..2 {
            patch_cache(dir.path()).unwrap();
            assert_eq!(fs::read(&path).unwrap(), cache);
        }
        let reverse = mac_hfp_delay(&cache[4096..], BASE, false).unwrap();
        assert_eq!(reverse.expect, HFP_MINUTE);
        assert_eq!(reverse.words, HFP_SECOND);
    }

    #[test]
    fn mac_sidebar_patch_requires_known_cache_and_complete_mapping() {
        let dir = TempDir::new();
        write_main_cache(dir.path(), MAC_CACHE_UUID);
        let ctx = PatchContext::select_code_patches(dir.path());
        let mut bytes = patch_cache_file(0x48);
        put_u64_le(&mut bytes, 0x40, MAC_VIBRANT_TEXT_ADDR - 0x40);
        let original = bytes.clone();
        assert!(ctx.apply_code_patches(&mut bytes).is_err());
        assert_eq!(bytes, original);
        put_u32_le(&mut bytes, 0x1040, 0xf941_6e68);
        put_u32_le(&mut bytes, 0x1044, 0xfd40_1101);
        assert_eq!(ctx.apply_code_patches(&mut bytes).unwrap(), 1);
        put_u64_le(&mut bytes, 0x48, 0x44);
        assert!(ctx.apply_code_patches(&mut bytes).is_err());
        write_main_cache(dir.path(), IPHONE18_2_24B156_CACHE_UUID);
        assert_eq!(PatchContext::select_code_patches(dir.path()).apply_code_patches(&mut bytes).unwrap(), 0);
    }

    #[test]
    fn test_mac5_coreui_glyph_patch_and_clear_icon_indexes() {
        let _umask_lock = crate::util::testutil::lock_umask();
        let tmp = TempDir::new();
        let root = tmp.path();

        // SystemVersion.plist identifying macOS
        let cs = root.join("System/Library/CoreServices");
        mkdir_all(&cs, 0o755).unwrap();
        write_file(
            cs.join("SystemVersion.plist"),
            &crate::plistx::marshal_xml(&crate::plistx::dict([("ProductName", crate::plistx::s("macOS"))])).unwrap(),
            0o644,
        )
        .unwrap();

        // Create a macOS cache with MAC_CACHE_UUID and a mapping containing MAC_NATIVE_GLYPH_ADDR
        // already patched (so sum verification passes without needing Apple's original bytes).
        let dyld_dir = root.join("System/Volumes/Preboot/Cryptexes/OS/System/Library/dyld");
        mkdir_all(&dyld_dir, 0o755).unwrap();
        let uuid_bytes = decode_hex(MAC_CACHE_UUID);
        let mut b = vec![0u8; 0x3000];
        b[..15].copy_from_slice(b"dyld_v1  arm64e");
        b[0x58..0x58 + uuid_bytes.len()].copy_from_slice(&uuid_bytes);
        const TBL: usize = 0x100;
        put_u32_le(&mut b, 0x10, TBL as u32);
        put_u32_le(&mut b, 0x14, 2);
        // Mapping 0: libmalloc patch
        put_u64_le(&mut b, TBL, 0x181e8c000);
        put_u64_le(&mut b, TBL + 8, 0x1000);
        put_u64_le(&mut b, TBL + 16, 0x1000);
        put_u32_le(&mut b, 0x100c, 0x3955_6108);
        // Mapping 1: CoreUI glyph patch (already at patched word 0x5280_001a)
        put_u64_le(&mut b, TBL + 32, MAC_NATIVE_GLYPH_ADDR & !0xfff);
        put_u64_le(&mut b, TBL + 40, 0x1000);
        put_u64_le(&mut b, TBL + 48, 0x2000);
        let glyph_off = 0x2000 + (MAC_NATIVE_GLYPH_ADDR & 0xfff) as usize;
        put_u32_le(&mut b, glyph_off, 0x5280_001a);
        write_file(dyld_dir.join("dyld_shared_cache_arm64e"), &b, 0o555).unwrap();
        chmod(dyld_dir.join("dyld_shared_cache_arm64e"), 0o555).unwrap();

        // Wrong word at MAC_NATIVE_GLYPH_ADDR must be rejected by the SHA-256 sum check.
        let mut bad = b.clone();
        put_u32_le(&mut bad, glyph_off, 0xdead_beef);
        let ctx = PatchContext::select_code_patches(&dyld_dir);
        assert!(ctx.apply_code_patches(&mut bad).is_err());

        // Seed IconServices store.index + unrelated file + symlink to verify clear_mac_icon_indexes.
        let icon_dir = root.join("private/var/folders/zz/zyxvpxvq6csfxvn_n0000000000000/C/com.apple.iconservices");
        mkdir_all(&icon_dir, 0o755).unwrap();
        let store_index = icon_dir.join("store.index");
        let other_file = icon_dir.join("store.data");
        write_file(&store_index, b"old-index", 0o644).unwrap();
        write_file(&other_file, b"keep-data", 0o644).unwrap();
        // Stamp at mac-4 so mac-5 upgrade skips repair_macos_data and clears store.index.
        let stamp_path = root.join("System/Library/Caches/idroid/cache-patches.version");
        mkdir_all(stamp_path.parent().unwrap(), 0o755).unwrap();
        write_file(&stamp_path, b"mac-4\n", 0o644).unwrap();
        fs::create_dir(root.join(MAC_ICON_RETRY)).unwrap(); // cannot atomically write retry state

        refresh_mac_cache_patches(root).unwrap();

        assert_eq!(read_file(&stamp_path).unwrap(), MAC_CACHE_PATCH_VERSION.as_bytes());
        assert!(!store_index.exists(), "store.index must be cleared on mac-5 upgrade");
        assert!(other_file.exists(), "unrelated icon store files must be preserved");
        let after = read_file(dyld_dir.join("dyld_shared_cache_arm64e")).unwrap();
        assert_eq!(u32_le(&after, 0x100c), 0x5280_0008);
        assert_eq!(u32_le(&after, glyph_off), 0x5280_001a);

        // Newer code-only upgrades must preserve a rebuilt index from mac-5.
        write_file(&store_index, b"rebuilt", 0o644).unwrap();
        write_file(&stamp_path, b"mac-5\n", 0o644).unwrap();
        refresh_mac_cache_patches(root).unwrap();
        assert_eq!(read_file(&stamp_path).unwrap(), MAC_CACHE_PATCH_VERSION.as_bytes());
        assert_eq!(read_file(&store_index).unwrap(), b"rebuilt");
        fs::remove_dir(root.join(MAC_ICON_RETRY)).unwrap();
        let pending = mac_icon_indexes(root).unwrap().pop().unwrap().1;
        write_icon_retries(&root.join(MAC_ICON_RETRY), &[pending]).unwrap();
        refresh_mac_cache_patches(root).unwrap();
        assert!(!store_index.exists());
    }

    fn write_method_image(bytes: &mut [u8], vmaddr: u64, image_name: &str, signature: &[u32], code_offset: usize) {
        const FILE_OFFSET: usize = 0x2000;
        let code_file_offset = FILE_OFFSET + code_offset;
        let dylib_size = (24 + image_name.len() + 1 + 7) & !7;
        let segment_offset = FILE_OFFSET + 32 + dylib_size;
        put_u32_le(bytes, FILE_OFFSET, MACH_MAGIC_64);
        put_u32_le(bytes, FILE_OFFSET + 4, CPU_TYPE_ARM64);
        put_u32_le(bytes, FILE_OFFSET + 8, 2);
        put_u32_le(bytes, FILE_OFFSET + 12, 6);
        put_u32_le(bytes, FILE_OFFSET + 16, 2);
        put_u32_le(bytes, FILE_OFFSET + 20, (dylib_size + 152) as u32);

        let dylib = FILE_OFFSET + 32;
        put_u32_le(bytes, dylib, LC_ID_DYLIB);
        put_u32_le(bytes, dylib + 4, dylib_size as u32);
        put_u32_le(bytes, dylib + 8, 24);
        bytes[dylib + 24..dylib + 24 + image_name.len()].copy_from_slice(image_name.as_bytes());

        put_u32_le(bytes, segment_offset, LC_SEGMENT_64);
        put_u32_le(bytes, segment_offset + 4, 152);
        bytes[segment_offset + 8..segment_offset + 14].copy_from_slice(b"__TEXT");
        put_u64_le(bytes, segment_offset + 24, vmaddr);
        put_u64_le(bytes, segment_offset + 32, 0x1000);
        put_u64_le(bytes, segment_offset + 48, 0x1000);
        put_u32_le(bytes, segment_offset + 56, 5);
        put_u32_le(bytes, segment_offset + 60, 5);
        put_u32_le(bytes, segment_offset + 64, 1);
        let section = segment_offset + 72;
        bytes[section..section + 6].copy_from_slice(b"__text");
        bytes[section + 16..section + 22].copy_from_slice(b"__TEXT");
        put_u64_le(bytes, section + 32, vmaddr + code_offset as u64);
        put_u64_le(bytes, section + 40, 0x100);
        put_u32_le(bytes, section + 48, code_offset as u32);
        put_u32_le(bytes, section + 64, SECT_INSTR_PURE);
        for (index, word) in signature.iter().copied().enumerate() {
            put_u32_le(bytes, code_file_offset + index * 4, word);
        }
    }

    fn dual_sim_fixture(uuid: &str, core_addr: u64, status_addr: u64) -> (TempDir, PathBuf) {
        dual_sim_fixture_with_sections(uuid, core_addr, status_addr, 0x200, 0x200)
    }

    fn dual_sim_fixture_with_sections(
        uuid: &str,
        core_addr: u64,
        status_addr: u64,
        core_section_offset: usize,
        status_section_offset: usize,
    ) -> (TempDir, PathBuf) {
        let temp = TempDir::new();
        let root = temp.path().join("root");
        let cache = root.join("private/preboot/Cryptexes/OS").join(crate::install::IOS_CACHE_DIR);
        fs::create_dir_all(&cache).unwrap();
        let mut main = vec![0u8; 0x600];
        main[..15].copy_from_slice(b"dyld_v1  arm64e");
        main[0x58..0x68].copy_from_slice(&u128::from_str_radix(uuid, 16).unwrap().to_be_bytes());
        put_u32_le(&mut main, 0x18, 0x100);
        put_u32_le(&mut main, 0x1c, 2);
        put_u64_le(&mut main, 0x100, core_addr);
        put_u32_le(&mut main, 0x118, 0x200);
        put_u64_le(&mut main, 0x120, status_addr);
        put_u32_le(&mut main, 0x138, 0x300);
        let core_name = b"/System/Library/Frameworks/CoreTelephony.framework/CoreTelephony\0";
        let status_name = b"/System/Library/PrivateFrameworks/SystemStatusServer.framework/SystemStatusServer\0";
        main[0x200..0x200 + core_name.len()].copy_from_slice(core_name);
        main[0x300..0x300 + status_name.len()].copy_from_slice(status_name);
        write_file(cache.join("dyld_shared_cache_arm64e"), &main, 0o644).unwrap();
        let mut core = patch_cache_file(0x1000);
        put_u64_le(&mut core, 0x60, core_addr);
        write_method_image(
            &mut core,
            core_addr,
            "/System/Library/Frameworks/CoreTelephony.framework/CoreTelephony",
            &[
                0x9103_83fd,
                0xaa02_03f3,
                0xaa00_03f4,
                0xaa01_03e2,
                0x9400_0000,
                NativeDualSimPatch::CoreTelephony.original(),
            ],
            core_section_offset,
        );
        for (index, word) in [
            0x9103_83fd,
            0xaa02_03f3,
            0xaa00_03f4,
            0xaa01_03e2,
            0x9400_0000,
            NativeDualSimPatch::CoreTelephony.original(),
        ]
        .into_iter()
        .enumerate()
        {
            put_u32_le(&mut core, 0x1040 + index * 4, word);
        }
        write_file(cache.join("dyld_shared_cache_arm64e.01"), &core, 0o644).unwrap();

        let mut status = patch_cache_file(0x1000);
        put_u64_le(&mut status, 0x60, status_addr);
        write_method_image(
            &mut status,
            status_addr,
            "/System/Library/PrivateFrameworks/SystemStatusServer.framework/SystemStatusServer",
            &[
                0xf940_1668,
                0xb400_0448,
                0xf940_1100,
                0xf100_029f,
                NativeDualSimPatch::SystemStatus.original(),
                0x1a9f_17e9,
            ],
            status_section_offset,
        );
        for (index, word) in [
            0xf940_1668,
            0xb400_0448,
            0xf940_1100,
            0xf100_029f,
            NativeDualSimPatch::SystemStatus.original(),
            0x1a9f_17e9,
        ]
        .into_iter()
        .enumerate()
        {
            put_u32_le(&mut status, 0x1040 + index * 4, word);
        }
        write_file(cache.join("dyld_shared_cache_arm64e.71"), &status, 0o644).unwrap();
        (temp, root)
    }

    #[test]
    fn native_dual_sim_patch_discovers_signatures_without_build_uuid_or_fixed_addresses() {
        let (_temp, root) = dual_sim_fixture("0123456789abcdef0123456789abcdef", 0x8a000, 0x9b000);
        let cache = root.join("private/preboot/Cryptexes/OS").join(crate::install::IOS_CACHE_DIR);
        let alias = root.join(crate::install::IOS_CACHE_DIR);
        fs::create_dir_all(alias.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(&cache, &alias).unwrap();
        assert_eq!(native_dual_sim_cache_dirs(&root).unwrap().len(), 1);
        assert!(!v54_native_cellular_dual_sim_patch_is_current(&root, true).unwrap());
        sync_v54_native_cellular_dual_sim_patch(&root, true).unwrap();
        assert!(v54_native_cellular_dual_sim_patch_is_current(&root, true).unwrap());
        let sites = native_dual_sim_sites(&root).unwrap();
        for patch in [NativeDualSimPatch::CoreTelephony, NativeDualSimPatch::SystemStatus] {
            assert!(!native_dual_sim_marker(sites[patch.index()].as_ref().unwrap(), patch).unwrap().unwrap().legacy);
        }
        let core = sites[NativeDualSimPatch::CoreTelephony.index()].as_ref().unwrap();
        let status = sites[NativeDualSimPatch::SystemStatus.index()].as_ref().unwrap();
        assert_eq!(native_dual_sim_word(core).unwrap(), INSN_NOP);
        assert_eq!(native_dual_sim_word(status).unwrap(), NativeDualSimPatch::SystemStatus.patched());
        sync_v54_native_cellular_dual_sim_patch(&root, false).unwrap();
        assert!(v54_native_cellular_dual_sim_patch_is_current(&root, false).unwrap());
        assert_eq!(native_dual_sim_word(core).unwrap(), NativeDualSimPatch::CoreTelephony.original());
        assert_eq!(native_dual_sim_word(status).unwrap(), NativeDualSimPatch::SystemStatus.original());
    }

    #[test]
    fn native_dual_sim_patch_reads_modern_dyld_image_table() {
        let (_temp, root) = dual_sim_fixture("0123456789abcdef0123456789abcdef", 0x8a000, 0x9b000);
        let cache = native_dual_sim_cache_dirs(&root).unwrap().remove(0);
        let main_path = cache.join("dyld_shared_cache_arm64e");
        let mut main = read_file(&main_path).unwrap();
        put_u32_le(&mut main, 0x18, 0);
        put_u32_le(&mut main, 0x1c, 0);
        put_u32_le(&mut main, 0x1c0, 0x100);
        put_u32_le(&mut main, 0x1c4, 2);
        write_file(&main_path, &main, 0o644).unwrap();

        assert!(sync_v54_native_cellular_dual_sim_patch(&root, true).unwrap());
        assert!(v54_native_cellular_dual_sim_patch_is_current(&root, true).unwrap());
        sync_v54_native_cellular_dual_sim_patch(&root, false).unwrap();
    }

    #[test]
    fn native_dual_sim_patch_preflights_both_methods_and_rejects_ambiguous_or_tampered_context() {
        let (_temp, root) = dual_sim_fixture("fedcba98765432100123456789abcdef", 0x18a000, 0x19b000);
        let cache = native_dual_sim_cache_dirs(&root).unwrap().remove(0);
        let core_path = cache.join("dyld_shared_cache_arm64e.01");
        let mut core = read_file(&core_path).unwrap();
        for (i, word) in [
            0x9103_83fd,
            0xaa02_03f3,
            0xaa00_03f4,
            0xaa01_03e2,
            0x9400_0000,
            NativeDualSimPatch::CoreTelephony.original(),
        ]
        .into_iter()
        .enumerate()
        {
            put_u32_le(&mut core, 0x2240 + i * 4, word);
        }
        write_file(&core_path, &core, 0o644).unwrap();
        assert!(!sync_v54_native_cellular_dual_sim_patch(&root, true).unwrap());
        assert_eq!(u32_le(&read_file(&core_path).unwrap(), 0x2214), NativeDualSimPatch::CoreTelephony.original());

        put_u32_le(&mut core, 0x2240 + 20, 0xfeed_beef);
        put_u32_le(&mut core, 0x2204, 0xfeed_beef);
        write_file(&core_path, &core, 0o644).unwrap();
        assert!(!sync_v54_native_cellular_dual_sim_patch(&root, true).unwrap());
        assert_eq!(u32_le(&read_file(&core_path).unwrap(), 0x2214), NativeDualSimPatch::CoreTelephony.original());
    }
    #[test]
    fn native_dual_sim_status_signature_must_fit_inside_its_code_section() {
        let (_temp, root) = dual_sim_fixture("fedcba98765432100123456789abcdef", 0x18a000, 0x19b000);
        let cache = native_dual_sim_cache_dirs(&root).unwrap().remove(0);
        let status_path = cache.join("dyld_shared_cache_arm64e.71");
        let mut status = read_file(&status_path).unwrap();

        // Put the target at the last word of __text and its required cset just
        // outside the section. Bytes beyond the section must not complete it.
        put_u32_le(&mut status, 0x2210, 0xfeed_beef);
        for (index, word) in [
            0xf940_1668,
            0xb400_0448,
            0xf940_1100,
            0xf100_029f,
            NativeDualSimPatch::SystemStatus.original(),
            0x1a9f_17e9,
        ]
        .into_iter()
        .enumerate()
        {
            put_u32_le(&mut status, 0x22ec + index * 4, word);
        }
        write_file(&status_path, &status, 0o644).unwrap();

        let sites = native_dual_sim_sites(&root).unwrap();
        assert!(sites[NativeDualSimPatch::SystemStatus.index()].is_none());
        assert!(!sync_v54_native_cellular_dual_sim_patch(&root, true).unwrap());
        assert_eq!(u32_le(&read_file(&status_path).unwrap(), 0x22fc), NativeDualSimPatch::SystemStatus.original());
        assert!(!cache.join(NativeDualSimPatch::CoreTelephony.marker()).exists());
        assert!(!cache.join(NativeDualSimPatch::SystemStatus.marker()).exists());
    }

    fn legacy_native_marker(patch: NativeDualSimPatch, mode: u32, applied: bool) -> Vec<u8> {
        let heading = match patch {
            NativeDualSimPatch::CoreTelephony => "oneios native cellular dual-sim patch v1\n",
            NativeDualSimPatch::SystemStatus => "oneios native cellular status dual-sim patch v1\n",
        };
        format!(
            "{heading}uuid {}\naddress {:x}\noriginal {:08x}\npatched {:08x}\nmode {:03o} {}\n",
            patch.legacy_uuid(),
            patch.legacy_address(),
            patch.original(),
            patch.patched(),
            mode,
            if applied { "applied" } else { "pending" }
        )
        .into_bytes()
    }

    fn status_ccmp_sets_equal(query_result: u64, capability: u64, instruction: u32) -> bool {
        assert_eq!((instruction >> 12) & 0xf, 0); // EQ
        assert_eq!((instruction >> 5) & 0x1f, 21); // Xn
        if query_result != 0 {
            return instruction & 4 != 0; // fallback NZCV #0 has Z clear
        }
        let operand = if instruction & (1 << 11) != 0 {
            u64::from((instruction >> 16) & 0x1f)
        } else {
            assert_eq!((instruction >> 16) & 0x1f, 21); // X21
            capability
        };
        capability == operand
    }

    #[test]
    fn native_dual_sim_status_patch_preserves_query_failure_and_normalizes_success() {
        let patch = NativeDualSimPatch::SystemStatus;
        assert_eq!(patch.original(), 0xfa42_0aa0);
        assert_eq!(patch.patched(), 0xfa55_02a0);
        assert!(status_ccmp_sets_equal(0, 2, patch.original()));
        assert!(!status_ccmp_sets_equal(0, 1, patch.original()));
        for capability in [0, 1, 2, u64::MAX] {
            assert!(status_ccmp_sets_equal(0, capability, patch.patched()));
            assert!(!status_ccmp_sets_equal(1, capability, patch.patched()));
        }
    }

    #[test]
    fn native_dual_sim_patch_migrates_and_restores_exact_legacy_markers() {
        let (_temp, root) = dual_sim_fixture_with_sections(
            "5ecb950532b932afbb5beee0ff200944",
            0x19e9_bf000,
            0x2bcc_53000,
            0x3f0,
            0x20c,
        );
        let cache = native_dual_sim_cache_dirs(&root).unwrap().remove(0);
        for patch in [NativeDualSimPatch::CoreTelephony, NativeDualSimPatch::SystemStatus] {
            write_file(cache.join(patch.marker()), &legacy_native_marker(patch, 0o644, true), 0o600).unwrap();
        }

        sync_v54_native_cellular_dual_sim_patch(&root, true).unwrap();
        let sites = native_dual_sim_sites(&root).unwrap();
        for patch in [NativeDualSimPatch::CoreTelephony, NativeDualSimPatch::SystemStatus] {
            let site = sites[patch.index()].as_ref().unwrap();
            let owner = native_dual_sim_marker(site, patch).unwrap().unwrap();
            assert!(!owner.legacy, "legacy marker was not upgraded");
            assert_eq!(native_dual_sim_word(site).unwrap(), patch.patched());
        }

        let (_temp, root) = dual_sim_fixture_with_sections(
            "5ecb950532b932afbb5beee0ff200944",
            0x19e9_bf000,
            0x2bcc_53000,
            0x3f0,
            0x20c,
        );
        let cache = native_dual_sim_cache_dirs(&root).unwrap().remove(0);
        let sites = native_dual_sim_sites(&root).unwrap();
        for patch in [NativeDualSimPatch::CoreTelephony, NativeDualSimPatch::SystemStatus] {
            let site = sites[patch.index()].as_ref().unwrap();
            map_file(&site.file, |bytes| {
                put_u32_le(bytes, site.offset, patch.patched());
                Ok(())
            })
            .unwrap();
            write_file(cache.join(patch.marker()), &legacy_native_marker(patch, 0o644, true), 0o600).unwrap();
        }
        sync_v54_native_cellular_dual_sim_patch(&root, false).unwrap();
        let sites = native_dual_sim_sites(&root).unwrap();
        for patch in [NativeDualSimPatch::CoreTelephony, NativeDualSimPatch::SystemStatus] {
            let site = sites[patch.index()].as_ref().unwrap();
            assert_eq!(native_dual_sim_word(site).unwrap(), patch.original());
            assert!(native_dual_sim_marker(site, patch).unwrap().is_none());
        }
    }
    #[test]
    fn native_dual_sim_unknown_context_is_nonblocking_and_never_patches_a_decoy() {
        let (_temp, root) = dual_sim_fixture("fedcba98765432100123456789abcdef", 0x18a000, 0x19b000);
        let cache = native_dual_sim_cache_dirs(&root).unwrap().remove(0);
        let core_path = cache.join("dyld_shared_cache_arm64e.01");
        let mut core = read_file(&core_path).unwrap();
        put_u32_le(&mut core, 0x2204, 0xfeed_beef);
        write_file(&core_path, &core, 0o644).unwrap();

        assert!(v54_native_cellular_dual_sim_patch_is_current(&root, true).unwrap());
        assert!(!sync_v54_native_cellular_dual_sim_patch(&root, true).unwrap());
        assert_eq!(u32_le(&read_file(&core_path).unwrap(), 0x2214), NativeDualSimPatch::CoreTelephony.original());
        let status_path = cache.join("dyld_shared_cache_arm64e.71");
        assert_eq!(u32_le(&read_file(&status_path).unwrap(), 0x2210), NativeDualSimPatch::SystemStatus.original());
        assert!(!cache.join(NativeDualSimPatch::CoreTelephony.marker()).exists());
        assert!(!cache.join(NativeDualSimPatch::SystemStatus.marker()).exists());

        // Silence is allowed only for a clean unsupported adaptation. If an older
        // owned patch remains, the missing context must still refuse preparation.
        let marker = cache.join(NativeDualSimPatch::CoreTelephony.marker());
        let contents = legacy_native_marker(NativeDualSimPatch::CoreTelephony, 0o644, true);
        write_file(&marker, &contents, 0o600).unwrap();
        assert!(v54_native_cellular_dual_sim_patch_is_current(&root, true).is_err());
        assert!(sync_v54_native_cellular_dual_sim_patch(&root, true).is_err());
        assert_eq!(read_file(&marker).unwrap(), contents);
        assert_eq!(read_file(&core_path).unwrap(), core);
    }

    #[test]
    fn native_dual_sim_unknown_context_check_keeps_status_channel_clean() {
        // The switch expects exactly one combined status line from prepare-v54 --check.
        // Run the real unknown-context fixture without libtest's output capture so a
        // diagnostic from the cache eligibility check cannot be hidden by the harness.
        let result = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "cache::tests::native_dual_sim_unknown_context_is_nonblocking_and_never_patches_a_decoy",
                "--nocapture",
            ])
            .output()
            .unwrap();
        assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stdout));
        assert!(String::from_utf8_lossy(&result.stdout).contains("1 passed; 0 failed"));
        assert!(result.stderr.is_empty(), "unexpected check output: {}", String::from_utf8_lossy(&result.stderr));
    }
}
