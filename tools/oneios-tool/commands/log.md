# Host logs and GPU traces

[CLI reference](../README.md) · [Capture a session](phone.md#capture-a-session) ·
[Guest logs](ioslog.md) · [Redaction and bundles](#redaction-and-bundles)

Use `oneios-tool log` on a saved `xnuhost.log`. Identify the failing phase first,
then inspect the corresponding report. Review [kernel rollback](phone.md#hosted-patches-and-rollback)
before replacing a collection.

## Log

```sh
oneios-tool log summary xnuhost.log
oneios-tool log summary xnuhost.log --since +120
oneios-tool log timeline xnuhost.log
oneios-tool log diff before.log after.log
```

Text summary defaults to the last boot. `--all` includes each boot. Use `--since 4900`
for a log second, `--since +120` for a boot-relative second or `--last 60` for the
final minute. Windows filter problem and subsystem rows. Stages span the boot.
[`summary --json`](../crates/oneios-log/src/lib.rs) uses the app parser on the full input
and ignores these text selection options. It shares `stage`, `stages`, `panic`, `deaths`,
`end`, `summary_lines` and `vulkan_frame` with [serve](serve.md#the-commands).

1. Check the last `versions:` line, source line number and number of distinct versions.
   It identifies runtime/commit, kernel build, collection SHA-256, image and app code.
   xnuhost repeats it after `stopping:`. Pre-v0.1.19 logs may say `versions: no line`.
2. Compare host start, RAM lock, kernel, BSD root, launchd load/first line, first
   virtio driver, SpringBoard, backboardd, framebuffer, first swap, first frame,
   guest ready and first gesture. `timeline` adds return, spontaneous deaths, held or
   FAILED queues and dropped input. `diff` groups unique line kinds by `--words N`
   (default six, `--all` lists every kind).
3. Each host or iOS subsystem reports line and problem counts, last line and first
   problem. Encoder includes `encoder:`, `decoder:`, `media: 30 s` and `ONEIOS CODEC:`.
   Check `xnuhost E`, failures, drops, `none returned` and `died on its own`.
   Zero counts such as `0 failed`, `refused 0 calls`, `timed out 0` and
   `-no_slto_panic` are excluded. Compare panics, `sheng-exc`, fatal traps, jetsam,
   held virtio chains and gestures lacking frames.
4. Inspect the last record or head of the final `xnuhost !!` group. After OneOS
   0.5.80, `how xnuhost ended` reports the inner shell's `exit N` or
   `killed by signal S (NAME)`, sometimes the only SIGKILL evidence.
   `host short of memory at the end` means a shortage had no later recovery line.

### Native evidence

| Signal | Interpretation |
|---|---|
| `ikernel: started, pid` and `ikernel: end:` | Native kernel start and session end. The first `ikernel: kernel lock` timeout in the window includes time, line, lock address, waiting TID and relation to the full boot's first frame, even if missing. A long wait alone cannot establish deadlock. |
| `ikernel: jetsam:` | Count each `shed at memory level` once in summary and telemetry. Exclude termination requests and end-of-session cleanup. |
| `gpu-host:` | Includes supervisor errors. First host OOM has a separate line. If GPU-host exit triggered return, the app and JSON distinguish child status, even 0, from xnuhost's. Only true `vulkan_frame` establishes recorded direct Vulkan scanout in the latest boot. |
| Native deaths | First watchdog kill, abort with payload and breakpoint include counts and lines. Only final watchdog SIGKILL and abort are JSON deaths among these. A breakpoint can precede another exit. |
| Shutdown | xnuhost exit 4 can include a separate nonzero launchd exit. Clean guest shutdown needs PID 1's reboot request, launchd exit 0 and iKernel session exit 0. Verify Android return separately. |

### Detailed views

Pass one log after the view name. Table reports accept `--json` or `--csv`.

| View | Evidence |
|---|---|
| `cpu` | `oneios-cpu` per report and process. `perf: qos:` reports vCPU, E/P and realtime/UI/default/background wall shares. `thermal: N s clocks:` gives policy, CPUs, busy %, mean/top MHz, at-top and under-half shares (`-` if uncounted). Older logs can lack both tables. |
| `perf`, `thermal` | `perf: cpuN` includes `host_wait%` from schedstat (blank on older logs). Thermal shows level changes, cap steps and load. |
| `gpu`, `display` | Periodic GPU and display rows. Compare [native timing limits](native.md#native-benchmarks). |
| `mem` | `oneios-mem`, `oneios-wired`, `oneios-gpu-clients` and per-process Metal GM/GH/GK/GO/GP. Check top holders at minimum memorystatus available RAM. |
| `pen` | Four tables trace stages, early exits, in-range intervals and guest counts. Check details below. |

For S Pen, follow host detection, guest device, IC wake, transport, HID device,
driver, publication, backboardd, first event, in-range, frames and queue. Each stage
has count, time, source and text or `missing:` with a likely cause. Check
`pen: none found`, `pen=off`, `oneios-pen=1, but …`, `not published` and drops.
`pen: in range` gives ms, frames, hover/touch, strokes, peak pressure, height, tilt,
side button, unchanged, coalesced, subpixel hover and sent (`-` if missing).
Compare frames, HID reports, sent, pencil angles, unknown layouts, queued and dropped.
The frames line identifies the wrapper, unlike publication's `edge wrapper N`.
Search `ioslog show SOURCE --grep 'pencil digitizer'` for iOS evidence.

`log stacks LOG` groups user threads over time. Filter `--proc NAME` or `--thread 0xT`,
override automatic per-boot slide with `--slide HEX` and specify `--dsc DIR`,
`--index DIR` or `--summary`. It appends kernel panics unless `--no-sym` selects raw
addresses. `log panic LOG` and stacks take `--kc PATH` and `--kernel PATH` for
[matching kernel symbols](symbols.md#sym-kernel). Without a supplied or discoverable
collection under `out/kernel`, addresses stay unnamed with a reason.

### Thermal transitions

`oneios-tool log thermal LOG` groups the bridge records into five tables.

| Table | Fields |
| --- | --- |
| Transitions | New and previous level, triggering rule (`by`), case, SoC, zone and battery readings |
| Cap steps | Step, level and P-vCPU mask |
| Load | Host CPU, system/user/IRQ, swap in/out, xnuhost share, battery temperature, state and charging current, case, SoC and zone |
| Clocks | Per-policy `busy%`, `mean_mhz`, `top_mhz`, `at_top%` and `under_half%` |
| Spans | Changes, total and maximum seconds and share of boot per level |

A bounce means A → B → A with B lasting under 150 s. Near the case rule's
`SLEEPING` threshold, each cap change can move every vCPU. The 2026-12-03
S24 Ultra logs showed 15 entries and 12 exits at 47–50 °C. The host fixture
`thermal_report` checks this report.

## Warmup-select

`oneios-tool warmup-select LOG [--window START_NS:END_NS]… [--max-keys N]` reads
opt-in `pipeline-trace` records. It ranks distinct observed keys by total nonzero
first-use wait, breaking ties by first observation. Default 32, range 1–4096.
No matches means empty stdout. With no window, boot is included. Each entire wait
must fit one increasing CLOCK_MONOTONIC interval in nanoseconds. Overlaps count
once. Review before using as `hot.list` with a matching runtime, workload and
[journal](../../../docs/booter.md#opt-in-ikernel-pipeline-warmup). Timing alone
cannot prove a late frame's cause, driver hit or future speedup.

## Redaction and bundles

Use fresh private output paths. Files with matching names can be overwritten.
These are local operations. Review every member, filename and manifest before
sharing. Pattern matching cannot guarantee anonymity.

```sh
oneios-tool log redact xnuhost.log ioslog.txt --out out/private/redacted --check
oneios-tool log bundle --stage STAGE_COPY --include switch --include xnuhost \
  --report draft.md --out out/private/report.zip
```

| Operation | Treatment |
|---|---|
| `log redact IN…` | Recurses into folders. Default `./redacted`. Processes UTF-8 `.log`, `.txt` and extensionless files. **Copies other files verbatim**, including non-UTF-8 or a NUL in the first 8 KiB. `--check` rescans readable outputs including untouched JSON and fails with `file:line` for surviving identifiers. Review `redaction-manifest.txt` for kept paths and counts. |
| `log bundle` | Reads a local or copied stage (default `/data/local/tmp/oneios`). Redacts and checks logs together. `--no-redact` preserves identifiers for private use only. `--max-bytes` caps combined source bytes and refuses excess. Omit or use 0 for no private cap. |
| [`serve log-bundle`](serve.md#the-commands) | The app selects logs and can request a tracker bundle. Tracker mode requires redaction. Inspect history and telemetry choices before sharing. |

A shared engine maps repeated identities to stable tokens like `[imei:1]` even across
files and MAC spellings. It skips existing tokens and handles email, public IPv4,
E.164 (+ and 7–15 digits), colon/hyphen/bare MACs, 40-hex and 8hex-16hex UDIDs,
Luhn-checked IMEI/IMEISV (15/16) and ICCID (19/20). Tracker checks cover hex or
digit runs touching letters or underscores. Private, loopback, link-local, zero and
broadcast IPv4 remain. A bare 16-hex word can survive.

Context keys cover serial number, MLB, IMEI/SV, MEID, IMSI, ICCID, phone number,
ECID, UDID, Wi-Fi and Bluetooth addresses. The [key list](../crates/oneios-log/src/redact.rs)
includes IOPlatformSerialNumber, MainLogicBoard, MyNumber, UniqueChipID, UniqueDeviceID
and identity overrides. Values can be quoted after colon, equals or space on the same
line. Ordinary `unknown` or `n/a` remain.

### ZIP contents

Default `oneios-logs-<stamp>.zip` includes available session, five newest
`logs/xnuhost-<epoch>.log` archives, `logs/update-*.log`, ioslog, switch, return,
display, watchdog and USB logs, plus available guest daemon and last Gunyah logs.
Repeat `--include ID` for each [log ID](../crates/oneios-common/src/logs.rs), including
`session` and `feeder` aliases. A comma-separated pair is an unknown ID. Check
missing IDs and name collisions.

The writer uses DEFLATE, UTF-8 names and Unix 0644. A draft becomes `report.md`
cut at a UTF-8 boundary at 32 KiB. `redaction-manifest.txt` contains counts,
`summary.txt` byte totals, health and each selected session's recorded version
and safe switches. Older logs never inherit new startup settings. Redaction removes
embedded NULs and records counts. Fourteen NULs after S24 Ultra sensor names once
caused `xnuhost-session.log cannot be safely redacted as a distinct UTF-8 log`.
Private redacted ZIPs can omit unreadable or duplicate members. Tracker exports fail
with `is not UTF-8 text` or `is selected twice`.

### Tracker limits and telemetry

- Supply `challenge_nonce`, `challenge_sig`, `challenge_expires` and
  `challenge_difficulty` together. Choose `history_scope` of `latest` (current and live
  diagnostics) or `all` (all retained sessions), or a nonempty `include` list of IDs
  and archive paths. Add `xnuhost` to include the latest runtime log.
- Source and expanded redacted ZIP each allow 256 MiB, the latter including report,
  manifest and summary. The compressed ZIP allows 100,000,000 bytes. A positive smaller
  `max_bytes` lowers that cap. Logs use lossless compression without excerpting.
- `include_metrics: false` omits structured telemetry and current config. Logs still
  contain their own settings, times and temperatures. Attestation binds the exact
  `metrics_json` string (≤64 KiB). `duration_s` and sample `t` use elapsed seconds.
  Series keep both endpoints among at most 300 samples. Aggregates use all eligible
  readings and null for missing values.

| Series | Aggregates | Sample fields besides `t` |
|---|---|---|
| `fps` | `avg`, `min`, `max` | `v` flushes/s, native panel flips when available |
| `temp` | `soc_avg_c`, `soc_max_c`, `case_max_c`, `battery_max_c` | Optional `soc`, `case`, `bat` in °C, including native pressure transitions |
| `battery` | `discharge_avg_ma`, `discharge_peak_ma` | Signed `ma` |

`faults` counts `panics`, `kernel_faults`, `host_call_faults`, `host_thread_faults`,
their host sum `host_faults`, `jetsam` and `crashes`. Performance-only reports carry
`runtime_version`. Diagnostics add `temp.peak_level`, battery `state` with nullable
`ma`, `faults.exit_reason`, `faults.first_panic`, `worked` names, `failed` entries
(`part`, `detail`) and redacted `config` where available.

## Recorded evidence

[Historical logs and fixtures](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/tools/oneios-tool/commands/log.md) distinguish device readings from parser checks.

- The 4,584-line Nov 22 keyboard capture parsed in 0.09 s. First frame +51.4 s,
  ready +171.5 s, end +647.8 s, four jetsam kills. Black direct frames, 66/66 gestures
  without a frame and 28 DRM2KGSL error lines were misleading. Twelve helper misses
  (`N not answered within 100 ms`) were real. Another 7,040-line session exited 0
  at +922.4 s despite `socket is gone` at stop, three fatal traps and 22 HID drops.
  `live2.log` reached backboardd without a pen event.
- Linux repeated 33 commands in 1 s on two synthetic logs. Slide `0xedb4000` put
  5,173/5,173 distinct addresses after calls. Mac ran 67 commands on four real logs.
  Fixtures covered malformed lines, windows, zero counts, reports and pen failures.
- Twelve redaction and eight bundle tests covered identifier variants, binary files,
  surviving JSON, limits, names, CRC, DOS timestamps and draft clipping. Serve rows
  reassembled with matching SHA-256 and refused `max_bytes: 10`. Synthetic ZIPs opened
  with unzip. Those tests leave a real pulled tree and the app reader unverified.
