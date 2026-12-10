#!/usr/bin/env bash
# Test the auth release gate with synthetic manifests, not Apple files.
set -euo pipefail
root=$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)
out=$(mktemp -d)
trap 'rm -rf "$out"' EXIT
for dir in "$out/kernel" "$out/kernel/24B156"; do
  mkdir -p "$dir"
  printf '%s\n' mock > "$dir/gpuaddon"
  for name in appleid activation location fairplay; do
    printf '%040d addons/liboneios-%s.dylib\n' 0 "$name"
  done > "$dir/gpuaddon.cdhashes"
  patchdir='kernel/patches/oneios-hosted'
  fairplay=$(sha256sum "$root/$patchdir/0118-fairplayiokit.patch" | cut -d' ' -f1)
  appleid=$(sha256sum "$root/$patchdir/0124-sapd-dyld-inject.patch" | cut -d' ' -f1)
  jq -n --arg f "$fairplay" --arg a "$appleid" --arg p "$patchdir" '
    {patches: [
      {path: ($p + "/0118-fairplayiokit.patch"), sha256: $f},
      {path: ($p + "/0124-sapd-dyld-inject.patch"), sha256: $a}
    ]}' > "$dir/xnu.macho.build.json"
done
check() { bash "$root/.github/scripts/check-auth-addons.sh" "$out"; }
check > "$out/report" 2>&1
grep -Fq '24B156: INCLUDED liboneios-fairplay.dylib' "$out/report"
# Missing bridge in the second build must fail even if the first build is complete.
sed '/liboneios-fairplay/d' "$out/kernel/24B156/gpuaddon.cdhashes" > "$out/without"
mv "$out/without" "$out/kernel/24B156/gpuaddon.cdhashes"
if check > "$out/report" 2>&1; then
  echo "auth gate accepted a missing FairPlay companion" >&2; exit 1
fi
grep -Fq '24B156: SKIPPED liboneios-fairplay.dylib' "$out/report"
# Missing patch record must fail even when both add-ons list all their shims.
cp "$out/kernel/gpuaddon.cdhashes" "$out/kernel/24B156/gpuaddon.cdhashes"
jq 'del(.patches[0])' "$out/kernel/xnu.macho.build.json" > "$out/without"
mv "$out/without" "$out/kernel/xnu.macho.build.json"
if check > "$out/report" 2>&1; then
  echo "auth gate accepted a missing kernel patch" >&2; exit 1
fi
grep -Fq '24A446: SKIPPED kernel patch 0118-fairplayiokit.patch' "$out/report"
cp "$out/kernel/24B156/xnu.macho.build.json" "$out/kernel/xnu.macho.build.json"
cp "$out/kernel/gpuaddon.cdhashes" "$out/kernel/24B156/gpuaddon.cdhashes"
# A named patch with the wrong bytes is still stale.
jq '.patches[1].sha256 = ("0" * 64)' "$out/kernel/24B156/xnu.macho.build.json" > "$out/without"
mv "$out/without" "$out/kernel/24B156/xnu.macho.build.json"
if check > "$out/report" 2>&1; then
  echo "auth gate accepted a stale kernel patch" >&2; exit 1
fi
grep -Fq '24B156: SKIPPED kernel patch 0124-sapd-dyld-inject.patch' "$out/report"
echo 'auth add-on: 4 release-gate cases passed'
