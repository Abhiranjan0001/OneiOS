# Stream A — Anisette daemon + fpdec + apple-auth pin — completion notes

Branch/worktree: `feat/appleauthstore-integration` (`/mnt/seagate/GitHub/OneiOS-appleauthstore`).
Scope (plan §4 Stream A): the on-device Anisette/ADI provider `oneios-anisetted` (`127.0.0.1:6969`) + the
offline FairPlay decryptor `fpdec`, the Rust `build guest anisette` step, the fwprep launchd jobs, the
apple-auth pin, and the ported C tests. Host-tested only — no QEMU, no phone boot, **no `git` run by this
stream**. AppleAuthStore source read-only from the session scratchpad checkout `@ceacc01`.

## 1. Files created / changed

### Vendored sources — `userland/anisette/**` (new)
- `oneios_anisetted.mm` — from `anisetted/unixnu_anisetted.mm` (MIT). Adapted: OneiOS names/paths only
  (binary `oneios-anisetted`, label `com.oneios.anisetted`, state dir `/private/var/oneios/adi`,
  `liboneios-ldid.dylib`, `oneios-fpdec`). **Added** `getenv("ONEIOS_ADI_DIR")` / `ONEIOS_ANISETTE_PORT`
  support (the launchd jobs pass these by env), with `--state-dir`/`--port` still overriding. Binds
  `INADDR_LOOPBACK` only. SPDX kept + vendoring note.
- `anisetted_http.h` — from `anisetted/anisetted_http.h` (MIT), same path adaptation. SPDX kept + note.
- `fpdec.c`, `fpdec.h` — from `anisetted/fpdec.c`/`.h` (no upstream SPDX → labeled **MPL-2.0**, the repo
  license) + vendoring note. Path/name adaptation; `UNIXNU_FPDEC_BACKEND` env → `ONEIOS_FPDEC_BACKEND`.
  **C symbol names kept** (`fuxi_*`, `rw_*`, `unixnu_fp_*`, `UNIXNU_FPDEC_LIBRARY_ONLY`) so the tests compile.
- `apple-auth-store-v1-md.patch` — kept verbatim as a **separate applied patch file** (applies to the
  pinned apple-auth checkout at build time).
- `com.oneios.anisetted.plist` — from `anisetted/org.unixnu.anisetted.plist`, adapted.
- `entitlements.plist` — from `anisetted/entitlements.plist` (generic; vendoring note added).
- `README.md` — new; component overview, license table, §2 network contract, build, launchd, host tests.
- `tests/test_anisetted_http.c` — ported (include path `../anisetted_http.h`).
- `tests/test_fpdec_crypto.c` — ported; the kernel-pager parity include is now guarded by `__has_include`
  (Stream D's `kernel/patches/oneios-hosted/fairplay/FairPlayPagerCore.h`, or a sibling `FairPlayPagerCore.h`
  an integration harness can drop in). The `fpdec.c` assertions always run; the `unixnu_fp_*` kernel-parity
  asserts run only under `#if ONEIOS_FP_PARITY`. See blockers (§5).
- `tests/host-test.sh` — new; compiles+runs both tests (`-Wall -Wextra -Werror`, ASan+UBSan by default,
  `ANISETTE_SAN=` to disable), prefers clang, falls back to gcc (`-D_GNU_SOURCE`, and GCC-only
  `-Wno-format-truncation` on the vendored `fpdec.c` path builder).

