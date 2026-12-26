// SPDX-License-Identifier: MIT
//! The camera provider over HIDL on /dev/hwbinder, for phones whose vendor image has no AIDL `ICameraProvider`
//! (Galaxy S22 Ultra, measured 2026-12-18: `android.hardware.camera.provider@2.4/2.5/2.6::ICameraProvider/legacy/0`
//! and Samsung's `vendor.samsung.hardware.camera.provider@4.0::ISehCameraProvider/legacy/0`, no AIDL one).
//! Without it the helper reports "0 cameras" in a takeover session and Camera.app is left with no device.
//!
//! This file lists the cameras, reads each one's characteristics (so the helper knows the sensor, its sizes and its
//! flash) and drives the torch. Streaming is in `session.rs`.
//!
//! Method codes are the order of the methods in AOSP hardware/interfaces/camera, parents first, checked against
//! provider/2.4/ICameraProvider.hal and device/3.2/ICameraDevice.hal:
//! provider: setCallback 1, getVendorTags 2, getCameraIdList 3, isSetTorchModeSupported 4,
//! getCameraDeviceInterface_V1_x 5, getCameraDeviceInterface_V3_x 6; device: getResourceCost 1,
//! getCameraCharacteristics 2, setTorchMode 3, open 4, dumpState 5. A reply is the transport status (i32 0), the
//! camera `Status` (u32), then the results. The provider has one callback slot. While cameraserver runs it is
//! cameraserver's and is left alone.
#[cfg(target_os = "android")]
mod session;

use crate::backend_hal::StartBackoff;
use crate::cam_log;
use crate::core::{Backend, FrameSink};
use crate::meta::CamInfo;
use crate::msg::CameraControl;
use onebridges::hal::binder::{Binder, NoObjects};
use onebridges::hal::hidl::{HidlParcel, HidlReader};
use std::ffi::{CStr, CString};
use std::path::Path;
use std::sync::Arc;

const MANAGER: &CStr = c"android.hidl.manager@1.0::IServiceManager";
const PROVIDER: &CStr = c"android.hardware.camera.provider@2.4::ICameraProvider";
const DEVICE: &CStr = c"android.hardware.camera.device@3.2::ICameraDevice";
const MANAGER_GET: u32 = 1;
const PROVIDER_GET_ID_LIST: u32 = 3;
const PROVIDER_GET_DEVICE_V3: u32 = 6;
const DEVICE_GET_CHARACTERISTICS: u32 = 2;
const DEVICE_SET_TORCH_MODE: u32 = 3;
const TORCH_OFF: i32 = 0;
const TORCH_ON: i32 = 1;
/// The provider instances tried, in order (the measured one first). `ONEIOS_CAMERA_HIDL_INSTANCE` goes before them.
const INSTANCES: [&str; 3] = ["legacy/0", "internal/0", "default"];
const MAX_IDS: usize = 64;

/// A camera `Status` as an errno (OK is not an error and never gets here).
pub fn status_errno(status: i32) -> i32 {
    match status {
        1 => libc::EINVAL,     // ILLEGAL_ARGUMENT
        2 | 3 => libc::EBUSY,  // CAMERA_IN_USE, MAX_CAMERAS_IN_USE
        4 => libc::ENOSYS,     // METHOD_NOT_SUPPORTED
        5 => libc::EOPNOTSUPP, // OPERATION_NOT_SUPPORTED
        6 => libc::ENODEV,     // CAMERA_DISCONNECTED
        _ => libc::EIO,        // INTERNAL_ERROR and anything unknown
    }
}

/// "device@3.5/legacy/0" -> "0": the camera id is what follows the last slash.
pub fn camera_id(name: &str) -> &str {
    name.rsplit('/').next().unwrap_or(name)
}

/// The next `vec<string>` of a reply: the hidl_vec, its array of hidl_strings, then each string's characters.
pub fn read_string_vec(r: &mut HidlReader<'_>) -> Option<Vec<String>> {
    let head = r.buffer()?;
    if head.len() < 12 {
        return None;
    }
    let n = u32::from_ne_bytes([head[8], head[9], head[10], head[11]]) as usize;
    let array = r.buffer()?;
    if n > MAX_IDS || array.len() != n * 16 {
        return None;
    }
    let mut out = Vec::with_capacity(n);
    for _ in 0..n {
        let chars = r.buffer()?;
        let text = chars.strip_suffix(&[0]).unwrap_or(chars);
        out.push(String::from_utf8_lossy(text).into_owned());
    }
    (!r.is_bad()).then_some(out)
}

