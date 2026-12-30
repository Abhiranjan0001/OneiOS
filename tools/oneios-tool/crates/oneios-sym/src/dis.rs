//! `sym dis ADDR [COUNT]` and `sym macho dis FILE VMA [COUNT]`: pure-Rust ARM64/arm64e disassembly using
//! `yaxpeax-arm` (`yaxpeax-arch`), with reached branch targets and `adrp` + `add`/load/store addresses annotated via
//! symbol, stub, C-string, CFString, and pointer-target callbacks.

use crate::cache::{branch_target, Cache};
use anyhow::{bail, Result};
use yaxpeax_arch::{Arch, Decoder, U8Reader};
use yaxpeax_arm::armv8::a64::ARMv8;

/// The page an `adrp` gives (`pc`'s 4 KiB page plus its immediate) and its destination register.
pub fn adrp(word: u32, pc: u64) -> Option<(u32, u64)> {
    if word & 0x9f00_0000 != 0x9000_0000 {
        return None;
    }
    let immlo = (word >> 29) & 3;
    let immhi = (word >> 5) & 0x7ffff;
    let imm = (((immhi << 2) | immlo) << 11) as i32 >> 11; // sign-extended imm21, in pages
    Some((word & 31, (pc & !0xfff).wrapping_add_signed(i64::from(imm) << 12)))
}

/// What an instruction that adds an offset to its base register does with the sum.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Then {
    /// `add Xd, Xn, #imm`: Xd holds the sum (a page plus an offset is still an address to follow).
    Holds(u32),
    /// A load into a general register: the register no longer holds a page.
    Loads(u32),
    /// A store, or a load into a SIMD register: no general register changes.
    Nothing,
}

/// What an instruction adds to the page in its base register: (base register, offset, what then) for
/// `add Xd, Xn, #imm` (64-bit, no shift or LSL #12) and for a load or store with an unsigned scaled offset.
pub fn page_offset(word: u32) -> Option<(u32, u64, Then)> {
    let (rd, rn) = (word & 31, (word >> 5) & 31);
    if word & 0xff80_0000 == 0x9100_0000 {
        let imm = u64::from((word >> 10) & 0xfff);
        return Some((rn, if word & (1 << 22) != 0 { imm << 12 } else { imm }, Then::Holds(rd)));
    }
    if word & 0x3b00_0000 == 0x3900_0000 {
        let size = word >> 30;
        let simd = word & (1 << 26) != 0;
        let opc = (word >> 22) & 3;
        let scale = if simd && size == 0 && opc & 2 != 0 { 4 } else { size };
        // opc 01, 10, 11 of a general register load into it
        let then = if !simd && opc != 0 { Then::Loads(rd) } else { Then::Nothing };
        return Some((rn, u64::from((word >> 10) & 0xfff) << scale, then));
    }
    None
}

/// The target of a conditional branch (b.cond, cbz/cbnz, tbz/tbnz) at `pc`.
pub fn cond_target(word: u32, pc: u64) -> Option<u64> {
    let imm19 = || (((word >> 5) & 0x7ffff) << 13) as i32 >> 13;
    let off = if word & 0xff00_0010 == 0x5400_0000 || word & 0x7e00_0000 == 0x3400_0000 {
        imm19()
    } else if word & 0x7e00_0000 == 0x3600_0000 {
        (((word >> 5) & 0x3fff) << 18) as i32 >> 18
    } else {
        return None;
    };
    Some(pc.wrapping_add_signed(i64::from(off) * 4))
}

/// Fallback mnemonic table for common ARMv8.3/8.5 HINT/PAC/BTI encodings in case the primary decoder rejects them.
fn arm64e_hint_fallback(word: u32) -> Option<&'static str> {
    match word {
        0xd503_20ff => Some("xpaclri"),
        0xd503_231f => Some("paciaz"),
        0xd503_233f => Some("paciasp"),
        0xd503_235f => Some("pacibz"),
        0xd503_237f => Some("pacibsp"),
        0xd503_239f => Some("autiaz"),
        0xd503_23bf => Some("autiasp"),
        0xd503_23df => Some("autibz"),
        0xd503_23ff => Some("autibsp"),
        0xd503_241f => Some("bti"),
        0xd503_245f => Some("bti c"),
        0xd503_249f => Some("bti j"),
        0xd503_24df => Some("bti jc"),
        _ => None,
    }
}

/// Pure-Rust AArch64/arm64e instruction decoding via `yaxpeax-arm`, upgrading BTI/PAC HINT aliases cleanly.
pub fn decode_word(word: u32) -> Option<String> {
    if let Some(hint) = arm64e_hint_fallback(word) {
        return Some(hint.to_owned());
    }
    let decoder = <ARMv8 as Arch>::Decoder::default();
    let bytes = word.to_le_bytes();
    decoder.decode(&mut U8Reader::new(&bytes)).ok().map(|inst| inst.to_string())
}

fn texts(words: &[u32]) -> Vec<Option<String>> {
    let decoder = <ARMv8 as Arch>::Decoder::default();
    words
        .iter()
        .map(|&w| {
            if let Some(hint) = arm64e_hint_fallback(w) {
                return Some(hint.to_owned());
            }
            let bytes = w.to_le_bytes();
            decoder.decode(&mut U8Reader::new(&bytes)).ok().map(|inst| inst.to_string())
        })
        .collect()
}

