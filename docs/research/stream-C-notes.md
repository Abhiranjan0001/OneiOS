# Stream C — compat shim (ObjC++) + FairPlay bridge: completion notes

Date: 2026-12-25. Worktree `/mnt/seagate/GitHub/OneiOS-appleauthstore`, branch
`feat/appleauthstore-integration`. No `git` was run (per the brief).

Ported AppleAuthStore's injected-compat work **on top of** OneiOS's existing `tools/sapd/compat` bridge,
and fixed `tools/sapd/fairplay_serve.c`. Source of truth (read-only):
`.../refs/AppleAuthStore` @ `ceacc01`. All the compat/anisetted/sapd/kernel-pager files carry an explicit
`SPDX-License-Identifier: MIT` header (the repo's default LICENSE is MPL-2.0, but per-file SPDX wins), so
the vendored material is MIT, noted file-by-file.

## Files changed / created

Created (vendored, SPDX MIT + a OneiOS vendoring note):
- `tools/sapd/compat/compat_policy.h` — faithful import (launchd `disabled.plist` XML+bplist00 parser,
  FairPlay IOKit tri-state classifier `rw_fp_classify_hw_iokit`, process role classifiers, main-thread /
  socket-timeout / backoff-bounds policy).
- `tools/sapd/compat/fp_dead_xpc.h` — faithful import (cancelled dead-queue XPC/NSXPC synthesis).
- `tools/sapd/compat/oneios_anisette_http.h` — NEW; the client-side pure-C helpers the shim needs (HTTP/1.1
  response parsing, loopback URL parse + loopback-only policy `oneios_anisette_url_allowed`, RoutingInfo
  parse, monotonic exponential-backoff circuit breaker, effective-timeout). Adapted from
  `anisetted/anisetted_http.h` + the inline helpers in `compat/AppleAuthStoreCompat.mm` (both MIT). The
  daemon side (Stream A) keeps its own copy in `userland/anisette/`; the two build into separate binaries so
  the helpers are duplicated deliberately.
- `tools/sapd/compat/tests/test_compat_policy.c` — vendored (include path adapted to `../compat_policy.h`).
- `tools/sapd/compat/tests/test_fp_dead_xpc.m` — vendored (include path adapted to `../fp_dead_xpc.h`);
  Darwin-run only.

Edited:
- `tools/sapd/compat/OneiOSCompatLogic.h` (BSD-2-Clause-Patent) — added `cdpd`/`cloudd`/`apsd` to the
  keychain-downgrade roster; added `oneios_appleid_wants_anisette_c()` (akd/adid/accountsd/appleaccountd/
  Preferences). Existing role values unchanged (test_compat_logic stays green).
- `tools/sapd/compat/OneiOSAppleID.mm` (BSD-2-Clause-Patent; new section ported from AppleAuthStore MIT with
  an attribution header) — AuthKit Anisette-v3 provider relay, the hardened no-poll loopback HTTP client,
  Type-2 store AMD, the FairPlay dead-XPC guard + IOKit tri-state probe + `disabled.plist` check, wired into
  the existing role-based constructor/apply.
- `tools/sapd/fairplay_serve.c` (MIT) — the driver probe is now IOResources-first tri-state
  (`rw_fp_classify_hw_iokit`): a transiently unreachable IOKit registry is *indeterminate* (pass through with
  the 15 s exit-fallback armed) instead of a false "absent" that would permanently fast-fail; a reachable
  registry with no FairPlay driver still fast-fails so AMS does not hang.
- `tools/sapd/compat/tests/test_compat_logic.c` — added cdpd/cloudd/apsd role assertions and a
  `test_anisette_provider_procs` case.
- `kernel/tests/host.sh` — build+run `test_compat_policy.c` next to the existing `test_compat_logic.c`
  (the established compat test-runner location; outside Stream D's `kernel/patches/oneios-hosted/**`).
- `docs/userland.md` — new subsection **4e** "The on-device Anisette provider and the injected-compat guards"
  (continuation of 4c/4d): Apple ID status, the provider relay, loopback-only enforcement, the hardened
  client, the FairPlay dead-XPC guard, the keychain roster, host-tested-only note.

## What the shim does now (contract-conformant to the plan §2/§3)

- Hooks (all through OneiOS's ABI check `oneios_replace_method`; refused + logged once on an unexpected
  encoding, never force-patched):
  - `AKAnisetteProvisioningService`: `attestationDataForRequestData:completion:`,
    `_attestationDataForRequestData:completion:` (iOS 27 internal),
    `attestationDataForDevice:withRequest:completion:`,
    `fetchAnisetteDataForContext:provisionIfNecessary:withCompletion:`.
  - `AKNativeAnisetteService`: `fetchAnisetteDataAndProvisionIfNecessary:withCompletion:`,
    `fetchAttestationDataForRequestData:completion:`.
  - `AKAnisetteProvisioningController`: `anisetteDataWithCompletion:`, `anisetteDataForURLRequest:completion:`.
  - `+[AMSAnisette _headersForRequest:account:type:]`: `type == 2` → X-Apple-AMD/-M from the provider.
- Env consumed by the shim: `ONEIOS_ANISETTE_URL` (default `http://127.0.0.1:6969`), `ONEIOS_AMD_URL`
  (default `<base>/store`), `ONEIOS_ANISETTE_ALLOW_REMOTE` (default off; loopback-only otherwise),
  `ONEIOS_FP_DEAD_XPC` (`1`/`0` to force the FairPlay dead-XPC guard; default auto → OFF while OneiOS's 0118
  bridge is present).
- Loopback client: zero `poll()`/`select()`, blocking sockets + `TCP_CONNECTIONTIMEOUT` +
  `SO_SNDTIMEO`/`SO_RCVTIMEO`, 250 ms main-thread cap, 2 s..16 s negative backoff.

## CREDITS / NOTICE entries (orchestrator-merged)

Add to `CREDITS.md` / the release add-on NOTICE list — all from **UniXNU/AppleAuthStore @ ceacc01**, each
file `SPDX-License-Identifier: MIT` (repo default MPL-2.0; per-file SPDX governs):
- `tools/sapd/compat/compat_policy.h` — vendored from `compat/compat_policy.h`.
- `tools/sapd/compat/fp_dead_xpc.h` — vendored from `compat/fp_dead_xpc.h`.
- `tools/sapd/compat/oneios_anisette_http.h` — adapted from `anisetted/anisetted_http.h` +
  `compat/AppleAuthStoreCompat.mm` inline helpers.
- `tools/sapd/compat/tests/test_compat_policy.c`, `tools/sapd/compat/tests/test_fp_dead_xpc.m` — vendored
  from `tests/`.
- The AuthKit Anisette-v3 relay / loopback-client / dead-XPC logic added to
  `tools/sapd/compat/OneiOSAppleID.mm` is ported from `compat/AppleAuthStoreCompat.mm` (MIT); the OneiOS glue
  file itself stays BSD-2-Clause-Patent with an in-file attribution block.

## Orchestrator wiring needed

- **Build:** none. The new headers are picked up via the existing `-I <compat_dir>` in
  `build_sapd.rs::build_compat_with_jobs`; `OneiOSAppleID.mm` and `../fairplay_serve.c` are already in
  `COMPAT_SPECS`. No `build_sapd.rs` edit required.
- **Tests:** I already added the `test_compat_policy.c` build+run to `kernel/tests/host.sh`. If you want it
  moved, that is the only test-wiring touchpoint. `test_fp_dead_xpc.m` is Darwin-run only — not wired into
  the Linux lane (documented in its header with the macOS run command).
- `docs/releases.md` / `CREDITS.md` / `README.md` status: note the on-device Anisette relay + guards and the
  env switches above (orchestrator-owned files, not edited here).

## Validation (verbatim)

SDK compile-check — `clang -target arm64-apple-ios17.0 -isysroot /mnt/seagate/arc/ios-sdk/iPhoneOS26.5.sdk
-fsyntax-only -fobjc-arc -Wall -Wextra -Werror -I tools/sapd/compat`:
```
OK   tools/sapd/compat/OneiOSAppleID.mm
OK   tools/sapd/compat/OneiOSActivation.mm
OK   tools/sapd/compat/OneiOSLocation.mm
OK   tools/sapd/fairplay_serve.c            (C, same flags without -fobjc-arc)
OK   tests/test_fp_dead_xpc.m (syntax; Darwin-run only)
```
Host C tests — `gcc -std=c11 -O1 -g -Wall -Wextra -Werror` (and `-fsanitize=address,undefined`):
```
test_compat_logic: ok
PASS: test_compat_policy
PASS: test_compat_policy   (ASan/UBSan)
```

SDK note: the SDK on this host is iPhoneOS **26.5**, not 27. No header gap was hit — AuthKit/AMS classes are
reached purely through the Objective-C runtime (`objc_getClass`/`objc_msgSend`), not SDK headers, and
`xpc_connection_create_mach_service` (SPI, marked unavailable on iOS in the public SDK) is reached through an
asm alias (`__asm__("_xpc_connection_create_mach_service")`), the same technique AppleAuthStore uses, so no
header was worked around.

## Not done / out of scope (stated, not silently dropped)

- **Not phone-booted** (per the no-qemu rule and device-testing being non-mandatory here); the full
  ldid-signed dylib link was not run (needs the iOS toolchain + Unicorn via `build_sapd`) — only
  `-fsyntax-only`, which matches what the real `ios-clang++` invocation compiles.
- Intentionally scoped to the brief's named items. OneiOS's existing SAP/Mescal store-signing path
  (`oneios_sapd_sign_*`, SSV/storefront/reverse-push/download hooks) is **unchanged** — the signer itself is
  Stream B's. AppleAuthStore's broader surface (AADeviceProvisioningSession, AAAbsintheSigner NAC bridge,
  AMSAnisetteProvisionTask CoreADI leaves, PAT, media-token, the store download internals beyond what OneiOS
  already had) was **not** ported; flag if any is wanted.
- App UI "Restart must not take row 0 / keep Return to One UI in row 0": **outside my files** (runtime /
  Stream E owns the app UI). Not touched.
