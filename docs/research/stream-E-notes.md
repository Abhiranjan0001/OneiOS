# Stream E — native iKernel (from PR #547, fixed) — completion notes

Branch/worktree: `feat/appleauthstore-integration` (`/mnt/seagate/GitHub/OneiOS-appleauthstore`).
Scope: native iKernel service-dylib injection, software FairPlayIOKit, loader FairPlay refusal, Restart via the
exit-code contract, native-sapd kit staging of shims + the Anisette provider, new switches + docs.
All host-tested only (no phone boot, no QEMU). No `git` run by this stream.

## Key finding before implementing

Most of the Stream-E contract was **already present and correct in `main`** (this worktree is 129 commits ahead of
PR #547), so PR #547's buggy versions were NOT reproduced:

- `oneios-appleid-compat`, `identity-udid-version`, `identity-production-fuses` switches already exist.
- **Finding 2 (device-tree healing) is already implemented and gated** in `runtime/loader/src/machine.rs`
  (`udid_version: Option<u32>` gated on `identity-udid-version`; `production_fuses: bool` gated on
  `identity-production-fuses`; `model-number`/regulatory code via `default_regulatory_model`, default dev-fused).
  PR #547's ungated `heal_platform_tree_for_store` in `iokit.rs` was therefore **deliberately not ported** (it
  would re-introduce the ungated UDID/fuse change). `machine.rs` is not a Stream-E file and was not touched.
- The split shim consts (`APPLEID_DYLIB`, …) and their addon/guest paths already exist in
  `tools/oneios-tool/crates/oneios-sapd/src/lib.rs` (not a Stream-E file; left unchanged).

## Files changed (all under Stream-E ownership unless noted)

- `runtime/ikernel/src/loader.rs` — `cryptid != 0` FairPlay refusal (`find_fairplay_cryptid`, returns ENOEXEC/8
  with a clear log) + unit test `detects_fairplay_encrypted_macho_load_commands`.
- `runtime/ikernel/src/proc.rs` — native split-shim injection. `service_dylib` (single) → `service_dylibs` (up to 2:
  Mescal + one Apple-ID-family shim), `classify_service_dylibs` classifies **by path first**, `copy_env_strings`
  now takes `&[&[u8]]`. **Finding 6 fixed**: shim existence is resolved **once at init** (`init_first` stores
  `HAVE_MESCAL/APPLEID/ACTIVATION/LOCATION/FAIRPLAY`), so every spawn reads cheap atomics — never the 5 per-spawn
  stats PR #547 did. Reads `ONEIOS_IKERNEL_APPLEID_COMPAT`/`ONEIOS_IKERNEL_STORE_DOWNLOAD`. Adds the opt-in
  `ONEIOS_STORE_DOWNLOAD=1` env via `wants_store_download_env`. Tests added
  (`sapd_compat_classifies_account_store_activation_location_and_fairplay_targets`).
