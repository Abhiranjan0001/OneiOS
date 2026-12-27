// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use hid::{Decoded, Layout};

const UUID: &[u8] = b"12345678-9abC-4000-8000-0123456789ab";
const AIRPLAYD: &[u8] = b"/usr/libexec/airplayd";
const BACKBOARD: &[u8] = b"/usr/libexec/backboardd";
const DOWN: [u8; 12] = [0, 1, 0xc0, 3, 0x1c, 2, 1, 0, 0, 0, 0, 0];
const UP: [u8; 12] = [0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0];

fn descriptor() -> Vec<u8> {
    // Independent 1920x1080 receiver fixture from iDroid #4217.
    let finger = b"\x05\x0d\x09\x22\xa1\x02\x09\x38\x75\x08\x95\x01\x81\x02\x15\x00\x25\x01\x09\x33\x75\x01\x95\x01\x81\x02\x95\x07\x81\x03\x05\x01\x26\x80\x07\x09\x30\x75\x10\x95\x01\x81\x02\x26\x38\x04\x09\x31\x81\x02\xc0";
    [b"\x05\x0d\x09\x04\xa1\x01".as_slice(), finger, finger, b"\xc0"].concat()
}

fn props() -> Value {
    let mut v = Value::default();
    set_prop(&mut v, b"Transport", vstr(b"AirPlay"));
    set_prop(&mut v, b"isCarPlayDevice", vflag(true));
    set_prop(&mut v, b"displayUUID", vstr(UUID));
    set_prop(&mut v, b"ReportDescriptor", vbytes(&descriptor()));
    set_prop(&mut v, b"Product", vstr(b"Head Unit"));
    set_prop(&mut v, b"VendorID", make_num(321, 32));
    set_prop(&mut v, b"ProductID", make_num(42, 32));
    v
}

#[test]
fn only_the_bound_two_contact_receiver_is_accepted() {
    let valid = descriptor();
    assert_eq!(layout(&valid), Some(DigitizerScreen { count: 2, xmax: 1920, ymax: 1080 }));
    for i in 0..valid.len() {
        assert!(layout(&valid[..i]).is_none());
        let mut broken = valid.clone();
        broken[i] ^= 1;
        assert!(layout(&broken).is_none(), "byte {i}");
    }
    let mut zero = valid;
    zero[39..41].fill(0);
    zero[90..92].fill(0);
    assert!(layout(&zero).is_none());
    assert!(Display::parse(b"/private/tmp/airplayd", &props()).is_none());
    for (k, v) in [
        (b"displayUUID".as_slice(), vstr(b"00000000-0000-0000-0000-000000000000")),
        (b"displayUUID", vstr(b"12345678-9abc-4x00-8000-0123456789ab")),
        (b"isCarPlayDevice", vflag(false)),
        (b"isCarPlayDevice", make_num(1, 8)),
        (b"Transport", vstr(b"USB")),
    ] {
        let mut p = props();
        set_prop(&mut p, k, v);
        assert!(Display::parse(AIRPLAYD, &p).is_none());
    }
    for approval in [None, Some(false), Some(true)] {
        let mut p = props();
        if let Some(v) = approval {
            set_prop(&mut p, b"isApprovedCarPlayDevice", vflag(v));
        }
        let display = Display::parse(AIRPLAYD, &p).unwrap();
        let mut result = Value::default();
        set_prop(&mut result, b"isApprovedCarPlayDevice", vflag(true));
        display.properties(&mut result);
        assert_eq!(result.get(b"isApprovedCarPlayDevice").map(|v| v.b), approval);
        assert_eq!(result.get(b"displayUUID").unwrap().s, UUID);
        assert_eq!(result.get(b"VendorID").unwrap().num, 321);
        assert_eq!(result.get(b"ProductID").unwrap().num, 42);
        assert_eq!(result.get(b"Product").unwrap().s, b"Head Unit");
        assert!(!result.get(b"Built-In").unwrap().b);
    }
}

#[test]
fn overflow_keeps_the_head_and_final_lift_and_replacement_discards_the_old_owner() {
    // SAFETY: the pre-fork queue is made of integers, byte buffers and bools.
    let mut queue: Shared = unsafe { core::mem::zeroed() };
    let screen = layout(&descriptor()).unwrap();
    let frame = Frame::legacy(screen, &DOWN).unwrap();
    assert!(!queue.push(0, frame));
    queue.serial = i32::MAX as u32;
    let first = queue.attach(Display::EMPTY);
    assert_eq!(first, 1);
    let mut source = 0;
    assert!(matches!(queue.next(&mut source), Some(Action::Display(_))));
    for _ in 0..2 {
        for i in 0..CAPACITY + 8 {
            assert!(queue.push(first, Frame { timestamp: i as u64, ..frame }));
        }
        assert!(queue.push(first, Frame { screen, ..Default::default() }));
        for i in 0..CAPACITY - 1 {
            let Some(Action::Touch(f)) = queue.next(&mut source) else { panic!() };
            assert_eq!((f.active_mask(), f.timestamp), (1, i as u64));
        }
        let Some(Action::Touch(f)) = queue.next(&mut source) else { panic!() };
        assert_eq!(f.active_mask(), 0);
        assert!(queue.next(&mut source).is_none());
        assert!(queue.push(first, frame));
        assert!(queue.next(&mut source).is_some());
    }
    assert!(queue.push(first, frame));
    let next = queue.attach(Display::EMPTY);
    assert_ne!(first, next);
    assert!(!queue.detach(first));
    assert!(!queue.push(first, frame));
    assert!(matches!(queue.next(&mut source), Some(Action::Display(_))));
    assert!(queue.next(&mut source).is_none());
    assert!(queue.detach(next));
    assert!(matches!(queue.next(&mut source), Some(Action::Display(_))));
    assert_eq!(source, 0);
}

fn call(kind: Kobj, index: u64, id: u32, body: &[u8], port: u32) -> ReplySpec {
    let mut rq = Request {
        id,
        kobj_data: index,
        data: body.as_ptr(),
        data_size: body.len() as u32,
        nports: u32::from(port != 0),
        ..Default::default()
    };
    rq.ports[0] = port;
    let mut out = ReplySpec::default();
    assert!(serve(kind, &rq, &mut out));
    out
}

fn index(port: u32, kind: Kobj) -> u64 {
    let mut data = 0;
    assert_eq!(ipc::kobject_of(port, Some(&mut data)), kind);
    data
}

fn method(cn: u64, selector: u32, input: &[u8]) -> i32 {
    let mut q = ReplySpec::default();
    q.u32(selector);
    q.u32(1);
    q.u64(0);
    q.inband(input);
    q.append(&[0; 40]);
    call(Kobj::kIoConnect, cn, 2865, &q.payload, 0).ret
}

fn register(kind: &[u8], wake: u32) -> u64 {
    let mut args = ReplySpec::default();
    reply_cstr(&mut args, kind);
    args.inband(b"<dict><key>IOProviderClass</key><string>IOHIDEventService</string><key>Transport</key><string>AirPlay</string></dict>");
    args.u32(1);
    args.u64(0x12345678abcde);
    let reply = call(Kobj::kIoMain, 0, 2884, &args.payload, wake);
    assert_eq!(reply.ret, 0);
    assert_ne!(reply.reply_notifier, 0);
    index(ipc::test_register_interest(reply.reply_notifier), Kobj::kIoIterator)
}

fn next_object(iter: u64) -> u32 {
    call(Kobj::kIoIterator, iter, 2802, &[], 0).ports[0]
}

fn receive(wake: u32, kind: u32) -> Vec<u8> {
    assert_eq!(ipc::port_peek(ipc::current_task(), wake, 0, 0, 8).unwrap().id, 53);
    let mut msg = vec![0u8; 256];
    assert_eq!(ipc::receive_into(wake, 0, msg.as_mut_ptr() as u64, 256, &mut 0), 0);
    let header = if kind == 160 { 40 } else { 24 };
    assert_eq!(&msg[header + 4..header + 8], &kind.to_le_bytes());
    assert_eq!(&msg[header + 8..header + 16], &0x12345678abcdeu64.to_le_bytes());
    msg
}

