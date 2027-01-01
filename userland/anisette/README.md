# Local account provider

`oneios-anisetted` listens only on `127.0.0.1:6969`. It keeps GrandSlam
and Store profiles separate. See [account diagnostics](../../docs/guest-store.md)
for failures and [SAPD](../../docs/sapd.md#native-ikernel) for session setup.

## State and availability

- Keep `/private/var/oneios/adi` private (0700) and credential files at
  0600. Never publish headers, account codes, device identifiers, state or
  response bodies. Even a status response can identify an account.
- `ONEIOS_ADI_DIR` and `ONEIOS_ANISETTE_PORT` supply launchd defaults.
  Explicit `--state-dir`, `--adi-dir` and `--port` take precedence. Keep
  the loopback binding. Review existing `ONEIOS_ANISETTE_URL` and
  `ONEIOS_AMD_URL` settings for unintended remote destinations. Do not
  allow remote forwarding. Check `GET /health` without resetting a profile.
- The default profile is iPhone. Existing Mac profiles, per-account Store
  state and enrollment records survive a binary update. Treat a 409
  account limit as a stop condition. A 429 can indicate a 60 s cooldown.
  Do not erase or reprovision state as a connectivity test.
- Each HTTPS request tries an IPv4 address at most once. Up to four TCP
  attempts share four seconds before URLSession fallback. DNS, TLS and
  response handling can take longer. The budget has host coverage.
  Confirm sign-in separately on the affected S25.

[Firmware preparation](../../tools/oneios-tool/crates/oneios-fwprep/src/launchd/oneios_daemons.rs)
selects `com.oneios.anisetted` by the presence of `/usr/libexec/oneios-anisetted`.
Native sessions use a separate launchd cache. Check the staged binary, job
and policy. The [catalog](../../docs/switches.md) alone cannot establish
that `oneios-anisette` or `oneios-fpdec` disables a running service.

## Build and test scope

[Build the signed guest executable](../../tools/oneios-tool/commands/components.md#build-guest-anisette)
with `oneios-tool build guest anisette`. The arm64e build caches MbedTLS
3.6.2 and apple-auth v0.1.6 (`e8d4002`) under `out/anisette/deps`, applies
`apple-auth-store-v1-md.patch` and links Foundation and Security.
Compile checks require the generated apple-auth headers and iOS SDK.

[Offline host tests](tests/host-test.sh) cover parsing and request limits
with ASan and UBSan by default. Report skipped coverage. The C++ fixture
requires MbedTLS headers and library (`MBEDTLS_DIR`). The optional parity
test depends on `FairPlayPagerCore.h` being visible to the test compiler.
The [install service](../fairplay/README.md) has its own checks.

## Source and license

Keep per-file SPDX notices and the upstream C symbol names. The original
[UniXNU/AppleAuthStore](https://github.com/UniXNU/AppleAuthStore) import
was `ceacc01`. The [pinned submodule](../../docs/references.md#account-and-store-sources)
and the optional reference checkout differ.

| File | License | Origin |
| --- | --- | --- |
| `oneios_anisetted.mm` | MIT | `anisetted/unixnu_anisetted.mm`, adapted for OneiOS |
| `anisetted_http.h` | MIT | `anisetted/anisetted_http.h`, adapted |
| `auth_native.h` | MIT | Native account request matching from the same header |
| `fpdec.c`, `fpdec.h` | MPL-2.0 | `anisetted/fpdec.c` / `.h` (offline FairPlay decryptor) |
| `AppleAuthStore/` | MPL-2.0 repo, `redwood_fp_enroll*` GPL-3.0-or-later | `UniXNU/AppleAuthStore` PR [#12](https://github.com/UniXNU/AppleAuthStore/pull/12) at `39ff0b8` (`Allenwdk/AppleAuthStore`, ref `pr/zero-vm-icloud-appstore-apns`): `anisetted/redwood_fp_enroll.{h,cpp}`, `anisetted/redwood_fp_enroll_assets.h` (from GIT-LINCC/nx789j-hakios-ios26; protocol tables from hyperion-cs/appleseum, Apache-2.0) and `anisetted/apple-auth-store-v1-md.patch` |
| `com.oneios.anisetted.plist` | MIT | `anisetted/org.unixnu.anisetted.plist`, adapted |
| `entitlements.plist` | MIT | `anisetted/entitlements.plist` |
| `tests/test_anisetted_http.c`, `tests/test_fpdec_crypto.c`, `tests/test_fp_enroll.cpp`, `tests/kb_vecs.h` | MIT / GPL-3.0-or-later (test) | `tests/`, adapted; `test_fp_enroll.cpp` from AppleAuthStore PR #12's `test_fp_enroll_host.py` |
