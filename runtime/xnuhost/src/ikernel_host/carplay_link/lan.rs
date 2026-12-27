// SPDX-License-Identifier: MIT
//! Host-side OCPL LAN socket scoping, route lifecycle, and generational relay table for [`super::CarPlayServer`].
//!
//! Ensures every outbound CarPlay LAN TCP/UDP socket is bound to the configured Wi-Fi interface *before* `connect(2)`
//! or `send_to(2)` with zero fallback to unintended uplinks, retires active sockets on route replacement, revocation,
//! teardown, or client disconnect, and isolates per-client ownership and poll readiness across stream-ID reuse.

use std::collections::{HashMap, VecDeque};
use std::ffi::CString;
use std::io;
use std::mem::{size_of, MaybeUninit};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV4, SocketAddrV6, TcpStream, UdpSocket};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::time::{Duration, Instant};

use super::{RouteRegistration, CLIENT_TX_QUEUE_MAX, MAX_TCP_RELAYS};

pub(super) const TCP_CONNECT_TIMEOUT: Duration = Duration::from_millis(1200);

pub(super) type ClientId = u64;
pub(super) type RelayGen = u64;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(super) struct StreamKey {
    pub owner: ClientId,
    pub stream_id: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ActiveRoute {
    pub owner: ClientId,
    pub reg: RouteRegistration,
}

pub(super) struct TcpRelay {
    pub gen: RelayGen,
    pub key: StreamKey,
    pub stream: TcpStream,
    pub tx_buf: VecDeque<Vec<u8>>,
    pub tx_offset: usize,
}

pub(super) struct UdpRelay {
    pub gen: RelayGen,
    pub owner: ClientId,
    pub socket: UdpSocket,
    pub target: SocketAddr,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct PolledTcp {
    pub key: StreamKey,
    pub gen: RelayGen,
    pub slot: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct PolledUdp {
    pub owner: ClientId,
    pub gen: RelayGen,
    pub slot: usize,
}

pub(super) fn resolve_ifindex(ifname: &str) -> u32 {
    if ifname.is_empty() {
        return 0;
    }
    let Ok(c) = CString::new(ifname) else { return 0 };
    // SAFETY: `c` is a valid NUL-terminated interface name.
    unsafe { libc::if_nametoindex(c.as_ptr()) }
}

/// Resolves the mandatory Linux interface name and index for `addr` with no fallback to default routes.
pub(super) fn select_iface(ifname: &str, addr: IpAddr, allow_loopback: bool) -> io::Result<(String, u32)> {
    if addr.is_loopback() {
        if !allow_loopback {
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, "loopback target not permitted"));
        }
        let idx = resolve_ifindex("lo");
        if idx == 0 {
            return Err(io::Error::from_raw_os_error(libc::ENODEV));
        }
        return Ok(("lo".to_owned(), idx));
    }
    if ifname.is_empty() || ifname.contains('\0') {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "CarPlay LAN interface not configured"));
    }
    let idx = resolve_ifindex(ifname);
    if idx == 0 {
        return Err(io::Error::from_raw_os_error(libc::ENODEV));
    }
    Ok((ifname.to_owned(), idx))
}

/// Binds an unconnected socket to `ifname` / `ifindex` before any `connect(2)`, `bind(2)`, or `send_to(2)`.
///
/// Uses `SO_BINDTODEVICE` on both TCP and UDP (Linux `IP_UNICAST_IF`/`IPV6_UNICAST_IF` return `EOPNOTSUPP` on
/// `SOCK_STREAM` and `EINVAL` on loopback devices, whereas `SO_BINDTODEVICE` binds `sk_bound_dev_if` for both
/// outbound route selection and inbound delivery across IPv4/IPv6 TCP and UDP). Every failure is returned to the
/// caller; no fallback to an unscoped socket is permitted.
pub(super) fn scope_socket_to_iface(fd: RawFd, ifname: &str, ifindex: u32) -> io::Result<()> {
    if ifname.is_empty() || ifindex == 0 {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "missing interface for CarPlay socket"));
    }
    let c_ifname = CString::new(ifname).map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "bad ifname"))?;
    let bytes = c_ifname.as_bytes_with_nul();
    // SAFETY: `bytes` is a NUL-terminated Linux interface name valid for the duration of setsockopt.
    let rc = unsafe {
        libc::setsockopt(
            fd,
            libc::SOL_SOCKET,
            libc::SO_BINDTODEVICE,
            bytes.as_ptr().cast(),
            bytes.len() as libc::socklen_t,
        )
    };
    if rc != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

