#!/usr/bin/env bash
# Check the OneiOS-produced auth companions and kernel records after unpacking.
set -euo pipefail
dir=${1:?usage: check-auth-addons.sh UNPACKED_RUNTIME}
failed=0
for build in 24A446 24B156; do
  k="$dir/kernel"
  [[ "$build" == 24A446 ]] || k="$k/$build"
  ledger="$k/xnu.macho.build.json"
  hashes="$k/gpuaddon.cdhashes"
  for patch in 0118-fairplayiokit.patch 0124-sapd-dyld-inject.patch; do
    if [[ -s "$ledger" ]] && jq -e --arg p "kernel/patches/oneios-hosted/$patch" \
        'any(.patches[]?; .path == $p and ((.sha256 // "") | test("^[0-9a-f]{64}$")))' "$ledger" >/dev/null; then
      echo "auth add-on $build: INCLUDED kernel patch $patch"
    else
      echo "auth add-on $build: SKIPPED kernel patch $patch (missing from build record)" >&2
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
