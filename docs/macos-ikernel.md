# Experimental macOS on native iKernel

<a id="native-macos-on-galaxy-s24-ultra-engineikernel"></a>

**Galaxy S25 Ultra (SM-S938B, SM8750)** reached launchd, WindowServer and a
visible desktop. Two scanout samples recorded 140 and 189 flips respectively,
with no skips, drops or `EBUSY`. Later GPU host windows reported zero dropped
or unshown frames. [These results](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/macos-ikernel.md#L1-L73) do not validate the S24 Ultra or
the [S26 Ultra path fix](#takeover-paths).

This guide covers macOS 27.2.1 (`MacBookAir10,1`, `26B131`). The separate
root can coexist with iOS or run without a hosted image. Keep iOS, its Data
and its preferred engine intact.

<a id="4-preparing-staging-and-switching"></a>
## Prepare a new installation

**Prerequisites**

- An authorized rooted device in One UI with all native sessions stopped,
  network access to Apple for the default download, and at least 65,000,000
  free 1 KiB blocks on `/data` (the tool's 65 GB check).
- A compatible staged runtime with xnuhost, iKernel, GPU host and
  `bin/oneios-tool`. Release packages require `lib/guest-mac/` with
  `reims-graphics.bundle`, `iDroidAudio.driver` and `idroid-dns`.
  `idroid-mac-input` is optional. Local development builds can omit the kit.
- For computer use, [identify the exact phone](build/phone.md#boot-an-installed-system)
  and set `ANDROID_SERIAL`. The iKernel CLI defaults to SM-S928. For the tested
  S25 Ultra set `ONEIOS_IKERNEL_MODELS=SM-S938`.

**Skip preparation for an ordinary boot.** Rerunning preparation on a root
with `sbin/launchd` refreshes overlays and metadata. **`--force` deletes the
selected macOS root before reinstallation.** Preserve existing and partial
roots before diagnosing failures.

<a id="41-setting-up-on-the-phone-oneos-app-onemacos"></a>
### Use OneMacOS in OneOS

Choose the OneMacOS setup action in the full Android app. It runs the staged
`oneios-tool phone ikernel prepare-macos --local "$STAGE"` and displays
`@@STEP` progress. [Preparation](../tools/oneios-tool/crates/oneios-phone/src/ikernel/prepare_macos.rs)
downloads four IPSW members via `remotezip` (device tree, App and OS cryptexes,
SystemOS), prepares `ikernel-macos-root` and `ikernel-macos-scratch`, installs
guest files, updates jobs and registry, then checks the root.

If no standalone `bin/fwprep` exists under `ikernel/` or `runtime/`, the staged
tool supplies Rust fwprep. An older tool without this subcommand needs a runtime
update. Missing guest files stop preparation before download, as in
[0.1.123 #644](https://github.com/akshaynexus/OneiOS/issues/644).
Changing device profile or deleting an iOS root cannot supply them.

### Use a computer

For an authorized installation run `oneios-tool phone ikernel prepare-macos`.
Use `--guest-mac DIR` to supply a matching local kit. [Source builds](build/ikernel.md)
use a full macOS SDK on macOS or Linux (`MACOS_SDK`, `MACOS_SDK_DIR`,
`out/macos-sdk/` or `darwin.artifactbundle`). Linux signs the same `Info.plist`
and `_CodeSignature/CodeResources` for arm64 and arm64e before `lipo` joins
the slices. Keep both files with the executable and its wire-version marker.

<a id="5-safety-and-validation-notes"></a>

## Select, verify and return

Start in One UI with a prepared macOS root and the intended device selected.
Selection changes persist. An ordinary boot of an already selected guest starts
at step 3.

1. Read `oneios-tool phone conf show`. Record the previous engine, root,
   scratch path and any OS, input, rotation, density or resolution overrides,
   including which were absent.
2. Only for a requested change to macOS, select native iKernel and set both
   takeover paths. The following assumes automatic OS detection. Resolve an
   explicit iOS override before continuing.

   ```sh
   oneios-tool phone conf set engine=ikernel ikernel-root=/data/ikernel-macos-root ikernel-scratch=/data/ikernel-macos-scratch
   ```

3. Run `oneios-tool phone preflight`. Require `iKernel macOS root ready`
   and a successful preflight. Stop on unexpected preparation or guest selection.
   For an authorized boot run `oneios-tool phone switch`. Verify WindowServer,
   `first flip committed`, desktop content and input separately.
4. Hold **Volume Up + Volume Down for three seconds** or run
   `oneios-tool phone return`. Verify One UI and `session: none`.
5. To restore the prior guest, restore each saved value with
   `oneios-tool phone conf set KEY=VALUE`. Unset only keys previously absent.
   For example, if neither path was set, use
   `oneios-tool phone conf unset ikernel-root ikernel-scratch`.
   Restore the previous engine and overrides too. Check settings before another boot.

### Takeover paths

The switch binds `/data/local/tmp/oneios` over `/data`. On
[S26 Ultra #648](https://github.com/akshaynexus/OneiOS/issues/648), 0.1.124
passed the root check but launchd exited 134. Saved One UI paths pointed
outside the mounted stage during takeover. The runtime now translates both
paths without editing config or copying caches. Preflight rejects host-only
roots. The fix has host coverage only. Check
`--root /data/ikernel-macos-root --scratch /data/ikernel-macos-scratch`
before interpreting a missing cache.

[fwprep](../tools/oneios-tool/crates/oneios-fwprep/src/install.rs) hard-links
patched OS cryptex `dyld_shared_cache_arm64e*` files under
`System/Library/Caches/com.apple.dyld`. The loader checks this before
`System/Library/dyld`. Links avoid duplicate data and sealed-tree symlinks.

<a id="1-architecture"></a>
## Runtime reference

[Automatic detection](../runtime/xnuhost/src/ikernel_host/options.rs) reads
`System/Library/CoreServices/SystemVersion.plist` for `<string>macOS</string>`
or `System/Library/Caches/idroid/identity` for `machine=Mac`. Otherwise it
selects iOS. `ikernel-os` accepts `auto`, `ios` and `macos`.
[Image-free macOS preflight](../runtime/scripts/oneios_switch.sh) requires
an explicit root visible during takeover, the macOS plist, verified runtime
and successful `ikernel --root DIR --check-root`.

The [supervisor](../runtime/xnuhost/src/ikernel_host/run.rs) retains Wi-Fi
(`en0`), stereo 48 kHz S16 audio and `IDVL`, panel, external HID, Bluetooth,
brightness, battery, VideoToolbox, DMA-BUF scanout and return guards. It skips
iOS-only SAPD, baseband, CarPlay, haptics, microphone, camera, GNSS, torch,
S Pen and motion hub. [Battery protection](hardware-power.md#takeover-clock-and-return-policy)
requests return at ≥55 °C and holds a CPU ceiling of 60% or lower until return.

<a id="11-oneios-boot-progress-during-drm-takeover"></a>
### DRM handoff

`ONEIOS_BOOT_STATUS_DIR=/data/control/bootui` points to root-owned status.
xnuhost watches atomic updates with inotify and reads at most 128 bytes from
the root-owned, non-symlink `progress` file (`step steps fraction`). The feeder
updates once per second. Parallel workers clear a spare dumb buffer for atomic
KMS display until the first successful guest flip. Hosted and non-DRM sessions
keep SurfaceControl. S25 logs confirm handoff, leaving splash appearance unverified.

<a id="2-landscape-drm-scanout"></a>
### Landscape scanout

On a 1440×3120 portrait panel the default log reads
`ikernel: guest OS macOS, desktop 2560x1182@416, scanout-turn 270`.
The logical 2× desktop is 1280×591. Width caps at 2,560 with even-pixel
aspect scaling. Reims rotates once into panel-sized buffers, avoiding KMS
scaling on split pipes. iOS rotation stays independent.

| Component | Values |
| --- | --- |
| GPU host | `--mode 2560x1182 --scanout-turn 270 --scanout-mode 1440x3120` |
| iKernel | `--panel 2560x1182@416 --touch-rotate 270` |
| Overrides | Portrait `panel-rotate` 90, 270, 0 or `off`. `ikernel-panel` auto or 320–7680 × 240–4320. `ikernel-ppi` 120–1000. |
| WindowServer | `CAUseSWCursor=true`. [macOS guest environment](../runtime/xnuhost/src/ikernel_host/options.rs) sets `RB_DISABLE_GPU` and four compute overrides to 1. It omits the iOS pipeline, compressed-image and vibrant-clamp overrides. |

<a id="3-input-touchscreen-trackpad-and-usbbluetooth-keyboard--mouse"></a>
<a id="touchscreen-ikernel-inputautotrackpadtouch-mouse"></a>
<a id="external-usb--bluetooth-keyboard-and-mouse-ikernel_hosthidrs"></a>

### Input

- `ikernel-input=auto` or `trackpad` sends `IDTP`. One finger moves the pointer,
  taps or drags after a quick tap and hold. Two fingers tap for secondary
  click or slide to scroll. `touch-mouse` sends rotated finger 0 as absolute `IDPT`.
- [External HID](../runtime/xnuhost/src/ikernel_host/hid.rs) watches USB and
  Bluetooth input with inotify and poll. Full A–Z plus Enter keyboards send
  `IDKY` USB page 0x07, including Command, F1–F12, navigation and keypad.
  Relative X/Y plus left-button mice send `IDPT` with five buttons and `IDCR`
  for horizontal and vertical wheels.
- The forwarder never grabs devices. It excludes event0, event2, event4,
  built-in phone keys, touch and pen, and devices advertising power or
  volume without full QWERTY. [Original setup and validation record](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/macos-ikernel.md#L74-L185).
