# Build native iKernel

[Host prerequisites](host.md) · [Update an installed iPhone18,2 root](v54.md) · [Boot an existing installation](phone.md#boot-an-installed-system)

## Native runtime (`build ikernel` and `phone ikernel`)

Run from the repository root. The default builds the two Android executables in
`out/ikernel/bin/`. Select targets or parts for narrower changes. Builds use
`out/ikernel-cache/` and all available CPUs. Override with `--out DIR` and
`oneios-tool --jobs N build ikernel` or `JOBS=N`. No build deploys to a phone.

```sh
oneios-tool build ikernel
oneios-tool build ikernel all --skip gpu
oneios-tool build ikernel guest --guest-parts dns,camera,ultra-island,oneios-app,installer
```

| Target | Output relative to the build directory |
| --- | --- |
| `rust`, `gpuhost` | Static `bin/ikernel` and Rust `bin/ikernel-gpuhost` for `aarch64-linux-android` |
| `fwprep` | GPL-3.0-or-later Rust `oneios-fwprep` as Android `bin/fwprep` and `host/fwprep` |
| `ref` | C++ `bin/ikernel-ref` via NDK API 33, CMake and Ninja |
| `guest` | Signed iOS files in `guest/`, optional macOS files in `guest-mac/` and benchmarks in `bench/` |
| `gpu` | Reims, Metal2Vulkan, libadrenotools and Turnip under `gpu/`. Guest bundles under `guest/System/Library/Extensions/`. |
| `jailbreak` | Opt-in Sileo bootstrap at `out/ikernel-cache/jailbreak/jb.tar.gz`. See [refresh, replacement and rollback](../jailbreak.md). |

Check the exit status and each target's output. `--rust-optional` can report a Rust
failure without failing the build. Use the pinned sources for [iDroid `1a7bdada`](../references.md#native-runtime-reference-pin)
and [iOSStore and AppleAuthStore](../references.md#account-and-store-sources). The builder archives the pinned
source once per combined build. For edited iDroid sources, pass `--src DIR`. Changing
source trees resets stale CMake state. Verify the [ordered GPU patches](../port-handoff/gpu-patches.md)
and [guest compatibility](../port-handoff/idroid-guest-c5efe1f5.md).

### Select guest components

The [guest builder](../../tools/oneios-tool/crates/oneios-tool/src/build_ikernel_guest.rs) defaults to
`audio,camera,clipboard,dns,gpsd,ultra-island,vpn-auth,boot-guard,status-bar,camera-zoom,oneios-app,installer,tests,netbench`.
Use `--guest-parts` to select a subset. Check the [guest SDK](guest.md) first.

- Build `oneios-app,installer` together for the [Apps tab](../../userland/OneiOSApp/README.md).
  The shipped installer omits debug symbols and needs no `dsymutil`. Optional `oneinstaller`
  builds the separate submodule with xtool or Theos into `guest/Applications/OneInstaller.app`.
- Match Rust fwprep with the UDP `dns` helper. Stock mDNSResponder keeps both DNS-SD listeners.
  [Native DNS](../port-handoff/native-dns.md) prefers up to two IPv4 resolvers ahead of
  loopback and excludes `.local` from unicast. For a reference pair use
  `oneios-tool build ikernel fwprep guest --guest-parts dns --fwprep-ref --out out/ikernel-ref`.
  Pass `--fwprep-ref` to both targets if built separately. The Go tool expects the
  [Mach listener](../port-handoff/airplay-resolver.md). V54 `--dns` requires the UDP helper.
- On Linux, [eight Metal tests](../../tools/oneios-tool/commands/sources.md)
  embed `metaltri.metal` in `__DATA,__oneios_msl` for compilation in a GPU-backed guest.
  `IOS_METALLIB=FILE` selects an offline library. macOS uses `xcrun`.
- Explicit `netbench` needs the NDK and iOS toolchain. It builds `runtime/ikernel/tests/netbench.c`
  as static arm64 `bench/netbench-android` and signed arm64e `bench/netbench-ios`.
  The unfiltered guest build skips the Android peer without an NDK. `build all --with-ikernel`
  builds the pair once for [phone comparison](../port-handoff/netbench.md) outside the runtime package.

### Package both graphics engines

`oneios-tool build all --with-ikernel` requires the default `--metal-runtime nativemetal`.
It shares the hosted guest build in `out/nativemetal`. The native guest still selects
`ikernel-gpu-engine=reims` by default. `build runtime` and `build package` also
accept `--with-ikernel` or `WITH_IKERNEL=1`.

Without `IKERNEL_DIR` the builder selects `lib,driver,bundle` plus `native-metal` when
`METAL_DIR` lacks UniXNU/NativeMetal. For individual steps use `--gpu-parts`
(also `sources,host,record,bundle-mac`). `IDROID_GPU_SRC` overrides the source cache.
Supply `TURNIP` and `TURNIP_NOTICES` together to reuse a driver.

For a split build use the same revision on both hosts.

1. On the guest build host run

   ```sh
   oneios-tool build ikernel gpu guest --gpu-parts bundle,native-metal --guest-parts audio,camera,dns,gpsd,ultra-island,vpn-auth,boot-guard,status-bar,camera-zoom,oneios-app,installer
   ```

2. Copy `out/ikernel/guest/` and `out/ikernel/gpu/nativemetal/` to the same paths
   on Linux. Preserve the empty `wire-version-3` marker and the NativeMetal build record.
   Compare checksums as in [release CI](../releases.md#ci-and-releases).
3. On Linux install the [Android tools](host.md#prepare-the-android-runtime-toolchain),
   CMake, Ninja, pkg-config, Bison, Flex, glslangValidator ≥12.2, Meson ≥1.7 and
   Mesa's Mako, PyYAML and packaging dependencies. Add the Reims target alongside stable Rust.

   ```sh
   rustup toolchain install nightly-2026-11-03 --profile minimal --target aarch64-linux-android
   oneios-tool build ikernel rust gpuhost gpu --gpu-parts lib,driver
   IKERNEL_DIR="$PWD/out/ikernel" oneios-tool build package --with-ikernel VERSION
   ```

A supplied `IKERNEL_DIR` must contain a complete GPU build or prebuilt runtime.
Check ARM64 ELF and wire-version validation, both Rust executables, Reims host and
compiler, Turnip, Vulkan shim, four hooks, notices, `reims-graphics.bundle` and
`lib/guest/NativeAdrenoMetal.bundle` with `NativeAdrenoMetal.build.json`.
Missing iOS kits build from source into `lib/guest/ikernel/24B156/`. Older kits may
lack the layout helper or companion, both required for release. Packaging rejects
partial apps and invalid identities.

### macOS tools and guests

Android builds on macOS require the NDK's `llvm-ar` and `llvm-ranlib` for ELF objects,
including jemalloc's Autoconf cache. `gpu/cargo-reims-ndk-archive-v3` avoids empty archives
from Apple's archiver. `runtime/ndk-cc` uses the NDK for the shared AWDL core in xnuhost.
Reims adds declarations only for missing iPhoneOS SDK symbols. To verify the iOS
Mach-O signature alone, run `codesign --verify` on a copy outside its bundle.

With a full Mac SDK, the default GPU and guest selections include the following parts.
On Linux set `MACOS_SDK` or place `MacOSX*.sdk` under `out/macos-sdk/`. Require
`usr/include/stdio.h` and `System/Library/Frameworks/Metal.framework`. An iOS-only
xtool SDK is insufficient. Keep SDKs out of Git and packages.

```sh
oneios-tool build ikernel gpu guest --gpu-parts bundle-mac --guest-parts audio-mac,dns-mac,mac-input
```

Check the universal arm64e/arm64 `guest-mac/System/Library/Extensions/reims-graphics.bundle`.
Signatures cover the staged plist and resources, including the marker in `Contents/Resources`.
Without an SDK, extract matching `ci-ikernel-guest-mac` files into `out/ikernel/guest-mac/`
or the prebuilt tree's `guest-mac/` or `lib/guest-mac/`. Local iOS-only packages can
omit them. Publication requires Mac graphics, audio and DNS. For a separate
MacBookAir10,1 root, use [OneMacOS setup, selection and return](../macos-ikernel.md).

### Optional software unlock

Review [software passcode state and recovery](../native-storage.md#native-iphone-passcode-state).
The following alternatives share a cache and use separate output directories. Neither helper ships
in a default `build all --with-ikernel` build.

```sh
oneios-tool build ikernel rust guest --guest-parts passcode
oneios-tool build ikernel rust guest --guest-parts passcode,face-id
```

For complete local packages add `--with-ikernel-passcode` to `build all --with-ikernel`
and optionally `--with-ikernel-face-id`. A complete prebuilt kit can supply these files.

Only for an authorized [stopped-root update](v54.md#update-a-stopped-native-v54-root),
back up the guest **and** runtime copies first. Use the corresponding command below.
The first camera-based installation requires all three signed helpers. Later updates
can reuse verified staged files. Check both copies, `runtime.sha256` and `runtime.ids`
before a subsequent `prepare-v54`. Restore the matching saved set on failure.

```sh
P=out/ikernel-passcode
oneios-tool phone ikernel update --ikernel "$P/bin/ikernel" \
  --passcode "$P/guest/usr/local/lib/liboneios-passcode.dylib"
```

```sh
F=out/ikernel-faceid
oneios-tool phone ikernel update --ikernel "$F/bin/ikernel" \
  --passcode "$F/guest/usr/local/lib/liboneios-passcode.dylib" \
  --face-id "$F/guest/usr/local/lib/liboneios-faceid.dylib" \
  --face-unlock "$F/guest/usr/libexec/oneios-faceunlockd"
```

### Standalone headless comparison

This host-tested workflow uses `/data/local/tmp/oneios/ikernel/root` beside One UI.
It targets iPhone14,7 24B156. [Boot 40](diagnostics.md#native-phone-validation) used
OneOS takeover. For an installed iPhone18,2 use [the takeover guide](phone.md).

1. Build the comparison pair. [Select the authorized device](phone.md#boot-an-installed-system)
   and export `ANDROID_SERIAL` even for a single phone. Check existing files and stop
   if any standalone session is active.

   ```sh
   oneios-tool build ikernel rust ref fwprep guest
   oneios-tool phone ikernel status
   ```

2. For an explicitly approved new installation only, reserve at least 40 GB on `/data`.
   Preserve any existing staging tree before replacing binaries. Skip this step for an
   existing prepared installation. Never use `--force` to diagnose a failed boot.

   ```sh
   oneios-tool phone ikernel stage out/ikernel
   oneios-tool phone ikernel prepare-root --rust
   oneios-tool phone ikernel log --file prepare --follow --grep '@@STEP|@@FAILED|@@DONE'
   ```

3. Stop following at `@@DONE`. On `@@FAILED` inspect the named step and preserve the log.
   Put `diff` options before the guest path. Everything after it goes to the program.

   ```sh
   oneios-tool phone ikernel diff /usr/local/bin/hello
   oneios-tool phone ikernel boot
   oneios-tool phone ikernel status
   oneios-tool phone ikernel log --file boot
   oneios-tool phone ikernel stop
   oneios-tool phone ikernel status
   ```

`run` and `boot` resolve staged binaries before entering the child shell, preserve
arguments and join `oneios_ikernel`. Busy checks and `stop` read `cgroup.procs` even
at size zero. Confirm the cgroup is empty before restoring saved binaries.

For an optional Rust comparison, use `oneios-tool phone ikernel boot -- --p-cores SpringBoard,backboardd --e-cores analyticsd`.
[CPU lists](../port-handoff/idroid-exec-cores.md) match case-sensitive basenames,
require two allowed CPUs per selected cluster and prefer `--p-cores` on overlap.
Omit both to restore normal scheduling. Takeover sets neither.

Standalone Mac guests also support [casefold mounts](../../runtime/ikernel/PORTING.md#mac-casefold-volumes)
and opt-in [direct lookup](../../runtime/ikernel/PORTING.md#optional-direct-mac-lookup).
Use `--direct-lookup` only where syscall filters allow `openat2`.
