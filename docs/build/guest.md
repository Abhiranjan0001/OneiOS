# Build guest apps and plug-ins

Use `oneios-tool build guest` for hosted iOS components. [Native helpers](ikernel.md)
and [Android packages](app.md) have separate build targets. These steps write local
artifacts. Installing or replacing files requires separate approval.

<a id="9-ios-user-space-code-executables-dylibs-bundles-xcode-on-macos-a-cross-toolchain-on-linux"></a>

## 9. Prepare the guest toolchain

Use the guest's own exported symbols for linking. Keep SDKs, caches, stubs and other
Apple-derived files out of Git and releases.

| Host | Compiler, SDK and linker |
| --- | --- |
| Apple Silicon macOS | Install Xcode 27 with the iOS platform. Check `xcrun --sdk iphoneos --show-sdk-path`. Xcode supplies Clang, ld and `codesign_allocate`. |
| Linux | Check `xtool sdk status` and `swift sdk list`. Install an authorized SDK with `xtool sdk install Xcode.xip` if needed. Install LLVM 19+ and `patchelf`, then run `scripts/setup/ios-toolchain.sh --ld` once. |

The Linux setup follows macos_helios300's cross-build. It builds ld64-956.6 from the
[kernel cctools pin](../../kernel/pins.sh) with apple-libtapi `2a57054`.
Only `patchelf` sets up relative lookup in `out/ios-toolchain/`. If moving
between worktrees causes `libtapi.so.17: cannot open`, rerun setup with
`patchelf` installed. The kernel's `out/toolchain` linker cannot
read `.tbd`. [SDK selection](../../scripts/ios/env.sh) honors `IOS_SDK`, `IOS_LD`,
`IOS_CLANG`, `IOS_CLANGXX`, `IOS_MIN`, `IOS_TARGET` and `IOS_TBD`. Verify the selected
SDK in the build record. The default deployment target is `arm64e-apple-ios27.0`
even with newer headers.

### Generate and verify stubs

1. Select the matching system image. For 24B156, `oneios-tool ios tbds` reads
   `out/ios27-cache/` or copies about 7 GB from `out/image/24B156/systemos.img`
   using the built-in APFS reader. It writes export-trie stubs to `out/ios27-tbd/`.
2. `--cache` reads an existing cache and skips `--image`. The default cache also
   takes precedence over `--image`. Existing stubs are kept.
   When changing build, use separate directories for **both**. For example, before
   creating a 24B156 image set, use the decrypted SystemOS input.

   ```sh
   oneios-tool image apfs-copy inputs/24B156/141-10617-235.dmg \
     System/Library/Caches/com.apple.dyld out/dsc-24B156
   oneios-tool ios tbds --cache out/dsc-24B156 --out out/ios272-tbd
   export IOS_TBD="$PWD/out/ios272-tbd"
   ```

3. Run `scripts/setup/ios-toolchain.sh` and resolve each missing item. Run
   `scripts/setup/ios-toolchain.sh --test` to build, sign and check `out/ios-test/hello`.
   If a link fails, inspect `-Wl,-t` and compare stubs with `oneios-tool ios tbd-diff A B`.
   Never mix 24A446 and 24B156 stubs.

### Check a custom binary

The low-level wrappers use [ios-ld](../../scripts/ios/ios-ld) with guest stubs before
the SDK. Non-relocatable links force chained fixups because Linux ld64
otherwise emits `LC_DYLD_INFO`. On macOS, if neither allocator override
is set, run `export IOS_CODESIGN_ALLOCATE="$(xcrun --sdk iphoneos --find codesign_allocate)"`
in the shell that runs `ios sign`. The compiler cannot export it to its parent.

With sample sources `x.c` and `x.mm` in the repository root, build these
outputs and verify the executable.

```sh
scripts/ios/ios-clang -O2 x.c -framework CoreFoundation -o x
scripts/ios/ios-clang -dynamiclib -install_name /usr/lib/libx.dylib x.c -o libx.dylib
scripts/ios/ios-clang++ -bundle -fobjc-arc x.mm -framework Metal -o X.bundle-bin
oneios-tool ios sign --identifier com.oneios.x x
oneios-tool ios macho-check x
```

