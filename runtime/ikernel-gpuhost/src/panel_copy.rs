// SPDX-License-Identifier: GPL-3.0-or-later

//! The panel copy: iOS's display framebuffer goes to the panel by a quarter-turn copy the compositor's own KGSL
//! context runs right behind the frame (`NativeAdrenoSession::panel_copy`, `rotblit`), into one of a few linear
//! RGBA8 panel buffers of the host's, which xnuhost flips (`scanout::Scanout`) once the copy's fence signals.
//!
//! KGSL on the Tab S9 cannot preempt, so a copy on any other context (Reims's, for a present) runs behind the
//! compositor's whole next frame, and the compositor gets its framebuffer back a frame late. This ring replaces
//! that copy for the frames iKernel sends here (`METHOD_PANEL_COPY`); everything else goes the way it went.

use std::io;
use std::os::fd::{AsRawFd, OwnedFd, RawFd};
use std::sync::{Arc, Condvar, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use crate::native_adreno_backend::{KgslBackend, NativeAdrenoSession};
use crate::ndk::{Ndk, AHARDWAREBUFFER_FORMAT_R8G8B8A8_UNORM};
use crate::rotblit::{self, Turn};
use crate::rotblit_words as w;
use crate::scanout::{self, Image, Presented, Scanout};
use crate::scanout_window::{BufferSlot, GrallocAllocator, SlotAllocator};

/// Panel buffers: one on the glass, one the next flip takes, one being copied into.
pub const PANEL_BUFFERS: usize = 3;
/// How long a copy waits for a free panel buffer, and for that buffer's release fence.
const TAKE_WAIT: Duration = Duration::from_millis(20);

struct Slot {
    buf: BufferSlot,
    busy: bool,
    /// The display engine's release fence: the next copy into the buffer must not start before it.
    release: Option<OwnedFd>,
}

pub struct PanelCopy {
    scanout: Arc<Scanout>,
    alloc: Box<dyn SlotAllocator>,
    slots: Mutex<Vec<Slot>>,
    freed: Condvar,
    turn: Turn,
}

// SAFETY: the buffers' AHardwareBuffer pointers are only freed through `alloc`, under the lock or on drop.
unsafe impl Send for PanelCopy {}
unsafe impl Sync for PanelCopy {}

static PANEL: OnceLock<Arc<PanelCopy>> = OnceLock::new();

/// The ring, where the host's scanout link made one.
pub fn get() -> Option<&'static Arc<PanelCopy>> {
    PANEL.get()
}

/// Makes the ring for a panel of `width`x`height` (the display's), where the copy's words fit it. Once per process.
pub fn install(ndk: &'static Ndk, scanout: Arc<Scanout>, width: u32, height: u32, say: fn(&str)) {
    if (width, height) != (w::DST_WIDTH, w::DST_HEIGHT) {
        say(&format!("the panel copy: no copy for a {width}x{height} panel"));
        return;
    }
    let turn = match std::env::var("IKERNEL_PANEL_COPY_TURN").as_deref() {
        Ok("3") => Turn::ThreeQuarters,
        _ => Turn::Quarter,
    };
    match PanelCopy::new(Box::new(GrallocAllocator { ndk }), scanout, turn) {
        Ok(ring) => {
            say(&format!("the panel copy: {PANEL_BUFFERS} linear RGBA8 panel buffers, turn {turn:?}"));
            let _ = PANEL.set(Arc::new(ring));
        }
        Err(e) => say(&format!("the panel copy: no panel buffers ({e})")),
    }
}

impl PanelCopy {
    /// Method 22 for `session`: copies client framebuffer `src` (last written by fence `after`) into a free panel
    /// buffer on the frame's own KGSL context and flips it once the copy is done. Returns the copy's fence: the
    /// client may write `src` again once it retired. On an error nothing was shown (the caller shows it the old way).
    pub fn copy_and_show<B: KgslBackend>(
        self: &Arc<Self>,
        session: &mut NativeAdrenoSession<B>,
        src: u64,
        after: u64,
        swap_ns: u64,
    ) -> io::Result<u64> {
        let Some((slot, id, dmabuf)) = self.take() else {
            return Err(io::Error::from(io::ErrorKind::WouldBlock));
        };
        let copied = session.panel_buffer(id, dmabuf).and_then(|dst| session.panel_copy(src, after, dst, self.turn));
        let (fence, sync) = match copied {
            Ok(done) => done,
            Err(e) => {
                self.put_back(slot, None);
                return Err(e);
            }
        };
        if self.show(slot, sync, swap_ns) {
            Ok(fence)
        } else {
            // Not on the glass (the display is off or the link restarts): the buffer came back already.
            Err(io::Error::from(io::ErrorKind::NotConnected))
        }
    }

