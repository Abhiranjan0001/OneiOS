# Recovery and connectivity

[Session ABI 1](interface.md) · [Startup](startup.md) · [Return script](../runtime/scripts/oneios_return.sh)

## 6. Stop and return

For hosted XNU and iKernel, hold **both volume keys for 3 seconds** or run `oneios-tool phone return`. For a VM follow the [Gunyah return path](startup.md#4c-gunyah-readiness).
A watcher also starts return on session failure. Independent `getevent` readers and
`xnuhost --volume-hold` read without grabbing keys. The latter checks key bits twice
per second. If it fails, the switch rediscovers devices with `getevent -pl`. It checks
the session token before requesting return. A key reader can start return if the
watcher does not respond within 5 seconds.

Verify **fresh** `One UI restored in place` in `return.log`, `inplace` with the
corresponding boot ID in `return.outcome` and responsive Android. With no open
session the CLI can succeed and show an old result. Its 180-second default wait may
expire before recovery finishes. Inspect `oneios-tool phone log --file return` and
`oneios-tool phone log --file outcome` before further action. Distinguish an early
`One UI was never stopped` cleanup and a failsafe reboot from successful in-place return.
Preserve logs. A failed return never authorizes a wipe, reinstall or engine change.

On Samsung, if normal return does nothing and the phone stays unresponsive, hold
**Power + Volume Down** until it restarts (about 7 seconds). This last resort can
lose unflushed writes. Check One UI after restart and record a reboot, not in-place return.

### Return gates

The return guard allows 600 seconds overall. A failed mandatory gate or expired guard
triggers a failsafe reboot. USB repair failures are logged separately.

1. **Stop the session (90 s).** Send SIGTERM and allow 20 s to flush guest data.
   `return-graceful-ms` defaults to 0, or 4000 on A35, A55, A56 and Mi A3 profiles.
   A positive value requests guest shutdown first. Keep it within the stop budget.
   A second SIGTERM ends the wait. Kill remaining cgroup and namespace processes.
   Stop the CPU watcher before restoring clocks. Failure to end it within 2 s or
   to clear an active takeover ceiling can trigger failsafe.
2. **Gate A (45 s).** Allow up to 30 s for killed processes to disappear. Require no
   session mounts, unchanged boot and SELinux mode and original `vold`, `keystore2`
   and `servicemanager` PIDs. Restore swappiness and the saved bare shmem THP mode.
   Use one shell-builtin write and read back the mode. Android 14 rejected a separate
   newline write with `EINVAL` ([#503](https://github.com/akshaynexus/OneiOS/issues/503)).
3. **Gate B (75 s).** Restore display, audio, binder services and USB as described
   below. Require registration and fresh service processes where restarted.
4. **Restart One UI (45 s).** Restore the zygote restart list and all services in
   `control/base/stopped`. Retry `ctl.start` as needed and require `running` within
   10 s per service. Restart `netd` for a fresh resolver or start a stopped `netd`
   and start zygote directly (no `onrestart`). Restore secondary zygote if previously up.
5. **Gate C (290 s, 330 s with deferred audio).** Allow 60 s for a single system_server.
   Require its PID and zygote to survive user 0 unlock (180 s limit) plus 20 s.
   If the user-state query fails, check One UI Home. Re-arm USB and end the watchdog
   feeder before publishing the outcome.

A clean Wi-Fi stop restores GRO and `disable_ipv6`. After a forced exit,
[`wifictl restore FILE`](../runtime/bridges/tools/wifictl.rs) can consume
`/data/local/tmp/oneios/session/wifi.state`. The return script does not invoke it
automatically. Check the saved state and current network before a separate repair.

### Display and audio checks

These recovery changes have host coverage. Verify return for each ROM.

- DRM takeover saves `control/base/composer`. Fallbacks include the S24 Ultra's
  `vendor.qti.hardware.display.composer`, `-service`, `hwcomposer-3`, `hwcomposer-3-0`,
  `composer-hal-3-0`, `composer-3-0`, baseline and live properties, and vendor init
  definitions ([#486](https://github.com/akshaynexus/OneiOS/issues/486),
  [#514](https://github.com/akshaynexus/OneiOS/issues/514),
  [#507](https://github.com/akshaynexus/OneiOS/issues/507),
  [#505](https://github.com/akshaynexus/OneiOS/issues/505)). Start a stopped composer
  or restart a running one. Require a new SurfaceFlinger PID and service registration.
- For AIDL, require `android.hardware.graphics.composer3.IComposer/default` within 10 s.
  [Android 17](https://android.googlesource.com/platform/frameworks/native/+/android-17.0.0_r1/services/surfaceflinger/DisplayHardware/HidlComposerHal.cpp)
  uses the base HIDL `android.hardware.graphics.composer@2.1::IComposer/default` even
  on 2.4. Allow [`lshal wait`](https://android.googlesource.com/platform/frameworks/native/+/refs/heads/main/cmds/lshal/WaitCommand.cpp)
  10 s, then one 5 s `lshal list -i -S --types=b --neat` fallback. Accept only an
  exact HIDL 2.x default instance marked `alive` with init still reporting running.
  Repeated scans consumed 72–73 s on [S23 phones](../docs/s23.md#return-to-one-ui-on-android-17).
- Restart a running `audioserver` to fire vendor HAL hooks, otherwise start it.
  Require a fresh running PID. Wait 10 s for `media.audio_policy`. Android 16/17 may
  await system_server's `activity` service ([#534](https://github.com/akshaynexus/OneiOS/issues/534),
  [#510](https://github.com/akshaynexus/OneiOS/issues/510),
  [#524](https://github.com/akshaynexus/OneiOS/issues/524)). Only while audioserver
  runs, defer checks to Gate C. Require `media.audio_policy` within 30 s and
  `media.audio_flinger` within 10 s there.

## 6a. USB and adb during a session

Preserve authorized USB ADB across switch, unplug, reconnect and return. Without
system_server, Android's UsbDeviceManager cannot reconfigure the gadget. The
[switch](../runtime/scripts/oneios_switch.sh) and return scripts handle it. Repairs
default to `repair=1`. For an authorized diagnostic rollback,
`/data/local/tmp/oneios/usb-repair.off` or `ONEIOS_USB_REPAIR=0` selects logging only.
Restore the prior setting after testing. Never enable debugging for the user.

### Switch and reconnect

1. `control/base/usb` records `sys.usb.config`, `sys.usb.state`, `persist.sys.usb.config`,
   `sys.usb.controller`, `sys.usb.configfs`, `init.svc.adbd`, `/config/usb_gadget/g1/UDC`
   and repair policy. Check `settings get global adb_enabled` with a 3 s limit.
   If unavailable, detect ADB in the current or persistent configuration.
   For [native mux](../docs/usb.md), save `mux_vid` and `mux_pid` before adding FunctionFS.
2. With debugging enabled, `--usb-watch` runs in init's namespace and root cgroup.
   Sample every 3 s. Check USB online or Samsung AC online for USB-C PD, USB
   `present` and configured UDC. Log transitions and changed 30-second snapshots
   in `control/usb.log`. Suspend writes immediately offline. Require two consecutive
   online samples to resume and reset the budget. A single VBUS bounce cannot reset it.
3. Detect host loss even with VBUS present. On reconnect, stop stale `adbd` and cycle
   the gadget for fresh FunctionFS endpoints. Limit repairs to one per 21 s and
   re-arms to two per confirmed connection, avoiding loops on wall chargers.

| Condition | Watcher response |
| --- | --- |
| [Android Open Accessory](https://source.android.com/docs/core/interaction/accessories/protocol) during takeover | Use session `adb` alone if saved config contains `accessory`. Cycle through `none` if config or state still reports accessory. Native mux is separate. |
| Missing ADB, stopped `adbd` or empty UDC | Restore session config, start the daemon or bind the saved controller. Require FunctionFS ready on configfs. This also handles a switch while unplugged. |
| Rejected UDC write | Recheck binding, cable, config and session before cycling. [SM-S928 only](../docs/port-handoff/usb-watcher.md) can spend the second attempt on ADB alone if `sec_charging,adb` still fails after the first. Require the known Samsung links, original controller, stopped zygote, ready FunctionFS and no native mux. |
| Online 15 s without ADB in state, controller still `not attached`, `attached` or `powered`, or configfs with `sys.usb.ffs.ready != 1` | Set `sys.usb.config` to `none`, reapply session config and bind a still-empty UDC. |

### Return checks

1. Stop the watcher using `control/usb-watch.off` and its PID. Remove leftover
   `oneios_mux` and `ffs.oneios` and restore saved USB IDs. Before zygote, `usb_restore`
   restores changed gadget configuration (including `accessory,adb`), daemon and UDC
   when debugging was enabled. Verify FunctionFS readiness before manual bind.
2. After unlock and the stability interval, `usb_rearm` waits for the USB service and
   stable config. Honor explicit debugging off. Require a confirmed on setting before
   restoring missing ADB from the saved config. Cycle through `none`, wait for daemon
   stop, then reapply One UI's config. Check state, FunctionFS and a fresh `adbd` PID,
   using stop/start and UDC fallbacks. Do this even unplugged. A stale daemon can
   show correct properties without serving a transport (S24 Ultra, December 2026).
3. Check `usb: before the restore`, `usb: after the restore` and `usb: after the re-arm`
   in `return.log`. Verify `adb devices -l` after reconnect. Check the cable and
   **pre-switch** connectivity before attributing a failure to takeover.
   [Earlier evidence](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/oneos/recovery.md#6a-usb-and-adb-during-a-session)
   records a missing transport before the switch at `c2d281a`.

Use only named files and properties. Never enumerate UDC, gadget or power-supply
directories, write persistent properties or `/sys/power`, touch input or reboot for a
USB fault. [Host fixtures](../tools/oneios-tool/tests/phone/usb.sh) simulate the gadget.

<a id="6b-the-hardware-backend-for-the-forks-later-device-profiles"></a>
## Hardware backend

[Host detection](../runtime/bridges/hw/host_device.rs) uses `ro.product.model`,
`ro.product.device`, `ro.board.platform`, `ro.soc.model` and `ro.soc.manufacturer`.
The `host:` line identifies the match and applied defaults. Explicit settings win.
`--host-device NAME` forces a row, `none` disables matching. Invalid names, bridges
or values cause setup exit 2. Check the setting and source line before changing profiles.

[Backend selection](../runtime/bridges/hw/hw_backend.rs) resolves the caller's explicit
choice, then `hw-backend-<bridge>`, `hw-backend` and finally `samsung`.
`treble` uses standard HALs, evdev capabilities and named sysfs paths. `auto` resolves
by host. The switch script's own clock and backlight handling is separate.

- Bridge names are `backlight`, `battery`, `thermal`, `haptics`, `touch`, `keys`, `audio`,
  `camera`, `wifi`, `bluetooth`, `display` and `encoder`.
- A missing Treble interface leaves the bridge off unless `hw-backend-fallback=1`
  allows Samsung fallback. Example arguments are `--hw-backend treble --hw-backend-battery samsung --hw-backend-fallback 1`
  or equivalent `--set KEY=VALUE`. Check `hw: <bridge>: backend <name> (<why>)`
  and `hw: <bridge>: treble: missing: <what>`.

### Automatic profile contract

For an unlisted ARM64 phone with complete identity, OneOS can send `status ikernel-metal`
or `switch VERSION 1 takeover ikernel-metal`. It sets `ONEIOS_ENGINE=ikernel`,
`ONEIOS_SESSION_MODE=takeover` and `ONEIOS_REQUIRE_METAL=1` without changing saved choices.
`--host-info` must report `host-info: device=automatic takeover=untested engine=ikernel metal=required`
or the same flags for `galaxy-s22` or `redmagic-11-pro-plus`. Their `devices.json` rows
use `exact_models`, `requires_metal=true` and empty `models` for older clients.
Check device, SoC, board and required manufacturer. Limit native images to 24C69
or 24B156 and recheck before download resumes.

Require successful preflight **and** `Automatic profile: iKernel with hardware Metal required`.
The detached switch checks again and records `control/base/require-metal`. GPU host must
verify [hardware Metal and scanout](../docs/gpu.md#automatic-profile-graphics).
A missing helper, stale library or software renderer cannot pass. All return and
battery guards still apply.

Keep `PREFLIGHT REFUSED: ONEIOS_GPU_UNSUPPORTED: <reason>` in that order for confirmed
incompatibility. Root passes the first 400 characters including the marker through
`@@RESULT ready 0` or switch refusal so OneOS can display **GPU not supported** and keep
logs local. Timeouts, missing tools and unexplained failures retain ordinary reporting.
