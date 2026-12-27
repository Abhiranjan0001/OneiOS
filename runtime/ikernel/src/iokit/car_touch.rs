// SPDX-License-Identifier: GPL-3.0-or-later
// Adapted from tiann/iDroid b9405663 and c1d26048, kernel/carplay_touch.h and kernel/iokit.cpp.

//! AirPlay's external digitizer and physical controls have producers in
//! airplayd and separate IOHIDEventService queues owned by backboardd. Only
//! fixed-size snapshots cross the process boundary. The phone keeps
//! independent contacts, controls and sender IDs.

use super::*;
mod controls;
mod hid;
#[cfg(test)]
mod tests;
use crate::carplay::{is_valid_uuid, DigitizerScreen};
use hid::Frame;

const CAPACITY: usize = 64;
pub(super) const EXCLUSIVE: i32 = 0xe00002c5u32 as i32;
pub(super) type ControlReader = controls::Reader;

#[derive(Clone, Copy)]
pub(in crate::iokit) struct Display {
    source: u32,
    uuid: [u8; 37],
    name: [u8; 128],
    vendor: u32,
    product: u32,
    approval: u8, // 0 absent, 1 explicit no, 2 explicit yes
    controls: bool,
}

impl Display {
    const EMPTY: Self =
        Self { source: 0, uuid: [0; 37], name: [0; 128], vendor: 0, product: 0, approval: 0, controls: false };

    fn parse_common(exe: &[u8], props: &Value, require_uuid: bool) -> Option<(Self, bool)> {
        let string = |key: &[u8]| props.get(key).filter(|v| v.t == T::kString).map(|v| v.s.as_slice());
        let flag = |key: &[u8]| props.get(key).filter(|v| v.t == T::kBool).map(|v| v.b);
        let number = |key: &[u8]| props.get(key).filter(|v| v.t == T::kNumber).map_or(0, |v| v.num as u32);
        if exe != b"/usr/libexec/airplayd" || string(b"Transport")? != b"AirPlay" || !flag(b"isCarPlayDevice")? {
            return None;
        }
        let mut out = Display::EMPTY;
        let mut has_uuid = false;
        if let Some(raw_uuid) = string(b"displayUUID") {
            let uuid = std::str::from_utf8(raw_uuid).ok()?;
            if !is_valid_uuid(uuid) || uuid == "00000000-0000-0000-0000-000000000000" {
                return None;
            }
            crate::global::copy_cstr(&mut out.uuid, uuid.as_bytes());
            has_uuid = true;
        } else if require_uuid {
            return None;
        }
        crate::global::copy_cstr(&mut out.name, string(b"Product").unwrap_or_default());
        out.vendor = number(b"VendorID");
        out.product = number(b"ProductID");
        out.approval = flag(b"isApprovedCarPlayDevice").map_or(0, |v| 1 + u8::from(v));
        Some((out, has_uuid))
    }

    fn parse(exe: &[u8], props: &Value) -> Option<Self> {
        Self::parse_common(exe, props, true).map(|(d, _)| d)
    }

    fn parse_controls(exe: &[u8], props: &Value) -> Option<(Self, bool)> {
        Self::parse_common(exe, props, false).map(|(mut d, has_uuid)| {
            d.controls = true;
            (d, has_uuid)
        })
    }

    fn uuid_allowed(&self) -> bool {
        !crate::carplay::current_config()
            .display_uuid
            .as_ref()
            .is_some_and(|uuid| !uuid.as_bytes().eq_ignore_ascii_case(cbuf(&self.uuid).to_bytes()))
    }