fn pump(source: &mut u32) {
    let action = shared(|q, _| q.next(source)).flatten().unwrap();
    dispatch(&mut hid_lock(), action);
}

fn set_exe(name: &[u8]) {
    // SAFETY: called by an isolated test with no worker threads.
    unsafe { crate::global::copy_cstr(&mut *crate::g_exe_path.get(), name) };
}

fn fixture() {
    fixture_for(false);
}
fn fixture_for(controls: bool) {
    shm::init();
    ipc::init(1);
    crate::proc::init_first(1);
    crate::memobj::init();
    vm::reserve_all();
    init_input();
    let mut screen = Node {
        name: b"Phone".to_vec(),
        cls: b"IOHIDEventDriver".to_vec(),
        chain: chain(&[b"IOHIDEventDriver", b"IOHIDEventService", b"IOService"]),
        id: 7,
        parent: 0,
        planes: 1,
        ..Default::default()
    };
    set_prop(&mut screen.props, b"PrimaryUsagePage", make_num(kUsagePageDigitizer as u64, 32));
    set_prop(&mut screen.props, b"PrimaryUsage", make_num(kUsageTouchScreen as u64, 32));
    set_prop(&mut screen.props, b"Built-In", vflag(true));
    let hid = Node {
        name: b"IOHIDResource".to_vec(),
        cls: b"IOHIDResource".to_vec(),
        parent: 0,
        id: 11,
        planes: 1,
        ..Default::default()
    };
    building_nodes().extend([Node { children: vec![1, 2], parent: -1, planes: 1, ..Default::default() }, screen, hid]);
    crate::carplay::set_enabled(false);
    add_slot();
    assert_eq!(reg().g_car_touch, -1);
    assert_eq!(g_nodes().len(), 3);
    if controls {
        let mut consumer = g_nodes()[1].clone();
        consumer.name = b"PhoneControls".to_vec();
        consumer.id = 19;
        set_prop(&mut consumer.props, b"PrimaryUsagePage", make_num(kUsagePageConsumer as u64, 32));
        set_prop(&mut consumer.props, b"PrimaryUsage", make_num(kUsageConsumerControl as u64, 32));
        building_nodes()[0].children.push(3);
        building_nodes().push(consumer);
    }
    crate::carplay::set_enabled(true);
    assert!(crate::carplay::set_display_uuid(None));
    add_slot();
    REGISTRY_READY.store(true, Ordering::Release);
}

fn open_object(data: u64, kind: u32) -> u64 {
    let r = call(Kobj::kIoObject, data, 2862, &kind.to_le_bytes(), 0);
    assert_eq!(r.ret, 0);
    index(r.ports[0], Kobj::kIoConnect)
}

#[test]
fn forked_event_system_can_drain_the_shared_producer_without_owning_it() {
    if !crate::kevent::tests::isolated_kevent_test() {
        return;
    }
    fixture();
    crate::iosurface::init();
    set_exe(AIRPLAYD);
    let producer = open_object(2, 0);
    assert_eq!(method(producer, 0, &serialize(&props())), 0);
    assert_eq!(method(producer, 2, &DOWN), 0);
    let child = crate::proc::fork();
    assert_eq!(child.err, 0);
    if child.v1 == 1 {
        let result = std::panic::catch_unwind(|| {
            set_exe(BACKBOARD);
            assert!(reader());
            assert_eq!(OWN_SOURCE.load(Ordering::Relaxed), 0);
            let mut source = 0;
            pump(&mut source);
            pump(&mut source);
            let data = object_data(3);
            let (client, addr) = open_queue(data, false);
            assert_eq!(inspect(addr, 0, registry_id(data), 2, 3, 0.5, 0.5), tail(addr));
            assert_eq!(call(Kobj::kIoConnect, client, 2816, &[], 0).ret, 0);
            on_exit();
        });
        // SAFETY: leave the isolated fork without unwinding into the parent's test runner.
        unsafe { libc::_exit(i32::from(result.is_err())) };
    }
    let pid = crate::proc::host_pid_of(child.v0 as i32);
    assert!(pid > 0);
    let mut status = 0;
    // SAFETY: the returned host PID is this test's child.
    assert_eq!(unsafe { libc::waitpid(pid, &mut status, 0) }, pid);
    assert_eq!(status, 0);
    assert_eq!(method(producer, 4, &[]), 0);
    assert_eq!(shared(|q, _| q.count), Some(0));
    assert!(current(object_data(3)));
    on_exit();
    assert_eq!(method(producer, 4, &[]), kIOReturnNoDevice);
    assert_eq!(shared(|q, _| q.requested.source), Some(0));
}

#[test]
fn a_stalled_guest_ring_reserves_space_for_both_lifts() {
    if !crate::kevent::tests::isolated_kevent_test() {
        return;
    }
    fixture();
    set_exe(AIRPLAYD);
    let producer = open_object(2, 0);
    assert_eq!(method(producer, 0, &serialize(&props())), 0);
    set_exe(BACKBOARD);
    let mut source = 0;
    pump(&mut source);
    let data = object_data(3);
    let (client, addr) = open_queue(data, false);
    let mut moving = DOWN;
    moving[7] = 1;
    for i in 0..320 {
        moving[2] = i as u8;
        moving[8] = (i + 5) as u8;
        assert_eq!(method(producer, 2, &moving), 0);
        pump(&mut source);
    }
    let before = tail(addr);
    let held = hid_lock().car.fingers;
    assert!(held[..2].iter().all(|f| f.down));
    assert!(held[2..].iter().all(|f| !f.down));
    assert!(before > kHidQueueSize - 4096 && before < kHidQueueSize);
    assert_eq!(method(producer, 2, &UP), 0);
    pump(&mut source);
    let id = registry_id(data);
    let lifted = inspect(addr, before, id, 3, 3, held[0].x.into(), held[0].y.into());
    assert_eq!(inspect(addr, lifted, id, 2, 3, held[1].x.into(), held[1].y.into()), tail(addr));
    assert!(hid_lock().car.fingers.iter().all(|f| !f.down));
    assert_eq!(call(Kobj::kIoConnect, client, 2816, &[], 0).ret, 0);
}

fn open_queue(object: u64, port_first: bool) -> (u64, u64) {
    let client = open_object(object, kHidEventServiceClientType);
    let notify = ipc::port_allocate(1);
    let arm = || assert_eq!(call(Kobj::kIoConnect, client, 2867, &[0; 12], notify).ret, 0);
    if port_first {
        arm();
    }
    let reply = call(Kobj::kIoConnect, client, 2863, &[0; 24], 0);
    assert_eq!(reply.ret, 0);
    if !port_first {
        arm();
    }
    (client, u64::from_le_bytes(reply.payload[..8].try_into().unwrap()))
}

fn tail(addr: u64) -> u32 {
    // SAFETY: address is the test's live event mapping.
    unsafe { ((addr + 8) as *const u32).read() }
}

fn inspect(addr: u64, off: u32, sender: u64, count: u32, phase: u32, x: f64, y: f64) -> u32 {
    let len = size_of::<HidEventHeader>() + size_of::<HidDigitizerEventData>();
    assert!(off + 4 + count * len as u32 <= tail(addr));
    let start = addr + 12 + u64::from(off);
    // SAFETY: the checked, complete event sits in the client's live mapping.
    unsafe {
        assert_eq!((start as *const u32).read_unaligned(), count * len as u32);
        let head = ((start + 4) as *const HidEventHeader).read_unaligned();
        assert_eq!(({ head.sender }, { head.event_count }), (sender, count));
        let hand = ((start + 4 + size_of::<HidEventHeader>() as u64) as *const HidDigitizerEventData).read_unaligned();
        assert_eq!(({ hand.x }, { hand.y }, { hand.child_event_mask }), (x, y, phase));
    }
    off + 4 + count * len as u32
}

