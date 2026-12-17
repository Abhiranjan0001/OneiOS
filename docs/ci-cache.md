# CI compile caches

The Linux host-test and runtime jobs restore Cargo artifacts after selecting the
Rust toolchain. The cache includes workspace crates, the machine-smoke Android
targets, and the native iKernel and GPU host build targets. Only trusted pushes
to main save these caches.

Cargo still checks its inputs and rebuilds stale crates. The test and package
commands continue to run on a cache hit. A first run is cold; compare the
Cargo step durations and cache restore time against the next applicable run.

## Linux Reims/Metal and Turnip

The `ikernel-android` job restores distinct Reims/Metal and Turnip build caches. Each key
tracks the corresponding patch series, source pins, build recipe, compiler
environment and absolute build paths. Changes to one overlay series do not
evict the other cache. The builder still checks the patched source, invokes
Cargo and Meson/Ninja, and stages the Android iKernel binaries, host Reims
library and compiler, Turnip, Vulkan shim, hooks and notices. This job runs in
parallel with macOS Reims. Packaging downloads the Android outputs from the
same run, verifies the checkout and SHA-256 manifest, and stages them using
`IKERNEL_DIR` alongside the separately verified signed guest outputs. The
finished package still runs its full content, Android ELF and checksum checks.
Compare plan-to-runtime elapsed time, including artifact transfers and queue.

Neither cache stores the packaged runtime or the signed iOS guest. A cache
miss is a normal source build, not a reason to skip a check.

## Parallel package tests

The existing package suite starts as soon as the workflow plan succeeds,
alongside macOS Reims. It never reads the Mac build artifacts. Its cache is
separate from production packaging because the test suite builds a synthetic
version. The existing `runtime` check passes only if both the package suite
and the verified runtime package job pass. The release still requires that
same check.

## Packaging Cargo targets

Both Linux package lanes explicitly restore the host and Android
`tools/oneios-tool/target` and the runtime's separate dynamic and static Android
targets. These caches retain Cargo's outputs and fingerprints, including the
binaries, instead of relying on the workspace cache's profile cleanup.
The base key covers the runner image, toolchain, workspace path, NDK and
reference pins; the exact key also covers checked-in build inputs. A source
change can restore from the compatible prefix and let Cargo rebuild stale
inputs. Fixture builds and production builds have separate keys, and only
successful trusted pushes to main save them. The production build still stamps
the phone tool with the current release inputs and verifies the freshly staged
package. No release archive, guest asset or test result is restored.

When comparing warm performance, check both the restored key and the host
oneios-tool and Android package build durations. A restore alone does not prove
that Cargo reused every crate; link steps and changed version inputs can still
require work.

The two Linux package jobs compile their host-only `oneios-tool` without
link-time optimization in the host build step. The host override does not persist
to the production package step: shipped Android runtime and phone CLI builds
still use their normal release profiles. Cargo checks the changed host profile when
restoring compatible older cache entries. Compare the host compile and the
whole job elapsed time; release package contents and verification are unchanged.

The fixture suite also disables LTO when building its throwaway `0.0.0-test`
Android binaries. It still compiles, stages and validates real ARM64 binaries,
exercises the same refusal checks, and requires byte-for-byte reproducibility.
The existing production package job still builds and checks the normal
LTO-enabled release artifacts on every applicable run.

## macOS Reims host compiler

The Reims workflow uses an optimized macOS-only `oneios-tool` to orchestrate
the iPhoneOS build. It disables link-time optimization and debug line tables
for that host command only and caches it in a separate namespace. The host
executable is not distributed. The separate guest build, signing,
architecture checks and artifact hashes are unchanged. Compare the timed
host build and the complete Reims job on GitHub; a cache hit is not a
substitute for either measurement.
