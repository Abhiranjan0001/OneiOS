# OneiOS task reference

Use the section for the task you were given. The [scope and device rules](../CLAUDE.md) apply throughout.

## Command index

From the repository root, build the CLI if needed.

```sh
cargo build --locked --release --manifest-path tools/oneios-tool/Cargo.toml -p oneios-tool
tools/oneios-tool/target/release/oneios-tool --help
```

Use the configured target directory if Cargo overrides it. The tables list command names,
not sequences. Check arguments with `oneios-tool phone addon --help`, for example.
See the [Rust command registry](../tools/oneios-tool/crates/oneios-tool/src/main.rs)
and [CLI examples](../tools/oneios-tool/README.md). Keep this index current when commands change.

| Work | Commands after `oneios-tool` |
| --- | --- |
| Build components | `build` followed by `kernel`, `runtime`, `ikernel`, `guest`, `helpers`, `gunyah`, `gsi`, `package` or `kit` |
| Prepare inputs or a full build | `build fetch`, `build image`, `build all`. Full builds include image work. |
| Work with local artifacts | `remotezip` for archive members, `image` for image sets, `kernel` for build internals, `prelink` for kernel collections, `package` for validation and archives |
| Guest toolchains | `ios` for signing, Mach-O checks and add-ons, `a64` for ARM64 lowering, `corefp` for the Linux CoreFP tools |
| Inspect logs and binaries | `log` for xnuhost, `ioslog` for saved iOS logs, `sym` for symbols, `debug` for comparison helpers, `warmup-select` for pipeline traces |
| Check support and config | `devices`, `checks`, `switches`, `conf` for local image settings, `json` for scripts |
| Android app | `app` followed by `version`, `doctor`, `build`, `install`, `stage-scripts`, `dir` or `kb` |
| Device work | `phone` for individual operations, `cycle` for an end-to-end test |
| Services | `serve` for the app protocol, `mcp` for phone controls, `rangeserve` for local files. `fwprep` is an internal firmware helper. |
| Releases | `release-notes` for preview, `release` for packaging and optional publication |

### Phone commands

