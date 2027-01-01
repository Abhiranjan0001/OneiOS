// SPDX-License-Identifier: MIT
//! oneios-audio: the AAudio end of the audio bridge (C: audio/aaudio_helper.c; audio/backend.rs explains why it is a
//! process). Run by xnuhost as `oneios-audio FD`: FD is a SOCK_SEQPACKET socket carrying audio/proto.rs. AAudio itself
//! is behind the [`AAudio`] and [`AStream`] traits: the NDK's in the bin (audio/oneios_audio.rs), a fake in the test.
//!
//! Output: 48 kHz S16 stereo periods from the guest go into a ring. A writer thread of this process (normal priority)
//! moves them into AAudio in chunks of 240 frames with a blocking AAudioStream_write. What decides the latency is the
//! level: the frames in the ring plus those AAudio holds and its server has not read yet.
//! Native IDAU playback (AU_START_PASSTHROUGH) keeps the samples and their spacing intact. AAudio consumes silence
//! until its first read, so a dead MMAP stream cannot swallow the start of a sound. The writer sends even a partial
//! chunk unchanged. After the endpoint drains, it bridges short gaps with silence, then pauses AAudio and sleeps
//! until more PCM arrives (ONEIOS_AUDIO_NATIVE_IDLE=0 keeps continuous playback). The drift and silence policies
//! below apply to hosted virtio-snd, which runs on its own clock.
//!   - The server's pulls: a normal mixer track is read by AudioFlinger's mixer a whole mixer period at a time
//!     (AAudioStream_getFramesRead jumps by it: 1600 frames, 33 ms, on the phone's primary output [I]), and the mixer
//!     takes a track's frames only when it holds a whole period. The writer watches the jumps: their size (the median
//!     of the last 16) and the time of the last one. The level the stream needs is then the frames the next pull takes
//!     that have come in since the last one, plus a margin (the target): right after a pull only the target. Until the
//!     pulls are seen (a new stream) it is the old, phase-blind rule: one AAudio burst plus the target at every moment,
//!     which averages half a period more (and up to a whole one) than needed.
//!   - Before the guest's first chunk, and after AAudio ran dry (an underrun: the missing part is silence), silence
//!     fills the level to that need (priming). Each underrun raises the target by 5 ms, to at most 80 ms; each 20 s
//!     (ONEIOS_AUDIO_TARGET_DECAY_S) without one lowers it by 5 ms, back to ONEIOS_AUDIO_TARGET_MS (20).
//!   - Clock drift and excess: while the level (averaged over about 1 s) is more than 5 ms above the need, each chunk of
//!     240 ring frames is played as 239 frames (237 above 10 ms: 1.25 %), and as 241 while it is 5 ms below (linear
//!     interpolation, never by cutting sound). A new stream starts 20-40 ms above (AudioFlinger's start threshold and
//!     the phase of its first pull), which goes in 2-3 s. Until the pulls are seen, the old reference stands: the level
//!     1 s after the start, and a ring above the target plus 10 ms is played faster.
//!   - AAudio's buffer size (AudioFlinger's start threshold, and the most a blocking write leaves queued) is a burst
//!     plus the target plus one chunk (ONEIOS_AUDIO_BURSTS=N: N bursts instead), set again when the target moves.
//!   - Silence is cut, sound is not: while the level is more than 10 ms above the need, a chunk at the ring's head that
//!     is digital silence (every sample within +-1) is dropped. A backlog (a new track's stall of about 200 ms, a burst
//!     of late periods) thus goes at the first pause of the sound instead of over 16 s of faster playing.
//!   - A ring that holds more than the target plus 60 ms drops its oldest audio down to the target (an overflow). Until
//!     the server has taken the stream's first frames the limit is the whole ring (500 ms), then what the stall left
//!     plus 40 ms, shrinking as it plays: on the phone a cut there lost the first 120 ms of iOS's first sound;
//!   - the guest's STOP keeps the stream open for ONEIOS_AUDIO_LINGER_S (60 s): what the ring still holds plays, then
//!     silence; iOS starts and stops its device around each sound, and a reopened track stalls again (the open and the
//!     new track's first ~200 ms before the server takes frames). Then it is closed. 60 s covers a typing or a browsing
//!     session's pauses; the price is the phone's speaker path kept on with silence for that minute.
//!
//! Input: iKernel prepares one stopped shared AudioRecord at boot (mono PCM16, 48 kHz, VOICE_RECOGNITION).
//! START and STOP gate actual capture. The reader sends 240-frame periods to xnuhost. A late open cannot
//! start after cancellation. Hosted virtio-snd retains its own device compatibility policy.
//! A STOP keeps the started native input running for ONEIOS_AUDIO_MIC_LINGER_S (60 s, 0: off), its periods read and
//! dropped; a START within it only turns sending back on (#483, #484: `requestStart` of the stopped AudioRecord took
//! 5.0-5.2 s each time on the Fold5 and the S26 Ultra with system_server stopped). A start that returns after the
//! guest's STOP is kept running the same way. Then it is stopped and parked as before.
//!
//! Host speaker volume (fix-audio-volume, 2026-11-22; native iKernel takeover, 2026-12-21): both hosted virtio-snd
//! (Speaker hardware volume control in guest) and native iKernel stereo PCM (IDVL gain applied once in xnuhost or on
//! AU_NATIVE_LEVEL_PCM) scale audio by iOS's volume before AAudio. During Android takeover (`!system_server_up()`,
//! unless `ONEIOS_AUDIO_HOST_VOLUME=keep`), the helper sets One UI's live media index on the speaker to its maximum at
//! speaker open (including `initStreamVolume` recovery if `audioserver` restarted without `system_server`) and puts
//! One UI's original index back at its end (host_volume_full / host_volume_restore below). This avoids double
//! attenuation (or complete silence when One UI was muted at 0/15) across Android 14-17 without modifying One UI's
//! saved volume settings.
//! The way back (fix-audio-volume-restore, 2026-12-12): the index is put back on normal and handled-signal exits (the
//! handler sets a flag; the receive loop leaves through the tail that restores it), and a pin the audio policy did not
//! answer when the speaker opened is asked for again at the next open rather than given up for the run.
//!
//!
//! The way back to One UI (docs/hardware.md section 6): no thread of this process may run realtime. AAudio makes a
//! realtime (SCHED_FIFO) thread only for a data callback (AudioStream::createThread_l -> registerThread, which asks
//! system_server's scheduling_policy service; in a session that service is gone). So: no data callback, ever: one
//! blocking writer thread at SCHED_OTHER, with a uclamp.min boost (ONEIOS_AUDIO_UCLAMP, 512 of 1024: the governor's
//! clock and the placement, never a policy change).
//!
//! The speaker's path (since 2026-11-15, fix-audio-latency; AOSP main read, not One UI's own build):
//!   1. MMAP exclusive (the default, ONEIOS_AUDIO_MMAP=exclusive): LOW_LATENCY, sharing EXCLUSIVE, MMAP allowed
//!      (AAudio_setMMapPolicy AUTO). The DSP reads our buffer itself (the `mmap_no_irq_out` port): no mixer and no
//!      thread in between, and nothing asks for a priority. Our writer keeps the buffer ahead of the DSP's read; the
//!      level is the target above the frames the DSP takes before the guest's next period.
//!   2. MMAP shared only while system_server runs (ONEIOS_AUDIO_MMAP=shared asks it first): its mixer is audioserver's
//!      AAudio endpoint thread, which registers itself (-> android::requestPriority), and without the scheduling_policy
//!      service that call waits for it forever. A stream opened shared in a session is closed before its start and
//!      opened again on 3.
//!   3. Legacy (ONEIOS_AUDIO_MMAP=off, or 1 and 2 not given): MMAP refused (AAudio_setMMapPolicy NEVER), LOW_LATENCY on
//!      a normal mixer track (libaudioclient takes FAST off a synchronous native writer; what LOW_LATENCY still sends
//!      is AUDIO_OUTPUT_FLAG_RAW). ONEIOS_AUDIO_PERF=none: performance mode NONE (the path before 2026-11-15).
//!
//! A stream whose server takes no frames: on the S25's HAL an MMAP exclusive stream sometimes never leaves STARTING (no
//! timestamp, every blocking write times out with 0, the DSP never reads: sessions 3, 4 and 5), and the writer would
//! drop every guest period for as long as the track lingered. Two places notice and reopen the speaker on 3, once for
//! the helper's run (mmap_dead below): the probe, when the writer says the stream is dead or after 1.5 s with no read
//! (before the guest's boot, so iOS's first sound already finds the mixer track; the boot costs about a second more),
//! and the writer, when three writes in a
//! row take nothing (600 ms: the stream never started, so AAudio holds nothing) or AAudio holds frames the server has
//! not read for 1 s (it stopped; the receive loop closes the stream and opens the mixer track while the guest's stream
//! stays up: a gap of the ring's fill). Native playback uses a shorter 300 ms stall budget and reserves
//! room for carried PCM on reopen. The fallback is logged; after it no open asks for MMAP again. An MMAP stream whose
//! requestStart fails (a HAL without a route for it) is opened again on 3 at once, in the same way.
//!
//! The speaker's open off the receive loop (#551): it runs on an `audio-open` thread; the loop waits for it up to
//! ONEIOS_AUDIO_OPEN_WAIT_MS (500), then goes on reading xnuhost (the newest 250 ms kept for the stream) and takes the
//! stream when it returns. A NO_SERVICE, DISCONNECTED or TIMEOUT failure is tried again with a backoff (OpenRetry),
//! only once servicemanager has media.audio_flinger and media.audio_policy; MMAP is skipped while media.aaudio is
//! missing. Periods with no stream are counted (one line per 10 s). The `audio services:` line at the start says which
//! services are registered.
//!
//! And a guard: every thread of the process is checked after each start and every 10 s, and one found SCHED_FIFO or
//! SCHED_RR is set back to SCHED_OTHER (logged).
//!
//! End to end (the `end-to-end` of the speaker's report): iOS's sample time to the speaker. The guest's engine hands
//! each period on at a fixed time of its clock, on the same counter as the host's CLOCK_MONOTONIC_RAW; the earliest
//! arrival of the last 1-2 s fixes that schedule, each period's lateness is its arrival against it, and the host's part
//! is what the ring and AAudio hold ahead of it when it arrives (AAudioStream_getTimestamp: written but not yet
//! presented).
//!
//! The probe (AU_PROBE, xnuhost before the boot): the speaker stream opened in silence, its latency measured and sent
//! back, so the kernel publishes the host's measured latency as the device's output latency. A stream that takes no
//! frame (the writer's 600 ms, or the probe's 1.5 s) is reopened on 3 (above); a mixer track's silence is not measured
//! (0: the guest's first period starts it).
//!
//!
//! Log lines: "oneios-audio: ..." on stderr (xnuhost's log): each stream's open (its mode), the server's pulls once they
//! are seen, target changes, a report every 10 s while a stream runs, and one at its stop: frames, underruns,
//! overflows, slips, silence cut, the ring's fill, the level against its need, the latency.

#[cfg(test)]
#[path = "speaker_handoff.rs"]
mod speaker_handoff;

use super::backend::{RejectSummary, RejectTally};
use super::idle::NativeIdle;
use super::proto::{
    AuHeader, AU_HEADER, AU_LATENCY, AU_MAX_FRAMES, AU_NATIVE_LEVEL_PCM, AU_PCM, AU_PREPARE_INPUT, AU_PROBE, AU_START,
    AU_START_PASSTHROUGH, AU_STATE, AU_STOP, AU_TOLD,
};
use crate::proto::Wire;
use std::collections::VecDeque;
use std::os::fd::{AsRawFd, OwnedFd};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU64, AtomicU8, Ordering};
use std::sync::{mpsc, Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::Duration;
use xh_core::sys::{errno, strerror};
use xh_core::time;

// ---- AAudio, as the helper sees it ----------------------------------------------------------------
pub const AAUDIO_OK: i32 = 0;
/// AAUDIO_ERROR_DISCONNECTED (aaudio/AAudio.h): route change, preemption, or HAL disconnect.
/// A disconnected stream never recovers and must be closed and reopened.
pub const AAUDIO_ERROR_DISCONNECTED: i32 = -899;
/// AAUDIO_ERROR_TIMEOUT (aaudio/AAudio.h).
pub const AAUDIO_ERROR_TIMEOUT: i32 = -885;
/// AAUDIO_ERROR_NO_SERVICE (aaudio/AAudio.h): audioserver's services did not answer (#551: Android takeover on phones
/// whose audioserver had not registered them yet).
pub const AAUDIO_ERROR_NO_SERVICE: i32 = -881;

/// An open that failed this way is tried again (#551): the services come up later, a route comes back.
pub fn open_error_retryable(rc: i32) -> bool {
    matches!(rc, AAUDIO_ERROR_NO_SERVICE | AAUDIO_ERROR_DISCONNECTED | AAUDIO_ERROR_TIMEOUT)
}

/// audioserver's services in servicemanager (AServiceManager_checkService: a lookup that never waits), #551.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AudioServices {
    pub flinger: bool,
    pub policy: bool,
    /// AAudio's MMAP service (audioserver registers it only where MMAP is configured).
    pub aaudio: bool,
}

/// The names, in [`AudioServices`]'s order.
pub const AUDIO_SERVICE_NAMES: [&str; 3] = ["media.audio_flinger", "media.audio_policy", "media.aaudio"];

impl AudioServices {
    /// What any stream needs: AudioFlinger and the audio policy. A stream opened before they are registered waits
    /// inside libaudioclient's lookups, then fails with AAUDIO_ERROR_NO_SERVICE (#551).
    pub fn ready(&self) -> bool {
        self.flinger && self.policy
    }

    /// "media.audio_flinger registered, media.audio_policy missing, media.aaudio missing"
    pub fn line(&self) -> String {
        let mut out = String::new();
        for (name, there) in AUDIO_SERVICE_NAMES.iter().zip([self.flinger, self.policy, self.aaudio]) {
            if !out.is_empty() {
                out.push_str(", ");
            }
            out.push_str(name);
            out.push_str(if there { " registered" } else { " missing" });
        }
        out
    }
}

/// When the speaker's open is tried again after a retryable failure (#551): 0.5 s, then twice as long each time, at
/// most 30 s; and while the services it needs are not registered, no open at all (it would only wait inside AAudio):
/// a look every [`OpenRetry::SERVICES_S`] instead, and the open as soon as they are there.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct OpenRetry {
    /// Failed opens so far.
    pub failures: u32,
    /// When the next try is due (CLOCK_MONOTONIC, s).
    pub next_at: f64,
}

impl OpenRetry {
    pub const FIRST_S: f64 = 0.5;
    pub const MAX_S: f64 = 30.0;
    pub const SERVICES_S: f64 = 1.0;

    /// An open failed at `now`: the delay until the next try (s).
    pub fn failed(&mut self, now: f64) -> f64 {
        let delay = (Self::FIRST_S * f64::from(1u32 << self.failures.min(16))).min(Self::MAX_S);
        self.failures += 1;
        self.next_at = now + delay;
        delay
    }

    /// Whether to open at `now`, given what servicemanager says (None: not known, the open goes ahead). A due try that
    /// finds the services missing waits [`OpenRetry::SERVICES_S`] and looks again, without opening.
    pub fn due(&mut self, now: f64, services: Option<AudioServices>) -> bool {
        if now < self.next_at {
            return false;
        }
        if services.is_some_and(|s| !s.ready()) {
            self.next_at = now + Self::SERVICES_S;
            return false;
        }
        true
    }
}

pub const PERF_NONE: i32 = 10;
pub const PERF_POWER_SAVING: i32 = 11;
pub const PERF_LOW_LATENCY: i32 = 12;
pub const SHARING_EXCLUSIVE: i32 = 0;
pub const SHARING_SHARED: i32 = 1;
/// AAudio_setMMapPolicy's values (AAudioTesting.h).
pub const POLICY_NEVER: i32 = 1;
pub const POLICY_AUTO: i32 = 2;
/// AAudio input presets (aaudio/AAudio.h).
pub const INPUT_PRESET_GENERIC: i32 = 1;
pub const INPUT_PRESET_CAMCORDER: i32 = 5;
pub const INPUT_PRESET_VOICE_RECOGNITION: i32 = 6;
pub const INPUT_PRESET_UNPROCESSED: i32 = 9;
/// AAudio stream states (aaudio/AAudio.h `aaudio_stream_state_t`).
pub const AAUDIO_STATE_STARTING: i32 = 3;
pub const AAUDIO_STATE_STARTED: i32 = 4;
pub const AAUDIO_STATE_STOPPING: i32 = 9;
pub const AAUDIO_STATE_STOPPED: i32 = 10;

/// Wait up to `timeout` for an AAudio input stream to reach `STOPPED` after `requestStop()`.
///
/// Android's `AAudioStream_requestStop()` is asynchronous and can leave the stream transiently in
/// `STARTING` or `STARTED` before entering `STOPPING` -> `STOPPED`. Query the live state and loop
/// `waitForStateChange` across transitional states rather than assuming `STOPPING` immediately.
pub fn wait_for_input_stopped(
    timeout: Duration,
    mut get_state: impl FnMut() -> i32,
    mut wait_change: impl FnMut(i32, i64) -> Result<i32, i32>,
) -> bool {
    let deadline = std::time::Instant::now() + timeout;
    let mut state = get_state();
    loop {
        if state == AAUDIO_STATE_STOPPED {
            return true;
        }
        if !matches!(state, AAUDIO_STATE_STARTING | AAUDIO_STATE_STARTED | AAUDIO_STATE_STOPPING) {
            return false;
        }
        let remaining = deadline.saturating_duration_since(std::time::Instant::now());
        if remaining.is_zero() {
            return get_state() == AAUDIO_STATE_STOPPED;
        }
        let timeout_ns = remaining.as_nanos().min(i64::MAX as u128) as i64;
        match wait_change(state, timeout_ns) {
            Ok(next) if next != state => state = next,
            Ok(_) => return get_state() == AAUDIO_STATE_STOPPED,
            Err(_) => return get_state() == AAUDIO_STATE_STOPPED,
        }
    }
}

/// What a stream is opened with (the builder's settings; the format is always PCM_I16, the speaker usage MEDIA and
/// content MUSIC, the microphone preset from `input_preset`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StreamRequest {
    pub output: bool,
    pub rate: u32,
    pub channels: u32,
    pub perf: i32,
    pub sharing: i32,
    pub input_preset: i32,
    /// Zero leaves the buffer capacity to Android. iDroid requests at least
    /// 7680 bytes for mono PCM16, i.e. 3840 frames.
    pub capacity_frames: i32,
}

/// Which of libaudioclient's AudioSystem volume calls were found (by their mangled names).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct VolumeCalls {
    pub get: bool,
    pub max: bool,
    pub set: bool,
    pub set_muted: bool,
    /// AudioSystem::initStreamVolume (a policy that no AudioService initialized: fix-audio-silent-policy).
    pub init: bool,
}

/// AAudio and the process-wide calls next to it. Results are AAudio's (0 OK, negative errors).
pub trait AAudio: Send + Sync {
    fn open(&self, r: &StreamRequest) -> Result<Arc<dyn AStream>, i32>;
    fn result_text(&self, rc: i32) -> String;
    /// AAudio_setMMapPolicy (process-wide, read at each open); None when libaaudio does not export it.
    fn set_mmap_policy(&self, policy: i32) -> Option<i32>;
    fn volume_calls(&self) -> VolumeCalls;
    /// getVolumeIndexForAttributes(media, speaker): (status, index).
    fn volume_index(&self) -> (i32, i32);
    /// getMaxVolumeIndexForAttributes(media): (status, index).
    fn volume_max(&self) -> (i32, i32);
    /// setVolumeIndexForAttributes(media, index, [muted false,] speaker): its status. The `muted` form when there is one.
    fn set_volume_index(&self, index: i32) -> i32;
    /// Speaker lease only: never write the independent mute flag. No generic setter fallback.
    fn set_speaker_index_only(&self, _index: i32) -> i32 {
        -libc::ENOTSUP
    }
    /// initStreamVolume(STREAM_MUSIC, 0, steps), steps AudioService's (ro.config.media_vol_steps, else 15): (status,
    /// steps). Only when [`VolumeCalls::init`].
    fn init_volume(&self) -> (i32, i32);
    /// Which of audioserver's services servicemanager has (a check that never waits); None: not known (the lookup is
    /// missing), and the helper then opens as before.
    fn audio_services(&self) -> Option<AudioServices> {
        None
    }
}

/// One AAudio stream; every call may come from any thread (AAudio's own rules).
pub trait AStream: Send + Sync {
    fn request_start(&self) -> i32;
    fn request_stop(&self) -> i32;
    /// Speaker writer only. True means PAUSED, false leaves an unsupported route running.
    /// An uncertain transition or lost route needs a fresh stream on the next packet.
    fn pause_output(&self) -> Result<bool, i32> {
        Ok(false)
    }
    /// A stream may be reused only after a confirmed STOP, with the reader joined.
    fn input_stopped(&self) -> bool {
        false
    }
    fn close(&self);
    /// A blocking write of `frames` interleaved frames from `pcm`: frames written, or a negative error.
    fn write(&self, pcm: &[i16], frames: i32, timeout_ns: i64) -> i32;
    fn read(&self, pcm: &mut [i16], frames: i32, timeout_ns: i64) -> i32;
    fn set_buffer_size(&self, frames: i32) -> i32;
    /// AAudioStream_getTimestamp(CLOCK_MONOTONIC): (position, time_ns), None when it has none.
    fn timestamp(&self) -> Option<(i64, i64)>;
    fn frames_per_burst(&self) -> i32;
    fn buffer_size(&self) -> i32;
    fn buffer_capacity(&self) -> i32;
    fn sample_rate(&self) -> i32;
    fn channel_count(&self) -> i32;
    fn device_id(&self) -> i32;
    fn session_id(&self) -> i32;
    fn xrun_count(&self) -> i32;
    fn sharing_mode(&self) -> i32;
    fn performance_mode(&self) -> i32;
    fn frames_written(&self) -> i64;
    fn frames_read(&self) -> i64;
    /// AAudioStream_isMMapUsed: 1, 0, or -1 when libaaudio does not export it.
    fn mmap_used(&self) -> i32;
}

// ---- the numbers ----------------------------------------------------------------------------------
pub const RATE: u32 = 48000;
/// 500 ms of stereo at 48 kHz (a new track's stall and a burst)
pub const RING_FRAMES: u32 = 24000;
/// Boot 37 filled 24,000 frames and displaced another 32,816 within one sound.
/// Allocate room for a 1.5 s burst at native START, independently of the 32 ms playback target.
const NATIVE_RING_FRAMES: u32 = RATE * 3 / 2;
/// Boot 39 carried 401 ms through an MMAP stall. Allow up to 500 ms in addition to a new
/// burst, bounded across repeated route changes. This never enters the writer's priming target.
const NATIVE_CARRY_FRAMES: u32 = RATE / 2;
/// the largest AAudio burst taken as it is
const MAX_BURST: u32 = 9600;
const IN_PERIOD: usize = 240;
/// the writer's unit (one guest period)
pub const CHUNK: u32 = 240;
/// Three native 512-frame periods. Boot 35 measured up to 19.9 ms mean lateness across an active interval.
const NATIVE_TARGET_MS: u32 = 32;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Start {
    Normal,
    Capture(u8),
    PrefillProbe,
    Passthrough,
    ResumePassthrough,
}

