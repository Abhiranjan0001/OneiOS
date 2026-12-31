// SPDX-License-Identifier: GPL-3.0-or-later
//! Bounded AirPlay HID input layouts, adapted from iDroid c1d26048.
//! Descriptor storage is local to airplayd. Only complete snapshots cross a fork.

use crate::carplay::{DigitizerContact, DigitizerScreen};

pub(super) const SLOTS: usize = 5;
const MAX_BITS: usize = 4096;
const MAX_FIELDS: usize = 128;
const MAX_REPORTS: usize = 16;
pub(super) const MAX_KEYS: usize = 32;
const TOUCH: u32 = 0x0d0004;
const FINGER: u32 = 0x0d0022;
const X: u32 = 0x010030;
const Y: u32 = 0x010031;
const TIP: u32 = 0x0d0042;
const COUNT: u32 = 0x0d0054;

#[derive(Clone, Copy, Default)]
struct Globals {
    page: u32,
    min: i32,
    max: i32,
    has_min: bool,
    has_max: bool,
    width: usize,
    count: usize,
    id: u8,
}

#[derive(Clone, Copy, Default)]
struct Field {
    offset: usize,
    width: usize,
    min: i32,
    max: i32,
}

fn signed(value: u32, width: usize) -> i32 {
    let shift = 32 - width;
    ((value << shift) as i32) >> shift
}

impl Field {
    fn raw(self, bytes: &[u8]) -> u32 {
        // The parser bounds every field by the exact report length.
        let shift = self.offset % 8;
        let start = self.offset / 8;
        let mut raw = 0u64;
        for i in 0..(self.width + shift).div_ceil(8) {
            raw |= u64::from(bytes[start + i]) << (8 * i);
        }
        let mask = if self.width == 32 { u32::MAX as u64 } else { (1u64 << self.width) - 1 };
        ((raw >> shift) & mask) as u32
    }

    fn value(self, bytes: &[u8]) -> i64 {
        let v = self.raw(bytes);
        if self.min < 0 {
            i64::from(signed(v, self.width))
        } else {
            i64::from(v)
        }
    }

    fn coord(self, bytes: &[u8]) -> u16 {
        let min = i64::from(self.min);
        let max = i64::from(self.max);
        let v = self.value(bytes).clamp(min, max) - min;
        let span = max - min;
        (i128::from(v) * 65535 / i128::from(span)) as u16
    }
}

#[derive(Clone, Copy, Default)]
struct Finger {
    x: Option<Field>,
    y: Option<Field>,
    id: Option<Field>,
    tip: Option<Field>,
    range: Option<Field>,
}

#[derive(Clone, Copy, Default)]
pub(in crate::iokit) struct Frame {
    pub contacts: [DigitizerContact; SLOTS],
    pub ids: [u32; SLOTS],
    pub screen: DigitizerScreen,
    pub timestamp: u64,
    pub restart_mask: u8,
}

impl Frame {
    pub(super) fn legacy(screen: DigitizerScreen, input: &[u8]) -> Option<Self> {
        if input.len() != 12 || input[0] != 0 || input[6] != 1 {
            return None;
        }
        let mut frame = Self { screen, ..Default::default() };
        frame.contacts[..2].copy_from_slice(&screen.decode(input)?);
        frame.ids[1] = 1;
        Some(frame)
    }

    #[cfg(test)]
    pub(super) fn active_mask(&self) -> u32 {
        self.contacts.iter().enumerate().fold(0, |mask, (i, c)| mask | (u32::from(c.down) << i))
    }
}

#[derive(Default)]
pub(super) struct Screen {
    report_id: Option<u8>,
    fingers: Vec<Finger>,
    implicit_single: bool,
    count: Option<Field>,
    active: [DigitizerContact; SLOTS],
    slot_id: [Option<u32>; SLOTS],
    pending_contacts: usize,
    in_split_frame: bool,
    saw_multi_cc: bool,
    frame_seen: u8,
    frame_released: u8,
    frame_restart: u8,
}

