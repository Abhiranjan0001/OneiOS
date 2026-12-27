// SPDX-License-Identifier: MIT
//! A camera streaming session over HIDL (`android.hardware.camera.device@3.2`), Android only: `ICameraDevice::open`,
//! `configureStreams`, our gralloc buffers, `processCaptureRequest` with the settings inline, and the
//! `ICameraDeviceCallback` the HAL calls back (results, shutter and error messages), all over /dev/hwbinder with no
//! libhidl. This is the S22 Ultra's route: its vendor image has the HIDL provider only, so [`backend_hal`] (AIDL) has
//! nothing to open.
//!
//! The transport is new; the camera logic is not. The request settings (AF/AE/ISO/exposure/zoom/torch from Apple's
//! controls), the capability reading, the result telemetry (AE/AF state fed back to iOS) and the pictures' conversion
//! are the AIDL back end's own functions ([`crate::backend_hal`]), so a control behaves the same on either phone.
//!
//! Locks: one mutex over the stream's state, never held across a binder call of ours (the HAL calls back while it
//! serves one: on our calling thread when nested, else on the looper's).
//!
//! [`backend_hal`]: crate::backend_hal

use super::{status_errno, DEVICE};
use crate::backend_hal::ffi::{
    AHardwareBuffer, AHardwareBuffer_allocate, AHardwareBuffer_describe, AHardwareBuffer_lock,
    AHardwareBuffer_lockPlanes, AHardwareBuffer_release, AHardwareBuffer_unlock, HardwareBufferDesc,
    HardwareBufferPlanes, RawNativeHandle,
};
use crate::backend_hal::raw;
use crate::backend_hal::{
    build_control_settings_with_caps, fmq::ResultQueue, still_and_restore, ControlCaps, ResultAe, Shutter,
    StartBackoff, StillPlan, DATASPACE_JFIF, DATASPACE_UNKNOWN, FORMAT_YCBCR_420_888, MAX_BUFFERS, STILL_BUFFERS,
    TAG_CONTROL_AF_MODE, USAGE_CAMERA_OUTPUT,
};
use crate::cam_log;
use crate::convert::Yuv;
use crate::core::FrameSink;
use crate::hidl_wire::{
    self as wire, Cursor, NativeHandle, Notify, OutputBuffer, Request, ResultOut, StreamConfig, Wire,
};
use crate::meta::{find as meta_find, set_i32, CamInfo, CAM_META_BYTE, CAM_TAG_AE_TARGET_FPS_RANGE};
use crate::msg::{CameraControl, ControlState};
use onebridges::hal::binder::{Binder, Handler, Incoming, Outgoing, CALL_TIMEOUT_MS};
use onebridges::hal::hidl::{self, HidlParcel};
use std::ffi::{c_int, CStr};
use std::fs::File;
use std::os::fd::IntoRawFd;
use std::ptr::null_mut;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::Duration;

const SESSION: &CStr = c"android.hardware.camera.device@3.2::ICameraDeviceSession";
const CALLBACK: &CStr = c"android.hardware.camera.device@3.2::ICameraDeviceCallback";
const BASE: &CStr = c"android.hidl.base@1.0::IBase";
const DEVICE_OPEN: u32 = 4;
const SESSION_DEFAULT_SETTINGS: u32 = 1;
const SESSION_CONFIGURE: u32 = 2;
const SESSION_PROCESS: u32 = 3;
const SESSION_RESULT_QUEUE: u32 = 5;
const SESSION_FLUSH: u32 = 6;
const SESSION_CLOSE: u32 = 7;
const CALLBACK_RESULT: u32 = 1;
const CALLBACK_NOTIFY: u32 = 2;
const TEMPLATE_PREVIEW: i32 = 1;
const STREAM_ID: i32 = 0;
const STILL_STREAM_ID: i32 = 1;
const TEMPLATE_STILL_CAPTURE: i32 = 2;
const USAGE_CPU_READ_OFTEN: u64 = 3;
/// Where a late error is not worth a log line any more: errors after stop (flushed requests) are normal.
const CAMERA_ERROR_DEVICE: u32 = 1;

fn flush_stderr() {
    use std::io::Write;
    let _ = std::io::stderr().flush();
}

/// What the guest's RAW1 Bayer processor needs for this lens: its calibration and, for a hidden physical lens, the
/// logical parent whose capabilities limit the unprocessed template.
pub(super) struct RawPlan {
    pub calibration: raw::Calibration,
    pub parent: Option<CamInfo>,
}

struct Buf {
    buffer: *mut AHardwareBuffer,
    held: bool,
    sent: bool,
    /// The stream it belongs to: STREAM_ID (preview) or STILL_STREAM_ID.
    stream: i32,
}

struct State {
    running: bool,
    submitting: bool,
    width: usize,
    height: usize,
    buffers: Vec<Buf>,
    inflight: usize,
    max_inflight: usize,
    /// Pictures being copied out (their buffers must not be reused or released).
    copying: usize,
    /// The next request's settings; empty = as the request before.
    settings: Vec<u8>,
    base_settings: Vec<u8>,
    caps: ControlCaps,
    controls: ControlState,
    locked: ResultAe,
    ae: ResultAe,
    torch_level: u32,
    pending_af_idle_reset: bool,
    ctrl_feedback_from: Option<u32>,
    next_frame: u32,
    stamps: [(u32, u64); 64],
    /// Which buffer each request in flight carries (frame % 64): Samsung's HAL returns `bufferId` 0. The second array
    /// is the still buffer of a request that has one.
    carrying: [(u32, usize); 64],
    carrying_still: [(u32, usize); 64],
    /// A RAW16 still stream is configured: the calibration and the per-frame sensor readings for its header.
    raw_sensor: Option<raw::Sensor>,
    /// The still output stream's size when one is configured, its request template, and the shutter presses.
    still: Option<(usize, usize)>,
    still_settings: Vec<u8>,
    stills: StillPlan,
    queue: Option<ResultQueue>,
    sink: Option<Arc<dyn FrameSink>>,
    lock_err_logged: bool,
    flushed: u32,
    results_said: u8,
    active_id: String,
}

// SAFETY: the buffer pointers are libnativewindow's, usable from any thread; they are reached with the lock held.
unsafe impl Send for State {}

impl State {
    fn new() -> State {
        State {
            running: false,
            submitting: false,
            width: 0,
            height: 0,
            buffers: Vec::new(),
            inflight: 0,
            max_inflight: 1,
            copying: 0,
            settings: Vec::new(),
            base_settings: Vec::new(),
            caps: ControlCaps::empty(),
            controls: ControlState::default(),
            locked: ResultAe::default(),
            ae: ResultAe::default(),
            torch_level: 0,
            pending_af_idle_reset: false,
            ctrl_feedback_from: None,
            next_frame: 0,
            stamps: [(u32::MAX, u64::MAX); 64],
            carrying: [(u32::MAX, 0); 64],
            carrying_still: [(u32::MAX, 0); 64],
            raw_sensor: None,
            still: None,
            still_settings: Vec::new(),
            stills: StillPlan::new(),
            queue: None,
            sink: None,
            lock_err_logged: false,
            flushed: 0,
            results_said: 0,
            active_id: String::new(),
        }
    }

    fn effective_controls(&self) -> ControlState {
        self.caps.exposure_settings(self.locked.manual_defaults(self.controls))
    }

    /// Whether the next still request has a free still buffer.
    fn still_buffer_free(&self) -> bool {
        self.still.is_some() && self.buffers.iter().any(|b| b.stream == STILL_STREAM_ID && !b.held)
    }

