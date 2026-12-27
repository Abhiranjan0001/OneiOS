// SPDX-License-Identifier: GPL-3.0-or-later

//! Darwin sendfile(2), adapted from tiann/iDroid d270df72.

use super::*;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::time::{Duration, Instant};

/// Keep an open file description alive across guest signal delivery and descriptor reuse.
struct Held {
    fd: OwnedFd,
    number: c_int,
    stat: libc::stat,
}

impl Held {
    fn new(number: c_int) -> Result<Self, c_int> {
        // SAFETY: F_DUPFD_CLOEXEC creates a new descriptor that this object owns.
        unsafe {
            let raw = fcntl(number, F_DUPFD_CLOEXEC, 3);
            if raw < 0 {
                return Err(d::err(errno()));
            }
            let fd = OwnedFd::from_raw_fd(raw);
            let mut stat = zeroed();
            if fstat(raw, &mut stat) != 0 {
                return Err(d::err(errno()));
            }
            Ok(Self { fd, number, stat })
        }
    }

    fn current(&self) -> bool {
        // SAFETY: fstat fills only the local record. Data always goes through the held descriptor.
        unsafe {
            let mut now = zeroed::<libc::stat>();
            fstat(self.number, &mut now) == 0 && now.st_dev == self.stat.st_dev && now.st_ino == self.stat.st_ino
        }
    }
}

struct Sender<'a> {
    ctx: &'a Ctx,
    source: Held,
    destination: Held,
    timeout: Option<Duration>,
    blocking: bool,
    sent: i64,
}

impl Sender<'_> {
    fn check(&self) -> Result<(), c_int> {
        if signals::thread_ending() {
            return Err(d::EINTR_);
        }
        if !self.source.current() || !self.destination.current() {
            return Err(d::EBADF_);
        }
        Ok(())
    }

    fn push(&mut self, mut vectors: &mut [iovec]) -> Result<(), c_int> {
        let fd = self.destination.fd.as_raw_fd();
        let mut stalled = Instant::now();
        while !vectors.is_empty() {
            self.check()?;
            if vectors[0].iov_len == 0 {
                vectors = &mut vectors[1..];
                continue;
            }
            // SAFETY: the iovecs remain live through sendmsg. Payloads are either a
            // private read buffer or guest ranges accessed only by the host kernel.
            let written = unsafe {
                let mut msg = zeroed::<msghdr>();
                msg.msg_iov = vectors.as_mut_ptr();
                msg.msg_iovlen = vectors.len() as _;
                sendmsg(fd, &msg, MSG_NOSIGNAL | MSG_DONTWAIT)
            };
            if written > 0 {
                self.sent += written as i64;
                stalled = Instant::now();
                let mut rest = written as usize;
                while rest > 0 {
                    let step = rest.min(vectors[0].iov_len);
                    vectors[0].iov_len -= step;
                    vectors[0].iov_base = vectors[0].iov_base.wrapping_byte_add(step);
                    rest -= step;
                    if vectors[0].iov_len == 0 {
                        vectors = &mut vectors[1..];
                    }
                }
                continue;
            }
            if written == 0 {
                return Err(d::EPIPE_);
            }
            let e = errno();
            if e == EINTR {
                continue;
            }
            if e != EAGAIN || !self.blocking {
                return Err(d::err(e));
            }
            // Wake for either socket room or a guest signal. Bound each wait so a
            // close on another thread cannot strand an in-flight transfer.
            let wait = match self.timeout {
                None => 100,
                Some(limit) => {
                    let left = limit.saturating_sub(stalled.elapsed());
                    if left.is_zero() {
                        return Err(d::EAGAIN_);
                    }
                    left.as_millis().clamp(1, 100) as c_int
                }
            };
            let mut room = [pollfd { fd, events: POLLOUT, revents: 0 }];
            let th = self.ctx.th;
            // SAFETY: th is either null or the active thread's context.
            let mask = unsafe { th.as_ref() }.map_or(0, |th| th.guest_sigmask);
            if signals::guest_masked_poll(th, mask, &mut room, wait) < 0 {
                if errno() != EINTR {
                    return Err(d::err(errno()));
                }
                if signals::thread_ending() || (!th.is_null() && signals::guest_signal_has_pending(th)) {
                    return Err(d::EINTR_);
                }
            }
        }
        Ok(())
    }

    fn body(&mut self, offset: i64, limit: i64) -> Result<(), c_int> {
        let mut remaining = self.source.stat.st_size.saturating_sub(offset);
        if limit != 0 {
            remaining = remaining.min(limit.saturating_sub(self.sent));
        }
        if remaining <= 0 {
            return Ok(());
        }
        let mut data = vec![0u8; remaining.min(64 * 1024) as usize];
        let mut pos = offset;
        while remaining > 0 {
            self.check()?;
            let want = data.len().min(remaining as usize);
            // SAFETY: the private buffer is at least want bytes. pread leaves the original offset untouched.
            let n = unsafe { pread(self.source.fd.as_raw_fd(), data.as_mut_ptr().cast(), want, pos) };
            if n < 0 {
                return Err(d::err(errno()));
            }
            if n == 0 {
                break;
            }
            self.push(&mut [iovec { iov_base: data.as_mut_ptr().cast(), iov_len: n as usize }])?;
            pos += n as i64;
            remaining -= n as i64;
        }
        Ok(())
    }
}