impl Screen {
    fn bind_report_id(&mut self, id: u8) -> bool {
        match self.report_id {
            None => {
                self.report_id = Some(id);
                true
            }
            Some(existing) => existing == id,
        }
    }

    fn add(&mut self, slot: Option<usize>, report_id: u8, usage: u32, f: Field) -> Option<()> {
        if usage == COUNT {
            if f.width > 16 || !self.bind_report_id(report_id) {
                return None;
            }
            self.count.get_or_insert(f);
            return Some(());
        }
        if !matches!(usage, X | Y | TIP | 0x0d0033 | 0x090001 | 0x0d0032 | 0x0d0038 | 0x0d0051) {
            return Some(());
        }
        let idx = match slot {
            Some(s) => s,
            None => {
                if self.fingers.is_empty() {
                    self.fingers.push(Finger::default());
                    self.implicit_single = true;
                } else if !self.implicit_single {
                    return None;
                }
                0
            }
        };
        let finger = self.fingers.get_mut(idx)?;
        let already = match usage {
            X if (1..=32).contains(&f.width) && f.max > f.min => finger.x.is_some(),
            Y if (1..=32).contains(&f.width) && f.max > f.min => finger.y.is_some(),
            TIP | 0x0d0033 | 0x090001 if f.width <= 8 && f.max > f.min => finger.tip.is_some(),
            0x0d0032 if f.width <= 8 => finger.range.is_some(),
            0x0d0038 | 0x0d0051 if f.width <= 16 => finger.id.is_some(),
            _ => return None,
        };
        if !already {
            if !self.bind_report_id(report_id) {
                return None;
            }
            let finger = self.fingers.get_mut(idx)?;
            let dest = match usage {
                X => &mut finger.x,
                Y => &mut finger.y,
                TIP | 0x0d0033 | 0x090001 => &mut finger.tip,
                0x0d0032 => &mut finger.range,
                0x0d0038 | 0x0d0051 => &mut finger.id,
                _ => return None,
            };
            *dest = Some(f);
        }
        Some(())
    }

    fn find_slot(&self, id: u32) -> Option<usize> {
        self.slot_id.iter().position(|&s| s == Some(id))
    }

    fn alloc_slot(&mut self, id: u32, avoid: u8) -> Option<(usize, bool)> {
        if let Some(s) = self.find_slot(id) {
            return Some((s, false));
        }
        if let Some(s) = (0..SLOTS).find(|&i| self.slot_id[i].is_none() && (avoid & (1 << i)) == 0) {
            self.slot_id[s] = Some(id);
            return Some((s, false));
        }
        if let Some(s) = (0..SLOTS).find(|&i| self.slot_id[i].is_none()) {
            self.slot_id[s] = Some(id);
            return Some((s, (avoid & (1 << s)) != 0));
        }
        None
    }

    fn read_tip(finger: &Finger, data: &[u8]) -> Option<bool> {
        let mut down = finger.tip?.raw(data) != 0;
        if finger.range.is_some_and(|f| f.raw(data) == 0) {
            down = false;
        }
        Some(down)
    }

    fn snapshot(&self, restart_mask: u8) -> Frame {
        let mut ids = [0u32; SLOTS];
        for (i, id) in self.slot_id.iter().enumerate() {
            if let Some(v) = id {
                ids[i] = *v;
            }
        }
        Frame {
            contacts: self.active,
            ids,
            screen: DigitizerScreen { count: SLOTS as u8, xmax: u16::MAX, ymax: u16::MAX },
            timestamp: 0,
            restart_mask,
        }
    }

