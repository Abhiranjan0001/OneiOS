# OneiOS image set (format 1)

<a id="the-oneios-image-set-format-1"></a>

Hosted XNU uses three read-only APFS volumes, a kernel collection, trust material, a
guest overlay and a Data seed. [Native iKernel](native-storage.md) uses a separate root.

## Choose the operation

> [!WARNING]
> Keep the installed `data.seed` and its manifest entry on a boot or component patch.
> With a different verified seed, [hosted patch 0004](../kernel/patches/oneios-hosted/0004-root-mount-launchd.patch)
> can erase the Data container and restart the guest. If the seed or build doesn't
> match, stop before switching. Preserve the original set and Data. Replacing an
> image, reseeding, restoring and changing engines require explicit authorization.

- For an existing phone, use [targeted updates and rollback](../CLAUDE.md#existing-phone-installations).
  A hosted kernel update needs the matching `kernel.kc` and `kernel.kc.hashes` pair.
- For a **new local set**, follow [image preparation](build/image.md) with a matching
  profile, kernel and plug-ins. [Verify](#verify-the-archive-and-folder) before any
  separately authorized deployment. Keep Apple inputs and derivatives in ignored
  `inputs/` and `out/`. Never commit or publish them.
- For format work, check [version rules](#version-rules) and [host tests](#9-tests).

## 1. What is in a set

Paths are relative to `out/image/<build>/`, the archive root or `/data/local/tmp/oneios/image/`.

| Path | Contents and format |
| --- | --- |
| `manifest.json` | [Format, identity, sizes and SHA-256s](#3-manifestjson) |
| `os.img` | `OS`, raw APFS. The kernel profile pins the root volume UUID. |
| `systemos.img` | `Cryptex1,SystemOS`, raw APFS. Includes dyld shared cache, `/System/Cryptexes/OS`. |
| `app.img` | `Cryptex1,AppOS`, raw APFS. Includes Safari services, `/System/Cryptexes/App`. |
| `trust/{static,system,app}.trustcache` | IM4P payloads for `StaticTrustCache`, `Cryptex1,SystemTrustCache` and `Cryptex1,AppTrustCache` |
| `trust/{os,system,app}.root_hash` | Original volume root hashes |
| `kernel.kc` | OneiOS XNU [prelinked with Apple kexts](../kernel/prelink/README.md) |
| `NAME.hashes` | One [chunk list](#chunk-layout) per read-only image and kernel collection |
| `data.seed` | [Initial Data contents](#5-data-seed-dataseed), separate from writable `data/data.img` |
| `overlay/` | [Hook output](#6-the-userland-hook), including owner trust and service files |

<a id="the-read-only-images-raw-apfs-unchanged"></a>

### Read-only APFS images

The UniXNU layout keeps the container at offset 0 (`NXSB` magic at byte 32), without
a partition table or UDIF wrapper. Apple's APFS kext mounts the original bytes after
AEA decoding or UDIF extraction. This preserves seals, trust caches, arm64e binaries
and the shared cache. S24 Ultra supports PAC. The builder rejects non-APFS results.

| [Measured 24A446 images](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/image-format.md#the-read-only-images-raw-apfs-unchanged) | Bytes | SHA-256 prefix |
| --- | ---: | --- |
| OS | 10,359,930,880 | `bba6accc` |
| SystemOS | 6,157,238,272 | `a41d72a6` |
| AppOS (`AppCryptex`, `27C33F9D-750F-4413-8E83-25E83EA25A6F`) | 16,777,216 | `37f1a44e` |

Linux and macOS agreed on all three hashes (November 2026). For the
[Galaxy A56 profile](../profiles/ios-16.5-a56.toml), iPhone X 20F66 supplies all
volumes while `kernel.kc` uses 24A446 kexts. `096-04088-077.dmg` (4,728,546,953 bytes)
is six-partition GPT in UDIF. Its Apple_APFS partition spans 10,993,664 sectors in
3,628 stored, LZFSE or ignored chunks. `image udif-raw` checks CRC-32 `3abcd8a4` and
yields 5,628,755,968 bytes (`9f430a58`), unsealed system volume `SydneyF20F66.D22D221OS`.
SystemOS (2,726,297,600 bytes) and AppOS (10,485,760 bytes) are already raw.

## 2. Profile

[The schema](../tools/oneios-tool/crates/oneios-image/src/profile.rs) pins one restore
archive and maps selected ZIP members to inputs. See the
[complete member lists and sizes](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/image-format.md#2-profile) and authoritative TOML files.

| Table | Fields |
| --- | --- |
| Top level | `schema = 1` |
| `[os]` | `name`, `version`, `build`, `device`, `board`, `chip_id`, `board_id`, `arch` |
| `[ipsw]` | `url`, `size`, whole-file `sha256`, `metadata`, BuildManifest `variant`, `need_gib` |
| `[[member]]` | `role`, `component`, `path`, `size`, `crc32` and applicable pins below |
| `[image]` | `format = 1`, `id`, `stage`, `archive`, `chunk`, `seed`, `kernel` |
| `[image.files]` | `os`, `systemos`, `app`, `trust-*` and `roothash-*` roles mapped to set paths |
| `[data]` | `volume_uuid`, `volume_name`, `store_gib`, `source`, `epoch` |

Fetch checks ZIP sizes and CRC-32. Ordinary components carry Apple's BuildManifest
`sha384`. `buildmanifest` and `restore` use SHA-256. The `kernelcache` and `devicetree`
roles feed the [kernel build](build/kernel.md) where present.

- `udif = true` pins the DMG via `sha384` and raw APFS via `plain_sha256`. The builder
  records `<member>.raw` in `inputs.json`, removes the converted DMG and can reuse
  the recorded image. The manifest source includes `"converted": "udif"`.
- `aea = true` distinguishes `buildmanifest_digest`, encrypted `sha256` and
  `plain_sha256`. The decoder authenticates header, cluster, segment and padding data
  using the archive key from Apple's service. Check available pins against
  `inputs/<build>/inputs.json`. Never infer a plain hash from the archive hash.

| iPhone18,2 profile | Selected / total GiB | Pin status |
| --- | ---: | --- |
| [27.0.1 (24A446)](../profiles/ios-27.0.1-iPhone18,2.toml) | 10.59 / 11.84 | Both AEA members and plain images pinned. Two decoders agreed. |
| [27.2.1 (24B156)](../profiles/ios-27.2.1-iPhone18,2.toml) | 10.91 / 12.25 | Default for `build all`. SystemOS has both SHA-256s. OS has the BuildManifest digest only. |
| [27.3 (24C69)](../profiles/ios-27.3-iPhone18,2.toml) | 11.09 / 12.46 | Both encrypted members pinned. Neither plain image has a SHA-256 pin. |

### iOS 27.3 firmware inputs for iPhone18,2

`oneios-tool build fetch 'profiles/ios-27.3-iPhone18,2.toml' --list` compares metadata
without fetching the images. On 2026-12-16 all 13 members matched V54AP's
`Customer Erase Install (IPSW)` identity. Host checks covered both plists, the device
tree (also pinned for the extracted root), three trust caches and three root hashes.
The [S24 Ultra full upgrade](native-storage.md#staged-native-273-upgrade) booted.
The incremental updater stopped at the installed-system check.

## 3. `manifest.json`

The [writer and verifier](../tools/oneios-tool/crates/oneios-image/src/manifest.rs)
use UTF-8 JSON, two-space indentation, no build time and `files` sorted by `path`.
Preserve separate `path`, `size` and `sha256` lines for older `manifest_rekernel` readers.
Verification compares values. See a [worked example with illustrative sizes](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/image-format.md#3-manifestjson).

| Fields | Meaning |
| --- | --- |
| `format`, `name` | Integer `1` and `oneios-image` |
| `id`, `os`, `version`, `build`, `device`, `board`, `arch`, `chip_id`, `board_id` | Set and guest identity. The verifier requires string `version`, `build` and `device`. |
| `profile`, `source` | Profile `name`, `file`, `sha256` and source `ipsw_url`, `ipsw_size`, `ipsw_sha256` |
| `stage`, `chunk` | Target directory and chunk size in bytes |
| `data` | `seed`, uppercase `volume_uuid`, `volume_name`, `case_sensitive: true`, `store_gib` |
| `kernel`, `tweaks` | Kernel path and hook record. Absent components use `null`. A `--no-kernel` set cannot boot hosted XNU. |
| `files` | Nonempty array of unique relative paths with nonnegative byte `size` and 64-hex-digit `sha256` |

Only regular files qualify. Each slash-separated path segment matches
`[A-Za-z0-9_][A-Za-z0-9._+-]*`. [xnuhost](../runtime/xnuhost/src/imageset.rs) accepts
up to 64 files, 383 bytes per path and a 4 MiB manifest. Earlier 95-byte paths caused
`manifest.json: a file's path` on S24 Ultra with 98–99 byte SAPD paths despite host verification.

| File `role` | `format` | Fields to check |
| --- | --- | --- |
| `os`, `systemos`, `app` | `apfs-raw` | `read_only: true`, `hashes` (for example, `os.img.hashes`) and `apfs` |
| `kernel` | `kernel-collection` | `read_only: true` and `hashes`, normally `kernel.kc.hashes` |
| `hashes` | `oneios-hash-list-1` | Separate entry for each referenced list. The writer rejects unreferenced lists. |
| `trust-*`, `roothash-*` | `img4-payload`, `root-hash` respectively | Firmware provenance in `source` |
| `data-seed` | `tar` or `apfs-raw` | Tar root, entries, added and changed counts or `apfs` metadata |
| `overlay` | Omitted | Files under `overlay/` |

Firmware `source` gives `component`, `member`, `decrypted` and optional `converted`.
`apfs` includes container offset, block size/count, UUID and volume names, UUIDs,
roles, case sensitivity and seal flags.

Omit `manifest.json` itself and image-root `xnuhost.conf`. Record
`overlay/userland/xnuhost.conf` if present for OneOS ≤0.5.104
([#109](https://github.com/akshaynexus/OneiOS/issues/109)). Image verification
exempts both mutable files and packing tolerates a removed legacy file. Use
`config/xnuhost.conf` outside the image for settings. Root's stage lists are separate.

### Version rules

`runtime.json.image_formats` must include the set format. Reject unknown names and
unsupported versions. Ignore additive keys. Increment `format` for incompatible
on-disk changes, changed key meanings or required file changes. A different guest
build or target uses its own identity under the same format. Profile `schema` evolves separately.

<a id="chunk-layout"></a>

## 4. Chunk hash list (`NAME.hashes`, `oneios-hash-list-1`)

[The writer](../tools/oneios-tool/crates/oneios-image/src/hashes.rs) uses little-endian
integers. The manifest records each list's SHA-256. xnuhost checks volume chunks
on demand, avoiding a full image read at every boot.

```text
offset  size  field
0       8     magic "OIHL1\0\0\0"
8       4     chunk size in bytes, little endian (the manifest's "chunk": 1048576)
12      4     hash algorithm: 1 = SHA-256
16      8     size of NAME in bytes
24      8     number of chunks = ceil(size / chunk)
32      32*n  SHA-256 of chunk 0, 1, ...; the last chunk is the file's remaining bytes, not padded
```

<a id="5-data-seed"></a>

## 5. Data seed (`data.seed`)

### Default tar seed

The [seed writer](../tools/oneios-tool/crates/oneios-image/src/seed.rs) starts with the
OS volume's `/private/var`, applies the hook and archives the result as the root of Data.
The same inputs and hook produce the same bytes.

- Sort relative UTF-8 paths by byte value without `./`. Allow only directories, files and
  symlinks. Copy hard-linked content separately. Use ustar headers, GNU `././@LongLink`
  types `L` and `K` for long names and targets, and two trailing zero blocks.
- Preserve numeric UID/GID, mode and unchanged mtime. Leave user/group names empty.
  Additions inherit parent ownership and creation mode unless `ONEIOS_OWNERS` overrides.
  Added or rewritten entries take `[data] epoch`.
- Use pax `LIBARCHIVE.xattr.<URL-encoded name>` with base64 values. Omit
  `com.apple.decmpfs`, `com.apple.ResourceFork` and `com.apple.fs.symlink` because
  the archive holds plain content and link targets.

On first start [xnuhost](../runtime/xnuhost/src/blk.rs) creates a sparse store under
a temporary name and renames it after sync. Its default is **32 GiB**, even when the
manifest records `store_gib: 16`. For a raw seed, capacity is at least the seed size.

[Patch 0004](../kernel/patches/oneios-hosted/0004-root-mount-launchd.patch) finds Data
by disk role. A blank store runs the guest's `newfs_apfs -e -x -v` without forcing a
UUID. Exit 64 retries without `-x` for 20F66. Hosted XNU unpacks the tar before launchd
using [oneios-seed](../userland/helpers/oneios-seed.c) conventions. It rejects absolute
paths, `..`, traversal through a symlink, devices and hard links. It hashes the full
stream against the seed disk's `oneios,sha256` and writes `.oneios-seed` last.

An incomplete extraction lacks the marker and can retry. A matching marker preserves
Data. A verified mismatch logs `the volume holds another seed`, clears the container
header and requests restart (exit 3). [Prevent seed mismatches](#choose-the-operation)
before boot. Never use a changed seed to diagnose a boot failure.

### Optional raw APFS seed

`--seed apfs` requires macOS and root. [The builder](../tools/oneios-tool/crates/oneios-imagebuild/src/host.rs)
creates a sparse file, attaches it with `hdiutil`, formats with `newfs_apfs -e -x -U`
and the profile UUID, restores numeric owners, detaches and checks `NXSB`.
`SEED_MIB` overrides the default of about 1.5× tar size, with a 256 MiB minimum.
xnuhost copies nonzero blocks into a new store. Linux preflight rejection is covered.
macOS creation and startup remain unverified.

## 6. The userland hook

[The builder](../tools/oneios-tool/crates/oneios-imagebuild/src/lib.rs) calls
`oneios_tweaks::run_hook` once after copying Data and before packing it.
`--no-hook` and `--no-tweaks` skip this step. `--hook FILE` selects an external
executable. A nonzero exit stops the build. The system volumes stay read-only.
Use the [guest policy guide](guest-layout.md) for individual changes.

### Hook API 1

| Variable | Contract |
| --- | --- |
| `ONEIOS_HOOK_API` | `1` |
| `ONEIOS_PROFILE`, `ONEIOS_BUILD`, `ONEIOS_VERSION`, `ONEIOS_DEVICE`, `ONEIOS_BOARD` | Profile path and identity |
| `ONEIOS_INPUTS` | Input directory, typically `inputs/<build>/` |
| `ONEIOS_OS_ROOT`, `ONEIOS_SYSTEMOS_ROOT`, `ONEIOS_APP_ROOT` | Read-only roots for an external hook |
| `ONEIOS_DATA` | Writable copy of `/private/var` |
| `ONEIOS_OVERLAY` | Initially empty, becomes `overlay/` |
| `ONEIOS_OWNERS` | Append tab-separated `PATH UID GID MODE [R]` relative to Data. Mode is octal or `-`. `R` applies recursively. |
| `ONEIOS_INFO` | Write one JSON value for `tweaks.info` |
| `ONEIOS_EPOCH`, `ONEIOS_DATA_UUID` | Profile `[data]` values |

Use owner rules instead of `chown` in unprivileged builds. The Rust hook also accepts
`ONEIOS_OS_IMAGE` for direct APFS reads. The manifest records `hook`, `hook_sha256`
(tool binary for the built-in hook), `info` and, with Git metadata, `commit` and
`dirty` for `userland/` and the applicable `oneios-tweaks` sources.

### The Metal plug-in of an image made on the phone

For iPhone18,2, a repository build with the built-in hook requires a matching
`NativeAdrenoMetal.bundle`. Check both `oneios-target` (`<device> <build>`) and
`NativeAdrenoMetal.build.json`. `ONEIOS_ALLOW_NO_METAL=1` is an explicit CPU-only
build option. Keep shipping capabilities and installed settings intact.

On the phone, `serve` handles `make-image`. The `Metal plug-in:` line and `ok.metal`
identify the selection. [Runtime metadata](../oneos/staging.md) supplies defaults.

1. Honor supplied `metal_plugin`, `camera_plugin`, `xnu` and `kb`. The hook checks
   the supplied Metal target. A prebuilt `kc` bypasses prelink. It conflicts with `no_kernel`.
2. Otherwise try `lib/guest/` before `lib/guest/<build>/`, matching the target and
   associated `camera/H9ISP.mediacapture` via `metal`/`metals` and `camera`/`cameras`.
   Absent, incompatible or excluded runtime plug-ins (`runtime_plugins: false`)
   can leave hosted images on CPU composition. The phone cannot compile a replacement.
3. For prelink, [`serve make-image`](../tools/oneios-tool/crates/oneios-serve/src/cmds.rs)
   selects a matching alternate `kernels` entry or the default `kernel`. Confirm its
   profile before use. Hosted 20F66 deliberately uses 24A446's kernel and records.
4. Resolve pairing files from `runtime.json` at `kbs[build].path` relative to
   `runtime/`, then `runtime/lib/kb/<build>/`. Older stages fall back to `kb/` for
   the default or `kb-<build>/` for an alternate. These writable directories can
   also hold `kernelcache.macho` separately from the read-only runtime.

For a pairing error, compare `kbs[build]` (`path`, `build`, `device` and
`kernelcache_sha256`) with `kb.json` in that directory. The [packager](../tools/oneios-tool/crates/oneios-package/src/pack.rs)
requires format 2, a matching build and a nonempty `files` map. It verifies
each listed SHA-256 before including the records.

The hook seeds `/private/var/oneios/addons/{Extensions,MediaCapture}`
and lists CDHashes in `overlay/userland/owner-trust.json`.

### Boot add-ons and local kits

The unlisted `kernel.kc.gpuaddon` sidecar takes precedence. Otherwise xnuhost can
load a matching runtime `kernel/<build>/gpuaddon` or `kernel/gpuaddon` with its
`.cdhashes` for that boot, leaving the image intact ([#86](https://github.com/akshaynexus/OneiOS/issues/86)).
For a requested single add-on update, [save the sidecar and owner trust](../CLAUDE.md#existing-phone-installations).

`oneios-tool image addon-merge --stage STAGE --out DIR` writes only to a new or empty
directory. [The merger](../tools/oneios-tool/crates/oneios-imagebuild/src/addonmerge.rs)
preserves sidecar order, adds missing members, deduplicates sorted CDHashes, retains
other trust keys and updates the trust file's manifest size and hash. It rejects wrong
builds, add-ons over 64 MiB and differing members. Explicit `--replace` gives runtime
replacements precedence and can replace the whole camera subtree.

With `--repo`, `--patch-fairplay` and `--patch-sapd` default on. Supply local
`inputs/corefp` or `out/corefp` (`COREFP_SRC` overrides) and `out/sapd`, or select
kit paths explicitly. `--no-fairplay` and `--no-sapd` omit their respective kits.
[CoreFP](corefp.md) files go under `overlay/userland/corefp` and the Data tree's
`oneios/corefp`. [SAPD](sapd.md) has separate service and trust requirements.
Hosted 0118 defaults on in source (`oneios-fairplay=0` disables it). Package presence
and service startup do not prove [protected playback](guest-store.md).

### Is it applied? (`image patches`)

`oneios-tool image patches --stage DIR` reads a local stage without network or writes.
[The scan](../tools/oneios-tool/crates/oneios-imagebuild/src/patches.rs) checks kernel
option strings, selected add-on, shim trust, SAPD source, service files, assets,
CoreFP manifest entries, configuration overrides and latest boot evidence
(`oneios-fairplay:`, `oneios-service-addon:`, `OneiOS sapd-inject:`).

```text
@@PATCH <id> <applied|missing|unknown> <detail>
@@PATCHES done: N items, A applied, M missing, U unknown
```

Exit 0 means a report was produced. `@@PATCHES error: WHY` with exit 1 indicates
an unreadable stage. Exit 3 indicates bad arguments.

<a id="7-the-archive-and-how-the-oneos-fork-verifies-and-stages-it"></a>

## 7. Archive and verification

[The packer](../tools/oneios-tool/crates/oneios-image/src/archive.rs) writes
`<archive>.tar.zst` plus a sibling `.sha256` with one `sha256sum` line. The zstd window
is 2²⁷ bytes (reader limit 2³¹). Ustar uses base-256 sizes beyond 8 GiB, UID/GID and
mtime zero, 0644 files and 0755 directories. `manifest.json` comes first, then files
in manifest order with parent directories before children.

### Verify the archive and folder

Use an existing local set and its corresponding archive. Install `zstd` for archive checks.

1. Run `oneios-tool image verify out/image/OneiOS_iOS27.2.1_24B156_iPhone18-2.tar.zst`
   for a packed 24B156 set. The verifier checks the side hash if present, streams the
   tar, validates paths and manifest, and rejects missing, duplicate, extra or mismatched
   files subject to the session-config exception. This does not read inside the APFS volumes.
2. Run `oneios-tool image verify out/image/24B156` against the unpacked set. Full
   verification checks file and chunk hashes and reads compressed files as iOS does.
   `--quick` skips content validation. Stop on any error and keep the last verified set.
3. For an authorized import, [the staging contract](../oneos/staging.md#2-image-set-image-build)
   requires root verification and separate `image.sha256` (`SHA256  PATH`) and
   `image.ids` (`DEV:INODE:SIZE:MTIME PATH`). These can cover unlisted sidecars.
   The generic folder verifier expects manifest contents. The A56 builder adds its
   GPU sidecar after verification.

[Issue #73](https://github.com/akshaynexus/OneiOS/issues/73) showed why hashes alone
are insufficient. iOS rejected `dyld` on a rewritten A56 image. The original 20F66
volumes passed for 165,519 OS, 1,277 SystemOS and 608 AppOS compressed files.
A Linux 24A446 verification took 6 s.

<a id="8-building-tools-and-what-needs-macos"></a>

## 8. Build constraints and APFS reads

For `oneios-tool build image PROFILE --repo .`, check the profile's `need_gib` on
the target volume (32 GiB for 24B156). Allow about 17 GiB for the set and as much
again for an archive. Same-volume hard links reduce copying. Supply an absent or
empty output directory. The builder works in `out/image/.<build>.work/build/` by
default, verifies the set before placement, then packs and verifies if given `--pack`.

The default tar build runs unprivileged on Linux and macOS without mounting images.
For an external hook, supply readable roots with `--os-root`, `--systemos-root` and
`--app-root`. Otherwise Linux uses read-only `apfs-fuse`, macOS uses
`hdiutil attach -readonly -owners off`. On macOS the builder restores ownership from
APFS records and rejects missing or extra entries and type, mode or xattr-name
differences. Inspect them with `oneios-tool image apfs-owners IMAGE [DIR]`.

[Cross-host comparisons](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/image-format.md#8-building-tools-and-what-needs-macos) found matching
metadata for all 20,799 source entries (19,988 mobile, 770 root) on 24A446.
The 20,847-entry seeds differed in two host-built plug-ins. A separate writer
comparison matched all 20,851 entries and three re-encoded plist values despite
different tar bytes (`27ec4e10…`, 1,267,793,920 bytes vs `5406d527…`, 1,265,063,424).
Equivalent trees can have different seed hashes.

### Reading a used Data store

Use `oneios-tool image apfs-checkpoints IMAGE` on an existing offline copy.
A session can end without a clean unmount. In a 2026-11-13 host capture,
block 0 still referenced transaction 14 and its object map had become an extent
reference node. Of 94 checkpoints (transactions 105–198, 188 descriptor blocks),
only the newest ten passed. A torn latest transaction also requires fallback.

Following Apple's *Apple File System Reference*, [the reader](../tools/oneios-tool/crates/oneios-image/src/apfs/check.rs)
uses `nx_xp_desc_base` and `nx_xp_desc_blocks` from block 0 and tries candidates by
descending transaction. Unlike stopping at the first valid superblock checksum, it
checks the structures below it.

- Bound each block by file length and container size. Verify Fletcher-64, object type,
  physical address or virtual ID, container ID 1 and `o_xid` ≤ checkpoint transaction.
- Match container UUID and the final superblock position using `nx_xp_desc_index`
  and `nx_xp_desc_len` modulo the area size. The preceding checkpoint map must end
  with `CHECKPOINT_MAP_LAST`. For `OMAP_MANUALLY_MANAGED` use the older checkpoint's
  own map to recover an earlier volume state.
- Check root flags, decreasing levels, table, key and value boundaries. Sealed
  `BTNODE_NOHEADER` nodes have 32 leading zero bytes. Check shape only. Child IDs
  are relative to the root (1158 + n on 24A446).

These checks exclude file contents, ephemeral objects and sealed node hashes.
Only roots of extent reference and snapshot metadata trees are checked.

### Experimental native VM

The image builder defaults to `--vm-backend xnuhost`. For a separately requested
[EL1 VM](gunyah.md), `auto`, `kvm` and `gunyah` write `vm-backend` and
`hw-backend=auto` to the legacy overlay config. These require a native
`oneios_defconfig` kernel. Host validation checks `xnu.macho.build.json` and
kernel build records and rejects `oneios_hosted_defconfig` unless
`--allow-hosted-kernel` is explicitly used for testing. KVM and `bin/oneios-gunyah`
have host evidence only. The S25 `SM-S931B` Gunyah boot used crosvm and 24A446.

## 9. Tests

From the repository root, use generated fixtures for the image, hook and VM checks.

```sh
cargo test --release --manifest-path tools/oneios-tool/Cargo.toml \
  -p oneios-image -p oneios-imagebuild -p oneios-tweaks
bash scripts/image/test-vm-backend.sh
```

These cover manifest and archive tampering, APFS resource maps and chunk tables,
UDIF extraction, hook roots, VM guards, packing and verification. They need no
Apple inputs and provide no device validation.