#[test]
fn guest_hotplug_keeps_phone_and_display_contacts_ports_and_lifetimes_separate() {
    if !crate::kevent::tests::isolated_kevent_test() {
        return;
    }
    fixture();
    assert_eq!(reg().g_car_touch, 3);
    assert_eq!(children_in(0, 1), [1, 2]);
    assert_eq!(registry_walk(g_nodes(), 0, 1, 1), [1, 2]);
    assert_eq!(from_path(b"IOService:/CarPlayTouchScreen"), -1);
    set_exe(BACKBOARD);
    let wake = ipc::port_allocate(1);
    let added = register(b"IOServiceFirstMatch", wake);
    let removed = register(b"IOServiceTerminate", wake);
    assert_eq!((next_object(added), next_object(removed)), (0, 0));
    let first = open_object(2, 0);
    let second = open_object(2, 0);
    let create = serialize(&props());
    set_exe(b"/private/tmp/airplayd");
    assert_eq!(method(first, 0, &create), kIOReturnUnsupported);
    assert_eq!(method(first, 2, &DOWN), kIOReturnNoDevice);
    set_exe(AIRPLAYD);
    assert!(crate::carplay::set_display_uuid(Some("12345678-9abc-4000-8000-0123456789aa")));
    assert_eq!(method(first, 0, &create), kIOReturnUnsupported);
    assert!(crate::carplay::set_display_uuid(Some("12345678-9abc-4000-8000-0123456789ab")));
    assert_eq!(method(first, 0, &create), 0);
    assert_eq!(method(first, 0, &create), EXCLUSIVE);
    assert_eq!(method(first, 2, &DOWN[..11]), kIOReturnBadArgument);
    for (i, value) in [(0, 1), (6, 0), (1, 2), (7, 2), (3, 9), (11, 5)] {
        let mut bad = DOWN;
        bad[i] = value;
        assert_eq!(method(first, 2, &bad), kIOReturnBadArgument);
    }
    assert_eq!(method(first, 2, &DOWN), 0); // no separate RegisterService required
    assert_eq!(method(first, 4, &[]), 0);
    set_exe(BACKBOARD);
    let mut source = 0;
    pump(&mut source);
    pump(&mut source); // pending until backboardd has mapped and armed
    assert_eq!(children_in(0, 1), [1, 2, 3]);
    assert_eq!(from_path(b"IOService:/CarPlayTouchScreen"), 3);
    receive(wake, 101);
    let data = index(next_object(added), Kobj::kIoObject);
    assert_eq!(data, (1u64 << 32) + 3);
    assert_eq!(next_object(added), 0);
    let id = (1u64 << 32) + 12;
    assert_eq!(call(Kobj::kIoObject, data, 2871, &[], 0).payload, id.to_le_bytes());
    let mut context = Value::default();
    let live = node_properties(3, &mut context);
    assert_eq!(live.get(b"displayUUID").unwrap().s, UUID);
    assert!(live.get(b"isApprovedCarPlayDevice").is_none());
    assert!(g_nodes()[1].props.get(b"Built-In").unwrap().b);
    let mut sub = ReplySpec::default();
    reply_cstr(&mut sub, b"IOGeneralInterest");
    sub.u32(1);
    sub.u64(0x12345678abcde);
    let interest = call(Kobj::kIoObject, data, 2869, &sub.payload, wake);
    assert_ne!(ipc::test_register_interest(interest.reply_notifier), 0);
    set_exe(AIRPLAYD);
    assert_eq!(
        call(Kobj::kIoObject, data, 2862, &kHidEventServiceClientType.to_le_bytes(), 0).ret,
        kIOReturnUnsupported
    );
    set_exe(BACKBOARD);
    let (client, addr) = open_queue(data, false);
    let after_down = inspect(addr, 0, id, 2, 3, 0.5, 0.5);
    assert_eq!(tail(addr), after_down);
    {
        let mut st = hid_lock();
        assert_eq!(hid_service_for_idx(&st, kUsagePageDigitizer, kUsageTouchScreen), None);
        let built_in = hid_service_idx(&mut st, 1);
        assert_eq!(hid_service_for_idx(&st, kUsagePageDigitizer, kUsageTouchScreen), Some(built_in));
        assert!(!st.fingers[0].down);
        st.fingers[0].down = true;
    }
    assert_eq!(call(Kobj::kIoConnect, client, 2816, &[], 0).ret, 0);
    let (reopened, addr) = open_queue(data, true);
    assert_eq!(inspect(addr, 0, id, 2, 3, 0.5, 0.5), tail(addr));
    assert_eq!(method(first, 2, &DOWN), 0);
    pump(&mut source);
    assert_eq!(tail(addr), after_down); // unchanged report
    let both = [0, 1, 0xc0, 3, 0x1c, 2, 1, 1, 0x80, 7, 0x38, 4];
    assert_eq!(method(first, 2, &both), 0);
    pump(&mut source);
    let after_both = inspect(addr, after_down, id, 3, 3, 1.0, 1.0);
    assert_eq!(tail(addr), after_both);
    assert!(!hid_lock().car.fingers[1].from_edge);

    set_exe(AIRPLAYD);
    assert_eq!(method(second, 0, &create), 0);
    assert_eq!(method(first, 4, &[]), kIOReturnNoDevice);
    assert_eq!(method(first, 2, &UP), kIOReturnNoDevice);
    assert_eq!(call(Kobj::kIoConnect, first, 2816, &[], 0).ret, 0);
    assert_eq!(method(second, 2, &DOWN), 0);
    set_exe(BACKBOARD);
    pump(&mut source);
    pump(&mut source);
    let partial = inspect(addr, after_both, id, 3, 0x83, 0.5, 0.5);
    assert_eq!(inspect(addr, partial, id, 2, 0x83, 1.0, 1.0), tail(addr));
    receive(wake, 102);
    let terminated = receive(wake, 160);
    assert_eq!(&terminated[112..116], &0xe0000010u32.to_le_bytes());
    receive(wake, 101);
    assert_eq!(index(next_object(removed), Kobj::kIoObject), data);
    assert_eq!(next_object(removed), 0);
    let new_data = index(next_object(added), Kobj::kIoObject);
    assert_ne!(data, new_data);
    assert_eq!(call(Kobj::kIoObject, data, 2862, &[0; 4], 0).ret, kIOReturnNoDevice);
    assert_eq!(call(Kobj::kIoConnect, reopened, 2863, &[0; 24], 0).ret, kIOReturnNoDevice);
    let (new_client, fresh) = open_queue(new_data, false);
    assert_ne!(fresh, addr);
    assert_eq!(call(Kobj::kIoConnect, reopened, 2816, &[], 0).ret, 0);
    let new_id = (2u64 << 32) + 12;
    assert_eq!(inspect(fresh, 0, new_id, 2, 3, 0.5, 0.5), tail(fresh));
    assert_eq!(method(second, 2, &UP), 0);
    pump(&mut source);
    assert_eq!(inspect(fresh, after_down, new_id, 2, 3, 0.5, 0.5), tail(fresh));
    assert!(hid_lock().fingers[0].down);
    assert_eq!(method(second, 1, &[]), 0);
    assert_eq!(method(second, 2, &DOWN), kIOReturnNoDevice);
    pump(&mut source);
    assert_eq!(children_in(0, 1), [1, 2]);
    assert_eq!(call(Kobj::kIoConnect, new_client, 2816, &[], 0).ret, 0);
    assert!(hid_lock().fingers[0].down);
}