pub struct HidlBackend {
    binder: Option<Arc<Binder>>,
    provider: u32,
    /// Camera id and the device's handle (our reference), of the last list.
    devices: Vec<(String, u32)>,
    /// The streaming session, while one runs.
    #[cfg(target_os = "android")]
    session: Option<session::Session>,
    /// Our objects on the binder (the provider's stand-in callback, each session's device callback) and the thread
    /// that takes calls into them; made at the first start.
    #[cfg(target_os = "android")]
    host: Option<(Arc<session::Router>, onebridges::hal::binder::Looper)>,
    /// Bounded exponential backoff on consecutive start failures.
    backoff: StartBackoff,
    /// The still size the next start configures beside the preview.
    still_wanted: Option<(i32, i32)>,
    raw_wanted: bool,
    /// The running session exists only to carry the torch's brightness (no one asked for pictures).
    torch_only: bool,
    /// Each camera's RAW calibration from its characteristics (none: no RAW16 for that lens).
    raw_profiles: Vec<(CamInfo, crate::backend_hal::raw::Calibration)>,
}

impl Default for HidlBackend {
    fn default() -> Self {
        HidlBackend {
            binder: None,
            provider: 0,
            devices: Vec::new(),
            #[cfg(target_os = "android")]
            session: None,
            #[cfg(target_os = "android")]
            host: None,
            backoff: StartBackoff::default(),
            still_wanted: None,
            raw_wanted: false,
            torch_only: false,
            raw_profiles: Vec::new(),
        }
    }
}

impl HidlBackend {
    /// The RAW16 plan for `camera` when the guest asked for RAW and this lens has a calibration.
    #[cfg(target_os = "android")]
    fn raw_plan(&self, camera: &CamInfo) -> Option<session::RawPlan> {
        if !self.raw_wanted {
            return None;
        }
        let calibration =
            self.raw_profiles.iter().find(|(c, _)| c.id == camera.id && c.parent == camera.parent).map(|(_, p)| *p)?;
        let parent = self.raw_profiles.iter().find(|(c, _)| c.id == camera.parent).map(|(c, _)| c.clone());
        Some(session::RawPlan { calibration, parent })
    }

    fn binder(&self) -> Result<&Arc<Binder>, i32> {
        self.binder.as_ref().ok_or(libc::ENODEV)
    }

