# Native process supervision and display

<a id="process-supervision-and-display"></a>

[Native runtime](native-runtime.md) · [First switch](native-startup.md) · [Targeted updates and rollback](build/v54.md#choose-the-component)

## Full resources and bounded realtime

[Native startup](../runtime/xnuhost/src/ikernel_host/options.rs) widens affinity
to online CPUs within the session cpuset before spawning children. Processes
allocate Linux memory on demand. There is no guest RAM block, prefault, `mlock`
or OneiOS `memory.max` limit. The switch keeps `ram-session-reserve` for return.
Only standalone iKernel takes optional [per-program CPU lists](port-handoff/idroid-exec-cores.md).
The switch supplies neither `--p-cores` nor `--e-cores`. Touch boost stays within
the allowed CPUs.

```text
ikernel: cpus=N ram=all gpu=uncapped cpufreq=uncapped memory.max=none lock=off return-reserve=RMiB realtime=on
```

This startup line describes resource allocation. [Thermal safeguards](hardware-power.md#takeover-clock-and-return-policy)
remain active. On takeover a battery reading ≥55 °C requests return and holds
a CPU ceiling of 60% or lower until return.

[Realtime scheduling](../runtime/xnuhost/src/ikernel_host/realtime.rs) requires
readable, enabled kernel throttling. xnuhost never writes `sched_rt_runtime_us`.
Only iOS time-constraint and realtime `USER_INTERACTIVE` threads can use FIFO 1–40.
The iKernel tree gets `RLIMIT_RTPRIO=40` when granted (otherwise 0), `RLIMIT_RTTIME`
200 ms soft and 1 s hard, and `RLIMIT_NICE=28` (nice −8). Children drop
`CAP_SYS_NICE` before exec. Only the return guard can run at FIFO 50 with
`SCHED_RESET_ON_FORK`. Set `ikernel-realtime=0` to disable the band.

[The GPU host](../runtime/xnuhost/src/ikernel_host/run.rs) always uses the fair
scheduler. `cfs_only()` preserves the nice limit, sets `RLIMIT_RTPRIO=0` and
leaves `RLIMIT_RTTIME` unlimited so shader compilation cannot enter FIFO or
trigger the realtime CPU limit.

<a id="process-supervision-and-teardown-runrs-supervisorrs-childlogrs"></a>

## Process supervision and teardown

1. [xnuhost](../runtime/xnuhost/src/ikernel_host/run.rs) becomes a child
   subreaper, handles TERM, INT, HUP, QUIT and CHLD through `signalfd`,
   opens DRM, starts device readers and listens on `@oneios-scanout`.
2. With a GPU host configured, require `gpu-host: listening on @oneios-ikernel-gpu`
   or, for `ONEIOS_REQUIRE_METAL=1`, `gpu-host: hardware Metal ready on @oneios-ikernel-gpu`.
   Check [automatic profile preflight](../runtime/ikernel-gpuhost/PROTOCOL.md#automatic-profile-startup)
   separately. A broken pipe, child exit or 15 s timeout triggers cleanup.
3. Start iKernel after checking the GPU host is alive. Each child gets
   `PR_SET_PDEATHSIG(SIGKILL)` and a log reader. Announced links connect
   on demand. Read `xnuhost.log` for the first failed stage.
4. [The supervisor](../runtime/xnuhost/src/ikernel_host/supervisor.rs) sends
   launchd TERM on the first stop signal. A second signal or `return-graceful-ms`
   expiry forces teardown. Launchd or required GPU host exit also ends the
   session. Stop bridges, release scanout, reap descendants and drop DRM master.

Guest PID 1 can halt or restart through Darwin `reboot(2)`. This ends the guest
without rebooting Android. Other processes get `EPERM`. `RB_PANIC` still fails.
On [S23 Ultra #469](https://github.com/akshaynexus/OneiOS/issues/469), launchd
asserted on `ENOSYS` (0x4e) over 17 minutes after a Settings watchdog. The
teardown trigger is unknown. Host coverage only. Check `guest reboot requested by pid 1`,
`launchd ended (exit 0)`, `ikernel: end: ... exit 0` and return to One UI.

### GPU memory pressure

The [Android GPU host](../runtime/ikernel-gpuhost/src/pressure.rs) watches
100 ms of memory stalls in two seconds. It purges unused bionic pages only
when `MemAvailable` is below 12% of `MemTotal`. Missing samples skip purge.
If a new worker cannot start, only its client disconnects. The first failure
in a streak is logged. This does not cover driver allocation failures or OOM kills.

[#314](https://github.com/akshaynexus/OneiOS/issues/314),
[#316](https://github.com/akshaynexus/OneiOS/issues/316) and
[#317](https://github.com/akshaynexus/OneiOS/issues/317) showed jetsam then
GPU host signal 9. Neither sender nor allocation site was identified. On S24 Ultra
24B156 with native cellular, a 248 s run logged `memory pressure: PSI reclaim armed`,
26,662 swaps and a successful return. It exercised neither jetsam nor purge.
[Host coverage includes a disconnect during import](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/native-supervision.md#L23-L58).

<a id="hardware-adapters-bridgers-panelrs-touchrs-sensorsrs-devicesrs-unixlinkrs"></a>

## Hardware adapters

| Link | Contract |
| --- | --- |
| [Panel](../runtime/xnuhost/src/ikernel_host/panel.rs) | `panel link on ADDR`. A persistent strip pool converts fallback `IDFB` RGBA to BGRX. `IDPW` controls backlight and touch power, restored on exit. |
| [Touch](../runtime/xnuhost/src/ikernel_host/touch.rs) | No `EVIOCGRAB`. Protocol B sends `IDTM` and `IDTC`, resyncing via `EVIOCGMTSLOTS` after `SYN_DROPPED`. Protocol A matches tracking IDs at `SYN_MT_REPORT` and lifts omitted contacts (HONOR `input_mt_wrapper`, #509). Check protocol, first frame and read-only Android `.idc` orientation. `IDKY` excludes repeats. Power wakes touch. One UI still sees side keys. |
| [Motion](../runtime/xnuhost/src/ikernel_host/sensors.rs) | SSC over QRTR. `IDSR` sets accel, gyro and magnetometer rates (`IDTM` and `IDSN`). Sensor 5 sends orientation 1–6 on gravity changes with 60° hysteresis, even without DeviceMotion. `IDDM` uses six-axis Mahony fusion. `IDCM` adds calibrated magnetic heading. |
| [Battery and torch](../runtime/xnuhost/src/ikernel_host/devices.rs) | `inotify` watches `battery.sock` and `torch.sock`. Take shared `flock` on `PATH.lock` before connecting. `IDBT` sends on connect and change. `IDTR` uses `bin/oneios-camera`, replies `IDTS` and turns the LED off on close. |

### Audio and microphone

[The native driver](../tools/oneios-tool/crates/oneios-tool/src/build_ikernel_guest.rs)
uses packed 48 kHz stereo S16LE, four bytes per frame, for both speaker formats.
`WriteMix` rejects mismatched strides. Nonempty blocks go to `/dev/idroid-audio`
with one interrupted-write retry and no queue wait. The 4,800-frame timestamp
period defines the clock, independent of callback length. Restart changes its seed.

[Hostlink](../runtime/ikernel/src/hostlink.rs) sends a 16-byte `IDAU` header
before PCM on every TCP connection. Blocks have no further headers or timestamps.
It drops partial frames, records over 64 KiB and records arriving with over
200 ms pending. `IDVL` preserves unity stereo, scales lower volume and duplicates
mono for `bin/oneios-audio`.

Boots 35–36 logged `48000 Hz, 2 channels, 16 bits` before these fixes. Boot 36
had 37 underruns, 2,848 dropped frames and `slips +14794/-815`. Host tests
checked opposite-channel ramps through the driver and socket reconnects.
[Playback quality needs separate phone evidence](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/native-supervision.md#L78-L104).

Only iPhone audiomxd opens the private PCM and demand FIFOs. `DigitalMic`
requires both at startup. [MicLink](hardware-audio-capture.md#native-microphone)
prepares stopped input, duplicates mono in 5 ms periods, queues at most two
cycles and drains unread audio on stop. **The helper can keep capturing and
discarding for 60 s after STOP.** See [privacy controls](../drivers/audio/README.md#native-ikernel-recording-on-the-s24-and-s26-ultra).
`ONEIOS_IKERNEL_MIC=0` omits input. An existing DigitalMic driver needs only the
matching runtime routing fix. For driver changes build
`oneios-tool build ikernel rust guest --guest-parts audio`. Review the broader
effects of [guest synchronization](build/v54.md) before using `--audio-driver`.

## Lock-screen frame info on 24B156

Boot 23 hit `IOMFBFlipBook::swap_frame` (`frame_info_enabled ()`) at 305908.915.
SpringBoard lost the render context at 305909.041. PC `0x187eefa30` was libc abort.
Selector 74 had advertised zero tags.

[The shim](../runtime/ikernel/src/iokit.rs) now lists `Presentation_time`.
Selector 72 registers a type 3 callback and 73 selects its mask. Successful
host and CPU buffer updates report swap ID and Mach handoff time. Pending local
notification suppresses duplicates. Type 5 VSync is independent. Handoff only
estimates presentation. Host coverage only. Verify type 3 registration, repeated
lock and wake, renewed swaps, stable BackBoard and SpringBoard PIDs and no assertion.

## Native session clocks

The guest shares an ARM counter origin and separates Mach system and calendar
clocks. See [TimeSync conversion](port-handoff/boot42-clock.md) and
[stopped-root checks](port-handoff/clockcheck.md).

## Chrono startup on native iPhones

On GPU-backed iPhones, [iKernel](../runtime/ikernel/src/proc.rs) lets the
first stock child wait after resume and before dyld entry. BackBoard's first
`SwapEnd` that starts the swap worker wakes it via shared futex. This proves
submission started. Check physical scanout separately.

| First client | Build | Initial wait | On fallback |
| --- | --- | ---: | --- |
| `chronod` | 24B156 | 18 s | Check [BackBoard recovery](#backboard-that-never-opens-its-input-devices). |
| `chronod` | 24C69 | 18 s | Continue without restarting BackBoard. |
| `callservicesd` | 24B156 | 12 s | Continue independently of Chrono. |

An early wait logs `BackBoard swaps ready` or `bounded fallback` after timeout
or interruption, prefixed with the daemon name and `startup:`. An already-ready
display or relaunch skips the wait and both messages.

[Chrono evidence](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/native-supervision.md#L129-L172) explains the limits. QuartzCore allows five
seconds for display discovery. The [stock job](userland.md#chrono-startup-on-v54)
already had `RunAtLoad` off.

- S24 Ultra Boots 24, 25, 27 and 30 aborted in `query_displays`. Boot 30
  reached it at 316761.945 and first Vulkan frame at 316763.452. Boot 34
  exhausted the old 3 s limit. First swap arrived about 16 s after launch.
- Boot 31 logged fallback at 317155.524 and first frame at 317160.373 without
  an abort. Chrono, SpringBoard and BackBoard PIDs and five ClockPoster IDs
  survived two locks. AOD lasted only 8 and 2 ms. PassbookWidgetsExtension-iPhone
  still exited twice on signal 9.
- [S23 Ultra 24C69 #469](https://github.com/akshaynexus/OneiOS/issues/469)
  aborted at 7541.644, 5.26 s before first swap. The 24C69 wait has host
  coverage only. Verify an early wake, current widget and no discovery abort.

## Call services and BackBoard startup

[S24 Ultra Boot 36](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/native-supervision.md#L229-L252) lost BackBoard to signal 6 at 322362.431.
The replacement launched at 322372.469. At 322373.611 CopresenceCore's
`CPDisplayCloneStateObserver` requested `+[CADisplay mainDisplay]` and
`callservicesd` aborted in `query_displays`. The worker started at 322373.971,
11.54 s after exit. First Vulkan frame followed at 322373.978. The independent
12 s wait addresses the client race. BackBoard's initial exit remains unexplained.

Host-tested only. For this fix only `bin/ikernel` changes. On an early launch
look for `callservicesd startup: BackBoard swaps ready` and the same PID after
scanout. Launchd, BackBoard, CommCenter and its mobile helper start independently.

## BackBoard that never opens its input devices

On [Galaxy S23 #414](https://github.com/akshaynexus/OneiOS/issues/414), 24B156
runtime 0.1.97 stalled at the logo with no HID or display open, no crash and
idle CPU. SpringBoard, audio and Bluetooth waited. The log lacks a causal stack.

**24B156 only, host-tested.** After Chrono fallback the current
[recovery code](../runtime/ikernel/src/proc.rs) allows at most one restart.

1. With zero swaps, check whether BackBoard opened HID. Without HID it can
   restart immediately. With HID open, wait up to 12 s more. A swap cancels
   recovery and logs `backboardd post-HID grace: swaps ready`.
2. If still stalled, recheck swap state and claim the restart once. Look for
   `hangs before it opened the HID services` or `hangs after opening HID with no display swaps`.
   iKernel requests stacks via SIGSEGV and allows 500 ms before SIGKILL.
3. Launchd starts a replacement. Chrono waits up to another 18 s.
   Check `backboardd restart: swaps ready` or `no swap`. On a healthy boot
   expect `panel link on` without recovery. Stack resource limits stay finite
   at most `INT64_MAX`.

## S25 FE SpringBoard startup

[S25 FE #621](https://github.com/akshaynexus/OneiOS/issues/621) had an animation
and swaps. On 24C69 [the helper](../userland/boot-guard/oneios_boot_guard.c)
checks `com.apple.springboard.finishedstartup` and `com.apple.springboard.hasBlankedScreen`
after 90 s. If both are clear it asks the main queue for acknowledgement.
After 30 s more it exits its own process only if unanswered and still clear.
A failed read, reply, blank or completion disarms it. Launchd can restart
SpringBoard once. The replacement has no timer. `oneios-s25-fe-boot-guard=0`
disables this profile-specific guard.

Host coverage only. Verify `S25 FE: arming SpringBoard startup guard once (24C69)`,
a usable Lock Screen and return. A responsive main queue blocked on another
service falls outside this condition.

## An app that iOS's watchdog ends

For FrontBoard or RunningBoard code `0x8badf00d`, iKernel requests just the
main thread's stack via `kDumpSignal` and waits up to 200 ms. Find
`iOS's watchdog ends it: REASON`, then `in a call pc` and `frame` lines.
Shared-cache addresses are unslid. Other kills are unchanged. Host-tested only.

### Bounded diagnostic formatting

[iDroid #4160](https://github.com/tiann/iDroid/commit/0f67e7b4) and
[#4161](https://github.com/tiann/iDroid/commit/f21924e6) bound trap, Mach,
XPC and hexadecimal error fragments. Cursors advance by bytes written.
Truncation and errors terminate safely without allocation. `diagnostic_fragments`
covers full buffers and errors. Logging gates and delivery are unchanged.

## Phone app that opens blank or ignores taps

On SM-S918B 24C69 with native cellular and no usable SIM, Phone waited on
`callservicesd`, then `identityservicesd` and `ctkd`. CommCenter also waited.
An empty AppleKeyStore selector 43 success produced `Unexpected aks_key_type 0`
about every ten seconds. An intermediate unsupported reply restored the keypad
on the contributor's 0.1.114 branch. On 27.3 a blanket refusal still trapped
`identityservicesd` in `KyberObjCAdapter` and hid incoming calls.

[Current native selector 43](../runtime/ikernel/src/aks_soft.rs) implements
software reference keys. Key types are symmetric 0, P-256 4/5, P-384 7/8,
Kyber round 3 9/10 and ML-KEM 13/14. The last two pairs cover 768 and 1024
with `oke` and `okd`. Failures identify operation and type. ML-KEM had OpenSSL
3.6 interoperability checks, round 3 only local round trips. Hosted `25b0619`
used symmetric software references. Neither path establishes SEP attestation
or account sign-in.

[SM-S918B, 2026-12-30](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/native-supervision.md#L253-L279) recorded 14–16 identityservicesd crashes
per session across three runs before the change. Afterward none occurred in
the first two minutes and an incoming call appeared. SMS and mobile data
remain unverified by this check.

## Always-On Display on existing V54 and V68 registries

For iPhone18,2 and iPhone19,4, iKernel supplies missing OLED, burn-in and
always-on-time fields under `/product` and `aot-mode=13`, `aot-linger-time-ms=0`
under `/product/iopm` in memory. It preserves explicit zeros, preferences, host
OLED detection, brightness limits and thermal protection.

[Panel state](../runtime/ikernel/src/brightness.rs) distinguishes `AOTEnable`
from selector 68 parameter 20. Power-saving changes cannot cancel an active
service request. Parameter-only clients still work. Brief constructor transitions
are expected. Selector 12 requires one scalar. Selectors 12 and 25, swaps,
VSync, brightness and `IDPW` use the same effective power mode.

- With AOD armed, normal power requests go directly to dimmed AOD. Repeated
  Off requests retain the surface and updates under the [OLED cap](hardware-power.md#oled-lock-fades-and-always-on-display).
  Clearing AOT while held cannot flash the panel. Another Off blanks it.
  Disabled AOD blanks immediately.
- Subscribed VSync clients get one tick per second during AOD and wait
  indefinitely on true Off. A shared futex wakes them across processes.
  Wake restores the active rate. AOD omits interactive frame hints and uses
  no host clock redraw timer.

[Recorded requests](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/native-supervision.md#L280-L355) do **not** measure physical refresh or power.

| S24 Ultra boot | Observation |
| --- | --- |
| 23 and 31 | Seven AOT entries on Boot 23 reverted within 3 ms. Both Boot 31 lock requests reverted within 2 ms. |
| 32 | 1 Hz request held 25.449 s. Three scanout frames in 22.29 s. KGSL returned to 231 MHz. |
| 33 | Dimmed for 84.736 s before 120 Hz wake. Samsung allowed 1–120 Hz, `vrr` was `120 1` and `alpm` zero. |

The later Off hold has socket and swap-queue host tests. S23 and S24 Ultra
captures did not exercise it. Reopen **Settings > Display & Brightness** after
each choice. Check disabled Off and enabled `panel power aod (dimmed), refresh 1 Hz`.
If `display off asked during AOD -> panel stays in AOD` appears, verify two
visible minute changes, subscribed `display vsync`, power-key and supported
double-tap wake, `AOTEnable -> display power ON`, stable PIDs and return.
Compare panel-driver refresh with accepted flips.

<a id="zero-copy-dma-buf-kms-scanout-scanout_linkrs-displayrs"></a>

## Zero-copy DMA-BUF KMS scanout

Use the [wire contract](../runtime/ikernel-gpuhost/PROTOCOL.md) for packet
offsets, HDR validation and reconnects. [The receiver](../runtime/xnuhost/src/ikernel_host/scanout_link.rs)
accepts one GPU host on `@oneios-scanout` via Unix `SOCK_SEQPACKET`. Packets
are 64 bytes, little-endian, with at most one `SCM_RIGHTS` descriptor.

| Message | Action |
| --- | --- |
| HELLO / READY (`OSHL` / `OSRD`) | Report `SHOWING` and `refresh_mhz`. Stop clears `SHOWING`. |
| BUFFER (`OSBF`) | Import gralloc once per 64-bit ID via `PRIME_FD_TO_HANDLE` and `ADDFB2`, including non-linear modifiers. ABGR8888 can fall back to XBGR8888. Log failed imports once and release affected frames. |
| FRAME (`OSFR`) | Submit nonblocking atomic KMS. Plane `IN_FENCE_FD` covers primary and split planes. KMS waits on the acquire fence. Close it after success. On `EBUSY` retry on fence readiness or replace the pending frame. |
| RELEASED (`OSRL`) | Standard DRM uses the replacing commit's fence. Qualcomm self-release can use the previous frame's own `output_fence`. Skipped frames return their acquire fence. Blank or stop uses the restoration fence when available. |
| FORGET (`OSFG`) | Retire the ID after pending and displayed use ends. Disconnect or stop restores the dumb framebuffer, releases held frames and closes imported resources (`RMFB`, `GEM_CLOSE`, dma-buf). |

After Reims acknowledges close and drops holds, context slots and IDs can be
reused while detached pages clear. Only cleared blocks return to the allocator.
Failed closes quarantine resources. [iDroid #1188](https://github.com/tiann/iDroid/pull/1188)
has host coverage. Phone app-open timing remains unmeasured.