    /// Decided only on the preview submission path: no callback or control handler waits for a sensor reading. The
    /// shutter waits for the exposure and focus to settle (or its deadline), as the AIDL path's does.
    fn take_still(&mut self, frame: u32) -> Option<(i32, u32)> {
        if !self.stills.pending() || !self.still_buffer_free() {
            return None;
        }
        let controls = self.effective_controls();
        let af = if self.controls.af_mode == Some(0) {
            0
        } else {
            self.caps.focus_settings(&controls).0.unwrap_or_else(|| {
                let template = meta_find(&self.base_settings, TAG_CONTROL_AF_MODE)
                    .ok()
                    .filter(|e| e.ty == CAM_META_BYTE && e.count > 0)
                    .map_or(4, |e| e.data[0]);
                self.caps.resolve_af_mode(template)
            })
        };
        let action = self.stills.shutter(std::time::Instant::now(), &self.ae, af, controls.ae_mode != Some(0));
        match action {
            Shutter::Preview => None,
            Shutter::Refocus => {
                let retry = ControlState { af_trigger: 1, ..controls };
                if let Some(settings) =
                    build_control_settings_with_caps(&self.base_settings, &retry, self.torch_level, &self.caps, false)
                {
                    self.settings = settings;
                    self.pending_af_idle_reset = true;
                    self.stills.meter_from(frame);
                    self.ctrl_feedback_from = Some(frame);
                    cam_log!("hidl: still refocus frame {frame} after af_state={}", self.ae.af_state);
                }
                None
            }
            Shutter::Ready | Shutter::FailedLock | Shutter::Deadline => {
                let (_, tag) = self.stills.arm(true)?;
                cam_log!(
                    "hidl: still {tag} {action:?} frame {frame} from {} af={}@{:?} ae={}@{:?}",
                    self.stills.metered_from(),
                    self.ae.af_state,
                    self.ae.af_state_frame,
                    self.ae.ae_state,
                    self.ae.ae_state_frame
                );
                self.stills.attach(frame)
            }
        }
    }
}

struct Shared {
    state: Mutex<State>,
    wake: Condvar,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The stream ended by itself: the sink's error, outside the lock.
    fn stream_error(&self, st: MutexGuard<'_, State>, errno: i32) {
        let sink = if st.running { st.sink.clone() } else { None };
        drop(st);
        if let Some(s) = sink {
            s.error(errno);
        }
    }

    fn notify(&self, messages: Vec<Notify>) {
        for m in messages {
            if crate::util::verbose() != 0 {
                static SAID: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
                if SAID.fetch_add(1, std::sync::atomic::Ordering::Relaxed) < 12 {
                    cam_log!("hidl: notify {m:?}");
                }
            }
            match m {
                Notify::Shutter { frame, timestamp } => self.lock().stamps[(frame % 64) as usize] = (frame, timestamp),
                Notify::Error { frame, stream, code } => {
                    let mut st = self.lock();
                    if code != CAMERA_ERROR_DEVICE && !st.running {
                        st.flushed = st.flushed.saturating_add(1);
                        continue;
                    }
                    drop(st);
                    cam_log!(
                        "hidl: error {code} for frame {frame} stream {stream} (1 device, 2 request, 3 result, 4 buffer)"
                    );
                    if code == CAMERA_ERROR_DEVICE {
                        self.stream_error(self.lock(), libc::EIO);
                    }
                }
            }
        }
    }

    fn results(self: &Arc<Self>, results: Vec<ResultOut>) {
        for r in results {
            if crate::util::verbose() != 0 {
                static SAID: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
                if SAID.fetch_add(1, std::sync::atomic::Ordering::Relaxed) < 12 {
                    cam_log!(
                        "hidl: result frame {} partial {} fmq {} inline {}B buffers {:?}",
                        r.frame,
                        r.partial,
                        r.fmq_size,
                        r.meta.len(),
                        r.buffers.iter().map(|b| (b.stream, b.id, b.ok)).collect::<Vec<_>>()
                    );
                }
            }
            if r.fmq_size != 0 || !r.meta.is_empty() {
                self.result_meta(r.frame, r.fmq_size, &r.meta);
            }
            for b in r.buffers {
                self.buffer_done(r.frame, b);
            }
        }
    }

    /// A result's metadata, from the result queue when the HAL used it (the earliest focus results come that way).
    fn result_meta(&self, frame: u32, fmq: u64, inline: &[u8]) {
        let mut st = self.lock();
        let mut queued = None;
        if fmq != 0 {
            if let Some(queue) = st.queue.as_mut() {
                queued = usize::try_from(fmq).ok().and_then(|size| queue.read(size));
                if queued.is_none() {
                    st.queue = None;
                    cam_log!("hidl: invalid result queue record at frame {frame} ({fmq} bytes), using inline results");
                } else if st.results_said & 1 == 0 {
                    st.results_said |= 1;
                    cam_log!("hidl: consumed result FMQ frame {frame} ({fmq} bytes)");
                }
            }
        }
        let meta = queued.as_deref().unwrap_or(inline);
        if meta.is_empty() {
            return;
        }
        st.ae.update_from_metadata(frame, meta);
        if let Some(sensor) = st.raw_sensor.as_mut() {
            sensor.update(frame, meta);
        }
        let live = st.ae;
        let controls = st.controls;
        if st.running && st.locked.complete_locks(&live, controls) {
            if let Some(settings) = build_control_settings_with_caps(
                &st.base_settings,
                &st.effective_controls(),
                st.torch_level,
                &st.caps,
                false,
            ) {
                st.settings = settings;
                st.ctrl_feedback_from = Some(st.next_frame);
            }
        }
        if st.ctrl_feedback_from.is_some_and(|first| frame >= first) {
            st.ctrl_feedback_from = None;
            cam_log!(
                "hidl: ctrl feedback frame {frame}: af_state={} ae_state={} ae_comp={} fd={:.2} iso={} exp={}us zoom={:.2}x",
                st.ae.af_state,
                st.ae.ae_state,
                st.ae.ae_comp,
                st.ae.focus_distance.unwrap_or(f32::NAN),
                st.ae.iso,
                st.ae.exposure_ns / 1000,
                st.ae.zoom_ratio
            );
        }
    }

    /// A buffer came back (its request is done): the picture to the sink, then the buffer is free again. A still's
    /// is converted on its own thread: it is large, and the HAL's callback thread waits for this call.
    fn buffer_done(self: &Arc<Self>, frame: u32, b: wire::ReturnedBuffer) {
        let mut st = self.lock();
        let still_output = b.stream == STILL_STREAM_ID;
        // A request counts once: when its preview output returns.
        if !still_output && st.inflight > 0 {
            st.inflight -= 1;
        }
        // The buffer is named by its id; Samsung's HAL gives back 0 there, so the request's frame says which it was.
        let by_id = usize::try_from(b.id).ok().filter(|&i| i >= 1 && i <= st.buffers.len()).map(|i| i - 1);
        let carried =
            if still_output { st.carrying_still[(frame % 64) as usize] } else { st.carrying[(frame % 64) as usize] };
        let by_frame = (carried.0 == frame && carried.1 < st.buffers.len()).then_some(carried.1);
        let Some(index) = by_id.or(by_frame) else {
            self.wake.notify_all();
            return;
        };
        let is_still = st.buffers[index].stream == STILL_STREAM_ID;
        let still_req = if is_still { st.stills.done(frame) } else { None };
        if is_still && still_req.is_none() {
            st.buffers[index].held = false;
            self.wake.notify_all();
            return;
        }
        if let (Some((_, tag)), false) = (still_req, b.ok) {
            cam_log!("hidl: still {tag} lost: frame {frame}'s still buffer came back without a picture");
            flush_stderr();
        }
        if b.ok && st.running && st.buffers[index].held {
            let stamp = st.stamps[(frame % 64) as usize];
            let time = if stamp.0 == frame && stamp.1 != 0 { stamp.1 } else { crate::util::monotonic_ns() };
            let buffer = st.buffers[index].buffer as usize;
            let (width, height) = match (still_req, st.still) {
                (Some(_), Some(size)) => size,
                _ => (st.width, st.height),
            };
            let sink = st.sink.clone();
            let raw_header =
                st.raw_sensor.as_ref().map(|sensor| sensor.header(frame, st.controls.zoom_ratio.unwrap_or(1.0)));
            let delivery = match still_req {
                Some((bias, tag)) => match raw_header {
                    Some(header) => Delivery::Raw(bias, tag, header),
                    None => Delivery::Still(bias, tag),
                },
                None => Delivery::Preview(st.ae.preview_feedback(&st.caps)),
            };
            // `held` stays true and `copying` counts it: neither the request thread nor teardown touches the buffer.
            st.copying += 1;
            drop(st);
            let fence = b.extra_fds.into_iter().next().map_or(-1, IntoRawFd::into_raw_fd);
            let shared = Arc::clone(self);
            let work = move || {
                let lock_err = copy_out(buffer as *mut AHardwareBuffer, fence, width, height, sink, time, delivery);
                let mut st = shared.lock();
                if let Some(err) = lock_err {
                    if !st.lock_err_logged {
                        st.lock_err_logged = true;
                        cam_log!("hidl: frame drop: {err}");
                        flush_stderr();
                    }
                }
                st.copying -= 1;
                st.buffers[index].held = false;
                shared.wake.notify_all();
            };
            if still_req.is_some() {
                // A thread per photo: rare, and nothing else waits on it.
                if let Err(e) = std::thread::Builder::new().name("camera-still".into()).spawn(work) {
                    cam_log!("hidl: no thread for a still ({e})");
                }
            } else {
                work();
            }
            return;
        }
        st.buffers[index].held = false;
        self.wake.notify_all();
    }
}

