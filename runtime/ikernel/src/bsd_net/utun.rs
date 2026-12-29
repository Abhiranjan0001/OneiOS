// SPDX-License-Identifier: GPL-3.0-or-later

//! Darwin utun control sockets backed by nonpersistent Linux TUN devices.
//! Only sockets explicitly bound by the guest policy engine use our routing
//! tables. Android's main table and default routes are never changed.

use super::*;
use core::sync::atomic::{AtomicBool, AtomicPtr, AtomicUsize};
use std::net::IpAddr;

pub const CONTROL_ID: u32 = 0x4f49_0002;
pub const IFINDEX_BASE: u32 = 20;
const SLOTS: usize = 16;
const TABLE_BASE: u32 = 43000;
const RULE_PRIORITY: u32 = 9990;
const PROTOCOL: u8 = 99;
const IFF_TUN: i16 = 1;
const IFF_NO_PI: i16 = 0x1000;
const IFF_TUN_EXCL: i16 = 0x8000u16 as i16;

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(crate) struct Interface {
    pub index: u32,
    pub unit: u32,
    pub name: [u8; 16],
    pub linux_name: [u8; 16],
    pub addr: u32,
    pub mask: u32,
    pub peer: u32,
    pub mtu: u32,
    pub flags: u32,
    pub(crate) is_vpn: bool,
    pub addr6: [u8; 16],
    pub prefix6: u8,
    external_flags: u32,
    max_pending: u32,
    ext_stats: bool,
    delegate: [u8; 16],
    pub stats_in: [u64; 3],
    pub stats_out: [u64; 3],
    cookie: u64,
    routes: u8,
    owner_pid: i32,
}

impl Interface {
    pub(super) fn delegate_index(&self) -> u32 {
        let name = before_nul(&self.delegate);
        if name.is_empty() {
            0
        } else {
            bsd_if::interface_index(name).unwrap_or(0)
        }
    }

    fn necp_details(&self, defaults: (bool, bool)) -> super::NecpInterface {
        let mut flags = if self.flags & 0x8000 != 0 { super::NECP_INTERFACE_FLAG_SUPPORTS_MULTICAST } else { 0 };
        // XNU checks the default scoped route separately for each family.
        if self.flags & 1 != 0 {
            if self.addr != 0 && defaults.0 {
                flags |= 0x1000;
            }
            if self.addr6 != [0; 16] && defaults.1 {
                flags |= 0x2000;
            }
        }
        // if_functional_type(ifp, true) excludes the delegated uplink.
        super::necp_interface(before_nul(&self.name), self.index, 1, 0, self.delegate_index(), flags, self.mtu)
    }
}

#[repr(C)]
struct State {
    lock: shm::Lock,
    slots: [Interface; SLOTS],
    pending: [Pending; 128],
    route_count: core::sync::atomic::AtomicUsize,
    explicit_scope: AtomicBool,
    guest_routes: [GuestRoute; 256],
    route_generation: u64,
}

