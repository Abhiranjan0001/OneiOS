# OneiOS task reference

Apply the [scope and device rules](../CLAUDE.md) to every task. Use only the relevant sections.

[Commands](#command-index) · [Builds](#builds-and-tooling) · [Diagnostics](#phone-diagnostics) ·
[Git](#git-and-collaboration) · [Releases](#releases) · [Issues](#issues) ·
[Tracker](#public-device-tracker) · [Docs](#documentation)

## Command index

[Build the checkout's CLI](building.md#build-from-one-cli) and check `oneios-tool COMMAND --help`.
These are alternatives. For full syntax see the [CLI reference](../tools/oneios-tool/README.md)
and [command registry](../tools/oneios-tool/crates/oneios-tool/src/main.rs).

| Goal | Command after `oneios-tool` |
| --- | --- |
| Build one component | `build` with `kernel`, `runtime`, `ikernel`, `guest`, `helpers`, `gunyah`, `gsi`, `package` or `kit` |
| Prepare inputs or an image | `build fetch` or `build image`. `build all` includes image work. |
| Inspect or assemble artifacts | `remotezip`, `image`, `kernel`, `prelink`, `package` |
| Work on guest tools | `ios` for signing, Mach-O and add-ons, `a64` for ARM64 lowering, `corefp` for Linux tools |
| Inspect traces | `log`, `ioslog`, `sym`, `debug`, `warmup-select` |
| Check support or local settings | `devices`, `checks`, `switches`, `conf` (local image), `json` |
| Manage the Android app | `app version` or `app doctor` to inspect. `app build` and `app install` are separate. See also `app stage-scripts`, `app dir` and `app kb`. |
| Integrate services | `serve` (app protocol), `mcp` (phone controls), `rangeserve` (local files). `fwprep` is internal. |
| Prepare a release | `release-notes` previews text. `release` can publish. Follow the [release checklist](#releases). |

### Phone commands

Use [the installed-system procedure](../CLAUDE.md#existing-phone-installations) for backup,
component selection, verification and rollback. Check the [Gunyah preflight exception](../oneos/startup.md#4c-gunyah-readiness)
before checking a VM stage. `oneios-tool cycle` can build, test, stage,
switch, return and collect logs. Reserve it for an authorized full cycle.

| Goal | Command after `oneios-tool phone` |
| --- | --- |
| Check state | `status`, `ikernel status`, `preflight`, `sums`, `image-check` |
| Control a session | `switch`, `return`, `restart-ios`, `display-restart` |
| Back up or deploy | `pull-kernel`, `ikernel backup`, `ikernel update`, `manifest`, `addon`, `refresh-addons`, `stage` |
| Configure or install | `conf`, `identity`, `passcode`, `system-apps`, `install-ipa`, `oneinstaller` |
| Observe a session | `log`, `ioslog`, `pull-log`, `screenshot`, `procs`, `cpu`, `standby`, `media-waits` |
| Inspect or exercise hardware | `hw`, `touch`, `pen`, `backlight`, `ios-volume`, `camera-modes`, `camera-photo`, `wifi`, `sim`, `qrtr`, `benchmark`, `media-sample` |
| Inspect other actions before use | `ikernel`, `gsi`, `shell`, `inject`, `pull-data`, `sparse-write` and `prune` vary in scope and can change state. |

For a requested temporary test in a supported running native session,
`oneios-tool phone restart-ios --patch PATH` mounts a compatible executable until return.
Check for a new first frame. Use `phone ikernel update` only for persistent changes.

## Builds and tooling

- Use a supported local host or a runner you control. Never search for maintainer machines.
  Only if an existing `gh api --hostname github.com user --jq .login` succeeds as exactly
  `akshaynexus`, prefer suitable local Linux, then the configured Linux runner over Tailscale.
  Use the configured Mac for macOS work. Use only endpoints authorized for this session.
  Never install `gh`, sign in or switch accounts to activate this preference.
- Check space on the target volume before kernel builds and large copies. Preview cleanup
  with `./clean.sh`. Protect active jobs, uncommitted work and rollback files.
- Implement invocation, checks, staging and packaging in Rust under `tools/oneios-tool`.
  Support `build <component>` and `build all`, including GUI builds via `build all`.
  Include components by default or document the opt-out. Share artifacts and caches.
  Build each component once per run, using all CPUs unless `JOBS` or `--jobs` limits them.
  Migrate callers and retire obsolete launchers together.
- For apps, check `xtool sdk status` and `swift sdk list`. Prefer source builds with the xtool
  Darwin SDK, Swift and Clang. Honor SDK overrides, document exceptions and verify the bundle.

### Long jobs

Run long jobs in the background with saved logs. Use the environment's completion notifications
or `scripts/bg.sh NAME CMD` with tmux for persistent jobs. Follow filtered logs and verify the
exit status. Never use `sleep` or polling loops to wait for jobs.

Under AK Code (`T3CODE_PROGRESS_URL`, `AKCODE_PROGRESS_URL` or `T3CODE_THREAD_ID`), preserve
`T3CODE_*` and `AKCODE_*` variables. Keep default or `--progress text` output for long commands.
For builds, releases, staging, data pulls, GSI flashing and firmware preparation, avoid
`--quiet`, `-q`, `--json`, `--progress off`, `--progress json` and `AKCODE_PROGRESS=0`
unless machine-readable output is required. Route new long-running commands
and wrappers through `oneios_common::progress`.

## Phone diagnostics

Use `oneios-tool` with these arguments. Keep private traces local.

| Evidence | Command |
| --- | --- |
| Live host events | `phone log --follow --grep PATTERN` or `phone log --follow --markers` |
| Saved host log | `phone log --save FILE`, then `log summary FILE` or `log stacks FILE` |
| Guest events | `phone ioslog` for live output. For a hosted boot use `phone pull-log DIR`. For native takeover add `--native` while running or `--native --stopped` after exit, before the next switch. |
| Saved guest log | `ioslog health DIR/ioslog.txt`. Use `phone pull-data` only if the store itself is needed. |
| Live iOS display | For an [awake, upright SDR iKernel session](phone-takeover-screenshot.md), use only the direct GPU snapshot (`phone screenshot --out PATH` or `oneios_phone::snapshot::run`), including in tools and benchmarks. Use `--photos` or `oneios_phone::screenshot::run` only to test iOS’s own screenshot and Photos workflow explicitly. |

## Git and collaboration

- When authorized, assign independent work to parallel helpers on the same branch and
  worktree. Give each disjoint files and the same scope, safety and verification rules.
- If isolation requires another worktree, run host tests before merging. Boot changes to
  phone executables on authorized hardware before an isolated merge. This does not gate issue
  closure. Archive interrupted work, including untracked files, before cleanup. Remove the
  temporary branch and worktree after merge.
- Review each diff and [verify attribution](../CLAUDE.md#commit-and-pr-attribution).
  Before pushing to `main`, rebase onto or merge current `origin/main`.
- Target `akshaynexus/OneiOS` `main` for [device forks](forks.md). Follow
  [CONTRIBUTING.md](../CONTRIBUTING.md), isolate changes by profile or backend option and
  leave S24 Ultra defaults intact.
- In T3 Code, use `link_issue` for issues you take on and `link_pull_request(s)` for PRs
  you open, push to, review-fix or merge. Unlink closed issues and closed or merged PRs.

## Releases

1. Run and fix host tests separately. Apply the [S24 Ultra release check](../CLAUDE.md#verification).
2. Before publishing, [preview both bodies](building.md#public-release-notes) with
   `oneios-tool release-notes VERSION` and `oneios-tool release-notes VERSION --kit`.
   Put main changes in `docs/changelogs/v<VERSION>.md` and
   kit-only changes in `docs/changelogs/sapd-kit-<VERSION>.md`.
3. Use `oneios-tool release VERSION --skip-tests`. Keep runtime package and auth add-on checks enabled.
4. After publication, automatically review all open issues using the rules below.

Use short, user-facing bullets under sentence case `##` headings. Link each change to its PR
or commit when possible. Keep migration warnings and compatibility limits. GitHub supplies the
title and the CLI adds comparison links and APK updater metadata. Omit routine setup reminders,
test and phone results, logs, checksums, build details, raw commit lists and issue triage.

## Issues

- Include `Fixes #N` or `Closes #N` in PR descriptions for fully resolved issues.
- After every public release, read every open report and latest comments, including older issues.
  Match the device, engine, build and symptoms to the published tag and shipped assets, including
  the app revision. A changelog entry or commit on `main` alone is insufficient.
- Recheck before closing. Close confirmed fixes as completed without asking again. Keep partial fixes, uncertain matches,
  regressions on the new build and active trackers open. Verify closures and report links to fixes
  and reasons for leaving issues open.
- **Galaxy A-series iKernel** is unsupported unless a merged support PR covers the model.
  Check the engine, model, comments and linked PRs. Keep reports open during active support PRs
  and review those PRs on merit. Otherwise reply once and close individual unsupported requests
  and reports as **not planned**. Community boots and automatic profiles do not establish support.
  Assess hosted XNU, mixed trackers and supported-device bugs separately. Resolve uncertainty first.

## Public device tracker

Use [the tracking guide](../.claude/skills/track/SKILL.md) for `akshaynexus/OneiOS` and
`s24-ultra`. Forks use their own phone and the [generic guide](../skills/iosonand/SKILL.md).
Read and verify `cli.mjs` before use. Sign in via gist proof only. On a 401, skip writes and tell
the maintainer to run `/track` once. Ask before overriding manual states or uploading any media.
Follow the saved `auto`, `ask` or `off` policy. Host checks and releases alone never change
device status. Use short, categorized summaries and link fixes where possible. Include
host and device evidence in tracker updates and handoffs.

## Documentation

Update the relevant chapter with the code. Keep indexes short and preserve incoming links.
Use plain status tables. No emojis in docs, README or its sync script.

- **Procedure**. Give prerequisites, the smallest working command and a success check.
  Explain effects and rollback before commands that change installed state.
- **Reference**. Group related options. Put exact values in tables and link to one explanation.
- **Evidence**. Keep the device, build, engine, date, measurement and public source. Label
  assumptions and historical commands. Omit assignments, chat prompts, serials and local paths.

| You changed | Update |
|---|---|
| How far the boot gets | [Device results](../README.md#devices) and the relevant [hosted boot notes](../kernel/patches/oneios-hosted/README.md) |
| A build or run step, a script's options, an output path | `docs/building.md` (and the script's header comment) |
| How the parts fit together | `docs/architecture.md` |
| xnuhost, the loader (`runtime/loader`, the device tree), `hostcall.h` | `docs/booter.md` |
| A kernel patch | `kernel/patches/oneios-hosted/series` comments and `README.md` |
| The prelink, `kernel.kc` | `kernel/prelink/README.md` |
| The kernel build, the iPhone profile | `kernel/README.md`, `kernel/profiles/iphone18-2-ios27.md` |
| The image set, the IPSW profile | `docs/image-format.md` |
| Root tweaks, daemon policy, the device identity, guest helpers | `docs/userland.md` |
| A hardware bridge or driver (touch, pen, audio, camera, encoder, Wi-Fi, ...) | `docs/hardware.md` and its `README.md` |
| The GPU path | `docs/gpu.md` |
| The display helper | `runtime/display/README.md` |
| The runtime package, releases, CI, the `app/` submodule | `docs/releases.md` (and `oneos/interface.md` for the fork's ABI) |
| `oneios-tool` (any command) | `tools/oneios-tool/README.md`, [build guide](building.md) and the command index above |
| A reference repo or pin | [References](references.md) and, for fetched dependencies, `scripts/setup/get-references.sh` |
