# Stream B completion notes — sapd signer: Android CoreFP + Absinthe NAC, mandatory/default-on

Date: 2026-12-25. Worktree `/mnt/seagate/GitHub/OneiOS-appleauthstore`, branch
`feat/appleauthstore-integration`. Scope: §4 Stream B of the AppleAuthStore integration plan. I did **not**
run `git`.

## Summary

OneiOS's existing `tools/sapd` SAP/Mescal signer is kept and extended with AppleAuthStore's engine work:

- The vendored **Absinthe / NAC** engine (`corefp/absinthe_nac.c`, MPL-2.0) is wired into the signer path
  as a second engine behind `127.0.0.1:8099`, with the live `setup.icloud.com/setup/qualify/{cert,session}`
  handshake and new loopback routes.
- The signer is **mandatory and on by default**: there is no opt-in gate in sapd; `serve` always binds and
  logs it; a missing/invalid asset *health-degrades* the affected engine (`/health` JSON, 503 on that
  engine's sign) instead of taking the service off. The launchd job being unconditional is Stream A's
  `oneios-fwprep` (not edited here).
- An **Android arm64-v8a CoreFP engine flavor** is added beside the macOS x86-64 one: the `fp-engines`
  directory, the flavor selection, `sapd assets fetch --flavor android|macos`, the AOSKit NAC slice fetch
  (macos), and the Rust (no-Python) build fetch/extract/verify of the Apple Music APK ELFs.

## Files changed / added (only Stream B paths)

Added:
- `tools/sapd/corefp/absinthe_nac.h` — vendored (MPL-2.0) + SPDX/vendored header.
- `tools/sapd/corefp/absinthe_nac.c` — vendored (MPL-2.0) + SPDX/vendored header.
- `tools/sapd/corefp/nac_uc_api.c` — **new OneiOS** Unicorn vtable + platform-callback shim (GPL-3.0-or-later).
- `tools/sapd/corefp/tests/test_absinthe_nac.c` — vendored host unit test (MIT; include path adapted).
- `tools/sapd/src/nac.rs` — NAC FFI + `NacEngine`/`NacSigner` + iCloud handshake + base64/JSON helpers.
- `tools/sapd/src/engines.rs` — `Flavor`, `fp-engines` resolution, AOSKit load+fetch, Android ELF verify.
- `tools/oneios-tool/crates/oneios-tool/src/build_sapd_android.rs` — **new** Rust port of
  `fetch-fp-engines.py` + `extract-fp-engines.py` + `fetch-aoskit.py` + the asset-fetch parts of
  `build-sapd.py` (no Python). NOT yet referenced by any `mod` (orchestrator wires it — see below).

Modified:
- `tools/sapd/src/lib.rs` — `pub mod engines; pub mod nac;`.
- `tools/sapd/src/main.rs` — `sapd assets fetch [--flavor macos|android] DIR` (default = original 4-file
  behaviour, unchanged; `macos` also fetches the AOSKit slice; `android` verifies the staged arm64 engines).
- `tools/sapd/src/service.rs` — NAC engine state, `/nac/sign` (+ `/absinthe-sign`, `/absinthe`),
  `/nac/healthz`, `/nac/readyz`, unified `/health` JSON, startup "mandatory signer active" log, NAC
  prebuild thread, health-degrade semantics.
- `tools/sapd/src/httpc.rs` — `post_headers()` (POST with caller headers; the NAC session POST carries its
  request in `X-MMe-Nas-Session`).
- `tools/sapd/build.rs` — compile `corefp/absinthe_nac.c` + `corefp/nac_uc_api.c` via `cc`.
- `tools/sapd/Cargo.toml` — `[build-dependencies] cc = "1"` (already in the lockfile via `ring`).
- `tools/sapd/Cargo.lock` — adds only the `cc` dependency edge to the `sapd` package (no version bumps).
- `tools/sapd/README.md`, `docs/sapd.md` — NAC engine, flavors, `fp-engines`, mandatory/default-on, the
  DRM boundary now that fpdec/pager exist (sapd signs; decryption lives in fpdec/pager).

I did **not** touch `tools/sapd/compat/**`, `tools/sapd/fairplay_serve.c` (Stream C), `build_sapd.rs`,
`build_guest.rs`, `main.rs` or other shared oneios-tool entry files, `runtime/**`, kernel patches, the
`oneios-sapd` crate, or `oneios-fwprep` (I temporarily added and then **reverted** a `mod` line in
`build_guest.rs` only to compile/test `build_sapd_android.rs`; it is back to its original content).

## EXACT orchestrator wiring line for `build_sapd.rs`

`build_sapd.rs` is itself included via `#[path = "build_sapd.rs"] mod sapd_build;` in `build_guest.rs`, so
declare the new module **inside `build_sapd.rs`** (its `#[path]` resolves relative to the same `src/` dir):

```rust
#[path = "build_sapd_android.rs"]
mod android;
```

Then, in the sapd guest build flow (where the kit's `sapd-home`/`fp-engines` directory `dir` is known):

```rust
// macos flavor (default): the four CoreFP files + the AOSKit NAC slice, via the host sapd binary.
android::fetch_macos(&host_sapd_bin, &dir)?;                       // runs: sapd assets fetch --flavor macos DIR

// android flavor (when selected): download/extract/verify the arm64-v8a engines into DIR/fp-engines.
android::fetch_android(&dir.join("fp-engines"),
                       build_sapd_android::DEFAULT_APK_URL, &reuse_paths)?;
```

Add a `--flavor <macos|android>` arg (default `macos`) to the sapd build clap struct in `build_sapd.rs`
to choose between the two calls; both flavors should be reachable through `build all` as well. Public API
of the module: `fetch_macos(sapd_bin, dir)`, `fetch_android(fp_engines_dir, apk_url, reuse)`,
`DEFAULT_APK_URL`, `verify_aarch64_elf`, `verify_sap_symbols`.

## CREDITS.md / NOTICE additions (orchestrator-merged)

- `tools/sapd/corefp/absinthe_nac.c` and `absinthe_nac.h` — **MPL-2.0**, vendored from
  `UniXNU/AppleAuthStore@ceacc01` (platform-neutral Absinthe/NAC engine). File-level MPL notice present in
  each file's header (`SPDX-License-Identifier: MPL-2.0` + "Vendored from UniXNU/AppleAuthStore@ceacc01
  (MPL-2.0); adapted for OneiOS.").
- `tools/sapd/corefp/tests/test_absinthe_nac.c` — **MIT**, vendored from the same repo (`tests/`), SPDX
  header intact.
- `tools/sapd/corefp/nac_uc_api.c` — **OneiOS original**, GPL-3.0-or-later (not vendored).
- No new crates.io dependency on the shared `tools/oneios-tool` lock (the build module uses `curl`/`unzip`
  like the rest of the sapd build and a pure-Rust ELF verifier). `tools/sapd` gains the `cc` build-dep,
  already present in its own lockfile; the AOSKit fetch reuses the crate's existing `flate2`/`bzip2-rs`.

## Validation (host only — no QEMU, no git, no network in tests)

Vendored NAC C + shim, `gcc -Wall -Wextra -Werror` (and ASan/UBSan):
```
PASS: test_absinthe_nac
PASS: test_absinthe_nac          (ASan+UBSan)
shim OK                          (nac_uc_api.c -c, -Wall -Wextra -Werror)
```

`cargo check` of the `sapd` crate (compiles the `cc` C engine + shim and type-checks all Rust, incl. the
new `nac`/`engines` modules and `--tests`): **Finished** (a 0-byte `out/unicorn/host/libunicorn.so` stub
lets `build.rs` pass for `check`; it was removed afterwards).

`cargo test -p oneios-tool ... sapd_android_build` (the ported build logic — pure-Rust, links fine):
```
test build_guest::sapd_android_build::tests::rejects_non_aarch64_elf ... ok
test build_guest::sapd_android_build::tests::sap_symbol_verification ... ok
test build_guest::sapd_android_build::tests::best_candidate_prefers_arm64 ... ok
test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 159 filtered out
```

`cargo fmt --all --check`: **clean** in both `tools/sapd` and `tools/oneios-tool`.

The `sapd` crate's own unit tests (`nac::tests` base64/session-info/digest, `engines::tests`
flavor/ELF/octal) **type-check** (`cargo check --tests`) but were **not run** here because running them
links `libunicorn` (not built in this session); the equivalent ELF-verify/SAP-symbol logic is runtime-proven
by the 3 passing `build_sapd_android` tests above. They run under `scripts/sapd/host-test.sh` once the host
Unicorn is built.

## Blocked / remaining (explicit)

1. **Android arm64 SAP *runtime* engine is not wired.** This stream delivers the android flavor's
   asset pipeline (fetch/extract/verify/stage, `fp-engines` resolution, flavor selection, CLI + build
   wiring) and runtime verification of the staged `libCoreFP.so`/`libstoreapi.so`. The signer's SAP path
   still runs the **x86-64 CoreFP** engine (`machine.rs`/`shims.rs`). Driving the arm64-v8a `.so` engines
   under aarch64 Unicorn (a second guest machine honoring the five `REQUIRED_SAP_SYMBOLS` entry points) is a
   separate, larger engine and is **not** implemented. The **macos** flavor (x86-64 CoreFP SAP + AOSKit NAC)
   is fully wired end to end.
2. **Not booted / not fully run.** No phone and no built host Unicorn in this session: the NAC engine and
   the iCloud handshake are host-**compiled and type-checked**, not linked/run or phone-booted. Needs
   `oneios-tool build guest sapd` (Unicorn) + the AOSKit slice staged in `fp-engines` + a phone boot to
   confirm `sapd: NAC engine ready`, a `POST /nac/sign` 200, and `/health` showing both engines ready.
3. **Per-device NAC identity.** The engine uses its default (MacBookPro13,3) identity. The reference derives
   a per-device identity from `oneios-anisetted`'s provisioned `state.json` (IOPlatformUUID == X-Mme-Device-Id,
   per-device serial/MLB/MAC). Binding the NAC identity to Stream A's provisioned state is a follow-up (the
   C engine already accepts a `fuxi_nac_identity_t`; only `oneios_nac_engine_create` in `nac_uc_api.c` and a
   small Rust identity loader need to pass it).
4. **`scripts/sapd/host-test.sh`** is unchanged and still covers the SAP engine only; it does not exercise
   NAC (would need the AOSKit asset + network to `setup.icloud.com`). Left to the orchestrator/Stream owner
   to extend if a NAC host-test lane is wanted.