// The X/Y pair begins at a non-byte boundary after ID, tip and in-range.
// One finger per report with the optional count field across a split frame.
fn packed_descriptor() -> Vec<u8> {
    vec![
        5, 13, 9, 4, 0xa1, 1, 9, 0x54, 0x15, 0, 0x25, 5, 0x75, 8, 0x95, 1, 0x81, 2, 9, 0x22, 0xa1, 2, 9, 0x51, 0x25,
        63, 0x75, 6, 0x81, 2, 9, 0x42, 9, 0x32, 0x75, 1, 0x95, 2, 0x25, 1, 0x81, 2, 5, 1, 9, 0x30, 9, 0x31, 0x75, 12,
        0x26, 0xff, 15, 0x81, 2, 0xc0, 0xc0,
    ]
}

fn packet(count: u8, id: u8, x: u16, y: u16) -> [u8; 5] {
    [count, 0xc0 | id, x as u8, ((x >> 8) as u8) | ((y << 4) as u8), (y >> 4) as u8]
}

fn touch(fmt: &mut Layout, data: &[u8]) -> Option<Frame> {
    let Decoded::Touch(frame) = fmt.decode(data).unwrap() else { panic!() };
    frame
}

#[test]
fn split_reports_track_ids_across_reordering_and_lifts() {
    let desc = packed_descriptor();
    for i in 0..desc.len() {
        assert!(Layout::parse(&desc[..i]).is_none());
    }
    let mut fmt = Layout::parse(&desc).unwrap();
    assert!(!fmt.buttons());
    assert!(fmt.decode(&packet(6, 1, 3, 2)).is_none());
    assert!(fmt.decode(&packet(1, 1, 3, 2)[..4]).is_none());
    assert!(touch(&mut fmt, &packet(2, 0, 0, 4095)).is_none());
    let frame = touch(&mut fmt, &packet(0, 42, 4095, 0)).unwrap();
    assert_eq!(frame.active_mask(), 3);
    assert_eq!((frame.contacts[0].y, frame.contacts[1].x), (65535, 65535));
    assert!(touch(&mut fmt, &packet(2, 42, 250, 200)).is_none());
    let f = touch(&mut fmt, &packet(0, 0, 80, 900)).unwrap();
    assert_eq!(&f.ids[..2], &[0, 42]);
    assert_eq!(f.contacts[0].x, (80 * 65535 / 4095) as u16);
    let up = touch(&mut fmt, &[0; 5]).unwrap();
    assert_eq!(up.active_mask(), 0);
    for id in 0..5 {
        let f = touch(&mut fmt, &packet(if id == 0 { 5 } else { 0 }, id, 10, 10));
        if id == 4 {
            assert_eq!(f.unwrap().active_mask(), 31);
        } else {
            assert!(f.is_none());
        }
    }
}

fn controller_descriptor() -> Vec<u8> {
    vec![
        5, 1, 9, 4, 0xa1, 1, 0x15, 0x81, 0x25, 127, 0x75, 8, 0x95, 2, 9, 0x30, 9, 0x31, 0x81, 2, 9, 0x37, 9, 0x38,
        0x81, 6, 0x15, 0, 0x25, 7, 0x95, 1, 9, 0x39, 0x81, 0x42, 5, 9, 0x19, 1, 0x29, 3, 0x25, 1, 0x95, 3, 0x75, 1,
        0x81, 2, 0x95, 5, 0x81, 1, 0xc0,
    ]
}

fn keys(fmt: &mut Layout, data: &[u8]) -> hid::Controls {
    let Decoded::Buttons(frame) = fmt.decode(data).unwrap() else { panic!() };
    frame
}

#[test]
fn receiver_axes_hat_dial_and_button_array_are_independent() {
    let mut fmt = Layout::parse(&controller_descriptor()).unwrap();
    assert!(fmt.buttons());
    assert!(fmt.decode(&[0; 5]).is_none());
    let f = keys(&mut fmt, &[127, 0, 0xfe, 2, 7, 5]);
    assert_eq!((f.dial, f.wheel), (-2, 2));
    for usage in [0x010092, 0x010090, 0x010093, 0x0c0041, 0x090003] {
        assert!(f.keys.has(usage));
    }
    assert_eq!(keys(&mut fmt, &[0, 0, 0, 0, 8, 0]).keys, hid::Keys::EMPTY);
    let mut array = Layout::parse(&[
        5, 12, 9, 1, 0xa1, 1, 0x15, 0, 0x25, 2, 0x75, 8, 0x95, 2, 9, 0, 9, 0xb0, 9, 0xb1, 0x81, 0, 0xc0,
    ])
    .unwrap();
    assert_eq!(keys(&mut array, &[2, 2]).keys.iter().collect::<Vec<_>>(), [0x0c00b1]);
    assert_eq!(keys(&mut array, &[0, 0]).keys, hid::Keys::EMPTY);
}

#[test]
fn controls_bind_to_their_display_and_keep_the_union_of_held_keys() {
    // SAFETY: Bus contains only integer fields and zeroable fixed arrays.
    let mut bus: controls::Bus = unsafe { core::mem::zeroed() };
    let mut display = Display::parse(AIRPLAYD, &props()).unwrap();
    display.source = 10;
    assert!(bus.inherited(42, display, 41).is_none());
    assert!(bus.attach(42, 20, display, 10));
    assert!(bus.attach(42, 21, display, 10));
    let mut source = 0;
    assert!(matches!(bus.next(&mut source), Some(Action::ControlDisplay(_))));
    let mut fmt = Layout::parse(&controller_descriptor()).unwrap();
    let down = keys(&mut fmt, &[0, 0, 0, 0, 8, 1]);
    assert!(bus.update(20, down));
    assert!(bus.update(21, down));
    assert!(bus.detach(20));
    for _ in 0..3 {
        let Some(Action::Buttons(f)) = bus.next(&mut source) else { panic!() };
        assert!(f.keys.has(0x0c0041));
    }
    let mut newer = display;
    newer.uuid[0] = b'f';
    assert!(bus.attach(42, 22, newer, 10));
    assert_eq!(bus.inherited(42, display, 42).unwrap().uuid, newer.uuid);
    display.source = 12;
    assert_eq!(bus.inherited(42, display, 42).unwrap().uuid, display.uuid);
    assert!(!bus.detach(21));
    assert!(!bus.update(20, down));
    assert!(bus.exit(42));
    assert!(matches!(bus.next(&mut source), Some(Action::ControlDisplay(_))));
    assert_eq!(source, 0);
}

#[test]
fn external_controls_have_an_independent_registry_queue_and_release_on_disconnect() {
    if !crate::kevent::tests::isolated_kevent_test() {
        return;
    }
    fixture_for(true);
    let producer = open_object(2, 0);
    let mut p = props();
    set_prop(&mut p, b"ReportDescriptor", vbytes(&controller_descriptor()));
    let create = serialize(&p);
    set_exe(BACKBOARD);
    assert_eq!(method(producer, 0, &create), kIOReturnUnsupported);
    set_exe(AIRPLAYD);
    assert_eq!(method(producer, 0, &create), 0);
    assert_eq!(method(producer, 2, &[1]), kIOReturnBadArgument);
    assert_eq!(method(producer, 2, &[0, 0, 0, 0, 8, 1]), 0);
    set_exe(BACKBOARD);
    let mut source = 0;
    let mut step = || {
        let action = shared(|q, _| q.controls.next(&mut source)).flatten().unwrap();
        dispatch(&mut hid_lock(), action);
    };
    step();
    step();
    let node = reg().g_car_controls;
    assert!(node >= 0 && node != reg().g_car_touch);
    let data = object_data(node);
    assert!(current(data));
    assert_eq!(from_path(b"IOService:/CarPlayControls"), node);
    let (client, addr) = open_queue(data, true);
    assert!(hid_service_for_idx(&hid_lock(), kUsagePageConsumer, kUsageConsumerControl).is_none());
    let check = |offset: u32, down: u32| {
        let end = offset + 4 + size_of::<HidKeyboardEvent>() as u32;
        assert!(tail(addr) >= end);
        // SAFETY: the queue mapping contains this complete keyboard event.
        let event = unsafe { ((addr + 16 + u64::from(offset)) as *const HidKeyboardEvent).read_unaligned() };
        assert_eq!(
            ({ event.h.sender }, { event.e.usage_page }, { event.e.usage }, { event.e.down }),
            (registry_id(data), 0x0c, 0x41, down)
        );
        end
    };
    let mut context = Value::default();
    let live = node_properties(node, &mut context);
    assert_eq!(live.get(b"PrimaryUsagePage").unwrap().num, u64::from(kUsagePageConsumer));
    assert_eq!(live.get(b"PrimaryUsage").unwrap().num, u64::from(kUsageConsumerControl));
    assert_eq!(live.get(b"DeviceUsagePairs").unwrap().arr.len(), 5);
    let after_down = check(0, 1);
    assert_eq!(method(producer, 1, &[]), 0);
    step();
    assert_eq!(check(after_down, 0), tail(addr));
    assert!(!current(data));
    assert_eq!(call(Kobj::kIoConnect, client, 2816, &[], 0).ret, 0);
}

