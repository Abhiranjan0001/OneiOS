# Spotlight index creation and FileIndexer startup on Boots 41 and 43

[SM-S928B 24B156 evidence](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/boot41-index.md) from [PR 275](https://github.com/akshaynexus/OneiOS/pull/275) separates a failed
relative open from a later volume capability check. Preserve existing
guest Data, index markers and Photos library for comparison.

## Protected relative opens

Boot 41 logged 36 `fd_create_protected:209` failures creating `indexState`
with a parent descriptor (Darwin 78, ENOSYS). Some incomplete-index
checks predated the first error. `NSFileProtectionCompleteUntilFirstUserAuthentication`
alone logged 22,034 incomplete results. Photos search reported
`CSIndexErrorDomain Code=-1000` on 22,009 of 22,010 drop attempts.
Concurrent [port exhaustion](boot41-ports.md) cannot be attributed
to this activity from one snapshot.

On 24B156, `si_openat_protected` uses `fd_setDir` to call
`pthread_fchdir_np(parent_fd)` before `open_dprotected_np`, then restores
or clears the override with descriptor −1. Darwin 348/349 reached a missing
call before open. iKernel now implements `__pthread_chdir` and
`__pthread_fchdir` for relative lookups without an explicit base.

- Keep the host process directory unchanged. Failed changes preserve the
  prior directory. Clearing a missing override returns `EBADF`.
- [Guest paths](../../runtime/ikernel/src/path.rs) retain directory
  identity without an open descriptor. A moved directory can yield
  `ENOENT` where XNU follows the vnode.
- Protected open honors flags and mode. Native iKernel lacks Apple Data
  Protection class encryption and leaves lock state unchanged.

## Boot 43 event subscription

The shorter warm log had four incomplete messages across four classes
and neither repeating failure above. FileIndexer then exited at
`FileIndexerDaemon.swift:638` about 1.8 ms after event subscription
failed with ENODEV (19). Nine pairs appeared in the warm log and ten
fatals after browsing.

`FPFSChangeMonitor` activates `FPFSVolume setupForPath:error:`.
`fstatfs_ext` already showed writable local Data. The next 40-byte
`ATTR_CMN_DEVID` / `ATTR_VOL_CAPABILITIES` request required cloning
and exclusive rename (`0x90000` interface mask), plus document IDs
and write generation counts (`0x180000` format mask). Only the latter
bits were missing in the host replay.

## Native Data revisions

[Revision tracking](../../runtime/ikernel/src/bsd_fs/revision.rs) advertises
the format bits only for writable iPhone Data with a usable versioned
counter. Private `user.idroid.oneios.*` xattrs store that counter, document
number and generation checkpoint. Guest xattr calls cannot access them.
Reject unfamiliar records intact. Preserve them across runtime updates
and rollback.

| Extended attribute with `FSOPT_ATTR_CMN_EXTENDED` | Behavior |
| --- | --- |
| `ATTR_CMN_DOCUMENT_ID` | Zero unless `UF_TRACKED`. Assign on tracking or first query of a tracked object. Clearing releases it. Moves preserve it. Tracked clones get new numbers. |
| Replacement by rename | An untracked temporary regular file inherits a tracked destination number when both have one link. An independently tracked source keeps its number. |
| `ATTR_CMN_GEN_COUNT` | Start at one. Count successful nonempty writes and truncations in shared memory. Checkpoint count, size and mtime on attribute reads. Binding a writable fd may need one `fstat`. Writes avoid xattr I/O. |

Cache 4,096 descriptor slots per process and 4,096 tagged inode slots
per session. On collisions, unmapped slots, mapped writes or external
edits, size or mtime change advances the checkpoint once. Edits can
coalesce or escape detection if both fields stay unchanged. APFS history
and `/dev/fsevents` delivery remain separate.

## Verification

Run `bash runtime/ikernel/test-host.sh path::tests::`. Cases include
relative and exclusive create, thread isolation, explicit bases, invalid
memory or targets, both stock volume queries, clone/rename, tracking flags,
duplicate writes, truncation, reopen, bulk reads and unknown xattrs.
Isolate guest-root replacement fixtures in child processes.

The revision change passed host and Android compile checks. For authorized
[update and rollback](../build/v54.md#update-a-stopped-native-v54-root),
change iKernel only. Inspect a [fresh native log](native-pull-log.md)
for index creation, Photos completion and FileIndexer survival. Trace
the first stock recovery error if incomplete. Verify separately that
later edits reach the index.