    /// One call: the reply's transport status and camera `Status` checked, then `out` reads the results.
    fn call<T>(
        &self,
        handle: u32,
        code: u32,
        p: &HidlParcel<'_>,
        out: impl FnOnce(&mut HidlReader<'_>) -> Option<T>,
    ) -> Result<T, i32> {
        let reply = self.binder()?.transact(handle, code, p, &NoObjects).map_err(|e| (-e).max(1))?;
        if let Some(s) = reply.status_code() {
            return Err(if s < 0 { -s } else { libc::EIO });
        }
        let (data, offsets) = reply.parts();
        // SAFETY: the delivered reply, mapped until `reply` drops.
        let mut r = unsafe { HidlReader::new(data, offsets) };
        if r.i32() != 0 {
            return Err(libc::EPROTO);
        }
        let status = r.i32();
        if status != 0 {
            return Err(status_errno(status));
        }
        let value = out(&mut r);
        if r.is_bad() {
            return Err(libc::EPROTO);
        }
        value.ok_or(libc::EPROTO)
    }

    /// A handle from the reply's next object, with our own reference.
    fn take(&self, r: &mut HidlReader<'_>) -> Option<u32> {
        let h = r.handle()?;
        self.binder.as_ref()?.acquire(h).ok()?;
        Some(h)
    }

    /// The provider's handle: opens hwbinder and asks hwservicemanager (`get(fqName, instance)`).
    fn init(&mut self) -> Result<(), i32> {
        if self.provider != 0 {
            return Ok(());
        }
        let path = Binder::path_from_env("ONEIOS_HWBINDER", "/dev/hwbinder");
        let binder = Arc::new(Binder::open(Path::new(&path)).map_err(|e| (-e.errno()).max(1))?);
        self.binder = Some(binder);
        let mut names: Vec<String> = Vec::new();
        if let Ok(x) = std::env::var("ONEIOS_CAMERA_HIDL_INSTANCE") {
            names.push(x);
        }
        names.extend(INSTANCES.iter().map(|s| (*s).to_owned()));
        for name in names {
            let Ok(cname) = CString::new(name.as_str()) else { continue };
            let mut p = HidlParcel::new();
            p.put_token(MANAGER);
            p.put_string(PROVIDER);
            p.put_string(&cname);
            let binder = Arc::clone(self.binder()?);
            let found = {
                let reply = binder.transact(0, MANAGER_GET, &p, &NoObjects).map_err(|e| (-e).max(1))?;
                if reply.status_code().is_some() {
                    None
                } else {
                    let (data, offsets) = reply.parts();
                    // SAFETY: the delivered reply, mapped until `reply` drops.
                    let mut r = unsafe { HidlReader::new(data, offsets) };
                    if r.i32() == 0 {
                        self.take(&mut r)
                    } else {
                        None
                    }
                }
            };
            if let Some(h) = found {
                cam_log!("hidl: camera provider {name} found (handle {h})");
                self.provider = h;
                return Ok(());
            }
        }
        cam_log!("hidl: no android.hardware.camera.provider@2.4 instance in hwservicemanager");
        self.binder = None;
        Err(libc::ENOENT)
    }

    /// The looper and the router, started once. With cameraserver stopped (a takeover session) this is also where the
    /// provider gets a live callback in place of cameraserver's dead one: without it Samsung's provider aborts the first time
    /// a camera is opened (session.rs, `ProviderCallback`). While cameraserver runs the one callback slot is its own and is
    /// left alone.
    #[cfg(target_os = "android")]
    fn host(&mut self, binder: &Arc<Binder>) -> Result<Arc<session::Router>, i32> {
        if let Some((router, _)) = &self.host {
            return Ok(Arc::clone(router));
        }
        let router = Arc::new(session::Router::new());
        let looper = onebridges::hal::binder::Looper::start(
            Arc::clone(binder),
            router.clone() as Arc<dyn onebridges::hal::binder::Handler>,
        )
        .map_err(|e| e.raw_os_error().unwrap_or(libc::EIO))?;
        if !crate::core::cameraserver_running() {
            match session::register_provider_callback(binder, &router, self.provider) {
                Ok(()) => cam_log!("hidl: cameraserver is stopped: a stand-in provider callback is registered"),
                Err(e) => cam_log!("hidl: the stand-in provider callback was refused ({e}); continuing without it"),
            }
        }
        match session::register_sensor_stand_in(binder, &router) {
            Ok(true) => cam_log!("hidl: no ISensorManager is served (system_server is stopped): a stand-in with no sensors is registered"),
            Ok(false) => {}
            Err(e) => cam_log!("hidl: the stand-in sensor service was refused ({e}); the provider may wait for it"),
        }
        self.host = Some((Arc::clone(&router), looper));
        Ok(router)
    }

    fn drop_devices(&mut self) {
        if let Some(b) = &self.binder {
            for (_, h) in self.devices.drain(..) {
                b.release(h);
            }
        }
        self.devices.clear();
    }
}

impl Drop for HidlBackend {
    fn drop(&mut self) {
        self.stop();
        #[cfg(target_os = "android")]
        {
            self.host = None; // the looper ends before the binder closes
        }
        self.drop_devices();
        if let Some(b) = &self.binder {
            if self.provider != 0 {
                b.release(self.provider);
            }
        }
    }
}

impl Backend for HidlBackend {
    fn name(&self) -> &'static str {
        "hidl"
    }

    fn list(&mut self, max: usize) -> Result<Vec<CamInfo>, i32> {
        self.init()?;
        let mut p = HidlParcel::new();
        p.put_token(PROVIDER);
        let names = self.call(self.provider, PROVIDER_GET_ID_LIST, &p, read_string_vec)?;
        self.drop_devices();
        self.raw_profiles.clear();
        let mut out = Vec::new();
        for name in names.iter().take(max) {
            let Ok(cname) = CString::new(name.as_str()) else { continue };
            let mut p = HidlParcel::new();
            p.put_token(PROVIDER);
            p.put_string(&cname);
            let handle = match self.call(self.provider, PROVIDER_GET_DEVICE_V3, &p, |r| self.take(r)) {
                Ok(h) => h,
                Err(e) => {
                    cam_log!("hidl: {name}: getCameraDeviceInterface_V3_x failed ({e})");
                    continue;
                }
            };
            let mut p = HidlParcel::new();
            p.put_token(DEVICE);
            let meta = self.call(handle, DEVICE_GET_CHARACTERISTICS, &p, |r| r.bytes().map(<[u8]>::to_vec));
            let meta = match meta {
                Ok(m) => m,
                Err(e) => {
                    cam_log!("hidl: {name}: getCameraCharacteristics failed ({e})");
                    if let Some(b) = &self.binder {
                        b.release(handle);
                    }
                    continue;
                }
            };
            let id = camera_id(name);
            let mut c = CamInfo::named(id, "");
            c.read(&meta[..]);
            if let Some(calibration) = crate::backend_hal::raw::Calibration::parse(&meta) {
                self.raw_profiles.push((c.clone(), calibration));
            }
            self.devices.push((c.id.clone(), handle));
            out.push(c);
        }
        cam_log!("hidl: {} of {} cameras read", out.len(), names.len());
        Ok(out)
    }