enum SpeakerResume {
    PauseUnsupported,
    Started { read_before_start: i64 },
    Exit,
}

struct MicOpen {
    generation: u64,
    prepared: Option<Arc<dyn AStream>>,
    keep_on_cancel: bool,
    parked: Option<Arc<dyn AStream>>,
    open_ms: u64,
    start_ms: u64,
}

/// What a speaker open on its own thread gives back (#551).
struct OpenDone {
    stream: Option<Arc<dyn AStream>>,
    /// AAudio's result when it failed (0: no result known).
    rc: i32,
    ms: u64,
}

/// The speaker's open off the receive loop and its retries (#551). `gen` moves at each START and STOP of the speaker:
/// an open that returns for an older number is closed (or taken over when the same stream is wanted again).
#[derive(Default)]
struct OutOpen {
    /// The open in flight on its thread.
    rx: Option<mpsc::Receiver<OpenDone>>,
    /// The number, rate, channels and prefill of the open in flight.
    flight: (u64, u32, u32, bool),
    /// When it began (CLOCK_MONOTONIC, s), and whether the receive loop already said it went on without it.
    since: f64,
    /// What the receive loop wants open: rate, channels, prefill, passthrough (None: nothing).
    want: Option<(u32, u32, bool, bool)>,
    gen: u64,
    /// After a retryable failure: when to open again.
    retry: Option<OpenRetry>,
    /// The services were missing at the last due try (said once per change).
    waiting_services: bool,
}

enum OutOpened {
    Ready(Arc<dyn AStream>),
    /// Still in AAudio: the receive loop takes it when it returns.
    Pending,
    Failed,
}

/// While the speaker's open is pending, the receive loop keeps the newest guest periods up to this long in the ring
/// (what a socket of a blocked loop used to hold); older ones are dropped and counted (#551).
const PENDING_HOLD_MS: u32 = 250;

pub const fn frames_ms(f: u32) -> u32 {
    (f as u64 * 1000 / RATE as u64) as u32
}
/// The largest magnitude of the S16 samples `pcm` and `peak` (0 to 32768: -32768 is 32768).
pub fn pcm_peak(pcm: &[i16], peak: u32) -> u32 {
    pcm.iter().fold(peak, |p, s| p.max(u32::from(s.unsigned_abs())))
}

/// The speaker report's guest signal: "guest PCM peak N/32768 in M frames", or that none came. A peak of 0 in frames
/// that came is a silent guest (iOS sends zeros); a peak above 0 with nothing heard is the host's side.
pub fn pcm_signal(frames: u64, peak: u32) -> String {
    if frames == 0 {
        "no guest PCM this interval".to_owned()
    } else {
        format!("guest PCM peak {peak}/32768 in {frames} frames")
    }
}

/// Per-report counts at the helper input, after guest gain. Silence says nothing about stereo separation.
/// A sample at an S16 endpoint is evidence of full scale, not necessarily clipping.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct StereoSignal {
    frames: u64,
    active: u64,
    unequal: u64,
    rails: u64,
    left: u16,
    right: u16,
    delta: u16,
}

impl StereoSignal {
    fn observe(&mut self, samples: &[i16]) {
        let (frames, tail) = samples.as_chunks::<2>();
        debug_assert!(tail.is_empty());
        self.frames += frames.len() as u64;
        for &[l, r] in frames {
            self.left = self.left.max(l.unsigned_abs());
            self.right = self.right.max(r.unsigned_abs());
            self.delta = self.delta.max(l.abs_diff(r));
            self.active += u64::from(l | r != 0);
            self.unequal += u64::from(l != r);
            self.rails += u64::from(matches!(l, i16::MIN | i16::MAX)) + u64::from(matches!(r, i16::MIN | i16::MAX));
        }
    }

    fn report(self) -> String {
        let peak = pcm_signal(self.frames, u32::from(self.left.max(self.right)));
        if self.frames == 0 {
            return peak;
        }
        format!(
            "{peak}, L/R peaks {}/{}, unequal {}/{} active frames, max |L-R| {}, {} full-scale samples",
            self.left, self.right, self.unequal, self.active, self.delta, self.rails
        )
    }
}

pub const fn ms_frames(ms: u32) -> u32 {
    ms * (RATE / 1000)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MmapWant {
    Off,
    Shared,
    Exclusive,
}

/// The speaker stream's path.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OutPath {
    #[default]
    Legacy,
    MmapShared,
    MmapExclusive,
}

fn path_name(path: OutPath) -> &'static str {
    match path {
        OutPath::MmapExclusive => "MMAP exclusive: the DSP reads the buffer",
        OutPath::MmapShared => "MMAP shared: audioserver's AAudio endpoint mixes it",
        OutPath::Legacy => "a mixer track",
    }
}

fn perf_name(mode: i32) -> &'static str {
    match mode {
        PERF_LOW_LATENCY => "low latency",
        PERF_POWER_SAVING => "power saving",
        _ => "none",
    }
}

fn preset_name(preset: i32) -> &'static str {
    match preset {
        INPUT_PRESET_GENERIC => "generic",
        INPUT_PRESET_CAMCORDER => "camcorder",
        INPUT_PRESET_VOICE_RECOGNITION => "voice recognition",
        INPUT_PRESET_UNPROCESSED => "unprocessed",
        _ => "other",
    }
}

/// CLOCK_MONOTONIC in nanoseconds, from its seconds (as the C's double).
fn now_ns() -> i64 {
    (time::monotonic_s() * 1e9) as i64
}

/// The helper's settings, from the environment at its start.
#[derive(Clone, Debug)]
pub struct Settings {
    /// ONEIOS_AUDIO_TARGET_MS (0: 32 ms native, hosted 5 ms MMAP or 20 ms mixer)
    pub target_env_ms: u32,
    pub target_decay_s: u32,
    /// ONEIOS_AUDIO_BURSTS; 0: the buffer follows the need (buffer_fit)
    pub buffer_bursts: u32,
    pub linger_s: u32,
    /// Pause a drained native speaker between bursts. Independent of hosted STOP linger.
    pub native_idle: bool,
    /// ONEIOS_AUDIO_UCLAMP (0..1024; 0: none)
    pub uclamp_min: u32,
    /// ONEIOS_AUDIO_PERF=none: NONE
    pub perf_mode: i32,
    /// ONEIOS_AUDIO_MMAP=exclusive|shared|off
    pub mmap_want: MmapWant,
    /// The native microphone runs in its own helper. Hosted virtio-snd shares a helper with the speaker.
    pub native_mic: bool,
    /// ONEIOS_AUDIO_MIC_LINGER_S (default 60, 0: off): the native microphone's STOP keeps the started AudioRecord
    /// running this long, its periods read and dropped, so a START within it needs no `requestStart`. On the Fold5 and
    /// the S26 Ultra (#483, #484, 0.1.114) `requestStart` of the prepared, stopped AudioRecord took 5.0-5.2 s each
    /// time with system_server stopped: a 3.9 s clip got no sound and every video lost its first 5 s.
    pub mic_linger_s: u32,
    /// ONEIOS_AUDIO_PROBE_PREFILL=1: the AU_PROBE speaker stream is filled with silence (non-blocking writes, its
    /// whole buffer) before requestStart. Off by default (the S24 Ultra's probe is unchanged); the S26 Ultra's row of
    /// the host table sets it: there a stream started underfilled took 480 of 576 frames and never moved FramesRead
    /// or gave a timestamp (YMGPwcca/OneiOS 7cf70ce7, 4dd7242c). Native MMAP also prefills at START.
    pub probe_prefill: bool,
    /// ONEIOS_AUDIO_OPEN_WAIT_MS (default 500, 0..5000): how long the receive loop waits for the speaker's open (it runs
    /// on its own thread) before it goes on reading xnuhost's periods and takes the stream when the open returns (#551:
    /// an open that sat 30 s to minutes in AAudio with audioserver's services missing filled the socket, and xnuhost
    /// rejected every period).
    pub open_wait_ms: u32,
}

fn env_ms(name: &str, fallback: u32, low: u32, high: u32) -> u32 {
    match std::env::var(name) {
        Ok(v) if !v.is_empty() => {
            let n = xh_core::parse::leading_u64(&v, 10).map_or(0, |(n, _)| n.min(u64::from(u32::MAX)) as u32);
            n.clamp(low, high)
        }
        _ => fallback,
    }
}

impl Settings {
    pub fn from_env() -> Settings {
        let perf = std::env::var("ONEIOS_AUDIO_PERF").unwrap_or_default();
        let mmap = std::env::var("ONEIOS_AUDIO_MMAP").unwrap_or_default();
        Settings {
            target_env_ms: env_ms("ONEIOS_AUDIO_TARGET_MS", 0, 2, 150),
            target_decay_s: env_ms("ONEIOS_AUDIO_TARGET_DECAY_S", 20, 1, 3600),
            buffer_bursts: env_ms("ONEIOS_AUDIO_BURSTS", 0, 1, 8),
            linger_s: env_ms("ONEIOS_AUDIO_LINGER_S", 60, 0, 600),
            native_idle: std::env::var("ONEIOS_AUDIO_NATIVE_IDLE").as_deref() != Ok("0"),
            uclamp_min: env_ms("ONEIOS_AUDIO_UCLAMP", 512, 0, 1024),
            perf_mode: if perf == "none" { PERF_NONE } else { PERF_LOW_LATENCY },
            mmap_want: match mmap.as_str() {
                "" | "exclusive" => MmapWant::Exclusive,
                "shared" => MmapWant::Shared,
                _ => MmapWant::Off,
            },
            native_mic: std::env::var("ONEIOS_MODE").as_deref() == Ok("ikernel"),
            mic_linger_s: env_ms("ONEIOS_AUDIO_MIC_LINGER_S", 60, 0, 600),
            probe_prefill: env_ms("ONEIOS_AUDIO_PROBE_PREFILL", 0, 0, 1) == 1,
            open_wait_ms: env_ms("ONEIOS_AUDIO_OPEN_WAIT_MS", 500, 0, 5000),
        }
    }
}

/// The speaker's counters since its START (and the end to end since the last report).
#[derive(Clone, Copy, Debug, Default)]
pub struct OutStats {
    pub r#in: u64,
    pub played: u64,
    pub idle_pauses: u64,
    pub underruns: u64,
    pub overflows: u64,
    pub dropped: u64,
    pub slips_up: u64,
    pub slips_down: u64,
    pub silence: u64,
    pub fill_min: u32,
    pub fill_max: u32,
    /// the level less what the next pull takes (frames; averaged once the pulls are known)
    pub margin: i32,
    /// the highest target since the start (frames; 0: never raised)
    pub target_peak: u32,
    /// AAudio's own underruns (AAudioStream_getXRunCount) seen by the writer
    pub xruns: u64,
    /// Only aggregate levels and counts since the previous report.
    signal: StereoSignal,
    /// End to end, per guest period that arrived while AAudio had a timestamp: iOS's sample time to the speaker, and
    /// the guest's lateness in it (s).
    pub e2e_sum: f64,
    pub e2e_max: f64,
    pub late_sum: f64,
    pub e2e_n: u32,
}

/// The guest's schedule: the frames since its START, and the earliest arrival less their time (CLOCK_MONOTONIC_RAW, s)
/// over the last one to two seconds: this second's (`now_min`, from `since`) and the last's (`last_min`; a large
/// value: none). A rolling minimum, not the stream's: a guest that paused or lost a period would otherwise look late
/// for the rest of the stream.
#[derive(Clone, Copy, Debug)]
struct GuestClock {
    frames: u64,
    now_min: f64,
    last_min: f64,
    since: f64,
    /// Arrival time of the previous guest period (CLOCK_MONOTONIC_RAW, s; -1: none yet), for instantaneous gap lateness.
    last_arrival: f64,
}

impl Default for GuestClock {
    fn default() -> GuestClock {
        GuestClock { frames: 0, now_min: 1e30, last_min: 1e30, since: -1.0, last_arrival: -1.0 }
    }
}

/// The server's pulls, as AAudioStream_getFramesRead shows them (the writer's own; read by the report).
#[derive(Clone, Copy, Debug, Default)]
pub struct Pulls {
    /// frames read when last looked
    read: i64,
    /// the current pull's first and last step
    group_at: f64,
    step_at: f64,
    /// frames in the current pull so far
    group: u32,
    /// the last complete pulls
    sizes: [u32; 16],
    count: u32,
    /// their median (0: fewer than 4 seen)
    pub size: u32,
    /// the time between pulls, averaged (s)
    pub period: f64,
    /// logged once per stream
    told: bool,
}

impl Pulls {
    fn reset(read: i64) -> Pulls {
        Pulls { read, ..Pulls::default() }
    }

    /// A step of frames read: steps less than 3 ms apart are one pull (a mixer may release a period in pieces).
    fn saw(&mut self, read: i64, now: f64) {
        if read < self.read {
            *self = Pulls::reset(read);
            return;
        }
        if read == self.read {
            return;
        }
        let step = (read - self.read) as u32;
        self.read = read;
        if self.group != 0 && now - self.step_at < 0.003 {
            self.group += step;
            self.step_at = now;
            return;
        }
        if self.group != 0 {
            let gap = now - self.group_at;
            self.period = if self.count != 0 { self.period + (gap - self.period) / 8.0 } else { gap };
            self.sizes[self.count as usize % 16] = self.group;
            self.count += 1;
            let n = self.count.min(16) as usize;
            let mut sorted = self.sizes;
            sorted[..n].sort_unstable();
            self.size = if self.count >= 4 { sorted[n / 2] } else { 0 };
        }
        self.group = step;
        self.group_at = now;
        self.step_at = now;
    }

    /// The frames the next pull takes that have come in since the last one (the need above the target), or None when
    /// the pulls are not known (not yet seen, or stopped for longer than three of them).
    fn ahead(&self, now: f64) -> Option<i64> {
        if self.size == 0 {
            return None;
        }
        let elapsed = now - self.group_at;
        if elapsed > 3.0 * f64::from(self.size) / f64::from(RATE) + 0.01 {
            return None;
        }
        let frames = elapsed * f64::from(RATE);
        Some(if frames < f64::from(self.size) { frames as i64 } else { i64::from(self.size) })
    }
}

/// Why the speaker writer asked the receive loop to reopen the stream.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Reopen {
    #[default]
    None,
    /// An MMAP DSP never started or stopped reading (300 ms native, 600 ms to 1 s hosted): reopen on
    /// the legacy mixer track once for the helper's run (`mmap_dead`).
    FallbackLegacy,
    /// AAudio returned `AAUDIO_ERROR_DISCONNECTED` or repeated negative write errors: close and reopen while keeping
    /// the guest's session alive.
    Reconnect,
}

/// Guest PCM just behind the ring head. AAudio may repeat or move its write counter
/// backwards. Successful writes, including helper silence, still occupy distinct slots.
#[derive(Default)]
struct NativePending {
    guest: VecDeque<std::ops::Range<i64>>,
    accepted_end: i64,
    /// Only the current chunk can have frames taken from the ring but never accepted.
    unsent: u32,
}

impl NativePending {
    fn is_empty(&self) -> bool {
        self.guest.is_empty() && self.unsent == 0
    }

    fn finish_write(&mut self, written_before: i64, taken: u32, accepted: u32) {
        let start = written_before.max(self.accepted_end);
        self.accepted_end = start.saturating_add(i64::from(accepted));
        self.unsent = taken.saturating_sub(accepted);
        if taken == 0 || accepted == 0 {
            return; // Helper silence advances the endpoint but never goes back into the guest ring.
        }
        if let Some(last) = self.guest.back_mut().filter(|last| last.end == start) {
            last.end = self.accepted_end;
        } else {
            self.guest.push_back(start..self.accepted_end);
        }
    }
}

/// The speaker's ring and everything the writer and the receive loop share (C: what ring_lock guards).
pub struct Ring {
    ring: Vec<i16>,
    pub head: u32,
    pub count: u32,
    /// frames
    pub target: u32,
    /// The native guest supplies clocked, already mixed and volume-adjusted stereo.
    passthrough: bool,
    priming: bool,
    /// between the guest's START and STOP
    guest_on: bool,
    /// the server has taken frames from this stream (after its start stall)
    consuming: bool,
    /// the most the ring may hold now: the stall's backlog, shrinking as it plays
    allowance: u32,
    /// counts the guest's STARTs: the writer measures its level anew
    generation: u32,
    pub stats: OutStats,
    clock: GuestClock,
    /// The latest guest period (its lateness, s) and the periods since the target last moved or held.
    window_late_max: f64,
    window_periods: u32,
    pub pulls: Pulls,
    /// the level's floor and ceiling of this stream (ms)
    pub target_ms: u32,
    pub target_max_ms: u32,
    pub out_path: OutPath,
    /// its reader (the DSP, AAudio's endpoint) takes frames all the time
    pub continuous: bool,
    /// Writer asks the receive loop to reopen the speaker stream (`FallbackLegacy` or `Reconnect`).
    reopen: Reopen,
    /// When the target was last raised (CLOCK_MONOTONIC s, -1: not since the stream opened): raise_target's coalescing.
    raised_at: f64,
    /// Set by `put_pcm` when an overflow dropped frames: the writer crossfades the next chunk to avoid a click.
    discontinuity: bool,
    /// Set by `guest_period` when a near-miss raised `target` proactively: the writer resets its decay timer.
    proactive_raised: bool,
    /// Active mid-stream starvation: the guest stalled while playing, so the writer paces minimal 5 ms silence chunks
    /// instead of blasting full `aaudio_need` (40-60 ms) of silence into AAudio before the stalled guest bursts back.
    starved: bool,
}

impl Ring {
    fn capacity_frames(&self) -> u32 {
        (self.ring.len() / 2) as u32
    }

    fn rewind_native(&mut self, pending: &NativePending, mut read: i64, written: i64, buffer_capacity: i32) {
        // Both MMAP counters can be stale after a pause. The accepted guest spans
        // are disjoint, so this window contains at most one endpoint buffer (#623).
        if self.continuous && buffer_capacity > 0 {
            let end = written.max(pending.accepted_end);
            read = read.max(end.saturating_sub(i64::from(buffer_capacity)));
        }
        let unread: u32 = pending.guest.iter().map(|s| (s.end - s.start.max(read)).max(0) as u32).sum();
        let left = unread + pending.unsent;
        // A real overflow may have overwritten the oldest pending samples. Never rewind into new data.
        let capacity = self.capacity_frames();
        let restore = if self.discontinuity { 0 } else { left.min(capacity - self.count) };
        self.stats.played = self.stats.played.saturating_sub(u64::from(left));
        self.stats.dropped += u64::from(left - restore);
        self.head = (self.head + capacity - restore) % capacity;
        self.count += restore;
    }

    /// The old writer has joined and rewound unread guest PCM. Make room for packets queued
    /// during close/open without letting that tail consume the new stream's burst budget.
    fn reserve_native_carry(&mut self) {
        let capacity = NATIVE_RING_FRAMES + self.count.min(NATIVE_CARRY_FRAMES);
        if capacity <= self.capacity_frames() {
            return;
        }
        let mut ring = vec![0; 2 * capacity as usize];
        let start = 2 * self.head as usize;
        let samples = 2 * self.count as usize;
        let first = samples.min(self.ring.len() - start);
        ring[..first].copy_from_slice(&self.ring[start..start + first]);
        ring[first..samples].copy_from_slice(&self.ring[..samples - first]);
        self.ring = ring;
        self.head = 0;
    }

    fn new() -> Ring {
        Ring {
            ring: vec![0; RING_FRAMES as usize * 2],
            head: 0,
            count: 0,
            target: 0,
            passthrough: false,
            priming: true,
            guest_on: false,
            consuming: false,
            allowance: RING_FRAMES,
            generation: 0,
            stats: OutStats::default(),
            clock: GuestClock::default(),
            window_late_max: 0.0,
            window_periods: 0,
            pulls: Pulls::default(),
            target_ms: 20,
            target_max_ms: 80,
            out_path: OutPath::Legacy,
            continuous: false,
            reopen: Reopen::None,
            raised_at: -1.0,
            discontinuity: false,
            proactive_raised: false,
            starved: false,
        }
    }

    /// the ring's level and the writer's target, for the reports and the tests
    pub fn playing(&self) -> bool {
        self.guest_on
    }

    /// One guest period has come in: its lateness against the guest's schedule (the earliest arrival of the last one
    /// to two seconds less its sample time) plus what the ring and AAudio hold ahead of it (`ahead`, frames; None: no
    /// timestamp yet) is its end to end, from iOS's sample time to the speaker. `remaining` is `r.count + queued`
    /// right before this period is appended, and `low` is the writer's underrun threshold on MMAP.
    fn guest_period(&mut self, frames: u32, ahead: Option<i64>, remaining: i64, low: i64) {
        let now = time::seconds(libc::CLOCK_MONOTONIC_RAW);
        let c = &mut self.clock;
        let at = c.frames as f64 / f64::from(RATE);
        let offset = now - at;
        if c.since < 0.0 || now - c.since >= 1.0 {
            c.last_min = if c.since < 0.0 || now - c.since >= 2.0 { 1e30 } else { c.now_min };
            c.now_min = offset;
            c.since = now;
        } else if offset < c.now_min {
            c.now_min = offset;
        }
        c.frames += u64::from(frames);
        let gap_late = if c.last_arrival >= 0.0 {
            ((now - c.last_arrival) - f64::from(frames) / f64::from(RATE)).max(0.0)
        } else {
            0.0
        };
        c.last_arrival = now;
        let late = offset - c.now_min.min(c.last_min);
        if late > self.window_late_max {
            self.window_late_max = late; // what the target may come down to (the writer)
        }
        self.window_periods += 1;
        // Proactive near-miss raise on MMAP: when a real guest stall (>= 4 ms gap) drained ring+AAudio to within 3 ms
        // of the writer's underrun threshold `low` (without having already underrun), step `target` up 5 ms BEFORE a
        // slightly worse spike causes an audible dropout.
        if self.continuous && self.guest_on && !self.priming && !self.starved {
            self.maybe_proactive_raise(gap_late, remaining, low, time::monotonic_s());
        }
        let Some(ahead) = ahead else { return };
        let e2e = late + ahead as f64 / f64::from(RATE);
        self.stats.e2e_sum += e2e;
        self.stats.late_sum += late;
        self.stats.e2e_n += 1;
        if e2e > self.stats.e2e_max {
            self.stats.e2e_max = e2e;
        }
    }

    /// Proactive +5 ms target bump when a guest stall (`gap_late_s >= 4 ms`) drains `remaining` (`ring + queued`)
    /// within 3 ms of `low` on MMAP, coalesced by 100 ms so back-to-back events do not double-step.
    pub fn maybe_proactive_raise(&mut self, gap_late_s: f64, remaining: i64, low: i64, now: f64) -> bool {
        if !self.continuous || self.target >= ms_frames(self.target_max_ms) {
            return false;
        }
        if gap_late_s < 0.004 || remaining >= low + i64::from(ms_frames(3)) {
            return false;
        }
        if self.raised_at >= 0.0 && now - self.raised_at < 0.100 {
            return false;
        }
        if self.raise_target(now) {
            self.proactive_raised = true;
            true
        } else {
            false
        }
    }

