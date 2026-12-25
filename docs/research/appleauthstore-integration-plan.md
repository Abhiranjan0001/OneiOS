# AppleAuthStore integration — shared contract and plan

Date: 2026-12-25. Branch: `feat/appleauthstore-integration` (worktree
`/mnt/seagate/GitHub/OneiOS-appleauthstore`). Owner decisions taken this session (akshaynexus):

- **Fully integrate AppleAuthStore's code**, keeping OneiOS's own `tools/sapd`.
- The **FairPlay kernel pager driver** (hosted XNU) ships **on by default** (off switch kept).
- **`fpdec`** (offline FairPlay decryptor) is **included by default**.
- The **SAP/Mescal signer on `127.0.0.1:8099` is mandatory and on by default** (no longer opt-in).
- Port AppleAuthStore's Apple Music / CoreFP engine changes **on top of** OneiOS's existing bridge
  (`tools/sapd`, `tools/sapd/compat`, `tools/sapd/fairplay_serve.c`); fix our FairPlay bridge from that work.
- Borrow the useful, fixed parts of **PR #547** (native iKernel injection, loader `cryptid` refusal,
  FairPlayIOKit bridge, Restart done correctly). Do **not** take PR #547's bugs (see research report).

Source of truth for AppleAuthStore code (read-only, do not edit):
`/tmp/claude-1000/-mnt-seagate-GitHub-OneiOS/fcc03a12-8c48-4f6d-9518-53b003a22a3a/scratchpad/refs/AppleAuthStore`
(HEAD `ceacc01`, MPL-2.0; `apple-auth` is MIT, `kernel-pager/FairPlayPager.c` is MIT).
PR #547 checkout: `/mnt/seagate/GitHub/OneiOS-pr547`. Full research report lives with the session that
produced it; its findings are summarised in the PR #547 section below.

This file is the **authoritative contract**. Every stream MUST follow the names, ports, paths, switches and
defaults here so the parallel work composes. If a change to the contract is needed, record it here.

---

## 0. Hard rules (CLAUDE.md) that bind every stream

- **No Python.** Every `*.py` from AppleAuthStore becomes a Rust `oneios-tool` subcommand or POSIX shell.
- **No Apple files in git or releases.** CoreFP/CoreADI/CommerceKit, APKs, cryptexes, decrypted binaries,
  FairPlay credential material: fetched at build/kit time into git-ignored `out/`/`inputs/`, never committed.
- **No combined patches.** Each logical change is its own commit (the orchestrator does all `git`; streams
  do NOT run `git`). Keep vendored upstream files as faithful imports with their SPDX headers intact; keep
  OneiOS adaptations identifiable.
- **Run `cargo fmt --all` after every Rust edit** in each touched workspace and verify `--check` passes.
- **Docs in the same change.** Update the doc table in CLAUDE.md for anything you touch.
- **Performance/slow paths:** a syscall ~70 us, a page fault ~30 us. No per-frame/per-spawn/per-key waste.
- **Way back to One UI must always work.** No side-key grabs, no reboot, no `/sys/power`, bind mounts always
  torn down. Restart must go through the session's exit-code contract, never an in-process `exec`.
- **Licensing:** vendored MPL-2.0 files stay MPL (file-level) with notices; `apple-auth` MIT; OneiOS Rust is
  GPL-3.0-or-later; compat shims BSD-2-Clause-Patent. CREDITS.md and the release add-on/NOTICE list must name
  every vendored component. (Orchestrator maintains CREDITS/releases/README index.)

## 1. Defaults (owner decision: everything applicable ON; keep an off switch)