    pub(super) fn properties(&self, props: &mut Value) {
        set_prop(props, b"Built-In", vflag(false));
        set_prop(props, b"Transport", vstr(b"AirPlay"));
        set_prop(props, b"Manufacturer", vstr(b""));
        let name = cbuf(&self.name).to_bytes();
        let product = if self.controls && name.is_empty() { b"CarPlay Controls".as_slice() } else { name };
        set_prop(props, b"Product", vstr(product));
        set_prop(props, b"VendorID", make_num(self.vendor as u64, 32));
        set_prop(props, b"ProductID", make_num(self.product as u64, 32));
        let uuid = cbuf(&self.uuid).to_bytes();
        if !uuid.is_empty() || !self.controls {
            set_prop(props, b"displayUUID", vstr(uuid));
        }
        set_prop(props, b"isCarPlayDevice", vflag(true));
        props.dict.retain(|(k, _)| k != b"isApprovedCarPlayDevice");
        if self.approval != 0 {
            set_prop(props, b"isApprovedCarPlayDevice", vflag(self.approval == 2));
        }
        if self.controls {
            set_prop(props, b"PrimaryUsagePage", make_num(u64::from(kUsagePageConsumer), 32));
            set_prop(props, b"PrimaryUsage", make_num(u64::from(kUsageConsumerControl), 32));
            let pair = |page: u64, usage: u64| {
                let mut d = Value { t: T::kDict, ..Default::default() };
                set_prop(&mut d, b"DeviceUsagePage", make_num(page, 32));
                set_prop(&mut d, b"DeviceUsage", make_num(usage, 32));
                d
            };
            let pairs = Value {
                t: T::kArray,
                arr: vec![pair(0x0c, 0x01), pair(0x01, 0x08), pair(0x01, 0x80), pair(0x0b, 0x01), pair(0x01, 0x06)],
                ..Default::default()
            };
            set_prop(props, b"DeviceUsagePairs", pairs);
        }
    }
}

// The receiver's 109-byte absolute touchscreen descriptor. Only the two
// logical maxima vary, and both collections must describe the same axes.
fn layout(desc: &[u8]) -> Option<DigitizerScreen> {
    if desc.len() != 109 || desc[..6] != [5, 13, 9, 4, 0xa1, 1] || desc[108] != 0xc0 || desc[6..57] != desc[57..108] {
        return None;
    }
    let finger = &desc[6..57];
    if finger[..33]
        != [
            5, 13, 9, 0x22, 0xa1, 2, 9, 0x38, 0x75, 8, 0x95, 1, 0x81, 2, 0x15, 0, 0x25, 1, 9, 0x33, 0x75, 1, 0x95, 1,
            0x81, 2, 0x95, 7, 0x81, 3, 5, 1, 0x26,
        ]
        || finger[35..44] != [9, 0x30, 0x75, 16, 0x95, 1, 0x81, 2, 0x26]
        || finger[46..] != [9, 0x31, 0x81, 2, 0xc0]
    {
        return None;
    }
    let xmax = u16::from_le_bytes([finger[33], finger[34]]);
    let ymax = u16::from_le_bytes([finger[44], finger[45]]);
    (xmax != 0 && ymax != 0).then_some(DigitizerScreen { count: 2, xmax, ymax })
}

#[derive(Default)]
enum ProducerKind {
    #[default]
    None,
    Legacy(DigitizerScreen),
    Hid(Box<hid::Layout>),
}

#[derive(Default)]
pub(super) struct Producer {
    pub(super) source: u32,
    kind: ProducerKind,
}

impl Producer {
    fn is_controls(&self) -> bool {
        matches!(&self.kind, ProducerKind::Hid(l) if l.buttons())
    }
}

pub(super) struct Shared {
    serial: u32,
    touch_owner: c_int,
    requested: Display,
    published: Display,
    head: usize,
    count: usize,
    frames: [Frame; CAPACITY],
    controls: controls::Bus,
    prefer_controls: bool,
}

pub(super) enum Action {
    Display(Display),
    Touch(Frame),
    ControlDisplay(Display),
    Buttons(hid::Controls),
}

impl Shared {
    fn next_serial(&mut self) -> u32 {
        self.serial = if self.serial == i32::MAX as u32 { 1 } else { self.serial + 1 };
        self.serial
    }

