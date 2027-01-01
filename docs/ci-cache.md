# CI compile caches

Use the [workflow](../.github/workflows/release.yml) to identify the job, restored key
and producer. For an elapsed-time comparison, include queue time, cache restore,
compilation, linking, artifact transfers and final [runtime checks](release-pipeline.md#runtime-assembly).
Compare a cold run with the next run eligible for the same key. Cargo can rebuild stale
inputs after a hit. CI never substitutes a cached test result or release archive.

## Shared Linux CLI

`linux-tool` builds the host `oneios-tool` once, without an NDK or Android targets.
It uses optimization level 1 and disables link-time optimization (LTO). Consumers
verify the current run's commit and SHA-256. Android producers install their own
cross targets and NDK. Final assembly needs NDK tools for ELF checks.

## Exact CLI reuse and APK test balance

For unversioned CI, [exact CLI keys](../.github/scripts/ci-cli-cache.sh) cover the
runner image, workspace path, toolchain, build environment and tracked inputs.
Android adds the version, NDK and compile epoch. Only trusted `main` pushes save
these executables. Missing image identity, a miss or a failed digest check triggers
compilation. Tags and manual versioned builds always compile.

Each producer issues a new artifact with the current commit. Android sends the
original ELF so packaging can strip and check it under the normal release profile.

The [APK test matrix](release-pipeline.md#android-app) applies two test-only patches.
[OneOS #30](https://github.com/akshaynexus/OneOS/pull/30) splits Samsung staging cases.
The other bounds five fake tools' watchdogs. Neither changes the shipped APK or phone
timeouts. If a patch is already present or no longer applies, CI discovers and verifies
the checkout's own tests. Retire each patch once upstream includes it.

## Packaging Cargo targets

| Job | Restored outputs |
| --- | --- |
| Host test shards | Separate workspace caches, including ARM64 smoke targets, iKernel and GPU host |
| `package-tests` | `tools/oneios-tool/target` and `runtime/target/{android,android-static}` |
| `hosted-runtime` | Only the two Android runtime targets, under the `runtime-package` key |

The package keys separate fixture and production jobs. A compatible prefix covers
the image, compiler, Rust, Cargo, paths, NDK and reference pins. Exact keys add
tracked inputs including the workflow and setup script. Only successful pushes
to `main` save those targets.

## Hosted XNU stage

`hosted-runtime` builds alongside Android iKernel and the phone CLI. It exports
a tar with executable modes, commit and checksum. Packaging verifies that run's
outputs before adding [pinned kernel and guest files](release-pipeline.md#the-kernel-in-a-release).

## Parallel package tests

[Package tests](../runtime/package/test.sh) start with the Linux CLI, independently
of guest builds. The synthetic `0.0.0-test` binaries disable LTO. Two complete
builds must produce byte-identical archives with production compression. Subsequent
fixture variants can compress faster but must reproduce the same uncompressed tar.
The fast setting fails for any other version. The `runtime` verdict requires both
this suite and the production package.

## Linux Reims/Metal and Turnip

`ikernel-android` separates the Reims/metal2vulkan cache from Mesa/libadrenotools.
Each key covers its patches, source pins, build recipe, absolute paths and effective
tools. A change to one patch series leaves the other cache usable. The builder
still checks sources, runs Cargo and Meson/Ninja and stages the Android GPU stack.

[Native tool setup](../.github/scripts/native-gpu-apt.sh) keeps installed tools
that meet minimum versions. The download key covers Ubuntu sources, runner image,
installer and UTC week. Missing or invalid downloads fall back to signed Ubuntu
sources. Only `main` pushes save these packages and GPU outputs.

## macOS Reims host compiler

[Metal CI](../.github/workflows/metal-plugin.yml) isolates its Mac host CLI cache
and disables LTO and debug line tables for that command. The executable stays
on the runner. Guest signing and architecture checks still apply.

### Verified guest reuse for maintainer PRs

Only `main` CI and same-repository owner PRs targeting `main` can request a
[signed guest cache](../.github/scripts/reims-guest-cache.sh). The
[equivalence check](../.github/scripts/reims-guest-ci-reuse.sh) compares the PR
merge commit or new main commit with its base, ignoring only `build_package.rs`
and the CLI README among producer inputs. The fingerprint script must match.

1. Check `guest.sha256` for status bar and installer coverage, the bootstrap digest
   against its manifest and both guest and Reims checksum lists.
2. Forward verified files into this run. **A missing or invalid cache falls back to
   `reims`.** Forks, other PRs and versioned builds use a fresh producer.
3. Recheck manifests during packaging. A fresh cache entry requires the pinned
   Xcode, iPhoneOS SDK and Rust build IDs. After verified parent reuse, `main` can
   seed its new exact key. Verify toolchain changes before updating the pin.

The [Linux fallback](release-pipeline.md#native-ios-guest) uses separate SDK and
linker caches. Keep SDK files out of Git, workflow artifacts and releases.
