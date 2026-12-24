// SPDX-License-Identifier: GPL-3.0-or-later

//! Ready CPU backings for the KGSL backend's buffers ([`crate::native_adreno_kgsl`]).
//!
//! Each buffer the client allocates is a fresh memfd that KGSL imports (`IOCTL_KGSL_GPUOBJ_IMPORT` of the CPU
//! mapping). The import pins the pages, and on a fresh memfd that first allocates and zeroes every page, one fault at
//! a time. p52 (2026-12-25) caught this at about half of the client worker's CPU time over Notification Centre drags,
//! and p53 counted about 25 buffers of 1 MiB or more a second from backboardd: V2 makes its transient textures again
//! and again, and the import ran on the frame path.
//!
//! This pool makes those memfds ahead of time on a worker thread of its own: fresh ones, never a freed buffer's
//! (a client may still hold a mapping of that), with all their pages allocated and zeroed in one `fallocate`. A
//! buffer of a size the client asked for lately (1 MiB or more) then takes a ready memfd, and its import only pins
//! pages that are already there. Each size keeps as many ready as the client asked for of it within one
//! [`WINDOW`] (halving after a quieter window), at most [`PER_SIZE_MAX`]; the last [`MAX_SIZES`] sizes are kept,
//! [`MAX_POOL_BYTES`] in all, and everything goes back once no buffer was asked for in [`IDLE_DROP`].

use std::io;
use std::os::fd::OwnedFd;
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Smaller buffers are cheap to make on the spot.
pub const MIN_BYTES: u64 = 1 << 20;
/// Ready memfds of one size at most.
pub const PER_SIZE_MAX: usize = 6;
/// Sizes remembered (the most recent first).
pub const MAX_SIZES: usize = 8;
/// Ready bytes at most, all sizes together.
pub const MAX_POOL_BYTES: u64 = 160 << 20;
/// The demand of a size is counted per window.
pub const WINDOW: Duration = Duration::from_secs(1);
/// With no buffer asked for this long the ready memfds are given back.
pub const IDLE_DROP: Duration = Duration::from_secs(10);

/// Makes one filled memfd of the given size.
pub type Maker = Box<dyn Fn(u64) -> io::Result<OwnedFd> + Send + Sync>;

/// One size the client asked for lately.
struct Want {
    bytes: u64,
    /// Ready memfds to keep of it.
    target: usize,
    /// Asked for in the current window.
    in_window: usize,
    since: Instant,
}

impl Want {
    fn ask(&mut self, now: Instant) {
        if now.saturating_duration_since(self.since) >= WINDOW {
            self.target = self.in_window.max(self.target / 2).clamp(1, PER_SIZE_MAX);
            self.in_window = 0;
            self.since = now;
        }
        self.in_window += 1;
        self.target = self.target.max(self.in_window).min(PER_SIZE_MAX);
    }
}

#[derive(Default)]
struct State {
    ready: Vec<(u64, OwnedFd)>,
    ready_bytes: u64,
    /// Sizes asked for lately, the most recent first.
    wanted: Vec<Want>,
    last_take: Option<Instant>,
    stop: bool,
    /// Freed buffers' memfds to close here, so that their pages are given back off the frame path.
    discard: Vec<OwnedFd>,
    taken: u64,
    missed: u64,
}

impl State {
    fn ready_of(&self, bytes: u64) -> usize {
        self.ready.iter().filter(|&&(b, _)| b == bytes).count()
    }
}

struct Shared {
    st: Mutex<State>,
    cv: Condvar,
}

pub struct BackingPool {
    shared: Arc<Shared>,
    worker: Option<JoinHandle<()>>,
}

impl BackingPool {
    pub fn new(make: Maker) -> io::Result<BackingPool> {
        let shared = Arc::new(Shared { st: Mutex::new(State::default()), cv: Condvar::new() });
        let s = Arc::clone(&shared);
        let worker = std::thread::Builder::new().name("backing-pool".into()).spawn(move || fill(&s, &make))?;
        Ok(BackingPool { shared, worker: Some(worker) })
    }

