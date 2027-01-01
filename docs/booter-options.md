# xnuhost invocation and inputs

[Boot guide](booter.md) · [Runtime settings](switches.md) · [Native iKernel](booter-native.md)

Manage an installed system with [`oneios-tool phone`](../tools/oneios-tool/commands/phone.md).
The following is the [supervisor's ABI](../oneos/startup.md) for hosted
XNU. It runs inside the session namespace.

```text
xnuhost --session-abi 1 --mode takeover --runtime DIR --image DIR --data DIR --session DIR
        [--kernel FILE] [--cpus N] [--ram SIZE|auto] [--boot-args TEXT]
        [--display shm|drm|none] [--gpu auto|3d|2d] [--width W --height H]
        [--hz N] [--scale 2|3] [--display-format bgrx|rgba16f]
        [--no-input] [--input-script FILE] [--no-tasks]
        [--host-device auto|none|NAME] [--host-props FILE] [--host-root DIR]
        [--config FILE] [--set KEY=VALUE] [-v]
```

`--mode takeover` identifies the OneOS session. `session-mode` selects
Android service and input policy. `engine` selects hosted XNU or iKernel.
The manager can select iKernel by passing `--mode ikernel`. Check the
[effective engine](architecture.md#engine-selection) before interpreting logs.
Keep the installed engine and data intact during an ordinary boot.

## Image and configuration

| Input | Meaning |
| --- | --- |
| `--image DIR` | Required [hosted image set](image-format.md). `--kernel FILE` overrides `kernel.kc`, then `kernel.macho`. Accept `MH_FILESET` or `MH_EXECUTE`. |
| Kernel sidecars | Append `.trustcache`, `.vroot`, `.gpuaddon`, `.ramdisk` or `.adt` to the kernel path. [Loader](booter-machine.md#loader) checks placement and format. |
| `DIR/identity.adt` or `identity=FILE` | Optional matching decoded tree. Supplies model, target, board and product. See [generated defaults](booter-machine.md#device-tree-and-identity). |
| Disks | `os.img`, `systemos.img`, `app.img` as present, read-only in order. Explicit `disk`, `disk-rw` and `data-store` entries override discovery. |
| `--data DIR` | Writable sparse `data.img` and `unique-chip-id`. The guest unpacks a tar `data.seed` from the last read-only disk on initialization. A new store can instead receive a copied APFS seed. |
| `--session DIR` | `xnuhost.pid`, `ready`, `return.request`, `display.sock` and logs |

**Protect existing Data.** If the seed might differ from the installed one
or the store may be damaged, stop before boot. Hosted initialization can
clear the volume header on a seed change and format a store with no
recognized APFS header. Preserve the original store and matching image.
A verified image manifest alone cannot establish Data compatibility.

The image's boot add-on wins. Without it, [`addon.rs`](../runtime/xnuhost/src/addon.rs)
looks for `kernel/<build>/gpuaddon` then `kernel/gpuaddon` under the runtime.
Check `NGPUADD2` length, companion `.cdhashes` and each bundle's
`oneios-target` build before trusting the runtime fallback
([#86](https://github.com/akshaynexus/OneiOS/issues/86)).
Hosted 0090 installs both Metal (`addons/`) and capture (`camera/`) components
on Data. [`oneios-tool ios addon`](../tools/oneios-tool/commands/ios.md#boot-add-ons)
builds the file. [`phone addon FILE`](../tools/oneios-tool/commands/phone.md#hosted-patches-and-rollback)
replaces the whole staged sidecar and updates trust. Preserve unrelated
components when composing an individual update.

### Check settings

For ordinary settings, [`Config::finish_with`](../runtime/xnuhost/src/config.rs)
merges these sources from lowest to highest priority.

1. Built-ins and the [host profile](../runtime/bridges/hw/host_device.rs).
2. `image/xnuhost.conf`, then `image/overlay/userland/xnuhost.conf`.
3. `<stage>/config/xnuhost.conf` outside the manifest. The session sees
   `/data/config/xnuhost.conf`. Android sees
   `/data/local/tmp/oneios/config/xnuhost.conf`.
4. `ONEIOS_CONFIG`, then `--config FILE`, `--set KEY=VALUE` and flags
   in argument order. Some bridge-specific environment values have
   their own precedence.

Use `oneios-tool switches --runtime DIR` for a package's catalog and
`oneios-tool conf lint FILE --runtime DIR` for local checks. The three
session files skip malformed lines and unknown keys with `config: warning:`.
Known keys with invalid values fail setup. Explicit `--config` is strict.
For example, a bare `native-cellular` is malformed and an empty
`native-cellular=` is invalid. If enabling it is intended,
`oneios-tool conf fix FILE native-cellular=1` repairs an unambiguous line
and rechecks the file. `oneios-tool conf restore FILE` swaps it with
`FILE.bak`. Use [phone config commands](../tools/oneios-tool/commands/phone.md#settings-and-apps)
separately for staged settings.

### Guest boot arguments

`boot-args` replaces the complete line. This once left S25 Ultra at the
logo. Prefer `boot-args-add` for individual words. Existing `NAME` or
`NAME=VALUE` wins over an addition. User additions precede profile additions
(YumikoHayamato/OneiOS `440abb2`). Older runtimes may reject this key.
For current S24 Ultra values, read the profile, including
`oneios-cpufreq-classes=0x3c8`, `oneios-malloc-reclaim=backboardd,SpringBoard`,
`oneios-gpu-role=1` and `oneios-fault-around=8`.

Hosted patch 0130 allows 4,095 bytes plus NUL. For a 1,023-byte kernel
the host drops trailing labels from the last `oneios-disable-jobs-add=`
list and logs which jobs remain active. An overlong result fails setup.
Check `boot-args:` for the actual limit. See [scale and text fixups](booter-devices.md#display-mode-and-scale)
and [20F66 compatibility](booter-machine.md#device-tree-and-identity).

## Display and input

The tables give generic defaults. Profile values and explicit settings
can differ. For frame ownership, ACK timing and recovery, see
[display and input](booter-devices.md).

| Key | Default | Values and effect |
| --- | --- | --- |
| `display`, `display-format` | `shm`, `bgrx` | `drm` direct scanout, `none` headless. SHM supports `rgba16f` for wide color and EDR. Direct DRM requires BGRX. |
| `width`, `height`, `hz`, `scale` | Panel, 3× | Override guest mode. Use 0 or 24–240 Hz and 2 or 3 pixels per point. |
| `panel-fallback` | 1440x3120@120 | `WxH[@HZ]` only when detection fails. S25, A55 and A56 use 1080x2340@120. |
| `display-resolution` (iKernel) | `auto` | S25 Ultra uses 1179×2556 logical, `native` requests panel geometry. S24 Ultra uses native and Mi A3 uses 720×1560 @2. |
| `panel-rotate` | `auto` | 0, 90 or 270° clockwise on landscape KMS modes. Fold5 profile turns 2176×1812 to 1812×2176 with 270°. `--scanout-turn` sets Reims before device creation. Portrait modes stay upright. |
| `touch-rotate` | 0 | iKernel touch rotation before rim correction, 0/90/180/270 clockwise. [#520](https://github.com/akshaynexus/OneiOS/issues/520) has host coverage. |
| `display-direct`, `display-post` | 1, `apart` | Zero forces memfd copies. `serial` waits for posting before reading another frame. |
| `display-present`, `display-ack` | `ahb`, `done` | AHardwareBuffer falls back to `window`. `send` permits earlier acknowledgement, selected on S24 Ultra. |
| `corner-radius`, `artwork-subtype` | 0, 0 | 0–200 points, zero omits radius. Subtype 0–10000. Zero auto-selects 2340 on 1080×2340 and 2868 otherwise in generated trees. S25 radius 34, S26 radius 39 and subtype 2556 (NoNameBuilder/OneiOS `120df342`, `2a021be7`). |
| `ready-content-wait` | 120 s | 0–480 s after first black guest frame. A lit frame or guest readiness can finish earlier. [Readiness](booter-devices.md#readiness) alone cannot prove interaction. |

## CPU and memory

Use [placement counters](booter-measurements.md#placement-and-clocks) to
verify scheduling. Keep all cores available outside thermal safeguards.

| Key | Default | Values and effect |
| --- | --- | --- |
| `cpus` | Host cores up to 8 | 1–8 vCPUs |
| `uclamp-rule` | `work` | Boost active work. `all` restores broad boosting. |
| `ram` | `auto` | Manual 256 MiB–64 GiB, multiples of 2 MiB. Oversizing can defeat the lock. |
| `ram-percent`, `ram-host-floor` | 90, `1536M` | 10–100% of total and minimum host headroom. Auto also respects fit. |
| `ram-fit`, `ram-fit-terms` | 1, `tasks` | Zero skips fit. `old` selects historical terms. See the [sizing formula](booter-machine.md#size-the-window). |
| `ram-gpu-reserve` | `256M` | KGSL overhead and helpers |
| `ram-tasks`, `ram-tasks-awake` | 400, 150 | Each 0–4096. Compare the peak awake count in `tasks: trim:`. |
| `ram-task-cost`, `ram-task-idle-cost` | `4M`, `1M` | Host memory per awake and trimmed task |
| `ram-hold-percent`, `ram-pagetable-percent` | 7, 0 | Each 0–50% of guest size in addition to task costs |
| `task-trim`, `task-trim-idle` | 1, 30 s | Release idle host mappings after 1–86400 s, at most 10 s under pressure. Disabling trim budgets all tasks as awake. |
| `memory-class` | `off` | `auto` or a [CoreUI class](booter-machine.md#device-tree-and-identity). Nonempty `ONEIOS_MEMORY_CLASS` wins. |
| `host-mem-log`, `ram-meminfo` | 30 s, `/proc/meminfo` | 0–86400 s. Zero leaves start and stop reports. Alternate input is for tests. |

## Memory policy

Keep iOS memory fixed and unswapped. Check the [lock result](booter-machine.md#lock-and-release)
and [host pressure](booter-machine.md#pressure-and-task-trimming).
Memfd `st_blocks` includes swapped pages. Guest swap equals held minus resident.
Host `SwapTotal - SwapFree` covers all processes. A drop in `MemAvailable`
may require a larger reserve after diagnosis.

| Key | Default | Effect |
| --- | --- | --- |
| `ram-prefault`, `ram-lock` | 1, 1 | Prefault and lock fixed memfd pages. The first failed lock stops prefaulting. |
| `ram-giveback`, `ram-ondemand` | 0, 0 | Experimental free reporting or lock-on-fault with free reporting. Both depart from fixed allocation. |
| `ram-session-reserve` | `1536M` with lock capability, `1792M` otherwise | At least `ram-unlock-below` + 256 MiB with locking. S24 Ultra uses `2048M`. |
| `ram-unlock-below` | `256M` | Emergency one-time unlock to protect return. Floor 128 MiB with locking. |
| `ram-huge` | 1 | Request 2 MiB shmem THP where supported. |
| `ram-heap` | 0 | [A55](a55.md) uses 1 because sgpu requires `get_flags` on import. At most 1,024 chunks of 4 MiB including alignment overhead. Fixed at creation, one import per chunk per context. |
| `ram-view` | `off` | `SIZE` or `auto` (12 GiB) changes [reported physical memory and guest limits](booter-machine.md#guest-memory-view-and-jetsam) without allocating more pages. |

Use `2048M` or `2G`. A bare `2048` means bytes. Reserve, GPU reserve,
host floor and unlock threshold accept zero or at least 1 MiB. An older
parser accepted 2 KiB, then raised it to 512 MiB. S24 Ultra boot 15
locked 6,656 MiB before host swap and termination.

## Profiles and bridges

- `--host-device auto` selects a [device profile](hardware.md#device-profiles-and-shared-bridges).
  `none` disables matching and `NAME` selects a known row. An unlisted
  model and codename can select an untested iKernel profile that requires
  hardware Metal. Chipset fallback is for incomplete identities. OneOS
  automatic trials require `auto`. Matching alone never establishes support.
- `--host-props FILE` supplies a property dump in `[key]: [value]` or
  `key=value` form. `--host-root DIR` replaces `/` for sysfs and proc
  fallbacks in tests. An unreadable properties file fails.
- `--hw-backend samsung|treble|auto` sets the shared choice.
  Generic default `samsung` can be overridden by the device. `auto` uses
  Samsung for matched or Samsung devices and [Treble](treble.md) for
  unknown non-Samsung hosts. `--hw-backend-BRIDGE` overrides backlight,
  battery, thermal, haptics, touch, keys, audio, camera, wifi, bluetooth,
  display or encoder. Check `hw:` per bridge.
- `--hw-backend-fallback 0` leaves a missing Treble interface off.
  With 1, Samsung hosts can use vendor nodes. Other hosts can use generic
  sysfs for thermal and battery.

| Key | Default | Constraint |
| --- | --- | --- |
| `camera-vm` | `hide` | For enumerated cameras, add `cameracaptured` to the first `owner-hide-vmm` list (127 characters). `show` exposes the VM. 24A446 CMCapture then drops back streams. |
| `camera-model` | `ONEIOSV54AP` | 3–15 alphanumerics ending in `AP`. `V54AP` disrupted audio and `OneiOSAP` lacked digits needed by 24B156 CommCenter. See [identity](booter-machine.md#device-tree-and-identity). |
| `haptics-native-impacts` | Unset | 1 enables HAL TICK, CLICK and HEAVY_CLICK and guest `oneios_native_impacts=1`. Requires active bridges, Treble haptics without fallback, no `off` or `sim`, and compatible guest arguments. Zero overrides `ONEIOS_HAPTIC_NATIVE_IMPACTS`. |
| `keystore-tee-alias` | `off` | [Experimental hosted KeyMint](keystore-tee.md) needs a disposable store, provisioned alias, matching kernel, `bridges=1` and `vm-backend=xnuhost`. Helper readiness precedes writable Data. |
| `identity-*` | Unset | [Validation](../runtime/switches/src/identity.rs) covers `identity-serial` (8–20), `identity-mlb` (12–20), `identity-imei` (15 digits, Luhn), `identity-model` (6–15, M…/A), `identity-ecid` (hex) and `identity-udid-version=2`. Keep values private. |

## Session controls

[Android takeover](booter-takeover.md) requires `mode=takeover` and
`input=1`. Otherwise bench and input-free runs retain `session-mode=hosted`.
`touch-exclusive` defaults on in takeover for the touchscreen only.
Never grab side keys. The [switch](../oneos/startup.md) controls Android
services and recovery. `xnuhost` validates the settings.

| Control | Behavior |
| --- | --- |
| `--host-info` | No image required. Prints device, `takeover=yes` or `untested`, reason and applicable profile, display, Metal and `clocks-top=oneui` constraints. |
| `--selftest` | Page size, address bits, PAC across fork, memfd and trap checks without booting XNU. |
| `takeover-stops` | `default`, `none` or unique comma-separated names from the [switch list](../oneos/startup.md). Keep `mediametrics` for AMediaCodec. |
| `takeover-reclaim`, `takeover-swappiness` | Default 1 syncs, drops caches and compacts zram. Swappiness accepts `keep` or 0–200, normally `keep` for hosted XNU, 0 for iKernel. Return restores the original. |
| `stop-loop` | `wait` uses property notifications. `poll` selects the switch's fallback. |
| `--volume-hold TOKEN DEVICE...` | External backup key reader. Seven held samples 500 ms apart return 42. Two consecutive misses reset it. Other exits retain the shell fallback. |
| `--prop-wait SECONDS NAME=VALUE...` | 0–3600 s, 1–32 pairs. Prints matches and returns 0, timeout 1, bad request or no Android property area 2. |
| `--ro-bind PATH...` | Remount existing binds read-only via `mount(2)`. KernelSU BusyBox 1.36 could not match single-file mounts on S25/S26 (burugou05-wq/OneiOS `e85405f1`). |
| `usb-log` | 3 s, range 0–3600. Report changes, start and stop. Zero disables. |

The three helper invocations beginning with `--volume-hold`, `--prop-wait`
and `--ro-bind` must place that switch first. They do not start a guest.

## Graphics and media

| Key | Default | Behavior |
| --- | --- | --- |
| `gpu` | `auto` | Try supported 3D then fall back to 2D. `3d` requires a renderer. `2d` keeps scanout without the GPU pool. |
| `gpu-node` | `/dev/dri/renderD128` | [A56 and A55](a56-gpu.md) use `gpu=auto`. An AMD node, matching `OneiOSRadeonMetal` and successful self-test enable `oneios-gpu-amd=1`. `OneiOSRadeonGL.bundle` enables GL unless explicitly disabled. |
| `gpu-level`, `gpu-down` | `deadline`, `governor` | Deadline uses Governor/Mid/Top when supported. `hold` keeps Top through render bursts. `governor` leaves control to KGSL. `gpu-down=bottom` tests fit at the lowest clock. |
| `gpu-priority`, `gpu-blob-entries` | 1, 65532 | Class-based KGSL priorities. With `gpu-kgsl-ui-rb` use 4 for render/front, 8 otherwise. Zero priority policy uses guest queue priority. Blob limit 16384–65532. |
| `gpu-anim-hold-ms` | 0 | 0–10000 ms. Hold Top through gestures and foreground launches. `ONEIOS_GPU_ANIM_HOLD_MS` controls the renderer. S24 Ultra selects `hold` and 1200 ms. |
| `encoder`, `encoder-10bit`, `encoder-warmup` | `off`, `main10`, 1 | Profiles can enable `auto`. `main10` uses HEVC Main10 where offered. `8bit` accepts P010 with 8-bit output. `nv12` requests NV12 input. |
| `decoder`, `decoder-codecs` | `auto`, `h264,hevc,vp9,av1` | Requires the shared `encoder=auto` or `sim` device. `off` leaves software decode. |
| `decoder-av1-seq` | 1 on S25 Ultra, 0 elsewhere | Keep the stream header through drains when both container and stream supply AV1 sequence headers. Zero passes both. |

[Board setup](../runtime/xnuhost/src/session/board.rs) exports `ONEIOS_GPU_LEVEL` and
`ONEIOS_GPU_KGSL_UI_RB` and sets `ONEIOS_GPU_PRIORITY=off` when class policy is disabled.
Check inherited overrides when comparing launches.

See [GPU](gpu.md) and [media](hardware.md#video-encode-decode-and-streaming)
for limits and evidence. The legacy `624bab3` plug-in reads guest arguments
from `kern.bootargs`. `oneios-pool-cut=0` disables its 10 s plus eight-buffer
pool trim. `oneios-idle-spares=0` disables its two-second check of parked
images and blocks (1 and 10 s ages). `oneios-bo-cache-idle=0` disables
[Turnip idle trim](gpu-kernel.md#turnip-and-metal2vulkan-retention).
Both the check interval and idle age are 30 s, or 10 s for process
names containing `Poster`. CP and GM reporting stays at 60 s. The
[RT plug-in](../userland/metal/rt/README.md) has its own heap trim.

## Connectivity and feedback

| Key | Default | Behavior |
| --- | --- | --- |
| `wifi` | `auto` | Also `off`, `tap`, `sim`, `cell`. Cell presents `OneiOS uplink` over tap and `oneios-net.sh` NAT (NoNameBuilder/OneiOS `2c7ca0ef`). |
| `wifi-cell-if-no-wifi` | Unset | 1 turns auto into cell when `rmnet*` or `ccmni*` had IPv4 but `wlan*` did not. Environment `ONEIOS_WIFI_CELL_IF_NO_WIFI`. |
| `cell-iradio` | Unset | In cell mode, connect to IRadio v2 on the READY slot and detach at stop. `ONEIOS_CELL_IRADIO` and `ONEIOS_CELL_SLOT=1` or `2` select behavior. |
| `native-cellular-apn` | Unset | Eligible native fallback only without an attach APN. At most 100 ASCII bytes, 63 per dot-separated label, internal hyphens allowed. |
| `wifi-ring-wait`, `wifi-send-wait`, `wifi-buffers` | 1 each | [Wi-Fi](hardware.md#wi-fi-and-local-networking) queue and buffer handling. `wifi-joined-scan=cache` reuses recent scans, `low` and `plain` select radio scans. |
| `brightness-hold-off` | 0 | 1 defers nonzero writes while the display sleeps. `ONEIOS_BRIGHTNESS_HOLD_OFF` overrides. |
| `haptic-min-intensity` | 0 | Skip requests below 0–1000 threshold. `ONEIOS_HAPTIC_MIN_INTENSITY` overrides. |

## Thermals and compatibility

Keep the [battery safeguard](booter-takeover.md) enabled. A reading at
or above 55 °C requests return and holds a 60% or stricter CPU ceiling.
The following controls apply to the [separate hosted thermal step](booter-machine.md#thermal-response).

- `thermal-cap` defaults to 1 (NoNameBuilder/OneiOS `23cb7469`).
  Zero leaves guest pressure reporting active.
- `thermal-cap-dwell-ms` accepts 0–600000, generic 0.
  `ONEIOS_THERMAL_CAP_DWELL_MS` is the environment setting.
  Only relaxation waits. S24 Ultra selects 30000 after earlier sessions
  cycled between 48 and 50 °C every 60–90 s.
- `thermal-cap-uclamp-max` accepts 1–1023 or 0 for affinity control.
  Fallback `ONEIOS_THERMAL_CAP_UCLAMP_MAX`. S24 Ultra uses 640.
  Historical boots 11–13 tested 448. Boot 11 applied it to only one of
  eight vCPUs because the prior minimum exceeded the new maximum.
  Lower both atomically. Helpers must drop inherited vCPU pins and boosts.

`non-pac-emu=auto` activates the [arm64 compatibility layer](laurel-sprout.md)
on hosts lacking hardware PAC. 1 forces it, 0 disables it. Unlowered arm64e
kernels require hardware PAC or emulation. Task `SIGILL` handles PAC, LSE,
RCpc, scalar FP16 and FJCVTZS. Kernel and task handlers cover A13 fallbacks
including FCMA, FHM, DotProd, RDM, SHA3, vector FP16, RCpc2, DIT and SB.

Read `non-pac-emu:` totals including `stub-fast` for exited threads, the
hottest thread's PC and instruction, live last-PC regions (FIPS, shared
cache, executable header, other) and shared-cache header page counts.
`a64-table=PATH` selects a read-only [A64T v1 sidecar](../tools/oneios-tool/commands/a64.md#runtime-table)
while emulation is active. Discovery checks `<stage>/config/a64-patch-table.bin`
then the image directory. In-memory edits preserve sealed images and
validation. Shared-cache dylib headers and load commands through
`32 + sizeofcmds` must stay intact. Standalone executable headers round
to 4 KiB pages. FIPS dylibs stay unchanged.

## Session logs

The switch appends stderr to `session/xnuhost.log`. `xnuhost I/E/D`
identifies host messages, `guest` the kernel console, `xnuhost !!` signal
context. Compare [health evidence](booter-takeover.md) before recovery.

1. Read `oneios-tool log summary LOG`. The `how xnuhost ended` row comes
   from the inner shell's `session/xnuhost.exit` record and final log line.
   `the end` shows the head of the last fatal group.
2. For `fatal signal` check the thread, signal code, sender PID/UID or
   address, PC, SP, x30 and ESR. The signal-safe handler writes up to 16
   host frames or the interrupted vCPU and kernel PC using fixed buffers.
   It handles otherwise-default fatal signals including `SIGABRT` and
   `SIGSYS`, then re-raises. `SIGKILL` cannot produce this record.
3. Compare `return.log` with the watcher’s OOM, lmkd, logcat,
   `memory.events` and pressure evidence. An abrupt end alone cannot
   establish OOM.

## Shutdown and exit codes

Use `oneios-tool phone return` or hold both volume keys for three seconds
for a managed session. [Return](../oneos/recovery.md) sends `SIGTERM`
and allows 20 s before killing residual session processes. Hosted XNU
also accepts `SIGINT` and `SIGHUP`. Teardown quiesces GPU holds, ends
tasks, closes bridges and syncs Data. Guest halt and reset cannot reboot
the host or write `/sys/power`.

[`return-graceful-ms`](../runtime/xnuhost/src/ret.rs) accepts 0–120000.
Zero stops immediately and remains the S24 Ultra default. A56, A55,
A35 and Mi A3 profiles request 4000. When the guest is ready and the
window is positive, the first signal sends `OB_CTL_SHUTDOWN` and keeps
vCPUs running until halt, deadline, a second signal or panic. The outer
20 s backstop still applies. Check `return:` for request and duration.

Hosted patch 0106 sends `SIGTERM` to `logd` via `oneios_power_request()`
to flush unified logs. It cannot perform full guest power-off. The wait
can expire, and SpringBoard overlay persistence remains unverified.
A restart during the graceful window counts as a return.

| Result | Meaning |
| --- | --- |
| 0 | Stop, guest halt, PSCI `SYSTEM_OFF` or guest return (`session/return.request`) |
| 2 | Invalid configuration or setup failure, including missing kernel, bad image or insufficient memory |
| 3 | Guest restart could not continue. `SYSTEM_RESET` or `XH_HALT_RESTART` normally re-execs in place with the same PID, cgroup and namespace. `XNUHOST_RESTARTS` limits consecutive restarts before readiness to eight. `XNUHOST_RUNNER` supports an existing host runner. |
| 4 | Guest panic, unhandled kernel fault or nonzero stop code |
| Signal | Host fault or external termination. The fatal handler re-raises the signal and falls back to `128 + signal` if delivery fails. |