    fn silent(&self, at: u32, frames: u32) -> bool {
        (0..frames).all(|i| {
            let f = 2 * ((at + i) % self.capacity_frames()) as usize;
            (-1..=1).contains(&self.ring[f]) && (-1..=1).contains(&self.ring[f + 1])
        })
    }

    /// The target up by 5 ms (an underrun, AAudio's xrun), the level measured anew. One raise per guest period
    /// (CHUNK, 5 ms) however many reports come in it: AAudio's MMAP xrun counter goes up on each write attempt while
    /// its read is ahead of the write (18 increments in 0.3 ms on an SM8850, YMGPwcca/OneiOS c4d9e318), one starvation
    /// and not 18 periods lost; raised for each, the level went to its ceiling (80 ms) at once and stayed there as
    /// latency. The raw counts (stats.xruns, stats.underruns) still count every report. False: coalesced.
    pub fn raise_target(&mut self, now: f64) -> bool {
        if self.raised_at >= 0.0 && now - self.raised_at < f64::from(CHUNK) / f64::from(RATE) {
            return false;
        }
        self.raised_at = now;
        self.target = (self.target + ms_frames(5)).min(ms_frames(self.target_max_ms));
        if self.target > self.stats.target_peak {
            self.stats.target_peak = self.target;
        }
        self.window_late_max = 0.0;
        self.window_periods = 0;
        true
    }

    fn restart(&mut self) {
        self.guest_on = true;
        self.raised_at = -1.0;
        self.generation += 1;
        // START can reuse a lingering stream after its writer requested recovery and exited
        // while the receiver was in poll(). Only stop_dir clears that request after joining.
        self.discontinuity = false;
        self.proactive_raised = false;
        self.starved = false;
        self.stats = OutStats::default();
        self.clock = GuestClock::default();
    }
}

/// One stream and what its thread and the main loop share.
pub struct Dir {
    stream: Arc<dyn AStream>,
    burst: u32,
    channels: u32,
    run: AtomicBool,
    /// written (output) or read (input) through AAudio
    frames: AtomicU64,
    started: Mutex<f64>,
}

impl Dir {
    fn started(&self) -> f64 {
        *self.started.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Frames written but not yet played by the DAC, from AAudio's timestamp (None: no timestamp yet).
    fn pipeline_frames(&self) -> Option<i64> {
        let (position, when) = self.stream.timestamp()?;
        let played = position + (now_ns() - when) * i64::from(RATE) / 1_000_000_000;
        Some((self.frames.load(Ordering::Relaxed) as i64 - played).max(0))
    }

    /// What the server has read (the DSP, the endpoint or the mixer) and not yet presented: the HAL and the DSP after
    /// the read (frames; None: no timestamp yet).
    fn below_read(&self) -> Option<i64> {
        let (position, when) = self.stream.timestamp()?;
        let below = self.stream.frames_read() - (position + (now_ns() - when) * i64::from(RATE) / 1_000_000_000);
        Some(below.max(0))
    }
}

/// One UI's media volume on the speaker, as the helper found and changed it.
#[derive(Clone, Copy, Debug, Default)]
struct HostVolume {
    initialized: bool,
    /// Settled for this run: pinned, already at the maximum, or deliberately left alone (ONEIOS_AUDIO_HOST_VOLUME=keep,
    /// system_server running, the AudioSystem calls missing). A pin the audio policy did not answer stays unsettled, so
    /// the next speaker open asks again (fix-audio-volume-restore, 2026-12-12).
    done: bool,
    changed: bool,
    found: i32,
    max: i32,
}

/// The helper: its socket, AAudio, the two directions and the ring.
pub struct Helper {
    sock: OwnedFd,
    aaudio: Arc<dyn AAudio>,
    pub settings: Settings,
    ring: Mutex<Ring>,
    ring_more: Condvar,
    out: Mutex<Option<Arc<Dir>>>,
    inp: Mutex<Option<Arc<Dir>>>,
    out_thread: Mutex<Option<JoinHandle<()>>>,
    in_thread: Mutex<Option<JoinHandle<()>>>,
    /// AAudio_setMMapPolicy(NEVER) worked
    mmap_refused: AtomicBool,
    /// a stream's server took no frames (no timestamp, 600 ms of timed-out writes): no open asks for MMAP again
    mmap_dead: AtomicBool,
    /// consecutive disconnect/error reconnects on MMAP before any frame was read: 2 escalates to legacy mixer
    reconnects_since_read: AtomicU32,
    /// the output latency iOS was told (AU_TOLD; 0: not known)
    told_frames: AtomicU32,
    host_volume: Mutex<HostVolume>,
    idle_since: Mutex<f64>,
    in_sent: AtomicU64,
    in_lost: AtomicU64,
    in_short: AtomicU64,
    in_peak: AtomicU32,
    in_peak_frames: AtomicU64,
    in_reopen: AtomicBool,
    in_reconnects_since_read: AtomicU32,
    in_want_rate: AtomicU32,
    in_want_channels: AtomicU32,
    /// The microphone's start number (fix-mic-open-thread, 2026-12-06): each START and STOP of the input moves it; the
    /// thread that opens a stream keeps it only if the number is still its own (a STOP during a slow open closes it).
    in_gen: AtomicU64,
    /// The dedicated iKernel helper owns one input. The control loop never waits
    /// for an open, even when STOP arrives during the initial preparation.
    in_native: AtomicBool,
    in_recording: AtomicU8,
    in_ready: Mutex<Option<Arc<dyn AStream>>>,
    /// Between the guest's START and STOP of the native microphone (changed under `inp`'s lock).
    in_wanted: AtomicBool,
    /// The native microphone's stream runs after the guest's STOP (`Settings::mic_linger_s`): the reader drops its
    /// periods, and the next START only turns sending back on. Changed under `inp`'s lock.
    in_linger: AtomicBool,
    /// When the current linger began (CLOCK_MONOTONIC, s).
    in_linger_since: Mutex<f64>,
    /// The speaker's open off the receive loop and its retries (#551). Only the receive loop changes it.
    out_open: Mutex<OutOpen>,
    /// The last AAudio result of a failed speaker open or start (0: none), for the retry's choice.
    out_open_rc: AtomicI32,
    /// Speaker periods that found no stream (its open pending or failed), counted: one line per 10 s (#551).
    out_dropped: Mutex<RejectTally>,
}

impl Drop for Helper {
    fn drop(&mut self) {
        if let Some(stream) = self.in_ready.get_mut().unwrap_or_else(PoisonError::into_inner).take() {
            stream.close();
        }
    }
}

fn locked<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

// ---- the way back to One UI (fix-audio-volume-restore, 2026-12-12) -----------------------------------------------
// The pin (host_volume_full) sets One UI's media index on the speaker to its maximum for the session, and its promise is
// that the index is put back when the helper ends. It was only put back when the run's tail ran, and xnuhost gives this
// process SIGTERM the moment it ends (main_with's PR_SET_PDEATHSIG), whose default disposition kills the process where
// it stands: inside AAudio, inside binder, or in a write. A session that returned to One UI that way left its media
// volume at the maximum until system_server next started (docs/hardware.md section 6 guessed AudioService would set
// every saved index again; nothing guaranteed it). SIGTERM, SIGINT and SIGHUP now only set this flag, and the receive
// loop leaves through the tail that puts the index back.
static TERMINATED: AtomicBool = AtomicBool::new(false);

/// Whether a termination signal has arrived: the receive loop's check (and the test's).
pub(crate) fn terminated() -> bool {
    TERMINATED.load(Ordering::Acquire)
}

/// Forgets a signal (the tests: one process runs many helpers).
#[cfg(test)]
pub(crate) fn clear_terminated() {
    TERMINATED.store(false, Ordering::Release);
}

/// The handler: the flag, nothing else. A signal handler may not take a lock or call into audioserver, so the restore
/// itself runs in the receive loop, which is an ordinary thread by then.
extern "C" fn on_terminate(_signo: libc::c_int) {
    TERMINATED.store(true, Ordering::Release);
}

/// SIGTERM, SIGINT and SIGHUP set the flag; false when one of them kept its old disposition (logged by the caller).
/// No SA_RESTART: poll then returns EINTR and the receive loop reads the flag at once, instead of waiting out its
/// timeout. The blocking AAudio write and read are not cut short by a handler installed this way (AAudio loops on EINTR
/// itself), and a signal that arrives while this process holds no stream only ends the loop.
pub(crate) fn catch_termination() -> bool {
    // SAFETY: sigaction with a one-argument handler whose body stores to an atomic; the mask is emptied first and no
    // old action is read back.
    unsafe {
        let mut act: libc::sigaction = std::mem::zeroed();
        act.sa_sigaction = on_terminate as *const () as usize;
        act.sa_flags = 0;
        libc::sigemptyset(&mut act.sa_mask);
        let mut ok = true;
        for signo in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP] {
            if libc::sigaction(signo, &act, std::ptr::null_mut()) != 0 {
                ok = false;
            }
        }
        ok
    }
}

/// No realtime threads: every thread of the process found SCHED_FIFO or SCHED_RR is set back to SCHED_OTHER (logged).
/// SCHED_OTHER (0; Android's libc crate does not name it).
const SCHED_OTHER: i32 = 0;

fn demote_realtime() -> u32 {
    let Ok(tasks) = std::fs::read_dir("/proc/self/task") else { return 0 };
    let mut demoted = 0;
    for e in tasks.flatten() {
        let Ok(tid) = e.file_name().to_string_lossy().parse::<libc::pid_t>() else { continue };
        if tid <= 0 {
            continue;
        }
        // SAFETY: a query of a thread's policy.
        let policy = unsafe { libc::sched_getscheduler(tid) };
        if policy < 0 {
            continue;
        }
        let policy = policy & !libc::SCHED_RESET_ON_FORK;
        if policy != libc::SCHED_FIFO && policy != libc::SCHED_RR {
            continue;
        }
        let normal = libc::sched_param { sched_priority: 0 };
        // SAFETY: a valid sched_param.
        let rc = unsafe { libc::sched_setscheduler(tid, SCHED_OTHER, &normal) };
        eprintln!(
            "oneios-audio: thread {tid} was {}: {}",
            if policy == libc::SCHED_FIFO { "SCHED_FIFO" } else { "SCHED_RR" },
            if rc != 0 { strerror(errno()) } else { "set back to SCHED_OTHER".to_owned() }
        );
        demoted += 1;
    }
    demoted
}

/// Whether system_server runs (its scheduling_policy service answers an MMAP shared endpoint's thread registration).
/// ONEIOS_AUDIO_SYSTEM_SERVER=0|1 says so instead (the host test).
fn system_server_up() -> bool {
    if let Ok(forced) = std::env::var("ONEIOS_AUDIO_SYSTEM_SERVER") {
        if !forced.is_empty() {
            return forced.starts_with('1');
        }
    }
    let Ok(proc) = std::fs::read_dir("/proc") else { return false };
    proc.flatten().any(|e| {
        let name = e.file_name();
        let name = name.to_string_lossy();
        name.starts_with(|c: char| ('1'..='9').contains(&c))
            && std::fs::read(format!("/proc/{name}/comm")).is_ok_and(|comm| comm.starts_with(b"system_server\n"))
    })
}

/// AAudio's advice for an output stream: its buffer filled before the asynchronous START (probe_prefill). Non-blocking
/// writes of silence up to the buffer size; false (logged) when the buffer is unusable or a write comes back short:
/// the probe then fails, while native playback can finish filling the stream after START.
fn prefill_speaker(stream: &dyn AStream) -> bool {
    let (size, capacity) = (stream.buffer_size(), stream.buffer_capacity());
    if size <= 0 || capacity <= 0 || size > capacity || size > RING_FRAMES as i32 {
        eprintln!("oneios-audio: speaker prefill: invalid buffer {size} of {capacity} frames");
        return false;
    }
    let zeros = [0i16; CHUNK as usize * 2];
    let mut filled = 0i32;
    while filled < size {
        let wanted = (size - filled).min(CHUNK as i32);
        let n = stream.write(&zeros, wanted, 0);
        if n <= 0 || n > wanted {
            eprintln!("oneios-audio: speaker prefill: {filled}/{size} frames; write returned {n}");
            return false;
        }
        filled += n;
    }
    eprintln!("oneios-audio: speaker prefill: {filled}/{size} frames before requestStart");
    true
}

/// The latest burst size a stream reported as the writer's: 16..MAX_BURST, else 240.
fn usable_burst(burst: i32) -> u32 {
    if (16..=MAX_BURST as i32).contains(&burst) {
        burst as u32
    } else {
        240
    }
}

/// One burst of output from the ring: `want` frames played from `take` frames (take = want, or one more or fewer to
/// steer the fill toward the target), linear interpolation between them. A short chunk (an underrun, a sound's tail)
/// is padded with silence.
pub fn resample(out: &mut [i16], want: u32, input: &[i16], take: u32) {
    let (w, t) = (want as usize, take as usize);
    if take == want || take < 2 || want < 2 || take + 4 < want || take > want + 4 {
        let n = t.min(w);
        out[..2 * n].copy_from_slice(&input[..2 * n]);
        out[2 * n..2 * w].fill(0);
        return;
    }
    for i in 0..w {
        let pos = i as u64 * (t as u64 - 1) * 65536 / (w as u64 - 1);
        let a = (pos >> 16) as usize;
        let b = if a + 1 < t { a + 1 } else { a };
        let f = (pos & 0xffff) as i32;
        for c in 0..2 {
            out[2 * i + c] =
                ((i32::from(input[2 * a + c]) * (65536 - f) + i32::from(input[2 * b + c]) * f) >> 16) as i16;
        }
    }
}

/// Micro-ramp length (~1.33 ms at 48 kHz) to eliminate hard DC-step clicks/pops on underruns, stop tails,
/// ring overflows, and resumption after silence without adding latency.
pub const RAMP_FRAMES: usize = 64;

/// Smooths waveform boundaries around silence, underruns, stop tails, and ring overflows. Steady-state audio
/// (`!ending && take > 0 && !*need_fade_in && !discontinuity`, including +-1..3 frame slip chunks) is untouched
/// (bit-exact); only `last` is recorded.
pub fn declick_chunk(
    chunk: &mut [i16],
    length: u32,
    take: u32,
    ending: bool,
    last: &mut [i16; 2],
    need_fade_in: &mut bool,
    discontinuity: bool,
) {
    let w = length as usize;
    if w == 0 || chunk.len() < 2 * w {
        return;
    }
    if take == 0 {
        // Pure silence (priming, underrun on empty ring, or linger): ramp down from `last` if non-zero.
        if *last != [0, 0] {
            let ramp = w.min(RAMP_FRAMES);
            for i in 0..ramp {
                let num = (ramp - 1 - i) as i32;
                let den = ramp as i32;
                chunk[2 * i] = (i32::from(last[0]) * num / den) as i16;
                chunk[2 * i + 1] = (i32::from(last[1]) * num / den) as i16;
            }
            *last = [0, 0];
        }
        *need_fade_in = true;
        return;
    }
    if ending {
        // Partial chunk (underrun or guest stop tail): optional fade-in on start, smooth ramp to zero on tail.
        // Matches `resample`: when `take >= 2 && take + 4 >= length`, resample stretched `take` across all `w` frames;
        // otherwise `resample` copied `take` frames and zero-padded `take..w`.
        let t = (take as usize).min(w);
        let valid = if take >= 2 && take + 4 >= length { w } else { t };
        if *need_fade_in {
            let ramp = valid.min(RAMP_FRAMES);
            for i in 0..ramp {
                let num = i as i32;
                let den = ramp as i32;
                chunk[2 * i] = (i32::from(chunk[2 * i]) * num / den) as i16;
                chunk[2 * i + 1] = (i32::from(chunk[2 * i + 1]) * num / den) as i16;
            }
        }
        let zeros = w - valid;
        if zeros >= 16 {
            let tail = [chunk[2 * valid - 2], chunk[2 * valid - 1]];
            if tail != [0, 0] {
                let ramp = zeros.min(RAMP_FRAMES);
                for i in 0..ramp {
                    let num = (ramp - 1 - i) as i32;
                    let den = ramp as i32;
                    chunk[2 * (valid + i)] = (i32::from(tail[0]) * num / den) as i16;
                    chunk[2 * (valid + i) + 1] = (i32::from(tail[1]) * num / den) as i16;
                }
            }
        } else {
            let ramp = valid.min(16);
            let start = valid - ramp;
            for i in 0..ramp {
                let num = (ramp - 1 - i) as i32;
                let den = ramp as i32;
                chunk[2 * (start + i)] = (i32::from(chunk[2 * (start + i)]) * num / den) as i16;
                chunk[2 * (start + i) + 1] = (i32::from(chunk[2 * (start + i) + 1]) * num / den) as i16;
            }
        }
        *last = [0, 0];
        *need_fade_in = true;
        return;
    }
    if *need_fade_in {
        let ramp = w.min(RAMP_FRAMES);
        for i in 0..ramp {
            let num = i as i32;
            let den = ramp as i32;
            chunk[2 * i] = (i32::from(chunk[2 * i]) * num / den) as i16;
            chunk[2 * i + 1] = (i32::from(chunk[2 * i + 1]) * num / den) as i16;
        }
        *need_fade_in = false;
    } else if discontinuity {
        let ramp = w.min(RAMP_FRAMES);
        for i in 0..ramp {
            let a = (ramp - i) as i32;
            let b = i as i32;
            let den = ramp as i32;
            chunk[2 * i] = ((i32::from(last[0]) * a + i32::from(chunk[2 * i]) * b) / den) as i16;
            chunk[2 * i + 1] = ((i32::from(last[1]) * a + i32::from(chunk[2 * i + 1]) * b) / den) as i16;
        }
    }
    *last = [chunk[2 * w - 2], chunk[2 * w - 1]];
}

/// The maximum number of frames AAudio's own buffer can reliably hold during priming.
/// On an MMAP stream (`continuous`), the DSP drains continuously in `burst` steps so `written - read` stays at most
/// `buffer_size - burst` (and never above `buffer_capacity`); demanding `queued >= target` above this cap deadlocks
/// priming in permanent silence whenever `target` exceeds `buffer_capacity` (e.g. `target >= 65 ms` on S24 Ultra's
/// 3072-frame / 64 ms MMAP buffer). Any target headroom above `aaudio_prime_cap` is buffered in `r.ring`.
pub fn aaudio_prime_cap(buf_size: i32, capacity: i32, burst: i64, continuous: bool) -> i64 {
    let effective = if capacity > 0 && (buf_size <= 0 || buf_size > capacity) { capacity } else { buf_size };
    let effective = i64::from(effective.max(0));
    if continuous && effective > burst {
        effective - burst
    } else {
        effective
    }
}

impl Helper {
    /// The helper on socket `sock` (its end of xnuhost's pair) with `aaudio`; the settings from the environment.
    pub fn new(sock: OwnedFd, aaudio: Arc<dyn AAudio>) -> Arc<Helper> {
        Arc::new(Helper {
            sock,
            aaudio,
            settings: Settings::from_env(),
            ring: Mutex::new(Ring::new()),
            ring_more: Condvar::new(),
            out: Mutex::new(None),
            inp: Mutex::new(None),
            out_thread: Mutex::new(None),
            in_thread: Mutex::new(None),
            mmap_refused: AtomicBool::new(false),
            mmap_dead: AtomicBool::new(false),
            reconnects_since_read: AtomicU32::new(0),
            told_frames: AtomicU32::new(0),
            host_volume: Mutex::new(HostVolume::default()),
            idle_since: Mutex::new(0.0),
            in_sent: AtomicU64::new(0),
            in_lost: AtomicU64::new(0),
            in_short: AtomicU64::new(0),
            in_peak: AtomicU32::new(0),
            in_peak_frames: AtomicU64::new(0),
            in_reopen: AtomicBool::new(false),
            in_reconnects_since_read: AtomicU32::new(0),
            in_want_rate: AtomicU32::new(RATE),
            in_want_channels: AtomicU32::new(1),
            in_gen: AtomicU64::new(0),
            in_native: AtomicBool::new(false),
            in_recording: AtomicU8::new(0),
            in_ready: Mutex::new(None),
            in_wanted: AtomicBool::new(false),
            in_linger: AtomicBool::new(false),
            in_linger_since: Mutex::new(0.0),
            out_open: Mutex::new(OutOpen::default()),
            out_open_rc: AtomicI32::new(0),
            out_dropped: Mutex::new(RejectTally::new(10.0)),
        })
    }

