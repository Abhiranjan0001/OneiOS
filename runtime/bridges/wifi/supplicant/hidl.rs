// SPDX-License-Identifier: MIT
//! wpa_supplicant's older HIDL interface (android.hardware.wifi.supplicant@1.x) on /dev/hwbinder, for phones whose
//! vendor image has no AIDL supplicant (Galaxy S22 Ultra: HIDL 1.4). Only what joining a network needs. The join's
//! state machine stays in the parent module: the callbacks here are handed to it as [`SupEvent`]s. No BSSID pin.
//! Method codes are the order of the methods in AOSP hardware/interfaces/wifi/supplicant/1.x/*.hal, parents first.

use super::*;
use crate::hal::binder::{self, Binder, Commands, Handler, Incoming, Looper};
use crate::hal::hidl::{self, HidlParcel, HidlReader};
use crate::{br_error, br_info};
use std::ffi::{CStr, CString};
use std::path::Path;
use std::sync::Arc;
use zeroize::Zeroizing;

const MANAGER: &CStr = c"android.hidl.manager@1.0::IServiceManager";
const BASE: &CStr = c"android.hidl.base@1.0::IBase";
const SUP_1_0: &CStr = c"android.hardware.wifi.supplicant@1.0::ISupplicant";
const SUP_1_1: &CStr = c"android.hardware.wifi.supplicant@1.1::ISupplicant";
const IFACE: &CStr = c"android.hardware.wifi.supplicant@1.0::ISupplicantIface";
const STA: &CStr = c"android.hardware.wifi.supplicant@1.0::ISupplicantStaIface";
const STA_1_4: &CStr = c"android.hardware.wifi.supplicant@1.4::ISupplicantStaIface";
const NETWORK: &CStr = c"android.hardware.wifi.supplicant@1.0::ISupplicantNetwork";
const STA_NET: &CStr = c"android.hardware.wifi.supplicant@1.0::ISupplicantStaNetwork";
const STA_NET_1_2: &CStr = c"android.hardware.wifi.supplicant@1.2::ISupplicantStaNetwork";
/// A 1.3 or newer supplicant answers the 1.0 setters (setProto, setGroupCipher, setPairwiseCipher) and 1.2's setKeyMgmt_1_2
/// with FAILURE_UNKNOWN "deprecated" [measured, S22 Ultra]; the Android VTS skips them for a 1.3 HAL for the same reason.
/// 1.3's methods follow 1.2's last (setSaePasswordId, 88): setOcsp 89, getOcsp 90, setKeyMgmt_1_3 91, getKeyMgmt_1_3 92,
/// setProto_1_3 93, getProto_1_3 94, setGroupCipher_1_3 95, getPairwiseCipher_1_3 96, setPairwiseCipher_1_3 97 [source:
/// hardware/interfaces wifi/supplicant 1.2 and 1.3 ISupplicantStaNetwork.hal, android14-release].
const STA_NET_1_3: &CStr = c"android.hardware.wifi.supplicant@1.3::ISupplicantStaNetwork";
/// 1.3 has 16 methods (89..=104, ending with setEapErp); 1.4 adds setGroupCipher_1_4 105, getGroupCipher_1_4 106,
/// setPairwiseCipher_1_4 107, getPairwiseCipher_1_4 108, setEdmg 109, getEdmg 110, registerCallback_1_4 111,
/// setSaeH2eMode 112, enableSaePkOnlyMode 113 [source: android14-release 1.3 and 1.4 ISupplicantStaNetwork.hal]. On this
/// phone's 1.4 supplicant, setGroupCipher_1_3 (95) also answers "deprecated" [measured].
const STA_NET_1_4: &CStr = c"android.hardware.wifi.supplicant@1.4::ISupplicantStaNetwork";
const CALLBACK: &CStr = c"android.hardware.wifi.supplicant@1.0::ISupplicantStaIfaceCallback";
const CB_1_1: &CStr = c"android.hardware.wifi.supplicant@1.1::ISupplicantStaIfaceCallback";
const CB_1_2: &CStr = c"android.hardware.wifi.supplicant@1.2::ISupplicantStaIfaceCallback";
const CB_1_3: &CStr = c"android.hardware.wifi.supplicant@1.3::ISupplicantStaIfaceCallback";
const CB_1_4: &CStr = c"android.hardware.wifi.supplicant@1.4::ISupplicantStaIfaceCallback";
/// ISupplicantStaIface@1.4::registerCallback_1_4: method 58 counting the parents' methods first (1.0 Iface 13, 1.0 StaIface 28,
/// 1.1 1, 1.2 7, 1.3 7, then 1.4's first). The 1.4 service answers the 1.0 registerCallback (14) with FAILURE_UNKNOWN
/// "deprecated" every time (wpa_supplicant hidl/1.4/sta_iface.cpp registerCallbackInternal), so 1.4 phones need this one.
const REGISTER_CALLBACK_1_4: u32 = 58;
/// ISupplicantStaIfaceCallback methods counted the same way: onStateChanged_1_3 (the only state callback a 1.4 supplicant
/// sends: hidl_manager.cpp notifyStateChange) and onAssociationRejected_1_4 (the only rejection callback it sends).
const ON_STATE_CHANGED_1_3: u32 = 29;
const ON_ASSOCIATION_REJECTED_1_4: u32 = 32;
/// Size of V1_4::ISupplicantStaIfaceCallback::AssociationRejectionData: Ssid vec 16, bssid 6, (2), statusCode u32 @24,
/// timedOut @28, MBO present @29, MBO reason @30, OCE present @31, OCE data {u32, u32} @32.
const REJECT_DATA_LEN: usize = 40;

