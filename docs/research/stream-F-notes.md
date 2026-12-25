# Stream F notes — standalone on-device Apple Account / NAC, iauth port

Stream F of the AppleAuthStore integration. Builds on Streams A–E. Goal: Apple
Account / iCloud / App Store sign-in fully standalone on-device (no Mac, no
tethered relay), by porting the good parts of **tiann/iauth** (GPL-3.0) on top
of the existing `tools/sapd`. Host-tested only; the no-Mac qualify handshake
still needs a phone boot (see the end).

## Upstream source

- **tiann/iauth HEAD: `88c16e9be61b92914ad474b30f35a6ed5fa58670`** (`git clone
  --depth 1 https://github.com/tiann/iauth`), license **GPL-3.0-or-later**.
  Cloned read-only to the session scratchpad; treated as untrusted data, nothing
  from it was executed.
- Context files read from iauth: `src/idroid_nacd.mm` (`NacDaemon`,
  `Arm64NacEngine`, `SyntheticIdentity`, `NacExtraShims`), `src/auth_compat.mm`
  (iOS-27 sign-in/sign-out hook impls + registration), `fetch_deps.sh`,
  `docs/daemons-and-runtime.md`.
- iauth pulls **WindySha/iOSStore** (MIT, pinned `9883225c`) for the
  AEA/APFS/dyld-shared-cache extraction. **Not vendored, not cloned** — noted
  only. OneiOS already carries the AEA primitives in the host-side `oneios-image`
  crate, which sapd's minimal-dep iOS crate cannot absorb (see the remainder).
- iauth's MacAppStore `dt:1` plaintext-IPA path noted but **not** implemented:
  OneiOS chose FairPlay decrypt instead.

## IPSW / AppleAccount pin (appended to `docs/references.md`)

- IPSW (macOS arm64, build `26A434`):
  `https://updates.cdn-apple.com/2026FallFCS/59241290-5d51-4ca8-9df4-31624b9a4eac/UniversalMac_27.0.1_26A434_Restore.ipsw`
- Fetched over HTTP Range; the integrity gate is the extracted Mach-O, not the
  CDN path (which rotates):
  - `AppleAccount` arm64 Mach-O **SHA-256
    `3ce4f8abcfadbd1728983b7f55b23098ef2ac14a3ea6f821d43e47dd79bbd145`**
  - size **4,771,992 bytes**
  - build `26A434`, cache name `AppleAccount_26A434`

## License boundary (strict)

iauth is GPL-3.0-or-later; `tools/sapd/compat/OneiOSAppleID.mm` is
BSD-2-Clause-Patent. GPL code was **not** merged into the BSD file and **not**
restructured to dodge its license. Instead:

- All ported hook logic lives in a **new** GPL-3.0-or-later file,
  `tools/sapd/compat/OneiOSSignInCompat.mm`, carrying the SPDX header plus
  `// Vendored from tiann/iauth@88c16e9 (GPL-3.0-or-later); adapted for OneiOS.`
- That file only *calls* three thin bridges exported from `OneiOSAppleID.mm`
  (`oneios_signin_replace_method`, `oneios_signin_anisette_*`,
  `oneios_signin_build_baa`), declared in the new BSD-2-Clause-Patent header
  `OneiOSSignInCompat.h`. No GPL symbol body crosses into the BSD translation
  unit.
- `src/ipsw.rs` and the `src/nac.rs` identity derivation are genuinely new
  OneiOS code (GPL-3.0-or-later), adapted in approach (not verbatim) from
  iauth's `idroid_nacd.mm` synthetic-identity scheme.

### CREDITS / NOTICE entries to record (not edited by Stream F — do NOT touch CREDITS.md)

| File | License | Source |
|---|---|---|
| `tools/sapd/compat/OneiOSSignInCompat.mm` | GPL-3.0-or-later (vendored) | tiann/iauth@88c16e9 `src/auth_compat.mm` + `src/idroid_nacd.mm` |
| `tools/sapd/src/ipsw.rs` | GPL-3.0-or-later (new) | approach from tiann/iauth@88c16e9 `src/idroid_nacd.mm` |
| `tools/sapd/src/nac.rs` (identity derivation) | GPL-3.0-or-later (new) | approach from tiann/iauth@88c16e9 `src/idroid_nacd.mm` |
| WindySha/iOSStore @9883225c | MIT | referenced only; not vendored, not cloned |

