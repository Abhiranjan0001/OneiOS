# Local release build reference

[Release checklist](releases.md#cutting-a-release) · [Package contents](release-package.md) ·
[CI differences](release-pipeline.md) · [CLI options](../tools/oneios-tool/commands/release.md)

## Releasing from a build machine

Start with a clean, committed tree and [the checkout's CLI](building.md#build-from-one-cli).
Run host and app tests separately. Check these inputs before starting the
[local build](releases.md#releasing-from-a-build-machine).

- **Source.** Use `--build-only` on a clean PR commit. Publishing requires HEAD
  reachable from `origin/main`, `gh` authenticated as `akshaynexus` and unused
  remote tags and release names for the requested assets.
- **Android app.** Initialize `app/` and check that its clean HEAD is reachable
  from the fork's `origin/oneios`. The local APK lane uses that checkout.
  CI resolves the branch tip. Check the [signer](#the-debug-key) and
  [reporting key](#the-tracker-key).
- **Android tools.** Use SDK Build Tools 37.0.0 for APKs and NDK 28.2.13676358
  for runtime builds. Set `ANDROID_HOME` and `ANDROID_NDK_ROOT` if needed.
  The CLI also checks `ANDROID_SDK_ROOT`, `~/Android/Sdk` and
  `~/Library/Android/sdk`. It exports the selected SDK to Gradle and prefers
  rustup's Cargo proxy.
- **Hosted guests.** Prepare the [iOS toolchain and stubs](build/guest.md).
  Check [kernel pins](../kernel/release-kernel.txt). Pairing files go in
  `lib/kb/<build>/`. [Invariant M-2](../.github/scripts/check-invariants.sh)
  rejects APK `assets/kb*` directories.
- **OneMacOS.** Runtime publication needs a full `MACOS_SDK` or a signed guest
  under `out/ikernel/guest-mac`. Setting `IKERNEL_DIR` selects prebuilt inputs
  even with an SDK. Use `--build-only` for an iOS-only runtime.
- **Gunyah.** For a fresh host build, install Rust 1.85.1 with
  `aarch64-linux-android` and `aarch64-unknown-none-softfloat`. See
  [build dependencies](build/release.md#8-releases).

### Select assets

Use `oneios-tool release VERSION --skip-tests --build-only` for local checks.
**Omitting `--build-only` requests publication.** Save previous results before
reusing a version. Each run clears `out/release-local/VERSION/`.
The kit is a separate lane. **`--apk-only` alone still builds it.**

| Option | Effect |
| --- | --- |
| `--apk-only --no-kit` | Builds only the APK and checksum. The publisher sets `--latest=false` at draft creation and promotion. |
| `--runtime-only` | Omits the APK. Add `--no-kit` to omit the companion too. |
| `--jobs N` or `JOBS` | Divides the available worker budget among active lanes. New commands can take freed slots. The default uses all available CPUs. |
| `--gunyah-loaders` or `--gunyah-guest-kit` | Adds EFI loaders, or loaders plus the native kernel seed. `--no-gunyah` omits the host and excludes both options. |
| `--no-docker` | Runs the [verified DDK](gunyah.md#the-build-in-order) directly with a separate cache key ([#561](https://github.com/akshaynexus/OneiOS/pull/561)). Docker is the default on a cache miss. |
| `--gunyah-host-dir DIR` | Reuses a complete host including executable `crosvm` and `edk2-gunyah.fd`. Loader, seed and package checks still apply. |

### Select guest builds

[Runtime assembly](../tools/oneios-tool/crates/oneios-tool/src/release/runtime.rs) builds
NativeMetal for iPhone18,2 `24B156`, `24A446` and `24C69`. It shares the capture build
across targets and caches verified kernel downloads under `out/release-local/kernel/dl/`.
The [two local kernel overrides](release-package.md#runtimejson) replace all three
pins with 24B156 and 24A446 only. Check `runtime.json` and `metal.txt` before shipping.

- For prebuilt Adreno guests, use `--metal-dir DIR` and repeat `--metal-more-dir DIR`
  for additional targets. Include `camera/H9ISP.mediacapture` and the matching boot add-on
  and CDHashes. `--no-metal` requires `--build-only`.
- NativeMetal has no metal2vulkan or Turnip linkage. Get owner approval before a downgrade.
  The CLI recognizes `--metal-rt` (metal2vulkan-rt with Turnip) and `--metal-legacy`.
  Publication also gates `624bab3` on `ONEIOS_ALLOW_LEGACY_METAL=1`. Neither
  option waives [the package check](release-package.md#native-ikernel-onemacos-and-gunyah).
  The runtime lane always uses `--with-ikernel`, which rejects a metal2vulkan
  record in the required NativeMetal slot.
- The [A56 Radeon build](a56-gpu.md) adds Metal and OpenGL ES. For prebuilt files,
  `--metal-amd-dir DIR` takes `OneiOSRadeonMetal.bundle`, `gl/OneiOSRadeonGL.bundle`
  and `libdrm-2.4.133/`. `--no-metal-amd` leaves A56 on 2D. Check `metal-a56.txt`
  and `metal_a56`.

### Verify the result

Follow the [job and progress rules](agent-workflows.md#long-jobs). The runtime,
APK and kit lanes share one host CLI. The Android CLI builds separately. Under
`out/release-local/VERSION/`, read `logs/<lane>.log` for failures. Independent lanes
can finish after an error. A failed Gunyah dependency blocks packaging.

- `runtime` validates members, drm2kgsl, Android ELF loading, boot add-ons and the
  standalone phone CLI. With a kit, finalization also [compares the companions](release-package.md#the-sapd-kit).
- `apk` records the exact OneOS commit. Check `apk.txt` for the filename, version name and
  code. The [local APK check](../tools/oneios-tool/crates/oneios-tool/src/release/apk.rs)
  requires `com.akshaynexus.oneios`, a code above 143 and the expected signing certificate.
- [Finalization](../tools/oneios-tool/crates/oneios-tool/src/release/publish.rs) checks
  each file and checksum in `files/` and renders the notes. A local build ends with
  `Built and checked (nothing published)`. A preview uses local tags. Publication also
  checks comparison tags against `origin`.

For an authorized publication, follow the [release checklist](releases.md#cutting-a-release).
The CLI checks remote draft names and digests, publishes the main tag first, then the kit
prerelease, and verifies each public asset set and tag commit. If a step fails, inspect
both drafts **and** public releases before retrying. One may already be public.

## The tracker key

Use only a `report:write` key. It ships in the public APK for `POST /api/reports` and
opt-in `POST /api/telemetry`. Create or revoke it on the tracker profile's API keys page.
The service limits use by challenge and per-device, IP and key quotas.

- Locally, set `ONEIOS_TRACKER_KEY` or use one line in `~/.oneios-tracker-key` (mode
  `600`). The APK lane checks the key in DEX. On designated release hosts a missing key
  stops the build unless `ONEIOS_ALLOW_NO_TRACKER_KEY=1`.
- CI reads the `ONEIOS_TRACKER_KEY` secret. Without it CI warns, and the app offers
  **Copy & open GitHub** only, as through v0.1.80. The tracker had no reports on 2026-12-12.

Android model tests check that a blank description keeps the draft open, notes and logs
are optional, and two older logs can be selected independently of the latest session.
Keep installed and logged versions separate. These tests submit nothing.

## The debug key

Preserve the ignored `secrets/oneios-debug.keystore` and a secure backup. CI reads
`ONEIOS_DEBUG_KEYSTORE_B64` in both repositories and writes `~/.android/debug.keystore`.
The local build passes the keystore to Gradle. Check the certificate SHA-256 against
`8b3be966893342e8ca63cbb9b2097e038cfb30c7bccb1296c2baa25654217599`.

Matching signatures permit in-place upgrades. **Back up app data before uninstalling**
a differently signed build. This affects v0.1.13 (0.5.47) and earlier, fork CI builds
0.5.51 and 0.5.52, and CI runs missing the secret. GitHub cannot return a lost secret.

The shared key dates to 2026-11-22 (Mac copy checked November 23). It uses PKCS12,
RSA 2048, a 10,000-day certificate and the standard `androiddebugkey` alias and
`android` debug passwords. See [fork CI](https://github.com/akshaynexus/OneOS/commit/2ef79b6)
and [local signing](https://github.com/akshaynexus/OneOS/commit/bc837b4).

## Device test graphics evidence

For [S25 FE #624](https://github.com/akshaynexus/OneiOS/issues/624), the SM-S731B
0.1.121 log recorded `first frame queued directly from Vulkan` and `first flip committed`.
Host replay verified the form summary and retained selection. Older tools omit this field.
Refresh rate, memory policy and thermal limits did not change.

[Original build observations](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/release-local.md#releasing-from-a-build-machine)
include the 240 s warm v0.1.14 check (20 cores, 2026-11-22), the v0.1.21 SDK and v0.1.24
Cargo path failures, a 7-minute warm Metal build and the initial A56 build (about
10 minutes and 1.5 GB). These timings predate the current release pipeline.
