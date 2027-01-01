// SPDX-License-Identifier: MIT
//! The children's output into xnuhost.log, and the lines that say a link is up.
//!
//! ikernel listens on the panel link once backboardd opens the framebuffer and on the audio link once audiomxd opens
//! the speaker, and says so: `ikernel: panel link on 127.0.0.1:27042`, `ikernel: audio link on 127.0.0.1:27043` (the
//! C reference's text, which the Rust port keeps one to one). A process that serves a link again (backboardd
//! restarted) says it again. The GPU host says `gpu-host: listening on SOCKET`. xnuhost connects when it reads the
//! line: no connect is retried on a timer.

use std::io::{self, BufRead, BufReader};
use std::net::SocketAddr;
use std::os::fd::{AsRawFd, OwnedFd};

/// A line that says a link listens.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    Panel(SocketAddr),
    Audio(SocketAddr),
    /// `ikernel: volume link on PATH` (when audiomxd opens the speaker's volume device)
    Volume(String),
    GpuHost,
    Compute {
        pid: i32,
        at_ns: u64,
    },
}

/// The event a line says, if any.
pub fn parse(line: &str) -> Option<Event> {
    let addr = |rest: &str| rest.split_whitespace().next()?.parse::<SocketAddr>().ok();
    if let Some(rest) = line.strip_prefix("ikernel: panel link on ") {
        return addr(rest).map(Event::Panel);
    }
    if let Some(rest) = line.strip_prefix("ikernel: audio link on ") {
        return addr(rest).map(Event::Audio);
    }
    if let Some(rest) = line.strip_prefix("ikernel: volume link on ") {
        let p = rest.trim();
        return (p.starts_with('/') && !p.contains(' ')).then(|| Event::Volume(p.to_owned()));
    }
    if line.starts_with("gpu-host: listening on ") {
        return Some(Event::GpuHost);
    }
    None
}

// The guest has a separate log pipe. Only the GPU child's stream can carry work
// notifications. Never turn a PID from a log into a direct scheduling operation.
fn compute_event(who: &str, line: &str) -> Option<Event> {
    if who != "gpu-host" {
        return None;
    }
    let (pid, at_ns) = line.strip_prefix("gpu-host: compute demand ")?.split_once(' ')?;
    if !pid.bytes().chain(at_ns.bytes()).all(|b| b.is_ascii_digit()) {
        return None;
    }
    let pid = pid.parse().ok()?;
    let at_ns = at_ns.parse().ok()?;
    (pid > 0 && at_ns > 0).then_some(Event::Compute { pid, at_ns })
}

/// The longest line logged whole; a longer one is cut (iOS's processes write to the same pipe).
const LINE_MAX: usize = 2048;

// Reims emits its cumulative counters once per minute in a line longer than
// both the child log and host log limits. Keep a bounded, numeric summary of
// the memory paths, including counts beyond the first truncated KiB.
fn gpu_memory_counts(line: &[u8]) -> Option<String> {
    use std::fmt::Write;
    const MARKER: &str = "reims-vgpu: degradation counts: ";
    const KEYS: [&str; 14] = [
        "rt-imports",
        "rt-imports-pointer",
        "rt-imports-dma-buf",
        "rt-imports-dma-bufs",
        "rt-imports-copied",
        "rt-imports-read-only",
        "rt-imports-dma-buf-and-pointer-refused",
        "rt-imports-from-files-dma-buf-refused",
        "rt-imports-from-files-no-dma-buf",
        "rt-copied-writable-compared-bytes",
        "rt-copied-back-bytes",
        "rt-copied-in-bytes",
        "rt-copied-writable-merge-ns",
        "rt-copied-writable-sync-ns",
    ];
    let (stamp, counts) = std::str::from_utf8(line).ok()?.split_once(MARKER)?;
    if stamp.len() > 48 {
        return None;
    }
    let mut result = String::new();
    let mut seen = [false; KEYS.len()];
    for item in counts.split(", ") {
        let Some((key, n)) = item.split_once(' ') else { continue };
        let Some(i) = KEYS.iter().position(|k| *k == key) else { continue };
        if !seen[i] && n.bytes().all(|b| b.is_ascii_digit()) {
            if let Ok(n) = n.parse::<u64>() {
                write!(result, " {key}={n}").ok()?;
                seen[i] = true;
            }
        }
    }
    (!result.is_empty()).then_some(result)
}

pub type Log = BufReader<std::fs::File>;

pub fn reader(fd: OwnedFd) -> Log {
    BufReader::with_capacity(64 << 10, std::fs::File::from(fd))
}

/// Reads `fd` until the child and its descendants close it: each line to the log (prefixed `who` unless it already
/// names its program), each event to `on_event`. Runs on its own thread.
pub fn follow(mut reader: Log, who: &'static str, on_event: impl Fn(Event)) {
    let mut buf = Vec::with_capacity(256);
    loop {
        buf.clear();
        match reader.read_until(b'\n', &mut buf) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        while buf.last().is_some_and(|b| *b == b'\n' || *b == b'\r') {
            buf.pop();
        }
        if who == "gpu-host" && (buf.starts_with(b"20") || buf.starts_with(b"reims-vgpu:")) {
            if let Some(counts) = gpu_memory_counts(&buf) {
                xh_core::logi!("gpu-host: memory totals:{}", counts);
            }
        }
        buf.truncate(LINE_MAX);
        let line = String::from_utf8_lossy(&buf);
        if line.starts_with(who) || line.starts_with("gpu-host:") || line.starts_with("ikernel:") {
            xh_core::logi!("{}", line);
        } else {
            xh_core::logi!("{}: {}", who, line);
        }
        if let Some(e) = parse(&line).or_else(|| compute_event(who, &line)) {
            on_event(e);
        }
    }
}

