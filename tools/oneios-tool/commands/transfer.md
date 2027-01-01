# Transfer and verify phone data

[CLI reference](../README.md) · [Phone](phone.md#export-one-boot) · [iOS logs](ioslog.md)

Use `oneios-tool phone pull-log DIR` for logs alone. Use `pull-data` for a complete,
stopped hosted Data store. `sparse-write` takes **local stdin**. Both commands can
overwrite output files. Protect private data, choose new paths and check free space on
the destination volume. There is no automatic disk-space check.

## Pull-data

1. Confirm the authorized rooted phone, return to One UI and leave iOS stopped.
   Check the source is `/data/local/tmp/oneios/data/data.img`. Keep output, partial
   files and reports together in a new private directory.

   ```sh
   umask 077
   mkdir -p out/private
   oneios-tool phone --serial SERIAL pull-data out/private/data-UNIQUE.img --ioslog
   ```

2. On interruption, retry the **same** command for the **same phone and unchanged
   store**. Keep `OUT.part` and `OUT.part.progress`. A progress-file lock excludes
   another writer. The header records source path, size, modification time and chunk
   size. It does not identify the device. A same-size change within the timestamp's
   precision can escape this guard.
3. Require `every chunk's sha256 is the phone's`. The [copier](../crates/oneios-phone/src/pull.rs)
   checks the final byte count and source metadata, syncs the partial file, renames it
   over `OUT` and removes progress. **Then** `--ioslog` runs `ioslog boots`, `checks` and
   `health`, writing `ioslog-health.txt` beside the copy. A later analysis failure can
   leave a valid completed image. Check the failed step before repeating a transfer.

| Option | Behavior |
|---|---|
| `--chunk MIB` | ≥1 MiB, default 256 (128 chunks for 32 GiB). Resume with the original size or omit the flag. |
| `--verify chunk` | Default. Hash each phone range before streaming. Skip all-zero chunks, leaving holes. Retry mismatches immediately. Saves a second phone read and compression for zero ranges. |
| `--verify end` | Stream all chunks, then obtain each phone hash. On resume, verify previously copied ranges before recopying bad ones. Verification modes can change across resumes. |
| `--retries N`, `--backoff S` | Five retries by default. Delay starts at 2 s and doubles up to 30 s. Exhaustion returns 1 with failing chunk and offset. |
| `--stall S` | Default 120 s without bytes, 0 disables. Allow enough time to hash a chunk. |
| `--restart` | **Discards both partial files** under lock. Use only after deciding to abandon the copy. |

The source size and mtime (`stat -c '%s %Y'`) are checked at start, after failed
attempts and at completion. Changes stop promotion. A mismatched header, chunk size,
part length or foreign progress format prevents normal resume. A missing progress
file or incomplete header starts over. Interrupted final lines are discarded.
Progress records are synced before continuing.

```text
copied INDEX LENGTH SHA256 BYTES-WRITTEN BYTES-OVER-ADB
verified INDEX SHA256
```

Each `adb exec-out` stream uses BusyBox dd (1 MiB blocks, seek with `skip` and `count`,
statistics suppressed) and gzip level 1. The decoder checks CRC, end and exact length,
writing only the requested range of the full-length partial file. After `fdatasync`
it hashes the range back, using `SEEK_DATA`/`SEEK_HOLE` to count holes as zeros.
A mismatch triggers a full read. A bad hole map disables that optimization for the run.
Retries punch or zero the range to remove stale bytes. Ctrl-C and SIGTERM report how
to resume. SIGKILL leaves the same recovery files without a message.

Progress every two seconds and per chunk distinguishes logical, written and adb bytes,
elapsed time and both rates. Final counters include copied, zero and retried chunks.
This run's wire count includes failed streams. A resumed run also gives prior chunk
count and successful whole-copy transfer bytes.

## Sparse-write

`oneios-tool phone sparse-write OUT [--gunzip] [--expect-size N]` **truncates OUT
before reading stdin**. A bad gzip stream or length mismatch can leave an incomplete
or wrong-size file. Verify size and contents before use. `--expect-size` checks decoded
bytes after writing. It supplies no checksum.

The [writer](../crates/oneios-phone/src/sparse.rs) reads 256 KiB, compares blocks with
zeros, writes contiguous data runs at their original offsets and sets the final length.
`statvfs.f_frsize` is typically 4 KiB. macOS uses at least a page (16 KiB on Apple
silicon). `memcmp` measured 10–25 GB/s against 1.1–1.4 GB/s for a byte loop.

| File system | Recorded behavior and limits |
|---|---|
| tmpfs, btrfs | Linux 7.3 x86_64 after fsync. Unwritten blocks stayed holes. btrfs `compress=zstd:3` counts precompression extents in `st_blocks`, `SEEK_DATA` and filesystem du. Written zeros can be 128 KiB `encoded` extents. |
| ext4, f2fs | Offline `mkfs.ext4 -b 4096 -d` and debugfs preserved bytes and 13 data regions in 14 extents, plus one extent block. Kernel drivers untested. `sload.f2fs` writes every block. |
| APFS | The format supports 4 KiB sparse extents (`j_file_extent_val_t`, `INODE_IS_SPARSE`). Howard Oakley's 2021 “Sparse files are common in APFS” and other macOS reports suggest writes fill preceding holes below ~16 MiB. Gaps ≥17 MiB survived. The original 9 MiB test lost 4 and 2 MiB gaps. Current Mac behavior remains unverified. |

On macOS the writer punches preceding holes after each write and the tail after
setting length, up to 64 MiB. `F_PUNCHHOLE` requires block-aligned offsets and lengths
(`EINVAL` otherwise). One failure warns and disables further punches. Bytes stay
correct. `ONEIOS_SPARSE_PUNCH=0` disables punching. `=1` enables it on Linux via
fallocate. Verify Mac hole retention, `SEEK_DATA` after `F_FULLFSYNC` and cost.
A thousand punches took 1.3 ms on tmpfs and 11–19 ms on btrfs.

## Transfer evidence

The [2026-11-13 record](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/tools/oneios-tool/commands/transfer.md) separates stand-ins from device measurements.

- Wireless adb on Mac failed twice with `reading the stream: incomplete deflate stream`
  in the earlier single stream, at 1.6 GiB/871 s (~1.8 MB/s) and 0.6 GiB/213 s of
  32 GiB. The resumable path still needs device tests of KernelSU BusyBox seek/hash
  support and rate, wireless interruption, verification modes and chunk size. At
  1.8 MB/s a failed dense 256 MiB chunk costs roughly two minutes.
- [Resume tests](../tests/phone/pull-resume.sh) passed 105 Linux/btrfs checks with host
  and stand-in procfs. A 40 MiB + 12,345 B fixture used eleven 4 MiB chunks, seven with
  data. Checks included 1/64/default sizes, short, broken, stalled and corrupt streams,
  retry exhaustion, signals, concurrent runs, changed source, mode changes, restart,
  orphan/foreign state, open sessions, bytes, allocation and cleanup.
  `SPEED=4096:280` resume timings and overlapping hash requests remain open.
- [Sparse comparison](../tests/phone/sparse-compare.sh) checked seven `debug mkstream`
  cases (runs, tail, zero, empty, lastbyte, dense and 64 MiB phone), raw and gzip.
  GNU `cp --reflink=never --sparse=always` comparison passed 28 checks. Earlier
  reference runs passed 35, or 41 including `SPEED=32768:2100`. `MAP=1` prints regions.
  The 154 MB runs case (100 B–70 MiB gaps) shrank from 50,331,648 B in 5 regions
  to 19,181,568 B in 13. At 32 GiB, allocation fell from 4.52 GB in 459 regions to
  2.18 GB in 3,648.
- Four sparse and three pull unit tests were among 11 phone crate tests. Sparse fixtures
  include 3/15/18/60 MiB gaps, block and read boundaries, tails and errors. Allocation
  tolerance is 16 blocks + 1%. Without Mac punching only gaps >32 MiB must survive.
  A 64 MiB no-hole test selects byte-only checks. The APFS model allocated 23.1 MB
  for 3.4 MB without punching and only data pages with it. Use
  `ONEIOS_SPARSE_TEST_DIRS` for colon-separated test volumes. For extent output,
  run `cargo test --locked --manifest-path tools/oneios-tool/Cargo.toml -p oneios-phone sparse -- --nocapture`
  on a host with space for disposable fixtures.

### Local measurements

Four-core i5-7500 under varying load (1–10). The 32 GiB input held 2.18 GB data
(1.22 GB gzip), the 4 GiB input 302 MiB (165 MB gzip). These are local reader rates.

| Precompressed input | Prior reader wall / CPU | `sparse-write --gunzip` wall / CPU |
|---|---|---|
| 32 GiB | 39.6 s (868 MB/s) / 22.1 s | 10.7 s (3,218 MB/s) / 5.0 s |
| 4 GiB | 2.6–2.9 s (1,486–1,633 MB/s) / 2.7 s | 0.6–1.1 s (3,803–7,469 MB/s) / 0.6 s |

Generation and gzip dominated live pipes. The new reader won three of four large
rounds (quiet runs 582 vs 517 MB/s) and four of five smaller ones (median 7.5 vs
8.1 s, source 7.9 s). Whole-pipe CPU was 62 vs 80 s including 56 s source.
Without gzip, 32 GiB took 36.4 vs 41.8 s (12.6 vs 16.1 CPU). See
[all trials](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/tools/oneios-tool/commands/transfer.md#L176-L213) for variability and page-cache effects.

On 4 GiB, zlib-rs used 0.48 CPU seconds vs zlib-ng 1.48, miniz_oxide 1.74,
zlib-rs without runtime AVX2 selection 1.9 and GNU gunzip 0.9. Reads of 64 KiB,
256 KiB, 1 MiB and 4 MiB cost 0.58, 0.56, 0.58–0.63 and 1.11 CPU seconds.
A second worker raised CPU from 0.54 to 0.72–0.86 s without improving elapsed time.
