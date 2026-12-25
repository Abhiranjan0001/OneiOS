#!/bin/sh
# userland/anisette/tests/host-test.sh — compile and run the oneios-anisetted
# pure-C host unit tests. Offline, no network, no Apple inputs.
#
# Covers:
#   1. anisetted_http.h — HTTP parsing/Content-Length/DSID, provisioning
#      sessions, backoff, chunked decode, DNS skip, Anisette URL/JSON, the
#      kqueue FairPlay watcher debounce/selector/req/bundle-path helpers.
#   2. fpdec.c — credential parsing, selector/relpath validation, AES-128-ECB /
#      MD5 / SHA-1 / SHA-256 / per-page key derivation, TeamID + entitlement
#      extraction, credential import, backend selection and AUTO->OFFLINE policy.
#      When Stream D's kernel-pager core header is present (or symlinked next to
#      this test as FairPlayPagerCore.h), the byte-exact kernel/userspace parity
#      assertions also run; otherwise they compile out and the fpdec.c-only
#      coverage still runs.
#
# NOT covered here (needs the iOS SDK: `oneios-tool build guest anisette`): the
# arm64e cross-compile and ad-hoc codesign of the oneios-anisetted daemon with
# the vendored apple-auth ADI core, and any on-phone behaviour.
set -eu
HERE=$(cd "$(dirname "$0")" && pwd)
ANI=$(cd "$HERE/.." && pwd)
WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT

# Prefer clang (the upstream toolchain), fall back to gcc. On Linux glibc,
# -std=c11 hides POSIX declarations (uid_t, mkdtemp), so request them with
# _GNU_SOURCE; GCC emits a single false-positive -Wformat-truncation on the
# vendored fpdec.c path builder, which clang does not.
if command -v clang >/dev/null 2>&1; then
  CC=clang
  FPDEC_EXTRA=""
else
  CC=gcc
  FPDEC_EXTRA="-Wno-format-truncation"
fi
COMMON="-std=c11 -D_GNU_SOURCE -Wall -Wextra -Werror"
SAN="${ANISETTE_SAN:--fsanitize=address,undefined}"

echo "== oneios-anisetted host-test ($CC) =="

echo "--- 1. test_anisetted_http ---"
# shellcheck disable=SC2086
"$CC" $COMMON $SAN "$HERE/test_anisetted_http.c" -o "$WORK/t_http"
"$WORK/t_http"

echo "--- 2. test_fpdec_crypto ---"
# shellcheck disable=SC2086
"$CC" $COMMON $SAN -Wno-unused-function $FPDEC_EXTRA -DUNIXNU_FPDEC_LIBRARY_ONLY \
  "$HERE/test_fpdec_crypto.c" "$ANI/fpdec.c" -o "$WORK/t_fpdec"
"$WORK/t_fpdec"

echo "== oneios-anisetted host-test: PASS =="