    fn decode(&mut self, data: &[u8]) -> Option<Option<Frame>> {
        let mut nslots = self.fingers.len();
        let mut cc_active = false;
        if let Some(cc_field) = self.count {
            let cc = cc_field.raw(data) as usize;
            if cc > 0 {
                if cc > SLOTS {
                    return None;
                }
                if cc > 1 {
                    self.saw_multi_cc = true;
                }
                self.in_split_frame = true;
                self.pending_contacts = cc;
                self.frame_seen = 0;
                self.frame_released = 0;
                self.frame_restart = 0;
                cc_active = true;
                nslots = self.pending_contacts.min(self.fingers.len());
            } else if self.in_split_frame && self.pending_contacts > 0 {
                cc_active = true;
                nslots = self.pending_contacts.min(self.fingers.len());
            } else {
                let mut any_down = false;
                for finger in &self.fingers {
                    if Self::read_tip(finger, data)? {
                        any_down = true;
                        break;
                    }
                }
                if !any_down {
                    self.active = [DigitizerContact::default(); SLOTS];
                    self.slot_id = [None; SLOTS];
                    self.pending_contacts = 0;
                    self.in_split_frame = false;
                    self.frame_seen = 0;
                    self.frame_released = 0;
                    self.frame_restart = 0;
                    return Some(Some(self.snapshot(0)));
                }
            }
        }

        // Pre-scan contact IDs reported down in this packet so leading zero-filled
        // unused slots sharing ID 0 cannot spuriously release an active contact.
        let mut pkt_down_ids = [0u32; SLOTS];
        let mut pkt_down_count = 0usize;
        for finger in self.fingers.iter().take(nslots) {
            if let Some(id_field) = finger.id {
                if Self::read_tip(finger, data)? {
                    let cid = id_field.raw(data);
                    if !pkt_down_ids[..pkt_down_count].contains(&cid) && pkt_down_count < SLOTS {
                        pkt_down_ids[pkt_down_count] = cid;
                        pkt_down_count += 1;
                    }
                }
            }
        }

        let mut pkt_down_mask = 0u8;
        let mut released_in_pkt = if cc_active { self.frame_released } else { 0u8 };
        let mut restart_mask = if cc_active { self.frame_restart } else { 0u8 };
        let mut deferred_new: [(u32, DigitizerContact); SLOTS] = [(0, DigitizerContact::default()); SLOTS];
        let mut deferred_count = 0usize;

        for i in 0..nslots {
            let finger = self.fingers[i];
            let down = Self::read_tip(&finger, data)?;
            let x = finger.x?.coord(data);
            let y = finger.y?.coord(data);
            if let Some(id_field) = finger.id {
                let cid = id_field.raw(data);
                if down {
                    if let Some((s, restarted)) = self.alloc_slot(cid, released_in_pkt) {
                        if restarted {
                            restart_mask |= 1 << s;
                        }
                        self.active[s] = DigitizerContact { down: true, x, y };
                        pkt_down_mask |= 1 << s;
                        self.frame_seen |= 1 << s;
                    } else if cc_active && deferred_count < SLOTS {
                        deferred_new[deferred_count] = (cid, DigitizerContact { down: true, x, y });
                        deferred_count += 1;
                    }
                } else if let Some(s) = self.find_slot(cid) {
                    if !pkt_down_ids[..pkt_down_count].contains(&cid) && (pkt_down_mask & (1 << s)) == 0 {
                        if self.active[s].down {
                            released_in_pkt |= 1 << s;
                        }
                        self.active[s] = DigitizerContact { down: false, x, y };
                        self.slot_id[s] = None;
                        self.frame_seen |= 1 << s;
                    }
                }
            } else {
                self.active[i] = DigitizerContact { down, x, y };
                if down {
                    pkt_down_mask |= 1 << i;
                } else {
                    self.slot_id[i] = None;
                }
                self.frame_seen |= 1 << i;
            }
        }

        if cc_active {
            self.frame_released = released_in_pkt;
            self.frame_restart = restart_mask;
            self.pending_contacts = self.pending_contacts.saturating_sub(nslots);
            if self.pending_contacts > 0 {
                return Some(None);
            }
            self.in_split_frame = false;
            if self.saw_multi_cc || self.fingers.len() >= 2 {
                for i in 0..SLOTS {
                    if self.active[i].down && (self.frame_seen & (1 << i)) == 0 {
                        self.active[i].down = false;
                        self.slot_id[i] = None;
                        self.frame_released |= 1 << i;
                    }
                }
            }
            for &(cid, contact) in &deferred_new[..deferred_count] {
                if let Some((s, restarted)) = self.alloc_slot(cid, self.frame_released) {
                    if restarted {
                        self.frame_restart |= 1 << s;
                    }
                    self.active[s] = contact;
                    self.frame_seen |= 1 << s;
                }
            }
            restart_mask = self.frame_restart;
            self.frame_seen = 0;
            self.frame_released = 0;
            self.frame_restart = 0;
        } else if self.count.is_none() && self.fingers[0].id.is_none() {
            for i in self.fingers.len()..SLOTS {
                self.active[i] = DigitizerContact::default();
                self.slot_id[i] = None;
            }
        }

        Some(Some(self.snapshot(restart_mask)))
    }
}

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::iokit) struct Keys([u32; MAX_KEYS]);

