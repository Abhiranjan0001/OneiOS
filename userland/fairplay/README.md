# Local install service

`oneios-fairplayd` is a loopback service at `127.0.0.1:6968`. It handles
offline installation jobs separately from [the account provider](../anisette/README.md)
and [SAPD](../../docs/sapd.md). The original input stays unchanged.
Installation status gives no evidence of protected media playback.

## Privacy and failure handling

- Keep `/private/var/oneios` at 0755, its `fairplay` state and work
  directories at 0700 and private files at 0600. Never publish state,
  authorization data, keys, URLs or SINF bytes. The private log
  `/private/var/tmp/oneios-fairplayd.log` rotates at 512 KiB to `.1`.
  `--log` also writes to stderr.
- `GET /health` and `GET /v1/fairplay/status` report availability.
  Redact private fields. Do not import, replace or erase state to check
  availability. Erasure also invalidates the 15-minute verification cache.
- Preserve HTTPS and the Apple CDN host restrictions. Reject invalid
  mutation content types (415). A 409 can indicate missing authorization.
  Stop there. A 429 indicates the four-job limit. Processing is serialized
  and inactive jobs expire after 30 minutes.
- The [implementation](oneios_fairplayd.mm) defines the status and range
  response contract (200, 206 and 416). Keep partial results separate
  from completed output and retain the previous working runtime for
  [rollback](../../docs/sapd.md#native-ikernel).

## Build and provenance

The [guest builder](../../tools/oneios-tool/commands/components.md#build-guest-fairplayd)
links the pinned iOSStore submodule's static library from
`out/fairplayd/deps` into the arm64 executable and signs it as
`com.oneios.fairplayd`. [Offline tests](tests/host-test.sh) use public
fixtures. The daemon syntax check also needs macOS Foundation.

| File | License | Origin |
| --- | --- | --- |
| `oneios_fairplayd.mm` | GPL-3.0-or-later | ported from `tiann/iauth@dc9228b` `src/idroid_fairplayd.mm`, adapted for OneiOS |
| `iOSStore/` | MIT (submodule) | `WindySha/iOSStore` pinned at `9883225cbacb7af257477d009eaa2ef1dda2abba`: `app/src/main/cpp/{fairplay,core}` and its public test vectors |
| `tests/` | MIT | host tests (`test_fairplay.cpp`); the vector JSONs come from `iOSStore/app/src/main/cpp/tests/data/fairplay/` |

See [upstream sources and licenses](../../docs/references.md#account-and-store-sources)
for pins. Exclude Apple binaries, private test inputs and user data from
Git and releases.
