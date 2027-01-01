# Packages, archive inputs and image hooks

[CLI reference](../README.md) · [Image commands](image.md) · [Guest tools](ios.md)

Use `oneios-tool build package VERSION` for a distributable runtime. Keep Apple
inputs, derived images, [local add-ons](ios.md#boot-add-ons) with private files
and their archives in ignored storage. Never put them in Git or a release.
The [runtime build](../../../docs/build/runtime.md) takes a local staging path.
Building or checking that stage leaves the phone untouched.

Use `N.N.N` or `N.N.N-suffix` with Git, the Android NDK and `zstd` available.
[The package build](../../../docs/release-package.md) clears `.work-VERSION` in
`OUT_DIR` (default `out/release`) and can replace existing outputs. It writes
`oneios-runtime-VERSION-arm64.tar.zst` (`runtime.json` first, zstd level 19),
a separate manifest, `oneios-tool-VERSION-android-arm64` and checksums.

## Runtime package checks

Use a disposable stage. Prefix each command with `oneios-tool`.

| Command | Behavior |
|---|---|
| `package check STAGE` | Inspects paths, bytes and build records. It can pass before the runner is present. |
| `package manifest STAGE VERSION GIT_COMMIT GIT_DIRTY MIN_FORK PLACEHOLDER` | Repeats the check, changes each payload file to 0755 if any execute bit is set, otherwise 0644, and writes `STAGE/runtime.json` (0644). Requires executable `bin/xnuhost` and, if present, executable `bin/oneios-gunyah`. A failure can leave changed modes. |
| `package archive STAGE MEMBERS MTIME OUT.tar` | **Skips the stage check.** Supply a trusted list of relative paths, one regular file per nonblank line, and unsigned seconds since the epoch. The writer truncates the output before validating each member. Use a new path outside the stage. |

Success returns 0. A policy refusal prints `package: refused: ...` to stderr
and returns 3, including short Mach-O headers, invalid record types, nonregular
archive members or two names for the same hard-linked inode. Usage errors return 2.
Other failures return 1, including unreadable files and short reads
(`the file changed while it was read`). The Rust tar writer preserves list order
and modes, uses ustar with owner 0:0, no owner names and one mtime, and uses
GNU long names when needed.

### File policy

[The packer](../crates/oneios-package/src/pack.rs) checks the entire path list
first, sorting names and visiting a directory's files before its subdirectories.
It refuses links, special files and path segments outside
`[A-Za-z0-9_][A-Za-z0-9._+-]*`.

- Content detection covers thin and fat Mach-O (both widths and byte orders),
  Image4 DER sequences with `IM4P`, `IMG4`, `IM4M` or `IM4R` in the first 24 bytes,
  `AEA1`, UDIF `koly` at the start or 512 bytes from the end, `dyld`, and
  `NXSB` at offset 0 or 32. A kernel collection (`MH_FILESET`) always fails.
- The case-insensitive firmware name filters are `kernelcache*`, `*cryptex*`,
  `*.ipsw`, `*.dmg`, `*.aea`, `*.img`, `*.simg`, `*.erofs`, `*.im4p`, `*.img4`,
  `*.im4m`, `*.kc`, `*.trustcache`, `buildmanifest.plist`, `restore.plist`,
  `*.shsh*`, `dyld_shared_cache*`, `*.kext` and `*.dext`.

Only the following project artifacts can carry executable Mach-O code.
Check the build records before changing a path to resolve a refusal.

| Location | Requirements |
|---|---|
| Default kernel, normally `kernel/xnu.macho` | One thin little-endian 64-bit arm64 `MH_EXECUTE`. Adjacent `FILE.build.json` must specify `builder` = `oneios-kernel`, matching `sha256`, a nonempty `build_id`, JSON `false` for `kernelcache_kexts_added` and `prelinked`, and empty arrays for `apple_binary_inputs` and `restricted_sources`. |
| `kernel/BUILD/xnu.macho` | Requires the default. One kernel per profile. Its profile suffix must match the folder. |
| `lib/gunyah/kernel-seed/BUILD/xnu.macho` | Separate native seed with matching profile and a config object without `XNU_HOSTED=y`. It does not select the session kernel. |
| `lib/guest/` | Thin arm64 iOS `MH_DYLIB` or `MH_BUNDLE`, signed ad hoc with a nonempty identifier outside `com.apple.*`. Bundle CDHashes must match `files` in adjacent `NAME.build.json`. `NativeAdrenoMetal.bundle` needs `NativeAdrenoMetal` and `oneios-target` matching the record. `camera/H9ISP.mediacapture` needs that bundle. Extra `BUILD/` targets must match their folders and accompany the default. |
| `lib/guest/ikernel/24B156/` | Exact arm64e file types, identifiers and service markers. Requires `iDroidAudio.driver` with `Info.plist`, `ISP.mediacapture`, `idroid-dns` and `ikernel-gpsd` (explicit `com.apple.gpsd` exception). Optional helpers have a fixed allowlist. Face ID needs its UI library, daemon and software passcode library. The app includes 120/180 px icons, renamed from `-2x`/`-3x` to `@2x`/`@3x` on install. |
| `lib/guest-mac/` | Only complete, recognized macOS bundles and helpers. Check every arm64/arm64e slice for a macOS ad hoc signature. The full release check requires reims-graphics, iDroidAudio and DNS. Input helper is optional. |

### Runtime manifest

`runtime.json` uses two-space JSON, `format` 1, `name` = `oneios-runtime`,
`arch` = `arm64`, `session_abi` 1 and `image_formats` = `[1]`. It records version,
Git commit and dirty state, `min_oneos_fork`, `placeholder`, `xnuhost`, optional
`gunyah_runner` and each file's path, size, SHA-256 and mode except its own.
Only the argument `1` sets either boolean.

- Read `kernel` for the default and `kernels` for the default first and other
  builds. Entries give `path`, `build_id`, `sha256`, `xnu`, `profile` and
  `record`. Array entries also give `build`. Check the archive before assuming
  the [release layout](../../../docs/release-package.md#runtimejson). Since
  v0.1.73, 24B156 is the default. Additional 24A446 and 24C69 slots use build subdirectories.
- Optional `kbs` lists `lib/kb/BUILD/kb.json` records in build order. Each needs
  `kb` 2, matching `build`, nonempty `device`, a 64-character lowercase hex
  `kernelcache_sha256` and a nonempty `files` map with matching SHA-256s.
- `metal` and `camera` can be null. `metals` and `cameras` include extra targets.
  `metal_a56` describes the OneiOSRadeonMetal bundle and optional GL bundle.
  Packaging a GPU plug-in does not establish official device support.

## IPSW inputs

Start with `oneios-tool build fetch --list PROFILE` to check the
[profile](../../../docs/image-format.md#2-profile) against the IPSW.
For a [local build](../../../docs/build/image.md), `oneios-tool build fetch PROFILE`
locks `inputs/BUILD` (override with `--indir DIR`), retrieves the selected
members, decrypts AEA volumes one at a time and writes `SHA256SUMS`.
[This step](../crates/oneios-image/src/build_fetch.rs) can contact the key
service and cache keys in `.aea-keys`. It **removes each encrypted input**
after recording the plain file unless given `--keep-aea`.

- `--source FILE_OR_URL` overrides the IPSW. `--only ROLE,...` requires known
  roles and skips the full-fetch space check. Check free space before either
  mode. For missing AEA outputs, full fetch checks the profile's `need_gib`
  (default 30) when the filesystem reports it.
- `-j N` or `--connections N` accepts 1–128. The transfer layer caps parallel
  range requests at eight per member. The checksum list includes other
  regular files in the directory, excluding `inputs.json*`, names containing
  `.part`, the fetch lock and `SHA256SUMS` itself.

### Individual ZIP and image operations

A local ZIP/ZIP64 file or its HTTP(S) URL can serve as `SOURCE`. The reader
uses two ranges for the directory, then reads headers on demand. It ignores
`HTTP(S)_PROXY`. Each address gets up to 5 s to connect. A failed address family
moves to the end on later attempts.

| After `oneios-tool` | Result |
|---|---|
| `remotezip ls SOURCE [REGEX]` | Size, packed size, method, CRC-32 and name. |
| `remotezip cat SOURCE MEMBER` | Entire small member to stdout. `remotezip head SOURCE MEMBER BYTES` reads a prefix of a stored member only. |
| `remotezip get SOURCE OUTDIR [-j N] MEMBER[=NAME]...` | Use trusted, distinct output names (default basename). Each member uses up to eight parallel requests by default. Resume stored or deflated pieces from `.part` or `.deflate.part` and the matching `.state` file. Inflate locally and check CRC-32. |
| `image check-ipsw PROFILE [--source SOURCE]` | Compares product, version, build, Erase identity (board, chip, board ID, optional variant), ZIP directory and BuildManifest paths against the profile. |
| `image fetch PROFILE INDIR [-j N] [--only ROLE,...] [--source SOURCE]` | Checks all members before filtering downloads. Records sizes, CRC-32, SHA-256, SHA-384, pins and applicable BuildManifest digests in `inputs.json` after each role. A manifest digest need not equal the file SHA-384. A pin mismatch retains `NAME.bad`. |
| `image record-plain INDIR ROLE PLAIN` | Updates a fetched role. When the encrypted AEA or source UDIF is absent, fetch can reuse a local plain image by matching member, CRC and recorded plain **size**. Verify content separately. |
| `image aea-info FILE` | Inspect the AEA header. See [image processing](image.md) for the remaining steps. |

Malformed ZIPs, unknown fetched roles in `record-plain` and bad `remotezip`
arguments return 1. Use `oneios-tool --jobs N remotezip get ...` to set the default number
of parallel requests. See the [ZIP reader](../crates/oneios-image/src/remotezip.rs).

### Pack and verify a private image set

1. Run `oneios-tool image verify SETDIR` for full file and chunk checks.
2. Use `oneios-tool image pack SETDIR OUT.tar.zst` with a fresh output name.
   **Packing runs only the quick folder check.** It writes `manifest.json`
   first and files in manifest order, skipping absent mutable session config.
   The tar ends with two zero blocks. External `zstd -T0 -10 --long=27` writes
   `OUT.tar.zst.part`. The rename precedes writing `OUT.tar.zst.sha256`.
3. Run `oneios-tool image verify OUT.tar.zst`. It checks the sidecar if present,
   then streams the archive even with `--quick`. It refuses a misplaced manifest
   (reads up to 16 MiB), duplicate, missing, unlisted or changed payloads, an empty
   or broken tar and bad zstd. Mutable session config is exempt from content and
   presence checks. See [archive verification](../../../docs/image-format.md#verify-the-archive-and-folder).

### Serve local test files

`oneios-tool rangeserve DIR PORT` binds only `127.0.0.1` and handles HTTP/1.1
GET, HEAD and single ranges. Use a disposable directory without links. It excludes
hidden and nested names but follows symlinks to files. A suffix range on an empty
file returns 416. The ETag uses modification time and size.

Test interrupted [transfers](serve.md) with `--drop-every BYTES` (close after
0.5–1.5 times that many bytes), `--fail-first N` and `--fail-every N` (503),
`--rate BYTES` per second per connection, `--no-range` (200 with the whole
file), or `--etag TEXT` (`none` removes ETag and Last-Modified).

## Image tweaks

Operate on copies. `apply` changes Data in place, writes a manifest, boot
contract and reports to `OUT`, and sets ownership when run as root. Sealed mode
leaves the OS unchanged. `--layout rw` also writes the OS tree and defaults Data
to `ROOT/private/var`. The raw APFS input supports only sealed mode and defaults
to the first volume. Each file uses a `.part` and rename. Cancellation cleans
temporary files but leaves completed changes.

```text
oneios-tool image tweaks apply --root OS_TREE --data DATA --out OUT [--layout sealed|rw]
oneios-tool image tweaks apply --root-image os.img [--root-volume N|NAME] --data DATA --out OUT
oneios-tool image tweaks daemons [--group NAME] [--no-group NAME] [--keep LABEL] [--config DIR]
oneios-tool image tweaks cdhash FILE...
oneios-tool image tweaks boot-check --data DATA [--root OS_TREE] [--ignore-owner]
```

`daemons` shows policy. `apply` takes the same policy flags plus `--disable LABEL`
to force a job off. Later scalar options win. `cdhash` reports slices, page size,
ad hoc status, identifier, platform and minimum OS. `LC_BUILD_VERSION` takes
precedence over `LC_VERSION_MIN_IPHONEOS` in either order. `boot-check` reports
problems on stderr and exits 1. Use `--ignore-owner` only for a host copy.

| Other `apply` options | Effect |
|---|---|
| `--scale 3` (default), `--scale 2` | 480×1040 or 720×1560 points at full panel resolution. |
| `--build BUILD`, `--any-version` | Supply a missing build or allow another iOS version. |
| `--helpers DIR`, `--appos DIR`, `--camera-plugin DIR`, `--camera-most-compatible` | Supply signed helpers, extracted Cryptex1 AppOS and camera. Seed Most Compatible only without a saved choice. |
| `--metal-plugin BUNDLE`, `--metal-client NAME`, `--metal-plugin-unchecked` | Place signed Metal code, select clients (`'*'` for all), or explicitly allow missing `oneios-target`. |
| `--no-setup`, `--no-migration`, `--no-watchdogs`, `--no-awake`, `--no-coreanimation`, `--no-dictation` | Omit the corresponding preferences. Omitting dictation settings risks an offline keyboard loop. |
| `--lighter-visuals`, `--plain-keybag`, `--keep-recover-on-crash` | Reduce Motion and Transparency, use ios-sweet's `systembag.kb` only with a compatible kernel, or preserve jetsam RecoverOnCrash in rw mode. |

### Hook API 1

`oneios-tool image tweaks hook [--repo DIR] [--config DIR]` runs sealed
`apply`. Use [Hook API 1](../../../docs/image-format.md#hook-api-1) with
`ONEIOS_HOOK_API=1`, `ONEIOS_DATA`, `ONEIOS_OVERLAY` and `ONEIOS_OS_IMAGE`
or `ONEIOS_OS_ROOT`. It reads only the OS volume, with no mount or child process
for a raw image. It writes `overlay/userland`, appends path, UID, GID and mode
as TSV to `ONEIOS_OWNERS` and writes the `tweaks.info` JSON to `ONEIOS_INFO`
when supplied.

- `ONEIOS_DEVICE`, `ONEIOS_BUILD` and `ONEIOS_SCALE` select the target.
  `ONEIOS_ROOTTWEAK_ARGS` accepts extra shell-quoted words.
- `ONEIOS_HELPERS`, `ONEIOS_METAL_PLUGIN` and `ONEIOS_CAMERA_PLUGIN` override
  `--repo` defaults under `out/userland/` (`helpers`, `NativeAdrenoMetal.bundle`
  and `camera`). Config defaults to `userland/config` there or three embedded
  files without a checkout.
- For `iPhone18,2` the hook checks a supplied Metal bundle's target and record.
  The PC builder enforces availability separately. `ONEIOS_ALLOW_NO_METAL=1`
  selects deliberate CPU fallback. A phone build can take Metal later as a boot add-on.

[`oneios_tweaks::run_hook(&Hook)`](../crates/oneios-tweaks/src/hook.rs)
returns `anyhow::Result<HookDone>`. Other entry points are `apply(&Apply)`,
`bootcheck::check` and `macho::describe`. Wrong input yields `Refused`,
cancellation yields `job::Stop`. The CLI prefixes errors with
`oneios-tool image tweaks:` and returns 1 (usage 2). Plists retain binary
(`bplist00`) or XML form. The reader preserves key order so the first launchd
job wins. Writers sort keys, truncate XML dates to seconds and use compact or
two-space JSON.

### The comparison

These are Linux x86-64 host results from 2026. They exclude macOS, a tunnel,
packing the real 17 GB set and a rooted phone hook run.

- [Nov 13 package and input comparisons](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/tools/oneios-tool/commands/package.md#L57-L142) matched 91/91
  package fixtures (80 refusals, 11 accepted, including four historical tar
  comparisons and a 126-byte name) and 19/19 end-to-end cases. The expanded
  29-case suite needed the NDK and external license files. The Rust tar writer
  now produces different bytes. ZIP and image tests matched 25/25 fixtures,
  33 unit tests including eight archive refusals, 138 parity cases and 23 input
  tests. A 12.7 GB ZIP64 IPSW matched all 16 check lines, four small members,
  `inputs.json`, `kernelcache.macho` (`349c4692…`), DeviceTree and `SHA256SUMS`.
  Two failed IPv6 addresses accounted for 10 s (previously 12 s total).
  Range serving matched 31 requests plus two tests, excluding Server, Date and
  the 404 page.
- [Nov 21 hook comparisons and full hashes](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/tools/oneios-tool/commands/package.md#L199-L249) matched
  33 fixtures (eight refusals, five hook variants, 20F66, dates in 1601 and
  4001), 38 ported cases plus three unit tests, the `serve` hook with zero
  children after `bye`, and ten provenance records. On 24A446, Metal supplied
  two CDHashes with no helpers or camera. With 142 jobs disabled, the mount and
  raw OS produced the same overlay and 1,267,793,920-byte seed (`27ec4e10…`).
  Hook provenance alone changed the manifest (`b60fa9f8…` to `bdb1cca6…`).
  A 21-file repeat differed only in the recorded commit. Changing tar and plist
  writers gave a 1,265,063,424-byte seed (`5406d527…`) and tweaks manifest
  `deacce95…`.