fn send(ctx: &Ctx, a: &[u64], sent: &mut i64) -> Result<(), c_int> {
    let input = a[0] as c_int;
    let output = a[1] as c_int;
    let offset = a[2] as i64;
    // Verify the target before holding the input, whose duplicate could take an unused target number.
    let open = unsafe { fcntl(output, F_GETFD) } >= 0;
    let mut source = Held::new(input)?;
    let src = source.fd.as_raw_fd();
    if is_pipe_or_socket(src, &source.stat) {
        return Err(d::ENOTSUP_);
    }
    if unsafe { fcntl(src, F_GETFL) } & O_ACCMODE == O_WRONLY {
        return Err(d::EBADF_);
    }
    if source.stat.st_mode & S_IFMT != S_IFREG || fd_is_disk(src, &mut source.stat, None) {
        return Err(d::ENOTSUP_);
    }
    if !open {
        return Err(d::EBADF_);
    }
    if torch::is_inherited_writable(output) {
        return Err(d::EPERM_);
    }
    let destination = Held::new(output)?;
    let dst = destination.fd.as_raw_fd();
    if bsd_net::get_socket_int(dst, SO_TYPE).ok_or_else(|| d::err(errno()))? != SOCK_STREAM {
        return Err(d::EINVAL_);
    }
    // SAFETY: socket calls below write only to local buffers of the stated sizes.
    let (blocking, timeout) = unsafe {
        let mut peer = zeroed::<sockaddr_storage>();
        let mut len = size_of_val(&peer) as socklen_t;
        if getpeername(dst, ptr::from_mut(&mut peer).cast(), &mut len) < 0 {
            return Err(d::err(errno()));
        }
        let mut tv = zeroed::<timeval>();
        len = size_of_val(&tv) as socklen_t;
        getsockopt(dst, SOL_SOCKET, SO_SNDTIMEO, ptr::from_mut(&mut tv).cast(), &mut len);
        let delay = Duration::from_secs(tv.tv_sec as u64) + Duration::from_micros(tv.tv_usec as u64);
        (fcntl(dst, F_GETFL) & O_NONBLOCK == 0, (!delay.is_zero()).then_some(delay))
    };
    if offset < 0 || a[3] == 0 || a[5] as c_int != 0 {
        return Err(d::EINVAL_);
    }
    bsd_net::policy_check_connected(output)?;
    let mut limit = 0i64;
    if !bsd_sysctl::copy_in(ptr::from_mut(&mut limit).cast(), a[3], 8) {
        return Err(d::EFAULT_);
    }
    // sf_hdtr on Darwin arm64 is two pointer/count pairs, each padded to 16 bytes.
    let mut parts = [0u64; 4];
    if a[4] != 0 && !bsd_sysctl::copy_in(parts.as_mut_ptr().cast(), a[4], size_of_val(&parts)) {
        return Err(d::EFAULT_);
    }
    let mut sender = Sender { ctx, source, destination, timeout, blocking, sent: 0 };
    let mut body_sent = 0;
    let result = (|| {
        if parts[0] != 0 {
            sender.push(&mut guest_iovecs(parts[0], parts[1] as c_int)?)?;
        }
        let before = sender.sent;
        let body = sender.body(offset, limit);
        body_sent = sender.sent - before;
        body?;
        if parts[2] != 0 {
            let before = sender.sent;
            match sender.push(&mut guest_iovecs(parts[2], parts[3] as c_int)?) {
                Err(d::EAGAIN_ | d::EINTR_) if sender.sent > before && !signals::thread_ending() => (),
                other => other?,
            }
        }
        Ok(())
    })();
    *sent = sender.sent;
    if body_sent > 0 {
        transfer(src, false, Sys::ok(body_sent as u64), 0, 0);
    }
    if *sent > 0 {
        transfer(dst, true, Sys::ok(*sent as u64), 0, 0);
    }
    result
}

