# OneiOS contributor guide

OneiOS runs iOS alongside One UI. Start with the [device list](README.md#devices) and
[architecture](docs/architecture.md). The Galaxy S24 Ultra is the primary test phone.
Use the actual target's engine, profile and installed build.

## Scope

- Answer questions and reviews without changing files or device state. For a fix, change only
  what the requested outcome needs, including relevant tests and documentation.
- **Preserve the current installation.** “Boot” means start the installed system. “Patch the
  kernel and add-ons, then boot” means update those components on that installation and boot it.
  Keep the image, user data, settings, unrelated add-ons and engine intact.
- **Require explicit authorization** to restore a factory image, replace or recreate an image,
  wipe or reseed data, flash a partition, change engines or discard rollback files.
  A boot failure, missing file or suggested recovery command does not grant that permission.
- If a safe patch is blocked, stop device writes. Continue read-only diagnosis and host work.
  Explain the blocker, what would change and what could be lost before asking for a wider action.
- A build ends with artifacts. Verify each patch. Only deploy, boot, publish or merge
  when included in the task. Keep unrelated cleanup and refactors out of the diff.

## Where to work

| Area | Start here |
| --- | --- |
| Runtime, session and device behavior | `runtime/xnuhost/`, [booter](docs/booter.md), [hardware](docs/hardware.md) |
| Hosted XNU kernel and collection | `kernel/patches/oneios-hosted/`, [prelink](kernel/prelink/README.md) |
| Guest changes and graphics | `userland/`, [userland](docs/userland.md), [GPU](docs/gpu.md) |
| Builds, packaging and phone operations | `tools/oneios-tool/`, [CLI reference](tools/oneios-tool/README.md) |
| Image contents and profiles | `profiles/`, [image format](docs/image-format.md) |

## Use oneios-tool first

Use the repo's Rust CLI for supported operations. Check `oneios-tool --help`, then
`oneios-tool COMMAND --help` and the relevant subcommand. Prefer the checkout's binary if
the installed version differs. See the [command index](docs/agent-workflows.md#command-index)
and [CLI reference](tools/oneios-tool/README.md) for arguments and examples.

Use adb for discovery (`adb devices -l`, `adb mdns services`). For other operations, use
direct adb only if the CLI lacks the operation. Explain the gap and add support in
`tools/oneios-tool` when implementing that workflow. Do not bypass a failed CLI safety check.

| Task | Commands after `oneios-tool` |
| --- | --- |
| Build one component | `build kernel`, `build runtime`, `build ikernel`, `build guest` or `build package`. Use the matching profile. |
| Inspect device support and settings | `devices`, `checks`, `switches`. Use `phone conf show` for live configuration. |
| Inspect the Android app | `app version`, `app doctor`. Use `app build` or `app install` only for the requested step. |
| Inspect a live session | `phone log --follow`, `phone ioslog`, `phone procs`, `phone screenshot --out PATH` |
| Analyze saved logs | `phone pull-log DIR`, `log summary`, `log stacks`, `ioslog health`, `sym kernel` |
| Run a full test cycle | `cycle` can build, test, stage, switch, return and collect logs. Use only when the whole cycle is in scope. |

## Existing phone installations

Use an authorized host and phone. Identify the target with `adb devices -l`.
Check `oneios-tool phone status` and `oneios-tool phone sums`. For iKernel, also check
`oneios-tool phone ikernel status`. Resolve ambiguous targets or mismatched builds before writing.

Before staging persistent changes, return to One UI with iOS stopped, save the affected originals
and record their hashes. Keep backups separate from new files. State which components will
change and how to roll them back. Use [the phone guide](docs/building.md#6-on-the-phone)
and the installed CLI's `--help` to confirm prerequisites.

**Choose only the rows the task requires.** Commands below follow `oneios-tool phone`.

| Request | Action |
| --- | --- |
| Boot the current installation | Run `preflight`. Verify hosted images with `image-check` where applicable. Use `switch` with the existing selection. Skip staging. |
| Patch hosted XNU | Save the verified pair with `pull-kernel BACKUP_DIR`. Stage only matching `kernel.kc` and `kernel.kc.hashes` with `manifest PATCH_DIR --stage`. Run `image-check`. |
| Update the installed iKernel binary | Use `ikernel update --ikernel PATH`. Include companion binaries only when required for compatibility. |
| Replace a hosted boot add-on | Save the add-on and owner trust with `addon --backup ADDON_BACKUP`. Stage `addon FILE` with matching `FILE.cdhashes` or `--cdhashes LIST`. Verify with `image-check`. |
| Stage a runtime | Use `stage runtime DIR` for a runtime package or `stage runtime-asis DIR` for a copy of the installed runtime with changed binaries. Neither requires `stage image`. |
| Refresh installed plug-ins and SAPD together | Use `refresh-addons --sapd-kit DIR` only with SAPD installed and a matching unpacked kit and runtime. For a single add-on, use a targeted operation or ask before refreshing anything else. |
| Change a session setting | Use `conf show` and `conf set KEY=VALUE`. Leave the image manifest alone. |
| Return to One UI | Use `return` and verify recovery. |

Recheck hashes after staging. If verification fails, do not boot. If a boot fails, preserve
logs. Limit rollback to changes made in this task, using the saved originals. For hosted XNU,
`manifest BACKUP_DIR --stage` restores the saved kernel pair. For a boot add-on, use
`manifest ADDON_BACKUP --stage` to restore its files. A factory restore is a separate task.

## Verification

- Trace failures from `out/session-logs/`, iOS logs and `xnuhost.log` to code. Fix the cause.
  Add durable diagnostics alongside fixes. No probe-only commits, helper tasks or boots.
  For performance issues check leaks, busy loops, polling, repeated events, redraws and per-frame or per-key work.
- Run relevant unit tests, `runtime/host-tests.sh` or `kernel/tests/host.sh`. Use QEMU boots
  only on explicit request. Immediately after each Rust edit, run `cargo fmt --all` in each touched workspace.
  Use the repo’s `rustfmt.toml` and verify `cargo fmt --all --check` before committing.
- Issue closure does not require a phone boot unless requested. Separate checks apply to
  [isolated helper merges](docs/agent-workflows.md#git-and-collaboration) and shipping defaults. **Before shipping a changed S24
  Ultra default**, compare baseline and candidate phone boots using `frame:`, `touch:` and
  `thermal:` logs. Otherwise retain the existing default.
- Report changes, checks, limitations and remaining work. For phone tests include device, engine,
  build, evidence of the requested behavior and return status. A successful switch request alone
  does not prove a boot. If device behavior remains untested, say **not booted**.

## Protect the return to One UI

- Root phone tools must restore what they change. Keep `xnuhost` and helpers in their namespace
  and cgroup. Never grab side keys (`event0`, `event2`, `event4`), lower OOM scores, write to
  `/sys/power`, reboot or use realtime scheduling outside the exception below. See [the interface](oneos/interface.md).
- In Android takeover on every device, battery temperature **≥55 °C** must request return to One UI
  and hold CPU at **60% or lower** until return. Preserve stricter caps. Test the latched limit and
  return with a cool case and with another cap active. Keep this enabled in all defaults.
  Any exception requires an explicit user opt-out.
- Keep guest RAM fixed, prefaulted and locked (`ram-giveback=0`, `mlock`). Allocate what fits
  after `ram-session-reserve`. Use all CPU cores and do not add GPU caps. Preserve thermal safeguards.

### Realtime scheduling exception

Only `--mode ikernel` may run iOS-designated realtime threads (Mach time-constraint or realtime
`USER_INTERACTIVE`) at `SCHED_FIFO` 1–40. Only the return guard may run above that band, at FIFO 50.
Enforce `RLIMIT_RTPRIO`, drop `CAP_SYS_NICE`, set `RLIMIT_RTTIME` to 200 ms and never write
`sched_rt_runtime_us`. Disable with `ikernel-realtime=0`. See
[realtime.rs](runtime/xnuhost/src/ikernel_host/realtime.rs).

## Runtime and kernel changes

- Enable validated fixes in the applicable device or backend defaults so existing installs benefit
  on update. Preserve explicit settings. Avoid new settings or image rebuilds unless necessary.
  Provide a switch or documented rollback for risky changes. The S24 Ultra release check applies
  to runtime config, display, Metal switches and capability flags.
- Get owner approval before disabling a working capability or downgrading a shipping backend.
  Releases default to `metal2vulkan-rt`. Publishing legacy `624bab3` also requires `ONEIOS_ALLOW_LEGACY_METAL=1`.
- Never process frames on a single CPU thread in GPU or display hot paths.
  Run per-frame processing on the GPU. If CPU work is unavoidable, split scans, hashes, blits,
  conversions and shader or buffer processing across workers such as `COPY_POOL`.
- Put hosted kernel changes in numbered `#if XNU_HOSTED` patches. Fix panic causes and document
  any assertion removal in the patch. Gate optional and diagnostic hooks **at the call site**
  before evaluating arguments, casting or dereferencing IOKit or XNU pointers.
- Keep each logical change in a separate patch. Never squash patch series during dependency
  updates, rebases or conflict resolution. Keep local adaptations separate and apply upstream patches in order.
  Have `oneios-tool` fetch or reuse the pinned series, skip changes already upstream and identify
  which patches local adaptations replace. Verify clean application from the pinned base before
  committing or pushing. Combined diffs belong only in ignored build output.
- For binary or hypervisor analysis, summarize the relevant symbols and selector chains. Omit raw disassembly dumps.

## Project standards

- Use Rust in `tools/oneios-tool` for build orchestration. Keep one build entry point.
  Use POSIX shell only for auxiliary scripts and `oneios-tool json` for JSON. No Python in
  project code, CI or documented commands. Pinned dependencies may use Python internally.
- Keep Apple files and derivatives in ignored `inputs/` or `out/`. Never commit or release them.
  Never send the owner's email to any service.
- Preserve others' work. Use `git commit -- <paths>`, never `git add -A`.
  Update affected docs in the same commit.
- Follow the relevant [task reference](docs/agent-workflows.md) for builds, long jobs, phone
  diagnostics, Git, releases, issue triage, tracker updates and documentation. These procedures
  apply only when performing that task.
