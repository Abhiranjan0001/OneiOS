// SPDX-License-Identifier: MIT
//! Vendor stations predating the stable AIDL service. Transaction IDs follow AOSP
//! hardware/interfaces/wifi/supplicant/1.0 (inherited methods first) and 1.1.
use super::*;
use crate::hal::binder::{Binder, Handler, Incoming, Looper};
use crate::hal::hidl::{self, HidlParcel, HidlReader};
use std::ffi::{CStr, CString};
use std::path::Path;
use zeroize::Zeroizing;

const MANAGER: &CStr = c"android.hidl.manager@1.0::IServiceManager";
const SERVICE: &CStr = c"android.hardware.wifi.supplicant@1.0::ISupplicant";
const SERVICE_11: &CStr = c"android.hardware.wifi.supplicant@1.1::ISupplicant";
const IFACE: &CStr = c"android.hardware.wifi.supplicant@1.0::ISupplicantIface";
const STA: &CStr = c"android.hardware.wifi.supplicant@1.0::ISupplicantStaIface";
const NETWORK: &CStr = c"android.hardware.wifi.supplicant@1.0::ISupplicantNetwork";
const NET: &CStr = c"android.hardware.wifi.supplicant@1.0::ISupplicantStaNetwork";
const CALLBACK: &CStr = c"android.hardware.wifi.supplicant@1.0::ISupplicantStaIfaceCallback";
const BASE: &CStr = c"android.hidl.base@1.0::IBase";

fn request<'a>(descriptor: &CStr) -> HidlParcel<'a> {
    let mut p = HidlParcel::new();
    p.put_token(descriptor);
    p
}

fn event(code: u32, r: &mut HidlReader<'_>) -> Option<SupEvent> {
    let mut e = SupEvent::default();
    if code == 3 {
        e.state = r.i32();
    }
    e.bssid = r.fixed()?;
    match code {
        3 => {
            e.kind = CB_STATE_CHANGED;
            e.id = r.i32();
            r.bytes()?;
        }
        8 => {
            e.kind = CB_DISCONNECTED;
            e.local = r.i32() != 0;
            e.code = r.i32() as u32;
        }
        9 => {
            e.kind = CB_ASSOCIATION_REJECTED;
            e.code = r.i32() as u32;
            e.timed_out = r.i32() != 0;
        }
        10 => e.kind = CB_AUTHENTICATION_TIMEOUT,
        _ => return None,
    }
    (!r.is_bad()).then_some(e)
}

struct Callbacks(Arc<Shared>);
impl Handler for Callbacks {
    fn dead(&self, cookie: u64) {
        self.0.death(cookie);
    }
    fn transaction(&self, tr: Incoming<'_>) {
        if tr.target() != CALLBACK_OBJECT {
            return;
        }
        let (data, offsets) = tr.parts();
        // SAFETY: all objects are driver-delivered and read before finishing tr.
        let mut r = unsafe { HidlReader::new(data, offsets) };
        let mut reply = HidlParcel::new();
        reply.put_i32(0);
        match r.token() {
            Some(t) if t == CALLBACK && tr.one_way() => {
                if let Some(e) = event(tr.code(), &mut r) {
                    self.0.callback(&e);
                }
            }
            Some(t) if t == BASE => match tr.code() {
                hidl::INTERFACE_CHAIN => reply.put_string_vec(&[CALLBACK, BASE]),
                hidl::INTERFACE_DESCRIPTOR => reply.put_string(CALLBACK),
                hidl::GET_HASH_CHAIN => reply.put_empty_vec(),
                hidl::GET_DEBUG_INFO => reply.put_struct(&[u64::from(u32::MAX), 0, 1]),
                hidl::PING | hidl::SET_HAL_INSTRUMENTATION | hidl::NOTIFY_SYSPROPS_CHANGED => (),
                _ => return,
            },
            _ => return,
        }
        tr.finish(Ok(&reply));
    }
}

fn status(r: &mut HidlReader<'_>) -> Result<(), i32> {
    // SupplicantStatus { uint32 code; padding; hidl_string debugMessage; }
    let data = r.fixed::<24>().ok_or(-libc::EPROTO)?;
    r.skip_string_child(8)?;
    if data[..4] != [0; 4] {
        return Err(-libc::EREMOTEIO);
    }
    Ok(())
}

