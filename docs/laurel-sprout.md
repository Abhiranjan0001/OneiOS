# Xiaomi Mi A3 (laurel_sprout, SM6125)

**Experimental.** The owner unlocked iOS 27.3 (`24C69`) to the Home Screen on the
standalone iKernel GSI with Turnip. Hard resets, long gaps between frames and
excessive space around icons remain open. Earlier hosted XNU results on
`24A446` and `24B156` used different runtimes and memory policies.

## Flashed iOS 27.3 GSI (2026-12-21)

The test phone booted the [Treble GSI](treble.md) on slot `_b` with Android
bootable on `_a`. Encrypted Data contained the iDroid-based iKernel runtime and
prepared root. These instructions assume that installation and authorized root
ADB. Preserve the Android slot and bootloader fallback. Starting the installed
service leaves the engine, slot and guest installation in place.

1. Check `oneios-tool phone gsi service status`. After a `TZ-xpu-uio` reset,
   the first automatic launch records the Linux boot ID and stops before GPU
   startup. The splash may remain visible. Keep the previous console
   (`/sys/fs/pstore/console-ramoops-0`), boot reason and session logs before
   retrying. Root ADB remains available on the tested GSI.
2. For an authorized retry in the same Linux boot, use
   `oneios-tool phone gsi service start`. Confirm `isa_compat`, `plain_forms on demand`,
   `scanout: first flip committed`, then `systemShellDidFinishLaunching` and
   `SB Lock State 1` followed by `SB Lock State 0`. A flip alone only proves scanout.
3. Use `oneios-tool phone gsi service stop` to stop the guest. Verify the service
   stopped before any repair. Slot selection and marking a slot successful are
   separate operations. Marking it successful clears the A/B rollback counter.

See the [service commands](../tools/oneios-tool/crates/oneios-phone/src/gsi.rs)
and [reset guard](../runtime/xnuhost/src/ikernel_host/run.rs). Keep the battery
safeguard enabled. At 55 °C in takeover it requests return and holds a CPU
ceiling of 60% or lower until the session ends.

### What ran on the phone

- The [native runtime](booter-native.md) handles missing instructions on demand.
  The fixes covered simultaneous stub publication, forked launchers and FP16
  instructions in SpringBoard and iconservicesagent. No hosted `A64T` table
  is needed. Staged Turnip drove direct Vulkan scanout at 720×1560 and 60 Hz.
- Backboardd reported `First boot is finished` and
  `explicitlyDismissed:YES finishedStartup:YES`. Setup Assistant asked for a
  language. The phone reset about 146 s after iKernel started. The previous
  console showed neither a final GPU fault nor an out-of-memory panic.