    /// A ready memfd of exactly `bytes`, if there is one. Either way the size counts as wanted, so the worker makes
    /// the next ones.
    pub fn take(&self, bytes: u64) -> Option<OwnedFd> {
        if bytes < MIN_BYTES {
            return None;
        }
        let now = Instant::now();
        let mut st = self.shared.st.lock().unwrap_or_else(PoisonError::into_inner);
        st.last_take = Some(now);
        let mut want = match st.wanted.iter().position(|w| w.bytes == bytes) {
            Some(i) => st.wanted.remove(i),
            None => Want { bytes, target: 0, in_window: 0, since: now },
        };
        want.ask(now);
        st.wanted.insert(0, want);
        st.wanted.truncate(MAX_SIZES);
        let found = st.ready.iter().position(|&(b, _)| b == bytes).map(|i| st.ready.swap_remove(i).1);
        if found.is_some() {
            st.ready_bytes -= bytes;
            st.taken += 1;
        } else {
            st.missed += 1;
        }
        drop(st);
        self.shared.cv.notify_one();
        found
    }

    /// (buffers that took a ready memfd, buffers that found none) so far.
    /// Closes `fd` on the pool's thread: when it is a freed buffer's last reference (its mapping already gone),
    /// the kernel frees all its pages there instead of in the caller.
    pub fn discard(&self, fd: OwnedFd) {
        self.shared.st.lock().unwrap_or_else(PoisonError::into_inner).discard.push(fd);
        self.shared.cv.notify_one();
    }

    pub fn counts(&self) -> (u64, u64) {
        let st = self.shared.st.lock().unwrap_or_else(PoisonError::into_inner);
        (st.taken, st.missed)
    }

    /// The sizes kept ready, most recent first: `16.0 MiB x4, 1.5 MiB x1`.
    pub fn sizes(&self) -> String {
        let st = self.shared.st.lock().unwrap_or_else(PoisonError::into_inner);
        let list: Vec<String> =
            st.wanted.iter().map(|w| format!("{:.1} MiB x{}", w.bytes as f64 / f64::from(1 << 20), w.target)).collect();
        list.join(", ")
    }

    /// Ready memfds of `bytes` right now.
    pub fn ready_of(&self, bytes: u64) -> usize {
        self.shared.st.lock().unwrap_or_else(PoisonError::into_inner).ready_of(bytes)
    }

    #[cfg(test)]
    fn wait_ready(&self, bytes: u64, n: usize, timeout: Duration) -> bool {
        let end = Instant::now() + timeout;
        let mut st = self.shared.st.lock().unwrap_or_else(PoisonError::into_inner);
        while st.ready_of(bytes) < n {
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return false;
            }
            st = self.shared.cv.wait_timeout(st, left).unwrap_or_else(PoisonError::into_inner).0;
        }
        true
    }
}

/// The next size to make: the most recent wanted one short of its target that still fits.
fn next_size(st: &State) -> Option<u64> {
    st.wanted
        .iter()
        .find(|w| st.ready_of(w.bytes) < w.target && st.ready_bytes + w.bytes <= MAX_POOL_BYTES)
        .map(|w| w.bytes)
}

fn fill(shared: &Shared, make: &Maker) {
    let mut st = shared.st.lock().unwrap_or_else(PoisonError::into_inner);
    while !st.stop {
        if !st.discard.is_empty() {
            let closing = std::mem::take(&mut st.discard);
            drop(st);
            drop(closing);
            st = shared.st.lock().unwrap_or_else(PoisonError::into_inner);
            continue;
        }
        if st.last_take.is_some_and(|t| t.elapsed() >= IDLE_DROP) {
            st.ready.clear();
            st.ready_bytes = 0;
            st.wanted.clear();
            st.last_take = None;
        }
        let Some(bytes) = next_size(&st) else {
            st = if st.last_take.is_some() {
                shared.cv.wait_timeout(st, IDLE_DROP).unwrap_or_else(PoisonError::into_inner).0
            } else {
                shared.cv.wait(st).unwrap_or_else(PoisonError::into_inner)
            };
            continue;
        };
        // Counted ahead, so `take` and the cap see it while it is being made.
        st.ready_bytes += bytes;
        drop(st);
        let made = make(bytes);
        st = shared.st.lock().unwrap_or_else(PoisonError::into_inner);
        match made {
            Ok(fd) if st.wanted.iter().any(|w| w.bytes == bytes) => {
                st.ready.push((bytes, fd));
                shared.cv.notify_all();
            }
            Ok(_) => st.ready_bytes -= bytes, // given back while it was made
            Err(_) => {
                st.ready_bytes -= bytes;
                st.wanted.retain(|w| w.bytes != bytes);
            }
        }
    }
}

