// SPDX-License-Identifier: MIT
//! Who sent the SIGKILL that ended a child of the session (#551). waitpid says only "signal 9"; the sender is not in
//! it. The two killers outside the session are the kernel's OOM killer (it writes `Out of memory: Killed process PID`
//! / `oom-kill:...,pid=PID,...` to the kernel's log before the signal) and lmkd (it kills only the processes
//! system_server registered with it, which in a takeover is none of ours). Inside the session nothing of ours sends
//! SIGKILL to the GPU host or launchd before the end (`supervisor::kill_all` runs after the wait returns; ikernel
//! kills only its guests' host pids; the GPU host is CFS-only with RLIMIT_RTTIME unbounded, realtime.rs).
//!
//! So on a SIGKILL end xnuhost reads the kernel's log once, at once (the ring is overwritten within minutes and the
//! watcher's dmesg tail came too late on 0.1.114), and logs one line naming the killer, or saying no OOM-killer line
//! names the pid, with the host's MemAvailable and memory pressure. Cheap: only on that end, never per frame.

use std::io::Read;
use std::os::fd::{FromRawFd, OwnedFd};

/// Kernel log records read at most (a 1 MiB ring holds about 10000).
const MAX_RECORDS: usize = 20000;

/// Whether a kernel log message is the OOM killer's about `pid`.
pub fn names_oom_kill(msg: &str, pid: libc::pid_t) -> bool {
    let killed = format!("Killed process {pid} (");
    let task = format!(",pid={pid},");
    let reaped = format!("reaped process {pid} (");
    msg.contains(&killed) || (msg.contains("oom-kill:") && msg.contains(&task)) || msg.contains(&reaped)
}

/// The message of a `/dev/kmsg` record ("6,1234,5678,-;text"), or the line itself when it has no prefix.
fn kmsg_text(record: &str) -> &str {
    let line = record.lines().next().unwrap_or("");
    line.split_once(';').map_or(line, |(_, text)| text)
}

/// From kernel log records, the OOM killer's lines about `pid` (the last three, in order).
pub fn oom_lines<'a>(records: impl IntoIterator<Item = &'a str>, pid: libc::pid_t) -> Vec<String> {
    let mut out: Vec<String> =
        records.into_iter().map(kmsg_text).filter(|m| names_oom_kill(m, pid)).map(|m| m.trim().to_owned()).collect();
    let skip = out.len().saturating_sub(3);
    out.drain(..skip);
    out
}

/// The line xnuhost logs for a SIGKILL end of `what` (pid `pid`), from the OOM lines found (None: the kernel's log
/// could not be read) and the host's memory as text.
pub fn verdict(what: &str, pid: libc::pid_t, found: Option<&[String]>, memory: &str) -> String {
    match found {
        Some([]) => format!(
            "ikernel: {what} (pid {pid}) SIGKILL: no OOM-killer line names it in the kernel's log, so not the kernel's \
             OOM killer (lmkd kills only what system_server registered; nothing of ours kills it before the end): \
             another root process sent it; host {memory}"
        ),
        Some(lines) => {
            format!(
                "ikernel: {what} (pid {pid}) SIGKILL: by the kernel's OOM killer: {}; host {memory}",
                lines.join(" | ")
            )
        }
        None => {
            format!("ikernel: {what} (pid {pid}) SIGKILL: the kernel's log not readable, sender unknown; host {memory}")
        }
    }
}

/// Reads the kernel's log records (/dev/kmsg, from the oldest still in the ring), keeping only those that mention an
/// OOM kill. None when /dev/kmsg cannot be opened.
fn read_kmsg_oom_records() -> Option<Vec<String>> {
    // SAFETY: a NUL-terminated path; the descriptor is wrapped in an OwnedFd at once.
    let fd = unsafe { libc::open(c"/dev/kmsg".as_ptr(), libc::O_RDONLY | libc::O_NONBLOCK | libc::O_CLOEXEC) };
    if fd < 0 {
        return None;
    }
    // SAFETY: a fresh descriptor of ours.
    let mut file = std::fs::File::from(unsafe { OwnedFd::from_raw_fd(fd) });
    let mut out = Vec::new();
    let mut buf = vec![0u8; 8192];
    for _ in 0..MAX_RECORDS {
        match file.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                let rec = String::from_utf8_lossy(&buf[..n]);
                if rec.contains("Killed process") || rec.contains("oom-kill:") || rec.contains("reaped process") {
                    out.push(rec.into_owned());
                }
            }
            // EPIPE: a record was overwritten while we read; the next read goes on with the oldest left.
            Err(e) if e.raw_os_error() == Some(libc::EPIPE) => continue,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => break, // EAGAIN: no more records
        }
    }
    Some(out)
}