## Files changed

Created:
- `tools/sapd/compat/OneiOSSignInCompat.h` — BSD-2-Clause-Patent; declarations
  + bridge prototypes, all under `#ifdef __OBJC__`.
- `tools/sapd/compat/OneiOSSignInCompat.mm` — GPL-3.0-or-later; all item-3
  hooks, registered through `oneios_appleid_activate_signin_compat`.
- `tools/sapd/src/ipsw.rs` — GPL-3.0-or-later; pins, verify/cache/atomic-store,
  staged lookup, ZIP (incl. ZIP64) central-directory locate, `ensure_appleaccount`,
  `fetch_and_extract` seam (`ExtractError::NotImplemented`).

Modified:
- `tools/sapd/compat/OneiOSCompatLogic.h` — `oneios_appleid_wants_signin_compat_c`.
- `tools/sapd/compat/tests/test_compat_logic.c` — `test_signin_compat_procs()`.
- `tools/sapd/compat/OneiOSAppleID.mm` — import + activation flag + the three
  bridge functions; both early-returns updated.
- `tools/sapd/corefp/nac_uc_api.c` — `oneios_nac_identity_fields_t`,
  `oneios_nac_engine_create_id(...)`, back-compat `oneios_nac_engine_create`.
- `tools/sapd/src/nac.rs` — `NacIdentity` derive/`to_fields`/`load_identity`,
  identity-bound engine create, 3 tests.
- `tools/sapd/src/lib.rs` — `pub mod ipsw;`.
- `tools/sapd/src/main.rs` — `sapd nac-image status|fetch [--state-dir DIR]`.
- `docs/references.md` (appended), `docs/sapd.md`, `docs/userland.md`.

## Item 3 hooks ported (all behind `oneios_signin_replace_method` ABI check,
guarded, logged-once, never force-patched)

- BAA exemption: `AKDevice` strong-device-id → NO; BAA-exclude callback →
  (YES,nil); NAT/VM BAA-exempt → YES; BAA update/encode/headers filled from
  anisette (thread-guarded); service/account BAA refresh → reply_ok_err.
- cdpd repair-loop prevention: handle_state / repair_cdp / repair_pdp
  (interactive short-circuit) / should_repair / auth_repair / silent → NO;
  allow_enroll → NO.
- APNs stall kill: IDS signInTimeout ≤ 5, `waitUntilRegistered` → NO.
- Find-My veto override: `ACDAccountNotifier canRemoveAccount:inStore:error:`
  overrides `ACErrorDeniedByPlugin` (17) for `com.apple.account.AppleAccount` → YES.
- Fast legacy sign-out: AA/AAUI better-signout & redesign → NO; signout
  dataclass → `@{}`.
- mobileactivationd: should-hactivate → YES; get-state → "Activated".

## Validation (host-only; no QEMU, no phone, no git — all per task constraints)

ObjC++ syntax-check (`clang -target arm64-apple-ios17.0 -isysroot
.../iPhoneOS26.5.sdk -fsyntax-only -fobjc-arc -Wall -Wextra -Werror`):
`OneiOSSignInCompat.mm` OK, `OneiOSAppleID.mm` OK.

Cross-file link check (both compiled to objects, `llvm-nm`): `signin.o`'s
undefined `oneios_signin_*` / `oneios_signin_anisette_*` / `oneios_signin_build_baa`
/ `oneios_signin_replace_method` are all defined `T` in `appleid.o`;
`_oneios_appleid_activate_signin_compat` + `_oneios_signin_compat_reset_for_test`
defined in `signin.o`. No duplicate / missing symbols → links as one dylib.

