// SPDX-License-Identifier: GPL-3.0-or-later

//! A quarter-turn copy of an iOS display framebuffer (BGRA8) into a panel buffer (RGBA8, the byte order the scanout
//! link takes; the 2D engine swaps the channels as it copies) on the A740's 2D engine, as one IB for the
//! compositor's own KGSL context. KGSL on the Tab S9 cannot preempt, so a copy on any other context runs behind the
//! compositor's next frame; on the compositor's context, submitted at SwapEnd, it runs right after the frame it
//! copies. The words are NativeMetal V2's own (`rotblit_words`, generated from its emitter and checked against it by
//! tests/rotblit.rs); this module only puts in the two addresses and the turn.

use crate::rotblit_words as w;

/// Which way the framebuffer turns onto the panel (`a6xx_rotation`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Turn {
    Quarter = 1,
    ThreeQuarters = 3,
}

/// Whether a framebuffer and a panel buffer have the sizes the words were made for.
pub fn fits(src: (u32, u32, u32), dst: (u32, u32, u32)) -> bool {
    src == (w::SRC_WIDTH, w::SRC_HEIGHT, w::SRC_STRIDE) && dst == (w::DST_WIDTH, w::DST_HEIGHT, w::DST_STRIDE)
}

/// The IB's words: copy the framebuffer at GPU address `src` into the panel buffer at `dst`, turned by `turn`.
/// Both addresses must be in the context that runs the IB and 64-byte aligned (as KGSL's allocations are).
pub fn words(src: u64, dst: u64, turn: Turn) -> Vec<u32> {
    let mut out = w::WORDS.to_vec();
    out[w::SRC_AT] = src as u32;
    out[w::SRC_AT + 1] = (src >> 32) as u32;
    out[w::DST_AT] = dst as u32;
    out[w::DST_AT + 1] = (dst >> 32) as u32;
    for at in w::TURN_AT {
        out[at] = (out[at] & !7) | turn as u32;
    }
    out
}

/// The same copy from a framebuffer V2 compressed in place (UBWC 4) at `src`: its flags at `src`, its pixels at
/// `src + UBWC_PIXELS`, [`w::UBWC_BYTES`] in all.
pub fn words_ubwc(src: u64, dst: u64, turn: Turn) -> Vec<u32> {
    let mut out = w::WORDS_UBWC.to_vec();
    let pixels = src + w::UBWC_PIXELS;
    out[w::UBWC_PIXELS_AT] = pixels as u32;
    out[w::UBWC_PIXELS_AT + 1] = (pixels >> 32) as u32;
    out[w::UBWC_FLAGS_AT] = src as u32;
    out[w::UBWC_FLAGS_AT + 1] = (src >> 32) as u32;
    out[w::DST_AT] = dst as u32;
    out[w::DST_AT + 1] = (dst >> 32) as u32;
    for at in w::TURN_AT {
        out[at] = (out[at] & !7) | turn as u32;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_template_is_the_emitters_quarter_turn_from_its_own_addresses() {
        assert_eq!(words(0x1_0000_0000, 0x2_0000_0000, Turn::Quarter), w::WORDS.to_vec());
    }

    #[test]
    fn the_compressed_copy_differs_only_in_its_addresses_and_turn() {
        assert_eq!(words_ubwc(0x1_0000_0000, 0x2_0000_0000, Turn::Quarter), w::WORDS_UBWC.to_vec());
        let a = words_ubwc(0x1_0000_0000, 0x2_0000_0000, Turn::Quarter);
        let b = words_ubwc(0xf_2345_6000, 0xe_8765_4000, Turn::ThreeQuarters);
        let changed: Vec<usize> = (0..a.len()).filter(|&i| a[i] != b[i]).collect();
        let mut places = vec![
            w::UBWC_PIXELS_AT,
            w::UBWC_PIXELS_AT + 1,
            w::UBWC_FLAGS_AT,
            w::UBWC_FLAGS_AT + 1,
            w::DST_AT,
            w::DST_AT + 1,
            w::TURN_AT[0],
            w::TURN_AT[1],
        ];
        places.sort_unstable();
        places.dedup();
        assert_eq!(changed, places);
        assert_eq!((b[w::UBWC_PIXELS_AT], b[w::UBWC_PIXELS_AT + 1]), (0x2345_6000 + 81920, 0xf));
        assert_eq!((b[w::UBWC_FLAGS_AT], b[w::UBWC_FLAGS_AT + 1]), (0x2345_6000, 0xf));
    }

    #[test]
    fn only_the_addresses_and_the_turn_change() {
        let a = words(0x1_0000_0000, 0x2_0000_0000, Turn::Quarter);
        let b = words(0xf_2345_6000, 0xe_8765_4000, Turn::ThreeQuarters);
        let changed: Vec<usize> = (0..a.len()).filter(|&i| a[i] != b[i]).collect();
        let mut places = vec![w::SRC_AT, w::SRC_AT + 1, w::DST_AT, w::DST_AT + 1, w::TURN_AT[0], w::TURN_AT[1]];
        places.sort_unstable();
        assert_eq!(changed, places);
        assert_eq!((b[w::SRC_AT], b[w::SRC_AT + 1]), (0x2345_6000, 0xf));
        assert_eq!((b[w::DST_AT], b[w::DST_AT + 1]), (0x8765_4000, 0xe));
        assert!(w::TURN_AT.iter().all(|&at| b[at] & 7 == 3));
    }

    #[test]
    fn the_words_are_whole_pm4_packets() {
        // Every packet is type 4 (registers) or type 7 (opcodes) and ends inside the IB.
        let words = words(0x1_0000_0000, 0x2_0000_0000, Turn::Quarter);
        let mut i = 0;
        while i < words.len() {
            let h = words[i];
            let count = match h >> 28 {
                4 => h & 0x7f,
                7 => h & 0x3fff,
                kind => panic!("word {i} is a type {kind} header"),
            } as usize;
            i += 1 + count;
        }
        assert_eq!(i, words.len());
    }

    #[test]
    fn only_the_tab_s9_panel_sizes_fit() {
        assert!(fits((1600, 2560, 6400), (2560, 1600, 11264)));
        assert!(!fits((1440, 3120, 5760), (3120, 1440, 12480)));
        assert!(!fits((1600, 2560, 6656), (2560, 1600, 11264)));
    }
}
