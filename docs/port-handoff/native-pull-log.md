# Pull the iKernel unified log

Use a fresh directory with space for decoded text. During an authorized
native takeover select the phone and set `MAIN` to the matching local
`dyld_shared_cache_arm64e` with its siblings. Omit `--dyld-cache` if
unavailable. Phone string tables alone may leave missing formats.

```sh
umask 077
oneios-tool phone pull-log out/native-capture --native --dyld-cache "$MAIN" --keep
```

After exit add `--stopped` before another switch replaces the evidence.
`--native` conflicts with `--live` and `--boot`. The cache stays local.
Keep the entire capture private. It can include identifiers, addresses
and message text. Mode-0600 output includes `ioslog.txt`, health,
keyboard, haptics and Apple ID reports (text and JSON). For an account-only
decode add `--apple-account` and optionally `--since UTC`.

By default the host deletes raw traces after processing. `--keep` retains
a complete transfer in `native/db/` even if decoding fails. To retry
locally with the matching cache, use a fresh private output file.

```sh
umask 077
oneios-tool ioslog show out/native-capture/native --boot last \
  --dyld-cache "$MAIN" -o out/native-capture/redecoded.txt
```

## Session and file selection

The [reader](../../tools/oneios-tool/crates/oneios-phone/src/pulllog/native.rs)
uses `/data/local/tmp/oneios/ikernel-root/private/var/db`. It validates
`session/xnuhost.pid` before and after streaming. Live takeover requires
`xnuhost --mode ikernel`. After takeover the PID must be absent, the
newer regular session log must show native startup and its final 16
lines must include the matching exit. PID reuse or missing evidence
stops collection. Standalone GSIs use separate init and rotation checks.

- Takeover uses Persist and Special `.tracev3` files with 16 hex digits
  strictly newer than the PID marker. No traces is an error. Logd may
  still have buffered events. No hosted image or saved-text fallback.
- Older metadata is valid for 16-hex `.timesync` files, `uuidtext/XX/`
  plus 30 hex digits, and `uuidtext/dsc/` plus 32 hex digits.
- Stream named files via `toybox tar` without a phone copy. Accept at
  most 8,192 regular files and 512 MiB in a new 0700 host directory.
  Reject links, overrides, duplicate names, bad checksums and partial transfers.

## Verification

Check the expected event locally before attributing it to this boot.
[SM-S928B captures](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/native-pull-log.md#verification) distinguish host replay
(two Boot 39 traces, 15,426,514 bytes to 100,913,681 decoded bytes)
from live Boot 40 (two then five traces, 10,053,638 and 31,664,086 bytes
including metadata, showing Wi-Fi timeouts). After a 24C69 exit six
traces (88,303,578 bytes) matched two runtime H.264 opens.

```sh
cargo test --locked --manifest-path tools/oneios-tool/Cargo.toml -p oneios-phone --lib -- pull_log pulllog
```