pub(super) struct Station {
    _looper: Looper,
    binder: Arc<Binder>,
    callbacks: Arc<Callbacks>,
    service: u32,
    iface: u32,
    added: bool,
    name: CString,
    network: Option<(u32, i32)>,
}

impl Station {
    pub(super) fn open(name: &str, shared: Arc<Shared>) -> Result<Self, i32> {
        let path = Binder::path_from_env("ONEIOS_HWBINDER", "/dev/hwbinder");
        let binder = Arc::new(Binder::open(Path::new(&path)).map_err(|e| -e.errno().abs())?);
        let callbacks = Arc::new(Callbacks(shared));
        let mut s = Self {
            _looper: Looper::start(binder.clone(), callbacks.clone()).map_err(|_| -libc::EIO)?,
            callbacks,
            binder,
            name: CString::new(name).map_err(|_| -libc::EINVAL)?,
            service: 0,
            iface: 0,
            added: false,
            network: None,
        };
        let mut p = request(MANAGER);
        p.put_string(SERVICE);
        p.put_string(c"default");
        s.service = s.handle(0, 1, &p)?;
        s.binder.watch(s.service, DEATH_COOKIE)?;
        s.iface = match s.interface(1) {
            Err(e) if e == -libc::EREMOTEIO => {
                let iface = s.interface(9)?;
                s.added = true;
                iface
            }
            other => other?,
        };
        let mut cb = request(STA);
        cb.put_binder(CALLBACK_OBJECT, CALLBACK_OBJECT);
        s.call(s.iface, 14, &cb, |_| Ok(()))?;
        s.call(s.iface, 17, &request(STA), |_| Ok(()))?;
        s.callbacks.0.lock().dead = false;
        Ok(s)
    }

    fn interface(&self, code: u32) -> Result<u32, i32> {
        let mut p = request(if code == 1 { SERVICE } else { SERVICE_11 });
        // IfaceInfo { STA = 0, padding, hidl_string name }
        p.put_struct(&[0, self.name.as_ptr() as u64, self.name.as_bytes().len() as u64]);
        p.put_embedded(self.name.as_bytes_with_nul(), 0, 8);
        if code == 10 {
            self.call(self.service, code, &p, |_| Ok(0))
        } else {
            self.handle(self.service, code, &p)
        }
    }

