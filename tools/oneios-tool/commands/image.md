# Image and filesystem tools

[CLI reference](../README.md) · [Prepare a new set](../../../docs/build/image.md) · [Image format](../../../docs/image-format.md) · [IPSW, archive and hook commands](package.md)

Use `oneios-tool image` to inspect an **offline copy** or prepare new local
artifacts in ignored `inputs/` and `out/`. Keep Apple files out of Git and releases.
A completed build says nothing about device startup.

> [!WARNING]
> For a hosted boot or component patch, preserve the installed `data.seed` and
> its manifest entry. Equivalent files can produce different seed SHA-256s.
> A verified mismatch (`the volume holds another seed`) can clear the Data
> container header and request a restart (exit 3). Stop before switching and
> preserve the original set and Data. See [seed handling](../../../docs/image-format.md#5-data-seed)
> and [targeted staging](../../../docs/phone-staging-flow.md).

## Image

Prefix the commands below with `oneios-tool image`. Use new output names.
Commands that produce files can overwrite existing outputs.

| Command | Result |
|---|---|
| `profile PROFILE` | Check the profile and print JSON. Use `--shell` for assignments or `--members` for the member table. |
| `im4p IN OUT` | Extract the payload. `lzfse_rust` decodes LZFSE in process. |
| `hashes IMAGE OUT [--chunk BYTES]` | Write a chunk hash list (default 1 MiB), print `SHA256  BYTES  IMAGE`. |
| `tree-copy SRC DST META [--owners-from IMAGE --owners-path DIR]` | Copy into an empty tree, recording owners, modes, times and xattrs. Check the skipped special-file count. APFS records supply original ownership for unprivileged macOS copies. |
| `seed-pack TREE META OUT --epoch N [--owners FILE]` | Create a deterministic tar. Print JSON with format, root (`/private/var`), entries, added and changed. See [seed packing](#seed-packing). |
| `manifest PROFILE SETDIR [--inputs FILE] [--seed-info FILE] [--tweaks FILE]` | Write `manifest.json` and hash lists. Supply the corresponding JSON records. |
| `verify SETDIR [--quick]` | Check names, sizes and hash-list geometry. Full verification also checks every file and chunk digest and compressed files on all read-only raw APFS volumes. Mutable session configs are exempt. [Archive verification](package.md#pack-and-verify-a-private-image-set) does not inspect APFS contents. |

### Read an APFS volume

1. Use `apfs-info IMAGE` for container and volume UUIDs, `apfs-owners IMAGE [DIR]`
   for ownership, modes and xattr names. For a used store, start with
   `apfs-checkpoints IMAGE`. It tests the container and each volume at each
   checkpoint. See [checkpoint recovery](ioslog.md#the-apfs-reader).
2. List entries with `apfs-ls IMAGE [PATH]` (mode, UID, GID, size, name).
   Copy a file, directory or link with `apfs-copy IMAGE SRC DST`. Use a fresh
   destination. The copy decodes compressed files and can skip unreadable ones.
   Check stderr and the final counts even after success.
3. Both commands accept `--volume N` or `--volume NAME` (default first volume).
   The built-in reader uses block 0 unless `--newest` selects the newest valid
   checkpoint or `--checkpoint XID` selects a transaction. Check stderr for the
   chosen state. Use `--apfs own` to require it. On Linux `--apfs auto` (default)
   can fall back to `apfs-fuse` on refusal. `--apfs fuse` mounts directly,
   may need a volume number and chooses its own checkpoint. [Serve](serve.md)
   uses only the built-in reader.

The [parallel copy](../crates/oneios-image/src/apfs_tools.rs) scans sizes,
creates directories in order, copies one file per worker and creates links last.
It budgets 1 GiB of file data across workers and copies a larger file alone.
Skipped-file diagnostics retain traversal order. Duplicate paths or
`ONEIOS_APFS_COPY=serial` select the serial path. `ONEIOS_IMAGE_TIMING=1`
shows scan and copy times.

<a id="apfs-check-compressed-files-as-ios-reads-them-2026-11-23"></a>

### Check compressed files

```text
oneios-tool image apfs-check IMAGE [PATH] [--volume N|NAME] [--newest] [-v]
```

Exit 0 means `all readable` under the selected path. Exit 1 can list the first
20 failures. `-v` writes each layout to stderr. A successful generic decode can
miss an incompatible resource map. [The layout check](../crates/oneios-image/src/apfs/decmpfs.rs)
validates the decmpfs fork before decoding to the expected size. For kind 4
(zlib), it checks the header, data bounds, Apple's exact 50-byte resource map,
`cmpf` chunk count and bounds. For other forks, offsets must start immediately
after the table, increase and stay within the fork.

[Issue #73](https://github.com/akshaynexus/OneiOS/issues/73) reported
`ChunkCompression.cpp:415: /usr/lib/dyld: invalid resource map`,
`newfs_apfs did not run: 13` and `offline scratch Data mount failed: 13`
on an A56 with Musicalista/OneiOS-A56 v1.0.0 (`ios16.5-a56-image.tar.gz.part00/01`).
Linux checks on 20 CPUs on 2026-11-23 found the following.

| Image | Compressed / total files | Failures | Time |
|---|---:|---:|---:|
| Apple 24A446 OS | 228,550 / 258,055 | 0 | 3.2 s |
| Apple 24A446 SystemOS and AppOS | 1,980 and 930 compressed | 0 | — |
| Apple 20F66 OS after UDIF conversion | 165,519 / 179,361 | 0 | 3 s |
| Rewritten OS (unsealed `System`, 2.47 GB) | 40,179 / 45,044 | 8,340 | — |
| Rewritten SystemOS (12.5 MB) | 1,397 / 1,412 | 272 | — |
| Original 20F66 AppOS in that set | 608 / 884 | 0 | — |

All 8,612 affected forks decoded locally but copied the header into the first
16 map bytes that Apple leaves zero. The 922,912-byte `dyld` had a 325,570-byte
original fork and a 318,163-byte rewritten fork. The common difference suggests
the cause. An A56 boot with a passing replacement would test that inference.

<a id="udif-raw-ios-16s-os-image-2026-11-23"></a>

## Convert a UDIF disk image

`oneios-tool image udif-raw IN OUT [--sha256 HEX]` extracts the single
`Apple_APFS` partition and prints `SHA256  BYTES  OUT`. The [converter](../crates/oneios-image/src/udif.rs)
decodes stored, zlib and LZFSE chunks in parallel. Zero and ignored chunks
remain holes. ADC, bzip2 and LZMA fail. A final pass checks the table's CRC-32
when present and the optional SHA-256 before renaming `OUT.part`.

The 20F66 OS (`096-04088-077.dmg`, 4,728,546,953 bytes) had a `koly` trailer,
six GPT partitions and stored and LZFSE chunks. CRC-32 **excludes** its 609,648
ignored type-2 sectors (`3abcd8a4`, versus `60176318` if zero-filled). On Linux
conversion took 6 s for 5,628,755,968 bytes, `9f430a58…`, volume
`SydneyF20F66.D22D221OS`. The profile uses `udif = true`. The 24A446 images
are already raw APFS after decryption.

<a id="aea-decrypt-the-ipsws-aea-images-without-an-outside-program-2026-11-21"></a>

## Read an Apple Encrypted Archive

Use `oneios-tool image aea-decrypt` for a profile 1 IPSW member.
This example checks SystemOS against the matching profile's plain SHA-256.

```sh
oneios-tool image aea-decrypt inputs/24A446/043-70037-715.dmg.aea \
  inputs/24A446/043-70037-715.dmg --profile 'profiles/ios-27.0.1-iPhone18,2.toml' \
  --key-cache inputs/24A446/.aea-keys
```

| Option | Behavior |
|---|---|
| `--profile PROFILE` or `--sha256 HEX` | Match the input basename to `plain_sha256` or supply the 64-digit digest. A profile can lack a plain pin. Only a matching requested digest permits reuse of an existing output. |
| `--key-cache DIR` | Save a service key by ID (0600). A cached key that cannot open the archive triggers a fresh request. The 24A446 OS (`043-69487-662.dmg.aea`) uses the same key as SystemOS. Keep keys private. |
| `--key-file PEM` or `--key KEY` | Supply the service PEM or 32-byte archive key (`base64:` or `hex:`). Avoid exposing keys in process listings, history or logs. |
| `-j N` | Override the default worker count (online CPUs up to eight). A reader walks cluster headers, workers process segments (1 MiB on 24A446), a writer orders them and a separate thread hashes the stream. The buffer pool targets 64 MiB. |
| `--resume` | Keep `OUT.part` and `OUT.part.state` on interruption. Every 512 MiB, sync and save the archive header hash and plain byte count. Resume rehashes existing bytes, authenticates earlier headers and continues at the next segment. A different archive starts over. |

The [reader](../crates/oneios-image/src/aea_decrypt.rs) follows blacktop/ipsw's
`pkg/aea` format. It supports an embedded `encryption_key` or Apple's
`com.apple.wkms.fcs-key-url` (HTTPS, loopback HTTP for tests) and
`com.apple.wkms.fcs-response`. The latter uses a P-256 PKCS#8 PEM (241 bytes
observed) with HPKE base mode, DHKEM(P-256, HKDF-SHA256), HKDF-SHA256 and
AES-256-GCM, empty info and AAD. The symmetric archive has no signature.
It checks the declared size, root HMAC including auth data and salt, chained
cluster headers, segment ciphertext and padding, then AES-256-CTR, exact
decoded length and segment checksums. Supported compression includes LZFSE,
LZVN, LZBITMAP, zlib and stored data. Checksums include SHA-256 (24A446),
Murmur64A and none.

Expect `SHA256  BYTES  OUT` on stdout and key origin, layout and timing on stderr.
Only verified output replaces the part. A plain pin mismatch deletes the part
and state even with resume. Without resume, errors, stops and unwinding remove
temporary files. A failure such as `segment 107 of cluster 9 (at byte 999501932)
does not authenticate: the file was changed` identifies where to inspect the
original input. Check its pin before retrying.

`oneios_image::aea_decrypt::aea_decrypt(&str, &str, &AeaOptions)` returns
`Result<AeaDone, Fail>`. Options include `key` (`Service` with optional cache,
`Pem` or `Raw`), `jobs` (0 inherits), `resume`, `plain_sha256`, `log` and
`embedded`. Standalone steps are `key`, `check` on resume, `decrypt` in plain
bytes and `place`. Space covers remaining bytes. Embedded requests use the
caller's space check and progress. Results include `out`, `bytes`, `sha256`,
`encrypted`, `resumed_from`, `key_from` (`service`, `cache`, `archive`, `pem`,
`given`, `none`), `compression`, `checksum`, `segment_size`,
`segments_per_cluster`, `clusters` and `already`.

<a id="image-build-the-whole-set-in-one-process-2026-11-21"></a>

## Build a local set

`oneios-tool build image` and `oneios-tool image build` use
[the same builder](../crates/oneios-imagebuild/src/lib.rs). Follow
[image preparation](../../../docs/build/image.md) for a complete build.
The app's [`make-image` request](serve.md#the-commands) uses the same library
with stage-relative inputs. Its default steps start no child processes.

1. Choose a dedicated workspace on the destination filesystem. The builder
   locks `WORK/.oneios-image-build.lock` and **deletes any existing `WORK/build`
   before checking space**, even with `--keep-work`. Use a new or empty set
   directory and new list and archive paths. Budget for separate input and
   archive volumes. The CLI's single assembly estimate uses the output volume
   and reserves another 256 MiB where free space is available.
2. Check the profile, kernel and plug-in targets. Set `RUNTIME` to the unpacked
   multi-profile runtime. The [default kernel](../../../kernel/release-kernel.txt)
   targets 24B156. For custom packages, find the 24A446 entry in `runtime.json`.
   This example uses local 24A446 inputs and repository pairing records, forces
   kernelcache decoding and leaves an unpacked test set without hooks or service kits.

   ```sh
   oneios-tool build image 'profiles/ios-27.0.1-iPhone18,2.toml' --repo . \
     --indir inputs/24A446 --out out/image/24A446-test --no-fetch \
     --xnu "$RUNTIME/kernel/24A446/xnu.macho" --kernelcache - \
     --no-tweaks --no-fairplay --no-sapd
   ```

3. Require exit 0. Check the reported iOS build, file count, bytes,
   `manifest.json`, `kernel.kc` and `data.seed` hashes, time and peak memory.
   Exit 1 indicates failure, 2 a refusal with a code, 3 a usage error.
   A pack or archive verification failure can leave the assembled set.

### Inputs and options

| Options | Resolution and limits |
|---|---|
| `PROFILE` or `--profile PROFILE` | One profile file. `duo`, `24B91034` and `ios-27.2.1-24B91034` select the iPhone19,4 profile. |
| `--repo DIR`, `--indir DIR`, `--out SET`, `--work DIR` | Repository defaults are `inputs/BUILD` and `out/image/BUILD`. Explicit options win over `INPUTS` and `OUT/BUILD`. Without a repository, supply both paths. Work defaults to `.SETNAME.work` alongside the set. |
| `--source URL` or file, `-j N` / `--jobs N`, `--resume` | Override IPSW source, fetch concurrency (default available CPUs) and retention of partial downloads. `--no-fetch` requires local inputs. Encrypted members can still require a key-service request. |
| `--kernel-kc FILE` or `--kernel FILE` | Use an existing collection, default `out/kernel/BUILD/kernel.kc` with `--repo`. `--no-kernel` makes an unbootable set. `--xnu FILE` instead runs [prelink](#prelink-inputs). |
| `--vm-backend` | `xnuhost` by default. `auto`, `kvm` and `gunyah` write `hw-backend=auto` and require an appropriate native VM kernel. Hosted records or `--xnu` normally fail. `--allow-hosted-kernel` is a test override. |
| `--helpers DIR`, `--metal-plugin BUNDLE`, `--camera-plugin DIR`, `--no-camera` | Repository builds prefer matching `out/guest-BUILD` plug-ins for iPhone18,2 and iPhone19,4, then `out/userland`. Explicit paths override `ONEIOS_METAL_PLUGIN` and `ONEIOS_CAMERA_PLUGIN`. See [Metal target checks](package.md#hook-api-1). |
| `--scale 2` or `3`, `--tweaks-config DIR`, repeated `--tweak-arg ARG` | Pass [hook options](package.md#image-tweaks). `--camera-most-compatible` needs camera and tweaks on 24A446, 24B156, 24C69 or 24B91034. |
| `--no-tweaks` or `--no-hook` | Skip the hook. **Local kits have independent switches.** With `--repo`, supply [CoreFP and SAPD](corefp.md#placement-and-sapd) or explicitly omit them with `--no-fairplay` and `--no-sapd`. `--patch-fairplay [DIR]` uses `COREFP_SRC`, then `inputs/corefp` or `out/corefp` by default. `--patch-sapd [DIR]` defaults to `out/sapd` and leaves the OS launchd cache unchanged. |
| `--hook FILE`, `--os-root DIR`, `--systemos-root DIR`, `--app-root DIR` | Run a trusted Hook API 1 executable. Supply readable trees or allow read-only mounts with Linux `apfs-fuse` or macOS `hdiutil`. `--os-root` can also replace direct OS reads. |
| `--seed tar` (default) or `--seed apfs` | [Raw APFS seeds](../../../docs/image-format.md#optional-raw-apfs-seed) require macOS and root. |
| `--pack`, `--no-pack` | Opt in to writing and verifying the profile-named archive beside the set. Requires `zstd`. A different set name can still resolve to the same archive path. |

### Prelink inputs

`--xnu FILE` takes **one** source of matching pairing records.

- `--repo DIR` selects `kernel/unixnu/profiles/os/*-BUILD/profile.toml`,
  `kernel/prelink/reviewed-BUILD-v54.json`, matching `lead/` then `user/`
  records, `pairs-BUILD.json` and `stubs-BUILD.json`. XnuPrelink comes from
  `external/XnuPrelink` or the Droid-VM-UniXNU kit.
- `--kb DIR` reads `profile.toml`, `reviewed.json`, optional `lead.json` and
  `user.json`, `pairs.json`, `stubs.json` and `match/`.
- Override or supply all of `--prelink-profile`, `--reviewed`, `--pairs`,
  `--stubs` and `--xnuprelink`. Repeated `--more-reviewed` replaces the
  supplemental list. `--kernelcache FILE` selects decoded bytes. Otherwise
  the builder can reuse `kb/kernelcache.macho` or
  `out/kernel-inputs/BUILD/kernelcache.macho`. `--kernelcache -` forces
  decoding. The [prelink](prelink.md) checks the profile pin.

### Stages and recovery

| Progress | Writes and checks |
|---|---|
| `check`, `directory`, `download`, `decrypt` | Validate inputs and room, lock the input workspace, fetch or reuse members. Embedded AEA resumes, caching under `INDIR/.aea-keys`. For AEA or UDIF, record the plain image in `inputs.json`, then remove its `.aea` or `.dmg` source. This can happen with `--no-fetch`. |
| `place`, `data` | Hard-link images and trust files where possible, else copy. Treat both names as immutable. Check APFS and extract OS `/private/var` with metadata in tree-copy order (0700 directories, 0600 files, whole-second times, links, three storage-only xattrs excluded). |
| `tweaks`, `seed` | Apply policy and ownership, record hook and executable hash, summary and available repository commit and dirty state. Stage enabled kits, create `data.seed`, copy the overlay, discard the copied tree. |
| `kernelcache`, `kernel-check` … `kernel-place` | Decode if needed, then run the 16 prelink stages including import audit and stub checks before accepting a new collection. |
| `manifest`, `verify`, `lists` | Write hashes and manifest, verify the full set, then place the set and sorted lists. A56 adds owner trust before verification and the unlisted GPU sidecar after it. |

`--sums-list FILE` writes `SHA256  PATH` and `--ids-list FILE` writes
`DEV:INODE:SIZE:MTIME PATH`, including `manifest.json`, present session files
and applicable sidecars. Each replaces its destination via a 0600 part.
Use distinct fresh files. Cleanup can restore an old list's length without
restoring its contents.

The builder renames a new set as a whole or moves entries into an existing
empty directory individually. On failure or cancellation during assembly,
cleanup attempts to remove placed files and temporary work. Completed
inputs and conversions persist. `--keep-work` retains work until the next build.
A pause interrupts fetch transfers and holds assembly between stages.

<a id="seed-pack-where-the-time-goes"></a>

## Seed packing

`ONEIOS_IMAGE_TIMING=1` shows metadata, listing, stat, headers and write
times. [Seed packing](../crates/oneios-image/src/seed.rs) reads metadata while
listing the tree and computes member offsets up front. Workers group headers
and small files into about 4 MiB per buffer. Files ≥1 MiB use Linux
`copy_file_range` where possible, otherwise reads and positioned writes.
Pre-sizing the fresh output leaves padding and the end blocks zeroed.

`ONEIOS_SEED_SINK=write` is the default. `plain` forces the macOS-style
fallback. `map` can parallelize writes to shared pages, but a full filesystem
can terminate the process with `SIGBUS`. The three sinks produced the same
`d9a7c0ae…` on the original 24A446 tree (20,798 entries, 6,002 files,
243 large files holding 1.0 GB of 1.2 GB).

[Three-run measurements](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/tools/oneios-tool/commands/image.md#L231-L279) on idle four-CPU Linux x86-64,
2026-11-12, used a SATA SSD with btrfs `compress=zstd:3` and a 256 MB dirty
limit. Buffered writes serialized on the output file lock. A cold read took
5.9–6.4 s even with multiple readers. Cold seed creation to tmpfs took
5.8–6.0 s in Rust and 8.2–9.7 s previously.

| Warm-cache operation | tmpfs | Disk |
|---|---:|---:|
| Read all files | 0.19 s | — |
| Copy finished seed without reflinks | 0.35 s | 2.4–3.0 s |
| Original writer | 1.84–1.86 s | 3.8–4.3 s |
| Single-writer Rust (`8cc763e`) | 0.53–0.56 s | 2.4–3.5 s |
| Positioned writes | 0.43–0.45 s | 2.5–2.7 s |
| Mapped output | 0.28–0.29 s | 2.3–3.7 s |

## Historical validation

These are 2026 host results under the stated conditions. See [test coverage](tests.md)
for current checks. [APFS copy tests](../crates/oneios-image/tests/apfs_copy.rs)
compare 1, 2 and 8 workers, partial trees and cancellation. UDIF fixtures cover
each chunk type, bad pins and CRCs, absent APFS and missing trailers.
[Service tests](../crates/oneios-tool/tests/serve.rs) cover free-space refusals, pause, cancel,
resumption, cleanup and local AEA service requests with and without fetch.

- [Nov 12 comparison](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/tools/oneios-tool/commands/image.md#L194-L230) on Linux matched 138 fixtures
  and 35 real cases on a 13-file, 17,766,460,758-byte set. Missing `kernel.kc`
  changed the diagnostic, both exits 1. Whole-volume `apfs-owners` went from
  385.1 to 2.7 s. Complete runs took 207.9 vs 131.3 s, then 253 vs 152 s.
- [Nov 15 APFS copy](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/tools/oneios-tool/commands/image.md#L32-L57) on four Linux CPUs matched
  byte-for-byte. `/usr/libexec` to tmpfs (644 files, 486,030,196 bytes, 637
  compressed, `c6450f46…`) took 1.45 s serial and 1.39/0.75/0.59 s with
  1/2/4 jobs. `/usr` to SSD (2,658 files, 1,208,652,431 bytes, 2,505
  compressed, `20142944…`) took 3.15 and 2.83/2.23/2.65 s. The 78,135,296-byte
  24A446 IM4P matched the Mac pin (`349c4692…0c57e3`) in 0.7 s. No same-host
  decoder comparison ran.
- [Nov 21 AEA checks](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/tools/oneios-tool/commands/image.md#L163-L194) on Linux i9-12900H (20 CPUs,
  SHA-NI, 96% full NVMe btrfs) matched both 24A446 plain images after a
  three-minute fetch. A wrong key and one changed byte at offset 1,000,000,000
  failed authentication and left no output. Fourteen synthetic tests covered
  compression, checksums, authentication, size errors, keys and cache, pinning,
  resumption and early worker failure with 1/2/8 workers. The service tested
  `exists`, `mismatch`, `auth` and `usage`. No phone run.

| AEA output | Wall time | Peak RSS |
|---|---:|---:|
| SystemOS, 6,157,238,272 bytes (`a41d72a6…ba11a4b`) to disk | 17.6 s | 56 MB |
| SystemOS to tmpfs, 8 workers | 3.1 s at 515% CPU, 6.7 s under load | 53 MB |
| SystemOS to tmpfs, 1 worker | 25.1 s at 101% | 19 MB |
| OS, 10,359,930,880 bytes (`bba6accc…3522ed4`) to disk | 17.8 s at 150% | 54 MB |
| SystemOS via `serve` with service key | 12.8 s | 57 MB |

### Build results

[Nov 21 Linux builds](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/tools/oneios-tool/commands/image.md#L315-L352) used 20 CPUs, 30 GB RAM,
cached 24A446 inputs and the v0.1.12 kernel (`326e2144…`). Hard links reduced
the space estimate to 3.2 GB. The seed took 1,231,912,960 bytes, collection
96,206,848 bytes, temporary tree 1.2 GB and decoded kernelcache 78 MB.

| Case | Time / peak RSS | Comparison |
|---|---|---|
| Prepared inputs, no hook | 19.2 s (53 CPU s) / 1,066 MiB | All 16 files matched, including `276aadac…`. Separate prelink and assembly took ~14 + 15 s. |
| Remote directory and CRC check | 29.8 s / 1,065 MiB | Same files, unchanged `inputs.json`. |
| Simulated app stage | 37.6 s | 15 files identical. Only `profile.file` differed in the manifest (comma replaced with hyphen). One space event for 3,202,307,260 bytes. `bye` reported one thread, no children. |
| With tweaks | 21.3 s / 1,061 MiB vs 25.2 s | Only hook provenance differed across 21 files. |
| Encrypted members and supplied collection | 51.6 s / 1,041 MiB | OS service key reused from cache for SystemOS. All three images, chunk lists and trust files matched. |

<a id="the-image-set-without-pythons-bytes-2026-11-21"></a>

### Seed compatibility

[The writer comparison](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/tools/oneios-tool/commands/image.md#L353-L399) across `e5cb74a` and the
new JSON, tar and plist writers verified both 22-file sets (20.1 s / 1,019 MiB
vs 17.5 s / 1,018 MiB). All 20,851 tree entries matched, including metadata.
Three binary plists in `mobile/Library/Preferences` changed encoding only
(`.GlobalPreferences`, `com.apple.springboard` and `com.apple.migration`).
The seed changed from `27ec4e10…` to `5406d527…`, tweaks manifest
`a62d5d80…` to `deacce95…` and manifest `f8320c5d…` to `a4c8bbd1…`.
The collection and other 18 files matched. Verification also accepted the
Nov 11 set (20 files, 17,859,859,715 bytes). The host unpacker handled xattrs,
non-ASCII and 127-byte names and a link.

A historical **emulated host boot** with a new store, 8 CPUs and 4 GiB logged
`OneiOS Data: seed verified` at +158 s (6,032 files, 1,252,792,964 bytes,
14,818 directories, one link, no xattrs), SpringBoard +257 s and
`guest ready: first frame (it has content)` and `session/ready` +372 s.
The earlier set reached SpringBoard +217 s and ready +314 s under lighter load.
The 900 s timeout ended the run cleanly without panic or jetsam. `lsd` and
`rapportd` remained busy. The `rapportd` loop was unresolved in both runs.