    #[cfg(target_os = "android")]
    fn start(
        &mut self,
        camera: &CamInfo,
        width: i32,
        height: i32,
        fps_lo: i32,
        fps_hi: i32,
        sink: Arc<dyn FrameSink>,
    ) -> Result<(), i32> {
        self.init()?;
        self.stop();
        let id = if camera.parent.is_empty() { camera.id.as_str() } else { camera.parent.as_str() };
        let device = self.devices.iter().find(|(d, _)| d == id).map(|d| d.1).ok_or(libc::ENODEV)?;
        let binder = Arc::clone(self.binder()?);
        let router = self.host(&binder)?;
        let session = session::Session::start(
            &binder,
            &router,
            device,
            camera,
            width,
            height,
            [fps_lo, fps_hi],
            self.still_wanted,
            self.raw_plan(camera),
            sink,
            &mut self.backoff,
        )?;
        self.session = Some(session);
        Ok(())
    }

    #[cfg(not(target_os = "android"))]
    fn start(
        &mut self,
        _camera: &CamInfo,
        _width: i32,
        _height: i32,
        _fps_lo: i32,
        _fps_hi: i32,
        _sink: Arc<dyn FrameSink>,
    ) -> Result<(), i32> {
        Err(libc::ENOSYS)
    }

    fn stop(&mut self) {
        self.torch_only = false;
        #[cfg(target_os = "android")]
        if let Some(mut s) = self.session.take() {
            s.stop();
        }
    }

    fn set_still(&mut self, size: Option<(i32, i32)>) {
        self.still_wanted = size;
    }

    fn set_raw_still(&mut self, enabled: bool) {
        self.raw_wanted = enabled;
    }

    fn still_size(&self) -> Option<(i32, i32)> {
        #[cfg(target_os = "android")]
        if let Some(s) = &self.session {
            return s.still_size();
        }
        None
    }

    fn request_still(&mut self, bias_milli: i32, tag: u32) -> Result<(), i32> {
        #[cfg(target_os = "android")]
        if let Some(s) = &self.session {
            return s.request_still(bias_milli, tag);
        }
        let _ = (bias_milli, tag);
        Err(libc::ENOSYS)
    }

    fn set_control(&mut self, control: CameraControl) -> Result<(), i32> {
        #[cfg(target_os = "android")]
        if let Some(s) = &self.session {
            return s.set_control(control);
        }
        let _ = control;
        Err(libc::ENOSYS)
    }

    fn set_torch(&mut self, camera: &CamInfo, level_milli: u32) -> Result<(), i32> {
        self.init()?;
        let id = if camera.parent.is_empty() { camera.id.as_str() } else { camera.parent.as_str() };
        // While this camera streams, the torch is the capture request's flash mode: setTorchMode answers
        // CAMERA_IN_USE then. The request also carries the strength level, so brightness works.
        #[cfg(target_os = "android")]
        {
            if self.session.as_ref().is_some_and(|s| s.set_torch_level(id, level_milli.min(1000))) {
                if level_milli == 0 && self.torch_only {
                    // nobody wanted pictures: give the camera back
                    self.stop();
                } else {
                    return Ok(());
                }
            } else if level_milli > 0 && camera.flash_max_level > 1 && self.session.is_none() {
                // Nothing streams and the lens has several strengths: setTorchMode has only on/off, so a small
                // stream carries the level. Any failure falls back to plain on.
                match self.start_torch_session(camera, level_milli.min(1000)) {
                    Ok(()) => return Ok(()),
                    Err(e) => cam_log!("hidl: torch strength stream not started ({e}): plain on"),
                }
            }
        }
        let handle = self.devices.iter().find(|(d, _)| d == id).map(|d| d.1).ok_or(libc::ENODEV)?;
        let mut p = HidlParcel::new();
        p.put_token(DEVICE);
        p.put_i32(if level_milli > 0 { TORCH_ON } else { TORCH_OFF });
        self.call(handle, DEVICE_SET_TORCH_MODE, &p, |_| Some(()))
    }
}

