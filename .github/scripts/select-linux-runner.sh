#!/usr/bin/env bash
# Split Linux CI concurrency across GitHub-hosted ubuntu-24.04 (used first while
# GitHub has open headroom) and the self-hosted ARC Runner Scale Set
# (vars.ONEIOS_LINUX_IOS_RUNNER) using capacity-proportional queue balancing
# (default 20 GitHub-hosted vs 8 ARC -> ~71% GitHub / ~29% ARC) once busy so
# neither pool sits idle while the other builds a backlog.
# External and fork PRs always stay 100% on GitHub-hosted ubuntu-24.04.
set -euo pipefail

repo=${REPO:?REPO is required}
owner_run=${OWNER_RUN:-false}
arc_runner=${ARC_RUNNER:-}
prefer_arc=${PREFER_ARC:-false}
workflow=${WORKFLOW:-release}
has_runtime=${RUNTIME:-true}
has_apk=${APK:-false}
# Pool capacities and spill threshold:
# - Use GitHub-hosted first while gh_active + cost <= gh_spill and gh_queued < queued_threshold.
# - Once GitHub is busy/full, balance proportionally between gh_capacity and arc_capacity.
gh_capacity=${GH_CAPACITY:-20}
arc_capacity=${ARC_CAPACITY:-8}
gh_spill=${GH_SPILL_THRESHOLD:-${GH_CONCURRENCY_LIMIT:-${GH_CONCURRENCY_THRESHOLD:-16}}}
queued_threshold=${GH_QUEUED_THRESHOLD:-4}

fast_runner=ubuntu-24.04
shard_a_runner=ubuntu-24.04
shard_b_runner=ubuntu-24.04
linux_runner=ubuntu-24.04
heavy_runner=ubuntu-24.04
reims_runner=ubuntu-24.04

gh_active=0
gh_queued=0
arc_active=0

alloc_runner() {
  local out_var=$1
  local cost=$2
  if [ "$gh_queued" -lt "$queued_threshold" ] && [ $((gh_active + cost)) -le "$gh_spill" ]; then
    gh_active=$((gh_active + cost))
    printf -v "$out_var" '%s' 'ubuntu-24.04'
    return
  fi
  if [ "$arc_capacity" -gt 0 ] && [ $(((arc_active + cost) * gh_capacity)) -le $(((gh_active + cost) * arc_capacity)) ]; then
    arc_active=$((arc_active + cost))
    printf -v "$out_var" '%s' "$arc_runner"
  else
    gh_active=$((gh_active + cost))
    printf -v "$out_var" '%s' 'ubuntu-24.04'
  fi
}

if [ "$owner_run" = true ] && [ -n "$arc_runner" ]; then
  if [ "$prefer_arc" = true ]; then
    fast_runner=$arc_runner
    shard_a_runner=$arc_runner
    shard_b_runner=$arc_runner
    linux_runner=$arc_runner
    heavy_runner=$arc_runner
    reims_runner=$arc_runner
    echo "ONEIOS_PREFER_ARC=true: routing owner Linux jobs to ${arc_runner}."
  else
    run_ids=$(
      {
        gh api "repos/${repo}/actions/runs?status=in_progress&per_page=30" --jq '.workflow_runs[].id' 2>/dev/null || true
        gh api "repos/${repo}/actions/runs?status=queued&per_page=30" --jq '.workflow_runs[].id' 2>/dev/null || true
      } | sort -u
    )
    for rid in $run_ids; do
      [ -n "$rid" ] || continue
      counts=$(
        gh api "repos/${repo}/actions/runs/${rid}/jobs?per_page=100" 2>/dev/null \
          | jq -r --arg arc "$arc_runner" '[
              ([.jobs[] | select((.status == "in_progress" or .status == "queued") and ((.labels // []) | any(startswith("ubuntu-") or startswith("macos-") or startswith("windows-"))))] | length),
              ([.jobs[] | select(.status == "queued" and ((.labels // []) | any(startswith("ubuntu-") or startswith("macos-") or startswith("windows-"))))] | length),
              ([.jobs[] | select((.status == "in_progress" or .status == "queued") and ((.labels // []) | index($arc) != null))] | length)
            ] | @tsv' 2>/dev/null \
          || printf '0\t0\t0\n'
      )
      IFS=$'\t' read -r a q r <<< "$counts"
      gh_active=$((gh_active + ${a:-0}))
      gh_queued=$((gh_queued + ${q:-0}))
      arc_active=$((arc_active + ${r:-0}))
    done

    echo "Runner load: gh_active=${gh_active}/${gh_capacity} (spill=${gh_spill}, queued=${gh_queued}/${queued_threshold}), arc_active=${arc_active}/${arc_capacity}"

    if [ "$workflow" = gunyah ]; then
      alloc_runner linux_runner 2
      alloc_runner heavy_runner 1
    else
      shard_cost=0
      linux_cost=0
      if [ "$has_runtime" = true ]; then
        shard_cost=$((shard_cost + 3))
        linux_cost=$((linux_cost + 2))
      fi
      if [ "$has_apk" = true ]; then
        shard_cost=$((shard_cost + 5))
        linux_cost=$((linux_cost + 1))
      fi
      [ "$shard_cost" -gt 0 ] || shard_cost=1
      [ "$linux_cost" -gt 0 ] || linux_cost=1

      alloc_runner fast_runner 2
      alloc_runner shard_a_runner "$shard_cost"
      alloc_runner shard_b_runner "$shard_cost"
      alloc_runner linux_runner "$linux_cost"
      alloc_runner heavy_runner 3

      sdk_caches=$(gh api "repos/${repo}/actions/caches?key=ci-ios-sdk-v1-&per_page=1" --jq '.total_count // 0' 2>/dev/null || echo 0)
      if [ "${sdk_caches:-0}" -ge 1 ]; then
        alloc_runner reims_runner 1
      else
        reims_runner=$arc_runner
        echo "No ci-ios-sdk-v1-* Actions cache yet; routing owner reims job to ${arc_runner} for 30s Linux fallback readiness."
      fi
    fi

    if [ "$fast_runner" = "$arc_runner" ] || [ "$shard_a_runner" = "$arc_runner" ] || \
       [ "$shard_b_runner" = "$arc_runner" ] || [ "$linux_runner" = "$arc_runner" ] || \
       [ "$heavy_runner" = "$arc_runner" ] || [ "$reims_runner" = "$arc_runner" ]; then
      echo "::notice::Splitting owner Linux concurrency across GitHub-hosted (${gh_active}/${gh_capacity}) and ARC (${arc_active}/${arc_capacity}): fast=${fast_runner} shard_a=${shard_a_runner} shard_b=${shard_b_runner} linux=${linux_runner} heavy=${heavy_runner} reims=${reims_runner}."
    fi
  fi
fi

echo "Selected runners: fast=${fast_runner} shard_a=${shard_a_runner} shard_b=${shard_b_runner} linux=${linux_runner} heavy=${heavy_runner} reims=${reims_runner}"
if [ -n "${GITHUB_OUTPUT:-}" ]; then
  {
    printf 'fast_runner=%s\n' "$fast_runner"
    printf 'shard_a_runner=%s\n' "$shard_a_runner"
    printf 'shard_b_runner=%s\n' "$shard_b_runner"
    printf 'linux_runner=%s\n' "$linux_runner"
    printf 'heavy_runner=%s\n' "$heavy_runner"
    printf 'reims_runner=%s\n' "$reims_runner"
  } >> "$GITHUB_OUTPUT"
fi