impl Keys {
    pub(super) const EMPTY: Self = Self([0; MAX_KEYS]);
    pub(super) fn iter(&self) -> impl Iterator<Item = u32> + '_ {
        self.0.iter().copied().take_while(|key| *key != 0)
    }
    pub(super) fn has(&self, key: u32) -> bool {
        self.0.contains(&key)
    }
    pub(super) fn add(&mut self, key: u32) -> Option<()> {
        if !self.has(key) {
            *self.0.iter_mut().find(|k| **k == 0)? = key;
        }
        Some(())
    }
}

#[derive(Clone, Copy, Default)]
pub(in crate::iokit) struct Controls {
    pub keys: Keys,
    pub wheel: i32,
    pub dial: i32,
    pub timestamp: u64,
}

enum Selectors {
    None,
    List(Vec<u32>),
    Range { page: u32, min: u16, max: u16 },
}

impl Selectors {
    fn map(&self, index: u64) -> Option<u32> {
        let usage = match self {
            Self::None => return None,
            Self::List(list) => *list.get(usize::try_from(index).ok()?)?,
            Self::Range { page, min, max } => {
                if index > u64::from(*max - *min) {
                    return None;
                }
                (*page << 16) | u32::from(*min + index as u16)
            }
        };
        supported(usage).then_some(usage)
    }
}

struct Button {
    field: Field,
    usage: u32,
    selectors: Selectors,
    relative: bool,
}

fn supported(usage: u32) -> bool {
    matches!(usage, 0x0c0001..=0x0c02ff | 0x0b0001..=0x0b00ff | 0x010080..=0x01009f
        | 0x070004..=0x0700e7 | 0x090001..=0x090010)
}

fn emit_usage(usage: u32) -> u32 {
    // Map Generic Button 1 (rotary knob push) to Consumer Menu Pick (Select).
    if usage == 0x090001 {
        0x0c0041
    } else {
        usage
    }
}

impl Button {
    fn read(&self, data: &[u8], out: &mut Controls) -> Option<()> {
        let f = self.field;
        let v = f.value(data);
        if self.relative {
            let delta = signed(f.raw(data), f.width);
            let value = if self.usage == 0x010038 { &mut out.wheel } else { &mut out.dial };
            *value = value.saturating_add(delta).clamp(-4095, 4095);
        } else if !matches!(self.selectors, Selectors::None) {
            let min = i64::from(f.min);
            let max = i64::from(f.max);
            if (min..=max).contains(&v) {
                let index = (v - min) as u64;
                if let Some(usage) = self.selectors.map(index) {
                    out.keys.add(usage)?;
                }
            }
        } else if self.usage == 0x010039 {
            let raw = i64::from(f.raw(data));
            let span = i64::from(f.max) - i64::from(f.min);
            let dir = raw - i64::from(f.min);
            let mask: u8 = match span {
                3 if (0..4).contains(&dir) => [1, 4, 2, 8][dir as usize],
                7 if (0..8).contains(&dir) => [1, 5, 4, 6, 2, 10, 8, 9][dir as usize],
                _ => 0,
            };
            for i in 0..4 {
                if mask & (1 << i) != 0 {
                    out.keys.add(0x010090 + i)?;
                }
            }
        } else if matches!(self.usage, X | Y) {
            let min = i64::from(f.min);
            let max = i64::from(f.max);
            let span = max - min;
            let (low, high) = if f.min < 0 && f.max > 0 {
                let neg_mag = -min;
                let pos_mag = max;
                (if neg_mag >= 16 { -(neg_mag / 8) } else { -1 }, if pos_mag >= 16 { pos_mag / 8 } else { 1 })
            } else {
                (min + span / 4, max - span / 4)
            };
            let (neg, pos) = if self.usage == X { (0x010093, 0x010092) } else { (0x010090, 0x010091) };
            if v <= low {
                out.keys.add(neg)?;
            } else if v >= high {
                out.keys.add(pos)?;
            }
        } else if v != 0 {
            out.keys.add(emit_usage(self.usage))?;
        }
        Some(())
    }
}