#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq)]
struct GuestRoute {
    index: u32,
    family: u8,
    prefix: u8,
    address: [u8; 16],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Pending {
    cookie: u64,
    flags: u32,
    max_pending: u32,
    bound_unit: u32,
}

static STATE: AtomicPtr<State> = AtomicPtr::new(ptr::null_mut());
static ROUTE_LOGGED: AtomicBool = AtomicBool::new(false);
static ROUTE_ERRORS: AtomicUsize = AtomicUsize::new(0);

// CLOEXEC does not run when iKernel replaces a guest image. A fork copies
// file descriptors but leaves the proxy thread in the parent.
static PUMP_LOCK: lock::Lock = lock::Lock::new();
static PUMP_FDS: Global<Vec<(c_int, c_int)>> = Global::new(Vec::new());

pub(crate) fn before_fork() {
    PUMP_LOCK.lock();
}

fn close_pump_copies(copies: &mut Vec<(c_int, c_int)>) {
    for (tun, peer) in copies.drain(..) {
        // SAFETY: these are the child-private helper descriptors, never
        // the guest-facing control socket or one of its aliases.
        unsafe {
            close(peer);
            close(tun);
        }
    }
}

pub(crate) fn after_fork(child: bool) {
    if child {
        // SAFETY: the fork guard covers creation, registration and close.
        close_pump_copies(unsafe { &mut *PUMP_FDS.get() });
    }
    PUMP_LOCK.unlock();
}

pub(crate) fn init() {
    // Called after shm::init and before the first guest fork.
    STATE.store(shm::make::<State>(1), Ordering::Release);
}

fn with_state<T>(f: impl FnOnce(&mut State) -> T) -> Option<T> {
    let p = STATE.load(Ordering::Acquire);
    if p.is_null() {
        return None;
    }
    // SAFETY: the state is in the shared arena and the lock covers all access.
    unsafe {
        let _hold = shm::Hold::new(&(*p).lock);
        Some(f(&mut *p))
    }
}

pub(crate) fn control_id(name: &[u8]) -> Option<u32> {
    (name == b"com.apple.net.utun_control").then_some(CONTROL_ID)
}

pub(crate) fn note_control(fd: c_int) {
    let Some(cookie) = socket_cookie(fd) else { return };
    with_state(|s| {
        if s.pending.iter().any(|p| p.cookie == cookie) {
            return;
        }
        if let Some(p) = s.pending.iter_mut().find(|p| p.cookie == 0) {
            *p = Pending { cookie, flags: 0, max_pending: 1, bound_unit: 0 };
        }
    });
}

pub(crate) fn closed(fd: c_int) {
    if !super::is_control_fd(fd) {
        return;
    }
    if let Some(cookie) = socket_cookie(fd) {
        with_state(|s| {
            if let Some(p) = s.pending.iter_mut().find(|p| p.cookie == cookie) {
                p.cookie = 0;
            }
        });
    }
}

pub(crate) fn interfaces() -> Vec<Interface> {
    with_state(|s| s.slots.iter().copied().filter(|i| i.index != 0).collect()).unwrap_or_default()
}

pub(crate) fn interface(index: u32) -> Option<Interface> {
    let slot = index.checked_sub(IFINDEX_BASE)? as usize;
    with_state(|s| s.slots.get(slot).copied().filter(|i| i.index == index)).flatten()
}

pub(crate) fn interface_named(name: &[u8]) -> Option<Interface> {
    interfaces().into_iter().find(|i| &i.name[..name_len(&i.name)] == name)
}

pub(super) fn necp_interface(index: u32) -> Option<super::NecpInterface> {
    let slot = index.checked_sub(IFINDEX_BASE)? as usize;
    let (info, defaults) = with_state(|s| {
        let info = s.slots.get(slot).copied().filter(|i| i.index == index)?;
        let default = |family| s.guest_routes.iter().any(|r| r.index == index && r.family == family && r.prefix == 0);
        Some((info, (default(4), default(6))))
    })??;
    // Resolving a delegate can re-enter the interface registry.
    Some(info.necp_details(defaults))
}

pub(crate) fn necp_routes() -> ((u16, u16), u64, [u32; SLOTS]) {
    with_state(|s| necp_route_snapshot(&s.slots, s.route_generation)).unwrap_or_default()
}

fn necp_route_snapshot(slots: &[Interface; SLOTS], generation: u64) -> ((u16, u16), u64, [u32; SLOTS]) {
    let mut v4 = 0;
    let mut v6 = 0;
    let mut ipv4 = [0; SLOTS];
    for (slot, interface) in slots.iter().enumerate() {
        if interface.index != 0 && interface.flags & 1 != 0 {
            v4 |= u16::from(interface.addr != 0) << slot;
            v6 |= u16::from(interface.addr6 != [0; 16]) << slot;
            ipv4[slot] = interface.addr;
        }
    }
    ((v4, v6), generation, ipv4)
}

pub(crate) fn active_index() -> Option<u32> {
    with_state(|s| s.slots.iter().find(|i| i.index != 0 && (i.addr != 0 || i.addr6 != [0; 16])).map(|i| i.index))
        .flatten()
}

fn attr(msg: &mut Vec<u8>, ty: u16, data: &[u8]) {
    msg.extend_from_slice(&((data.len() + 4) as u16).to_ne_bytes());
    msg.extend_from_slice(&ty.to_ne_bytes());
    msg.extend_from_slice(data);
    while msg.len() % 4 != 0 {
        msg.push(0);
    }
}

// Request an ACK from rtnetlink. A short timeout prevents a stalled host
// network stack from holding the guest's shared interface lock indefinitely.
fn netlink(ty: u16, flags: u16, body: &[u8]) -> Result<(), c_int> {
    let mut msg = Vec::with_capacity(16 + body.len());
    msg.extend_from_slice(&((16 + body.len()) as u32).to_ne_bytes());
    msg.extend_from_slice(&ty.to_ne_bytes());
    msg.extend_from_slice(&(flags | 1 | 4).to_ne_bytes()); // REQUEST | ACK
    msg.extend_from_slice(&1u32.to_ne_bytes()); // sequence
    msg.extend_from_slice(&0u32.to_ne_bytes());
    msg.extend_from_slice(body);
    unsafe {
        let fd = socket(libc::AF_NETLINK, libc::SOCK_RAW | libc::SOCK_CLOEXEC, libc::NETLINK_ROUTE);
        if fd < 0 {
            return Err(d::err(errno()));
        }
        let timeout = libc::timeval { tv_sec: 1, tv_usec: 0 };
        let mut kernel: libc::sockaddr_nl = zeroed();
        kernel.nl_family = libc::AF_NETLINK as u16;
        let mut reply = [0u8; 4096];
        let sent = libc::setsockopt(
            fd,
            SOL_SOCKET,
            libc::SO_RCVTIMEO,
            ptr::from_ref(&timeout).cast(),
            size_of::<libc::timeval>() as _,
        ) == 0
            && libc::sendto(
                fd,
                msg.as_ptr().cast(),
                msg.len(),
                0,
                ptr::from_ref(&kernel).cast(),
                size_of::<libc::sockaddr_nl>() as _,
            ) == msg.len() as isize;
        let n = if sent { libc::recv(fd, reply.as_mut_ptr().cast(), reply.len(), 0) } else { -1 };
        let error = errno();
        close(fd);
        if n < 20 {
            return Err(d::err(if n < 0 { error } else { libc::EIO }));
        }
        if u16::from_ne_bytes(reply[4..6].try_into().unwrap()) != 2
            || u32::from_ne_bytes(reply[8..12].try_into().unwrap()) != 1
        {
            return Err(d::err(libc::EPROTO));
        }
        let err = i32::from_ne_bytes(reply[16..20].try_into().unwrap());
        if err == 0 {
            Ok(())
        } else {
            Err(d::err(-err))
        }
    }
}

fn route_message(i: &Interface, family: u8) -> Result<Vec<u8>, c_int> {
    let linux_idx = unsafe { libc::if_nametoindex(i.linux_name.as_ptr().cast()) };
    if linux_idx == 0 {
        return Err(d::err(libc::ENODEV));
    }
    let mut body =
        vec![family, 0, 0, 0, 0, PROTOCOL, if family == libc::AF_INET as u8 { 253 } else { 0 }, 1, 0, 0, 0, 0];
    attr(&mut body, 4, &linux_idx.to_ne_bytes()); // RTA_OIF
    attr(&mut body, 15, &(TABLE_BASE + i.unit).to_ne_bytes()); // RTA_TABLE
    Ok(body)
}

fn rule_message(i: &Interface, family: u8) -> Vec<u8> {
    let mut body = vec![family, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0]; // FR_ACT_TO_TBL
    attr(&mut body, 6, &RULE_PRIORITY.to_ne_bytes()); // FRA_PRIORITY
    attr(&mut body, 17, &i.linux_name[..=name_len(&i.linux_name)]); // FRA_OIFNAME
    attr(&mut body, 15, &(TABLE_BASE + i.unit).to_ne_bytes()); // FRA_TABLE
    attr(&mut body, 21, &[PROTOCOL]); // FRA_PROTOCOL
    body
}

fn add_route(i: &Interface, family: u8) -> Result<(), c_int> {
    let route = route_message(i, family)?;
    netlink(24, 0x600, &route)?; // RTM_NEWROUTE, CREATE | EXCL
    if let Err(e) = netlink(32, 0x600, &rule_message(i, family)) {
        let _ = netlink(25, 0, &route);
        return Err(e);
    }
    Ok(())
}

fn remove_routes(i: &Interface) {
    for (bit, family) in [(1, libc::AF_INET as u8), (2, libc::AF_INET6 as u8)] {
        if i.routes & bit == 0 {
            continue;
        }
        let _ = netlink(33, 0, &rule_message(i, family));
        if let Ok(route) = route_message(i, family) {
            let _ = netlink(25, 0, &route);
        }
    }
}

/// Bind only an explicitly policy-selected guest socket. The oif rule cannot
/// match Android sockets unless they explicitly bind this private interface.
pub(crate) fn bind_socket(fd: c_int, index: u32, remote: IpAddr) -> Result<(), c_int> {
    let slot = index.checked_sub(IFINDEX_BASE).ok_or(d::EINVAL_)? as usize;
    with_state(|s| -> Result<(), c_int> {
        let i = s.slots.get_mut(slot).filter(|i| i.index == index).ok_or(d::ENXIO_)?;
        let mut family = 0;
        let mut len = size_of::<c_int>() as socklen_t;
        if unsafe { getsockopt(fd, SOL_SOCKET, SO_DOMAIN, ptr::from_mut(&mut family).cast(), &mut len) } != 0 {
            return Err(d::err(errno()));
        }
        // An IPv4-mapped destination on a dual-stack socket uses IPv4 routes.
        let (bit, family) = match (family, remote) {
            (AF_INET | AF_INET6, IpAddr::V4(_)) if i.addr != 0 => (1, libc::AF_INET as u8),
            (AF_INET6, IpAddr::V6(_)) if i.addr6 != [0; 16] => (2, libc::AF_INET6 as u8),
            _ => return Err(d::err(libc::ENETUNREACH)),
        };
        if i.routes & bit == 0 {
            if let Err(e) = add_route(i, family) {
                if ROUTE_ERRORS.fetch_add(1, Ordering::Relaxed) < 32 {
                    logf!("ikernel: utun table failed: interface %u family %u error %d", index, family as u32, e);
                }
                return Err(e);
            }
            i.routes |= bit;
            logf!("ikernel: utun table installed: interface %u family %u", index, family as u32);
        }
        let mut current = [0u8; IFNAMSIZ];
        let mut current_len = current.len() as socklen_t;
        if unsafe { getsockopt(fd, SOL_SOCKET, libc::SO_BINDTODEVICE, current.as_mut_ptr().cast(), &mut current_len) }
            == 0
            && current == i.linux_name
        {
            return Ok(());
        }
        if unsafe {
            setsockopt(
                fd,
                SOL_SOCKET,
                libc::SO_BINDTODEVICE,
                i.linux_name.as_ptr().cast(),
                (name_len(&i.linux_name) + 1) as _,
            )
        } != 0
        {
            return Err(d::err(errno()));
        }
        Ok(())
    })
    .unwrap_or(Err(d::ENXIO_))
}

fn socket_cookie(fd: c_int) -> Option<u64> {
    let mut cookie = 0u64;
    let mut len = size_of::<u64>() as socklen_t;
    let ok = unsafe { getsockopt(fd, SOL_SOCKET, 57, ptr::from_mut(&mut cookie).cast(), &mut len) };
    (ok == 0 && len as usize == size_of::<u64>() && cookie != 0).then_some(cookie)
}

#[repr(C)]
struct IfReq {
    name: [u8; 16],
    data: [u8; 24],
}

/// The guest side of a connected tunnel (one packet a message).
pub(super) fn is_tunnel(fd: c_int) -> bool {
    socket_cookie(fd).is_some_and(|cookie| with_state(|s| tunnel_cookie(&s.slots, cookie)).unwrap_or(false))
}

fn tunnel_cookie(slots: &[Interface; SLOTS], cookie: u64) -> bool {
    slots.iter().any(|i| i.index != 0 && i.cookie == cookie)
}

fn open_tun(name: [u8; 16]) -> Result<c_int, c_int> {
    unsafe {
        let flags = libc::O_RDWR | libc::O_NONBLOCK | libc::O_CLOEXEC;
        let mut fd = libc::open(c"/dev/tun".as_ptr(), flags);
        if fd < 0 && errno() == libc::ENOENT {
            fd = libc::open(c"/dev/net/tun".as_ptr(), flags);
        }
        if fd < 0 {
            return Err(d::err(errno()));
        }
        let mut req = IfReq { name, data: [0; 24] };
        req.data[..2].copy_from_slice(&(IFF_TUN | IFF_NO_PI | IFF_TUN_EXCL).to_ne_bytes());
        if libc::ioctl(fd, libc::TUNSETIFF, &mut req) != 0 {
            let e = d::err(errno());
            close(fd);
            return Err(e);
        }
        Ok(fd)
    }
}

fn set_link(i: &Interface, mtu: Option<u32>, up: Option<bool>) -> Result<(), c_int> {
    let index = unsafe { libc::if_nametoindex(i.linux_name.as_ptr().cast()) };
    if index == 0 {
        return Err(d::err(libc::ENODEV));
    }
    // ifinfomsg, followed by IFLA_MTU when requested.
    let mut body = vec![0, 0, 0, 0];
    body.extend_from_slice(&index.to_ne_bytes());
    body.extend_from_slice(&(if up == Some(true) { 1u32 } else { 0 }).to_ne_bytes());
    body.extend_from_slice(&(if up.is_some() { 1u32 } else { 0 }).to_ne_bytes());
    if let Some(mtu) = mtu {
        attr(&mut body, 4, &mtu.to_ne_bytes());
    }
    netlink(16, 0, &body) // RTM_NEWLINK
}

fn prefix(bytes: &[u8]) -> Option<u8> {
    let mut bits = 0u8;
    let mut zero = false;
    for &byte in bytes {
        for bit in (0..8).rev() {
            if byte & (1 << bit) != 0 {
                if zero {
                    return None;
                }
                bits = bits.checked_add(1)?;
            } else {
                zero = true;
            }
        }
    }
    Some(bits)
}

fn address_change(i: &Interface, family: u8, add: bool) -> Result<(), c_int> {
    let index = unsafe { libc::if_nametoindex(i.linux_name.as_ptr().cast()) };
    if index == 0 {
        return Err(d::err(libc::ENODEV));
    }
    let (bits, local, peer) = if family == libc::AF_INET as u8 {
        let bits = prefix(&i.mask.to_ne_bytes()).ok_or(d::EINVAL_)?;
        (bits, i.addr.to_ne_bytes().to_vec(), if i.peer != 0 { i.peer } else { i.addr }.to_ne_bytes().to_vec())
    } else {
        (i.prefix6, i.addr6.to_vec(), i.addr6.to_vec())
    };
    let mut body = vec![family, bits, 0, 0];
    body.extend_from_slice(&index.to_ne_bytes());
    attr(&mut body, 1, &peer); // IFA_ADDRESS
    attr(&mut body, 2, &local); // IFA_LOCAL
    attr(&mut body, 8, &0x200u32.to_ne_bytes()); // IFA_F_NOPREFIXROUTE
    netlink(if add { 20 } else { 21 }, if add { 0x600 } else { 0 }, &body)
}

fn name_bytes(name: &str) -> Option<[u8; 16]> {
    if name.len() >= 16 {
        return None;
    }
    let mut bytes = [0; 16];
    bytes[..name.len()].copy_from_slice(name.as_bytes());
    Some(bytes)
}

fn name_len(name: &[u8; 16]) -> usize {
    name.iter().position(|&b| b == 0).unwrap_or(16)
}

// Darwin route messages carry a 92-byte header and word-aligned sockaddrs.
fn route_addresses(packet: &[u8]) -> Option<[Option<&[u8]>; 8]> {
    let mask = u32::from_ne_bytes(packet.get(12..16)?.try_into().ok()?);
    let mut addresses = [None; 8];
    let mut pos = 92usize;
    for (i, slot) in addresses.iter_mut().enumerate() {
        if mask & (1 << i) == 0 {
            continue;
        }
        let len = *packet.get(pos)? as usize;
        let step = if len == 0 { 4 } else { (len + 3) & !3 };
        *slot = Some(packet.get(pos..pos.checked_add(len)?)?);
        pos = pos.checked_add(step)?;
        if pos > packet.len() {
            return None;
        }
    }
    Some(addresses)
}

fn route_ip(sa: &[u8]) -> Option<IpAddr> {
    match *sa.get(1)? {
        2 => Some(std::net::Ipv4Addr::from(<[u8; 4]>::try_from(sa.get(4..8)?).ok()?).into()),
        30 => Some(std::net::Ipv6Addr::from(<[u8; 16]>::try_from(sa.get(8..24)?).ok()?).into()),
        _ => None,
    }
}

fn route_prefix(mask: &[u8], family: u8) -> Option<u8> {
    let (offset, len) = if family == 4 { (4, 4) } else { (8, 16) };
    let mut bytes = [0; 16];
    if mask.len() > offset {
        let n = (mask.len() - offset).min(len);
        bytes[..n].copy_from_slice(&mask[offset..offset + n]);
    }
    prefix(&bytes[..len])
}

fn ip_bytes(ip: IpAddr) -> (u8, [u8; 16]) {
    match ip {
        IpAddr::V4(ip) => {
            let mut out = [0; 16];
            out[..4].copy_from_slice(&ip.octets());
            (4, out)
        }
        IpAddr::V6(ip) => (6, ip.octets()),
    }
}

fn route_matches(route: &GuestRoute, ip: IpAddr) -> bool {
    let (family, bytes) = ip_bytes(ip);
    if route.family != family || route.prefix > if family == 4 { 32 } else { 128 } {
        return false;
    }
    let full = route.prefix as usize / 8;
    let bits = route.prefix as usize % 8;
    route.address[..full] == bytes[..full]
        && (bits == 0 || (route.address[full] ^ bytes[full]) & (0xff << (8 - bits)) == 0)
}

pub(crate) fn has_routes() -> bool {
    let p = STATE.load(Ordering::Acquire);
    !p.is_null() && unsafe { (*p).route_count.load(Ordering::Acquire) != 0 }
}

fn tunnel_extension_path(path: &[u8]) -> bool {
    let path = before_nul(path);
    path.windows(7).position(|w| w == b".appex/").is_some_and(|end| {
        let start = path[..end].iter().rposition(|&b| b == b'/').map_or(0, |p| p + 1);
        path[start..end].windows(6).any(|w| w.eq_ignore_ascii_case(b"tunnel"))
    })
}

fn packet_tunnel_entitlement(xml: &[u8]) -> bool {
    let mut allowed = false;
    crate::codesign::string_values(xml, b"com.apple.developer.networking.networkextension", |value| {
        allowed |= value == b"packet-tunnel-provider";
    });
    allowed
}

// IP_BOUND_IF is independent of the guest route list. This shared hint keeps
// the no-tunnel fast path free of getsockopt calls, even across fd transfer.
pub(super) fn note_scope() {
    let p = STATE.load(Ordering::Acquire);
    if !p.is_null() {
        unsafe { (*p).explicit_scope.store(true, Ordering::Release) };
    }
}

pub(super) fn has_scope() -> bool {
    let p = STATE.load(Ordering::Acquire);
    !p.is_null() && unsafe { (*p).explicit_scope.load(Ordering::Acquire) }
}

fn scoped_tunnel(s: &State, device: &[u8; IFNAMSIZ]) -> Option<u32> {
    let mut active = false;
    for i in &s.slots {
        if i.index != 0 {
            active = true;
            if device[0] != 0 && &i.linux_name == device {
                return Some(i.index);
            }
        }
    }
    if !active {
        s.explicit_scope.store(false, Ordering::Release);
    }
    None
}

pub(super) fn is_tunnel_provider(path: &[u8]) -> bool {
    if !tunnel_extension_path(path) || !path.contains(&0) {
        return false;
    }
    let mut allowed = false;
    crate::codesign::read_entitlements(cbuf(path), |xml| allowed = packet_tunnel_entitlement(xml));
    allowed
}

pub(super) fn delegated_to_provider(fd: c_int) -> bool {
    let Some(pid) = super::socket_attrs::delegated_pid(fd) else { return false };
    let mut path = [0; 512];
    crate::proc::info_with_path(pid, &mut path).is_some_and(|info| !info.exited) && is_tunnel_provider(&path)
}

pub(super) fn current_is_provider() -> bool {
    is_tunnel_provider(unsafe { &*crate::g_exe_path.get() })
}

/// Walk the guest parent chain for a tunnel-extension ancestor. The proxy core
/// a provider spawns (Xray and friends) usually runs from a data-container path
/// without `.appex`, so its own upstream sockets must still bypass the tunnel:
/// otherwise they route back into it and the uplink never opens.
fn ancestor_is_provider(
    start: i32,
    mut step: impl FnMut(i32) -> Option<(i32, [u8; 512])>,
    is_provider: impl Fn(&[u8]) -> bool,
) -> bool {
    let mut pid = start;
    for _ in 0..8 {
        let Some((parent, path)) = step(pid) else { return false };
        if is_provider(&path) {
            return true;
        }
        if parent <= 1 || parent == pid {
            return false;
        }
        pid = parent;
    }
    false
}

/// True when this process is a tunnel provider or a descendant of one.
pub(super) fn current_is_provider_tree() -> bool {
    if current_is_provider() {
        return true;
    }
    provider_tree(crate::proc::ppid_of(crate::proc::self_pid()))
}

pub(super) fn provider_tree(pid: i32) -> bool {
    ancestor_is_provider(
        pid,
        |pid| {
            let mut path = [0u8; 512];
            let info = crate::proc::info_with_path(pid, &mut path).filter(|info| !info.exited)?;
            Some((info.ppid, path))
        },
        is_tunnel_provider,
    )
}

// RTM_CHANGE identifies the old route by destination and mask, not by the
// interface it is changing to. Use the same tie-break as route_socket when
// an emulated table contains more than one unscoped route for that prefix.
fn update_guest_route(routes: &mut [GuestRoute], operation: u8, route: GuestRoute) -> Result<bool, c_int> {
    let same = |r: &GuestRoute| r.family == route.family && r.prefix == route.prefix && r.address == route.address;
    if operation == 2 {
        let mut changed = false;
        for r in routes.iter_mut() {
            if r.index != 0 && same(r) && (route.index == 0 || r.index == route.index) {
                r.index = 0;
                changed = true;
            }
        }
        return Ok(changed);
    }
    if route.index == 0 {
        // A change with no resolvable interface does not remove its old route.
        return Ok(false);
    }
    let existing = if operation == 3 {
        routes
            .iter()
            .enumerate()
            .filter(|(_, r)| r.index != 0 && same(r))
            .max_by_key(|(_, r)| r.index >= IFINDEX_BASE)
            .map(|(i, _)| i)
    } else {
        routes.iter().position(|r| r.index == route.index && same(r))
    };
    let slot = existing.or_else(|| routes.iter().position(|r| r.index == 0)).ok_or(d::ENOSPC_)?;
    let changed = routes[slot] != route;
    routes[slot] = route;
    Ok(changed)
}

fn route_change_allowed(operation: u8, privileged: bool) -> bool {
    !matches!(operation, 1..=3) || privileged
}

/// Record guest route changes without altering Android's routing tables.
/// Physical routes serve as more-specific exceptions to tunnel routes.
pub(crate) fn route_write(packet: &[u8]) -> Result<(), c_int> {
    if !matches!(packet.get(3), Some(1..=3)) {
        return Ok(());
    }
    // PF_ROUTE is also available to ordinary readers. Mutations affect
    // every process, including when a privileged opener passed the fd.
    if !route_change_allowed(packet[3], crate::proc::cred_copy().euid == 0) {
        return Err(d::EPERM_);
    }
    let addresses = route_addresses(packet).ok_or(d::EINVAL_)?;
    let Some(ip) = addresses[0].and_then(route_ip) else { return Ok(()) };
    let (family, address) = ip_bytes(ip);
    let flags = u32::from_ne_bytes(packet[8..12].try_into().unwrap());
    if flags & 0x0100_0000 != 0 {
        return Ok(()); // RTF_IFSCOPE is not a global destination route.
    }
    let bits = if flags & 4 != 0 {
        if family == 4 {
            32
        } else {
            128
        }
    } else {
        match addresses[2] {
            Some(mask) => route_prefix(mask, family).ok_or(d::EINVAL_)?,
            None if ip.is_unspecified() => 0,
            None => {
                if family == 4 {
                    32
                } else {
                    128
                }
            }
        }
    };
    let mut index = u16::from_ne_bytes(packet[4..6].try_into().unwrap()) as u32;
    for sa in [addresses[4], addresses[1]].into_iter().flatten() {
        if index == 0 && sa.get(1) == Some(&18) && sa.len() >= 4 {
            index = u16::from_ne_bytes(sa[2..4].try_into().unwrap()) as u32;
        }
    }
    with_state(|s| -> Result<(), c_int> {
        if index == 0 {
            for sa in [addresses[4], addresses[1]].into_iter().flatten() {
                if sa.get(1) == Some(&18) && sa.len() >= 8 {
                    let name_len = sa[5] as usize;
                    if let Some(name) = sa.get(8..8 + name_len) {
                        if let Some(i) = s.slots.iter().find(|i| i.index != 0 && &i.name[..name_len.min(16)] == name) {
                            index = i.index;
                        }
                    }
                }
            }
        }
        if index == 0 {
            if let Some(local) = addresses[5].and_then(route_ip) {
                let (f, bytes) = ip_bytes(local);
                if let Some(i) = s.slots.iter().find(|i| {
                    i.index != 0 && if f == 4 { i.addr.to_ne_bytes() == bytes[..4] } else { i.addr6 == bytes }
                }) {
                    index = i.index;
                }
            }
        }
        let mut network = address;
        let full = bits as usize / 8;
        let rem = bits as usize % 8;
        if rem != 0 {
            network[full] &= 0xff << (8 - rem);
        }
        let start = full + usize::from(rem != 0);
        network[start..].fill(0);
        let known = index != 0 && (index <= bsd_if::IFINDEX_AWDL || s.slots.iter().any(|i| i.index == index));
        let route = GuestRoute {
            index: if known || packet[3] == 2 { index } else { 0 },
            family,
            prefix: bits,
            address: network,
        };
        if !update_guest_route(&mut s.guest_routes, packet[3], route)? {
            return Ok(());
        }
        let count = s.guest_routes.iter().filter(|r| r.index >= IFINDEX_BASE).count();
        if count != 0 || s.route_count.load(Ordering::Relaxed) != 0 {
            s.route_generation = s.route_generation.wrapping_add(1);
        }
        s.route_count.store(count, Ordering::Release);
        if index >= IFINDEX_BASE {
            logf!("ikernel: utun route: operation %u interface %u prefix %u", packet[3] as u32, index, bits as u32);
        }
        Ok(())
    })
    .unwrap_or(Ok(()))
}

fn matching_route(routes: &[GuestRoute], remote: IpAddr, scope: u32) -> Option<&GuestRoute> {
    routes
        .iter()
        .filter(|r| r.index != 0 && (scope == 0 || scope == r.index) && route_matches(r, remote))
        .max_by_key(|r| (r.prefix, r.index >= IFINDEX_BASE))
}

fn select_tunnel(routes: &[GuestRoute], remote: IpAddr) -> Option<u32> {
    matching_route(routes, remote, 0).map(|r| r.index).filter(|&i| i >= IFINDEX_BASE)
}

pub(super) fn tunnel_route(remote: IpAddr) -> Option<u32> {
    if !has_routes() || remote.is_loopback() || remote.is_multicast() || remote.is_unspecified() {
        return None;
    }
    with_state(|s| select_tunnel(&s.guest_routes, remote)).flatten()
}

/// Return the guest's most specific recorded route for a routing socket query.
pub(crate) fn lookup_guest_route(remote: IpAddr, scope: u32) -> Option<(u32, u8, IpAddr)> {
    with_state(|s| {
        matching_route(&s.guest_routes, remote, scope).map(|r| {
            let address = if r.family == 4 {
                IpAddr::from([r.address[0], r.address[1], r.address[2], r.address[3]])
            } else {
                IpAddr::from(r.address)
            };
            (r.index, r.prefix, address)
        })
    })
    .flatten()
}

#[cfg(test)]
pub(crate) fn install_test_split_tunnel() {
    init();
    with_state(|s| {
        s.slots[0] = Interface {
            index: IFINDEX_BASE,
            name: name_bytes("utun0").unwrap(),
            addr: u32::from_ne_bytes([198, 18, 0, 1]),
            flags: 1,
            ..Default::default()
        };
        let mut address = [0; 16];
        address[0] = 10;
        s.guest_routes[0] = GuestRoute { index: IFINDEX_BASE, family: 4, prefix: 8, address };
        s.guest_routes[1] = GuestRoute { index: bsd_if::IFINDEX_WIFI, family: 4, prefix: 24, address };
        s.route_count.store(1, Ordering::Release);
        s.route_generation = 1;
    })
    .unwrap();
}

/// Route guest sockets through the configured tunnel while keeping the host's
/// default routes intact. The tunnel provider itself must reach its peer over
/// the physical network.
pub(crate) fn route_socket(fd: c_int, remote: IpAddr, connected: bool) -> Result<bool, c_int> {
    let routes = has_routes();
    if (!routes && !has_scope()) || remote.is_loopback() || remote.is_multicast() || remote.is_unspecified() {
        return Ok(false);
    }
    // Darwin IP_BOUND_IF can have selected utun before the route was installed.
    // Binding the Linux device alone does not install its private routing table.
    let mut device = [0u8; IFNAMSIZ];
    let mut len = device.len() as socklen_t;
    if unsafe { getsockopt(fd, SOL_SOCKET, SO_BINDTODEVICE, device.as_mut_ptr().cast(), &mut len) } != 0 {
        return Err(d::err(errno()));
    }
    if device[0] != 0 || !routes {
        if let Some(index) = with_state(|s| scoped_tunnel(s, &device)).flatten() {
            bind_socket(fd, index, remote)?;
            return Ok(true);
        }
    }
    if !routes || current_is_provider_tree() {
        return Ok(false);
    }
    let selected = with_state(|s| select_tunnel(&s.guest_routes, remote)).flatten();
    if let Some(index) = selected {
        // Network.framework may have scoped the socket to the current uplink
        // before connect. The guest's more-specific tunnel route takes priority.
        if connected {
            return Err(d::err(libc::ENETUNREACH));
        }
        if let Err(e) = bind_socket(fd, index, remote) {
            if ROUTE_ERRORS.fetch_add(1, Ordering::Relaxed) < 32 {
                logf!(
                    "ikernel: utun socket bind failed: pid %d interface %u error %d",
                    crate::proc::self_pid(),
                    index,
                    e
                );
            }
            return Err(e);
        }
        if !ROUTE_LOGGED.swap(true, Ordering::Relaxed) {
            logf!(
                "ikernel: utun socket routed: pid %d interface %u previously scoped %u",
                crate::proc::self_pid(),
                index,
                u32::from(device[0] != 0)
            );
        }
        return Ok(true);
    }
    Ok(false)
}

// sockaddr_ctl has native-endian fields following the two sockaddr bytes.
fn requested_unit(sa: &[u8]) -> Option<u32> {
    if sa.len() < 12
        || sa[1] != 32
        || u16::from_ne_bytes(sa[2..4].try_into().ok()?) != 2
        || u32::from_ne_bytes(sa[4..8].try_into().ok()?) != CONTROL_ID
    {
        return None;
    }
    Some(u32::from_ne_bytes(sa[8..12].try_into().ok()?))
}

/// XNU permits binding a utun control socket before connecting it. Binding
/// reserves a unit and retains options without creating the interface.
pub(crate) fn bind_control(fd: c_int, sa: &[u8]) -> Sys {
    if crate::proc::cred_copy().euid != 0 {
        return Sys::fail(d::EPERM_);
    }
    let Some(unit) = requested_unit(sa) else { return Sys::fail(d::EINVAL_) };
    let Some(cookie) = socket_cookie(fd) else { return Sys::fail(d::EINVAL_) };
    let result = with_state(|s| -> Result<(), c_int> {
        let p = s
            .pending
            .iter()
            .position(|p| p.cookie == cookie)
            .or_else(|| s.pending.iter().position(|p| p.cookie == 0))
            .ok_or(d::ENOSPC_)?;
        if s.pending[p].cookie == cookie && s.pending[p].bound_unit != 0 {
            return Err(d::EINVAL_);
        }
        let available = |slot: usize| {
            s.slots[slot].owner_pid == 0 && !s.pending.iter().any(|p| p.cookie != 0 && p.bound_unit == slot as u32 + 1)
        };
        let slot = if unit == 0 {
            (0..SLOTS).find(|&slot| available(slot))
        } else {
            (unit as usize).checked_sub(1).filter(|&slot| slot < SLOTS && available(slot))
        }
        .ok_or(d::err(libc::EBUSY))?;
        if s.pending[p].cookie == 0 {
            s.pending[p] = Pending { cookie, flags: 0, max_pending: 1, bound_unit: 0 };
        }
        s.pending[p].bound_unit = slot as u32 + 1;
        Ok(())
    })
    .unwrap_or(Err(d::ENXIO_));
    match result {
        Ok(()) => Sys::ok(0),
        Err(e) => Sys::fail(e),
    }
}

pub(crate) fn control_address(fd: c_int, peer: bool, dst: u64, len: u64) -> Option<Sys> {
    let cookie = socket_cookie(fd)?;
    let unit = with_state(|s| {
        s.slots.iter().find(|i| i.index != 0 && i.cookie == cookie).map(|i| i.unit + 1).or_else(|| {
            if peer {
                None
            } else {
                s.pending.iter().find(|p| p.cookie == cookie && p.bound_unit != 0).map(|p| p.bound_unit)
            }
        })
    })
    .flatten()?;
    let mut cap = 0u32;
    if !crate::bsd_sysctl::copy_in(ptr::from_mut(&mut cap).cast(), len, 4) {
        return Some(Sys::fail(d::EFAULT_));
    }
    let mut sa = [0u8; 32];
    sa[0] = 32;
    sa[1] = 32;
    sa[2..4].copy_from_slice(&2u16.to_ne_bytes());
    sa[4..8].copy_from_slice(&CONTROL_ID.to_ne_bytes());
    sa[8..12].copy_from_slice(&unit.to_ne_bytes());
    let n = cap.min(sa.len() as u32);
    if !crate::bsd_sysctl::copy_out(dst, sa.as_ptr().cast(), n as usize)
        || !crate::bsd_sysctl::copy_out(len, ptr::from_ref(&n).cast(), 4)
    {
        return Some(Sys::fail(d::EFAULT_));
    }
    Some(Sys::ok(0))
}

pub(crate) fn connect(fd: c_int, sa: &[u8]) -> Sys {
    // The tunnel provider connects its own control socket so it owns the
    // packet endpoint directly; nehelper's XPC fd hand-off stalls the
    // extension otherwise.
    if crate::proc::cred_copy().euid != 0 && !current_is_provider_tree() {
        return Sys::fail(d::EPERM_);
    }
    let Some(unit) = requested_unit(sa) else { return Sys::fail(d::EINVAL_) };
    let original_cookie = socket_cookie(fd);
    let pending =
        with_state(|s| s.pending.iter().copied().find(|p| Some(p.cookie) == original_cookie && p.cookie != 0))
            .flatten()
            .unwrap_or(Pending { cookie: 0, flags: 0, max_pending: 1, bound_unit: 0 });
    if pending.bound_unit != 0 && unit != 0 && unit != pending.bound_unit {
        return Sys::fail(d::EINVAL_);
    }
    let unit = if pending.bound_unit != 0 { pending.bound_unit } else { unit };
    let flags = unsafe { fcntl(fd, F_GETFD) };
    let status = unsafe { fcntl(fd, F_GETFL) };
    if flags < 0 || status < 0 {
        return Sys::fail(d::EBADF_);
    }
    // Reserve a slot while holding the shared lock. Explicit units are 1-based.
    let owner_pid = crate::proc::self_pid();
    let reserved = with_state(|s| {
        let available = |slot: usize| {
            s.slots[slot].owner_pid == 0
                && !s
                    .pending
                    .iter()
                    .any(|p| p.cookie != 0 && p.cookie != pending.cookie && p.bound_unit == slot as u32 + 1)
        };
        let slot = if unit == 0 {
            (0..SLOTS).find(|&slot| available(slot))
        } else {
            (unit as usize).checked_sub(1).filter(|&n| n < SLOTS && available(n))
        }?;
        // Keep a reservation invisible to interface lookups until connected.
        s.slots[slot] = Interface { owner_pid, ..Interface::default() };
        Some(slot)
    })
    .flatten();
    let Some(slot) = reserved else { return Sys::fail(d::err(libc::EBUSY)) };
    let result = (|| -> Result<(), c_int> {
        let linux = name_bytes(&format!("oiu{:x}_{:x}", unsafe { libc::getpid() }, slot)).ok_or(d::EINVAL_)?;
        let name = name_bytes(&format!("utun{slot}")).ok_or(d::EINVAL_)?;
        let _fork = lock::Hold::new(&PUMP_LOCK);
        let tun = open_tun(linux)?;
        let mut initial: Interface = unsafe { zeroed() };
        initial.linux_name = linux;
        if let Err(e) = set_link(&initial, Some(1500), Some(true)) {
            unsafe {
                close(tun);
            }
            return Err(e);
        }
        let mut pair = [-1; 2];
        let ty = libc::SOCK_SEQPACKET | libc::SOCK_CLOEXEC | (status & libc::O_NONBLOCK);
        if unsafe { socketpair(AF_UNIX, ty, 0, pair.as_mut_ptr()) } != 0 {
            let e = d::err(errno());
            unsafe { close(tun) };
            return Err(e);
        }
        let cookie = socket_cookie(pair[0]);
        // Reserve the worker before replacing the caller's fd. On spawn or
        // dup failure the caller retains the placeholder and its bind state.
        let (start, ready) = std::sync::mpsc::channel();
        let peer = pair[1];
        let worker = std::thread::Builder::new().name("ikernel-utun".into()).spawn(move || {
            if let Ok(()) = ready.recv() {
                pump(slot, tun, peer, pending.flags);
            }
        });
        if let Err(e) = worker {
            unsafe {
                close(pair[0]);
                close(peer);
                close(tun);
            }
            return Err(d::err(e.raw_os_error().unwrap_or(libc::ENOMEM)));
        }
        if cookie.is_none()
            || unsafe { crate::sys::dup3(pair[0], fd, if flags & FD_CLOEXEC != 0 { libc::O_CLOEXEC } else { 0 }) } < 0
        {
            let e = d::err(errno());
            unsafe {
                close(pair[0]);
                close(pair[1]);
                close(tun);
            }
            return Err(e);
        }
        unsafe {
            close(pair[0]);
        }
        with_state(|s| {
            s.slots[slot] = Interface {
                index: IFINDEX_BASE + slot as u32,
                unit: slot as u32,
                name,
                linux_name: linux,
                addr: 0,
                mask: 0,
                peer: 0,
                mtu: 1500,
                flags: 0x8051,
                is_vpn: false,
                addr6: [0; 16],
                prefix6: 0,
                external_flags: pending.flags,
                max_pending: pending.max_pending,
                ext_stats: false,
                delegate: [0; 16],
                stats_in: [0; 3],
                stats_out: [0; 3],
                cookie: cookie.unwrap(),
                routes: 0,
                owner_pid,
            };
            if let Some(p) = s.pending.iter_mut().find(|p| p.cookie == pending.cookie) {
                p.cookie = 0;
            }
        });
        // SAFETY: the fork guard remains held until both fds are recorded.
        unsafe { (*PUMP_FDS.get()).push((tun, peer)) };
        // The worker's only operation before handoff is waiting on this sender.
        let _ = start.send(());
        Ok(())
    })();
    if let Err(e) = result {
        with_state(|s| retire_slot(s, slot, owner_pid));
        return Sys::fail(e);
    }
    set_inert_ctl(fd, false);
    cache_socket_kind(fd, SocketKind::Local);
    kevent::control_socket_ready(fd);
    logf!("ikernel: utun connect pid %d slot %d unit %u", crate::proc::self_pid(), slot as i32, unit);
    Sys::ok(0)
}

fn retire_slot(s: &mut State, slot: usize, owner_pid: i32) -> Option<Interface> {
    if owner_pid <= 0 || s.slots[slot].owner_pid != owner_pid {
        return None;
    }
    let old = core::mem::take(&mut s.slots[slot]);
    if old.index != 0 {
        for route in &mut s.guest_routes {
            if route.index == old.index {
                route.index = 0;
            }
        }
        let count = s.guest_routes.iter().filter(|r| r.index >= IFINDEX_BASE).count();
        s.route_generation = s.route_generation.wrapping_add(1);
        s.route_count.store(count, Ordering::Release);
    }
    Some(old)
}

// The packet pump is a thread of the connecting guest. A killed process
// never runs its pump epilogue. Guest PIDs remain unique across slot reuse.
pub(crate) fn process_exit(pid: i32) {
    let retired = with_state(|s| (0..SLOTS).filter_map(|slot| retire_slot(s, slot, pid)).collect::<Vec<_>>());
    // Do not wait for netlink ACKs while holding a shared registry lock.
    for info in retired.into_iter().flatten() {
        remove_routes(&info);
    }
}

fn pump_events(pending_read: usize, pending_write: usize) -> i16 {
    let read = if pending_read == 0 { POLLIN } else { 0 };
    read | if pending_write != 0 { libc::POLLOUT } else { 0 }
}

fn terminal_read(n: isize, error: impl FnOnce() -> c_int) -> bool {
    n == 0 || (n < 0 && !matches!(error(), libc::EAGAIN | libc::EINTR))
}

fn pump(slot: usize, tun: c_int, peer: c_int, flags: u32) {
    let owner_pid = crate::proc::self_pid();
    let header = if flags & 4 != 0 { 20 } else { 4 };
    let mut outbound = vec![0u8; 65535 + header];
    let mut inbound = vec![0u8; 65535 + header];
    let mut out_len = 0;
    let mut in_len = 0;
    let mut pollfds = [pollfd { fd: tun, events: POLLIN, revents: 0 }, pollfd { fd: peer, events: POLLIN, revents: 0 }];
    unsafe {
        // A nonblocking peer prevents a stalled provider from blocking the pump.
        libc::fcntl(peer, libc::F_SETFL, libc::O_NONBLOCK);
        loop {
            // Keep at most one packet in each direction. Stop reading that
            // direction until its destination can accept the entire packet.
            pollfds[0].events = pump_events(out_len, in_len);
            pollfds[1].events = pump_events(in_len, out_len);
            if poll(pollfds.as_mut_ptr(), 2, -1) < 0 {
                if errno() == libc::EINTR {
                    continue;
                }
                break;
            }
            if pollfds[0].revents & (libc::POLLERR | libc::POLLHUP | libc::POLLNVAL) != 0
                || pollfds[1].revents & (libc::POLLERR | libc::POLLHUP | libc::POLLNVAL) != 0
            {
                break;
            }
            if out_len == 0 && pollfds[0].revents & POLLIN != 0 {
                let n = libc::read(tun, outbound[header..].as_mut_ptr().cast(), outbound.len() - header);
                if terminal_read(n, errno) {
                    break;
                }
                if n > 0 && flags & 1 == 0 {
                    let family = match outbound[header] >> 4 {
                        4 => 2u32,
                        6 => 30u32,
                        _ => 0,
                    };
                    if family != 0 {
                        outbound[..4].copy_from_slice(&family.to_be_bytes());
                        // Linux TUN does not carry an Apple application UUID.
                        outbound[4..header].fill(0);
                        out_len = n as usize + header;
                    }
                }
            }
            if out_len != 0 && pollfds[1].revents & libc::POLLOUT != 0 {
                let sent = libc::send(peer, outbound.as_ptr().cast(), out_len, libc::MSG_DONTWAIT | libc::MSG_NOSIGNAL);
                if sent == out_len as isize {
                    count_packet(slot, owner_pid, false, (out_len - header) as u64, false);
                    out_len = 0;
                } else if sent >= 0 || !matches!(errno(), libc::EAGAIN | libc::EINTR) {
                    count_packet(slot, owner_pid, false, 0, true);
                    logf!("ikernel: utun peer send failed result %d errno %d", sent, errno());
                    break;
                }
            }
            if in_len == 0 && pollfds[1].revents & POLLIN != 0 {
                let n = libc::recv(peer, inbound.as_mut_ptr().cast(), inbound.len(), libc::MSG_DONTWAIT);
                if terminal_read(n, errno) {
                    break;
                }
                if n > header as isize && flags & 2 == 0 {
                    let family = u32::from_be_bytes(inbound[..4].try_into().unwrap());
                    if matches!((family, inbound[header] >> 4), (2, 4) | (30, 6)) {
                        in_len = n as usize - header;
                    }
                }
            }
            if in_len != 0 && pollfds[0].revents & libc::POLLOUT != 0 {
                let written = libc::write(tun, inbound[header..].as_ptr().cast(), in_len);
                if written == in_len as isize {
                    count_packet(slot, owner_pid, true, in_len as u64, false);
                    in_len = 0;
                } else if written >= 0 || !matches!(errno(), libc::EAGAIN | libc::EINTR) {
                    count_packet(slot, owner_pid, true, 0, true);
                    logf!("ikernel: utun write failed result %d errno %d", written, errno());
                    break;
                }
            }
        }
        with_state(|s| retire_slot(s, slot, owner_pid)).flatten().into_iter().for_each(|info| {
            remove_routes(&info);
        });
        let _fork = lock::Hold::new(&PUMP_LOCK);
        (*PUMP_FDS.get()).retain(|&pair| pair != (tun, peer));
        close(peer);
        close(tun);
    }
}

fn count_packet(slot: usize, owner_pid: i32, input: bool, bytes: u64, error: bool) {
    with_state(|s| {
        let i = &mut s.slots[slot];
        if i.owner_pid != owner_pid || i.index == 0 || i.ext_stats {
            return;
        }
        let stats = if input { &mut i.stats_in } else { &mut i.stats_out };
        if error {
            stats[2] = stats[2].wrapping_add(1);
        } else {
            stats[0] = stats[0].wrapping_add(1);
            stats[1] = stats[1].wrapping_add(bytes);
        }
    });
}

pub(crate) fn ioctl(_fd: c_int, _req: u32, _arg: u64) -> Option<Sys> {
    None
}

fn vpn_flags_ioctl(interface: &mut Interface, cmd: u32, request: &mut [u8], privileged: bool) -> Result<(), c_int> {
    match cmd {
        0xc02069ce => {
            let flags: u32 = if interface.is_vpn { 0x0001_0000 } else { 0 };
            request[16..20].copy_from_slice(&flags.to_ne_bytes());
        }
        0xc02069df => {
            if !privileged {
                return Err(d::EPERM_);
            }
            interface.is_vpn = request[16] != 0;
        }
        _ => return Err(d::EINVAL_),
    }
    Ok(())
}

// XNU ifioctl_ifreq reports the utun's own type, but resolves the delegated
// interface when reporting its functional type.
fn identity_ioctl(cmd: u32, request: &mut [u8], delegate: u32) -> bool {
    match cmd {
        0xc020699f => {
            // IFT_OTHER, IFNET_FAMILY_UTUN, default subfamily.
            for (slot, value) in request[16..28].chunks_exact_mut(4).zip([1u32, 17, 0]) {
                slot.copy_from_slice(&value.to_ne_bytes());
            }
        }
        0xc02069ad => {
            // if_functional_type(ifp, false) includes the delegate. An AWDL
            // delegate still has Wi-Fi family; the utun itself has no AWDL flag.
            let functional = match delegate {
                bsd_if::IFINDEX_WIFI | bsd_if::IFINDEX_AWDL => 3u32,
                bsd_if::IFINDEX_CELL => 5u32,
                _ => 0u32,
            };
            request[16..20].copy_from_slice(&functional.to_ne_bytes());
        }
        0xc02069d9 => request[16..24].copy_from_slice(&1u64.to_ne_bytes()),
        _ => return false,
    }
    true
}

fn changes_interface(cmd: u32) -> bool {
    // The supported Darwin setters have IOC_IN only, except SIOCSIFISVPN.
    cmd & 0xc000_0000 == 0x8000_0000 || cmd == 0xc02069df
}

/// Handle interface configuration only for a live guest utun. Other interfaces
/// are left to the normal Darwin interface implementation.
pub(crate) fn if_ioctl(cmd: u32, arg: u64) -> Option<Sys> {
    let len = match cmd {
        0xc0206911 | 0x80206910 | 0xc0206933 | 0x80206934 | 0xc0206921 | 0xc0206922 | 0xc0206925 | 0x8020690c
        | 0x8020690e | 0x80206916 | 0x80206919 | 0xc02069ce | 0xc02069df | 0xc020699d | 0xc020699f | 0xc02069ad
        | 0xc02069d9 => 32,
        0x8040691a => 64,
        0xc1206921 | 0xc1206925 | 0x8120690c | 0x81206919 => 288,
        0x8080691a => 128,
        _ => return None,
    };
    let mut req = [0u8; 288];
    if !crate::bsd_sysctl::copy_in(req.as_mut_ptr().cast(), arg, len) {
        return Some(Sys::fail(d::EFAULT_));
    }
    let end = req[..16].iter().position(|&b| b == 0).unwrap_or(16);
    let info = interface_named(&req[..end])?;
    let privileged = !changes_interface(cmd) || crate::proc::cred_copy().euid == 0;
    if !privileged {
        return Some(Sys::fail(d::EPERM_));
    }
    let delegate = info.delegate_index();
    let slot = (info.index - IFINDEX_BASE) as usize;
    let result = with_state(|s| -> Result<bool, c_int> {
        let current = &mut s.slots[slot];
        if current.index != info.index || current.cookie != info.cookie {
            return Err(d::ENXIO_);
        }
        match cmd {
            0xc020699f | 0xc02069ad | 0xc02069d9 => {
                identity_ioctl(cmd, &mut req, delegate);
                return Ok(true);
            }
            0xc02069ce | 0xc02069df => {
                vpn_flags_ioctl(current, cmd, &mut req, privileged)?;
                return Ok(true);
            }
            0xc020699d => {
                req[16..20].copy_from_slice(&delegate.to_ne_bytes());
                return Ok(true);
            }
            0xc0206911 => {
                req[16..18].copy_from_slice(&(current.flags as u16).to_ne_bytes());
                return Ok(true);
            }
            0xc0206933 => {
                req[16..20].copy_from_slice(&current.mtu.to_ne_bytes());
                return Ok(true);
            }
            0xc0206921 | 0xc0206922 | 0xc0206925 => {
                let value = match cmd {
                    0xc0206921 => current.addr,
                    0xc0206922 => current.peer,
                    _ => current.mask,
                };
                if value == 0 {
                    return Err(d::EADDRNOTAVAIL_);
                }
                req[16..32].fill(0);
                req[16] = 16;
                req[17] = 2;
                req[20..24].copy_from_slice(&value.to_ne_bytes());
                return Ok(true);
            }
            0xc1206921 | 0xc1206925 => {
                if current.addr6 == [0; 16] {
                    return Err(d::EADDRNOTAVAIL_);
                }
                req[16..44].fill(0);
                req[16] = 28;
                req[17] = 30;
                let mut value = current.addr6;
                if cmd == 0xc1206925 {
                    value.fill(0);
                    for bit in 0..current.prefix6.min(128) as usize {
                        value[bit / 8] |= 0x80 >> (bit % 8);
                    }
                }
                req[24..40].copy_from_slice(&value);
                return Ok(true);
            }
            0x80206910 => {
                let flags = u16::from_ne_bytes(req[16..18].try_into().unwrap()) as u32;
                set_link(current, None, Some(flags & 1 != 0))?;
                current.flags = (current.flags & !0x41) | (flags & 1) | if flags & 1 != 0 { 0x40 } else { 0 };
                if flags & 1 == 0 {
                    remove_routes(current);
                    current.routes = 0;
                }
            }
            0x80206934 => {
                let mtu = u32::from_ne_bytes(req[16..20].try_into().unwrap());
                if !(576..=65535).contains(&mtu) {
                    return Err(d::EINVAL_);
                }
                set_link(current, Some(mtu), None)?;
                current.mtu = mtu;
            }
            0x8020690c | 0x8020690e | 0x80206916 | 0x8040691a | 0x80206919 => {
                let old = *current;
                let mut next = old;
                match cmd {
                    0x8020690c | 0x8040691a => {
                        if req[17] != 2 || req[16] < 8 {
                            return Err(d::EINVAL_);
                        }
                        next.addr = u32::from_ne_bytes(req[20..24].try_into().unwrap());
                        if next.addr == 0 {
                            return Err(d::EINVAL_);
                        }
                        if next.mask == 0 {
                            next.mask = u32::MAX;
                        }
                        if cmd == 0x8040691a {
                            next.peer = u32::from_ne_bytes(req[36..40].try_into().unwrap());
                            next.mask = u32::from_ne_bytes(req[52..56].try_into().unwrap());
                        }
                    }
                    0x8020690e => next.peer = u32::from_ne_bytes(req[20..24].try_into().unwrap()),
                    0x80206916 => next.mask = u32::from_ne_bytes(req[20..24].try_into().unwrap()),
                    _ => {
                        next.addr = 0;
                        next.peer = 0;
                        next.mask = 0;
                    }
                }
                if prefix(&next.mask.to_ne_bytes()).is_none() {
                    return Err(d::EINVAL_);
                }
                if old.addr != 0 {
                    address_change(&old, libc::AF_INET as u8, false)?;
                }
                if next.addr != 0 {
                    if let Err(e) = address_change(&next, libc::AF_INET as u8, true) {
                        if old.addr != 0 {
                            let _ = address_change(&old, libc::AF_INET as u8, true);
                        }
                        return Err(e);
                    }
                }
                *current = next;
            }
            0x8120690c | 0x8080691a | 0x81206919 => {
                let old = *current;
                let mut next = old;
                if cmd == 0x81206919 {
                    next.addr6 = [0; 16];
                    next.prefix6 = 0;
                } else {
                    if req[17] != 30 || req[16] < 24 {
                        return Err(d::EINVAL_);
                    }
                    next.addr6.copy_from_slice(&req[24..40]);
                    next.prefix6 = if cmd == 0x8080691a { prefix(&req[80..96]).ok_or(d::EINVAL_)? } else { 128 };
                }
                if old.addr6 != [0; 16] {
                    address_change(&old, libc::AF_INET6 as u8, false)?;
                }
                if next.addr6 != [0; 16] {
                    if let Err(e) = address_change(&next, libc::AF_INET6 as u8, true) {
                        if old.addr6 != [0; 16] {
                            let _ = address_change(&old, libc::AF_INET6 as u8, true);
                        }
                        return Err(e);
                    }
                }
                *current = next;
            }
            _ => return Err(d::ENOTSUP_),
        }
        Ok(false)
    })
    .unwrap_or(Err(d::ENXIO_));
    Some(match result {
        Ok(true) if !crate::bsd_sysctl::copy_out(arg, req.as_ptr().cast(), len) => Sys::fail(d::EFAULT_),
        Ok(_) => Sys::ok(0),
        Err(e) => Sys::fail(e),
    })
}

pub(crate) fn sockopt(fd: c_int, level: c_int, opt: c_int, addr: u64, len: u64, get: bool) -> Option<Sys> {
    if level != 2 && !(level == 0xffff && opt == 0x1008 && get) {
        return None;
    }
    let cookie = socket_cookie(fd)?;
    let (info, pending) = with_state(|s| {
        (
            s.slots.iter().copied().find(|i| i.index != 0 && i.cookie == cookie),
            s.pending.iter().copied().find(|p| p.cookie == cookie),
        )
    })?;
    if info.is_none() && pending.is_none() {
        return None;
    }
    let result = (|| -> Result<(), c_int> {
        let mut cap = len as u32;
        if get && !crate::bsd_sysctl::copy_in(ptr::from_mut(&mut cap).cast(), len, 4) {
            return Err(d::EFAULT_);
        }
        if get {
            let mut out = [0u8; 16];
            let n = if level == 0xffff {
                out[..4].copy_from_slice(&2u32.to_ne_bytes()); // Darwin SOCK_DGRAM
                4
            } else {
                match opt {
                    1 => {
                        out[..4].copy_from_slice(
                            &info.map(|i| i.external_flags).or(pending.map(|p| p.flags)).unwrap_or(0).to_ne_bytes(),
                        );
                        4
                    }
                    2 => {
                        let i = info.ok_or(d::EINVAL_)?;
                        out.copy_from_slice(&i.name);
                        name_len(&i.name) + 1
                    }
                    3 => {
                        out[..4].copy_from_slice(&(info.is_some_and(|i| i.ext_stats) as u32).to_ne_bytes());
                        4
                    }
                    16 => {
                        out[..4].copy_from_slice(
                            &info.map(|i| i.max_pending).or(pending.map(|p| p.max_pending)).unwrap_or(1).to_ne_bytes(),
                        );
                        4
                    }
                    _ => return Err(d::ENOPROTOOPT_),
                }
            };
            if cap < n as u32 || (level == 2 && opt != 2 && cap != 4) {
                return Err(d::err(libc::EMSGSIZE));
            }
            if !crate::bsd_sysctl::copy_out(addr, out.as_ptr().cast(), n)
                || !crate::bsd_sysctl::copy_out(len, ptr::from_ref(&(n as u32)).cast(), 4)
            {
                return Err(d::EFAULT_);
            }
            return Ok(());
        }
        if matches!(opt, 1 | 3 | 15) && crate::proc::cred_copy().euid != 0 {
            return Err(d::EPERM_);
        }
        if matches!(opt, 4 | 5) {
            if cap < 24 {
                return Err(d::EINVAL_);
            }
            let mut stats = [0u64; 3];
            if !crate::bsd_sysctl::copy_in(stats.as_mut_ptr().cast(), addr, 24) {
                return Err(d::EFAULT_);
            }
            return with_state(|s| {
                let i = s.slots.iter_mut().find(|i| i.index != 0 && i.cookie == cookie).ok_or(d::EINVAL_)?;
                if !i.ext_stats {
                    return Err(d::EINVAL_);
                }
                let dst = if opt == 4 { &mut i.stats_in } else { &mut i.stats_out };
                for (a, b) in dst.iter_mut().zip(stats) {
                    *a = a.wrapping_add(b);
                }
                Ok(())
            })
            .unwrap_or(Err(d::EINVAL_));
        }
        if opt == 15 {
            if cap > 15 {
                return Err(d::err(libc::EMSGSIZE));
            }
            let mut name = [0u8; 16];
            if cap != 0 && !crate::bsd_sysctl::copy_in(name.as_mut_ptr().cast(), addr, cap as usize) {
                return Err(d::EFAULT_);
            }
            if cap != 0 && !crate::bsd_if::interface_exists(&name[..name_len(&name)]) {
                return Err(d::ENXIO_);
            }
            return with_state(|s| {
                let i = s.slots.iter_mut().find(|i| i.index != 0 && i.cookie == cookie).ok_or(d::EINVAL_)?;
                i.delegate = name;
                Ok(())
            })
            .unwrap_or(Err(d::EINVAL_));
        }
        if !matches!(opt, 1 | 3 | 16) {
            return Err(d::ENOPROTOOPT_);
        }
        if cap != 4 {
            return Err(d::err(libc::EMSGSIZE));
        }
        let mut value = 0u32;
        if !crate::bsd_sysctl::copy_in(ptr::from_mut(&mut value).cast(), addr, 4) {
            return Err(d::EFAULT_);
        }
        with_state(|s| {
            let active = s.slots.iter_mut().find(|i| i.index != 0 && i.cookie == cookie);
            let pending = s.pending.iter_mut().find(|p| p.cookie == cookie);
            match opt {
                1 if active.is_none() => pending.ok_or(d::EINVAL_)?.flags = value,
                3 => active.ok_or(d::EINVAL_)?.ext_stats = value != 0,
                16 if value != 0 => {
                    if let Some(i) = active {
                        i.max_pending = value;
                    } else {
                        pending.ok_or(d::EINVAL_)?.max_pending = value;
                    }
                }
                _ => return Err(d::EINVAL_),
            }
            Ok(())
        })
        .unwrap_or(Err(d::EINVAL_))
    })();
    Some(match result {
        Ok(()) => Sys::ok(0),
        Err(e) => Sys::fail(e),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bound_tunnel_is_visible_without_a_global_route() {
        // SAFETY: boot uses the same empty shared state.
        let mut state: State = unsafe { zeroed() };
        let device = name_bytes("oiu42_0").unwrap();
        state.slots[0] = Interface { index: IFINDEX_BASE, linux_name: device, ..Default::default() };
        state.explicit_scope.store(true, Ordering::Release);
        assert_eq!(state.route_count.load(Ordering::Acquire), 0);
        assert_eq!(scoped_tunnel(&state, &device), Some(IFINDEX_BASE));
        assert_eq!(scoped_tunnel(&state, &[0; IFNAMSIZ]), None);
        assert!(state.explicit_scope.load(Ordering::Acquire));
        state.slots[0].index = 0;
        assert_eq!(scoped_tunnel(&state, &device), None);
        assert!(!state.explicit_scope.load(Ordering::Acquire));
    }

    #[test]
    fn only_the_guest_side_of_a_live_tunnel_takes_datagram_batches() {
        let mut pair = [-1; 2];
        // SAFETY: pair is writable; both descriptors are closed below.
        assert_eq!(unsafe { socketpair(AF_UNIX, libc::SOCK_SEQPACKET | libc::SOCK_CLOEXEC, 0, pair.as_mut_ptr()) }, 0);
        let [guest, pump] = pair.map(|fd| socket_cookie(fd).unwrap());
        let mut slots = [Interface::default(); SLOTS];
        assert!(!tunnel_cookie(&slots, guest));
        slots[3] = Interface { cookie: guest, owner_pid: 5, ..Default::default() };
        assert!(!tunnel_cookie(&slots, guest), "a reserved slot is not a tunnel yet");
        slots[3].index = IFINDEX_BASE + 3;
        assert!(tunnel_cookie(&slots, guest));
        assert!(!tunnel_cookie(&slots, pump));
        unsafe {
            close(pair[0]);
            close(pair[1]);
        }
    }

    #[test]
    fn tunnel_batches_drain_the_read_event_and_return_completed_prefixes() {
        use crate::bsd_net::tests::{isolated_necp_monitor, with_guest_page};
        use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};

        // The registry is process-wide. Install a synthetic live slot only in a fresh child.
        if !isolated_necp_monitor() {
            return;
        }
        init();
        let mut pair = [-1; 2];
        // SAFETY: socketpair initializes both fds on success, each owned exactly once.
        let [guest, pump] = unsafe {
            assert_eq!(socketpair(AF_UNIX, libc::SOCK_SEQPACKET | libc::SOCK_NONBLOCK, 0, pair.as_mut_ptr()), 0);
            pair.map(|fd| OwnedFd::from_raw_fd(fd))
        };
        let fd = guest.as_raw_fd();
        let peer = pump.as_raw_fd();
        let cookie = socket_cookie(fd).unwrap();
        with_state(|s| s.slots[0] = Interface { index: IFINDEX_BASE, cookie, ..Default::default() }).unwrap();
        // SAFETY: three headers, vectors and disjoint payloads fit within the guest page.
        with_guest_page(|page| unsafe {
            let header = |i: usize| page.cast::<DarwinMsghdrX>().add(i);
            let payload = |i: usize| page.add(512 + 16 * i);
            for i in 0..3 {
                let iov = page.add(256).cast::<iovec>().add(i);
                payload(i).write_bytes(10 + i as u8, i + 1);
                iov.write(iovec { iov_base: payload(i).cast(), iov_len: i + 1 });
                header(i).write(DarwinMsghdrX { header: DarwinMsghdr { iov, count: 1, ..zeroed() }, data_len: 99 });
            }
            let addr = page as u64;
            assert_eq!(send_datagrams(peer, addr, 1, 0), Sys::fail(d::EOPNOTSUPP_));
            (*header(2)).header.count = -1;
            assert_eq!(send_datagrams(fd, addr, 3, 0), Sys::ok(2));
            assert_eq!(((*header(0)).data_len, (*header(1)).data_len, (*header(2)).data_len), (1, 2, 99));
            (*header(2)).header.count = 1;
            for i in 0..2 {
                let mut buf = [0u8; 4];
                let n = libc::recv(peer, buf.as_mut_ptr().cast(), buf.len(), 0);
                assert_eq!(n, (i + 1) as isize);
                assert_eq!(&buf[..=i], &[10 + i as u8; 2][..=i]);
                payload(i).write_bytes(0, i + 1);
                (*header(i)).data_len = 99;
                assert_eq!(libc::send(peer, buf.as_ptr().cast(), i + 1, 0), n);
            }
            assert_eq!(receive_datagrams(fd, addr, 3, 0x80), Sys::ok(2));
            assert_eq!(((*header(0)).data_len, (*header(1)).data_len, (*header(2)).data_len), (1, 2, 99));
            assert_eq!((*payload(0), *payload(1), *payload(1).add(1)), (10, 11, 11));
            assert_eq!(receive_datagrams(fd, addr, 1, 0x80), Sys::fail(d::EAGAIN_));
            with_state(|s| s.slots[0] = Interface::default()).unwrap();
            assert_eq!(receive_datagrams(fd, addr, 1, 0x80), Sys::fail(d::EOPNOTSUPP_));
        });
    }

    #[test]
    fn child_discards_only_pump_side_descriptors() {
        use std::io::{Read, Write};
        use std::os::fd::IntoRawFd;
        use std::os::unix::net::UnixStream;
        let (mut guest, mut peer) = UnixStream::pair().unwrap();
        let (mut other, mut tun) = UnixStream::pair().unwrap();
        let mut inherited = vec![(tun.try_clone().unwrap().into_raw_fd(), peer.try_clone().unwrap().into_raw_fd())];
        close_pump_copies(&mut inherited);
        assert!(inherited.is_empty());
        peer.write_all(b"x").unwrap();
        tun.write_all(b"y").unwrap();
        drop((peer, tun));
        let mut byte = [0];
        guest.read_exact(&mut byte).unwrap();
        assert_eq!(byte, [b'x']);
        other.read_exact(&mut byte).unwrap();
        assert_eq!(byte, [b'y']);
        guest.set_nonblocking(true).unwrap();
        other.set_nonblocking(true).unwrap();
        assert_eq!(guest.read(&mut byte).unwrap(), 0);
        assert_eq!(other.read(&mut byte).unwrap(), 0);
    }

    #[test]
    fn dead_pump_releases_only_its_own_routes_and_reservations() {
        // SAFETY: the shared registry is zero initialized at boot.
        let mut state: State = unsafe { zeroed() };
        state.slots[0] = Interface { index: IFINDEX_BASE, owner_pid: 5, routes: 3, ..Default::default() };
        state.slots[1] = Interface { index: IFINDEX_BASE + 1, owner_pid: 7, ..Default::default() };
        state.slots[2].owner_pid = 5;
        state.guest_routes[0].index = IFINDEX_BASE;
        state.guest_routes[1].index = IFINDEX_BASE;
        state.guest_routes[2].index = IFINDEX_BASE + 1;
        state.guest_routes[3].index = bsd_if::IFINDEX_WIFI;
        state.route_count.store(3, Ordering::Relaxed);
        assert_eq!(retire_slot(&mut state, 0, 5).unwrap().routes, 3);
        assert_eq!(retire_slot(&mut state, 2, 5).unwrap().index, 0);
        assert_eq!(state.slots[2].owner_pid, 0);
        assert_eq!(state.route_count.load(Ordering::Acquire), 1);
        assert_eq!(state.guest_routes[2].index, IFINDEX_BASE + 1);
        assert_eq!(state.guest_routes[3].index, bsd_if::IFINDEX_WIFI);
        state.slots[0] = Interface { index: IFINDEX_BASE, owner_pid: 9, ..Default::default() };
        assert!(retire_slot(&mut state, 0, 5).is_none());
        assert_eq!(state.slots[0].owner_pid, 9);
        assert_eq!(state.route_generation, 1);
    }

    #[test]
    fn pump_stops_on_terminal_reads_and_applies_independent_backpressure() {
        assert_eq!(pump_events(0, 0), POLLIN);
        assert_eq!(pump_events(1, 0), 0);
        assert_eq!(pump_events(0, 1), POLLIN | libc::POLLOUT);
        assert_eq!(pump_events(1, 1), libc::POLLOUT);
        assert!(!terminal_read(5, || panic!("successful reads have no errno")));
        assert!(!terminal_read(-1, || libc::EINTR));
        assert!(!terminal_read(-1, || libc::EAGAIN));
        assert!(terminal_read(0, || libc::EAGAIN));
        assert!(terminal_read(-1, || libc::EIO));
        assert!(terminal_read(-1, || libc::ENODEV));
        assert!(terminal_read(-1, || libc::ECONNRESET));
    }

    #[test]
    fn necp_route_snapshot_only_includes_live_up_interfaces() {
        let empty: Interface = unsafe { zeroed() };
        let mut slots = [empty; SLOTS];
        slots[0].index = IFINDEX_BASE;
        slots[0].flags = 1;
        slots[0].addr = u32::from_ne_bytes([198, 18, 0, 1]);
        slots[1].index = IFINDEX_BASE + 1;
        slots[1].addr = u32::from_ne_bytes([198, 18, 0, 2]); // down
        slots[2].flags = 1;
        slots[2].addr = u32::from_ne_bytes([198, 18, 0, 3]); // no live interface
        slots[3].index = IFINDEX_BASE + 3;
        slots[3].flags = 1;
        slots[3].addr6 = [1; 16];
        let (families, generation, ipv4) = necp_route_snapshot(&slots, 42);
        assert_eq!(families, (1, 8));
        assert_eq!(generation, 42);
        assert_eq!(ipv4[0], slots[0].addr);
        assert!(ipv4[1..].iter().all(|&address| address == 0));
    }

    #[test]
    fn utun_identity_ioctls_use_own_type_and_delegated_functional_type() {
        let mut request = [0xffu8; 32];
        assert!(identity_ioctl(0xc020699f, &mut request, bsd_if::IFINDEX_WIFI));
        let words: Vec<u32> =
            request[16..28].chunks_exact(4).map(|w| u32::from_ne_bytes(w.try_into().unwrap())).collect();
        assert_eq!(words, [1, 17, 0]);
        for (delegate, expected) in [
            (0, 0),
            (bsd_if::IFINDEX_LO, 0),
            (bsd_if::IFINDEX_WIFI, 3),
            (bsd_if::IFINDEX_AWDL, 3),
            (bsd_if::IFINDEX_CELL, 5),
        ] {
            assert!(identity_ioctl(0xc02069ad, &mut request, delegate));
            assert_eq!(u32::from_ne_bytes(request[16..20].try_into().unwrap()), expected);
        }
        assert!(identity_ioctl(0xc02069d9, &mut request, 0));
        assert_eq!(u64::from_ne_bytes(request[16..24].try_into().unwrap()), 1);
        assert!(!identity_ioctl(0, &mut request, 0));
    }

    #[test]
    fn route_and_tunnel_setters_require_privilege_but_queries_do_not() {
        for op in 1..=3 {
            assert!(!route_change_allowed(op, false));
            assert!(route_change_allowed(op, true));
        }
        assert!(route_change_allowed(4, false)); // RTM_GET
        for set in [
            0x80206910, 0x80206934, 0x8020690c, 0x8020690e, 0x80206916, 0x8040691a, 0x80206919, 0x8120690c, 0x8080691a,
            0x81206919, 0xc02069df,
        ] {
            assert!(changes_interface(set));
        }
        for get in [0xc0206911, 0xc0206933, 0xc1206921, 0xc02069ce, 0xc020699d] {
            assert!(!changes_interface(get));
        }
    }

    #[test]
    fn vpn_interface_flag_requires_privilege_and_round_trips() {
        let mut interface: Interface = unsafe { zeroed() };
        let mut request = [0u8; 32];
        request[16] = 1;
        assert_eq!(vpn_flags_ioctl(&mut interface, 0xc02069df, &mut request, false), Err(d::EPERM_));
        assert!(!interface.is_vpn);
        vpn_flags_ioctl(&mut interface, 0xc02069df, &mut request, true).unwrap();
        request[16..20].fill(0);
        vpn_flags_ioctl(&mut interface, 0xc02069ce, &mut request, false).unwrap();
        assert_eq!(u32::from_ne_bytes(request[16..20].try_into().unwrap()), 0x0001_0000);
        request[16..20].fill(0);
        vpn_flags_ioctl(&mut interface, 0xc02069df, &mut request, true).unwrap();
        vpn_flags_ioctl(&mut interface, 0xc02069ce, &mut request, false).unwrap();
        assert_eq!(u32::from_ne_bytes(request[16..20].try_into().unwrap()), 0);
    }

    #[test]
    fn recognizes_tunnel_extension_executables() {
        assert!(tunnel_extension_path(
            b"/private/var/containers/Bundle/Application/A/Happ.app/PlugIns/Tunnel.appex/Tunnel\0"
        ));
        assert!(!tunnel_extension_path(b"/Applications/Tunnel.app/Tunnel\0"));
        assert!(!tunnel_extension_path(b"/Applications/Happ.app/PlugIns/Widget.appex/Widget\0"));
    }

    #[test]
    fn provider_needs_an_explicit_packet_tunnel_grant() {
        let key = "<key>com.apple.developer.networking.networkextension</key>";
        let grant = "<string>packet-tunnel-provider</string>";
        let other = "<string>app-proxy-provider</string>";
        assert!(packet_tunnel_entitlement(format!("{key}<array>{other}{grant}</array>").as_bytes()));
        assert!(!packet_tunnel_entitlement(format!("{key}<array>{other}</array>{grant}").as_bytes()));
        assert!(!packet_tunnel_entitlement(format!("<key>other</key>{grant}").as_bytes()));
        assert!(!packet_tunnel_entitlement(b""));
    }

    #[test]
    fn provider_ancestor_walk_finds_a_relocated_proxy_core() {
        use std::collections::HashMap;
        let mut procs: HashMap<i32, (i32, Vec<u8>)> = HashMap::new();
        // Xray runs from a data container: no ".appex" in its own path, but its
        // parent is the Tunnel extension.
        procs.insert(20, (19, b"/var/mobile/Containers/Data/Application/X/Documents/xray\0".to_vec()));
        procs.insert(
            19,
            (1, b"/private/var/containers/Bundle/Application/A/Happ.app/PlugIns/Tunnel.appex/Tunnel\0".to_vec()),
        );
        let mut table = procs.clone();
        let step = move |pid: i32| {
            let (ppid, path) = table.remove(&pid)?;
            let mut buf = [0u8; 512];
            buf[..path.len().min(512)].copy_from_slice(&path[..path.len().min(512)]);
            Some((ppid, buf))
        };
        assert!(ancestor_is_provider(20, step, tunnel_extension_path));
        // A process with no provider ancestor walks to the root and stops.
        let table: HashMap<i32, (i32, Vec<u8>)> =
            HashMap::from([(30, (31, b"/usr/sbin/mDNSResponder\0".to_vec())), (31, (1, b"/sbin/launchd\0".to_vec()))]);
        let step = move |pid: i32| {
            let (ppid, path) = table.get(&pid)?;
            let mut buf = [0u8; 512];
            buf[..path.len()].copy_from_slice(path);
            Some((*ppid, buf))
        };
        assert!(!ancestor_is_provider(30, step, tunnel_extension_path));
        // A parent cycle terminates instead of looping forever.
        let table: HashMap<i32, (i32, Vec<u8>)> =
            HashMap::from([(40, (41, b"/a\0".to_vec())), (41, (40, b"/b\0".to_vec()))]);
        let step = move |pid: i32| {
            let (ppid, path) = table.get(&pid)?;
            let mut buf = [0u8; 512];
            buf[..path.len()].copy_from_slice(path);
            Some((*ppid, buf))
        };
        assert!(!ancestor_is_provider(40, step, tunnel_extension_path));
    }

    #[test]
    #[ignore = "requires root and a Linux TUN device"]
    fn isolated_tunnel_routes_a_bound_socket() {
        struct Cleanup(Interface, c_int);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                remove_routes(&self.0);
                unsafe { close(self.1) };
            }
        }
        let name = format!("oitest{}", std::process::id());
        let mut i: Interface = unsafe { zeroed() };
        i.unit = 15;
        i.linux_name = name_bytes(&name).unwrap();
        i.addr = u32::from_ne_bytes([198, 18, 0, 1]);
        i.mask = u32::from_ne_bytes([255, 255, 0, 0]);
        let tun = open_tun(i.linux_name).unwrap();
        let mut cleanup = Cleanup(i, tun);
        set_link(&i, None, Some(true)).unwrap();
        address_change(&i, libc::AF_INET as u8, true).unwrap();
        cleanup.0.routes = 1;
        shm::init();
        init();
        i.index = IFINDEX_BASE;
        with_state(|s| s.slots[0] = i).unwrap();
        unsafe {
            let fd = socket(AF_INET, SOCK_DGRAM, 0);
            assert!(fd >= 0);
            let rc =
                setsockopt(fd, SOL_SOCKET, libc::SO_BINDTODEVICE, i.linux_name.as_ptr().cast(), (name.len() + 1) as _);
            assert_eq!(rc, 0);
            // A socket scoped by Darwin before connecting still needs its table.
            note_scope();
            assert!(!has_routes());
            assert_eq!(route_socket(fd, "192.0.2.1".parse().unwrap(), false), Ok(true));
            let mut dst: sockaddr_in = zeroed();
            dst.sin_family = AF_INET as _;
            dst.sin_port = 443u16.to_be();
            dst.sin_addr.s_addr = u32::from_ne_bytes([192, 0, 2, 1]);
            assert_eq!(libc::connect(fd, ptr::from_ref(&dst).cast(), size_of::<sockaddr_in>() as _), 0);
            let mut local: sockaddr_in = zeroed();
            let mut len = size_of::<sockaddr_in>() as socklen_t;
            assert_eq!(getsockname(fd, ptr::from_mut(&mut local).cast(), &mut len), 0);
            assert_eq!(local.sin_addr.s_addr, i.addr);
            close(fd);
        }
    }