Prefix each entry with `oneios-tool phone`. Use [the existing installation workflow](../CLAUDE.md#existing-phone-installations)
before making changes. Commands in the same row may have different side effects.

| Work | Commands |
| --- | --- |
| Inspect installed state | `status`, `preflight`, `sums`, `image-check`, `pull-kernel` |
| Control sessions | `switch`, `return`, `restart-ios`, `standby`, `display-restart` |
| Stage selected components | `manifest`, `addon`, `refresh-addons`, `stage` |
| Configure or install | `conf`, `identity`, `passcode`, `system-apps`, `install-ipa`, `oneinstaller` |
| Capture evidence | `log`, `ioslog`, `pull-log`, `screenshot`, `procs`, `cpu`, `hw`, `benchmark` |
| Test hardware | `touch`, `pen`, `backlight`, `ios-volume`, `camera-modes`, `camera-photo`, `wifi`, `sim`, `qrtr` |
| Inspect media | `media-waits`, `media-sample` |
| Engine and system workflows | `ikernel`, `gsi`. Check the engine-specific help before selecting an operation. |
| Advanced operations | `shell`, `inject`, `pull-data`, `sparse-write`, `prune`. Check scope and side effects before use. |

For native sessions, start with `oneios-tool phone ikernel status`. Use `phone ikernel update`
for persistent binary updates. For an explicitly requested temporary test in a supported running
session, `oneios-tool phone restart-ios --patch PATH` mounts a compatible executable until return
to One UI. Confirm the first frame in logs. For a native trace use `oneios-tool phone pull-log DIR --native`.

## Builds and tooling

- Use a supported local host or a runner you control. Never search for maintainer machines.
  Only if an existing `gh api --hostname github.com user --jq .login` succeeds as exactly
  `akshaynexus`, prefer suitable local Linux, then the configured Linux runner over Tailscale.
  Use the configured Mac for macOS work. Use only endpoints already authorized for this session.
  Do not install `gh`, sign in or switch accounts to activate this preference.
- Check free space on the target volume before kernel builds or large copies. Preview cleanup
  with `./clean.sh`. Preserve active jobs, uncommitted changes and rollback files.
- Use `oneios-tool build <component>` for one stage. For a requested full build, use
  `oneios-tool build all` with the target profile. Implement new build steps in Rust under
  `tools/oneios-tool`. Support both paths and route GUI builds through `build all`.
  Include components by default and document opt-outs. Never build a component twice in one run.
  Share caches and artifacts, build each
  component once and use all CPUs unless `JOBS` or `--jobs` limits them.
- Keep invocation, validation, staging and packaging in Rust. Migrate callers and remove obsolete
  launchers in the same change. Use POSIX shell only for auxiliary scripts and `oneios-tool json`
  for JSON. No Python in project files, CI or documented commands. Pinned dependencies may use it internally.
- For supported apps, check `xtool sdk status` and `swift sdk list`. Prefer source builds with
  the xtool Darwin SDK, Swift and Clang. Honor SDK overrides, document required alternatives
  or prebuilts and verify the app bundle.

### Long jobs

Run long jobs in the background with saved logs. Use the environment's completion notifications
or `scripts/bg.sh NAME CMD` with tmux for persistent jobs. Follow filtered logs and verify the
exit status. Never use `sleep` or polling loops to wait for jobs. Check completion and exit status before reporting results.

Under AK Code (`T3CODE_PROGRESS_URL`, `AKCODE_PROGRESS_URL` or `T3CODE_THREAD_ID`), preserve
`T3CODE_*` and `AKCODE_*` variables. Keep default or `--progress text` output for long commands.
For builds, releases, staging, data pulls, GSI flashing and firmware preparation, avoid
`--quiet`, `-q`, `--json`, `--progress off`, `--progress json` and `AKCODE_PROGRESS=0`
unless machine-readable output is required. Route new long-running commands
and wrappers through `oneios_common::progress`.

## Phone diagnostics

- Follow `oneios-tool phone log --follow --grep PATTERN`. Save host logs with
  `oneios-tool phone log --save FILE` and collect iOS logs with `oneios-tool phone pull-log DIR`.
  Analyze with `oneios-tool log summary` and `oneios-tool ioslog`. Pull the full store only
  when needed. Avoid copying `data.img` for logs.
- Capture the GPU framebuffer with `oneios-tool phone screenshot --out PATH`
  (`oneios_phone::snapshot::run`). Reserve `--photos` and `oneios_phone::screenshot::run`
  for explicit tests of the iOS screenshot and Photos workflow.

## Git and collaboration

- When delegation is authorized, split independent tasks across parallel helpers on the same
  branch and worktree. Assign disjoint files.
  Give each helper the same scope and device limits. Use a separate worktree only for isolation.
  Apply the same verification rules to isolated work.
  Run host tests before merging isolated work. For isolated changes to phone executables,
  boot on authorized hardware before merging the helper branch. This does not gate issue closure.
  Archive interrupted work, including untracked files,
  before cleanup. Remove the temporary worktree and branch after merge.
- Review each diff. Commit only your paths with `git commit -- <paths>`. Never use `git add -A`
  or include someone else's changes. Before pushing to `main`, rebase onto or merge current `origin/main`.
- For [device forks](forks.md), follow [CONTRIBUTING.md](../CONTRIBUTING.md). Target
  `akshaynexus/OneiOS` on `main` and isolate device changes behind a profile or backend option.
  Leave S24 Ultra defaults unchanged.
- In T3 Code, link every issue you take on and PR you create, push to, review-fix or merge
  (`link_issue`, `link_pull_request(s)`). Unlink closed issues and closed or merged PRs.

## Releases

1. Run and fix host tests separately. Apply the [S24 Ultra release check](../CLAUDE.md#verification).
2. Before publishing, [preview both bodies](building.md#public-release-notes) with
   `oneios-tool release-notes`. Put main changes in `docs/changelogs/v<VERSION>.md` and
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

## User-facing summaries

Use short, categorized changelogs for tracker updates and user summaries. Link fixes where possible.
Keep host and phone evidence in tracker updates and handoffs.

## Public device tracker

Follow [the tracking guide](../.claude/skills/track/SKILL.md) and the saved `auto`, `ask` or `off`
preference in `~/.config/iosonand/agent-prefs.json` for [iOSOnAnd](https://hackios.appaiproxy.com).
Use `akshaynexus/OneiOS` and `s24-ultra` for this port. Forks use their own phone and
[generic tracker guide](../skills/iosonand/SKILL.md).

- After pushing the boot evidence, use `status-set` for each changed area with the observation,
  device, date and public commit or doc. Ask before changing manual states or posting any media.
- Read `cli.mjs` before first use. Use gist proof (`node cli.mjs login`), never `login --token`.
  If `whoami` returns 401, skip the update and tell the owner to run `/track` once.
  Do not upload personal details or Apple files.

## Documentation

Update affected docs with the code. Give working commands and separate verified results from
assumptions. Keep status tables plain and concise. No emojis in docs, README or its sync script.

| You changed | Update |
|---|---|
| How far the boot gets | `README.md` "Status", `kernel/patches/oneios-hosted/README.md` "How far it boots" |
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
| `oneios-tool` (any command) | `tools/oneios-tool/README.md`, `docs/building.md` section 10 (phone and cycle: sections 6 and 7) |
| A reference repo or pin | `docs/references.md`, `scripts/setup/get-references.sh` |