/// Keep the same reader for follow(): one pipe read may contain the banner and later messages.
/// Poll only before filling an empty buffer so even an unterminated line cannot bypass the deadline.
pub fn wait_for(reader: &mut Log, timeout_ms: u64, wanted: &str) -> io::Result<()> {
    let deadline = xh_core::time::monotonic_ms() + timeout_ms;
    let mut pending = Vec::new();
    loop {
        let left = deadline.saturating_sub(xh_core::time::monotonic_ms());
        if left == 0 {
            return Err(io::ErrorKind::TimedOut.into());
        }
        if reader.buffer().is_empty() {
            let mut p = libc::pollfd { fd: reader.get_ref().as_raw_fd(), events: libc::POLLIN, revents: 0 };
            // SAFETY: one valid pollfd.
            let r = unsafe { libc::poll(&mut p, 1, left.min(i32::MAX as u64) as i32) };
            if r < 0 {
                let err = io::Error::last_os_error();
                if err.kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                return Err(err);
            }
            if r == 0 {
                return Err(io::ErrorKind::TimedOut.into());
            }
        }
        let chunk = match reader.fill_buf() {
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            other => other?,
        };
        if chunk.is_empty() {
            if !pending.is_empty() {
                xh_core::logi!("{}", String::from_utf8_lossy(&pending));
            }
            return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "log closed before readiness"));
        }
        let end = chunk.iter().position(|&b| b == b'\n');
        let len = end.unwrap_or(chunk.len());
        pending.extend_from_slice(&chunk[..len.min(LINE_MAX - pending.len())]);
        reader.consume(len + usize::from(end.is_some()));
        if end.is_some() {
            let line = String::from_utf8_lossy(&pending);
            xh_core::logi!("{}", line);
            if line.trim_end_matches('\r') == wanted {
                return Ok(());
            }
            pending.clear();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cumulative_gpu_totals_survive_truncation_without_forwarding_arbitrary_text() {
        let line = format!(
            "2027-01-01T08:35:26.894667Z reims-vgpu: degradation counts: {} 1, rt-imports-copied 4, rt-imports-copied 5, rt-imports-pointer -1, rt-imports 2 trailing, rt-copied-back-bytes 83",
            "x".repeat(LINE_MAX)
        );
        assert_eq!(gpu_memory_counts(line.as_bytes()).as_deref(), Some(" rt-imports-copied=4 rt-copied-back-bytes=83"));
        assert!(gpu_memory_counts(b"reims-vgpu: degradation counts: some-other-key 5").is_none());
        assert!(gpu_memory_counts(b"rt-imports 5").is_none());
    }

    #[test]
    fn work_notifications_only_from_the_gpu_child_and_only_as_a_complete_record() {
        let line = "gpu-host: compute demand 82 1300000004";
        assert_eq!(compute_event("gpu-host", line), Some(Event::Compute { pid: 82, at_ns: 1300000004 }));
        assert_eq!(compute_event("ikernel", line), None);
        for rest in ["0 4", "-4 7", "6 0", "6 +7", "8 7 extra", "7 7.5", "4  7", "2147483648 1"] {
            assert_eq!(compute_event("gpu-host", &format!("gpu-host: compute demand {rest}")), None);
        }
    }

    #[test]
    fn link_lines() {
        assert_eq!(
            parse("ikernel: panel link on 127.0.0.1:27042"),
            Some(Event::Panel("127.0.0.1:27042".parse().unwrap()))
        );
        assert_eq!(
            parse("ikernel: audio link on 127.0.0.1:27043"),
            Some(Event::Audio("127.0.0.1:27043".parse().unwrap()))
        );
        assert_eq!(parse("gpu-host: listening on @oneios-ikernel-gpu"), Some(Event::GpuHost));
        assert_eq!(parse("ikernel: volume link on /img/volume.sock"), Some(Event::Volume("/img/volume.sock".into())));
        assert_eq!(parse("ikernel: volume link on relative"), None);
        assert_eq!(parse("ikernel: panel link: cannot listen on 127.0.0.1:27042: errno 98"), None);
        assert_eq!(parse("ikernel: panel link on nowhere"), None);
        assert_eq!(parse("launchd: hello"), None);
    }

    #[test]
    fn wait_for_a_line_then_the_rest_stays() {
        let (r, w) = {
            let mut fds = [0; 2];
            // SAFETY: a test pipe.
            assert_eq!(unsafe { libc::pipe(fds.as_mut_ptr()) }, 0);
            use std::os::fd::FromRawFd;
            // SAFETY: fresh descriptors.
            unsafe { (OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])) }
        };
        let text = b"gpu-host: listening on @wrong\ngpu-host: listening on @x\nafter\npartial";
        // SAFETY: writes to our pipe.
        unsafe { libc::write(w.as_raw_fd(), text.as_ptr().cast(), text.len()) };
        let mut log = reader(r);
        wait_for(&mut log, 1000, "gpu-host: listening on @x").unwrap();
        wait_for(&mut log, 1000, "after").unwrap();
        assert_eq!(wait_for(&mut log, 10, "partial").unwrap_err().kind(), io::ErrorKind::TimedOut);
        drop(w);
        assert_eq!(wait_for(&mut log, 1000, "ready").unwrap_err().kind(), io::ErrorKind::UnexpectedEof);
    }
}
