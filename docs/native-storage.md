# Native storage and software updates

[Native runtime](native-runtime.md) · [Capacity controls](build/phone.md#native-ios-storage) · [Stage a separate guest](build/v54.md#stage-a-native-273-upgrade)

Reporting free space, fetching an update and installing it are separate operations.
The native guest uses files under Android `/data`. It has no stock OTA snapshot
or restore handoff. Use a verified firmware profile for a requested upgrade.
Keep Automatic Updates off during testing.

## Native iPhone storage reporting

[The phone tool](../tools/oneios-tool/crates/oneios-phone/src/ikernel/prepare_v54/storage.rs)
counts allocated blocks in the stopped default `ikernel-root`, including OS and
Data. It counts hard links once, skips other filesystems and leaves symlinks
unfollowed. Automatic capacity is guest usage plus available host space above
a **2 GiB One UI reserve**. Preparation clamps a custom whole-GiB total between
usage and the current maximum. These controls change reporting only. They
neither reserve blocks nor impose quotas, repartition storage or truncate files.

`System/Library/Caches/idroid/oneios-storage` contains decimal byte counts in
this order. Zero limit selects automatic capacity.

```text
v3 used host_available limit system update preboot hardware xarts
```

Stopped preparation refreshes v1/v2 records and preserves the limit. Look for
`ikernel: storage:` at launch. Without a valid record the guest sees host
capacity. [Live free space](../runtime/ikernel/src/bsd_fs/storage.rs) varies
with Android usage. Recheck after the session.

- Each volume contributes `ATTR_VOL_SPACEUSED` once. Data gets the remainder.
  OneOS and the CLI group auxiliary volumes with System. CacheDelete subtracts
  System to size Data. Counting the full guest twice left no room for apps.
  Data and active Update registry totals agree with filesystem queries.
- Only `disk0`'s `IOBlockStorageDevice` provider gets `EmbeddedDeviceTypeRoot`
  for a native iPhone with valid storage data. Parent traversal and direct
  matching find the same capacity, including on saved registries.
- `APFSIOC_ENTITLED_RESERVE` reports the shared pool after reserve and limit.
  Dedicated reservations read zero and changes return `ENOTSUP`. F2FS and ext4
  copies expose volume roles and an empty clone map. Reflink filesystems omit it.
- [Directory statistics](../runtime/ikernel/src/bsd_fs/attribution/dir_stats.rs)
  implement 24B156 v3 GET on copy-backed volumes. Walks obey mount, link and
  inode boundaries, with limits of 64 levels, 32,768 entries per request and
  262,144 per process per five seconds. Partial walks fail. SET and persistent
  indexes remain unsupported.

### S24 Ultra sizing results

For Settings `StorageShared` 4099, check whether `spaceattributiond` stayed up.
The native iPhone has one Data volume. Advertising split-user `e-apfs` stops
`usermanagerd` starting. [Launchd policy](../tools/oneios-tool/crates/oneios-fwprep/src/launchd.rs)
therefore removes the stock job's single `filesystems:e-apfs` condition, retaining
both Mach listeners and custom filters. On the [v22 boot](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/guest-services.md#L71-L82)
the service started but exited before returning app sizes.

[24B156 measurements on 2026-12-16](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/native-storage.md#L74-L106) used the same 32 → 36 → 32 GiB
limit through OneOS and the CLI. Both rejected 1 and 999 GiB. The test restored
automatic sizing before switching. Values below are bytes.

| Build | Observation |
| --- | --- |
| v22 | 27,177,525,248 used and 21,710,426,112 available. Settings showed 27.3 of 49 GB. Software Update needed 3,798,085,632 and saw zero shared free despite CacheDelete reporting 21,640,368,128. |
| v24 | Software Update saw 21,391,163,392 free. The app sizer found 26,968,502,272 used and zero capacity. Missing block device, host Preboot usage and unsupported statistics left Settings on Sizing. |
| v25 | Boot and app sizer agreed on 48,758,226,944 capacity. Boot reported 21,399,728,128 free. In 1.29 s the sizer found 374,801,615 in visible apps and positive system data. Some SET requests still failed. Full app coverage remains unconfirmed. |

### File-reference URLs

[The shared inode cache](../runtime/ikernel/src/bsd_fs.rs) lets `fsgetpath` and
`openbyid_np` resolve another process's references. Entries require matching
volume and inode. Callers validate the file. Paths over 511 bytes skip caching.
A miss falls back to bounded directory search.

Bank vouchers retain the original holder. Forwarding updates only the transmitted
sender. Persona changes and process exit preserve both identities for PID and
token queries. At Mach receive, default personas keep their own identity if
adoption fails. System and system-proxy personas can adopt a compatible sender
while retaining the original holder.

On S25 Ultra, a registered PNG failed in Safari with Cocoa 256 and item-provider
−1000. The filesystem change alone was insufficient. Linux covered the cache,
vouchers and receive path. [On 2026-12-29](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/native-storage.md#L48-L73) the owner confirmed
photo attachment to Google AI with the updated iKernel.

## Native iPhone passcode state

**Experimental screen lock only.** Do not rely on it to secure Data. The native
AppleKeyStore remains passcode-free. Android lock, Apple Account verification
and update authorization are independent.

The [optional guest build](build/ikernel.md) accepts `--guest-parts passcode`
or `--guest-parts passcode,face-id` with `oneios-tool build ikernel rust guest`.
On iOS 27 the library runs in SpringBoard and Settings. Its salted verifier
lives at `/private/var/mobile/Library/Preferences/org.oneios.passcode`.
On 2× notched profiles the split bar remains unless a library override takes
precedence. Only for a requested reset with iOS stopped,
`oneios-tool phone passcode reset` removes the default root's software verifier.

Camera matching adapts [ios-hyper's APSL-2.0 hooks](../userland/ikernel-faceid/faceid.m)
and uses AVFoundation and Vision. The daemon requires both the library and
`oneios-faceunlockd`. A launchd job updates `PearlIDCapability` when MobileGestalt
creates or replaces its cache. The passcode shim starts hooks on the main queue.
Unlock requires one successful passcode entry after each SpringBoard start.
There is no TrueDepth or verified liveness check.

The S25 Ultra owner reported passcode use. Private method compatibility, repeated
lock, Settings, notifications, daemon camera access, Vision enrollment and
repeated face unlock still need independent phone checks.

On S24 Ultra v24, zero-filled AppleKeyStore state produced `hasPasscodeSet: YES`
and an update prompt. On v25, consistent device, extended and lock states yielded
`hasPasscodeSet: NO` and `isPasscodeSet:false`. Public metadata remained absent.
The owner confirmed the prompt cleared. [The following XPC failure](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/native-storage.md#L107-L154)
came from a disabled installer.

## Native iPhone Software Update

Since firmware preparation v27, `com.apple.mobile.softwareupdated` is available
on demand. Stopped migration requires the original launchd cache and preserves
preferences. It makes no update request. Other clients can still trigger one.

### Why the 27.3 delta failed

[The S24 Ultra retries on 2026-12-16](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/native-storage.md#L155-L247) started on 24B156.
`MobileSoftwareUpdateErrorDomain` 7 covered several different failures.
The phone stayed on 24B156 throughout these attempts.

| Last successful step | Evidence and remaining failure |
| --- | --- |
| Download | After `loadUpdateBrainWithMAOptions`, size error 9 (`missing InstallationSize`) was nonfatal. Preflight passed. MobileAsset fetched 3,422,552,064 bytes. Assets reached 100%, overall progress 50%. With 17.1 GB free, partition setup timed out after 30 s waiting for `EmbeddedDeviceTypeRoot`. |
| Root match | Changing only iKernel resolved `/dev/disk0` in 367 µs. The walk still found no leaf media object. Preboot cleanup reported error 62. |
| Partition discovery | [Registry fix](https://github.com/akshaynexus/OneiOS/commit/8cb35f176e042fdfbbbdcf09004e61b9761f4e44) supplied missing APFS `Content Hint`, `IOPartitionScheme` superclass and snapshot leaf metadata. Cleanup found Preboot on `disk0s1s3` and Update already mounted. The verifier saw `source/` as a symlink (mode 41471), yielding `MSU_ERR_CONTENT_HASHES` 21. |
| Directory resolution | Metadata queries now follow the final slash. Bare `lstat` still sees the link. `pre.bom` then reported error 3, missing `./.file`. Fresh extraction retains the actual zero-byte entry, mode 0000, owner 0:80. This postdates the 24C69 install. Prepared dyld and launchd caches still differ from stock. |

The [registry fix](../runtime/ikernel/src/iokit.rs) fills absent metadata on
load. It leaves explicit values, Android partitions, the sparse APFS metadata
disk and directory-backed mounts intact. Linux tests cover the partition walk,
absolute, relative and descriptor-relative lookups, loops, missing and non-directory
targets and `/.nofollow/`. For the local fixture, set `ONEIOS_TEST_V54_REGISTRY`
to the absolute registry path and run
`cargo test --manifest-path runtime/ikernel/Cargo.toml native_apfs_partition_scan`
from the repository root. The default test uses a small fixture.

### Staged native 27.3 upgrade

[Full firmware staging](build/v54.md#stage-a-native-273-upgrade) is experimental.
Back up irreplaceable Data off-device and retain the rollback set. Host staging
builds a **separate** root and disk without selecting them. The OneOS updater
combines installation and selection. Its full migration still needs phone testing.

- [Migration](../tools/oneios-tool/crates/oneios-phone/src/ikernel/prepare_v54/upgrade.rs)
  copies stopped `private/var` and `private/xarts` locally. Before registration,
  it checks entries, bytes, links, permissions, ownership and Linux/Android
  `user.*` attributes including document IDs. It can repair split hard links
  in the copy. It verifies all four companion files and rechecks the root.
- Under the stage lock, `.v54-exchange` records both root and disk identities.
  Android and Linux sync before exchange. Journal removal commits verification.
  Interrupted selection restores the original pair during preparation.
  Unknown identities stop recovery. Preserve both pairs and the journal.
  Host fixtures covered interruption, app mismatches, altered files and bad links.
- SystemVersion must match the selected device tree. V54 uses fixed QuartzCore
  addresses only for matching cache UUID and instruction words. Other layouts
  retain native Metal. After selection each root has its own Data history.

[SM-S928B, 2026-12-16](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/native-storage.md#L248-L292) booted full 24C69 restore firmware with the
24B156 hosted image and default profile unchanged. Selector 5 returned 2,096 bytes.
All swaps initially decoded as surface 0. The fix decoded swap 1, surface 2,
BGRA and `guest ready: first frame (it has content)` at 498517.168. Rollback
required restoring offloaded firmware folders. Original Data stayed on-device.

Verified cleanup of the duplicate encrypted SystemOS transfer reclaimed
2,483,027,968 bytes during iOS. Free space rose from 4.95 to 7.43 GB with
the reserve intact. Recheck found no duplicate. Next boot reported 7.50 GB.
Keep the host archive, rollback copy and published guest.