/// What a locked picture is for.
#[derive(Clone, Copy)]
enum Delivery {
    /// A preview frame with the sensor feedback word.
    Preview(u32),
    /// A shutter press: its exposure bias and tag.
    Still(i32, u32),
    /// A shutter press on the RAW16 stream: bias, tag and the calibration header for the guest's Bayer processor.
    Raw(i32, u32, [u8; crate::proto::OC_RAW_HEADER_BYTES]),
}

/// Locks the buffer, hands the picture to the sink and unlocks it. The error, if any.
fn copy_out(
    buffer: *mut AHardwareBuffer,
    fence: c_int,
    width: usize,
    height: usize,
    sink: Option<Arc<dyn FrameSink>>,
    time: u64,
    delivery: Delivery,
) -> Option<String> {
    if let Delivery::Raw(bias, tag, header) = delivery {
        return copy_out_raw(buffer, fence, width, height, sink, time, bias, tag, &header);
    }
    // SAFETY: an all-zero planes record to fill.
    let mut planes: HardwareBufferPlanes = unsafe { std::mem::zeroed() };
    // SAFETY: our buffer, held and counted in `copying` until the unlock below; `fence` is ours to give.
    let rc = unsafe { AHardwareBuffer_lockPlanes(buffer, USAGE_CPU_READ_OFTEN, fence, std::ptr::null(), &mut planes) };
    if rc != 0 {
        return Some(format!("AHardwareBuffer_lockPlanes returned {rc}"));
    }
    let p = planes.planes;
    let (y_stride, uv_stride, uv_step) =
        (p[0].row_stride as usize, p[1].row_stride as usize, p[1].pixel_stride as usize);
    let valid = y_stride >= width && uv_step >= 1 && uv_stride >= (width / 2) * uv_step;
    let mut err = None;
    if planes.count >= 3 && !p[0].data.is_null() && !p[1].data.is_null() && !p[2].data.is_null() && valid {
        // SAFETY: the locked buffer's planes as gralloc describes them, valid until the unlock.
        let picture =
            unsafe { Yuv::from_raw(p[0].data, p[1].data, p[2].data, y_stride, uv_stride, uv_step, width, height) };
        if let Some(sink) = &sink {
            match delivery {
                Delivery::Preview(feedback) => {
                    sink.frame_with_feedback(&picture, time, feedback);
                    preview_latency::note(time);
                }
                Delivery::Still(bias, tag) => sink.still(&picture, time, bias, tag),
                // handled above: a RAW16 buffer has no planes
                Delivery::Raw(..) => {}
            }
        }
    } else {
        err = Some(format!(
            "unexpected planes: count={}, y_stride={y_stride}, uv_stride={uv_stride}, uv_step={uv_step} for {width}x{height}",
            planes.count
        ));
    }
    // SAFETY: the buffer locked above.
    unsafe { AHardwareBuffer_unlock(buffer, null_mut()) };
    err
}

/// Every RAW16 buffer must describe as one RAW16 layer with a pixel stride that covers the width.
fn raw_buffers_usable(buffers: &[Buf], width: i32, height: i32) -> bool {
    !buffers.is_empty()
        && buffers.iter().all(|b| {
            // SAFETY: a buffer allocated by `allocate_as`, not yet given to the HAL.
            let desc = unsafe {
                let mut desc = std::mem::MaybeUninit::uninit();
                AHardwareBuffer_describe(b.buffer, desc.as_mut_ptr());
                desc.assume_init()
            };
            desc.format == raw::RAW16 as u32
                && desc.width as i32 == width
                && desc.height as i32 == height
                && desc.layers == 1
                && (width as usize..=width as usize + 4096).contains(&(desc.stride as usize))
        })
}

/// A RAW16 picture: one plane of 16-bit samples, `stride` counted in pixels by gralloc.
#[allow(clippy::too_many_arguments)]
fn copy_out_raw(
    buffer: *mut AHardwareBuffer,
    fence: c_int,
    width: usize,
    height: usize,
    sink: Option<Arc<dyn FrameSink>>,
    time: u64,
    bias: i32,
    tag: u32,
    header: &[u8],
) -> Option<String> {
    // SAFETY: our buffer, held and counted in `copying` until the unlock below.
    let desc = unsafe {
        let mut desc = std::mem::MaybeUninit::uninit();
        AHardwareBuffer_describe(buffer, desc.as_mut_ptr());
        desc.assume_init()
    };
    if desc.format != raw::RAW16 as u32 || height == 0 || !(width..=width + 4096).contains(&(desc.stride as usize)) {
        return Some(format!("RAW16 buffer is fmt={:#x} stride={} for {width}x{height}", desc.format, desc.stride));
    }
    let stride = desc.stride as usize * 2;
    let Some(len) = stride.checked_mul(height - 1).and_then(|n| n.checked_add(width * 2)) else {
        return Some("RAW16 extent overflows".to_owned());
    };
    let mut ptr = null_mut();
    // SAFETY: the buffer is ours until the unlock below; `fence` is ours to give.
    let rc = unsafe { AHardwareBuffer_lock(buffer, USAGE_CPU_READ_OFTEN, fence, std::ptr::null(), &mut ptr) };
    if rc != 0 || ptr.is_null() {
        return Some(format!("AHardwareBuffer_lock (RAW16) returned {rc}"));
    }
    if let Some(sink) = &sink {
        // SAFETY: the locked, validated RAW16 extent, valid until the unlock.
        let samples = unsafe { std::slice::from_raw_parts(ptr.cast::<u8>(), len) };
        sink.raw_still(samples, stride, width, height, header, time, bias, tag);
    }
    // SAFETY: the buffer locked above.
    unsafe { AHardwareBuffer_unlock(buffer, null_mut()) };
    None
}

/// `AHardwareBuffer_getNativeHandle`, looked up once (the AIDL back end's own copy is set only when it ran).
fn native_handle_of(buffer: *mut AHardwareBuffer) -> Option<NativeHandle> {
    static F: std::sync::OnceLock<Option<usize>> = std::sync::OnceLock::new();
    let f =
        (*F.get_or_init(|| crate::android::platform_symbol(c"AHardwareBuffer_getNativeHandle").map(|p| p as usize)))?;
    // SAFETY: the platform function by its C signature; the handle belongs to the buffer and is read at once.
    unsafe {
        let f: extern "C" fn(*const AHardwareBuffer) -> *const RawNativeHandle = std::mem::transmute(f);
        let h = f(buffer);
        if h.is_null() {
            return None;
        }
        let (nf, ni) = ((*h).num_fds.max(0) as usize, (*h).num_ints.max(0) as usize);
        let data = std::slice::from_raw_parts((*h).data.as_ptr(), nf + ni);
        Some(NativeHandle { fds: data[..nf].to_vec(), ints: data[nf..].to_vec() })
    }
}

/// `count` buffers for a configured stream. The HAL's own format and usage first, then the ones every gralloc takes.
fn allocate(width: i32, height: i32, hal: wire::HalStreamOut, count: usize) -> Result<Vec<Buf>, &'static str> {
    allocate_as(width, height, hal, count, None)
}

