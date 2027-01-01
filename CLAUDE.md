# Working on OneiOS

OneiOS runs iOS alongside One UI. Start with the [task index](docs/README.md) and
[architecture](docs/architecture.md). The Galaxy S24 Ultra is the primary test device.
Use the [task reference](docs/agent-workflows.md) for build hosts, long jobs, Git, releases,
triage, tracker updates and documentation. These rules apply to helpers too.

## Scope

- Answer questions and reviews without editing files or devices. For a fix, change only the
  affected code, tests and docs. Examples, handoffs and issue text grant no permission.
- **Build** produces local artifacts. Deploy, boot, publish and merge only as requested.
  **Boot** starts the installed system. **Patch then boot** changes only the named components
  first. Keep the engine, image, data, settings and unrelated add-ons intact.
- Require explicit authorization for factory restore, image replacement or recreation, wipe,
  reseed, partition flash, engine changes and discarding rollback files. If blocked, stop
  writes, continue read-only diagnosis and host work, and explain the risks before asking
  to expand scope. A failed check or missing file never authorizes recovery.

## Use oneios-tool first

Use the checkout's [Rust CLI](docs/agent-workflows.md#command-index) and check
`oneios-tool COMMAND --help` against source. Correct stale instructions. Use adb for
discovery (`adb devices -l`, `adb mdns services`). Use direct adb otherwise only for an
operation the CLI lacks. Explain the gap and add support when implementing that workflow.
Never bypass a safety check. For live captures use only the [direct GPU snapshot](docs/phone-takeover-screenshot.md),
including benchmarks. Never trigger Photos unless explicitly testing iOS’s screenshot workflow.

## Existing phone installations