/// MemAvailable / MemTotal and the memory pressure's `full avg10`, as one short text.
fn host_memory() -> String {
    let info = std::fs::read_to_string("/proc/meminfo").unwrap_or_default();
    let kib = |key: &str| {
        info.lines().find_map(|l| l.strip_prefix(key)).and_then(|v| v.split_whitespace().next()?.parse::<u64>().ok())
    };
    let mem = match (kib("MemAvailable:"), kib("MemTotal:"), kib("SwapFree:"), kib("SwapTotal:")) {
        (Some(a), Some(t), sf, st) => format!(
            "MemAvailable {} of {} MiB, swap {} of {} MiB free",
            a / 1024,
            t / 1024,
            sf.map_or("?".into(), |v| (v / 1024).to_string()),
            st.map_or("?".into(), |v| (v / 1024).to_string())
        ),
        _ => "meminfo not readable".to_owned(),
    };
    let psi = std::fs::read_to_string("/proc/pressure/memory").unwrap_or_default();
    let full = psi.lines().find(|l| l.starts_with("full ")).unwrap_or("full ?").trim().to_owned();
    format!("{mem}; memory pressure {full}")
}

/// Logs who killed `what` (pid `pid`) when `status` is a SIGKILL death; nothing for any other end.
pub fn log_if_killed(what: &str, pid: libc::pid_t, status: i32) {
    if !(libc::WIFSIGNALED(status) && libc::WTERMSIG(status) == libc::SIGKILL) {
        return;
    }
    let records = read_kmsg_oom_records();
    let found = records.as_ref().map(|r| oom_lines(r.iter().map(String::as_str), pid));
    let line = verdict(what, pid, found.as_deref(), &host_memory());
    if found.as_ref().is_some_and(|f| !f.is_empty()) {
        xh_core::loge!("{line}");
    } else {
        xh_core::logi!("{line}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_oom_killers_lines_about_the_pid_only() {
        let records = [
            "6,100,4075800000,-;binder: 8825:11920 ioctl c0306201 728b231920 returned -11\n",
            "4,101,4075801000,-;xnuhost invoked oom-killer: gfp_mask=0x100cca(GFP_HIGHUSER_MOVABLE), order=0\n",
            "6,102,4075802000,-;oom-kill:constraint=CONSTRAINT_NONE,nodemask=(null),cpuset=/,mems_allowed=0,global_oom,task_memcg=/oneios_session,task=ikernel-gpuhost,pid=8898,uid=0\n",
            "3,103,4075803000,-;Out of memory: Killed process 8898 (ikernel-gpuhost) total-vm:9000000kB, anon-rss:2000000kB, file-rss:0kB, shmem-rss:0kB, UID:0 pgtables:9000kB oom_score_adj:500\n",
            "6,104,4075804000,-;Out of memory: Killed process 18898 (backboardd) total-vm:1kB\n",
            "6,105,4075805000,-;oom_reaper: reaped process 8898 (ikernel-gpuhost), now anon-rss:0kB\n",
        ];
        let lines = oom_lines(records, 8898);
        assert_eq!(lines.len(), 3);
        assert!(lines[0].starts_with("oom-kill:constraint=CONSTRAINT_NONE"));
        assert!(lines[1].starts_with("Out of memory: Killed process 8898 (ikernel-gpuhost)"));
        assert!(lines[2].starts_with("oom_reaper: reaped process 8898"));
        assert!(oom_lines(records, 889).is_empty(), "a pid that is a prefix of another is not it");
        assert_eq!(oom_lines(records, 18898).len(), 1);
    }

    #[test]
    fn the_verdict_names_the_killer_or_rules_the_oom_killer_out() {
        let found = vec!["Out of memory: Killed process 8898 (ikernel-gpuhost)".to_owned()];
        let v = verdict("gpu-host", 8898, Some(&found), "MemAvailable 1 of 2 MiB");
        assert!(v.contains("by the kernel's OOM killer: Out of memory: Killed process 8898"), "{v}");
        let v = verdict("gpu-host", 8898, Some(&[]), "m");
        assert!(v.contains("not the kernel's OOM killer"), "{v}");
        let v = verdict("launchd", 7, None, "m");
        assert!(v.contains("not readable"), "{v}");
    }

    #[test]
    fn only_a_sigkill_end_reads_the_kernel_log() {
        // A clean exit and another signal log nothing and must not touch /dev/kmsg (no panic, no block).
        log_if_killed("gpu-host", 1, 0);
        log_if_killed("gpu-host", 1, libc::SIGSEGV);
    }
}
