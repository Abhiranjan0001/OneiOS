// SPDX-License-Identifier: GPL-3.0-or-later
//! The receiver may expose several airplayd connections (knob, media keys,
//! joystick). Each contributes its own held keys to one external HID service.
use super::*;
use hid::{Controls, Keys};

#[derive(Clone, Copy, Default)]
struct Port {
    source: u32,
    keys: Keys,
}

pub(super) struct Bus {
    requested: Display,
    pub(super) published: Display,
    owner: c_int,
    touch_source: u32,
    ports: [Port; 8],
    frames: [Controls; CAPACITY],
    head: usize,
    count: usize,
}

impl Bus {
    pub(super) fn inherited(&self, owner: c_int, touch: Display, touch_owner: c_int) -> Option<Display> {
        let same = owner == self.owner && self.requested.source != 0;
        if same && (self.touch_source == touch.source || touch.source == 0 || touch_owner != owner) {
            Some(self.requested)
        } else if touch.source != 0 && touch_owner == owner {
            Some(touch)
        } else {
            None
        }
    }

    pub(super) fn attach(&mut self, owner: c_int, source: u32, mut display: Display, touch_source: u32) -> bool {
        if self.requested.source == 0 || owner != self.owner || !self.requested.uuid.eq_ignore_ascii_case(&display.uuid)
        {
            self.count = 0;
            self.head = 0;
            self.ports.fill(Port::default());
            self.owner = owner;
            display.source = source;
            display.controls = true;
            self.requested = display;
        }
        let Some(port) = self.ports.iter_mut().find(|p| p.source == 0) else { return false };
        self.touch_source = touch_source;
        port.source = source;
        true
    }

    pub(super) fn registered(&self, source: u32) -> bool {
        source != 0 && self.ports.iter().any(|p| p.source == source)
    }

    pub(super) fn update(&mut self, source: u32, mut frame: Controls) -> bool {
        if source == 0 {
            return false;
        }
        let Some(index) = self.ports.iter().position(|p| p.source == source) else { return false };
        let keys = frame.keys;
        for p in &self.ports {
            if p.source != source {
                for key in p.keys.iter() {
                    if frame.keys.add(key).is_none() {
                        return false;
                    }
                }
            }
        }
        if self.ports[index].keys == keys && frame.wheel == 0 && frame.dial == 0 {
            return true;
        }
        self.ports[index].keys = keys;
        if self.count == CAPACITY {
            let tail = &mut self.frames[(self.head + self.count - 1) % CAPACITY];
            frame.wheel = tail.wheel.saturating_add(frame.wheel).clamp(-4095, 4095);
            frame.dial = tail.dial.saturating_add(frame.dial).clamp(-4095, 4095);
            *tail = frame;
        } else {
            self.frames[(self.head + self.count) % CAPACITY] = frame;
            self.count += 1;
        }
        true
    }

    pub(super) fn detach(&mut self, source: u32) -> bool {
        if !self.registered(source) {
            return false;
        }
        self.update(source, Controls::default());
        for port in &mut self.ports {
            if port.source == source {
                *port = Port::default();
            }
        }
        if self.ports.iter().all(|p| p.source == 0) {
            self.reset();
        }
        true
    }

    fn reset(&mut self) {
        self.count = 0;
        self.head = 0;
        self.owner = 0;
        self.touch_source = 0;
        self.requested = Display::EMPTY;
        self.ports.fill(Port::default());
    }

    pub(super) fn exit(&mut self, owner: c_int) -> bool {
        if self.owner != owner {
            return false;
        }
        self.reset();
        true
    }

    pub(super) fn next(&mut self, source: &mut u32) -> Option<Action> {
        if *source != self.requested.source {
            *source = self.requested.source;
            return Some(Action::ControlDisplay(self.requested));
        }
        if self.count == 0 {
            return None;
        }
        let frame = self.frames[self.head];
        self.head = (self.head + 1) % CAPACITY;
        self.count -= 1;
        Some(Action::Buttons(frame))
    }
}

#[derive(Default)]
pub(in crate::iokit) struct Reader {
    pub(in crate::iokit) owner: Option<usize>,
    pub(in crate::iokit) source: u32,
    held: Keys,
    pending: VecDeque<Controls>,
    ready: bool,
}

impl Reader {
    pub(in crate::iokit) const fn new() -> Self {
        Self { owner: None, source: 0, held: Keys::EMPTY, pending: VecDeque::new(), ready: false }
    }

    fn release(&mut self, d: &mut HidService, next: Keys, ts: u64) {
        for key in self.held.iter().filter(|k| !next.has(*k)) {
            enqueue_key(d, key >> 16, key & 0xffff, false, ts);
        }
    }

    fn deliver(&mut self, d: &mut HidService, frame: Controls) {
        let entry = 4 + size_of::<HidKeyboardEvent>();
        let ts = mach_time_of(&mut d.input_time, frame.timestamp);
        self.release(d, frame.keys, ts);
        let mut held = self.held.iter().filter(|k| frame.keys.has(*k)).count();
        let mut next = Keys::EMPTY;
        for key in frame.keys.iter() {
            if self.held.has(key) {
                let _ = next.add(key);
            } else if room(d, (held + 3) * entry) {
                enqueue_key(d, key >> 16, key & 0xffff, true, ts);
                let _ = next.add(key);
                held += 1;
            }
        }
        self.held = next;
        if (frame.wheel != 0 || frame.dial != 0) && room(d, (held + 2) * entry) {
            scroll_event(d, 0.0, frame.wheel as f32, frame.dial as f32, ts);
        }
    }

    pub(super) fn close(&mut self, d: &mut HidService) {
        self.ready = false;
        self.owner = None;
        d.queue = core::ptr::null_mut();
        d.notify_port = 0;
    }

    pub(super) fn open(&mut self, d: &mut HidService) {
        if d.queue.is_null() || d.notify_port == 0 {
            self.ready = false;
            return;
        }
        if self.ready {
            return;
        }
        self.ready = true;
        let keys = std::mem::take(&mut self.held);
        self.deliver(d, Controls { keys, ..Default::default() });
        while let Some(frame) = self.pending.pop_front() {
            self.deliver(d, frame);
        }
    }

    pub(super) fn dispatch(&mut self, d: &mut HidService, mut frame: Controls) {
        if self.ready {
            self.deliver(d, frame);
        } else {
            if self.pending.len() == CAPACITY {
                if let Some(tail) = self.pending.pop_back() {
                    frame.wheel = tail.wheel.saturating_add(frame.wheel).clamp(-4095, 4095);
                    frame.dial = tail.dial.saturating_add(frame.dial).clamp(-4095, 4095);
                }
            }
            self.pending.push_back(frame);
        }
    }

    pub(super) fn replace(&mut self, d: &mut HidService, display: Display) {
        let mut w = watchers();
        if self.source != 0 {
            if self.ready {
                let ts = mach_time_of(&mut d.input_time, 0);
                self.release(d, Keys::EMPTY, ts);
            }
            self.close(d);
            w.change(d.node, false);
        }
        *self = Self::new();
        self.source = display.source;
        shared(|q, _| q.controls.published = display);
        if display.source != 0 {
            w.change(d.node, true);
        }
    }
}