/// `allocate` with a format the stream must have (RAW16: no YCbCr retry then).
fn allocate_as(
    width: i32,
    height: i32,
    hal: wire::HalStreamOut,
    count: usize,
    force: Option<u32>,
) -> Result<Vec<Buf>, &'static str> {
    let mut desc = HardwareBufferDesc {
        width: width as u32,
        height: height as u32,
        layers: 1,
        format: force.unwrap_or(if hal.override_format > 0 {
            hal.override_format as u32
        } else {
            FORMAT_YCBCR_420_888 as u32
        }),
        usage: hal.producer_usage | hal.consumer_usage | USAGE_CPU_READ_OFTEN,
        stride: 0,
        rfu0: 0,
        rfu1: 0,
    };
    let mut out: Vec<Buf> = Vec::new();
    let release = |out: &mut Vec<Buf>| {
        for b in out.drain(..) {
            // SAFETY: allocated here and given to no one.
            unsafe { AHardwareBuffer_release(b.buffer) };
        }
    };
    for i in 0..count {
        let mut buffer = null_mut();
        // SAFETY: a buffer description; the buffer is released at teardown or below.
        let mut rc = unsafe { AHardwareBuffer_allocate(&desc, &mut buffer) };
        if (rc != 0 || buffer.is_null()) && i == 0 && force.is_none() && desc.format != FORMAT_YCBCR_420_888 as u32 {
            cam_log!(
                "hidl: allocate fmt={:#x} usage={:#x} returned {rc}; retrying with YCbCr_420_888",
                desc.format,
                desc.usage
            );
            desc.format = FORMAT_YCBCR_420_888 as u32;
            buffer = null_mut();
            // SAFETY: as above.
            rc = unsafe { AHardwareBuffer_allocate(&desc, &mut buffer) };
        }
        if (rc != 0 || buffer.is_null()) && i == 0 {
            let fallback = USAGE_CAMERA_OUTPUT | USAGE_CPU_READ_OFTEN;
            if desc.usage != fallback {
                cam_log!("hidl: allocate usage={:#x} returned {rc}; retrying with usage={fallback:#x}", desc.usage);
                desc.usage = fallback;
                buffer = null_mut();
                // SAFETY: as above.
                rc = unsafe { AHardwareBuffer_allocate(&desc, &mut buffer) };
            }
        }
        if rc != 0 || buffer.is_null() {
            cam_log!(
                "hidl: AHardwareBuffer_allocate {width}x{height} fmt={:#x} usage={:#x} failed: {rc}",
                desc.format,
                desc.usage
            );
            release(&mut out);
            return Err("AHardwareBuffer_allocate");
        }
        out.push(Buf { buffer, held: false, sent: false, stream: STREAM_ID });
        if native_handle_of(buffer).is_none() {
            cam_log!("hidl: AHardwareBuffer_getNativeHandle returned null for buffer {i}");
            release(&mut out);
            return Err("AHardwareBuffer_getNativeHandle");
        }
    }
    Ok(out)
}

// ---- our objects on the one hwbinder looper ----------------------------------------------------------------------

/// The objects this process serves on /dev/hwbinder, by the pointer they were sent with. There is one looper per
/// binder, so a call for any of them (the provider's callback, each session's device callback) arrives on its thread
/// and is routed here.
pub(super) struct Router {
    objects: Mutex<Vec<(u64, Arc<dyn Handler>)>>,
}

impl Router {
    pub(super) fn new() -> Router {
        Router { objects: Mutex::new(Vec::new()) }
    }

    fn add(&self, pointer: u64, handler: Arc<dyn Handler>) {
        self.objects.lock().unwrap_or_else(PoisonError::into_inner).push((pointer, handler));
    }

    fn remove(&self, pointer: u64) {
        self.objects.lock().unwrap_or_else(PoisonError::into_inner).retain(|(p, _)| *p != pointer);
    }
}

impl Handler for Router {
    fn transaction(&self, tr: Incoming<'_>) {
        let target = tr.target();
        let handler = self
            .objects
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .find(|(p, _)| *p == target)
            .map(|(_, h)| Arc::clone(h));
        match handler {
            Some(h) => h.transaction(tr),
            None => {
                cam_log!("hidl: a call for an object we no longer serve (code {})", tr.code());
                tr.finish(Err(hidl::UNKNOWN_TRANSACTION));
            }
        }
    }
}

/// The methods every HIDL object has (interfaceChain, interfaceDescriptor, getHashChain, getDebugInfo, ping and the
/// instrumentation ones). `chain` is most derived first. Gives the call back when it is not one of them.
fn base_method<'a>(tr: Incoming<'a>, chain: &[&CStr]) -> Option<Incoming<'a>> {
    let mut reply = HidlParcel::new();
    reply.put_i32(0);
    match tr.code() {
        hidl::INTERFACE_CHAIN => reply.put_string_vec(chain),
        hidl::INTERFACE_DESCRIPTOR => reply.put_string(chain[0]),
        hidl::GET_HASH_CHAIN => reply.put_empty_vec(),
        hidl::GET_DEBUG_INFO => reply.put_struct(&[u64::from(u32::MAX), 0, 1]),
        hidl::PING | hidl::SET_HAL_INSTRUMENTATION | hidl::NOTIFY_SYSPROPS_CHANGED | hidl::DEBUG => {}
        _ => return Some(tr),
    }
    tr.finish(Ok(&reply));
    None
}

const PROVIDER: &CStr = c"android.hardware.camera.provider@2.4::ICameraProvider";
const PROVIDER_CALLBACK: &CStr = c"android.hardware.camera.provider@2.4::ICameraProviderCallback";
const PROVIDER_SET_CALLBACK: u32 = 1;

/// A live, do-nothing `ICameraProviderCallback`. With cameraserver stopped (a takeover session) the provider still holds
/// its dead callback, and Samsung's provider ABORTS in `sTorchModeStatusChange` (tombstone 2026-12-18 12:20, "Failed HIDL
/// return status not checked") the first time a camera is opened: `camera.qcom.so` reports a torch status change while
/// opening, the callback's transport fails, `assertOk` kills the process. Ours answers cameraDeviceStatusChange (1) and
/// torchModeStatusChange (2) so the call succeeds.
struct ProviderCallback;

impl Handler for ProviderCallback {
    fn transaction(&self, tr: Incoming<'_>) {
        const CHAIN: [&CStr; 2] = [PROVIDER_CALLBACK, BASE];
        let Some(tr) = base_method(tr, &CHAIN) else { return };
        match tr.code() {
            1 | 2 => {
                let mut ok = HidlParcel::new();
                ok.put_i32(0);
                tr.finish(Ok(&ok));
            }
            _ => tr.finish(Err(hidl::UNKNOWN_TRANSACTION)),
        }
    }
}

/// Registers the stand-in provider callback (`setCallback`). The object lives in the router for as long as the
/// provider may call it.
pub(super) fn register_provider_callback(binder: &Binder, router: &Arc<Router>, provider: u32) -> Result<(), i32> {
    let handler = Arc::new(ProviderCallback);
    let pointer = Arc::as_ptr(&handler) as u64;
    router.add(pointer, handler);
    let mut a = args(PROVIDER);
    a.put_binder(pointer, pointer);
    match call((binder, &**router), provider, PROVIDER_SET_CALLBACK, &a, true, CALL_TIMEOUT_MS, |_| Some(())) {
        Ok(()) => Ok(()),
        Err(e) => {
            router.remove(pointer);
            Err(e)
        }
    }
}

const MANAGER: &CStr = c"android.hidl.manager@1.0::IServiceManager";
const MANAGER_GET: u32 = 1;
const MANAGER_ADD: u32 = 2;
const SENSOR_MANAGER: &CStr = c"android.frameworks.sensorservice@1.0::ISensorManager";
/// `android.frameworks.sensorservice@1.0::Result::NOT_EXIST`.
const SENSOR_NOT_EXIST: i32 = 1;
/// `sizeof(SensorInfo)` of android.hardware.sensors@1.0 and the offsets of its four hidl_strings (name, vendor,
/// typeAsString, requiredPermission).
const SENSOR_INFO: usize = 120;
const SENSOR_INFO_STRINGS: [usize; 4] = [8, 24, 48, 88];

/// A `ISensorManager` with no sensors. Samsung's camera provider blocks inside `configureStreams` in
/// `getService(android.frameworks.sensorservice@1.0::ISensorManager)`, retrying once a second [measured: logcat during
/// a held takeover session, 2026-12-18 12:52: "Waited one second for ...ISensorManager/default" every second, the
/// provider at 70 threads and idle], because `system_server`, which serves it, is stopped. The AIDL path has the same
/// stand-in (PR #291). Every method answers NOT_EXIST, which the HAL takes as "no framework sensors".
struct SensorManager;

impl Handler for SensorManager {
    fn transaction(&self, tr: Incoming<'_>) {
        const CHAIN: [&CStr; 2] = [SENSOR_MANAGER, BASE];
        let Some(tr) = base_method(tr, &CHAIN) else { return };
        let code = tr.code();
        let info = [0u8; SENSOR_INFO];
        let nul = [0u8; 1];
        let mut r = HidlParcel::new();
        r.put_i32(0);
        match code {
            // getSensorList() generates (vec<SensorInfo>, Result)
            1 => {
                r.put_empty_vec();
                r.put_i32(0);
            }
            // getDefaultSensor(SensorType) generates (SensorInfo, Result)
            2 => {
                let parent = r.put_buffer(&info);
                for at in SENSOR_INFO_STRINGS {
                    r.put_embedded(&nul, parent, at);
                }
                r.put_i32(SENSOR_NOT_EXIST);
            }
            // createGrallocDirectChannel, createAshmemDirectChannel, createEventQueue: (interface, Result)
            3..=5 => {
                r.put_binder(0, 0);
                r.put_i32(SENSOR_NOT_EXIST);
            }
            _ => {
                tr.finish(Err(hidl::UNKNOWN_TRANSACTION));
                return;
            }
        }
        cam_log!("hidl: the stand-in sensor service answered call {code} with no sensors");
        tr.finish(Ok(&r));
    }
}