pub(super) fn call(ctx: &Ctx, a: &[u64]) -> Sys {
    let mut sent = 0;
    let result = send(ctx, a, &mut sent);
    // XNU reports the completed count even on failure and ignores a final copyout fault.
    if a[3] != 0 {
        bsd_sysctl::copy_out(a[3], ptr::from_ref(&sent).cast(), 8);
    }
    match result {
        Ok(()) => Sys::ok(0),
        Err(e) => Sys::fail(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Seek, Write};
    use std::os::unix::net::UnixStream;

    fn fixture() -> (std::fs::File, UnixStream, UnixStream, u64) {
        let fd = unsafe { syscall(SYS_memfd_create, c"sendfile".as_ptr(), 1u32) } as c_int;
        assert!(fd >= 0);
        let mut file = unsafe { std::fs::File::from_raw_fd(fd) };
        file.write_all(b"abcdef").unwrap();
        let (tx, rx) = UnixStream::pair().unwrap();
        rx.set_nonblocking(true).unwrap();
        (file, tx, rx, vm::test_guest_page())
    }

    #[test]
    fn sendfile_headers_count_against_limit_and_trailer_faults_preserve_progress() {
        let (file, tx, mut rx, page) = fixture();
        let ctx = Ctx { uc: ptr::null_mut(), th: ptr::null_mut() };
        let mut data = [0u8; 16];
        let parts = [page + 128, 2, page + 160, 1];
        let args = [file.as_raw_fd() as u64, tx.as_raw_fd() as u64, 1, page, page + 64, 0];
        let run = |h, t| {
            let vectors = [page + 256, 1, h, 1, t, 1];
            let mut count = 4i64;
            assert!(bsd_sysctl::copy_out(page, ptr::from_ref(&count).cast(), 8));
            assert!(bsd_sysctl::copy_out(page + 64, parts.as_ptr().cast(), 32));
            assert!(bsd_sysctl::copy_out(page + 128, vectors.as_ptr().cast(), 48));
            assert!(bsd_sysctl::copy_out(page + 256, b"[]!".as_ptr().cast(), 3));
            let r = call(&ctx, &args);
            assert!(bsd_sysctl::copy_in(ptr::from_mut(&mut count).cast(), page, 8));
            (r.err, count)
        };
        assert_eq!(run(1, page + 258), (d::EFAULT_, 0));
        assert_eq!(rx.read(&mut data).unwrap_err().kind(), std::io::ErrorKind::WouldBlock);
        assert_eq!(run(page + 257, page + 258), (0, 5));
        assert_eq!(rx.read(&mut data).unwrap(), 5);
        assert_eq!(&data[..5], b"[]bc!");
        assert_eq!(run(page + 257, 1), (d::EFAULT_, 4));
        assert_eq!(rx.read(&mut data).unwrap(), 4);
        assert_eq!(&data[..4], b"[]bc");
    }

    #[test]
    fn sendfile_nonblocking_progress_is_reported_to_guest() {
        let (file, tx, _rx, page) = fixture();
        tx.set_nonblocking(true).unwrap();
        file.set_len(16 * 1024 * 1024).unwrap();
        let ctx = Ctx { uc: ptr::null_mut(), th: ptr::null_mut() };
        let args = [file.as_raw_fd() as u64, tx.as_raw_fd() as u64, 0, page, 0, 0];
        assert_eq!(call(&ctx, &args), Sys::fail(d::EAGAIN_));
        let mut count = 0i64;
        assert!(bsd_sysctl::copy_in(ptr::from_mut(&mut count).cast(), page, 8));
        assert!((1..16 * 1024 * 1024).contains(&count));
    }

    #[test]
    fn sends_a_bounded_range_without_moving_the_source() {
        let (mut file, tx, mut rx, page) = fixture();
        let mut ctx = Ctx { uc: ptr::null_mut(), th: ptr::null_mut() };
        let mut args = [file.as_raw_fd() as u64, tx.as_raw_fd() as u64, 2, page, 0, 0];
        let mut limit = 3i64;
        assert!(bsd_sysctl::copy_out(page, ptr::from_ref(&limit).cast(), 8));
        assert_eq!(bsd(&mut ctx, B_sendfile, &args), Sys::ok(0));
        let mut data = [0u8; 8];
        assert_eq!(rx.read(&mut data).unwrap(), 3);
        assert_eq!(&data[..3], b"cde");
        assert_eq!(file.stream_position().unwrap(), 6);
        args[2] = u64::MAX;
        assert_eq!(bsd(&mut ctx, B_sendfile, &args), Sys::fail(d::EINVAL_));
        assert!(bsd_sysctl::copy_in(ptr::from_mut(&mut limit).cast(), page, 8));
        assert_eq!(limit, 0);
        args[2] = 0;
        args[3] = 1;
        assert_eq!(bsd(&mut ctx, B_sendfile, &args), Sys::fail(d::EFAULT_));
        args[0] = tx.as_raw_fd() as u64;
        assert_eq!(bsd(&mut ctx, B_sendfile, &args), Sys::fail(d::ENOTSUP_));
    }
}
