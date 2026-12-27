# Native macOS on Galaxy S24 Ultra (`engine=ikernel`)

Validation status: **phone-booted on Galaxy S25 Ultra (`SM-S938B`, `SM8750`)**. macOS launchd and WindowServer
started, the first KMS flip committed, and the phone displayed the desktop. The live scanout reported 140 frames
flipped with 0 skipped, 0 dropped and 0 `EBUSY`; later GPU-host windows also reported 0 dropped and 0 unshown frames.
This does not validate macOS on the S24 Ultra. Existing S24 Ultra iOS 27 defaults, hosted XNU behavior, the 55 C
battery safeguard + latched 60% CPU cap, and the Volume Up + Volume Down return path to One UI are unchanged.

## 1. Architecture

OneiOS's `ikernel` engine (`engine=ikernel`, `runtime/xnuhost/src/ikernel_host/`) can boot an arm64 macOS root
alongside or independently of an iOS 27 image set on the Galaxy S24 Ultra (`SM-S928`, `SM8650`, Adreno 750,
`1440x3120` 120 Hz panel):

- **OS detection (`options::detect_guest_os`):** controlled by `ikernel-os=auto|ios|macos` (default `auto`). Under
  `auto`, `xnuhost` inspects `<ikernel-root>/System/Library/CoreServices/SystemVersion.plist` for
  `<string>macOS</string>` or `<ikernel-root>/System/Library/Caches/idroid/identity` for `machine=Mac`. Any other root
  defaults to iOS with zero changes to existing S24 Ultra iOS 27 behavior.
- **Standalone preflight (`oneios_switch.sh`):** when `engine=ikernel` and `ikernel-root` in `config/xnuhost.conf`
  points to an existing macOS root (`SystemVersion.plist` containing `<string>macOS</string>`), `stage_checks()`
  allows switching without requiring a hosted iOS `image/` directory, while still verifying the staged runtime
  (`xnuhost`, `bin/ikernel`, `bin/ikernel-gpuhost`) and running `ikernel --root DIR --check-root`.
- **Bridges kept vs skipped:** macOS sessions keep `NetUplink` (Wi-Fi / `en0`), `oneios-audio` (48 kHz stereo S16 +
  `IDVL`), `panel` (touch + external USB/BT HID), Bluetooth, brightness, battery, VideoToolbox codec, zero-copy
  `@oneios-scanout`, thermal monitoring (including the 55 C battery safeguard + latched 60% CPU ceiling), and the
  return guard. iOS-only bridges (`sapd`, `baseband`, `carplay`, `haptic`, `mic`, `camera`, `gnss`, `torch`, S Pen,
  and iOS sensor hub) are skipped automatically.
- **macOS rendering environment:** `xnuhost` passes macOS WindowServer / CoreAnimation environment overrides to
  `ikernel` via `--guest-env`:
  - `RB_DISABLE_GPU=1`
  - `CA_DISABLE_COMPUTE_BLUR=1`
  - `CA_DISABLE_BACKDROP_COMPUTE=1`
  - `CA_DISABLE_COMPUTE_COPY_BASE_MIP=1`
  - `CA_DISABLE_COMPUTE_DOWNSAMPLE_BLUR=1`
  iOS-only flags (`CA_DISABLE_PRECOMPILED_PIPELINES`, `CA_DISABLE_COMPRESSED_CG_IMAGES`, `CA_VIBRANT_CLAMP_LIMIT`)
  are omitted. Software cursor rendering (`CAUseSWCursor=true`) is configured inside the prepared macOS root.

## 1.1 OneiOS boot progress during DRM takeover

