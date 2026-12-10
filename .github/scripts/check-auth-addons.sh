#!/usr/bin/env bash
# Check the OneiOS-produced auth companions and kernel records after unpacking.
set -euo pipefail
dir=${1:?usage: check-auth-addons.sh UNPACKED_RUNTIME}
root=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
failed=0
for build in 24A446 24B156; do
  k="$dir/kernel"
  [[ "$build" == 24A446 ]] || k="$k/$build"
  ledger="$k/xnu.macho.build.json"
  hashes="$k/gpuaddon.cdhashes"
  for patch in 0118-fairplayiokit.patch 0124-sapd-dyld-inject.patch; do
    path="kernel/patches/oneios-hosted/$patch"
    sum=$(sha256sum "$root/$path" | cut -d' ' -f1)
    if [[ -s "$ledger" ]] && jq -e --arg p "$path" --arg sum "$sum" \
        'any(.patches[]?; .path == $p and .sha256 == $sum)' "$ledger" >/dev/null; then
      echo "auth add-on $build: INCLUDED kernel patch $patch"
    else
      echo "auth add-on $build: SKIPPED kernel patch $patch (missing or stale in build record)" >&2
      failed=1
    fi
  done
  for shim in liboneios-appleid.dylib liboneios-activation.dylib liboneios-location.dylib liboneios-fairplay.dylib; do
    if [[ -s "$k/gpuaddon" && -s "$hashes" ]] && awk -v p="addons/$shim" \
        'NF == 2 && $2 == p && $1 ~ /^[a-f0-9]+$/ && length($1) == 40 { hits++ } END { exit hits != 1 }' "$hashes"; then
      echo "auth add-on $build: INCLUDED $shim"
    else
      echo "auth add-on $build: SKIPPED $shim (missing add-on or verified CDHash)" >&2
      failed=1
    fi
  done
done
echo 'auth add-on: standalone SAPD, Apple binaries, and Apple asset caches are not part of this public package'
exit "$failed"