- `ios sign` writes an ad hoc SHA-256 CodeDirectory with 4 KiB pages, empty
  requirements and CMS, and optional XML and DER entitlements (`--entitlements PLIST`).
  It reserves the signature length plus eight bytes, rounded to 16. Check the printed
  CDHash, architecture, page size, identifier and path. It does not seal bundle resources.
- `ios macho-check` checks iOS, architecture, signature pages, libraries, imports and
  re-exports. Use `--local FILE` for a companion dylib and `--arch arm64` for 20F66.
  SDK sibling ABI stubs can cover arm64. `--sdk` checks SDK exports only.
- For hosted images the [userland hook](../userland.md) records placed CDHashes in
  `overlay/userland/owner-trust.json`. A mismatched Metal build record stops placement.

[Host comparisons](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/build/guest.md#9-ios-user-space-code-executables-dylibs-bundles-xcode-on-macos-a-cross-toolchain-on-linux)
matched Xcode 27.2 signatures in 144/144 cases and the previous tools in 96/96 file
and record comparisons and 11/11 load reports. Linux generated 4,723 stubs from
24A446 in 4.5 s versus about six minutes with `ipsw`. Exported names matched.
Differences included 1,338,142 non-exported Objective-C metadata entries, 18
re-export records and shortened version numbers. These checks cover linking only.

## Build a hosted component

Initialize [AppleAuthStore and iOSStore](../references.md#account-and-store-sources) before
`oneios-tool build guest all --build 24B156` or standalone `anisette` and `fairplayd`
builds. The complete kit uses `out/guest-24B156/` by default. `--out DIR` redirects
only the guest kit. The [builder](../../tools/oneios-tool/crates/oneios-tool/src/build_guest.rs)
still shares `out/sapd`, `out/anisette` and `out/fairplayd` by default. Preserve
any outputs you need first. Match `--build` to the guest. Use [image options](image.md)
only when preparing a new image.

<a id="the-capture-plug-in-the-camera"></a>

### Camera

```sh
oneios-tool build guest camera --build 24B156
userland/camera/tests/host.sh
```

Check `camera/H9ISP.mediacapture`, `cdhashes.txt` and `H9ISP.gpuaddon`. The build
checks `H9ISPCaptureDeviceCreate`, architecture and signature. For a fresh image
`--camera-plugin DIR` or `ONEIOS_CAMERA_PLUGIN` supplies the Data seed under
`/private/var/oneios/addons/MediaCapture`. For an installed guest, [merge with the
existing add-on](../../userland/camera/README.md#update-an-existing-hosted-installation).
The camera-only archive would replace other components if staged alone.

<a id="the-metal-plug-in"></a>

### Hosted Metal

Install the [Metal tools](host.md#0-prerequisites) and fetch the pinned sources.
For a full default build use

```sh
scripts/setup/get-references.sh
rustup toolchain install 1.98.0 --component rust-src
oneios-tool build guest metal --build 24B156
```

Check `NativeAdrenoMetal.bundle`, `NativeAdrenoMetal.build.json`, the `oneios-target`
marker and runtime against the selected firmware. The S24 Ultra image preflight
rejects missing or mismatched Metal before copying large images. A deliberate
`ONEIOS_ALLOW_NO_METAL=1` CPU-only image requires owner approval.

[NativeMetal](../gpu.md) is the default. For an approved [RT comparison](../../userland/metal/rt/README.md)
use `nightly-2026-11-03` with `rust-src`, `oneios-tool build guest metal-rt check`,
`oneios-tool build guest metal-rt test` and
`oneios-tool build guest metal --build 24B156 --metal-rt`. The last command uses
`out/guest-24B156-rt/`. Keep fallback artifacts separate.

<a id="the-a56s-guest-mesa-radeonsi-over-the-amdgpu-virtio-context-ios-165"></a>

### Galaxy A56 guest Mesa

This experimental **hosted** path targets iPhone10,3 20F66, arm64 iOS 16.5.
Use a fresh shell without iOS 27 overrides. Allow about 1.5 GB for the Mesa build,
additional host test space and 3.1 GB for the SystemOS cache.

```sh
oneios-tool image apfs-copy inputs/20F66/096-04666-078.dmg System/Library/Caches/com.apple.dyld out/ios16-cache
oneios-tool ios tbds --cache out/ios16-cache --out out/ios16-tbd
scripts/setup/get-references.sh mesa-droidvm Jesvi-iOS
oneios-tool build guest radeon
METAL_AMD=1 runtime/host-tests.sh
```

Expect 2,735 arm64 stubs. The [Radeon builder](../../tools/oneios-tool/crates/oneios-tool/src/build_guest.rs)
runs the Mesa and AIR steps under `out/metal-amd` (`--out DIR` to override).
[Guest Mesa](../../userland/metal-amd/build.sh) clones `cecc0e9`, reapplies patches in
order on change and verifies libdrm 2.4.133 against the wrap. The Meson cross file
tracks SDK, compiler, target and stubs. It selects `IOS_TBD=out/ios16-tbd`,
`IOS_MIN=16.5`, `IOS_TARGET=arm64-apple-ios16.5` and `-D_DARWIN_C_SOURCE`.
Check `ios/liboneios_radeonsi.dylib` and `ios/oneios-amdgpu-probe` with
`oneios-tool ios macho-check --arch arm64 --tbd out/ios16-tbd FILE`.

<a id="the-galaxy-a56s-metal-plug-in-ios-165-userlandmetal-amd"></a>
<a id="the-galaxy-a56s-opengl-es-ios-165-userlandmetal-amdgl"></a>

### Verify Xclipse Metal and OpenGL ES

| Output | Expected result |
| --- | --- |
| `OneiOSRadeonMetal.bundle` | Jesvi-iOS AIR layer with `libOneiOSRadeonAir.dylib` from `build-ios` and `-Doneios-air-screen=radeonsi`. The standalone softpipe build has no GPU screen. |
| `gl/OneiOSRadeonGL.bundle` | NegroniGL from iOSPlus10. Hook 5101 enables GLES2 and radeonsi plus softpipe for CoreAnimation. `oneios-gl-probe` exercises the interface. |
| `OneiOSRadeonMetal.gpuaddon` | Both bundles must carry `oneios-target` equal to `iPhone10,3 20F66`. |

The host suite checks vdrm, AIR, IOSurface access in place and with
`ONEIOS_GL_SURFACE=copy`, and the no-screen guard. See the [Xclipse reference](../a56-gpu.md)
for screen selection, ABI and phone evidence. The [original host comparison](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/build/guest.md#the-galaxy-a56s-opengl-es-ios-165-userlandmetal-amdgl)
measured 151 GL exports and an 8,819,328-byte two-bundle archive.

<a id="the-storefront-signing-service-toolssapd"></a>

### Compatibility libraries

`oneios-tool build guest compat` builds five signed libraries,
`liboneios-appleid.dylib`, `liboneios-activation.dylib`,
`liboneios-location.dylib`, `liboneios-fairplay.dylib` and
`liboneios-musicbridge.dylib`. The last observes Radio results in Music and has no
player of its own. The guest build reuses the libraries from the SAPD build when
enabled and packs them with the Metal bundle and camera plug-in into
`kernel.kc.gpuaddon` and `.cdhashes`. The [release gate](../releases.md)
recomputes all five CDHashes from the add-on.

### Storefront service

`oneios-tool build guest sapd` builds the host service and verifies private assets
under `out/sapd/`. Select `--component host` for the binary alone. Linux x86-64
uses `libunicorn.so.2`. macOS builds `libunicorn.a` with Xcode, CMake and Ninja.
The optional iOS build uses a separate patched tree. See [service prerequisites](../sapd.md)
and [image placement](image.md#image-options). Keep service credentials and all
Apple files private.