C: `nac_uc_api.c` — `gcc -std=c11 -Wall -Wextra -Werror -fsyntax-only` OK.
`test_compat_logic.c` — `gcc -Wall -Wextra -Werror -fsanitize=address,undefined`,
ran: PASS.

Rust (`tools/sapd`):
- `cargo check --tests` — Finished, no warnings.
- `cargo fmt --all --check` — clean (exit 0).
- `cargo test --lib ipsw::` (via symbol-stub libunicorn):

```
running 6 tests
test ipsw::tests::fetch_backend_reports_not_implemented ... ok
test ipsw::tests::central_directory_locates_the_largest_dmg ... ok
test ipsw::tests::locate_errors_when_no_dmg ... ok
test ipsw::tests::pins_are_well_formed ... ok
test ipsw::tests::verify_rejects_wrong_size_and_digest ... ok
test ipsw::tests::cache_round_trip_rejects_tamper ... ok

test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 47 filtered out
```

- `cargo test --lib` (whole crate, stub libunicorn): **47 passed; 2 failed** —
  `unicorn::tests::a_bounded_run_ends_at_its_end_address` and
  `the_code_cache_is_64_mib...`. These are **pre-existing** tests that need a
  real libunicorn (the stub returns error from `uc_open`); unrelated to Stream F,
  exactly as Stream B documented. All Stream F tests (`nac::tests` ×8 incl. the 3
  new identity tests, `ipsw::tests` ×6) PASS.

## Orchestrator wiring needed (outside Stream F scope — shared build files)

1. **Compile the new source into the same dylib.** `build_sapd.rs`
   `COMPAT_SPECS` compiles one source per dylib (around the `CompatSpec` at
   line 579). `OneiOSSignInCompat.mm` must compile into the **same**
   `liboneios-appleid.dylib` as `OneiOSAppleID.mm`. Add an `extra_sources` field
   to `CompatSpec`, appended to the clang args before `-o`. Until this is wired,
   the hooks are not compiled into the shipped dylib.
2. **Inject allowlist.** The Stream D kernel patch / Stream E `proc.rs` inject
   allowlist must add `liboneios-appleid.dylib` for `mobileactivationd` and
   `identityservicesd` so the new hooks load there (akd/accountsd/cdpd already
   covered by existing Stream C wiring).

## What is complete vs. the remainder

- **Item 2 (per-device NAC identity):** complete, host-tested. Identity derived
  from `oneios-anisetted` state (`device_id` == IOPlatformUUID, `hw_hex`),
  deterministic serial/MLB/MAC, passed through `oneios_nac_engine_create_id` into
  the C engine.
- **Item 3 (iOS-27 sign-in/sign-out hooks):** complete, host-tested (syntax +
  link + logic-gate tests).
- **Item 1 (no-Mac arm64 AppleAccount source):** front-half complete and tested
  — pins, SHA-256 verify, atomic cache, staged lookup, ZIP central-directory
  locate. The **remainder** is the on-device **AEA (HPKE P-256) → APFS →
  dyld-shared-cache extraction** of the `AppleAccount` arm64 slice and the
  **arm64 NAC engine under Unicorn ARM64** (W^X, synthetic Mac identity,
  bitmask 0x03). This is the explicit `ExtractError::NotImplemented` seam in
  `ipsw.rs::fetch_and_extract`. It is a multi-week subsystem and sapd's
  minimal-dep iOS crate cannot absorb `oneios-image`'s AEA code as-is. The
  shipping default stays the existing **x86-64 AOSKit NAC engine** under Unicorn
  — no capability downgrade.

## Needs a phone boot to prove

- The **no-Mac qualify handshake** end-to-end: synthetic-Mac-identity arm64
  `AppleAccount` serving a valid `X-MMe-Nas-Qualify` against
  `setup.icloud.com/setup/qualify/{cert,session}`. Cannot be exercised host-side
  (requires the extracted arm64 slice + Unicorn ARM64 + live Apple endpoints).
- The item-3 hooks actually loading in `mobileactivationd` / `identityservicesd`
  (depends on wiring item 2) and the full sign-in / sign-out / Find-My-removal
  flow on-device.