const OUR_OBJECT: u64 = 0x4f57_4844;
const DEATH: u64 = 0x4f57_4845;

pub type OnEvent = Box<dyn Fn(SupEvent) + Send + Sync>;
pub type OnDeath = Box<dyn Fn() + Send + Sync>;

struct Callbacks {
    event: OnEvent,
    death: OnDeath,
}

/// A callback of ISupplicantStaIfaceCallback 1.0 as the bridge's event (kind 0: not one it uses).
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

fn decode(code: u32, r: &mut HidlReader<'_>) -> SupEvent {
    event(code, r).unwrap_or_default()
}

/// onAssociationRejected_1_4's single struct argument (layout: [`REJECT_DATA_LEN`]) as the bridge's event. Too short: kind 0.
fn decode_reject_1_4(data: &[u8]) -> SupEvent {
    let mut e = SupEvent::default();
    if data.len() >= REJECT_DATA_LEN {
        e.bssid.copy_from_slice(&data[16..22]);
        e.code = u32::from_ne_bytes([data[24], data[25], data[26], data[27]]);
        e.timed_out = data[28] != 0;
        e.kind = CB_ASSOCIATION_REJECTED;
    }
    e
}

/// The callback a supplicant sent, by (descriptor, method code). 1.0 methods keep their numbers; a 1.4 supplicant adds the
/// 1.3 state callback (same first three arguments as 1.0's, then the SSID and a flag that are not needed) and the 1.4
/// rejection callback.
fn decode_event(code: u32, token: Option<&CStr>, r: &mut HidlReader<'_>) -> SupEvent {
    match (token, code) {
        (Some(t), 1..=17) if t == CALLBACK => decode(code, r),
        (Some(t), ON_STATE_CHANGED_1_3) if t == CB_1_3 => decode(3, r),
        (Some(t), ON_ASSOCIATION_REJECTED_1_4) if t == CB_1_4 => {
            let e = r.buffer().map(decode_reject_1_4).unwrap_or_default();
            if r.is_bad() {
                SupEvent::default()
            } else {
                e
            }
        }
        _ => SupEvent::default(),
    }
}