impl Drop for BackingPool {
    fn drop(&mut self) {
        self.shared.st.lock().unwrap_or_else(PoisonError::into_inner).stop = true;
        self.shared.cv.notify_all();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::fd::{AsRawFd, FromRawFd};
    use std::sync::atomic::{AtomicU64, Ordering};

    const CHUNK: u64 = 16 << 10;

    fn counting_pool() -> (BackingPool, Arc<AtomicU64>) {
        let made = Arc::new(AtomicU64::new(0));
        let m = Arc::clone(&made);
        let pool = BackingPool::new(Box::new(move |_| {
            m.fetch_add(1, Ordering::Relaxed);
            std::fs::File::open("/dev/null").map(OwnedFd::from)
        }))
        .unwrap();
        (pool, made)
    }

    #[test]
    fn a_wanted_size_is_made_ahead_as_often_as_it_was_asked_for() {
        let (pool, _) = counting_pool();
        let b = 16 << 20;
        assert!(pool.take(b).is_none(), "nothing is ready before the size was asked for");
        let _ = pool.take(b);
        let _ = pool.take(b);
        assert!(pool.wait_ready(b, 3, Duration::from_secs(5)), "three asks in a window keep three ready");
        assert!(pool.take(b).is_some());
        assert!(pool.take(b + CHUNK).is_none(), "only the exact size");
        assert!(pool.sizes().contains("16.0 MiB x4"), "{}", pool.sizes());
    }

    #[test]
    fn demand_is_capped_per_size() {
        let mut w = Want { bytes: 1 << 20, target: 0, in_window: 0, since: Instant::now() };
        let now = Instant::now();
        for _ in 0..20 {
            w.ask(now);
        }
        assert_eq!(w.target, PER_SIZE_MAX);
        // The busy window carries into the next; after a quiet one (a single ask) it halves, then settles at 1.
        w.ask(now + WINDOW);
        assert_eq!(w.target, PER_SIZE_MAX);
        w.ask(now + 2 * WINDOW);
        assert_eq!(w.target, PER_SIZE_MAX / 2);
        w.ask(now + 3 * WINDOW);
        w.ask(now + 4 * WINDOW);
        assert_eq!(w.target, 1);
    }

    #[test]
    fn small_buffers_are_left_alone() {
        let (pool, made) = counting_pool();
        assert!(pool.take(MIN_BYTES - CHUNK).is_none());
        assert!(pool.take(64 << 10).is_none());
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(made.load(Ordering::Relaxed), 0);
        assert_eq!(pool.counts(), (0, 0));
    }

    #[test]
    fn a_discarded_fd_is_closed_on_the_pools_thread() {
        let (pool, _) = counting_pool();
        let mut fds = [0; 2];
        // SAFETY: a fresh pipe; both ends are owned below.
        assert_eq!(unsafe { libc::pipe(fds.as_mut_ptr()) }, 0);
        let (read, write) = unsafe { (OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])) };
        pool.discard(write);
        // The read end sees end-of-file once the pool closed the write end.
        let mut byte = 0u8;
        let n = unsafe { libc::read(read.as_raw_fd(), (&mut byte as *mut u8).cast(), 1) };
        assert_eq!(n, 0);
    }

    #[test]
    fn the_pool_stays_under_its_byte_cap() {
        let (pool, _) = counting_pool();
        let big = 64 << 20;
        let other = 40 << 20;
        let _ = pool.take(big);
        let _ = pool.take(big);
        assert!(pool.wait_ready(big, 2, Duration::from_secs(5)));
        let _ = pool.take(other);
        std::thread::sleep(Duration::from_millis(100));
        // One 64 MiB taken back out above leaves 64 MiB ready plus a refill: 128 MiB; 40 MiB more would pass 160.
        let st = pool.shared.st.lock().unwrap();
        assert!(st.ready_bytes <= MAX_POOL_BYTES, "{}", st.ready_bytes);
    }

    #[test]
    fn a_failing_maker_forgets_the_size() {
        let pool = BackingPool::new(Box::new(|_| Err(io::Error::from_raw_os_error(libc::ENOMEM)))).unwrap();
        let b = 4 << 20;
        assert!(pool.take(b).is_none());
        std::thread::sleep(Duration::from_millis(100));
        let st = pool.shared.st.lock().unwrap();
        assert!(st.wanted.is_empty());
        assert_eq!(st.ready_bytes, 0);
    }
}
