# oneios-anisetted — on-device Anisette / ADI provider + offline FairPlay decryptor

`oneios-anisetted` is OneiOS's loopback Anisette / ADI / Store-AMD / MD / KBSYNC
daemon, with an in-process offline FairPlay `cryptid=1` decryptor (`fpdec`). It
is vendored and adapted from
[UniXNU/AppleAuthStore](https://github.com/UniXNU/AppleAuthStore)@`ceacc01`
(`anisetted/`), part of the AppleAuthStore integration
(`docs/research/appleauthstore-integration-plan.md`).

It runs **on by default** (owner decision); the runtime off switch is the
boot-arg `oneios-anisette=0` (which stops the binary being staged), and
`oneios-fpdec=0` disables only the FairPlay endpoints.

For each HTTPS request the provider tries each IPv4 address once, with at most
four TCP attempts sharing a four-second connect budget before URLSession fallback.
DNS, TLS and response processing can still take longer. The host tests cover
the connect budget. The S25 sign-in result remains unverified.

## Files

| File | License | Origin |
| --- | --- | --- |
| `oneios_anisetted.mm` | MIT | `anisetted/unixnu_anisetted.mm`, adapted for OneiOS |
| `anisetted_http.h` | MIT | `anisetted/anisetted_http.h`, adapted |
| `auth_native.h` | MIT | Native account request matching from the same header |
| `fpdec.c`, `fpdec.h` | MPL-2.0 | `anisetted/fpdec.c` / `.h` (offline FairPlay decryptor) |
| `AppleAuthStore/` | MPL-2.0 repo, `redwood_fp_enroll*` GPL-3.0-or-later (submodule) | `UniXNU/AppleAuthStore` PR [#12](https://github.com/UniXNU/AppleAuthStore/pull/12) at `39ff0b8` (`Allenwdk/AppleAuthStore`, ref `pr/zero-vm-icloud-appstore-apns`): `anisetted/redwood_fp_enroll.{h,cpp}`, `anisetted/redwood_fp_enroll_assets.h` (from GIT-LINCC/nx789j-hakios-ios26; protocol tables from hyperion-cs/appleseum, Apache-2.0) and `anisetted/apple-auth-store-v1-md.patch` — zero-VM FairPlay machine authorization (`kbsync` + `commerce/machine/authorize` + keybag -> 16-byte `.cred` credentials) and per-DSID Store provisioning |
| `com.oneios.anisetted.plist` | MIT | `anisetted/org.unixnu.anisetted.plist`, adapted |
| `entitlements.plist` | MIT | `anisetted/entitlements.plist` |
| `tests/test_anisetted_http.c`, `tests/test_fpdec_crypto.c`, `tests/test_fp_enroll.cpp`, `tests/kb_vecs.h` | MIT / GPL-3.0-or-later (test) | `tests/`, adapted; `test_fp_enroll.cpp` from AppleAuthStore PR #12's `test_fp_enroll_host.py` |

`AppleAuthStore/` is the git submodule `userland/anisette/AppleAuthStore`
(`git submodule update --init userland/anisette/AppleAuthStore`).
`oneios_anisetted.mm` includes `redwood_fp_enroll.h` from
`AppleAuthStore/anisetted/`, and `oneios-tool build guest anisette` compiles
`AppleAuthStore/anisetted/redwood_fp_enroll.cpp` and applies
`AppleAuthStore/anisetted/apple-auth-store-v1-md.patch` to apple-auth v0.1.6.

Each vendored C/C++ source keeps its SPDX header and carries a
`// Vendored from UniXNU/AppleAuthStore@ceacc01 (MPL-2.0); adapted for OneiOS.`
line. The adaptation is limited to OneiOS-facing names and paths (the C symbol
names — `fuxi_*`, `rw_*`, `unixnu_fp_*` — are kept so the tests compile):

- binary / log: `unixnu-anisetted` → `oneios-anisetted`, `unixnu-fpdec` → `oneios-fpdec`;
- launchd label: `org.unixnu.anisetted` → `com.oneios.anisetted`;
- state dirs: `/private/var/db/unixnu-auth/...` → `/private/var/oneios/...`
  (ADI state `/private/var/oneios/adi`, mode 0700; FairPlay creds `/private/var/oneios/fairplay`);
- resign helper dylib: `libunixnu-ldid.dylib` → `liboneios-ldid.dylib` (with a built-in pure-C in-process ad-hoc CodeDirectory page re-hasher `rw_fpdec_rehash_adhoc_file` fallback in `fpdec.c` when neither `liboneios-ldid.dylib` nor `ldid` is installed on the guest);
- backend env: `UNIXNU_FPDEC_BACKEND` → `ONEIOS_FPDEC_BACKEND`.

The daemon also honours `ONEIOS_ADI_DIR` and `ONEIOS_ANISETTE_PORT` from the
environment (the launchd jobs pass them), with `--state-dir`/`--adi-dir`/`--port`
still overriding.

## Network contract (loopback only, `127.0.0.1:6969`)

- `GET /login_code` → `{code, counter, ttl, adi_platform}`: the 6-digit trusted-device code
  derived clean-room from the provider's GSA `otp16 || mid60` (`SHA-1` low 64 bits `% 1000000`);
  the compat shim's `AKAppleIDCodeGenerator generateLoginCode:` hook returns it as a number.
- ADI platform: `apple-auth` v0.1.6 provisions a GrandSlam profile for the iPhone platform
  (`ProfilePlatform::iphone`, client info `<iPhone18,2> <iPhone OS;27.0.1;24A446> ...`) by default,
  or the Mac platform when `/private/var/oneios/adi_platform.txt` says `mac`; `GET /reprovision?platform=iphone|mac`
  (or `platform=ios`) overrides it for that reset. For `ProfilePlatform::iphone`, `local_user_hash`
  (`X-Apple-I-MD-LU`) is initialized as `base64(device_id)` on fresh state creation as well as during
  reprovisioning (and legacy 64-char hex values are normalized automatically). `profile.bin`/`store_profile.bin`
  use the shared `apple-auth-store-v1-md.patch` (v0.1.6: per-DSID Store provisioning and the platform fix).
- `GET /`, `GET /v1/headers`, `GET /anisette` → Type 1 GrandSlam Anisette JSON
  (`X-Apple-I-MD`, `-MD-M`, `-MD-RINFO`, `-MD-LU`, `-SRL-NO`, `-Client-Time`,
  `-TimeZone`, `X-Apple-Locale`, `X-Mme-Device-Id`).
- `GET /store` → Type 2 Store AMD JSON (`X-Apple-AMD`, `-AMD-M`, `-AMD-RINFO`).
- `POST /reprovision`, `POST /store/erase`, `GET /health`.
- `GET|POST /v1/fairplay/{setup,status,decrypt,scan,import}` → `fpdec`
  (gated by `oneios-fpdec`).
- `POST /v1/fairplay/auto_enroll` → zero-VM FairPlay machine authorization
  (`redwood_fp_enroll`): body `{dsid, x_token, pod?, storefront?, force?}`; it
  derives the type-2 Store `kbsync` packet with the daemon's persisted store
  GUID, posts `commerce/machine/authorize` with the daemon's GSA/AMD headers,
  unwraps the keybag + SC Info.sidb and writes 16-byte
  `/private/var/oneios/fairplay/<user>_<key>.cred` files (0600), then runs a
  `fpdec` scan. `409` when the account's 5-computer limit was reached,
  `429` while in the 60 s cooldown, `200` with `{status:"already_enrolled"}`
  when a credential already exists (unless `force:true`). State is in
  `<adi state dir>/fp_enroll_state.json`.
- `GET /v1/fairplay/enroll_status` → enrollment state (credentials, selectors,
  last DSID/status/error; the store GUID is shown only as its first 6 hex).

`oneios-fairplayd` mirrors `/private/var/oneios/fairplay/*.cred` into its own
`credentials/<sha256>.bin` layout, so an auto-enrolled credential works with
the offline IPA decrypt and install hooks without a Mac export.

The daemon binds `INADDR_LOOPBACK` only.

## Build

`oneios-tool build guest anisette` (Rust; no Python) cross-compiles for the
pinned arm64e iOS target:

1. MbedTLS 3.6.2 → `libmbedcrypto.a` (cmake);
2. the pinned `apple-auth` v0.1.6 (`e8d4002`, `get-references.sh apple-auth` /
   `out/` cache, `docs/references.md`), with `apple-auth-store-v1-md.patch` applied, →
   `libapple_auth_adi.a`;
3. `fpdec.c` (`-DUNIXNU_FPDEC_LIBRARY_ONLY`) and
   `AppleAuthStore/anisetted/redwood_fp_enroll.cpp` (MbedTLS 3.6.2 AES/MD5/SHA-1 only);
4. `oneios_anisetted.mm`, linked against the two static libs + Foundation +
   Security,

then ad-hoc signs the output with `entitlements.plist`. The static deps are
cached under `out/anisette/deps`; the apple-auth clone and the MbedTLS tarball
are git-ignored build inputs in `out/`. No Apple files are produced or staged.

## launchd jobs

The firmware root `oneios-fwprep` prepares gets `com.oneios.anisetted` added
when `/usr/libexec/oneios-anisetted` is staged (removed when it is not), and the
mandatory signer `org.oneios.sapd` added when `/usr/libexec/sapd-ios` is staged
(`tools/oneios-tool/crates/oneios-fwprep/src/launchd/oneios_daemons.rs`). The
per-session native kit stages the same two daemons under
`/private/var/oneios/native-sapd/` and adds equivalent jobs to its own session
cache (`oneios-sapd/src/native.rs`); both guard against duplicates.

## Host tests (offline, no network, no Apple)

```sh
userland/anisette/tests/host-test.sh
```

Compiles and runs the two pure-C unit tests with `-Wall -Wextra -Werror`
(ASan+UBSan by default; `ANISETTE_SAN=` to disable), then `test_fp_enroll.cpp`
(the AppleAuthStore PR #12 vectors: 32 kbsync golden vectors, keybag seed and
decrypt vectors, synthetic keybag/SIDB round-trip) when MbedTLS 3.6.2 headers
are found (`MBEDTLS_DIR` or `/tmp/mbedtls-3.6.2`), and
`userland/fairplay/tests/host-test.sh`. `test_fpdec_crypto` also
runs byte-exact parity assertions against the in-kernel FairPlay pager core
(Stream D, `kernel/patches/oneios-hosted/fairplay/`) when that header is present
or symlinked next to the test as `FairPlayPagerCore.h`; otherwise the parity
block compiles out and the `fpdec.c`-only coverage still runs.

The daemon `.mm` is compile-checked only with the on-host iOS SDK: it `#include`s
`<apple_auth/core.hpp>` / `<apple_auth/store_core.hpp>`, which are generated when
the pinned apple-auth is built, so a bare `-fsyntax-only` without that build
reports the headers as not found (expected; see the build step above).