    /// The ring and what the writer shares (tests read it).
    pub fn ring(&self) -> MutexGuard<'_, Ring> {
        locked(&self.ring)
    }

    /// Whether the speaker's and the microphone's streams are open.
    pub fn streams_open(&self) -> (bool, bool) {
        (locked(&self.out).is_some(), locked(&self.inp).is_some())
    }

    /// Speaker frames that found no stream and were dropped (#551).
    pub fn out_dropped_frames(&self) -> u64 {
        locked(&self.out_dropped).total_frames()
    }

    /// The output latency iOS was told (frames; 0: not known).
    pub fn told_frames(&self) -> u32 {
        self.told_frames.load(Ordering::Relaxed)
    }

    fn dir(&self, output: bool) -> Option<Arc<Dir>> {
        locked(if output { &self.out } else { &self.inp }).clone()
    }

    fn send(&self, bytes: &[u8]) -> isize {
        // SAFETY: a valid buffer of its length.
        unsafe {
            libc::send(
                self.sock.as_raw_fd(),
                bytes.as_ptr().cast(),
                bytes.len(),
                libc::MSG_DONTWAIT | libc::MSG_NOSIGNAL,
            )
        }
    }

    fn report(&self, output: bool, error: i32) {
        // Never block: xnuhost reads its end only while the microphone runs (backend.rs), and a full socket would stop
        // this process's receive loop.
        let reserved = if output { 0 } else { self.in_recording.load(Ordering::Acquire) };
        let header =
            AuHeader { kind: AU_STATE, output: output.into(), reserved, value: error as u32, ..Default::default() };
        let _ = self.send(&header.to_bytes());
    }

    // ---- Takeover host speaker volume (fix-audio-volume, 2026-11-22; native iKernel, 2026-12-21) -----------------
    // The speaker stream is usage MEDIA, so AudioFlinger plays it at One UI's media volume of the speaker: the index the
    // audio policy had when system_server stopped (nothing changes it in a session). Leaving that index at e.g. 4 of 15
    // (or 0 of 15 muted) while iOS's volume is also applied in the guest (hosted virtio-snd) or via IDVL (native iKernel
    // stereo PCM) double-attenuates every sound (or silences iOS completely when One UI was muted). At speaker open in
    // Android takeover (!system_server_up(), unless ONEIOS_AUDIO_HOST_VOLUME=keep) the helper sets the audio policy's
    // live index of USAGE_MEDIA on DEVICE_OUT_SPEAKER to its maximum through libaudioclient/libaudiobase AudioSystem
    // (handling both the Android 16/17 muted-arg form and the older 3-arg form; One UI's saved volume in system_server
    // settings is not touched), and restores the exact original index when the helper ends (normal exit or handled
    // SIGTERM/SIGINT/SIGHUP). [I] When the return kills the namespace instead, oneios_return.sh restarts audioserver
    // before system_server's AudioService sets every saved index again as it starts. The functions are looked up by
    // their mangled names, which carry the parameter types, so a build whose signature differs is not called.
    // ONEIOS_AUDIO_HOST_VOLUME=keep: not touched.

    /// At the speaker's opens until it settles: One UI's media index on the speaker to its maximum. A pin the audio
    /// policy did not answer (system_server's audioserver still coming up, a refused set) is asked for again at the next
    /// open instead of being given up for the run (fix-audio-volume-restore, 2026-12-12).
    fn host_volume_full(&self) {
        let mut hv = locked(&self.host_volume);
        if hv.done {
            return;
        }
        if std::env::var("ONEIOS_AUDIO_HOST_VOLUME").is_ok_and(|v| v == "keep") {
            hv.done = true;
            eprintln!(
                "oneios-audio: host volume: kept (ONEIOS_AUDIO_HOST_VOLUME=keep): the speaker plays at One UI's media \
                 volume"
            );
            return;
        }
        if system_server_up() {
            // beside One UI (bridgectl): its volume is AudioService's
            hv.done = true;
            eprintln!(
                "oneios-audio: host volume: kept: system_server runs (One UI's media volume is its AudioService's)"
            );
            return;
        }
        let calls = self.aaudio.volume_calls();
        if !calls.get || !calls.max || (!calls.set && !calls.set_muted) {
            // libaudioclient's exports do not change under a running process: nothing to ask again about
            hv.done = true;
            eprintln!(
                "oneios-audio: host volume: libaudioclient's AudioSystem volume calls not found (get {}, max {}, set \
                 {}/{}): the speaker plays at One UI's media volume",
                u8::from(calls.get),
                u8::from(calls.max),
                u8::from(calls.set),
                u8::from(calls.set_muted)
            );
            return;
        }
        let ((mut rc_get, mut index), (mut rc_max, mut max)) = (self.aaudio.volume_index(), self.aaudio.volume_max());
        // fix-audio-silent-policy (2026-12-12): an audio policy no AudioService initialized. The switch restarts the
        // audio HAL after zygote's stop (takeover-hal-restart, ac7a93a7: it spun at a core serving the gone
        // system_server), init restarts audioserver with it, and the new audio policy has every volume group at index
        // 0 with no range (maximum -1) until AudioService's initStreamVolume, which never comes in a session: the
        // speaker's stream played at volume 0, no sound from zm137 on. The helper does what AudioService does at an
        // audioserver start: STREAM_MUSIC's range, then (below) the media index at its maximum. One UI's own volume is
        // not involved (the return starts audioserver again and AudioService sets every index).
        if rc_get == 0 && rc_max == 0 && max <= 0 && calls.init {
            let (rc, steps) = self.aaudio.init_volume();
            let ((g, i), (m, x)) = (self.aaudio.volume_index(), self.aaudio.volume_max());
            eprintln!(
                "oneios-audio: host volume: the audio policy had no media volume range (index {index}, maximum {max}: \
                 audioserver started with system_server stopped, as after the switch's HAL restart); \
                 initStreamVolume(music, 0, {steps}): status {rc}; now index {i} status {g}, maximum {x} status {m}"
            );
            if rc != 0 {
                return;
            }
            hv.initialized = true;
            (rc_get, index, rc_max, max) = (g, i, m, x);
        }
        if rc_get != 0 || rc_max != 0 || index < 0 || max <= 0 {
            eprintln!(
                "oneios-audio: host volume: the audio policy did not say One UI's media volume (index {index} status \
                 {rc_get}, maximum {max} status {rc_max}): not changed, asked again at the next open"
            );
            return;
        }
        hv.found = index;
        hv.max = max;
        if index >= max {
            hv.done = true;
            eprintln!(
                "oneios-audio: host volume: One UI's media volume on the speaker is at its maximum (index {index}): the \
                 stream plays at full scale, iOS's volume is the one that counts"
            );
            return;
        }
        let rc = self.aaudio.set_volume_index(max);
        if rc != 0 {
            eprintln!(
                "oneios-audio: host volume: One UI's media volume on the speaker was index {index} of {max}; set to the \
                 maximum refused (status {rc}), asked again at the next open"
            );
            return;
        }
        // an index the helper initialized was nobody's: nothing to put back
        hv.changed = !hv.initialized;
        hv.done = true;
        eprintln!(
            "oneios-audio: host volume: One UI's media volume on the speaker was index {index} of {max}; set to the \
             maximum for the session: the stream plays at full scale, iOS's volume is the one that counts (One UI's \
             saved volume is not changed; {})",
            if hv.initialized {
                "the index was the new audio policy's, not One UI's: not put back"
            } else {
                "the index is put back when the helper ends"
            }
        );
    }

    /// When the helper ends: the index it found back.
    fn host_volume_restore(&self) {
        let mut hv = locked(&self.host_volume);
        if hv.changed {
            let rc = self.aaudio.set_volume_index(hv.found);
            eprintln!(
                "oneios-audio: host volume: One UI's media volume on the speaker put back to index {} of {} (status {rc})",
                hv.found, hv.max
            );
        }
        *hv = HostVolume::default();
    }

    /// AAudio_setMMapPolicy (process-wide, read at each open): whether it took.
    fn mmap_policy(&self, policy: i32) -> bool {
        let Some(rc) = self.aaudio.set_mmap_policy(policy) else { return false };
        if rc != AAUDIO_OK {
            eprintln!(
                "oneios-audio: AAudio_setMMapPolicy({}): {}",
                if policy == POLICY_NEVER { "NEVER" } else { "AUTO" },
                self.aaudio.result_text(rc)
            );
        }
        rc == AAUDIO_OK
    }

    fn mmap_off(&self) {
        let refused = self.mmap_policy(POLICY_NEVER);
        self.mmap_refused.store(refused, Ordering::Relaxed);
        if !refused {
            eprintln!("oneios-audio: MMAP not refused: a stream that is not MMAP exclusive gets performance mode none");
        }
    }

    /// The writer thread's boost: uclamp.min with its policy and nice kept (SCHED_OTHER).
    fn boost_writer(&self) {
        let u = self.settings.uclamp_min;
        if u == 0 {
            return;
        }
        if let Err(e) = crate::cpu::set_uclamp_min(0, u) {
            eprintln!("oneios-audio: speaker writer: uclamp.min {u}: {}", xh_core::sys::error_text(&e));
        }
    }

    fn open_with(
        &self,
        output: bool,
        rate: u32,
        channels: u32,
        perf: i32,
        sharing: i32,
        input_preset: i32,
    ) -> Option<Arc<dyn AStream>> {
        let capacity_frames = if !output && self.native_input() { 3840 } else { 0 };
        match self.aaudio.open(&StreamRequest { output, rate, channels, perf, sharing, input_preset, capacity_frames })
        {
            Ok(s) => Some(s),
            Err(rc) => {
                if output {
                    self.out_open_rc.store(rc, Ordering::Relaxed);
                }
                eprintln!(
                    "oneios-audio: open {}: {}",
                    if output { "speaker" } else { "microphone" },
                    self.aaudio.result_text(rc)
                );
                None
            }
        }
    }

    fn native_input(&self) -> bool {
        self.settings.native_mic || self.in_native.load(Ordering::Acquire)
    }

    /// The NDK's shared, non-MMAP path uses android::AudioRecord. Match iDroid's
    /// MicLink source and layout, independent of the speaker's MMAP policy.
    fn open_native_input(&self) -> Option<Arc<dyn AStream>> {
        let stream = self.open_with(false, RATE, 1, PERF_NONE, SHARING_SHARED, INPUT_PRESET_VOICE_RECOGNITION)?;
        if stream.sample_rate() != RATE as i32
            || stream.channel_count() != 1
            || stream.sharing_mode() != SHARING_SHARED
            || stream.mmap_used() == 1
        {
            eprintln!("oneios-audio: microphone: incompatible native input format or route");
            stream.close();
            return None;
        }
        Some(stream)
    }

    fn prepare_input(self: &Arc<Self>) {
        if self.in_native.swap(true, Ordering::AcqRel) {
            return;
        }
        let me = self.clone();
        if let Err(e) = xh_core::thread::spawn("audio-prepare", move || {
            let mut ready = locked(&me.in_ready);
            if me.in_gen.load(Ordering::Acquire) != 0 {
                return; // first demand got here before the worker
            }
            let t0 = time::monotonic_s();
            *ready = me.open_native_input();
            let ms = ((time::monotonic_s() - t0) * 1000.0) as u64;
            let state = if ready.is_some() { "prepared, capture stopped" } else { "unavailable" };
            eprintln!("oneios-audio: microphone: shared AudioRecord {state} in {ms} ms");
        }) {
            eprintln!("oneios-audio: microphone: prepare worker unavailable: {e:?}");
        }
    }

    fn open_mic(&self, rate: u32, channels: u32, mic: &mut MicOpen) -> (Option<Arc<dyn AStream>>, i32, String) {
        let current = || self.in_gen.load(Ordering::Acquire) == mic.generation;
        if self.native_input() {
            let stream = if current() { mic.prepared.take().or_else(|| self.open_native_input()) } else { None };
            return (stream, PERF_NONE, "AudioRecord, preset voice recognition".into());
        }
        // NONE excludes MMAP. Keep the hosted preset fallbacks and the stereo downmix for mono-rejecting HALs.
        let presets =
            [INPUT_PRESET_VOICE_RECOGNITION, INPUT_PRESET_GENERIC, INPUT_PRESET_UNPROCESSED, INPUT_PRESET_CAMCORDER];
        let mut attempts: Vec<(u32, i32)> = presets.iter().map(|&p| (channels, p)).collect();
        if channels == 1 {
            attempts.push((2, INPUT_PRESET_VOICE_RECOGNITION));
            attempts.push((2, INPUT_PRESET_GENERIC));
            attempts.push((2, INPUT_PRESET_UNPROCESSED));
        }
        for (idx, (ch, preset)) in attempts.into_iter().enumerate() {
            if !current() {
                break;
            }
            if let Some(st) = self.open_with(false, rate, ch, PERF_NONE, SHARING_SHARED, preset) {
                let why = if idx == 0 {
                    format!("preset {}", preset_name(preset))
                } else {
                    format!("preset {} {} ch (fallback #{idx})", preset_name(preset), ch)
                };
                return (Some(st), PERF_NONE, why);
            }
        }
        (None, PERF_NONE, String::new())
    }

    /// The speaker's stream on the first path given (the header's 1, 2, 3); sets the ring's out_path. Also what was
    /// asked and what was passed over (`why`).
    fn open_speaker(&self, rate: u32, channels: u32) -> (Option<Arc<dyn AStream>>, i32, String) {
        let s = &self.settings;
        let mut path = OutPath::Legacy;
        let mut why = String::new();
        let mut asked;
        if self.mmap_dead.load(Ordering::Relaxed) {
            why = "an earlier MMAP stream did not start or its server took no frames".to_owned();
        } else if s.perf_mode == PERF_LOW_LATENCY
            && s.mmap_want != MmapWant::Off
            && self.aaudio.audio_services().is_some_and(|sv| !sv.aaudio)
        {
            // #551: AAudio's MMAP open looks media.aaudio up first and waits for it; without it the open would only
            // wait, then fall back to this same mixer track.
            why = "media.aaudio not registered".to_owned();
        } else if s.perf_mode == PERF_LOW_LATENCY && s.mmap_want != MmapWant::Off {
            // Without AAudio_setMMapPolicy the system's aaudio.mmap_policy decides (2, AUTO, on the phone).
            let _ = self.mmap_policy(POLICY_AUTO);
            self.mmap_refused.store(false, Ordering::Relaxed);
            asked = PERF_LOW_LATENCY;
            let sharing = if s.mmap_want == MmapWant::Exclusive { SHARING_EXCLUSIVE } else { SHARING_SHARED };
            let mut stream = self.open_with(true, rate, channels, asked, sharing, 0);
            match &stream {
                None => why = "LOW_LATENCY with MMAP did not open".to_owned(),
                Some(st) => {
                    let used = st.mmap_used();
                    let exclusive = st.sharing_mode() == SHARING_EXCLUSIVE; // a legacy track is never exclusive
                    if exclusive && used != 0 {
                        path = OutPath::MmapExclusive;
                    } else if used == 1 && system_server_up() {
                        path = OutPath::MmapShared;
                    } else if used == 0 {
                        why = "MMAP not given".to_owned(); // AAudio's own legacy track: kept
                    } else {
                        why = if used == 1 {
                            "MMAP shared without system_server (its endpoint thread would wait for scheduling_policy \
                             forever): closed before its start"
                        } else {
                            "MMAP use not known and not exclusive: closed"
                        }
                        .to_owned();
                        st.close();
                        stream = None;
                    }
                }
            }
            if stream.is_some() {
                self.ring().out_path = path;
                return (stream, asked, why);
            }
        } else {
            if why.is_empty() {
                why = if s.perf_mode == PERF_LOW_LATENCY { "ONEIOS_AUDIO_MMAP=off" } else { "ONEIOS_AUDIO_PERF=none" }
                    .to_owned();
            }
        }
        self.mmap_off();
        asked = if self.mmap_refused.load(Ordering::Relaxed) { s.perf_mode } else { PERF_NONE };
        let mut stream = self.open_with(true, rate, channels, asked, SHARING_SHARED, 0);
        if let Some(st) = &stream {
            if asked != PERF_NONE && st.mmap_used() == 1 {
                eprintln!(
                    "oneios-audio: speaker: MMAP in use despite the policy: opened again with performance mode none"
                );
                st.close();
                asked = PERF_NONE;
                stream = self.open_with(true, rate, channels, asked, SHARING_SHARED, 0);
            }
        }
        self.ring().out_path = OutPath::Legacy;
        (stream, asked, why)
    }

    fn open_stream(
        &self,
        rate: u32,
        channels: u32,
        prefill: bool,
        mut mic: Option<&mut MicOpen>,
    ) -> Option<Arc<dyn AStream>> {
        let output = mic.is_none();
        let was_ready = mic.as_ref().is_some_and(|m| m.prepared.is_some());
        let open_t0 = time::monotonic_s();
        let (stream, asked, why) = match mic.as_deref_mut() {
            Some(mic) => self.open_mic(rate, channels, mic),
            None => self.open_speaker(rate, channels),
        };
        let open_ms = ((time::monotonic_s() - open_t0) * 1000.0) as u64;
        if let Some(m) = mic.as_deref_mut() {
            m.open_ms += open_ms;
        }
        let stream = stream?;
        let burst = stream.frames_per_burst();
        let (out_path, target_ms) = if output {
            // The level's floor: 5 ms above what an MMAP reader takes before the guest's next period, 20 ms above a
            // mixer's next pull (ONEIOS_AUDIO_TARGET_MS sets it for both). The DSP may take a burst at once: on MMAP
            // exclusive the floor is at least a burst.
            let mut r = self.ring();
            r.continuous = r.out_path != OutPath::Legacy;
            let burst_ms = if burst > 0 { (burst as u32 * 1000).div_ceil(RATE) } else { 0 };
            r.target_ms = if self.settings.target_env_ms != 0 {
                self.settings.target_env_ms
            } else if r.passthrough {
                NATIVE_TARGET_MS
            } else if !r.continuous {
                20
            } else if r.out_path == OutPath::MmapExclusive && burst_ms > 5 {
                burst_ms
            } else {
                5
            };
            r.target_max_ms = r.target_ms.max(80);
            (r.out_path, r.target_ms)
        } else {
            (OutPath::Legacy, 0)
        };
        // AAudio's own buffer: ONEIOS_AUDIO_BURSTS bursts, or (by default) a burst plus the target plus a chunk, as the
        // writer keeps it (buffer_fit).
        if output && burst > 0 {
            let frames = if self.settings.buffer_bursts != 0 {
                burst * self.settings.buffer_bursts as i32
            } else {
                burst + (ms_frames(target_ms) + CHUNK) as i32
            };
            let capacity = stream.buffer_capacity();
            stream.set_buffer_size(if capacity > 0 && frames > capacity { capacity } else { frames });
        }
        eprintln!(
            "oneios-audio: {} open: {} Hz, {} channel(s), {} asked, {} given, sharing {}, mmap {}, burst {burst}, buffer {} \
             of {} frames, device {}, session {}{}{}{}{}{}",
            if output { "speaker" } else { "microphone" },
            stream.sample_rate(),
            stream.channel_count(),
            perf_name(asked),
            perf_name(stream.performance_mode()),
            if stream.sharing_mode() == SHARING_EXCLUSIVE { "exclusive" } else { "shared" },
            stream.mmap_used(),
            stream.buffer_size(),
            stream.buffer_capacity(),
            stream.device_id(),
            stream.session_id(),
            if output || !why.is_empty() { "; " } else { "" },
            if output { path_name(out_path) } else { "" },
            if why.is_empty() { "" } else if output { " (" } else { "" },
            why,
            if why.is_empty() || !output { "" } else { ")" }
        );
        // Native MMAP gets a full buffer before requestStart. Some HALs accept only a partial write before
        // START, so let the blocking writer finish priming and check for a real read in that case.
        if output && self.ring().passthrough {
            eprintln!(
                "oneios-audio: speaker: PCM passthrough, target {target_ms} ms, burst capacity {} ms",
                frames_ms(self.ring().capacity_frames())
            );
            if out_path != OutPath::Legacy {
                let _ = prefill_speaker(&*stream);
            }
        }
        // AAudio's START is asynchronous; a HAL that needs its buffer full first (probe_prefill) gets it before it.
        if output && prefill && !prefill_speaker(&*stream) {
            stream.close();
            return None;
        }
        if let Some(m) = mic.as_deref_mut() {
            if self.in_gen.load(Ordering::Acquire) != m.generation {
                if m.keep_on_cancel {
                    m.parked = Some(stream);
                    eprintln!("oneios-audio: microphone: opened after the guest's STOP: parked before requestStart");
                } else {
                    stream.close();
                    eprintln!("oneios-audio: microphone: opened after the guest's STOP: closed before requestStart");
                }
                return None;
            }
        }
        let start_t0 = time::monotonic_s();
        let rc = stream.request_start();
        let start_ms = ((time::monotonic_s() - start_t0) * 1000.0) as u64;
        if let Some(m) = mic.as_deref_mut() {
            m.start_ms += start_ms;
        }
        if rc != AAUDIO_OK {
            if output {
                self.out_open_rc.store(rc, Ordering::Relaxed);
            }
            eprintln!(
                "oneios-audio: start {}: {}",
                if output { "speaker" } else { "microphone" },
                self.aaudio.result_text(rc)
            );
            stream.close();
            if output && out_path != OutPath::Legacy {
                // The HAL opened the MMAP stream but could not route it (Z Fold5, issue 416: PAL has no MMAP playback
                // graph for the device, AAUDIO_ERROR_DISCONNECTED). It fails the same way each time: the mixer track.
                eprintln!(
                    "oneios-audio: speaker: {} did not start: opened again as a mixer track",
                    path_name(out_path)
                );
                self.mmap_dead.store(true, Ordering::Relaxed);
                return self.open_stream(rate, channels, false, None);
            }
            if was_ready {
                // Android may disconnect a prepared stream during a device change.
                // Recreate this same input once, with cancellation checked again.
                return self.open_stream(rate, channels, false, mic);
            }
            return None;
        }
        Some(stream)
    }

    /// The speaker's report line ("running", "stopped", "stopped by the guest").
    fn out_report(&self, when: &str) {
        let (s, fill, aim, pull, period, continuous, out_path) = {
            let mut r = self.ring();
            let s = r.stats;
            r.stats.fill_min = r.count;
            r.stats.fill_max = r.count;
            r.stats.e2e_sum = 0.0; // the end to end is per report
            r.stats.e2e_max = 0.0;
            r.stats.late_sum = 0.0;
            r.stats.e2e_n = 0;
            r.stats.signal = StereoSignal::default();
            (s, r.count, r.target, r.pulls.size, r.pulls.period, r.continuous, r.out_path)
        };
        let dir = self.dir(true);
        let queued = dir.as_ref().and_then(|d| d.pipeline_frames());
        let xruns = dir.as_ref().map_or(0, |d| d.stream.xrun_count());
        let pulled = if continuous {
            format!(
                "the reader takes frames all the time ({})",
                if out_path == OutPath::MmapExclusive { "MMAP exclusive" } else { "MMAP shared" }
            )
        } else if pull != 0 {
            format!("server pulls {pull} frames every {:.1} ms", period * 1e3)
        } else {
            "server pulls not seen".to_owned()
        };
        let told = match self.told_frames() {
            0 => "not known".to_owned(),
            t => format!("{} ms", frames_ms(t)),
        };
        let e2e = if s.e2e_n != 0 {
            let n = f64::from(s.e2e_n);
            format!(
                "end-to-end {:.0} ms (max {:.0}; the guest's period late by {:.1} ms + the host {:.0} ms; iOS is told {told})",
                s.e2e_sum / n * 1e3,
                s.e2e_max * 1e3,
                s.late_sum / n * 1e3,
                (s.e2e_sum - s.late_sum) / n * 1e3
            )
        } else {
            format!("end-to-end not measured (no guest period with a timestamp; iOS is told {told})")
        };
        let signal = s.signal.report();
        let started = dir.as_ref().map_or(time::monotonic_s(), |d| d.started());
        let ms_of = |q: Option<i64>| q.map_or(-1, |q| frames_ms(q as u32) as i64);
        eprintln!(
            "oneios-audio: speaker {when}: {:.1} s, {} frames in, {} played, {} underruns, {} overflows ({} frames \
             dropped), slips +{}/-{}, {} frames of silence cut, ring {} ms ({}..{}, target {}, peak {}), margin {} ms, \
             {pulled}, AAudio {} ms queued, {xruns} xruns; latency about {} ms; {e2e}; {signal}; {} idle pauses",
            time::monotonic_s() - started,
            s.r#in,
            s.played,
            s.underruns,
            s.overflows,
            s.dropped,
            s.slips_up,
            s.slips_down,
            s.silence,
            frames_ms(fill),
            frames_ms(s.fill_min),
            frames_ms(s.fill_max),
            frames_ms(aim),
            frames_ms(s.target_peak.max(aim)),
            s.margin * 1000 / RATE as i32,
            ms_of(queued),
            ms_of(queued.map(|q| q + i64::from(fill))),
            s.idle_pauses
        );
    }

    /// AAudio's buffer size is AudioFlinger's start threshold (a new track is not read until it holds that much) and
    /// the most a blocking write leaves in it. Fitted to the most the level needs (a burst, which is at least a pull,
    /// plus the target) and a chunk: the start then adds no more than that chunk, and a backlog waits in the ring,
    /// where its silence can be cut. Set again when the target moves; ONEIOS_AUDIO_BURSTS fixes it instead.
    fn buffer_fit(&self, d: &Dir, aim: u32) {
        if self.settings.buffer_bursts != 0 {
            return;
        }
        let capacity = d.stream.buffer_capacity();
        let frames = (d.burst + aim + CHUNK) as i32;
        d.stream.set_buffer_size(if capacity > 0 && frames > capacity { capacity } else { frames });
    }

    /// The native link remains open between sounds. Only the writer changes playback state.
    /// Never hold the ring across a HAL transition. A packet that races the pause stays queued,
    /// and teardown clears run and wakes the same condition before joining the writer.
    fn park_native_speaker(&self, d: &Dir) -> SpeakerResume {
        let paused = d.stream.pause_output();
        if paused == Ok(false) {
            return SpeakerResume::PauseUnsupported;
        }
        let mut r = self.ring();
        if paused.is_ok() {
            r.stats.idle_pauses += 1;
        }
        let mut r = self
            .ring_more
            .wait_while(r, |r| r.count == 0 && d.run.load(Ordering::Acquire))
            .unwrap_or_else(PoisonError::into_inner);
        if !d.run.load(Ordering::Acquire) {
            return SpeakerResume::Exit;
        }
        r.consuming = false;
        drop(r);
        // Pause preserves the buffer, which contains only our silence. A stale read counter
        // from the previous burst cannot establish that a resumed route is consuming PCM.
        let read_before_start = d.stream.frames_read();
        let rc = match paused {
            Ok(_) => d.stream.request_start(),
            Err(error) => error,
        };
        if rc != AAUDIO_OK {
            eprintln!("oneios-audio: speaker: idle transition failed ({}), reconnecting", self.aaudio.result_text(rc));
            self.ring().reopen = Reopen::Reconnect;
            return SpeakerResume::Exit;
        }
        demote_realtime();
        SpeakerResume::Started { read_before_start }
    }

    /// The writer moves CHUNK frames at a time from the ring to AAudio (a blocking write: the server paces it). It
    /// waits while the ring has less than a chunk and AAudio still holds what its next pull needs; only when AAudio is
    /// about to run dry does it play what the ring has and silence for the rest (an underrun), and prime again.
    /// Priming (and while the guest is stopped): silence keeps AAudio's level at the need (the pull's part plus the
    /// target); the guest's audio starts on that level, so the pull after it still finds a margin of the target.
    fn writer(self: Arc<Helper>, d: Arc<Dir>) {
        let passthrough = self.ring().passthrough;
        let mut native_idle = (passthrough && self.settings.native_idle).then(NativeIdle::default);
        let mut resume_read: Option<i64> = None;
        // Positions in this stream of guest audio still in flight. The original PCM remains just behind
        // the ring head. Keep positions only, so an MMAP stall can rewind past a partial write and any
        // earlier writes the DSP never took, excluding the silence supplied by the helper.
        let mut pending = NativePending::default();
        let mut mmap_capacity = 0;
        let mut prime_since = None;
        let mut chunk = vec![0i16; (CHUNK as usize + 4) * 2];
        let mut from = vec![0i16; (CHUNK as usize + 4) * 2];
        let low_blind = i64::from(d.burst / 2);
        // the level (less the pull's part), averaged over about 200 chunks (1 s)
        let (mut level, mut reference) = (-1.0f64, -1.0f64);
        let (mut settled, mut seen, mut phase_chunks) = (0u32, 0u32, 0u32);
        // quiet_since: the last underrun or target change
        let (mut ring_average, mut quiet_since) = (0.0f64, time::monotonic_s());
        let mut phase = false;
        let mut xruns_seen = d.stream.xrun_count();
        let mut reported = d.started();
        // Bound native recovery even when a DSP stalls during a partial write.
        let stall_s = if passthrough { 0.3 } else { 1.0 };
        let mut read_seen = d.stream.frames_read();
        let mut read_moved = time::monotonic_s();
        // consecutive writes the server took nothing of
        let mut idle = 0u32;
        // consecutive negative write errors (e.g. AAUDIO_ERROR_DISCONNECTED -> reopen)
        let mut write_errors = 0u32;
        // De-click state: last written stereo frame and whether the next real audio chunk needs a micro fade-in.
        let mut last_sample = [0i16; 2];
        let mut need_fade_in = true;
        self.boost_writer();
        let mut fitted = {
            let mut r = self.ring();
            r.pulls = Pulls::reset(d.stream.frames_read());
            r.target
        };
        self.buffer_fit(&d, fitted);
        while d.run.load(Ordering::Acquire) {
            let want_fit = self.ring().target;
            if want_fit != fitted {
                fitted = want_fit;
                self.buffer_fit(&d, fitted);
            }
            let read = d.stream.frames_read();
            let written = d.stream.frames_written();
            let queued = (written - read).max(0);
            let xruns = d.stream.xrun_count();
            let buf_sz = d.stream.buffer_size();
            let buf_cap = d.stream.buffer_capacity();
            let now = time::monotonic_s();
            // Its DSP never started (no timestamp; this phone's HAL does it now and then) or stopped: AAudio holds
            // frames and takes none. The receive loop reopens the speaker on the legacy path, once.
            if read != read_seen {
                read_seen = read;
                read_moved = now;
                if read > 0 {
                    self.reconnects_since_read.store(0, Ordering::Relaxed);
                }
            } else if queued > 0 && now - read_moved >= stall_s {
                let mut r = self.ring();
                if r.out_path != OutPath::Legacy {
                    r.reopen = Reopen::FallbackLegacy;
                    drop(r);
                    eprintln!(
                        "oneios-audio: speaker: the server took no frames in {}: the speaker is reopened as a mixer track",
                        if passthrough { "300 ms" } else { "1 s" }
                    );
                    break;
                }
                if resume_read.is_some() && now - read_moved >= 1.0 {
                    r.reopen = Reopen::Reconnect;
                    eprintln!("oneios-audio: speaker: mixer did not resume in 1 s, reconnecting");
                    break;
                }
            }
            let (mut take, mut length) = (0u32, CHUNK);
            let (mut play, mut cut, mut discontinuity) = (false, false, false);
            let mut r = self.ring();
            if r.proactive_raised {
                r.proactive_raised = false;
                quiet_since = now;
            }
            r.pulls.saw(read, now);
            // An MMAP reader (the DSP, or AAudio's endpoint every burst) takes frames all the time: what it takes
            // before the guest's next period comes in is a chunk, whatever the phase. A mixer takes a period at a time
            // (its pulls). AAudio's endpoint (MMAP shared) takes a burst at a time on top of that.
            let ahead: Option<i64> = if r.continuous {
                Some(i64::from(CHUNK) + if r.out_path == OutPath::MmapShared { i64::from(d.burst) } else { 0 })
            } else {
                r.pulls.ahead(now)
            };
            if xruns > xruns_seen {
                // AAudio ran dry (the writer was late): the level goes up
                r.stats.xruns += (xruns - xruns_seen) as u64;
                if !r.passthrough || !r.priming {
                    r.raise_target(now);
                }
                quiet_since = now;
                (level, reference, settled, phase_chunks) = (-1.0, -1.0, 0, 0);
            }
            xruns_seen = xruns;
            if !r.continuous && ahead.is_some() && !r.pulls.told {
                r.pulls.told = true;
                eprintln!(
                    "oneios-audio: speaker: the server pulls {} frames every {:.1} ms: the level follows its pulls",
                    r.pulls.size,
                    r.pulls.period * 1e3
                );
            }
            if ahead.is_some() != phase {
                phase = ahead.is_some();
                (level, reference, settled, phase_chunks) = (-1.0, -1.0, 0, 0);
            }
            let ahead_v = ahead.unwrap_or(-1);
            // A HAL that resets its position on restart must advance from the new position.
            // A downward correction to an interpolated count is not a fresh read either.
            if let Some(before) = &mut resume_read {
                *before = (*before).min(read.max(0));
            }
            let taken = read > 0 && resume_read != Some(read);
            if taken && resume_read.take().is_some() {
                // We paused only after the guest drained. The new stream position
                // can start at zero, even if priming briefly reported the old one.
                pending.accepted_end = 0;
            }
            if taken && !r.consuming {
                r.allowance = r.count; // the stall is over: what it left is the allowance
            }
            r.consuming = taken;
            if r.consuming {
                let floor = r.target + ms_frames(60);
                let keep = r.count.max(floor);
                if keep < r.allowance {
                    r.allowance = keep;
                }
            }
            if seen != r.generation {
                seen = r.generation;
                (level, reference, settled, ring_average, phase_chunks) = (-1.0, -1.0, 0, 0.0, 0);
            }
            // The target back toward its floor after a quiet while. While the guest is playing, the target comes down
            // only when the latest guest period of the quiet while came within `lowered - 3 ms` (both MMAP and Legacy
            // mixer: lowering below the guest's jitter immediately causes another underrun). While idle during linger,
            // a Legacy mixer track still decays back to its floor.
            let decay_s = f64::from(self.settings.target_decay_s);
            if r.target > ms_frames(r.target_ms) && now - quiet_since >= decay_s {
                let lowered = if r.target > ms_frames(r.target_ms + 5) {
                    r.target - ms_frames(5)
                } else {
                    ms_frames(r.target_ms)
                };
                let jitter_ok = r.window_periods != 0 && r.window_late_max * 1e3 + 3.0 < f64::from(frames_ms(lowered));
                if jitter_ok || (!r.continuous && !r.guest_on) {
                    r.target = lowered;
                    (level, reference, settled, phase_chunks) = (-1.0, -1.0, 0, 0);
                    eprintln!(
                        "oneios-audio: speaker: target {} ms ({} s without an underrun)",
                        frames_ms(r.target),
                        self.settings.target_decay_s
                    );
                }
                quiet_since = now;
                r.window_late_max = 0.0;
                r.window_periods = 0;
            }
            let target = i64::from(r.target);
            let burst = i64::from(d.burst);
            // The need: what the next pull takes from what came in since the last one, plus the target. Blind: a burst
            // plus the target, at every moment. An MMAP reader: what it takes beyond the chunk a guest period brings
            // (none for the DSP, a burst for AAudio's endpoint, which takes one at a time): priming to the whole of
            // `ahead` left the level a chunk high when the guest's first period came in.
            let need = target
                + if r.continuous {
                    ahead_v - i64::from(CHUNK)
                } else if phase {
                    ahead_v
                } else {
                    burst
                };
            // Cap AAudio's priming fill to what the stream's buffer can actually hold so `target` above
            // `buffer_capacity` (e.g. >= 65 ms on S24 Ultra's 3072-frame MMAP buffer) never deadlocks priming in
            // permanent silence; any remaining target headroom lives in `r.ring`.
            let aaudio_cap = aaudio_prime_cap(buf_sz, buf_cap, burst, r.continuous);
            let aaudio_need = if aaudio_cap > 0 { need.min(aaudio_cap) } else { need };
            // About to run dry: below what the next pull takes; for AAudio's endpoint below its burst; for the DSP below
            // 2 ms (the writer's wait and a write).
            let low = if r.out_path == OutPath::MmapShared {
                burst
            } else if r.continuous {
                i64::from(ms_frames(2))
            } else if phase {
                ahead_v
            } else {
                low_blind
            };
            let count = i64::from(r.count);
            let margin = count + queued - if phase { ahead_v } else { burst };
            r.stats.margin = if level >= 0.0 && phase { level as i32 } else { margin as i32 };
            let native_mmap = passthrough && r.continuous;
            if passthrough {
                if native_mmap && buf_cap > 0 {
                    mmap_capacity = buf_cap; // A disconnected route can stop reporting its capacity.
                }
                while pending.guest.front().is_some_and(|span| span.end <= read) {
                    pending.guest.pop_front();
                }
                // A short IDAU sound can end in a partial chunk. The ring drains as soon as
                // we write it, while the endpoint can still have the entire sound queued.
                if native_idle
                    .as_mut()
                    .is_some_and(|policy| policy.should_pause((now * 1000.0) as u64, count == 0 && pending.is_empty()))
                {
                    r.priming = true;
                    r.clock = GuestClock::default();
                    drop(r);
                    match self.park_native_speaker(&d) {
                        SpeakerResume::Exit => break,
                        SpeakerResume::PauseUnsupported => native_idle = None,
                        SpeakerResume::Started { read_before_start } => {
                            // Neither the pause nor the previous burst is evidence of a DSP stall.
                            // Rebuild pull timing and wait for a new read before consuming the ring.
                            read_seen = read_before_start;
                            resume_read = Some(read_before_start);
                            read_moved = time::monotonic_s();
                            quiet_since = read_moved;
                            prime_since = None;
                            xruns_seen = d.stream.xrun_count();
                            self.ring().pulls = Pulls::reset(read_before_start);
                        }
                    }
                    continue;
                }
                // A mixer empties a whole period at once. An empty queue right after that read still
                // leaves a period for the next guest packet. Allow it until one chunk before the next
                // pull, using the first observed pull even before the median is available.
                let needs_silence = if r.continuous {
                    queued < low
                } else {
                    let pull = if phase { r.pulls.size } else { r.pulls.group.max(1) };
                    let elapsed = (now - r.pulls.group_at) * f64::from(RATE);
                    queued < i64::from(pull) && elapsed >= f64::from(pull.saturating_sub(CHUNK))
                };
                // Fill to the actual start threshold, even on the mixer. Until a read proves the path works,
                // leave every guest frame in the ring for fallback. Bound rebuffering even for a single
                // frame on a small buffer where the observed queue can never reach the target.
                if r.priming && r.consuming && r.count != 0 {
                    let waited = now - *prime_since.get_or_insert(now);
                    if count + queued >= target || waited * f64::from(RATE) >= target as f64 || !r.guest_on {
                        r.priming = false;
                        prime_since = None;
                    }
                }
                if !r.priming && r.count != 0 {
                    play = true;
                    take = r.count.min(CHUNK);
                    length = take;
                    if r.discontinuity {
                        pending.guest.clear();
                    }
                    r.discontinuity = false;
                } else if r.priming || !r.guest_on || needs_silence {
                    if !r.priming && r.guest_on {
                        r.stats.underruns += 1;
                    }
                    r.priming = true;
                    play = true;
                }
            } else if !r.priming
                && r.count >= CHUNK
                && margin > target + i64::from(ms_frames(10))
                && r.silent(r.head, CHUNK)
            {
                cut = true; // a backlog's silence: dropped, the level comes down at once
                r.head = (r.head + CHUNK) % r.capacity_frames();
                r.count -= CHUNK;
                r.stats.silence += u64::from(CHUNK);
                r.discontinuity = true; // smooth across the cut if live audio follows a dropped silent gap
                                        // Clamp the slow EMA to the post-cut reality instead of blindly subtracting CHUNK: a sudden burst
                                        // of silent periods hasn't entered `level` yet, so subtracting CHUNK plunged `level` far below
                                        // `target` and drove runaway `slips_up` into an already full AAudio queue.
                if level >= 0.0 {
                    let after = (margin - i64::from(CHUNK)) as f64;
                    if level > after {
                        level = after;
                    }
                }
                ring_average = ring_average.min(f64::from(r.count));
            } else if r.priming {
                // Before the guest's first chunk (and while it is stopped) AAudio is kept at `aaudio_need` with
                // silence: a track left empty is disabled by the mixer, and the level the guest's audio starts on is
                // that. On MMAP, the guest's first chunk goes in on top of `aaudio_need` in AAudio; when `need`
                // exceeds `aaudio_cap`, the extra headroom accumulates in `r.ring` (`count + queued >= need`).
                let prime_ready = if r.continuous {
                    queued >= aaudio_need && (need <= aaudio_cap || count + queued >= need)
                } else {
                    count + queued >= need
                };
                if r.count >= CHUNK && prime_ready {
                    r.priming = false;
                } else if queued < aaudio_need {
                    // silence, as much as is missing
                    play = true;
                    let missing = aaudio_need - queued;
                    length = if missing >= i64::from(CHUNK) {
                        CHUNK
                    } else if missing < 16 {
                        16
                    } else {
                        missing as u32
                    };
                }
            }
            if passthrough || play || r.priming || cut {
            } else if r.count >= CHUNK {
                r.starved = false;
                play = true;
                discontinuity = r.discontinuity;
                r.discontinuity = false;
                let now_level = margin as f64;
                phase_chunks = phase_chunks.saturating_add(1);
                level = if level < 0.0 {
                    now_level
                } else if phase && phase_chunks <= 16 {
                    // Running mean over the first 16 chunks (80 ms / ~4 mixer pulls) after a reset so a startup pull
                    // transient does not lock the slow 1 s EMA onto a trough and drive spurious startup `slips_up`.
                    level + (now_level - level) / f64::from(phase_chunks)
                } else {
                    level + (now_level - level) / 200.0
                };
                ring_average += (f64::from(r.count) - ring_average) / 200.0;
                take = CHUNK;
                let t = f64::from(r.target);
                // A slip: the chunk's 240 ring frames are played as 239 or 237 (the level comes down by 1 or 3) or as
                // 241 (up). Hold unity speed during the 80 ms settle window after a level reset.
                if phase {
                    if phase_chunks > 16 {
                        // On MMAP the downward deadband stays 1 ms at a 5 ms target (preventing sitting at 0) and scales
                        // smoothly up to 5 ms at higher targets so minor jitter doesn't oscillate pitch.
                        let low_band =
                            if r.continuous { ms_frames(1).max(r.target / 4).min(ms_frames(5)) } else { ms_frames(5) };
                        // The level's aim is the target above what the next pull takes: one frame fewer per chunk while it
                        // is 5 ms above (drift), three while 10 ms above (a start: the track's start threshold and its first
                        // pull's phase leave 20-40 ms; a backlog), one more while below `target - low_band`.
                        if level > t + f64::from(ms_frames(10)) {
                            length = CHUNK - 3;
                            r.stats.slips_down += 3;
                            level -= 3.0;
                        } else if level > t + f64::from(ms_frames(5)) {
                            length = CHUNK - 1;
                            r.stats.slips_down += 1;
                            level -= 1.0;
                        } else if level + f64::from(low_band) < t {
                            length = CHUNK + 1;
                            r.stats.slips_up += 1;
                            level += 1.0;
                        }
                    }
                } else {
                    // Blind (the pulls not seen yet): the level's reference is its value 1 s after the start; fewer
                    // frames while the ring holds more than it needs (after a stall or a burst of late periods: that is
                    // latency), three fewer while it holds 40 ms more.
                    if reference < 0.0 {
                        settled += 1;
                        if settled == 200 {
                            reference = level;
                        }
                    }
                    if ring_average > t + f64::from(ms_frames(40)) {
                        length = CHUNK - 3;
                        r.stats.slips_down += 3;
                        level -= 3.0;
                        ring_average -= 3.0;
                    } else if (reference >= 0.0 && level > reference + f64::from(ms_frames(5)))
                        || ring_average > t + f64::from(ms_frames(10))
                    {
                        length = CHUNK - 1;
                        r.stats.slips_down += 1;
                        level -= 1.0;
                        ring_average -= 1.0;
                    } else if reference >= 0.0 && level + f64::from(ms_frames(5)) < reference {
                        length = CHUNK + 1;
                        r.stats.slips_up += 1;
                        level += 1.0;
                    }
                }
            } else if !r.guest_on {
                // the guest stopped: its tail, then silence
                r.starved = false;
                play = true;
                take = r.count;
                if take == 0 {
                    r.priming = true;
                }
            } else if queued
                < (if r.starved { low + i64::from(CHUNK) + if r.continuous { burst } else { 0 } } else { low })
            {
                // AAudio is about to run dry while the guest is active: pace minimal silence chunks (keeping
                // `low + CHUNK` on Legacy or `low + CHUNK + burst` on MMAP so AAudio does not xrun) instead of
                // blasting full `aaudio_need` (40-80 ms) of silence before a briefly stalled guest bursts back.
                play = true;
                take = r.count;
                if !r.starved {
                    r.starved = true;
                    r.stats.underruns += 1;
                    r.raise_target(now);
                    quiet_since = now;
                    (level, reference, settled, phase_chunks) = (-1.0, -1.0, 0, 0);
                }
            }
            let dst = if passthrough { &mut chunk } else { &mut from };
            let first = 2 * take.min(r.capacity_frames() - r.head) as usize;
            let start = 2 * r.head as usize;
            let samples = 2 * take as usize;
            dst[..first].copy_from_slice(&r.ring[start..start + first]);
            dst[first..samples].copy_from_slice(&r.ring[..samples - first]);
            r.head = (r.head + take) % r.capacity_frames();
            r.count -= take;
            r.stats.played += u64::from(take);
            if play && r.count < r.stats.fill_min {
                r.stats.fill_min = r.count;
            }
            if !play && !cut {
                // nothing to do: wait for the guest's next period (1 ms when AAudio is getting thin or starved, else 2 ms)
                let wait_ms = if r.guest_on && (r.continuous || r.starved) && queued < low + i64::from(ms_frames(3)) {
                    1
                } else {
                    2
                };
                r = self
                    .ring_more
                    .wait_timeout(r, Duration::from_millis(wait_ms))
                    .unwrap_or_else(PoisonError::into_inner)
                    .0;
            }
            let aim = r.target;
            drop(r);
            if aim != fitted {
                fitted = aim;
                self.buffer_fit(&d, aim);
            }
            if play {
                if passthrough {
                    if take == 0 {
                        chunk[..2 * length as usize].fill(0);
                    }
                } else {
                    resample(&mut chunk, length, &from, take);
                    declick_chunk(
                        &mut chunk,
                        length,
                        take,
                        take > 0 && take < CHUNK,
                        &mut last_sample,
                        &mut need_fade_in,
                        discontinuity,
                    );
                }
                // Three failed native MMAP writes fit in the 300 ms stall budget.
                let timeout_ms = if native_mmap { 100 } else { 200 };
                let mut done = 0u32;
                while done < length && d.run.load(Ordering::Acquire) {
                    let n = d.stream.write(&chunk[2 * done as usize..], (length - done) as i32, timeout_ms * 1_000_000);
                    if n < 0 {
                        write_errors += 1;
                        eprintln!("oneios-audio: speaker write: {}", self.aaudio.result_text(n));
                        self.report(true, libc::EIO);
                        if n == AAUDIO_ERROR_DISCONNECTED || write_errors >= 3 {
                            let mut r = self.ring();
                            let kind = if r.out_path != OutPath::Legacy && read_seen == 0 {
                                Reopen::FallbackLegacy
                            } else {
                                Reopen::Reconnect
                            };
                            r.reopen = kind;
                            drop(r);
                            eprintln!(
                                "oneios-audio: speaker: write error ({}): reopening the speaker stream{}",
                                self.aaudio.result_text(n),
                                if kind == Reopen::FallbackLegacy { " as a mixer track" } else { "" }
                            );
                            break;
                        }
                        std::thread::sleep(Duration::from_millis(50));
                        if !passthrough {
                            break;
                        }
                        continue;
                    }
                    if n == 0 {
                        // Three consecutive timeouts (300 ms native, 600 ms hosted) on a stream that is not the mixer
                        // track: its DSP never started (no timestamp; this phone's HAL does it on some MMAP exclusive
                        // opens) and no write will go in; AAudio holds nothing, so the read alone cannot tell. The
                        // receive loop reopens the speaker on the legacy path, once.
                        idle += 1;
                        if idle >= 3 || (native_mmap && time::monotonic_s() - read_moved >= stall_s) {
                            let mut r = self.ring();
                            if r.out_path != OutPath::Legacy {
                                r.reopen = Reopen::FallbackLegacy;
                                drop(r);
                                eprintln!(
                                    "oneios-audio: speaker: the server took nothing in {} ms: the speaker is reopened \
                                     as a mixer track",
                                    idle as i64 * timeout_ms
                                );
                                break;
                            }
                            if resume_read.is_some() && time::monotonic_s() - read_moved >= 1.0 {
                                r.reopen = Reopen::Reconnect;
                                eprintln!("oneios-audio: speaker: no mixer write after resume, reconnecting");
                                break;
                            }
                        }
                        continue;
                    }
                    idle = 0;
                    write_errors = 0;
                    done += n as u32;
                    d.frames.fetch_add(n as u64, Ordering::Relaxed);
                }
                if passthrough {
                    pending.finish_write(written, take, done);
                }
            }
            if time::monotonic_s() - reported >= 10.0 {
                reported = time::monotonic_s();
                self.out_report("running");
                demote_realtime();
            }
            if self.ring().reopen != Reopen::None {
                break; // the receive loop reopens the speaker (restart_speaker)
            }
        }
        if !pending.is_empty() && self.ring().reopen != Reopen::None {
            let written = d.stream.frames_written();
            let read = d.stream.frames_read().max(read_seen);
            self.ring().rewind_native(&pending, read, written, mmap_capacity);
        }
    }

    fn reader(self: Arc<Helper>, d: Arc<Dir>) {
        let channels = d.channels.clamp(1, 8) as usize;
        let mut raw = [0i16; IN_PERIOD * 8];
        let mut mono = [0i16; IN_PERIOD];
        let mut pkt = [0u8; AU_HEADER + IN_PERIOD * 2];
        let mut have = 0usize;
        let mut read_errors = 0u32;
        let mut reported = d.started();
        while d.run.load(Ordering::Acquire) {
            let want = (IN_PERIOD - have) as i32;
            let n = d.stream.read(&mut raw[..want as usize * channels], want, 200_000_000);
            if !d.run.load(Ordering::Acquire) {
                break;
            }
            if n <= 0 {
                if n < 0 {
                    eprintln!("oneios-audio: microphone read: {}", self.aaudio.result_text(n));
                }
                read_errors += 1;
                // Three empty blocking reads (up to 600 ms) also catch an MMAP route that never starts delivering.
                if n == AAUDIO_ERROR_DISCONNECTED || read_errors >= 3 {
                    if self.in_reconnects_since_read.load(Ordering::Relaxed) < 3 {
                        eprintln!(
                            "oneios-audio: microphone disconnected or stalled ({n}): reopening the microphone stream"
                        );
                        self.in_reopen.store(true, Ordering::Release);
                    } else {
                        self.report(false, libc::EIO);
                    }
                    break;
                }
                // An error report ends capture in xnuhost. Only send it once the reconnect budget is exhausted.
                if n < 0 {
                    std::thread::sleep(Duration::from_millis(20));
                }
                continue;
            }
            read_errors = 0;
            self.in_reconnects_since_read.store(0, Ordering::Relaxed);
            let got = (n as usize).min(IN_PERIOD - have);
            if got < want as usize {
                self.in_short.fetch_add(1, Ordering::Relaxed);
            }
            // Downmix to mono: direct copy for 1 ch, L+R average for stereo (exact when both channels match and
            // preserves live audio even if one stereo mic channel is muted on hardware), ch0 for >2 ch.
            if channels == 1 {
                mono[have..have + got].copy_from_slice(&raw[..got]);
            } else if channels == 2 {
                for i in 0..got {
                    mono[have + i] = ((i32::from(raw[2 * i]) + i32::from(raw[2 * i + 1])) >> 1) as i16;
                }
            } else {
                for i in 0..got {
                    mono[have + i] = raw[i * channels];
                }
            }
            have += got;
            d.frames.fetch_add(got as u64, Ordering::Relaxed);
            if have < IN_PERIOD {
                continue; // accumulate a complete 240-frame period so virtio-snd never zero-pads gaps
            }
            if self.in_linger.load(Ordering::Acquire) {
                // Kept running after the guest's STOP (mic_linger_s): read at the hardware's pace and dropped, so the
                // AudioRecord stays started and holds no old input for the next recording.
                have = 0;
                continue;
            }
            // Each START numbers its recording; a stream kept running across recordings sends the current one.
            let recording = self.in_recording.load(Ordering::Acquire);
            let peak = pcm_peak(&mono, self.in_peak.load(Ordering::Relaxed));
            self.in_peak.store(peak, Ordering::Relaxed);
            self.in_peak_frames.fetch_add(IN_PERIOD as u64, Ordering::Relaxed);
            let header =
                AuHeader { kind: AU_PCM, output: 0, channels: 1, value: IN_PERIOD as u32, reserved: recording };
            pkt[..AU_HEADER].copy_from_slice(&header.to_bytes());
            for (dst, &s) in pkt[AU_HEADER..].as_chunks_mut::<2>().0.iter_mut().zip(&mono) {
                dst.copy_from_slice(&s.to_le_bytes());
            }
            have = 0;
            if self.send(&pkt) < 0 {
                self.in_lost.fetch_add(1, Ordering::Relaxed);
            } else {
                self.in_sent.fetch_add(1, Ordering::Relaxed);
            }
            if time::monotonic_s() - reported >= 10.0 {
                reported = time::monotonic_s();
                let pk = self.in_peak.swap(0, Ordering::Relaxed);
                let pf = self.in_peak_frames.swap(0, Ordering::Relaxed);
                eprintln!(
                    "oneios-audio: microphone running: {:.1} s, {} frames, {} periods sent, {} lost (xnuhost behind), {} \
                     short, {} xruns; mic PCM peak {pk}/32768 in {pf} frames",
                    time::monotonic_s() - d.started(),
                    d.frames.load(Ordering::Relaxed),
                    self.in_sent.load(Ordering::Relaxed),
                    self.in_lost.load(Ordering::Relaxed),
                    self.in_short.load(Ordering::Relaxed),
                    d.stream.xrun_count()
                );
                demote_realtime();
            }
        }
    }

    fn stop_dir(&self, output: bool) {
        self.end_dir(output, false);
    }

    fn end_dir(&self, output: bool, keep_input: bool) {
        if output {
            // #551: a speaker open still inside AAudio is closed when it returns; no retry is left waiting.
            let mut o = locked(&self.out_open);
            o.gen += 1;
            o.want = None;
            o.retry = None;
            o.waiting_services = false;
        }
        // Some(s): the input ran s seconds after the guest's STOP (its "stopped" line was said at that STOP).
        let mut lingered: Option<f64> = None;
        let d = if output {
            self.dir(true)
        } else {
            // The microphone's open runs on its own thread (start_mic): a new number under the lock that thread takes
            // to put its stream in place, so an open still inside AAudio closes its stream when it returns. That
            // thread is not joined while it opens: an open took 5 s on the phone (Boot 15b), and the main loop must
            // go on reading xnuhost's speaker periods and its next START/STOP.
            let mut inp = locked(&self.inp);
            self.in_gen.fetch_add(1, Ordering::AcqRel);
            self.in_wanted.store(false, Ordering::Release);
            lingered = self.in_linger.swap(false, Ordering::AcqRel).then(|| time::monotonic_s() - self.linger_since());
            let d = inp.take();
            drop(inp);
            if d.is_none() {
                let mut slot = locked(&self.in_thread);
                if slot.as_ref().is_some_and(|t| !t.is_finished()) {
                    let linger = keep_input && self.mic_linger_on();
                    eprintln!(
                        "oneios-audio: microphone stopped while it opened: {}",
                        if linger {
                            "kept running for the next START once AAudio's start returns"
                        } else if keep_input {
                            "parked for reuse when AAudio's open returns"
                        } else {
                            "closed when AAudio's open returns"
                        }
                    );
                    // That thread may keep its started stream as the lingering input (mic_thread): its handle stays
                    // here so the input's end joins its reader before closing the stream. Never joined while it
                    // opens: only an input with a Dir in place is joined, and that thread puts the Dir in place.
                    if !linger {
                        slot.take();
                    }
                } else {
                    slot.take();
                }
            }
            d
        };
        let Some(d) = d else { return };
        d.run.store(false, Ordering::Release);
        let mut reusable = false;
        if output {
            self.ring().guest_on = false;
        } else {
            let broken = self.in_reopen.swap(false, Ordering::AcqRel);
            // Stop the AAudio input stream before joining reader() so a blocking AAudioStream_read wakes immediately
            // instead of stalling the helper's main loop (and Speaker PCM) for up to 200 ms.
            reusable = d.stream.request_stop() == AAUDIO_OK
                && keep_input
                && !broken
                && self.in_reconnects_since_read.load(Ordering::Relaxed) == 0;
        }
        self.ring_more.notify_all();
        if let Some(t) = locked(if output { &self.out_thread } else { &self.in_thread }).take() {
            let _ = t.join();
        }
        if output {
            self.ring().reopen = Reopen::None;
            self.out_report("stopped");
            d.stream.request_stop();
        } else if lingered.is_none() {
            self.in_report("stopped", &d);
        }
        let parked = reusable && d.stream.input_stopped();
        if parked {
            *locked(&self.in_ready) = Some(d.stream.clone());
        } else {
            d.stream.close();
        }
        if let Some(s) = lingered {
            eprintln!(
                "oneios-audio: microphone: kept running {s:.1} s after the guest's STOP with no START: {}",
                if parked { "stopped and parked for reuse" } else { "closed" }
            );
        }
        *locked(if output { &self.out } else { &self.inp }) = None;
    }

    /// The microphone's report line ("stopped", "stopped by the guest") since its START.
    fn in_report(&self, when: &str, d: &Dir) {
        let pk = self.in_peak.swap(0, Ordering::Relaxed);
        let pf = self.in_peak_frames.swap(0, Ordering::Relaxed);
        eprintln!(
            "oneios-audio: microphone {when}: {:.1} s, {} frames, {} periods sent, {} lost, {} short; mic PCM peak {pk}/32768 in {pf} frames",
            time::monotonic_s() - d.started(),
            d.frames.load(Ordering::Relaxed),
            self.in_sent.load(Ordering::Relaxed),
            self.in_lost.load(Ordering::Relaxed),
            self.in_short.load(Ordering::Relaxed)
        );
    }

    fn linger_since(&self) -> f64 {
        *locked(&self.in_linger_since)
    }

    /// Whether the native microphone's stream is kept running after a STOP (tests read it).
    pub fn mic_lingering(&self) -> bool {
        self.in_linger.load(Ordering::Acquire)
    }

    fn mic_linger_on(&self) -> bool {
        self.settings.mic_linger_s != 0 && self.native_input()
    }

    /// The guest's STOP of the native microphone with mic_linger_s set (#483, #484): the started stream keeps running
    /// and the reader drops its periods, so the next START needs neither an open nor a `requestStart` (5 s each on the
    /// Fold5 and the S26 Ultra with system_server stopped). False when there is no healthy running stream (an open or
    /// start still in flight: `mic_thread` keeps that stream running when it returns).
    fn linger_input(&self) -> bool {
        let inp = locked(&self.inp);
        self.in_wanted.store(false, Ordering::Release);
        let Some(d) = inp.as_ref().filter(|d| d.run.load(Ordering::Acquire)).cloned() else {
            return false;
        };
        if self.in_reopen.load(Ordering::Acquire) || self.in_linger.load(Ordering::Acquire) {
            return false;
        }
        *locked(&self.in_linger_since) = time::monotonic_s();
        self.in_linger.store(true, Ordering::Release);
        drop(inp);
        self.in_report("stopped by the guest", &d);
        eprintln!(
            "oneios-audio: microphone: kept running for up to {} s for the next START (periods dropped meanwhile)",
            self.settings.mic_linger_s
        );
        true
    }

    /// The guest's START while the native microphone lingers: sending resumes on the running stream at once.
    fn resume_lingering_input(&self) -> bool {
        let inp = locked(&self.inp);
        let Some(d) = inp.as_ref().filter(|d| d.run.load(Ordering::Acquire)).cloned() else {
            return false;
        };
        if !self.in_linger.load(Ordering::Acquire) || self.in_reopen.load(Ordering::Acquire) {
            return false;
        }
        let idle = time::monotonic_s() - self.linger_since();
        self.in_sent.store(0, Ordering::Relaxed);
        self.in_lost.store(0, Ordering::Relaxed);
        self.in_short.store(0, Ordering::Relaxed);
        self.in_peak.store(0, Ordering::Relaxed);
        self.in_peak_frames.store(0, Ordering::Relaxed);
        d.frames.store(0, Ordering::Relaxed);
        *locked(&d.started) = time::monotonic_s();
        self.in_wanted.store(true, Ordering::Release);
        self.in_linger.store(false, Ordering::Release);
        drop(inp);
        eprintln!(
            "oneios-audio: microphone: started on the running stream in 0 ms (it ran {idle:.1} s since the last STOP: \
             no open, no requestStart)"
        );
        true
    }

    /// The receive loop's check: a lingering microphone past mic_linger_s is stopped and parked as a plain STOP does.
    fn expire_input_linger(&self) {
        if !self.in_linger.load(Ordering::Acquire) {
            return;
        }
        if time::monotonic_s() - self.linger_since() >= f64::from(self.settings.mic_linger_s) {
            self.end_dir(false, true);
        }
    }

    /// The guest's STOP keeps the speaker open for linger_s. Native playback can pause in place.
    fn pause_output(&self) {
        if self.dir(true).is_none() {
            // #551: no stream yet. An open in flight is kept (its stream lingers as after this STOP); a retry that
            // waits is dropped: nobody plays until the next START.
            let mut o = locked(&self.out_open);
            if o.want.is_some() {
                if o.rx.is_none() {
                    o.want = None;
                    o.retry = None;
                    o.waiting_services = false;
                }
                drop(o);
                self.ring().guest_on = false;
                *locked(&self.idle_since) = time::monotonic_s();
            }
            return;
        }
        if !self.ring().guest_on {
            return;
        }
        self.out_report("stopped by the guest");
        self.ring().guest_on = false; // the writer plays what the ring holds, then silence
        *locked(&self.idle_since) = time::monotonic_s();
    }

    /// A stream on (the guest's START); 0 or an errno.
    fn start_dir(self: &Arc<Helper>, output: bool, rate: u32, channels: u32, start: Start) -> i32 {
        let passthrough = matches!(start, Start::Passthrough | Start::ResumePassthrough);
        if output {
            if let Some(d) = self.dir(true) {
                if rate == d.stream.sample_rate() as u32
                    && channels == d.channels
                    && self.ring().passthrough == passthrough
                {
                    // the lingering stream: on at once (a tail still in the ring plays first)
                    self.host_volume_full();
                    self.ring().restart();
                    *locked(&d.started) = time::monotonic_s();
                    return 0;
                }
            }
        } else {
            if let Start::Capture(recording) = start {
                self.in_recording.store(recording, Ordering::Release);
            }
            if self.mic_linger_on() && rate == RATE && channels == 1 && self.resume_lingering_input() {
                return 0;
            }
        }
        self.stop_dir(output);
        if output {
            let mut r = self.ring();
            r.consuming = false;
            r.allowance = RING_FRAMES;
            r.passthrough = passthrough;
            r.priming = true;
            if start == Start::ResumePassthrough {
                r.reserve_native_carry();
            } else {
                let capacity = if passthrough { NATIVE_RING_FRAMES } else { RING_FRAMES };
                r.ring.resize(capacity as usize * 2, 0);
                r.head = 0;
                r.count = 0;
                r.restart();
            }
        } else {
            if self.native_input() && (rate != RATE || channels != 1) {
                return libc::EINVAL;
            }
            self.in_sent.store(0, Ordering::Relaxed);
            self.in_lost.store(0, Ordering::Relaxed);
            self.in_short.store(0, Ordering::Relaxed);
            self.in_peak.store(0, Ordering::Relaxed);
            self.in_peak_frames.store(0, Ordering::Relaxed);
            self.in_reopen.store(false, Ordering::Release);
            self.in_want_rate.store(rate, Ordering::Relaxed);
            self.in_want_channels.store(channels, Ordering::Relaxed);
            return self.start_mic(rate, channels);
        }
        let prefill = start == Start::PrefillProbe;
        match self.open_output(rate, channels, prefill, passthrough) {
            OutOpened::Ready(stream) => self.install_output(stream, passthrough),
            OutOpened::Pending => 0,
            OutOpened::Failed => libc::EIO,
        }
    }

    /// A speaker stream that opened: its writer on. 0 or an errno.
    fn install_output(self: &Arc<Self>, stream: Arc<dyn AStream>, passthrough: bool) -> i32 {
        self.host_volume_full();
        {
            // On hosted MMAP a new stream starts 5 ms above its floor until the writer sees on-time periods.
            let mut r = self.ring();
            let up = if r.continuous && !passthrough && self.settings.target_env_ms == 0 { 5 } else { 0 };
            r.target = ms_frames(r.target_ms + up);
            r.window_late_max = 0.0;
            r.window_periods = 0;
        }
        // what AAudio already holds (0 but for a prefilled stream, whose silence its timestamps count: without it
        // pipeline_frames would come out short by the buffer)
        let written = stream.frames_written().max(0) as u64;
        let d = Arc::new(Dir {
            burst: usable_burst(stream.frames_per_burst()),
            channels: stream.channel_count() as u32,
            stream,
            run: AtomicBool::new(true),
            frames: AtomicU64::new(written),
            started: Mutex::new(time::monotonic_s()),
        });
        *locked(&self.out) = Some(Arc::clone(&d));
        let (me, dir) = (Arc::clone(self), Arc::clone(&d));
        match xh_core::thread::spawn("audio-writer", move || me.writer(dir)) {
            Ok(t) => *locked(&self.out_thread) = Some(t),
            Err(_) => {
                self.stop_dir(true);
                return libc::EAGAIN;
            }
        }
        demote_realtime();
        0
    }

    // ---- the speaker's open off the receive loop (#551) ------------------------------------------------------------
    // Takeover on phones whose audioserver had not registered media.audio_policy / media.aaudio yet (Nubia, POCO F7,
    // RMX5070; Android 13-17): AAudio's open sat 30 s to minutes in libaudioclient's service lookups, then failed with
    // AAUDIO_ERROR_NO_SERVICE. It ran on this receive loop, so nothing read xnuhost's periods: its socket filled and
    // xnuhost rejected every period (1,258,816 frames on the Nubia), and after the failure nothing opened the speaker
    // again for the session. Now the open runs on its own thread; the loop waits for it up to open_wait_ms (a normal
    // open returns well within it, and the stream is in place before the next packet, as before), then goes on and
    // takes the stream when the open returns. A retryable failure (NO_SERVICE, DISCONNECTED, TIMEOUT) is tried again
    // with a backoff (OpenRetry), and only once servicemanager has the services the open needs.

    /// The speaker's open: on its own thread, waited for up to `open_wait_ms`.
    fn open_output(self: &Arc<Self>, rate: u32, channels: u32, prefill: bool, passthrough: bool) -> OutOpened {
        let rx = {
            let mut o = locked(&self.out_open);
            o.gen += 1;
            o.want = Some((rate, channels, prefill, passthrough));
            o.retry = None;
            if o.rx.is_some() {
                // An earlier open is still inside AAudio. The same stream wanted again: it is this START's when it
                // returns; another one is opened then (out_landed). A second open beside it would only wait as well.
                if (o.flight.1, o.flight.2, o.flight.3) == (rate, channels, prefill) {
                    o.flight.0 = o.gen;
                }
                return OutOpened::Pending;
            }
            if !self.spawn_out_open(&mut o) {
                // No thread: the open on this loop, as before #551.
                drop(o);
                return match self.open_stream(rate, channels, prefill, None) {
                    Some(s) => {
                        locked(&self.out_open).want = None;
                        OutOpened::Ready(s)
                    }
                    None => self.out_failed(self.out_open_rc.load(Ordering::Relaxed)),
                };
            }
            o.rx.take()
        };
        let Some(rx) = rx else { return OutOpened::Pending };
        let wait = Duration::from_millis(u64::from(self.settings.open_wait_ms));
        match rx.recv_timeout(wait) {
            Ok(done) => match done.stream {
                Some(s) => {
                    locked(&self.out_open).want = None;
                    OutOpened::Ready(s)
                }
                // A fast failure still needs the requested format for the retry. Returning
                // Pending also lets restart_speaker restore guest_on for the next packet.
                None => self.out_failed(done.rc),
            },
            Err(mpsc::RecvTimeoutError::Timeout) => {
                eprintln!(
                    "oneios-audio: speaker: AAudio's open has not returned in {} ms: the receive loop goes on reading \
                     xnuhost's periods (the newest {PENDING_HOLD_MS} ms kept) and takes the stream when it returns \
                     (audio services: {})",
                    self.settings.open_wait_ms,
                    self.services_text()
                );
                locked(&self.out_open).rx = Some(rx);
                OutOpened::Pending
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                locked(&self.out_open).want = None;
                OutOpened::Failed
            }
        }
    }

    /// Starts `o.want`'s open on its own thread (its receiver in `o.rx`). False: no thread.
    fn spawn_out_open(self: &Arc<Self>, o: &mut OutOpen) -> bool {
        let Some((rate, channels, prefill, _)) = o.want else { return false };
        let (tx, rx) = mpsc::channel();
        let me = Arc::clone(self);
        let spawned = xh_core::thread::spawn("audio-open", move || {
            let t0 = time::monotonic_s();
            me.out_open_rc.store(0, Ordering::Relaxed);
            let stream = me.open_stream(rate, channels, prefill, None);
            let rc = if stream.is_some() { 0 } else { me.out_open_rc.load(Ordering::Relaxed) };
            let ms = ((time::monotonic_s() - t0) * 1000.0) as u64;
            if let Err(mpsc::SendError(done)) = tx.send(OpenDone { stream, rc, ms }) {
                // The helper is leaving: nobody takes it.
                if let Some(s) = done.stream {
                    s.close();
                }
            }
        });
        if spawned.is_err() {
            return false;
        }
        o.rx = Some(rx);
        o.flight = (o.gen, rate, channels, prefill);
        o.since = time::monotonic_s();
        true
    }

    /// A failed speaker open (`rc`: AAudio's result): tried again later when it can recover, else given up.
    fn out_failed(&self, rc: i32) -> OutOpened {
        let mut o = locked(&self.out_open);
        if !open_error_retryable(rc) || o.want.is_none() {
            o.want = None;
            o.retry = None;
            return OutOpened::Failed;
        }
        let now = time::monotonic_s();
        let retry = o.retry.get_or_insert_with(OpenRetry::default);
        let delay = retry.failed(now);
        let failures = retry.failures;
        drop(o);
        eprintln!(
            "oneios-audio: speaker: open failed ({}): tried again in {delay:.1} s once the audio services are \
             registered (failure {failures}; audio services: {})",
            self.aaudio.result_text(rc),
            self.services_text()
        );
        OutOpened::Pending
    }

    /// The receive loop's look at the speaker's open (each pass; a lock and a try_recv when nothing is pending): an open
    /// that returned is taken (or closed, when it is no longer wanted), a retry that is due is started.
    fn poll_out_open(self: &Arc<Self>) {
        let mut o = locked(&self.out_open);
        if let Some(rx) = &o.rx {
            let done = match rx.try_recv() {
                Ok(done) => done,
                Err(mpsc::TryRecvError::Empty) => return,
                Err(mpsc::TryRecvError::Disconnected) => OpenDone { stream: None, rc: 0, ms: 0 },
            };
            o.rx = None;
            let current = o.flight.0 == o.gen && o.want.is_some();
            let passthrough = o.want.is_some_and(|w| w.3);
            drop(o);
            self.out_landed(done, current, passthrough);
            return;
        }
        let Some(mut retry) = o.retry else { return };
        if o.want.is_none() {
            o.retry = None;
            return;
        }
        let now = time::monotonic_s();
        if now < retry.next_at {
            return;
        }
        let services = self.aaudio.audio_services();
        let due = retry.due(now, services);
        o.retry = Some(retry);
        let text = || services.map_or_else(|| "not known".to_owned(), |s| s.line());
        if !due {
            if !o.waiting_services {
                o.waiting_services = true;
                drop(o);
                eprintln!("oneios-audio: speaker: waiting for the audio services before the next open ({})", text());
            }
            return;
        }
        o.waiting_services = false;
        if self.spawn_out_open(&mut o) {
            drop(o);
            eprintln!(
                "oneios-audio: speaker: opening again after {} failed open(s) (audio services: {})",
                retry.failures,
                text()
            );
        } else {
            retry.failed(now);
            o.retry = Some(retry);
        }
    }

    /// An open that returned off the receive loop. `current`: still the one wanted.
    fn out_landed(self: &Arc<Self>, done: OpenDone, current: bool, passthrough: bool) {
        if !current {
            if let Some(s) = done.stream {
                s.close();
            }
            // A START for another stream came while it opened: that one now.
            let mut o = locked(&self.out_open);
            if o.want.is_some() && o.rx.is_none() {
                self.spawn_out_open(&mut o);
            }
            return;
        }
        let Some(stream) = done.stream else {
            eprintln!("oneios-audio: speaker: the open off the receive loop failed after {} ms", done.ms);
            if matches!(self.out_failed(done.rc), OutOpened::Failed) {
                self.report(true, libc::EIO);
            }
            return;
        };
        {
            let mut o = locked(&self.out_open);
            o.want = None;
            o.retry = None;
            o.waiting_services = false;
        }
        let held = self.ring().count;
        eprintln!(
            "oneios-audio: speaker: opened off the receive loop in {} ms; {} ms of guest periods kept for it",
            done.ms,
            frames_ms(held)
        );
        if let Some(s) = locked(&self.out_dropped).flush(time::monotonic_s()) {
            Self::dropped_line(&s, " (a stream again)");
        }
        let guest_on = self.ring().guest_on;
        let rc = self.install_output(stream, passthrough);
        if rc != 0 {
            self.report(true, rc);
        } else if !guest_on {
            // The guest stopped while it opened: it lingers as after a STOP.
            *locked(&self.idle_since) = time::monotonic_s();
        }
    }

    /// Whether a speaker open is pending or waits for its retry.
    fn out_pending(&self) -> bool {
        let o = locked(&self.out_open);
        o.rx.is_some() || o.want.is_some()
    }

    /// The services, for a log line.
    fn services_text(&self) -> String {
        self.aaudio.audio_services().map_or_else(|| "not known".to_owned(), |s| s.line())
    }

    /// A guest period while the speaker has no stream: kept in the ring (the newest PENDING_HOLD_MS) while its open is
    /// pending, else dropped; what is dropped is counted, one line per 10 s.
    fn out_without_stream(&self, pcm: &[i16], frames: u32) {
        let now = time::monotonic_s();
        let mut dropped = 0;
        if self.out_pending() {
            let mut r = self.ring();
            r.stats.r#in += u64::from(frames);
            if r.guest_on {
                let capacity = r.capacity_frames();
                let hold = ms_frames(PENDING_HOLD_MS).min(capacity);
                let take = frames.min(hold);
                // the oldest audio goes first
                if r.count + take > hold {
                    let drop_n = r.count + take - hold;
                    r.head = (r.head + drop_n) % capacity;
                    r.count -= drop_n;
                    r.discontinuity = true;
                    dropped += drop_n;
                }
                dropped += frames - take;
                let samples = &pcm[2 * (frames - take) as usize..2 * frames as usize];
                let at = 2 * ((r.head + r.count) % capacity) as usize;
                let first = samples.len().min(r.ring.len() - at);
                r.ring[at..at + first].copy_from_slice(&samples[..first]);
                r.ring[..samples.len() - first].copy_from_slice(&samples[first..]);
                r.count += take;
            } else {
                dropped = frames;
            }
        } else {
            dropped = frames;
        }
        if dropped == 0 {
            return;
        }
        let rc = self.out_open_rc.load(Ordering::Relaxed);
        if let Some(s) = locked(&self.out_dropped).add(u64::from(dropped), rc, now) {
            Self::dropped_line(&s, "");
        }
    }

    fn dropped_line(s: &RejectSummary, tail: &str) {
        if s.first {
            eprintln!(
                "oneios-audio: speaker: no stream (its open {}): guest periods dropped, counted (a line per 10 s)",
                if s.error != 0 { "failed" } else { "is pending" }
            );
        } else {
            eprintln!(
                "oneios-audio: speaker: no stream: {} frames dropped in {} ms ({} in all, last open result {}){tail}",
                s.frames, s.window_ms, s.total_frames, s.error
            );
        }
    }

    /// The guest's START of the microphone (fix-mic-open-thread, 2026-12-06): the stream is opened and started on the
    /// reader's own thread, never on the main loop. S24 Ultra Boot 15b: AAudio's input open took about 5 s in a session
    /// (`microphone open` 5 s after the START); the main loop read nothing from xnuhost meanwhile, so the speaker's
    /// socket filled (31680 frames dropped) and xnuhost's STOP of the microphone found it full and was lost: the
    /// microphone then ran for 4500 s, its periods filling a socket nobody read, and Voice Memos got only silence.
    fn start_mic(self: &Arc<Helper>, rate: u32, channels: u32) -> i32 {
        let mine = {
            let _inp = locked(&self.inp);
            self.in_wanted.store(true, Ordering::Release);
            self.in_gen.fetch_add(1, Ordering::AcqRel) + 1
        };
        let me = Arc::clone(self);
        match xh_core::thread::spawn("audio-reader", move || me.mic_thread(mine, rate, channels)) {
            Ok(t) => {
                *locked(&self.in_thread) = Some(t);
                demote_realtime();
                0
            }
            Err(_) => libc::EAGAIN,
        }
    }

    /// The microphone's thread: open and start the stream, keep it only if no STOP came meanwhile (`in_gen`), then
    /// read it (reader). Always says how long the open and start took.
    fn mic_thread(self: Arc<Helper>, mine: u64, rate: u32, channels: u32) {
        let t0 = time::monotonic_s();
        // Serialize preparation and any pending starts on the reader side. A
        // STOP is accepted on the control thread without waiting for this lock.
        let keep_on_cancel = self.in_native.load(Ordering::Acquire);
        let mut slot = keep_on_cancel.then(|| locked(&self.in_ready));
        if self.in_gen.load(Ordering::Acquire) != mine {
            return;
        }
        let mut mic = MicOpen {
            generation: mine,
            prepared: slot.as_mut().and_then(|s| s.take()),
            keep_on_cancel,
            parked: None,
            open_ms: 0,
            start_ms: 0,
        };
        let stream = self.open_stream(rate, channels, false, Some(&mut mic));
        let took_ms = ((time::monotonic_s() - t0) * 1000.0) as u64;
        let (open_ms, start_ms) = (mic.open_ms, mic.start_ms);
        let Some(stream) = stream else {
            if let Some(parked) = mic.parked {
                if let Some(ready) = slot.as_mut() {
                    **ready = Some(parked);
                } else {
                    parked.close();
                }
                return;
            }
            eprintln!("oneios-audio: microphone: no stream after {took_ms} ms");
            if self.in_gen.load(Ordering::Acquire) == mine {
                self.report(false, libc::EIO);
            }
            return;
        };
        let d = Arc::new(Dir {
            burst: usable_burst(stream.frames_per_burst()),
            channels: stream.channel_count() as u32,
            stream,
            run: AtomicBool::new(true),
            frames: AtomicU64::new(0),
            started: Mutex::new(time::monotonic_s()),
        });
        {
            let mut inp = locked(&self.inp);
            // Exactly one STOP since this thread's START (a later START or STOP moves the number again, and its
            // thread handle replaces this one's).
            if self.in_gen.load(Ordering::Acquire) == mine + 1
                && self.mic_linger_on()
                && inp.is_none()
                && !self.in_wanted.load(Ordering::Acquire)
                && !self.in_reopen.load(Ordering::Acquire)
            {
                // The guest stopped while AAudio was still starting this stream (Fold5 #484: a 3.9 s clip, a 5 s
                // requestStart), and no new START waits. The start is paid: keep it running for the next one.
                *locked(&self.in_linger_since) = time::monotonic_s();
                self.in_linger.store(true, Ordering::Release);
                *inp = Some(Arc::clone(&d));
                drop(inp);
                drop(slot);
                eprintln!(
                    "oneios-audio: microphone: opened and started in {took_ms} ms (open {open_ms} ms, start \
                     {start_ms} ms), after the guest's STOP: kept running for up to {} s for the next START",
                    self.settings.mic_linger_s
                );
                self.reader(d);
                return;
            }
            if self.in_gen.load(Ordering::Acquire) != mine {
                drop(inp);
                if let Some(ready) = slot.as_mut() {
                    if d.stream.request_stop() == AAUDIO_OK && d.stream.input_stopped() {
                        **ready = Some(d.stream.clone());
                        eprintln!(
                            "oneios-audio: microphone: opened and started in {took_ms} ms (open {open_ms} ms, start \
                             {start_ms} ms), after the guest's STOP: stopped and parked for reuse"
                        );
                        return;
                    }
                } else {
                    d.stream.request_stop();
                }
                d.stream.close();
                eprintln!(
                    "oneios-audio: microphone: opened and started in {took_ms} ms (open {open_ms} ms, start \
                     {start_ms} ms), after the guest's STOP: closed"
                );
                return;
            }
            *inp = Some(Arc::clone(&d));
        }
        drop(slot);
        eprintln!(
            "oneios-audio: microphone: opened and started in {took_ms} ms (open {open_ms} ms, start {start_ms} ms){}",
            if took_ms >= 1000 { " (on its own thread: the speaker and xnuhost's messages went on)" } else { "" }
        );
        self.reader(d);
    }

    fn put_pcm(&self, dir: &Dir, pcm: &[i16], frames: u32) {
        // what AAudio holds that is not yet presented (None: no timestamp)
        let pipeline = dir.pipeline_frames();
        let queued = (dir.stream.frames_written() - dir.stream.frames_read()).max(0);
        let mut r = self.ring();
        r.stats.r#in += u64::from(frames);
        if !r.guest_on {
            return;
        }
        let ahead = pipeline.map(|p| p + i64::from(r.count));
        let now = time::monotonic_s();
        let low = if r.out_path == OutPath::MmapShared {
            i64::from(dir.burst)
        } else if r.continuous {
            i64::from(ms_frames(2))
        } else {
            r.pulls.ahead(now).unwrap_or(i64::from(dir.burst / 2))
        };
        let remaining = i64::from(r.count) + queued;
        r.guest_period(frames, ahead, remaining, low);
        // Before the server takes its first frames (a new track's stall, about 200 ms) the whole ring holds: the start
        // of a short sound is all there is of it.
        // Native bursts may be larger than the hosted clock controller's backlog limit. Preserve them
        // up to the physical ring boundary, then displace only what the new packet needs.
        let capacity = r.capacity_frames();
        let limit = if r.passthrough || !r.consuming {
            capacity
        } else {
            (r.allowance + ms_frames(40)).max(r.target + ms_frames(60)).min(capacity)
        };
        if r.count + frames > limit {
            // far ahead of the DAC: drop the oldest audio down to the target
            let mut keep = if r.passthrough { r.count } else { r.target.min(r.count) };
            if keep + frames > capacity {
                keep = capacity - frames;
            }
            r.head = (r.head + r.count - keep) % capacity;
            r.stats.overflows += 1;
            r.generation += 1; // the level after a stall is no reference for the drift
            r.discontinuity = true; // smooth across the skipped samples in the writer
            r.stats.dropped += u64::from(r.count - keep);
            r.count = keep;
        }
        let at = 2 * ((r.head + r.count) % capacity) as usize;
        let samples = &pcm[..2 * frames as usize];
        let first = samples.len().min(r.ring.len() - at);
        r.ring[at..at + first].copy_from_slice(&samples[..first]);
        r.ring[..samples.len() - first].copy_from_slice(&samples[first..]);
        r.stats.signal.observe(samples);
        r.count += frames;
        if r.count > r.stats.fill_max {
            r.stats.fill_max = r.count;
        }
        drop(r);
        self.ring_more.notify_one();
    }

    /// Reopens the speaker stream when the writer asked (`FallbackLegacy`: DSP never started or stopped reading ->
    /// legacy mixer track for the rest of the run; `Reconnect`: `AAUDIO_ERROR_DISCONNECTED` / write errors -> reopen on
    /// the current path, escalating to legacy after 2 disconnects without a read). Keeps `guest_on` and the adapted
    /// target on `Reconnect`. 0 or `start_dir`'s errno.
    fn restart_speaker(self: &Arc<Helper>, kind: Reopen) -> i32 {
        let Some(d) = self.dir(true) else { return 0 };
        let (rate, channels) = (d.stream.sample_rate().max(0) as u32, d.channels);
        let (guest_on, prev_target, prev_path, passthrough) = {
            let r = self.ring();
            (r.guest_on, r.target, r.out_path, r.passthrough)
        };
        let fallback = match kind {
            Reopen::FallbackLegacy => true,
            Reopen::Reconnect => {
                let n = self.reconnects_since_read.fetch_add(1, Ordering::Relaxed) + 1;
                prev_path != OutPath::Legacy && n >= 2
            }
            Reopen::None => return 0,
        };
        if fallback {
            self.mmap_dead.store(true, Ordering::Relaxed);
        }
        self.stop_dir(true);
        let start = if passthrough { Start::ResumePassthrough } else { Start::Normal };
        let rc = self.start_dir(true, rate, channels, start);
        if rc != 0 {
            return rc;
        }
        let mut r = self.ring();
        if kind == Reopen::Reconnect && r.out_path == prev_path {
            let floor = ms_frames(r.target_ms);
            let ceil = ms_frames(r.target_max_ms);
            r.target = prev_target.clamp(floor, ceil);
        }
        r.guest_on = guest_on; // the guest's stream is up: its next period plays on the new track
        drop(r);
        if !guest_on {
            *locked(&self.idle_since) = time::monotonic_s();
        }
        0
    }

    /// Reopens the microphone stream after `AAUDIO_ERROR_DISCONNECTED` or consecutive read errors.
    fn restart_mic(self: &Arc<Helper>) -> i32 {
        self.in_reopen.store(false, Ordering::Release);
        if self.dir(false).is_none() {
            return 0;
        }
        if self.in_linger.load(Ordering::Acquire) {
            // Nobody records: no reopen for a stream kept running after STOP. The next START opens a fresh one.
            self.stop_dir(false);
            return 0;
        }
        self.in_reconnects_since_read.fetch_add(1, Ordering::Relaxed);
        let rate = self.in_want_rate.load(Ordering::Relaxed);
        let channels = self.in_want_channels.load(Ordering::Relaxed);
        self.stop_dir(false);
        self.start_dir(false, rate, channels, Start::Normal)
    }

    /// AU_PROBE (xnuhost, before the guest boots): the speaker's stream opened now and kept in silence (it lingers, so
    /// iOS's first sound finds it open), and its latency for a guest period: what AAudio holds below its read (the
    /// median of 10 looks once the server reads and gives a timestamp, up to 1.5 s for that: a mixer track's start
    /// stall is about 200 ms) plus the level the writer holds when a period comes in (the target; on a mixer also half
    /// a pull). Frames (0: not measured).
    fn probe(self: &Arc<Helper>) -> u32 {
        // Two tries: the stream on the configured path, then (when its server took no frame) one on the legacy path.
        // The answer must come well within xnuhost's 2 s (session/bridges.rs): a dead stream is given up as soon as
        // the writer says so (its 600 ms of timed-out writes or a second with AAudio's frames unread), and the legacy
        // path is not waited on at all (its silence never reaches AudioFlinger's start threshold without the guest).
        for attempt in 0..2 {
            if self.dir(true).is_none() {
                let start = if self.settings.probe_prefill { Start::PrefillProbe } else { Start::Normal };
                if self.start_dir(true, RATE, 2, start) != 0 {
                    eprintln!("oneios-audio: probe: the speaker did not open");
                    return 0;
                }
                self.ring().guest_on = false; // silence until the guest's START, then the linger
                *locked(&self.idle_since) = time::monotonic_s();
            }
            let Some(d) = self.dir(true) else { return 0 };
            if attempt != 0 {
                eprintln!(
                    "oneios-audio: probe: not measured on the mixer track (it starts on the guest's first period)"
                );
                return 0;
            }
            let mut samples = Vec::with_capacity(10);
            for _ in 0..150 {
                if samples.len() >= 10 || self.ring().reopen != Reopen::None {
                    break;
                }
                std::thread::sleep(Duration::from_millis(10));
                if d.stream.frames_read() > 0 {
                    if let Some(below) = d.below_read() {
                        samples.push(below);
                    }
                }
            }
            if samples.is_empty() || self.ring().reopen != Reopen::None {
                let path = self.ring().out_path;
                if path != OutPath::Legacy {
                    // The server never took a frame: the MMAP stream's DSP did not start (this phone's HAL does it
                    // now and then). The writer would then wait 200 ms per write forever and drop every guest period:
                    // the legacy mixer track instead.
                    self.mmap_dead.store(true, Ordering::Relaxed);
                    eprintln!(
                        "oneios-audio: probe: the server took no frames on {}: reopened as a mixer track",
                        path_name(path)
                    );
                    self.stop_dir(true);
                    continue;
                }
                eprintln!(
                    "oneios-audio: probe: no timestamp from the speaker's stream in 1.5 s: not measured (a mixer \
                     track starts on the guest's first period)"
                );
                return 0;
            }
            samples.sort_unstable();
            let median = samples[samples.len() / 2] as u32;
            let (level, path) = {
                let r = self.ring();
                let extra = match r.out_path {
                    OutPath::MmapShared => d.burst,
                    _ if r.continuous => 0,
                    _ => (if r.pulls.size != 0 { r.pulls.size } else { d.burst }) / 2,
                };
                (r.target + extra, r.out_path)
            };
            let frames = median + level;
            eprintln!(
                "oneios-audio: probe: speaker latency {frames} frames ({} ms) on {}: {} ms below AAudio's read + {} ms \
                 of level when a period comes in",
                frames_ms(frames),
                path_name(path),
                frames_ms(median),
                frames_ms(level)
            );
            return frames;
        }
        0
    }

    /// The receive loop until xnuhost closes its end: 0.
    pub fn run(self: &Arc<Helper>) -> i32 {
        let s = &self.settings;
        let buffer = if s.buffer_bursts != 0 {
            format!("{} bursts", s.buffer_bursts)
        } else {
            "a burst + the target + 5 ms".to_owned()
        };
        let target_text = if s.target_env_ms != 0 {
            format!("{} ms", s.target_env_ms)
        } else {
            "5 ms on MMAP (a new stream at 10), 20 ms on a mixer".to_owned()
        };
        let mmap = if s.perf_mode != PERF_LOW_LATENCY || s.mmap_want == MmapWant::Off {
            "off"
        } else if s.mmap_want == MmapWant::Exclusive {
            "exclusive first (shared only with system_server)"
        } else {
            "shared (only with system_server)"
        };
        eprintln!(
            "oneios-audio: ready: performance mode {}, MMAP {mmap} (a blocking writer at SCHED_OTHER, uclamp.min {}: no \
             data callback, no realtime thread), AAudio buffer {buffer}, ring {} ms, target {target_text} (at most 80, \
             down 5 ms per {} s without an underrun), linger {} s, native microphone kept running {} s after a STOP",
            perf_name(s.perf_mode),
            s.uclamp_min,
            frames_ms(RING_FRAMES),
            s.target_decay_s,
            s.linger_s,
            s.mic_linger_s
        );
        // #551: whether audioserver's services are there (a stream opened without them waits, then NO_SERVICE).
        eprintln!(
            "oneios-audio: audio services: {} (system_server {})",
            self.services_text(),
            if system_server_up() { "running" } else { "stopped" }
        );
        let mut packet = vec![0u8; AU_HEADER + AU_MAX_FRAMES as usize * 4];
        let mut pcm_buf = Vec::with_capacity(AU_MAX_FRAMES as usize * 2);
        loop {
            // fix-audio-volume-restore (2026-12-12): a SIGTERM leaves here, through the tail that puts One UI's media
            // index back (catch_termination). Read first, so a signal that arrived while the loop was busy is not lost.
            if terminated() {
                eprintln!("oneios-audio: termination requested: closing audio streams");
                break;
            }
            // #551: a speaker open that returned off this loop, or a retry that is due.
            self.poll_out_open();
            let reopen = self.ring().reopen;
            if reopen != Reopen::None {
                let rc = self.restart_speaker(reopen);
                if rc != 0 {
                    self.report(true, rc);
                    std::thread::sleep(Duration::from_millis(50));
                }
                continue;
            }
            // Checked on every pass, not only in a quiet second: the speaker's periods may never leave one.
            self.expire_input_linger();
            if self.in_reopen.load(Ordering::Acquire) {
                let rc = self.restart_mic();
                if rc != 0 {
                    self.report(false, rc);
                    std::thread::sleep(Duration::from_millis(50));
                }
                continue;
            }
            let watch_output = {
                let r = self.ring();
                // Watch for a failed restart while the first packet waits, even on a mixer.
                r.passthrough && (r.count != 0 || (r.continuous && (!r.consuming || !r.priming)))
            };
            let poll_ms = if watch_output || self.dir(false).is_some() || self.out_pending() { 100 } else { 1000 };
            let mut wait = libc::pollfd { fd: self.sock.as_raw_fd(), events: libc::POLLIN, revents: 0 };
            // SAFETY: one valid pollfd.
            let polled = unsafe { libc::poll(&mut wait, 1, poll_ms) };
            if polled < 0 && errno() == libc::EINTR {
                continue; // a signal: its flag is read at the loop's head (the handler is installed without SA_RESTART)
            }
            if polled == 0 {
                // a quiet second: close a stream that lingered long enough
                let lingered = time::monotonic_s() - *locked(&self.idle_since) >= f64::from(s.linger_s);
                if self.dir(true).is_some() && !self.ring().guest_on && lingered {
                    self.stop_dir(true);
                    eprintln!("oneios-audio: speaker closed after {} s of silence", s.linger_s);
                }
                continue;
            }
            // SAFETY: a valid buffer of its length.
            let got = unsafe {
                libc::recv(self.sock.as_raw_fd(), packet.as_mut_ptr().cast(), packet.len(), libc::MSG_DONTWAIT)
            };
            if got < 0 {
                match errno() {
                    libc::EAGAIN | libc::EINTR => continue,
                    _ => break,
                }
            }
            if got == 0 {
                break; // xnuhost closed its end (or exited)
            }
            let got = got as usize;
            if got < AU_HEADER {
                continue;
            }
            let h = AuHeader::read_from(&packet);
            let output = h.output != 0;
            match h.kind {
                AU_PREPARE_INPUT if !output && h.value == RATE && h.channels == 1 && got == AU_HEADER => {
                    self.prepare_input();
                }
                AU_START => {
                    if output {
                        self.reconnects_since_read.store(0, Ordering::Relaxed);
                    } else {
                        self.in_reconnects_since_read.store(0, Ordering::Relaxed);
                    }
                    let start = if !output {
                        Start::Capture(h.reserved)
                    } else if h.value == RATE && h.channels == 2 && h.reserved & AU_START_PASSTHROUGH != 0 {
                        Start::Passthrough
                    } else {
                        Start::Normal
                    };
                    let rc = self.start_dir(output, h.value, h.channels.into(), start);
                    if rc != 0 {
                        self.report(output, rc);
                    }
                }
                AU_STOP => {
                    if output && s.linger_s != 0 {
                        self.pause_output();
                    } else if !output && self.mic_linger_on() && self.linger_input() {
                        // the started microphone keeps running for mic_linger_s (expire_input_linger ends it)
                    } else {
                        self.end_dir(output, !output && self.in_native.load(Ordering::Acquire));
                    }
                }
                AU_PCM | AU_NATIVE_LEVEL_PCM => {
                    let available = ((got - AU_HEADER) / 4) as u32;
                    let native = h.kind == AU_NATIVE_LEVEL_PCM;
                    let frames = if native { available } else { available.min(h.value) };
                    if output && frames != 0 {
                        let dir = self.dir(true);
                        {
                            let gain = if native {
                                let level = f32::from_bits(h.value);
                                let active = {
                                    let r = self.ring();
                                    r.passthrough && r.guest_on
                                };
                                if !active
                                    || h.channels != 2
                                    || got != AU_HEADER + frames as usize * 4
                                    || !(0.0..=1.0).contains(&level)
                                {
                                    continue;
                                }
                                // Android's live speaker index is pinned to max by host_volume_full() during takeover
                                // (and restored on exit/signal), so apply iOS's IDVL gain once here with no double
                                // attenuation or per-step Binder conflicts on Android 16/17.
                                level
                            } else {
                                1.0
                            };
                            pcm_buf.clear();
                            let samples = super::proto::samples(&packet[AU_HEADER..AU_HEADER + frames as usize * 4]);
                            if gain == 1.0 {
                                pcm_buf.extend(samples);
                            } else {
                                pcm_buf.extend(samples.map(|v| (f32::from(v) * gain) as i16));
                            }
                            match &dir {
                                Some(dir) => self.put_pcm(dir, &pcm_buf, frames),
                                // #551: its open pending (kept) or failed (counted)
                                None => self.out_without_stream(&pcm_buf, frames),
                            }
                        }
                    }
                }
                AU_PROBE => {
                    let frames = self.probe();
                    let reply = AuHeader { kind: AU_LATENCY, output: 1, value: frames, ..Default::default() };
                    let _ = self.send(&reply.to_bytes());
                }
                AU_TOLD => {
                    self.told_frames.store(h.value, Ordering::Relaxed);
                    eprintln!(
                        "oneios-audio: iOS is told an output latency of {} frames ({} ms)",
                        h.value,
                        frames_ms(h.value)
                    );
                }
                _ => {}
            }
        }
        if let Some(s) = locked(&self.out_dropped).flush(time::monotonic_s()) {
            Self::dropped_line(&s, "");
        }
        self.stop_dir(true);
        self.stop_dir(false);
        self.host_volume_restore();
        eprintln!("oneios-audio: socket closed: exit");
        0
    }
}