    fn new(alloc: Box<dyn SlotAllocator>, scanout: Arc<Scanout>, turn: Turn) -> Result<Self, String> {
        let mut slots = Vec::with_capacity(PANEL_BUFFERS);
        for _ in 0..PANEL_BUFFERS {
            let buf = match alloc.alloc_slot(
                w::DST_WIDTH,
                w::DST_HEIGHT,
                AHARDWAREBUFFER_FORMAT_R8G8B8A8_UNORM,
                0,
                Some(scanout::DRM_FORMAT_MOD_LINEAR),
            ) {
                Ok(buf) => buf,
                Err(e) => {
                    slots.into_iter().for_each(|s: Slot| alloc.free_slot(s.buf));
                    return Err(e);
                }
            };
            let l = buf.layout;
            let fits = rotblit::fits((w::SRC_WIDTH, w::SRC_HEIGHT, w::SRC_STRIDE), (l.width, l.height, l.stride))
                && l.offset == 0
                && l.modifier == scanout::DRM_FORMAT_MOD_LINEAR;
            if !fits {
                alloc.free_slot(buf);
                slots.into_iter().for_each(|s: Slot| alloc.free_slot(s.buf));
                return Err(format!(
                    "a panel buffer of {}x{} stride {} does not fit the copy",
                    l.width, l.height, l.stride
                ));
            }
            slots.push(Slot { buf, busy: false, release: None });
        }
        Ok(PanelCopy { scanout, alloc, slots: Mutex::new(slots), freed: Condvar::new(), turn })
    }

    pub fn turn(&self) -> Turn {
        self.turn
    }

    /// A free panel buffer to copy into: its index, id and dma-buf (borrowed from the ring). Waits at most
    /// [`TAKE_WAIT`] for one to come back from the display, and for its release fence. `None`: the display holds
    /// them all (the caller shows the frame the old way).
    pub fn take(&self) -> Option<(usize, u64, RawFd)> {
        let deadline = Instant::now() + TAKE_WAIT;
        let mut slots = self.slots.lock().unwrap_or_else(PoisonError::into_inner);
        loop {
            if let Some(i) = slots.iter().position(|s| !s.busy) {
                let release = slots[i].release.take();
                slots[i].busy = true;
                let (id, dmabuf) = (slots[i].buf.layout.id, slots[i].buf.dmabuf);
                drop(slots);
                if let Some(fence) = release {
                    let left = deadline.saturating_duration_since(Instant::now());
                    if !wait_fence(fence.as_raw_fd(), left) {
                        self.put_back(i, Some(fence));
                        return None;
                    }
                }
                return Some((i, id, dmabuf));
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return None;
            }
            slots = self.freed.wait_timeout(slots, left).unwrap_or_else(PoisonError::into_inner).0;
        }
    }

    /// Hands panel buffer `slot` (from [`Self::take`], copied into) to the display, to flip once `acquire` signals.
    pub fn show(self: &Arc<Self>, slot: usize, acquire: OwnedFd, swap_ns: u64) -> bool {
        let (layout, dmabuf) = {
            let slots = self.slots.lock().unwrap_or_else(PoisonError::into_inner);
            (slots[slot].buf.layout, slots[slot].buf.dmabuf)
        };
        let image = Box::new(PanelImage { ring: self.clone(), slot });
        matches!(self.scanout.present(&layout, dmabuf, Some(acquire), image, swap_ns), Presented::Sent)
    }

    /// Back to the ring unused, or with the fence after which it may be written again.
    pub fn put_back(&self, slot: usize, release: Option<OwnedFd>) {
        let mut slots = self.slots.lock().unwrap_or_else(PoisonError::into_inner);
        slots[slot].busy = false;
        slots[slot].release = release;
        drop(slots);
        self.freed.notify_one();
    }
}

impl Drop for PanelCopy {
    fn drop(&mut self) {
        let slots = std::mem::take(self.slots.get_mut().unwrap_or_else(PoisonError::into_inner));
        for s in slots {
            self.alloc.free_slot(s.buf);
        }
    }
}

/// A panel buffer the display holds until its RELEASED.
struct PanelImage {
    ring: Arc<PanelCopy>,
    slot: usize,
}

impl Image for PanelImage {
    fn release(self: Box<Self>, fence: RawFd) {
        // SAFETY: `release` takes the fence (-1: none).
        let fence = (fence >= 0).then(|| unsafe { <OwnedFd as std::os::fd::FromRawFd>::from_raw_fd(fence) });
        self.ring.put_back(self.slot, fence);
    }
}