- Migration left only `lastPrepareLaunchSentinel` in the setup plist. The
  [stopped guest repair](guest-recovery.md#native-setup-preferences-after-migration)
  saved the original and restored installer defaults while retaining the sentinel.
  This was a targeted write for that exact state. The keys survived another
  reset during icon rendering after a first flip at 29 s.
- With `--turnip-sysmem-once` the first flip took 27.47 s. Backboardd dismissed
  the boot overlay and the owner unlocked the phone. The session ran for over
  six minutes before a manual stop. The cause of the earlier resets remains unknown.

### Display and rendering

Android's 320 dpi density and the panel's reported 283 PPI describe different
things. The first guest selected 3× and clipped both outer columns at 240×520
points. [Display selection](../runtime/xnuhost/src/ikernel_host/options.rs)
now passes `--panel 720x1560@283` plus `--phone-display 720x1560@2` for a
360×780-point layout. A second photo showed four columns and the whole dock.
Both icon-state files placed `org.oneios.ControlCenter` first on page 3 as
a system app. There was no user container.

The Mi A3 defaults to a conventional notch and staged Turnip uses
`TU_DEBUG=sysmem,noubwc` on the standalone GSI. `ikernel-dynamic-island=1`
keeps the firmware traits. `ikernel-turnip-uncompressed=0` restores the
earlier `nocb,sysmem` preset. Preserve and restore any explicit setting.

For an approved comparison on a stopped slot B iKernel service, the optional
`--turnip-sysmem-once` or `--turnip-auto-once` flag on `phone gsi service start`
requests `sysmem,noubwc` or `noubwc` for one GPU launch in this Linux boot.
An explicit driver environment wins. Neither option changes the persistent config.

### Frame pacing

These [drag measurements](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/laurel-sprout.md#L27-L67) used 120 input moves/s and a step of
six native touch units. Averages cover complete scanout windows. Session age
differed between runs, so the table cannot isolate the effect of each change.

| Setup | Test duration and mean FPS | Other observations |
|---|---|---|
| First unlock, system memory | 15 s each, 28.41 and 9.88 | No drops or release waits |
| Native 2× layout | 15 s each, 42.62 and 18.81 | Both outer columns visible |
| Ordinary start, conventional notch | 15 s, 43.41. Then 30 s, 20.38 | 575 frames in 28.21 s, longest guest SwapEnd gap 1,145 ms, no dropped presents |
| Asynchronous memory-object collection | 15 s, 15.62. Then 30 s, 28.94. Profiled 20 s, 15.42 | Repeated intervals at 3–5 FPS |
| Compact artwork and fixed 60 Hz timing | 30 s each, 4.64 and 6.55 | Vertical spacing still excessive |
| Automatic tiling, `noubwc` | 5.16 | One boot |
| System memory and swap pacing | 30 s each, 5.24 and 6.69 | Longest gaps 1,236 and 905 ms, no scanout drops or release waits |

The panel tops out at 60 Hz. A single 60 FPS window does not establish sustained
60 FPS. Check guest SwapEnd gaps alongside scanout and release waits.

## Host identification and hardware

This was the first non-Samsung OneiOS Treble test device. The inventory comes
from [iOSPlus10, laurel-sprout at b2ffcac](https://github.com/akshaynexus/iOSPlus10/tree/b2ffcac/docs/laurel_sprout)
and the [host profile](../profiles/host-xiaomi-mi-a3-sm6125.toml).
The [runtime row](../runtime/bridges/hw/host_device.rs) and
[CLI mirror](../tools/oneios-tool/crates/oneios-phone/src/host.rs) govern
detection and defaults. The profile records the older 2D memory estimate.

On an authorized rooted Android host outside a session, use
`oneios-tool phone status` and `oneios-tool phone hw --out out/mi-a3-hw`.
The latter saves hardware and Treble records on the host. Compare `treble.txt`
with the [Treble checks](treble.md). Keep identifiers and raw captures private.

| Component | Identification and limits |
|---|---|
| Host | `xiaomi-mi-a3` matches Mi A3, `laurel_sprout`, SM6125/Trinket or platform `trinket` even with an empty SoC property. Snapdragon 665, LineageOS 24, Linux 4.14.357, legacy HIDL via `/dev/hwbinder`, unlocked A/B bootloader. |
| CPU | Four Kryo 260 Gold (A73, `0x51af8002`, capacity 1024) and four Silver (A53, `0x51af8014`, 572). ARMv8.0 lacks PAC, LSE, RCpc, PAN and scalar FP16. |
| Memory and graphics | 6 GB (5,738,336 kB), Adreno 610 v1 (`0x06010000`), 320–950 MHz, KGSL without GMU or `/dev/udmabuf`. |
| Panel | Samsung S6E8FCO or GVO R692A9 AMOLED, waterdrop cutout 179.2×53 px, 75 px corner radius. `panel0-backlight` maximum 2047. |
| Input | Goodix GT9883 or FocalTech FT3518. Direct multitouch takes precedence over wake keys on `fts_ts` (event2). Keep PM6125 PON and GPIO 5 side keys ungrabbed. |
| Other hardware | WCN3990 Wi-Fi/Bluetooth, MAX98927 and WCD937x audio, PMI632 smb5 charger and ERM vibrator, CAMSS gen1 HIDL camera. Their presence does not establish working guest bridges. See also [GNSS discovery](guest-recovery.md#native-gps-daemon-selection). |

## Earlier hosted XNU results

### Hosted defaults

The hosted row sets `hw-backend=treble` with fallback, `gpu=auto`, `astc=0`,
720×1560 at 2× and 60 Hz, `ONEIOS_BRIGHT_MAX=2047` and a 4,000 ms return
grace period. It does not declare takeover support. Explicit options win.

- `ram=auto` sizes fixed, prefaulted, locked RAM with 1,024 MiB for GPU buffers,
  a 512 MiB session reserve and 200 tasks (100 awake, `ram-task-cost=2M`).
  **The earlier zero GPU reserve is unsafe with KGSL SVM.** See the OOM below.
- [Hosted configuration](../runtime/xnuhost/src/config.rs) adds
  `oneios-cpufreq-classes=0x3c8` for default and user-initiated work on Gold
  cores. At 50 Hz, BMI160 frames produced 150 HID reports/s with no SPU client.
  Backboardd held 60% of an A73. `sensors-hz=25` halves the report rate.
- With `gpu=auto` or `3d`, `sheng-tu-debug=nocb,noconform` accounts for the
  Adreno 610's lack of hardware multiview. The backboardd pool uses 4 MiB
  blocks, a 5,000 ms reserve window and a 16 MiB buffer cache.
  Without a renderer, `oneios-gpu-metal=0` avoids publishing a Metal device
  that refuses every open.

## 7. Phone bring-up of iOS 27 (`24A446`, arm64e) on the Mi A3 (2026-11-30)

These are historical results. The original standalone script has been retired.
The first test used root ADB without `su` or the OneOS app. Android and HWC
held about 2.5 GiB and the DRM card. The four-core run used the display
helper, a manual launch and graceful SIGTERM (`xnuhost I exit 0`).
Only 677 MiB fit the original estimate. Its 2 GiB allocation was unlocked
and must not be reused as a target.

The second run stopped Android and HWC, used all eight cores and triple-buffered
KMS on connector 28, CRTC 89. Of 5,590 MiB total and 4,924 MiB available,
3,840 MiB were prefaulted and locked, with zero swap. AMFI remained enforcing.
The [original runs](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/laurel-sprout.md#L250-L363) used kernel `37b7dcc7a78b` and the stock
27.0.1 image with unchanged trust caches.

| Milestone | Beside LineageOS, four cores | Standalone, eight cores and A64T v1 |
|---|---:|---:|
| Early boot complete | 292 s | 154 s |
| Backboardd opened framebuffer | 438 s | 199 s |
| First frame with content | 484 s | 234 s |
| FIPS POST | 22/22 in 7.07 s | Passed in 6.842 s |

The first screen showed the Apple logo. The standalone run delivered
56 KMS flips in 10 s, none over 50 ms late. The 22,756-entry guest log
showed no hangs, watchdogs, XPC timeouts or jetsam kills. Audio and haptics
services started. The Lock Screen was unconfirmed on this build.

### What affected hosted startup

- Touch reached iOS 103–408 µs after scanning once the classifier recognized
  `fts_ts`. The CPU classifier distinguishes Kryo parts `0x800` and `0x801`
  from Oryon. When Qualcomm `core_ctl` isolates cores, a cluster mask avoids
  single-CPU pins being redirected to CPU 0. The standalone run used
  1,804.8 and 2,016 MHz. Preserve the original governors and `core_ctl`
  settings on return.
- The four-core run consumed 402% of 800% CPU, including backboardd at
  215% and lsd at 165%. A 24 MHz guest timebase on a 19.2 MHz counter
  produced about 10,000 launchd time traps in 30 s. Chronod separately
  aborted in QuartzCore `query_displays` during widget setup.
- `non-pac-emu`, a 4 MiB kernel LSE pool and task-stub emulation reduced
  traps reaching the host from 1.35 million/min to 292–804/min in the first
  tests. The separate stub count is essential when interpreting these numbers.
  QuartzCore's `0x1eee1001` and `0x1ee60128` identified missing FP16 moves.
  Scalar FP16 and FJCVTZS later ran in the stub, with zero FP16 traps reaching
  xnuhost in the standalone sample.
- Repeat execs failed after first launch. Launchd retried usermanagerd
  229 times and searchd 173 times. Keybagd exited, and SpringBoard and
  backboardd waited for RunningBoard. The second 4 KiB page still contained
  signed load commands (usermanagerd through byte 4,448). Retaining original
  bytes across that range fixed `OS_REASON_EXEC` with enforcement on.
  The [fault table](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/laurel-sprout.md#L261-L270) records the stacks and instruction classes.

The historical [A64T v1 table](a64-lowering.md) applied 1,523,740 edits to
86,852 content-matched pages and used 349 zero-filled pages (353,248 words).
It left the sealed volumes unchanged. The runtime protects dyld headers,
tracks signed ranges per task and mapping, and checks page content before
reusing physical frames. The table and runtime results below apply only to
hosted XNU.

### Hosted 24B156 on the standalone GSI

The [December 1 GSI](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/laurel-sprout.md#L365-L399) kept Android on `_a` and left `_b`
unmarked for fallback. The test system shrank from 2.5 GiB to 680 MiB,
kept vendor HALs and USB setup, and exposed root ADB through `4e00000.dwc3`.
A storage lock-order fix let APFS start. Restoring a nonzero OLED backlight
after modesetting (`bl_scale=1024`, brightness 1023/2047) made KMS visible.

With kernel `c31139639c84`, 3,840 MiB locked and 5,218 MiB initially
available, the phone delivered 59 flips in 10 s without a late flip. Stock
4.14 lacked both VBO and udmabuf support. [KGSL SVM](gpu-host.md) instead
mapped buffers with `KGSL_MEMFLAGS_USE_CPU_MAP` at `0x700000000` in sixteen
256 MiB slices. Metal reached stage 5, status 0. Backboardd used 82+9 MiB
and cameracaptured 53+4 MiB with zero refusals or fence timeouts. In 803 s,
62,704 log entries showed SpringBoard reaching PosterBoard with no hangs,
watchdogs, XPC timeouts or jetsam kills.

**Slow startup.** In a longer session the first frame took 222.9 s. Of
262 gestures, 260 had no following guest frame. At 8,253 s the host used
324% CPU (292% system), lsd 104% and backboardd 60%. Host trap counts
were flat after 1,222 s. Task-stub signal handling was invisible to those
counters. [LaunchServices registration](guest-startup.md#slow-first-app-registration-on-xiaomi-mi-a3)
continued for 2.3 hours while Gold cores were 34–77% idle. Individual
data-protection errors did not prevent registration.

**Resets and memory.** Later boots reached SpringBoard in about 89 s
(previously 188 s). One reset followed KGSL translation faults, another
was `kernel_panic,oom` at 243 s. SVM buffers consume host memory outside
locked guest RAM. Reserving 1 GiB leaves roughly 2.75 GiB for the guest.
Treble also raises an inherited `oom_score_adj=-1000` to 0 so Linux can
end the process under pressure.

After [73cd1882](https://github.com/akshaynexus/OneiOS/commit/73cd1882), `reboot,tz-xpu-uio` still occurred 218–352 s
after power-on without a final GPU fault. The GSI alone ran eight minutes.
Simulated Bluetooth reset at about 236 s and stock governors at 250 s
after xnuhost started. Those single runs do not establish a cause.
See [Treble evidence](treble.md) and the
[GPU fault and memory records](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/gpu-host.md#L677-L817).

### Hosted instruction diagnostics and validation limits

The [shared-cache investigation](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/laurel-sprout.md#L401-L473) distinguished code after a
dylib's load commands from standalone executable headers. Keeping every
first page unchanged left 560–792 header pages/min during startup. Newer
hosted runs can use code after the load commands while preserving the header
and FIPS text. Check `dsc-header pages lowered`, `stub-fast` and host
`thermal: sys` together. The 60 s summary counts traps handled by both
the stub and xnuhost separately.

| Hosted 24B156 table | Hash pages | Edits | Zero pages / words | SHA-256 prefix |
|---|---:|---:|---:|---|
| Original phone table | 86,994 | 1,568,273 | 304 / 304,540 | `57d0d6f27a1c` |
| Rebuilt on host, 103 dylib headers handled | 87,099 | 1,569,293 | 304 / 304,647 | `350a1d6bc401` |

The format stayed at v1. Older runtimes skip header entries and older
tables omit them. The runtime checks original page hashes and words.
The cache-only table excluded standalone binaries such as lsd and
backboardd. Retain the matching runtime, stub and original table together
for rollback of a historical installation.

[Follow-up samples](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/laurel-sprout.md#L475-L531) still recorded 36,000–62,000 stub traps/s
(2.18–3.71 million/min, mostly PAC), 163–353 restored header pages/min
and about 325% system CPU. Two hot locations were offsets `0x2828` and
`0x2fc4` in main executables. A third was deliberately preserved FIPS text.
The [runtime](../runtime/core/src/insn.rs) now rounds `32 + sizeofcmds`
to a 4 KiB kernel page. The [offline builder](../tools/oneios-tool/crates/oneios-a64/src/table.rs)
still reserves 16 KiB units for standalone Mach-O files.

**Host-tested only for the range change.** The tests cover the 4,064/4,065-byte
load-command boundary, multi-page headers and telemetry. On a comparable
hosted boot, look for fewer restored pages and stub traps, lower system CPU
and successful repeated launches without signing failures. `by last pc`
attributes each live thread's whole interval to its last region (FIPS, shared
cache, exec header or other). Exited threads lack a region. The sample PC is
from the busiest thread that minute. See the [host test inventory](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/laurel-sprout.md#L228-L248)
and [Treble integration tests](../runtime/bridges/hw/test_treble.rs).
