# Native USB mux alongside ADB

**Experimental, host-tested only.** This opt-in native path adds iOS USB multiplexing
to Android's USB gadget. Default native and hosted sessions keep their normal USB path.
Enumeration, Trust, pairing and installation still need phone evidence.

## Enable and roll back

1. Verify matching `xnuhost`, `ikernel`, `oneios_switch.sh` and `oneios_return.sh`.
   Require USB debugging, running adbd, ready FunctionFS, configfs and USB repair.
   Keep a separate [return path](../oneos/recovery.md) during re-enumeration.
2. With iOS stopped and explicit authorization, create an empty root-owned
   `/data/local/tmp/oneios/usb-mux.on` on the phone. There is no CLI toggle.
   No image change is required. Remove only that marker before the next switch to disable it.
3. The [switch](../runtime/scripts/oneios_switch.sh) saves VID/PID in read-only
   `control/base/usb`. A missing ADB link, accessory function, existing mux or changed
   IDs prevents attachment.
4. [xnuhost](../runtime/xnuhost/src/ikernel_host/usb_mux/gadget.rs) mounts FunctionFS
   at `/data/session/usb-mux/ffs` in its namespace and links `functions/ffs.oneios`
   to `configs/b.1/oneios_mux` on `g1`. Expect a temporary disconnect and new IDs
   `05ac:12a8` with bulk interface `ff/fe/02`. Check desktop driver permissions.
   The ADB link, serial and persistent properties remain. This does no accessory negotiation.
5. On exit xnuhost removes the link, restores IDs and rebinds the controller. After
   interruption the private mount dies. [Return cleanup](../runtime/scripts/oneios_return.sh)
   uses the saved IDs and named link before ADB recovery. Verify original IDs and ADB.

## Transport and authorization

The [v2 protocol](https://github.com/libimobiledevice/usbmuxd/blob/master/src/device.c)
and [bulk interface](https://github.com/libimobiledevice/usbmuxd/blob/master/src/usb.h)
support 16 concurrent streams. Control and sockets use blocking poll with a separate
bulk reader. Disconnect or disable drops all streams. A blocked write resets its stream.

Native boot 20 showed `com.apple.mobile.lockdown` and `MyUnixSocket`. The 24B156
launchd cache also lists IPv4 and IPv6 port 62078. The bridge avoids the privileged
local socket. It checks private listener registrations, live descriptors and inodes.
It connects only via loopback and requires lockdownd to accept the matching port pair
within five seconds before SYN-ACK or payload. Missing or stale registrations reset.
`AppleUSBDeviceMux.IsActive` spans v2 setup to disconnect.

iOS retains peer checks, Trust, pairing records, TLS and service authorization.
It may reject loopback. Verify USB notifications, serial versus UDID and service handoff
separately.

## Validate

```sh
cargo test --manifest-path runtime/Cargo.toml -p xnuhost --lib usb_mux
cargo test --manifest-path runtime/ikernel/Cargo.toml usb_mux
```

Host tests cover descriptors, ownership, rollback, malformed packets, bidirectional
loopback, zero receive credit and listener validation. The [fixture](../tools/oneios-tool/tests/phone/usb.sh)
checks interrupted cleanup with ADB intact.

On an authorized test phone, check ADB across reconnect, replug and return.
Require `usb-mux: linked composite adb + mux`, `usb-mux: v2 setup received` and
`usb-mux: lockdownd accepted TCP 62078`. Check `idevice_id -l` and denial after
declining Trust. For approved pairing, require `idevicepair validate` and a real
service exchange. Confirm `usb-mux: Android gadget restored` or
`usb-mux: Android gadget IDs and links restored` in the return log.