/// Serves `ISensorManager/default` from this process when nothing does (a takeover session: `system_server` is
/// stopped). Ok(true): registered; Ok(false): a real one is running and was left alone.
pub(super) fn register_sensor_stand_in(binder: &Binder, router: &Arc<Router>) -> Result<bool, i32> {
    let mut get = HidlParcel::new();
    get.put_token(MANAGER);
    get.put_string(SENSOR_MANAGER);
    get.put_string(c"default");
    // An absent service is a null binder: 24 bytes of flat_binder_object (type BINDER, zeros) and no object offset
    // [measured: "reply 28 bytes, 0 objects"], which the reader reports as a malformed reply (EPROTO).
    let existing = match call((binder, &**router), 0, MANAGER_GET, &get, false, CALL_TIMEOUT_MS, |c| c.binder_handle())
    {
        Ok(h) => h,
        Err(libc::EPROTO) => 0,
        Err(e) => return Err(e),
    };
    if existing != 0 {
        return Ok(false);
    }
    let handler = Arc::new(SensorManager);
    let pointer = Arc::as_ptr(&handler) as u64;
    router.add(pointer, handler);
    let mut add = HidlParcel::new();
    add.put_token(MANAGER);
    add.put_string(c"default");
    add.put_binder(pointer, pointer);
    match call((binder, &**router), 0, MANAGER_ADD, &add, false, CALL_TIMEOUT_MS, |c| c.u32().map(|v| v & 0xff != 0)) {
        Ok(true) => Ok(true),
        Ok(false) => {
            router.remove(pointer);
            Err(libc::EACCES)
        }
        Err(e) => {
            router.remove(pointer);
            Err(e)
        }
    }
}

// ---- the callback the HAL calls ---------------------------------------------------------------------------------

struct Callbacks(Arc<Shared>);

impl Handler for Callbacks {
    fn transaction(&self, tr: Incoming<'_>) {
        // Most derived first: the HAL asks for this chain to cast our object to the callback interface.
        const CHAIN: [&CStr; 2] = [CALLBACK, BASE];
        let Some(tr) = base_method(tr, &CHAIN) else { return };
        let code = tr.code();
        match code {
            CALLBACK_RESULT | CALLBACK_NOTIFY => {
                // Read to owned values, then answer, then work: the HAL's thread waits for the answer.
                let parsed = {
                    let (data, offsets) = tr.parts();
                    // SAFETY: a transaction the driver delivered: its buffers are mapped until `tr` is finished.
                    let mut c = unsafe { Cursor::new(data, offsets) };
                    let token_ok = c.token().is_some_and(|t| t == CALLBACK);
                    if !token_ok {
                        None
                    } else if code == CALLBACK_RESULT {
                        wire::read_results(&mut c).filter(|_| !c.is_bad()).map(|r| (Some(r), None))
                    } else {
                        wire::read_notify(&mut c).filter(|_| !c.is_bad()).map(|n| (None, Some(n)))
                    }
                };
                let Some((results, notes)) = parsed else {
                    cam_log!("hidl: a callback {code} could not be read");
                    tr.finish(Err(hidl::UNKNOWN_TRANSACTION));
                    return;
                };
                let mut ok = HidlParcel::new();
                ok.put_i32(0);
                tr.finish(Ok(&ok));
                if let Some(n) = notes {
                    self.0.notify(n);
                }
                if let Some(r) = results {
                    self.0.results(r);
                }
            }
            _ => tr.finish(Err(hidl::UNKNOWN_TRANSACTION)),
        }
    }
}

// ---- calls -------------------------------------------------------------------------------------------------------

