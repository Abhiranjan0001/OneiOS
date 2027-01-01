# Experimental Wireless CarPlay on iKernel

**Host-tested only.** The bridge is off by default and requires an iPhone guest.
No receiver session has verified end-to-end operation. The current [v35 launch
policy](../tools/oneios-tool/crates/oneios-fwprep/src/launchd.rs) disables
`com.apple.carkitd`, `com.apple.caraccessoryd` and `com.apple.accessoryd`.
It restores `rapportd` on demand. Enabling the bridge leaves that policy unchanged.

## Check prerequisites

The [upstream test](https://github.com/tiann/iDroid/pull/1370) needs those four jobs,
Siri for compositor activation, Bluetooth pairing for Wireless iAP2 RFCOMM
(`00000000-deca-fade-deca-deafdecacafe`) and a reachable shared Wi-Fi LAN.
WinPlay 1.3.2 used **Existing LAN**. The [network bridge](../runtime/xnuhost/src/ikernel_host/net_uplink.rs)
does not implement dual-STA handover to an offline head-unit access point while
cellular remains the default. Stop if the prepared guest lacks a prerequisite.

For an approved experiment on a compatible installation, select the [authorized
phone](build/phone.md#boot-an-installed-system) with iOS stopped. Save the original
values privately. The second setting is optional. Replace the example with the
receiver's nonzero 36-character UUID to restrict touch matching.

```sh
oneios-tool phone conf show
oneios-tool phone conf set ikernel-carplay=1
oneios-tool phone conf set ikernel-carplay-display-uuid=12345678-90ab-cdef-1234-567890abcdef
oneios-tool phone conf show
```

Check the [next authorized session](build/diagnostics.md) for discovery, actual
video and independent input on both displays. Test two fingers and reconnect
while held. Check for stuck contacts. Sustained 60 FPS, latency, multitouch and
reconnection remain unverified. CarPlay audio, microphone capture and navigation
ducking are unimplemented. The phone retains `oneios-audio`.

After [returning to One UI](../oneos/recovery.md), restore the saved values.
For previously absent keys use `oneios-tool phone conf unset ikernel-carplay ikernel-carplay-display-uuid`.
Recheck `conf show`. On migrated Data, stale root-owned Keychain or Bluetooth
SQLite `-shm` files can cause `EACCES` and iAP2 timeouts. Preserve the databases
and investigate offline with the guest stopped.

## Architecture

[starfire-lzd's iDroid PR #1370](https://github.com/tiann/iDroid/pull/1370)
(GPL-3.0-or-later) supplied the [guest design](../runtime/ikernel/src/carplay.rs),
HID parser, scaler, `AppleM2ScalerCSCDriver` fences, accessory routes,
Darwin `TCP_INFO` (`0x200`) translation and `vt_bridge` ABI. OneiOS's MIT
[host server](../runtime/xnuhost/src/ikernel_host/carplay_link.rs) uses `poll`
and `eventfd` with same-UID `SO_PEERCRED` checks. The [coordinator](../runtime/xnuhost/src/ikernel_host/run.rs)
sets `ONEIOS_IKERNEL_CARPLAY=1`, optional `ONEIOS_CARPLAY_DISPLAY_UUID`,
`ONEIOS_CARPLAY_SOCKET` and `ONEIOS_AVC_SOCKET`.

| Channel | Contract |
| --- | --- |
| `bt.sock` | [HIDL/AIDL Bluetooth](../runtime/xnuhost/src/ikernel_host/bt_link.rs) provides HCI. Guest SDP parsing locates iAP2. |
| `carplay.sock` (`OCPL`) | Negotiates the display (default 1920×1080 at 60 Hz), iAP2 and `IDR1`/`IDR2` routes. [LAN sockets](../runtime/xnuhost/src/ikernel_host/carplay_link/lan.rs) bind to the configured interface with `SO_BINDTODEVICE`. No fallback on failure. Wi-Fi maps en0 to wlan0 with mDNS in table 208. |
| `avc.sock` (`OAVC`) | Parallel BGRA to `420f` NV12 strips. `SOCK_SEQPACKET` and `SCM_RIGHTS` pass a memfd to `oneios-encoder` (NDK MediaCodec). `VtBridgeFrame` converts Annex B to AVCC. CBR uses width × height × FPS / 8, clamped to 2–40 Mbps, two-second IDR and prepended SPS/PPS. |

Each client owns its streams. Generation tokens reject stale events. A new or
revoked route, teardown or disconnect retires sockets. UDP rejects other peers.
`CarPlayServer::stop` and `Drop` wake and join both workers, release the
encoder and relay sockets, and unlink both CarPlay paths. The workers never grab
side keys, run realtime or touch `/sys/power`.

On 24B156 the `0x7f10` path in `backboardd` and `airplayd` requires a matching
`vt_bridge` shared-cache entry hook. A nonzero result permits software VideoToolbox
fallback. Separately, when the host advertises AVC, iPhone `airplayd` can register
`ftvc` over [OCDC v1](../runtime/ikernel/src/codec/display.rs) without CarPlay.
This path packs `420f`/`420v` in parallel with [VUI timing](https://github.com/tiann/iDroid/commit/9960640c).
The [display profile](../runtime/bridges/encoder/backend_ndk.rs) selects
`AIRPLAY_DISPLAY_AVC_GOP = u32::MAX - 2`, BT.709 limited SDR, 2.5–5.5 Mbps CBR
with VBR fallback, 30 FPS operating rate, five-second fallback IDR and no B-frames.
[MediaCodec PTS](https://github.com/tiann/iDroid/commit/0406b499) uses 1–250 ms
intervals while preserving guest `CMTime`.

## Receiver touch

- [IOHIDResource](../runtime/ikernel/src/iokit/car_touch.rs) lets `airplayd` publish
  a [receiver touchscreen](https://github.com/tiann/iDroid/commit/b9405663) with a
  matching UUID and supported absolute descriptor. Forward approval only when
  supplied. The phone keeps separate contacts, sender ID and edge gestures.
- The [OEM layout](https://github.com/tiann/iDroid/commit/c1d26048) is 109 bytes
  for two fingers. Native HID also accepts packed coordinates, Contact IDs,
  Tip Switch, In Range and split Contact Count for up to five contacts. One
  Report ID covers touch fields. Vendor reports can use others. [Widened
  arithmetic](https://github.com/tiann/iDroid/commit/1a612fa1) handles 32-bit logical
  ranges. The LAN decoder accepts two contacts.
- Each connection owns its generation. A bounded queue holds early reports and
  reserves lifts and cancellations under pressure. Motion may drop. Reopening
  restores held contacts. Replacement IDs lift predecessors first. Disconnect
  cancels the old mapping. Late close cannot remove its replacement.
- `CarPlayControls` has separate sender, registration, queue and termination events
  for dials, wheels, consumer buttons, key arrays, hats and joystick axes. A key
  releases with the last holder. Disconnect releases the old mapping. UUID-less
  controls require a validated binding owned by the same `airplayd` process.

Host tests cover forked producers and readers, registry matching, termination,
stalls and queue reopen. The Android link succeeded.
