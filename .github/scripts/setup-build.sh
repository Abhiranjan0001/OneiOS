#!/bin/bash
# CI: the pinned NDK (through the SDK's own manager), a current stable Rust with rustfmt and clippy, and the Rust
# targets (aarch64-linux-android: the runtime and oneios-tool for the phone; aarch64-unknown-none: the task stub and the
# test kernel), optional qemu-user (SETUP_QEMU=1, for runtime/tests/host.sh), and host oneios-tool (SKIP_TOOL_BUILD=0):
# oneios-tool build package checks the package with it (`oneios-tool package`: no Apple file may go in) and
# kernel/tests/host.sh runs its checks.
# The NDK revision is the one oneios-tool build package checks.
set -euo pipefail
NDK_REVISION=28.2.13676358
SDK=${ANDROID_SDK_ROOT:-${ANDROID_HOME:?no Android SDK on this runner}}
if [ ! -f "$SDK/ndk/$NDK_REVISION/source.properties" ]; then
  manager=$(ls "$SDK"/cmdline-tools/*/bin/sdkmanager | tail -1)
  # `yes` ends with SIGPIPE when the manager has read its answers: not a failure of the install.
  set +o pipefail
  yes 2>/dev/null | "$manager" --install "ndk;$NDK_REVISION" > /dev/null
  set -o pipefail
fi
grep -q "Pkg.Revision = $NDK_REVISION" "$SDK/ndk/$NDK_REVISION/source.properties"
if [ -n "${GITHUB_ENV:-}" ]; then
  echo "ANDROID_NDK_ROOT=$SDK/ndk/$NDK_REVISION" >> "$GITHUB_ENV"
fi
export ANDROID_NDK_ROOT="$SDK/ndk/$NDK_REVISION"

need_rust=0
if ! command -v rustc > /dev/null || ! command -v rustfmt > /dev/null || ! command -v cargo-clippy > /dev/null; then
  need_rust=1
fi
if [ "$need_rust" = 1 ]; then
  rustup toolchain install stable --profile minimal --component rustfmt,clippy --no-self-update
  rustup default stable
fi
installed_targets=$(rustup target list --installed)
for t in aarch64-linux-android aarch64-unknown-none; do
  grep -qxF "$t" <<< "$installed_targets" || rustup target add "$t"
done

if [ "${SETUP_QEMU:-1}" = 1 ]; then
  command -v qemu-aarch64 > /dev/null || { sudo apt-get update -qq && sudo apt-get install -y -qq --no-install-recommends qemu-user > /dev/null; }
fi

if [ "${SKIP_TOOL_BUILD:-0}" != 1 ]; then
  CARGO_PROFILE_RELEASE_DEBUG=0 CARGO_INCREMENTAL=0 \
    cargo build --release --locked --manifest-path "$(dirname "${BASH_SOURCE[0]}")/../../tools/oneios-tool/Cargo.toml" -p oneios-tool
fi
