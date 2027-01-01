# Release CI and kernel packaging

[Release checklist](releases.md#cutting-a-release) · [Local builds](release-local.md) ·
[Package reference](release-package.md) · [Caches](ci-cache.md) ·
[Kernel pins](#the-kernel-in-a-release) · [Historical evidence](#engineering-records)

## CI and releases

Use [build and release](../.github/workflows/release.yml) at the revision under review.
Start with the `plan` outputs, then check the first failed producer and the job summary.
For text alone, use [`oneios-tool release-notes VERSION`](releases.md#cutting-a-release).

**Manual dispatch defaults to publication.** For a dry run, choose a commit on
`main`, set `version` to `N.N.N` or `N.N.N-suffix`, select `both`, `runtime only` or
`apk only` and clear **Publish**. A dry run builds the chosen assets without creating
a release or tag. The workflow supplies no separate SAPD kit.

| Trigger | Jobs and effect |
| --- | --- |
| PR or push to `main` | `checks` always runs. Other jobs use the path filter below. Assets stay in Actions, with runtime version `0.0.0-ci`. |
| Push `vN.N.N[-suffix]` | Builds and publishes both assets and the phone tool if the GitHub release does not already exist. A release already published locally skips the duplicate build. |
| Manual release workflow | Runs the selected builds and checks. With publication enabled, creates the tag at the built commit if missing. |
| Manual [Metal workflow](../.github/workflows/metal-plugin.yml) | Builds one hosted target as a separate Actions artifact. It neither publishes nor supplies the release's hosted plug-ins. |

For PRs and main pushes, `docs/` and root Markdown alone need only `checks`.
Changes to `app` or the listed APK scripts select APK jobs. Other source changes
select runtime and host tests. A change to the release workflow selects both.
If CI cannot determine the changed paths, both stay enabled.

### Required checks

| Verdict | What must pass |
| --- | --- |
| `checks` | Empty `app/` submodule in this job, tracked-file exclusions, invariants, shell syntax, ShellCheck and Rust formatting. Historically about 20 seconds. |
| `host-tests` | All six shards for runtime builds. A missing shard cannot pass. |
| `runtime` | [Package tests](ci-cache.md#parallel-package-tests) and [runtime assembly](#runtime-assembly). |
| `apk` | Verified [full APK and all ten script shards](#android-app) from the same app commit. |
| `release` | `publish=true`, `checks`, `linux-tool` and all selected verdicts. Only runs omitting the corresponding component can skip its checks. |

Host tests cover release orchestration, terminal progress, authentication add-ons,
benchmarks, [pairing fixtures](port-handoff/kb-fixtures.md), native upgrades,
ELF checks, kernel and discovered driver and userland suites. The iKernel shard
runs [eight test threads](port-handoff/awdl-test-isolation.md), a separate
[1,024-descriptor fileport test](port-handoff/fileport-limits.md) and GPU host tests.
Three runtime shards cover units and safety, formatting and Clippy, and ARM64 smoke
and linking. Only the last installs QEMU. These checks establish host results only.

Run and fix host tests separately before a local release. Always include
`--skip-tests` on [local release commands](release-local.md#select-assets).
The Actions jobs have their own test gates.

### Runtime assembly

`linux-tool` provides a verified host CLI to the jobs below. The package suite
runs independently. Inspect [cache keys](ci-cache.md) before comparing timings.

| Producer | Input to `runtime-package` |
| --- | --- |
| `hosted-runtime` | Release-profile hosted XNU runtime and Gunyah runner in a tar preserving modes |
| `android-phone-tool` | Original ARM64 Android executable with commit, version and SHA-256 |
| `ikernel-android` | iKernel and GPU host, Reims library and compiler, Vulkan shim, hooks, Turnip and notices |
| `gunyah-host` | `oneios-tool build gunyah host` outputs including crosvm, EDK2, GKI and hugepage modules |
| `reims-cache` or `reims` | Verified [native iOS guest](#native-ios-guest) and matching full APK setup files |
| `macos-guest` | For runtime tags and dispatches, including dry runs, a fresh signed OneMacOS guest from `xcode-27` |

1. Check each Android, hosted and Gunyah producer's commit and digest and the Android
   CLI version. Verify `native.sha256`, `guest.sha256` and `reims.sha256`.
   [Stage pinned inputs](../.github/scripts/stage-release-runtime.sh) alongside them.
2. With the job's staged directories and NDK 28.2.13676358, CI runs
   `oneios-tool build package --with-ikernel --with-gunyah VERSION`.
3. Check `xnuhost` and `gpuctl` for drm2kgsl, recheck guest hashes after extraction
   (the guest app icon filenames use `-` in place of `@`), and verify Android ELF loading,
   checksums and the [phone CLI](#oneios-tool-for-the-phone).
4. The [archive verifier](../.github/scripts/check-release-runtime.sh) requires a clean
   matching version and commit, no placeholder, all three hosted kernels, Adreno
   and camera sets and boot add-ons, A56 Metal and GL, and Gunyah files for GKI 6.1,
   6.6 and 6.12. It checks size and SHA-256 for every [native member](../scripts/release/ikernel-members.txt).
   Only `wire-version-3` may be empty in that list.
5. In versioned runtime builds, [OneMacOS verification](../.github/scripts/check-mac-guest.sh)
   fails on missing graphics, audio or DNS (`ONEIOS_REQUIRE_MAC_GUEST=1`). The
   producer also verifies Mac input and the dual arm64/arm64e graphics bundle.
   Developer packages can warn. See [#644](https://github.com/akshaynexus/OneiOS/issues/644)
   for v0.1.123's missing `lib/guest-mac/`, first reported on S26 Ultra.

The `oneios-runtime` artifact includes the archive, standalone CLI, checksums and a
manifest copy. **An artifact can pass with an authentication warning.** The package
job uses report mode. The publication job repeats the archive check with `require-auth`.
If it fails, verify the [hosted guest pin](#the-kernel-in-a-release) and inspect the
unpacked release with `oneios-tool ios check-release-addons STAGE --source .`.

### Native iOS guest

[Eligible CI runs](ci-cache.md#verified-guest-reuse-for-maintainer-prs) can reuse
verified files. Otherwise `reims` produces signed arm64e graphics, V54 helpers and
the [full APK bootstrap](releases.md#built-in-setup).

- The [dispatch helper](../.github/scripts/reims-xcode-dispatch.sh) requests
  `metal-plugin` with `reims_only=true`. Xcode checks `CFBundleExecutable`,
  `wire-version-3`, arm64e and the signature on a standalone copy. CI verifies the
  downloaded `ikernel-reims` and `ikernel-guest` manifests.
- With a Linux SDK available, a 30-second **runner acquisition** timeout cancels a
  queued Mac run and selects Linux. Without it, an identified queued run can keep
  waiting. Dispatch, build, download or digest failures also select Linux. Fork PRs
  go directly to Linux.
- Linux needs an iPhoneOS SDK with CoreAudio HAL headers from the Actions cache,
  xtool, `IOS_SDK`, `ONEIOS_IOS_SDK_DIR` or `ONEIOS_IOS_SDK_URL`. It uses `IOS_LD`
  or a cached or built ld64 with libtapi. `oneios-tool ios macho-check --tbd DIR FILE`
  checks linkage against SDK and IOGPU compatibility stubs. Keep SDKs out of artifacts.

The signed inventory includes VPN authorization, boot guard, status bar, camera
zoom and `idroid-installd`. On restored 27.2.1 and 27.3 roots, preparation checks
VPN, status bar and startup helpers even with a matching stamp. Camera zoom keeps
its build and device restrictions. Host tests covered archive and restored-root
behavior. VPN consent still needed a phone test in the original report.

A standalone Metal dispatch defaults to `iPhone18,2 24B156`. It requires a checked-in
hooks file for that target before fetching tools. Xcode SDK stubs can replace missing
image stubs. The workflow verifies the target marker, arm64e binaries, build record,
capture plug-in, GPU sidecar and checksums. Use the [A56 path](a56-gpu.md) for Radeon.

### Android app

For every APK job, `plan` resolves the head of the [configured OneOS branch](../.gitmodules)
once. Check `app_commit` in the run even when the submodule pin differs. A combined build
takes the setup archive and manifest from the guest producer before building the app.

- **Build.** Linux uses JDK 21, platform 37 and Build Tools 37.0.0, builds the debug
  guest, then runs the remaining unit tests and `assembleFullDebug`. Parallel Gradle
  workers and forked tests use the available CPUs. The process timeout is 35 minutes
  with 30 seconds to terminate, within a 40-minute step.
- **Verify.** `aapt2` must report `com.akshaynexus.oneios`, a version name and a code
  matching an explicit Gradle value or above v0.1.10’s baseline of 143. Local builds
  always require a code above 143. Check the [signer](release-local.md#the-debug-key),
  [tracker key](release-local.md#the-tracker-key) and [content audit](release-package.md#what-is-never-in-a-release).
  `oneos-apk` holds the full debug APK and checksum. The old and probe IDs fail.
- **Test scripts.** Ten Linux jobs use Node, mksh and BusyBox for `StageScriptTest`
  and `OneiosScriptTest`. The [sharder](../.github/scripts/apk-script-shards.mjs)
  checks Gradle XML for missing, extra, duplicate, failed or skipped cases. Only
  three integrations can skip when their real tool or profile is absent.
  [Test-only patches](ci-cache.md#exact-cli-reuse-and-apk-test-balance) do not enter the APK.
- **Mac diagnostics.** For manual APK dispatches, `macos_apk_tests` adds `apk-macos`.
  It has no effect on the APK verdict or the native guest job.

For dependency failures, check [Gradle routing](../.github/scripts/gradle-central.gradle).
A transport failure can [disable a repository](https://docs.gradle.org/current/userguide/graph_resolution.html#sec:repository-disabling)
for the rest of the build.
Versioned Kotlin JVM requests use the matching implementation directly. Google's
Central mirror comes first for Central dependencies and Google Maven for Android
plugins and AndroidX. Only GitHub Packages receives credentials for tribalfs and SESL.
[Token selection](../.github/scripts/packages-token.sh) tries `GITHUB_TOKEN` with
`packages: read`, then `GH_PACKAGES_TOKEN` with `read:packages` and optional
`GH_PACKAGES_USER` (defaults to the repository owner).

### Publication and retries

For authorized publication, confirm the version, selected assets and commit before
dispatch. The workflow checks ancestry on `origin/main` again. An existing tag must
resolve to the built commit. An existing draft must target that commit.

1. Verify checksums, match the APK digest to the APK job and check the same-run
   Linux CLI, even for APK-only publication. Repeat the strict runtime check if applicable.
2. CI renders `oneios-tool release-notes VERSION --no-kit` with both APK arguments
   when applicable. Check the signing warning if the run generated its own key.
3. CI creates a draft if needed. A suffix marks a prerelease. APK-only publication
   uses `--latest=false`. A retry adds missing files, accepts identical digests and
   stops on changed bytes. Use a new version for replacements.
4. CI verifies remote digests before promoting a draft. It preserves a nonempty
   existing body, adding a missing updater line once when adding an APK. Review
   [published assets and open issues](releases.md#cutting-a-release).

### Runner selection

The [selector](../.github/scripts/select-linux-runner.sh) keeps external and non-owner
PRs on GitHub-hosted Ubuntu 24.04. For eligible runs, it assigns fast jobs, two
shard pools, normal and heavy Linux jobs, and Reims. Gunyah stays on a Docker-capable
GitHub runner.

- GitHub gets work first while active jobs plus cost fit `ONEIOS_GH_CONCURRENCY_LIMIT`
  (16) and queued jobs stay below `ONEIOS_GH_QUEUED_THRESHOLD` (4). Busy pools split
  proportionally by `ONEIOS_GH_CAPACITY` (20) and `ONEIOS_ARC_CAPACITY` (8).
- `ONEIOS_LINUX_IOS_RUNNER` names the ARC scale set. Owner Reims can use its local
  toolchain. `ONEIOS_PREFER_ARC=true` prefers ARC for all eligible pools.
- With no running ARC jobs, a 300-second stale queue or a recent cancellation after
  that wait without a newer pickup redirects Linux work to Ubuntu. See
  `ARC_STALE_QUEUE_SECONDS` and `ARC_COOLDOWN_SECONDS` (1,800 seconds).

## The kernel in a release

CI builds the hosted runtime, then packages **previously published source-built XNU**.
The phone downloads its own Apple kernelcache and prelinks locally. Never upload a
kernelcache, `kernel.kc` or a kernel linked with restricted sources.

### Prepare and pin a hosted kernel

1. Check [build requirements](build/kernel.md), available space, the intended profile
   and authorization for any input downloads. Use the [long job workflow](agent-workflows.md#long-jobs).
   For example, this build includes a local prelink and audit.

   ```sh
   oneios-tool build kernel --profile 24B156 --out release --crypto original
   ```

2. Check `out/kernel/current-hosted-release-24B156/` for `xnu.macho`,
   `xnu.macho.build.json` and `series.txt`. Verify `hosted` and `releasable`,
   the profile, hash, audit and stub results. Keep `out/kernel/24B156-release/kernel.kc`
   local. A host audit establishes no phone result.
3. For a **local archive only**, use the [kernel archive helper](../kernel/publish.sh).
   Its `--hosted` value includes the build suffix appended by the Rust command.

   ```sh
   kernel/publish.sh --hosted release-24B156
   ```

   The helper runs `oneios-tool package check STAGE`, writes
   `out/kernel/publish/<build-id>.tar.zst` and prints the pin line. Without `--hosted` or
   `KERNEL_DIR` it selects the VM kernel. `--hosted lead` selects `current-hosted`.
   **Only with explicit publication approval**, adding `--upload` immediately creates
   a `kernel-<build-id>` prerelease.
4. Verify the uploaded archive before recording `kernel-<build-id> SHA256` in
   [release-kernel.txt](../kernel/release-kernel.txt). The first pin selects the
   default layout. Check every profile against the [guest seed](../.github/release-guest-pin.txt)
   before releasing.

The [build record](../tools/oneios-tool/crates/oneios-kernel/src/build_record.rs) covers
the final Mach-O after hosted fixup, actual bytes, ordered board and hosted patches,
`oneios_hosted_defconfig`, profile and post-link steps. The original provider adds
`original-corecrypto-only.patch`. The source provider also seals before and after
fixup and links restricted corecrypto-2023. If the archive cannot be read or linked
symbols remain, the build cannot establish a releasable original kernel.

### Check hosted guest provenance

CI downloads each pin from `akshaynexus/OneiOS` and verifies the archive before
extracting the kernel and record. The staging script accepts at least two pins.
The final archive must cover **all three** builds in [the manifest](release-package.md#runtimejson).

The guest pin contains a release tag, runtime archive SHA-256 and manifest commit.
CI requires matching version, clean commit and a matching kernel digest for every pin.
It carries forward `lib/guest/` and `kernel/.../gpuaddon` with CDHashes, records and
notices, excluding native Reims and iKernel files. Staging paths must have no whitespace.

If hosted guest code or pins change, publish and verify a matching local build before
updating the seed. A source change alone does not ship in CI. The recorded seed,
[v0.1.125](https://github.com/akshaynexus/OneiOS/releases/tag/v0.1.125) at
[`b269eeb8`](https://github.com/akshaynexus/OneiOS/commit/b269eeb897e6b9f3349a8d9006e8006ba5cc41b2),
reused v0.1.124's Gunyah host. Its downloaded digest, clean manifest, three kernels,
sidecars and authentication checks passed after separate host tests. No phone boot.

### `oneios-tool` for the phone

[Phone CLI verification](../.github/scripts/check-phone-tool.sh) checks that the
standalone executable and `bin/oneios-tool` are byte-identical, mode 0755 in the
manifest, with matching SHA-256 and filename. The AArch64 PIE uses
`/system/bin/linker64` and has no symbol table or DWARF debug sections.
`.debug_gdb_scripts` may remain.

The root script executes the staged, hashed tool beside `xnuhost`. This keeps
image, prelink and log handling aligned across updates and avoids introducing an
APK-specific root executable path. Runtime import must work before the CLI exists.

## Engineering records

These results apply to the named commits and builds. The linked original records
retain full hashes, archive sizes, test logs and superseded commands.

### Android and CI regressions

- **November 2026, 3D support.** v0.1.1 failed the phone GPU check without drm2kgsl.
  A stale 2D `gpu3d.o` then broke v0.1.2's link. v0.1.3 added the check. CI began
  fetching pinned virglrenderer before PR host tests on November 15.
  [Run 43721746429](https://github.com/akshaynexus/OneiOS/actions/runs/43721746429)
  (`aad064f`) measured a 14,756,048-byte standalone CLI and 5,709,276-byte runtime
  versus 805,244 bytes for v0.1.9 without it. [Original rationale](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/release-pipeline.md?plain=1#L307-L325).
- **November 12–15, package access.** The fork's run 43149217074 and OneiOS runs
  43705081715 and 43705167315 received HTTP 200 with the run token. Both Ubuntu
  and macOS resolved tribalfs dependencies. [Original checks](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/release-pipeline.md?plain=1#L271-L281).
- **November 15, macOS 15.8.2.** [OneOS #7](https://github.com/akshaynexus/OneOS/pull/7)
  fixed two script failures, but a fake `brightctl` still hung for over 25 minutes
  in 60-minute jobs. [OneOS #9](https://github.com/akshaynexus/OneOS/pull/9)
  replaced unsupported timing and process fixtures and corrected a test-only duplicate
  return log. Failures fell from four at `8c6fae1` to one at `406f008` and zero at
  `433cb0c` (270 root tests, two skipped). `200263f` fixed the Ubuntu wakelock race.
  [Runs and affected cases](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/release-pipeline.md?plain=1#L283-L305).
- **November 21–23, manager.** The fork progressed from on-device kernel updates at
  `53abb04` (679 Linux tests, 75 skipped) through image creation (`7e34fa4`),
  format 2 pairing (`84b0ba5`), faster status and signing (`bc837b4`), and the
  upstream merge of OneOS 0.5.32–0.5.35. That merge preserved the iOS session ABI.
  On Mac, 0.5.64 (193) at `925a978` had one failure in 700 tests on BSD `head -c 0`.
  The stand-in in 0.5.65 (194) at `6abbf5b` cleared it (320 root tests, six skipped).
  `726b66a`, `5568231` and `ff2e4a6` passed 701, 703 and 706 Gradle tests respectively.
  The latter two covered SM-S928W and S26 Ultra warnings, tribalfs routing and
  shmem THP restoration. YMGPwcca/OneOS supplied `ab28274`, `590b4a6` and
  part of `403d8b4`. The SM-S928W tests included US bootloader and vendor model
  values. These counts cover host tests only.
  [Original fork lineage](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/release-pipeline.md?plain=1#L199-L206).
- **[PR #275](https://github.com/akshaynexus/OneiOS/pull/275).**
  [OneOS `34c5c271`](https://github.com/akshaynexus/OneOS/commit/34c5c271dec8ccef18cbb06a3cdc0de9f7f53fa6)
  covered missing and mismatched native executables. Linux built both apps and
  passed the APK audit and 765-test suite (83 skipped). No phone boot.
- **Gradle resolution.** [The Kotlin marker](https://github.com/akshaynexus/OneiOS/actions/runs/49223084237/job/151429234884)
  and then [the implementation](https://github.com/akshaynexus/OneiOS/actions/runs/49225626698/job/151437516672)
  failed to resolve. The latter log lacked an HTTP status. A cold Linux Gradle 9.8.0
  test on `34c5c271` with Central unreachable resolved Kotlin 2.4.21 (Gradle 9.6
  variant) and JUnit through the mirror and Android 9.4.1 through Google Maven.
  The Kotlin JAR matched a separate Central download. This tested resolution only.
  [Reproduction and evidence](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/release-pipeline.md?plain=1#L227-L269).

### Image and pairing compatibility

[Original installation measurements](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/release-pipeline.md?plain=1#L327-L366) on Linux, 2026-11-21,
used a roughly 23 MB kernelcache member. Fetch took 12.4 s, IM4P decoding 0.1 s
and prelink 2.8 s with 698 MB. A clean image build took 322 s including downloads,
peaked at 1,032 MiB and requested 37.1 GB. These were host measurements.

- v0.1.12 introduced the hosted kernel. v0.1.13 added `make-image`
  ([`b70fa16`](https://github.com/akshaynexus/OneiOS/commit/b70fa16), OneOS `7e34fa4`).
  The asset and manifest versions must match exactly to prevent repeat downloads.
- On November 22, format 2 reduced `match/` to reviewed fixtures. v0.1.14's
  [`de6b429`](https://github.com/akshaynexus/OneiOS/commit/de6b429) advertised `"kb": 2`.
  Earlier tools require format 1. Old APKs carried pairing assets. Current packaging
  stages them in the runtime.
- [#75](https://github.com/akshaynexus/OneiOS/issues/75), November 23. Four profiles
  in v0.1.13–15 and five in v0.1.16 broke implicit selection. APKs through
  `ff2e4a6` (0.5.68, CI through 0.5.74) omitted the profile.
  [OneOS `62a2383`](https://github.com/akshaynexus/OneOS/commit/62a2383) named it.
  Later tools match the staged kernel and report `ONEIOS_VERSION` in `serve`
  instead of the crate's `0.1.0`.
- The 2026-11-25 fork download fallback came from orumanayurpanjayat-ux/OneiOS
  `79cf4fb` and `d5018d0`. That [historical path](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/release-pipeline.md?plain=1#L367-L390) lacked a fork CI
  result. Today's staging script names the upstream repository directly.

### First hosted release kernels

All IDs below are suffixes of XNU `12377.121.6` build IDs. The original
[linkage evidence](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/release-pipeline.md?plain=1#L408-L420) counted 878 of 1,191 restricted archive symbols
in a source build and zero in an original build. The latter's 18 `cc*` symbols came
from XNU's APSL sources. Publication used the original provider.

- **2026-11-21, [v0.1.12 candidate](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/release-pipeline.md?plain=1#L421-L429).** `24A446`
  `703a6b34e73f` (166 patches, 24,488,792 bytes) passed package replay.
  The earlier `5f699bc0f23e` with old 0068 died at launchd.
- **November 23, [v0.1.16](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/release-pipeline.md?plain=1#L430-L436).** `776f6c56613a` added MobileGestalt
  cache, Edge spill, actuator chaining and Bluetooth HCI through 0087. Prelink paired
  2,711 with 93 on the stub and zero failures. All 666 stubs and eight host checks
  passed. No phone boot.
- **November 23, [v0.1.18](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/release-pipeline.md?plain=1#L437-L448).** `c889b14b24f3` added the camera
  model that restored sound, completion scheduling, boot add-ons, spill handling
  and jobs policy (0088–0092). The 174 tracked and three generated patches matched.
  Audit and eight host checks passed. The 13:45 phone boot loaded the wallpaper
  gallery with 134 jobs. The session ended in the GPU renderer, fixed in the runtime.

### A56 and dual-profile kernels

The November 24–25, 2026 [A56](a56.md) releases retained the S24 Ultra series
through 0092, excluding 0093–0101. The four `24A446` prelinks below each recorded
2,711 pairs, 93 on the stub and zero failures. None was phone-booted before release.

- [v0.1.22 and .23](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/release-pipeline.md?plain=1#L449-L461), `7d540ae9e518`, 177 patches.
  On `096f1e76`, `a59eb64` and `54f47be` adapted 0004/0012 to retry `newfs_apfs`
  without `-x` after usage exit 64. iOS 16.5 had panicked mounting scratch Data
  ([#73](https://github.com/akshaynexus/OneiOS/issues/73)).
- [v0.1.24](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/release-pipeline.md?plain=1#L462-L479), `16bd44f9d737` (`82fa3b0`), 183 patches, 12 host tests.
  The second A56 port supplied queue diagnostics, touch, configd entitlement,
  LaunchServices retention and graceful log flushing. 0107 limited legacy port
  policy to `20F66` after SpringBoard and daemon `EXC_GUARD` exits at 20:05 and
  20:31. `8b2943c5003a` without 0107 was withdrawn before pinning.
- [After v0.1.24](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/release-pipeline.md?plain=1#L480-L497), `181d8bf2d60a` (`0888d97`), 185 patches,
  325 s, nine host tests. 0108 combined the AMDGPU accelerator (`b5e706a`,
  `2786c3d`, earlier `f8def7dad866`) with 0109's legacy arm64 slice selection for
  `webbookmarksd`. xnuhost supplied the CoreImage, product and serial fixes.
- [After v0.1.25](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/release-pipeline.md?plain=1#L500-L519),
  [`5966e71ce2aa`](https://github.com/akshaynexus/OneiOS/releases/tag/kernel-xnu-12377.121.6-ios-27.0.1-24A446-5966e71ce2aa)
  (`4140abe`, `dde7daa`), 185 patches, 360 s, nine host and 15 golden tests.
  With the GL bundle present, `oneios-gpu-amd-gl=1` exposed `IOGLESBundleName`
  to CPU-selected processes while hiding Metal keys.

The first [24B156 pin](ios-27.2.1.md) on November 25 was [`23df94f24c01`](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/release-pipeline.md?plain=1#L520-L529).
Audit passed with 666 good stubs. Repacking changed timestamps and the archive
digest (`28a57a37` to `4d429519`), though all three files matched. No phone boot.

- [`0f4ad03`](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/release-pipeline.md?plain=1#L530-L546) replaced both pins with `ec527eee8e69` and
  `1ff040fc5c9b`. The 193 patches covered realtime audio and volume curve, codec
  IRQ, `sheng-vsync-min=60`, SPU motion and light. The 24A446 build took 314 s.
  Audits passed at 2,711 and 2,710 pairs. `598f7ce` fixed toolchain links and
  `2b715ce` stale alignment data. Merged-tree tests were skipped. No phone boot.
- [`caf5b6a`, merged as `ccd0c1e`](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/release-pipeline.md?plain=1#L547-L563) fixed v0.1.29's duplicate
  `AppleSPUHIDDevice` panic. Matching SPU gesture transport loaded AppleSPU too early.
  Removing it and four dependents cut roots from 130 to 125. The HID and host paths
  now avoid registering conflicting motion devices. `abc62d7cd36e` and `e90fb6a59da6`
  passed audit with unchanged pairing files. No phone boot.

### December 2026 kernel pins

The table links the original archive and collection hashes. Both original-provider
profiles passed host and prelink checks only. Each audit recorded 82 functions on
the stub, 666 good stubs and no failures. From December 7's second pair onward,
24A446 had 2,709 paired and seven data imports unpaired, 24B156 had 2,708 and eight.

| Date and source | 24A446 | 24B156 | Release |
| --- | --- | --- | --- |
| [Dec 7, `82e1d4bc`](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/release-pipeline.md?plain=1#L564-L578) | `f3dd0cfa15c2` | `099ef5dbcf66` | Wake gesture fix |
| [Dec 7, `402ce695`](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/release-pipeline.md?plain=1#L579-L593) | `c8f4f683cafd` | `21578d7331e6` | v0.1.62 |
| [Dec 8, `4a395318`](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/release-pipeline.md?plain=1#L594-L609) | `ecf0102bbee5` | `7822f14e94f2` | v0.1.66 |
| [Dec 11, `552de23a`](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/release-pipeline.md?plain=1#L610-L624) | `b60344d42270` | `2df0ba7348bb` | v0.1.76 |
| [Dec 11, `e02dcd50`](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/release-pipeline.md?plain=1#L639-L651) | `f325dc2711b8` | `02f0226a4a73` | v0.1.78 |
| [Dec 11, `1e0831cc`](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/release-pipeline.md?plain=1#L625-L638) | `0fe44627f0ba` | `529782de4370` | v0.1.79 |

- **Wake gestures.** v0.1.55's December 1 pins (`f0de0d88fa28`, `7a5d4b40cdfd`)
  still advertised `{0xff0c,3}`. v0.1.58's `product-id=auto` triggered three
  `CMWakeGestureManager` aborts and a launchd crash loop. `6cc8538f` removed the
  gesture and matched SPU personalities precisely. Patches 0116–0126 also covered
  reclaim, FairPlay, shader graphs and SAPD logging. The 210-patch pair lacked the
  gesture signature in both outputs. 24A446 measured 2,707 pairs and nine unpaired
  data imports. S24 Ultra boots 15k/15l used **source** builds. APK 24B156 pairings
  still lacked `afa7da0b` (IOSurface metaClass).
- **v0.1.62.** [#135](https://github.com/akshaynexus/OneiOS/pull/135),
  [#136](https://github.com/akshaynexus/OneiOS/pull/136) and
  [#137](https://github.com/akshaynexus/OneiOS/pull/137) contributed AWDL, identity,
  activation, location and AKS changes. The 213 patches included Data VFS protection,
  concurrent camera torch control, Wonder 1.6+ ioctl 293 handling and optional
  0129 container mapping (`oneios-container-fix=0`).
- **v0.1.66.** [#144](https://github.com/akshaynexus/OneiOS/pull/144) (`e3978fb6`)
  added `_oneios_boot_line_length` and a 4,096-byte command line for S25 Ultra
  `biomed` and `modelcatalogd`. **Do not pair this kernel with older runtimes.**
  They write 1,024-byte arguments. The new `bootFlags` and `memSizeActual` offsets
  are `0x1070` and `0x1078`. App prelink uses the matching runtime kernel.
- **v0.1.76.** [#221](https://github.com/akshaynexus/OneiOS/pull/221) (`7b76d95c`)
  fixed the FairPlay relay and `section_64` offset. [#219](https://github.com/akshaynexus/OneiOS/pull/219)
  (`15c317c1`) added `ONEIOSV54AP`. [#217](https://github.com/akshaynexus/OneiOS/pull/217)
  (`6cbd5ffc`) updated Apple ID shapes and selector 21 diagnostics.
- **v0.1.78.** [#239](https://github.com/akshaynexus/OneiOS/pull/239) introduced
  256-entry virtio-net rings, RX refill every 32 frames, NAPI interrupt suppression,
  a normal-priority worker and queued Wi-Fi delivery with a batched flush.
- **v0.1.79.** [#241](https://github.com/akshaynexus/OneiOS/pull/241) parallelized
  DRM tile hashing, skipped it during active motion, addressed the 24B156 `gpsd` loop
  on matching S24/S25 Ultras and used `FairPlayIOKitUserClient` for the relay.
  All three December 11 pairs used 217 patches.
