#!/usr/bin/env bash
# Select GitHub-hosted ubuntu-24.04 by default and spill owner Linux CI jobs onto
# the self-hosted ARC Runner Scale Set (vars.ONEIOS_LINUX_IOS_RUNNER) whenever
# GitHub Actions concurrency is busy/queued or vars.ONEIOS_PREFER_ARC=true.
# External and fork PRs always stay on GitHub-hosted ubuntu-24.04.
set -euo pipefail

repo=${REPO:?REPO is required}
owner_run=${OWNER_RUN:-false}
arc_runner=${ARC_RUNNER:-}
prefer_arc=${PREFER_ARC:-false}
busy_threshold=${GH_CONCURRENCY_THRESHOLD:-12}
queued_threshold=${GH_QUEUED_THRESHOLD:-4}

linux_runner=ubuntu-24.04
reims_runner=ubuntu-24.04

if [ "$owner_run" = true ] && [ -n "$arc_runner" ]; then
  if [ "$prefer_arc" = true ]; then
    linux_runner=$arc_runner
    echo "ONEIOS_PREFER_ARC=true: routing owner Linux jobs to ${arc_runner}."
  else
    active_jobs=0
    queued_jobs=0
    run_ids=$(
      {
        gh api "repos/${repo}/actions/runs?status=in_progress&per_page=30" --jq '.workflow_runs[].id' 2>/dev/null || true
        gh api "repos/${repo}/actions/runs?status=queued&per_page=30" --jq '.workflow_runs[].id' 2>/dev/null || true
      } | sort -u
    )
    for rid in $run_ids; do
      [ -n "$rid" ] || continue
      counts=$(gh api "repos/${repo}/actions/runs/${rid}/jobs?per_page=100" \
        --jq '[([.jobs[] | select(.status == "in_progress" or .status == "queued")] | length), ([.jobs[] | select(.status == "queued")] | length)] | @tsv' \
        2>/dev/null || printf '0\t0\n')
      a=${counts%%	*}
      q=${counts##*	}
      active_jobs=$((active_jobs + ${a:-0}))
      queued_jobs=$((queued_jobs + ${q:-0}))
    done
    echo "GitHub Actions load: active+queued=${active_jobs} (threshold=${busy_threshold}), queued=${queued_jobs} (threshold=${queued_threshold})"
    if [ "$active_jobs" -ge "$busy_threshold" ] || [ "$queued_jobs" -ge "$queued_threshold" ]; then
      linux_runner=$arc_runner
      echo "::notice::GitHub Actions concurrency busy (active+queued=${active_jobs}, queued=${queued_jobs}); spilling owner Linux jobs onto ARC (${arc_runner})."
    fi
  fi

  if [ "$linux_runner" = "$arc_runner" ]; then
    reims_runner=$arc_runner
  else
    sdk_caches=$(gh api "repos/${repo}/actions/caches?key=ci-ios-sdk-v1-&per_page=1" --jq '.total_count // 0' 2>/dev/null || echo 0)
    if [ "${sdk_caches:-0}" -ge 1 ]; then
      reims_runner=ubuntu-24.04
    else
      reims_runner=$arc_runner
      echo "No ci-ios-sdk-v1-* Actions cache yet; routing owner reims job to ${arc_runner} for 30s Linux fallback readiness."
    fi
  fi
fi

echo "Selected runners: linux_runner=${linux_runner} reims_runner=${reims_runner}"
if [ -n "${GITHUB_OUTPUT:-}" ]; then
  {
    printf 'linux_runner=%s\n' "$linux_runner"
    printf 'reims_runner=%s\n' "$reims_runner"
  } >> "$GITHUB_OUTPUT"
fi
