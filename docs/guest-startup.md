# Guest startup and helpers

[Userland](userland.md) · [Hosted image hook](guest-layout.md) · [Native startup](native-startup.md)

<a id="6-boot-contract-what-the-booter-and-kernel-must-provide"></a>

## Hosted boot contract

`boot-contract.json` (schema 1) is a specification emitted by the
[tweak hook](../tools/oneios-tool/crates/oneios-tweaks/src/tweaks.rs). Compare it to
the [loader's tree](../runtime/loader/src/machine.rs) and
[hosted patches](../kernel/patches/oneios-hosted/README.md). The file itself
does not configure a running kernel.

| Field | Check |
| --- | --- |
| `adt.root`, `chosen`, `product`, `buttons` | Identity and buttons from the [device profile](../userland/config/device-iphone18,2.toml). With an identity tree the loader filters `name`, `AAPL,phandle`, `exclaves-enabled`, `has-exclaves` and the supplied gamut from `/product`. [Artwork defaults](guest-platform.md#missing-artwork-traits) apply without a tree. |
| `adt.required` | Stable 64-bit `unique-chip-id` for IOPlatformUUID and ByHost preferences. Three 6-byte Wi-Fi, Bluetooth and Ethernet addresses avoid 5 s MobileGestalt waits per answer. Include both manifest property nodes for cryptexd, board and chip IDs, `arm-io/wlan`, Bluetooth transport 10 and `defaults/vmm-present`. |
| `adt.absent` | Omit `baseband` to avoid starting hardware CommCenter and `filesystems/fstab` to avoid [mount-phase-2 exit 66](#historical-hosted-boot). |
| `display` and `scale_note` | Match framebuffer mode, points, [UI scale and QuartzCore](guest-platform.md#follow-the-hosted-scale-through-the-boot). |
| `launch_policy.disable_jobs`, `override`, `force_enabled` | Check [Data ownership and jetsam marks](guest-layout.md#hosted-daemon-policy). The seed carries the override. The old report says the kernel rewrites it wholesale. Hosted patches reconcile selected jobs on existing stores. |
| `launch_policy.service_manager` | Start `/private/var/oneios/bin/oneios-init` once and supply launchd's bootstrap port, following Droid-VM's `spawn_service_manager` and `droidvm_fix_ownervisor_bootstrap`. |
| `addon_mounts`, `app_cryptex`, `staged_apps` | Check the [read-only views after Data mounts](guest-layout.md#hosted-files-and-mounts), including 0031 for Extensions and 0056 for MediaCapture. |
| `kernel_features` | Owner trust, launch policy, helper startup, file protection classes in xattrs, software key store and AES, MobileGestalt cache invalidation and text fixups. |

**Keep the active seed and Data paired.** Hosted [0004](../kernel/patches/oneios-hosted/0004-README.md)
unpacks the seed with ownership and mode on first start. A changed seed hash,
even from editing a report inside the seed, can trigger destructive reinitialization
when it differs from the existing verified marker. Follow [component updates](../CLAUDE.md#existing-phone-installations)
and preserve the matching rollback files.

<a id="7-guest-helpers-userlandhelpers"></a>

## Guest helpers

### Native iKernel

The [builder](../tools/oneios-tool/crates/oneios-tool/src/build_ikernel.rs) pins iDroid
[`1a7bdada`](port-handoff/idroid-1a7bdada.md). [`c5efe1f5`](port-handoff/idroid-guest-c5efe1f5.md)
records earlier V54 lens selection and stereo PCM work. The V54 kit includes audio,
camera, DNS, GPS, Ultra Island, VPN, boot guard, status bar, camera zoom, the companion
and installer. `oneios-tool build ikernel guest --guest-parts clipboard` builds
`dev.idroid.clip` with [OneiOS's entry point](../userland/ikernel-clipboard/Clip.m)
and iDroid's service. Clipboard and regression programs stay in build output.

Preparation installs the signed [companion](../userland/OneiOSApp/README.md) at
`/Applications/OneiOS.app`. A changed bundle invalidates derived LaunchServices
registration. Initial placement can append a page to compatible saved layouts.
Updates respect a user's folder, Dock or page. Firmware migration operates on the
Data copy so the original remains available. These transitions have host coverage.

If SpringBoard created the layout later, follow the [reversible icon procedure](build/diagnostics.md#native-companion-icon).
Check both the system bundle and any matching container. Pinning the system icon
leaves its `platform-application` and `com.apple.private.security.no-container`
entitlements, signature and registration intact. A user install needs a user build
and appropriate provisioning.

### Hosted XNU

Use `oneios-tool build helpers core` with the [guest toolchain](build/guest.md).
The [six signed helpers](../userland/helpers/README.md) target arm64e on iOS 27.
Check `owner-trust.json` against the binaries. A missing manager affects helper
startup independently of launchd's job policy.

| Program | Evidence and interpretation |
| --- | --- |
| `oneios-init` | Runs `enabled/NAME` services outside launchd. `services.d/NAME.conf` supports `arg`, `env`, `uid`, `keepalive`, `throttle` and `bootstrap`. Rejects unsafe writable definitions. Check `log/` and `state/status`. |
| `oneios-bootstat` | Console `ONEIOS-GUEST stage=` and `state/boot` advance through `bootstat-up`, `backboardd-up`, `springboard-process` and `springboard-up`. Trust lock and screen changes only after `finishedstartup`. `springboard-gone` means the process exited. |
| `oneios-mg` | Compare product type, class, screen dimensions, scale and subtype with `identity.expect`. |
| `oneios-thermal` | Every 5 s, publish `OneiOSThermal.ThermalPressureLevel` to `com.apple.system.thermalpressurelevel` and correct thermalmonitord changes. Look for `ONEIOS-GUEST thermal level=`. |
| `oneios-oslog` | Requires bootstrap. Hosted 0121 can stage the manager, logger, service and enable marker as an add-on. See [log transport](#hosted-log-transport). |
| `oneios-seed` | Standalone pax extractor in `overlay/userland/bin` when supplied. It rejects unsafe paths, devices and hard links and records the hash last. Hosted 0004 uses its own kernel extractor. |

### Hosted log transport

[oneios-oslog](../userland/helpers/oneios-oslog.m) reads `OSLogEventStore.localStore`
with `OSLogEventStream` every 5 s. On iOS 27, `OSLogEventProxy` instances always
answer `NO` to `respondsToSelector:`. The reader uses `class_respondsToSelector`
to find the available fields. `oneios-oslog=live` selects the diagnosticd live stream,
`=all` includes Info and Debug, and `=0` disables it. Writes of up to 3,800 bytes
carry records through `/dev/oneios-oslog` on `OB_CH_OSLOG` channel 8 to
[`session/ioslog.log`](../runtime/bridges/devices/bridge_dev.rs) with 64 MiB rotation.
Use `oneios-tool phone ioslog`, `oneios-tool phone log --file ioslog` or
`oneios-tool phone pull-log --live DIR`.

[S24 Ultra boot 12](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/guest-startup.md#L74-L81) showed `hasMsg=1` but lost events after `timed` corrected a clock
about 38 hours ahead. A date-based start scanned about ten prior boots at 66–86% CPU
for 80 s. The reader now starts at the last boot and filters `bootUUID` against
`kern.bootsessionuuid` before deduplication.
It uses `machContinuousTimestamp`, rejects wall-clock watermarks and `newestDate`
more than 60 s ahead, and retains the EOF position across empty sweeps.

<a id="71-the-metal-plug-in"></a>

## Hosted GPU plug-ins

### Adreno on iOS 27

[Build the guest plug-in](build/guest.md) for the exact target and
[verify the bundle and manifest](image-format.md#the-metal-plug-in-of-an-image-made-on-the-phone).
An upstream iPad build assumed fixed QuartzCore addresses relative to
`CARenderServerStart` at `0x1846dce88`. Those writes can corrupt iPhone backboardd.
Compare `oneios-target`, `NativeAdrenoMetal.build.json` and the signed CDHashes
of `NativeAdrenoMetal` and `libvulkan_freedreno.dylib`. The hook checks for
changes after signing and records `tweaks.info.metal_plugin`. The [41/41 MetalCheck result](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/guest-startup.md#L97-L120)
came from an SM8650 phone running iPadOS 27.0.1. It does not establish
compatibility with the iPhone cache.

The kernel reads `.clients`. The plug-in checks adjacent `.publish` and `.primelist`
and uses `/private/var/ngpu/debug` for switches. With `astc=1` the fallback list
can retain APPLE2 and MTL2,2. [Snapshot format](../userland/metal/SnapshotFormat.inc)
keeps SpringBoard cards JPEG or PNG by default. In backboardd,
[brightness initialization](../drivers/brightness/README.md) selects BLControl
(mode 1) before CoreBrightness chooses VMBLControl (mode 3). Missing plug-in or
`oneios-bl-mode=0` leaves the virtual path.

<a id="72-the-galaxy-a56s-guest-mesa-userlandmetal-amd-ios-165"></a>
<a id="73-the-galaxy-a56s-metal-plug-in-userlandmetal-amd-ios-165"></a>
<a id="74-the-galaxy-a56s-opengl-es-userlandmetal-amdgl-ios-165"></a>

### Experimental Galaxy A56 graphics on hosted iOS 16.5

`oneios-tool build guest radeon` builds the arm64 20F66 kit for `iPhone10,3`.
This is a [hosted Xclipse experiment](a56-gpu.md). It establishes no A-series iKernel
support. The two bundles use separate MIT-licensed ports. For symbols, hooks and
earlier validation see the [original guest GPU record](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/guest-startup.md#L129-L220).

| Component | Interface and diagnostics |
| --- | --- |
| Mesa | radeonsi with ACO, no LLVM, via Darwin vdrm and the amdgpu virtio native context, open type `0x4149`. `liboneios_radeonsi.dylib` exports `oneios_radeonsi_screen_create(why, why_size)`. Look for `vdrm-darwin: connected` and `oneios-radeonsi: screen`. `oneios-amdgpu-probe` covers device, capset, BO, GFX NOP and fence. `--screen` adds clear/readback. |
| [Radeon Metal](../userland/metal-amd/NOTICE) | Jesvi-iOS `a13e406`. `OneiOSRadeonMetalDevice` loads `libOneiOSRadeonAir.dylib` with AIR, Gallium and radeonsi compiled in. Check `MetalPluginName` and `MetalPluginClassName`, `com.oneios.radeonmetal` and `oneios-gpu-text: … RM`. |
| [Radeon GL](../userland/metal-amd/gl/NOTICE) | iOSPlus10 NegroniGL. `IOGLESBundleName` selects `OneiOSRadeonGL.bundle` under Extensions. Its MH_BUNDLE exports 129 GLD and 18 GLI entries, `gliTerminateLibrary` and `oneios_gl_probe`. Checked 20F66 bindings give Mesa EAGL contexts. Look for `com.oneios.radeongl`, `… RG` and rates at 600 frames then every 3,600. |

- **Metal access.** The default excludes backboardd, mediaserverd, PosterBoard,
  AegirPoster and WeatherPoster. Adjacent `OneiOSRadeonMetal.clients` accepts one
  name per line or `*`. `oneios-metal-profile` defaults to 1. The experimental
  `oneios-radeon-backboardd=1` path lacks device proof.
- **GL access.** `OneiOSRadeonGL.clients` accepts `*`, `NAME` or `-NAME`.
  `OneiOSRadeonGL.bundle/off` closes access. On a radeonsi failure, softpipe normally
  serves clients except backboardd, which keeps CPU composition. `oneios-gl-softpipe=0`
  disables the fallback and `=1` includes backboardd. BackBoard preflight and
  `oneios-gl-probe` check a triangle and IOSurface round trip.
- **Packaging.** `oneios-tool ios gpuaddon OneiOSRadeonMetal.bundle OUT --gl OneiOSRadeonGL.bundle`
  assembles the sidecar. `oneios-tool image a56-gpu-place --stage STAGE --out DIR`
  reads a staged kit and writes candidate sidecar, trust and manifest files to an empty
  output directory. Only compatible kernels with the GL bundle receive
  `oneios-gpu-amd-gl=1`. Older kernels retain CPU composition and the CoreImage fixup.

<a id="8-what-launchd-backboardd-and-springboard-need"></a>
<a id="9-what-is-still-missing-for-springboard"></a>

<a id="how-to-read-what-user-space-did"></a>

## Diagnose hosted startup

Work from a stopped session's [read-only Data view](image-format.md#reading-a-used-data-store)
and matching OS tree. The console omits many launch failures.

1. Check the OS and SystemOS mounts, dyld cache, three Apple trust caches, owner
   CDHashes and required boot tasks (fsck, mount phases, Data protection and
   launchd cache loader). Missing software AES delayed configd by five minutes.
2. Read `/private/var/log/com.apple.xpc.launchd/launchd.log` for starts, refusals and
   exit reasons. `oneios-tool image tweaks boot-check --data DATA_TREE --root OS_TREE`
   fails for a missing log, invalid override ownership or mode, or an unexpectedly
   started disabled job. It distinguishes `DisableAllowed = false` exceptions.
3. Check [key store behavior](guest-services.md) for keybagd and securityd. The
   default hosted software implementation has no passcode, no stash on selector 34,
   empty SEP metadata on 93 and per-file class xattrs. **It offers no hardware
   security boundary.**
4. For backboardd, verify IOMobileFramebuffer, touch HID, CoreAnimation preferences,
   backlight and the accelerator's `MetalPluginName`. Missing calibration crashed
   CoreBrightness on 26.5. Applicability to 27 was unresolved.
5. For SpringBoard, check phone identity, setup and migration state, watchdog
   preferences, CommCenter and sleepd, PosterBoard's store and visible stock apps.
   Compare `oneios-ls-state:` and `oneios-icons-state:`. Hosted 0043 retains a complete
   LaunchServices database. 0060 clears stale `com.apple.LaunchServices.error` before
   launchd to avoid a needless re-registration. On 24A446 iconservicesagent could
   discard `com.apple.IconsCache/<UUID>` on build, language, owner or ACL mismatch.

<a id="10-the-pc-boots-of-2026-11-11-what-the-image-and-the-device-tree-answer"></a>

<a id="the-daemon-policy-in-force-as-data"></a>
<a id="filesystemsfstab-the-tree-must-not-have-it"></a>
<a id="overprovisioning-nothing-to-supply"></a>
<a id="tzinit-unable-to-locate-data-resetting-to-system-partition"></a>
<a id="seen-in-passing-for-their-owners"></a>

## Historical hosted boot

Two [24A446 QEMU runs on 2026-11-11](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/guest-startup.md#L222-L344) used kernel `8ba32d67…`.
These were host observations. The old disabled list and missing helpers do not
describe today's package.

- **Job policy.** launchd read the root-owned 0644 override between `finish-demo-restore`
  and `sysstatuscheck`. Of 725 jobs, 142 were disabled, including 27 eager jobs.
  None of those 27 ran or became pending. The first five minutes recorded 70 spawned
  jobs, 54 pending at load and 18 separate hardware or OS refusals. The noncellular
  CommCenter job ran under the stock label without an exit during that window.
- **Mount failure.** Apple describes multiple roles in one APFS container. Hosted
  images have separate containers already mounted by the kernel. With
  `/filesystems/fstab` and `os_env_type=1`, fsck passed in 15 s, but phase 2 looked
  for Data role 64 in the boot container and stopped with `mount: missing data volume`,
  exit 66. Without the node, `failed to get filesystem entry` and `not required in env: 0`
  were expected. A node without `os_env_type` and assigning a role to the separate
  Data volume were untested.
- **Benign messages.** `apfs_boot_util 2` sought role `0x2c0` and tried to reserve 1%
  (up to 1 GiB) in the read-only 6,157,238,272-byte SystemOS container. It ignored
  `e00002c1`. Without `/var/db/timezone/tz_latest`, tzinit linked
  `/var/db/timezone/zoneinfo` to `/usr/share/zoneinfo.default`. Neither message
  requires another volume.
- **Exits hidden from the console.** The first launchd log showed `SIGSEGV` for
  parsecd, runningboardd and powerexceptionsd, plus `SIGTRAP` for wcd and twice
  for SpringBoard. Another powerexceptionsd exit named dyld's
  `!sMemoryManagerInitialized` assertion.

<a id="11-what-else-costs-performance-or-reliability-audit-of-2026-11-22"></a>

## Interpreting historical performance logs

The [2026-11-22 audit](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/guest-startup.md#L346-L379) covers 262,923 entries over 47.6 minutes.
Use `oneios-tool ioslog` for timebase conversion. The original decoder assumed
125/3 at 24 MHz. Unscaled 625/12 ticks at 19.2 MHz made 10 s CPU samples appear
0.19 s apart. Counts survived, rates did not.

| Observation | Interpretation |
| --- | --- |
| Hosted disks reported `isssd is (0)` | XNU used 40/85/200 ms periods and 25/100/500 ms windows. The loader supplies iPhone defaults, including tier 3 at 20/100 ms. The cost of locks held during throttling was unmeasured. |
| 21 aonsensed and 16 prngseedd starts | Missing AON and SEP hardware led to 10–20 s respawns. [Daemon policy](guest-layout.md#hosted-daemon-policy) now covers these and related retry loops. |
| Two E vCPUs saturated, others 85–99% idle | 20–32 fps with only 1.4–5.6 ms GPU time, 90 SpringBoard hangs (214.9 s) and 126 widget watchdog kills. Hosted 0085 opened E-to-P scheduling. |
| 116 HEIC failures, 105 Chrono watchdog kills | Check the encoder path separately from the 123 missing IOGPU references and 230 early `swap_wait` messages. |
| 5,002 AttentionAwareness notifications in eight minutes | Delivery lagged by 16–26 s. Causality was unresolved. Wi-Fi reused 16 of 20 scan requests. Missing preference opens fell from 791/min to 16/min. |
| Missing MobileAsset locks | 351 linguistic data, 60 depth model, 52 speech and 11 query parser misses. Let mobileassetd create locks with actual assets. |
| Blank Fitness onboarding offline | The first scene was ready. Fitness+ queries took 82.3 and 93.3 s before `AMSErrorDomain Code=205` and onboarding. A connected run was unverified. |

The same audit recorded missing tuning folders, colors, artwork and service lookups.
See [product identity](guest-platform.md#missing-product-type) and
[hosted camera and audio](hardware-camera.md). The loader uses `ONEIOSV54AP` because
`V54AP` triggered AVGestalt webcam handling and `OneiOSAP` lacked a digit required
by 24B156 CommCenter.

<a id="111-launchservices-first-boot-seeding-on-a-slow-phone-xiaomi-mi-a3-2026-12-01"></a>

### Slow first app registration on Xiaomi Mi A3

The [24B156 Treble session](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/guest-startup.md#L380-L413) lasted 2.3 h. lsd used 100–155% CPU while
registering 347 apps and 495 extensions, about 6 s each. It saves only at completion.
The earlier 24A446 host count (346 apps, 928 plug-ins) suggested roughly three hours.
An interrupted first registration can repeat on the next normal boot.

- Look for `Seeding database with UID: 501`, advancing `registered app bundle` lines,
  then `Noting rebuild statistics` and a later `oneios-ls-state:` naming a `.csstore`.
  Keep the normal return and thermal safeguards available throughout.
- The 843 `set_data_protection … UNSUPPORTED` reports matched 843 distinct containers.
  With no `MNT_CPROTECT`, registration still succeeded. Fast disk stats code 45 also
  indicated an unsupported operation. A 16 MB `EXC_RESOURCE` report kept lsd PID 124.
- Default work ran on A53 cores (capacity 572) while A73s were 34–77% idle.
  Check `oneios-cpufreq: classes on the P cluster and boosted 0x3c8` and `perf: qos:`
  for work on CPUs 4–7. Hosted 0115 targeted that imbalance. The Mi A3 profile's
  `sensors-hz=25` addressed separate motion load (backboardd at 60%). The original
  report lacked post-change timing. The remaining cost per bundle is unresolved.