fn is_ipv6_link_local(v6: Ipv6Addr) -> bool {
    (v6.segments()[0] & 0xffc0) == 0xfe80
}

pub(super) fn scoped_target(addr: IpAddr, port: u16, ifindex: u32) -> SocketAddr {
    match addr {
        IpAddr::V4(v4) => SocketAddr::V4(SocketAddrV4::new(v4, port)),
        IpAddr::V6(v6) => {
            let scope = if is_ipv6_link_local(v6) { ifindex } else { 0 };
            SocketAddr::V6(SocketAddrV6::new(v6, port, 0, scope))
        }
    }
}

/// Opens a nonblocking TCP stream scoped to the selected interface *before* `connect(2)`.
///
/// Waits for connection completion via `poll(2)` up to `timeout`, aborting immediately if `stop_fd` becomes readable
/// (without draining `stop_fd`, so the outer session loop exits cleanly).
pub(super) fn open_scoped_tcp(
    addr: IpAddr,
    port: u16,
    ifname: &str,
    allow_loopback: bool,
    timeout: Duration,
    stop_fd: RawFd,
) -> io::Result<TcpStream> {
    if port == 0 || addr.is_unspecified() || addr.is_multicast() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "disallowed CarPlay TCP target"));
    }
    let (iface, ifindex) = select_iface(ifname, addr, allow_loopback)?;
    let domain = match addr {
        IpAddr::V4(_) => libc::AF_INET,
        IpAddr::V6(_) => libc::AF_INET6,
    };
    // SAFETY: creating a new nonblocking CLOEXEC TCP socket owned immediately by `OwnedFd`.
    let raw = unsafe { libc::socket(domain, libc::SOCK_STREAM | libc::SOCK_NONBLOCK | libc::SOCK_CLOEXEC, 0) };
    if raw < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: `raw` is a fresh valid file descriptor.
    let sock = unsafe { OwnedFd::from_raw_fd(raw) };

    // Scope the socket BEFORE `connect(2)` so the SYN packet can never escape on another interface.
    scope_socket_to_iface(sock.as_raw_fd(), &iface, ifindex)?;

    let one: libc::c_int = 1;
    // SAFETY: setting `TCP_NODELAY` on a valid TCP descriptor.
    unsafe {
        let _ = libc::setsockopt(
            sock.as_raw_fd(),
            libc::IPPROTO_TCP,
            libc::TCP_NODELAY,
            (&one as *const libc::c_int).cast(),
            size_of::<libc::c_int>() as libc::socklen_t,
        );
    }

    let connect_rc = match addr {
        IpAddr::V4(v4) => {
            // SAFETY: zero-initializing and populating a standard `sockaddr_in`.
            let mut sa: libc::sockaddr_in = unsafe { MaybeUninit::zeroed().assume_init() };
            sa.sin_family = libc::AF_INET as libc::sa_family_t;
            sa.sin_port = port.to_be();
            sa.sin_addr = libc::in_addr { s_addr: u32::from_ne_bytes(v4.octets()) };
            // SAFETY: nonblocking connect on valid descriptor and sockaddr_in.
            unsafe {
                libc::connect(
                    sock.as_raw_fd(),
                    (&sa as *const libc::sockaddr_in).cast(),
                    size_of::<libc::sockaddr_in>() as libc::socklen_t,
                )
            }
        }
        IpAddr::V6(v6) => {
            // SAFETY: zero-initializing and populating a standard `sockaddr_in6`.
            let mut sa: libc::sockaddr_in6 = unsafe { MaybeUninit::zeroed().assume_init() };
            sa.sin6_family = libc::AF_INET6 as libc::sa_family_t;
            sa.sin6_port = port.to_be();
            sa.sin6_addr = libc::in6_addr { s6_addr: v6.octets() };
            if is_ipv6_link_local(v6) {
                sa.sin6_scope_id = ifindex;
            }
            // SAFETY: nonblocking connect on valid descriptor and sockaddr_in6.
            unsafe {
                libc::connect(
                    sock.as_raw_fd(),
                    (&sa as *const libc::sockaddr_in6).cast(),
                    size_of::<libc::sockaddr_in6>() as libc::socklen_t,
                )
            }
        }
    };

    if connect_rc != 0 {
        let err = io::Error::last_os_error();
        if err.raw_os_error() != Some(libc::EINPROGRESS) {
            return Err(err);
        }
        wait_connect(sock.as_raw_fd(), stop_fd, timeout)?;
    }

    Ok(TcpStream::from(sock))
}