impl Handler for Callbacks {
    fn transaction(&self, tr: Incoming<'_>) {
        // Most derived first: a 1.4 supplicant casts our object to the 1.4 callback by asking for this chain.
        const CHAIN: [&CStr; 6] = [CB_1_4, CB_1_3, CB_1_2, CB_1_1, CALLBACK, BASE];
        let code = tr.code();
        let mut reply = HidlParcel::new();
        reply.put_i32(0);
        let answer = {
            let (data, offsets) = tr.parts();
            // SAFETY: a transaction the driver delivered: its buffers are mapped until tr is finished.
            let mut r = unsafe { HidlReader::new(data, offsets) };
            let token = r.token();
            match code {
                1..=17 | ON_STATE_CHANGED_1_3 | ON_ASSOCIATION_REJECTED_1_4 if token.is_some() => {
                    let e = decode_event(code, token, &mut r);
                    if e.kind != 0 {
                        (self.event)(e);
                    }
                    Ok(())
                }
                hidl::INTERFACE_CHAIN => {
                    reply.put_string_vec(&CHAIN);
                    Ok(())
                }
                hidl::INTERFACE_DESCRIPTOR => {
                    reply.put_string(CB_1_4);
                    Ok(())
                }
                hidl::GET_HASH_CHAIN => {
                    reply.put_empty_vec();
                    Ok(())
                }
                hidl::GET_DEBUG_INFO => {
                    reply.put_struct(&[u64::from(u32::MAX), 0, 1]);
                    Ok(())
                }
                hidl::PING | hidl::SET_HAL_INSTRUMENTATION | hidl::NOTIFY_SYSPROPS_CHANGED | hidl::DEBUG => Ok(()),
                _ => Err(hidl::UNKNOWN_TRANSACTION),
            }
        };
        tr.finish(answer.map(|()| &reply as &dyn binder::Outgoing));
    }

    fn dead(&self, cookie: u64) {
        if cookie == DEATH {
            (self.death)();
        }
    }
}

/// A failed call: a negative errno, or the supplicant's own status code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Errno(i32),
    Status(u32),
}

impl Error {
    pub fn errno(self) -> i32 {
        match self {
            Error::Errno(rc) => rc,
            Error::Status(_) => -libc::EREMOTEIO,
        }
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Errno(rc) => f.write_str(&binder::strerror(*rc)),
            Error::Status(c) => write!(f, "supplicant status {c}"),
        }
    }
}

fn legacy_key_mgmt(plan: &Plan) -> Result<u32, i32> {
    match plan.key_mgmt {
        KM_NONE => Ok(KM_NONE),
        k if k == KM_WPA_PSK | KM_WPA_PSK_SHA256 => Ok(KM_WPA_PSK),
        _ => Err(-libc::EOPNOTSUPP),
    }
}

fn status(r: &mut HidlReader<'_>) -> Result<u32, i32> {
    // SupplicantStatus { uint32 code; padding; hidl_string debugMessage; }
    let data = r.fixed::<24>().ok_or(-libc::EPROTO)?;
    r.skip_string_child(8)?;
    Ok(u32::from_ne_bytes(data[..4].try_into().unwrap()))
}

pub struct HidlSta {
    _looper: Looper, // first: joined before the binder closes
    handler: Arc<Callbacks>,
    binder: Arc<Binder>,
    ifname: String,
    service: Option<u32>,
    iface: Option<u32>,
    network: Option<(u32, u32)>, // handle, id
    added: bool,
    look_only: bool,
}

fn request<'a>(token: &CStr) -> HidlParcel<'a> {
    let mut p = HidlParcel::new();
    p.put_token(token);
    p
}