    fn attach(&mut self, mut display: Display) -> u32 {
        display.source = self.next_serial();
        display.controls = false;
        self.touch_owner = getpid();
        self.requested = display;
        self.head = 0;
        self.count = 0;
        display.source
    }

    fn detach(&mut self, source: u32) -> bool {
        if source == 0 || source != self.requested.source {
            return false;
        }
        self.touch_owner = 0;
        self.requested = Display::EMPTY;
        self.head = 0;
        self.count = 0;
        true
    }

    fn push(&mut self, source: u32, mut frame: Frame) -> bool {
        if source == 0 || source != self.requested.source {
            return false;
        }
        // Every frame is a complete absolute snapshot of all five slots. At
        // overflow the newest snapshot replaces the tail, retaining any
        // restart edge and never dropping final lifts.
        if self.count == CAPACITY {
            let tail = &mut self.frames[(self.head + self.count - 1) % CAPACITY];
            frame.restart_mask |= tail.restart_mask;
            *tail = frame;
        } else {
            self.frames[(self.head + self.count) % CAPACITY] = frame;
            self.count += 1;
        }
        true
    }

    pub(super) fn next(&mut self, source: &mut u32) -> Option<Action> {
        if *source != self.requested.source {
            *source = self.requested.source;
            return Some(Action::Display(self.requested));
        }
        if self.count == 0 {
            return None;
        }
        let frame = self.frames[self.head];
        self.head = (self.head + 1) % CAPACITY;
        self.count -= 1;
        Some(Action::Touch(frame))
    }

    pub(super) fn next_input(&mut self, touch: &mut u32, controls: &mut u32) -> Option<Action> {
        self.prefer_controls = !self.prefer_controls;
        if self.prefer_controls {
            self.controls.next(controls).or_else(|| self.next(touch))
        } else {
            self.next(touch).or_else(|| self.controls.next(controls))
        }
    }
}

static OWN_SOURCE: AtomicU32 = AtomicU32::new(0);
static OWN_CONTROLS: AtomicBool = AtomicBool::new(false);

fn shared<T>(f: impl FnOnce(&mut Shared, &AtomicU32) -> T) -> Option<T> {
    // SAFETY: init_input creates this arena before the first fork. The
    // shared lock protects just the queue, independently of the wake word.
    unsafe {
        let b = *g_buttons.get();
        if b.is_null() {
            return None;
        }
        let _guard = shm::Hold::new(&(*b).lock);
        Some(f(&mut (*b).car, &(*b).changed))
    }
}

fn detach(source: u32) {
    if source == 0 {
        return;
    }
    shared(|q, changed| {
        if q.detach(source) {
            shm::wake_all(changed);
        }
        let _ = OWN_SOURCE.compare_exchange(source, 0, Ordering::Relaxed, Ordering::Relaxed);
    });
}

pub(super) fn on_exit() {
    detach(OWN_SOURCE.load(Ordering::Relaxed));
    if OWN_CONTROLS.swap(false, Ordering::Relaxed) {
        let pid = getpid();
        shared(|q, changed| {
            if q.controls.exit(pid) {
                shm::wake_all(changed);
            }
        });
    }
}

pub(super) fn close(cn: &mut ConnectionState) {
    cn.home_button = false;
    let old = std::mem::take(&mut cn.car);
    if old.source == 0 {
        return;
    }
    if old.is_controls() {
        shared(|q, changed| {
            if q.controls.detach(old.source) {
                shm::wake_all(changed);
            }
        });
    } else {
        detach(old.source);
    }
}

fn exe() -> &'static [u8] {
    // SAFETY: the executable path is stable while guest threads run.
    unsafe { cbuf(&*crate::g_exe_path.get()) }.to_bytes()
}

pub(super) fn reader() -> bool {
    (reg().g_car_touch >= 0 || reg().g_car_controls >= 0) && exe().rsplit(|&c| c == b'/').next() == Some(b"backboardd")
}

