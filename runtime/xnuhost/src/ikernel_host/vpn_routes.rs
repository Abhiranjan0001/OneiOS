// SPDX-License-Identifier: MIT
//! Remove only iKernel's private, output-interface-scoped VPN routing rules.

use std::io;
use std::mem::size_of;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};

const PRIORITY: u32 = 9990;
const PROTOCOL: u8 = 99;
const TABLE_BASE: u32 = 43000;
const FIB_RULE_OIF_DETACHED: u32 = 0x10;

fn align4(n: usize) -> usize {
    (n + 3) & !3
}

// Match every selector installed by utun. In particular, never delete a
// generic rule merely because its priority or routing table happens to match.
fn owned_rule(body: &[u8]) -> bool {
    if body.len() < 12
        || !matches!(body[0] as i32, libc::AF_INET | libc::AF_INET6)
        || body[1..7] != [0; 6]
        || body[7] != 1
        // Linux sets this dump-only flag when a nonpersistent TUN goes
        // away. Leave a still-attached rule (including another guest's) alone.
        || body[8..12] != FIB_RULE_OIF_DETACHED.to_ne_bytes()
    {
        return false;
    }
    let (mut priority, mut table, mut protocol, mut name) = (None, None, None, None);
    let mut at = 12;
    while at < body.len() {
        if body.len() - at < 4 {
            return false;
        }
        let len = u16::from_ne_bytes(body[at..at + 2].try_into().unwrap()) as usize;
        let ty = u16::from_ne_bytes(body[at + 2..at + 4].try_into().unwrap());
        if len < 4 || len > body.len() - at {
            return false;
        }
        let value = &body[at + 4..at + len];
        match (ty, value.len()) {
            (6, 4) => priority = Some(u32::from_ne_bytes(value.try_into().unwrap())),
            (15, 4) => table = Some(u32::from_ne_bytes(value.try_into().unwrap())),
            (21, 1) => protocol = Some(value[0]),
            (17, _) => name = value.strip_suffix(&[0]),
            // The kernel may include these default rule attributes in dumps.
            (14, 4) if value == u32::MAX.to_ne_bytes() => (), // FRA_SUPPRESS_PREFIXLEN
            (13, 4) if value == u32::MAX.to_ne_bytes() => (), // FRA_SUPPRESS_IFGROUP
            _ => return false,
        }
        at += align4(len);
        if at > body.len() {
            return false;
        }
    }
    let Some(name) = name else { return false };
    let Some(rest) = name.strip_prefix(b"oiu") else { return false };
    let Some(separator) = rest.iter().position(|&b| b == b'_') else { return false };
    let pid = &rest[..separator];
    let unit = &rest[separator + 1..];
    if pid.is_empty() || pid.len() > 7 || !pid.iter().all(u8::is_ascii_hexdigit) || unit.len() != 1 {
        return false;
    }
    let Some(slot) = (unit[0] as char).to_digit(16) else { return false };
    priority == Some(PRIORITY) && protocol == Some(PROTOCOL) && table == Some(TABLE_BASE + slot)
}

fn socket() -> io::Result<OwnedFd> {
    // SAFETY: socket returns a new descriptor, owned here on success.
    let fd = unsafe { libc::socket(libc::AF_NETLINK, libc::SOCK_RAW | libc::SOCK_CLOEXEC, libc::NETLINK_ROUTE) };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the checked socket descriptor has no other owner.
    let fd = unsafe { OwnedFd::from_raw_fd(fd) };
    let timeout = libc::timeval { tv_sec: 1, tv_usec: 0 };
    // SAFETY: the descriptor is live and setsockopt copies the complete timeval during the call.
    if unsafe {
        libc::setsockopt(
            fd.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_RCVTIMEO,
            (&timeout as *const libc::timeval).cast(),
            size_of::<libc::timeval>() as _,
        )
    } != 0
    {
        return Err(io::Error::last_os_error());
    }
    Ok(fd)
}

fn request(fd: &OwnedFd, kind: u16, flags: u16, body: &[u8]) -> io::Result<()> {
    let mut msg = Vec::with_capacity(16 + body.len());
    msg.extend_from_slice(&((16 + body.len()) as u32).to_ne_bytes());
    msg.extend_from_slice(&kind.to_ne_bytes());
    msg.extend_from_slice(&(flags | 1).to_ne_bytes());
    msg.extend_from_slice(&1u32.to_ne_bytes());
    msg.extend_from_slice(&0u32.to_ne_bytes());
    msg.extend_from_slice(body);
    // SAFETY: all fields of sockaddr_nl are integers. Zero selects the kernel peer and no groups.
    let mut kernel: libc::sockaddr_nl = unsafe { std::mem::zeroed() };
    kernel.nl_family = libc::AF_NETLINK as _;
    // SAFETY: msg and kernel are readable for the given lengths and remain live until sendto returns.
    let n = unsafe {
        libc::sendto(
            fd.as_raw_fd(),
            msg.as_ptr().cast(),
            msg.len(),
            0,
            (&kernel as *const libc::sockaddr_nl).cast(),
            size_of::<libc::sockaddr_nl>() as _,
        )
    };
    if n < 0 {
        return Err(io::Error::last_os_error());
    }
    if n as usize != msg.len() {
        return Err(io::Error::new(io::ErrorKind::WriteZero, "short netlink request"));
    }
    Ok(())
}