impl HidlSta {
    /// Errno ENOENT: hwservicemanager has no such service (yet: it asks init to start a lazy one).
    pub fn connect(ifname: &str, look_only: bool, event: OnEvent, death: OnDeath) -> Result<HidlSta, Error> {
        let path = Binder::path_from_env("ONEIOS_HWBINDER", "/dev/hwbinder");
        let binder = Arc::new(Binder::open(Path::new(&path)).map_err(|e| Error::Errno(-e.errno()))?);
        let handler = Arc::new(Callbacks { event, death });
        let looper = Looper::start(Arc::clone(&binder), handler.clone())
            .map_err(|e| Error::Errno(-e.raw_os_error().unwrap_or(libc::EIO)))?;
        let mut sta = HidlSta {
            _looper: looper,
            handler,
            binder,
            ifname: ifname.to_owned(),
            service: None,
            iface: None,
            network: None,
            added: false,
            look_only,
        };
        let service = sta.find()?;
        sta.service = Some(service);
        sta.binder.write_cmds(&Commands::new().watch(service, DEATH)).map_err(Error::Errno)?;
        if let Err(e) = sta.open_iface(service) {
            sta.close();
            return Err(e);
        }
        Ok(sta)
    }

    /// A handle from the reply's next object, with our own reference.
    fn take(&self, r: &mut HidlReader<'_>) -> Result<u32, Error> {
        let h = r.handle().ok_or(Error::Errno(-libc::ENOENT))?;
        self.binder.acquire(h).map_err(Error::Errno)?;
        Ok(h)
    }

    fn find(&self) -> Result<u32, Error> {
        let mut p = request(MANAGER);
        p.put_string(SUP_1_0);
        p.put_string(c"default");
        let reply = self.binder.transact(0, 1 /* get */, &p, &*self.handler).map_err(Error::Errno)?;
        if let Some(s) = reply.status_code() {
            return Err(Error::Errno(s));
        }
        let (data, offsets) = reply.parts();
        // SAFETY: the delivered reply, mapped until `reply` drops.
        let mut r = unsafe { HidlReader::new(data, offsets) };
        if r.i32() != 0 {
            return Err(Error::Errno(-libc::EPROTO));
        }
        self.take(&mut r)
    }