pub(super) fn create(cn: &mut ConnectionState, props: &Value, desc: &[u8]) -> i32 {
    if let Some(screen) = layout(desc) {
        if reg().g_car_touch < 0 {
            return kIOReturnUnsupported;
        }
        let Some(display) = Display::parse(exe(), props) else { return kIOReturnUnsupported };
        if !display.uuid_allowed() {
            return kIOReturnUnsupported;
        }
        return shared(|q, changed| {
            let source = q.attach(display);
            cn.car = Producer { source, kind: ProducerKind::Legacy(screen) };
            OWN_SOURCE.store(source, Ordering::Relaxed);
            shm::wake_all(changed);
            0
        })
        .unwrap_or(kIOReturnNoDevice);
    }

    let Some(parsed) = hid::Layout::parse(desc) else { return kIOReturnUnsupported };
    if !parsed.buttons() {
        if reg().g_car_touch < 0 {
            return kIOReturnUnsupported;
        }
        let Some(display) = Display::parse(exe(), props) else { return kIOReturnUnsupported };
        if !display.uuid_allowed() {
            return kIOReturnUnsupported;
        }
        return shared(|q, changed| {
            let source = q.attach(display);
            cn.car = Producer { source, kind: ProducerKind::Hid(Box::new(parsed)) };
            OWN_SOURCE.store(source, Ordering::Relaxed);
            shm::wake_all(changed);
            0
        })
        .unwrap_or(kIOReturnNoDevice);
    }

    if reg().g_car_controls < 0 {
        return kIOReturnUnsupported;
    }
    let Some((mut display, has_uuid)) = Display::parse_controls(exe(), props) else { return kIOReturnUnsupported };
    if has_uuid && !display.uuid_allowed() {
        return kIOReturnUnsupported;
    }
    shared(|q, changed| {
        let pid = getpid();
        if !has_uuid {
            let Some(inherited) = q.controls.inherited(pid, q.requested, q.touch_owner) else {
                return kIOReturnUnsupported;
            };
            display.uuid = inherited.uuid;
            if !display.uuid_allowed() {
                return kIOReturnUnsupported;
            }
        }
        let source = q.next_serial();
        let touch_source = if q.touch_owner == pid { q.requested.source } else { 0 };
        if !q.controls.attach(pid, source, display, touch_source) {
            return kIOReturnNoSpace;
        }
        cn.car = Producer { source, kind: ProducerKind::Hid(Box::new(parsed)) };
        OWN_CONTROLS.store(true, Ordering::Relaxed);
        shm::wake_all(changed);
        0
    })
    .unwrap_or(kIOReturnNoDevice)
}

pub(super) fn registered(p: &Producer) -> bool {
    if p.source == 0 {
        return false;
    }
    if p.is_controls() {
        shared(|q, _| q.controls.registered(p.source)).unwrap_or(false)
    } else {
        shared(|q, _| q.requested.source == p.source).unwrap_or(false)
    }
}