fn parallel_two_slot_descriptor() -> Vec<u8> {
    let finger = [
        0x05, 0x0d, 0x09, 0x22, 0xa1, 0x02, 0x09, 0x42, 0x15, 0x00, 0x25, 0x01, 0x75, 0x01, 0x95, 0x01, 0x81, 0x02,
        0x75, 0x07, 0x95, 0x01, 0x81, 0x03, 0x09, 0x51, 0x15, 0x00, 0x25, 0xff, 0x75, 0x08, 0x95, 0x01, 0x81, 0x02,
        0x05, 0x01, 0x15, 0x00, 0x26, 0xe8, 0x03, 0x75, 0x10, 0x95, 0x01, 0x09, 0x30, 0x81, 0x02, 0x09, 0x31, 0x81,
        0x02, 0xc0,
    ];
    [&[0x05, 0x0d, 0x09, 0x04, 0xa1, 0x01][..], &finger, &finger, &[0xc0]].concat()
}

fn parallel_pkt(t0: u8, id0: u8, x0: u16, y0: u16, t1: u8, id1: u8, x1: u16, y1: u16) -> [u8; 12] {
    [
        t0,
        id0,
        x0 as u8,
        (x0 >> 8) as u8,
        y0 as u8,
        (y0 >> 8) as u8,
        t1,
        id1,
        x1 as u8,
        (x1 >> 8) as u8,
        y1 as u8,
        (y1 >> 8) as u8,
    ]
}

#[test]
fn parallel_replacements_avoid_slot_reuse_set_restart_mask_and_ignore_leading_zero_slots() {
    let mut fmt = Layout::parse(&parallel_two_slot_descriptor()).unwrap();
    let f1 = touch(&mut fmt, &parallel_pkt(1, 1, 500, 500, 0, 0, 0, 0)).unwrap();
    assert_eq!((f1.active_mask(), f1.restart_mask, f1.ids[0]), (1, 0, 1));
    // Simultaneous lift of ID 1 (slot 0) and new ID 6 picks slot 1 instead of reusing slot 0.
    let f2 = touch(&mut fmt, &parallel_pkt(0, 1, 500, 500, 1, 6, 500, 500)).unwrap();
    assert_eq!((f2.active_mask(), f2.restart_mask, f2.ids[1]), (2, 0, 6));
    // Saturate all 5 slots (IDs 6, 2, 3, 4, 5), then replace ID 6 with ID 9 in one packet.
    let _ = touch(&mut fmt, &parallel_pkt(1, 2, 100, 100, 1, 3, 200, 200)).unwrap();
    let f4 = touch(&mut fmt, &parallel_pkt(1, 4, 300, 300, 1, 5, 400, 400)).unwrap();
    assert_eq!(f4.active_mask(), 31);
    let f5 = touch(&mut fmt, &parallel_pkt(0, 6, 500, 500, 1, 9, 500, 500)).unwrap();
    assert_eq!((f5.active_mask(), f5.restart_mask, f5.ids[1]), (31, 1 << 1, 9));

    // Leading zero-filled unused slot (tip=0, id=0) before active contact with ID 0 stays down.
    let mut zero_fmt = Layout::parse(&parallel_two_slot_descriptor()).unwrap();
    let z1 = touch(&mut zero_fmt, &parallel_pkt(0, 0, 0, 0, 1, 0, 500, 500)).unwrap();
    assert_eq!((z1.active_mask(), z1.restart_mask, z1.ids[0]), (1, 0, 0));
    let z2 = touch(&mut zero_fmt, &parallel_pkt(0, 0, 0, 0, 1, 0, 520, 500)).unwrap();
    assert_eq!((z2.active_mask(), z2.restart_mask, z2.ids[0]), (1, 0, 0));
    assert!(z2.contacts[0].x > z1.contacts[0].x);
    let z3 = touch(&mut zero_fmt, &parallel_pkt(0, 0, 0, 0, 0, 0, 520, 500)).unwrap();
    assert_eq!((z3.active_mask(), z3.restart_mask), (0, 0));
}

#[test]
fn alternating_parallel_replacements_deliver_lifts_before_downs_without_overlap() {
    if !crate::kevent::tests::isolated_kevent_test() {
        return;
    }
    fixture();
    set_exe(AIRPLAYD);
    let producer = open_object(2, 0);
    let mut p = props();
    set_prop(&mut p, b"ReportDescriptor", vbytes(&parallel_two_slot_descriptor()));
    assert_eq!(method(producer, 0, &serialize(&p)), 0);
    set_exe(BACKBOARD);
    let mut source = 0;
    pump(&mut source);
    let data = object_data(3);
    let (client, addr) = open_queue(data, false);
    let id = registry_id(data);
    for pkt in [
        parallel_pkt(1, 1, 500, 500, 0, 0, 0, 0),
        parallel_pkt(0, 1, 500, 500, 1, 6, 600, 600),
        parallel_pkt(0, 6, 600, 600, 1, 7, 500, 500),
        parallel_pkt(0, 7, 500, 500, 0, 0, 0, 0),
    ] {
        assert_eq!(method(producer, 2, &pkt), 0);
        pump(&mut source);
    }
    // Every event must carry event_count == 2 (hand + 1 finger): never a 2-finger overlap.
    let elem = (size_of::<HidEventHeader>() + size_of::<HidDigitizerEventData>()) as u32;
    let mut off = 0u32;
    let mut events = 0u32;
    while off < tail(addr) {
        let start = addr + 12 + u64::from(off);
        // SAFETY: queue mapping contains complete digitizer entries up to tail.
        let (sz, head) = unsafe {
            ((start as *const u32).read_unaligned(), ((start + 4) as *const HidEventHeader).read_unaligned())
        };
        assert_eq!((sz, { head.sender }, { head.event_count }), (2 * elem, id, 2));
        off += 4 + sz;
        events += 1;
    }
    assert_eq!(events, 6); // down 0, up 0, down 1, up 1, down 0, up 0
    assert_eq!(call(Kobj::kIoConnect, client, 2816, &[], 0).ret, 0);
}

