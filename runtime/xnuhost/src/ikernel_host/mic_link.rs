// SPDX-License-Identifier: MIT
//! The microphone link for `ikernel` (two FIFOs beside `ikernel-root`, the protocol of iDroid's `MicLink.java`).
//!
//! iOS's input device is iDroidAudio.driver's `DigitalMic`. The driver opens `/dev/idroid-mic-pcm` (read-only) and
//! `/dev/idroid-mic-demand` (read-write) once, at its Initialize, and publishes the input only when both opened.
//! ikernel maps them onto `mic-pcm.fifo` and `mic-demand.fifo` beside the root (`runtime/ikernel/src/bsd.rs`,
//! `open_microphone`), which this link makes (0600, our uid) before ikernel starts: without them iOS has no
//! microphone at all (every iKernel boot before 2026-12-18, the S24 Ultra included).
//!
//! On each input cycle the driver writes one byte to the demand FIFO and reads, without waiting, what the PCM FIFO
//! holds: 48 kHz stereo S16LE; missing frames stay silent. This link:
//! - waits on the demand FIFO only (no timer while iOS records nothing), starts the capture at the first request and
//!   stops it 200 ms after the last one;
//! - captures through the same [`AudioBackend`] as the hosted virtio-snd card (`bin/oneios-audio`: AAudio, MMAP
//!   exclusive / LOW_LATENCY, VOICE_RECOGNITION first), so every runtime records through one path; the helper sends
//!   5 ms periods as they come;
//! - writes each period at once, mono doubled to stereo, with the driver's headroom (iDroid's 1/8: the guest adds its
//!   own input gain) and a 1 ms fade-in; a 10 ms lead of silence goes ahead of the first period, so the first cycles
//!   are whole;
//! - keeps the latency bounded: the FIFO never holds more than two of iOS's input cycles (measured from the demand
//!   rate, 10..100 ms); older frames are read away first. A slow reader in iOS costs dropped frames, never delay.

use std::ffi::CString;
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use onebridges::audio::AudioBackend;
use xh_core::{loge, logi};

pub const PCM_FIFO: &str = "mic-pcm.fifo";
pub const DEMAND_FIFO: &str = "mic-demand.fifo";

const RATE: u32 = 48_000;
/// One helper period (aaudio_helper.rs IN_PERIOD): 5 ms.
const PERIOD: usize = 240;
/// Bytes per stereo S16 frame in the PCM FIFO.
const FRAME_BYTES: usize = 4;
/// Silence ahead of the first period of a recording.
const LEAD_FRAMES: usize = 480;
/// Fade-in at the start of a recording (iDroid: 48 frames).
const FADE_FRAMES: u32 = 48;
/// No request for this long: iOS stopped its input. iDroid's 200 ms.
const IDLE: Duration = Duration::from_millis(200);
/// The latency bound: two input cycles, at least 10 ms, at most 100 ms.
const MIN_BACKLOG_FRAMES: usize = 480;
const MAX_BACKLOG_FRAMES: usize = 4800;
/// A capture that failed to start is retried on a request this long after.
const RETRY: Duration = Duration::from_secs(1);

/// The default headroom: iDroid's MicLink divides by 8 (-18 dB) because the guest applies its own input gain.
pub const DEFAULT_HEADROOM_DB: f32 = 18.0;

/// What the link was given: where the FIFOs are and how to get a capture backend.
pub type OpenBackend = Box<dyn FnMut() -> Option<Arc<dyn AudioBackend>> + Send>;

fn cpath(p: &Path) -> io::Result<CString> {
    CString::new(p.as_os_str().as_encoded_bytes()).map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))
}

/// Ours, a FIFO, 0600, one link: what ikernel's `open_microphone` checks too.
fn private_fifo(st: &libc::stat) -> bool {
    // SAFETY: getuid has no preconditions.
    let uid = unsafe { libc::getuid() };
    st.st_mode & libc::S_IFMT == libc::S_IFIFO && st.st_uid == uid && st.st_mode & 0o7777 == 0o600 && st.st_nlink == 1
}

