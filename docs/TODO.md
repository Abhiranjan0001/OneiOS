# OneiOS to-do

Work that is known and wanted but not on the critical path to a first phone boot. The boot itself and its
blockers live in the board, [agents.md](agents.md), and the status in [../README.md](../README.md). Keep this list
short: an item here has a one-line what and why, and points at the file or doc that describes it.

## After 0.1.100: open work (2026-12-19)

The owner ran 0.1.99 on the S24 Ultra on 2026-12-19: the microphone, share sheet and AirDrop still fail. 0.1.100 has a second
microphone fix. Release notes: [releases.md](releases.md).

### Galaxy S23 stuck on the Apple logo with iKernel ([#414](https://github.com/akshaynexus/OneiOS/issues/414))

Known: the same S23 (5.15 kernel) booted iKernel on 0.1.93, 0.1.94 and 0.1.96, and failed on both 0.1.97 switches. The
S24 Ultra (6.1 kernel) boots 0.1.97. backboardd starts, then opens no HID service and no display. The cause is not
proven. A review of the `v0.1.96..v0.1.97` changes in `runtime/ikernel`, the iKernel host and the guest parts found none.
`3a580453` adds one restart with a stack dump and keeps the stack limit finite
([native-runtime.md](native-runtime.md), "BackBoard that never opens its input devices").

- [ ] Get an S23 log from 0.1.99. Look for `panel link on` (good), or `backboardd pid N hangs before it opened the HID
  services` and the stacks after it. Fix what the stacks show.
- [ ] With no such log, compare iKernel binaries built between the two tags on an S23. Start with `5c44959a` (#394),
  the iDroid update.

### Galaxy S23 heat limits from PR [#402](https://github.com/akshaynexus/OneiOS/pull/402)

- [ ] Boot the new limits on an S23 before the next release and compare the `thermal:` and `frame:` lines with 448 /
  120000. The `galaxy-s23` row now has `thermal-cap-uclamp-max=640` and `thermal-cap-dwell-ms=30000`, the S24 Ultra's
  values (2026-12-19, host-tested only). The 55 C battery return and its 60% cap are unchanged. Hosted XNU only.

### Galaxy S24 Ultra ([#415](https://github.com/akshaynexus/OneiOS/issues/415))

- [ ] Boot the AirDrop fix ([airdrop.md](airdrop.md), "The radio was always 50 ms late"). The owner's 0.1.97 log (station on
  5220 MHz) heard 3 frames in 60 s while it sent 1586: each channel change was asked for at the start of a 65 ms slot and
  the driver starts it 50 ms later. Proof: `awdl: the radio follows the whole sequence`, `rx act` in the `awdl: 60 s`
  line growing beside an iPhone, then a file in each direction. Compare Wi-Fi speed while the share sheet is open.
- [ ] Hosted XNU still asks for one channel per slot (`OW_AWDL_CHANNEL`), so it has the same delay. Send it the sequence
  once the iKernel path is proven on a phone.
- [ ] The share sheet hangs and iOS's watchdog ends Photos (twice in the report, 0.1.97). The cause is not known: that
  log has no stack. The next runtime logs it: share from Photos, wait for the app to close, and read the lines after
  `hangs, iOS's watchdog ends it` ([native-runtime.md](native-runtime.md), "An app that iOS's watchdog ends"). Fix what
  the main thread waits for.
