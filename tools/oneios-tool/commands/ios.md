# Guest toolchain and test helpers

[CLI reference](../README.md) · [Build guest code](../../../docs/build/guest.md) · [Guest components](components.md)

Use `oneios-tool ios` for local sign, link and packaging checks. These checks
cannot confirm that a plug-in loads on a device. Keep Apple caches, libraries
and assets out of Git and public packages.

<a id="ios-the-ios-user-space-toolchains-steps-2026-11-21"></a>

## iOS toolchain

1. Match the SDK, cache and architecture to the target. For a separate guest
   build use its own existing cache and a fresh stub directory.

   ```sh
   oneios-tool ios tbds --cache out/ios16-cache --out out/ios16-tbd
   IOS_TBD=out/ios16-tbd oneios-tool ios macho-check --arch arm64 "$FILE"
   ```

2. Use `ios sign` only on outputs you intend to change. Check every binary
   against the selected stubs, including companion dylibs via `--local`.
3. Package the verified components into a **new** output pair, then review
   [hosted backup and staging](phone.md) separately.

| After `oneios-tool ios` | Behavior |
| --- | --- |
| `tbds [NAME...] [--cache DIR] [--image IMG] [--out DIR]` | All images or matching install names/basenames. A cache directory or main file determines `arm64e-ios` or `arm64-ios`. Reuses `out/ios27-cache` and **keeps existing stubs** under `out/ios27-tbd`. Only without the default cache or explicit `--cache` does it copy ~7 GB from SystemOS (default `out/image/24B156/systemos.img`), clearing `out/ios27-cache.part` first. Changing `--image` alone cannot refresh either tree. |
| `tbd-diff A B [--a-listed] [--show N]` | Compare install names, re-exports and linker-visible exports. `--a-listed` limits A to listed symbols without expanding Objective-C lists. Show up to 20 differences by default. |
| `sign FILE... [--identifier ID] [--entitlements PLIST] [--json]` | Ad hoc sign **in place** using cctools `codesign_allocate` (`IOS_CODESIGN_ALLOCATE`, `IOS_CCTOOLS` or `out/ios-toolchain/cctools/bin`). ID defaults to filename. Sign XML/binary entitlements as supplied and DER. Prints `CDHASH ARCH pages=4096 IDENTIFIER FILE` or JSON. |
| `macho-check FILE...` | Check iOS platform, architecture (default arm64e), 4 KiB signature pages, libraries and imported symbols. `--tbd DIR` overrides `IOS_TBD` and default stubs. `--sdk` selects `IOS_SDK`. Repeat `--local FILE` for shipped libraries. Exit 1 for a failed check. |
| `codesign ARGS...` | Metal compatibility shim for `--force --sign - --pagesize 4096`, `--verify --strict`, `--display --verbose=4` (stderr) and `-d --entitlements :-` (stdout). Operates on `CFBundleExecutable` without creating a bundle seal. |

The reader accepts TBD v4 YAML, rejects v5 JSON and reads dyld export tries
directly. The writer uses `LC_ID_DYLIB` versions (e.g. CoreFoundation
5027.0.69), separate weak and thread-local lists and `objc-classes` only
when both class and metaclass export. It writes `tbd.json` and versionless
library links.

### Metal build records

- `ios metal-stage-edit ROOT HOOKS JOBS KNOWS [--rt]` edits the staged copy.
  Set `KNOWS` to 1 for compilers supporting `-Wunused-but-set-global`.
  A mismatched hooks revision can fail after staging begins. `--rt` links
  the prepared `metal2vulkan-rt` bridge. [The ordered edits](../crates/oneios-ios/src/metal.rs)
  include spare pools, idle memory, shader fixes 90101/90102 and switch
  90110 (`oneios-m2v-shader-fix=0` rolls back), compile deadline, Turnip
  idle BO cache and split submits, camera reflection lifetime (NativeMetal
  `3c46b5e`), command pool and GPU memory reporting.
- `ios metal-record ROOT BUNDLE RECORD HOOKS TARGET` writes
  `NativeAdrenoMetal.build.json` with the iOS toolchain environment.
  `ios bundle-record ROOT BUNDLE RECORD TARGET [NAME[=COMMIT]...]`
  records CDHashes and pins for A56 Metal/GL. Quote targets such as
  `"iPhone10,3 20F66"`. A bare source name uses `external/NAME`'s HEAD.