#[test]
fn stalled_five_finger_ring_reserves_space_for_all_five_lifts() {
    if !crate::kevent::tests::isolated_kevent_test() {
        return;
    }
    fixture();
    set_exe(AIRPLAYD);
    let producer = open_object(2, 0);
    let mut p = props();
    set_prop(&mut p, b"ReportDescriptor", vbytes(&packed_descriptor()));
    assert_eq!(method(producer, 0, &serialize(&p)), 0);
    set_exe(BACKBOARD);
    let mut source = 0;
    pump(&mut source);
    let data = object_data(3);
    let (client, addr) = open_queue(data, false);
    for step in 0..80u16 {
        for id in 0..5u8 {
            let pkt = packet(if id == 0 { 5 } else { 0 }, id, 100 + step * 5 + u16::from(id), 200);
            assert_eq!(method(producer, 2, &pkt), 0);
        }
        pump(&mut source);
    }
    let before = tail(addr);
    assert!(hid_lock().car.fingers.iter().all(|f| f.down));
    assert!(before < kHidQueueSize);
    // Lift all 5 fingers while the guest ring is stalled: every lift must fit.
    assert_eq!(method(producer, 2, &[0; 5]), 0);
    pump(&mut source);
    assert!(hid_lock().car.fingers.iter().all(|f| !f.down));
    assert!(tail(addr) > before);
    assert_eq!(call(Kobj::kIoConnect, client, 2816, &[], 0).ret, 0);
}

#[test]
fn multi_report_controls_arrays_and_joysticks_keep_independent_state() {
    // Report ID 1: Consumer (Play/Pause 0xCD, Siri 0xCF)
    // Report ID 2: Telephony (Hook Switch 0x20)
    // Report ID 3: Multi-axis Dial (0x37) + Button 1 (0x09/0x01 -> Consumer Menu Pick 0x0C/0x41)
    let wheel_desc = [
        0x05, 0x0c, 0x09, 0x01, 0xa1, 0x01, 0x85, 0x01, 0x15, 0x00, 0x25, 0x01, 0x75, 0x01, 0x95, 0x02, 0x09, 0xcd,
        0x09, 0xcf, 0x81, 0x02, 0x75, 0x06, 0x95, 0x01, 0x81, 0x03, 0xc0, 0x05, 0x0b, 0x09, 0x01, 0xa1, 0x01, 0x85,
        0x02, 0x75, 0x01, 0x95, 0x01, 0x09, 0x20, 0x81, 0x02, 0x75, 0x07, 0x95, 0x01, 0x81, 0x03, 0xc0, 0x05, 0x01,
        0x09, 0x08, 0xa1, 0x01, 0x85, 0x03, 0x05, 0x09, 0x19, 0x01, 0x29, 0x01, 0x15, 0x00, 0x25, 0x01, 0x75, 0x01,
        0x95, 0x01, 0x81, 0x02, 0x75, 0x07, 0x95, 0x01, 0x81, 0x03, 0x05, 0x01, 0x15, 0x81, 0x25, 0x7f, 0x75, 0x08,
        0x95, 0x01, 0x09, 0x37, 0x81, 0x06, 0xc0,
    ];
    let mut fmt = Layout::parse(&wheel_desc).unwrap();
    assert!(fmt.buttons());
    assert!(fmt.decode(&[9, 0]).is_none());
    assert!(fmt.decode(&[1]).is_none());
    let f1 = keys(&mut fmt, &[1, 0x03]);
    assert!(f1.keys.has(0x0c00cd) && f1.keys.has(0x0c00cf));
    // Report ID 2 adds Telephony Hook Switch while preserving Report ID 1's keys.
    let f2 = keys(&mut fmt, &[2, 0x01]);
    assert!(f2.keys.has(0x0c00cd) && f2.keys.has(0x0c00cf) && f2.keys.has(0x0b0020));
    // Report ID 3 adds knob push (-> 0x0c0041) and dial -3 without dropping other reports.
    let f3 = keys(&mut fmt, &[3, 0x01, 0xfd]);
    assert_eq!(f3.dial, -3);
    assert!(f3.keys.has(0x0c0041) && f3.keys.has(0x0b0020) && f3.keys.has(0x0c00cd));

    // Dual-report Consumer Array with explicit list (min 1) and range (0x00..=0x2ff),
    // plus rejection of an unmapped Consumer Array.
    let dual_arr = [
        0x05, 0x0c, 0x09, 0x01, 0xa1, 0x01, 0x85, 0x01, 0x15, 0x01, 0x25, 0x03, 0x09, 0xcd, 0x09, 0xb5, 0x09, 0xcf,
        0x75, 0x08, 0x95, 0x01, 0x81, 0x00, 0x85, 0x02, 0x15, 0x00, 0x26, 0xff, 0x02, 0x19, 0x00, 0x2a, 0xff, 0x02,
        0x75, 0x10, 0x95, 0x01, 0x81, 0x00, 0xc0,
    ];
    let mut arr = Layout::parse(&dual_arr).unwrap();
    assert!(keys(&mut arr, &[1, 3]).keys.has(0x0c00cf));
    let both = keys(&mut arr, &[2, 0xb5, 0x00]);
    assert!(both.keys.has(0x0c00cf) && both.keys.has(0x0c00b5));
    assert!(keys(&mut arr, &[1, 0]).keys.has(0x0c00b5));
    assert!(Layout::parse(&[
        0x05, 0x0c, 0x09, 0x01, 0xa1, 0x01, 0x15, 0x00, 0x25, 0x10, 0x75, 0x08, 0x95, 0x01, 0x81, 0x00, 0xc0,
    ])
    .is_none());

    // Unsigned 0..255 joystick axes (0x25 0xff) and signed -127..127 deadzone.
    let uaxes = [
        0x05, 0x01, 0x09, 0x08, 0xa1, 0x01, 0x09, 0x30, 0x09, 0x31, 0x15, 0x00, 0x25, 0xff, 0x75, 0x08, 0x95, 0x02,
        0x81, 0x02, 0xc0,
    ];
    let mut ufmt = Layout::parse(&uaxes).unwrap();
    assert_eq!(keys(&mut ufmt, &[128, 128]).keys, hid::Keys::EMPTY);
    let ld = keys(&mut ufmt, &[10, 240]);
    assert!(ld.keys.has(0x010093) && ld.keys.has(0x010091));

    let saxes = [
        0x05, 0x01, 0x09, 0x08, 0xa1, 0x01, 0x09, 0x30, 0x09, 0x31, 0x15, 0x81, 0x25, 0x7f, 0x75, 0x08, 0x95, 0x02,
        0x81, 0x02, 0xc0,
    ];
    let mut sfmt = Layout::parse(&saxes).unwrap();
    assert_eq!(keys(&mut sfmt, &[3, 0xfb]).keys, hid::Keys::EMPTY); // small drift ignored
    let ur = keys(&mut sfmt, &[16, 0x81]);
    assert!(ur.keys.has(0x010092) && ur.keys.has(0x010090));
}

