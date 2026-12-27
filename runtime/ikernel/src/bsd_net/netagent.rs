// SPDX-License-Identifier: GPL-3.0-or-later

//! Darwin network agent control. Each control socket has a Linux abstract
//! datagram address. The shared registry lets NECP deliver messages to the
//! owner even after the socket has been passed to another guest process.

use super::*;
use crate::bsd_sysctl::{copy_in, copy_out};
use core::mem::offset_of;

const NAME: &[u8] = b"com.apple.net.netagent";
pub(crate) const CONTROL_ID: u32 = 0x4e41_0001;
const PREFIX: &[u8] = b"\0oneios.na.";
const MAX_SESSIONS: usize = 128;
const MAX_AGENTS: usize = 256;
const MAX_ASSOCIATIONS: usize = 512;
const AGENT_HEADER: usize = 216;
const MAX_DATA: usize = 4096;
const REGISTERED: u32 = 1;
const ACTIVE: u32 = 2;
const USER_ACTIVATED: u32 = 8;

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(C)]
struct Endpoint {
    name: [u8; 32],
    len: u32,
}

impl Endpoint {
    fn address(&self) -> (sockaddr_un, socklen_t) {
        let mut addr: sockaddr_un = unsafe { zeroed() };
        addr.sun_family = AF_UNIX as sa_family_t;
        // SAFETY: the endpoint is bounded by the fixed name array.
        unsafe {
            ptr::copy_nonoverlapping(self.name.as_ptr(), addr.sun_path.as_mut_ptr().cast(), self.len as usize);
        }
        (addr, (offset_of!(sockaddr_un, sun_path) + self.len as usize) as socklen_t)
    }

    fn from_fd(fd: c_int) -> Option<Self> {
        let mut addr: sockaddr_un = unsafe { zeroed() };
        let mut len = size_of::<sockaddr_un>() as socklen_t;
        // SAFETY: addr and len are writable local objects.
        if unsafe { getsockname(fd, ptr::from_mut(&mut addr).cast(), &mut len) } != 0
            || addr.sun_family as c_int != AF_UNIX
        {
            return None;
        }
        let n = (len as usize).checked_sub(offset_of!(sockaddr_un, sun_path))?;
        if n < PREFIX.len() || n > 32 {
            return None;
        }
        let mut name = [0; 32];
        unsafe { ptr::copy_nonoverlapping(addr.sun_path.as_ptr().cast(), name.as_mut_ptr(), n) };
        name.starts_with(PREFIX).then_some(Self { name, len: n as u32 })
    }

    fn send(&self, fd: c_int, data: &[u8]) -> Result<(), c_int> {
        let (addr, len) = self.address();
        // SAFETY: the address and data live through the nonblocking send.
        let n = unsafe {
            sendto(fd, data.as_ptr().cast(), data.len(), MSG_DONTWAIT | MSG_NOSIGNAL, ptr::from_ref(&addr).cast(), len)
        };
        if n < 0 {
            Err(d::err(errno()))
        } else if n as usize != data.len() {
            Err(d::err(ENOBUFS))
        } else {
            Ok(())
        }
    }