## Boot add-ons

`oneios-tool ios gpuaddon BUNDLE OUTPUT [--gl GLBUNDLE]` writes just the
GPU archive. `oneios-tool ios addon OUTPUT` composes components and writes
`OUTPUT.cdhashes` (`CDHASH NAME` per signed slice). The two files use
**separate** atomic renames. Verify both after any interruption.

| Input to `ios addon` | Archive contents |
| --- | --- |
| `--metal BUNDLE` | `addons/NativeAdrenoMetal.bundle` and publish marker (hosted 0031). A folder named `OneiOSRadeonMetal.bundle` keeps that name and marker. |
| `--gl OneiOSRadeonGL.bundle` | A56 OpenGL ES beside Metal, without marker. A GL bundle cannot substitute for Metal. GL alone does not satisfy the input requirement. |
| `--camera DIR` | `camera/MediaCapture/H9ISP.mediacapture` (0090). Accepts the file itself. |
| `--compat DIR` | Seven signed files under `addons/`, mode 0755. Missing or unsigned members fail. |
| `--service-tree DIR` | Validated `DIR/oneios` services for hosted 0121. Symlinks are refused. |
| `--merge EXISTING` | Read and validate an existing archive first. Duplicate paths fail unless `--replace` is present. |

`oneios-tool build guest compat [--out DIR]` builds and checks **five**
`liboneios-{appleid,activation,location,fairplay,musicbridge}.dylib` files (default
`out/compat`, signer fallback `ldid -S`). `ios addon --compat` also requires
`oneios-anisetted` and `oneios-fairplayd` in that directory. A default
`build guest all` assembles all seven. Check the selected output before reuse.

For a camera-only rebuild, set `BASE` to a saved complete sidecar, `CAMERA`
to the rebuilt plug-in and `NEW` to a separate output path.

```sh
oneios-tool ios addon "$NEW" --merge "$BASE" --camera "$CAMERA" --replace
```

`--replace` requires `--merge`. It drops matching paths, every old member
of each replaced `addons/NAME.bundle/` and **all of `camera/`** when given
`--camera`. Other components survive. Review the printed omissions.
[Phone staging](phone.md) then replaces a **whole sidecar**.
`phone refresh-addons` is a separate combined runtime and SAPD update.

### NGPUADD2 format

[The codec](../crates/oneios-ios/src/addon.rs) accepts 1–4,096 unique files
and a total of 64 MiB at most. The 24-byte little-endian header holds the
eight-byte magic, u32 count, reserved u32 zero and u64 total size. Each
entry has u32 name length including NUL, u32 mode, u64 raw and compressed
lengths, then NUL-terminated name and level-9 zlib data padded separately to
eight bytes. Lengths must fit signed 32-bit file limits. Names use 2–159 bytes
before NUL and exclude absolute paths, `..` and embedded NUL. Modes stay
within 0777. Reject truncation, extra data and incomplete stream consumption.

Files land under `/private/var/ngpu`. The `oneios/` namespace overlays
`/private/var/oneios`. `services.d/NAME.conf` is nonempty 0644,
`enabled/NAME` empty 0644, `sapd/` payloads 0644 or 0755. Names use ASCII
alphanumerics, hyphens, underscores and periods without a leading dot.
Service names are under 48 bytes. Only nonempty signed arm64e `bin/oneios-init`
and `bin/oneios-oslog` are accepted under `bin/`, mode 0755.

### Inspect or prepare a staged set

`oneios-tool image patches [--stage DIR]` reads the local stage (default
`/data/local/tmp/oneios`) without starting services or using the network.
Exit 0 means a report, **even when rows are missing or unknown**. An unreadable
stage returns 1, bad usage 3.

```text
@@PATCH <id> <applied|missing|unknown> <detail>
@@PATCHES done: N items, A applied, M missing, U unknown
@@PATCHES error: WHY
```

[The 16 rows](../crates/oneios-imagebuild/src/patches.rs) appear in this order.

1. `kernel`, `kernel-fairplay`, `kernel-service-addon`, `kernel-sapd-inject`,
   `kernel-appleid-compat` check file presence and boot-argument literals
   in 1 MiB chunks.