    fn call<T>(
        &self,
        h: u32,
        code: u32,
        p: &HidlParcel<'_>,
        read: impl FnOnce(&mut HidlReader<'_>) -> Result<T, i32>,
    ) -> Result<T, i32> {
        let reply = self.binder.transact(h, code, p, self.callbacks.as_ref())?;
        if let Some(rc) = reply.status_code() {
            return Err(if rc == 0 { -libc::EPROTO } else { rc });
        }
        let (bytes, offsets) = reply.parts();
        // SAFETY: reply owns these driver buffers until read returns.
        let mut r = unsafe { HidlReader::new(bytes, offsets) };
        if r.i32() != 0 || r.is_bad() {
            return Err(-libc::EPROTO);
        }
        if h != 0 {
            status(&mut r)?;
        }
        let value = read(&mut r)?;
        if r.is_bad() {
            return Err(-libc::EPROTO);
        }
        Ok(value)
    }

    fn handle(&self, h: u32, code: u32, p: &HidlParcel<'_>) -> Result<u32, i32> {
        self.call(h, code, p, |r| {
            let handle = r.handle().ok_or(-libc::ENOENT)?;
            self.binder.acquire(handle)?;
            Ok(handle)
        })
    }

    pub(super) fn leave(&mut self) -> Result<(), i32> {
        let Some((n, id)) = self.network.take() else { return Ok(()) };
        let rc = self.call(self.iface, 17, &request(STA), |_| Ok(()));
        let mut p = request(IFACE);
        p.put_i32(id);
        let removed = self.call(self.iface, 4, &p, |_| Ok(()));
        self.binder.release(n);
        removed.and(rc)
    }

    pub(super) fn join(&mut self, j: &OwJoin, plan: &Plan) -> Result<(), i32> {
        let km = legacy_key_mgmt(plan)?;
        let n = self.handle(self.iface, 3, &request(IFACE))?;
        let id = self.call(n, 1, &request(NETWORK), |r| Ok(r.i32())).inspect_err(|_| self.binder.release(n))?;
        self.network = Some((n, id));
        let send = |code, p: &HidlParcel<'_>| self.call(n, code, p, |_| Ok(()));
        let mut p = request(NET);
        p.put_bytes(j.ssid());
        send(5, &p)?;
        // 1.0 predates GCMP and SHA256 AKM additions. Keep its supported
        // WPA/RSN, TKIP/CCMP and PMF settings; never turn SAE or OWE into open.
        for (code, value) in [
            (8, km),
            (9, plan.proto),
            (11, plan.group & (GC_TKIP | GC_CCMP)),
            (12, plan.pairwise & (PC_TKIP | PC_CCMP)),
            (17, plan.require_pmf as u32),
            (7, plan.scan_ssid as u32),
        ] {
            if value != 0 {
                let mut p = request(NET);
                p.put_i32(value as i32);
                send(code, &p)?;
            }
        }
        if plan.psk_raw {
            let mut p = request(NET);
            p.put_buffer(j.key());
            send(14, &p)?;
        } else if plan.psk_passphrase {
            let mut key = Zeroizing::new(j.key().to_vec());
            key.push(0);
            let mut p = request(NET);
            p.put_string(CStr::from_bytes_with_nul(&key).map_err(|_| -libc::EINVAL)?);
            send(13, &p)?;
        }
        {
            let mut state = self.callbacks.0.lock();
            state.network_id = Some(id);
            state.start_selection();
            state.keyed = km != KM_NONE;
        }
        send(66, &request(NET))
    }
}

fn legacy_key_mgmt(plan: &Plan) -> Result<u32, i32> {
    match plan.key_mgmt {
        KM_NONE => Ok(KM_NONE),
        k if k == KM_WPA_PSK | KM_WPA_PSK_SHA256 => Ok(KM_WPA_PSK),
        _ => Err(-libc::EOPNOTSUPP),
    }
}

impl Drop for Station {
    fn drop(&mut self) {
        let _ = self.leave();
        if self.added {
            let _ = self.interface(10);
        }
        // The session owns its binder fd. Closing it releases service and interface.
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn callback_decodes_fixed_bssid_and_requires_complete_ssid() {
        let mut p = HidlParcel::new();
        p.put_i32(ST_COMPLETED);
        p.put_buffer(&[2, 3, 4, 5, 6, 7]);
        p.put_i32(7);
        assert!(event(3, &mut p.reader()).is_none());
        p.put_bytes(b"example");
        let e = event(3, &mut p.reader()).unwrap();
        assert_eq!(e.kind, CB_STATE_CHANGED);
        assert_eq!(e.id, 7);
        assert_eq!(e.bssid, [2, 3, 4, 5, 6, 7]);
        assert_eq!(e.state, ST_COMPLETED);
        let mut d = HidlParcel::new();
        d.put_buffer(&e.bssid);
        d.put_i32(0);
        d.put_i32(15);
        let disconnected = event(8, &mut d.reader()).unwrap();
        assert_eq!(disconnected.kind, CB_DISCONNECTED);
        assert!(!disconnected.local);
        assert_eq!(disconnected.code, 15);
    }

    #[test]
    fn status_consumes_embedded_debug_string_before_id() {
        for code in [0, 1] {
            let msg = c"";
            let mut p = HidlParcel::new();
            p.put_struct(&[code, msg.as_ptr() as u64, 0]);
            assert_eq!(status(&mut p.reader()), Err(-libc::EPROTO));
            p.put_embedded(msg.to_bytes_with_nul(), 0, 8);
            p.put_i32(42);
            let mut r = p.reader();
            assert_eq!(status(&mut r), if code == 0 { Ok(()) } else { Err(-libc::EREMOTEIO) });
            assert_eq!(r.i32(), 42);
        }
    }

    #[test]
    fn legacy_station_rejects_unsupported_security() {
        let key = |key_mgmt| legacy_key_mgmt(&Plan { key_mgmt, ..Default::default() });
        assert_eq!(key(KM_NONE), Ok(KM_NONE));
        assert_eq!(key(KM_WPA_PSK | KM_WPA_PSK_SHA256), Ok(KM_WPA_PSK));
        for km in [KM_OWE, KM_SAE, KM_WPA_PSK_SHA256] {
            assert_eq!(key(km), Err(-libc::EOPNOTSUPP));
        }
    }
}