#[derive(Default)]
struct Report {
    id: u8,
    bits: usize,
    buttons: Vec<Button>,
    keys: Keys,
}

impl Report {
    fn button(
        &mut self,
        usage: u32,
        field: Field,
        flags: u32,
        usages: &[u32],
        range: Option<(u32, u32)>,
        page: u32,
    ) -> Option<()> {
        let relative = flags & 4 != 0;
        let array = flags & 2 == 0;
        if relative {
            if !array && matches!(usage, 0x010037 | 0x010038) && matches!(field.width, 4 | 8 | 16 | 32) {
                if self.buttons.len() >= MAX_FIELDS {
                    return None;
                }
                self.buttons.push(Button { field, usage, relative: true, selectors: Selectors::None });
            }
            return Some(());
        }
        if array {
            if page != 0x0c || !matches!(field.width, 8 | 16) || field.min > field.max {
                return Some(());
            }
            let selectors = if !usages.is_empty() {
                if !usages.iter().all(|u| u >> 16 == 0x0c) || !usages.iter().copied().any(supported) {
                    return Some(());
                }
                Selectors::List(usages.to_vec())
            } else if let Some((lo, hi)) = range {
                let (pmin, pmax) = (lo >> 16, hi >> 16);
                let (umin, umax) = ((lo & 0xffff) as u16, (hi & 0xffff) as u16);
                if pmin != 0x0c || pmax != 0x0c || umax < umin || umax == 0 || umin > 0x2ff {
                    return Some(());
                }
                Selectors::Range { page: 0x0c, min: umin, max: umax }
            } else {
                return Some(());
            };
            if self.buttons.len() >= MAX_FIELDS {
                return None;
            }
            self.buttons.push(Button { field, usage: 0, relative: false, selectors });
            return Some(());
        }
        let span = i64::from(field.max) - i64::from(field.min);
        let valid = if matches!(usage, X | Y) {
            (2..=16).contains(&field.width)
                && field.min < field.max
                && ((field.min < 0 && field.max > 0) || span <= 255)
        } else if usage == 0x010039 {
            (3..=8).contains(&field.width) && matches!(span, 3 | 7)
        } else {
            field.width <= 8 && supported(usage)
        };
        if valid {
            if self.buttons.len() >= MAX_FIELDS {
                return None;
            }
            self.buttons.push(Button { field, usage, relative: false, selectors: Selectors::None });
        }
        Some(())
    }
}

pub(super) enum Decoded {
    Touch(Option<Frame>),
    Buttons(Controls),
}

#[derive(Default)]
pub(super) struct Layout {
    uses_report_ids: bool,
    reports: Vec<Report>,
    touch: Option<Screen>,
}

impl Layout {
    pub(super) fn buttons(&self) -> bool {
        self.touch.is_none()
    }

    fn report_mut(&mut self, id: u8) -> Option<&mut Report> {
        if let Some(pos) = self.reports.iter().position(|r| r.id == id) {
            return Some(&mut self.reports[pos]);
        }
        if self.reports.len() >= MAX_REPORTS {
            return None;
        }
        self.reports.push(Report { id, ..Default::default() });
        self.reports.last_mut()
    }