/// Makes both FIFOs in `dir` (the parent of `ikernel-root`). Before ikernel starts: the driver looks once.
pub fn prepare(dir: &Path) -> io::Result<()> {
    for name in [PCM_FIFO, DEMAND_FIFO] {
        let p = cpath(&dir.join(name))?;
        // SAFETY: a valid path.
        if unsafe { libc::mkfifo(p.as_ptr(), 0o600) } != 0 {
            let e = io::Error::last_os_error();
            if e.raw_os_error() != Some(libc::EEXIST) {
                remove(dir);
                return Err(e);
            }
        }
        // mkfifo honours the umask; set the mode the kernel checks.
        // SAFETY: a valid path.
        unsafe { libc::chmod(p.as_ptr(), 0o600) };
        // SAFETY: zeroed stat filled by lstat.
        let mut st = unsafe { std::mem::zeroed::<libc::stat>() };
        // SAFETY: a valid path and stat buffer.
        if unsafe { libc::lstat(p.as_ptr(), &mut st) } != 0 || !private_fifo(&st) {
            remove(dir);
            return Err(io::Error::from_raw_os_error(libc::EACCES));
        }
    }
    Ok(())
}

/// Removes our FIFOs from `dir` (only FIFOs we own).
pub fn remove(dir: &Path) {
    for name in [PCM_FIFO, DEMAND_FIFO] {
        let Ok(p) = cpath(&dir.join(name)) else { continue };
        // SAFETY: zeroed stat filled by lstat.
        let mut st = unsafe { std::mem::zeroed::<libc::stat>() };
        // SAFETY: a valid path and stat buffer.
        if unsafe { libc::lstat(p.as_ptr(), &mut st) } == 0 && st.st_mode & libc::S_IFMT == libc::S_IFIFO {
            // SAFETY: a valid path.
            unsafe { libc::unlink(p.as_ptr()) };
        }
    }
}

/// Opens one FIFO read-write (we stay its reader and writer, so neither end ever sees EOF), non-blocking.
fn open_fifo(p: &Path) -> io::Result<OwnedFd> {
    let c = cpath(p)?;
    // SAFETY: a valid path.
    let fd = unsafe { libc::open(c.as_ptr(), libc::O_RDWR | libc::O_NONBLOCK | libc::O_CLOEXEC | libc::O_NOFOLLOW) };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: a fresh descriptor.
    let fd = unsafe { OwnedFd::from_raw_fd(fd) };
    // SAFETY: zeroed stat filled by fstat.
    let mut st = unsafe { std::mem::zeroed::<libc::stat>() };
    // SAFETY: an open descriptor and a stat buffer.
    if unsafe { libc::fstat(fd.as_raw_fd(), &mut st) } != 0 || !private_fifo(&st) {
        return Err(io::Error::from_raw_os_error(libc::EACCES));
    }
    Ok(fd)
}

/// Reads what `fd` holds without waiting; returns the bytes read (0: none).
fn drain(fd: RawFd, buf: &mut [u8]) -> usize {
    let mut total = 0;
    loop {
        // SAFETY: a valid buffer of its length.
        let n = unsafe { libc::read(fd, buf.as_mut_ptr().cast(), buf.len()) };
        if n <= 0 {
            return total;
        }
        total += n as usize;
    }
}

/// Bytes queued in a FIFO.
fn queued(fd: RawFd) -> usize {
    let mut n: libc::c_int = 0;
    // SAFETY: FIONREAD writes one int.
    if unsafe { libc::ioctl(fd, libc::FIONREAD as _, &mut n) } != 0 {
        return 0;
    }
    n.max(0) as usize
}

/// The PCM writer: mono periods in, stereo S16LE out, with the lead, the fade and the latency bound.
pub struct Writer {
    gain: f32,
    faded: u32,
    lead: bool,
    stereo: Vec<u8>,
    /// Frames written to the FIFO, read away (older than the bound) and lost to a full FIFO.
    pub written: u64,
    pub trimmed: u64,
    pub lost: u64,
}

impl Writer {
    pub fn new(headroom_db: f32) -> Self {
        let gain = 10f32.powf(-headroom_db.clamp(0.0, 60.0) / 20.0);
        Self {
            gain,
            faded: 0,
            lead: true,
            stereo: Vec::with_capacity((LEAD_FRAMES + PERIOD) * FRAME_BYTES),
            written: 0,
            trimmed: 0,
            lost: 0,
        }
    }

    /// A new recording: lead and fade again.
    pub fn restart(&mut self) {
        self.faded = 0;
        self.lead = true;
    }