pub(super) fn report(p: &mut Producer, scalars: &[u64], input: &[u8]) -> i32 {
    if scalars.len() != 1 {
        return kIOReturnBadArgument;
    }
    let source = p.source;
    match &mut p.kind {
        ProducerKind::None => kIOReturnNoDevice,
        ProducerKind::Legacy(screen) => {
            let Some(mut frame) = Frame::legacy(*screen, input) else { return kIOReturnBadArgument };
            frame.timestamp = now_ns();
            shared(|q, changed| {
                if !q.push(source, frame) {
                    return kIOReturnNoDevice;
                }
                shm::wake_all(changed);
                0
            })
            .unwrap_or(kIOReturnNoDevice)
        }
        ProducerKind::Hid(parsed) => match parsed.decode(input) {
            None => kIOReturnBadArgument,
            Some(hid::Decoded::Touch(None)) => {
                if shared(|q, _| q.requested.source == source).unwrap_or(false) {
                    0
                } else {
                    kIOReturnNoDevice
                }
            }
            Some(hid::Decoded::Touch(Some(mut frame))) => {
                frame.timestamp = now_ns();
                shared(|q, changed| {
                    if !q.push(source, frame) {
                        return kIOReturnNoDevice;
                    }
                    shm::wake_all(changed);
                    0
                })
                .unwrap_or(kIOReturnNoDevice)
            }
            Some(hid::Decoded::Buttons(mut frame)) => {
                frame.timestamp = now_ns();
                shared(|q, changed| {
                    if !q.controls.registered(source) {
                        return kIOReturnNoDevice;
                    }
                    if !q.controls.update(source, frame) {
                        return kIOReturnNoResources;
                    }
                    shm::wake_all(changed);
                    0
                })
                .unwrap_or(kIOReturnNoDevice)
            }
        },
    }
}

pub(super) fn add_slot() {
    if !crate::carplay::is_enabled() {
        return;
    }
    let touch = hid_node_of(kUsagePageDigitizer, kUsageTouchScreen);
    if let Some(mut clone) = g_nodes().get(touch as usize).cloned() {
        if let Some(next) = g_nodes().iter().map(|n| n.id).max().and_then(|id| id.checked_add(1)) {
            if clone.parent >= 0 && (clone.parent as usize) < g_nodes().len() {
                clone.id = next;
                clone.name = b"CarPlayTouchScreen".to_vec();
                clone.planes = 1;
                clone.children.clear();
                clone.car_touch = true;
                clone.car_controls = false;
                let at = g_nodes().len() as c_int;
                building_registry().g_car_touch = at;
                building_nodes()[clone.parent as usize].children.push(at);
                building_nodes().push(clone);
            }
        }
    }
    let consumer = hid_node_of(kUsagePageConsumer, kUsageConsumerControl);
    if let Some(mut clone) = g_nodes().get(consumer as usize).cloned() {
        if let Some(next) = g_nodes().iter().map(|n| n.id).max().and_then(|id| id.checked_add(1)) {
            if clone.parent >= 0 && (clone.parent as usize) < g_nodes().len() {
                clone.id = next;
                clone.name = b"CarPlayControls".to_vec();
                clone.planes = 1;
                clone.children.clear();
                clone.car_touch = false;
                clone.car_controls = true;
                let at = g_nodes().len() as c_int;
                building_registry().g_car_controls = at;
                building_nodes()[clone.parent as usize].children.push(at);
                building_nodes().push(clone);
            }
        }
    }
}

pub(super) fn external(node: c_int) -> bool {
    node >= 0 && (node == reg().g_car_touch || node == reg().g_car_controls)
}

pub(super) fn published(node: c_int) -> Display {
    if node >= 0 && node == reg().g_car_controls {
        let mut d = shared(|q, _| q.controls.published).unwrap_or(Display::EMPTY);
        d.controls = true;
        d
    } else if node >= 0 && node == reg().g_car_touch {
        shared(|q, _| q.published).unwrap_or(Display::EMPTY)
    } else {
        Display::EMPTY
    }
}

pub(super) fn present(n: &Node) -> bool {
    if n.car_touch {
        published(reg().g_car_touch).source != 0
    } else if n.car_controls {
        published(reg().g_car_controls).source != 0
    } else {
        true
    }
}

pub(super) fn object_data(node: c_int) -> u64 {
    let generation = if external(node) { published(node).source } else { 0 };
    (u64::from(generation) << 32) | u64::from(node as u32)
}

pub(super) fn registry_id(data: u64) -> u64 {
    g_nodes()[data as u32 as usize].id.wrapping_add(data & 0xffff_ffff_0000_0000)
}

pub(super) fn current(data: u64) -> bool {
    let node = data as u32 as c_int;
    let generation = (data >> 32) as u32;
    generation != 0 && external(node) && published(node).source == generation
}