/// The program: `oneios-audio SOCKET_FD` (started by xnuhost) on `aaudio`. Its exit code.
pub fn main_with(args: &[String], aaudio: Arc<dyn AAudio>) -> i32 {
    if args.len() != 2 {
        eprintln!("usage: oneios-audio SOCKET_FD (started by xnuhost)");
        return 2;
    }
    // fix-audio-volume-restore (2026-12-12): that SIGTERM, and any other request to leave, must not kill this process
    // with One UI's media index still at the maximum the pin set: the flag it sets is the receive loop's way out.
    if !catch_termination() {
        eprintln!(
            "oneios-audio: SIGTERM handler not installed: One UI's media volume could stay at the maximum if this \
             process is killed"
        );
    }
    // SAFETY: install the handler first, then request SIGTERM when xnuhost ends.
    unsafe { libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM) };
    let fd: i32 = xh_core::parse::leading_i64(&args[1], 10).map_or(0, |(v, _)| v as i32);
    // SAFETY: the descriptor xnuhost handed this process (its end of the pair), owned from here.
    let sock = unsafe { <OwnedFd as std::os::fd::FromRawFd>::from_raw_fd(fd) };
    Helper::new(sock, aaudio).run()
}

#[cfg(test)]
mod raise_tests {
    use super::*;

