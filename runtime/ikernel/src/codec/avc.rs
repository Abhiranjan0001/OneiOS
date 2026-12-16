// SPDX-License-Identifier: GPL-3.0-or-later
//! Progressive AVC reference-picture tracking for VideoToolbox. Read only the
//! headers needed to follow H.264 section 8.2.5, never the compressed pixels.

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Frame {
    pub(super) frame_num: u32,
    pub(super) from_idr: u32,
    pub(super) pts: i64,
    pub(super) scale: i32,
    pub(super) long_term: Option<u32>,
    pub(super) reference: bool,
}

#[derive(Debug, Eq, PartialEq)]
pub(super) struct Picture {
    pub(super) current: Frame,
    pub(super) references: Vec<Frame>,
    pub(super) short_count: u32,
    pub(super) long_count: u32,
}

#[derive(Default)]
pub(super) struct Dpb {
    sequence: Option<Sps>,
    frames: Vec<Frame>,
    index: Option<u32>,
    prev_ref: u32,
    long_limit: u32,
    short_count: u32,
    long_count: u32,
}

/// Bounded EBSP reader. A slice may contain megabytes of compressed pixels,
/// but reference marking is entirely in the header.
struct Bits<'a> {
    input: &'a [u8],
    byte: u8,
    left: u8,
    zeroes: u8,
}

impl<'a> Bits<'a> {
    fn nal(nal: &'a [u8], kind: u8) -> Option<Self> {
        let (&header, input) = nal.split_first()?;
        if header & 0x9f != kind {
            return None;
        }
        Some(Self { input: &input[..input.len().min(4096)], byte: 0, left: 0, zeroes: 0 })
    }

    fn bit(&mut self) -> Option<bool> {
        if self.left == 0 {
            let (&next, rest) = self.input.split_first()?;
            self.input = rest;
            self.byte = next;
            if self.zeroes == 2 && self.byte == 3 {
                let (&byte, rest) = self.input.split_first()?;
                if byte > 3 {
                    return None;
                }
                self.input = rest;
                self.byte = byte;
                self.zeroes = 0;
            }
            self.zeroes = if self.byte == 0 { (self.zeroes + 1).min(2) } else { 0 };
            self.left = 8;
        }
        self.left -= 1;
        Some(self.byte & (1 << self.left) != 0)
    }

    fn read(&mut self, count: u32) -> Option<u32> {
        let mut value = 0;
        for _ in 0..count {
            value = value << 1 | u32::from(self.bit()?);
        }
        Some(value)
    }

    fn ue(&mut self) -> Option<u32> {
        let mut n = 0;
        while !self.bit()? {
            n += 1;
            if n > 30 {
                return None;
            }
        }
        Some((1 << n) - 1 + self.read(n)?)
    }

    fn bounded(&mut self, max: u32) -> Option<u32> {
        self.ue().filter(|&n| n <= max)
    }

    fn se(&mut self) -> Option<i32> {
        let code = self.ue()? as i32;
        Some(if code & 1 != 0 { (code + 1) / 2 } else { -code / 2 })
    }