| Capability | Switch / env | Default | Off |
|---|---|---|---|
| On-device Anisette/ADI provider `oneios-anisetted` (`:6969`) | hosted `oneios-anisette=`; native always-staged | **on** | `oneios-anisette=0` |
| SAP/Mescal signer `sapd` (`:8099`) | mandatory | **on, mandatory** | (no off switch; may be health-degraded) |
| Apple ID / store compat shim injection | hosted `oneios-appleid-compat=` (0124), native `proc.rs` | **on** | `=0` |
| Store/auth/cdpd/cloudd/apsd exec injection (XNU) | hosted `oneios-store-compat=`, `oneios-auth-compat=` | **on** | `=0` |
| FairPlayIOKit software bridge (native) + hosted 0118 | `oneios-fairplay=` | **on** | `=0` |
| FairPlay kernel pager driver (hosted XNU) | `oneios-fp-pager=` | **on** | `oneios-fp-pager=0` |
| `fpdec` offline decryptor (userspace, in `oneios-anisetted`) | `oneios-fpdec=` / backend auto | **on (compiled in, available)** | `oneios-fpdec=0` disables the endpoint |
| Store download / purchase install | `oneios-store-download=` / `ONEIOS_STORE_DOWNLOAD` | **opt-in** (purchase behaviour stays explicit) | default off |

Note for the S24 Ultra default-flip rule: these defaults are **host-tested only** here; before any **tagged
release** an A/B phone boot comparing `frame:`/`touch:`/`thermal:` and the sign-in log lines is required.
The PR is opened as a draft and says so. The off switches above are the documented rollback.

## 2. Network contract (all loopback only; shim refuses non-loopback by default)

### `oneios-anisetted` — `127.0.0.1:6969`
- `GET /`, `GET /v1/headers`, `GET /anisette` → **Type 1 GrandSlam Anisette** JSON. Keys:
  `X-Apple-I-MD`, `X-Apple-I-MD-M`, `X-Apple-I-MD-RINFO`, `X-Apple-I-MD-LU`, `X-Apple-I-SRL-NO`,
  `X-Apple-I-Client-Time`, `X-Apple-I-TimeZone`, `X-Apple-Locale`, `X-Mme-Device-Id`.
- `GET /store` → **Type 2 Store AMD** JSON. Keys: `X-Apple-AMD`, `X-Apple-AMD-M`, `X-Apple-AMD-RINFO`.
- `POST /reprovision`, `POST /store/erase`, `GET /health`.
- `GET|POST /v1/fairplay/{setup,status,decrypt,scan,import}` → drives `fpdec` (gated by `oneios-fpdec`).
- State dir `/private/var/oneios/adi` (mode 0700). Provisions against Apple GSA using vendored `apple-auth`.

### `sapd` — `127.0.0.1:8099` (mandatory)
- Existing SAP signing contract unchanged. Add an **Android ARM64 CoreFP** engine flavor alongside the
  current macOS x86-64 flavor, plus **Absinthe NAC** (from AppleAuthStore `sapd/absinthe_nac.c`).
- fp-engine fallback dir `/usr/libexec/oneios-fp-engines`; runtime override `/private/var/oneios/fp-engines`.

### Shim env (consumed by `tools/sapd/compat`)
- `ONEIOS_ANISETTE_URL` default `http://127.0.0.1:6969` — **loopback-only enforced**; a non-loopback host is
  refused unless `ONEIOS_ANISETTE_ALLOW_REMOTE=1` is explicitly set.
- `ONEIOS_AMD_URL` default `http://127.0.0.1:6969/store` — same loopback enforcement.
- `ONEIOS_STORE_DOWNLOAD` unchanged (opt-in).

## 3. Filesystem / binary names

- Daemon binary `oneios-anisetted`; launchd label `com.oneios.anisetted`; hosted job added by
  `oneios-fwprep`, native job added to the native-sapd kit.