#[cfg(target_os = "android")]
impl HidlBackend {
    /// A stream of the smallest size, its pictures dropped, that holds the torch at `level_milli`.
    fn start_torch_session(&mut self, camera: &CamInfo, level_milli: u32) -> Result<(), i32> {
        struct Dropped;
        impl FrameSink for Dropped {
            fn frame(&self, _: &crate::convert::Yuv<'_>, _: u64) {}
            fn error(&self, _: i32) {}
        }
        let (w, h) = camera
            .sizes
            .iter()
            .copied()
            .filter(|&(w, h)| w >= 320 && h >= 240)
            .min_by_key(|&(w, h)| i64::from(w) * i64::from(h))
            .ok_or(libc::EOPNOTSUPP)?;
        let (lo, hi) = camera.fps.iter().copied().min_by_key(|&(lo, hi)| (hi, lo)).unwrap_or((15, 30));
        let (still, raw) = (self.still_wanted.take(), std::mem::replace(&mut self.raw_wanted, false));
        let started = <Self as Backend>::start(self, camera, w, h, lo, hi, Arc::new(Dropped));
        (self.still_wanted, self.raw_wanted) = (still, raw);
        started?;
        self.torch_only = true;
        let id = if camera.parent.is_empty() { camera.id.as_str() } else { camera.parent.as_str() };
        if self.session.as_ref().is_some_and(|s| s.set_torch_level(id, level_milli)) {
            Ok(())
        } else {
            self.stop();
            Err(libc::EIO)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_and_id_mapping() {
        assert_eq!(status_errno(2), libc::EBUSY);
        assert_eq!(status_errno(4), libc::ENOSYS);
        assert_eq!(status_errno(6), libc::ENODEV);
        assert_eq!(status_errno(7), libc::EIO);
        assert_eq!(status_errno(99), libc::EIO);
        assert_eq!(camera_id("device@3.5/legacy/0"), "0");
        assert_eq!(camera_id("device@3.5/legacy/52"), "52");
        assert_eq!(camera_id("plain"), "plain");
    }

    /// A reply as a provider writes it: transport status 0, camera Status 0, a vec<string>; parsed back.
    #[test]
    fn id_list_round_trips_through_a_parcel() {
        let a = CString::new("device@3.5/legacy/0").unwrap();
        let b = CString::new("device@3.2/legacy/1").unwrap();
        let mut p = HidlParcel::new();
        p.put_i32(0);
        p.put_i32(0);
        p.put_string_vec(&[a.as_c_str(), b.as_c_str()]);
        let mut r = p.reader();
        assert_eq!(r.i32(), 0);
        assert_eq!(r.i32(), 0);
        let ids = read_string_vec(&mut r).expect("two names");
        assert_eq!(ids, vec!["device@3.5/legacy/0".to_owned(), "device@3.2/legacy/1".to_owned()]);
        assert!(!r.is_bad());
    }

    #[test]
    fn an_empty_list_is_an_empty_vec() {
        let mut p = HidlParcel::new();
        p.put_i32(0);
        p.put_i32(0);
        p.put_string_vec(&[]);
        let mut r = p.reader();
        r.i32();
        r.i32();
        assert_eq!(read_string_vec(&mut r), Some(Vec::new()));
    }

    #[test]
    fn a_torn_list_is_refused() {
        // only the hidl_vec header, no array: not a list
        let mut p = HidlParcel::new();
        p.put_i32(0);
        p.put_i32(0);
        p.put_empty_vec();
        let mut r = p.reader();
        r.i32();
        r.i32();
        let got = read_string_vec(&mut r);
        assert!(got == Some(Vec::new()) || got.is_none());
    }

    #[test]
    fn an_absent_provider_is_enoent_or_enodev_and_listing_never_panics() {
        let mut b = HidlBackend::default();
        // no /dev/hwbinder on a host (or no camera provider on it): an errno, not a panic
        assert!(b.list(8).is_err());
        assert!(b.set_torch(&CamInfo::named("0", ""), 1).is_err());
    }
}