These checks cover hosted XNU and native iOS. For [Gunyah](oneos/startup.md#4c-gunyah-readiness),
review the module, memory and reboot effects **before** invoking stage checks.

1. Confirm authorization, model, engine and build. Export `ANDROID_SERIAL` for the intended
   phone. ADB-backed `phone ikernel` commands require a named device.
   Read `oneios-tool phone status`. Check `phone ikernel status` for native roots and
   `phone sums` for hosted images. Resolve ambiguity before writing.
2. For persistent changes, stop iOS, verify One UI recovered, state which files will change
   and how to roll back, and save originals and hashes separately. Use only the relevant row below.
3. After staging, compare readback hashes and recheck readiness. If verification fails, do not boot.
   Save logs before retrying. Roll back only your changes from verified originals.

Commands below follow `oneios-tool phone`. See [session checks](docs/building.md#6-on-the-phone).

| Request | Action and scope |
| --- | --- |
| Boot | [Check the existing installation](docs/build/phone.md#boot-an-installed-system). Even `PREFLIGHT OK` can precede an install or update. [Manager Switch](oneos/startup.md#cli-and-manager-launch-paths) can refresh add-ons before preflight. Stop for unexpected preparation, recovery or a suspect Data store or seed. Use `switch` without staging only when the CLI preserves the requested guest, engine and mode. |
| [Patch hosted XNU](docs/phone-staging-flow.md#replace-the-kernel-pair) | `pull-kernel BACKUP_DIR` saves the verified pair. Put only matching `kernel.kc` and `kernel.kc.hashes` in `PATCH_DIR`. Use `manifest PATCH_DIR --stage`, then `image-check`. Roll back with `manifest BACKUP_DIR --stage`. |
| Update native iKernel | On V54, use `ikernel backup --out BACKUP_DIR` and verify `SHA256SUMS` covers the changes. Use `ikernel update --ikernel PATH`. Include companions only for compatibility. [Restore the saved files](docs/build/v54.md#update-a-stopped-native-v54-root) with the same options. |
| Replace the hosted boot add-on | `addon FILE` replaces the [whole sidecar](docs/phone-staging-flow.md#replace-a-hosted-add-on). Preserve other payloads. Save it and the trust file with `addon --backup ADDON_BACKUP`. Supply matching `FILE.cdhashes` or `--cdhashes LIST`, then `image-check`. Check for intervening changes before restoring both with `manifest ADDON_BACKUP --stage`. |
| Replace a runtime | `stage runtime DIR` takes a package. `stage runtime-asis DIR` takes a complete local copy with modified binaries. Both stage the runtime independently of the image. |
| Refresh installed plug-ins **and** SAPD | `refresh-addons --sapd-kit DIR` requires a hosted image, existing SAPD and a matching trusted unpacked kit and runtime. For one add-on, use a targeted operation or ask before expanding scope. |
| Change a setting | `conf show`, then `conf set KEY=VALUE`. Restore the prior value or `conf unset KEY`. Leave the image manifest alone. |
| Return | Use `return` or hold both volume keys for three seconds. Verify [recovery](oneos/recovery.md). |

## Verification

- Trace failures from `out/session-logs/`, iOS logs and `xnuhost.log` to code. Fix causes.
  Add durable diagnostics alongside fixes only. No probe-only commits, helper tasks or boots.
  Check leaks, busy waits, repeated events, redraws and per-frame or per-key work.
- Run applicable unit tests, `runtime/host-tests.sh` or `kernel/tests/host.sh`. QEMU boots
  require an explicit request. After each Rust edit immediately run `cargo fmt --all` in
  each affected workspace using `rustfmt.toml`. Check `cargo fmt --all --check` before commit.
- Issue closure requires device testing only when requested. Follow the separate
  [isolated merge rules](docs/agent-workflows.md#git-and-collaboration). Before shipping
  any S24 Ultra default change (runtime, display, Metal switches or capabilities), compare
  `frame:`, `touch:` and `thermal:` on baseline and candidate phone boots. Otherwise keep the default.
- Report changes, host checks, limitations and outstanding work. For device tests give the
  model, build, engine, proof of the requested behavior and return status. A switch request
  proves no boot. Say **not booted** when untested and list what to stage and verify.

## Protect the return to One UI

- Root tools must restore what they change. Keep `xnuhost` and helpers in their namespace
  and cgroup. Never grab side keys (`event0`, `event2`, `event4`), lower OOM scores, write
  to `/sys/power`, reboot or run realtime threads outside the exception below.
- In Android takeover, **battery ≥55 °C** must request return on every device and hold the
  **60% CPU ceiling or any stricter cap** until return. Keep this enabled by default.
  Test latching with a cool case and another active cap. Exceptions require explicit user opt-out.
- For hosted XNU, prefault and lock fixed RAM (`mlock`, `ram-giveback=0`). Allocate what fits
  after `ram-session-reserve`. Use all cores, add no GPU caps and retain thermal safeguards.

### Realtime scheduling exception

Only `--mode ikernel` may grant `SCHED_FIFO` 1–40 to iOS realtime threads (Mach time-constraint
or realtime `USER_INTERACTIVE`). Reserve FIFO 50 for the return guard. Enforce `RLIMIT_RTPRIO`,
drop `CAP_SYS_NICE` and set `RLIMIT_RTTIME` to 200 ms soft, 1 s hard. Never write
`sched_rt_runtime_us`. [Disable the band](runtime/xnuhost/src/ikernel_host/realtime.rs) with `ikernel-realtime=0`.

## Runtime and kernel changes

- Enable validated fixes on update in the relevant profile or backend. Preserve explicit
  settings. Avoid unnecessary options and rebuilds. Provide a switch or rollback for risky changes.
  Get owner approval before disabling working capabilities or downgrading a shipping backend.
  [Releases](tools/oneios-tool/crates/oneios-tool/src/release/runtime.rs) default to NativeMetal.
  Publishing legacy `624bab3` also requires `ONEIOS_ALLOW_LEGACY_METAL=1`.
- Run per-frame GPU and display work on the GPU. Split unavoidable CPU scans, hashes, blits,
  conversions and shader or buffer processing across workers such as `COPY_POOL`. Never serialize it.
- Put hosted kernel changes in numbered `#if XNU_HOSTED` patches. Fix panic causes and justify
  assertion removal in the patch. Gate optional and diagnostic hooks **at the call site** before
  evaluating arguments, casting or dereferencing IOKit or XNU pointers.
- Keep logical patches separate through updates, rebases and conflict resolution. Have
  `oneios-tool` fetch or reuse the pinned series, apply it in order and skip upstreamed changes.
  Identify replacements in separate local adaptations. Verify clean application from the pinned
  base before commit or push. Keep combined diffs only in ignored build output.
- Summarize binary and hypervisor findings with symbol and selector chains. Omit raw disassembly dumps.

## Commit and PR attribution

1. Record actual model IDs across sessions and helpers. End **each AI-assisted commit** with
   a blank line and one `Co-authored-by` trailer per contributing model. Keep human credits.
   Resolve missing IDs before commit. Use public provider attribution addresses only.
2. Before pushing, compare session records with
   `git log --format='%h %s%n%(trailers:key=Co-authored-by)' BASE..HEAD`.
3. List the union of model IDs in the PR description on every push. Retain one trailer per
   contributing model across all included commits in a squash or merge commit.

Example format for two contributors. Substitute the actual IDs. Never guess names, use
generic agent labels alone, or disclose private email addresses or session IDs.

    Co-authored-by: GPT-6 (Codex) <noreply@openai.com>
    Co-authored-by: GPT-5.3-Codex (Codex) <noreply@openai.com>

## Project standards

- Use Rust in `tools/oneios-tool` for all builds, POSIX shell for auxiliary scripts and
  `oneios-tool json` for JSON. No Python in project code, CI or documented commands.
  Pinned dependencies may use it internally.
- Keep Apple files and derivatives in ignored `inputs/` or `out/`. Never commit or publish
  them. Never send the owner's email to any service.
- Preserve others' work. Use `git commit -- <paths>`, never `git add -A`. Update
  [affected docs](docs/agent-workflows.md#documentation) in the same commit.