    /// A lingering writer can exit while the receiver is in poll() for the next START. The
    /// next turn of the receive loop must still service that writer's reopen request.
    #[test]
    fn guest_start_cannot_cancel_a_pending_speaker_reopen() {
        for reopen in [Reopen::None, Reopen::Reconnect, Reopen::FallbackLegacy] {
            let mut r = Ring::new();
            r.passthrough = true;
            r.count = 512;
            r.guest_on = false;
            r.reopen = reopen;
            r.restart();
            assert_eq!(r.reopen, reopen);
            assert!(r.guest_on);
            assert_eq!(r.count, 512);
        }
    }

    #[test]
    fn native_mmap_repeated_write_position_does_not_drop_a_ring_on_fallback() {
        let mut r = Ring::new();
        r.ring.resize(2 * NATIVE_RING_FRAMES as usize, 0);
        r.continuous = true;
        r.count = NATIVE_RING_FRAMES;
        r.stats.played = 124_944;
        let mut pending = NativePending::default();
        for _ in 0..300 {
            pending.finish_write(124_704, CHUNK, CHUNK);
        }
        assert_eq!(pending.guest.len(), 1);
        r.rewind_native(&pending, 124_704, 124_704, 3_072);
        assert_eq!(r.stats.dropped, 3_072);
        assert_eq!(r.stats.played, 124_944 - 3_072);
    }