2. `addon`, `shim-appleid`, `shim-activation`, `shim-location`,
   `shim-fairplay` inspect the selected archive and image owner trust.
   `image/kernel.kc.gpuaddon` wins. Runtime fallback uses
   `runtime/kernel/BUILD/gpuaddon` then `runtime/kernel/gpuaddon`,
   requiring its hash list and matching `oneios-target`.
3. `sapd-service`, `sapd-mescal`, `sapd-assets` and `corefp-kit` check
   staged material. Native selection can include an enabled overlay or
   `sapd-kit/` supplying missing daemons or NAC. Respect explicit disable.
4. `conf` checks `image/xnuhost.conf`, `image/overlay/userland/xnuhost.conf`
   and `config/xnuhost.conf` in order, later keys winning. It names disabling
   switches including `sheng-gpu-addon=0` and detects a sidecar or overlay
   prepared with `--disable-sapd`. `boot` checks the newest session log.
   A detected marker cannot establish successful account or service use.

These local `oneios-tool image` commands take `--stage STAGE --out DIR`.
They **prepare files only**. The app separately applies the result.
Use an empty directory (it can be absent except for A56). A placed result
contains `kernel.kc.gpuaddon`, merged `owner-trust.json` and `manifest.json`
with updated trust size and hash. The sidecar itself stays outside the manifest.

| Command | Selection and failure behavior | Prefix |
| --- | --- | --- |
| `addon-merge [--replace]` | Copy the runtime archive if the set lacks one. Otherwise add missing members, accepting overlaps only for identical bytes and mode. `--replace` favors runtime contents, including whole bundles and camera when present. Wrong target fails. | `@@ADDON` |
| `sapd-place --kit KITDIR` | Use the image sidecar, else matching runtime add-on, else SAPD alone. Wrong-target runtime plug-ins are omitted. An unreadable, invalid or oversized base fails. Replace SAPD entries and `addons/libhakios-store.dylib` while preserving unrelated members. | `@@SAPD` |
| `a56-gpu-place` | Use `runtime.json` `metal_a56` bundles only on the matching hosted iOS 16.5 set (`iPhone10,3 20F66`). No matching target or bundles yields `none`. This says nothing about A-series iKernel support. | `@@A56GPU` |

The last line uses the command prefix then `placed: kernel.kc.gpuaddon SHA BYTES; owner-trust.json SHA; manifest.json SHA`,
`none: WHY` (both exit 0, no output for `none`) or `error: WHY` (1).
Usage returns 3, except A56 (2). Discard incomplete outputs on error.