fn wait_connect(sock_fd: RawFd, stop_fd: RawFd, timeout: Duration) -> io::Result<()> {
    let deadline = Instant::now() + timeout;
    loop {
        let now = Instant::now();
        if now >= deadline {
            return Err(io::Error::new(io::ErrorKind::TimedOut, "CarPlay TCP connect timed out"));
        }
        let rem_ms = deadline.saturating_duration_since(now).as_millis().clamp(1, i32::MAX as u128) as libc::c_int;
        let mut pfds = [
            libc::pollfd { fd: sock_fd, events: libc::POLLOUT, revents: 0 },
            libc::pollfd { fd: stop_fd, events: libc::POLLIN, revents: 0 },
        ];
        let nfds = if stop_fd >= 0 { 2 } else { 1 };
        // SAFETY: polling valid socket descriptor (and optional stop eventfd) until writable or deadline.
        let rc = unsafe { libc::poll(pfds.as_mut_ptr(), nfds, rem_ms) };
        if rc < 0 {
            let err = io::Error::last_os_error();
            if err.kind() == io::ErrorKind::Interrupted {
                continue;
            }
            return Err(err);
        }
        if rc == 0 {
            return Err(io::Error::new(io::ErrorKind::TimedOut, "CarPlay TCP connect timed out"));
        }
        if nfds == 2 && pfds[1].revents != 0 {
            return Err(io::Error::new(io::ErrorKind::Interrupted, "CarPlay server stopping"));
        }
        if pfds[0].revents != 0 {
            let mut so_err: libc::c_int = 0;
            let mut len = size_of::<libc::c_int>() as libc::socklen_t;
            // SAFETY: querying `SO_ERROR` on valid socket descriptor.
            let grc = unsafe {
                libc::getsockopt(
                    sock_fd,
                    libc::SOL_SOCKET,
                    libc::SO_ERROR,
                    (&mut so_err as *mut libc::c_int).cast(),
                    &mut len,
                )
            };
            if grc != 0 {
                return Err(io::Error::last_os_error());
            }
            if so_err != 0 {
                return Err(io::Error::from_raw_os_error(so_err));
            }
            return Ok(());
        }
    }
}