    /// Fills `self.stereo` from `mono`.
    fn convert(&mut self, mono: &[i16]) {
        self.stereo.clear();
        if self.lead {
            self.stereo.resize(LEAD_FRAMES * FRAME_BYTES, 0);
        }
        for &s in mono {
            let mut v = f32::from(s) * self.gain;
            if self.faded < FADE_FRAMES {
                v = v * self.faded as f32 / FADE_FRAMES as f32;
                self.faded += 1;
            }
            let b = (v.round().clamp(-32768.0, 32767.0) as i16).to_le_bytes();
            self.stereo.extend_from_slice(&[b[0], b[1], b[0], b[1]]);
        }
    }

    /// Writes `mono` into the FIFO (`fd`, which we also read), keeping at most `bound` frames queued.
    pub fn push(&mut self, fd: RawFd, mono: &[i16], bound: usize, scratch: &mut [u8]) {
        if mono.is_empty() {
            return;
        }
        self.convert(mono);
        let new = self.stereo.len();
        let have = queued(fd);
        let limit = bound.max(MIN_BACKLOG_FRAMES).max(new / FRAME_BYTES) * FRAME_BYTES;
        if have + new > limit {
            // Oldest first. Every write and every read is whole frames, so the FIFO stays frame-aligned.
            let mut away = (have + new - limit).min(have) / FRAME_BYTES * FRAME_BYTES;
            while away > 0 {
                let take = away.min(scratch.len() / FRAME_BYTES * FRAME_BYTES);
                // SAFETY: a valid buffer of at least `take` bytes.
                let n = unsafe { libc::read(fd, scratch.as_mut_ptr().cast(), take) };
                if n <= 0 {
                    break;
                }
                self.trimmed += n as u64 / FRAME_BYTES as u64;
                away -= (n as usize).min(away);
            }
        }
        // SAFETY: a valid buffer; non-blocking; at most 2880 bytes, below PIPE_BUF: whole or nothing.
        let n = unsafe { libc::write(fd, self.stereo.as_ptr().cast(), new) };
        if n == new as isize {
            self.written += (new / FRAME_BYTES) as u64;
            self.lead = false;
        } else {
            self.lost += (new / FRAME_BYTES) as u64;
        }
    }
}

/// iOS's input cycle, from the requests: frames per request over the recording so far.
#[derive(Default)]
struct Cycle {
    since: Option<Instant>,
    requests: u64,
}

impl Cycle {
    fn add(&mut self, now: Instant, n: usize) {
        if self.since.is_none() {
            self.since = Some(now);
            return; // the first batch marks the start
        }
        self.requests += n as u64;
    }

    fn frames(&self, now: Instant) -> Option<usize> {
        let since = self.since?;
        if self.requests < 4 {
            return None;
        }
        Some((now.duration_since(since).as_secs_f64() * f64::from(RATE) / self.requests as f64) as usize)
    }

    /// The latency bound: two cycles, 10..100 ms.
    fn bound(&self, now: Instant) -> usize {
        self.frames(now).map_or(2 * 1024, |f| 2 * f).clamp(MIN_BACKLOG_FRAMES, MAX_BACKLOG_FRAMES)
    }
}