    fn alive(&self) -> bool {
        // Connecting a temporary datagram socket tests the abstract address
        // without putting a packet into the agent's receive queue.
        let fd = unsafe { socket(AF_UNIX, SOCK_DGRAM | SOCK_CLOEXEC, 0) };
        if fd < 0 {
            return true; // Resource exhaustion is not proof of a dead owner.
        }
        let (addr, len) = self.address();
        let rc = unsafe { connect(fd, ptr::from_ref(&addr).cast(), len) };
        let e = if rc != 0 { errno() } else { 0 };
        unsafe { close(fd) };
        rc == 0 || !matches!(e, ENOENT | ECONNREFUSED)
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Session {
    endpoint: Endpoint,
    used: u8,
    multiple: u8,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Registration {
    endpoint: Endpoint,
    used: u8,
    length: u32,
    use_count: u64,
    token_low_water: u32,
    generation: u32,
    bytes: [u8; AGENT_HEADER + MAX_DATA],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Association {
    name: [u8; 16],
    uuid: [u8; 16],
}

#[repr(C)]
struct State {
    lock: shm::Lock,
    serial: u64,
    generation: core::sync::atomic::AtomicU64,
    sessions: [Session; MAX_SESSIONS],
    agents: [Registration; MAX_AGENTS],
    associations: [Association; MAX_ASSOCIATIONS],
    assertions: [Assertion; 8192],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Assertion {
    client: [u8; 16],
    agent: [u8; 16],
}

static STATE: Global<*mut State> = Global::new(ptr::null_mut());

pub(crate) fn init() {
    // SAFETY: called once before the first fork, in the shared arena.
    unsafe { *STATE.get() = crate::proc::shared_slot(c"netagent", size_of::<State>()).cast() };
}

fn state() -> *mut State {
    unsafe { *STATE.get() }
}

pub(crate) fn generation() -> u64 {
    let p = state();
    if p.is_null() {
        0
    } else {
        unsafe { (*p).generation.load(Ordering::Acquire) }
    }
}

fn changed(st: &State) -> u64 {
    st.generation.fetch_add(1, Ordering::Release).wrapping_add(1)
}

pub(crate) fn control_id(name: &[u8]) -> Option<u32> {
    (name == NAME).then_some(CONTROL_ID)
}

pub(crate) fn is_fd(fd: c_int) -> bool {
    Endpoint::from_fd(fd).is_some()
}

fn clear_references(associations: &mut [Association], assertions: &mut [Assertion], uuid: [u8; 16]) {
    for association in associations {
        if association.uuid == uuid {
            association.uuid = [0; 16];
        }
    }
    for assertion in assertions {
        if assertion.agent == uuid {
            *assertion = Assertion { client: [0; 16], agent: [0; 16] };
        }
    }
}

fn clear_endpoint(state: &mut State, endpoint: Endpoint) {
    for r in &mut state.agents {
        if r.used != 0 && r.endpoint == endpoint {
            let uuid: [u8; 16] = r.bytes[..16].try_into().unwrap();
            clear_references(&mut state.associations, &mut state.assertions, uuid);
            r.used = 0;
        }
    }
    for s in &mut state.sessions {
        if s.used != 0 && s.endpoint == endpoint {
            s.used = 0;
        }
    }
    changed(state);
}

pub(crate) fn connect_control(fd: c_int, bytes: &[u8]) -> Sys {
    if bytes.len() < 12 || bytes[1] != 32 || u32::from_ne_bytes(bytes[4..8].try_into().unwrap()) != CONTROL_ID {
        return Sys::fail(d::EINVAL_);
    }
    // NETAGENT_CONTROL_NAME is privileged in XNU.
    if crate::proc::cred_copy().euid != 0 {
        return Sys::fail(d::EPERM_);
    }
    let p = state();
    if p.is_null() {
        return Sys::fail(d::ENOTSUP_);
    }
    let _hold = unsafe { shm::Hold::new(&(*p).lock) };
    let st = unsafe { &mut *p };
    // A socket may have been closed in another process. Reclaim its entries
    // only after the kernel confirms that its address has disappeared.
    if !st.sessions.iter().any(|s| s.used == 0) {
        let dead: Vec<_> = st.sessions.iter().filter(|s| !s.endpoint.alive()).map(|s| s.endpoint).collect();
        for endpoint in dead {
            clear_endpoint(st, endpoint);
        }
    }
    let Some(index) = st.sessions.iter().position(|s| s.used == 0) else { return Sys::fail(d::ENOSPC_) };
    st.serial = st.serial.wrapping_add(1);
    let mut endpoint = Endpoint { name: [0; 32], len: (PREFIX.len() + 12) as u32 };
    endpoint.name[..PREFIX.len()].copy_from_slice(PREFIX);
    endpoint.name[PREFIX.len()..PREFIX.len() + 4].copy_from_slice(&(unsafe { getpid() } as u32).to_ne_bytes());
    endpoint.name[PREFIX.len() + 4..PREFIX.len() + 12].copy_from_slice(&st.serial.to_ne_bytes());
    let sock = unsafe { socket(AF_UNIX, SOCK_DGRAM | SOCK_CLOEXEC, 0) };
    if sock < 0 {
        return Sys::fail(d::err(errno()));
    }
    let (addr, len) = endpoint.address();
    let flags = unsafe { fcntl(fd, F_GETFD) };
    let status = unsafe { fcntl(fd, F_GETFL) };
    // Set the status before publishing the new socket. If setup fails the
    // original placeholder and its kqueue registrations must remain intact.
    let rc = unsafe {
        let r = if flags < 0 || status < 0 { -1 } else { bind(sock, ptr::from_ref(&addr).cast(), len) };
        if r == 0 && fcntl(sock, F_SETFL, status) >= 0 {
            crate::sys::dup3(sock, fd, if flags & FD_CLOEXEC != 0 { O_CLOEXEC } else { 0 })
        } else {
            -1
        }
    };
    let e = if rc < 0 { errno() } else { 0 };
    unsafe { close(sock) };
    if rc < 0 {
        return Sys::fail(d::err(e));
    }
    st.sessions[index] = Session { endpoint, used: 1, multiple: 0 };
    set_inert_ctl(fd, true);
    drop(_hold);
    kevent::control_socket_ready(fd);
    Sys::ok(0)
}

fn valid_agent(bytes: &[u8]) -> bool {
    if bytes.len() < AGENT_HEADER {
        return false;
    }
    let n = u32::from_ne_bytes(bytes[212..216].try_into().unwrap()) as usize;
    n <= MAX_DATA && bytes.len() == AGENT_HEADER + n
}

// XNU's struct netagent has no alignment padding between its fields.
fn set_registered(bytes: &mut [u8]) {
    let flags = u32::from_ne_bytes(bytes[208..212].try_into().unwrap()) | REGISTERED;
    bytes[208..212].copy_from_slice(&flags.to_ne_bytes());
}

fn update(st: &mut State, endpoint: Endpoint, op: u32, payload: &[u8]) -> Result<(), c_int> {
    let session = st.sessions.iter().find(|s| s.used != 0 && s.endpoint == endpoint).ok_or(d::err(ENOTCONN))?;
    let multiple = session.multiple != 0;
    match op {
        1 | 3 => {
            if !valid_agent(payload) || payload[..16].iter().all(|&b| b == 0) {
                return Err(d::EINVAL_);
            }
            let uuid = &payload[..16];
            let mut existing = st.agents.iter().position(|a| a.used != 0 && &a.bytes[..16] == uuid);
            if op == 1 {
                // A restarted agent may register before any lookup or session
                // pressure. The abstract address survives dup and fd transfer.
                if let Some(i) = existing {
                    let owner = st.agents[i].endpoint;
                    if owner != endpoint && !owner.alive() {
                        clear_endpoint(st, owner);
                        existing = None;
                    }
                }
                if existing.is_some() || (!multiple && st.agents.iter().any(|a| a.used != 0 && a.endpoint == endpoint))
                {
                    return Err(d::EEXIST_);
                }
            } else {
                let i = existing.ok_or(d::ENOENT_)?;
                if st.agents[i].endpoint != endpoint || st.agents[i].bytes[16..80] != payload[16..80] {
                    return Err(d::EINVAL_);
                }
            }
            let i = existing.or_else(|| st.agents.iter().position(|a| a.used == 0)).ok_or(d::ENOSPC_)?;
            let a = &mut st.agents[i];
            a.endpoint = endpoint;
            a.bytes[..payload.len()].copy_from_slice(payload);
            set_registered(&mut a.bytes[..payload.len()]);
            a.length = payload.len() as u32;
            a.generation = st.generation.load(Ordering::Relaxed).wrapping_add(1) as u32;
            if op == 1 {
                a.use_count = 0;
                a.token_low_water = 0;
            }
            a.used = 1;
        }
        2 => {
            if multiple && payload.len() < 16 {
                return Err(d::EINVAL_);
            }
            for a in &mut st.agents {
                if a.used != 0 && a.endpoint == endpoint && (!multiple || a.bytes[..16] == payload[..16]) {
                    let uuid: [u8; 16] = a.bytes[..16].try_into().unwrap();
                    clear_references(&mut st.associations, &mut st.assertions, uuid);
                    a.used = 0;
                }
            }
        }
        _ => return Err(d::ENOTSUP_),
    }
    changed(st);
    Ok(())
}

fn response(kind: u8, id: u32, error: u32) -> [u8; 16] {
    let mut b = [0; 16];
    b[0] = kind;
    b[1] = 1;
    b[4..8].copy_from_slice(&id.to_ne_bytes());
    b[8..12].copy_from_slice(&error.to_ne_bytes());
    b
}

fn message(endpoint: Endpoint, fd: c_int, bytes: &[u8]) -> Sys {
    if bytes.len() < 16 {
        return Sys::fail(d::EINVAL_);
    }
    let kind = bytes[0];
    let id = u32::from_ne_bytes(bytes[4..8].try_into().unwrap());
    let size = u32::from_ne_bytes(bytes[12..16].try_into().unwrap()) as usize;
    if size != bytes.len() - 16 {
        return Sys::fail(d::EINVAL_);
    }
    let p = state();
    if p.is_null() {
        return Sys::fail(d::ENOTSUP_);
    }
    let _hold = unsafe { shm::Hold::new(&(*p).lock) };
    let st = unsafe { &mut *p };
    let multiple = st.sessions.iter().any(|s| s.used != 0 && s.endpoint == endpoint && s.multiple != 0);
    let result = if multiple && matches!(kind, 1 | 2) {
        Err(d::EINVAL_)
    } else {
        update(st, endpoint, kind as u32, &bytes[16..])
    };
    let error = match result {
        Ok(()) => 0,
        Err(e) if e == d::EEXIST_ => 5,
        Err(e) if e == d::ENOENT_ => 4,
        Err(e) if e == d::EINVAL_ => 3,
        Err(_) => 1,
    };
    match endpoint.send(fd, &response(kind, id, error)) {
        Ok(()) => Sys::ok(bytes.len() as u64),
        Err(e) => Sys::fail(e),
    }
}

/// Intercept only identified control descriptors. Ordinary socket and file
/// writes continue through the existing fast path.
pub(crate) fn send_vectors(fd: c_int, vectors: &[iovec]) -> Option<Sys> {
    let endpoint = Endpoint::from_fd(fd)?;
    let mut bytes = Vec::new();
    for v in vectors {
        if v.iov_len > AGENT_HEADER + MAX_DATA + 16 - bytes.len() {
            return Some(Sys::fail(d::err(EMSGSIZE)));
        }
        let offset = bytes.len();
        bytes.resize(offset + v.iov_len, 0);
        if v.iov_len != 0 && !copy_in(bytes[offset..].as_mut_ptr().cast(), v.iov_base as u64, v.iov_len) {
            return Some(Sys::fail(d::EFAULT_));
        }
    }
    Some(message(endpoint, fd, &bytes))
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Agent {
    pub flags: u32,
    pub generation: u32,
    pub domain: [u8; 32],
    pub agent_type: [u8; 32],
}

pub(crate) fn lookup(uuid: [u8; 16]) -> Option<Agent> {
    let p = state();
    if p.is_null() {
        return None;
    }
    let _hold = unsafe { shm::Hold::new(&(*p).lock) };
    let st = unsafe { &mut *p };
    let r = st.agents.iter().find(|r| r.used != 0 && r.bytes[..16] == uuid)?;
    if !r.endpoint.alive() {
        let endpoint = r.endpoint;
        clear_endpoint(st, endpoint);
        return None;
    }
    Some(Agent {
        flags: u32::from_ne_bytes(r.bytes[208..212].try_into().unwrap()),
        generation: r.generation,
        domain: r.bytes[16..48].try_into().unwrap(),
        agent_type: r.bytes[48..80].try_into().unwrap(),
    })
}

pub(crate) fn copy_agent(uuid: [u8; 16], dst: u64, size: usize) -> Result<(), c_int> {
    let p = state();
    if p.is_null() {
        return Err(d::ENOENT_);
    }
    let _hold = unsafe { shm::Hold::new(&(*p).lock) };
    let st = unsafe { &*p };
    let reg = st.agents.iter().find(|r| r.used != 0 && r.bytes[..16] == uuid).ok_or(d::ENOENT_)?;
    let len = reg.length as usize;
    if size < len {
        return Err(d::EINVAL_);
    }
    if !copy_out(dst, reg.bytes.as_ptr().cast(), len) {
        return Err(d::EFAULT_);
    }
    Ok(())
}

pub(crate) fn trigger(uuid: [u8; 16], client: [u8; 16], _pid: i32, kind: u8) -> Result<(), c_int> {
    if !matches!(kind, 10 | 12 | 13 | 14 | 15 | 16 | 17) {
        return Err(d::EINVAL_);
    }
    let p = state();
    if p.is_null() {
        return Err(d::ENOTSUP_);
    }
    let _hold = unsafe { shm::Hold::new(&(*p).lock) };
    let st = unsafe { &mut *p };
    send_client(st, uuid, client, kind)
}

fn send_client(st: &mut State, uuid: [u8; 16], client: [u8; 16], kind: u8) -> Result<(), c_int> {
    let r = st.agents.iter().find(|r| r.used != 0 && r.bytes[..16] == uuid).ok_or(d::ENOENT_)?;
    let endpoint = r.endpoint;
    let flags = u32::from_ne_bytes(r.bytes[208..212].try_into().unwrap());
    if kind == 13 && flags & USER_ACTIVATED == 0 {
        return Err(d::ENOTSUP_);
    }
    if matches!(kind, 10 | 12 | 16 | 17) && flags & (0x80 | 0x400 | 0x4000 | 0x2000 | 0x8000) == 0 {
        return Err(d::EINVAL_);
    }
    if kind == 10 && flags & ACTIVE == 0 {
        return Err(d::ENXIO_);
    }
    let multiple = st.sessions.iter().any(|s| s.used != 0 && s.endpoint == endpoint && s.multiple != 0);
    let h = if multiple { 32 } else { 16 };
    let mut msg = vec![0; h + 16];
    msg[0] = kind;
    if multiple {
        msg[12..28].copy_from_slice(&uuid);
    }
    msg[h - 4..h].copy_from_slice(&16u32.to_ne_bytes());
    msg[h..].copy_from_slice(&client);
    let fd = unsafe { socket(AF_UNIX, SOCK_DGRAM | SOCK_CLOEXEC, 0) };
    if fd < 0 {
        return Err(d::err(errno()));
    }
    let result = endpoint.send(fd, &msg);
    unsafe { close(fd) };
    if result.is_err() && !endpoint.alive() {
        clear_endpoint(st, endpoint);
    }
    result
}

/// NECP's AGENT action keeps one assertion per successful assert. Unassert
/// consumes one assertion; client removal releases every remaining assertion.
pub(crate) fn client_action(uuid: [u8; 16], client: [u8; 16], kind: u8) -> Result<(), c_int> {
    let p = state();
    if p.is_null() || !matches!(kind, 13..=15) || client == [0; 16] {
        return Err(d::EINVAL_);
    }
    let _hold = unsafe { shm::Hold::new(&(*p).lock) };
    let st = unsafe { &mut *p };
    let slot = if kind == 14 {
        Some(st.assertions.iter().position(|a| a.client == [0; 16]).ok_or(d::ENOMEM_)?)
    } else if kind == 15 {
        let i = st.assertions.iter().position(|a| a.client == client && a.agent == uuid).ok_or(d::ENOENT_)?;
        st.assertions[i].client = [0; 16];
        None
    } else {
        None
    };
    send_client(st, uuid, client, kind)?;
    if let Some(i) = slot {
        st.assertions[i] = Assertion { client, agent: uuid };
    }
    Ok(())
}

pub(crate) fn release_client(client: [u8; 16]) {
    let p = state();
    if p.is_null() || client == [0; 16] {
        return;
    }
    let _hold = unsafe { shm::Hold::new(&(*p).lock) };
    let st = unsafe { &mut *p };
    for i in 0..st.assertions.len() {
        if st.assertions[i].client == client {
            let agent = st.assertions[i].agent;
            st.assertions[i].client = [0; 16];
            let _ = send_client(st, agent, client, 15);
        }
    }
}

pub(crate) fn user_trigger(addr: u64, len: u64) -> Sys {
    if len != 16 {
        return Sys::fail(d::EINVAL_);
    }
    let mut uuid = [0; 16];
    if !copy_in(uuid.as_mut_ptr().cast(), addr, uuid.len()) {
        return Sys::fail(d::EFAULT_);
    }
    if uuid == [0; 16] {
        return Sys::fail(d::EINVAL_);
    }
    let p = state();
    if p.is_null() {
        return Sys::fail(d::ENOTSUP_);
    }
    let _hold = unsafe { shm::Hold::new(&(*p).lock) };
    let st = unsafe { &mut *p };
    let Some(r) = st.agents.iter().find(|r| r.used != 0 && r.bytes[..16] == uuid) else {
        return Sys::fail(d::ENOENT_);
    };
    let flags = u32::from_ne_bytes(r.bytes[208..212].try_into().unwrap());
    if flags & USER_ACTIVATED == 0 {
        return Sys::fail(d::ENOTSUP_);
    }
    if flags & ACTIVE != 0 {
        return Sys::ok(0);
    }
    let endpoint = r.endpoint;
    let multiple = st.sessions.iter().any(|s| s.used != 0 && s.endpoint == endpoint && s.multiple != 0);
    let h = if multiple { 32 } else { 16 };
    // netagent_trigger_message contains flags, pid, and executable UUID.
    let mut msg = vec![0; h + 24];
    msg[0] = 5;
    if multiple {
        msg[12..28].copy_from_slice(&uuid);
    }
    msg[h - 4..h].copy_from_slice(&24u32.to_ne_bytes());
    msg[h..h + 4].copy_from_slice(&1u32.to_ne_bytes());
    msg[h + 4..h + 8].copy_from_slice(&crate::proc::self_pid().to_ne_bytes());
    let fd = unsafe { socket(AF_UNIX, SOCK_DGRAM | SOCK_CLOEXEC, 0) };
    if fd < 0 {
        return Sys::fail(d::err(errno()));
    }
    let result = endpoint.send(fd, &msg);
    unsafe { close(fd) };
    match result {
        Ok(()) => Sys::ok(0),
        Err(e) => Sys::fail(e),
    }
}

fn option_layout(opt: u32, multiple: bool) -> Option<(usize, usize)> {
    let width = match opt {
        16 => 8,
        23 | 24 => 4,
        _ => return None,
    };
    Some((if multiple { 16 } else { 0 }, width))
}

/// Handle the kernel control socket options. Registration by setsockopt is
/// synchronous, unlike the request/response messages sent over the socket.
pub(crate) fn sockopt(fd: c_int, a: &[u64], get: bool) -> Option<Sys> {
    if a[1] as c_int != 2 {
        return None;
    }
    let endpoint = Endpoint::from_fd(fd)?;
    let p = state();
    if p.is_null() {
        return Some(Sys::fail(d::ENOTSUP_));
    }
    let _hold = unsafe { shm::Hold::new(&(*p).lock) };
    let st = unsafe { &mut *p };
    let Some(index) = st.sessions.iter().position(|s| s.used != 0 && s.endpoint == endpoint) else {
        return Some(Sys::fail(d::err(ENOTCONN)));
    };
    let multiple = st.sessions[index].multiple != 0;
    let opt = a[2] as u32;
    let result: Result<(), c_int> = (|| {
        if get {
            if !matches!(opt, 16 | 23 | 24) || a[3] == 0 || a[4] == 0 {
                return Err(d::ENOPROTOOPT_);
            }
            let mut size = [0; 4];
            if !copy_in(size.as_mut_ptr().cast(), a[4], 4) {
                return Err(d::EFAULT_);
            }
            let (offset, width) = option_layout(opt, multiple).ok_or(d::ENOPROTOOPT_)?;
            let expected = offset + width;
            if u32::from_ne_bytes(size) as usize != expected {
                return Err(d::EINVAL_);
            }
            let mut uuid = [0; 16];
            if multiple && !copy_in(uuid.as_mut_ptr().cast(), a[3], 16) {
                return Err(d::EFAULT_);
            }
            let reg = st
                .agents
                .iter()
                .find(|r| r.used != 0 && r.endpoint == endpoint && (!multiple || r.bytes[..16] == uuid))
                .ok_or(d::ENOENT_)?;
            let out = match opt {
                16 => reg.use_count.to_ne_bytes().to_vec(),
                23 => 0u32.to_ne_bytes().to_vec(),
                _ => reg.token_low_water.to_ne_bytes().to_vec(),
            };
            if !copy_out(a[3] + offset as u64, out.as_ptr().cast(), out.len()) {
                return Err(d::EFAULT_);
            }
        } else if opt == 28 {
            if st.agents.iter().any(|r| r.used != 0 && r.endpoint == endpoint) {
                return Err(d::EEXIST_);
            }
            st.sessions[index].multiple = 1;
        } else if matches!(opt, 1..=3) {
            let len = a[4] as usize;
            if len > AGENT_HEADER + MAX_DATA {
                return Err(d::EINVAL_);
            }
            let mut bytes = vec![0; len];
            if len != 0 && !copy_in(bytes.as_mut_ptr().cast(), a[3], len) {
                return Err(d::EFAULT_);
            }
            update(st, endpoint, opt, &bytes)?;
        } else if opt == 29 {
            if !multiple {
                return Err(d::EINVAL_);
            }
            for r in &mut st.agents {
                if r.used != 0 && r.endpoint == endpoint {
                    let uuid: [u8; 16] = r.bytes[..16].try_into().unwrap();
                    clear_references(&mut st.associations, &mut st.assertions, uuid);
                    r.used = 0;
                }
            }
            changed(st);
        } else if opt == 24 {
            let (offset, _) = option_layout(opt, multiple).unwrap();
            if a[4] != (offset + 4) as u64 || a[3] == 0 {
                return Err(d::EINVAL_);
            }
            let mut bytes = [0; 20];
            if !copy_in(bytes.as_mut_ptr().cast(), a[3], offset + 4) {
                return Err(d::EFAULT_);
            }
            let reg = st
                .agents
                .iter_mut()
                .find(|r| r.used != 0 && r.endpoint == endpoint && (!multiple || r.bytes[..16] == bytes[..16]))
                .ok_or(d::ENOENT_)?;
            reg.token_low_water = u32::from_ne_bytes(bytes[offset..offset + 4].try_into().unwrap());
        } else if opt == 16 {
            let len = if multiple { 24 } else { 8 };
            if a[4] != len as u64 {
                return Err(d::EINVAL_);
            }
            let mut bytes = [0; 24];
            if !copy_in(bytes.as_mut_ptr().cast(), a[3], len) {
                return Err(d::EFAULT_);
            }
            let reg = st
                .agents
                .iter_mut()
                .find(|r| r.used != 0 && r.endpoint == endpoint && (!multiple || r.bytes[..16] == bytes[..16]))
                .ok_or(d::ENOENT_)?;
            reg.use_count = u64::from_ne_bytes(bytes[len - 8..len].try_into().unwrap());
        } else {
            return Err(d::ENOPROTOOPT_);
        }
        Ok(())
    })();
    Some(match result {
        Ok(()) => Sys::ok(0),
        Err(e) => Sys::fail(e),
    })
}

pub(crate) fn interface_agents(name: &[u8]) -> Vec<[u8; 16]> {
    let p = state();
    if p.is_null() || name.len() > 16 {
        return Vec::new();
    }
    let mut key = [0; 16];
    key[..name.len()].copy_from_slice(name);
    let _hold = unsafe { shm::Hold::new(&(*p).lock) };
    unsafe { &*p }.associations.iter().filter(|a| a.name == key && a.uuid != [0; 16]).map(|a| a.uuid).collect()
}

pub(crate) fn interface_for_agent(uuid: [u8; 16]) -> Option<u32> {
    if uuid == [0; 16] {
        return None;
    }
    let p = state();
    if p.is_null() {
        return None;
    }
    let name = {
        let _hold = unsafe { shm::Hold::new(&(*p).lock) };
        unsafe { &*p }.associations.iter().find(|a| a.uuid == uuid).map(|a| a.name)?
    };
    let len = name.iter().position(|&b| b == 0).unwrap_or(name.len());
    bsd_if::interface_index(&name[..len])
}

/// Network agent interface ioctls and metadata queries.
pub(crate) fn ioctl(fd: c_int, cmd: u32, arg: u64) -> Option<Sys> {
    const ADD: u32 = 0xc020_69a5;
    const DELETE: u32 = 0xc020_69a6;
    const IDS: u32 = 0xc020_69a7;
    const DATA: u32 = 0xc0e0_69a8;
    if !matches!(cmd, ADD | DELETE | IDS | DATA) {
        return None;
    }
    if get_socket_int(fd, SO_DOMAIN).is_none() {
        return Some(Sys::fail(if unsafe { fcntl(fd, F_GETFD) } < 0 { d::EBADF_ } else { d::ENOTSOCK_ }));
    }
    let p = state();
    if p.is_null() {
        return Some(Sys::fail(d::ENOTSUP_));
    }
    let result: Result<(), c_int> = (|| {
        if cmd == DATA {
            let mut req = [0u8; 224];
            if !copy_in(req.as_mut_ptr().cast(), arg, req.len()) {
                return Err(d::EFAULT_);
            }
            let _hold = unsafe { shm::Hold::new(&(*p).lock) };
            let st = unsafe { &*p };
            let r = st.agents.iter().find(|r| r.used != 0 && r.bytes[..16] == req[..16]).ok_or(d::ENOENT_)?;
            let size = u32::from_ne_bytes(req[212..216].try_into().unwrap()) as usize;
            let data_size = r.length as usize - AGENT_HEADER;
            if size == 0 {
                req[212..216].copy_from_slice(&(data_size as u32).to_ne_bytes());
            } else {
                let dst = u64::from_ne_bytes(req[216..224].try_into().unwrap());
                if size != data_size || dst == 0 {
                    return Err(d::EINVAL_);
                }
                if size != 0 && !copy_out(dst, r.bytes[AGENT_HEADER..].as_ptr().cast(), size) {
                    return Err(d::EFAULT_);
                }
            }
            req[..212].copy_from_slice(&r.bytes[..212]);
            if !copy_out(arg, req.as_ptr().cast(), req.len()) {
                return Err(d::EFAULT_);
            }
            return Ok(());
        }
        let mut req = [0; 32];
        if !copy_in(req.as_mut_ptr().cast(), arg, req.len()) {
            return Err(d::EFAULT_);
        }
        let n = req[..16].iter().position(|&b| b == 0).unwrap_or(16);
        let name = &req[..n];
        if !bsd_if::interface_exists(name) {
            return Err(d::ENXIO_);
        }
        let key: [u8; 16] = req[..16].try_into().unwrap();
        let _hold = unsafe { shm::Hold::new(&(*p).lock) };
        let st = unsafe { &mut *p };
        if cmd == IDS {
            let capacity = u32::from_ne_bytes(req[16..20].try_into().unwrap()) as usize;
            let dst = u64::from_ne_bytes(req[24..32].try_into().unwrap());
            let ids: Vec<_> =
                st.associations.iter().filter(|a| a.name == key && a.uuid != [0; 16]).map(|a| a.uuid).collect();
            if dst != 0 && capacity < ids.len() {
                return Err(d::EINVAL_);
            }
            if dst != 0 {
                for (i, uuid) in ids.iter().enumerate() {
                    if !copy_out(dst + (i * 16) as u64, uuid.as_ptr().cast(), 16) {
                        return Err(d::EFAULT_);
                    }
                }
            }
            req[16..20].copy_from_slice(&(ids.len() as u32).to_ne_bytes());
            if !copy_out(arg, req.as_ptr().cast(), req.len()) {
                return Err(d::EFAULT_);
            }
        } else {
            if crate::proc::cred_copy().euid != 0 {
                return Err(d::EPERM_);
            }
            let uuid: [u8; 16] = req[16..32].try_into().unwrap();
            if uuid == [0; 16] {
                return Err(d::EINVAL_);
            }
            let existing = st.associations.iter().position(|a| a.name == key && a.uuid == uuid);
            if cmd == DELETE {
                if let Some(i) = existing {
                    st.associations[i].uuid = [0; 16];
                    changed(st);
                }
            } else if existing.is_none() {
                if st.associations.iter().filter(|a| a.name == key && a.uuid != [0; 16]).count() >= 64 {
                    return Err(d::ENOSPC_);
                }
                let i = st.associations.iter().position(|a| a.uuid == [0; 16]).ok_or(d::ENOSPC_)?;
                st.associations[i] = Association { name: key, uuid };
                changed(st);
            }
        }
        Ok(())
    })();
    Some(match result {
        Ok(()) => Sys::ok(0),
        Err(e) => Sys::fail(e),
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn token_options_use_u32_and_session_uuid_prefix() {
        assert_eq!(super::option_layout(16, false), Some((0, 8)));
        assert_eq!(super::option_layout(16, true), Some((16, 8)));
        for opt in [23, 24] {
            assert_eq!(super::option_layout(opt, false), Some((0, 4)));
            assert_eq!(super::option_layout(opt, true), Some((16, 4)));
        }
        assert_eq!(super::option_layout(25, true), None);
    }
    use super::*;

    fn agent(uuid: u8, data: &[u8]) -> Vec<u8> {
        let mut bytes = vec![0; AGENT_HEADER];
        bytes[..16].fill(uuid);
        bytes[16..23].copy_from_slice(b"Network");
        bytes[48..54].copy_from_slice(b"Packet");
        bytes[208..212].copy_from_slice(&ACTIVE.to_ne_bytes());
        bytes[212..216].copy_from_slice(&(data.len() as u32).to_ne_bytes());
        bytes.extend_from_slice(data);
        bytes
    }

    #[test]
    fn validates_agent_messages_and_response_layout() {
        let mut bytes = agent(1, b"payload");
        assert!(valid_agent(&bytes));
        bytes.pop();
        assert!(!valid_agent(&bytes));
        let reply = response(1, 0x1234, 5);
        assert_eq!(&reply[..2], &[1, 1]);
        assert_eq!(&reply[4..8], &0x1234u32.to_ne_bytes());
        assert_eq!(&reply[8..12], &5u32.to_ne_bytes());
        assert_eq!(&reply[12..16], &[0; 4]);
    }

    #[test]
    fn registration_is_owned_by_its_control_session() {
        // A concurrent test can fork between bind and the last close and
        // temporarily keep the abstract address alive in its child.
        if !crate::kevent::tests::isolated_kevent_test() {
            return;
        }
        // State is too large for a test thread's stack. Its zero representation
        // is the same empty state used by the shared arena at boot.
        let layout = std::alloc::Layout::new::<State>();
        let ptr = unsafe { std::alloc::alloc_zeroed(layout) }.cast::<State>();
        assert!(!ptr.is_null());
        let state = unsafe { &mut *ptr };
        use std::os::fd::AsRawFd;
        let socket = std::os::unix::net::UnixDatagram::unbound().unwrap();
        let mut a = Endpoint { name: [0; 32], len: 32 };
        a.name[..PREFIX.len()].copy_from_slice(PREFIX);
        a.name[12..16].copy_from_slice(&std::process::id().to_ne_bytes());
        let (addr, len) = a.address();
        // SAFETY: addr lives through bind and len is bounded by the endpoint.
        assert_eq!(unsafe { bind(socket.as_raw_fd(), ptr::from_ref(&addr).cast(), len) }, 0);
        let alias = socket.try_clone().unwrap();
        drop(socket);
        let b = Endpoint { name: [2; 32], len: 20 };
        state.sessions[0] = Session { endpoint: a, used: 1, multiple: 0 };
        state.sessions[1] = Session { endpoint: b, used: 1, multiple: 1 };
        assert_eq!(update(state, a, 1, &agent(1, b"one")), Ok(()));
        assert_eq!(update(state, b, 1, &agent(1, b"two")), Err(d::EEXIST_));
        assert_eq!(update(state, b, 3, &agent(1, b"two")), Err(d::EINVAL_));
        assert_eq!(update(state, a, 3, &agent(1, b"two")), Ok(()));
        assert_eq!(state.agents[0].bytes[208] & REGISTERED as u8, 1);
        state.associations[0].uuid = [1; 16];
        state.assertions[0] = Assertion { client: [3; 16], agent: [1; 16] };
        drop(alias);
        assert_eq!(update(state, b, 1, &agent(1, b"replacement")), Ok(()));
        assert_eq!(state.sessions[0].used, 0);
        assert_eq!(state.associations[0].uuid, [0; 16]);
        assert_eq!(state.assertions[0].client, [0; 16]);
        state.assertions[0] = Assertion { client: [4; 16], agent: [1; 16] };
        assert_eq!(update(state, b, 2, &[1; 16]), Ok(()));
        assert_eq!(state.assertions[0].client, [0; 16]);
        assert_eq!(state.agents[0].used, 0);
        unsafe { std::alloc::dealloc(ptr.cast(), layout) };
    }
}