// Local to backboardd. Serialize initial matching, iterator drains and both
// halves of a replacement. Never enter the HID lock while holding WATCHERS.
struct Matching {
    key: u64,
    index: usize,
    filter: Value,
    kind: u32,
    refs: [u64; 8],
    pending: VecDeque<u64>,
    armed: bool,
}

struct Interest {
    node: c_int,
    key: u64,
    refs: [u64; 8],
}

struct Watchers {
    matches: Vec<Matching>,
    interests: Vec<Interest>,
}

static WATCHERS: Global<Mutex<Watchers>> = Global::new(Mutex::new(Watchers::new()));

fn watchers() -> std::sync::MutexGuard<'static, Watchers> {
    // SAFETY: reset only in a single-threaded child.
    unsafe { &*WATCHERS.get() }.lock().unwrap_or_else(|e| e.into_inner())
}

pub(super) fn reset_after_fork() {
    OWN_SOURCE.store(0, Ordering::Relaxed);
    OWN_CONTROLS.store(false, Ordering::Relaxed);
    // SAFETY: a child may inherit a locked mutex. Do not inspect its contents.
    unsafe { WATCHERS.get().write(Mutex::new(Watchers::new())) };
}

fn notify(key: u64, kind: u32, refs: &[u64; 8]) -> bool {
    let mut message = [0u8; 84];
    let size = if kind == 160 { 12u32 } else { 0 };
    message[..4].copy_from_slice(&size.to_le_bytes());
    message[4..8].copy_from_slice(&kind.to_le_bytes());
    for (slot, r) in message[8..72].chunks_exact_mut(8).zip(refs) {
        slot.copy_from_slice(&r.to_le_bytes());
    }
    // kIOMessageServiceIsTerminated followed by a null argument.
    message[72..76].copy_from_slice(&0xe0000010u32.to_le_bytes());
    ipc::io_interest_notify(key, 53, message.as_ptr().cast(), 72 + size)
}

impl Watchers {
    const fn new() -> Self {
        Self { matches: Vec::new(), interests: Vec::new() }
    }

    fn change(&mut self, node: c_int, attached: bool) {
        let data = object_data(node);
        self.matches.retain_mut(|watch| {
            if !ipc::io_interest_alive(watch.key) {
                return false;
            }
            if (watch.kind == 102) == attached || !matches(node, &watch.filter) {
                return true;
            }
            if watch.pending.back() != Some(&data) {
                if watch.pending.len() == 256 {
                    watch.pending.pop_front();
                }
                watch.pending.push_back(data);
            }
            !std::mem::take(&mut watch.armed) || notify(watch.key, watch.kind, &watch.refs)
        });
        if !attached {
            let mut keep = Vec::with_capacity(self.interests.len());
            for i in self.interests.drain(..) {
                if i.node == node {
                    notify(i.key, 160, &i.refs);
                } else {
                    keep.push(i);
                }
            }
            self.interests = keep;
        }
    }
}

pub(super) fn matching(kind: &[u8], filter: &Value, rq: &Request, rd: &mut Reader, out: &mut ReplySpec) -> bool {
    let kind = match kind {
        b"IOServiceFirstPublish" | b"IOServicePublish" => 100,
        b"IOServiceFirstMatch" | b"IOServiceMatched" => 101,
        b"IOServiceTerminate" => 102,
        _ => return false,
    };
    let conforms_any = |cls: &[u8]| {
        [reg().g_car_touch, reg().g_car_controls]
            .into_iter()
            .filter(|&n| n >= 0)
            .any(|n| conforms(&g_nodes()[n as usize], cls))
    };
    if rq.nports != 1 || !reader() || filter.get(b"IOProviderClass").is_some_and(|p| !conforms_any(&p.s)) {
        return false;
    }
    let mut refs = [0; 8];
    if !rd.references(&mut refs, matches!(rq.id, 2884 | 2868)) {
        return false;
    }
    let mut w = watchers();
    w.matches.retain(|m| ipc::io_interest_alive(m.key));
    let found = if kind != 102 { match_all(filter) } else { Vec::new() };
    let armed = found.is_empty();
    let index = iters().add(Iterator_::new(found, true));
    let key = ipc::io_matching_create(rq.ports[0], index as u64);
    if key == 0 {
        out.ret = kIOReturnBadArgument;
    } else {
        w.matches.push(Matching { key, index, filter: filter.clone(), kind, refs, pending: VecDeque::new(), armed });
        out.reply_notifier = key;
        out.ports.push(0);
    }
    true
}

