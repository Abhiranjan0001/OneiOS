# Test cycles and the Android app

[CLI reference](../README.md) · [Boot an installed system](../../../docs/build/phone.md#boot-an-installed-system) ·
[App](#app)

Use `oneios-tool cycle` for a coordinated hosted test. A normal boot needs only the
[phone checks and switch](phone.md#boot-and-return). A cycle can install an app,
replace files, start the configured engine and leave a session open. Stop if the engine
is [Gunyah](components.md#gunyah-preflight-and-return). That session owns its own return.

## Cycle

1. Preview the exact selection. `--dry-run` reads local state without starting builds,
   Gradle or adb. `--only` selects steps, `--skip` removes them. Comma-separated names
   always execute in the order below. Unknown steps fail.

   ```sh
   oneios-tool cycle --dry-run --kernel-out NAME --runtime-version VERSION --tests --hold 120 --name RUN
   oneios-tool cycle --dry-run --skip build,tests --image PATCH_DIR --runtime RUNTIME_DIR
   ```

2. Before an authorized run, set `ANDROID_SERIAL` or `--serial SERIAL`, verify the
   installed engine, build, existing Data and pending work, and preserve all
   [rollback files](phone.md#hosted-patches-and-rollback). Use a new `--name RUN`.
   Review `out/cycle/image` even when skipping build. Verify **both** kernel files and
   remove unrelated inputs from the proposed patch. Keep the return step selected.
3. Omit `--dry-run` only for the intended work. After a failed request check for an
   open session before further changes. If a split run left it open, use
   `oneios-tool cycle --only return,collect --name RUN` on the same target. Check a
   fresh `One UI restored in place`, `inplace` outcome and responsive Android.

| Step | Behavior and limits |
|---|---|
| `build` | Hosted **24B156** only. `--kernel-out NAME` builds a missing or stale `out/kernel/current-hosted-NAME-24B156/xnu.macho` using `build kernel --reference --no-prelink`. If needed, prelinks it with `--kernel` into `out/kernel/24B156-NAME/kernel.kc`. Requires audit success and `prelink stubs-check` ending `, 0 bad`. Without a name, uses existing `out/kernel/24B156/kernel.kc` when available. |
| `tests` | Only `--tests` starts `runtime/host-tests.sh`. A failure prevents staging. **`--force app` can already have installed the APK** during build, before this test or the cycle lock. |
| `stage` | Uses [`phone sums`](phone.md#phone) on an existing hosted installation. For `--image DIR` or `out/cycle/image` the [comparison](../crates/oneios-phone/src/cycle.rs) covers **only** `kernel.kc`, `kernel.kc.hashes`, `manifest.json` and `overlay/userland/xnuhost.conf`. It ignores plug-ins and `data.seed`. Changed files go through image staging. When required it derives a manifest from the phone unless a changed one is supplied. A differing runtime stages the **entire** package. |
| `switch` | Requires root, no session, all three scripts, no `runtime.new` or `image.new`, and `@@RESULT ready 1` from manager status. This quick check cannot rule out preparation. Uses installed versionCode. A reported launch can still fail before first frame. |
| `watch` | Checks new `session/xnuhost.log` lines every 2 s. After a switch, ignores files older than the phone's switch second (old log may survive ~40 s). Tracks xnuhost, kernel, darwin, bsd-root, init, launchd, backboardd, SpringBoard, ready, PANIC and end. Panic, early end, Ctrl-C or `--ready-timeout` (300 s) before first frame fails watch. |
| `hold` | `--hold S` or until Ctrl-C. Panic or session end finishes the hold. Only Ctrl-C **during hold** with `--stay` requests leaving it open. |
| `return` | When selected after a successful switch request, attempts return even on watch failure unless hold left it open. Waits up to 180 s. A failed switch step can exit before return. Omitting return can leave takeover active. |
| `collect` | Copies evidence and writes the summary even after failed phone steps when possible. A failed copy or analysis fails the cycle. |

`--runtime-version V` builds `oneios-tool build package V` and replaces
`out/cycle/runtime-V` from `out/release/oneios-runtime-V-arm64.tar.zst`.
Use `--runtime DIR` for an unpacked package. A selected build gathers available
kernel files under `out/cycle/image`, using hard links where possible.
`--force kernel,prelink` needs a named tree. `--force plugins` builds guest components
on macOS only. `--force runtime` alone does not select a version. Without an app
checkout the version comparison is skipped unless `--force app` requires it.

The checkout comes from `ONEIOS_ROOT` or an ancestor containing `scripts/bg.sh` and
`oneos/interface.md`. Long builds use tmux via `scripts/bg.sh`. Check
`logs/cycle-NAME.exit` and the last log lines. Ctrl-C while waiting ends the job's
tmux session. After build and tests, phone steps share an exclusive `flock` on
`out/phone.lock` in the main checkout. Another cycle reports the holder. Manual
operations remain outside this lock.

### Read the result

- Exit 0 covers selected steps only. Require a successful watch for first-frame
  evidence. Review the hold and return even then. Exit 1 reports
  `oneios-tool cycle: …`. A failed `collect` can follow a successful return.
- `out/session-logs/DATE/NAME/` (default `cycle-HHMMSS`) holds `xnuhost.log`,
  the last 2,000 lines of `switch.log` and `return.log`, `return.outcome`,
  `sums.txt` when available and `summary.md`. Sums and image checks compare
  records. [Read back staged bytes](../../../docs/phone-staging-flow.md) separately.
  Check `stopped`, every `failed step`, versions, timings, panic and return.
- Watched markers use seconds since switch. Without watch, the summary labels
  markers and panics from the saved log, falling back to the phone's log and
  its own timestamps. Reusing a name across dates selects a different directory.
- `--pull-data` copies the [full store](transfer.md) and runs `ioslog boots`,
  `checks` and [`health`](ioslog.md). Otherwise health reads existing `data.img`
  then `ioslog.txt` in the folder. Validate provenance before using old results.
  No input gives a notice. An unreadable store fails. `ioslog-health.txt` retains
  counts, processes and examples. Its head and per-kind lines appear under
  `--- ioslog health SOURCE` and in regenerated summaries while that file remains.

## App

`oneios-tool app [--oneos DIR] [--serial SERIAL] COMMAND` manages the
[Android manager](../../../docs/building.md#install-the-oneios-android-manager)
from `akshaynexus/OneOS` branch `oneios`. Install `com.akshaynexus.oneios` manually
alongside legacy `com.fahadali.oneos` and grant root separately. Keep both managers'
data. The Android classes retain their original namespace.

### Locate and check the source

1. `oneios-tool app dir` prints the resolved path. Precedence is `--oneos DIR`,
   `ONEOS_DIR`, current fork, OneiOS `app/`, main checkout's `app/` (via
   `git rev-parse --git-common-dir`), then sibling `OneOS`. An invalid explicit
   choice fails. An environment override of a checkout emits a note. An empty
   submodule is skipped. Initialize the pinned version with
   `git submodule update --init app` when needed. The diagnostic may suggest
   `--remote`, which [selects the branch tip](../../../docs/build/app.md#build-the-pinned-app).
2. Verify the reported checkout. Both `app-android/app/build.gradle.kts` and
   `app-android/app/src/full/assets/root/oneios_root.sh` must exist. Failure lists
   missing, empty or incomplete paths (1). Cycle and test lookup use the same order.
3. `oneios-tool app version --no-phone` reports application ID, name, code, branch,
   commit and dirty state. It accepts literals and Gradle's counted forms, for example
   code `143 + commitsSinceBase` and name `"0.5." + (14 + commitsSinceBase)` using
   `git rev-list --count <versionBase>..HEAD` (fallback zero). Full flavor can add
   `-<oneos.series>` from `gradle.properties`. Probe adds `.probe` and `-probe`.
   Omit `--no-phone` to compare the installed manager (OneiOS first, legacy fallback).
4. `oneios-tool app doctor` checks gradlew, Java 21 (`JAVA_HOME` then PATH), SDK
   `platforms/android-37*` (`ANDROID_HOME`, `ANDROID_SDK_ROOT`, `local.properties`
   `sdk.dir`, `~/Library/Android/sdk`, `~/Android/Sdk`) and Packages credentials.
   It reads `ghUsername`/`ghAccessToken` in `~/.config/twidget/github.properties`
   or `GH_PACKAGES_USER`/`GH_PACKAGES_TOKEN`. Reports source, token kind and length
   without credentials. It rejects fine-grained tokens and cannot confirm classic
   `read:packages` access. `MISSING` fails (1), `absent` marks optional adb or gh.

### Build, install or update assets

| `oneios-tool app` | Scope |
|---|---|
| `build [--no-test]` | Runs Gradle `test assembleFullDebug` under `app-android` (option skips tests). Reports APK path, size, SHA-256 and version. No install. |
| `install [APK]` | Requires root and a closed session. Uses checkout ID for local build, OneiOS for explicit APK. Reports size, hash, package and certificate. Compares only that target's installed certificate before `adb install -r` and checks the installed version afterward. On mismatch stop and obtain a matching signer. Uninstalling wipes app data. |
| `install --release v0.1.121` | Example exact OneiOS tag. Requires exactly one `OneiOS-<app-version>-debug.apk`. App version is independent of the tag. |
| `install --release 0.4.86` | Historical legacy form. Targets OneOS tag `oneios-0.4.86` and `OneOS-oneios-0.4.86-debug.apk`. |
| `kb BUILD --check [--repo DIR]` | Compares [pairing files](../../../docs/port-handoff/kb-fixtures.md) from the OneiOS tree (default current directory). Differences or extras fail. Without `--check` writes changes in the app checkout **before** reporting extras. |
| `stage-scripts` | With root and no session, replaces active switch and return scripts from OneiOS `runtime/scripts/` (fallback `switcher/assets/`) and `bin/oneios_root.sh` from the fork. Recreates `/data/local/tmp/oneios-scripts-tmp`. Each `.part` becomes root:root 0700 and moves separately, with before/after SHA-256. The app can refuse a mismatch until it restages its pinned versions. |

Release installs use `gh release download` (`GH` override), `--repo OWNER/REPO` and
`--dir DIR` (default `out/app`). Default repositories are `akshaynexus/OneiOS` for
v-tags and `akshaynexus/OneOS` for bare versions. Missing, ambiguous or mismatched
fresh APK/checksum pairs stop before adb. `apk-info-zip` reads the strongest available
certificate set (v3.x, v3, v2, then v1) from the APK, including an installed copy via
`pm path` and `adb exec-out cat`. Comparing fingerprints alone does not authenticate
a new download.

`kb` writes `assets/kb/` for 24A446 or `assets/kb-BUILD/` for 24B156 and 24C69.
The format-2 `kb.json` records build, device, kernelcache and member SHA-256.
Inputs include the profile, V54, lead and user reviews, pairs, stubs and pinned
XnuPrelink `match/fixtures/fileset-*-symbols.json`. Refresh the pinned reference and
separate 26C5035r fixture before packaging.

### Test coverage

The [Linux and Mac comparison record](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/tools/oneios-tool/commands/cycle.md) includes the clean `f964d6e` fork
(0.4.86, code 115), matching `38dc4f1` 24A446 assets, 117 cycle and 103 app checks,
nine lookup tests and seven real submodule scenarios in disposable repos. Stand-ins
exercised build failures, real synthetic `stubs-check`, lock, marker timing, stale logs,
adb drops, panic, timeout, split collection, Ctrl-C and a failing Gradle wrapper.
Mac Bash 3.2 required GNU coreutils/sed and the parenthesized `(bin/*)` case pattern.
Fake certificates, adb and gh do not validate actual Gradle builds, live installs,
device switching, the fallback phone log path or return. The Rust cycle still needs
a device run.