/// Opens a nonblocking UDP socket scoped to the selected interface *before* `bind(2)` and any `send_to(2)`.
pub(super) fn open_scoped_udp(
    addr: IpAddr,
    port: u16,
    ifname: &str,
    allow_loopback: bool,
) -> io::Result<(UdpSocket, SocketAddr)> {
    if port == 0 || addr.is_unspecified() || addr.is_multicast() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "disallowed CarPlay UDP target"));
    }
    let (iface, ifindex) = select_iface(ifname, addr, allow_loopback)?;
    let domain = match addr {
        IpAddr::V4(_) => libc::AF_INET,
        IpAddr::V6(_) => libc::AF_INET6,
    };
    // SAFETY: creating a new nonblocking CLOEXEC UDP socket owned immediately by `OwnedFd`.
    let raw = unsafe { libc::socket(domain, libc::SOCK_DGRAM | libc::SOCK_NONBLOCK | libc::SOCK_CLOEXEC, 0) };
    if raw < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: `raw` is a fresh valid file descriptor.
    let sock = unsafe { OwnedFd::from_raw_fd(raw) };

    // Scope the socket BEFORE binding or sending any datagram.
    scope_socket_to_iface(sock.as_raw_fd(), &iface, ifindex)?;

    let bind_rc = match addr {
        IpAddr::V4(_) => {
            // SAFETY: zero-initializing `sockaddr_in` for ephemeral bind on `0.0.0.0:0`.
            let mut sa: libc::sockaddr_in = unsafe { MaybeUninit::zeroed().assume_init() };
            sa.sin_family = libc::AF_INET as libc::sa_family_t;
            sa.sin_addr = libc::in_addr { s_addr: u32::from_ne_bytes(Ipv4Addr::UNSPECIFIED.octets()) };
            // SAFETY: binding valid UDP socket to ephemeral local port.
            unsafe {
                libc::bind(
                    sock.as_raw_fd(),
                    (&sa as *const libc::sockaddr_in).cast(),
                    size_of::<libc::sockaddr_in>() as libc::socklen_t,
                )
            }
        }
        IpAddr::V6(_) => {
            // SAFETY: zero-initializing `sockaddr_in6` for ephemeral bind on `[::]:0`.
            let mut sa: libc::sockaddr_in6 = unsafe { MaybeUninit::zeroed().assume_init() };
            sa.sin6_family = libc::AF_INET6 as libc::sa_family_t;
            sa.sin6_addr = libc::in6_addr { s6_addr: Ipv6Addr::UNSPECIFIED.octets() };
            // SAFETY: binding valid UDP socket to ephemeral local port.
            unsafe {
                libc::bind(
                    sock.as_raw_fd(),
                    (&sa as *const libc::sockaddr_in6).cast(),
                    size_of::<libc::sockaddr_in6>() as libc::socklen_t,
                )
            }
        }
    };
    if bind_rc != 0 {
        return Err(io::Error::last_os_error());
    }

    Ok((UdpSocket::from(sock), scoped_target(addr, port, ifindex)))
}

/// Manages active OCPL LAN route state and per-client TCP/UDP relays with monotonic generation tokens.
pub(super) struct LanRelayTable {
    next_gen: RelayGen,
    route: Option<ActiveRoute>,
    tcp: HashMap<StreamKey, TcpRelay>,
    udp: HashMap<ClientId, UdpRelay>,
}

impl LanRelayTable {
    pub(super) fn new() -> Self {
        Self { next_gen: 1, route: None, tcp: HashMap::new(), udp: HashMap::new() }
    }

    fn alloc_gen(&mut self) -> RelayGen {
        let g = self.next_gen;
        self.next_gen = self.next_gen.wrapping_add(1).max(1);
        g
    }

    pub(super) fn active_route(&self) -> Option<ActiveRoute> {
        self.route
    }

    /// Replaces or revokes the active route, retiring all open TCP and UDP relays so stale sockets never outlive
    /// route changes. Returns `(route_active, retired_tcp_keys)` sorted deterministically.
    pub(super) fn apply_route(
        &mut self,
        owner: ClientId,
        reg: RouteRegistration,
        allow_loopback: bool,
    ) -> (bool, Vec<StreamKey>) {
        let retired = self.retire_relays();
        if reg.active && reg.is_permitted(allow_loopback) {
            self.route = Some(ActiveRoute { owner, reg });
            (true, retired)
        } else {
            self.route = None;
            (false, retired)
        }
    }