    fn scaling_list(&mut self, size: usize) -> Option<()> {
        let mut scale = 8;
        for _ in 0..size {
            scale = (scale + self.se()?).rem_euclid(256);
            if scale == 0 {
                break;
            }
        }
        Some(())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Sps {
    id: u32,
    bits: u32,
    poc: u32,
    poc_bits: u32,
    capacity: usize,
}

impl Sps {
    fn parse(nal: &[u8]) -> Option<Self> {
        let mut r = Bits::nal(nal, 7)?;
        let profile = r.read(8)?;
        r.read(16)?; // constraints, level
        let id = r.bounded(31)?;
        match profile {
            66 | 77 | 88 => {}
            100 | 110 => {
                if r.ue()? != 1 {
                    return None;
                } // 4:2:0
                r.bounded(2)?;
                r.bounded(2)?;
                r.bit()?;
                if r.bit()? {
                    for i in 0..8 {
                        if r.bit()? {
                            r.scaling_list(if i < 6 { 16 } else { 64 })?;
                        }
                    }
                }
            }
            _ => return None,
        }
        let bits = 4 + r.bounded(12)?;
        let poc = r.bounded(2)?;
        let poc_bits = match poc {
            0 => 4 + r.bounded(12)?,
            1 => {
                let always_zero = r.bit()?;
                r.se()?;
                r.se()?;
                for _ in 0..r.bounded(255)? {
                    r.se()?;
                }
                u32::from(!always_zero)
            }
            _ => 0,
        };
        let capacity = r.bounded(16)?.max(1) as usize;
        r.bit()?; // gaps flag: no synthesized references on a gap
        r.ue()?;
        r.ue()?;
        if !r.bit()? {
            return None;
        } // frame_mbs_only_flag
        r.bit()?;
        if r.bit()? {
            for _ in 0..4 {
                r.ue()?;
            }
        }
        r.bit()?; // VUI does not affect reference marking
        Some(Self { id, bits, poc, poc_bits, capacity })
    }
}

struct Pps {
    id: u32,
    bottom_delta: bool,
    redundant: bool,
    refs: u32,
    weighted: bool,
}

impl Pps {
    fn parse(nal: &[u8], sps: Sps) -> Option<Self> {
        let mut r = Bits::nal(nal, 8)?;
        let id = r.bounded(255)?;
        if r.ue()? != sps.id {
            return None;
        }
        r.bit()?; // entropy coding
        let bottom_delta = r.bit()?;
        if r.ue()? != 0 {
            return None;
        } // no slice groups
        let refs = r.bounded(31)? + 1;
        r.bounded(31)?;
        let weighted = r.bit()?;
        r.read(2)?;
        r.se()?;
        r.se()?;
        r.se()?;
        r.bit()?;
        r.bit()?;
        let redundant = r.bit()?;
        Some(Self { id, bottom_delta, redundant, refs, weighted })
    }

    /// P-slice list modifications affect prediction order, not DPB membership.
    fn skip_prediction(&self, r: &mut Bits<'_>) -> Option<()> {
        let refs = if r.bit()? { r.bounded(31)? + 1 } else { self.refs };
        if r.bit()? {
            let mut left = refs;
            while r.bounded(3)? != 3 {
                left = left.checked_sub(1)?;
                r.ue()?;
            }
        }
        if self.weighted {
            r.bounded(7)?;
            r.bounded(7)?;
            for _ in 0..refs {
                if r.bit()? {
                    r.se()?;
                    r.se()?;
                }
                if r.bit()? {
                    for _ in 0..4 {
                        r.se()?;
                    }
                }
            }
        }
        Some(())
    }
}

impl Dpb {
    /// Call once per access unit with its first VCL NAL. The result describes
    /// the current picture and the references available before its marking.
    /// A gap or malformed header invalidates our state until a new IDR.
    pub(super) fn picture(&mut self, sps: &[u8], pps: &[u8], slice: &[u8], pts: i64, scale: i32) -> Option<Picture> {
        let picture = self.track(sps, pps, slice, pts, scale);
        if picture.is_none() {
            *self = Self::default();
        }
        picture
    }

    fn track(&mut self, sps: &[u8], pps: &[u8], slice: &[u8], pts: i64, scale: i32) -> Option<Picture> {
        let sps = Sps::parse(sps)?;
        let pps = Pps::parse(pps, sps)?;
        let header = *slice.first()?;
        let idr = header & 31 == 5;
        let reference = header & 0x60 != 0;
        let mut r = Bits::nal(slice, if idr { 5 } else { 1 })?;
        if r.ue()? != 0 {
            return None;
        }
        let intra = match r.bounded(9)? % 5 {
            0 => false,
            2 => true,
            _ => return None,
        };
        if r.ue()? != pps.id {
            return None;
        }
        let frame_num = r.read(sps.bits)?;
        let modulus = 1u32 << sps.bits;
        let from_idr = if idr {
            if !reference || !intra || frame_num != 0 {
                return None;
            }
            r.bounded(65535)?;
            *self = Self::default();
            self.sequence = Some(sps);
            0
        } else {
            if self.sequence != Some(sps) || (reference && frame_num != (self.prev_ref + 1) % modulus) {
                return None;
            }
            self.index?.checked_add(1)?
        };
        if sps.poc_bits != 0 {
            if sps.poc == 0 {
                r.read(sps.poc_bits)?;
            } else {
                r.se()?;
            }
            if pps.bottom_delta {
                r.se()?;
            }
        }
        if pps.redundant {
            r.ue()?;
        }
        if !intra {
            pps.skip_prediction(&mut r)?;
        }
        let references = self.frames.clone();
        let mut current = Frame { frame_num, from_idr, pts, scale, long_term: None, reference };
        if reference {
            let mut reset = false;
            if idr {
                r.bit()?; // no_output_of_prior_pics_flag
                if r.bit()? {
                    self.long_limit = 1;
                    current.long_term = Some(0);
                }
            } else if r.bit()? {
                reset = self.adaptive(&mut r, &mut current, modulus, sps.capacity as u32)?;
            } else if self.frames.len() == sps.capacity {
                // Sliding window evicts the oldest short-term reference.
                let oldest = self.frames.iter().rposition(|f| f.long_term.is_none())?;
                self.frames.remove(oldest);
            }
            if self.frames.len() >= sps.capacity {
                return None;
            }
            self.prev_ref = if reset { 0 } else { frame_num };
            self.frames.push(Frame { frame_num: self.prev_ref, ..current });
            self.frames.sort_unstable_by_key(|f| (f.long_term, std::cmp::Reverse(f.from_idr)));
        }
        self.index = Some(from_idr);
        // These counts span the GOP even as the sliding window retires pictures.
        if reference {
            let count = if current.long_term.is_some() { &mut self.long_count } else { &mut self.short_count };
            *count = count.checked_add(1)?;
        }
        Some(Picture { current, references, short_count: self.short_count, long_count: self.long_count })
    }

    fn adaptive(&mut self, r: &mut Bits<'_>, current: &mut Frame, modulus: u32, capacity: u32) -> Option<bool> {
        let mut reset = false;
        // At most 16 references can be retired or converted, plus the bound
        // and current-picture operations. Never scan an unbounded MMCO list.
        for _ in 0..35 {
            match r.bounded(6)? {
                0 => return Some(reset),
                op @ (1 | 3) => {
                    let diff = r.bounded(modulus - 1)? + 1;
                    let number = (current.frame_num + modulus - diff) % modulus;
                    let pos = self.frames.iter().position(|f| f.frame_num == number && f.long_term.is_none())?;
                    let frame = self.frames.remove(pos);
                    if op == 3 {
                        let index = r.bounded(self.long_limit.checked_sub(1)?)?;
                        self.frames.retain(|f| f.long_term != Some(index));
                        self.frames.push(Frame { long_term: Some(index), ..frame });
                    }
                }
                2 => {
                    let index = r.bounded(self.long_limit.checked_sub(1)?)?;
                    let pos = self.frames.iter().position(|f| f.long_term == Some(index))?;
                    self.frames.remove(pos);
                }
                4 => {
                    self.long_limit = r.bounded(capacity)?;
                    self.frames.retain(|f| f.long_term.is_none_or(|index| index < self.long_limit));
                }
                5 => {
                    self.frames.clear();
                    self.long_limit = 0;
                    reset = true;
                }
                6 => {
                    let index = r.bounded(self.long_limit.checked_sub(1)?)?;
                    self.frames.retain(|f| f.long_term != Some(index));
                    current.long_term = Some(index);
                }
                _ => return None,
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(s: &str) -> Vec<u8> {
        (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
    }

    #[test]
    fn x264_progressive_idr_and_predicted_frames() {
        // Headers from four 64x64 black frames at 30 fps, libx264 bframes=0,
        // ref=1 (Baseline/Main) or ref=2 (High with weighted prediction).
        for (sps, pps, idr, p, refs) in [
            (
                "6742c00ada109b0110000003001000000303c0f1226a",
                "68ce0f2c80",
                "6588840bf26280",
                ["419a202fc230", "419a402bc230", "419a6027c230"],
                1,
            ),
            (
                "674d400ada109b0110000003001000000303c0f1226a",
                "68ef0f2c80",
                "6588840bfffef6",
                ["419a26217ffe8cd360", "419a46215ffe388dc1", "419a66213ffdf1ad80"],
                1,
            ),
            (
                "6764000aacb621360220000003002000000781e244dc",
                "68eac3cb22c0",
                "6588840bfffef6",
                ["419a3b10bffe8cd360", "419a57e10c994c215ffe388dc1", "419a77e10c994c213ffdf1ad80"],
                2,
            ),
        ] {
            let (sps, pps) = (hex(sps), hex(pps));
            let mut dpb = Dpb::default();
            assert!(dpb.picture(&sps, &pps, &hex(p[0]), 0, 30).is_none());
            let start = dpb.picture(&sps, &pps, &hex(idr), 900, 30).unwrap();
            assert_eq!(
                start.current,
                Frame { frame_num: 0, from_idr: 0, pts: 900, scale: 30, long_term: None, reference: true }
            );
            assert!(start.references.is_empty());
            for (i, nal) in p.into_iter().enumerate() {
                let frame = dpb.picture(&sps, &pps, &hex(nal), 901 + i as i64, 30).unwrap();
                assert_eq!(frame.current.frame_num, i as u32 + 1);
                assert_eq!(frame.current.from_idr, i as u32 + 1);
                assert_eq!(frame.references.len(), refs.min(i + 1));
                assert_eq!(frame.short_count, i as u32 + 2);
                assert_eq!(frame.references[0].pts, 900 + i as i64);
                if frame.references.len() == 2 {
                    assert_eq!(frame.references[1].pts, 899 + i as i64);
                }
            }
            let next = dpb.picture(&sps, &pps, &hex(idr), 904, 30).unwrap();
            assert!(next.references.is_empty());
            assert_eq!(next.current.from_idr, 0);
            assert_eq!(next.short_count, 1);
        }
    }

    /// Bit groups follow the syntax elements in 7.3.2 and 7.3.3.
    fn nal(header: u8, bits: &str) -> Vec<u8> {
        let mut nal = vec![header];
        let mut bits = bits.replace(' ', "");
        bits.push('1');
        while !bits.len().is_multiple_of(8) {
            bits.push('0');
        }
        nal.extend((0..bits.len()).step_by(8).map(|i| u8::from_str_radix(&bits[i..i + 8], 2).unwrap()));
        nal
    }

    fn sps(poc: &str) -> Vec<u8> {
        // Baseline, 4-bit frame_num, two reference pictures, progressive.
        nal(0x67, &format!("01000010 00000000 00001010 1 1 {poc} 011 0 1 1 1 1 0 0"))
    }

    fn pps() -> Vec<u8> {
        nal(0x68, "1 1 0 1 1 1 1 0 00 1 1 1 0 0 0")
    }

    #[test]
    fn picture_order_fields_and_reference_number_wrap() {
        for (mode, order) in [("1 1", "0000 1"), ("010 0 1 1 1", "1 1"), ("010 1 1 1 1", ""), ("011", "")] {
            let (sps, pps) = (sps(mode), pps());
            let mut dpb = Dpb::default();
            let idr = nal(0x65, &format!("1 011 1 0000 1 {order} 0 0"));
            assert!(dpb.picture(&sps, &pps, &idr, 0, 60).is_some());
            for index in 1..=17 {
                let p = nal(0x41, &format!("1 1 1 {:04b} {order} 0 0 0", index % 16));
                let out = dpb.picture(&sps, &pps, &p, i64::from(index), 60).unwrap();
                assert_eq!(out.current.frame_num, index % 16);
                assert_eq!(out.current.from_idr, index);
                assert_eq!(out.references[0].from_idr, index - 1);
            }
        }
    }

    #[test]
    fn non_reference_and_adaptive_long_term_marking() {
        let mut dpb = Dpb::default();
        let (sps, pps) = (sps("011"), pps());
        let mut feed = |header, bits, pts| dpb.picture(&sps, &pps, &nal(header, bits), pts, 1000).unwrap();
        let idr = feed(0x65, "1 011 1 0000 1 0 1", 10);
        assert_eq!(idr.current.long_term, Some(0));
        let disposable = feed(0x01, "1 1 1 0001 0 0", 20);
        assert!(!disposable.current.reference);
        let p = feed(0x41, "1 1 1 0001 0 0 0", 30);
        assert_eq!(p.references, [idr.current]);
        // MMCO 6 replaces long-term index zero with the current frame.
        let replaced = feed(0x41, "1 1 1 0010 0 0 1 00111 1 1", 40);
        assert_eq!(replaced.references, [p.current, idr.current]);
        assert_eq!(replaced.current.long_term, Some(0));
        let reset = feed(0x41, "1 1 1 0011 0 0 1 00110 1", 50);
        assert_eq!(reset.references, [p.current, replaced.current]);
        let after = feed(0x41, "1 1 1 0001 0 0 0", 60);
        assert_eq!(after.references.len(), 1);
        assert_eq!(after.references[0].pts, 50);
    }

    #[test]
    fn convert_and_retire_references_with_explicit_marking() {
        let mut dpb = Dpb::default();
        let (sps, pps) = (sps("011"), pps());
        let mut feed = |header, bits, pts| dpb.picture(&sps, &pps, &nal(header, bits), pts, 1000).unwrap();
        let idr = feed(0x65, "1 011 1 0000 1 0 0", 10);
        // MMCO 4 allows index 0. MMCO 3 moves the preceding IDR there.
        let p = feed(0x41, "1 1 1 0001 0 0 1 00101 010 00100 1 1 1", 20);
        assert_eq!(p.references, [idr.current]);
        // Retire that long-term reference and its successor using MMCO 2 and 1.
        let next = feed(0x41, "1 1 1 0010 0 0 1 011 1 010 1 1", 30);
        assert_eq!(next.references, [p.current, Frame { long_term: Some(0), ..idr.current }]);
        let after = feed(0x41, "1 1 1 0011 0 0 0", 40);
        assert_eq!(after.references, [next.current]);
    }

    #[test]
    fn invalid_or_missing_header_requires_a_new_idr() {
        let (sps, pps) = (sps("011"), pps());
        let idr = nal(0x65, "1 011 1 0000 1 0 0");
        let p = nal(0x41, "1 1 1 0001 0 0 0");
        let mut dpb = Dpb::default();
        for bad in [
            vec![],
            vec![0x41],
            vec![0xff; 15],
            vec![0; 4096],
            nal(0x41, "1 010 1 0001"),
            nal(0x41, "1 1 1 0010 0 0 0"),
        ] {
            assert!(dpb.picture(&sps, &pps, &idr, 10, 30).is_some());
            assert!(dpb.picture(&sps, &pps, &bad, 11, 30).is_none());
            assert!(dpb.picture(&sps, &pps, &p, 12, 30).is_none());
        }
        assert!(dpb.picture(&sps[..3], &pps, &idr, 0, 30).is_none());
        assert!(dpb.picture(&sps, &pps[..1], &idr, 0, 30).is_none());
        assert_eq!(Bits::nal(&[0x67, 0, 0, 3, 1], 7).unwrap().read(24), Some(1));
        assert_eq!(Bits::nal(&[0x67, 0, 0, 3], 7).unwrap().read(24), None);
    }
}
