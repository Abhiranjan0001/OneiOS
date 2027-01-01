# Firmware preparation port

[oneios-fwprep](../../tools/oneios-tool/crates/oneios-fwprep/src/lib.rs)
ports iDroid `tools/fwprep` at `1a7bdada` (GPL-3.0-or-later).
`oneios-tool build ikernel fwprep` builds `host/fwprep` and Android
`bin/fwprep`. `--fwprep-ref` selects the Go comparison build.
The hidden `oneios-tool fwprep` command calls the Rust library directly.

For offline edits, `DIR` means a stopped, backed-up guest root. Run only
the operation required. Restore the matching backup if verification fails.
Keep Apple files and private fixtures out of Git and release packages.

## Module map

| Go source or API | Rust module and contract |
|---|---|
| `main.go`, flag and plist helpers | `lib.rs` exposes `USAGE`, `dispatch`, `run` and `main_args` (success 0, runtime error 1, usage 2). `flags.rs` provides `FlagSet`, `plistx.rs` handles binary/XML, `util.rs` supplies `Error`, `Result`, `TICK_INTERVAL` and atomic I/O. |
| `io.ReaderAt`, local firmware | `readat.rs` exposes `ReadAt`, `Section` and `ReadAtStream`. `localfd::receive_firmware_fd` accepts one private SCM_RIGHTS fd, rejects invalid messages and closes extras. |
| IPSW, image and install | `localipsw` exposes `open_local_ipsw`, `parse_local_ipsw`, `IpswMember` and `LocalIpsw::{section,tree}` with ZIP64 and CRC checks. `image.rs` handles APFS and `install.rs` prepares the root. |
| AEA | `aea/` exposes `Metadata`, `read_metadata`, `info`, `fetch_fcs_key`, `FcsDial`, `DEFAULT_DIAL`, `decrypt`, `decrypt_file`, `Reader` and `Compression`. Parallel clusters verify padding and SHA-256/Murmur64 checksums. Concurrent readers share a single-flight LRU. |
| `identity.go`, `registry.go`, `registry_migrate.go` | Same-named Rust modules implement `IDENTITY_FILE`, `PHONE_MODEL`, `panel_for_model`, `write_identity` via `DtNode::prop`, ordered OSSerializeBinary values, DeviceTree and service migration. |
| Cache and root policy | `cache.rs` patches dyld. `camera.rs` and `camera_inventory.rs` handle V54 capabilities. `data`, `launchd`, `locale`, `wifi`, `macnet` and `macos` maintain platform state. |

## Image read boundaries

