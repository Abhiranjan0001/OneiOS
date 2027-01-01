# Android app protocol

[CLI reference](../README.md) · [Phone operations](phone.md) · [Protocol implementation](../crates/oneios-serve/src/lib.rs)

The Android manager runs `oneios-tool serve` as root once per flow.
It sends UTF-8 JSON lines to stdin and reads events from stdout.
Use [host commands](phone.md#phone) for interactive device work.
Keep the service pipe private. A trusted client can request reads outside
the stage, replace outputs and modify a copied Data tree.

<a id="serve-one-process-for-the-app-the-protocol"></a>

## Start a flow

1. Launch one executable, without JNI. Keep stdin open until every requested
   operation has a final event. For a local protocol check, use
   `oneios-tool serve --request '{"id":"1","cmd":"ping"}'`.
2. Read `hello` first. Require `proto: 1` and check `cmds` before using features.
   Check `tool` and `kb` separately. `tool` comes from build-time `ONEIOS_VERSION`
   or the crate version. Releases through v0.1.16 also reported `0.1.0`
   ([issue #75](https://github.com/akshaynexus/OneiOS/issues/75)).
   `kb: 2` means pairing fixtures suffice in the matcher directory. Missing
   `kb` identifies legacy format 1 with additional source requirements.
3. Record `pid`, `stage`, `jobs`, `nice`, `realtime`, `note` (scheduler action),
   `idle`, `thermal` (array or null) and `battery_min`. Use request IDs to
   associate responses. Send a separate line for each operation.

| Option | Default and behavior |
|---|---|
| `--stage DIR` | `/data/local/tmp/oneios`. Contains session state, control files, runtime, images and logs. |
| `--allow DIR` | Repeat for each extra writable directory. Use absolute paths without `..`. The tool checks the resolved nearest existing ancestor. A destination must lie strictly below a root and cannot itself be a symlink. |
| `--idle SECONDS` | 300. Count from the last input or completed request only while idle. Zero disables idle exit. |
| `--jobs N` | 1–8, default online CPUs up to eight. Request workers share a dedicated Rayon pool. Transfer and hashing threads are separate. |
| `--nice N` | 10–19, default 10, set before starting threads. A FIFO or RR process returns to `SCHED_OTHER`. |
| `--thermal A,B,C,D` | Defaults `44,46,45,50` °C. Case pause/stop, then battery pause/stop. Each pause must be below its stop, all in 0–120. `off` disables these temperature checks. |
| `--battery-min PERCENT` | 10 (0–100). Below it while discharging, refuse or stop heavy work. Zero disables this check. |
| `--request JSON` | Repeat for one-shot submission in argument order. No stdin. Only regular requests, `ping` and `health` qualify. Read every result even when the final exit is 0. |
| `--sys-root DIR` | Test files for `/sys`, `/proc` and `/dev/cpuset`. |

<a id="why-json-lines-not--lines"></a>

## The lines

Send one JSON object per LF-terminated line. JSON preserves paths with spaces,
arrays, numbers and arbitrary messages across the Rust `serde_json` and Kotlin
`JsonRead` readers. The root script's `@@RESULT`, `@@OK`, `@@REFUSED` and
`@@FAILED` responses use a separate protocol (`RootReply.kt`). Ignore launch
banners. Service output starts with `{"ev":`. During requests
[the capture layer](../crates/oneios-serve/src/capture.rs) converts stdout
and stderr from steps to `line` events.

- Each request has `id` and `cmd`. Use 1–64 ASCII letters, digits, dots,
  underscores or hyphens for `id`. An unsigned integer ID comes back as text.
  Reuse the ID only after its last event. A duplicate returns `error` with
  `code: duplicate` and leaves the first request active.
- Ordinary requests accept `jobs` (1–8, capped by the process limit) and
  `lines` (unsigned, default 5,000). Use only the documented keys. Unknown
  keys normally cause `refused` with `usage`. `ping` and `health` take no
  extra keys. Controls use the target's ID.
- One ordinary request runs at a time. The FIFO holds 32 more. A further
  request receives `busy`. `ping`, `health`, `cancel`, `pause` and `resume`
  bypass the queue.
- Invalid JSON, nonobjects, bad IDs and missing commands produce `error` with
  `text`. Keep each request within 1 MiB. An oversized unterminated buffer is
  dropped with `error`. Blank lines and an unfinished last line at EOF are ignored.

### Request events

Each row below describes `ev`. Request events carry `id`. Some commands skip
steps or produce no progress. Use the terminal result to decide success.

| Event | Fields and interpretation |
|---|---|
| `queued` | `cmd` and `ahead` including the active request. |
| `start` | `cmd`, effective `jobs`, ordered `steps` with `step` and display `text`. |
| `step` | `step`, `n` (normally one-based), `of`, `text`. The next step or terminal event closes the current step. |
| `space` | `path` or nearest existing directory, `need`, `free` and `reserve` in bytes. `free < need + 268435456` triggers `space` refusal. |
| `progress` | `step`, `done`, `total`, `unit` (bytes or ms), optional `items_done` and `items_total`. Zero total is unknown and omits `percent`. Otherwise percent has one decimal. After 1 s of measurable work, `rate` gives smoothed units/s. With work remaining, `eta` rounds remaining step seconds up. Start, end and up to four interim updates/s, suppressing repeated counters. |
| `row` | `kind` plus the command's fields. A row alone does not signal completion. |
| `line` | `stream` (`out` or `err`), `text` truncated at 4,000 characters, `cut: true` if shortened. `lines_dropped` on the terminal event counts lines beyond the request limit. |
| `heat` | `state` (`paused` or `resumed`), `why` (`case` or `battery`), `text` and available `case`, `battery`, `level` and `charging` readings. |
| `net` | `state` (`waiting` or `resumed`), `text` and [retry details](#network-retries). |
| `paused`, `resumed` | Immediate control response with `text` plus `step`, `done`, `total` and `unit` when the current step counts work. |

### How it ends

Expect one terminal event per accepted operation. Each includes `id`, `cmd` and
`text`. One-shot mode reports the status for the **last submitted ID**. Give
each request a distinct ID. Command-line errors or malformed or unknown one-shot
requests produce stderr and status 3 before `hello`. Startup I/O failures can exit 4.

| Terminal event | One-shot exit | Additional fields |
|---|---:|---|
| `ok` | 0 | `seconds` and command results. A late cancel can still end in `ok`. |
| `refused` | 2, or 3 for `usage` and `unknown` | `code` gives the reason. Resolve the stated condition before retrying. |
| `failed` | 4 | `code` is `io`, `internal`, `network`, `changed` or `failed`. |
| `cancelled` | 5 | `by` is `request`, `eof` or `sigterm`. `removed` counts temporary paths cleaned up. |

Common refusal codes include `usage` (invalid key, type or combination),
`unknown` (command), `busy`, `outside`, `not-found`, `exists`, `space`, `session`,
`heat`, `battery`, `mismatch` (pin, length, CRC or content), `auth`, `input`,
`apple-file` and `audit`. Use `text` for the affected path or step. Older
implementations may return `not-ported` for unavailable image steps.

1. `{"cmd":"cancel","id":"7"}` removes a queued request immediately or signals
   a running one at its next check between blocks, files, kexts or steps. Work
   continues with the next queued request. Cancellation cleans registered
   temporary paths. **Completed outputs, in-place writes and independent list
   updates can remain.** Inspect them before retrying.
2. Closing stdin cancels unfinished and queued requests (`by: eof`).
   SIGTERM, SIGINT and SIGHUP use `sigterm`. A broken stdout also ends the
   process, without readable replies. An already-issued terminal event counts
   as complete even while the worker cleans up.
3. On orderly shutdown expect `bye` with `why` (`eof`, `idle`, `sigterm`,
   `requests` or `stdout`), `requests` (terminal events), `cancelled`,
   `children` and, where available, `threads`. Normal Linux/Android shutdown
   reports one thread and zero children. Stream mode exits 0 on orderly
   completion or 5 if shutdown cut requests short. Inspect individual failures.

Stop checks normally occur between 64 KiB–1 MiB blocks. Network waits wake
immediately. Silent reads, system DNS/connect and a running prelink step can
delay stopping. A four-CPU host measured 4.2 CPU seconds for `match`.
After a 10 s shutdown grace period, forced exit attempts temporary cleanup,
emits `cancelled` with an empty `cmd` for unfinished work and marks `bye`
`forced: true`. This path lacked a forced-timeout test. SIGKILL or a restart
can leave all partial files. Preserve them until the recovery choice is clear.

<a id="downloads-on-a-mobile-network-pause-resume-retries-parallel-ranges"></a>

## Transfer controls and recovery

Use `"resume":true` in the original request for work that must survive
interruption. Keep the same source, destination, member name and trusted digest.
A request can be pausable without retaining a cancelled transfer.

1. Send `{"cmd":"pause","id":"7"}` to the running `download`, `zip-get`,
   `fetch` or `make-image`. Expect `paused` even on a repeated pause. It
   keeps its queue position and holds the idle timer. Transfer accounting
   freezes at `done`. An outstanding read may finish, but uncounted bytes
   are excluded. The saved state can lag the acknowledgement until sync.
2. Send `{"cmd":"resume","id":"7"}` to continue. Network retry count and
   give-up timing restart. A pause during integrity checks or placement
   can let that step finish. Assembly pauses between steps. Even a pause
   at the last byte can hold the final response.
3. To free the queue, cancel and submit again later with `resume` enabled.
   A control `error` includes `id`, `text` and `code`. `no-such-request`
   means no live target, `not-running` means queued, `not-pausable` means
   unsupported or finishing, `not-paused` means no hold to release.

### Partial files

| Case | Behavior |
|---|---|
| `download` | `OUT.part`, `OUT.part.state`. Resume defaults to false and discards previous parts. True keeps them on cancellation, interruption or network failure. A completed SHA-256 mismatch clears both. |
| `zip-get`, `fetch` | Stored members use `NAME.part` and a matching `.state`. Deflated members use `NAME.deflate.part` and its state, then inflate into `NAME.part`. `resume` defaults to false and controls retention on early exit. The reader can still reuse valid existing ranges. A bad CRC or size invalidates state. A pin mismatch can leave a `.bad` file. |
| `make-image` | Fetch resume defaults to true. Decryption has [separate resume state](image.md#read-an-apple-encrypted-archive). Completed inputs remain. |
| Paused transfer stopped by EOF or signal | In-flight transfer parts can survive even without `resume`. An explicit cancel normally removes them unless resume was enabled. |

The [transfer state](../crates/oneios-image/src/transfer.rs) is a single JSON
object. This example has two completed ranges.

```json
{"v":1,"source":"https://host/xnu.macho","what":"file","size":104857600,"etag":"\"6917a5c1-6400000\"","last_modified":"Sat, 14 Nov 2026 21:41:21 GMT","offset":0,"length":104857600,"ranges":true,"done":[[0,58720256],[67108864,71303168]]}
```

- `source` is the URL or local path. `what` is `file` or `member CRC32 NAME`.
  `size` describes the source, including the whole archive for a member.
  `offset` and `length` describe the packed region or the entire file.
  `done` holds sorted merged half-open ranges relative to `offset`.
  `ranges` indicates server support. The v1 state records completed byte
  intervals. The next request recalculates piece boundaries.
- Resume checks version, identity, size, region, validators and part length.
  `etag` and `last_modified` preserve header values or null. Local files use
  modification time in nanoseconds. Without either remote header the only
  change detector for that URL is size. Always check the final digest.
  Invalid state or changes trigger `starting again from the first byte`.
  A changed ETag or total during a range request can produce `failed` with
  `changed`. Old `.part.done` chunk lists are discarded.
- The writer syncs part data first, then writes, syncs and renames
  `.state.tmp` at startup, about every 3 s during progress, on pause and
  at completion or interruption. A crash can cost the latest unsaved bytes.
  A download hashes the contiguous prefix back from disk as it grows and
  rehashes existing data on resume. ZIP checks CRC-32 on the completed
  member while inflating when needed. Successful placement removes state.

### Network retries

Use HTTPS or absolute local file paths. Loopback HTTP is available for fixtures.
The [transfer client](../crates/oneios-image/src/transfer.rs) uses blocking
ureq 2 with rustls/ring. Its scoped workers join before the terminal event.
Remote sources need a HEAD response with `Content-Length`.

| Setting or event | Contract |
|---|---|
| `connections` | `download`, `zip-get`, `fetch` and `make-image`. 1–8, default 8, capped by request jobs and available pieces. |
| `give_up_s` | Same commands plus `zip-ls` and `aea`. 1–86,400 s, default 1,800. Exhaustion without new data gives `failed` with `network`. Manual or thermal holds and inter-member checks do not consume this budget. Replayed bytes cannot reset it. |
| `net`, `state: waiting` | A repeated failure without other connections delivering bytes. One event per consecutive `try` count, `next` seconds to retry (one decimal), whole seconds `left`, `why` (`dns`, `connect` including TLS, `timeout`, `dropped`, `server`), `error` and HTTP `status` when applicable. |
| `net`, `state: resumed` | First progress after waiting. `tries` counts failures and `waited` gives seconds. Silent retries still contribute to the result's `retries`. |

Each new HTTP Range request uses a fresh connection to preserve ureq's
read timeout. Addresses get 5 s each, with a 15 s client connect timeout.
Failed families go last. The last working address stays cached for 30 s,
cleared on failure. System DNS can take longer. A stalled read or write
times out after 5 s with a listener, 30 s standalone.

- Retry DNS, connect, TLS, stalls, drops, HTTP 408, 429 and 5xx. Other HTTP
  errors such as 403, 404 and 416 stop the request. Retry from the reached
  byte. Backoff starts at 0.5–1 s and doubles to 30–60 s by try 7. A longer
  integer `Retry-After` can extend it up to 60 s within the remaining budget.
  A first drop after ≥1 MiB of new data gets a silent 0.1–0.2 s retry.
  New bytes reset the count. Cancel and pause wake a waiting worker.
- A piece is a quarter of one connection's share, rounded up to whole MiB
  within 8–256 MiB (1 GiB, eight connections, 32 pieces of 32 MiB).
  `ONEIOS_FETCH_RANGE_MIB` lowers the cap for throttled connections
  (8–256, otherwise 256, from Clysmic590/OneIOS-s25plus).
  Connections write blocks in place in ascending piece order as workers free up.
- If a server ignores Range (200), a whole-file download uses one stream.
  `ranges: false` means a drop, effective pause or later retry starts again
  at byte zero. Progress can reset. A resume before the read notices a pause
  can preserve the stream. ZIP directory and member requests require ranges.

## Threads, nice, heat

Heavy work requires a stopped session and available thermal and battery
headroom. The service refuses `session` when `control/boot` matches
`/proc/sys/kernel/random/boot_id` and `control/state` is `starting`,
`running` or `returning`, or when `session/xnuhost.pid` names a live command
line containing `xnuhost`. Confirm device state separately before modifications.

The [job gate](../crates/oneios-common/src/job.rs) reads named files at the
start and at most every 2 s during work. Missing or invalid readings cannot
enforce a limit. An earlier root tree walk panicked a device on 2026-11-12.
The gate avoids walking `/sys` or `/proc`, leaving SoC trips to the kernel.

- Case uses `/sys/class/power_supply/battery/lrp`, falling back to
  `/sys/class/sec/sec-ap-thermistor/temperature`. Cell temperature uses
  `battery/temp` under power supply. Both use tenths of a degree (−40 to 200 °C).
  A paused sensor must drop **below** its threshold minus 2 °C to resume.
  The gate tests the case first, then the cell. A pause can precede evaluation
  of later limits. A stop returns `heat`.
- The low-charge check uses `battery/capacity` and `battery/status`.
  `Charging` and `Full` count as charging. A known low, noncharging reading
  returns `battery`. These limits govern service jobs. Android takeover has
  a [separate return safeguard](../../../oneos/startup.md).

## The commands

These tables give the [request keys and result fields](../crates/oneios-serve/src/cmds.rs).
A question mark marks an optional key. Use arrays where indicated by `[]`.
The `cmd`, `id` and common fields are implicit. **Heavy** commands run the
[session and temperature checks](#threads-nice-heat). Other requests still
require appropriate input and output paths. Use a fresh private directory.
Several commands can replace a file or discard a previous `.part`.

### Control and health

| Command | Keys | Result |
|---|---|---|
| `ping` | None | Immediate `ok` with `text: here`. |
| `health` | None | Immediate `ok` with `session`, available readings and `state` of `ok`, `pause`, `stop` or `unknown` (no readings). |
| `cancel`, `pause`, `resume` | Target `id` | [Cancellation](#how-it-ends) or [transfer control](#transfer-controls-and-recovery). |
| `wait` | `seconds?` (0–3,600, default 1), `heavy?` (false), `file?` (new temporary file) | Client test. Step `wait` reports ms. Returns `threads`, `nice` and `realtime`. |

### Downloads and imports

Use lowercase 64-character SHA-256 values and the [network keys](#network-retries).
Only `zip-ls` in this group skips heavy checks.

| Command | Keys | Steps and results |
|---|---|---|
| `download` | `url`, `out`, `sha256`, `bytes?`, `resume?` | `download` → `check` → `place`. Returns `out`, `bytes`, `sha256`. Fresh transfers also return `connections`, `ranges`, `retries`, `resumed_from` (bytes). Matching output skips the transfer and clears stale parts. A different existing output can be replaced. |
| `zip-ls` | `source`, `match?` (regex) | `member` rows with `name`, `bytes`, `packed`, `method`, `crc32`. Returns `members`. |
| `zip-get` | `source`, `outdir`, `members[]` of `{"member":"path","name":"basename"}`, `resume?` | `directory` → `download`. Omit `name` to use the basename. Choose distinct single filenames. Allow space for compressed and inflated data. `member` rows give `name`, `out`, `bytes`, `crc32`. Returns `members`, `bytes`. |
| `fetch` | `profile`, `indir`, `only[]?` (roles), `source?`, `resume?` | `directory` → `download`. [Profile checks and input records](package.md#ipsw-inputs). Empty or omitted `only` selects all roles. Returns `indir` and its total `bytes`. |
| `im4p` | `in`, `out` | `decode`. Allows for four times the input size. Returns `out`, `kind`, `bytes`, `sha256`. |
| `aea` | `in`, `out`, `sha256?` (plain pin), `key_cache?` or `key_file?` (PEM), `resume?` | `key` → `check` on resume → `decrypt` → `place`. [AEA checks](image.md#read-an-apple-encrypted-archive). Returns `out`, `bytes`, `sha256`, `encrypted`, `resumed_from`, `key` (`service`, `cache`, `pem`, `archive`, `none`), `compression`, `clusters` and `already`. |
| `receive` | `from` (regular file or FIFO), `to` (absent), `bytes`, `sha256`, `mode` (`"0644"` or `"0755"`), `name?`, `sums_list?`, `ids_list?` | `copy` → `check` → `place`. Waits up to 30 s for the first FIFO data. Copies the announced length into `to.part` and hashes in one pass. Checks size and digest before setting mode and renaming. Returns `to`, `bytes`, `sha256`. |

`receive` appends `SHA256  NAME` and `DEV:INODE:SIZE:MTIME NAME` to the
respective lists **after** placement. `name` defaults to the destination
basename. A failed append can leave the destination and only one updated
list. Check both lists and actual contents before continuing. An import also
requires the root script's [staging steps](../../../oneos/staging.md).

### Verify, inspect and copy

| Command | Heavy | Keys | Steps and results |
|---|---|---|---|
| `sums` | Yes | `dir`, `list?` (default `DIR.sha256`), `strict?` | `scan` → `hash`. Hash each listed file in parallel. `file` rows give `path`, `bytes`, `sha256`, `ok` or `missing: true` with `ok: false`. Differences yield `mismatch`. Strict also refuses unlisted files. Returns `files`, `bytes`. |
| `hashes` | Yes | `image`, `out`, `chunk?` | `hash`. Power of two, 4 KiB–2 GiB, default 1 MiB. Writes a chunk list, returning `out`, `bytes`, `sha256`, `chunks`. |
| `verify` | Yes | `set`, `quick?` | `verify` checks a [set folder](image.md#image) against its manifest. Quick skips payload checks. Returns `set`. |
| `package-check` | Yes | `dir` | `check` uses [runtime package policy](package.md#file-policy). Returns `dir` or refuses with `apple-file`. |
| `apfs-ls` | No | `image`, `path?` | `entry` rows give `name`, six-digit octal `mode`, `uid`, `gid`, `bytes`. Returns `entries`. |
| `apfs-copy` | Yes | `image`, `src`, `dst` (absent) | `scan` → `copy` → `place`. Clears `dst.part` before use. Returns `dst`, `files`, `bytes`, `compressed`, `skipped`. **Check `skipped` even after `ok`.** |

Both APFS requests accept `volume` as text (number or name), `newest` or a
numeric `checkpoint`, never both checkpoint selectors. The built-in reader
needs no mount. `sums` accepts `SHA256  PATH` with two spaces and a relative
path. It reads actual file contents, unlike [`phone sums`](phone.md#phone)
which prints stored runtime hashes. Stand-in results matched `sha256sum` and
the hosted `kernel.kc` reading.

### Prepare an image

All commands in this section are heavy. Use a disposable workspace and
matching trusted inputs. Completion prepares local artifacts only.

**`tweaks`** runs `tweaks` → `place`. Provide `data` (an existing copy of
`/private/var`), `overlay` and exactly one of `os_root` or `os_image`.
Only the latter takes `os_volume` as text. The request modifies Data in
place. Its space allowance includes supplied helpers and plug-ins plus 16 MiB.

- Optional keys are `build`, `device` (fallback `ONEIOS_DEVICE`), `helpers`,
  `metal_plugin`, `camera_plugin`, numeric `scale` (2 or 3), `config` (default
  embedded), `args` (for example `["--group","fewest"]`), `owners` (append)
  and `info`. Invalid roots, plists, groups, signatures and target records
  can give `input`.
- [Hook API 1](package.md#hook-api-1) writes `OVERLAY/userland` with
  `boot-contract.json`, `owner-trust.json`, `report.json`, `report.txt`,
  `tweaks.manifest.json`, `xnuhost.conf` (scale and, outside 20F66, `pen=auto`)
  and `bin/oneios-seed` when available. Reports also appear as `line` events.
  `off` rows give `item`. Returns `out`, `build`, `disabled_jobs`,
  `owner_cdhashes`, `first_start_unpacker`, `off` and `not_found` counts.

**`prelink`** takes `kernel`, `kernelcache` and `out`. Supply `kb` for
[the pairing files](image.md#prelink-inputs), or give `profile`, `reviewed`,
`pairs`, `stubs` and `xnuprelink` explicitly. Per-file keys override `kb`.
Optional `more_reviewed` is a list (otherwise available `lead.json` and
`user.json` from `kb`). `reference`, `oneios_commit` and `xnuprelink_commit`
are optional. Absent commits remain null.

The 16 [prelink stages](prelink.md) are `check`, `native-input`,
`merge-reviewed`, `roots`, `hosted`, `match`, `align`, `kclasses`, `structors`,
`vtables`, `emit`, `audit`, `stubs-check`, `record`, `hashes` and `place`.
Allow twice the kernel, the reference, four kernelcache sizes and 64 MiB
plus reserve. `OUT/work` is removed unless `keep_work` is true. After audit,
the collection, hash list and three records move separately. Check each
after failure. Success returns `kc`, `bytes` and `sha256`. **`stubs-check`**
takes `kc` alone, runs `check` and returns `kc` or refuses with `audit`.

### Make-image

`make-image` is heavy and pausable. Supply writable `indir`, `out` (new or
empty) and `work`, with optional fresh `sums_list` and `ids_list`. It
[clears `WORK/build` before checking space](image.md#build-a-local-set).
One `space` event covers assembly. Watch [the stages](image.md#stages-and-recovery)
for the operation that failed. Downloads and converted inputs can remain.
`keep_work` retains work until reuse.

1. Prefer explicit `profile`. The staged profiles under `runtime/lib/profiles/`
   include `ios-27.3-iPhone18-2.toml` (24C69), `ios-27.2.1-iPhone18-2.toml`,
   `ios-27.0.1-iPhone18-2.toml` and `ios-16.5-a56.toml` depending on the runtime.
   Without a profile, the service tries a sole TOML file, then a matching
   `INDIR/inputs.json` profile (commas become hyphens), then parseable IPSW
   profiles only. It narrows to available `kernel.profile` and
   `kernels[].profile` values (`ios-VERSION-BUILD`), iPhone18,2, 24C69,
   then 24B156, retaining candidates if a filter would remove all. No profiles
   gives `not-found`, ambiguity gives `usage`. Through v0.1.16 a multi-file
   directory alone could cause `usage` ([#75](https://github.com/akshaynexus/OneiOS/issues/75)).
2. `fetch`, `resume`, `tweaks` and `runtime_plugins` default to true.
   Optional `source`, `connections` and `give_up_s` control network work.
   `fetch: false` permits prepared encrypted inputs. `tweaks: false` uses
   the OS Data tree without hook changes. Supply `helpers`, `metal_plugin`,
   `camera_plugin`, `scale` (**string**), `tweaks_config` and `tweak_args`
   (array) as needed. Runtime plug-ins come from matching `metal.bundle`,
   `camera.path`, `metals` and `cameras` entries in `runtime.json`, using
   `oneios-target` to match device and build.
3. Provide `kc` for an existing collection or `no_kernel: true` for an
   unbootable set. Otherwise supply `xnu` or check the selected runtime kernel.
   A matching nondefault `kernels[]` entry wins over `kernel.path`.
   20F66 targets **24A446** regardless of archive order. Confirm that slot
   exists. Missing targets can fall back to the default.
4. Supply `kb` or verify, in order, `kbs[BUILD].path`, `runtime/lib/kb/BUILD`
   and legacy `STAGE/kb-BUILD` (nondefault) or `STAGE/kb`. An omitted build
   follows the default kernel profile, falling back to 24A446 for older records.
   `kernelcache` overrides `KB/kernelcache.macho`, then the writable stage
   cache, then decoding an IPSW member. 20F66 also checks the original
   `STAGE/kb/kernelcache.macho` first among writable caches. Verify the pin.
5. Check `files`, `format`, `version`, `build`, `out`, `bytes`,
   `manifest_sha256`, `seed_sha256`, `metal` and optional `kernel_sha256`.
   The first four supply `finish image FILES FORMAT VERSION BUILD` separately.
   For matching `metal_a56`, the service records CDHashes in owner trust before
   verification, then writes the GPU sidecar outside the manifest and includes
   it in stage lists. Reversing that order caused `not in the manifest:
   kernel.kc.gpuaddon` ([#87](https://github.com/akshaynexus/OneiOS/issues/87)).

### Logs, CPU and local reports

Only the two `ioslog` requests in this group use the heavy gate. [Named logs](../crates/oneios-common/src/logs.rs)
and [local readings](../crates/oneios-phone/src/local.rs) avoid adb, shell,
`ps` and Perfetto. Check the requested paths. The host's newer Treble log
selection does not apply automatically to these local reads.

| Command | Keys and results |
|---|---|
| `ioslog-boots` | `source` (Data image, log archive or folder), optional text `volume`. Step `read`. `boot` rows with `uuid`, `start`, `first`, `last` and `entries`, plus table lines. |
| `ioslog-show` | As above with optional `out`, `format` (`text`, `csv`, `jsonl`), `boot`, `since`, `until`, `proc[]`, `pid`, `subsystem`, `category`, `type`, `grep` and `sort`. [Filters](ioslog.md#read-an-image-or-archive) produce lines or replace `out`. `shown` row reports `entries` written and `of` read. Returns `entries` and, when writing, `out` and `bytes`. |
| `log-list` | `log` rows for eleven named logs and recognized files under `logs/`. Each has `name`, `path` and either `bytes` and `changed` or `missing: true`. Returns `logs` present. |
| `log` | Optional `file` (default `xnuhost`), `tail`, `grep[]`, `filters[]` (`panic`, `display`, `gpu`, `wifi`, `hid`, `mem`, `pen`), `markers`, `since` and `out`. Reads once, emits lines or replaces `out`. Returns `lines`, `matched`, `bytes` and optional `out`. Use [`phone log`](phone.md) for follow, save and analyze. |
| `log-summary` | `file` (log ID, `session`, `xnuhost-EPOCH` or absolute path) or `log_lines[]`. `complete` defaults to true for a file and false for supplied lines. Returns `summary` and optional `path`. See [summary fields](log.md#log). |
| `cpu` | `cpu` rows give `n`, `core`, `capacity`, `related`, `governor`, `max_khz`, `scaling_max_khz`, `cur_khz`, `capped`. Returns `cpus` plus report lines. Looks up CPU 0–7, boost, four cpusets and xnuhost `cmdline`, `status`, `cpuset` and `stat`. Reports process thread count, last CPU and nice. The adb form handles per-thread listing and traces. |

**`log-bundle`** builds a ZIP under `STAGE/work` and streams it locally.
Inspect the selected history and [redaction limits](log.md#redaction-and-bundles)
before sharing. The request itself sends nothing to the tracker.

1. Choose a nonempty `include` array of log IDs (also `session` and `feeder`)
   or `history_scope` (`latest` or `all`), never both. Omit both to include
   the session and five newest earlier sessions, updates, ioslog, switch,
   return, display, watchdog, USB and available guest daemon and Gunyah logs.
   An empty selection gives `usage`. No available input gives `not-found`.
2. Optional `report` is draft text (32 KiB). `redact` and `include_metrics`
   default to true. A single redaction engine covers the bundle. For private
   use, `max_bytes` caps selected source bytes (0 by default, no cap).
   Tracker mode requires redaction and applies [separate limits](log.md#tracker-limits-and-telemetry).
   A private unredacted ZIP can expose identifiers.
3. Reassemble `b64` rows by `n` starting at zero. Decode `text` (up to 64 KiB
   Base64 for 48 KiB raw). Require `ok` and match `bytes` and `sha256` before
   using the archive. Other fields include `raw_bytes`, `files` with `name`
   and `bytes`, `redactions`, and when available `missing`, `reductions`,
   `summary`, `metrics`, `metrics_json` and `attestation`. Temporary ZIPs
   normally disappear after streaming or cancellation.

### Attestation and telemetry

Supply `challenge_nonce`, `challenge_sig`, `challenge_expires` (strings) and
`challenge_difficulty` (unsigned, capped at 24) together for tracker mode.
`log-bundle` makes these optional as a group. **`report-attest`** requires all
four. Its text-only report omits the ZIP. The SHA-256 proof of work binds the
device fingerprint, applicable bundle digest and exact `metrics_json` digest.
Keep the original serialized string, limited to 64 KiB.

- `report-attest` returns `attestation`. `include_metrics` defaults to true
  for the latest redacted session diagnostics. False omits `metrics` and
  `metrics_json`. A separate `performance_only: true` request requires
  metrics and restricts them to performance samples with recorded runtime
  version and, when known, engine (`xnu`, `gunyah` or `ikernel`).
- Use **`telemetry-sessions`** to choose up to 32 retained closed sessions,
  newest first. It returns `sessions` with `id`, nullable `runtime_version`
  and `runtime_engine` and local `fingerprint`, without log contents.
  [The preview](../crates/oneios-serve/src/telemetry_sessions.rs) uses length
  and 64 KiB head/tail windows. For long logs the final window may omit startup
  metadata. The fingerprint stays local and survives an unchanged archival copy.
- Pass `session_id` (default `session`) and `session_fingerprint` only in
  performance mode. The service reopens a regular file, checks identity,
  size, timestamps and fingerprint and returns a local `fingerprint`. Refresh
  selection after `session-changed`. Other refusals include `session-open`,
  `too-big` (32 MiB log or oversized metrics), `not-found` and `no-metrics`.

The service omits adb `phone`, `app`, `cycle`, `apfs-fuse` and
`prelink hosted --x18`. It starts no adb, Gradle, Git or `llvm-mc` for those
operations. [Host prelink](prelink.md) and [build](../../../docs/building.md)
document the separate tools.

## An example

Submit these three lines over a live pipe, with fresh, absolute paths.
The second request queues if the first is still running. Cancel targets
only the first ID. After terminal events for both operations, close stdin.

```jsonl
{"id":"1","cmd":"apfs-copy","image":"/data/local/tmp/oneios/image/os.img","src":"/System/Library/CoreServices","dst":"/data/local/tmp/oneios/work/CoreServices"}
{"id":"2","cmd":"sums","dir":"/data/local/tmp/oneios/image"}
{"cmd":"cancel","id":"1"}
```

A representative response excerpt follows. [The full exchange](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/tools/oneios-tool/commands/serve.md#L452-L473)
includes step and progress events.

```jsonl
{"ev":"queued","id":"2","cmd":"sums","ahead":1}
{"ev":"cancelled","id":"1","cmd":"apfs-copy","by":"request","removed":1,"text":"stopped; 1 unfinished file was removed"}
{"ev":"ok","id":"2","cmd":"sums","seconds":9.4,"text":"12 files, 17.9 GB: all as listed","files":12,"bytes":17859571712}
{"ev":"bye","why":"eof","requests":2,"cancelled":1,"threads":1,"children":0}
```

<a id="measured-on-the-linux-pc-2026-11-15-and-what-was-compared"></a>

## Historical validation

These 2026-11-15 results used a four-CPU Linux x86-64 host with a btrfs SATA
SSD, no SHA instructions (~235–250 MB/s per stream) and the 24A446 set.
The Android arm64 binary built (14.8 MB stripped). No phone or mobile-network
run established equivalent performance. Network handover, disconnected DNS
and phone prelink stop latency remained unmeasured.

[Service integration tests](../crates/oneios-tool/tests/serve.rs) covered
queueing, shutdown, invalid requests and [simulated network errors](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/tools/oneios-tool/commands/serve.md#L314-L362).
The expanded suite covered 27 process tests including seven transfer cases,
plus eight service, nine job, eight transfer, four ZIP and three local-form unit tests. Fourteen
stand-in checks covered both procfs modes. A later ID-reuse test enlarged the
gap after the last event with `ONEIOS_SERVE_TEST_LINGER_MS`. SIGTERM during
an APFS copy of `/System` returned 5 and left no copy. Normal `bye` reported
one thread and zero children.

- [Loopback fixtures](package.md#serve-local-test-files) verified no progress
  during a 1.5 s pause, matching saved bytes, cancel and pause during backoff
  in under 1 s, 2 s give-up, heat pause and refusal, no-range restart,
  ETag changes, CRCs and restart after EOF or SIGKILL.
- A separate Apple transfer listed the IPSW in 0.6 s and fetched BuildManifest
  in 0.8 s. A 23 MB kernelcache in three pieces resumed from 8 MiB after
  SIGTERM at 1.2 s and matched CRC-32. TLS resets recovered in four of ten runs.
- [Loopback speed tests](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/tools/oneios-tool/commands/serve.md#L363-L386) used 1 GiB random data,
  two runs within 0.1 s. Total time on tmpfs with 1/2/4 connections was
  4.31/4.31/4.33 s (transfer 0.68/0.46/0.40 s). On SSD, one and four took
  5.48/5.09 s. With drops every 2–6 MB, 270 and 254 resets took 41.1 and
  10.4 s respectively, down from 203.6 and 52.9 s with longer waits.

[Host command timings](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/tools/oneios-tool/commands/serve.md#L474-L503) used nice 10 and
`CPUWeight=10000` under load 25–30. Without the separate weight a 94 MB
`receive` took 58.6 s. Large files, disk bandwidth below 200 MB/s and ordered
SHA-256 limited gains.

| Request | One job | Four jobs | Evidence |
|---|---:|---:|---|
| `sums`, eight 150 MB files on tmpfs | 5.39 s | 1.53 s | 2.69 s with two. All matched. |
| `sums`, 22 files / 17.9 GB | 104.7 s | 92.2 s | All matched, largest file 10.4 GB. |
| `hashes`, 9,880 OS chunks | 81.6 s | 52.5 s | Identical list. |
| `verify` | — | 81.9 s | Format 1, 21 files. |
| `apfs-copy`, 644 files / 486 MB to tmpfs | 1.39 s | 0.59 s | Same `/usr/libexec`. |
| `apfs-copy`, 82 files / 7,312,005,844 bytes | 139.8 s | 116.3 s | Identical SystemOS dyld cache. Earlier 176.3 s. |
| `download`, 1.2 GB loopback | 7.46 s | 6.39 s | Identical bytes. Hashing took 5.2 s. |
| `receive`, 1.2 GB to disk | — | 9.8 s | Mode and lists matched the root script. |
| `prelink` | 14.84 s | 11.23 s | `ffbe95f7…` matched the 13.71 s reference. |
| `ioslog-boots` / `ioslog-show`, sparse 32 GiB | — | 3.2 / 0.4 s | 97,417 entries, 15,018,403 bytes. |
| `zip-ls` / `zip-get` / three-role `fetch` | — | 4.4 / 1.9 / 40.7 s | CRCs and pins matched. No IPv6 route. |
