# One iOS screenshot during native takeover

For an authorized capture use a fresh private path and the
[direct GPU snapshot](../phone-takeover-screenshot.md) outside benchmark
intervals. Keep the screen non-sensitive and the image private.

```sh
umask 077
mkdir -p out/private
oneios-tool phone screenshot --out out/private/current.png
```

## Testing the iOS Photos workflow

Use `--photos` **only when explicitly testing iOS’s own screenshot flow**.
It sends Power + Volume Up once on an unlocked screen and leaves the
original in Photos. Require an SDR PNG within 12 seconds. Full-Screen
Previews may require a manual save. Inspect the preview on failure.
The command never changes preferences, retries, dismisses or deletes.

The [original screenshot command](https://github.com/akshaynexus/OneiOS/pull/184) used hosted APFS. [PR 275](https://github.com/akshaynexus/OneiOS/pull/275) reads
native `ikernel-root/private/var/mobile/Media/DCIM` directly without
a phone copy or image fallback. Only the host CLI changed for this path.

- Require live PID, takeover log, ready marker, active panel and no pending
  return. Keep other photo saves idle. Exactly one new `NNNAPPLE/IMG_NNNN.PNG`
  must appear. An unrelated PNG can match. HEIC cannot be distinguished
  from camera photos by name and is excluded.
- Verify open path, link count, modification time, size and unchanged
  session. Check PNG framing and chunk checksums, enforce 32 MiB and
  create a new 0600 file. Never request existing photo contents.

## Verification

The [S24 Ultra Boot 39 replay](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/native-screenshot.md#verification) matched the
takeover ABI, 120 Hz panel, first frame and key mapping. Wrong PID or
engine failed. The Photos path had host coverage only. For explicit
device testing require `Guest screenshot saved to` and inspect the
current screen in the resulting PNG.

```sh
cargo test --locked --offline --manifest-path tools/oneios-tool/Cargo.toml -p oneios-phone --lib screenshot::
```
