#!/usr/bin/env bash
# Pre-push checks on a Windows machine's WSL (Ubuntu), so a broken patch fails here in a minute instead of after a
# CI round trip: CI's repo checks (tab-s9-ipados checks-and-tests' first step) and NativeMetal V2's pm4 emitter test
# over the pin with userland/metal/nativemetal/patches applied in order (nativemetal-v2's pm4-emitter-test job).
# --rust adds CI's Rust formatting check and the iKernel runtime's unit tests.
#
# Setup, once: build-essential and git from apt, and rustup's stable toolchain with rustfmt
#   (curl https://sh.rustup.rs | sh -s -- -y --profile minimal; ~/.cargo/bin/rustup component add rustfmt).
# Run from the Windows checkout: wsl -e bash -lc 'cd "/mnt/c/.../OneiOS" && scripts/wsl-precheck.sh [--rust]'.
# It checks the committed HEAD (what a push sends), checked out with LF line endings in $ONEIOS_CHECK_DIR/src: a
# Windows checkout's CRLF scripts do not run under bash. Clones and build outputs also go to $ONEIOS_CHECK_DIR (default
# ~/oneios-check), off /mnt/c, where builds are faster.
set -euo pipefail
ROOT=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
cd "$ROOT"
WORK=${ONEIOS_CHECK_DIR:-$HOME/oneios-check}
rust=0
for a in "$@"; do
  case "$a" in
    --rust) rust=1 ;;
    *) echo "usage: $0 [--rust]" >&2; exit 2 ;;
  esac
done
# The checkout belongs to the Windows user; let git read it without a global safe.directory entry.
export GIT_CONFIG_COUNT=1 GIT_CONFIG_KEY_0=safe.directory GIT_CONFIG_VALUE_0='*'
export PATH="$HOME/.cargo/bin:$PATH"
mkdir -p "$WORK"
step() { printf '== %s\n' "$*"; }

step "check out HEAD $(git rev-parse --short HEAD) with LF line endings"
src="$WORK/src"
[ -d "$src/.git" ] || git clone -q --no-checkout "$ROOT" "$src"
git -C "$src" fetch -q "$ROOT" HEAD
git -C "$src" -c core.autocrlf=false checkout -q -f --detach FETCH_HEAD
git -C "$src" clean -q -fdx
ROOT="$src"
cd "$ROOT"

step "repo checks"
.github/scripts/check-tracked-files.sh
.github/scripts/check-invariants.sh
git ls-files -z '*.sh' | xargs -0 -n1 bash -n

step "pm4 emitter test (UniXNU-NativeMetal pin + patches)"
read -r url pin < <(awk '$1 == "UniXNU-NativeMetal" { print $2, $3 }' scripts/setup/get-references.sh)
nm="$WORK/UniXNU-NativeMetal"
if [ ! -d "$nm/.git" ]; then
  git init -q "$nm"
  git -C "$nm" remote add origin "$url"
fi
git -C "$nm" cat-file -e "$pin^{commit}" 2>/dev/null || git -C "$nm" fetch -q --depth=1 origin "$pin"
git -C "$nm" am --abort > /dev/null 2>&1 || true
git -C "$nm" checkout -q -f --detach "$pin"
git -C "$nm" clean -q -fdx -e pm4_a740_test
git -C "$nm" -c user.name=check -c user.email=check@localhost am -q "$ROOT"/userland/metal/nativemetal/patches/*.patch
P=cpp/pm4-a740
(
  cd "$nm"
  c++ -std=c++20 -O1 -g -Wno-missing-field-initializers \
    -Ischema/include -I$P/include -I$P/third_party/mesa-registers/generated \
    $P/src/ib_writer.cpp $P/src/emitter.cpp $P/src/sysmem_3d.cpp $P/src/gmem_a740.cpp \
    $P/src/ubwc_a740.cpp $P/src/descriptors_a740.cpp $P/tests/pm4_a740_test.cpp -o pm4_a740_test
  ./pm4_a740_test > "$WORK/pm4_a740_test.log" 2>&1 || { tail -20 "$WORK/pm4_a740_test.log"; exit 1; }
  tail -1 "$WORK/pm4_a740_test.log"
)

if [ "$rust" = 1 ]; then
  export CARGO_TARGET_DIR="$WORK/target" CARGO_INCREMENTAL=0
  step "rust formatting"
  cargo fmt --manifest-path runtime/Cargo.toml --all --check
  cargo fmt --manifest-path tools/oneios-tool/Cargo.toml --all --check
  step "iKernel unit tests"
  cargo test --locked --manifest-path runtime/ikernel/Cargo.toml -q -- --test-threads=1
fi
step "all checks passed"