### Rust
- `tools/oneios-tool/crates/oneios-tool/src/build_anisette.rs` — **new**, Rust port of
  `scripts/build-anisetted.py` (no Python). `pub struct Options` + `pub fn build(root, &Options)`. Pins
  apple-auth v0.1.3 `98c862f` + MbedTLS 3.6.2 (URL+SHA), applies the store-v1-md patch, cross-compiles
  (macOS xcrun **or** Linux `scripts/ios/ios-clang` wrappers + cctools, mirroring build_sapd's iOS path),
  caches static deps under `out/anisette/deps`, ad-hoc signs with `entitlements.plist` via
  `oneios_ios::sign` (ldid fallback). Adds **no** crates.io deps (uses the existing `clap`, `rayon`,
  `oneios_common`, `oneios_ios`). This file is **currently an orphan module** (not referenced) because the
  wiring belongs to the orchestrator (build_guest.rs is shared) — see §2. It is `rustfmt`-clean and was
  compile-checked by temporarily wiring it (then reverted).
- `tools/oneios-tool/crates/oneios-fwprep/src/launchd/oneios_daemons.rs` — **new** (I own `launchd/**`).
  `pub(super) fn ensure(root, daemons)` adds `com.oneios.anisetted` when `/usr/libexec/oneios-anisetted` is
  staged (removed when absent → the `oneios-anisette=0` off path) and adds the mandatory `org.oneios.sapd`
  signer job unconditionally when `/usr/libexec/sapd-ios` is staged (never gated by a disable override),
  never clobbering an existing job of either label. 3 unit tests.
- `tools/oneios-tool/crates/oneios-fwprep/src/launchd.rs` — **changed** (2 lines, within my `launchd/`
  area): `mod oneios_daemons;` and `changed |= oneios_daemons::ensure(root, daemons);` in `own_jobs`.

### Pins (plan §4: apple-auth lines only)
- `scripts/setup/get-references.sh` — added the `apple-auth` TABLE row (`98c862f`, branch `main`) + comment.
- `docs/references.md` — added the apple-auth ranked-survey row (build input for `build guest anisette`).

### Reverted / untouched
- `build_guest.rs` was temporarily wired to compile-check `build_anisette.rs`, then **reverted to its
  original content** (zero anisette refs; `cargo fmt --all --check` passes). The wiring is handed off below.

## 2. Exact orchestrator wiring lines to add

In `tools/oneios-tool/crates/oneios-tool/src/build_guest.rs`:

1. Beside the other `#[path]` submodule decls (e.g. above `mod fairplay_build;`):
   ```rust
   #[path = "build_anisette.rs"]
   mod anisette_build;
   ```
2. In `enum Action` (e.g. after the `Fairplay(..)` variant):
   ```rust
   /// Build the on-device Anisette/ADI provider oneios-anisetted (+ fpdec).
   Anisette(anisette_build::Options),
   ```
3. In `execute()`, beside the other early-return dispatches (e.g. after the `Action::Fairplay` block):
   ```rust
   if let Action::Anisette(options) = &action {
       anisette_build::build(root, options)?;
       return Ok(());
   }
   ```
4. In `execute()`'s `settings` match, add `Action::Anisette(_)` to the `unreachable!()` arm list.

Recommended (plan §1 "on by default" for `build all`): give `AllOutput` a `--no-anisette` flag and, in the
`Action::All` arm, call `anisette_build::build(root, &anisette_build::Options::default_for_all(...))?` (or
construct `Options` with defaults) unless `--no-anisette`. Also register `build guest anisette` reachability
from top-level `build all` in `build_all.rs` the same way `guest all` components are, and have the image
build stage the signed `oneios-anisetted` into the firmware root at `/usr/libexec/oneios-anisetted` and into
the hosted addon/native kit paths (Stream E's `oneios-sapd` kit already consumes `oneios-anisetted`
present-only; `oneios-sapd/src/lib.rs` addon builder must pack it for the hosted/addon paths).

No new build step needs threading beyond the above; `build_anisette.rs` reuses `super::{IosEnv, build_jobs,
checked, output_text, Result}` from build_guest.rs (private items are visible to the child submodule, as with
`build_sapd.rs`).

## 3. CREDITS / NOTICE entries for the vendored code (for the orchestrator)

- **UniXNU/AppleAuthStore** @`ceacc01` — MPL-2.0 (file-level for the vendored sources):
  - `userland/anisette/oneios_anisetted.mm` — **MIT** (from `anisetted/unixnu_anisetted.mm`).
  - `userland/anisette/anisetted_http.h` — **MIT** (from `anisetted/anisetted_http.h`).
  - `userland/anisette/fpdec.c`, `fpdec.h` — **MPL-2.0** (from `anisetted/fpdec.c`/`.h`).
  - `userland/anisette/tests/test_anisetted_http.c`, `test_fpdec_crypto.c` — **MIT**.
  - `userland/anisette/com.oneios.anisetted.plist`, `entitlements.plist` — **MIT**.
  Each carries `// Vendored from UniXNU/AppleAuthStore@ceacc01 (MPL-2.0); adapted for OneiOS.`
- **apple-auth** v0.1.3 (`98c862f`) — **MIT**. Not vendored into git; a build input fetched by
  `build guest anisette` and linked as `libapple_auth_adi.a` (pinned in `docs/references.md` +
  `get-references.sh`).
- **MbedTLS 3.6.2** — Apache-2.0 OR GPL-2.0-or-later. Build input (downloaded + SHA-verified), not committed.

## 4. Test results (verbatim)

`userland/anisette/tests/host-test.sh` (clang, ASan+UBSan; benign `ld.gold` "Cannot export local symbol"
lines elided):
```
== oneios-anisetted host-test (clang) ==
--- 1. test_anisetted_http ---
PASS: test_anisetted_http
--- 2. test_fpdec_crypto ---
PASS: test_fpdec_crypto (fpdec.c only; kernel-pager parity skipped)
== oneios-anisetted host-test: PASS ==
```
Also confirmed passing with `gcc -std=c11 -D_GNU_SOURCE -Wall -Wextra -Werror` (+ `-Wno-format-truncation`
on the `fpdec.c` compile, a GCC-only false positive on the vendored path builder; clang needs no waiver).

Rust (`tools/oneios-tool`):
```
cargo test -p oneios-fwprep  →  launchd::oneios_daemons::tests: 3 passed; launchd::tests: 45 passed; 0 failed
cargo build -p oneios-tool --bin oneios-tool  →  Finished (clean)
cargo fmt --all --check  →  exit 0 (clean)
```
`build_anisette.rs` compile-checked via temporary build_guest wiring (`cargo check` clean;
`build guest anisette --help` renders), then the wiring reverted; the file is `rustfmt`-clean.

ObjC++ syntax check of the daemon (plan §6) with the on-host iOS SDK
`/mnt/seagate/arc/ios-sdk/iPhoneOS26.5.sdk`:
```
clang -target arm64e-apple-ios17.0 -isysroot <sdk> -std=c++20 -fobjc-arc -fsyntax-only -I. oneios_anisetted.mm
→ fatal error: 'apple_auth/core.hpp' file not found
```
Expected and acceptable (plan §6): `oneios_anisetted.mm` includes `<apple_auth/core.hpp>` /
`<apple_auth/store_core.hpp>`, which are generated when the pinned apple-auth is built by
`build guest anisette`. A bare `-fsyntax-only` without that build has no apple-auth include dir. Not a header
gap in the SDK; the SDK is iPhoneOS 26.5 (not 27) but that was not reached. The full compile/link (and the
arm64e cross-build + codesign) run under `build guest anisette` on a host with the iOS SDK — **not exercised
here** (needs the SDK toolchain + network for apple-auth/MbedTLS; no QEMU/phone per owner rule).

## 5. Blocked / left for integration

- **Kernel-pager parity in `test_fpdec_crypto.c`**: the byte-exact `fpdec.c` ↔ kernel pager parity assertions
  need Stream D's `FairPlayPagerCore.h`, which is **not yet in the worktree**
  (`kernel/patches/oneios-hosted/fairplay/` has `OneiOSFairPlay.cpp` but no pager archive). The test runs
  standalone now (parity compiles out) and will auto-enable the parity block once Stream D lands the header
  at `kernel/patches/oneios-hosted/fairplay/FairPlayPagerCore.h` (or an integration harness symlinks it next
  to the test as `FairPlayPagerCore.h`). Suggest the orchestrator confirm the final Stream-D path and, if it
  differs, add it to the `__has_include` list in `test_fpdec_crypto.c`.
- **`build guest anisette` not run end-to-end**: requires the iOS SDK cross toolchain + network
  (apple-auth clone, MbedTLS download). Compile-checked and formatted only. The orchestrator's `build all`
  on a proper host is the first real run; the signer page-size (`--pagesize`, default 16384) is governed by
  OneiOS's `oneios_ios::sign` and should be confirmed on a phone boot before any tagged release
  (S24 default-flip rule).
- **Hosted `sapd` launchd vs service-manager**: the hosted-XNU image runs `sapd` through its service-manager
  addon (`oneios-sapd/src/lib.rs`), not launchd. My fwprep `oneios_daemons::ensure` adds the `org.oneios.sapd`
  launchd job to the **firmware root fwprep prepares** (what the native iKernel boots) and makes it
  unconditional there; it does not touch the hosted service-manager path. Stream E's `native.rs` adds the
  same jobs per-session; both guard against duplicates. The orchestrator should confirm the two paths don't
  double-start on native (they key on the same label and skip when present).
- No new crates.io deps were added to `tools/oneios-tool` (shared Cargo.lock unchanged).
- Per Stream-A scope, I did **not** edit: `tools/sapd/**`, `runtime/**`, `kernel/patches/**`, the
  `oneios-sapd` crate, the shared oneios-tool entry files (`main.rs`, `build_all.rs`, `build_guest.rs` —
  reverted), `docs/releases.md`, `CREDITS.md`, `README.md`.