[Local kit verification](../crates/oneios-sapd/src/lib.rs) requires signed
arm64/arm64e iOS `sapd-ios`, both daemons and seven libraries under `lib/`
(the five above plus `libhakios-{mescal,store}.dylib`). Supply signed
arm64e `oneios-init` and optionally `oneios-oslog`. Keep `CommerceKit`,
`CommerceCore`, `CoreFP` and `CoreFP.icxs` private under
`sapd-home/Library/Caches/ipatool/sap/apple-assets-v2/`. Assets stay in
the service tree. See [kit selection](corefp.md#placement-and-sapd).

### Prepare a local SAPD update

Use `oneios-tool image sapd-patch` only with a verified local kit
(`--sapd-dir DIR`, default `out/sapd`). **Specify an output.** The parser
accepts `SET` or `--set SET`, but [the writer](../crates/oneios-sapd/src/lib.rs)
ignores that path. With no output options, valid inputs can produce `staged`
and exit 0 without changing a file. Usage exits 2 and failure exits 1.
Back up each target. A later error can leave earlier writes in place.

| Target | What changes |
| --- | --- |
| `--no-launchd --addon OUT --merge EXISTING` | For existing Data, write the new [sidecar and CDHashes](#ngpuadd2-format) separately. Merge keeps unrelated services, Metal and camera. Omitting `--merge` starts without those members. Unlike `sapd-place`, this does not add a separate store library under `addons/`. |
| `--seed-tree DIR`, `--overlay DIR` | Write service files under `DIR/oneios` or `DIR/userland/sapd/oneios` respectively. These are tree edits. [Build the new seed](image.md#build-a-local-set) separately. |
| `--os-root DIR` | Edits `System/Library/xpc/launchd.plist` **in place** for matching store jobs on a writable OS tree. `--procs "LABEL ..."` selects jobs. Missing matches can succeed with a skip warning. `--no-launchd` suppresses this write. An active cache edit conflicts with `--addon`. |

For an add-on the signed manager defaults to `out/userland/helpers/oneios-init`.
`--service-manager FILE` selects another copy with optional adjacent `oneios-oslog`.
Use `--no-service-manager` only when retaining a manager already available.
`--store-conf 'K=V;K=V'` sets `store.conf` lines. `--disable-sapd` keeps the
payload without its service markers. The hosted add-on uses the enabled marker
and patch 0124 at exec. Check [service evidence and rollback](../../../docs/sapd.md)
after a separate deployment. File verification alone cannot establish service startup.

### Check release add-ons

`oneios-tool ios check-release-addons STAGE --source REPO` reads an unpacked
runtime. It checks 24A446 and 24B156 plus 24C69 when present, determining
the default from `kernel/xnu.macho.build.json`. Each must record current
patches 0118, 0124 and 0136–0139 once and provide one signed slice and one
matching CDHash entry per required compatibility member. Treat `SKIPPED`
as a failure. This validation neither installs SAPD nor includes private
Apple assets.

<a id="debug-the-tests-helpers"></a>

## Debug fixtures

Use `oneios-tool debug NAME --help` and disposable output paths.
[The testkit](../crates/oneios-testkit/src) generates stand-ins. A fixture
result cannot substantiate a device boot.

| Command | Purpose |
| --- | --- |
| `kcmap` | Independent collection reader. Use `members KC`, `forward KC KERNEL NAME...` or `own KC NAME...`. |
| `ksym-make-log KC KERNEL [--expect FILE]`, `ksym-compare` | Panic comparison with `--tool`, `--kc`, `--kernel`, `--log`, `--ref`, `--index` and optional `--expect`, `--dsym`, `--sample` (20,000) and `--symbolizer`. |
| `kernel-diff A B`, `stub-kc OUT GOOD BAD [NOTE]` | Classify kernel byte changes or generate a collection for stub checks. |
| `mkstream KIND [MIB DATA]`, `holes FILE [--map]` | Sparse fixtures (`runs`, `tail`, `zero`, `empty`, `lastbyte`, `dense`, `phone`). Report length, synced allocation and SEEK_DATA/SEEK_HOLE regions. |
| `mkapfs OUT NAME=FOLDER... [--stale-block0]`, `ioslog-filters TOOL SOURCE REF.csv WORK` | Multivolume images and independent decoder comparison |
| `mkapk OUT CERT.der [TEXT]`, `mktar OUT [--format FORMAT]` | Deterministic APK v2 fixture or pax (default)/GNU tar from stdin records for files, directories, symlinks and hard links |
| `sym-make-log DSC_DIR OUT [--slide HEX] [--stacks N] [--seed N]`, `sym-cases WORK LOG...` | Shared-cache traces and frozen address sets |
| `fixture NAME OUT` | `hosted-kernel`, `kdk-pkg`, `guest-bundle`, `guest-dylib`, `guest-execute` or `apple-dylib`. The last is a synthetic package rejection case. |

### Historical host comparisons

On Linux (2026-11-21), 96 signing checks, five helpers, 11 link reports
(0.3 s), four codesign forms and a 12,286,344-byte five-file Metal archive
matched reference behavior. The 24A446 cache yielded 4,723 stubs from
4,696 images in 4.5 s (previously ~6 minutes). 4,705 matched completely
and 18 differed only in nested re-exports. All exports matched with
`--a-listed`. The old metadata also listed 1,338,142 unexported Objective-C
names. Two linked samples bound identically. Tests included 705 SDK 26.5
stubs, DER, export tries, partial trees, bad bindings and mismatched hooks.
This comparison did not run on macOS.

Fixture sampling preserves CPython MT19937 choices through `rand_mt`.
The original comparisons covered 31,605 kernel addresses twice, ten stream
cases, six APFS cases, three APKs (eight timestamp bytes normalized to
1980-01-01), a 400-row CSV with multiline messages, 18 address sets and
16 tar archives. See [full toolchain and testkit results](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/tools/oneios-tool/commands/ios.md#L75-L133)
for individual timings, exceptions and counts.