/// One call: the transport status and (when the method has one) the camera `Status` checked, then `read` takes the
/// results. An errno on failure; the camera `Status` as [`status_errno`] maps it.
fn call<T>(
    (binder, handler): (&Binder, &dyn Handler),
    handle: u32,
    code: u32,
    args: &dyn Outgoing,
    has_status: bool,
    timeout_ms: i32,
    read: impl FnOnce(&mut Cursor<'_>) -> Option<T>,
) -> Result<T, i32> {
    let started = std::time::Instant::now();
    let reply = binder.transact_within(handle, code, args, handler, timeout_ms).map_err(|e| {
        cam_log!(
            "hidl: call {code} on handle {handle}: transport error {e} after {} ms",
            started.elapsed().as_millis()
        );
        (-e).max(1)
    })?;
    if let Some(s) = reply.status_code() {
        cam_log!("hidl: call {code} on handle {handle}: status-only reply {s}");
        return Err(if s < 0 { -s } else { libc::EIO });
    }
    let (data, offsets) = reply.parts();
    let dump = |why: &str| {
        let head: Vec<String> = data.iter().take(48).map(|b| format!("{b:02x}")).collect();
        cam_log!(
            "hidl: call {code} on handle {handle}: {why} (reply {} bytes, {} objects: {})",
            data.len(),
            offsets.len() / 8,
            head.join("")
        );
    };
    // SAFETY: the delivered reply, mapped until `reply` drops.
    let mut c = unsafe { Cursor::new(data, offsets) };
    if c.i32() != Some(0) {
        dump("the reply's transport status is not 0");
        return Err(libc::EPROTO);
    }
    if has_status {
        let Some(status) = c.i32() else {
            dump("no camera Status");
            return Err(libc::EPROTO);
        };
        if status != 0 {
            cam_log!("hidl: call {code} on handle {handle}: camera Status {status}");
            return Err(status_errno(status));
        }
    }
    let value = read(&mut c);
    if c.is_bad() || value.is_none() {
        dump("the results could not be read");
        return Err(libc::EPROTO);
    }
    value.ok_or(libc::EPROTO)
}

fn args(token: &CStr) -> Wire {
    let mut w = Wire::new();
    w.token(token);
    w
}

// ---- the session -------------------------------------------------------------------------------------------------

pub(super) struct Session {
    binder: Arc<Binder>,
    router: Arc<Router>,
    session: u32,
    shared: Arc<Shared>,
    /// The pointer our device callback is served under.
    callback: u64,
    submitter: Option<JoinHandle<()>>,
}

pub(super) struct CapturePlan {
    pub size: (i32, i32),
    pub fps: [i32; 2],
    pub still: Option<(i32, i32)>,
    pub raw: Option<RawPlan>,
}

impl Session {
    /// Opens `device` (the camera's `ICameraDevice` handle) and streams `width` x `height` into `sink`.
    pub(super) fn start(
        binder: &Arc<Binder>,
        router: &Arc<Router>,
        device: u32,
        camera: &CamInfo,
        CapturePlan { size: (width, height), fps, still, raw }: CapturePlan,
        sink: Arc<dyn FrameSink>,
        backoff: &mut StartBackoff,
    ) -> Result<Session, i32> {
        if let Some(wait) = backoff.check(std::time::Instant::now()) {
            cam_log!(
                "hidl: camera {}: start throttled for {} ms after consecutive HAL failures",
                camera.id,
                wait.as_millis()
            );
            return Err(libc::EAGAIN);
        }
        let shared = Arc::new(Shared { state: Mutex::new(State::new()), wake: Condvar::new() });
        {
            let mut st = shared.lock();
            (st.width, st.height) = (width as usize, height as usize);
            st.active_id = camera.id.clone();
            st.sink = Some(sink);
        }
        let handler = Arc::new(Callbacks(Arc::clone(&shared)));
        let callback = Arc::as_ptr(&shared) as u64;
        router.add(callback, handler);
        let mut me = Session {
            binder: Arc::clone(binder),
            router: Arc::clone(router),
            session: 0,
            shared,
            callback,
            submitter: None,
        };
        match me.open(device, camera, (width, height), fps, still, raw) {
            Ok(()) => {
                backoff.reset();
                Ok(me)
            }
            Err(e) => {
                cam_log!("hidl: camera {}: start failed ({e})", camera.id);
                flush_stderr();
                if e != libc::EOPNOTSUPP {
                    let (n, wait) = backoff.fail(std::time::Instant::now());
                    cam_log!(
                        "hidl: camera {}: start failed ({n} in a row; next retry allowed after {} ms)",
                        camera.id,
                        wait.as_millis()
                    );
                }
                me.stop();
                Err(e)
            }
        }
    }

    fn call<T>(
        &self,
        handle: u32,
        code: u32,
        args: &Wire,
        has_status: bool,
        read: impl FnOnce(&mut Cursor<'_>) -> Option<T>,
    ) -> Result<T, i32> {
        // configureStreams powers the sensor up: give it far longer than an ordinary call
        let limit = if code == SESSION_CONFIGURE && handle == self.session { 40_000 } else { CALL_TIMEOUT_MS };
        let r = call((&self.binder, &*self.router), handle, code, args, has_status, limit, read);
        if limit > CALL_TIMEOUT_MS {
            cam_log!("hidl: call {code} answered in the long wait: {}", if r.is_ok() { "ok" } else { "failed" });
        }
        r
    }

    fn open(
        &mut self,
        device: u32,
        camera: &CamInfo,
        size: (i32, i32),
        fps: [i32; 2],
        still: Option<(i32, i32)>,
        raw: Option<RawPlan>,
    ) -> Result<(), i32> {
        let (width, height) = size;
        cam_log!("hidl: opening cam {} {width}x{height}@{}-{}", camera.id, fps[0], fps[1]);
        flush_stderr();
        // open(ICameraDeviceCallback) generates (Status, ICameraDeviceSession)
        let mut a = args(DEVICE);
        a.put_binder(self.callback, self.callback);
        // Our own reference is taken while the reply still holds its: the driver drops that one with the reply.
        let binder = Arc::clone(&self.binder);
        let handle = self.call(device, DEVICE_OPEN, &a, true, |c| {
            let h = c.binder_handle().filter(|&h| h != 0)?;
            binder.acquire(h).ok()?;
            Some(h)
        })?;
        self.session = handle;
        // The result queue: the HAL writes the results' metadata there first.
        if std::env::var("ONEIOS_CAMERA_RESULT_FMQ").as_deref() != Ok("0") {
            let queue = self.call(handle, SESSION_RESULT_QUEUE, &args(SESSION), false, |c| {
                let (grants, fds, quantum, flags) = wire::read_queue_descriptor(c)?;
                if quantum != 1 || flags != 1 {
                    return None;
                }
                let raw: Vec<(usize, usize, usize)> =
                    grants.iter().map(|g| (g.fd_index as usize, g.offset as usize, g.extent as usize)).collect();
                let files: Vec<File> = fds.into_iter().map(File::from).collect();
                ResultQueue::from_parts(&raw, files)
            });
            if let Err(e) = &queue {
                cam_log!("hidl: getCaptureResultMetadataQueue failed ({e})");
            }
            let queue = queue.ok();
            if queue.is_none() {
                cam_log!("hidl: no usable result queue, using inline results");
            }
            self.shared.lock().queue = queue;
        }
        // The preview template, with our frame rate.
        let mut a = args(SESSION);
        a.put_i32(TEMPLATE_PREVIEW);
        let mut settings =
            self.call(handle, SESSION_DEFAULT_SETTINGS, &a, true, wire::read_bytes).inspect_err(|e| {
                cam_log!("hidl: constructDefaultRequestSettings failed ({e})");
            })?;
        if settings.len() < 48 {
            cam_log!("hidl: constructDefaultRequestSettings gave {} bytes", settings.len());
            return Err(libc::EIO);
        }
        if set_i32(&mut settings, CAM_TAG_AE_TARGET_FPS_RANGE, &fps).is_err() {
            cam_log!("hidl: the preview template has no frame rate range: the camera's own rate is used");
        }
        {
            let mut st = self.shared.lock();
            st.caps = ControlCaps::from_cam_info(camera, width, height);
            st.base_settings = settings.clone();
            st.settings =
                build_control_settings_with_caps(&st.base_settings, &st.controls, st.torch_level, &st.caps, false)
                    .unwrap_or(settings);
        }
        // configureStreams: the preview, and when a still size was asked for a second YUV output beside it (the size
        // asked, then smaller ones of the camera's ladder, then none). JFIF first (what every phone-proven
        // configuration used), then UNKNOWN.
        // A RAW16 still first when the guest asked for one and this lens is calibrated for it (Camera3 wants
        // HAL_DATASPACE_ARBITRARY for raw); anything that goes wrong falls through to the YUV ladder below.
        let mut raw_buffers: Vec<Buf> = Vec::new();
        let mut raw_configured = None;
        if let (Some((sw, sh)), true) = (still, raw.is_some()) {
            if raw::eligible(camera, (sw, sh)) {
                for dataspace in [DATASPACE_JFIF, DATASPACE_UNKNOWN] {
                    let mut a = args(SESSION);
                    let streams = [
                        StreamConfig {
                            id: STREAM_ID,
                            width: width as u32,
                            height: height as u32,
                            format: FORMAT_YCBCR_420_888,
                            usage: USAGE_CPU_READ_OFTEN,
                            data_space: dataspace,
                            rotation: 0,
                        },
                        StreamConfig {
                            id: STILL_STREAM_ID,
                            width: sw as u32,
                            height: sh as u32,
                            format: raw::RAW16,
                            usage: USAGE_CPU_READ_OFTEN,
                            data_space: 1,
                            rotation: 0,
                        },
                    ];
                    wire::configure_streams(&mut a, &streams, 0);
                    match self.call(handle, SESSION_CONFIGURE, &a, true, wire::read_hal_streams) {
                        Ok(answer) => {
                            let Some(hal) = answer.iter().find(|s| s.id == STILL_STREAM_ID).copied() else { break };
                            let count = (hal.max_buffers.max(1) as usize).min(STILL_BUFFERS);
                            match allocate_as(sw, sh, hal, count, Some(raw::RAW16 as u32)) {
                                Ok(mut more) if raw_buffers_usable(&more, sw, sh) => {
                                    for b in &mut more {
                                        b.stream = STILL_STREAM_ID;
                                    }
                                    raw_buffers = more;
                                    raw_configured = Some((answer, Some((sw, sh))));
                                    cam_log!(
                                        "hidl: camera {}: RAW16 still {sw}x{sh} beside the {width}x{height} preview",
                                        camera.id
                                    );
                                }
                                Ok(more) => {
                                    for b in more {
                                        // SAFETY: allocated here and given to no one.
                                        unsafe { AHardwareBuffer_release(b.buffer) };
                                    }
                                    cam_log!(
                                        "hidl: camera {}: RAW16 buffers are not CPU-readable single planes: YUV still",
                                        camera.id
                                    );
                                }
                                Err(why) => {
                                    cam_log!("hidl: camera {}: RAW16 allocation failed ({why}): YUV still", camera.id)
                                }
                            }
                            break;
                        }
                        Err(e) if matches!(e, libc::EINVAL | libc::EOPNOTSUPP | libc::ENOSYS) => {
                            cam_log!(
                                "hidl: camera {}: RAW16 still {sw}x{sh} refused (dataspace {dataspace:#x}: {e})",
                                camera.id
                            );
                        }
                        Err(e) => return Err(e),
                    }
                }
            } else {
                cam_log!("hidl: camera {}: no calibrated RAW16 at {sw}x{sh}: YUV still", camera.id);
            }
        }
        let mut candidates: Vec<Option<(i32, i32)>> = Vec::new();
        if raw_configured.is_none() {
            if let Some((sw, sh)) = still {
                candidates.push(Some((sw, sh)));
                candidates.extend(camera.fallback_still_sizes(sw, sh, width, height).into_iter().map(Some));
            }
            candidates.push(None);
        }
        let mut configured = raw_configured;
        'ladder: for candidate in candidates {
            for dataspace in [DATASPACE_JFIF, DATASPACE_UNKNOWN] {
                let mut a = args(SESSION);
                let mut streams = vec![StreamConfig {
                    id: STREAM_ID,
                    width: width as u32,
                    height: height as u32,
                    format: FORMAT_YCBCR_420_888,
                    usage: USAGE_CPU_READ_OFTEN,
                    data_space: dataspace,
                    rotation: 0,
                }];
                if let Some((sw, sh)) = candidate {
                    streams.push(StreamConfig {
                        id: STILL_STREAM_ID,
                        width: sw as u32,
                        height: sh as u32,
                        format: FORMAT_YCBCR_420_888,
                        usage: USAGE_CPU_READ_OFTEN,
                        data_space: dataspace,
                        rotation: 0,
                    });
                }
                wire::configure_streams(&mut a, &streams, 0);
                match self.call(handle, SESSION_CONFIGURE, &a, true, wire::read_hal_streams) {
                    Ok(answer) => {
                        configured = Some((answer, candidate));
                        break 'ladder;
                    }
                    Err(e) if matches!(e, libc::EINVAL | libc::EOPNOTSUPP | libc::ENOSYS) => {
                        cam_log!(
                            "hidl: camera {}: configureStreams refused {width}x{height}{} (dataspace {dataspace:#x}: {e})",
                            camera.id,
                            candidate.map_or(String::new(), |(w, h)| format!(" with a {w}x{h} still"))
                        );
                    }
                    Err(e) => return Err(e),
                }
            }
        }
        let Some((answer, candidate)) = configured else { return Err(libc::EOPNOTSUPP) };
        if let (Some((sw, sh)), Some(asked)) = (candidate, still) {
            if (sw, sh) != asked {
                cam_log!("hidl: camera {}: still stream stepped down {}x{} -> {sw}x{sh}", camera.id, asked.0, asked.1);
            }
        } else if still.is_some() {
            cam_log!("hidl: camera {}: configureStreams refused every still size: preview alone", camera.id);
        }
        let still_hal = candidate.and_then(|size| answer.iter().find(|s| s.id == STILL_STREAM_ID).map(|h| (*h, size)));
        let Some(hal) = answer.into_iter().find(|s| s.id == STREAM_ID) else { return Err(libc::EOPNOTSUPP) };
        let max_inflight = inflight_cap(hal.max_buffers);
        cam_log!(
            "hidl: configured cam {} {width}x{height} fmt={:#x} usage={:#x}/{:#x} max_buf={}",
            camera.id,
            hal.override_format,
            hal.producer_usage,
            hal.consumer_usage,
            hal.max_buffers
        );
        flush_stderr();
        // Allocated outside the lock: gralloc binder calls never block the HAL's callbacks.
        let mut buffers = allocate(width, height, hal, max_inflight + 1).map_err(|_| libc::ENOMEM)?;
        cam_log!("hidl: allocated {} buffers for cam {}", buffers.len(), camera.id);
        let mut still_size = None;
        let is_raw = !raw_buffers.is_empty();
        if is_raw {
            let (sw, sh) = candidate.unwrap_or((0, 0));
            cam_log!("hidl: allocated {} RAW16 still buffers {sw}x{sh} for cam {}", raw_buffers.len(), camera.id);
            buffers.append(&mut raw_buffers);
            still_size = Some((sw as usize, sh as usize));
        } else if let Some((still_hal, (sw, sh))) = still_hal {
            let count = (still_hal.max_buffers.max(1) as usize).min(STILL_BUFFERS);
            match allocate(sw, sh, still_hal, count) {
                Ok(mut more) => {
                    for b in &mut more {
                        b.stream = STILL_STREAM_ID;
                    }
                    cam_log!("hidl: allocated {} still buffers {sw}x{sh} for cam {}", more.len(), camera.id);
                    buffers.append(&mut more);
                    still_size = Some((sw as usize, sh as usize));
                }
                // The HAL is configured with the stream: it just never gets a request for it.
                Err(why) => cam_log!("hidl: no still buffers ({why}): preview alone"),
            }
        }
        // The still's request template (the photo's processing intent).
        let still_settings = if still_size.is_some() {
            let mut a = args(SESSION);
            a.put_i32(TEMPLATE_STILL_CAPTURE);
            self.call(handle, SESSION_DEFAULT_SETTINGS, &a, true, wire::read_bytes).unwrap_or_else(|e| {
                cam_log!("hidl: constructDefaultRequestSettings(STILL_CAPTURE) failed ({e}): the preview's is used");
                Vec::new()
            })
        } else {
            Vec::new()
        };
        // RAW_SENSOR bypasses the processed pipeline: switch off the optional passes the lens allows, never the 3A.
        let (still_settings, raw_sensor) = match raw.filter(|_| is_raw) {
            Some(plan) => {
                let base = if still_settings.is_empty() {
                    self.shared.lock().base_settings.clone()
                } else {
                    still_settings.clone()
                };
                let unprocessed = raw::unprocessed(&base, camera, plan.parent.as_ref()).unwrap_or(still_settings);
                (unprocessed, Some(raw::Sensor::new(plan.calibration)))
            }
            None => (still_settings, None),
        };
        flush_stderr();
        {
            let mut st = self.shared.lock();
            st.raw_sensor = raw_sensor;
            st.max_inflight = max_inflight;
            st.buffers = buffers;
            st.still = still_size;
            st.still_settings = still_settings;
            (st.running, st.submitting) = (true, true);
        }
        let ctx = Submit {
            binder: Arc::clone(&self.binder),
            router: Arc::clone(&self.router),
            shared: Arc::clone(&self.shared),
            session: handle,
        };
        match std::thread::Builder::new().name("camera-hidl".into()).spawn(move || ctx.run()) {
            Ok(t) => {
                self.submitter = Some(t);
                Ok(())
            }
            Err(_) => Err(libc::EAGAIN),
        }
    }

    /// Ends the stream: no frame is handed on after this returns, the HAL's session is closed and our buffers freed.
    pub(super) fn stop(&mut self) {
        {
            let mut st = self.shared.lock();
            (st.running, st.submitting) = (false, false);
            self.shared.wake.notify_all();
        }
        if let Some(t) = self.submitter.take() {
            let _ = t.join();
        }
        self.shared.lock().sink = None;
        if self.session != 0 {
            let session = std::mem::replace(&mut self.session, 0);
            // flush, then close: returns when the HAL holds nothing of ours
            let _ = self.call(session, SESSION_FLUSH, &args(SESSION), true, |_| Some(()));
            let _ = self.call(session, SESSION_CLOSE, &args(SESSION), false, |_| Some(()));
            self.binder.release(session);
        }
        self.router.remove(self.callback);
        let mut st = self.shared.lock();
        st.queue = None;
        while st.copying > 0 {
            st = self.shared.wake.wait(st).unwrap_or_else(PoisonError::into_inner);
        }
        for b in st.buffers.drain(..) {
            // SAFETY: our buffer, released once, the HAL's session closed.
            unsafe { AHardwareBuffer_release(b.buffer) };
        }
        st.inflight = 0;
        let flushed = std::mem::take(&mut st.flushed);
        drop(st);
        if flushed != 0 {
            cam_log!("hidl: {flushed} flush notifications for in-flight requests at stop (normal)");
        }
    }

    /// The still output stream's size while streaming (None: preview only).
    pub(super) fn still_size(&self) -> Option<(i32, i32)> {
        let st = self.shared.lock();
        st.running.then(|| st.still.map(|(w, h)| (w as i32, h as i32))).flatten()
    }

    /// A shutter press: the picture comes to the sink's `still` once the exposure and focus settle.
    pub(super) fn request_still(&self, bias_milli: i32, tag: u32) -> Result<(), i32> {
        let mut st = self.shared.lock();
        if !st.running || st.still.is_none() {
            return Err(libc::ENOSYS);
        }
        st.stills.ask(bias_milli, tag);
        self.shared.wake.notify_all();
        Ok(())
    }

    /// The torch through the capture request's flash mode: false when this camera does not stream.
    pub(super) fn set_torch_level(&self, id: &str, level: u32) -> bool {
        let mut st = self.shared.lock();
        if !st.running || st.active_id != id || st.base_settings.is_empty() {
            return false;
        }
        st.torch_level = level;
        let Some(patched) =
            build_control_settings_with_caps(&st.base_settings, &st.effective_controls(), level, &st.caps, false)
        else {
            return false;
        };
        st.settings = patched;
        let next = st.next_frame;
        st.stills.meter_from(next);
        self.shared.wake.notify_all();
        cam_log!("hidl: camera {id} torch {level}/1000 via capture request");
        true
    }

    pub(super) fn set_control(&self, control: CameraControl) -> Result<(), i32> {
        let mut st = self.shared.lock();
        let mut updated = st.controls;
        st.caps.apply_control(&mut updated, control);
        if updated == st.controls && !matches!(control, CameraControl::AfTrigger(_) | CameraControl::Reset) {
            return Ok(());
        }
        let force_idle = matches!(control, CameraControl::AfTrigger(0) | CameraControl::Reset);
        if st.running && !st.base_settings.is_empty() {
            let mut locked = st.locked;
            locked.capture_locks(&st.ae, &st.controls, &updated);
            let effective = st.caps.exposure_settings(locked.manual_defaults(updated));
            if let Some(patched) =
                build_control_settings_with_caps(&st.base_settings, &effective, st.torch_level, &st.caps, force_idle)
            {
                st.controls = updated;
                st.locked = locked;
                st.pending_af_idle_reset = updated.af_trigger != 0;
                st.settings = patched;
                st.ctrl_feedback_from = Some(st.next_frame);
                let next = st.next_frame;
                st.stills.meter_from(next);
                cam_log!("hidl: ctrl cam {} {control:?}", st.active_id);
                self.shared.wake.notify_all();
                return Ok(());
            }
            return Err(libc::EINVAL);
        }
        st.controls = updated;
        Ok(())
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.stop();
    }
}

/// The request thread's context.
/// Requests the preview keeps out at once by default. Measured on the S22 Ultra's front camera at 1080p30 [measured]:
/// 4 requests hold 29.8 fps, 3 drop to 22 fps, 2 to 14.5, so the pipeline is 4 deep; the HAL offers 8. Shutter to ring
/// is 86 to 88 ms at 4, 5 and 8 alike, so depth does not change the picture's age, but every request beyond the
/// pipeline is a frame time (33 ms) that a zoom, focus, exposure or torch change waits behind before it reaches the
/// sensor. One spare over the minimum.
const PREVIEW_INFLIGHT: usize = 5;

/// How many preview requests may be out at once: [`PREVIEW_INFLIGHT`] or what the HAL allows when that is lower, or
/// `ONEIOS_CAMERA_INFLIGHT` (1..) when that is lower still. `preview_latency` and camctl's `latency:` line measure what
/// a value gives.
fn inflight_cap(hal_max: u32) -> usize {
    let hal = (hal_max.max(1) as usize).min(MAX_BUFFERS - 1).min(PREVIEW_INFLIGHT);
    // A file beside the other test files does the same for `phone camera-capture`, which cannot pass an environment.
    let asked = std::env::var("ONEIOS_CAMERA_INFLIGHT")
        .ok()
        .or_else(|| std::fs::read_to_string("/data/local/tmp/oneios-camera-inflight").ok());
    match asked.and_then(|v| v.trim().parse::<usize>().ok()) {
        Some(n) if n >= 1 => n.min(hal),
        _ => hal,
    }
}

/// Shutter-to-ring delay of the preview frames, logged every [`preview_latency::EVERY`] frames: average, worst and
/// the frame rate that window had. The sensor's timestamps are `CLOCK_BOOTTIME`.
mod preview_latency {
    use crate::cam_log;
    use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
    pub const EVERY: u64 = 90;
    static COUNT: AtomicU64 = AtomicU64::new(0);
    static SUM_US: AtomicU64 = AtomicU64::new(0);
    static MAX_US: AtomicU64 = AtomicU64::new(0);
    static FIRST_NS: AtomicU64 = AtomicU64::new(0);

    pub fn note(shutter: u64) {
        let now = crate::util::boottime_ns();
        if shutter == 0 || now < shutter || now - shutter > 2_000_000_000 {
            return;
        }
        let us = (now - shutter) / 1000;
        let n = COUNT.fetch_add(1, Relaxed) + 1;
        if n == 1 {
            FIRST_NS.store(now, Relaxed);
        }
        SUM_US.fetch_add(us, Relaxed);
        MAX_US.fetch_max(us, Relaxed);
        if n >= EVERY {
            let sum = SUM_US.swap(0, Relaxed);
            let max = MAX_US.swap(0, Relaxed);
            let span = now.saturating_sub(FIRST_NS.swap(now, Relaxed)).max(1);
            COUNT.store(0, Relaxed);
            let fps = (n - 1) as f64 * 1e9 / span as f64;
            cam_log!(
                "hidl: preview latency (shutter to ring) avg {:.1} ms, worst {:.1} ms, {:.1} fps over {n} frames",
                sum as f64 / n as f64 / 1000.0,
                max as f64 / 1000.0,
                fps
            );
            super::flush_stderr();
        }
    }
}

struct Submit {
    binder: Arc<Binder>,
    router: Arc<Router>,
    shared: Arc<Shared>,
    session: u32,
}

impl Submit {
    /// A request per free buffer while fewer than `max_inflight` are out.
    fn run(self) {
        let shared = &self.shared;
        let mut st = shared.lock();
        while st.submitting {
            let free = st.buffers.iter().position(|b| !b.held && b.stream == STREAM_ID);
            let Some(index) = free.filter(|_| st.inflight < st.max_inflight) else {
                st = shared.wake.wait_timeout(st, Duration::from_secs(1)).unwrap_or_else(PoisonError::into_inner).0;
                continue;
            };
            let frame = st.next_frame;
            st.next_frame += 1;
            st.inflight += 1;
            let still_req = st.take_still(frame);
            // The settings go with the first request and whenever the controls or the torch change (empty: as the
            // request before). A one-shot AF trigger queues an IDLE reset for the very next request. A photo's go
            // with its request alone, and the preview's come back with the next one.
            let mut settings = std::mem::take(&mut st.settings);
            if let Some((bias_milli, _)) = still_req {
                if let Some((photo, restore)) = still_and_restore(
                    &st.base_settings,
                    &st.still_settings,
                    st.effective_controls(),
                    st.torch_level,
                    &st.caps,
                    bias_milli,
                ) {
                    settings = photo;
                    st.settings = restore;
                }
            }
            if st.pending_af_idle_reset && !settings.is_empty() {
                st.pending_af_idle_reset = false;
                st.controls.af_trigger = 0;
                if let Some(idle) = build_control_settings_with_caps(
                    &st.base_settings,
                    &st.effective_controls(),
                    st.torch_level,
                    &st.caps,
                    true,
                ) {
                    st.settings = idle;
                }
            }
            st.buffers[index].held = true;
            st.carrying[(frame % 64) as usize] = (frame, index);
            let first = !st.buffers[index].sent;
            let buffer = st.buffers[index].buffer;
            let still_index = still_req.and_then(|_| {
                let i = st.buffers.iter().position(|b| !b.held && b.stream == STILL_STREAM_ID)?;
                st.buffers[i].held = true;
                st.carrying_still[(frame % 64) as usize] = (frame, i);
                Some((i, !st.buffers[i].sent, st.buffers[i].buffer))
            });
            drop(st);
            let handle = if first { native_handle_of(buffer) } else { None };
            let mut outputs = vec![OutputBuffer { stream: STREAM_ID, id: index as u64 + 1, handle }];
            if let Some((i, first_trip, still_buffer)) = still_index {
                let handle = if first_trip { native_handle_of(still_buffer) } else { None };
                outputs.push(OutputBuffer { stream: STILL_STREAM_ID, id: i as u64 + 1, handle });
                if crate::util::verbose() != 0 {
                    cam_log!("hidl: still request frame {frame} (preview buffer {index}, still buffer {i})");
                }
            }
            let request = Request { frame, settings, outputs };
            let mut a = args(SESSION);
            wire::process_capture_requests(&mut a, &[request], &[]);
            let sent =
                call((&self.binder, &*self.router), self.session, SESSION_PROCESS, &a, true, CALL_TIMEOUT_MS, |c| {
                    c.u32()
                });
            st = shared.lock();
            match sent {
                Ok(_) => {
                    st.buffers[index].sent = true;
                    if let Some((i, _, _)) = still_index {
                        st.buffers[i].sent = true;
                    }
                }
                Err(e) => {
                    cam_log!("hidl: processCaptureRequest frame {frame} failed ({e})");
                    flush_stderr();
                    if st.inflight > 0 {
                        st.inflight -= 1;
                    }
                    st.buffers[index].held = false;
                    if let Some((i, _, _)) = still_index {
                        st.buffers[i].held = false;
                        st.stills.unsent(frame);
                    }
                    st.submitting = false;
                    shared.stream_error(st, libc::EIO);
                    return;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn callback_tokens_name_the_3_2_interface() {
        assert_eq!(CALLBACK.to_bytes(), b"android.hardware.camera.device@3.2::ICameraDeviceCallback");
        assert_eq!(SESSION.to_bytes(), b"android.hardware.camera.device@3.2::ICameraDeviceSession");
    }
}