/// The running link.
pub struct MicLink {
    dir: PathBuf,
    stop: OwnedFd,
    stopped: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl MicLink {
    /// Makes the FIFOs in `dir` and serves them; `open` gives the capture backend at the first request.
    pub fn start(dir: PathBuf, headroom_db: f32, open: OpenBackend) -> Option<Self> {
        if let Err(e) = prepare(&dir) {
            loge!("ikernel: mic: off: cannot make the FIFOs in {}: {}", dir.display(), e);
            return None;
        }
        let pcm = open_fifo(&dir.join(PCM_FIFO));
        let demand = open_fifo(&dir.join(DEMAND_FIFO));
        let (pcm, demand) = match (pcm, demand) {
            (Ok(p), Ok(d)) => (p, d),
            (Err(e), _) | (_, Err(e)) => {
                loge!("ikernel: mic: off: {}: {}", dir.display(), e);
                remove(&dir);
                return None;
            }
        };
        // SAFETY: a non-blocking eventfd for stop.
        let efd = unsafe { libc::eventfd(0, libc::EFD_CLOEXEC | libc::EFD_NONBLOCK) };
        if efd < 0 {
            remove(&dir);
            return None;
        }
        // SAFETY: a fresh descriptor.
        let stop = unsafe { OwnedFd::from_raw_fd(efd) };
        let stop_rx = stop.try_clone().ok()?;
        let stopped = Arc::new(AtomicBool::new(false));
        let stopped_t = stopped.clone();
        logi!(
            "ikernel: mic: on: {} and {} in {} (headroom {:.0} dB)",
            PCM_FIFO,
            DEMAND_FIFO,
            dir.display(),
            headroom_db
        );
        let thread = std::thread::Builder::new()
            .name("xh-ik-mic".into())
            .spawn(move || serve(pcm, demand, stop_rx, stopped_t, headroom_db, open))
            .ok()?;
        Some(Self { dir, stop, stopped, thread: Some(thread) })
    }

    pub fn stop(&mut self) {
        self.stopped.store(true, Ordering::Release);
        let one: u64 = 1;
        // SAFETY: wakes poll(2) in serve.
        unsafe { libc::write(self.stop.as_raw_fd(), (&raw const one).cast(), 8) };
        if let Some(t) = self.thread.take() {
            let _ = t.join();
            remove(&self.dir);
        }
    }
}

impl Drop for MicLink {
    fn drop(&mut self) {
        self.stop();
    }
}

fn wait_readable(fds: &mut [libc::pollfd], timeout_ms: i32) -> bool {
    // SAFETY: valid pollfds.
    let r = unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, timeout_ms) };
    r > 0
}

struct Recording {
    backend: Arc<dyn AudioBackend>,
    started: Instant,
    last: Instant,
    cycle: Cycle,
    empty: u64,
}

