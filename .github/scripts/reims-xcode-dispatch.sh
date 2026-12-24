#!/usr/bin/env bash
# Dispatch metal-plugin.yml (reims_only=true) on xcode-27 with a bounded runner
# acquisition timeout (default 30s). If xcode-27 does not acquire the job within
# the timeout, cancel the dispatched run immediately and signal the caller to
# fall back to Linux iOS cross-compilation.
set -euo pipefail

timeout_s=${XCODE27_ACQUIRE_TIMEOUT_S:-30}
repo=${REPO:?REPO is required}
commit_sha=${COMMIT_SHA:?COMMIT_SHA is required}
dispatch_ref=${DISPATCH_REF:-main}
dispatch_id=${DISPATCH_ID:?DISPATCH_ID is required}
is_fork_pr=${IS_FORK_PR:-false}
linux_sdk_available=${LINUX_SDK_AVAILABLE:-false}
expected_title="reims-xcode-27 (${dispatch_id})"

emit_fallback() {
  local reason=$1
  echo "::notice::${reason}; falling back to Linux iOS cross-compile."
  if [ -n "${GITHUB_OUTPUT:-}" ]; then
    {
      echo 'used=false'
      echo 'guest_toolchain='
    } >> "$GITHUB_OUTPUT"
  fi
  exit 0
}

cancel_run() {
  local id=$1
  [ -n "$id" ] || return 0
  gh api -X POST "repos/${repo}/actions/runs/${id}/cancel" >/dev/null 2>&1 || true
}

if [ "$is_fork_pr" = true ]; then
  emit_fallback "Fork PR token cannot dispatch xcode-27"
fi

dispatch_workflow() {
  local ref=$1
  gh api -X POST "repos/${repo}/actions/workflows/metal-plugin.yml/dispatches" \
    -f ref="$ref" \
    -f "inputs[reims_only]=true" \
    -f "inputs[commit_sha]=${commit_sha}" \
    -f "inputs[dispatch_id]=${dispatch_id}" >/dev/null 2>&1
}

if ! dispatch_workflow "$dispatch_ref"; then
  if [ "$dispatch_ref" = main ] || ! dispatch_workflow main; then
    emit_fallback "Could not dispatch metal-plugin.yml on xcode-27"
  fi
fi

start_ts=$(date +%s)
deadline=$((start_ts + timeout_s))
run_id=
acquired=false

while :; do
  if [ -z "$run_id" ]; then
    run_id=$(gh api "repos/${repo}/actions/workflows/metal-plugin.yml/runs?event=workflow_dispatch&per_page=20" \
      --jq ".workflow_runs[] | select(.display_title == \"${expected_title}\") | .id" 2>/dev/null | head -n 1 || true)
  fi

  if [ -n "$run_id" ]; then
    job_state=$(gh api "repos/${repo}/actions/runs/${run_id}/jobs" \
      --jq '.jobs[] | select(.name == "reims") | .status' 2>/dev/null | head -n 1 || true)
    if [ "$job_state" = in_progress ] || [ "$job_state" = completed ]; then
      acquired=true
      break
    fi
  fi

  now=$(date +%s)
  if [ "$now" -ge "$deadline" ]; then
    break
  fi
  remaining=$((deadline - now))
  step=3
  [ "$remaining" -lt "$step" ] && step=$remaining
  sleep "$step"
done

if [ "$acquired" != true ]; then
  if [ -z "$run_id" ]; then
    run_id=$(gh api "repos/${repo}/actions/workflows/metal-plugin.yml/runs?event=workflow_dispatch&per_page=20" \
      --jq ".workflow_runs[] | select(.display_title == \"${expected_title}\") | .id" 2>/dev/null | head -n 1 || true)
  fi
  if [ "$linux_sdk_available" = true ]; then
    cancel_run "$run_id"
    emit_fallback "xcode-27 did not acquire the job within ${timeout_s}s${run_id:+ (cancelled run ${run_id})}"
  fi
  if [ -z "$run_id" ]; then
    emit_fallback "xcode-27 dispatch did not appear within ${timeout_s}s"
  fi
  echo "::notice::xcode-27 did not acquire run ${run_id} within ${timeout_s}s, but no Linux iPhoneOS SDK is configured (set ONEIOS_IOS_SDK_URL secret or ONEIOS_LINUX_IOS_RUNNER with xtool to enable the 30s Linux cross-compile fallback); continuing to wait for xcode-27."
else
  elapsed=$(($(date +%s) - start_ts))
  echo "xcode-27 acquired run ${run_id} in ${elapsed}s; waiting for completion."
fi
gh run watch "$run_id" --repo "$repo" --compact >/dev/null 2>&1 || true

conclusion=$(gh api "repos/${repo}/actions/runs/${run_id}" --jq '.conclusion // ""' 2>/dev/null || true)
if [ "$conclusion" != success ]; then
  emit_fallback "xcode-27 run ${run_id} finished with '${conclusion:-unknown}'"
fi

rm -rf out/ikernel/guest
mkdir -p out/ikernel/guest/System/Library/Extensions
if ! gh run download "$run_id" --repo "$repo" -n ikernel-reims -D out/ikernel/guest/System/Library/Extensions; then
  emit_fallback "Failed to download ikernel-reims from xcode-27 run ${run_id}"
fi
if ! gh run download "$run_id" --repo "$repo" -n ikernel-guest -D out/ikernel/guest; then
  emit_fallback "Failed to download ikernel-guest from xcode-27 run ${run_id}"
fi

guest_toolchain=
if [ -f out/ikernel/guest/System/Library/Extensions/guest-toolchain.txt ]; then
  guest_toolchain=$(tr -d '\r\n' < out/ikernel/guest/System/Library/Extensions/guest-toolchain.txt)
  rm -f out/ikernel/guest/System/Library/Extensions/guest-toolchain.txt
fi

if ! (cd out/ikernel/guest && sha256sum --strict -c guest.sha256 && (cd System/Library/Extensions && sha256sum --strict -c reims.sha256)); then
  rm -rf out/ikernel/guest
  emit_fallback "Downloaded xcode-27 run ${run_id} artifacts failed checksum verification"
fi

echo "Verified signed arm64e Reims guest from xcode-27 run ${run_id} (toolchain=${guest_toolchain:-unknown})."
if [ -n "${GITHUB_OUTPUT:-}" ]; then
  {
    echo 'used=true'
    printf 'guest_toolchain=%s\n' "$guest_toolchain"
  } >> "$GITHUB_OUTPUT"
fi