fn receive(fd: &OwnedFd, buf: &mut [u8]) -> io::Result<usize> {
    // SAFETY: a zero bit pattern is valid for all sockaddr_nl fields, including its reserved padding.
    let mut sender: libc::sockaddr_nl = unsafe { std::mem::zeroed() };
    let mut len = size_of::<libc::sockaddr_nl>() as libc::socklen_t;
    // SAFETY: buf and sender are exclusive, writable buffers. MSG_TRUNC can report more bytes
    // than fit in buf, so the returned length is checked before the caller can use it.
    let n = unsafe {
        libc::recvfrom(
            fd.as_raw_fd(),
            buf.as_mut_ptr().cast(),
            buf.len(),
            libc::MSG_TRUNC,
            (&mut sender as *mut libc::sockaddr_nl).cast(),
            &mut len,
        )
    };
    if n < 0 {
        return Err(io::Error::last_os_error());
    }
    if n as usize > buf.len()
        || len as usize != size_of::<libc::sockaddr_nl>()
        || sender.nl_family != libc::AF_NETLINK as u16
        || sender.nl_pid != 0
    {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "invalid netlink reply"));
    }
    Ok(n as usize)
}

fn list_rules(family: u8) -> io::Result<Vec<Vec<u8>>> {
    let fd = socket()?;
    let mut hdr = [0; 12];
    hdr[0] = family;
    request(&fd, 34, 0x300, &hdr)?; // RTM_GETRULE | NLM_F_DUMP
    let mut rules = Vec::new();
    let mut buf = [0u8; 65536];
    loop {
        let n = receive(&fd, &mut buf)?;
        let mut at = 0;
        while at + 16 <= n {
            let len = u32::from_ne_bytes(buf[at..at + 4].try_into().unwrap()) as usize;
            let ty = u16::from_ne_bytes(buf[at + 4..at + 6].try_into().unwrap());
            let seq = u32::from_ne_bytes(buf[at + 8..at + 12].try_into().unwrap());
            if len < 16 || len > n - at || seq != 1 {
                return Err(io::Error::new(io::ErrorKind::InvalidData, "invalid rule dump"));
            }
            let body = &buf[at + 16..at + len];
            if ty == 3 {
                return Ok(rules);
            } // NLMSG_DONE
            if ty == 2 {
                return Err(io::Error::other("rule dump failed"));
            }
            if ty == 32 && body.first() == Some(&family) && owned_rule(body) {
                let mut request = body.to_vec();
                request[8..12].fill(0); // RTM_DELRULE takes the original selectors.
                rules.push(request);
            }
            at += align4(len);
        }
        if n == 0 {
            return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "empty rule dump"));
        }
    }
}

fn delete_rule(body: &[u8]) -> io::Result<()> {
    let fd = socket()?;
    request(&fd, 33, 4, body)?; // RTM_DELRULE | NLM_F_ACK
    let mut buf = [0u8; 4096];
    let n = receive(&fd, &mut buf)?;
    if n < 20
        || u16::from_ne_bytes(buf[4..6].try_into().unwrap()) != 2
        || u32::from_ne_bytes(buf[8..12].try_into().unwrap()) != 1
    {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "invalid rule deletion ACK"));
    }
    let status = i32::from_ne_bytes(buf[16..20].try_into().unwrap());
    if status == 0 {
        Ok(())
    } else if status < 0 {
        Err(io::Error::from_raw_os_error(-status))
    } else {
        Err(io::Error::new(io::ErrorKind::InvalidData, "invalid rule deletion status"))
    }
}

pub(super) fn cleanup() -> io::Result<usize> {
    let mut count = 0;
    for family in [libc::AF_INET as u8, libc::AF_INET6 as u8] {
        for rule in list_rules(family)? {
            match delete_rule(&rule) {
                Ok(()) => count += 1,
                Err(e) if e.raw_os_error() == Some(libc::ENOENT) => continue,
                Err(e) => return Err(e),
            }
        }
    }
    Ok(count)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule(name: &[u8], table: u32, protocol: u8, priority: u32) -> Vec<u8> {
        let mut b = vec![libc::AF_INET as u8, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0];
        b[8..12].copy_from_slice(&FIB_RULE_OIF_DETACHED.to_ne_bytes());
        let mut attr = |ty: u16, v: &[u8]| {
            b.extend_from_slice(&((v.len() + 4) as u16).to_ne_bytes());
            b.extend_from_slice(&ty.to_ne_bytes());
            b.extend_from_slice(v);
            while b.len() % 4 != 0 {
                b.push(0);
            }
        };
        attr(6, &priority.to_ne_bytes());
        attr(15, &table.to_ne_bytes());
        attr(17, name);
        attr(21, &[protocol]);
        b
    }

    #[test]
    fn cleanup_skips_live_and_unrelated_rules_in_both_families() {
        for family in [libc::AF_INET, libc::AF_INET6] {
            let mut r = rule(b"oiu123abc_f\0", 43015, 99, 9990);
            r[0] = family as u8;
            assert!(owned_rule(&r));
            for flags in [0u32, 0x08, 0x12] {
                r[8..12].copy_from_slice(&flags.to_ne_bytes());
                assert!(!owned_rule(&r));
            }
        }
    }

    #[test]
    fn removes_only_tagged_private_rules() {
        let r = rule(b"oiu123abc_f\0", 43015, 99, 9990);
        assert!(owned_rule(&r));
        assert!(!owned_rule(&rule(b"wlan0\0", 43015, 99, 9990)));
        assert!(!owned_rule(&rule(b"oiu123abc_f\0", 43014, 99, 9990)));
        assert!(!owned_rule(&rule(b"oiu123abc_f\0", 43015, 98, 9990)));
        assert!(!owned_rule(&rule(b"oiu123abc_f\0", 43015, 99, 9991)));
        assert!(!owned_rule(&r[..r.len() - 1]));
    }
}
