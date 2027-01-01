# Libraries, catalogs and settings

[CLI reference](../README.md) · [Phone settings](phone.md#settings-and-apps) ·
[Runtime catalog](../../../docs/switches.md)

Use `oneios-tool phone conf` for the installed session and `oneios-tool conf` for
an offline file. Match the target runtime's catalog before changing a setting.

## Switches and conf

`oneios-tool switches --json` reports the built-in [runtime table](../../../runtime/switches).
`--runtime DIR` on `switches` or a `conf` subcommand reads `DIR/lib/switches.json`
instead (exit 1 when missing). OneOS runs the staged tool as root and matches findings
to the exact draft. Changes take effect next session. Boot arguments require a kernel
or plug-in that implements them.

| `oneios-tool conf` | Effect |
|---|---|
| `show FILE` | Parses even with errors. Missing file reads as empty (0). |
| `check FILE` or `lint FILE` | Returns 1 for errors. Check the whole file before saving. |
| `fix FILE NAME=VALUE…` | Repairs one unambiguous broken top-level line per name, then validates the entire draft. |
| `set FILE NAME=VALUE…`, `unset FILE NAME…` | Changes the named settings together or removes overrides to restore defaults. Preserves unrelated lines, including unknown ones. Check the result separately. |
| `write FILE < NEW-TEXT` | Replaces the entire file with checked UTF-8 stdin. `--force` **skips validation**. The app asks first. |
| `restore FILE` | Restores `FILE.bak` and saves the replaced text there. A second restore reverses it. Fails without backup. |

To repair a bare or empty `native-cellular` setting in a private draft, first run
`oneios-tool conf lint xnuhost.conf`. Choose `oneios-tool conf fix xnuhost.conf native-cellular=0`
for off or `native-cellular=1` for on. Review duplicates, extra text, identity fields
and boot arguments manually. The tool preserves whitespace, comments and final newline
style. Failed validation leaves file and backup untouched.

- Ordinary duplicate keys use the last line. `set` replaces that line (including a bare
  key), removes earlier copies, keeps CRLF or appends a missing entry. Use `write` for
  `many` keys or raw `boot-args-add`. Incremental edits reject non-UTF-8. Unchanged
  `set`/`unset` text needs no write.
- Kernel and plug-in switches go in the last `boot-args-add=` (limit 4095 bytes).
  Other words stay first, switches follow catalog order. An empty result removes
  the line. Within it the first occurrence wins and `boot-args=` takes precedence.
  Duplicates, shadowed words, misplaced conf words and selected nondefault values
  warn. A misplaced kernel key, missing `=`, unknown key or invalid known value
  blocks normal draft validation, even where xnuhost skips it. Checks for `host-device`,
  `panel-fallback`, `text-fixup`, `camera-model`, `clusters` and disks cover length only.
- Writes follow a symlink to its target and replace via a synced same-directory
  temporary file and rename. Existing mode, owner (when permitted) and readable,
  settable SELinux label survive. There is one backup. New files are 0644 without
  one. File and backup replacements are separate writes.

### Configuration JSON

Each `conf` command accepts `--json` (one UTF-8 line). Exit 0 means success, 1 refusal
or a failed check, 2 usage including a `set` argument without `=`. `show` and successful
edits report `path`, whole `text`, `exists`, `backup`, `set` (last values except
`boot-args-add`), `boot_args_add` (word to value, empty for flags such as `-v`) and
findings. `check` returns findings only. Errors and warnings carry `line` and `message`.
Redact `unknown` before sharing because it can include full malformed lines. A refusal
reports `error`. Failed `write` or final `fix` validation also returns candidate findings.

`switches --json` version 1 contains `switches`, `keys` and `key_prefixes`.
Switch fields are present even when null.

| Fields | Meaning |
|---|---|
| `name`, `where`, `kind` | Conf key (`conf`) or `boot-arg` word. Types `bool`, `choice`, `int` and `text`. Conf accepts 1/yes/true and 0/no/false. Boot arguments and app writes use 1 or 0. |
| `values`, `min`, `max`, `also` | Choices, integer bounds and additional words such as `auto`, `keep` or `0`. |
| `items`, `unique`, `trim`, `max_len`, `word` | List members, duplicate and whitespace rules, plain text byte limit (0 unlimited), meaning of another word such as a product type. |
| `default`, `off`, `auto` | Omitted value, rollback value if available and automatic selection condition (for example `oneios-als-spu`). |
| `group`, `title`, `help` | Session, Memory, CPU, GPU, Wi-Fi, Video, Display, Sensors, Audio, Camera or iOS. Label ≤40 bytes and one or two sentences. |
| `phone`, `warning`, `restart` | Default status (`tested`, `not booted` or `broken`), caution such as AppleSPU panic risk for `oneios-motion` or fixed RAM for `ram-ondemand`, and `session`. |
| `part`, `line` | Consumer (xnuhost, fork, kernel, metal, camera, display) and inclusion in `switches:` (`takeover-stops` omitted). |

Other `keys` share name and rule fields, add `size` as a kind and `many` for additive
lines such as `text-fixup`. Prefix `hw-backend` admits backend-specific values.
[Catalog checks](../../../runtime/xnuhost/src/config/tests.rs) compare parser keys,
types, choices, alternatives and numeric rules. Keep catalog and parser changes together.

## Devices

`oneios-tool devices` prints built-in [host rows](../crates/oneios-phone/src/host.rs).
Here `--runtime DIR` is accepted for symmetry and **does not read that runtime**.
`devices --json` includes `devices` and `images`. Each row records `name`, `label`,
`models`, `devices`, `socs`, `platforms`, `takeover`, `tested`, `note` and `images`.
The build catalog lists 24C69, 24B156, 24A446 and 20F66. Read each row's offered subset.

`phone status` reports matched defaults before session overrides. One shell call reads
`ro.product.model`, `ro.product.device`, `ro.board.platform`, `ro.soc.model`,
`ro.soc.manufacturer`, `/sys/devices/soc0/{machine,soc_id}` and
`/proc/device-tree/compatible`. `table_matches_the_bridges` checks agreement with the
[runtime](../../../runtime/bridges/hw/host_device.rs). Host tests cover model, codename,
SoC, platform, soc0, device tree and unknown cases, including stand-in phone properties.

| Result | Interpretation |
|---|---|
| Galaxy S24 Ultra SM-S928B | `host: galaxy-s24-ultra` includes `pen=auto` and `encoder=auto`. S26 Ultra includes `ONEIOS_BRIGHT_MAX=2300` and `ONEIOS_AUDIO_PROBE_PREFILL=1`. |
| Galaxy S25 Ultra | `decoder-av1-seq=1` keeps the stream AV1 sequence header when the container duplicates it. Inspect `phone conf show`. With iOS stopped, `phone conf set decoder-av1-seq=0` passes both headers next session. `phone conf unset decoder-av1-seq` restores default. Host-tested only. |
| Galaxy A56 and A55 | Hosted defaults include `gpu=auto`, `panel-fallback=1080x2340@120`, 720×1560, scale 2, 60 Hz, `return-graceful-ms=4000` and `astc=0`. A56 adds Treble haptics and backend fallback, A55 adds `ios16-serial=ONEIOS16A55` and `ram-heap=1`. Galaxy A-series iKernel is unsupported. |
| [S22 SCG13](../../../docs/s22.md) and [REDMAGIC NX809J](../../../docs/redmagic.md) | Exact model, device, SoC and platform (also `soc_manufacturer=QTI` for NX809J). `exact_models`, empty `models` for older clients, `requires_metal=true`. iKernel only, 24C69 and 24B156. Named rows still have `tested=false` and `takeover=false` pending validation. |
| Identified without a row | `host: automatic (untested), engine=ikernel metal=required`. Verify acceleration in logs. Automatic profiles never enter the catalog or inherit another device's test status from a shared SoC. |
| Insufficient identity | `host: unknown phone` keeps defaults with Treble haptics and backend fallback. `host-device=NAME` can force a profile. |

After a table change regenerate [devices.json](../../../devices.json) from the updated
binary with `oneios-tool devices --json > devices.json`. Commit both together.
`the_manifest_lists_every_host_row` and `the_committed_devices_json_matches_the_table`
check coverage and bytes. The documented OneOS `OneiosSystem.hostDevicesOf` lookup
uses the [published manifest](https://raw.githubusercontent.com/akshaynexus/OneiOS/main/devices.json),
last-good cache, staged `lib/devices.json` then built-in list. Each runtime packages
its own catalog.

## Checks

`oneios-tool checks --json` produces `lib/checks.json` (14 checks). The classifier
reads saved output from bridgectl, gpuctl, displayctl, brightctl or camctl.
Use the matching result type.

```sh
oneios-tool checks classify gpu --exit 0 < tool.log
oneios-tool checks classify gpu --timeout 120 --kv < tool.log
oneios-tool checks classify gpu --missing gpuctl
```

JSON has `outcome`, `line` and `hint`. `--kv` prints `verdict OUTCOME LINE` and an
optional `hint TEXT`. A missing binary is skipped. See [session summary](log.md#log)
and [serve](serve.md#the-commands) for the app's structured boot report.
Only `vulkan_frame=true` establishes a logged direct Vulkan scanout in the latest
boot. False or missing leaves it unknown even with a hosted `gpu=2d` profile.

## JSON

Use `oneios-tool json` with dot-separated keys, zero-based indexes or
`KEY[FIELD=TEXT]` array matches. `.` or an empty path means the document.
Read commands accept `-` for stdin.

| Operation | Behavior |
|---|---|
| `get FILE PATH` | One value per line, strings raw (`--json` quotes), others compact. No match exits 1 unless `--default TEXT` is supplied. |
| `lines FILE PATH FIELD…` | Tab-separated fields per array element, optional `--missing TEXT`. |
| `len FILE PATH` | Array length, object keys or string bytes. |
| `set FILE PATH VALUE` | Rewrites the file, creating a missing last key. JSON value or `--string` for literal text. Retains key order, two spaces, `\uXXXX` escapes and final newline. |
| `check FILE…` | Exits 1 if any input is invalid. |

Read a record with `oneios-tool json get runtime.json kernel.build_id`.
For a write test, choose a disposable copy of an inputs record. Set `PATCH`
to an existing path in its `patches` array and `SUM` to the verified digest.

```sh
oneios-tool json set --string out/private/xnu-inputs.json \
  "patches[path=${PATCH:?}].sha256" "${SUM:?}"
```

## The rule for libraries

Use maintained libraries for generic formats and operations. Document format gaps
or measured advantages in the module when implementing a custom part.

| Area | Dependencies and exceptions |
|---|---|
| CLI and logs | Clap 4 derives most command trees. Some families dispatch before Clap. Mandiant's Apache-2.0 `macos-unifiedlogs` 0.8.0 (`3d5b27a`) handles tracev3, timesync, uuidtext, shared cache and formatting. The 0.7.0 API lacked lazy messages and UUID lookup. `csv`, `serde_json`, `chrono`, `uuid`, `regex` and `tracing-subscriber` handle output, times, filters and verbose stderr. Selection, checks, text rendering and xnuhost parsing are local. |
| Structured files | `serde` and `serde_json` parse and write the ordered [value type](../crates/oneios-common/src/json.rs) with compact or N-space indentation. `toml` handles profiles. `plist` reads binary/XML and writes tweaks. Prelink XML must preserve literal quotes because `OSUnserializeXML` accepts only `&lt;`, `&gt;` and `&amp;`. Escaped quotes in 24A446 copyright strings prevent loading. |
| Images | `simple_asn1` for DER IM4P, `lzfse_rust`, Apache-2.0 `lzvn-core` 0.1.3 (accepts trailing APFS padding), Valentinogrande's MIT `zbitmap` 0.1 for iOS 27 decmpfs 13/14, `flate2` with `zlib-rs` for APFS and [sparse gzip](transfer.md). Historical checks compared compressed files on two images against apfs-fuse. |
| APFS | The 2026-11-12 review found no sealed and multi-volume support in `apfs` 0.4.1 or `apfs-core`. The [reader](../crates/oneios-image/src/apfs.rs) handles both. Optional GPL apfs-fuse runs separately via FUSE on Linux. |
| AEA | RustCrypto `aes` 0.8, `ctr` 0.9, `hkdf`/`hmac` 0.12 and `sha2` 0.10 with asm provide AES-256-CTR, HKDF/HMAC-SHA256. `hpke` 0.12 (rozbb, alloc/p256) and `p256` 0.13 (PKCS#8 PEM) share that dependency generation for RFC 9180 base mode, P-256 HKDF-SHA256 and AES-256-GCM. |
| Packaging | `tar` 0.4 reads and writes seed, image and runtime archives. Parallel seed writes use buffered ustar headers, GNU long names and pax xattrs (`base64` and `percent-encoding`). Delvinru's Apache-2.0 `apk-info-zip` 1.1 reads v1–v3.x signatures. |
| Prelink and symbols | `indexmap` preserves order, `md-5` hashes functions, `hmac` seals, `rand_mt` reproduces alignment sampling and `memchr` finds inline pools. `object` 0.37 reads Mach-O members, stabs, symbols, UUIDs and archives. `addr2line` 0.25 Loader on `gimli` 0.32 resolves DWARF and inlines with C++/Rust demangling. [Local indexes](symbols.md) handle filesets, `N_OSO` timestamps, instruction flags, `_block_invoke` and panic blocks. |
| I/O | `rayon`, `memmap2`, `libc` (`copy_file_range`) and `anyhow` support parallel file operations. One read feeds whole and chunk SHA-256, writing a 32-byte header and digests (1.9–2.9× prior Mac rate). `py.rs` and `pyrepr.rs` preserve diagnostic text only. |

Keep `serde_json/preserve_order` **off** across the workspace. Cargo unifies features.
Enabling it reordered a decoded state dump in one of 1,012,281 rows compared with
`unifiedlog_iterator`. The [original checks](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/tools/oneios-tool/commands/configuration.md) cover four JSON and seven
configuration tests, catalog round trips, refusal, links, restore, switch rules
and packaged catalog parity.