- Signer binary stays `sapd`/`sapd-ios`; launchd label unchanged.
- Shim dylibs stay OneiOS's split set: `liboneios-appleid.dylib`, `liboneios-activation.dylib`,
  `liboneios-location.dylib`, `liboneios-fairplay.dylib` (the XNU inject patch allowlists these, NOT
  AppleAuthStore's single `libunixnu_apple_auth_store.dylib`).
- Vendored AppleAuthStore C/C++ sources keep their SPDX headers and a short `// Vendored from
  UniXNU/AppleAuthStore@ceacc01 (MPL-2.0); adapted for OneiOS.` line.

## 4. Stream ownership (disjoint; edit ONLY your paths; do NOT run git)

Shared `oneios-tool` entry files are **orchestrator-only**: `main.rs`, `build_all.rs`, `build_guest.rs`,
`build_sapd.rs`, `build_fairplay.rs`, `build_kit.rs`, `release/*`. Create NEW modules and hand the
orchestrator the one-line registration/wiring needed (write it in your completion note). Likewise
`docs/releases.md`, `CREDITS.md`, `README.md`, and the references index are orchestrator-merged — just note
your additions.

- **Stream A — Anisette daemon + fpdec + apple-auth pin.** Owns: `userland/anisette/**` (new; vendored
  `oneios_anisetted` = `unixnu_anisetted.mm` + `anisetted_http.h`, `fpdec.c`/`.h`, build glue, tests ported
  from `tests/test_anisetted_http.c` and `tests/test_fpdec_crypto.c`),
  `tools/oneios-tool/crates/oneios-tool/src/build_anisette.rs` (new),
  `tools/oneios-tool/crates/oneios-fwprep/src/launchd/**` (adds BOTH the anisetted job and makes the sapd
  job unconditional/default-on), `docs/references.md` + `scripts/setup/get-references.sh` (apple-auth pin
  only). Implements the §2 `oneios-anisetted` contract exactly.
- **Stream B — sapd signer: Android CoreFP + Absinthe NAC, mandatory/default-on.** Owns: `tools/sapd/src/**`,
  `tools/sapd/corefp/absinthe_nac.{c,h}` (vendored), `tools/sapd/patches/**` (if needed), `tools/sapd/README.md`,
  `docs/sapd.md`. Port `fetch-fp-engines.py`/`extract-fp-engines.py`/`build-sapd.py` logic into Rust in a NEW
  module `tools/oneios-tool/crates/oneios-tool/src/build_sapd_android.rs` (orchestrator wires it into
  `build_sapd.rs`). Add `sapd assets fetch --flavor android|macos`. Make the signer mandatory & default-on
  (remove opt-in gating; health-degrade, never silently off). Do NOT edit `tools/sapd/compat/**` (Stream C)
  or `build_sapd.rs` (orchestrator).
- **Stream C — compat shim (ObjC++) + our FairPlay bridge.** Owns: `tools/sapd/compat/**` (port
  `AppleAuthStoreCompat.mm` onto `OneiOSAppleID.mm`: AuthKit Anisette v3 provider hooks → `:6969`, Type 2 AMD
  from `/store`, the hardened **non-blocking loopback client** (no `poll()`, `SO_SNDTIMEO`/`SO_RCVTIMEO`,
  250 ms main-thread cap, negative backoff), dead-XPC guards, `disabled.plist` pure-C parser, IOKit
  tri-state classifier; vendor `compat/compat_policy.h` and `compat/fp_dead_xpc.h`; keep the `akpu`→`cku`
  keychain downgrade and add cdpd/cloudd/apsd roles), `tools/sapd/fairplay_serve.c` (fix our FairPlay bridge
  from the AppleAuthStore guard logic), compat tests (port `tests/test_compat_policy.c`, `test_fp_dead_xpc.m`).
  Update `docs/userland.md` 4c/4d. Do NOT edit `tools/sapd/src/**` (Stream B).
- **Stream D — kernel (hosted XNU) patches.** Owns: `kernel/patches/oneios-hosted/**` only. Add, as SEPARATE
  numbered `#if XNU_HOSTED` patches with `series` comments + `README.md` entries: (1) exec-time
  `DYLD_INSERT_LIBRARIES` + AMFI syscall-90 allowlist for auth/store/cdpd/cloudd/apsd (from
  `patches/xnu/apple-auth-store-inject.patch`, but allowlisting OneiOS's split dylibs from §3 and gated by
  `oneios-auth-compat=`/`oneios-store-compat=`, default on); (2) `CS_OPS_ENTITLEMENTS_BLOB`/`CS_OPS_TEAMID`
  from embedded entitlements (`csops-entitlements-teamid.patch`); (3) the FairPlay pager driver
  (`fairplay-pager/` archive from `kernel-pager/FairPlayPager.c` + `FairPlayPagerCore.h`, `/dev/oneios_fp`
  ioctls, `kern.oneios_fp_stats`) gated `oneios-fp-pager=` **default on**; (4) the one-line
  `vm_apple_protect.c` decrypt-failure → `KERN_MEMORY_ERROR` change. Obey the diagnostic-hook guard rule
  (check the gate before any dereference/cast). Keep `kernel/tests/host.sh` + check-invariants green.
- **Stream E — native iKernel (from PR #547, fixed).** Owns: `runtime/ikernel/src/**` (`proc.rs`
  service-dylib injection — classify by path FIRST, stat only the needed dylib, not 5 stats per spawn;
  `iokit/fairplay.rs` FairPlayIOKit bridge gated `oneios-fairplay=` default on; `loader.rs` `cryptid != 0`
  refusal with `ENOEXEC` + test; `appleid.rs`), `runtime/xnuhost/src/ikernel_host/{run.rs,session.rs}`
  (Restart via the existing `EXIT_RESTART=3`/`XH_HALT_RESTART` contract AFTER all guards drop — never
  in-process `exec`; keep "Return to One UI" in row 0), device-tree healing **gated behind
  `identity-udid-version`/`identity-production-fuses`** (do not change UDID of existing installs by default;
  `model-number` must satisfy the `/A` rule), `runtime/switches/src/**` (new switches),
  `tools/oneios-tool/crates/oneios-sapd/src/{kit.rs,native.rs}` (stage shim + `oneios-anisetted` into the
  native kit), `docs/switches.md`. Do NOT edit `tools/sapd/compat/**` (Stream C) or kernel patches (Stream D).

## 5. Orchestrator (not a stream) wires after streams land

- `oneios-tool` registration: `main.rs`, `build_all.rs`, `build_guest.rs`, `build_sapd.rs`,
  `build_fairplay.rs`, `build_kit.rs` — add the new components (anisette, sapd-android, compat) so each works
  standalone and through `build all`.
- `docs/releases.md` (kit/add-on members + `ios check-release-addons` list), `CREDITS.md` (MPL/MIT notices),
  `README.md` status, `docs/references.md` index, `docs/building.md` §10, `docs/architecture.md` if the
  part-fit changed.
- Separate per-stream commits (no squash), `cargo fmt --check`, full host tests (`runtime/host-tests.sh`
  with QEMU off, `kernel/tests/host.sh`, `.github/scripts/check-invariants.sh`, per-crate `cargo test`),
  then the draft PR to `main` with a categorized changelog and the host-tested-only / phone-boot-pending note.

## 6. Validation each stream runs itself (report results in the completion note)

- Rust: `cargo fmt --all --check` + `cargo test` for the crate(s) you touched (no network in tests).
- C: compile the ported `tests/*.c` with `gcc -Wall -Wextra -Werror` (+ ASan/UBSan if quick) and run them.
- ObjC/ObjC++: compile-check with the on-host iOS SDK at `/mnt/seagate/arc/ios-sdk/iPhoneOS26.5.sdk`
  (`clang -target arm64-apple-ios17.0 -isysroot <sdk> -fsyntax-only ...`); if it cannot link/compile, report
  exactly why (it is iPhoneOS 26.5, not 27 — a header gap is acceptable to note, not to work around).
- Do NOT run QEMU boots. Do NOT run `git`.
