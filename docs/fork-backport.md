# Review forks and backport changes

A survey produces a candidate list. Applying patches, publishing, merging and
releasing require separate scope. Check the [previous survey](forks.md) and
[project rules](../CLAUDE.md) first.

## 1. Collect candidates

Use an authenticated GitHub CLI for public metadata and a fresh directory
under ignored `out/`. Set `LAST` to the prior survey's UTC timestamp in ISO 8601.
The example collects direct forks of both repositories and their child forks.

```sh
P=out/fork-pass/$(date -u +%F)
mkdir -p "$P"
: "${LAST:?Set LAST to the previous survey timestamp in UTC}"
list_oneios_forks() {
  gh api --paginate "repos/$1/forks?per_page=100" \
    --jq '.[] | [.full_name, .pushed_at, .default_branch, .forks_count] | @tsv'
}
{
  list_oneios_forks akshaynexus/OneiOS
  list_oneios_forks akshaynexus/OneOS
} > "$P/direct.tsv"
awk -F '\t' '$4 > 0 {print $1}' "$P/direct.tsv" |
  while read -r repo; do list_oneios_forks "$repo"; done > "$P/children.tsv"
awk -F '\t' -v last="$LAST" '$2 >= last' "$P/direct.tsv" "$P/children.tsv" |
  sort -u > "$P/recent.tsv"
```

Check errors and pagination before treating the list as complete. Repeat for
deeper forks with children. Search independent copies too. For example,
`Clysmic590/OneIOS-s25plus` and `SuperManzDev/OneiOS` were outside the network.

```sh
gh api --paginate -X GET search/repositories -f q='oneios in:name,description,readme' \
  -f per_page=100 --jq '.items[] | select(.fork == false) | .full_name'
gh search code xnuhost --limit 100 --json repository --jq '.[].repository.nameWithOwner'
```

Repeat with `"iOS on Android" galaxy`, `OneOS oneios` and `xnuhost` in READMEs,
and `drm2kgsl`, `oneios-tool` and `OneiOSDisplay` in code. Deduplicate names
case-insensitively. Exclude owner repositories and known forks from the independent
list. Check both projects for open issues, open PRs and PRs merged since `LAST`.
Prefer existing PRs and preserve the authors' work.

## 2. Compare candidate commits

Use a disposable audit checkout with current origin refs for the corresponding
project. Fetching writes local refs. Set `REPO` to a reviewed `owner/repository`
and `BRANCH` to the branch to compare. Check all active branches, including
non-default branches. OneOS normally targets `oneios` and OneiOS targets `main`.

```sh
git fetch --no-tags "https://github.com/$REPO.git" "refs/heads/$BRANCH"
git log --since="$LAST" --oneline FETCH_HEAD --not --remotes=origin
git diff --stat origin/main FETCH_HEAD -- runtime kernel userland tools
```

The last command compares OneiOS trees. For independent histories every commit
may look new. Compare the tree and read changes since the import. Check the
[survey](forks.md), [credits](../CREDITS.md) and upstream history for equivalent
patches under different hashes. Review the diff, license, affected hardware
and reported builds before recording a decision and source link. Revisit
rejections only when the original reason changes.

| Candidate | Decision |
| --- | --- |
| Equivalent implementation | Cite it and skip the duplicate. |
| Shared bug | Isolate the fix and add a regression test. |
| Device support | Follow the [porting guide](porting.md). |
| Timing, GPU or display defaults | Require [S24 Ultra A/B evidence](../CLAUDE.md#verification) before shipping changes there. |
| VM or scheduling experiment | Review separately. |
| Apple files, hosted guest swap, probe-only changes, incompatible licenses | Exclude and record why. |

## 3. Apply an approved backport

1. Preserve author, license and source links per logical patch. Translate C runtime
   changes to the [Rust equivalent](../runtime/RUST.md). Keep hosted kernel work
   under `#if XNU_HOSTED` and [guard diagnostic arguments](../CLAUDE.md#runtime-and-kernel-changes).
2. Keep [OneOS app](https://github.com/akshaynexus/OneOS/tree/oneios) changes separate.
   Review submodule pins and [ABI changes](../oneos/interface.md) explicitly.
3. Review `git diff origin/main...HEAD` and the working diff. Check profile scope,
   thermal limits, recovery and packaging. Run relevant host tests,
   `.github/scripts/check-tracked-files.sh` and `.github/scripts/check-invariants.sh`.
4. Record device results separately from host checks. Follow the
   [model attribution rules](../CLAUDE.md#commit-and-pr-attribution).

## 4. Record verified results

Update the survey with decisions and remaining checks. Follow the
[tracker policy](agent-workflows.md#public-device-tracker) after a documented
phone result. For an authorized README sync, preview with
`scripts/tracker/sync-readme.sh --dry-run` and use `--write` only for the generated
blocks. `--check` reports drift. [Original workflow](https://github.com/akshaynexus/OneiOS/blob/06aefb0ae31653b13d43756cb82443c01aa40c97/docs/fork-backport.md)
and [batch comparison commands](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/fork-backport.md#L63-L118) provide the earlier survey details.