    /// Clears route and retires every open TCP and UDP relay.
    pub(super) fn teardown_all(&mut self) -> Vec<StreamKey> {
        self.route = None;
        self.retire_relays()
    }

    /// Retires all relays owned by `client_id`. If `client_id` owned the active route, revokes the route and retires
    /// all remaining relays owned by surviving clients, returning `(route_revoked, surviving_retired_tcp)`.
    pub(super) fn retire_client(&mut self, client_id: ClientId) -> (bool, Vec<StreamKey>) {
        self.tcp.retain(|k, _| k.owner != client_id);
        self.udp.remove(&client_id);
        if self.route.is_some_and(|r| r.owner == client_id) {
            self.route = None;
            let other_retired = self.retire_relays();
            return (true, other_retired);
        }
        (false, Vec::new())
    }

    fn retire_relays(&mut self) -> Vec<StreamKey> {
        let mut keys: Vec<StreamKey> = self.tcp.keys().copied().collect();
        keys.sort_unstable();
        self.tcp.clear();
        self.udp.clear();
        keys
    }

    /// Opens a scoped TCP relay for `(owner, stream_id)`. Any existing relay with the same `(owner, stream_id)` is
    /// retired first so stream-ID reuse gets a fresh generation token and never collides with another client's stream.
    pub(super) fn open_tcp(
        &mut self,
        owner: ClientId,
        stream_id: u32,
        ifname: &str,
        allow_loopback: bool,
        stop_fd: RawFd,
    ) -> io::Result<()> {
        let key = StreamKey { owner, stream_id };
        self.tcp.remove(&key);
        let Some(active) = self.route.filter(|r| r.reg.active && r.reg.is_permitted(allow_loopback)) else {
            return Err(io::Error::new(io::ErrorKind::NotConnected, "no active CarPlay route"));
        };
        if self.tcp.len() >= MAX_TCP_RELAYS {
            return Err(io::Error::other("CarPlay TCP relay limit reached"));
        }
        let stream =
            open_scoped_tcp(active.reg.addr, active.reg.port, ifname, allow_loopback, TCP_CONNECT_TIMEOUT, stop_fd)?;
        let gen = self.alloc_gen();
        self.tcp.insert(key, TcpRelay { gen, key, stream, tx_buf: VecDeque::new(), tx_offset: 0 });
        Ok(())
    }

    pub(super) fn queue_tcp_data(&mut self, owner: ClientId, stream_id: u32, data: &[u8]) {
        if let Some(relay) = self.tcp.get_mut(&StreamKey { owner, stream_id }) {
            if relay.tx_buf.len() < CLIENT_TX_QUEUE_MAX {
                relay.tx_buf.push_back(data.to_vec());
            }
        }
    }

    pub(super) fn close_tcp(&mut self, owner: ClientId, stream_id: u32) -> bool {
        self.tcp.remove(&StreamKey { owner, stream_id }).is_some()
    }

    pub(super) fn send_udp(
        &mut self,
        owner: ClientId,
        payload: &[u8],
        ifname: &str,
        allow_loopback: bool,
    ) -> io::Result<usize> {
        let Some(active) = self.route.filter(|r| r.reg.active && r.reg.is_permitted(allow_loopback)) else {
            return Err(io::Error::new(io::ErrorKind::NotConnected, "no active CarPlay route"));
        };
        let needs_open =
            self.udp.get(&owner).is_none_or(|r| r.target.ip() != active.reg.addr || r.target.port() != active.reg.port);
        if needs_open {
            self.udp.remove(&owner);
            let (socket, target) = open_scoped_udp(active.reg.addr, active.reg.port, ifname, allow_loopback)?;
            let gen = self.alloc_gen();
            self.udp.insert(owner, UdpRelay { gen, owner, socket, target });
        }
        let relay = self.udp.get(&owner).expect("UDP relay just inserted");
        relay.socket.send_to(payload, relay.target)
    }

