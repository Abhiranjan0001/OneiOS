# Android takeover and session health

[Boot guide](booter.md) · [Switch and startup](../oneos/startup.md) · [Return to One UI](../oneos/recovery.md)

Use this reference to interpret an existing session or investigate a
failure. For an ordinary boot, follow the [installed-system checks](build/phone.md#boot-an-installed-system).
Keep the image, Data, settings and engine in place.

## Protect the return path

For hosted XNU and iKernel, hold **both volume keys for three seconds**
or use `oneios-tool phone return`. For a VM, follow the
[Gunyah return procedure](../oneos/startup.md#4c-gunyah-readiness).
A return request alone does not establish recovery. Check the
[return gates](../oneos/recovery.md#return-gates) and Android stability.

- Never grab side keys. Keep the watcher and backup readers independent of
  the guest. Only hosted XNU may grab the eligible `sec_touchscreen`.
- Keep helpers inside the mount namespace and session cgroup. They must
  tolerate forced termination. Signal only owned processes. The factory
  can kill only its own process group.
- Keep hosted threads out of realtime classes, at nice −10 or lower
  priority. Only iKernel has a [bounded realtime exception](../CLAUDE.md#realtime-scheduling-exception).
  Never lower OOM scores. Native `guest-oom-first` raises the iOS process
  tree to at least 800 while the supervisor and GPU host keep their
  inherited scores.
- Hosted return uses `XH_HALT_RETURN`. Native launchd can request a
  [guest halt or restart](native-supervision.md#process-supervision-and-teardown)
  through Darwin `reboot(2)`. Guests and helpers must never write `/sys/power`,
  use `sys.powerctl` or invoke Linux `reboot(2)`. Only the external recovery
  path owns the Android failsafe.

**Battery at or above 55 °C must request return on every takeover device.**
Hold the 60% CPU ceiling or any stricter limit until return, even after
cooling or when the case is cool. Check `control/cpu-cap.log` for active
policy and clock readback, `control/cpu-cap.level` and
`session/return.request`. The switch checks case and battery every two
seconds. Invalid readings interrupt recovery without relaxing a limit.
Case alone cannot trigger thermal return. See [the thresholds, hysteresis
and S25/S26 policies](hardware-power.md#takeover-clock-and-return-policy).
The [hosted thermal step](booter-machine.md#thermal-response) runs separately.

A forced exit releases descriptors and the touch grab. Inspect what can
outlast it before any separately authorized repair.

| State | Expected handling |
| --- | --- |
| `vm.max_map_count` | The hosted increase can last until the next Android reboot. |
| WLAN offloads and IPv6 | Clean shutdown restores GRO and `disable_ipv6`. If interrupted, preserve `session/wifi.state` and follow [Wi-Fi recovery](../oneos/recovery.md#return-gates). The return script does not invoke `wifictl restore FILE` automatically. |
| Tap routing | Closing the process removes the tap. Check for residual rules and iptables chains normally removed by [`oneios-net.sh down`](../runtime/bridges/net/oneios-net.sh). |
| CPU and GPU limits, swappiness, services, USB | Check saved `control/base/` values against [return records](../oneos/recovery.md). Report a forced reboot separately. |

## Determine the active session

`--mode takeover` means the OneOS session. `session-mode=takeover` adds
Android service stops, exclusive touchscreen handling and watchdog
policy. This distinction also applies to the original YMGPwcca/OneOS
Framework takeover design. Read the selected [engine](architecture.md#engine-selection)
and the switch's actual arguments before using profile defaults.

1. **Check the manager.** For hosted XNU, [`oneios_switch.sh`](../runtime/scripts/oneios_switch.sh)
   starts with `hosted` and uses the app's mode when supplied, otherwise
   the last staged `session-mode` setting. It passes the chosen mode
   explicitly. In [#134](https://github.com/akshaynexus/OneiOS/issues/134),
   an omitted override left SurfaceFlinger running while S24 Ultra
   v0.1.64 tried to become DRM master, failing with errno 16 and exit 2.
   iKernel requires takeover and DRM. Gunyah handles Android separately.
2. **Check the runtime.** [`Config::finish_with`](../runtime/xnuhost/src/config.rs)
   requires `mode=takeover` and `input=1` for takeover. Without an explicit
   selection, the S23, S24 Ultra, S25 family and Snapdragon S26/S26 Ultra
   rows request takeover in input-enabled OneOS sessions. Bench or
   input-free runs normally stay hosted. Explicit takeover there fails.
3. **Check profile evidence.** `--host-info` runs before service stops.
   `takeover=yes` reflects a tested flag in the [table](../runtime/bridges/hw/host_device.rs),
   separate from the default setting. For example, S22 Ultra has the flag
   without a takeover default. `untested` logs a warning. Older runtimes
   through 0.1.94 could report `no`. That answer or missing `--host-info`
   blocks takeover. A profile match alone never establishes official support.

### Automatic profiles

A complete, unmatched model and codename can yield
`device=automatic takeover=untested engine=ikernel metal=required`.
Check [device matching](hardware-platform.md#7h-the-host-device) and
[the automatic profile contract](../oneos/recovery.md#automatic-profile-contract).
The summary allows 323 bytes for non-personal tokens within a 400-byte
line. It reports form factor, base, match reason, GPU probe, udmabuf,
panel, backend and haptics. RAM, ISA, SoC, platform, panel modes,
backlight, Wi-Fi and touch details appear when available and space permits.

An unlisted Fold8 (`SM-F976`, `q8q`) can select `galaxy-fold7` by fold
family. Only portable defaults transfer, including selected sensor rate,
RAM reserve, Treble haptics, fallback and panel dimensions. Never inherit
tested status, `gpu=2d`, `clocks-top=oneui`, guest arguments, pen,
firmware profile, rotation or brightness caps. A non-primary KMS card
or `drm-amdgpu` selects Treble display. The parser accepts suffixes
such as `1080x2340x120xvi`, `1260x2800x60cmd` and `1080x2340120hs`.

Before stopping Android, the switch checks known incompatible identities,
then requires hardware Metal evidence from `ikernel-gpuhost --check-metal`.
`ONEIOS_GPU_UNSUPPORTED` denotes a specific missing capability or known
incompatibility. Timeouts and generic Reims errors have separate diagnostics.
Success records `control/base/require-metal` and propagates
`ONEIOS_REQUIRE_METAL=1`. Conflicting `host-device=none`, hosted or 2D
settings, a disabled or custom GPU host, or missing readiness block startup.
Compare [hardware and first-flip markers](gpu.md#automatic-profile-graphics).

For missing connectors check the card, driver, connector IDs, mode counts
and failure reasons. On Exynos, card0 can be GPU-only while card1 exposes
DSI. Treble searches card0–7. The [Exynos DPU display rule](s24-exynos.md#display)
resets planes and CRTC before modesetting. For linear four-byte SDR use
`stride / 4` for `ADDFB2` width while preserving visible `SRC_W` and
`CRTC_W` to avoid shear or errno 524. The selector, mode parsing and
preflight have host coverage. Verify each device separately.

### Services and touch

The switch owns [service stop lists and memory changes](../oneos/startup.md).
It records running services before stopping them and waits for their
exit. `takeover-stops=default` leaves `mediametrics` running because
AMediaCodec can block in libmediametrics without it. Use the
[session options](booter-options.md#session-controls) to interpret
`takeover-reclaim`, `takeover-swappiness` and `stop-loop`.

`--prop-wait` watches `init.svc.NAME=running` for zygotes, boot animation
and stopped services. The helper samples bionic's area serial before
looking up names, then waits on that serial for up to 60 s. Reading first
prevents missed changes between lookup and wait. The old loop spawned
15 processes/s. Use names containing letters, digits or `._-@:` and values
up to 91 bytes. The helper changes no property and dies with its parent
(`PR_SET_PDEATHSIG`). The switch falls back to one check per second on
older runtimes or errors.

Hosted `touch-exclusive` defaults on for takeover. [`input.rs`](../runtime/xnuhost/src/input.rs)
requires a direct multitouch device named `sec_touchscreen`. A missing
eligible device or refused `EVIOCGRAB` fails startup. A request in
`hw: touch:` alone does not prove ownership. Check `input: touch-exclusive:`
for the actual grab and release. Explicit zero suppresses the grab.
A separate bench exception requires SHM, input on, bridges off and no
key reader.

Release once through the atomic descriptor before joining the reader,
including failed boots and vCPU starts. A blocked device lock must never
delay release. Close-on-exec also ends a grab during guest restart.
The new process must acquire it again. Native input follows the
[iKernel adapters](booter-native.md).

### Hosted memory evidence

Compare `Android takeover: stopped` and `caches dropped` with
`memory: the host at the start`, `ram=auto`, lock results, `tasks: trim:`
and the lowest `MemAvailable`. Apply the [ordinary sizing formula](booter-machine.md#size-the-window)
after the stops. Never count an imported GPU blob twice or cut the return
reserve to meet a target. Zram compaction cannot remove live pages.
Changing its disk size would require a destructive reset.

In a [pre-trim S24 Ultra run](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/booter-takeover.md#L192-L242),
Linux saw 11,084 MiB of 12 GiB installed. Available memory rose from
6,933 to 8,441 MiB during service stops. A late `system_server` exit
may have contributed. At startup 8,458 MiB was available. Locking
4,608 MiB left 3,412 MiB after six seconds, including 438 MiB of other
growth. Available memory bottomed at 2,172 MiB after 126 s, with 662 MiB
of page tables. KGSL owned 2.1 MiB and imported 2.2–2.4 GB.

At 7% hold overhead, 850 MiB for tasks, 256 MiB GPU reserve and 1,536 MiB
headroom, this start fits 5,376 MiB after rounding. A 10 GB allocation
would need about 12,847 MiB available, more than Linux's total. Today's
S24 Ultra profile reserves 2,048 MiB. A guest [memory view](booter-machine.md#guest-memory-view-and-jetsam)
can change limits without adding physical pages.

## Diagnose a blocked host call

In [two v0.1.16 sessions](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/booter-takeover.md#L259-L291)
(kernels `776f6c56613a` and `81b85dd4`), a stackshot panicked in
`DebuggerXCallEnter` after a vCPU failed to answer within `debug-ack`
(about 5 s, hosted 0017). Six vCPUs spun at about 690% of 800%.
The missing CPU was waiting in the old encoder OPEN path while holding
the virtio-media lock. The helper never answered. The underlying
MediaCodec cause remains unconfirmed.

A host call defers IRQ delivery. The blocked vCPU could not answer the
debugger for 80–90 s. The main loop also waited for that lock during
a report. Periodic lines stopped 78 and 92 s before panic, and
`halt` could not finish the session. For current builds check each
boundary independently.

| Boundary | Expected behavior |
| --- | --- |
| [Media helper](../runtime/bridges/encoder/README.md) | Encode opens on the first OUTPUT QBUF, decode at STREAMON. HELLO and writes have 1 s limits, open replies 2.5 s. A timeout kills the helper. After two hangs stop relaunching and leave software encoding available. Check service bits and wait channel. |
| [Virtio health](../runtime/core/src/virtio.rs) | Use a nonblocking lock. Report holds of at least 2 s once per hold with queue and vCPU or device thread, then `free again`. Keep last bad-chain counts while held to prevent unsigned wrap. |
| [Thread handoff](booter-measurements.md#what-affects-handoff-cost) | While the IRQ line stays high and the thread has not returned, retry the kick every 200 ms. Report a rejected `tgkill` once and count repeat kicks. |
| [Panic halt](../runtime/xnuhost/src/hostcalls.rs) | `guest panic:` codes 0–3 mean `panic()`, startup check, fatal kernel fault and nested panic respectively. |
| [Stop watchdog](../runtime/xnuhost/src/session.rs) | `xnuhost-stop` waits on the first stop. After 3 s with no main-loop response it names the blocked step, dumps vCPUs and starts `xnuhost-end`. Only one thread runs teardown. Skip memory and USB reports if the session lock is busy. Close bridges independently. At 60 s force exit with the selected status. |

The watchdog protects a guest panic even if the normal loop hangs.
The [outer return timeout](booter-options.md#shutdown-and-exit-codes)
can still terminate it sooner. Historical host cross-call tests delivered
all 20 SGI 7 requests within 500 ms each, worst 326 µs in C and
311 µs in Rust (122 µs mean). These tests exercise interrupt handoff.
They do not establish end-to-end recovery from a stuck device.

## USB evidence

Compare `usb: state` and `config` with the controller and its UDC state.
`configured` indicates enumeration. `not attached` can mean no cable or
a cable that failed to enumerate. Other states include `powered`,
`default`, `addressed` and `suspended`. Check ADB connectivity separately.

[`usb.rs`](../runtime/xnuhost/src/usb.rs) observes `sys.usb.state`,
`sys.usb.config` and `sys.usb.controller`. It caches property references
and reads values on serial changes. Only a single path component may name
`/sys/class/udc/<controller>/state`. Missing property, failed file read
and invalid controller name appear as `(none)`, `(unreadable)` and
`(not a name)`. Expect changes plus start and stop reports at the
configured `usb-log` sampling interval.

This reader cannot repair a gadget. The [switch watcher](port-handoff/usb-watcher.md)
owns bounded repair, including the SM-S928 second-attempt ADB-only
fallback after a rejected Samsung `sec_charging,adb` rebind. The
[optional native mux](usb.md) adds FunctionFS separately. Preserve the
saved One UI configuration as the [return target](../oneos/recovery.md#6a-usb-and-adb-during-a-session).
The fallback has host coverage only.

## Read a saved session

Use the [log commands](../tools/oneios-tool/commands/log.md) on a saved
`xnuhost.log`. Keep personal identifiers and private content out of reports.

```sh
oneios-tool log summary xnuhost.log
oneios-tool log timeline xnuhost.log
oneios-tool log summary xnuhost.log --since +120
oneios-tool log summary xnuhost.log --last 60
```

1. Match `versions:`, `host:` and `switches:` to the same boot.
   [Version parsing](../runtime/xnuhost/src/imageset.rs) reads up to 4 MiB
   each from `runtime.json` and `manifest.json`. Runtime version, Git prefix,
   dirty state and kernel build ID come from the package. The kernel
   SHA-256 prefix (12 hex), image OS, version, build and format come from
   the manifest. This line performs no fresh kernel hash. App version code
   uses `ONEIOS_APP_VERSION_CODE`. `unknown` means unreadable or invalid,
   `none` means no kernel declared. Check the effective engine.
2. `switches:` reports [runtime settings](switches.md) and guest argument
   words. The logger caps text at 1,023 bytes. `cpu-ui-hold-ms` and
   `frame-gap-probe` appear early. Verify truncated settings separately.
3. For hosted XNU follow `session ABI`, RAM lock, `cpu0: entering the kernel`,
   Darwin, BSD root, `load_init_program`, launchd boot tasks, virtio driver
   startup, backboardd opening the framebuffer, swap 1, first guest frame,
   `guest ready:` and touch. Treat a first mention of SpringBoard or
   backboardd as indirect evidence. Use [iOS logs](agent-workflows.md#phone-diagnostics)
   for launchd job exits, disabled jobs and crash loops.
4. Compare layer-specific counters before the last transition. End with
   [shutdown records](booter-options.md#session-logs) and the watcher outcome.

| Layer | What to compare |
| --- | --- |
| Tasks | `tasks: 60 s:` creations, kernel exits, spontaneous deaths, fatal traps, refusals and live/peak counts. Inspect wait status and signals. Detailed records are bounded to the first 32 spontaneous deaths and 64 fatal traps. |
| Memory and disks | `memory:` host pressure versus `oneios-mem:` and guest kills. Compare disk roles, 30/60 s counts, slow flushes, `nx_mount` and `apfs_*`. |
| Virtio | Driver up, FAILED or reset. In 60 s windows distinguish chains taken but never returned from posted chains never taken. Check the episode's recovery line. |
| Display and GPU | `display:`, `display-damage:`, `frame:`, `gpu:` and `oneios-gpu-report:` over matching 10 s windows. Compare guest intervals, submission, GPU time, retirement to flush, helper ACK and touch to next flush. |
| CPU and heat | `perf:`, `cpuN:`, `oneios-cpu:`, `oneios-top:` and `thermal: 30 s:`. See [counter interpretation](booter-measurements.md#read-the-counters). |
| Input | Node names and axes, touch merges, power-key edges without autorepeat, kernel drops, guest buffer starvation, `oneios-hid:` reports, client and drop counts. A full 1,024-event backlog drops oldest events until guest buffers return. |
| Connectivity | `wifi:` and guest `ONEIOS WIFI:` counts, Bluetooth startup and USB changes. Startup alone cannot confirm pairing or traffic. |
| Audio, camera and feedback | Compare helper startup with speaker running/closed, camera roles and stream counts, encoder events, haptic requests/played/failed, battery listener and brightness changes. |

Historical direct frames exposed two misleading counters. In one trace,
all 66 touches claimed no frame while the helper showed 153 frames/10 s.
The first frame at 51.4 s became ready at 171.5 s because the host tested
a black staging buffer. Posted frames now complete touch waits and
`blob_lit` samples guest pages. The same trace's 28 error lines were
drm2kgsl warnings. Current logging reserves `E` for renderer errors.

Host coverage includes `session_mode`, `propwait`, `usb_line`,
`the_grab_lines_and_one_release`, `health_held`, `health_held_keeps_bad_chains`,
`tasks_health_line`, `a_posted_frame_ends_the_touch_wait` and `three_d`.
These checks cannot verify sensor readings, input ownership, delivered
frames or a successful physical return.