Rust reads unsigned offsets directly from IPSW members and APFS
([iDroid #3717](https://github.com/tiann/iDroid/commit/980edf9b), [#3718](https://github.com/tiann/iDroid/commit/49169967)). Check translated section ends, local headers,
directory entries and descriptors against the archive even when the
backing reader is larger. Reject an empty transfer buffer or out-of-bounds
extent before streaming that extent. Bound [v5 slide chains](https://github.com/tiann/iDroid/commit/e3042914) to the
source mapping and declared page table. Reject [truncated final property padding](https://github.com/tiann/iDroid/commit/ed5890e1)
even for DeviceTree placeholders.

Support LZFSE, LZVN, LZBITMAP, LZMA and ZLIB. APFS decmpfs uses `lzvn-core`
to accept Mac trailing chunk padding. The Mac watermark uses JPEG support
in the image crate.

## Registry refresh

`oneios-tool fwprep registry -root DIR` validates the registry independently
of its stamp. A successful [registry refresh](https://github.com/tiann/iDroid/commit/0800a4db) clears stale MobileGestalt
files under mobile and SystemGroup. Skip linked directories, links and
non-files. For valid phone 8, tablet 2 and watch 3.2 inputs, preserve the
customized registry byte-for-byte and advance to 9, 3 and 3.3 respectively.
Older roots need a retained or supplied DeviceTree or supported legacy
migration. Restore only mode and ownership metadata for HFS. There is no
FinderInfo cleanup counterpart.

## Wi-Fi service removal

`oneios-tool fwprep wifi -root DIR -remove` clears `dev.idroid.en0`, links
and duplicate IPv4 service-order entries across active and inactive
locations. Repeat to repair dangling links. Omit `-remove` to register
only in the current location. An invalid current location leaves the file
unchanged. Preserve known networks, VPN and proxy settings ([iDroid #4702](https://github.com/tiann/iDroid/commit/ccd79e434c43a9056b8d097ca1eae6444a806856)).

## GB locale on the iPhone 14 profile

[The legacy profile change](https://github.com/tiann/iDroid/commit/e59c2cf3) maps only iPhone14,7 MPUX3 `CH/A` and
`A2649` to `B/A` and `A2882` for GB. Record ownership before invalidating
MobileGestalt and atomically replacing the registry. Recheck after rebuild
and undo only owned changes on leaving GB. Preserve existing UK and
custom identities, partial locale changes and V54 settings.

## Retired boot directories

[The boot cleanup](https://github.com/tiann/iDroid/commit/674774ac) reclaims already replaced trees because the guest
cleaner may never run. Data and job preparation on iOS and Mac leave
`private/var/dirs_cleaner`, `private/var/mobile/dirs_cleaner` and live
trees intact. Validate each component and unlink child links without
following them. Cleanup failure never blocks boot or recovery.

Local V54 preparation also cleans a valid idle default root with current
payload. Check-only skips cleanup.

## Screen service repair

`oneios-tool fwprep job -root DIR` refreshes launchd jobs. The iPhone v31
repair for [mirroring](https://github.com/tiann/iDroid/commit/2ec513e1) and [recording](https://github.com/tiann/iDroid/commit/2b1227b2) remains in
[the v35 policy](../../tools/oneios-tool/crates/oneios-fwprep/src/launchd.rs).
Restore missing airplayd, avconferenced and replayd listeners on demand
from `System/Library/xpc/launchd.plist.orig`. Keep existing jobs, explicit
disables and unrelated customizations. Watch and Mac policies differ.
On device, check receiver discovery and ReplayKit launch separately.

## ReplayKit recording on updated roots

[ReplayKit's AVC default](https://github.com/tiann/iDroid/commit/2b1227b2) applies only when `recordingHEVC` is absent.
Rust Data and job preparation, V54 installation and verified private
migration copies seed it. Watch and Mac jobs skip it. Atomic writes retain
format, mode and Darwin metadata. Skip broken or redirected domains.
`oneios-tool phone ikernel sync-v54` checks the source hash again before
replacement and never overwrites a concurrently created choice.

With matching guest and GPU builds, verify SDR playback in Photos, both
planes, a decodable AVC keyframe and no first-sample `-11834` failure.

## Mac Shortcuts

Pair the [profile vault check](../../runtime/ikernel/PORTING.md#mac-profile-vaults)
with job refresh ([iDroid #3992](https://github.com/tiann/iDroid/commit/eb82bd14)). Since `mac-4`, retain
`com.apple.siriactionsd` and `com.apple.linkd` on demand. From `mac-3`,
restore missing entries from `launchd.plist.orig` and `LaunchAgents.orig`,
preserving installed definitions and disables. Restore missing originals
from backup first. The current `mac-16` pruning stamp is independent of
registry version.

## Mac desktop preferences

For new darwin users, [Finder starts at home](https://github.com/tiann/iDroid/commit/e83dd30f) to avoid a pruned
Spotlight service blocking Recents. The second [Dock tile opens Safari](https://github.com/tiann/iDroid/commit/67cf53fa)
from App Cryptex. Existing files win. Data and job refreshes
[keep a wallpaper tap from hiding windows](https://github.com/tiann/iDroid/commit/3c4d2ff8) unless configured. Preserve
WindowManager format, mode, guest ownership and unrelated keys. Skip
links and broken plists.

After patching `System/Library/dyld`, hard-link `dyld_shared_cache_arm64e*`
into `System/Library/Caches/com.apple.dyld` in the same OS cryptex.
iKernel checks there first. Android denies sealed-tree symlinks and hard
links avoid copying cache shards.

## Mac volume identifiers

[The Mac UUID format](https://github.com/tiann/iDroid/commit/d554c754) retains the 32-bit device-name hash in 36 characters.
Replace only generated mac-2/mac-3 values with overlong first fields.
[Synthesized disks](https://github.com/tiann/iDroid/commit/943a307c) map System, Data and Preboot to `disk1s1`–`disk1s3`
and Hardware to `disk2s3`. Match IOKit names and capacity to native mounts.
[The Rust kernel](../../runtime/ikernel/PORTING.md#registry-backed-boot-uuid) returns the System ID.

The [macOS installer update](https://github.com/tiann/iDroid/commit/ec4fc133) migrates mac-2 through mac-7 to mac-8.
Derive a missing System/Data group UUID from the installed System ID.
Remove only the generated unmounted update snapshot. Keep volume IDs,
custom properties and trackpad resolution. The [internal trackpad](https://github.com/tiann/iDroid/commit/de8ad7a6) gains
relative axes, five buttons, two-axis scroll and acceleration types.
Publish FSKit LiveFS and the internal disk icon for DiskArbitration.

## Host verification

From `tools/oneios-tool`, run the second check only with
`ONEIOS_TEST_LAUNCHD` set to a private stock plist.

```sh
cargo test --locked -p oneios-fwprep -p oneios-phone --lib
cargo test --locked -p oneios-fwprep -- stock_iphone_has_mirroring --ignored
```

[Host regressions](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/fwprep.md) cover boundaries, repeated migrations,
interruptions, linked components, stale hashes and metadata. Two refreshes
passed with the 24B156 stock cache including pairing and pass-library
listeners. The 24C69 SystemOS fixture lacked that plist. These checks
establish no guest boot or capture result.