    #[test]
    fn necp_tunnel_details_follow_link_and_scoped_defaults() {
        let mut tun = Interface {
            index: IFINDEX_BASE + 4,
            name: name_bytes("utun4").unwrap(),
            delegate: name_bytes("en0").unwrap(),
            mtu: 1380,
            flags: 0x8051,
            addr: 1,
            ..Default::default()
        };
        let info = tun.necp_details((true, true));
        assert_eq!(before_nul(&info.name), b"utun4");
        assert_eq!((info.index, info.generation, info.ty, info.mtu), (IFINDEX_BASE + 4, 1, 0, 1380));
        assert_eq!((info.delegate, info.flags), (bsd_if::IFINDEX_WIFI, 0x1200));
        tun.addr6 = [1; 16];
        assert_eq!(tun.necp_details((false, true)).flags, 0x2200);
        assert_eq!(tun.necp_details((true, true)).flags, 0x3200);
        tun.flags = 0;
        assert_eq!(tun.necp_details((true, true)).flags, 0);
    }

    #[test]
    fn guest_route_messages_and_longest_prefixes() {
        let mut packet = vec![0u8; 92];
        packet[12..16].copy_from_slice(&5u32.to_ne_bytes());
        packet.extend_from_slice(&[16, 2, 0, 0, 192, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        packet.extend_from_slice(&[8, 0, 0, 0, 255, 255, 255, 0]);
        let addresses = route_addresses(&packet).unwrap();
        assert_eq!(route_ip(addresses[0].unwrap()).unwrap().to_string(), "192.0.2.0");
        assert_eq!(route_prefix(addresses[2].unwrap(), 4), Some(24));
        let route = GuestRoute {
            index: IFINDEX_BASE,
            family: 4,
            prefix: 24,
            address: [192, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
        };
        assert!(route_matches(&route, "192.0.2.42".parse().unwrap()));
        assert!(!route_matches(&route, "192.0.3.42".parse().unwrap()));
        assert!(!route_matches(&route, "::1".parse().unwrap()));
        let default = GuestRoute { address: [0; 16], prefix: 0, ..route };
        let exception = GuestRoute { index: bsd_if::IFINDEX_WIFI, ..route };
        assert_eq!(select_tunnel(&[default, exception], "192.0.2.42".parse().unwrap()), None);
        assert_eq!(select_tunnel(&[default, exception], "192.0.3.42".parse().unwrap()), Some(IFINDEX_BASE));
        packet.pop();
        assert!(route_addresses(&packet).is_none());
    }

    #[test]
    fn changing_a_route_replaces_the_old_interface() {
        let empty = GuestRoute { index: 0, family: 0, prefix: 0, address: [0; 16] };
        let mut routes = [empty; 3];
        let tunnel = GuestRoute {
            index: IFINDEX_BASE,
            family: 4,
            prefix: 24,
            address: [192, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
        };
        let physical = GuestRoute { index: bsd_if::IFINDEX_WIFI, ..tunnel };
        update_guest_route(&mut routes, 1, tunnel).unwrap();
        update_guest_route(&mut routes, 3, physical).unwrap();
        let active: Vec<_> = routes.iter().filter(|r| r.index != 0).collect();
        assert_eq!(active.len(), 1);
        assert_eq!(active[0].index, bsd_if::IFINDEX_WIFI);
        assert!(route_matches(active[0], "192.0.2.1".parse().unwrap()));

        // An RTM_CHANGE with no interface leaves the route unchanged.
        update_guest_route(&mut routes, 3, GuestRoute { index: 0, ..physical }).unwrap();
        assert_eq!(routes.iter().filter(|r| r.index != 0).count(), 1);
        assert_eq!(routes[0].index, bsd_if::IFINDEX_WIFI);

        update_guest_route(&mut routes, 3, tunnel).unwrap();
        assert_eq!(routes.iter().filter(|r| r.index != 0).count(), 1);
        assert_eq!(routes[0].index, IFINDEX_BASE);
        update_guest_route(&mut routes, 2, physical).unwrap();
        assert_eq!(routes[0].index, IFINDEX_BASE);
        update_guest_route(&mut routes, 2, tunnel).unwrap();
        assert_eq!(routes.iter().filter(|r| r.index != 0).count(), 0);
    }

    #[test]
    fn validates_control_address_and_prefixes() {
        let mut sa = [0u8; 32];
        sa[0] = 32;
        sa[1] = 32;
        sa[2..4].copy_from_slice(&2u16.to_ne_bytes());
        sa[4..8].copy_from_slice(&CONTROL_ID.to_ne_bytes());
        sa[8..12].copy_from_slice(&3u32.to_ne_bytes());
        assert_eq!(requested_unit(&sa), Some(3));
        sa[4] ^= 1;
        assert_eq!(requested_unit(&sa), None);
        assert_eq!(prefix(&[255, 255, 255, 0]), Some(24));
        assert_eq!(prefix(&[255, 0, 255, 0]), None);
        assert_eq!(prefix(&[255; 16]), Some(128));
        assert_eq!(prefix(&[0; 16]), Some(0));
    }

    #[test]
    fn rules_are_scoped_to_private_interface_and_table() {
        let mut i: Interface = unsafe { zeroed() };
        i.unit = 15;
        i.linux_name = name_bytes("oiu123abc_f").unwrap();
        let rule = rule_message(&i, libc::AF_INET as u8);
        assert_eq!(&rule[..12], &[libc::AF_INET as u8, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0]);
        assert!(rule.windows(12).any(|w| w == b"oiu123abc_f\0"));
        assert!(rule.windows(4).any(|w| w == 43015u32.to_ne_bytes()));
        assert!(rule.windows(4).any(|w| w == 9990u32.to_ne_bytes()));
    }
}
