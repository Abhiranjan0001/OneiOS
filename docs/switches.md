# Runtime settings

Start with the [installed engine](architecture.md#engine-selection) and [device profile](hardware-platform.md).
A normal boot preserves both. Tables show generic values for the current source.
A profile or explicit setting can change them. Check the **installed runtime's** catalog
before applying advice from another build.

## Change one setting

1. For a local draft, use `oneios-tool switches --json --runtime DIR` and
   `oneios-tool conf lint FILE --runtime DIR`. Without `--runtime` these commands
   use the host tool's catalog. See [configuration commands](../tools/oneios-tool/commands/configuration.md).
2. For an authorized phone change, confirm the target and stop iOS.
   Save `oneios-tool phone conf show` privately, including whether the key was absent.
   Review [precedence](booter-options.md#check-settings) and [boot arguments](booter-options.md#guest-boot-arguments).
3. Run `oneios-tool phone conf set KEY=VALUE` and read it back with `oneios-tool phone conf show`.
   The mutable `/data/local/tmp/oneios/config/xnuhost.conf` overrides image settings.
   It needs no rebuild, staging or manifest edit.
4. On the next requested boot, compare `host:`, `versions:`, `switches:`, `boot-args:`
   and the consumer's log. `not at the default` highlights overrides. The catalog's
   `line: false` entries are absent from `switches:`. Verify the behavior separately.
5. If a check fails, stop further changes. Restore the saved value with `conf set`
   or use `oneios-tool phone conf unset KEY` if it was absent. Check for other edits
   first. A persisted launchd change can need [additional recovery](#camera-daemon-and-flashlight).

## A sample `xnuhost.conf` fragment

A local draft for hosted XNU might contain only these changes. Do not copy a full
catalog into a session. It would override device defaults.

```text
display-post=serial
boot-args-add=oneios-hid-lock-key-delay=150
```

`display-post` changes the SHM helper. The second line restores the guest's 150 ms
power-key delay. Merge with existing words. Replacing `boot-args` replaces the
entire command line. The current limit is 4,095 bytes plus NUL (1,023 plus NUL
for older kernels). An existing word takes precedence over an addition.

## Read the tables

- Use `0` and `1` for booleans. The xnuhost flag parser also accepts `no`/`yes`
  and `false`/`true`. Kernel and plug-in arguments have their own parsers.
- [CLI and configuration keys](booter-options.md) include controls outside the
  [Switches catalog](../runtime/switches/src/lib.rs). Known keys with invalid values
  fail setup even where malformed lines and unknown keys only warn.
- [S24 Ultra defaults](../runtime/bridges/hw/host_device.rs) include takeover,
  `display-ack=send`, `gpu-level=hold`, `gpu-anim-hold-ms=1200`,
  `cpu-ui-hold-ms=250`, `sensors-hz=20` and `ram-session-reserve=2048M`.
  DRM takeover also selects `gpu-kgsl-ui-rb=1`. Keep the 640 thermal clamp
  and 30,000 ms relaxation dwell. A matching chipset alone does not select this profile.
- A setting's presence establishes parser support only. See the
  [original switch-by-switch measurements and provenance](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/switches.md#L27-L140)
  for the tested builds. They predate some profile changes.

## Configuration keys

### Android takeover

| Key | Values | Base | Behavior and exceptions |
| --- | --- | --- | --- |
| `session-mode` | hosted, takeover | `hosted` | The [switch](../runtime/scripts/oneios_switch.sh) manages Android resources. iKernel requires takeover. Hosted XNU can use either mode. |
| `takeover-stops` | default, none, LIST | `default` | Stop cameraserver, mediaextractor, media.tuner, perfmond and wificond. Keep mediametrics for codecs. `none` clears this list. DRM can still stop SurfaceFlinger and the composer. See [allowed lists](booter-takeover.md#services-and-touch). |
| `stop-loop` | wait, poll | `wait` | Wait on init properties. The legacy fallback reads `getprop` once per second. |
| `takeover-reclaim` | 0, 1 | `1` | After stops, sync, drop caches and compact zram before sizing RAM. Cleared caches cannot be restored. |
| `s25-case-cpu-cap` | 0, 1 | `0` | SM-S931B, pa1q, SM8750 only. `lrp` at 45/47 °C caps CPU clocks at 80/60%. |
| `takeover-swappiness` | keep, 0–200 | `keep` | Save and restore `vm.swappiness`. Hosted XNU leaves it alone by default. iKernel uses 0 unless overridden. |
| `clocks-top` | hardware, oneui | `hardware` | `oneui` preserves Android CPU ceilings with a 60% floor before thermal limits. S25 and S26 Ultra use it. [Issue #121](https://github.com/akshaynexus/OneiOS/issues/121) recorded 4.47 versus 3.28 GHz and 55.7 °C case. |

Keep [return safeguards](hardware-power.md#takeover-clock-and-return-policy) active on every phone.
Battery at or above 55 °C requests return and latches a 60% CPU ceiling or a stricter
active limit. A cooler case cannot clear it.

### Hosted CPU and memory

| Key | Values | Base | Behavior and exceptions |
| --- | --- | --- | --- |
| `task-trim` | 0, 1 | `1` | Drop idle host mappings. [Sizing](booter-machine.md#size-the-window) budgets 150 awake tasks. Under pressure use at most 10 s idle and a 30 s re-trim cooldown. The previous 512 MiB margin and 2 s threshold caused repeated trimming in v0.1.49. |
| `ram-ondemand` | 0, 1 | `0` | Experimental lock-on-fault with free reporting conflicts with the fixed RAM requirement. Keep prefault, `mlock` and `ram-giveback=0`. |
| `timer-coalesce` | 0, 1 | `1` | Rearm a vCPU timer only for an earlier deadline. Ignore early signals after defer or cancellation. |
| `non-pac-emu` | auto, 0, 1 | `auto` | ARMv8 compatibility for older CPUs. See the [Mi A3 results](laurel-sprout.md). |
| `a64-table` | PATH | `auto-discover` | Optional A64T v1 page table for [compatible guests](a64-lowering.md). The host can discover the sidecar. |
| `ram-fit-terms` | tasks, old | `tasks` | `old` selects 768 MiB locked or 1 GiB unlocked headroom, 8% page tables and no task or hold cost. Explicit terms still win. With trim off this matches v0.1.19. |
| `uclamp-rule` | work, all | `work` | Boost frame work only, zero for idle, background and utility. `all` broadens the boost to every started vCPU and non-background iOS thread. |
| `cpu-ui-hold-ms` | 0–10000 | `0` | With `work`, hold the last interactive clamp across idle intervals for this many milliseconds. |
| `frame-gap-probe` | 0, 1 | `0` | Sample per-vCPU `schedstat`, guest turns, idle and runqueue wait between flushes. Account for [measurement overhead](phone-benchmark.md#interpret-the-report). |

### Graphics and display

| Key | Values | Base | Behavior and exceptions |
| --- | --- | --- | --- |
| `gpu-down` | governor, bottom | `governor` | Leave peak when a frame fits the estimated governor clock. `bottom` tests against the slowest level and can keep the GPU at peak. |
| `gpu-kgsl-ui-rb` | 0, 1 | `0` | Use KGSL priority 8 outside Android’s UI ring. Value 1 uses priority 4 for render server and foreground app. See the [DRM exception](../runtime/xnuhost/src/config.rs). |
| `gpu-off-level` | 0, 1 | `1` | Hold `KGSL_CONSTRAINT_PWR_MIN` while the display is off. Zero leaves standby wakes to the governor. |
| `gpu-blob-entries` | 16384–65532 | `65532` | Maximum 3D blob entries. 16,384 refused an 80 MiB blob of separate pages. A refused blob must never abort teardown. |
| `display-resolution` | auto, balanced, native | `auto` | [iKernel](native-supervision.md) uses the profile. `balanced` requests 1179×2556 @3x (S25 Ultra). `native` requests full panel @3x. Explicit dimensions win. |
| `display-hz` | auto, 60, 120 | `auto` | S24 Ultra targets 120 Hz, S25 Ultra 60 Hz. Explicit `hz` wins. Check heat and achieved refresh independently. |
| `display-post` | apart, serial | `apart` | Read while posting. `serial` waits for the previous post. See [SHM helper](../runtime/display/README.md). |
| `display-present` | ahb, window | `ahb` | Prefer AHardwareBuffer with window fallback. `ONEIOS_DISPLAY_PRESENT` wins. Based on YumikoHayamato/OneiOS `cdb297bbf`. |
| `display-drm-gpu-blit` | 0, 1 | `0` | Experimental atomic DRM/Vulkan copy, off on all profiles. Requires confirmed retirement. Even fallback to CPU suppresses early acknowledgement when requested. |
| `display-ack` | done, send | `done` | `done` waits for copy (1.3–5.7 ms observed). `send` answers on queue while SHM has fewer than three earlier unconfirmed frames or the DRM mailbox is empty. Backpressure restores `done`. Above 60 Hz this can add `sheng-vsync-grid=1`. |
| `astc` | 0, 1 | `1` | Expose `APPLE2` and `MTL2,2` fallbacks. A55 and A56 disable them. Device-tree changes can invalidate identity caches. |

Compare [pacing](gpu-pacing.md) and [phone results](gpu-measurements.md) on the same
backend. A flush acknowledgement and a confirmed presentation measure different events.

### Wi-Fi and video

| Key | Values | Base | Behavior and exceptions |
| --- | --- | --- | --- |
| `wifi-ring-wait` | 0, 1 | `1` | Wait for a receive-ring kick, up to 20 ms for data or 50 ms for station traffic. Zero drops immediately. |
| `wifi-send-wait` | 0, 1 | `1` | On `EAGAIN` wait for send capacity, bounded at 256 frames and 20 ms. Zero fails immediately. |
| `wifi-buffers` | 0, 1 | `1` | Request 4 MiB receive and 1 MiB send buffers on the `wlan0` packet socket. Zero uses kernel defaults. |
| `wifi-joined-scan` | cache, low, plain | `cache` | Reuse joined-scan results up to 120 s, then request low priority. `low` always requests it. `plain` omits flags. |
| `encoder-10bit` | main10, 8bit, nv12 | `main10` | Accept P010 and try HEVC Main10. `8bit` keeps P010 but uses its high bytes. `nv12` withdraws P010. |
| `encoder-warmup` | 0, 1 | `1` | Open HEVC on first virtio-media session. Zero waits for encode. Binder workers and the open watchdog remain. |
| `decoder` | auto, off | `auto` | Offer hardware decode when available. Hosted XNU also needs the encoder device. |
| `decoder-codecs` | LIST | `h264,hevc,vp9,av1` | Comma-separated subset. Omitted formats fall back to software where supported. iKernel reads decode controls independently. |
| `decoder-av1-seq` | 0, 1 | `0` | Keep only the last leading AV1 sequence header. S25 Ultra sets 1. [Issue #666](https://github.com/akshaynexus/OneiOS/issues/666) has host coverage only. No app toggle. |

Check [network counters](hardware-wifi.md) and [codec capabilities](hardware-video.md).
Hosted media reserves 48 MiB when enabled. Encoder helper test flags are not automatically
xnuhost settings.

### Input and sensors

| Key | Values | Base | Behavior and exceptions |
| --- | --- | --- | --- |
| `touch-rim-mm` | 0–20 | `0` | iKernel snaps only the initial DOWN near the top or bottom edge. MOVE remains raw and UP repeats the last point. S26 Ultra uses 5 mm. |
| `sensors` | off, auto, ssc | `auto` | Probe SSC service 400 over QRTR for motion and front light. `auto` can fall back to rear light. `ssc` disallows that fallback. `off` skips the hub. |
| `sensors-hz` | 5–200 | `50` | Requested accelerometer and gyro Hz. Limit magnetometer to 25. Mi A3 requests 25 and several Galaxy profiles use 20. |
| `motion-coalesce` | 0, 1 | `0` | Bound motion delivery to the requested rate on SM-S911B and SM-S948B. Separately, `s24-motion-coalesce=1` defaults on for SM-S928B and SM-S928U. |
| `sensors-light` | auto, 0–7 | `auto` | `auto` picks the first ambient light sensor whose name and vendor omit “rear”. A number selects the hub index. |
| `brightness-hold-off` | 0, 1 | `0` | Defer nonzero writes until wake. `ONEIOS_BRIGHTNESS_HOLD_OFF` wins. From Clysmic590/OneIOS-s25plus `ddb13693`. |
| `haptic-min-intensity` | 0–1000 | `0` | Skip requests below the threshold. `ONEIOS_HAPTIC_MIN_INTENSITY` wins. From YumikoHayamato/OneiOS `6b1b1976`. |
| `touch-rotate` | 0, 90, 180, 270 | `0` | Rotate iKernel touchscreen coordinates clockwise to match the display. |
| `touch-wake-gesture` | 0, 1 | `1` | Forward existing firmware wake events on supported native OLED takeover phones. Leaves touch power and firmware settings intact. |

See [motion cadence](hardware-input.md#motion-cadence) and
[native wake behavior](native-supervision.md#always-on-display-on-existing-v54-and-v68-registries).
Never grab the return keys.

### Device identity and radio

| Key | Values | Base | Behavior and exceptions |
| --- | --- | --- | --- |
| `product-id` | auto, off | `auto` | Supply V54’s 20-byte product ID on iOS 27 without an identity tree. Rebuild the MobileGestalt cache once. Without it Boot 15e lacked CoreMotion orientation. Preserve supplied identities and iOS 16.5’s iPhone X ID. |
| `memory-class` | off, auto, 0, 1, 2, 3, 4, 6, 8, 9, 12, 15, 16 | `off` | Set CoreUI’s `device-perf-memory-class`. `auto` selects the largest tier fitting RAM up to Apple’s class. `ONEIOS_MEMORY_CLASS` wins. See [class IDs](booter-machine.md#device-tree-and-identity) and YumikoHayamato/OneiOS `d851adef`. |
| `identity-production-fuses` | auto, 0, 1 | `auto` | Gate production identity on the active compatibility kit. `0` keeps development identity. Forcing `1` without the matching kit can strand Setup. |
| `camera-model` | NAME | `ONEIOSV54AP` | Use 3–15 alphanumerics ending in `AP` for `/product` unique-model. `V54AP` disrupted audio. `OneiOSAP` supported audio but lacked the digits 24B156 CommCenter needs. |
| `s26-cellular` | 0, 1 | `0` | BlueOutside’s SM-S948B/m3q/SM8850 experiment requires Android 17 exclusive takeover. [Check the build and sync requirements](cellular.md#opt-in-native-radio-on-the-galaxy-s26-ultra). |
| `native-cellular` | 0, 1 | `0` | Catalog default 0 differs from absence. [Eligibility](cellular.md#native-radio-eligibility) depends on the live model, engine and profile. Explicit 0 wins even over `s26-cellular=1`. |

For [production identity](../runtime/xnuhost/src/session/board.rs), auto requires a permitted
GPU add-on and Apple ID integration, hosted 0124 support and a loaded NGPUADD2 add-on
with nonempty `addons/liboneios-activation.dylib`. Otherwise it keeps development
identity. Check `identity: production-fuses=`. An S25 Ultra on v0.1.63 showed
“Unable to Activate” when forced without the library ([#109](https://github.com/akshaynexus/OneiOS/issues/109),
adapted from brunostjohn/ios-on-switch-lmao `9f681c3358`).

Radio changes may need a separate native guest sync. Do not combine sync or changes
to carrier state with a boot. See [cellular prerequisites and privacy](cellular.md).

### Native iKernel and experimental VMs

| Key | Values | Base | Behavior and exceptions |
| --- | --- | --- | --- |
| `vm-backend` | xnuhost, auto, kvm, gunyah | `xnuhost` | Shared catalog setting. The [standalone runner](gunyah.md#6-switches) defaults to `auto` and tries KVM then Gunyah. It refuses if neither works. |
| `gunyah-mem-mib` | 0–65536 | `0` | Catalog range in MiB. Standalone accepts 512–32,768 or automatic sizing with reserve. Gunyah uses available 2 MiB hugepages. |
| `gunyah-vcpus` | 0–8 | `0` | Zero derives the guest count from host topology. |
| `gunyah-crosvm` | PATH | `empty` | Select a validated binary path or leave empty for discovery. |
| `gunyah-force` | 0, 1 | `0` | Honor refusals. A forced retry can reset the phone. Locked SM8650 firmware remains blocked. |
| `ikernel-features` | LIST | `all on` | Comma-separated `NAME` and `-NAME`, last occurrence wins. Check the [feature list](booter-native.md#idroid-features) for guest and supervisor behavior. |
| `ikernel-realtime` | 0, 1 | `1` | Allow eligible guest FIFO 1–40 only with kernel throttling. [Return guard](native-supervision.md#full-resources-and-bounded-realtime) uses 50. Zero disables the band. GPU host stays on the fair scheduler. |
| `ikernel-hdr` | 0, 1 | `0` | Request negotiated BT.2020 PQ or HLG on [compatible DRM connectors](hdr.md). Experimental, host-tested. |
| `ikernel-gpu-engine` | reims, nativemetal | `reims` | Use Reims by default. [NativeMetal](gpu-native.md) is an explicit native choice on supported Adreno devices. Hosted release selection is separate. |

Gunyah requires explicit engine selection. Stage preflight can load a module and reserve RAM.
A successful VM session normally returns by reboot. See [Gunyah checks](gunyah.md).

## Guest boot arguments

Use these as words in `boot-args-add`. Match the kernel and plug-in to the selected engine.

### Bridges and device services

| Key | Values | Base | Behavior and exceptions |
| --- | --- | --- | --- |
| `oneios-motion` | 0–15 | `0` | Motion mask bits 0–3 select accelerometer, gyroscope, orientation and compass. With hub acceleration and no AppleSPU, xnuhost adds 7 or 15 with a magnetometer. Explicit values win. |
| `oneios-als-spu` | 0, 1 | `0` | With hub light, publish SPU light (`0xff00`, 4), ALSCurveInfo and ambient events. Repost within 15 ms of wake for CoreBrightness’s 250 ms deadline. Zero uses generic HID. |
| `oneios-wifi-rssi` | 0, 1 | `1` | Report `RSSI_CHANGED` to refresh Wi-Fi bars. Zero leaves the join-time reading. |
| `oneios-audio-rt` | 0, 1 | `1` | Request guest time constraints for speaker, mic and Actuator threads (5 ms period and deadline, 2.5 ms budget). This grants no Linux realtime priority. At priority 81 the speaker previously averaged 1.4–1.6 ms late, peaking at 98 ms during pageout. |
| `oneios-audio-curve` | 0, 1 | `1` | Report −36…0 dB in 128 steps. Apply UniXNU-sheng’s `−36 × (1 − step/128)²` dB with step 0 silent. Zero restores the linear −64 dB curve. |
| `oneios-camera-notify` | 0, 1 | `1` | Post StreamStarting, StreamStarted, StreamStopping and StreamStopped. BWFigVideoCaptureDevice waits for StreamStopped. Adapted from Jesvi-iOS. |
| `oneios-codec-irq` | 0, 1 | `1` | Use media event-queue interrupts. Commands finish inline with interrupts suppressed. Keep the polling fallback at 25 ms while streaming and 1 s otherwise. See Droid-VM and UniXNU-droidvm `96e8c1f` and `2cd4c8e`. |
| `oneios-audio-zero-step` | 0–127 | `0` | Mute through step N on either curve, including routes whose slider stops at step 12 (−58 dB). |
| `oneios-hid-lock-key-delay` | 0–1000 | `0` | Set LockKeyDelay in ms for keyboard-conforming HID buttons. Zero delivers power presses immediately. Use 150 for the original delay. |
| `oneios-awdl` | 0, 1 | `1` | Expose `awdl0` when the host Wonder 1.5 bridge reports capability. See [AirDrop limits](airdrop.md). |

A v0.1.29 guest panicked when AppleSPUGestureDriver matched synthetic motion.
[Prelink](../kernel/prelink/README.md) excludes AppleSPU and four dependents. On
older collections containing AppleSPU the host withholds motion and the kernel
skips class registration. Check `sensors: motion:` and `oneios-hid: motion:`.

The mute floor and HID delay use YumikoHayamato/OneiOS work (HID `b4619f8b`).

### Memory, launchd and migration

| Key | Values | Base | Behavior and exceptions |
| --- | --- | --- | --- |
| `oneios-telemetry-jobs` | 0, 1 | `0` | Keep telemetry disabled (0093–0094). One restores the 0053 list and re-enables telemetry jobs, including prior store edits (0096). |
| `oneios-pressure-big` | 0, 1–65536 | `512` | At rising pressure, notify the largest eligible task at or above this MiB threshold first. Zero restores XNU band order in 250 ms steps (0097). |
| `oneios-disable-allowed` | 0, 1, NAME | `1` | Use the LaunchDaemons overlay to honor disabled.plist (19 DisableAllowed keys on V54). Zero removes the copy. A raw kernel word can specify a product name. The catalog accepts booleans. |
| `oneios-nested-exact` | 0, 1 | `1` | Track shared pages per task (1 KiB per populated 32 MiB). Flush only affected tasks and clear those bits. Zero uses coarse block bits. |
| `oneios-upgrade-flush` | 0, 1 | `0` | Keep host mappings when the same page retains or gains access. One invalidates even those mappings. |
| `oneios-fill-fast-fault` | 0, 1 | `1` | Resolve reference and modified faults on fill via `arm_fast_fault`. Zero takes the exception and refill path. |
| `oneios-airfair-deadline` | 0, 1 | `0` | Bound untimed AirFair traffic inside [24B156 migration](migration-24b156-2026-12-04.md) to 30 s per IPC phase (0122). |
| `oneios-app-stage` | 0–2 | `0` | 0123 prepares writable staging for stock apps on upgrade (1) or rebuilds LaunchServices caches from mounted stock apps (2). Use the dedicated system-apps workflow. |
| `oneios-protect-runs` | 0, 1 | `0` | Track up to eight changed runs for user `pmap_protect`. Zero flushes the full range. Compare `perf:` unmaps. |
| `oneios-errno-summary` | 0, 1 | `0` | Bounded per-boot table of nonzero BSD syscall errors. See `oneios-errno-summary`. |
| `oneios-cpu-diag` | 0, 1 | `0` | Summarize madvise and Mach timeouts in `oneios-cpu-diag`. |

The S24 Ultra profile adds `oneios-airfair-deadline=1`, `oneios-fault-around=8`,
`oneios-icons-generation=8`, `oneios-cpufreq-classes=0x3c8`, deferred malloc reclamation
for backboardd and SpringBoard, and [additional job disables](../runtime/bridges/hw/host_device.rs).
Keep device-specific values out of generic configuration.

### Display and animation

| Key | Values | Base | Behavior and exceptions |
| --- | --- | --- | --- |
| `oneios-snapshot-astc` | 0, 1 | `0` | Use ios-garnet’s JPEG (opaque) or PNG snapshots. CPU ASTC can take seconds per picture and trip the 10 s scene-update watchdog. One leaves format selection to iOS. |
| `oneios-dl-full` | 0, 1 | `1` | Run AnimationManager display links at panel rate. Apply the SpringBoard fallback below only to unknown targets. Zero honors every request. |
| `sheng-vsync-min` | 0, 24–120 | `60` | Variable range minimum in Hz. Use 24 or 0 for 24–120 Hz. Fixed rate takes precedence. |
| `sheng-vsync-fixed` | 0, 1 | `1` | Above 60 Hz advertise a single fixed rate. Zero enables a range. Compare refresh logs and achieved cadence. |
| `oneios-complete-on-post` | 0, 1 | `0` | Wait for host copy before retiring a swap while still pipelining presentation. One can reuse either of two surfaces before scanout has finished reading it. |
| `oneios-gpu-role` | 0, 1 | `0` | Hosted 0111 provides runningboardd a role-only IOGPU type 1 client (reads 0, 2, 4 and set-role 33). GPU scheduling stays unchanged. |
| `oneios-display-trim-layers` | 0, 1 | `0` | Remove empty disabled layers at or above MaxNumLayers from swap-submit masks to suppress spurious `SID: 0x0 ... not found` failures (0112). |
| `oneios-screenrec` | 0, 1 | `0` | Control Center screen recording uses the backboardd CPU scaler on supported 24A446 and 24B156 plug-ins. Check `OneiOS screenrec: first copy`. This is independent of host screenshots. |
| `oneios-blur-render-pass` | 0, 1 | `0` | Experimental RT alternative for QuartzCore blur in backboardd. Requires a compatible rebuilt add-on. No phone result. |

SpringBoard promotes interactive requests with minimum ≥20, minimum below maximum
and preferred 30–119 Hz no higher than maximum, or legacy 40–119 fps. Fixed and
idle requests such as 10–120/10 and 15–120/15 keep their rates.

On SM-S928B, [frame pacing](gpu-pacing.md) recorded 100.7 ms median
retire-to-flush on variable v0.1.46 and 3.1 ms on fixed v0.1.48 with no swap timeout.
Both rate and retirement changed. Idle LFD can still produce 100 ms gaps. Disabling
LFD uncap writes (`ONEIOS_DISPLAY_VRR=off`) and host `display-ack=send` are separate.

The S24 Ultra profile enables role handling and recording. ScreenRecord.inc uses
per-target hook addresses, with BGRA/RGhA input and BGRA, 420v, 420f, x420 or xf20
output (YumikoHayamato/OneiOS `5da0d970`, `64cf85c3`, `d80d0198`).

### Metal caches and translation

| Key | Values | Base | Behavior and exceptions |
| --- | --- | --- | --- |
| `oneios-pool-cut` | 0, 1 | `1` | Legacy 624bab3 releases spare pools above the last 10 s need plus eight command buffers. RT has its own reaper. |
| `oneios-idle-spares` | 0, 1 | `1` | Legacy checks parked images and buffers every 2 s (1 s age, 10 s for spare dedicated image blocks). Zero ages them only on cache activity. |
| `oneios-bo-cache-idle` | 0, 1 | `1` | When supported, return idle Turnip BOs after 30 s, or 10 s when the process name contains `Poster`. Check at that interval. CP and GM reports stay at 60 s. |
| `oneios-keep-room` | 0–1024 | `8` | Legacy caps contiguous reserve per pool in MiB. Zero restores the half-block policy (440 MiB pooled for 264 MiB placed). `/private/var/ngpu/debug/keep-room-mib` wins. |
| `oneios-compile-s` | 0, 1–600 | `120` | Unset gives backboardd 20 s and other clients 120 s. Explicit seconds apply to every client. Zero gives all 20 s. S22+ sets 120 ([#485](https://github.com/akshaynexus/OneiOS/issues/485), [#551](https://github.com/akshaynexus/OneiOS/issues/551)). |
| `oneios-m2v-shader-fix` | 0, 1 | `1` | Share dynamically indexed constant tables over 4 KiB instead of allocating per fiber. Lower blob pointer casts and constant GEPs. The translator fingerprints this per-process choice. |
| `oneios-dont-care` | 0, 1 | `0` | RT preserves attachments across interrupted render passes. Enabling DONT_CARE can make a later LOAD see discarded contents. Check both correctness and cost (Droid-VM 0021 measured 37 vs 9 ms for 64 blended 4× draws). |
| `oneios-queue-priority` | 0, 1 | `1` | RT requests high global priority for render-server queues. Zero uses the driver default. |
| `oneios-prewarm` | 0, 1 | `0` | Journal `SOURCE@SPECIALIZED` descriptors in `prewarm2.log`. Replay after 20 s on a utility queue. `oneios-prewarm-max` limits kept and queued states to 1–16,383 (default 1,024). |
| `oneios-prewarm-archive` | 0, 1 | `0` | Answer binary archive misses from kept states or compile a copy asynchronously. Check `native-metal: archive asks`. |
| `oneios-client-cache` | persistent, temp | `persistent` | Allow a sandboxed app to keep shaders in `$HOME/Library/Caches/<app>/m2v`. `temp` restricts cache selection to confstr paths. |

The S24 Ultra profile enables both prewarm options. See [Metal integration](gpu-metal.md)
and [cache lifetimes](gpu-kernel.md#turnip-and-metal2vulkan-retention) for backend
coverage. A request in the boot arguments cannot add support to an older plug-in.

### Service compatibility

| Key | Values | Base | Behavior and exceptions |
| --- | --- | --- | --- |
| `oneios-appleid-compat` | 0, 1 | `1` | BSD-2-Clause-Patent Apple ID, activation and location compatibility libraries. Hosted 0124 checks library presence. Native sessions use the matching kit. |
| `oneios-auth-compat` | 0, 1 | `1` | Hosted account processes (akd, adid, accountsd, cdpd, cloudd and apsd). Check hosted 0136 and installed libraries. |
| `oneios-store-compat` | 0, 1 | `1` | Hosted Store processes (appstored, itunesstored, amsaccountsd and AppStore). Check hosted 0136. |
| `oneios-anisette` | 0, 1 | `1` | Catalog entry for the local provisioning service. Check the staged binary and launchd job. An entry alone does not ensure the service starts or stops. |
| `oneios-fairplay` | 0, 1 | `1` | Software identity service on both engines. iOS 27.3 also looks for AvpFairPlayDriver. Unsupported hardware DRM operations remain unsupported. |
| `oneios-fp-pager` | 0, 1 | `1` | Hosted pager driver and counters. Separate from software device identity. |
| `oneios-fpdec` | 0, 1 | `1` | Catalog entry for the optional local helper. Verify the actual installed kit and service policy independently. |
| `oneios-store-download` | 0, 1 | `1` | Native account and Store integration for free or previously owned items. The hosted shim also has its own environment policy. |

These catalog entries omit `switches:` output. [Hosted provisioning](sapd.md),
[native kit contents](../tools/sapd/README.md) and [guest policy](userland.md)
are independent checks. Never publish identity material, private logs or Apple files.

## Select a hosted Metal add-on

Backend selection belongs to the [guest build](../userland/metal/README.md).
Both `oneios-tool build guest metal` and [release packaging](../tools/oneios-tool/crates/oneios-tool/src/release/runtime.rs)
default to NativeMetal. Use `--metal-rt` for metal2vulkan RT. Downgrading to legacy
`624bab3` requires owner approval. Publishing it also requires `ONEIOS_ALLOW_LEGACY_METAL=1`.
Inspect `NativeAdrenoMetal.runtime`, target and signed hashes. A build never authorizes
[replacing the whole sidecar](phone-staging-flow.md#replace-a-hosted-add-on).

### Diagnose a stale translator build

If the translator differs from its pin plus the recorded patches, check the
[staged build](../tools/oneios-tool/crates/oneios-tool/src/build_metal.rs).
Keep local edits outside its disposable caches. Never combine the patch series.

| Staged file under `build/` | What invalidates it |
| --- | --- |
| `m2v-patches.stamp` | A changed bridge script or patch set, or missing stamp with a dirty translator, resets the staged tree to the pin. Only an ordered prefix is reusable. The [patch list](../tools/oneios-tool/crates/oneios-ios/src/metal.rs) applies 90101, 90102 and 90110 before the compile deadline. Copying files alone never selected them. 0103 did not apply to this stack. |
| `mesa-patches.stamp` | Changed or absent Mesa patch inputs trigger replay from the pin. Check the compiler-inputs manifest and local patches. |
| `mesa-tu-ios27.cross-inputs` | Changed recorded SDK, tool paths or builder inputs require a fresh Turnip configure. Meson option updates alone can miss cross-file changes. |

## Adding a switch

1. Parse once at startup. Keep hot paths cheap. Keep crash fixes (including the
   refused-blob teardown and PID 0 guard), watchdogs and routine telemetry unconditional.
2. Update the [catalog](../runtime/switches/src/lib.rs) and this reference together.
   Include group, title, help, allowed values, validation, default, off value, warnings,
   rollback, source commit and device evidence. The manager reads `lib/switches.json`.
3. Cover acceptance, rejection, config precedence and log output in
   [`the_catalog` and `the_switches`](../runtime/xnuhost/src/config/tests.rs).
   For display settings, check [serial posting and send acknowledgments](../runtime/xnuhost/src/display/tests.rs).
   Keep host results separate from [hardware validation](../CLAUDE.md#verification).
   The [earlier test record](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/switches.md#L219-L324)
   includes configuration, bridge, kernel and translator checks on older builds.

<a id="galaxy-s24-ultra-camera-cpu-spin-workaround-sm-s928b--ios-2721"></a>

## Camera daemon and flashlight

Current hosted kernels restore the saved `com.apple.cameracaptured` entry before
launchd unless an explicit disable wins. No device profile disables it by default.

The [v0.1.69 workaround](https://github.com/akshaynexus/OneiOS/blob/v0.1.69/docs/switches.md#L316-L335)
applied to SM-S928B, 24B156, hosted 3D DRM takeover. Disabling capture stopped
retries for missing Metal pipelines but could also disable the flashlight. The
[fork’s single-daemon test](https://github.com/mirvora/OneiOS/commit/9db0982ae9f3752e0cfe92ffa90b96e47d0db32a)
cut GPU errors from 42 to 2. Later thermal and latency results covered a broader batch.

On an older kernel with affected Data, removing the runtime alone leaves the job
disabled. For an approved repair, merge `com.apple.cameracaptured` into the existing
`oneios-enable-jobs` list in `boot-args-add`. Remove it from `oneios-disable-jobs`
and `oneios-disable-jobs-add`, preserving other labels. Boot the guest once when
authorized. Check the daemon and flashlight. This does not repair the pipeline or
establish preview support.