    #[test]
    fn native_mmap_retrograde_writes_leave_room_for_helper_silence_and_unsent_pcm() {
        let mut r = Ring::new();
        r.continuous = true;
        r.stats.played = 480;
        let mut pending = NativePending::default();
        pending.finish_write(1_000, 240, 240);
        pending.finish_write(980, 0, 210);
        pending.finish_write(700, 240, 64);
        // Accepted positions are 1000..1240 (guest), 1240..1450 (silence),
        // 1450..1514 (guest). A 320-frame endpoint can still hold 46 + 64 guest
        // frames. The failed write also left 176 frames outside the endpoint.
        r.rewind_native(&pending, 700, 764, 320);
        assert_eq!(r.count, 46 + 64 + 176);
        assert_eq!((r.stats.played, r.stats.dropped), (194, 0));
    }

    #[test]
    fn native_mmap_partial_write_keeps_unsent_suffix_even_if_the_read_counter_jumps() {
        for accepted in [0, 112, CHUNK] {
            let mut r = Ring::new();
            r.continuous = true;
            r.stats.played = u64::from(CHUNK);
            let mut pending = NativePending::default();
            pending.finish_write(480, CHUNK, accepted);
            assert!(!pending.is_empty());
            r.rewind_native(&pending, 960, 960, 96);
            assert_eq!(r.count, CHUNK - accepted);
            assert_eq!((r.stats.played, r.stats.dropped), (u64::from(accepted), 0));
        }
    }