    /// A call whose reply starts with a SupplicantStatus { u32 code; hidl_string message }.
    fn call<T>(
        &self,
        handle: u32,
        code: u32,
        p: &HidlParcel<'_>,
        out: impl FnOnce(&Self, &mut HidlReader<'_>) -> Result<T, Error>,
    ) -> Result<T, Error> {
        let reply = self.binder.transact(handle, code, p, &*self.handler).map_err(Error::Errno)?;
        if let Some(s) = reply.status_code() {
            return Err(Error::Errno(if s != 0 { s } else { -libc::EIO }));
        }
        let (data, offsets) = reply.parts();
        // SAFETY: the delivered reply, mapped until `reply` drops.
        let mut r = unsafe { HidlReader::new(data, offsets) };
        if r.i32() != 0 {
            return Err(Error::Errno(-libc::EPROTO));
        }
        match status(&mut r).map_err(Error::Errno)? {
            0 => out(self, &mut r),
            c => Err(Error::Status(c)),
        }
    }

    fn done(&self, handle: u32, code: u32, p: &HidlParcel<'_>, what: &str) -> Result<(), Error> {
        self.call(handle, code, p, |_, _| Ok(())).inspect_err(|e| br_error!("wifi: supplicant (HIDL): {what}: {e}"))
    }

    /// A call of ISupplicant that takes IfaceInfo { type STA; name }.
    fn iface_call<T>(
        &self,
        service: u32,
        token: &CStr,
        code: u32,
        out: impl FnOnce(&Self, &mut HidlReader<'_>) -> Result<T, Error>,
    ) -> Result<T, Error> {
        let name = CString::new(self.ifname.as_str()).map_err(|_| Error::Errno(-libc::EINVAL))?;
        let mut info = [0u8; 24];
        info[16..20].copy_from_slice(&(name.as_bytes().len() as u32).to_ne_bytes());
        let mut p = request(token);
        let parent = p.put_buffer(&info);
        p.put_embedded(name.as_bytes_with_nul(), parent, 8);
        self.call(service, code, &p, out)
    }

    fn open_iface(&mut self, service: u32) -> Result<(), Error> {
        let mut found = self.iface_call(service, SUP_1_0, 1 /* getInterface */, Self::take);
        if found.is_err() && !self.look_only {
            found = self.iface_call(service, SUP_1_1, 9 /* addInterface */, Self::take);
            if found.is_ok() {
                self.added = true;
                br_info!("wifi: supplicant (HIDL): it had no {}: added", self.ifname);
            }
        }
        let iface = found.inspect_err(|e| br_error!("wifi: supplicant (HIDL): no interface {}: {e}", self.ifname))?;
        self.iface = Some(iface);
        br_info!("wifi: supplicant (HIDL): station interface {} ready", self.ifname);
        if self.look_only {
            return Ok(());
        }
        // 1.4 first: a 1.4 supplicant refuses the 1.0 registerCallback as deprecated (see REGISTER_CALLBACK_1_4). An older
        // supplicant answers code 58 with an unknown-transaction error, and the 1.0 call then does the job as before.
        let mut p = request(STA_1_4);
        p.put_binder(OUR_OBJECT, OUR_OBJECT);
        if self.done(iface, REGISTER_CALLBACK_1_4, &p, "registerCallback_1_4").is_ok() {
            br_info!("wifi: supplicant (HIDL): callback registered (registerCallback_1_4)");
        } else {
            let mut p = request(STA);
            p.put_binder(OUR_OBJECT, OUR_OBJECT);
            self.done(iface, 14 /* registerCallback */, &p, "registerCallback")?;
            br_info!("wifi: supplicant (HIDL): callback registered (1.0 registerCallback)");
        }

        Ok(())
    }

    fn networks(&self) -> Result<Vec<u32>, Error> {
        let iface = self.iface.ok_or(Error::Errno(-libc::ENODEV))?;
        self.call(iface, 6 /* listNetworks */, &request(IFACE), |_, r| {
            let _vec = r.buffer();
            let ids = r.buffer().ok_or(Error::Errno(-libc::EPROTO))?;
            Ok(ids.as_chunks::<4>().0.iter().take(32).map(|b| u32::from_ne_bytes(*b)).collect())
        })
    }

    fn remove(&self, id: u32) -> Result<(), Error> {
        let iface = self.iface.ok_or(Error::Errno(-libc::ENODEV))?;
        let mut p = request(IFACE);
        p.put_i32(id as i32);
        self.done(iface, 4 /* removeNetwork */, &p, "removeNetwork")
    }

    fn forget(&mut self) {
        if let Some((h, id)) = self.network.take() {
            let _ = self.remove(id);
            self.binder.release(h);
        }
    }

    pub fn leave(&mut self) -> Result<(), Error> {
        if self.network.is_none() {
            return Ok(());
        }
        let iface = self.iface.ok_or(Error::Errno(-libc::ENODEV))?;
        let rc = self.call(iface, 17 /* disconnect */, &request(STA), |_, _| Ok(()));
        self.forget();
        rc
    }

    fn set_int(&self, n: u32, token: &CStr, code: u32, v: u32, what: &str) -> Result<(), Error> {
        let mut p = request(token);
        p.put_i32(v as i32);
        self.done(n, code, &p, what)
    }

    fn set_text(&self, n: u32, token: &CStr, code: u32, key: &[u8], what: &str) -> Result<(), Error> {
        let mut bytes = Zeroizing::new(key.to_vec());
        bytes.push(0);
        let text = CStr::from_bytes_with_nul(&bytes).map_err(|_| Error::Errno(-libc::EINVAL))?;
        let mut p = request(token);
        p.put_string(text);
        self.done(n, code, &p, what)
    }

    /// Adds the network and returns its id and handle; [`HidlSta::select`] starts it.
    pub fn configure(&mut self, join: &OwJoin, plan: &Plan) -> Result<u32, Error> {
        let iface = self.iface.ok_or(Error::Errno(-libc::ENODEV))?;
        let n = self
            .call(iface, 3 /* addNetwork */, &request(IFACE), Self::take)
            .inspect_err(|e| br_error!("wifi: supplicant (HIDL): addNetwork: {e}"))?;
        let id = self.call(n, 1 /* getId */, &request(NETWORK), |_, r| Ok(r.i32() as u32));
        let id = match id {
            Ok(id) => id,
            Err(e) => {
                self.binder.release(n);
                return Err(e);
            }
        };
        self.network = Some((n, id));
        let set = self.settings(n, join, plan);
        if let Err(e) = set {
            self.forget();
            return Err(e);
        }
        Ok(id)
    }

    fn settings(&self, n: u32, join: &OwJoin, plan: &Plan) -> Result<(), Error> {
        let mut p = request(STA_NET);
        p.put_bytes(join.ssid());
        self.done(n, 5, &p, "setSsid")?;
        // A 1.3+ supplicant wants 1.3's setters; 1.0's and 1.2's setKeyMgmt answer "deprecated" (status 1) there. Each setter
        // tries the newest call first and falls back (an older service answers an unknown transaction).
        let mask = plan.key_mgmt;
        let km = self
            .set_int(n, STA_NET_1_3, 91, mask, "setKeyMgmt_1_3")
            .or_else(|_| self.set_int(n, STA_NET_1_2, 75, mask, "setKeyMgmt_1_2"));
        if let Err(e) = km {
            let legacy = legacy_key_mgmt(plan).map_err(|_| e)?;
            self.set_int(n, STA_NET, 8, legacy, "setKeyMgmt")?;
        }
        if plan.proto != 0 {
            self.set_int(n, STA_NET_1_3, 93, plan.proto, "setProto_1_3")
                .or_else(|_| self.set_int(n, STA_NET, 9, plan.proto, "setProto"))?;
        }
        if plan.group != 0 {
            let group = plan.group & (GC_TKIP | GC_CCMP);
            self.set_int(n, STA_NET_1_4, 105, group, "setGroupCipher_1_4")
                .or_else(|_| self.set_int(n, STA_NET_1_3, 95, group, "setGroupCipher_1_3"))
                .or_else(|_| self.set_int(n, STA_NET, 11, group, "setGroupCipher"))?;
        }
        if plan.pairwise != 0 {
            let pairwise = plan.pairwise & (PC_TKIP | PC_CCMP);
            self.set_int(n, STA_NET_1_4, 107, pairwise, "setPairwiseCipher_1_4")
                .or_else(|_| self.set_int(n, STA_NET_1_3, 97, pairwise, "setPairwiseCipher_1_3"))
                .or_else(|_| self.set_int(n, STA_NET, 12, pairwise, "setPairwiseCipher"))?;
        }
        if plan.set_pmf {
            self.set_int(n, STA_NET, 17, u32::from(plan.require_pmf), "setRequirePmf")?;
        }
        if plan.scan_ssid {
            self.set_int(n, STA_NET, 7, 1, "setScanSsid")?;
        }
        if plan.psk_passphrase {
            self.set_text(n, STA_NET, 13, join.key(), "setPskPassphrase")?;
        }
        if plan.sae_password {
            self.set_text(n, STA_NET_1_2, 87, join.key(), "setSaePassword")?;
        }
        if plan.psk_raw {
            let mut p = request(STA_NET);
            p.put_buffer(&join.key[..32]);
            self.done(n, 14, &p, "setPsk")?;
        }
        Ok(())
    }

    pub fn select(&mut self) -> Result<(), Error> {
        let (n, _) = self.network.ok_or(Error::Errno(-libc::ENODEV))?;
        self.done(n, 66, &request(STA_NET), "select").inspect_err(|_| self.forget())
    }

    /// The interface's address and its networks' ids, for the tool.
    pub fn status(&self, max: usize) -> Result<Status, Error> {
        let iface = self.iface.ok_or(Error::Errno(-libc::ENODEV))?;
        let mac = self.call(iface, 24 /* getMacAddress */, &request(STA), |_, r| {
            r.buffer().and_then(|b| <[u8; 6]>::try_from(b).ok()).ok_or(Error::Errno(-libc::EPROTO))
        })?;
        let networks = self.networks()?.into_iter().take(max).map(|id| id as i32).collect();
        Ok(Status { mac, networks, poll: [0; 5] })
    }

    /// Before the drop at the session's end: leaves and removes what connect added.
    pub fn close(&mut self) {
        if self.look_only {
            return;
        }
        let _ = self.leave();
        if let (true, Some(service)) = (self.added, self.service) {
            let _ = self.iface_call(service, SUP_1_1, 10 /* removeInterface */, |_, _| Ok(()));
        }
    }
}

impl Drop for HidlSta {
    fn drop(&mut self) {
        if let Some((h, _)) = self.network.take() {
            self.binder.release(h);
        }
        for h in [self.iface.take(), self.service.take()].into_iter().flatten() {
            self.binder.release(h);
        }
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
            assert_eq!(status(&mut r), Ok(code as u32));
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
    #[test]
    fn callbacks_decode() {
        let mac = [2u8, 0, 0, 0, 0, 1];
        let mut p = HidlParcel::new();
        p.put_i32(ST_COMPLETED);
        p.put_buffer(&mac);
        p.put_i32(4);
        p.put_bytes(b"test");
        let e = decode(3, &mut p.reader());
        assert_eq!((e.kind, e.state, e.id, e.bssid), (CB_STATE_CHANGED, ST_COMPLETED, 4, mac));
        let mut p = HidlParcel::new();
        p.put_buffer(&mac);
        p.put_i32(1);
        p.put_i32(15);
        let e = decode(8, &mut p.reader());
        assert_eq!((e.kind, e.local, e.code), (CB_DISCONNECTED, true, 15));
        assert_eq!(decode(8, &mut HidlParcel::new().reader()).kind, 0);
    }

    #[test]
    fn a_1_4_supplicant_callbacks_decode() {
        let mac = [2u8, 0, 0, 0, 0, 1];
        // onStateChanged_1_3: state, bssid, id, then the SSID and a flag
        let mut p = HidlParcel::new();
        p.put_token(CB_1_3);
        p.put_i32(ST_COMPLETED);
        p.put_buffer(&mac);
        p.put_i32(7);
        p.put_bytes(b"test");
        p.put_i32(0);
        let mut r = p.reader();
        let t = r.token();
        let e = decode_event(ON_STATE_CHANGED_1_3, t, &mut r);
        assert_eq!((e.kind, e.state, e.id, e.bssid), (CB_STATE_CHANGED, ST_COMPLETED, 7, mac));
        // the same code under another descriptor is not it
        let mut p = HidlParcel::new();
        p.put_token(CALLBACK);
        p.put_i32(ST_COMPLETED);
        let mut r = p.reader();
        let t = r.token();
        assert_eq!(decode_event(ON_STATE_CHANGED_1_3, t, &mut r).kind, 0);
        // onAssociationRejected_1_4's struct
        let mut d = [0u8; REJECT_DATA_LEN];
        d[16..22].copy_from_slice(&mac);
        d[24..28].copy_from_slice(&17u32.to_ne_bytes());
        d[28] = 1;
        let e = decode_reject_1_4(&d);
        assert_eq!((e.kind, e.bssid, e.code, e.timed_out), (CB_ASSOCIATION_REJECTED, mac, 17, true));
        assert_eq!(decode_reject_1_4(&d[..REJECT_DATA_LEN - 1]).kind, 0);
    }
}