    pub(super) fn push_pollfds(&self, pfds: &mut Vec<libc::pollfd>) -> (Vec<PolledTcp>, Vec<PolledUdp>) {
        let mut polled_tcp = Vec::with_capacity(self.tcp.len());
        for (&key, relay) in &self.tcp {
            let mut ev = libc::POLLIN;
            if !relay.tx_buf.is_empty() {
                ev |= libc::POLLOUT;
            }
            let slot = pfds.len();
            pfds.push(libc::pollfd { fd: relay.stream.as_raw_fd(), events: ev, revents: 0 });
            polled_tcp.push(PolledTcp { key, gen: relay.gen, slot });
        }
        let mut polled_udp = Vec::with_capacity(self.udp.len());
        for (&owner, relay) in &self.udp {
            let slot = pfds.len();
            pfds.push(libc::pollfd { fd: relay.socket.as_raw_fd(), events: libc::POLLIN, revents: 0 });
            polled_udp.push(PolledUdp { owner, gen: relay.gen, slot });
        }
        (polled_tcp, polled_udp)
    }

    /// Returns a mutable reference to a TCP relay only if its generation matches the polled snapshot.
    pub(super) fn tcp_for_poll_mut(&mut self, polled: PolledTcp) -> Option<&mut TcpRelay> {
        self.tcp.get_mut(&polled.key).filter(|r| r.gen == polled.gen)
    }

    /// Removes a TCP relay only if its generation still matches `gen`.
    pub(super) fn remove_tcp_if_gen(&mut self, key: StreamKey, gen: RelayGen) -> bool {
        if self.tcp.get(&key).is_some_and(|r| r.gen == gen) {
            self.tcp.remove(&key);
            true
        } else {
            false
        }
    }

    /// Returns a UDP relay only if its generation matches the polled snapshot.
    pub(super) fn udp_for_poll(&self, polled: PolledUdp) -> Option<&UdpRelay> {
        self.udp.get(&polled.owner).filter(|r| r.gen == polled.gen)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    fn socket_bound_device(fd: RawFd) -> String {
        let mut buf = [0u8; 32];
        let mut len = buf.len() as libc::socklen_t;
        // SAFETY: querying `SO_BINDTODEVICE` into a local byte buffer.
        let rc =
            unsafe { libc::getsockopt(fd, libc::SOL_SOCKET, libc::SO_BINDTODEVICE, buf.as_mut_ptr().cast(), &mut len) };
        assert_eq!(rc, 0, "getsockopt(SO_BINDTODEVICE) failed: {}", io::Error::last_os_error());
        let nul = buf[..len as usize].iter().position(|&b| b == 0).unwrap_or(len as usize);
        String::from_utf8_lossy(&buf[..nul]).into_owned()
    }

    #[test]
    fn scope_rejects_missing_or_disallowed_interfaces_before_connect_or_send() {
        let lan = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 1));
        assert!(select_iface("", lan, false).is_err());
        assert!(select_iface("oneios_missing_if0", lan, false).is_err());
        assert!(select_iface("wlan0\0bad", lan, false).is_err());
        assert!(select_iface("wlan0", IpAddr::V4(Ipv4Addr::LOCALHOST), false).is_err());

        let err = open_scoped_tcp(lan, 7000, "oneios_missing_if0", false, Duration::from_millis(50), -1).unwrap_err();
        assert_eq!(err.raw_os_error(), Some(libc::ENODEV));
        let err = open_scoped_udp(lan, 7000, "oneios_missing_if0", false).unwrap_err();
        assert_eq!(err.raw_os_error(), Some(libc::ENODEV));

