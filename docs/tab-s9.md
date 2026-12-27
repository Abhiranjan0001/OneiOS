# Galaxy Tab S9 Wi-Fi (SM-X710) — iPadOS 27 experimental port

> **Experimental.** The SM-X710 owner reported reaching the iPadOS Home Screen on 2026-12-13 with the artifacts from
> [run 49022416449](https://github.com/Abhiranjan0001/OneiOS/actions/runs/49022416449). The session was very slow. The
> tablet drained its battery and booted One UI after charging. Later sessions confirmed in-place return using the volume keys.

This target pairs the **Samsung Galaxy Tab S9 Wi-Fi** (`SM-X710`, codename `gts9wifi`, `SM8550` / `kalama`) with **iPadOS 27.0.1** (`iPad17,3` / `j820ap`, build `24A446`) instead of iOS. A 27.2.1 (`24B156`) profile exists as unfinished groundwork, but it is not currently buildable end-to-end or offered by the app/CI.

## Host hardware facts (`[F]`, from live SM-X710 root dump, 2026-12-11)

- **Model / Codename / SoC:** `SM-X710` / `gts9wifi` / `SM8550` (`ro.board.platform=kalama`, `soc0.machine=KALAMA`, `soc_id=519`, `dt=qcom,kalama-mtp,qcom,kalama,qcom,mtp`).
- **Firmware / Kernel:** Android 17 (`X710XXU6FZK2`), `Linux 5.15.197-android13-8-34491669-abX710XXU6FZK2`.
- **CPU:** 3x Cortex-A510 (`0x411fd461`, cap 266) + 2x Cortex-A715 (`0x411fd4d0`, cap 811) + 2x Cortex-A710 (`0x412fd470`, cap 811) + 1x Cortex-X3 (`0x411fd4e0`, cap 1024), all Arm `0x41` with hardware ARMv9 PAC/LSE/RCpc.
- **Memory:** `MemTotal: 7386724 kB` (~7.04 GiB usable of 8 GB).
- **GPU & Buffer nodes:** `/dev/kgsl-3d0`, `/dev/dri/card0`, `/dev/dri/renderD128`, `/dev/dma_heap/system`, and `/dev/gunyah` are present; **`/dev/udmabuf` is absent** and `/dev/kvm` is absent. Because `/dev/udmabuf` is missing, `gpu=auto` uses KGSL-SVM (`ram-gpu-reserve=896M`) or falls back to 2D.
- **Display & Backlight:** DRM `card0-DSI-1` (`GTS9_ANA38407_AMSA10FA01`) exposes `2560x1600` at `120/60/30` Hz, while SurfaceFlinger (`wm size`) reports `1600x2560` (density `340`, override `300`). Backlight node `/sys/class/backlight/panel0-backlight/max_brightness` is `456`.
- **Input:** `sec_e-pen` (`event8`), `sec_touchscreen` (`event9`), `sec_touchpad` (`event10`), and key devices `gpio-keys` (`event0`), `pmic_pwrkey` (`event2`), `pmic_resin` (`event3`).
- **Kernel watchdog flags in `/proc/cmdline`:** `kernel.panic_on_rcu_stall=1` and `softdog.soft_panic=1` are active (`watchdog.stop_on_reboot=0`), matching the S22+ safety constraint: do not aggressively pin/starve little cores until tested on hardware.

## iPadOS guest target (`iPad17,3` / `j820ap`)

- **Guest identity:** `iPad17,3` (`J820` / `J820AP`, `chip_id=0x8142`, `board_id=0x0C`), `artwork-device-idiom="pad"`, no Dynamic Island (`island-notch-location` omitted), `@2x` UI scale (`1024x640` points at `2048x1280`).
- **Profiles:**
  - `profiles/ipados-27.0.1-iPad17,3.toml` (`24A446`, the supported target)
  - `profiles/ipados-27.2.1-iPad17,3.toml` (`24B156`, incomplete: its J820 security pins, class/prelink records, runtime kb key, and app choice are not finished)
  - `userland/config/device-ipad17,3.toml`
  - `kernel/unixnu/profiles/os/ipados-27.0.1-24A446/` and `kernel/unixnu/profiles/os/ipados-27.2.1-24B156/`
- **J820 kernel support:** the `24A446` class layouts, reviewed prelink pairs, stubs, and hosted-driver fixtures are committed under `kernel/prelink/` and `kernel/patches/oneios-hosted/`. The CI workflow verifies a complete `kernel.kc` prelink; [run 48881408087](https://github.com/Abhiranjan0001/OneiOS/actions/runs/48881408087) built the kernel, runtime, and APK successfully.

## macOS on the Tab S9 (owner decision, 2026-12-27)

The tablet moves from iPadOS to macOS on iKernel. This branch carries upstream's macOS fixes (merged 2026-12-27) and
the Tab S9's landscape macOS layout ([macos-ikernel.md](macos-ikernel.md#galaxy-tab-s9-wi-fi-sm-x710)). Set up
macOS from the OneiOS app's OneMacOS page, which needs the runtime's `lib/guest-mac/` (Reims graphics, audio, DNS)
and 65 GB free on `/data` for the restore-image download and the prepared root. Not booted on the tablet yet.

## Current Tab S9 defaults and known limits

- The Apple ID stack is off by default (owner decision, 2026-12-27). The profile adds `oneios-sapd-inject=0
  oneios-appleid-compat=0` to the boot arguments, so the native SAPD session (`oneios-anisetted` on 127.0.0.1:6969, the
  compat-shim mounts and the launchd cache bind) does not start and no shim is injected into the account and store
  daemons. On this tablet iCloud answered `ICLOUD_UNSUPPORTED_DEVICE` (HTTP 409 on `/setup/signin/v2/login`) and the
  App Store's first-use review failed (`convertWizard`, AMS error 305) with both OneiOS's stack and iDroid's iauth
  0.6.0. Apps install by sideloading (OneInstaller, TrollStore Lite). To turn the stack back on, put
  `boot-args-add=oneios-sapd-inject=1 oneios-appleid-compat=1` in `xnuhost.conf`; an explicit value there wins.
  Host test: `config::tests` (the Tab S9 profile asserts). Previously the line was set in `xnuhost.conf` by hand and
  the app rewrote the file on the next switch, dropping it.
- `panel-fallback=2560x1600@60`, `scale=2`, `display-present=window`, and the default display format. The 60 Hz guest default reduces display work during bring-up. Set `hz=120` in the session configuration to restore 120 Hz. The display helper rotates the landscape guest onto Android's portrait layer space; `touch-rotate=270` and `pen-rotate=270` apply the inverse input mapping.
- Session 8 (d34b477a) reached 2048 MiB guest RAM with 896 MiB reserved for GPU sizing. This estimate is not a cap.
  KGSL reported 1058 MiB held and host MemAvailable reached a low of 1753 MiB. Keep automatic sizing and host headroom.
- Since session 9 the guest renders 2048x1280 at 60 Hz and scales to the panel, reducing each full RGBA16F frame from 31.25 to
  20 MiB. It sets memory-class=auto and caps retained Metal prewarm pipelines at 256 instead of 1024. To compare
  with session 8, set width=2560, height=1600 and memory-class=off in xnuhost.conf and restore oneios-prewarm-max=1024
  in the boot arguments. Check edge taps, widget layout, GPU faults and app launch time after the change.
- In hosted mode, use the return shortcut. Hold both volume buttons for three seconds to request an in-place return to One UI.
  The switch script arms the host-side key readers before the guest starts.
- **Metal is built into the Tab S9 runtime archive starting with `0.99.3-tabs9metal`.** The workflow builds the verified `iPad17,3 24A446` sidecar and checks that the runtime contains it. Import the runtime through OneOS to update the existing image. The runtime checks both product and build when selecting its packaged add-on.
- Session 8 logged 136 GPU page faults and a 240 KiB KGSL buffer failure just before backboardd exited.
  The log does not establish causality. Touch-to-flush reached 24.9 seconds and 164 of 298 jetsam kills were due to
  page shortage. The volume chord worked and One UI was restored in place. Daily use and peripherals remain unverified.

- Session 9 (c26b05c3) confirmed 2048 MiB locked, memory class 15 and the smaller frame. In 373 seconds it logged
  39 jetsam kills (37 idle exits and two process limits), 96 GPU faults without guards and a 4 KiB mmap_svm ENOMEM
  in backboardd. The service exited 10 ms later and SpringBoard restarted. One UI restored in place.
  On Adreno 740 the renderer now drains that context and retries a failed ENOMEM mapping once. Look for
  `recovered mmap` or `mmap_svm failed`, guard allocation/mapping errors and any repeat service exits.
  This does not address the source of the out-of-window GPU reads.

- KGSL-SVM frame timing now tracks successful `xnu:backboardd` submissions through fence completion and
  guest readback. This interval includes time waiting for the fence worker. It excludes the initial upload.
  The Tab S9 skips per-submit buffer scans for legacy guard addresses below its SVM window. Dynamic fault
  guards remain enabled and reject driver-rounded mappings that would overlap another buffer or exceed the limit.

- At 44782.989 in session 9 the host scanned 57,752,724 KiB in 10 seconds for just 45,074 KiB of transfers.
  KGSL-SVM now merges consecutive guest memory segments at creation, compares candidate zero pages against a
  full zero page before reusing its fingerprint, and sorts readback locks in place. Compare `up` and `dl` times
  at similar scan sizes per submit. These optimizations still check buffers omitted from the guest command list.

- When another GPU context is busy, the renderer checks shared command buffers even if they were previously
  marked idle. A pending writer must finish before the next context uploads those pixels. When all other
  contexts are idle, the renderer skips the shared-buffer search. This ordering change needs a tablet test.
  The `inv` and `dl` averages use completed readbacks, including work flushed before a guest fence arrives.
  Failed waits on that path now count toward `not retired` and do not count as completed frames.

- Direct GPU uploads wait for prior work that can write the same buffer. A failed wait leaves the affected
  mappings unavailable for uploads and new submissions. Memory checks refresh a low estimate that includes
  previously charged allocations before refusing another buffer. The 128 MiB host reserve stays in place.
  A refusal before allocation no longer evicts a guard at the requested address.

- Session 9 recorded 2,028,798 reads of `systemos.img` over the session. A first virtio read contained in
  one newly verified chunk now copies from the verification buffer. Previously verified chunks and requests
  spanning several chunks use the ordinary file read. Compare `oneios-disk` device and gate times during boot.
  Only first reads can save a file read, so the total request count does not predict the speedup.

- Session 9 reported `chip 0x43050a00 (gpu id 6760)`. The older decimal model formula gives 6760 for this
  chip. When the driver omits the model or supplies that derived value, the guest capset and MSM query now
  return 740. Check the startup line for `gpu id 740` and compare page faults and resets independently.
  Full-size command requests reuse the host's request buffer. Short layouts retain zero padding.

- The return log recorded a failed write to `panel/brightness` followed by a successful restore to
  `panel0-backlight/brightness` at 121. The return script now skips disabled nodes reporting
  `max_brightness=0`, matching the brightness bridge. A missing maximum still permits restoration.
  The inactive node's maximum was not logged on the tablet.

- The 09:06 session ran e65ff1cc for about 26 minutes. iPadOS locked 1792 MiB, recorded 1122 jetsam kills
  (522 page shortages), and returned to One UI. The host's minimum MemAvailable was 2081 MiB. The X710 now
  estimates 3 MiB per awake task, leaving the GPU and session reserves intact. Replaying the 5412 MiB
  post-display reading yields 2048 MiB. Verify actual locked RAM and both memory margins on the next boot.
  All 180 logged GPU faults were outside the SVM window. Requests there now cover only the faulting page and
  suppress immediate retries of the same rejected page for one second. An 8 KiB backboardd mapping failed
  despite the previous retry. On Adreno 740 an ENOMEM retry now uses a new allocation at the same address
  after another host memory check. Neither change establishes why the GPU accessed those addresses.

## Build and remaining hardware validation

For a first retest, use the APK and runtime from the same successful `tab-s9-ipados` run. An existing installation can import the new runtime on its own.

1. Extract the two Actions artifacts named `oneos-apk` and `oneios-runtime-24A446`. Install the `*-tabs9-debug.apk` on the rooted SM-X710 and copy `oneios-runtime-*-tabs9-arm64.tar.zst` to the tablet as an archive.
2. Open the OneiOS setup page in OneOS. Choose **Use a runtime file I have** and select the Tab S9 archive. The app's upstream runtime download is for the upstream releases. The Tab S9 runtime supplies the `24A446J820` kernel and `iPad17,3` profile.
3. Choose the on-device image build and select **iPadOS 27.0.1 (24A446)**. OneOS downloads the Apple files and builds the image locally. After the setup checks pass, start the hosted session and verify the Lock Screen, Home Screen, and volume-chord return to One UI.

To rebuild from source or validate the rest of the port, follow the steps below.

1. On a Linux x86_64 or macOS build host with Rust, NDK, and `xnu-linux-toolchain`:
   - Run host tests (`cargo test` in `tools/oneios-tool`, `runtime/bridges/hw`, `runtime/loader`, and `runtime/xnuhost`, plus `sh scripts/port/test-verify-host.sh`).
   - Fetch the small iPadOS kernel inputs with `oneios-tool build fetch --only kernelcache,devicetree,buildmanifest profiles/ipados-27.0.1-iPad17,3.toml`.
   - Build the fully prelinked hosted kernel with `oneios-tool build kernel --profile ipados-27.0.1-24A446 --out tab-s9`, then build the runtime and iPadOS image set. The `tab-s9-ipados` GitHub Actions workflow builds and checks the kernel and produces the runtime/APK artifacts without distributing Apple firmware. Enable both `build_kernel` and `build_runtime` when requesting a runtime artifact manually. The APK job uses the OneOS commit pinned by the branch.
2. Install the newest artifacts on the rooted SM-X710 and retest the current fixes:
   - Reach the Lock Screen and Home Screen without the earlier zram/OOM failure.
   - Verify `2048x1280@60` landscape output, `window` presentation, half-float frames, and touch/S Pen coordinates in both orientations. Compare `frame:` and `input: touch:` in `xnuhost.log` while opening Settings and returning to the Home Screen.
   - Hold Volume Up + Volume Down and confirm an in-place return to One UI, including after a forced xnuhost stop.
3. Verify KGSL-SVM stability with `ram-gpu-reserve=896M` and the automatic session reserve, then test audio, Wi-Fi, Bluetooth, backlight (`456` maximum), sensors, and clean restoration of every Android service.
4. Build the Metal add-on with `oneios-tool build guest metal --device iPad17,3 --build 24A446` on macOS. If
   `metal-plugin` is registered in Actions and has an `xcode-27` runner, it can build the same target `iPad17,3 24A446`.
   The iPad target builds the Metal bundle and its add-on. The workflow builds the capture plug-in for the iPhone target only. On a rooted test tablet in One UI,
   stage the matching `NativeAdrenoMetal.gpuaddon` with `oneios-tool phone addon FILE`. Keep its `.cdhashes` beside it.
   Confirm the guest loads the iPad bundle and compare `frame:` timing with the CPU-composited run. Use
   `oneios-tool phone addon --remove` to remove the staged add-on for the next boot.

If the iPadOS UI is unresponsive and USB ADB still works, `oneios-tool phone return` requests an in-place return from the host. Save the previous run's logs before starting another session.

```sh
oneios-tool phone log --file return --tail 120
oneios-tool phone log --file outcome
oneios-tool phone log --file display --tail 60
```

The return log shows whether the watcher saw the request, stopped xnuhost, and reached the One UI restoration checks.

## Experimental native iKernel on SM-X710

Keep the hosted image staged for the app preflight. Native mode uses its own root and DRM takeover. The [0.99.7 build](https://github.com/Abhiranjan0001/OneiOS/commit/56cc4fbd) reached SpringBoard on the SM-X710 with Reims presentation and an in-place volume-key return. Audio, Safari and Home Screen rendering had problems. Back up the tablet first. Android takeover is preselected on SM-X710. XNU allows you to uncheck it. Native iKernel always uses takeover and needs the prepared root before switching.

### Display and widget test on 0.99.15-tabs9ikernel

The [0.99.14 build](https://github.com/Abhiranjan0001/OneiOS/actions/runs/49546220873) presented 7,283 frames successfully on X710 while the reported widget layout and wallpaper preview were wrong. The session recorded 15 GPU queue delays above 33 ms and one chronod breakpoint before the first swap. A clean return to Android followed the stop request.

The [native launcher](../runtime/xnuhost/src/ikernel_host/run.rs) gives the GPU-backed X710 guest a 1600×2560 portrait panel at 2x. Touch and pen stay in portrait coordinates. The [Reims sampling pass](../runtime/ikernel-gpuhost/patches/reims-vgpu/0016-x710-portrait-scanout.patch) turns the frame once for 2560×1600 KMS. A flat start initially selects landscape left before reporting the actual flat position. The [widget startup wait](../runtime/ikernel/src/proc.rs) is limited to the first launch and expires after 18 seconds. No widget layout, wallpaper or account data is reset.

Use the matching APK and runtime on the existing root. Check for X710 guest 1600x2560 and chronod startup in the session log. Check Home and Customize when flat, in portrait and in both landscape orientations. Tap all corners and compare the S Pen tip with its hover position. Return to One UI using the hardware controls if touch is displaced. Restore the previous runtime as a unit if necessary.

The 0.99.15 tester confirmed that the widgets and wallpaper preview display correctly. The log shows the 1600×2560 guest mode, chronod starting after BackBoard is ready and a clean return to One UI. App Store browsing remains stuck loading. The App Store exit in the previous session was a manual swipe. Its current log shows a nonblocking connect request whose outcome was never recorded.

### Updating an existing root to 0.99.16-tabs9ikernel

The Android graphics process uses the stage's private `data/reims-cache` directory for Reims compilation and pipeline caches. It shares those files across sessions. The first run fills the cache. Compare a second run with the same wallpaper and the same scrolling and touch sequence. The 0.99.15 test logged 166 GPU handoffs over 33 ms in 6,737 present attempts, all in the first three minutes. Keep the 0.99.15 display geometry when comparing builds. Game performance and App Store browsing still require testing.

### Recording and catalog test on 0.99.14-tabs9ikernel

The 0.99.12 hardware log confirmed the J820 scale and MobileGestalt refresh. The user still observed visual problems. The session had 22 queue-to-host delays above 33 ms and five display waits above 50 ms. Both failed presentations were logged after the stop request. Avoid using the successful presentation count as a measure of smoothness.

ReplayKit reached ProfileLevel validation and crashed before encoding a frame. The new HEVC descriptor lists Main and Main10 automatic level selection. The surface format must match the requested depth. Record a short clip and check the saved result. The catalog log records only selected program names, exit status and sampled initial socket errors. A pending nonblocking connection does not establish that TLS or catalog requests succeeded. Compare Wi-Fi join and DHCP events before opening Safari and the App Store in the same session. This update includes the [optional camera trial](https://github.com/Abhiranjan0001/OneiOS/commit/e7c025a8).

### Native camera trial on 0.99.13-tabs9ikernel

The [0.99.12 runtime](https://github.com/Abhiranjan0001/OneiOS/commit/49d70ae5) carried a hosted H9ISP plug-in. iKernel uses its own signed ISP.mediacapture provider and camera socket. This build includes the provider for an optional test. Normal preflight and service sync leave the camera alone.

Under One UI with the session stopped, install the matching runtime, back up the guest and run in Termux

    su
    cd /data/local/tmp/oneios
    sh runtime/bin/prepare-tab-s9-ikernel --camera

Only use the trial after a successful preflight. It requires the J820 profile and two physical camera entries. It targets a 1920×1080 streaming frame for each camera. The profile uses SDR and omits Apple ISP and Neural Engine features. The trial reads each lens's pixel size, focal length and aperture from Android's camera HAL (`camctl --backend hal inventory`, characteristics only, no stream) and refuses to install without them. In the 2026-12-23 trial these were missing: cameracaptured failed `PixelSize` (`err=-12787`) about 800 times, the Camera app retried the session without end, and the availability notices froze the Home Screen. The still size stays at the bridge's 1920×1080. Lens calibration and full-resolution still photography are unverified. It saves the exact original provider, camera profile and registry under System/Library/Caches/idroid/tab-s9-camera.plist inside the guest root. Do not clear this backup or regenerate the registry during the test.

Test preview, shutter and switching cameras. Compare camera.sock activity and StyleEngine and H13 shader refusals with the previous session. After returning to One UI, undo the trial before changing the runtime or registry. Use the same restore command after an interrupted installation.

    sh runtime/bin/prepare-tab-s9-ikernel --restore-camera

Restore refuses to overwrite files changed separately. Keep the backup if this happens.

### Orientation test on 0.99.12-tabs9ikernel

The X710 reported 118 orientation changes during the test session. Of these, 54 occurred within 150 ms of the previous event. The tablet now waits 150 ms before reporting a flat position or a shallow lift. First delivery, direct rotations and decisive lifts remain immediate. The change leaves raw accelerometer and gyroscope samples alone. On a stand, compare the frequency of orientation messages during a slow tilt. Rotate to portrait and back, then test the wallpaper picker. This build includes [the recording and preflight changes](https://github.com/Abhiranjan0001/OneiOS/commit/e6a4c3d3).

### Recorder and preflight test on 0.99.11-tabs9ikernel

The SM-X710 session recorded two replayd crashes while validating MaxKeyFrameInterval. The video bridge now passes the frame interval, duration limit, expected frame rate and bitrate to the encoder. If the guest sets these after opening the stream, the bridge applies the batch before submitting the first frame. The still image path stays all-intra. The guest service check now requires a listener before clearing the JetEngine override. The switch refuses incomplete native files before stopping Android. Keep the existing root and data.

On hardware, start a 15-second recording while scrolling, stop and play it back. Check sound, motion and the saved duration. Inspect the session log for coded frames and any replayd exception. Check the App Store catalog without signing in. Test both cameras and compare shader failures for StyleEngine and H13FastPostDemosaicProc. Check the Home Screen and Customize as below, then confirm the return to One UI. The [previous display patch](https://github.com/Abhiranjan0001/OneiOS/commit/ca72d878) is included.

### Display test on 0.99.10-tabs9ikernel

The [previous runtime](https://github.com/Abhiranjan0001/OneiOS/commit/a79196a6) left the firmware artwork subtype and display rotation untouched. The J820 now uses the profile's 2752 artwork family, 2x backing scale and zero additional rotation on the 2560×1600 landscape framebuffer. On the first launch the runtime refreshes MobileGestalt's derived cache. It keeps the icon layout, wallpaper choices and app data.

Import the runtime over the existing installation. Check the session log for `J820 display: 2560x1600 at 274 ppi, scale 2`. Compare the Clock, Calendar and Notes positions on Home, then check that the selected wallpaper preview is centered in Customize. Repeat after locking and unlocking. These visual results need confirmation on hardware.

### Updating an existing root to 0.99.9-tabs9ikernel

On the [previous build](https://github.com/Abhiranjan0001/OneiOS/commit/a2954ee1), Safari and sound worked on SM-X710. The test showed overlapping widgets and 158 extension kills. At 10–11% memory available the runtime now sheds up to two extensions per second, prefers to keep widgets and gives background intent extensions lower scheduling priority. Emergency limits are unchanged. The framebuffer log reports peak queue-to-host time and counts over 33 ms per reporting interval. These exclude the final scanout and idle gaps.

The offline sync restores the stock JetEngine asset listener from the original launchd cache when pruned and clears its disabled flag when available. Look for the JetEngine asset job status. Test App Store browsing without signing in. Catalog loading, purchases and the Home Screen layout remain unverified.

The same sync restores the Wi-Fi iPad's own CommCenter job (`com.apple.CommCenter-noncellular.plist`, not the cellular one) as an on-demand job and clears its disabled flag (2026-12-23). fwprep disables CommCenter for every guest; on the tablet SpringBoard, locationd, identityservicesd, bluetoothd and wifid then reconnected to `com.apple.commcenter.coretelephony.xpc` all the time (520 failed CoreTelephony calls in one 24C69 boot). A real Wi-Fi iPad runs CommCenter to answer them that there is no baseband. The sync prints `CommCenter job present`. Host test `wifi_commcenter_job_returns_on_demand_and_its_override_is_lifted`; booted 2026-12-23 (CI runtime 686e23ff, loop-ci686): CommCenter ran as one process all session, SpringBoard's CTServerConnection errors went from 270 to 0 and failed CommCenter lookups from 146 to 10.

It also restores `com.apple.contextstored`, the context store (`com.apple.coreduetd.context`), as an on-demand listener without its launch events, and clears its disabled flag (2026-12-23). fwprep disables it for every guest against boot storms; on the tablet dasd then failed 8021 context reads in one boot, and SpringBoard, backboardd, chronod and duetexpertd could not look the service up. The sync prints `context store job present`. Host test `context_store_returns_as_a_listener_without_its_launch_events`; booted 2026-12-23 (loop-ci686): dasd's context errors went from 8033 to 0 and failed context-store lookups from 14 to 0; contextstored started on demand and restarted once.

The SAPD kit on the tablet (`/data/local/tmp/oneios/sapd-kit`, 2026-12-16) predates e5ba43d5, so its `liboneios-appleid.dylib` logged 4984 "unexpected ABI" lines for `+[AMSPurchaseProtocolHandler reversePushSamplingPercentageForTask:]` in one boot (appstored, amsaccountsd, itunesstored). The runtime package does not carry the kit. `oneios-tool build guest compat --out DIR` rebuilds the shim from this branch; with it in the kit's `lib/` the next boot logged none (loop-appleid, 2026-12-23).

It also restores `com.apple.nfcd` on demand, without its launch events, and clears its disabled flag (2026-12-23). A Wi-Fi iPad has no NFC controller, but its nfcd tells passd so. With nfcd disabled, passd reconnected to `com.apple.nfcd.hwmanager` in a loop (5109 log lines in the first minute of loop-appleid). Booted (loop-nfcd): nfcd ran as one process and answered "Unresponsive hardware"; passd logged 1178 lines instead of 5495 and failed nfcd lookups went from 105 to 0. Host test `nfcd_returns_as_a_listener_without_its_launch_events`; the sync prints `nfcd job present`.

Import the new runtime in OneOS. Keep the current image, root and disks. Check again validates the guest files without writing. The next real switch installs the signed CoreAudio driver and DNS service into the offline iPad17,3 24A446 root before Android stops. To do that step manually with the session stopped, use Termux under One UI.

    su
    cd /data/local/tmp/oneios
    sh runtime/bin/prepare-tab-s9-ikernel --sync
    sh oneios_switch.sh --check

The switch should log iDroidAudio.driver and idroid-dns as updated or current. In the session log look for an audio link with a PCM format. Test speaker sound with a local sound, then open a fresh website in Safari after joining Wi-Fi. Compare WidgetRenderer pipeline failures and WebKit jetsam messages against the previous run. The new runtime keeps WebKit out of moderate-pressure widget cleanup, aligns iPad artwork at 2x and adds a format 542 framebuffer read path. Compare scrolling and widget positions after returning from Safari.

### First setup

Install the matching APK and runtime from the same workflow. With runtime 0.99.6-tabs9ikernel or later, if OneOS made the image on this tablet and retained make/inputs, stop the session and run in Termux:

    su
    cd /data/local/tmp/oneios
    sh runtime/bin/prepare-tab-s9-ikernel --from-app

This checks both decrypted DMG hashes and uses the local J820 tree. Keep enough space for a separate extracted root. The accompanying disks/disk0s1 is sparse. Its 128 GiB logical length is not its space usage. Keep disks beside ikernel-root. The J820 cache keeps its native Metal renderer and has no phone-specific software fallback. Do not run the generic fwprep cache command on this root.

For a fresh install without local inputs, download the [pinned iPadOS 27.0.1 IPSW](https://updates.cdn-apple.com/2026FallFCS/6074e110-d48d-40c2-b0e8-b611520941a3/iPad17,1,iPad17,2,iPad17,3,iPad17,4_27.0.1_24A446_Restore.ipsw) as /sdcard/Download/24A446.ipsw. Allow free space for the extracted system and data volume. With the session stopped, run in Termux under One UI:

    su
    sh /data/local/tmp/oneios/runtime/bin/prepare-tab-s9-ikernel /sdcard/Download/24A446.ipsw

The script checks the SHA-256 and refuses to replace an existing root. Failed installations leave the printed staging directory for inspection. After success select the iKernel engine with DRM display. The native engine uses Reims and Turnip. The hosted Metal add-on only applies to XNU sessions.

### Tab S9 display tuning in 0.99.20

The native runtime uses the configured 2048×1280 size for a 1280×2048 portrait guest and keeps the physical scanout at 2560×1600. That renders 36% fewer guest pixels per frame. Set width=2560 and height=1600 to compare at native resolution. Swap pacing defaults to enabled with the staged GPU driver. Use ikernel-swap-pacing=0 to compare against unpaced submission.

In the 0.99.19 120 Hz capture, BackBoard reported 766–790 ms of GPU work in one-second windows. Mercury reported about 225–231 ms in nearby windows. The StyleEngine::Apply pipeline was refused before drawing in cameracaptured. Its refusal does not explain the BackBoard time. The GPU scheduler gives BackBoard priority while allowing poster work needed by a compositor fence.

Compare hz=60 and hz=120 with the same wallpaper, resolution and Notification Center gesture. Compare SwapEnd gaps, paced swaps, present waits and GPU time by client. Use ikernel-gpu-trace-draws=1 in a separate short session to record command buffer timings and shader names. At 60 Hz a frame is 16.7 ms, so interpret the 12.5 ms counter alongside the raw timings. Run a separate comparison with gpu-level=hold after measuring the refresh-rate baseline.

### NativeAdreno Metal trial

Set `ikernel-native-adreno=1` in the runtime configuration to try the
NativeAdreno Metal plug-in in Calculator on SM-X710. The switch stages the
plug-in from the runtime GPU add-on for the staged iPadOS build. The trial
requires a matching add-on. The Reims compositor still handles display
scanout, and other apps use the existing Metal path. Set the switch back to
`0` and start a new session to restore Calculator's usual GPU path.

From runtime 0.99.30, `ikernel-native-adreno-apps=Calculator,MobileNotes`
names the apps the trial serves: 1 to 8 distinct names of
`/Applications/NAME.app/NAME`, default `Calculator`; `backboardd` is refused,
so the compositor stays on Reims. xnuhost passes the list to iKernel, and the
switch writes it to the plug-in's client list. Each app opens its own
NativeAdreno connection and logs its own `native-adreno client N:` lines. The
IOSurface blit test still runs only in Calculator. Apps other than Calculator
are host-built only until a tablet session runs them.

From runtime 0.99.31, `ikernel-native-adreno-compositor=1` (default `0`,
needs `ikernel-native-adreno=1`) also gives NativeAdreno to backboardd, the
compositor. On iPadOS 27.3 (24C69) the switch then stages the runtime's
separate compositor add-on, `kernel/24C69/compositor/gpuaddon`, built with
the QuartzCore addresses of `userland/metal/hooks/iPad17,3-24C69.json`. Those
addresses were read from the 24C69 shared cache on a GitHub Linux runner by
the `metal-hooks` workflow (docs/gpu.md section 7). The switch refuses to
start when the add-on is missing. xnuhost passes `--native-adreno-compositor`
to iKernel, which then serves `/usr/libexec/backboardd` as well as the listed
apps, and logs `ikernel: NativeAdreno is available to Calculator and
backboardd (compositor)`. Scanout stays with Reims: backboardd renders
its frames through KGSL into the IOSurfaces Reims presents. The default
add-on and all default settings are unchanged. Not yet run on a tablet:
check that the home screen draws and updates, look for `native-adreno client
N:` lines from backboardd's connection, and return to One UI. Set the
switch back to `0` to restore the Reims compositor.

The switch also takes a UniXNU/NativeMetal (V2) add-on in the same place
(`kernel/24C69/gpuaddon`; CI artifact `NativeAdrenoMetal-24C69-nativemetal`, see
[nativemetal-v2.md](nativemetal-v2.md)). V2 is one binary with no Turnip
`libvulkan_freedreno.dylib`: `fwprep tab-s9-metal` stages it without one and
removes a Turnip left by an earlier add-on.

The whole session on V2 (2026-12-23): `ikernel-native-adreno-apps=*` gives NativeAdreno to every program iOS runs
(SpringBoard, every app and extension, the daemons that draw), not to a list. With
`ikernel-native-adreno-compositor=1` as well, no iOS program renders through Reims. `*` stands alone (`*,Calculator`
is refused). iKernel still keeps launchd and xpcproxy out (they never draw, and launchd forks all day), and
backboardd unless the compositor switch is on. fwprep writes `*` to the plug-in's client list, which the plug-in
reads as every client. The GPU host now runs up to 64 NativeAdreno workers, one per connection, where 16 left the
17th client with no Metal device at all. Host-tested only (`a_star_serves_every_program_and_backboardd_only_as_the_compositor`,
`native_adreno_apps_are_checked_and_merged`, fwprep's client list test); not yet booted:

```sh
oneios-tool phone conf set ikernel-native-adreno-apps '*'
oneios-tool phone conf set ikernel-native-adreno-compositor 1
```

A listed name also serves any other program of that file name (2026-12-23), so an app extension or daemon can be
named alone: `ikernel-native-adreno-apps=MercuryPosterExtension` puts only the Lock Screen and Notification Center
wallpaper on V2. On Reims it costs about 70 ms of GPU a frame and held the panel near 14 fps whenever it showed (the
notification panel lag). launchd, xpcproxy and backboardd are never served by name. Booted (pulls-wallpaper,
2026-12-23, V2 patches 0013 to 0027): the wallpaper drew correctly on V2 and left Reims, the compositor's longest
fence wait during the panel pulls fell from 80 ms to 20 ms, frames in seconds that drew rose from 28.0 to 32.7 fps
mean, and the pull animations ran at 55 to 113 fps. The default list is now `Calculator,MercuryPosterExtension`
(xnuhost and fwprep); set `ikernel-native-adreno-apps=Calculator` to keep the wallpaper on Reims.

Proof lines: `ikernel: NativeAdreno is available to * and backboardd (compositor)`, `native-adreno client N:` lines
from SpringBoard and the apps, and no `native-adreno refused a client`. Set the apps back to `Calculator` to return
to the trial.

The first tablet run (2026-12-21, runtime 0.99.31, 24C69) showed a blank
screen. backboardd opened NativeAdreno and made one submit, then aborted at
each start with `Assertion failed: (context.display), function
DisplayCreateWithCapabilitiesAndID, file Display.m`. SpringBoard and then
launchd aborted, and the session returned to One UI in place about 90 s
after the switch. iOS's log (`oneios-tool ioslog show ... --proc backboardd`,
run on the tablet with the runtime's own `bin/oneios-tool`) traced it to
`drivers/brightness/BacklightMode.inc`, the hosted kernel's brightness fix.
Its NO to CoreBrightness's `useSyncBrightnessTransactionForDisplay:` sends
CoreBrightness to Display.m's legacy path. That path needs the hosted
kernel's backlight display, which iKernel does not have. From runtime
0.99.32 the 24C69 compositor add-on is built without that file. iKernel
keeps its own backlight path, as in the Reims sessions, where the file is
not loaded in backboardd.

Runtime 0.99.32 on the tablet (2026-12-21) got past that: backboardd drew the
Lock Screen through NativeAdreno (`native-adreno client`: 156 submits in 10 s,
none failed). The picture was turned 90 degrees and filled only the top 1600
rows of the panel, and touch landed in the wrong places. backboardd itself
reported the right display (`size:{1600,2560} nativeRotation:0`). Its
framebuffers are now NativeAdreno buffers, which the Reims present path does
not know: every present was refused (`the present of surface 9 was answered
3`), and frames reached the panel through the panel link instead (`ikernel:
panel frames N in 10 s`). That fallback copied the 1600x2560 portrait frame
onto the 2560x1600 KMS buffer without the turn the Reims pass applies (patch
0016), so the panel showed the frame's top 1600 rows sideways, while touch
stayed in portrait. From the next runtime the panel link turns a frame of the
guest's size the same way, `(1 - y, x)`, on every thread of its strip pool
(`runtime/xnuhost/src/ikernel_host/panel.rs`, host test
`a_turned_frame_matches_the_reims_x710_pass`). Touch needs no change: it is
already in the guest's portrait coordinates and looked wrong only because the
picture was turned. The turn is CPU work; the plain copy took about 3.5 ms a
frame on 4 threads. Presenting NativeAdreno framebuffers
through the GPU host's scanout instead is the next step.

Runtime 0.99.33 on the tablet showed the Lock Screen the right way up, but
too slowly to unlock: `panel frames 37-75 in 10 s, convert avg/max
17.56-22.26/30.67-61.37 ms on 4 threads`, against 3.5 ms for the plain copy,
with the host CPU 562% busy of 800 and the SoC at 89 C. The turn wrote
128-byte pieces of one panel row after another into the panel's
write-combined DRM buffer. From the next runtime it writes each panel row in
order, in 1 KiB runs gathered on the stack, 16 rows to a pass over the
source's cache lines. Every frame is still a 16 MB copy over the panel link
and a CPU turn, so this path stays slower than Reims; the GPU host's scanout
is the fix for that. Not yet run on a tablet.

The GPU path for those framebuffers (next runtime, not yet run on a tablet):
at the first swap of a framebuffer that NativeAdreno was given
(`iosurface::display_pages`: in the surface RAM, one plane, never handed to
the GPU host by a Metal client of Reims), iKernel asks the GPU host to show it
(gpulink op 31, `DISPLAY_SURFACE`). The GPU host makes, in its display
context, a cached surface block over the framebuffer's pages, a buffer over
them and a texture named by the surface's id (`TEXTURE_FROM_IOSURFACE`), so
the Reims present that answered 3 now finds it. Each present of that surface
carries a new generation, so Reims refills its GPU copy from the pages (a copy
on the GPU) and draws it to the scanout through its own pass, the X710 turn
included; no frame crosses the panel link. When the surface is freed, the GPU
host destroys the texture and buffer and releases the block. Host tests:
`the_display_shows_a_native_adreno_surface_from_its_pages_and_lets_go_of_it`,
`a_display_surface_ask_takes_whole_framebuffers_only`,
`the_display_s_buffer_and_texture_lie_over_the_framebuffer`. Proof lines on
the tablet: `ikernel: display: IOSurface N (1600x2560, 6400 bytes a row) shown
from its pages by the host's GPU`, `the display: surface N ... from its
pages`, no `answered 3`, and `frame:` and `thermal:` against a Reims session.
Open risk: the texture waits for no writer, so a frame Adreno has not finished
drawing may show torn.

Runtime 0.99.35 on the tablet (2026-12-21, phone-booted): the path works.
`gpu-host: the display: surface 3 (1600x2560, format 0x42475241) from its
pages`, `GPU presents N attempted N ok 0 failed` for the whole session, frames
queued to the panel straight from Vulkan, 94-118 frames a second on the
animating Lock Screen, no tearing seen in screenshots, SoC 35-72 C. One fixed
sequence driven over adb (open Settings, home, open Photos, six scrolls, home,
six page flicks; landscape) against Reims in the same runtime with
`ikernel-native-adreno-compositor` removed: NativeAdreno 2141 frames in 42 s,
57.7 fps in busy seconds, 213 gaps over 20 ms; Reims 2275 and 1994 frames,
60.5 and 60.1 fps, 248 and 308 gaps. The compositor alone on NativeAdreno is
as fast as Reims, not faster: the apps still draw through Reims, and the
frame rate follows what iOS draws, not the present. A portrait run on
NativeAdreno (49.8 fps) is not comparable with the landscape ones. The setting
stays opt-in. The Lock Screen took a slow swipe (500 ms) to unlock from adb.
Logs: `out/session-logs/2026-12-21-x710-0.99.35/`.

The Android-side two-buffer readback passed on SM-X710. On 2026-12-21 the
SM-X710 ran runtime 0.99.26 with iPadOS 27.3 (24C69): Calculator opened its
native Metal device, imported and mapped a writable IOSurface, retired the
64x64 GPU blit through KGSL and passed the CPU readback, then kept running;
the session returned to One UI in place. Calculator's own interface is still
composited by backboardd over Reims, so this proves the guest-to-KGSL path,
not frame pacing.

The 0.99.24 runtime carries separate add-ons for iPadOS 27.0.1 (24A446)
and iPadOS 27.3 (24C69). The 24C69 add-on builds the Metal client without
the hosted QuartzCore compositor hooks. It uses the existing 24C69
iKernel root and the same Calculator trial.

For the first tablet run, enable the switch, start iKernel, and open
Calculator. Check that the app lays out and
updates normally, then return to One UI. Pull the session log and check
for all three messages below. The first two show that Calculator created
a native Metal device. The third shows that a command using a writable
IOSurface retired and the Reims compositor was notified.

    NativeAdreno IOKit connection opened
    NativeAdreno Metal marker 0x6803
    NativeAdreno retired a submission with a writable IOSurface mapping

Calculator runs with linear shared surfaces. Imports wait for earlier
Reims writes, and iKernel waits for KGSL retirement before notifying Reims
of NativeAdreno writes. This serialized handoff is for the initial
integration and does not establish frame-pacing gains.

On 24C69, runtime 0.99.26 runs one 64×64 Metal blit when Calculator first
creates its native device. It writes into an IOSurface and compares the result
through the CPU mapping. A successful test logs both the writable submission
above and `Calculator NativeAdreno IOSurface test: GPU blit and CPU readback passed`.
If a step fails, the session log identifies the import, mapping, submission,
or readback stage.

Runtime 0.99.27 batches Reims synchronization for up to 15 mapped IOSurfaces
in one request. NativeAdreno still waits for Reims producers before submitting
and for KGSL retirement before publishing writes. Single surfaces and older
Reims hosts use the individual lock path.

Runtime 0.99.28 serves each NativeAdreno connection in its own worker
process with its own KGSL session, up to 16 at once. The earlier listener
served connections one at a time, so a client that kept a connection open
stalled any other client's OPEN for up to the guest's 3 s timeout. In the
0.99.25 and 0.99.26 sessions Calculator's two opens completed 2-3 ms apart,
so the first connection had already closed and no stall was seen there.
A refused client logs `native-adreno refused a client: 16 workers are active`.
This is host-built only until a tablet session runs it.

Each NativeAdreno client also logs `gpu-host: native-adreno client N:` every
10 s while it is active and once at disconnect: submits, IBs and failures,
the host's CPU waits on submit dependencies (count, waits over 1 ms,
timeouts, total and longest), and the guest's fence waits. Compare these
with the Reims `delivery` lines from the same workload. Many dependency
waits over 1 ms would mean the host holds GPU work back on the CPU, and
that KGSL timestamp syncpoints are worth adding. The format is in
`runtime/ikernel-gpuhost/PROTOCOL.md`.

`tablet_runtime()` in iKernel (proc.rs) now matches any iPad17,3 build (2026-12-23). It named 24A446 alone, so on 24C69 with NativeMetal V2 the tablet's scheduling tiers, memory-pressure rules, the catalog log and chronod's wait for BackBoard were off. Booted (loop-tabletrt, 24C69): "chronod startup: BackBoard swaps ready", catalog lines for appstored and itunesstored, unlock, Calculator and Home as before.

iKernel answers `memorystatus_control(MEMORYSTATUS_CMD_GET_PRIORITY_LIST)` for one pid with one 24-byte entry (pid, the band it reclaims by, the default limit) and returns its size, as XNU does (2026-12-23). It returned 0 and wrote nothing, so launchd logged "failed to query memory status priority" with a leftover errno (ENOENT, ENOTSUP, ERANGE) for the jobs it spawned, 35 times in loop-tabletrt. Host test `a_priority_query_returns_one_entry_with_the_reclaim_band`; not booted yet (the tablet was off adb).

`fclonefileat` from a descriptor whose file has no name left copies from the open file itself (data, attributes, guest mode, flags, owners) (2026-12-23). biomed hands over an unlinked temporary file and clones it into place; iKernel turned the descriptor back into a path and failed with ENOENT, 118 failed Biome saves in loop-tabletrt. Host test `fclonefileat_clones_an_unlinked_temporary_file_from_its_descriptor`; not booted yet.

iKernel accepts the socket hints SO_RANDOMPORT, SO_DELEGATED and SO_NOWAKEFROMSLEEP as advisory options: set is accepted, get answers 0 (2026-12-23). mDNSResponder sets them on its resolver sockets and logged "Protocol not available" for each, 144 times in loop-tabletrt. Host test `resolver_socket_hints_are_accepted_and_read_back_as_zero`; not booted yet.

### Open log issues on 24C69 with V2 (loop-tabletrt, 2026-12-23)

Counted in one boot of about 2.5 minutes (unlock, Calculator, Home). Each still needs a tablet boot to settle.

- **Face ID attention sampler** (about 1,300 lines; biometrickitd, backboardd, SpringBoard): backboardd's
  `AWPearlAttentionSampler` starts a presence detection about every 1.5 seconds for the whole session and each one
  fails (`Pearl attention sampler error!`); SpringBoard's idle timer and Home grabber receive the attention-lost
  events. The tablet has no Face ID hardware. A candidate is the accessibility setting behind
  `_AXSAttentionAwarenessFeaturesEnabled` (Settings, Attention Aware Features); its preference key and whether it stops
  the sampler are unconfirmed. Fixed, host-tested only: the 24C69 shared cache has the key, `AXSAttentionAwarenessFeatures`
  in Accessibility's preference table (`com.apple.Accessibility`, beside `GuidedAccessEnabled`), and the sampler's own
  "User has AttentionAware features off, cannot start streaming operation with Pearl". `fwprep tab-s9-services` now
  seeds it off in the mobile home (once iOS has made it), keeping a choice made in Settings. Test
  `attention_aware_features_start_off_and_a_users_choice_is_kept`. Proof on the next boot: no
  `Pearl attention sampler error!`.
- **audiomxd DSP** (919 lines): `HALS_IOStreamDSP` reports `failed to run DSP` on every I/O cycle while audio runs
  (system sounds, key clicks). The error code is private in the log.
- **spaceattributiond** (relaunched every 10 seconds): it exits because `/private/var` does not advertise clone
  mapping. iKernel advertises it only with a storage budget (`bsd_fs/storage.rs`), which started on iPhones alone, from
  the record that the phone tool wrote for iPhone18,2 roots. Fixed, host-tested only: the phone tool's preparation
  now writes and refreshes the record for the tablet's root as well (`prepare-v54`, recognised by its guest identity),
  and iKernel reads it on iPads. The record also sizes statfs, the disk in IOKit and the entitled reserve, as on the
  iPhone. Test `the_tab_s9_root_gets_and_refreshes_its_storage_record`. It needs a runtime with the new oneios-tool.
- **dasd battery temperature** (about 600 lines): `VirtualTemperature unavailable across all AppleSmartBatteryPack
  nodes`. An `AppleSmartBatteryPack` node under the power source with live temperatures did not change it (tried
  2026-12-23, reverted); how dasd finds the pack is unknown.
- **wifid analytics** (one failed lookup and a 15-second wait every 15 seconds): fwprep disables wifianalyticsd as
  telemetry. Left as is: the retry is cheap and the daemon is not.
- **cfprefsd** (about 3,400 lines, all in the first minute): `Couldn't open ... No such file or directory` from both
  cfprefsd processes, reads of preference files that do not exist yet. No retry storm.