/// Disassemble `words` starting at `start`, annotating each reached branch/page target via `name` and `data`.
/// Shared by dyld shared cache (`sym dis`) and standalone Mach-O (`sym macho dis`).
pub fn lines_from_words(
    start: u64,
    words: &[u32],
    name: &dyn Fn(u64) -> Option<String>,
    data: &dyn Fn(u64) -> Option<String>,
) -> Result<Vec<String>> {
    if start & 3 != 0 {
        bail!("dis: {start:#x} is not a multiple of 4");
    }
    let texts = texts(words);
    let mut pages: [Option<u64>; 32] = [None; 32];
    let mut out = Vec::with_capacity(words.len());
    for (i, (&w, text)) in words.iter().zip(texts).enumerate() {
        let pc = start + 4 * i as u64;
        let mut note = None;
        let mut is_data = false;
        if let Some((rd, page)) = adrp(w, pc) {
            pages[rd as usize] = Some(page);
            note = Some(page);
        } else if let Some((rn, off, then)) = page_offset(w) {
            let sum = pages[rn as usize].map(|page| page + off);
            note = sum;
            is_data = true;
            match then {
                Then::Holds(rd) => pages[rd as usize] = sum,
                Then::Loads(rt) => pages[rt as usize] = None,
                Then::Nothing => {}
            }
        } else if let Some((t, _)) = branch_target(w, pc) {
            note = Some(t);
        } else if let Some(t) = cond_target(w, pc) {
            note = Some(t);
        }
        let mut line = format!("{pc:#x}  {w:08x}  {}", text.unwrap_or_else(|| format!(".word {w:#010x}")));
        if let Some(t) = note {
            line.push_str(&format!("    ; {t:#x}"));
            if let Some(n) = name(t).or_else(|| if is_data { data(t) } else { None }) {
                line.push_str(&format!(" {n}"));
            }
        }
        out.push(line);
    }
    Ok(out)
}

/// The lines of `sym dis`: `count` instructions from `start` (unslid), each address named by `name` where it can be;
/// an address an adrp + add/load/store makes that `name` does not know is named by `data` (a C string there, the
/// string or symbol a pointer there points at: fix/s24-fps-heat-camera's reading of selector and string uses).
pub fn lines(
    cache: &Cache,
    start: u64,
    count: u64,
    name: &dyn Fn(u64) -> Option<String>,
    data: &dyn Fn(u64) -> Option<String>,
) -> Result<Vec<String>> {
    if start & 3 != 0 {
        bail!("dis: {start:#x} is not a multiple of 4");
    }
    let mut words = Vec::new();
    for i in 0..count {
        match cache.word(start + 4 * i) {
            Some(w) => words.push(w),
            None if i == 0 => bail!("dis: {start:#x} is not in this copy of the cache"),
            None => break,
        }
    }
    lines_from_words(start, &words, name, data)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_the_hooks_instructions() {
        // 24A446 QuartzCore -[CADisplayMode preferredScale] (0x1844b1758): adrp x8 at 0x1844b1774, ldr x8, [x8, #1920]
        assert_eq!(adrp(0xf0315b88, 0x1844b1778), Some((8, 0x1844b1000 + 1656172544)));
        assert_eq!(page_offset(0xf943c108), Some((8, 1920, Then::Loads(8))));
        // ldrb w8, [x8, #3545]; ldr s8, [x8, #0x104]
        assert_eq!(page_offset(0x39776508), Some((8, 3545, Then::Loads(8))));
        assert_eq!(page_offset(0xbd410508), Some((8, 0x104, Then::Nothing)));
        // add x0, x8, #0x680
        assert_eq!(page_offset(0x911a0100), Some((8, 0x680, Then::Holds(0))));
        // tbnz w8, #0, +0xc0 (the plug-in's branch word 0x37000608 at 0x184461928 -> 0x1844619e8)
        assert_eq!(cond_target(0x37000608, 0x184461928), Some(0x1844619e8));
        // cbnz w8, #84; b.ne #76
        assert_eq!(cond_target(0x350002a8, 0x1000), Some(0x1054));
        assert_eq!(cond_target(0x54000261, 0x1000), Some(0x104c));
    }

    #[test]
    fn yaxpeax_decodes_arm64e_pac_and_branch_instructions() {
        // pacibsp, autibsp, braa x16, x17, blraa x8, x9, retab, retaa, bti c
        for (word, expect) in [
            (0xd503_237f, "pacibsp"),
            (0xd503_23ff, "autibsp"),
            (0xd71f_0a11, "braa"),
            (0xd73f_0909, "blraa"),
            (0xd65f_0fff, "retab"),
            (0xd65f_0bff, "retaa"),
            (0xd503_245f, "bti"),
        ] {
            let text = decode_word(word).unwrap_or_else(|| panic!("failed to decode {word:#010x}"));
            assert!(text.contains(expect), "{word:#010x} decoded as {text:?}, expected {expect:?}");
        }
    }
}
