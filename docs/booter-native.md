# Native iKernel session reference

[Boot an installed system](build/phone.md#boot-an-installed-system) · [Native runtime](native-runtime.md) · [Settings](switches.md)

[Startup](#session-lifecycle) · [Display](#native-direct-scanout-on-sm-s928) · [Input](#bridge-adapters) · [Network](#native-services) · [Camera](#native-camera-stream-changes) · [Thermals](#native-thermal-and-network-reporting) · [Features](#idroid-features) · [Warmup](#opt-in-ikernel-pipeline-warmup)

<a id="210-ikernel-mode-engineikernel---mode-ikernel"></a>

## Session model

The [switch](architecture.md#engine-selection) starts `xnuhost --mode ikernel`
for native DRM takeover. `finish_ikernel` rejects `display=shm` and skips
`finish_ram`. The iKernel child runs iOS processes on Linux without the
hosted kernel collection, virtual disks,
vCPUs or fixed RAM pool. `ONEIOS_RETURN_RESERVE_BYTES` carries `ram-session-reserve`
into iKernel (standalone default 1,792 MiB). `TASK_VM_INFO` and
`os_proc_available_memory()` subtract it from availability without allocating it.
See [memory accounting](port-handoff/idroid-next.md).

[Session settings](../runtime/xnuhost/src/ikernel_host/options.rs) override image
defaults. The engine in `xnuhost` defaults to `xnu`. Preserve the installed choice.
Profiles requiring `engine=ikernel metal=required` in `--host-info`, including
[SCG13](s22.md) and [NX809J](redmagic.md), reject incompatible engines or a
missing bundled GPU host before stopping Android.

| Setting | Default and interpretation |
| --- | --- |
| `ikernel-bin`, `ikernel-program` | Host executable `<runtime>/bin/ikernel` and first guest program `/sbin/launchd`. |
| `ikernel-root` | `<image parent>/ikernel-root`, outside the sealed image. |
| `ikernel-scratch` | `<data>/ikernel-scratch` for shared memory and sockets. |
| `ikernel-os` | `auto` recognizes `macOS` in `SystemVersion.plist` or `machine=Mac` in `Caches/idroid/identity`. Explicit choices are `ios` and `macos`. |
| `ikernel-panel-port` | Loopback TCP 27042. Audio uses the next port. |
| `ikernel-ppi` | Explicit value wins. iOS uses 505 for S24/S25/S26 Ultra or 1440×3120. Otherwise use DRM dimensions (120–1000 PPI), then a resolution estimate. |
| `ikernel-panel` | `auto` or `WxH`, width 320–7680, height 240–4320, for the [macOS desktop](macos-ikernel.md#landscape-scanout). S24 Ultra auto rotates 270° to 2560×1182 at 416 PPI. |
| `ikernel-input` | `auto` selects iOS multitouch (`IDTC`) or macOS relative `trackpad` (`IDTP`). `touch-mouse` sends rotated absolute `IDPT` on macOS. |
| `ikernel-realtime` | 1 allows [bounded realtime](native-supervision.md#full-resources-and-bounded-realtime) for iOS-marked threads. Zero disables it. |
| `ikernel-features` | Empty enables all [listed features](#idroid-features). |

In the switch namespace `/data` names `/data/local/tmp/oneios`. xnuhost
translates the app's prefix in root and scratch before detection and launch.
Even without a hosted image, `--image /data/image` locates
`/data/config/xnuhost.conf` and the root. Scratch defaults to
`/data/data/ikernel-scratch`. [OneMacOS](macos-ikernel.md#takeover-paths)
uses its own loader check.

### Existing iPhone root

The [switch script](../runtime/scripts/oneios_switch.sh) can boot installed
iPhone18,2 iOS from the default `/data/ikernel-root` with staged configuration
and **all four** hosted entries absent. Any `image/`, `image.conf`, `image.ids`
or `image.sha256`, even a dangling link, requires hosted checks.

1. Check root ownership, permissions, binaries, both volume markers and APFS
   `NXSB` at byte 32 of `disks/disk0s1`. `update-v54 --check` must confirm
   27.2.1 (`24B156`) or 27.3 (`24C69`). `prepare-v54 --check` verifies
   [the loader](native-startup.md#first-switch-and-loader-check).
2. Read the [preflight reasons](build/phone.md#boot-an-installed-system).
   Without a hosted image the switch allows only a guest update, storage refresh
   or Android label refresh on a verified root. With a complete image it can also
   [prepare a missing root](build/phone.md#first-ikernel-switch-on-iphone182-24b156).
   Stop before installation, recovery or any unrequested update.
3. Authorized preparation runs before takeover, then repeats session, image,
   power, temperature and space checks. Host fixtures covered both image-free
   builds and configuration lookup. Phone validation remains separate.

## Session lifecycle

Follow [supervision and teardown](native-supervision.md#process-supervision-and-teardown)
for process limits, signal handling and readiness. Check `xnuhost.log` in order.

1. Verify `ikernel: cpus=`, `return-reserve=` and the separate realtime policy
   line. [The supervisor](../runtime/xnuhost/src/ikernel_host/run.rs) opens
   optional iPhone mounts before DRM, then starts device readers and scanout.
   The [SAPD kit](sapd.md#native-ikernel) needs both read-only service and launchd
   cache mounts for `ONEIOS_NATIVE_SAPD=1`. Failure keeps the stock cache.
2. For Reims with a GPU host, require `listening` or the profile's stronger
   `hardware Metal ready` signal within 15 s. Failure exits 2 before launchd.
   The GPU host stays on CFS (`RLIMIT_RTPRIO=0`, unlimited `RLIMIT_RTTIME`)
   so shader compilation cannot hit a realtime CPU deadline. Both children
   drop `CAP_SYS_NICE` and receive `RLIMIT_NICE=28` (nice −8). They
   inherit the namespace and cgroup, read `/dev/null` and pipe output to the log.
3. Check `ikernel: started, pid`, panel connection and power, then
   `guest ready: first frame (it has content)`. The DRM splash follows these
   stages. The first DMA-BUF flip or panel-buffer presentation retires
   `BOOT_SPLASH_ACTIVE` atomically. Closing the display also clears it.
4. Check `ikernel: end:` and [return to One UI](../oneos/recovery.md).
   Stop or a clean launchd exit returns 0. Abnormal launchd exit or loss of the
   GPU host during a live accelerated session returns 4, even for GPU status 0.
   Stop or launchd exit in the same batch takes precedence. A guest
   [restart](booter.md#native-restart) returns 3 after teardown.

Software frames cannot recover lost Metal connections. On S24 Ultra Boot 26
the old supervisor survived GPU signal 9 and logged 3,130 failed reconnects.
For SIGKILL of either child, [killer.rs](../runtime/xnuhost/src/ikernel_host/killer.rs)
checks `/dev/kmsg` once for a matching OOM kill and logs availability, swap
and full memory pressure. Missing evidence cannot identify the sender.
See [reclaim and import lifetime](native-supervision.md#gpu-memory-pressure).

### Diagnostics and guest startup

`ikernel-log` (`--log`) and `ikernel-log-only` (`--only`) default to empty.
`ikernel-log=mach,launch` records Mach messages and port ownership (shared
24,000-entry limit), image entry and spawn. `memorystatus` adds
[priority queries and confirmed jetsam exits](../runtime/ikernel/PORTING.md#guest-memory-priority-queries).
`ikernel-log-only=PROG,PROG` limits these and `trap`, `enter`, `vm`, `path` and
`caller` to named programs. Other programs retain unconditional diagnostics.
Clear temporary settings after testing a fix.

- **Loading kernel, Galaxy S25, 0.1.127.** The registry builder waited on its
  own `REGISTRY_LOCK` while publishing FairPlayIOKit
  ([#680](https://github.com/akshaynexus/OneiOS/issues/680)). It now reads
  `IODeviceTree:/arm-io/data-store` in the partial tree, falling back to
  `ONEIOS_DATASTORE_UUID` and `ONEIOS_DATASTORE_SHA256`. Other readers wait
  for completion. A runtime update suffices. If enabled, verify
  `FairPlayIOKit started in software` then the first frame.
- **S25 FE, 24C69.** The [startup guard](native-supervision.md#s25-fe-springboard-startup)
  needs the helper and applies only to initial SpringBoard. The guest boot
  argument `oneios-s25-fe-boot-guard=0` disables it.
- **Older ARM hosts.** Check `isa_compat:` for `AT_HWCAP` gaps.
  [Native compatibility](../runtime/ikernel/PORTING.md#armv8-signal-frame-compatibility)
  uses first-trap replacement and
  [register-only A13 emulation](../runtime/xnuhost/src/arm64_emu_a13.rs)
  for missing SIMD operations including half comparisons and indexed multiplies. Without
  `HWCAP_FPHP`, half-to-integer and half-to-half moves use ARMv8.0 lane zero.
  Integer-to-half still needs emulation to mask high bits. Hosted memory and
  system instructions stay in `arm64_emu_a13_host.rs`.

After all Mach-O segments map, the loader reserves nearby atomic and RCpc2
stubs. Publication serializes with page replacement and fork so branches
and targets survive together. Only equivalent rewrites survive cache reuse.
Guest writes force remapping. The commpage reuses cached `hw.ncpu` to avoid
reentering bionic stdio in forked launchers.

A launchd host thread coalesces memory-object collection requests through a
shared futex. Port and generation checks protect reclamation. Exhaustion
forces a synchronous scan. Worker creation failure restores inline collection.
Mobile UID 501 defaults to bank persona 1000 unless explicitly assigned.
Vouchers keep original holder and latest sender distinct after exit.

`ikernel-log` and `ikernel-log-only` accept up to 128 ASCII letters, digits and
commas. The program filter also accepts periods, as in `WebKit.GPU`.

`ikernel-gpu-wide-region=0` restores the original 1 GiB Reims layout on the next
switch. The default requests 2 GiB of address space only for S24 Ultra iKernel
sessions with KGSL and a custom Vulkan driver, on a single arm64 display. Check
`gpu-host: wire 3, region 2048 MiB` or `region 1024 MiB`. See
[the admission limits](gpu-paths.md#shared-region-pressure-and-writeback).

### Standalone GSI and Mi A3

After `androidboot.bootreason=TZ-xpu-uio` the first standalone GSI launch
records `session/treble-xpu-boot` and stops before GPU startup. ADB remains
available and slot metadata stays intact. For an authorized retry after a fix,
run `oneios-tool phone gsi service start` in the same Linux boot.

- Mi A3 staged Turnip defaults to `sysmem,noubwc`. `ikernel-turnip-uncompressed=0`
  restores `nocb,sysmem`. [One-shot starts](../tools/oneios-tool/crates/oneios-phone/src/gsi.rs)
  require a stopped Mi A3 (`trinket`) iKernel GSI on slot B, a staged session
  and no pending marker. Add either `--turnip-sysmem-once` or `--turnip-auto-once`
  to create an empty `session/turnip-{sysmem,auto}-<boot-id>` directory.
  A refused start removes it. The launcher consumes this boot's markers atomically.
  System memory wins conflicts. Auto uses `noubwc`. Explicit `TU_DEBUG` wins.
- At 720×1560, `--panel 720x1560@283` sets density and
  `--phone-display 720x1560@2` sets UIKit scale. [Phone layouts](../runtime/ikernel/PORTING.md#explicit-phone-layouts)
  include 360 and 406 point widths with even heights through 21:9. Mode changes
  update `/chosen/display-scale` and invalidate MobileGestalt display data
  without changing physical pixels or touch axes.
- Conventional notch mode omits `island-notch-location`. The 360×780 artwork
  grid uses a 75-pixel corner radius. `-notch-2340` supersedes `-notch` and
  refreshes traits once. `ikernel-dynamic-island=1` keeps firmware traits.
  At 60 Hz `IOMFBDisplayRefresh` advertises 400,000 ticks at 24 MHz for both
  limits with zero variable steps. Higher rates retain APT timing.
- SpringBoard and backboardd keep nice −8 at default QoS. Utility and
  background tiers still lower priority. Children inherit the tier until
  exec. Clamp ABI `E2BIG` stops further UI thread scans.

## Graphics engines

[Packaging](build/ikernel.md#package-both-graphics-engines) includes both engines.
`ikernel-gpu-engine=reims` selects Metal2Vulkan and `reims-graphics.bundle`.
`ikernel-gpu-host=auto` uses `<runtime>/bin/ikernel-gpuhost` if present, otherwise
`off`. When active, the host receives `--scanout @oneios-scanout --mode WxH` and
listens on `@oneios-ikernel-gpu` for the guest's `--gpu` connection.
Profiles requiring hardware Metal need `auto` and live scanout.

`ikernel-gpu-driver=auto` looks for KGSL, `libvulkan_freedreno.so` in
`<runtime>/lib` or `lib/ikernel-gpu` and `libidroid_vulkan.so` there or beside
the executable or in `bin`. The GPU child prepends the library directories to
`LD_LIBRARY_PATH` for patched `libreims_vgpu.so` and defaults custom drivers
to `TU_DEBUG=nocb`. A directory supplies `--driver DIR`. `off` uses vendor
Vulkan. [Turnip](../runtime/ikernel-gpuhost/src/main.rs) falls back to the
vendor driver without KGSL, on known pre-6xx hardware or if its shim fails.
`ikernel-gpu-adapt=1` opts into the Vulkan 1.1/1.2 adapter for older ICDs.

KGSL, DRM MSM and AMDGPU/Xclipse use the full Vulkan requirements and GPU
BackBoard. Other adapters such as Pixel 6 Pro Mali-G78 use `M2V_SMALL_FLOOR=1`
and `--gpu-not backboardd`. Only `pixel-6-pro` shifts fallback pixels to
`[0,R,G,B]` ([#575](https://github.com/akshaynexus/OneiOS/issues/575)).

**Experimental [NativeMetal](https://github.com/UniXNU/NativeMetal).**
`ikernel-gpu-engine=nativemetal` requires the guest bundle and Adreno 740/750
(SM8550/SM8650). Check for `gpu engine: nativemetal` and `nativemetal ready`,
or the reason for fallback to Reims. The launcher passes
`--gpu-engine nativemetal` and `--guest-env NATIVE_ADRENO_METAL_FORCE_PUBLISH=1`
for [direct KGSL](../runtime/ikernel/src/nativemetal.rs) `0x4147` without a GPU host. Private
`surface_ram`, `/dev/kgsl-3d0` and `/dev/udmabuf` descriptors start at 2000
to survive the `POSIX_SPAWN_CLOEXEC_DEFAULT` sweep of 0–1023
([#567](https://github.com/akshaynexus/OneiOS/issues/567),
[#571](https://github.com/akshaynexus/OneiOS/issues/571)). Only iOS
backboardd gets `oneios-bl-sync=1` through `kern.bootargs` to keep the hosted
override out of [CoreBrightness discovery](../drivers/brightness/README.md#native-ikernel-display-discovery).
The brightness fix needs only `bin/ikernel`. These changes have host coverage.

### Native direct scanout on SM-S928

Use the [scanout protocol](../runtime/ikernel-gpuhost/PROTOCOL.md) for 64-byte
`SOCK_SEQPACKET` messages, `SCM_RIGHTS` and buffer IDs. The
[KMS receiver](native-supervision.md#zero-copy-dma-buf-kms-scanout) owns
imports, acquire and release fences, pending frames and restoration.

- **Allocation.** With staged Turnip, SM-S928, KGSL and
  `DRM_CAP_ADDFB2_MODIFIERS`, `ikernel-scanout-ubwc=1` defaults
  `IKERNEL_SCANOUT_UBWC` to 1. Missing hardware prerequisites default to
  linear. An inherited value wins unless `ikernel-scanout-ubwc=0` forces
  linear. Qualcomm `private_handle_t` magic `gmsm` and
  `PRIV_FLAGS_UBWC_ALIGNED` select `DRM_FORMAT_MOD_QCOM_COMPRESSED`,
  matching Mesa's `u_gralloc_fallback.c`.
- **Flip.** Resolve `IN_FENCE_FD` or Qualcomm `input_fence` once per plane.
  On `EBUSY` return skipped frames with their acquire fence. Clear a signaled
  `last_out_fence` before backoff. See [Qualcomm release ordering](gpu-native.md#native-scanout-fence-ownership-after-boot-35).
  Opt-in `ikernel-hdr=1` [tests AB30](hdr.md) before swapping. Commit color
  transitions with the frame and restore the connector on SDR, blank or exit.
- **Timing.** All profiles with both a GPU host and staged driver default to
  `ikernel-swap-pacing=1`. BackBoard can wait at SwapBegin until the worker
  takes the pending unfenced frame. Zero restores unrestricted submission.
  Explicit configuration overrides inherited `IKERNEL_SWAP_PACING`. Without
  that path xnuhost removes the variable. See [timing and counters](idroid-frame-handoff.md).
  `ikernel-vsync`, `ikernel-swap-release` and `ikernel-gpu-deadline-submit`
  default to 1. `ikernel-refresh-source` defaults to `kms` (`legacy` for rollback).
- **Layout.** V54 preparation applies `ikernel-home-grid=1` for the
  [S24 Ultra Home grid](../userland/ultra-island/README.md#home-screen-grid).
  Zero restores stock layout without changing panel mode, scale or artwork.
  `display-resolution=auto` uses balanced UIKit geometry on S25 Ultra alone.
  Explicit `balanced` passes 1179×2556 at the configured scale.

## Bridge adapters

[Wire formats](../runtime/xnuhost/src/ikernel_host/wire.rs) use little-endian
words. Consult [adapter lifetimes](native-supervision.md#hardware-adapters)
for startup and teardown.

### Panel and input

On each [`panel link on ADDR`](../runtime/xnuhost/src/ikernel_host/panel.rs), xnuhost connects once
and sends a 20-byte `IDCO` color subscription even without scanout.
An `IDCX` update supplies nine floats.
`IDNP(1)` suppresses CPU downloads of GPU-shown frames. `IDNP(0)`
re-enables them. While KMS holds a DMA-BUF, software `IDFB` frames cannot
take the plane. Otherwise `scanout_write` converts RGBA to BGRX from a reused
buffer, clipping at the top left. Up to three persistent workers plus the
caller split rows and join even on failure. Check the 10 s `panel frames`
summary for sequence, skipped frames, conversion time and thread count.

A TCP reset can invalidate the peer address. Sessions 64 and 65 saw broken
pipes 57 and 4 ms after resets. [iDroid #4156](https://github.com/tiann/iDroid/commit/43afe885d8d594a8f6fdb23a685858a15c43fc0c)
informs the shared-handle teardown. Write failure or a 100 ms write timeout
wakes the reader and retires the connection's matrix. Replacement requires
successful subscription and reader startup. A retired reader cannot change
color, power or sensors. Loopback tests cover these races and drain `IDCO`
before close to avoid resetting a final wake. On device, check reconnect
restores color and AOD without another broken pipe.

`IDPW` controls backlight and touch power. [AOD](native-supervision.md#always-on-display-on-existing-v54-and-v68-registries)
shares one effective mode with frame acceptance and VSync. Lit 1 Hz is the
guest cadence. Compare physical refresh separately. LCD or `ONEIOS_AOD=0`
can force Off for sensors, GPU and telemetry.

- [Touch](../runtime/xnuhost/src/ikernel_host/touch.rs) polls all descriptors
  together without grabbing any key. The touchscreen reuses one report buffer.
  At `SYN_REPORT`, `IDTM` supplies monotonic time and `IDTC` supplies changed
  slots with normalized coordinates. Protocol B rereads slots after loss.
  Protocol A discards the partial frame and matches the next full report by
  tracking ID. Absence of `ABS_MT_SLOT` selects A. Check `first touch frame`, `touch-rotate` and read-only
  `touch.orientation` in Android's `.idc`.
- `IDKY` consumer usages `0xe9`, `0xea` and `0x30` send volume up, down and
  power without repeats. Power wakes the touch controller. Follow the
  [lock, wake and idle policy](gpu-native.md#native-ikernel-kgsl-idle-boost).
  A confirmed interactive floor suppresses duplicate `touch_wake` writes
  while both input and scanout are within 25 ms. Critical case or battery
  heat releases both CPU and GPU minima. [Wake scans](gpu-native.md#native-aod-input-and-wake-latency)
  verify cached names and parent chains back to xnuhost before reuse.
- [Motion](hardware-input.md#native-motion-during-always-on-display) uses
  `IDSR` subscriptions even in AOD. `IDTM` and `IDSN` carry acceleration
  in g (face up z = −1), angular rate in rad/s and field in µT. Sensor 5
  reports orientation changes with 60° hysteresis. Entering flat from upright
  needs two matching frames. Initial, lift and in-plane changes are immediate.
  `IDDM` uses Mahony fusion. Sensor 7 `IDCM` requires `mag_cal` for north.
  Check `magnetometer calibration status` and `iOS asks CompassMotion`.

### Session controls

[The companion](../userland/OneiOSApp/README.md) writes `ACTION.request`.
The [control link](../runtime/xnuhost/src/ikernel_host/control_link.rs) reads
the matching `action`, returns `ACTION.response.json` and publishes state in
`telemetry.json`. Match `request_id` before using a response. It is an optional
string except for Wi-Fi. Decoded display, pen and rotation requests echo it
on success and failure.

| Action | Payload and effect |
| --- | --- |
| `privacy_display` | S26 Ultra. Supply `enable` or `level`. Ignore stale responses. |
| `touch_rotate` | iOS touch only. `degrees` 0, 90, 180 or 270 takes effect immediately. Check `ok`, `degrees`, `saved` and `message` separately. Persistence writes `touch-rotate=N` in `config/xnuhost.conf`. Telemetry includes `available` and `degrees`. |
| `pen_button` | Required `mapping`. Check `ok`, `mapping` and `message`. Telemetry includes `available` and `action`. The mapping lasts one session. |
| `import_wifi` | Nonempty ID up to 64 bytes. The [picker](guest-platform.md#import-a-saved-wi-fi-network) consumes and removes the matched 0600 reply with `ssid`, `secured` and `hidden` per choice. |

Pen mappings are `none` (initial), `action_button`, `media_play_pause`,
`media_next`, `media_previous`, `volume_up`, `volume_down` and `mute`.
The reader and button worker must both be live. Deliver `BTN_STYLUS` edges
in order even across batched reports. The host toggles speaker mute and
releases a held Action Button at teardown.

Before hiding Android data, `xnuhost --prepare-wifi-picker` extracts eligible
metadata from shared and user 0 stores to `control/wifi-choices.json`.
Keep it mode 0600, read-only in session and remove it on return. Log only
the count. Never expose the Android store to the guest.

### Other device links

| Link | Behavior |
| --- | --- |
| Battery | Watch `battery.sock` and `torch.sock` in scratch before launch. The listener uses exclusive `flock` on `PATH.lock` from bind through listen. The client takes a shared lock on notification. `IDBT` reports power nodes or health HAL at connect and change. iKernel waits up to 2 s for the first report. |
| [Torch](../runtime/bridges/camera/README.md) | `IDTR` prefers the shared camera helper on SM-S918, SM-S928, SM-S931, SM-F946 and SM-S948. Others try sysfs first. `IDTS` reports rear strength steps. Disconnect releases the LED. |
| [GNSS](hardware-radio.md#native-gnss-availability) | OGNS selects the strongest live accuracy hint independently of interval. Last-reader close or HAL death discards pending fixes. Reopen starts fresh. |
| [Bluetooth](hardware-bluetooth.md#native-bluetooth-h4-callback-on-24c69) | The 24C69 private callback guard requires the socket, dispatcher fingerprint, empty optional slot and populated close slot. Roll back the runtime to remove it. [Reset](native-services.md#settings-and-bluetooth-power-changes-on-24c69) watches hangup and waits up to 250 ms at close without duplicating Reset. Success retires even connections made during Reset. [Startup summaries](hardware-bluetooth.md#native-bluetooth-startup-and-settings-on-sm-s918u1) cover 32 commands. |

### Speaker and microphone

After `audio link on ADDR`, parse `IDAU` and wait for a complete frame.
Duplicate mono and drain unsupported formats. For 48 kHz stereo S16,
`AU_START.reserved` requests passthrough. `AU_NATIVE_LEVEL_PCM` carries
unscaled samples and the exact `IDVL` gain for the helper to apply once.
xnuhost pre-scales ordinary `AU_PCM`. A busy helper gets 20 ms for a packet.
[Replacement](hardware-audio.md#recovering-a-disconnected-native-speaker)
resends START and the failed packet on a new socket without dropping `IDAU`.
Shutdown prevents late PCM from restarting output. Keep the switch, display
dex, xnuhost and audio helper [matched](hardware-audio-capture.md#ikernel-takeover-speaker-handoff).

[Microphone input](hardware-audio-capture.md#native-microphone) uses private
demand and PCM FIFOs and a separate helper. STOP after 200 ms idle drains
queued PCM. **The helper may keep capturing and discarding for 60 s.**
Failed STOP or disconnect releases the socket. Demand can replace a dead
helper. `ONEIOS_IKERNEL_MIC=0` omits input entirely.

## Native services

### Wi-Fi and discovery

Use [join and lease checks](hardware-wifi.md#native-wi-fi-join-results)
to separate scan selection, authentication, DHCP and guest publication.
The [worker](../runtime/xnuhost/src/ikernel_host/net_uplink.rs) checks the
selection on both callback and publication, releasing the queue lock before
radio or DHCP calls. A private eventfd interrupts discovery, renewal and
rebinding on leave, replacement join, power-off, matching link loss or exit.
A new association drains the previous wake under the lock. Old callbacks
cannot interrupt a new lease or publish a stale address.

| Interface | Contract |
| --- | --- |
| `wifi.sock` | Operation 10 returns 104 bytes. Bytes 100–103 are a little-endian power-cycle counter, advanced once per accepted power-off. Older hosts send zero. Match [Control Center and Settings semantics](hardware-wifi.md#control-center-and-wi-fi-settings), including operation 20 for Apple80211 GET 29. Reconcile failed power changes unless superseded. |
| Scan | Keep directed targets across wildcard reuse. Each 32 KiB page carries up to 2,048 bytes of whole information elements per network. Log the first BSD copy's size without names or addresses. |
| `uplink.state` | Preserve the SSID bytes through DHCP. Use `wifi_ssid` for alphanumeric names plus spaces, dots, hyphens and underscores. Otherwise `wifi_ssid_hex` has two hex digits per byte, up to 32 bytes. Log only the length. |
| [DNS](port-handoff/native-dns.md) | Honor `IDROID_RESOLV_CONF` or use the atomic takeover file with up to four distinct primary resolvers. Offline, publish just a comment. |

With `wifi-joined-scan=cache`, reuse a good joined wildcard scan for 120 s.
`low` keeps 8 s. Both try `NL80211_SCAN_FLAG_LOW_PRIORITY` plus `LOW_SPAN`, then low priority
alone and finally no flags. `plain` omits flags. S24 Ultra SM-S928B on 24C69 exercised cache
mode after 6 s `locationd` scans had triggered full-band absences over 5 s
about every 17.5 s.

For peer traffic distinguish [AirLink subscriptions](port-handoff/airdrop-boot47.md)
from [guest lease updates](port-handoff/boot47-wifi.md). On a legal 5 GHz
home channel, [idle AWDL](port-handoff/boot39-awdl.md) splits wildcard visits.
[Wonder](airdrop.md#listening-on-the-station-channel) alternates station and
search slots across 16 phases on S24 Ultra. [Station traffic](port-handoff/boot42-awdl.md)
reduces off-channel visits. [Passive surveys](port-handoff/boot43-awdl.md)
release the radio after a sweep or when downloads start. Active discovery,
peers or service registration restore full scheduling. Keep [TCP autotuning](port-handoff/boot39-throughput.md)
when Linux would clip a large receive buffer.

### Native iKernel route lookups

`PF_ROUTE` `RTM_GET` returns interface, prefix and source or an error without
changing Android routes. Scoped queries take the longest matching prefix on
that interface. Wi-Fi and cellular report only real defaults. Split tunnels
gain no implicit default. A known subnet mask preserves local-only Wi-Fi.

- [NetUplink](../runtime/xnuhost/src/ikernel_host/net_uplink.rs) mirrors
  `wlan0` global and ULA prefixes and defaults into table 208 alongside
  `fe80::/64` and `ff00::/8`. Router advertisements refresh routes in place.
  Leave and return remove them. IPv4-only links need no changes.
- [Interface selection](../runtime/ikernel/src/bsd_if.rs) aligns `netsrc_source`
  with [NECP](../runtime/ikernel/src/bsd_net.rs) dual-stack result `0x2c`
  (IPv4, `HAS_IPV6`, satisfied), `COPY_INTERFACE` flag
  `NECP_INTERFACE_FLAG_IPV6_ROUTABLE` (`0x2000`) and
  viable `AF_INET6` endpoints (`sockaddr_in6` TLVs 200/201). For connected
  `EVFILT_SOCK` TCP, `getsockname`, `getpeername`, `TCP_CONNECTION_INFO`,
  `TCP_INFO`, `SO_ERROR` and `IP_OUT_IF` can assign the flow.
- With a live `network-dns.lock` publisher, `necp_uplink_ready` waits for
  `network-v4` to match the active IP. [Lease mirroring](../userland/ikernel-dns/lease.inc)
  keeps `State:/Network/Service/dev.idroid.en0/IPv4` primary and all lease
  fields on the configured DHCP UUID with `PrimaryRank=Never`. This prevents
  `configd`'s 127 s `no server` timeout from changing IPMonitor's primary
  service. Custom DNS or foreign services remove that rank.

Advisory Darwin socket options include `SO_NOADDRERR` (`0x1023`),
`SO_RANDOMPORT` (`0x1082`), `SO_DEFUNCTOK` (`0x1100`), `SO_NECP_LISTENUUID`
(`0x1120`), `SO_WANT_KEV_SOCKET_CLOSED` (`0x1124`), `SO_NOWAKEFROMSLEEP`
(`0x10000`) and `SO_NOAPNFALLBK` (`0x20000`). `IPV6_USE_MIN_MTU` maps 42 to
Linux 63. [SM-S928B 24C69 evidence](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/booter-native.md#L272-L304) showed mDNSResponder
`ipv4, ipv6` and `a-ok, aaaa-ok` without `SO_NOAPNFALLBK` or `SO_RANDOMPORT` errors.

### Native iKernel VPN shutdown

After reaping the guest, [cleanup](../runtime/xnuhost/src/ikernel_host/vpn_routes.rs)
checks both families. Remove only `FIB_RULE_OIF_DETACHED` rules matching
private protocol, priority, interface and per-unit table. Leave live links
and extra selectors intact. See [tunnel cleanup](native-startup.md#packet-delivery-and-cleanup).

### Native iKernel extended attributes

[`listxattr` and `flistxattr`](../runtime/ikernel/src/path.rs) strip Linux `user.` and omit private ownership,
mode and document metadata. Paths support `XATTR_NOFOLLOW`. Zero size asks
for length and short buffers return `ERANGE`. A false empty list hid Happ's
`Subscription.Attributes` after download. On SM-S938B,
`path::tests::extended_attribute_lists_expose_only_guest_names` passed and
Happ refreshed with HTTP 200, 12 servers and `UPDATED subscription`.
The tunnel itself remained untested in that run.

With [rootless packages](jailbreak.md), guest root can submit one bundle
basename via `/dev/oneios-appmount`. xnuhost pins the package directory,
rejects occupied targets and attaches a read-only `/Applications` view using
`open_tree`, `mount_setattr` then `move_mount`. Teardown removes those views.

### Credential buffers

[AppleCredentialManager](../runtime/ikernel/src/iokit/acm.rs) reads host MIG
requests directly, copying guest addresses with `copy_in`. `io_connect_method`
(2865) supports `ool_in` and `ool_out` up to 64 KiB each via `copy_in` and
`copy_out`, including replies over 4,096 bytes. Rejections log only the first
eight headers and sizes. Never log credentials. On SM-S928B 24C69 the
[device run](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/booter-native.md#L305-L319) showed no `acm: reject` or
`ACMContextCreate failed: -536870206`. Affected clients included coreauthd
(`ACMContextCreateWithFlags`, `SEPControl`, `GetEnvironmentVariable`), ctkd,
akd and devicecheckd.

### Native iKernel modem bridge

Check [radio eligibility](cellular.md#native-radio-eligibility) first.
A QRTR NAS endpoint on an open pipe establishes the QMUX1 link. Carrier
registration is separate. Only an explicit open assigns `baseband.sock`
ownership. Ignore replaced connections and [filter shared eUICC metadata](cellular.md#native-ikernel-euicc-boundary-takeover).

On verified V54AP, [host-managed startup](cellular.md#host-managed-modem-startup)
requires an actual NAS transaction. CommCenter can request discovery before
dyld without claiming QMUX. [The watcher](port-handoff/qmux-lifetime.md)
survives PCI close and releases on power-off. A rejected power request returns
`-EAGAIN` without changing preference.

`ONEIOS_S25_PDN=1` requires [physical and profile matches](cellular.md#native-packet-data-on-s25-ultra-and-s26-ultra).
On [S24 Ultra](cellular.md#s24-ultra-packet-data-in-ikernel) require opt-in,
`galaxy-s24-ultra` and live `SM-S928*`, e3q and SM8650. `ONEIOS_S25_PDN=0` disables fallback
while retaining the bridge. Both guest proxies share one bearer. Data, radio
and channel operations share the worker queue. Join it and release the bearer
before stopping the network manager.

### S26 Ultra baseband descriptor

The [SM-S948B experiment](cellular.md#opt-in-native-radio-on-the-galaxy-s26-ultra)
publishes the scalar descriptor only after eligibility checks and worker
startup. It omits device-tree links and opaque firmware configuration.

## Media and performance

### Native AirPlay sender

[Native VideoToolbox](../runtime/xnuhost/src/ikernel_host/codec_link.rs)
advertises `decoder-codecs=h264,hevc,vp9,av1` with `decoder=auto`.
`decoder=off` leaves encoding available. [`decoder-av1-seq`](hardware-video.md#galaxy-s25-ultra-av1-playback)
defaults to 1 on S25 Ultra, 0 elsewhere, without changing the list.
All formats requeue
decoder buffers on [OCDC MSG_RELEASE](hardware-video.md#ikernel-video-bursts).

For [HEVC mirroring](port-handoff/airplay-mirroring.md), the loader selects
MediaCodec rate control privately for `avconferenced` at exec on verified
24B156 and 24C69 builds with the bridge. The 36-byte OCDC encoder open
passes GOP 4294967294 for [sender timing](port-handoff/airplay-codec.md#screen-rate-and-keyframes)
or 4294967295 for the backend default. Use a matched guest, xnuhost and
encoder. Host coverage alone cannot establish playback quality.

[MediaToolbox disk cache](port-handoff/boot45-playback.md) uses a lazy
positional I/O worker per process that parks between requests. Distinct
Mach receive registrations let a replacement dispatch source survive
deletion of its predecessor.

### Native camera stream changes

Keep `xnuhost`, `oneios-camera` and `camctl` together. [V54 synchronization](build/v54.md#updating-native-v54-camera-support)
reads lens roles and geometry before building the guest profile.
[The link](../runtime/xnuhost/src/ikernel_host/camera_link.rs) validates the
selector before displacing an active stream. Each pending start has its own
acknowledgment. Start and stop deadlines are 8 s and 2 s respectively.

`camera.sock` beside the root uses `SOCK_STREAM` and little-endian fields.
[Selectors](../runtime/bridges/camera/README.md) precede optional commands.
The 16-byte header gives preview and still width and height as four `u32`s.

| Tag | Record after the tag byte |
| --- | --- |
| 0 preview, 1 photo | `u64` timestamp in ns, then NV12 Y and UV at the negotiated size. Byte 1 requests a still. |
| 2 feedback | Actual role byte and `u32` result. After byte 2 opt-in, prepend to the first preview and to subsequent changed results. Older servers ignore the request. |
| 3 RAW16 | `u64` timestamp in ns, sensor width and height (`u32` each), 128 calibration bytes, then one `u16` per Bayer sample in sensor order. Offset 124 in metadata gives clockwise degrees as `u32`. |

1. Byte 3 requests RAW16. The 40 ms initial options window starts after
   the selector and includes helper setup. Incoming options or Stop wake
   the reader. A late request applies at the next physical lens switch.
   `ONEIOS_CAMERA_RAW=0` before open keeps tag 1. See [model defaults and
   automatic fallback](../runtime/bridges/camera/README.md#native-still-capture).
2. Extended controls use an opcode ≥`0x10`, one length byte and up to 64
   payload bytes. On restart replay calibrated zoom before focus. Restore
   the metering region before an active single-shot request, preserving
   cancelled and continuous states. Coalesce consecutive zoom ratios and
   flush before other commands, including shutter and lens change.
3. Keep the first NV12 dimensions across switches. SM-S928B reported
   4080×3060 wide and 5× versus 4000×3000 elsewhere. For different sizes,
   center-crop to aspect ratio and bilinearly sample luma and chroma at
   pixel centers in parallel. A 16:9 preview cropped for 4:3 stills retains
   preview detail. Matching dimensions use copy or rotation. A short write
   advances the buffer offset. RAW16 comes straight from the ring snapshot.
4. Accept one `0x24` acknowledgment per RAW frame with one status byte.
   `RAW16 guest render` reports 3 for Apple CIRAWFilter, 4 for Apple CIImage
   DNG, 1 for vImage, 2 for software and 0 for failure. Check Photos separately.

[Routing](hardware-camera.md#v54-native-camera-routing-on-the-galaxy-s24-ultra)
prefers the closest wider lens on the same side. Reset crop even when two
roles share a camera. Divide requested magnification by actual optical
magnification, then respect hardware limits. Telephoto 35 mm equivalents
relative to wide override nominal stops beyond 10% deviation. Missing
measurements retain nominal stops. SM-S928B's rounded 22, 61 and 113 mm
stay within tolerance.

| Requested | Physical lens | Result |
| --- | --- | --- |
| 5× | 3× or 4× | 5/3× or 1.25× digital zoom |
| 3× | 2× | 1.5× digital zoom. If only wide and 5× exist, start on wide. |
| 5× or 7.5× | 6× | Native 6× or 1.25× digital zoom. Digital crop cannot widen any lens or replace an ultrawide. |

On SM-S948, preserve fixed-rate wide 1920×1080 through restart and lens
changes. [Variable-rate and telephoto](hardware-camera.md#ikernel-rear-video-and-43-capture)
retain the 4:3 workaround. On device check `switching active role`,
`role … started`, still dimensions and `ZoomRatio`. Compare framing and
straight edges in saved images across switches.

### Native thermal and network reporting

Keep [battery return and CPU protection](hardware-power.md#takeover-clock-and-return-policy)
active on every device. At ≥55 °C battery, request return and hold 60% or
a stricter ceiling until return. Interpret `thermal.level` separately from
[network publication](#wi-fi-and-discovery).

- **SM-S928.** iOS and controls use the [enclosure warning](../runtime/bridges/thermal/README.md#native-s24-ultra-enclosure-warning).
  Host logs and background backoff retain aggregate pressure. A
  [cold wallpaper run](port-handoff/turnip-scratch.md) capped 1,681 threads
  at 320 and restored 1,667 after cooldown. One UI returned in place with
  SELinux enforcing.
- **SM-S938 or pa3q.** In [0.1.92](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/booter-native.md#L730-L753), 5 s samples rose from
  60.2 to 103.8 °C (2,134 background threads), then 105.4 °C (2,442)
  before falling to 89.2 °C. A separate 104.6 °C peak preceded GPU host
  OOM errors and abort. Check [current sampling, exclusions and restoration](../runtime/bridges/thermal/README.md#native-s25-ultra-background-work).
  Expect `read every 1000 ms` and `bg backoff heavy (uclamp.max 192` for
  sustained SoC pressure at 95 °C. `ONEIOS_THERMAL_SOC=95,105` selects
  ordinary cadence and backoff at those thresholds. Compare case and SoC
  peaks, frames and return on matched workloads. Temperature reduction
  remains unverified on device.

#### Per-thread background backoff

Backoff evaluates sustained pressure and proactive SoC pacing separately for each
thread. In `bg backoff heavy (uclamp.max 320 sustained, 192 soc-pace` an unboosted
default daemon can receive 320. After boot only lower-priority work (nice +5 and
up) and GPU housekeeping can also receive 192 from SoC pacing. The 28 s boot window
still includes shader compilation.

iKernel assigns nice -4 to app main threads and helpers, 0 to default workers and
+4 to utility workers. The host groups scheduler readings by Linux PID. A negative
nice or boosted process leader, a missing leader, or a normal-policy thread at -4,
+4 or +14 protects that process's normal and utility workers. Explicit background
and maintenance work in the same app stays eligible. This estimates the scheduling
tier: without a frontmost-app signal, an app with only nice 0 threads looks like a
default daemon. A reused worker's new priority takes effect at the next scan.

Before changing a ceiling the host rechecks the task's start time and scheduler
attributes. On promotion or cooldown it restores only a matching task and maximum.
A concurrent floor change can make `sched_setattr` return `EINVAL`. The host
rechecks that thread once and continues. The 55 C battery return and the latched
60% or stricter ceiling still take precedence. Host tests, from `runtime/`:
`cargo test --locked -p xnuhost --lib -- ikernel_host::thermal_link:: ikernel_host::realtime:: ikernel_host::kgsl_boost::`.
The SM-S928B boot on 24C69 reached the post-boot backoff scan and a multi-core CPU
trace showed all eight CPUs active. The trace cannot attribute a score change.

### iDroid features

In `xnuhost.conf`, `ikernel-features=LIST` accepts comma-separated `name`
or `-name` to enable or disable. Last occurrence wins. All default on.
xnuhost handles `guest-oom-first` locally and passes the remainder in
`IKERNEL_FEATURES`. See [feature definitions](../runtime/ikernel/src/features.rs),
[upstream comparisons](port-handoff/idroid-225b97ce.md) and [validation rules](../CLAUDE.md#verification).

| Name | Behavior | iDroid |
| --- | --- | --- |
| `port-limit` | Mach sends wait or time out at 1,024 queued messages. | #3310 |
| `fault-handlers` | Deliver faults to the program's handler. Disabling this makes faults fatal. | #3662 |
| `queued-present` | Queue swaps with render events and window copies after their writers. Disabled, guest and host wait separately. Inherited `IKERNEL_QUEUE_DISPLAY` overrides the GPU host half. | #3422 |
| `qos-policy` | Within the program tier, nice reflects QoS, work-item overrides and background, realtime or fixed-priority policy. Disabled, only self-set QoS counts. | #3177 |
| `compass-motion` | Add the two heading services to the in-memory registry. Otherwise expose only raw magnetic readings. | #3721 |
| `soft-pacga` | Use compatibility stubs when cores lack PACGA or disagree. Two child checks compare cores before launch. The [recorded cache](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/booter-native.md#L791-L810) had 732 sites. | #3441, #3768 |
| `home-cores` | Prefer permitted faster cores for SpringBoard from touch until the next compositor frame (≤80 ms) and foreground cold launches (≤1.5 s). Restore affinity. Explicit masks win. | #3668, #5192 |
| `tsd-reads` | Read thread pointers through iKernel records when x18 may be scratch. Use fwprep's `idroid-tsd-ADDRESS` index or search libSystem and Objective-C on older roots. | #3605 |
| `export-remap` | Back `mach_vm_remap` aliases with an exportable file so a later memory entry keeps them shared. | #2977 |
| `frame-hint` | [Android or vendor power hints](gpu-native.md#frame-hints-and-cold-launches) target ¾ of the refresh period. Disabling passes `--no-frame-hint` and suppresses `FRAME_THREAD`. | #3081, #3623, #5192 |
| `guest-oom-first` | Raise iKernel and iOS `oom_score_adj` to at least 800. xnuhost and GPU host keep inherited scores (normally 500), favoring guest reclamation. | [OneiOS #551](https://github.com/akshaynexus/OneiOS/issues/551) |

### Native transition measurements

After forwarding slot-zero contact IDs 31000–31063, log the benchmark
index and monotonic `SYN_REPORT` time in µs without coordinates. The thermal
worker timestamps existing case and SoC readings in monotonic ms at most
once every 5 s. Neither changes sampling or recovery.

[The GPU child](../runtime/xnuhost/src/ikernel_host/run.rs) keeps an accessible
absolute `HOME` other than `/`. Otherwise it uses session data, defaulting
`XDG_CACHE_HOME` to `$HOME/.cache`. Reims reuses `$HOME/.cache/reims-vgpu-rt`.
Native Vulkan lacks EGL's Android cache. For an absolute non-root data path,
default `MESA_SHADER_CACHE_DISABLE=false` and `MESA_SHADER_CACHE_DIR=<data>/.cache`.
Explicit settings, including `MESA_GLSL_CACHE_DIR`, win. Set
`MESA_SHADER_CACHE_DISABLE=true` to opt out. Other children keep their environments.

### Opt-in iKernel pipeline warmup

Experimental, off by default, with no verified handset frame-time benefit.
Set `REIMS_VGPU_PRECOMPILE` in the supervisor to an absolute, private,
writable directory outside source control for this GPU, driver, runtime and
guest only. Never reuse an untrusted journal.

1. Record without `hot.list`. For selection set `REIMS_VGPU_PIPELINE_TRACE=1`,
   exercise the workload and return normally.
2. On the host run `oneios-tool warmup-select LOG --window START_NS:END_NS --max-keys 8`.
   Repeat `--window` for other `CLOCK_MONOTONIC` nanosecond ranges.
   [Selection](../tools/oneios-tool/commands/log.md#warmup-select) ranks waits
   fully within a range. Match keys to usable entries for the workload.
   With the GPU host stopped, write one lowercase key per line to `hot.list`.
3. The next session verifies and replays selected entries once in order,
   skipping missing keys without a full replay. The one-second budget includes
   GPU host startup. Matching progress releases the wait. An in-flight read
   or driver call may finish later. Check `pipeline-warmup` and `overrun_ns`.

`done` cannot establish a driver cache hit. Android can defer compute until
dispatch or speculative render completion under memory pressure. Trace
measures a wait on an identifiable pipeline, without identifying a missed
frame, replaying animations or covering future variants. Remove `hot.list`
while stopped to keep recording alone. Clear `REIMS_VGPU_PRECOMPILE` to
disable both without disturbing normal caches.

## Host checks

Run from `runtime/` when changing these paths.

```sh
cargo test -p xnuhost --lib ikernel
cargo test -p xnuhost --lib display::scanout_kms_tests
```

The first filter includes `ikernel_host::camera_link::`,
`config::tests::ikernel_engine_has_no_ram_block_and_no_caps`,
child limits, stop handling and protocol tests. The second checks KMS
flip properties. For [device evidence](native-validation.md) verify
first frame, input, behavior under test and return independently.