#[test]
fn controls_inherit_uuid_safely_and_separate_interest_and_exit() {
    if !crate::kevent::tests::isolated_kevent_test() {
        return;
    }
    fixture_for(true);
    set_exe(AIRPLAYD);
    let mut ctrl_no_uuid = Value::default();
    set_prop(&mut ctrl_no_uuid, b"Transport", vstr(b"AirPlay"));
    set_prop(&mut ctrl_no_uuid, b"isCarPlayDevice", vflag(true));
    set_prop(&mut ctrl_no_uuid, b"ReportDescriptor", vbytes(&controller_descriptor()));

    // Without an active touchscreen or controls binding, UUID-less controls are refused.
    let c0 = open_object(2, 0);
    assert_eq!(method(c0, 0, &serialize(&ctrl_no_uuid)), kIOReturnUnsupported);

    // Attach touchscreen A, then UUID-less controls inherit A's UUID.
    let t1 = open_object(2, 0);
    assert_eq!(method(t1, 0, &serialize(&props())), 0);
    let c1 = open_object(2, 0);
    assert_eq!(method(c1, 0, &serialize(&ctrl_no_uuid)), 0);

    // Attach explicit controls B while touchscreen A is still active: a UUID-less sibling
    // must inherit B, never reverting to A.
    let uuid_b = b"22222222-5555-4000-8000-0123456789ab";
    let mut ctrl_b = ctrl_no_uuid.clone();
    set_prop(&mut ctrl_b, b"displayUUID", vstr(uuid_b));
    let c2 = open_object(2, 0);
    assert_eq!(method(c2, 0, &serialize(&ctrl_b)), 0);
    assert_eq!(method(c1, 4, &[]), kIOReturnNoDevice); // c1 replaced by c2
    let c3 = open_object(2, 0);
    assert_eq!(method(c3, 0, &serialize(&ctrl_no_uuid)), 0);
    assert_eq!(method(c2, 4, &[]), 0); // c2 still valid alongside sibling c3

    // Subscribe to IOGeneralInterest on touch and controls separately: terminating touch
    // must NOT terminate controls.
    set_exe(BACKBOARD);
    let mut t_src = 0;
    let mut c_src = 0;
    let mut drain = || {
        while let Some(action) = shared(|q, _| q.next_input(&mut t_src, &mut c_src)).flatten() {
            dispatch(&mut hid_lock(), action);
        }
    };
    drain();
    let touch_data = object_data(reg().g_car_touch);
    let ctrl_data = object_data(reg().g_car_controls);
    let wake_t = ipc::port_allocate(1);
    let wake_c = ipc::port_allocate(1);
    let mut sub = ReplySpec::default();
    reply_cstr(&mut sub, b"IOGeneralInterest");
    sub.u32(1);
    sub.u64(0x12345678abcde);
    assert_ne!(
        ipc::test_register_interest(call(Kobj::kIoObject, touch_data, 2869, &sub.payload, wake_t).reply_notifier),
        0
    );
    assert_ne!(
        ipc::test_register_interest(call(Kobj::kIoObject, ctrl_data, 2869, &sub.payload, wake_c).reply_notifier),
        0
    );
    set_exe(AIRPLAYD);
    assert_eq!(method(t1, 1, &[]), 0);
    set_exe(BACKBOARD);
    drain();
    receive(wake_t, 160);
    assert!(ipc::port_peek(ipc::current_task(), wake_c, 0, 0, 8).is_err());
    assert!(current(ctrl_data));

    // Process exit detaches remaining controls cleanly.
    on_exit();
    drain();
    receive(wake_c, 160);
    assert!(!current(ctrl_data));
}

#[test]
fn touch_descriptors_enforce_matching_report_ids_and_allow_vendor_reports() {
    // Reject mixed Contact Count on Report ID 2 with Tip/X/Y on Report ID 1.
    let mixed_cc = [
        0x05, 0x0d, 0x09, 0x04, 0xa1, 0x01, 0x85, 0x01, 0x09, 0x22, 0xa1, 0x02, 0x09, 0x42, 0x15, 0x00, 0x25, 0x01,
        0x75, 0x01, 0x95, 0x01, 0x81, 0x02, 0x75, 0x07, 0x95, 0x01, 0x81, 0x03, 0x05, 0x01, 0x15, 0x00, 0x26, 0xe8,
        0x03, 0x75, 0x10, 0x95, 0x01, 0x09, 0x30, 0x81, 0x02, 0x09, 0x31, 0x81, 0x02, 0xc0, 0x85, 0x02, 0x05, 0x0d,
        0x09, 0x54, 0x15, 0x00, 0x25, 0x0a, 0x75, 0x08, 0x95, 0x01, 0x81, 0x02, 0xc0,
    ];
    assert!(Layout::parse(&mixed_cc).is_none());

    // Reject a second Contact Count on Report ID 2 after Report ID 1 already bound Contact Count.
    let second_cc_other_rid = [
        0x05, 0x0d, 0x09, 0x04, 0xa1, 0x01, 0x85, 0x01, 0x09, 0x22, 0xa1, 0x02, 0x09, 0x42, 0x15, 0x00, 0x25, 0x01,
        0x75, 0x01, 0x95, 0x01, 0x81, 0x02, 0x75, 0x07, 0x95, 0x01, 0x81, 0x03, 0x05, 0x01, 0x15, 0x00, 0x26, 0xe8,
        0x03, 0x75, 0x10, 0x95, 0x01, 0x09, 0x30, 0x81, 0x02, 0x09, 0x31, 0x81, 0x02, 0xc0, 0x05, 0x0d, 0x09, 0x54,
        0x15, 0x00, 0x25, 0x0a, 0x75, 0x08, 0x95, 0x01, 0x81, 0x02, 0x85, 0x02, 0x05, 0x0d, 0x09, 0x54, 0x15, 0x00,
        0x25, 0x0a, 0x75, 0x08, 0x95, 0x01, 0x81, 0x02, 0xc0,
    ];
    assert!(Layout::parse(&second_cc_other_rid).is_none());

    // Reject mixed Y, Tip, Contact ID, and In Range across Report IDs 1 and 2.
    let mixed_y = [
        0x05, 0x0d, 0x09, 0x04, 0xa1, 0x01, 0x85, 0x01, 0x09, 0x22, 0xa1, 0x02, 0x09, 0x42, 0x15, 0x00, 0x25, 0x01,
        0x75, 0x01, 0x95, 0x01, 0x81, 0x02, 0x75, 0x07, 0x95, 0x01, 0x81, 0x03, 0x05, 0x01, 0x15, 0x00, 0x26, 0xe8,
        0x03, 0x75, 0x10, 0x95, 0x01, 0x09, 0x30, 0x81, 0x02, 0x85, 0x02, 0x09, 0x31, 0x81, 0x02, 0xc0, 0xc0,
    ];
    assert!(Layout::parse(&mixed_y).is_none());

    let mixed_tip = [
        0x05, 0x0d, 0x09, 0x04, 0xa1, 0x01, 0x85, 0x02, 0x09, 0x22, 0xa1, 0x02, 0x09, 0x42, 0x15, 0x00, 0x25, 0x01,
        0x75, 0x01, 0x95, 0x01, 0x81, 0x02, 0x75, 0x07, 0x95, 0x01, 0x81, 0x03, 0x85, 0x01, 0x05, 0x01, 0x15, 0x00,
        0x26, 0xe8, 0x03, 0x75, 0x10, 0x95, 0x01, 0x09, 0x30, 0x81, 0x02, 0x09, 0x31, 0x81, 0x02, 0xc0, 0xc0,
    ];
    assert!(Layout::parse(&mixed_tip).is_none());

    let mixed_slot = [
        0x05, 0x0d, 0x09, 0x04, 0xa1, 0x01, 0x85, 0x01, 0x09, 0x22, 0xa1, 0x02, 0x09, 0x42, 0x15, 0x00, 0x25, 0x01,
        0x75, 0x01, 0x95, 0x01, 0x81, 0x02, 0x75, 0x07, 0x95, 0x01, 0x81, 0x03, 0x05, 0x01, 0x15, 0x00, 0x26, 0xe8,
        0x03, 0x75, 0x10, 0x95, 0x01, 0x09, 0x30, 0x81, 0x02, 0x09, 0x31, 0x81, 0x02, 0x85, 0x02, 0x05, 0x0d, 0x09,
        0x51, 0x15, 0x00, 0x25, 0xff, 0x75, 0x08, 0x95, 0x01, 0x81, 0x02, 0xc0, 0xc0,
    ];
    assert!(Layout::parse(&mixed_slot).is_none());

    let mixed_range = [
        0x05, 0x0d, 0x09, 0x04, 0xa1, 0x01, 0x85, 0x01, 0x09, 0x22, 0xa1, 0x02, 0x09, 0x42, 0x15, 0x00, 0x25, 0x01,
        0x75, 0x01, 0x95, 0x01, 0x81, 0x02, 0x75, 0x07, 0x95, 0x01, 0x81, 0x03, 0x05, 0x01, 0x15, 0x00, 0x26, 0xe8,
        0x03, 0x75, 0x10, 0x95, 0x01, 0x09, 0x30, 0x81, 0x02, 0x09, 0x31, 0x81, 0x02, 0x85, 0x02, 0x05, 0x0d, 0x09,
        0x32, 0x15, 0x00, 0x25, 0x01, 0x75, 0x01, 0x95, 0x01, 0x81, 0x02, 0x75, 0x07, 0x95, 0x01, 0x81, 0x03, 0xc0,
        0xc0,
    ];
    assert!(Layout::parse(&mixed_range).is_none());

    // Unrelated vendor Input report on Report ID 2 inside Touch Screen stays allowed.
    let vendor_other_rid = [
        0x05, 0x0d, 0x09, 0x04, 0xa1, 0x01, 0x85, 0x01, 0x09, 0x22, 0xa1, 0x02, 0x09, 0x42, 0x15, 0x00, 0x25, 0x01,
        0x75, 0x01, 0x95, 0x01, 0x81, 0x02, 0x75, 0x07, 0x95, 0x01, 0x81, 0x03, 0x05, 0x01, 0x15, 0x00, 0x26, 0xe8,
        0x03, 0x75, 0x10, 0x95, 0x01, 0x09, 0x30, 0x81, 0x02, 0x09, 0x31, 0x81, 0x02, 0xc0, 0x85, 0x02, 0x06, 0x00,
        0xff, 0x09, 0x01, 0x15, 0x00, 0x26, 0xff, 0x00, 0x75, 0x08, 0x95, 0x01, 0x81, 0x02, 0xc0,
    ];
    let mut vendor_fmt = Layout::parse(&vendor_other_rid).unwrap();
    assert!(!vendor_fmt.buttons());
    // Report ID 2 is rejected at decode time for touch, Report ID 1 decodes cleanly.
    assert!(vendor_fmt.decode(&[2, 0]).is_none());
    let f = touch(&mut vendor_fmt, &[1, 1, 0xf4, 0x01, 0xf4, 0x01]).unwrap();
    assert_eq!(f.active_mask(), 1);

    // Contact Count preceding Finger on the same Report ID stays accepted.
    let cc_before_finger = [
        0x05, 0x0d, 0x09, 0x04, 0xa1, 0x01, 0x85, 0x01, 0x09, 0x54, 0x15, 0x00, 0x25, 0x0a, 0x75, 0x08, 0x95, 0x01,
        0x81, 0x02, 0x09, 0x22, 0xa1, 0x02, 0x09, 0x42, 0x15, 0x00, 0x25, 0x01, 0x75, 0x01, 0x95, 0x01, 0x81, 0x02,
        0x75, 0x07, 0x95, 0x01, 0x81, 0x03, 0x05, 0x01, 0x15, 0x00, 0x26, 0xe8, 0x03, 0x75, 0x10, 0x95, 0x01, 0x09,
        0x30, 0x81, 0x02, 0x09, 0x31, 0x81, 0x02, 0xc0, 0xc0,
    ];
    let mut cc_first = Layout::parse(&cc_before_finger).unwrap();
    let f = touch(&mut cc_first, &[1, 1, 1, 0xf4, 0x01, 0xf4, 0x01]).unwrap();
    assert_eq!(f.active_mask(), 1);
}

