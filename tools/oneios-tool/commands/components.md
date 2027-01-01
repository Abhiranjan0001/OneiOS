# Guest components and kits

[CLI reference](../README.md) · [Guest toolchain](ios.md) · [Native iKernel](ikernel.md)

Use `oneios-tool build` for the selected target. Kit creation produces local files.
Gunyah `prepare` and `stage` can install files on a phone.

## Build guest sapd

`oneios-tool build guest sapd --component host,ios` builds both signers without
storefront assets. The default components are `host,assets`. For assets, choose
`--flavor macos` (default, AOSKit NAC slice and four CoreFP files) or `android`
(verified Apple Music arm64-v8a `fp-engines` for Unicorn ARM64 ELF64).

Linux x86-64 uses a pinned Unicorn wheel. macOS and iOS build verified Unicorn
2.1.4 with `-DUNICORN_ARCH=x86;aarch64`. `--unicorn-tarball FILE` or
`UNICORN_TARBALL` supplies a local archive. `--unicorn-src DIR` or `UNICORN_SRC`
sets the extraction parent (default `out/unicorn-src`). Each build replaces its own
subtree, patches iOS `unicorn-2.1.4` and keeps `macos/unicorn-2.1.4` unchanged.

Both [SAPD](../../../docs/sapd.md#the-build) fetch commands accept `--ipsw URL` or a
local file and `--key-cache DIR`. Keep Apple assets private. The macOS 27.0.1
(`26A434`) restore IPSW supplies these verified arm64e outputs.

| `oneios-tool sapd` | Output |
|---|---|
| `nac-fetch --out DIR` | `AppleAccount_26A434` (4,771,992 B, SHA-256 checked) for `Arm64NacEngine`. HTTP ranges, AEA1 HPKE, APFS, LZBITMAP, v5 split dyld cache and `__LINKEDIT` export. |
| `fairplay-fetch --out DIR` | `fairplayd_26A434` (17,389,744 B, SHA-256 `1e58d37e…`) and `FairPlayIOKit_26A434` from `kernelcache.release.mac13j` (`MH_FILESET`). Paired runtime endpoints `POST /fairplay/mach` and `POST /fairplay/iokit`. [Kit fetch and native preparation](corefp.md#placement-and-sapd) handle availability. |

## Build guest anisette

`oneios-tool build guest anisette` builds `out/anisette/oneios-anisetted` (port
6969, Anisette/ADI and in-process fpdec) with pinned apple-auth v0.1.6,
`apple-auth-store-v1-md.patch` from `userland/anisette/AppleAuthStore` and MbedTLS
3.6.2. It ad hoc signs with `userland/anisette/entitlements.plist`.
Options include `--out FILE`, `--cache-dir DIR`, `--pagesize` (4096 or 16384)
and `--no-sign`. `build guest all` and `build all` include it by default.
[Skipping both daemons](../../../docs/build/options.md#check-outputs) can leave an incomplete
or stale compatibility payload. With SAPD, `out/sapd/` receives a copy for kit and image
assembly. A new kit requires this signed binary.

## Build guest fairplayd

`oneios-tool build guest fairplayd` produces `out/fairplayd/oneios-fairplayd`
(loopback `127.0.0.1:6968`, ad hoc identity and launchd job `com.oneios.fairplayd`).
Accepts `--out FILE`, `--cache-dir DIR` and `--no-sign`. The GPL-3.0-or-later port
of tiann/iauth's `idroid_fairplayd` uses the MIT iOSStore submodule under
`userland/fairplay/`. The kit, runtime release and native staging use
`oneios-fairplayd` or `addons/oneios-fairplayd`.

## Build gunyah

The [Galaxy S25 build](../../../docs/gunyah.md#the-build-in-order) ports Cris's
(crisazas) Apache-2.0 workflow. Rust fetches pinned projects under `out/gunyah/src`,
applies `runtime/gunyah/patches/` and invokes each upstream toolchain.

| `oneios-tool build gunyah` component | Under `out/gunyah/` | Requires |
|---|---|---|
| `crosvm` | `host/crosvm` | NDK, Rust 1.85.1, Meson, libclang |
| `edk2` | `host/edk2-gunyah.fd` | gcc-aarch64-linux-gnu, nasm, iasl, uuid-dev |
| `host-mods`, `hugepage` | `host/mods/*.ko`, `host/ksu/gh-hugepage-reserve` | Docker or Linux `--no-docker` and verified 6.1, 6.6 and 6.12 DDKs. Hugepage adds a static arm64 ABI helper. Install pahole for module BTF. |
| `loaders` | `efi/UniXNU.efi` and `DarwinBoot.efi` | Clang, `external/Droid-VM-UniXNU` |
| `policies` | `verified-root/` owner key, `RootAnchor.c`, `root-policies.bin` | OpenSSL, image set |
| `adt` | `efi/kernel.kc.adt` and `kernel.kc.trustcache` | `external/UniXNU-droidvm`, kernel inputs |
| `disk` | `droidvm-disk.img` | dosfstools, mtools, prelinked kernel |

- `host` includes crosvm, edk2, host-mods and hugepage. `all` adds loaders, policies,
  adt and disk. `build package --with-gunyah` packages `host/` in `lib/gunyah`.
  `--no-docker` alone enables no components, including in `build all` and release.
- `--build BUILD` defaults to 24C69 (27.3). Also accepts 24B156 (27.2.1) and
  24A446 (27.0.1). `guest-kit` builds loaders and `kernel-seed` for all three unless
  restricted. Use `build all --profile BUILD --with-gunyah-guest-kit` for integration.
  `--images DIR`, `--kernel-kc FILE` and `--addon FILE` override
  `out/image-gunyah/BUILD`, `out/kernel-native-vm/BUILD/kernel.kc` and optional
  `out/guest-BUILD/kernel.kc.gpuaddon`.
- **Only when requested**, `stage --serial SERIAL` writes images and disk to
  `/data/local/tmp/oneos-ios` over rooted adb. `--force` pushes matching files too.
  Missing `data.img` is created (`--data-gb 16` by default).
  [On-device preparation](../../../docs/gunyah.md#on-phone-setup-with-the-guest-kit)
  uses `build gunyah prepare --runtime /data/local/tmp/oneios/runtime`. It verifies the
  kit, hard-links eligible installed images (`--images DIR`, default sibling `image/`)
  or prepares a set from the first available seed. **Even with installed images**,
  assembly fetches kernelcache, DeviceTree and BuildManifest (`--source IPSW`).
  `--stage DIR` selects the destination. Interrupted placement can leave an incomplete
  stage. Preserve existing Data.

### Gunyah preflight and return

Confirm the selected engine before `phone preflight`. The
[session script](../../../runtime/scripts/oneios_gunyah.sh) supports two distinct checks.

- `--check-device` only probes device support and prior outcomes.
- Full `--check-stage`, including the [switch preflight](../../../runtime/scripts/oneios_switch.sh)
  with `engine=gunyah`, checks runtime, GKI, guest and disk. It can **install, repair or load**
  `gh-hugepage-reserve`, update its settings or reserve RAM before One UI stops.
  The minimum pool is 144 × 2 MiB (288 MiB, `pool_avail + pool_cma`).
  A refusal does not reverse these changes. Quick status can defer the work.

Gunyah runs crosvm with its own KMS sentinel and `logs/kms-session.log` under the
Gunyah stage. Hold **Volume Up and Volume Down together for 1.5 seconds** to end the
session. The sentinel also ends when crosvm exits. Normal return defaults to a full
reboot. An early failed boot can restore differently. The xnuhost `phone return` and
in-place outcome checks do not apply.

## Build kit

`oneios-tool build kit VERSION` writes `sapd-kit-<VERSION>.tar.zst` and its
`.sha256` under `--out DIR` (default `out/kit/<VERSION>`). Accepts `N.N.N`,
`vN.N.N` and `sapd-kit-N.N.N`. Use a dedicated `--work DIR` (default `<out>/work`).
It clears stage, verify, tar, lists and builder directories it owns.

1. Build `guest sapd --component ios,inject`, anisette, fairplayd and `helpers core`
   with shared jobs/progress (`--jobs N`). `--sapd DIR` and `--helpers DIR` reuse builds.
   `--compat DIR` supplies signed shims and daemons. A missing fairplayd can be copied
   or built into the supplied SAPD directory.
2. Check the [allowlist](../crates/oneios-sapd/src/kit.rs). Require `sapd-ios`,
   `oneios-init`, `oneios-anisetted`, `oneios-fairplayd`, `NOTICE` and six `lib/` dylibs
   (`libhakios-mescal`, `libhakios-store`, `liboneios-fairplay`, `liboneios-appleid`,
   `liboneios-activation`, `liboneios-location`). Only `oneios-oslog` is optional.
   Reject unlisted or Apple assets, including `sapd-home`, CommerceKit, CommerceCore,
   CoreFP and CoreFP.icxs. Require signed iOS arm64/arm64e Mach-O (0755) except
   `NOTICE` (0644). Keep `cdhashes.txt` and byte-sorted `members`.
3. Archive with the Git commit epoch, compress with zstd level 19, verify
   `<hex>  <name>` and compare every member with staged bytes using the phone reader.

`build all` reuses `out/sapd` and `out/userland/helpers` beside the package lane,
using `--package-version`. `--no-kit` or `--no-sapd` omits the kit. Cross builds
need the iOS toolchain, ldid and codesign_allocate. The separate
[release prerelease](release.md#preview-release-notes) uses its files and kit
directories for output and work. Kit and Gunyah builders exit 0 on success, 1 with
`build kit: WHY` or `build gunyah: WHY` on failure, 2 for usage.
