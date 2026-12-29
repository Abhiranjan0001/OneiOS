# oneios-fairplayd — on-device offline FairPlay IPA decryption

`oneios-fairplayd` is OneiOS's loopback (127.0.0.1:6968) offline FairPlay IPA
decryption daemon for the App Store install path. It derives the work key from
a user-imported `.fpauth` (Apple Silicon Mac export, `IPATFPA1`) or a 16-byte
iPhone credential and decrypts with the pinned iOSStore `fairplay` engine.
No Apple binary is bundled and the input IPA is never modified.

| File | License | Origin |
| --- | --- | --- |
| `oneios_fairplayd.mm` | GPL-3.0-or-later | ported from `tiann/iauth@dc9228b` `src/idroid_fairplayd.mm`, adapted for OneiOS |
| `iOSStore/` | MIT (submodule) | `WindySha/iOSStore` pinned at `9883225cbacb7af257477d009eaa2ef1dda2abba`: `app/src/main/cpp/{fairplay,core}` and its public test vectors |
| `tests/` | MIT | host tests (`test_fairplay.cpp`); the vector JSONs come from `iOSStore/app/src/main/cpp/tests/data/fairplay/` |

`iOSStore/` is the git submodule `userland/fairplay/iOSStore`
(`git submodule update --init userland/fairplay/iOSStore`), not a copy in this
tree. The build compiles `app/src/main/cpp/fairplay/*.cpp`,
`fairplay/current/*.cpp` and the `core/` subset it needs directly from it.

## State and log

State root `/private/var/oneios/fairplay` (parent `/private/var/oneios` 0755,
state/work dirs 0700, files 0600):

- `authorization.fpauth` — exported Mac authorization
- `credentials/<sha256>.bin` — 16-byte iPhone credentials
- `work/<id>.source.ipa`, `work/<id>.ipa` — job files

Log: `/private/var/tmp/oneios-fairplayd.log` (rotated at 512 KiB to `.1`);
`--log` also writes lines to stderr. Keys, URLs and SINF bytes are never logged.

## HTTP API (loopback only, 127.0.0.1:6968)

Same contract as iauth's `idroid-fairplayd` (`docs/daemons-and-runtime.md`
upstream and iauth docs):

- `GET /health`, `GET /v1/fairplay/status` →
  `{ok, available, authorization, authorization_file, credentials}`
- `POST /v1/fairplay/import[?replace=1]` (`application/octet-stream`): 16 bytes
  = credential, otherwise `IPATFPA1` `.fpauth`; validated before replacing
- `POST /v1/fairplay/erase` (`application/json`)
- `POST /v1/fairplay/asset` (`application/json`
  `{url, item_id?, bundle_id?, headers?, sinfs?/sinf? base64}`) →
  `{ok, id, state:"running"}`; 409 when no authorization, 429 at 4 running jobs
- `GET /v1/fairplay/asset/status?id=<id>`
- `GET`/`HEAD` `/v1/fairplay/asset/<id>` with byte `Range` (200/206/416)
- `POST /v1/fairplay/asset/remove` (`application/json` `{id}`)
- `GET /v1/fairplay/verified?sha256=<hex>` → `{ok, verified}` (15-min TTL,
  cleared by `erase`)

Mutating endpoints reject other content types with 415. By default source URLs
must be Apple CDN HTTPS hosts (`*.apple.com`, `*.mzstatic.com`,
`*.cdn-apple.com`); `--allow-insecure-url` allows any `http`/`https` URL for
local tests. A job is dropped after 30 minutes of inactivity; decrypt jobs are
serialized.

## CLI

- `oneios-fairplayd [--port N] [--state-dir DIR] [--log] [--allow-insecure-url]`
- `oneios-fairplayd [--state-dir DIR] import <file> [--replace]`
- `oneios-fairplayd [--state-dir DIR] status`
- `oneios-fairplayd [--state-dir DIR] erase`
- `oneios-fairplayd [--state-dir DIR] decrypt <input.ipa> <output.ipa> [--report FILE]`

`--state-dir` is the parent state directory (default `/private/var/oneios`),
with output under `<state-dir>/fairplay` like iOSStore's saved layout.

## Build

`oneios-tool build guest fairplayd [--out PATH] [--no-sign]` (Rust; no Python)
cross-compiles the engine from the `userland/fairplay/iOSStore` submodule into
a cached static library under `out/fairplayd/deps`, links `oneios_fairplayd.mm`
for arm64-apple-ios<`ios.min`> (non-PAC, like iauth), and ad-hoc signs the
executable as `com.oneios.fairplayd`.

Host check: `git submodule update --init userland/fairplay/iOSStore` (once),
then `sh userland/fairplay/tests/host-test.sh` (offline; builds the engine from
the submodule, runs `test_fairplay` and syntax-checks the daemon on macOS
Foundation).