    #[test]
    fn native_recovery_keeps_only_unread_guest_frames_on_a_working_counter() {
        for continuous in [true, false] {
            let mut r = Ring::new();
            r.continuous = continuous;
            r.stats.played = 272;
            r.head = 272;
            r.count = 12;
            let mut pending = NativePending::default();
            pending.finish_write(96, 80, 80);
            pending.finish_write(176, 0, 96);
            pending.finish_write(272, 120, 120);
            pending.finish_write(392, 72, 40);
            // 50 guest frames played. The other 222 precede the 12 still in the ring.
            r.rewind_native(&pending, 146, 432, 512);
            assert_eq!((r.head, r.count), (50, 234));
            assert_eq!((r.stats.played, r.stats.dropped), (50, 0));
        }
    }

    #[test]
    fn native_mmap_stale_read_cannot_replay_a_full_ring_on_mixer_fallback() {
        let mut r = Ring::new();
        r.ring.resize(2 * NATIVE_RING_FRAMES as usize, 0);
        r.continuous = true;
        r.count = 6_144;
        r.stats.played = 425_984;
        // Report 143 had 75,776 frames outstanding at fallback with a 6,144-frame MMAP.
        // Model a stale read, a full endpoint and 128 frames still waiting to be written.
        let mut pending = NativePending::default();
        pending.finish_write(356_352, 69_392, 69_392);
        pending.finish_write(425_744, CHUNK, CHUNK - 128);
        r.rewind_native(&pending, 356_352, 425_856, 6_144);
        assert_eq!(r.count, 6_144 + 6_144 + 128);
        assert_eq!(r.head, NATIVE_RING_FRAMES - 6_144 - 128);
        assert_eq!(r.stats.played + u64::from(r.count), 432_128);
        assert_eq!(r.stats.dropped, 0);
    }

    #[test]
    fn native_reopen_preserves_wrapped_stereo_and_bounds_repeated_growth() {
        let mut r = Ring::new();
        r.ring.resize(2 * NATIVE_RING_FRAMES as usize, 0);
        r.head = NATIVE_RING_FRAMES - 2;
        r.count = 3;
        r.ring[2 * r.head as usize..].copy_from_slice(&[1, -1, 2, -2]);
        r.ring[..2].copy_from_slice(&[3, -3]);
        r.reserve_native_carry();
        assert_eq!((r.head, r.count, r.capacity_frames()), (0, 3, NATIVE_RING_FRAMES + 3));
        assert_eq!(&r.ring[..6], &[1, -1, 2, -2, 3, -3]);
        r.count = r.capacity_frames();
        r.reserve_native_carry();
        r.count = r.capacity_frames();
        r.reserve_native_carry();
        assert_eq!(r.capacity_frames(), RATE * 2);
    }

    /// A burst of xrun/underrun reports inside one guest period raises the target once; the next period's raises
    /// again; a new stream (restart) starts uncoalesced. The ceiling still holds.
    #[test]
    fn raise_target_coalesces_per_guest_period() {
        let mut r = Ring::new();
        r.target_ms = 5;
        r.target_max_ms = 80;
        r.target = ms_frames(5);
        let t0 = 100.0;
        assert!(r.raise_target(t0));
        // 18 reports in 0.3 ms (the SM8850's MMAP counter): one starvation, one raise
        for i in 1..18 {
            assert!(!r.raise_target(t0 + f64::from(i) * 0.3e-3 / 18.0));
        }
        assert_eq!(r.target, ms_frames(10));
        assert_eq!(r.stats.target_peak, ms_frames(10));
        // a period later: a new episode
        // just past a period (exactly 5 ms after t0 rounds to under it)
        assert!(r.raise_target(t0 + f64::from(CHUNK) / f64::from(RATE) + 1e-6));
        assert_eq!(r.target, ms_frames(15));
        r.restart();
        assert!(r.raise_target(t0 + 0.006));
        for k in 0..40 {
            r.raise_target(t0 + 1.0 + f64::from(k) * 0.01);
        }
        assert_eq!(r.target, ms_frames(80)); // the ceiling
    }
}

#[cfg(test)]
mod prefill_tests {
    use super::*;

    /// A stream whose buffer takes `room` frames before its start, then refuses (a non-blocking write: 0).
    struct Room {
        size: i32,
        capacity: i32,
        room: i32,
        written: Mutex<i64>,
        timeouts: Mutex<Vec<i64>>,
    }

    impl AStream for Room {
        fn request_start(&self) -> i32 {
            0
        }
        fn request_stop(&self) -> i32 {
            0
        }
        fn close(&self) {}
        fn write(&self, pcm: &[i16], frames: i32, timeout_ns: i64) -> i32 {
            assert!(pcm.len() >= frames as usize * 2 && pcm.iter().all(|&v| v == 0));
            locked(&self.timeouts).push(timeout_ns);
            let mut w = locked(&self.written);
            let n = (i64::from(self.room) - *w).clamp(0, i64::from(frames)) as i32;
            *w += i64::from(n);
            n
        }
        fn read(&self, _: &mut [i16], _: i32, _: i64) -> i32 {
            0
        }
        fn set_buffer_size(&self, f: i32) -> i32 {
            f
        }
        fn timestamp(&self) -> Option<(i64, i64)> {
            None
        }
        fn frames_per_burst(&self) -> i32 {
            192
        }
        fn buffer_size(&self) -> i32 {
            self.size
        }
        fn buffer_capacity(&self) -> i32 {
            self.capacity
        }
        fn sample_rate(&self) -> i32 {
            RATE as i32
        }
        fn channel_count(&self) -> i32 {
            2
        }
        fn device_id(&self) -> i32 {
            0
        }
        fn session_id(&self) -> i32 {
            0
        }
        fn xrun_count(&self) -> i32 {
            0
        }
        fn sharing_mode(&self) -> i32 {
            0
        }
        fn performance_mode(&self) -> i32 {
            0
        }
        fn frames_written(&self) -> i64 {
            *locked(&self.written)
        }
        fn frames_read(&self) -> i64 {
            0
        }
        fn mmap_used(&self) -> i32 {
            1
        }
    }

    fn room(size: i32, capacity: i32, room: i32) -> Room {
        Room { size, capacity, room, written: Mutex::new(0), timeouts: Mutex::new(Vec::new()) }
    }

    #[test]
    fn prefill_fills_the_buffer_without_blocking() {
        // the SM8850's MMAP shape: 576 frames of 3072, in chunks, every write non-blocking
        let s = room(576, 3072, 3072);
        assert!(prefill_speaker(&s));
        assert_eq!(s.frames_written(), 576);
        assert!(locked(&s.timeouts).iter().all(|&t| t == 0) && locked(&s.timeouts).len() == 3);
        // a short write (the buffer full early): not started
        assert!(!prefill_speaker(&room(576, 3072, 480)));
        // an unusable buffer: nothing written
        let bad = room(0, 3072, 3072);
        assert!(!prefill_speaker(&bad) && bad.frames_written() == 0);
        assert!(!prefill_speaker(&room(4096, 3072, 9999)));
        assert!(!prefill_speaker(&room(RING_FRAMES as i32 + 1, 99999, 99999)));
    }

    #[test]
    fn probe_prefill_is_off_unless_asked() {
        let _g = crate::hw::testdir::env_lock();
        std::env::remove_var("ONEIOS_AUDIO_PROBE_PREFILL");
        assert!(!Settings::from_env().probe_prefill);
        std::env::set_var("ONEIOS_AUDIO_PROBE_PREFILL", "1");
        assert!(Settings::from_env().probe_prefill);
        std::env::set_var("ONEIOS_AUDIO_PROBE_PREFILL", "0");
        assert!(!Settings::from_env().probe_prefill);
        std::env::remove_var("ONEIOS_AUDIO_PROBE_PREFILL");
    }
}

#[cfg(test)]
mod pcm_signal_tests {
    use super::*;

    #[test]
    fn stereo_signal_excludes_silence_and_counts_both_s16_endpoints() {
        let mut signal = StereoSignal::default();
        assert_eq!(signal.report(), "no guest PCM this interval");
        signal.observe(&[0, 0, -2, -2, 0, 0]);
        assert_eq!((signal.frames, signal.active, signal.unequal, signal.delta), (3, 1, 0, 0));
        signal.observe(&[1, 0, 0, -1, i16::MIN, i16::MAX, i16::MAX, i16::MAX]);
        assert_eq!(signal.report(), "guest PCM peak 32768/32768 in 7 frames, L/R peaks 32768/32767, unequal 3/5 active frames, max |L-R| 65535, 4 full-scale samples");
    }

    /// The speaker report's guest PCM peak (Clysmic590/OneIOS-s25plus 224aba7d): the largest magnitude of both
    /// channels, -32768 as 32768, kept across periods until the report, and "no guest PCM" when none came.
    #[test]
    fn peak_and_line() {
        assert_eq!(pcm_peak(&[], 0), 0);
        assert_eq!(pcm_peak(&[0, 0, 0, 0], 0), 0);
        assert_eq!(pcm_peak(&[3, -7, 5, 2], 0), 7);
        assert_eq!(pcm_peak(&[1, 2], 9), 9); // the earlier periods' peak stays
        assert_eq!(pcm_peak(&[i16::MIN, 0], 0), 32768);
        assert_eq!(pcm_peak(&[i16::MAX, -1], 0), 32767);
        assert_eq!(pcm_signal(0, 0), "no guest PCM this interval");
        assert_eq!(pcm_signal(480, 0), "guest PCM peak 0/32768 in 480 frames");
        assert_eq!(pcm_signal(96000, 12000), "guest PCM peak 12000/32768 in 96000 frames");
    }
}

#[cfg(test)]
mod playback_fix_tests {
    use super::*;

    #[test]
    fn prime_cap_bounds_mmap_and_keeps_legacy() {
        // S24 Ultra MMAP exclusive: capacity 3072 (64 ms), burst 96 (2 ms) -> 2976 frames in AAudio.
        assert_eq!(aaudio_prime_cap(3072, 3072, 96, true), 2976);
        assert_eq!(aaudio_prime_cap(1920, 3072, 96, true), 1824);
        assert_eq!(aaudio_prime_cap(4096, 3072, 96, true), 2976); // clamped to capacity
        assert_eq!(aaudio_prime_cap(0, 3072, 96, true), 2976);
        // Legacy AudioFlinger mixer: keep full buffer_size so priming reaches the start threshold.
        assert_eq!(aaudio_prime_cap(2800, 4800, 1600, false), 2800);
        assert_eq!(aaudio_prime_cap(0, 0, 96, true), 0);
    }

    #[test]
    fn declick_steady_and_slip_are_bit_exact() {
        let mut last = [1000i16, -1000];
        let mut need_fade_in = false;
        let orig: Vec<i16> = (0..2 * 241).map(|i| if i % 2 == 0 { 1000 } else { -1000 }).collect();
        let mut chunk = orig.clone();
        // Normal 240-frame chunk: bit-exact.
        declick_chunk(&mut chunk, 240, 240, false, &mut last, &mut need_fade_in, false);
        assert_eq!(chunk[..480], orig[..480]);
        assert_eq!(last, [1000, -1000]);
        assert!(!need_fade_in);
        // Upward slip (take=240, length=241, ending=false): must also be bit-exact, NOT treated as a tail.
        declick_chunk(&mut chunk, 241, 240, false, &mut last, &mut need_fade_in, false);
        assert_eq!(chunk, orig);
        assert!(!need_fade_in);
    }

    #[test]
    fn declick_smooths_underrun_resume_tail_and_overflow() {
        // 1. Pure silence after non-zero audio: ramps down smoothly from `last` to 0 and arms fade-in.
        let mut last = [6400i16, -6400];
        let mut need_fade_in = false;
        let mut silence = vec![0i16; 2 * 240];
        declick_chunk(&mut silence, 240, 0, false, &mut last, &mut need_fade_in, false);
        assert_eq!(silence[0], 6300);
        assert_eq!(silence[1], -6300);
        assert_eq!(silence[2 * (RAMP_FRAMES - 1)], 0);
        assert_eq!(last, [0, 0]);
        assert!(need_fade_in);

        // 2. First chunk after silence: fades in over RAMP_FRAMES, steady afterwards.
        let mut resume = vec![6400i16; 2 * 240];
        declick_chunk(&mut resume, 240, 240, false, &mut last, &mut need_fade_in, false);
        assert_eq!(resume[0], 0);
        assert_eq!(resume[2 * (RAMP_FRAMES / 2)], 3200);
        assert_eq!(resume[2 * RAMP_FRAMES], 6400);
        assert!(!need_fade_in);
        assert_eq!(last, [6400, 6400]);

        // 3. Zero-padded partial tail (take=100, length=240): ramps down into the trailing zero region.
        let mut tail = vec![0i16; 2 * 240];
        tail[..2 * 100].fill(6400);
        declick_chunk(&mut tail, 240, 100, true, &mut last, &mut need_fade_in, false);
        assert_eq!(tail[2 * 99], 6400);
        assert_eq!(tail[2 * 100], 6300);
        assert_eq!(tail[2 * (100 + RAMP_FRAMES - 1)], 0);
        assert_eq!(last, [0, 0]);
        assert!(need_fade_in);

        // 4. Stretched near-full tail (take=238, length=240): fades out the final 16 frames to 0.
        need_fade_in = false;
        let mut stretched = vec![1600i16; 2 * 240];
        declick_chunk(&mut stretched, 240, 238, true, &mut last, &mut need_fade_in, false);
        assert_eq!(stretched[2 * 223], 1600);
        assert_eq!(stretched[2 * 224], 1500);
        assert_eq!(stretched[2 * 239], 0);
        assert_eq!(last, [0, 0]);
        assert!(need_fade_in);

        // 5. Ring overflow discontinuity: crossfades from `last` to new chunk over RAMP_FRAMES.
        last = [6400, -6400];
        need_fade_in = false;
        let mut jumped = vec![0i16; 2 * 240];
        for i in 0..240 {
            jumped[2 * i] = -6400;
            jumped[2 * i + 1] = 6400;
        }
        declick_chunk(&mut jumped, 240, 240, false, &mut last, &mut need_fade_in, true);
        assert_eq!(jumped[0], 6400);
        assert_eq!(jumped[1], -6400);
        assert_eq!(jumped[2 * (RAMP_FRAMES / 2)], 0);
        assert_eq!(jumped[2 * RAMP_FRAMES], -6400);
        assert_eq!(last, [-6400, 6400]);
    }

    #[test]
    fn proactive_raise_triggers_on_near_miss_with_cooldown() {
        let mut r = Ring::new();
        r.continuous = true;
        r.target_ms = 5;
        r.target_max_ms = 80;
        r.target = ms_frames(10);
        let low = i64::from(ms_frames(2));
        let t0 = 50.0;
        // Small jitter (< 4 ms) even when remaining is thin: no proactive raise.
        assert!(!r.maybe_proactive_raise(0.002, low + i64::from(ms_frames(1)), low, t0));
        assert_eq!(r.target, ms_frames(10));
        // Large gap (10 ms) when buffer still has plenty of headroom (>= low + 3 ms): no proactive raise.
        assert!(!r.maybe_proactive_raise(0.010, low + i64::from(ms_frames(10)), low, t0 + 0.005));
        assert_eq!(r.target, ms_frames(10));
        // Real near-miss (8 ms gap AND remaining drained to < low + 3 ms): raises once to 15 ms.
        assert!(r.maybe_proactive_raise(0.008, low + i64::from(ms_frames(2)), low, t0 + 0.010));
        assert_eq!(r.target, ms_frames(15));
        assert!(r.proactive_raised);
        // Within 100 ms cooldown: suppressed so back-to-back events don't double-step.
        assert!(!r.maybe_proactive_raise(0.025, low + i64::from(ms_frames(1)), low, t0 + 0.040));
        assert_eq!(r.target, ms_frames(15));
        // After 100 ms cooldown: raises again on a new near-miss.
        assert!(r.maybe_proactive_raise(0.013, low + i64::from(ms_frames(1)), low, t0 + 0.120));
        assert_eq!(r.target, ms_frames(20));
        // Legacy mixer (!continuous): never proactively raises (its 20 ms floor already absorbs normal jitter and
        // raising during starved recovery would double-step target).
        r.continuous = false;
        assert!(!r.maybe_proactive_raise(0.040, low, low, t0 + 0.300));
        assert_eq!(r.target, ms_frames(20));
    }
}