#[test]
fn widened_32bit_hid_ranges_avoid_overflow_and_clamp_unsigned_coordinates() {
    // Wide signed 32-bit touch (-100..INT32_MAX) must not overflow signed 32-bit span.
    let wide_signed_touch = [
        0x05, 0x0d, 0x09, 0x04, 0xa1, 0x01, 0x09, 0x22, 0xa1, 0x02, 0x09, 0x42, 0x15, 0x00, 0x25, 0x01, 0x75, 0x01,
        0x95, 0x01, 0x81, 0x02, 0x75, 0x07, 0x95, 0x01, 0x81, 0x03, 0x05, 0x01, 0x15, 0x9c, 0x27, 0xff, 0xff, 0xff,
        0x7f, 0x75, 0x20, 0x95, 0x01, 0x09, 0x30, 0x81, 0x02, 0x09, 0x31, 0x81, 0x02, 0xc0, 0xc0,
    ];
    let mut wide_fmt = Layout::parse(&wide_signed_touch).unwrap();
    let wf = touch(&mut wide_fmt, &[1, 0, 0, 0, 0, 0, 0, 0, 0]).unwrap();
    assert!(wf.contacts[0].down && wf.contacts[0].x <= 1);

    // Unsigned 32-bit touch (0..INT32_MAX) with bit 31 set (0x80000000) clamps to 1.0 (65535), not 0.
    let u32_touch = [
        0x05, 0x0d, 0x09, 0x04, 0xa1, 0x01, 0x09, 0x22, 0xa1, 0x02, 0x09, 0x42, 0x15, 0x00, 0x25, 0x01, 0x75, 0x01,
        0x95, 0x01, 0x81, 0x02, 0x75, 0x07, 0x95, 0x01, 0x81, 0x03, 0x05, 0x01, 0x15, 0x00, 0x27, 0xff, 0xff, 0xff,
        0x7f, 0x75, 0x20, 0x95, 0x01, 0x09, 0x30, 0x81, 0x02, 0x09, 0x31, 0x81, 0x02, 0xc0, 0xc0,
    ];
    let mut u32_fmt = Layout::parse(&u32_touch).unwrap();
    let uf = touch(&mut u32_fmt, &[1, 0x00, 0x00, 0x00, 0x80, 0x00, 0x00, 0x00, 0x00]).unwrap();
    assert!(uf.contacts[0].down && uf.contacts[0].x == u16::MAX && uf.contacts[0].y == 0);

    // Axis with Logical Min = INT32_MIN and Logical Max = 0 exceeds the 255 span cap and is rejected.
    let overflow_axis = [
        0x05, 0x01, 0x09, 0x08, 0xa1, 0x01, 0x09, 0x30, 0x17, 0x00, 0x00, 0x00, 0x80, 0x25, 0x00, 0x75, 0x10, 0x95,
        0x01, 0x81, 0x02, 0xc0,
    ];
    assert!(Layout::parse(&overflow_axis).is_none());

    // Extreme signed axis (INT32_MIN..INT32_MAX) is accepted and stays neutral at -32768.
    let full_s32_axis = [
        0x05, 0x01, 0x09, 0x08, 0xa1, 0x01, 0x09, 0x30, 0x17, 0x00, 0x00, 0x00, 0x80, 0x27, 0xff, 0xff, 0xff, 0x7f,
        0x75, 0x10, 0x95, 0x01, 0x81, 0x02, 0xc0,
    ];
    let mut s32_fmt = Layout::parse(&full_s32_axis).unwrap();
    assert_eq!(keys(&mut s32_fmt, &[0x00, 0x80]).keys, hid::Keys::EMPTY);

    // Extreme Consumer Array logical range (INT32_MIN..INT32_MAX) maps INT32_MIN without overflow
    // and rejects out-of-range positive values.
    let extreme_arr = [
        0x05, 0x0c, 0x09, 0x01, 0xa1, 0x01, 0x17, 0x00, 0x00, 0x00, 0x80, 0x27, 0xff, 0xff, 0xff, 0x7f, 0x19, 0x40,
        0x29, 0x50, 0x75, 0x10, 0x95, 0x01, 0x81, 0x00, 0xc0,
    ];
    let mut arr_fmt = Layout::parse(&extreme_arr).unwrap();
    assert_eq!(keys(&mut arr_fmt, &[0xff, 0x7f]).keys, hid::Keys::EMPTY);
    let extreme_arr_s8 = [
        0x05, 0x0c, 0x09, 0x01, 0xa1, 0x01, 0x15, 0x80, 0x27, 0xff, 0xff, 0xff, 0x7f, 0x19, 0x40, 0x29, 0x50, 0x75,
        0x08, 0x95, 0x01, 0x81, 0x00, 0xc0,
    ];
    let mut arr_s8 = Layout::parse(&extreme_arr_s8).unwrap();
    assert!(keys(&mut arr_s8, &[0x80]).keys.has(0x0c0040));
    assert_eq!(keys(&mut arr_s8, &[0x7f]).keys, hid::Keys::EMPTY);
}