- `runtime/ikernel/src/iokit/fairplay.rs` — NEW. Software `FairPlayIOKit` device-identity service (ported hosted
  0118 / PR #547): identity selectors `0..=5,7,8,21,22,23,26,100` keyed to the persistent OneiOS identity;
  content-key / hardware-DRM frames are never faked (`kIOReturnUnsupported`). Gated `oneios-fairplay=`
  (`ONEIOS_IKERNEL_FAIRPLAY`, default on). SPDX GPL-3.0-or-later.
- `runtime/ikernel/src/iokit.rs` — wiring: `mod fairplay;`, `fairplay::init_shm()`, `fairplay::publish(...)` beside
  `time_sync::publish`, and `handles`/`open`/`call` dispatch in `serve()` beside `acm`/`time_sync`. The platform-id
  Option is kept by-ref for publish. (Device-tree healing NOT added — see Finding 2 above.)
- `runtime/ikernel/src/appleid.rs` — doc comment updated (FairPlayIOKit now exists by default).
- `runtime/xnuhost/src/ikernel_host/run.rs` — **Restart via the exit-code contract** (Finding 1 fixed). A
  `GUEST_RESTART_REQUESTED` flag + an `on_restart` control callback that sets it and sends SIGTERM to self (graceful
  stop); `main` returns `EXIT_RESTART` only **after every guard drops** (usb_mux restore, hid/control stop, bridge
  stop, display close, s24_reclaim stop, and the `sapd` Session Drop unmount on function return). **Never an
  in-process `exec`.** Pure helper `final_exit_code` + test `restart_request_maps_to_exit_restart_after_teardown`.
  Also sets `ONEIOS_IKERNEL_APPLEID_COMPAT`/`ONEIOS_IKERNEL_FAIRPLAY`/`ONEIOS_IKERNEL_STORE_DOWNLOAD` env for the
  iKernel child from the boot-args.
- `runtime/xnuhost/src/ikernel_host/control_link.rs` — **cross-file touch** (not in the explicit Stream-E list, but
  in `ikernel_host/` and unowned by any other stream; needed to deliver Restart end-to-end). Additive only: a
  `restart.request` control file, a `restart` flag in `Requests`, `ControlLink::start_with_restart(.., on_restart)`
  (old `start` kept as a wrapper, so no other caller changes), and a monitor handler mirroring the return path.
- `runtime/switches/src/lib.rs` — new boot-arg switches + tests (see below).
- `tools/oneios-tool/crates/oneios-sapd/src/native.rs` — stages the optional compat shims
  (`liboneios-appleid/activation/location/fairplay.dylib`) **and** the `oneios-anisetted` provider into the native
  session payload when present (verified as Mach-O; stale copies cleaned when absent; executables get 0o755). Adds
  the `com.oneios.anisetted` launchd job (`127.0.0.1:6969`) to the native session cache when the daemon is staged.
  Test `staged_kit_stages_verified_compat_shims_and_anisette_then_cleans_them_when_absent`; the existing
  "stage only the service" test's decoy was renamed to a non-compat path.
- `tools/oneios-tool/crates/oneios-sapd/src/kit.rs` — `oneios-anisetted` added as an **optional** kit member.
- `docs/switches.md` — documented every new/changed switch (default + off + host-tested-only note).

## Switches added (all boot-args, `line: false`), with defaults

| Switch | Default | Off | Consumer |
|---|---|---|---|
| `oneios-fairplay` | **1 (on)** | `=0` | native `iokit/fairplay.rs` (this stream); hosted 0118 (Stream D) |
| `oneios-auth-compat` | **1 (on)** | `=0` | hosted XNU exec injection (Stream D) |
| `oneios-store-compat` | **1 (on)** | `=0` | hosted XNU exec injection (Stream D) |
| `oneios-anisette` | **1 (on)** | `=0` | `oneios-anisetted` daemon (Stream A) |
| `oneios-fp-pager` | **1 (on)** | `=0` | hosted XNU FairPlay pager (Stream D) |
| `oneios-fpdec` | **1 (on)** | `=0` | `oneios-anisetted` /v1/fairplay endpoints (Stream A) |
| `oneios-store-download` | **0 (opt-in)** | (default off) | native `proc.rs` (this stream) |

`oneios-appleid-compat` (pre-existing, default on) help text extended to cover the native path.
I own the whole `runtime/switches` crate, so these definitions live here for every stream to consume — no other
stream can add them. Streams A/C/D should read, not redefine, these names.

## Orchestrator wiring the orchestrator must add (not done here — shared/other-stream files)

1. **`control_link.rs` cross-file touch**: please review the additive `on_restart` / `restart.request` support I
   added to `runtime/xnuhost/src/ikernel_host/control_link.rs`. If you prefer it elsewhere, the `run.rs` side only
   needs *some* channel that calls into `run.rs`'s restart path.
2. **App UI (Stream C / `userland/OneiOSApp`, not touched here)**: add a "Restart OneiOS" button that writes
   `private/var/oneios/run/restart.request` into the control dir. **Keep "Return to One UI" in row 0**; the restart
   button must NOT take row 0.
3. **`lib.rs` addon builder + `oneios-fwprep`**: `oneios-anisetted` is an optional kit member (kit.rs) and native
   consumes it, but `tools/oneios-tool/crates/oneios-sapd/src/lib.rs` (addon builder, not a Stream-E file) and
   Stream A's `oneios-fwprep` must actually *produce*/pack the `oneios-anisetted` binary for the image/addon paths.
   Stream A owns building `oneios-anisetted`.
4. **`build_sapd.rs` / `build all`**: no new flag added to `native.rs` (optional shim + anisetted staging is
   always-on when the files are present; the runtime off switch is `oneios-appleid-compat` / `oneios-fairplay`).
   Nothing to thread through, but confirm the native-sapd kit build stages the shim dylibs + `oneios-anisetted`.
5. No new crates.io deps were added (`sha2` was already a dependency of `ikernel`).

## Validation (host-tested only; no QEMU, no phone, no git)

Ran `cargo fmt --all` in `runtime`, `runtime/ikernel`, and `tools/oneios-tool`; `cargo fmt --all --check` is clean
in all three (no output). All four required suites pass with exit code 0:

```
##### ikernel test-host.sh #####
test loader::tests::detects_fairplay_encrypted_macho_load_commands ... ok
test proc::tests::sapd_compat_classifies_account_store_activation_location_and_fairplay_targets ... ok
test result: ok. 737 passed; 0 failed; 6 ignored; 0 measured; 0 filtered out; finished in 1.87s
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.02s
IKERNEL_EXIT=0

##### xnuhost --lib #####
test ikernel_host::run::tests::restart_request_maps_to_exit_restart_after_teardown ... ok
test result: ok. 819 passed; 0 failed; 3 ignored; 0 measured; 0 filtered out; finished in 31.35s
XNUHOST_EXIT=0

##### oneios-switches --lib #####
test result: ok. 12 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
SWITCHES_EXIT=0

##### oneios-sapd #####
test native::tests::staged_kit_stages_verified_compat_shims_and_anisette_then_cleans_them_when_absent ... ok
test result: ok. 46 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.13s
SAPD_EXIT=0
```

The four new Stream-E tests (`detects_fairplay_encrypted_macho_load_commands`,
`sapd_compat_classifies_account_store_activation_location_and_fairplay_targets`,
`restart_request_maps_to_exit_restart_after_teardown`,
`staged_kit_stages_verified_compat_shims_and_anisette_then_cleans_them_when_absent`) all pass. Not phone-booted and
not QEMU-booted (per owner rule), and no `git` was run in this worktree.