/// Waits for sync_file `fd` to signal, at most `timeout`: true once it has.
fn wait_fence(fd: RawFd, timeout: Duration) -> bool {
    let mut p = libc::pollfd { fd, events: libc::POLLIN, revents: 0 };
    let ms = timeout.as_millis().min(i32::MAX as u128) as i32;
    // SAFETY: one pollfd for the duration of the call.
    let n = unsafe { libc::poll(&mut p, 1, ms) };
    n == 1 && p.revents & libc::POLLIN != 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::fd::FromRawFd;
    use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

    struct Fake {
        next: AtomicU64,
        freed: Arc<AtomicUsize>,
        stride: u32,
    }

    impl SlotAllocator for Fake {
        fn alloc_slot(&self, w: u32, h: u32, _f: u32, _u: u64, m: Option<u64>) -> Result<BufferSlot, String> {
            let id = self.next.fetch_add(1, Ordering::Relaxed);
            // SAFETY: a fresh eventfd stands in for the dma-buf.
            let fd = unsafe { libc::eventfd(0, libc::EFD_CLOEXEC) };
            let layout = scanout::Layout {
                id,
                width: w,
                height: h,
                stride: self.stride,
                offset: 0,
                fourcc: scanout::DRM_FORMAT_ABGR8888,
                modifier: m.unwrap_or(1),
            };
            Ok(BufferSlot::fake(fd, layout))
        }

        fn free_slot(&self, slot: BufferSlot) {
            // SAFETY: the eventfd alloc_slot made.
            unsafe { libc::close(slot.dmabuf) };
            self.freed.fetch_add(1, Ordering::Relaxed);
        }
    }

    fn silent(_: &str) {}

    /// A scanout with a link that never shows (no xnuhost answers): every present is dropped and released.
    fn scanout() -> (Arc<Scanout>, OwnedFd) {
        let mut sv = [-1i32; 2];
        // SAFETY: two fresh fds.
        assert_eq!(
            unsafe { libc::socketpair(libc::AF_UNIX, libc::SOCK_SEQPACKET | libc::SOCK_CLOEXEC, 0, sv.as_mut_ptr()) },
            0
        );
        let config = scanout::Config {
            address: scanout::Address::Fd(sv[0]),
            width: w::DST_WIDTH,
            height: w::DST_HEIGHT,
            refresh_mhz: 120_000,
            images: 3,
            modifier: None,
        };
        // SAFETY: the peer end, kept open by the test.
        (Scanout::new(config, silent), unsafe { OwnedFd::from_raw_fd(sv[1]) })
    }

    fn ring(stride: u32) -> (Result<PanelCopy, String>, Arc<AtomicUsize>, OwnedFd) {
        let freed = Arc::new(AtomicUsize::new(0));
        let (scanout, peer) = scanout();
        let alloc = Fake { next: AtomicU64::new(1), freed: freed.clone(), stride };
        (PanelCopy::new(Box::new(alloc), scanout, Turn::Quarter), freed, peer)
    }

    #[test]
    fn the_ring_holds_linear_buffers_the_copy_fits() {
        let (r, freed, _peer) = ring(w::DST_STRIDE);
        let r = Arc::new(r.unwrap());
        let taken: Vec<_> = (0..PANEL_BUFFERS).map(|_| r.take().unwrap()).collect();
        let ids: std::collections::BTreeSet<u64> = taken.iter().map(|t| t.1).collect();
        assert_eq!(ids.len(), PANEL_BUFFERS, "distinct buffers");
        assert!(r.take().is_none(), "all taken: no buffer within the wait");
        r.put_back(taken[1].0, None);
        assert_eq!(r.take().unwrap().1, taken[1].1);
        drop(r);
        assert_eq!(freed.load(Ordering::Relaxed), PANEL_BUFFERS);
    }

    #[test]
    fn a_buffer_of_another_stride_makes_no_ring_and_leaks_nothing() {
        let (r, freed, _peer) = ring(w::DST_STRIDE + 256);
        assert!(r.is_err());
        assert_eq!(freed.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn a_dropped_flip_returns_the_buffer() {
        let (r, _freed, _peer) = ring(w::DST_STRIDE);
        let r = Arc::new(r.unwrap());
        let (slot, id, _) = r.take().unwrap();
        // A dropped flip gives the buffer back behind the copy's own fence; this one has signalled.
        // SAFETY: a fresh eventfd stands in for the copy's fence.
        let acquire = unsafe { OwnedFd::from_raw_fd(libc::eventfd(1, libc::EFD_CLOEXEC)) };
        assert!(!r.show(slot, acquire, 1), "not showing: dropped");
        let again: Vec<u64> = (0..PANEL_BUFFERS).map(|_| r.take().unwrap().1).collect();
        assert!(again.contains(&id), "the dropped flip's buffer came back");
    }

    #[test]
    fn a_buffer_waits_for_its_release_fence() {
        let (r, _freed, _peer) = ring(w::DST_STRIDE);
        let r = Arc::new(r.unwrap());
        let all: Vec<_> = (0..PANEL_BUFFERS).map(|_| r.take().unwrap()).collect();
        // An eventfd that never signals: a display still scanning the buffer out.
        // SAFETY: fresh fd.
        let busy = unsafe { OwnedFd::from_raw_fd(libc::eventfd(0, libc::EFD_CLOEXEC)) };
        r.put_back(all[0].0, Some(busy));
        assert!(r.take().is_none(), "not before its release fence");
        // SAFETY: fresh fd, made readable at once.
        let done = unsafe { OwnedFd::from_raw_fd(libc::eventfd(1, libc::EFD_CLOEXEC)) };
        r.put_back(all[0].0, Some(done));
        assert_eq!(r.take().unwrap().1, all[0].1);
    }
}