- [ ] Boot the microphone fix (`fix-ikernel-mic-sources`, 2026-12-19, host-tested only). On 0.1.99 our audio driver refused
  the list of data sources that VirtualAudio writes before it records ([hardware.md](hardware.md), "VirtualAudio's
  sources are refused"). It needs the new guest kit. Proof: `ikernel: mic: iOS started recording`, then a Voice Memos
  recording that plays back, then Siri. If it still fails, read the log as in the next item.
- [ ] The microphone still does not record on 0.1.99 (the owner's S24 Ultra, 2026-12-19). Voice Memos starts and stops
  at once. Siri now stays open but hears nothing, so `2bcd9dc1` did not fix it. The same driver without our volume
  control records in Voice Memos on this iOS build upstream
  ([iDroid #609](https://github.com/tiann/iDroid/pull/609)), so the missing control was not the cause. Read a 0.1.99 log
  of one Voice Memos try, in this order. Report #416 has the same fault on
  a Z Fold5 (0.1.98): its log has `mic: on` and no `iOS started recording`, so iOS never asks for input there:
  - no `ikernel: mic: audiomxd: pcm opened`: iOS has no input; look at the FIFOs and the installed driver.
  - `opened` but no `ikernel: mic: iOS started recording`: iOS refuses the route; read audiomxd and VoiceMemos with
    `oneios-tool phone pull-log`.
  - both lines: the capture helper; read `oneios-audio: microphone:` and its `mic PCM peak`.
- [ ] The S Pen's side button and the Action Button do nothing in iKernel (the owner, 2026-12-19). In the owner's 0.1.97 log
  the side button was set to Volume Up and the pen taken out of its slot 0.2 s later. For the 10 s until it was set back
  to none there is no `ikernel: pen: side button` line. Either no `BTN_STYLUS` edge came from `sec_e-pen`, or its key
  did not reach the guest: the log cannot tell, because only a key that was sent is logged
  (`runtime/xnuhost/src/ikernel_host/pen_link.rs`, `button_main`). Check that the reader gets the edge with the pen hovering
  and away from the screen (there the button is a Bluetooth event, which we do not read). The choice also goes back to
  `none` at each session start: keep it. For the Action Button, Settings must list it, and its key (page 0x0B, usage
  0x2D) must arrive in iOS; on an S26 Ultra it did on 2026-12-17 ([s26.md](s26.md)).

### Galaxy S26 Ultra ([#417](https://github.com/akshaynexus/OneiOS/issues/417), runtime 0.1.99)

- [ ] Boot 0.1.101 and confirm the lag is gone. The report's GPU ran at 160 MHz, its lowest clock: the takeover's cap
  overflowed 32-bit arithmetic in Android's shell (`max_gpuclk=160000000` at "100% of top" in its return log), so every
  frame took 20-28 ms. Fixed by [#419](https://github.com/akshaynexus/OneiOS/pull/419). Proof: `S26_SOC_GPU: 100% of top: ...
  max_gpuclk=1300000000`, then `frame:` lines under 16 ms.
- [ ] 334 background processes were ended for memory when the Camera opened in the same report. Read the memory lines of
  a 0.1.101 log first: the slow GPU held the frames longer.

### Galaxy Z Fold5 ([#416](https://github.com/akshaynexus/OneiOS/issues/416), runtime 0.1.98)

- [ ] Boot the sound fix: look for `did not start: opened again as a mixer track`, then sound.
- [ ] Boot the flashlight change: `torch link: connected (backend camera-helper` and a lit LED.
- [ ] Boot the rear camera fix: `SM-F946` no longer asks for RAW16 stills, the last step before both hangs (`role 1 start
  timed out after 8000 ms`). Look for `hal: configured cam 0`, then a live preview and a photo. That RAW16 is the
  cause is inferred: the front camera has no RAW16 and opens.
- [ ] Heat and stutter: `cpufreq_max_limit` goes back to 1843200 and the clocks stay low. Who writes it is not known.
- AirDrop cannot work there: the phone has no Wonder radio (`awdl: no Wonder radio found`).

### OneOS app ([a6e537ed](https://github.com/akshaynexus/OneOS/commit/a6e537ed))

- [x] Its new host tests pass (`:core:root:testDebugUnitTest :core:model:test :app:testFullDebugUnitTest`, 2026-12-19).
- [ ] On a phone: a new install that picks iOS 27.3, and **Delete the old iOS 27.2.1 copy** after an update. The 72 GiB
  of free room the first one asks for is an estimate.

### Gunyah

- [ ] Run **Prepare Gunyah guest** on a phone with 0.1.100: the step must show its percentage, and a retry over the
  existing `/data/local/tmp/oneos-ios` must end with "ready" and keep `data.img` (host-tested only).
- [ ] On a phone: **Prepare Gunyah guest** over an installed iOS image (27.2.1, and 27.3): no download, the guest's images
  are hard links to the installed ones, and the 27.2.1 and 27.3 native kernels boot. Built and host-tested only.
- [ ] iKernel's 27.3 is an unpacked root, not an image set, so Gunyah there still runs the version of `image/`
  ([gunyah.md](gunyah.md)).

## Camera

**Working on the Galaxy S24 Ultra** for still photos on all four rear cameras and the front camera.
See the [camera checklist](camera-todo.md) for per-lens results and acceptance checks.

- [ ] Verify the complete RAW capture, Apple processing and Photos save sequence on every lens.
- [ ] Test near and far focus, exposure, zoom changes and rapid captures in a detailed scene.
- [ ] Check video and higher-resolution modes on hardware, then repeat on other supported phones.

## AirPlay

**Partially working on the Galaxy S24 Ultra** with iOS 27.3 (24C69), tested on 2026-12-16.
The TV played YouTube Music from Safari. Screen Mirroring recovered from the frozen
first frame and severe corruption, but motion was still too slow. The owner reported
playback on the last Safari video attempt. Repeatability and sustained video need verification.
See the [AirPlay checklist](airplay-todo.md) for the test sequence and logs.

- [ ] Measure mirroring latency and dropped frames with adaptive bitrate in portrait and landscape.
- [ ] Verify direct YouTube video and sound together, including seek and reconnect.
- [ ] Change tracks in YouTube Music and check that playback continues past 100 seconds.

## Bridges: follow Project Treble / GSI standards where a HAL is reachable

OneiOS runs as a Treble/GSI-style container: the switch stops the Android framework (zygote, system_server, apps)
but leaves the vendor HALs and `surfaceflinger`/`audioserver`/`cameraserver` running, and iOS's bridges become
their clients ([hardware.md](hardware.md)). Today the bridges are a mix:

- **Through the vendor HAL (Treble-standard), keep as is:** Bluetooth (HIDL `android.hardware.bluetooth@1.1`
  over hwbinder), camera (provider HAL + Camera2 NDK), GPU (KGSL), display (surfaceflinger).
- **Direct to a kernel node (below the HAL), because the owning HAL lives in the dead framework:** haptics (evdev
  FF), backlight (`/sys/class/backlight`), light sensor (evdev `als_rear`), touch/buttons (evdev), network
  (`/dev/tun`).

**To do:** audit each direct-node bridge and move it onto a vendor HAL that stays up in a session where one exists,
so the path is Treble-correct and portable to other devices. Known concrete case first:

- [ ] **Light sensor through the sensors HAL.** `als_rear` read by evdev returns 0 lux on the S24 (the rear ALS
  data goes through the sensor hub / SSC, not that evdev node; the front ALS is hub-only). The correct path is a
  direct client of the vendor sensors HAL (AIDL `android.hardware.sensors`), which keeps running when
  system_server is gone. See [hardware.md](hardware.md) section 7a and the `als_rear` facts. This is also what
  auto-brightness needs to reach CoreBrightness.
- [ ] Audit haptics, backlight, touch and network the same way: is there a vendor HAL that stays up in a session,
  and is the HAL or the kernel node the right surface for each? Record the verdict per bridge in `hardware.md`.
- [ ] Where a bridge must stay on a kernel node (no HAL survives the framework), note why in `hardware.md`, so the
      choice is deliberate and documented, not accidental.

**Why:** a HAL is the device-independent, vendor-maintained surface; a raw `/dev`/`/sys` node is device-specific
and can be fed by a different subsystem on another SoC (the ALS-vs-sensor-hub case). Using the HAL where one is
reachable makes OneiOS correct here and portable later.

## Make the iOS image on the phone, and user docs to build and change it for their own phones

The owner's request (2026-11-15). Today the image set and `kernel.kc` are made on a PC or a Mac and staged over USB.
Apple's files can never be in a release (CLAUDE.md), so each user must make them from Apple's own IPSW. The tools
that make them are already Rust (`oneios-tool`), so the OneOS app can run them on the phone. Do this when the kernel
stops changing every day.

- [ ] **`oneios-tool` for Android arm64.** Cross-build it with the NDK (the parts the phone needs: `remotezip`,
  `image`, `prelink`, `package`'s Apple-file check), ship it in the runtime release, and run it as root from the app.
  Check that its speed and memory fit on the phone (the Mac's prelink took 4 s).
  *State (2026-11-16):* built with the NDK (cd42491, 14.7 MB stripped); `oneios-tool serve` is the app's way in (#52: one
  root process per flow, JSON lines, all cores at nice 10-19, the thermal stop); downloads for a mobile network:
  `pause`/`resume`, the `net` event, tries with backoff, parallel ranges (`connections`, `give_up_s`), a part kept
  with its state file for a later run (#61 merged); `runtime/package.sh` puts it into the
  runtime package as `bin/oneios-tool` and beside it with its `.sha256`, in CI and the release (#49 merged; no tagged
  release has it yet); the fork's app runs it as root (`oneios_root.sh tool`, OneOS #10 merged). Not run on the phone. Left: the
  speed and memory of `prelink`, `remotezip` and `apfs-copy` on the phone ([building.md](building.md) section 7 has
  the steps for the Mac).
- [ ] **Build the kernel on the phone too.** The default is to download our released `xnu.macho` (`kernel/publish.sh`,
  `kernel/release-kernel.txt`; open-source XNU and our patches, no Apple binaries). The phone must also build it
  itself, fast: port the Linux build (`kernel/build-linux.sh`: clang, lld, the XNU build system, MIG) to arm64
  Android (the NDK's or a bundled clang and lld), all 8 cores, ccache and incremental builds so that one patch
  rebuilds in minutes. Guess: a full build about 10-20 min on the S24 Ultra (the 4-CPU PC took 800 s, the Mac 186 s);
  measure it. Keep the phone cool: nice 19, never realtime, stop on the thermal line.
- [ ] **Build the iOS-side plug-ins on the phone (Metal, camera).** Today they need Xcode. On the phone: clang for
  arm64-apple-ios, `ld64.lld`, and the SDK's stubs made from the user's own IPSW (the dyld cache's exports as
  `.tbd` files, the headers we write or the open-source ones). Apple's SDK is never shipped. Not proven: check
  first that the plug-ins link and load this way on a PC.
- [ ] **The app's "Make iOS image" step,** in the same flow as the Android systems' screens (fork #5):
  1. download the runtime and `xnu.macho` from the OneiOS release (SHA-256 checked);
  2. fetch only the needed parts of the iOS 27 IPSW from Apple's server for the user (`remotezip`, no full 10 GB),
     or take an IPSW that the user gives;
  3. unpack the volumes (`image apfs-copy`), apply the root tweaks and write `xnuhost.conf` for the phone;
  4. prelink `kernel.kc` (`prelink`, then the audit and `stubs-check`);
  5. stage as today, with the same checks.
  Show the step, the space it needs, the time left and the reason when a step is refused. Keep the work and its
  temporary files in the stage, and remove them on a cancel or a failure.
  *State (2026-11-16):* the app's side is merged (fork #10, `bb1ef38`, main's `app/` pin: Set up iOS 27's image step and
  Tools on iOS 27's page open **Make iOS image**; root's `begin image`, the tool's `make-image` into
  `image.new` with its work in `<stage>/make`, root's `finish image`; the screen shows the tool's steps, progress,
  time left, space and refusal; the downloads' pause, resume and net as the tool's README has them;
  [../oneos/interface.md](../oneos/interface.md) section 9). Left: the tool's
  `make-image` command (the steps above in one request; `tweaks` is still `not-ported`), then a run on the phone.
- [ ] **Nothing has to stay on a PC or a Mac** (the owner, 2026-11-15): every step above runs on the phone itself,
  and fast. A PC or a Mac stays an option for developers, never a need.
- [ ] **User docs: build it and change it for your phone.** A short guide in plain steps, separate from the
  developer docs:
  - install the APK, download the runtime, make the iOS image in the app, switch, return;
  - the same steps on a PC or a Mac for those who want to (`docs/building.md` shortened);
  - change it for another phone: the hardware backends (`hw-backend=samsung|treble`, `docs/hardware.md` 7e), the
    device profile (what a new phone needs: SoC, GPU, kernel features, the side keys, the touch screen), the
    `xnuhost.conf` settings (RAM, the display, the S Pen), and how to report a session's logs (`oneios-tool phone
    log`, `cycle --only collect`);
  - what is safe to change and what must not change (the way back to One UI, CLAUDE.md's rules).

## iOS as the main system of a session (the owner, 2026-11-22)

One UI's Android userspace should not run beside iOS, within the limits: no security protection is touched, the
Linux kernel stays as it is, only what root on the stock system allows. The inventory, the direct kernel interfaces,
the gains and the stages are in [plan-ios-first-session.md](plan-ios-first-session.md).

- [x] Stage 1: `oneios-tool phone procs`, the process list with CPU and RAM (read only; host and stand-in tested).
- [ ] The three captures on the phone (One UI idle, a session idle, a session in use): the plan's section 1.3.
- [ ] Stage 2: the fork's stop loop without 15 `getprop` a second; the switch stops zygote's restart list where no
  bridge uses it (the return restarts those services already).
- [ ] Stage 3: the display on DRM/KMS with surfaceflinger and the composer stopped (a read-only probe first).
- [x] Stage 4: `ram-session-reserve` from the measured floor (2026-11-23: 1536 MiB with the lock, the swap-in floor of two sessions; with the tasks counted on their own, docs/booter.md 2.2 "The terms of 2026-11-23").
- [ ] **Thermals, the S24 Ultra (2026-12-03, from the saved sessions):** the session's sustained burn is
  ~740% of 800 host CPU (sys ~340%) for tens of minutes under ordinary app use; the case climbs 37 -> 50 C to the
  SLEEPING gate; the SoC junctions plateau at 94-96 C while the kernel's own first passive trip is 108 C, so the
  bridge tells iOS HEAVY for most of a loaded session (50 `heavy (was nominal` events in the 2026-12-02/03 logs)
  although the silicon is not throttling; and the case rides 47-50 C at the SLEEPING edge, a cap toggle every 60-90 s
  (15 in, 12 out). Candidates measured into switches, awaiting an A/B phone boot each:
  `ONEIOS_THERMAL_SOC_TRIPS=1` (+ `ONEIOS_THERMAL_SOC_SAMPLES=2/3`, the SM8750 phones' rule raised to the kernel's
  own trips, docs/hardware.md 7h) and `thermal-cap-dwell-ms` (the ride, runtime/bridges/thermal/README.md). The
  guest side's top resident is backboardd (average ~90% over 901 `oneios-cpu` windows, six logs) and spawn storms
  pay ~70 us/fault on the host (`oneios-top`'s vm_fault lines) — the display and memory agents' side.
- [ ] **The thermal listener's cool-down gates, generalized:** if the A/B accepts `thermal-cap-dwell-ms`, consider
  the same dwell for `PerfPowerServices`' replies or the guest's own reactions (nothing today; measured first,
  `oneios-tool log thermal` gives the counts).