pub(super) fn next(index: usize, iter: &Iterator_) -> u32 {
    let mut w = watchers();
    let Some(watch) = w.matches.iter_mut().find(|m| m.index == index) else { return 0 };
    if let Some(first) = iter.next_data() {
        return ipc::kobject_port(Kobj::kIoObject, first);
    }
    if let Some(next) = watch.pending.pop_front() {
        return ipc::kobject_port(Kobj::kIoObject, next);
    }
    // IOIteratorNext returning null arms a new wakeup.
    watch.armed = true;
    0
}

pub(super) fn interest(rq: &Request, refs: [u64; 8], out: &mut ReplySpec) {
    let mut w = watchers();
    if !reader() || !current(rq.kobj_data) {
        out.ret = kIOReturnNoDevice;
        return;
    }
    let node = rq.kobj_data as u32 as c_int;
    w.interests.retain(|i| ipc::io_interest_alive(i.key));
    let key = ipc::io_interest_create(rq.ports[0], rq.kobj_data);
    if key == 0 {
        out.ret = kIOReturnBadArgument;
        return;
    }
    w.interests.push(Interest { node, key, refs });
    out.reply_notifier = key;
    out.ports.push(0);
}

pub(super) struct ReaderState {
    pub(super) fingers: [FingerState; hid::SLOTS],
    pub(super) source: u32,
    pub(super) owner: Option<usize>,
    ready: bool,
    pending: VecDeque<Frame>,
}

impl ReaderState {
    pub(super) const fn new() -> Self {
        Self {
            fingers: [FingerState { down: false, from_edge: false, source: 0, x: 0.0, y: 0.0 }; hid::SLOTS],
            source: 0,
            owner: None,
            ready: false,
            pending: VecDeque::new(),
        }
    }
}

pub(super) fn close_reader(st: &mut HidState, index: usize) {
    if st.car.owner == Some(index) {
        let d = hid_service_idx(st, reg().g_car_touch);
        st.hid[d].queue = core::ptr::null_mut();
        st.hid[d].notify_port = 0;
        st.car.owner = None;
        st.car.ready = false;
    } else if st.controls.owner == Some(index) {
        let d = hid_service_idx(st, reg().g_car_controls);
        st.controls.close(&mut st.hid[d]);
    }
}

fn room(d: &HidService, need: usize) -> bool {
    if d.queue.is_null() {
        return false;
    }
    // SAFETY: ready implies a mapped IODataQueue. The HID lock covers its
    // lifetime and the guest updates head concurrently with enqueue.
    let (head, tail) = unsafe {
        (
            (&*d.queue.add(1).cast::<AtomicU32>()).load(Ordering::Acquire),
            (&*d.queue.add(2).cast::<AtomicU32>()).load(Ordering::Acquire),
        )
    };
    if head > kHidQueueSize || tail > kHidQueueSize {
        return false;
    }
    let free = if head > tail { head - tail } else { head + kHidQueueSize - tail };
    free > need as u32
}

