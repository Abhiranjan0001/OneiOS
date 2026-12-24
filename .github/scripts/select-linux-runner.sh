#!/usr/bin/env bash
# Split Linux CI concurrency across GitHub-hosted ubuntu-24.04 (used first up to
# GitHub Actions concurrency headroom) and the self-hosted ARC Runner Scale Set
# (vars.ONEIOS_LINUX_IOS_RUNNER) for overflow jobs within the same run.
# External and fork PRs always stay 100% on GitHub-hosted ubuntu-24.04.
set -euo pipefail

repo=${REPO:?REPO is required}
owner_run=${OWNER_RUN:-false}
arc_runner=${ARC_RUNNER:-}
prefer_arc=${PREFER_ARC:-false}
workflow=${WORKFLOW:-release}
has_runtime=${RUNTIME:-true}
has_apk=${APK:-false}
# GitHub-hosted concurrency budget (default 18 out of 20 slots, leaving 2 slots
# of headroom for fast plan/release/gunyah-host gates).
gh_budget=${GH_CONCURRENCY_LIMIT:-${GH_CONCURRENCY_THRESHOLD:-18}}
queued_threshold=${GH_QUEUED_THRESHOLD:-4}

fast_runner=ubuntu-24.04
shard_a_runner=ubuntu-24.04
shard_b_runner=ubuntu-24.04
linux_runner=ubuntu-24.04
heavy_runner=ubuntu-24.04
reims_runner=ubuntu-24.04

gh_slots=$gh_budget

alloc_runner() {
  local out_var=$1
  local cost=$2
  if [ "$gh_slots" -ge "$cost" ]; then
    gh_slots=$((gh_slots - cost))
    printf -v "$out_var" '%s' 'ubuntu-24.04'
  else
    printf -v "$out_var" '%s' "$arc_runner"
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
    gh_active=0
    gh_queued=0
    arc_active=0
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

    if [ "$gh_queued" -ge "$queued_threshold" ]; then
      gh_slots=0
    else
      gh_slots=$((gh_budget - gh_active))
      if [ "$gh_slots" -lt 0 ]; then
        gh_slots=0
      fi
    fi

    echo "Runner load: gh_active=${gh_active}/${gh_budget}, gh_queued=${gh_queued} (threshold=${queued_threshold}), arc_active=${arc_active}, gh_slots_free=${gh_slots}"

    if [ "$workflow" = gunyah ]; then
      alloc_runner linux_runner 2
      alloc_runner heavy_runner 1
    else
      # Allocate GitHub-hosted slots to fast/shard jobs first and spill heavy
      # Android/Reims builds onto ARC in parallel once GitHub slots fill.
      # Account for apk-script-tests (5+5 shards) when APK jobs are enabled.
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
      echo "::notice::Splitting owner Linux concurrency across GitHub-hosted and ARC (${arc_runner}): fast=${fast_runner} shard_a=${shard_a_runner} shard_b=${shard_b_runner} linux=${linux_runner} heavy=${heavy_runner} reims=${reims_runner}."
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