fn serve(
    pcm: OwnedFd,
    demand: OwnedFd,
    stop: OwnedFd,
    stopped: Arc<AtomicBool>,
    headroom_db: f32,
    mut open: OpenBackend,
) {
    let mut requests = vec![0u8; 4096];
    let mut scratch = vec![0u8; 16 * 1024];
    let mut mono = [0i16; PERIOD];
    let mut writer = Writer::new(headroom_db);
    let mut backend: Option<Arc<dyn AudioBackend>> = None;
    let mut rec: Option<Recording> = None;
    let mut failed_at: Option<Instant> = None;
    // What a previous run of the session left is stale.
    drain(demand.as_raw_fd(), &mut requests);
    drain(pcm.as_raw_fd(), &mut scratch);
    while !stopped.load(Ordering::Acquire) {
        if rec.is_none() {
            // Idle: wait for a request or stop, no timer.
            let mut fds = [
                libc::pollfd { fd: demand.as_raw_fd(), events: libc::POLLIN, revents: 0 },
                libc::pollfd { fd: stop.as_raw_fd(), events: libc::POLLIN, revents: 0 },
            ];
            if !wait_readable(&mut fds, -1) {
                continue;
            }
            if fds[1].revents != 0 || stopped.load(Ordering::Acquire) {
                break;
            }
            let n = drain(demand.as_raw_fd(), &mut requests);
            let now = Instant::now();
            if n == 0 || failed_at.is_some_and(|t| now.duration_since(t) < RETRY) {
                continue;
            }
            if backend.is_none() {
                backend = open();
            }
            let Some(b) = backend.clone() else {
                loge!("ikernel: mic: iOS asks for input, but no capture helper started");
                failed_at = Some(now);
                continue;
            };
            drain(pcm.as_raw_fd(), &mut scratch);
            let t0 = Instant::now();
            if let Err(e) = b.start(false, RATE, 1) {
                loge!("ikernel: mic: cannot start the capture: errno {}", e);
                failed_at = Some(now);
                continue;
            }
            failed_at = None;
            writer.restart();
            let mut cycle = Cycle::default();
            cycle.add(now, n);
            logi!("ikernel: mic: iOS started recording: capture asked in {} ms", t0.elapsed().as_millis());
            rec = Some(Recording { backend: b, started: now, last: now, cycle, empty: 0 });
            continue;
        }
        let r = rec.as_mut().expect("recording");
        let got = r.backend.read(&mut mono); // up to 100 ms
        let now = Instant::now();
        let n = drain(demand.as_raw_fd(), &mut requests);
        if n > 0 {
            r.last = now;
            r.cycle.add(now, n);
        }
        let mut gone = false;
        if got > 0 {
            writer.push(pcm.as_raw_fd(), &mono[..got as usize], r.cycle.bound(now), &mut scratch);
        } else if got == 0 {
            r.empty += 1;
        } else {
            loge!("ikernel: mic: the capture helper is gone (errno {})", -got);
            gone = true;
        }
        let mut s = [libc::pollfd { fd: stop.as_raw_fd(), events: libc::POLLIN, revents: 0 }];
        let stopping = wait_readable(&mut s, 0) || stopped.load(Ordering::Acquire);
        if gone || stopping || now.duration_since(r.last) > IDLE {
            let r = rec.take().expect("recording");
            if !gone {
                let _ = r.backend.stop(false);
            } else {
                backend = None;
            }
            logi!(
                "ikernel: mic: recording ended after {:.1} s: {} frames to iOS, {} read away (latency bound {} frames, \
                 iOS cycle {} frames), {} lost to a full FIFO, {} empty helper reads",
                now.duration_since(r.started).as_secs_f32(),
                writer.written,
                writer.trimmed,
                r.cycle.bound(now),
                r.cycle.frames(now).unwrap_or(0),
                writer.lost,
                r.empty
            );
            writer.written = 0;
            writer.trimmed = 0;
            writer.lost = 0;
            if stopping {
                break;
            }
        }
    }
    if let Some(r) = rec.take() {
        let _ = r.backend.stop(false);
    }
    logi!("ikernel: mic: stopped");
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, AtomicUsize};

    fn temp_dir(tag: &str) -> PathBuf {
        static SEQ: AtomicU32 = AtomicU32::new(0);
        let n = SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("oneios-ik-mic-{tag}-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A capture backend: a ramp of 5 ms periods in real time, counting starts and stops.
    #[derive(Default)]
    struct FakeMic {
        starts: AtomicUsize,
        stops: AtomicUsize,
    }

    impl AudioBackend for FakeMic {
        fn start(&self, output: bool, rate: u32, channels: u32) -> Result<(), i32> {
            assert!(!output);
            assert_eq!((rate, channels), (48_000, 1));
            self.starts.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }
        fn stop(&self, output: bool) -> Result<(), i32> {
            assert!(!output);
            self.stops.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }
        fn write(&self, _: &[i16]) -> usize {
            0
        }
        fn read(&self, pcm: &mut [i16]) -> i32 {
            std::thread::sleep(Duration::from_millis(5));
            pcm.fill(8000);
            pcm.len() as i32
        }
    }

    fn guest_open(dir: &Path, name: &str, flags: i32) -> OwnedFd {
        let c = cpath(&dir.join(name)).unwrap();
        // SAFETY: a valid path.
        let fd = unsafe { libc::open(c.as_ptr(), flags | libc::O_NONBLOCK | libc::O_CLOEXEC) };
        assert!(fd >= 0, "{name}: {}", io::Error::last_os_error());
        // SAFETY: fresh.
        unsafe { OwnedFd::from_raw_fd(fd) }
    }

    #[test]
    fn prepare_makes_private_fifos_and_remove_takes_them() {
        let dir = temp_dir("prep");
        prepare(&dir).unwrap();
        for name in [PCM_FIFO, DEMAND_FIFO] {
            let c = cpath(&dir.join(name)).unwrap();
            // SAFETY: zeroed stat.
            let mut st = unsafe { std::mem::zeroed::<libc::stat>() };
            // SAFETY: valid path and buffer.
            assert_eq!(unsafe { libc::lstat(c.as_ptr(), &mut st) }, 0);
            assert!(private_fifo(&st), "{name}");
        }
        prepare(&dir).unwrap(); // again: they exist, still fine
        remove(&dir);
        assert!(!dir.join(PCM_FIFO).exists() && !dir.join(DEMAND_FIFO).exists());
        // A regular file in the FIFO's place is refused, not used.
        std::fs::write(dir.join(PCM_FIFO), b"x").unwrap();
        assert!(prepare(&dir).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn writer_doubles_to_stereo_with_lead_fade_and_headroom() {
        let dir = temp_dir("writer");
        prepare(&dir).unwrap();
        let fd = open_fifo(&dir.join(PCM_FIFO)).unwrap();
        let mut w = Writer::new(DEFAULT_HEADROOM_DB);
        let mut scratch = vec![0u8; 4096];
        w.push(fd.as_raw_fd(), &[16000; PERIOD], MAX_BACKLOG_FRAMES, &mut scratch);
        let mut out = vec![0u8; 64 * 1024];
        let n = drain(fd.as_raw_fd(), &mut out);
        assert_eq!(n, (LEAD_FRAMES + PERIOD) * FRAME_BYTES);
        let frames: Vec<(i16, i16)> = out[..n]
            .as_chunks::<4>()
            .0
            .iter()
            .map(|c| (i16::from_le_bytes([c[0], c[1]]), i16::from_le_bytes([c[2], c[3]])))
            .collect();
        assert!(frames[..LEAD_FRAMES].iter().all(|&f| f == (0, 0)), "10 ms lead of silence");
        assert!(frames.iter().all(|&(l, r)| l == r), "mono doubled");
        assert_eq!(frames[LEAD_FRAMES].0, 0, "fade starts at 0");
        let full = (16000.0 * 10f32.powf(-18.0 / 20.0)).round() as i16;
        assert_eq!(frames.last().unwrap().0, full, "-18 dB after the fade");
        // The next period has no lead.
        w.push(fd.as_raw_fd(), &[16000; PERIOD], MAX_BACKLOG_FRAMES, &mut scratch);
        assert_eq!(drain(fd.as_raw_fd(), &mut out), PERIOD * FRAME_BYTES);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn writer_bounds_latency_by_reading_the_oldest_away() {
        let dir = temp_dir("bound");
        prepare(&dir).unwrap();
        let fd = open_fifo(&dir.join(PCM_FIFO)).unwrap();
        let mut w = Writer::new(0.0);
        let mut scratch = vec![0u8; 4096];
        // Nobody reads for 1 s: 200 periods.
        for i in 0..200 {
            w.push(fd.as_raw_fd(), &[i as i16 + 1; PERIOD], 960, &mut scratch);
        }
        let q = queued(fd.as_raw_fd());
        assert!(q <= 960 * FRAME_BYTES, "queued {q} bytes, bound 960 frames");
        assert_eq!(q % FRAME_BYTES, 0);
        assert_eq!(w.lost, 0);
        assert!(w.trimmed > 0);
        // What is left is the newest: the last period's value at the end.
        let mut out = vec![0u8; 64 * 1024];
        let n = drain(fd.as_raw_fd(), &mut out);
        assert_eq!(i16::from_le_bytes([out[n - 2], out[n - 1]]), 200);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn cycle_bound_follows_the_request_rate() {
        let t0 = Instant::now();
        let mut c = Cycle::default();
        assert_eq!(c.bound(t0), 2048);
        c.add(t0, 1);
        // 10 requests in 100 ms: a 10 ms cycle (480 frames), bound 960.
        c.add(t0 + Duration::from_millis(100), 10);
        assert_eq!(c.frames(t0 + Duration::from_millis(100)), Some(480));
        assert_eq!(c.bound(t0 + Duration::from_millis(100)), 960);
        // A very slow reader is capped at 100 ms.
        let mut slow = Cycle::default();
        slow.add(t0, 1);
        slow.add(t0 + Duration::from_secs(4), 4);
        assert_eq!(slow.bound(t0 + Duration::from_secs(4)), MAX_BACKLOG_FRAMES);
    }

    #[test]
    fn link_captures_on_demand_and_stops_when_requests_end() {
        let dir = temp_dir("link");
        let fake = Arc::new(FakeMic::default());
        let opened = Arc::new(AtomicUsize::new(0));
        let (f, o) = (fake.clone(), opened.clone());
        let mut link = MicLink::start(
            dir.clone(),
            0.0,
            Box::new(move || {
                o.fetch_add(1, Ordering::SeqCst);
                Some(f.clone() as Arc<dyn AudioBackend>)
            }),
        )
        .unwrap();
        // iOS's driver: PCM read-only, demand read-write, both non-blocking.
        let pcm = guest_open(&dir, PCM_FIFO, libc::O_RDONLY);
        let demand = guest_open(&dir, DEMAND_FIFO, libc::O_RDWR);
        // No request: no capture.
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(fake.starts.load(Ordering::SeqCst), 0);
        // 30 cycles of 10 ms: a request, then a read of what is there.
        let mut got = 0usize;
        let mut buf = vec![0u8; 480 * FRAME_BYTES];
        for _ in 0..30 {
            // SAFETY: one byte.
            unsafe { libc::write(demand.as_raw_fd(), b"R".as_ptr().cast(), 1) };
            std::thread::sleep(Duration::from_millis(10));
            // SAFETY: a valid buffer.
            let n = unsafe { libc::read(pcm.as_raw_fd(), buf.as_mut_ptr().cast(), buf.len()) };
            if n > 0 {
                assert_eq!(n as usize % FRAME_BYTES, 0);
                got += n as usize;
            }
            assert!(queued(pcm.as_raw_fd()) <= MAX_BACKLOG_FRAMES * FRAME_BYTES);
        }
        assert_eq!(fake.starts.load(Ordering::SeqCst), 1);
        assert_eq!(opened.load(Ordering::SeqCst), 1);
        assert!(got > 100 * FRAME_BYTES, "iOS got {got} bytes");
        // Requests end: the capture stops after 200 ms.
        std::thread::sleep(Duration::from_millis(400));
        assert_eq!(fake.stops.load(Ordering::SeqCst), 1);
        // A new recording starts the capture again, with the same helper.
        // SAFETY: one byte.
        unsafe { libc::write(demand.as_raw_fd(), b"R".as_ptr().cast(), 1) };
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(fake.starts.load(Ordering::SeqCst), 2);
        assert_eq!(opened.load(Ordering::SeqCst), 1);
        link.stop();
        assert_eq!(fake.stops.load(Ordering::SeqCst), 2, "stop ends the capture");
        assert!(!dir.join(PCM_FIFO).exists(), "FIFOs removed at the end");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn restarting_mic_link_via_take_then_start_preserves_new_fifos() {
        let dir = temp_dir("restart");
        let make_open =
            |fake: Arc<FakeMic>| -> OpenBackend { Box::new(move || Some(fake.clone() as Arc<dyn AudioBackend>)) };

        let mut slot: Option<MicLink> = MicLink::start(dir.clone(), 0.0, make_open(Arc::new(FakeMic::default())));
        assert!(slot.is_some());
        assert!(dir.join(PCM_FIFO).exists() && dir.join(DEMAND_FIFO).exists());

        // Drop the old MicLink before creating the replacement so the old Drop never unlinks the new FIFOs.
        let fake2 = Arc::new(FakeMic::default());
        drop(slot.take());
        assert!(!dir.join(PCM_FIFO).exists() && !dir.join(DEMAND_FIFO).exists());
        slot = MicLink::start(dir.clone(), 0.0, make_open(fake2.clone()));
        assert!(slot.is_some());
        assert!(dir.join(PCM_FIFO).exists(), "new mic-pcm.fifo must exist after restart");
        assert!(dir.join(DEMAND_FIFO).exists(), "new mic-demand.fifo must exist after restart");

        // Also verify that dropping an already-stopped MicLink after a replacement started leaves the new FIFOs intact.
        let mut stopped_old = slot.take().unwrap();
        stopped_old.stop();
        let fake3 = Arc::new(FakeMic::default());
        let mut current = MicLink::start(dir.clone(), 0.0, make_open(fake3.clone())).unwrap();
        drop(stopped_old);
        assert!(dir.join(PCM_FIFO).exists(), "dropping already-stopped MicLink must not unlink replacement PCM FIFO");
        assert!(
            dir.join(DEMAND_FIFO).exists(),
            "dropping already-stopped MicLink must not unlink replacement demand FIFO"
        );

        let pcm = guest_open(&dir, PCM_FIFO, libc::O_RDONLY);
        let demand = guest_open(&dir, DEMAND_FIFO, libc::O_RDWR);
        // Send demand pulses until serve() exits its startup drain and delivers PCM frames.
        let mut buf = [0u8; 64];
        let mut got = 0usize;
        for _ in 0..30 {
            // SAFETY: one byte demand signal.
            unsafe { libc::write(demand.as_raw_fd(), b"R".as_ptr().cast(), 1) };
            std::thread::sleep(Duration::from_millis(10));
            // SAFETY: valid buffer.
            let n = unsafe { libc::read(pcm.as_raw_fd(), buf.as_mut_ptr().cast(), buf.len()) };
            if n > 0 {
                got += n as usize;
                break;
            }
        }
        assert_eq!(fake3.starts.load(Ordering::SeqCst), 1);
        assert!(got > 0, "replacement MicLink must serve PCM after restart");

        current.stop();
        assert!(!dir.join(PCM_FIFO).exists() && !dir.join(DEMAND_FIFO).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