        let err = open_scoped_tcp(lan, 7000, "", false, Duration::from_millis(50), -1).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
        let err = open_scoped_udp(lan, 7000, "", false).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
    }

    #[test]
    fn loopback_tcp_and_udp_bind_interface_before_connect_and_send() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            let mut b = [0u8; 4];
            s.read_exact(&mut b).unwrap();
            s.write_all(&b).unwrap();
        });

        let mut tcp = open_scoped_tcp(IpAddr::V4(Ipv4Addr::LOCALHOST), port, "wlan0", true, TCP_CONNECT_TIMEOUT, -1)
            .expect("loopback scoped TCP connect");
        assert_eq!(socket_bound_device(tcp.as_raw_fd()), "lo");
        tcp.set_nonblocking(false).unwrap();
        tcp.write_all(b"ping").unwrap();
        let mut resp = [0u8; 4];
        tcp.read_exact(&mut resp).unwrap();
        assert_eq!(&resp, b"ping");
        server.join().unwrap();

        let (udp, target) =
            open_scoped_udp(IpAddr::V4(Ipv4Addr::LOCALHOST), 9, "wlan0", true).expect("loopback scoped UDP open");
        assert_eq!(socket_bound_device(udp.as_raw_fd()), "lo");
        assert_eq!(target, SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 9));
    }

    #[test]
    fn stale_poll_tokens_ignore_reused_stream_ids_and_isolate_client_ownership() {
        let l1 = TcpListener::bind("127.0.0.1:0").unwrap();
        let l2 = TcpListener::bind("127.0.0.1:0").unwrap();
        let p1 = l1.local_addr().unwrap().port();
        let p2 = l2.local_addr().unwrap().port();

        let mut table = LanRelayTable::new();
        let r1 = RouteRegistration { addr: IpAddr::V4(Ipv4Addr::LOCALHOST), port: p1, iface_index: 1, active: true };
        assert_eq!(table.apply_route(1, r1, true), (true, vec![]));

        // Both clients open stream_id = 7 independently; Client 2 cannot close Client 1's stream 7.
        table.open_tcp(1, 7, "lo", true, -1).unwrap();
        let (_s1a, _) = l1.accept().unwrap();
        table.open_tcp(2, 7, "lo", true, -1).unwrap();
        let (_s1b, _) = l1.accept().unwrap();

        let mut pfds = Vec::new();
        let (polled_tcp, _) = table.push_pollfds(&mut pfds);
        let old_c1 = polled_tcp.iter().copied().find(|p| p.key == StreamKey { owner: 1, stream_id: 7 }).unwrap();
        let old_c2 = polled_tcp.iter().copied().find(|p| p.key == StreamKey { owner: 2, stream_id: 7 }).unwrap();

        assert!(table.close_tcp(2, 7));
        assert!(table.tcp_for_poll_mut(old_c2).is_none());
        assert!(table.tcp_for_poll_mut(old_c1).is_some(), "Client 2 close must not affect Client 1");

        // Client 1 reuses stream_id = 7 in the same poll cycle -> old generation token is stale.
        table.open_tcp(1, 7, "lo", true, -1).unwrap();
        let (_s1c, _) = l1.accept().unwrap();
        assert!(table.tcp_for_poll_mut(old_c1).is_none(), "stale poll token must not match reused stream_id");
        assert!(!table.remove_tcp_if_gen(old_c1.key, old_c1.gen));

        // Active route replacement retires all existing TCP and UDP relays.
        let r2 = RouteRegistration { addr: IpAddr::V4(Ipv4Addr::LOCALHOST), port: p2, iface_index: 1, active: true };
        let (active, retired) = table.apply_route(1, r2, true);
        assert!(active);
        assert_eq!(retired, vec![StreamKey { owner: 1, stream_id: 7 }]);
        assert!(table.tcp.is_empty());
        assert!(table.udp.is_empty());

        // New TCP relay connects to the replacement route.
        table.open_tcp(1, 7, "lo", true, -1).unwrap();
        let (_s2, _) = l2.accept().unwrap();
        // Route owner disconnect revokes route and retires all relays.
        let (revoked, _) = table.retire_client(1);
        assert!(revoked);
        assert!(table.active_route().is_none());
        assert!(table.tcp.is_empty());
    }
}