The switch initializes the root-owned `$CTL/bootui` status files before launching iKernel and passes the fixed path
`/data/control/bootui` as `ONEIOS_BOOT_STATUS_DIR`. `xnuhost` reads only the root-owned `progress` file (no symlink,
maximum 128 bytes) and watches atomic renames with inotify. Progress is the switch feeder's actual `<step> <steps>
<fraction>` record; the KMS boot frame shows the step count and a bar whose fill includes completed steps. File
updates are event-driven and bounded to the feeder's existing once-per-second writes.

`display.rs` draws into an existing spare dumb buffer, clears it in parallel, and commits it through the same atomic
KMS path. The splash remains until the first guest DMA-BUF flip succeeds, then the monitor exits and does not contend
with the guest's frames. The DRM path does not start the SurfaceControl renderer because One UI's composer is stopped
for DRM master takeover. Hosted and non-DRM sessions keep the existing SurfaceControl splash. The S25 macOS boot
verified the KMS-to-guest handoff; the phone log proves the first guest flip, but does not independently record what
the pre-guest splash looked like.

## 2. Landscape DRM Scanout

The tested Galaxy S25 Ultra panel scans in portrait (`1440x3120` @ 120 Hz). For macOS (`GuestOs::MacOs`), `xnuhost`'s
`guest_display_plan()` automatically selects landscape geometry without changing iOS's `PanelRotate::turn()`:

- **Scanout rotation:** portrait KMS modes (`kms_w < kms_h`) default to `--scanout-turn 270` (zero-copy single-pass
  GPU rotation in `ikernel-gpuhost` / `reims-vgpu`) for the landscape macOS desktop. The scanout window itself stays
  at the panel's native portrait KMS mode. Explicit `panel-rotate=90`, `panel-rotate=270`, or `panel-rotate=0`
  (`panel-rotate=off`) are honored.
- **Desktop geometry and HiDPI scaling:** default macOS width is capped at `<= 2560` while preserving the physical
  aspect ratio rounded to an even pixel count:
  - Galaxy S24 Ultra (`1440x3120` -> `3120x1440` rotated) resolves to **`2560x1182@416`** (`1280x591` logical 2x
    HiDPI desktop).
  - `ikernel-gpuhost` receives `--mode 2560x1182 --scanout-turn 270 --scanout-mode 1440x3120` on the tested S25 Ultra.
    `--mode` stays the guest desktop size; `--scanout-mode` allocates panel-sized GPU buffers. This avoids asking the
    S25's split display pipes to scale a smaller guest framebuffer in KMS. The same S25 boot logged `first flip
    committed` and later 189 flipped frames with 0 skipped, 0 dropped and 0 `EBUSY`.
  - `ikernel` receives `--panel 2560x1182@416 --touch-rotate 270`.
  - Override resolution with `ikernel-panel=WxH` (`320..=7680` x `240..=4320`, or `auto`) and density with
    `ikernel-ppi=N` (`120..=1000`).

### Galaxy Tab S9 Wi-Fi (`SM-X710`)

The Tab S9's DRM mode is already landscape (`2560x1600`), so macOS needs no scanout turn. On the
`galaxy-tab-s9-wifi` profile a macOS session draws at the panel's own `2560x1600` with the macOS 2x default PPI
(`1280x800` points), not at the profile's `2048x1280` and 274 PPI, which size the iPad's portrait guest. The X710
layout that turns the iPad guest to portrait (`PanelLayout`, `run.rs`) turns only an iOS guest, and the NativeAdreno
trial (an iOS Metal plug-in) is not started. The touchscreen keeps the profile's `touch-rotate=270`, which maps the
portrait-native digitizer onto the landscape desktop. `ikernel-panel=2048x1280` draws 36% fewer pixels if the GPU
cannot hold 120 Hz at the native size. Expected log line:

```text
ikernel: guest OS macOS, desktop 2560x1600@416, scanout-turn 0
```

Host test: `x710_turns_only_the_guest_frame`. Not booted on the tablet yet.

## 3. Input: Touchscreen Trackpad and USB/Bluetooth Keyboard & Mouse

### Touchscreen (`ikernel-input=auto|trackpad|touch-mouse`)

- **`auto` / `trackpad` (default on macOS):** `xnuhost` encodes touchscreen contacts as `IDTP` (`wire::trackpad`) and
  passes `--touch-rotate 270` to `ikernel`. The phone screen acts as a landscape relative trackpad:
  - 1-finger slide: move pointer
  - 1-finger tap: left click (quick tap-and-hold drags)
  - 2-finger tap: right click
  - 2-finger slide: scroll
- **`touch-mouse`:** `xnuhost` rotates finger 0 coordinates directly into landscape space and sends `IDPT` absolute
  pointer events (`wire::pointer(buttons, true, x, y)`), allowing direct tap-and-drag at the touched screen position.

### External USB & Bluetooth Keyboard and Mouse (`ikernel_host/hid.rs`)

When booting macOS, `xnuhost` spawns an event-driven `inotify` + `poll` HID forwarder (`xh-ik-hid`) over `/dev/input`:

- **Keyboards:** genuine external keyboards advertising full QWERTY (`KEY_A`..`KEY_Z` + `KEY_ENTER`) translate Linux
  evdev keycodes into USB HID Usage Page `0x07` (`wire::PAGE_KEYBOARD`) `IDKY` records (letters, digits, modifiers
  including Left/Right Command, function keys F1-F12, navigation, arrows, punctuation, keypad).
- **Relative mice:** devices advertising `EV_REL` `REL_X` + `REL_Y` and `BTN_LEFT` emit `IDPT` relative pointer records
  (`buttons` mask for Left/Right/Middle/Side/Extra) and `IDCR` vertical/horizontal wheel records (`wire::wheel_xy`).
- **Safe-return invariant:** `hid.rs` NEVER calls `EVIOCGRAB`, NEVER opens `/dev/input/event0`, `event2`, or `event4`,
  NEVER opens built-in phone key/touch/stylus nodes (`gpio-keys`, `pmic_pwrkey`, `sec_key`, `sec_touchscreen`,
  `sec_e-pen`), and rejects any device advertising `KEY_POWER`/`KEY_VOLUMEUP`/`KEY_VOLUMEDOWN` without full QWERTY.
  Holding Volume Up + Volume Down for 3 s always returns to One UI.

## 4. Preparing, Staging, and Switching

On a Linux build host, the macOS Reims bundle carries a resource envelope for its wire-version
marker. Both the arm64 and arm64e slices sign the same `Info.plist` and `_CodeSignature/CodeResources`
before `lipo` joins them. Keep those files alongside the executable when staging the bundle.

1. Prepare and stage a macOS root on the phone:
   ```sh
   oneios-tool phone ikernel prepare-macos
   ```
   (Stage the updated runtime containing `xnuhost`, `ikernel`, and `ikernel-gpuhost` first.)
2. Point the mutable session config (`/data/local/tmp/oneios/config/xnuhost.conf`) at the root and scratch paths as
   they appear inside the takeover mount namespace. The prepared files live at the matching paths inside the stage;
   the switch binds the stage at `/data`:
   ```sh
   oneios-tool phone conf set engine ikernel
   oneios-tool phone conf set ikernel-root=/data/ikernel-macos-root
   oneios-tool phone conf set ikernel-scratch=/data/ikernel-macos-scratch
   ```
   Optional overrides:
   ```sh
   oneios-tool phone conf set ikernel-panel 2560x1182
   oneios-tool phone conf set ikernel-ppi 416
   oneios-tool phone conf set ikernel-input trackpad
   ```
3. Run preflight and switch:
   ```sh
   oneios-tool phone switch
   ```
   Expected log line in `xnuhost.log`:
   ```text
   ikernel: guest OS macOS, desktop 2560x1182@416, scanout-turn 270
   ```
4. Return to One UI by holding **Volume Up + Volume Down for 3 s** (or `oneios-tool phone return`).
5. Switch back to iOS 27:
   ```sh
   oneios-tool phone conf unset ikernel-root
   ```
   (Unset `ikernel-os`, `ikernel-panel`, or `ikernel-input` too if you customized them.)

### 4.1 Setting up on the phone (OneOS app, OneMacOS)

The OneOS app's OneMacOS page sets macOS up on the phone with no computer. Its root verb `prepare-macos` runs
`oneios-tool phone ikernel prepare-macos --local "$STAGE"` with the staged runtime's `bin/oneios-tool`. That
downloads the four IPSW members with `remotezip`, needs 65 GB free on `/data`, and builds
`$STAGE/ikernel-macos-root`. The iOS `ikernel-root` and `image/` stay as they are.

- A release runtime has no `bin/fwprep`. When neither `$STAGE/runtime/bin/fwprep` nor
  `/data/local/tmp/oneios/ikernel/bin/fwprep` exists, the script runs the Rust fwprep inside the runtime's tool
  (`oneios-tool fwprep install|job|registry ...`, a hidden subcommand). A runtime tool without that subcommand is
  refused with "update the runtime".
- `--local` passes the script's `@@STEP` lines straight to its output, so the app shows each step while the
  download and fwprep run.
- macOS needs the runtime's `lib/guest-mac/` with `reims-graphics.bundle` (GPU), `iDroidAudio.driver` (sound) and
  `idroid-dns` (name lookup). `idroid-mac-input` is optional. They build natively on macOS and cross-compile on Linux
  using `clang`/`ld64`/`lipo` + `oneios_ios::sign` whenever a full `MacOSX*.sdk` is available (`MACOS_SDK` env var,
  `MACOS_SDK_DIR`, `out/macos-sdk/`, or `darwin.artifactbundle`); `build ikernel gpu` and `build ikernel guest` include
  them automatically when the SDK is present, as do source builds of the runtime with `--with-ikernel`.
  [Runtime 0.1.123](https://github.com/akshaynexus/OneiOS/issues/644) omitted these files.
  `prepare-macos` stops before downloading macOS and names the missing parts. Changing phone profiles or
  deleting an existing iOS root cannot supply them. From a computer, `--guest-mac DIR` accepts the same
  three components. Runtime releases now require them. Local development builds can still omit them.

Firmware preparation hard-links the patched OS cryptex's `dyld_shared_cache_arm64e*` files into its
`System/Library/Caches/com.apple.dyld` path. iKernel probes this path before the native macOS
`System/Library/dyld` path; the hard links avoid duplicating the cache data and work with Android's
sealed-tree symlink restrictions.

## 5. Safety and Validation Notes

- **55 C battery safeguard:** unchanged in `oneios_switch.sh --cpu-cap`; battery >= 55 C latches the 60% CPU cap and
  requests return to One UI on every device.
- **Host-tested only:** verified with Rust unit tests (`cargo test -p xnuhost --lib config::`, `ikernel_host::`) and
  shell preflight/thermal regression tests (`runtime/scripts/test-cpu-cap.sh`); not yet booted on a physical phone.
