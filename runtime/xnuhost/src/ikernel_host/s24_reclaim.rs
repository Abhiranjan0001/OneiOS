//! Galaxy S24 Exynos (8 GB, `ONEIOS_PROACTIVE_RECLAIM=1` in its host row): proactive reclaim into zram while iOS runs
//! under iKernel (docs/s24-exynos.md, "Memory").
//!
//! The switch's zero-swap default for engine=ikernel (`takeover-swappiness`, oneios_switch.sh `takeover_memory`) sets
//! vm.swappiness to 0, and with One UI stopped nobody pages idle memory out (Android's app compaction lives in
//! system_server). On an 8 GB phone iOS then filled the RAM in about two minutes: available memory fell under
//! iKernel's 12 % jetsam line (870 MiB there), jetsam shed 371 widget and poster extensions in five minutes, chronod
//! relaunched them, runningboardd twice killed about a hundred processes at once (SpringBoard too), and the host CPU
//! went to 90-97 %, mostly kernel time, at 1-10 frames a second; the 8 GiB zram stayed 97 % free (2026-12-20).
//!
//! For the session this raises vm.swappiness to 200, so the kernel's own reclaim takes idle anonymous memory (which
//! zram compresses) before the page cache iOS reads its code from, and below 18 % available (until 22 %) it asks the
//! root memory cgroup to reclaim 128 MiB a step (256 below 14 %), never with less than 1 GiB of swap free. Stop
//! writes back the swappiness it found (the switch's), and the return restores One UI's (oneios_return.sh). Measured
//! on the same phone: no jetsam shedding, 20-33 % available, 119.9 frames a second at 120 Hz once booted, 15-45 %
//! host CPU, the case at 38-46 C, over sessions of up to 30 minutes.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{Duration, Instant};
use xh_core::logi;

static RUN: AtomicBool = AtomicBool::new(false);
static OLD_SWAPPINESS: AtomicU32 = AtomicU32::new(u32::MAX);

const SWAPPINESS: &str = "/proc/sys/vm/swappiness";
const RECLAIM: &str = "/sys/fs/cgroup/memory.reclaim";
/// Start below this much available memory (percent of MemTotal) ...
const START_PCT: u64 = 18;
/// ... and stop at this much: a single line kept a session at it and reclaimed every few seconds with the screen off.
const STOP_PCT: u64 = 22;
/// Below this, bigger steps.
const LOW_PCT: u64 = 14;
/// Never with less swap free than this (KiB).
const MIN_SWAP_FREE_KB: u64 = 1 << 20;

fn meminfo() -> Option<(u64, u64, u64)> {
    let text = std::fs::read_to_string("/proc/meminfo").ok()?;
    let (mut total, mut avail, mut swap_free) = (0, 0, 0);
    for line in text.lines() {
        let mut it = line.split_whitespace();
        let (Some(k), Some(v)) = (it.next(), it.next()) else { continue };
        let v: u64 = v.parse().unwrap_or(0);
        match k {
            "MemTotal:" => total = v,
            "MemAvailable:" => avail = v,
            "SwapFree:" => swap_free = v,
            _ => {}
        }
    }
    (total > 0).then_some((total, avail, swap_free))
}

/// One tick: whether reclaim is on after it, and the MiB to ask for now (0: none). Pure; unit-tested.
fn step(active: bool, pct: u64, swap_free_kb: u64) -> (bool, u64) {
    let active = if pct < START_PCT {
        true
    } else if pct >= STOP_PCT {
        false
    } else {
        active
    };
    let mib = if !active || swap_free_kb <= MIN_SWAP_FREE_KB {
        0
    } else if pct < LOW_PCT {
        256
    } else {
        128
    };
    (active, mib)
}

/// `run`: the host row asked for it. Raises the swappiness and starts the reclaim thread.
pub fn start() {
    if RUN.swap(true, Ordering::SeqCst) {
        return;
    }
    if let Some(old) = std::fs::read_to_string(SWAPPINESS).ok().and_then(|t| t.trim().parse::<u32>().ok()) {
        match std::fs::write(SWAPPINESS, "200") {
            Ok(()) => {
                OLD_SWAPPINESS.store(old, Ordering::SeqCst);
                logi!("ikernel: reclaim: vm.swappiness {old} -> 200 for the session");
            }
            Err(e) => logi!("ikernel: reclaim: vm.swappiness stays {old} ({e})"),
        }
    }
    if !std::path::Path::new(RECLAIM).exists() {
        logi!("ikernel: reclaim: no {RECLAIM}: the kernel's own reclaim only");
        return;
    }
    let spawned = std::thread::Builder::new().name("reclaim".into()).spawn(|| {
        let (mut active, mut asks, mut asked_mib, mut min_pct) = (false, 0u32, 0u64, 100u64);
        let mut last = Instant::now();
        while RUN.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(1500));
            let Some((total, avail, swap_free)) = meminfo() else { continue };
            let pct = avail * 100 / total;
            min_pct = min_pct.min(pct);
            let mib;
            (active, mib) = step(active, pct, swap_free);
            if mib > 0 {
                // EAGAIN (less reclaimed than asked) is the kernel saying it did what it could: the next tick asks again.
                let _ = std::fs::write(RECLAIM, format!("{mib}M"));
                asks += 1;
                asked_mib += mib;
            }
            if last.elapsed() >= Duration::from_secs(30) {
                logi!(
                    "ikernel: reclaim: 30 s: {asks} asks ({asked_mib} MiB), available {} MiB ({pct} %), lowest {min_pct} %, swap free {} MiB",
                    avail >> 10,
                    swap_free >> 10
                );
                (asks, asked_mib, min_pct) = (0, 0, 100);
                last = Instant::now();
            }
        }
    });
    if let Err(e) = spawned {
        logi!("ikernel: reclaim: no thread ({e}): the kernel's own reclaim only");
    }
}

/// `run`'s end: stops the thread and writes back the swappiness `start` found.
pub fn stop() {
    if !RUN.swap(false, Ordering::SeqCst) {
        return;
    }
    let old = OLD_SWAPPINESS.swap(u32::MAX, Ordering::SeqCst);
    if old != u32::MAX {
        let _ = std::fs::write(SWAPPINESS, old.to_string());
        logi!("ikernel: reclaim: vm.swappiness back to {old}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hysteresis() {
        let swap = 4 << 20;
        // Above 18 %: nothing; under it: on, 128 MiB; under 14 %: 256 MiB.
        assert_eq!(step(false, 25, swap), (false, 0));
        assert_eq!(step(false, 17, swap), (true, 128));
        assert_eq!(step(true, 13, swap), (true, 256));
        // On between 18 and 22 % once started, off at 22 %; never started there.
        assert_eq!(step(true, 20, swap), (true, 128));
        assert_eq!(step(false, 20, swap), (false, 0));
        assert_eq!(step(true, 22, swap), (false, 0));
        // Not with 1 GiB of swap free or less.
        assert_eq!(step(false, 10, 1 << 20), (true, 0));
    }
}
