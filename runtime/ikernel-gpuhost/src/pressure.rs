// SPDX-License-Identifier: GPL-3.0-or-later

//! Reclaim retired graphics blocks and free allocator pages between compiles. The kernel
//! coalesces PSI notifications to one per tracking window. No frame callbacks.

use std::io;
use std::os::fd::{AsRawFd, BorrowedFd};

// The library owns both its allocator and the retirement checks for GPU work.
// Keep bionic independent for older libraries and the Android driver.
fn reclaim(native: Option<gpuhost::rvg::ReclaimUnusedFn>, bionic: impl FnOnce() -> bool) -> &'static str {
    // SAFETY: the optional, no-argument export comes from the process-lifetime RVG table.
    let flags = native.map_or(0, |request| unsafe { request() });
    match (flags & 3, bionic()) {
        (3, true) => "memory pressure: requested idle pool trim, purged jemalloc and bionic",
        (2, true) => "memory pressure: purged jemalloc and bionic",
        (1, true) => "memory pressure: requested idle pool trim, purged bionic",
        (_, true) => "memory pressure: purged bionic",
        (3, false) => "memory pressure: requested idle pool trim, purged jemalloc, bionic rejected M_PURGE",
        (2, false) => "memory pressure: purged jemalloc, bionic rejected M_PURGE",
        (1, false) => "memory pressure: requested idle pool trim, bionic rejected M_PURGE",
        (_, false) => "memory pressure: bionic rejected M_PURGE",
    }
}

#[cfg(target_os = "android")]
pub(super) fn start() {
    use std::io::Write;
    let result = (|| -> io::Result<()> {
        let mut psi = std::fs::OpenOptions::new().read(true).write(true).open("/proc/pressure/memory")?;
        // 100 ms of memory stalls in two seconds. The 2 s window also works
        // without CAP_SYS_RESOURCE. Each trigger is scoped to its open fd.
        psi.write_all(b"some 100000 2000000\0")?;
        let mut meminfo = std::fs::File::open("/proc/meminfo")?;
        let reserve = gpuhost::memory::return_reserve();
        let native = gpuhost::rvg::loaded().and_then(|r| r.android_reclaim_unused);
        std::thread::Builder::new().name("gpu-reclaim".into()).spawn(move || {
            use std::os::fd::AsFd;
            super::say("memory pressure: PSI reclaim armed");
            while let Ok(()) = wait(psi.as_fd()) {
                if !sample_pressure(&mut meminfo, reserve).unwrap_or(false) {
                    continue;
                }
                // Android malloc.h, API 28. Only release free allocator pages,
                // never discard live Vulkan objects or change the decay policy.
                const M_PURGE: i32 = -101;
                unsafe extern "C" {
                    fn mallopt(option: i32, value: i32) -> i32;
                }
                // SAFETY: bionic ignores the integer argument for M_PURGE.
                super::say(reclaim(native, || unsafe { mallopt(M_PURGE, 0) == 1 }));
            }
        })?;
        Ok(())
    })();
    if let Err(error) = result {
        super::say(&format!("memory pressure: PSI reclaim unavailable ({error})"));
    }
}

// Keep the descriptor across notifications and read into the worker's stack.
// Allocating a fresh String can fail precisely when we need to reclaim memory.
fn sample_pressure(info: &mut (impl io::Read + io::Seek), reserve: u64) -> io::Result<bool> {
    Ok(gpuhost::memory::Memory::read(info)?.is_some_and(|sample| sample.low(reserve)))
}

fn wait(fd: BorrowedFd<'_>) -> io::Result<()> {
    let mut event = libc::pollfd { fd: fd.as_raw_fd(), events: libc::POLLPRI, revents: 0 };
    loop {
        // SAFETY: one writable entry, backed by a descriptor borrowed for the call.
        if unsafe { libc::poll(&mut event, 1, -1) } < 0 {
            let error = io::Error::last_os_error();
            if error.kind() == io::ErrorKind::Interrupted {
                continue;
            }
            return Err(error);
        }
        if event.revents != libc::POLLPRI {
            return Err(io::Error::other("PSI trigger closed"));
        }
        return Ok(());
    }
}

// Act when the return reserve is at risk or at the first jetsam tier. A PSI
// event can be stale by the time the worker runs, so require a current sample.
#[cfg(test)]
fn low_memory(info: &str, reserve: u64) -> bool {
    gpuhost::memory::Memory::parse(info).is_some_and(|sample| sample.low(reserve))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pressure_sample_rewinds_and_ignores_partial_fields() {
        let mut file = io::Cursor::new(*b"MemTotal: 1000 kB\nMemAvailable: 119 kB\n");
        assert!(sample_pressure(&mut file, 0).unwrap());
        *file.get_mut() = *b"MemTotal: 1000 kB\nMemAvailable: 120 kB\n";
        assert!(!sample_pressure(&mut file, 0).unwrap());
        let mut partial = io::Cursor::new(b"MemTotal: 1000 kB\nMemAvailable: 119 kB");
        assert!(!sample_pressure(&mut partial, 2048 << 20).unwrap());
    }

    #[test]
    fn validates_headroom_after_pressure_notification() {
        for free in [584184, 466108] {
            assert!(low_memory(&format!("MemTotal: 11350576 kB\nMemFree: 42 kB\nMemAvailable: {free} kB"), 0));
        }
        assert!(!low_memory("MemTotal: 1000 kB\nMemAvailable: 120 kB", 0));
        assert!(!low_memory("MemTotal: 1000 kB\nMemFree: 1 kB", 1024));
        assert!(!low_memory("MemTotal: 1000 kB\nMemAvailable: 10 MB", 1024));
        assert!(!low_memory("MemTotal: 0 kB\nMemAvailable: 0 kB", 1024));
        let at_reserve = "MemTotal: 11350572 kB\nMemAvailable: 2097152 kB";
        assert!(!low_memory(at_reserve, 0));
        assert!(!low_memory(at_reserve, (2048 << 20) - 1));
        assert!(low_memory(at_reserve, 2048 << 20));
    }

    #[test]
    fn allocator_reclaim_is_independent() {
        unsafe extern "C" fn both() -> u32 {
            3
        }
        unsafe extern "C" fn unavailable() -> u32 {
            0
        }
        assert_eq!(reclaim(None, || true), "memory pressure: purged bionic");
        assert_eq!(reclaim(Some(unavailable), || true), reclaim(None, || true));
        let report = reclaim(Some(both), || false);
        assert!(report.contains("idle pool trim") && report.contains("purged jemalloc") && report.contains("rejected"));
        assert!(reclaim(Some(both), || true).contains("purged jemalloc and bionic"));
    }

    #[test]
    fn hangup_stops_the_worker() {
        use std::os::fd::AsFd;
        let (read, write) = std::os::unix::net::UnixStream::pair().unwrap();
        drop(write);
        assert!(wait(read.as_fd()).is_err());
    }
}
