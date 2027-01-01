# Analyze iOS logs

[CLI reference](../README.md) · [Host logs](log.md) · [Export one boot](phone.md#export-one-boot)

Use `oneios-tool phone ioslog` for the live stream. Use `oneios-tool ioslog` for
saved unified logs. Keep these files private, including decoded messages, device
identifiers, error examples and Apple caches.

<a id="ioslog-ioss-unified-log-from-the-phones-data-store"></a>

## Select a session

1. Choose the engine that produced the log. A hosted `data.img` can describe an
   entirely different boot from a live iKernel takeover.
2. Export to a new private directory. For hosted XNU, `oneios-tool phone pull-log DIR`
   normally transfers compressed text from the phone. For live iKernel, point
   `MAIN` at the matching shared cache beside its subcaches.

   ```sh
   umask 077
   MAIN=out/dsc-24B156/dyld_shared_cache_arm64e
   oneios-tool phone pull-log out/native-capture --native --dyld-cache "$MAIN" --keep
   oneios-tool ioslog show out/native-capture/native --boot last --dyld-cache "$MAIN" \
     --proc SpringBoard -o out/native-capture/springboard.txt
   ```

3. Check `ioslog.txt` and `ioslog-{health,keyboard,haptics}.txt` (0600).
   The [account report](#apple-id-and-music) also prints `stopped at`.
   [Pull the full store](transfer.md) only if you need the image itself.

`--native` requires the live session PID. It transfers Persist and Special traces
newer than `session/xnuhost.pid` plus timesync and string tables. It rejects
`--live` and explicit `--boot`. An empty early capture can mean logd has yet to
flush. The reader never substitutes a hosted store. `--keep` preserves
`native/db/` even on decode failure so you can repeat the second command.

After return or a crash, add `--stopped` **before the next switch**. The PID
must have exited with a matching native exit record. On a flashed standalone
GSI, omit `--native` for automatic selection including a stopped `oneios_treble`
(PID in `logs/xnuhost.log`, exit in `logs/treble-init.log`). See
[native log capture](../../../docs/port-handoff/native-pull-log.md).

`--dyld-cache MAIN` fills missing `uuidtext/dsc` formats by UUID in memory for
native pulls and `ioslog show`. Existing tables win. The decoder expands short
catalog personas such as `mobile` on a private copy. Unmatched formats may
remain unresolved. The archive and cache files stay unchanged.

## Read an image or archive

`SOURCE` accepts a raw Data image, `.logarchive`, a directory containing
`db/diagnostics` and `db/uuidtext` (also under `private/var` or `var`), or
`diagnostics` and `uuidtext` directly. All subcommands support `-v` for warnings
and the [APFS reader options](#the-apfs-reader).

| After `oneios-tool ioslog` | Result |
| --- | --- |
| `boots SOURCE` | UUID, start, first and last entry, count. `last` means newest timesync start, falling back to the entries. |
| `show SOURCE` | All entries in decoder file order. `--sort` holds selected entries in memory to sort by time. `-o FILE` or `--output FILE` replaces a file instead of writing stdout. |
| `checks SOURCE` | Counts, first and last times and `--examples N` (default 3) per known signature. Select `--boot last` (default), `all` or a UUID prefix. |
| `save SOURCE NAME.logarchive` | Copy `db/diagnostics/{Persist,Special,Signpost,HighVolume,timesync}` and `db/uuidtext` to a new or empty directory. Apple's `log show --archive` also expects an `Info.plist` that this command omits. |

`show -f text` writes `TIME PROCESS[PID] TYPE [SUBSYSTEM:CATEGORY] MESSAGE`.
Messages may span lines. `-f csv` and `-f jsonl` use Mandiant's
`unifiedlog_iterator` fields. Combine these filters with AND. The decoder checks
cheap fields first and formats messages only for output or regex matching.

| Filter | Match |
| --- | --- |
| `--boot last` or `--boot UUID-prefix` | One boot. Resolve ambiguous prefixes with `boots`. |
| `--since T`, `--until T` | Inclusive start, exclusive end in guest UTC, e.g. `2026-11-12T14:12:00Z` or `"2026-11-12 14:12:00"`. That day's guest clock lagged the host by about a day. |
| `--proc NAME`, `--pid N` | Process basename (repeatable) and process ID |
| `--subsystem PREFIX`, `--category NAME` | Subsystem prefix and category |
| `--type error,fault`, `--grep REGEX` | Lowercase CSV log types, message text only for regex |

`checks` looks for touch `MAX_PATH_COUNT`, UISensor `digitizerEnabled` and
`pocketTouchesExpected`, `VMBLControl` and `No container for handle Display`,
crashes, `Too many corpses`, launch constraints, jetsam, watchdogs
(`Extension is hanging on launch`, `0x8BADF00D`), audio
(`configure_thread_for_realtime`, `timed out after 3.000s`) and HEIC
(`CMPhotoCompressionSessionAddImage`, `codec: 'hvc1'`, `Content load failed`).
Missing HEVC encoding can leave chronod widgets white. The hoped-for zero with
the codec archive and `encoder=auto` lacked phone confirmation on 2026-11-22.
These patterns came from quoted logs. A zero only means no decoded text matched.

### Clock and interval accuracy

Use guest time for durations and filters. The library scales 24 MHz (125/3)
but treats other counters as 1/1. On 19.2 MHz hardware (625/12, 52.08 ns/tick),
the 2026-11-22 session appeared to last 55 s instead of 47.6 min.
`Clock` rescales relative to each time record, leaving 125/3 and 1/1 unchanged.
A chunk with no base time before the first record can remain ambiguous.
`oneios-cpu` gaps went from 0.19 to 10.0 s. AttentionAwareness gaps in
backboardd (121.75, 120.15, 217.14 s) agreed within 1 ms. For reference
comparisons only, `show --library-times` reproduced the old `wifid` CSV.
`guest_clock` covers three time records and all three timebases.

## Count a boot

```sh
oneios-tool ioslog boots data.img
oneios-tool ioslog health data.img --boot last -o ioslog-health.txt
oneios-tool ioslog keyboard ioslog.txt --detail
oneios-tool ioslog haptics ioslog.txt --top 3 --examples 0
```

- `health`, `keyboard` and `haptics` accept the sources above or `show` text.
  For images and archives, `--boot` defaults to `last` and accepts `all` or a
  UUID prefix. Text must begin with an entry. It counts all entries and rejects UUIDs.
  Select a boot before export. It preserves
  microsecond timing but can mistake an initial `[word:word] ` for metadata.
- Without a source, the local command reads `STAGE/data/data.img` as root
  (`--stage DIR`, default `/data/local/tmp/oneios`). A live PID triggers a
  warning. Recent writes may miss the selected checkpoint.
- The header gives source, volume and boot where available, entries, time
  range and span. `--top N` (5) ranks processes and names by count and marks
  omitted ties. `--detail` gives `counts:`, `texts:`, every process, logger,
  name, first and last times and `--examples N` (3) per kind. `-o FILE`
  replaces the file with details even when stdout is brief.
- Counts measure **matching log entries**. A line counts once per kind under
  its first matching pattern. Multiple RunningBoard observers can report
  the same exit. Check the first missing step against real actions and
  capture coverage before diagnosing a failure.

<a id="health-the-counts-that-tell-lag-and-heat-apart"></a>

### Health

| Kind | Signature and attribution |
| --- | --- |
| `hangs` | HangTracer `Hang detected: N s` (space optional), by hung app. Reports total, longest and count strictly over 1 s. |
| `watchdog` | `RBSProcessExitStatus\| domain:watchdog`, `Extension process termination watchdogged`, case-insensitive `watchdog fired` by logger. `named:` takes RunningBoard's leading `[xpcservice<NAME(...)>:PID]` or first reverse-DNS name. |
| `xpc-timeouts` | `Initial XPC call to server timed out`, `Default XPC timeout`, `XPC timeout` by client. `services:` uses the first reverse-DNS name. |
| `jetsam` | `memorystatus: killing_idle_process` means clean idle exit. Other `memorystatus: killing` lines count as kills by named process (`pid N [NAME]` or `process N [NAME]`). |
| `crashes` | Kernel `NAME[PID] Corpse allowed N of 5` or `Corpse failure, too many` by victim. Excludes ReportCrash, launchd duplicates and crashes without corpse records. |
| `stuck-idle` | `memorystatus_perform_idle_demotion() timed out stuck process PID [NAME], moving to idle band` by named process |
| `encode-fail` | `CMPhotoCompressionSessionAddImage ... err =` by logger. `errors:` keeps up to three words with number (e.g. `kCMBaseObjectError_UnsupportedOperation [-12782]`, `unknown error [-12900]`) or a single token (`-16993`). |
| `audio` | audiomxd VirtualAudio `Ending Deferred Initialization`, `Creating subport config for webcam recording` (AVGestalt webcam key), `FILE:LINE PRECONDITION FAILURE`, `Precondition failure: TEXT`, nonzero `VA Init Status: N`, `VirtualAudio PlugIn is not initialized yet`. Inspect `failures:` for location and text. A failed start affected sound, volume and haptics in v0.1.16. |
| `sensors` | `No accelerometer` (four in boot 15e before `/product product-id`), `no deviceMotion available on this device`, `Orientation blocking: timeout exceeded!`, `[CLIoHidInterface] Service ref with usage pair`, `trusted Lux` and `[BRT update: ALS]: Begin ramp`. Pairs `{65280, 3}`, `{65280, 9}`, `{32, 138}`, `{65280, 8}` identify accelerometer, gyroscope, orientation and proximity. |

Treat service names, watchdog targets and inferred jetsam forms as tentative.
The PC Data store confirmed the corpse and idle signatures. The owner's
`main-8644ae9-b` figures still need an independent match against that phone log.
Preferences had 38 hangs (251.1 s, longest 61.27), SpringBoard 25 (70.8 s,
longest 39.34), chronod 84 watchdog lines and SpringBoard/Preferences 114/18 XPC
timeouts. Session `8644ae9` had 58 chronod CMPhoto errors if it was the same boot.

[Cycle collection](cycle.md) and [full-store export](transfer.md) with `--ioslog`
write `ioslog-health.txt` and print the summary. Cycle also includes it in
`summary.md`. To add a kind, extend `KINDS` in
[health.rs](../crates/oneios-ioslog/src/health.rs) with `By::Logger` or
`By::Named`, optional captures `s` (duration) and `who` (name), thresholds and
per-text counts. Extend `tests/ioslog/health.txt` and `health_tests.rs`.
`read` returns a `Report` of `Count` values, `write` serves cycle,
`summary_of` extracts saved summaries and `Counter::with`/`read_with` accept
other tables. The counter has no serve or progress dependency.

<a id="keyboard-the-keyboards-path-in-one-boot"></a>

### Keyboard

Compare `KEYBOARD` stages by app. Extra ups can point to doubled keys. A
main-thread hang can delay handling even when UIKit logged touches.

| Kind | What to look for |
| --- | --- |
| `key-taps`, `hangs` | `KeyboardTouch` down and up separately with `--detail`, then HangTracer |
| `asset-lock`, `asset-query` | `_shortTermOpenSharedLockFile} (SYMLINK) ... errno:2` by asset set, `UAF.retrieveAssetSetWithToken` and `assetsForQuery: <query: NAME` by type |
| `language-model` | `LM model is not valid yet`, `Unable to load ... model`, `embedding generation timeout` |
| `kb-screen`, `kb-placement` | `Keyboard screen not found for window`, `endPlacementForInputViewSet` and `Notifying observers of geometry update` |
| `text-input` | `TUIInputSessionProxy handleRequest`, `TUIKeyboardInputManagerMux forwardInvocation` |

On 2026-11-22 at 20:28 (runtime 0.1.15, 262,923 entries), 72 taps included
66 WebSheet events (12 down, 54 up) and 6 Spotlight. Of 114 hangs (434.5 s),
WebSheet had 48 (321.3 s, longest 52.21), Spotlight 30 (76.9 s) and SpringBoard
30. The log had 94 lock failures (kbd 57, `com.apple.linguisticdata` 71),
165 queries (kbd 112), 8 model errors, 25 screen errors (Spotlight 21),
481 placements (WebSheet 231, SpringBoard 137, Spotlight 77) and 90 input
requests. The clock correction leaves these counts unchanged.

<a id="haptics-the-path-of-a-haptic-in-one-boot"></a>

### Haptics

Follow `HAPTICS` in order. A prewarm can start silent I/O. With `events` above
zero, a silent meter and only silent stops point to lost samples between synth
and device. If `asked` is zero, check whether the session included a switch tap
or long press.

| Kind | Steps and interpretation |
| --- | --- |
| `feedback` | `asked` by app, `core haptics` to Actuator or `system sound` only |
| `keyboard-mode` | `haptics on`, `off in Settings` (default under Sounds & Haptics > Keyboard Feedback > Haptic), `unsupported` (no closed-loop `/product/haptics` answer) |
| `engine` | `made`, `prewarm`, `start`, `events` sent, `timed out` (hosted 0078) |
| `server` | audiomxd `up`, `prewarm`, `start`, `haptics muted` for audio-only clients, `preset missing`, `gave up` (0078) |
| `chain` | VirtualAudio DSP `made`, `no strips file` (0086), `no volume command` |
| `level` | RTAID `Actuator-Output`, `PreDSP` and `PostDSP` meters, `silent` (−120 dB) or `with a level` |
| `device` | `ONEIOS HAPTIC:` opened, I/O started, stopped with requests (loud periods) or stopped silent |
| `system-sound` | `with vibration` or `sound only` |

## Apple ID and Music

Use `appleid` ([#373](https://github.com/akshaynexus/OneiOS/issues/373)) to
correlate guest failures with native `ikernel: appleid:` missing-service
lookups and account daemon exits. Supply several logs from the same session,
including `session/ioslog.log` if available. Images and archives accept
`--boot`. Omit sources for the local `--stage` form.

```sh
oneios-tool ioslog appleid out/boot/ioslog.txt out/boot/xnuhost.log --detail
oneios-tool ioslog appleid out/boot/ioslog.txt out/boot/xnuhost.log --json \
  | oneios-tool json get - stopped
```

`phone pull-log` writes `ioslog-appleid.txt` and `ioslog-appleid.json`.
Standalone `-o FILE` replaces `FILE` with details and appends `.json` to the
full filename for JSON. `stopped at` marks the first failed step with no
success. Match the time to the user's attempt.

| Step | Failure and likely source |
| --- | --- |
| `adid` | akd lookup of `com.apple.adid`, ADI −45017. Check the launchd cache job. |
| `containers` | `no system container path found for ID` for akd, adid or store daemons |
| `fairplay` | adid reports `IOKit lookup failed: no service` for FairPlay. Native iKernel lacks FairPlayIOKit. |
| `network` | Account daemon `NSURLErrorDomain`, attribution unknown |
| `anisette-start` | Provisioning start outside HTTP 200. The 503 case followed a retry storm and server rate limiting. |
| `anisette-end` | `ADIProvisioningEnd failed` (−43004), `No Anisette for you today`, device-side ADI |
| `keychain` | `ACMContextCreate failed` or `NSOSStatusErrorDomain` −26276, no Secure Enclave |
| `sign-in` | `AKAuthenticationError` can include background traffic |
| `store-account` | `AMSErrorDomain` 7 or `doesn't have a storefront` outside Simple Profile, attribution unknown |

Errors group by code chain, outermost first, e.g.
`AKAuthenticationError -7018 < AKAnisetteError -8004 < AKUnderlyingADIErrors -43004`.
Unsigned adid codes convert to OSStatus (4294922244 becomes −45052). Each group
has count, first/last times, processes and cause. `--detail` expands each code
and example. Examples cap at 400 bytes and replace emails, phones and long tokens.
Keep even these reports private.

`--json` emits `oneios-appleid/1` with `stopped`, `kernel[]`, `music` and these arrays.

- `steps[]` has `step`, `state`, `ok`, `failed`, `first_failed`, `last_failed`,
  `whose` and `example`.
- `errors[]` has `key`, `count`, `first`, `last`, `processes`, `chain[]`
  (`domain`, `code`, `meaning`, `whose`), `related_from`, `context` and `example`.
  Brackets denote multiple underlying errors. `related_from` indexes their
  first element from zero, or is null for a single chain. Lists use the enclosing
  error in the summary.

For Music, pull the full log. `--apple-account` excludes Music and
`itunescloudd`. Supply a matching cache for unresolved Home or HTTP formats.
The report keeps outer `ICError` and network errors separate, omits raw Music
examples and uses fixed context descriptions. It only attributes password
reuse when explicit (AMS 2 alone is inconclusive). Verify sync against the
latest timestamped subscriber and Cloud Library flags. A successful UI callback
alone cannot establish sync. Missing `music` or `last_flags` is null.

Counts include failed Home updates separately from retries, app-wide HTTP
403 lines, MusicKit profile rejections (40300), device registration failures,
Cloud Library authentication failures (2022) and disable requests. AuthKit
throttle messages (−7120) span all requests. A repeated mention in a
passwordless result stays in the error table.

## The APFS reader

Prefer the default `--apfs auto` on Linux and macOS. `--apfs own` forces
[the built-in reader](../crates/oneios-image/src/apfs/check.rs). It opens
the first volume with `db/diagnostics` unless `--volume NAME` or `--volume N`
selects one. Numbers are zero-based `nx_fs_oid` slots including holes. Data
may occupy slot 2 even as the only volume and with no role.

1. Read stderr for the chosen transaction, skipped candidates and reasons.
   List metadata with `oneios-tool image apfs-checkpoints data.img`. An
   interrupted session can leave a partial checkpoint and an obsolete block 0.
2. For an exact state, select `--apfs own --checkpoint XID` or `--apfs own --block0`.
   The latter reads the last clean-unmount state if its blocks survive.
   [Image](image.md) `apfs-ls` and `apfs-copy` need `--newest` to choose
   checkpoints like `ioslog`. Their default reads block 0 and checks objects
   as it reaches them. `apfs-info`, `apfs-owners`, `tree-copy --owners-from`
   and `manifest` retain the fixed-image reader.
3. On Linux, `auto` can fall back to an installed `apfs-fuse` only for newest
   state when the reader refuses the container or all relevant volumes. A
   readable volume without logs ends the search without fallback.
   Pass `--apfs fuse` after the subcommand. Use a numeric
   slot or let it try 0–7. FUSE chooses its own state.

`apfs-fuse` (GPL-2.0) runs separately with `-o ro,vol=N` in a temporary
directory. `fusermount3 -u` or `fusermount -u` removes the mount on completion
or error. Ctrl-C and SIGTERM trigger lazy unmount and exit 130.

### Why a checkpoint fails

The phone's `short read at 1152903912689233920` reproduced on a PC-written
iOS 27 store. Block 0 (XID 14) pointed to a reused extent reference tree node
(type `0x40000003/0xf`, OID 8257812, XID 191). At offset 48 its empty free
lists (`ff ff 00 00 ff ff 00 00`) looked like an object map tree address
(`0xffff0000ffff`, byte `0x0ffff0000ffff000`). Diagnose the named object and
transaction before blaming the copy.

- The reader bounds addresses and extents against container and file. It
  checks Fletcher-64, type, OID (physical address, virtual lookup ID or 1
  for the container), XID no newer than the checkpoint, root/child role,
  levels, table, key and value bounds.
- Block 0 supplies descriptor location and UUID. Try superblocks by descending
  XID, including block 0 if its transaction lacks a valid candidate. Require
  matching magic, block size, UUID, end of run, valid checkpoint maps
  (same XID, last flag and in-bounds addresses) and the entire container
  object map tree. FUSE stops at the highest checksum-valid superblock.
- Check the volume superblock, complete object map and file-system trees,
  sealed extent tree and extent reference and snapshot metadata roots.
  Retry older mappings within a checkpoint before older checkpoints. Volumes
  can therefore differ in XID. Real manually managed container maps usually
  retain one mapping per volume.
- Checks exclude file contents, ephemeral space manager/reaper objects,
  descendants of the last two roots and cryptographic verification of the
  sealed tree. Headerless `BTNODE_NOHEADER` nodes (32 zero bytes, even the
  root) receive structural checks. Extents can still fail at read time.

### Compression

[decmpfs](../crates/oneios-image/src/apfs/decmpfs.rs) reads inline/resource
fork pairs for zlib (3/4, `flate2`), LZVN (7/8, `lzvn-core`), stored (9/10),
LZFSE (11/12, `lzfse_rust`) and LZBITMAP (13/14, `zbitmap`). It follows
attribute streams and reports plain size from the header. LZVN stops at the
end opcode so real chunks with trailing bytes work where strict `bvxn`
decoding failed. LZBITMAP accounted for 869 of 930 compressed AppOS files.
Real fork kinds 4/8 remain unconfirmed beyond fixtures.

## The comparison

These are **historical** checks on Linux x86_64. See the [full decoder and
APFS results](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/tools/oneios-tool/commands/ioslog.md#L395-L613) and [health fixtures and phone observations](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/tools/oneios-tool/commands/ioslog.md#L210-L270).

[compare.sh](../tests/ioslog/compare.sh) takes `REF_ITER` pointing to
[Mandiant's pinned iterator](https://github.com/mandiant/macos-unifiedlogs/tree/3d5b27a1e2632e6ddca44b25e1d7e37d709114f9).
With `JSONL=1` it compares CSV and JSON lines bytewise using `--library-times`.
It checks a three-volume `debug mkapfs` image (log in slot 2, block 0 behind,
files over eight blocks split in two extents) against FUSE before trusting it.
It compares `save`, mounted and unmounted decoding, empty block 0, ten filter
sets, sorted text and `checks` against `debug ioslog-filters`. Image JSON
`evidence` uses image paths. Only collected archives contain
`logdata.LiveData.tracev3`, so image counts can be lower.

Seven archives passed 140 checks on rerun. Timings (2026-11-12) include
concurrent load. The three decode times compare iterator, archive and image.

| macOS archive | Entries | CSV bytes | Decode (s) | Files saved / seconds |
| --- | ---: | ---: | --- | --- |
| 10.13 High Sierra | 569,796 | 238,965,139 | 2.5 / 1.5 / 0.9 | 447 / 0.04 |
| 11 Big Sur | 747,616 | 353,341,596 | 3.5 / 2.8 / 2.4 | 554 / 0.3 |
| 11 private | 887,890 | 423,230,870 | 4.3 / 2.8 / 3.2 | 577 / 0.5 |
| 11 mixed | 1,287,628 | 615,105,718 | 8.8 / 4.4 / 3.8 | 572 / 0.3 |
| 12 Monterey | 2,397,109 | 1,176,616,820 | 16.6 / 9.4 / 8.3 | 1,687 / 1.4 |
| 26 Tahoe | 4,288,584 | 2,066,088,069 | 27.7 / 20.0 / 13.2 | 910 / 2.5 |
| 27 tart_goldengate (iOS 27 format) | 4,754,401 | 2,166,781,973 | 30.8 / 20.0 / 19.4 | 1,048 / 0.9 |

Decoding stays serial because oversize payloads span files and upstream
keeps its cache private with single-threaded string storage. See the
[remaining work](../todo_rust.md).

### Recovery evidence and limits

- On Nov 13, `apfs_checkpoints` and `ioslog_checkpoints` compared two
  relocated Preboot/xART/Data states (XID 5/6) using independent tree walks.
  Torn, misplaced, truncated or reused blocks fell back to 5, including
  per-volume recovery. Older mappings could preserve XID 6. Exhaustion
  named every refusal and exited 1. Bad file extents failed at read time.
  Header-only fixtures check files. Nine High Sierra stores with
  `ONEIOS_TEST_LOGARCHIVE` and `ONEIOS_TEST_FUSE=1` matched 84,856,013 or
  116,141,721 CSV bytes, 446/447 files, `boots` and `checks`.
- On the 32 GiB PC Data store (1.5 GB written), XID 198 of 105–198 plus
  block 0 passed with 1,746 nodes in 0.4 CPU seconds. Ten newest passed,
  four failed at volume level and 81 at container level (78 reused, three
  later XIDs). FUSE matched all 7,213 files/links (7,211 files,
  1,490,636,746 bytes). Block 0 correctly failed.
- For sealed 24A446 OS (10.4 GB), both checkpoints passed, 56,870 nodes
  in 1.3 s. Six fixed-image outputs matched, including 332 and 2,765,028
  bytes for OS info/owners. Full OS volume copy remained unchecked.
  SystemOS matched 2,194 entries (2,192 files, 7,462,414,742 bytes,
  7,233 nodes, 43 s copy), AppOS 1,155 and dfvfs `apfs.raw` eight.
  Both modes matched FUSE with zero skips including 1,980 + 930 compressed
  files. Sixteen backend checks covered refusal, cleanup and interrupts.
- On Nov 15, text and image agreed below the header for boot `FB412AD9…`
  (97,417 entries, 192 s), one chronod SIGABRT corpse, 26 stuck-idle lines
  across 24 processes and five other kinds zero. A stand-in `pull-data --ioslog`
  copied that store bytewise and wrote a 27-line report. A non-APFS fixture
  retained the copy after `boots` failed. Missing input during cycle collection
  skipped cleanly, malformed input failed.
- Android arm64 built with NDK 28.2/API 30 (PIE, `/system/bin/linker64`,
  13.9 MB stripped). Phone `boots`/`show` took 3.1/4.0 s. That round did
  not verify `health` on-device, rerun the failing phone store on the Mac
  or compare `ios3.logarchive` with `ios3-log.csv`. Iterator 0.7.0 can
  format messages differently from the pin.