    pub(super) fn parse(mut items: &[u8]) -> Option<Self> {
        if items.is_empty() || items.len() > 4096 {
            return None;
        }
        let mut layout = Self::default();
        let mut g = Globals::default();
        let mut stack = Vec::new();
        let mut usages = Vec::new();
        let mut first = None;
        let mut range: Option<(u32, u32)> = None;
        let mut depth = 0;
        let mut saw_touchscreen = false;
        let mut in_touch = false;
        let mut slot: Option<(usize, Option<usize>)> = None;
        let mut nfields = 0;
        let mut saw_report_id = false;
        let mut saw_unnumbered = false;
        let mut saw_collection = false;
        let mut dangling = false;

        while let Some((&tag, rest)) = items.split_first() {
            if tag == 0xfe {
                return None;
            }
            let n = [0, 1, 2, 4][usize::from(tag & 3)];
            let mut raw = [0; 4];
            raw[..n].copy_from_slice(rest.get(..n)?);
            let val = u32::from_le_bytes(raw);
            items = &rest[n..];
            let usage = if n == 4 { val } else { g.page << 16 | val };
            if tag & 0x0c != 0 && depth == 0 && saw_collection {
                dangling = true;
            }
            match tag & 0xfc {
                0x04 if val <= 65535 => g.page = val,
                0x14 if (1..=4).contains(&n) => {
                    g.min = signed(val, 8 * n);
                    g.has_min = true;
                }
                0x24 if (1..=4).contains(&n) => {
                    let mut sv = signed(val, 8 * n);
                    if (!g.has_min || g.min >= 0) && sv < g.min && val <= 0x7fff_ffff {
                        sv = val as i32;
                    }
                    g.max = sv;
                    g.has_max = true;
                }
                0x34 | 0x44 | 0x54 | 0x64 => (), // Physical range and units
                0x74 if (1..=64).contains(&val) => g.width = val as usize,
                0x84 if (1..=255).contains(&val) => {
                    g.id = val as u8;
                    saw_report_id = true;
                }
                0x94 if (1..=MAX_BITS as u32).contains(&val) => g.count = val as usize,
                0xa4 if n == 0 && stack.len() < 8 => stack.push(g),
                0xb4 if n == 0 => g = stack.pop()?,
                0x08 if usages.len() < MAX_FIELDS => usages.push(usage),
                0x18 => first = Some(usage),
                0x28 => {
                    let lo = first.take()?;
                    if lo > usage {
                        return None;
                    }
                    range = Some((lo, usage));
                }
                0xa0 if depth < 8 => {
                    dangling = false;
                    saw_collection = true;
                    let u = usages.last().copied().unwrap_or(0);
                    if depth == 0 {
                        if val != 1 {
                            return None;
                        }
                        if u == TOUCH {
                            if !layout.reports.is_empty() && !saw_touchscreen {
                                return None;
                            }
                            in_touch = true;
                            saw_touchscreen = true;
                        } else if u >> 16 == 0x0d {
                            return None;
                        } else {
                            in_touch = false;
                        }
                    } else if in_touch && u == FINGER {
                        if slot.is_some() || !matches!(val, 0 | 2) {
                            return None;
                        }
                        let screen = layout.touch.get_or_insert_with(Screen::default);
                        if screen.implicit_single {
                            return None;
                        }
                        let idx = if screen.fingers.len() < SLOTS {
                            let idx = screen.fingers.len();
                            screen.fingers.push(Finger::default());
                            Some(idx)
                        } else {
                            None
                        };
                        slot = Some((depth + 1, idx));
                    }
                    depth += 1;
                }
                0xc0 if depth > 0 => {
                    if slot.is_some_and(|(d, _)| d == depth) {
                        slot = None;
                    }
                    if depth == 1 {
                        in_touch = false;
                    }
                    depth -= 1;
                }
                0x80 if depth > 0 && g.count > 0 && g.width > 0 => {
                    if g.id == 0 {
                        saw_unnumbered = true;
                    }
                    if saw_report_id && saw_unnumbered {
                        return None;
                    }
                    let report = layout.report_mut(g.id)?;
                    let base = report.bits;
                    let span = g.count.checked_mul(g.width)?;
                    if base + span > MAX_BITS {
                        return None;
                    }
                    report.bits = base + span;
                    if val & 1 == 0 {
                        nfields += g.count;
                        if nfields > MAX_FIELDS {
                            return None;
                        }
                        let lmin = if g.has_min { g.min } else { 0 };
                        let lmax = if g.has_max {
                            g.max
                        } else if in_touch {
                            if g.width < 32 {
                                ((1u32 << g.width) - 1) as i32
                            } else {
                                i32::MAX
                            }
                        } else {
                            1
                        };
                        for i in 0..g.count {
                            let field = Field { offset: base + i * g.width, width: g.width, min: lmin, max: lmax };
                            let u = if !usages.is_empty() {
                                usages.get(i).or_else(|| usages.last()).copied().unwrap_or(0)
                            } else if let Some((lo, hi)) = range {
                                lo.saturating_add(i as u32).min(hi)
                            } else {
                                0
                            };
                            if in_touch {
                                if val & 6 != 2 {
                                    if matches!(
                                        u,
                                        COUNT | X | Y | TIP | 0x0d0033 | 0x090001 | 0x0d0032 | 0x0d0038 | 0x0d0051
                                    ) {
                                        return None;
                                    }
                                    continue;
                                }
                                if let Some((_, None)) = slot {
                                    // Extra finger beyond SLOTS: ignore fields while advancing bits.
                                    continue;
                                }
                                let s = layout.touch.get_or_insert_with(Screen::default);
                                s.add(slot.and_then(|(_, index)| index), g.id, u, field)?;
                            } else {
                                let report = layout.report_mut(g.id)?;
                                report.button(u, field, val, &usages, range, g.page)?;
                            }
                        }
                    }
                }
                0x90 | 0xb0 if depth > 0 => (), // Output and Feature use separate report offsets.
                _ => return None,
            }
            if tag & 0x0c == 0 {
                usages.clear();
                first = None;
                range = None;
            }
        }
        if depth != 0 || !stack.is_empty() || !usages.is_empty() || first.is_some() || dangling {
            return None;
        }
        layout.uses_report_ids = saw_report_id;
        if let Some(screen) = &layout.touch {
            let touch_id = screen.report_id?;
            if screen.fingers.is_empty() {
                return None;
            }
            let mut span_x = 0i64;
            let mut span_y = 0i64;
            let mut first_has_id = false;
            for (i, s) in screen.fingers.iter().enumerate() {
                let (x, y) = (s.x?, s.y?);
                if s.tip.is_none() {
                    return None;
                }
                let sx = i64::from(x.max) - i64::from(x.min);
                let sy = i64::from(y.max) - i64::from(y.min);
                if sx <= 0 || sy <= 0 {
                    return None;
                }
                if i == 0 {
                    span_x = sx;
                    span_y = sy;
                    first_has_id = s.id.is_some();
                } else if sx != span_x || sy != span_y || s.id.is_some() != first_has_id {
                    return None;
                }
            }
            let rep = layout.reports.iter().find(|r| r.id == touch_id)?;
            if rep.bits == 0 || rep.bits % 8 != 0 {
                return None;
            }
        } else if layout.reports.iter().all(|r| r.buttons.is_empty()) {
            return None;
        }
        Some(layout)
    }

    pub(super) fn decode(&mut self, bytes: &[u8]) -> Option<Decoded> {
        let (id, bytes) = if self.uses_report_ids {
            let (&id, data) = bytes.split_first()?;
            (id, data)
        } else {
            (0, bytes)
        };
        let report = self.reports.iter().find(|r| r.id == id && bytes.len() == r.bits.div_ceil(8))?;
        if let Some(screen) = &mut self.touch {
            if screen.report_id != Some(id) {
                return None;
            }
            return Some(Decoded::Touch(screen.decode(bytes)?));
        }
        if report.buttons.is_empty() {
            return None;
        }
        let mut events = Controls::default();
        for button in &report.buttons {
            button.read(bytes, &mut events)?;
        }
        let keys = events.keys;
        for other in &self.reports {
            if other.id != id {
                for key in other.keys.iter() {
                    events.keys.add(key)?;
                }
            }
        }
        self.reports.iter_mut().find(|r| r.id == id)?.keys = keys;
        Some(Decoded::Buttons(events))
    }
}