fn deliver(st: &mut HidState, d: usize, frame: Frame) {
    // First pass: emit all outgoing lifts and same-slot restart lifts before
    // any moves or replacement downs so alternating replacements never overlap
    // as a transient multi-finger gesture.
    for (i, contact) in frame.contacts.iter().enumerate() {
        let old = st.car.fingers[i];
        if old.down && (!contact.down || (frame.restart_mask & (1 << i)) != 0 || old.source != frame.ids[i] as c_int) {
            touch_from_host(st, d, i as u32, 2, old.x, old.y, frame.timestamp);
        }
    }
    // Second pass: emit moves for continuing contacts and downs for new or
    // restarted contacts when the queue has space for them, their eventual
    // lifts/cancellations, and one tail wrap.
    let active = frame.contacts.iter().filter(|c| c.down).count();
    let entry = 4 + (active + 1) * (size_of::<HidEventHeader>() + size_of::<HidDigitizerEventData>());
    if room(&st.hid[d], (2 * active + 1) * entry) {
        for (i, contact) in frame.contacts.iter().enumerate() {
            if !contact.down {
                continue;
            }
            let old = st.car.fingers[i];
            let (x, y) = frame.screen.normalize(*contact);
            if !old.down || (x, y) != (old.x, old.y) {
                touch_from_host(st, d, i as u32, u32::from(old.down), x, y, frame.timestamp);
                st.car.fingers[i].source = frame.ids[i] as c_int;
            }
        }
    }
}

pub(super) fn open_reader(st: &mut HidState, d: usize) {
    let node = st.hid[d].node;
    if node == reg().g_car_controls {
        st.controls.open(&mut st.hid[d]);
        return;
    }
    if node != reg().g_car_touch {
        return;
    }
    if st.hid[d].queue.is_null() || st.hid[d].notify_port == 0 {
        st.car.ready = false;
        return;
    }
    if st.car.ready {
        return;
    }
    st.car.ready = true;
    // A new queue on the same display begins with its current contacts.
    let held = st.car.fingers;
    st.car.fingers = [FingerState::default(); hid::SLOTS];
    for (i, f) in held.iter().enumerate() {
        if f.down {
            touch_from_host(st, d, i as u32, 0, f.x, f.y, 0);
            st.car.fingers[i].source = f.source;
        }
    }
    while let Some(frame) = st.car.pending.pop_front() {
        deliver(st, d, frame);
    }
}

pub(super) fn dispatch(st: &mut HidState, action: Action) {
    match action {
        Action::Display(display) => {
            let d = hid_service_idx(st, reg().g_car_touch);
            let mut w = watchers();
            if st.car.source != 0 {
                for i in 0..hid::SLOTS {
                    let f = st.car.fingers[i];
                    if f.down {
                        touch_from_host(st, d, i as u32, 3, f.x, f.y, 0);
                    }
                }
                // The old owner may still drain its mapping. Its connection
                // retains that mapping until close, never for the new sender.
                st.hid[d].queue = core::ptr::null_mut();
                st.hid[d].notify_port = 0;
                w.change(reg().g_car_touch, false);
            }
            st.car = ReaderState::new();
            st.car.source = display.source;
            shared(|q, _| q.published = display);
            if display.source != 0 {
                w.change(reg().g_car_touch, true);
            }
        }
        Action::Touch(mut frame) => {
            let d = hid_service_idx(st, reg().g_car_touch);
            if st.car.ready {
                deliver(st, d, frame);
            } else {
                // Reports can arrive before discovery, map or registration.
                if st.car.pending.len() == CAPACITY {
                    if let Some(tail) = st.car.pending.pop_back() {
                        frame.restart_mask |= tail.restart_mask;
                    }
                }
                st.car.pending.push_back(frame);
            }
        }
        Action::ControlDisplay(display) => {
            let d = hid_service_idx(st, reg().g_car_controls);
            st.controls.replace(&mut st.hid[d], display);
        }
        Action::Buttons(frame) => {
            let d = hid_service_idx(st, reg().g_car_controls);
            st.controls.dispatch(&mut st.hid[d], frame);
        }
    }
}
