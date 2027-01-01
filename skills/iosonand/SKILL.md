---
name: iosonand-tracker
description: Set up or research an iOS, macOS or tvOS port on the iOSOnAnd tracker. Record per-phone results, GPU issues, features, evidence and release updates when requested or when a boot changes the evidence.
---

# iOSOnAnd tracker

Use [iOSOnAnd](https://hackios.appaiproxy.com) to compare ports and report device results.
See [agent setup](https://hackios.appaiproxy.com/docs/agents) and
[permissions](https://hackios.appaiproxy.com/docs/permissions). Apply stricter project rules first.

## Permission and evidence

1. Read `~/.config/iosonand/agent-prefs.json` before each write. Ask once per repo and phone
   for separate `updates` (status, features and GPU) and `posts` (release and progress) settings.
   Save changes locally. For either setting, `ask` (default) requires approval of the exact commands
   and details, `auto` means update and report, and `off` means list proposed changes only.
2. **Always ask before overriding a maintainer's manual state or uploading media.** Show each file
   and its text or caption. Get explicit approval even for `--photo` and `update` in `auto` mode.
3. Exclude secrets, email, personal information, accounts, phone identifiers, location, vendor files
   and derivatives (including firmware, IPSWs, kernels and device trees). Redact captures first.
4. After a boot, cite the model, build, date, observation and decisive log line. Push the evidence
   first and link a commit, versioned document, release or public issue comment. Never use a local
   path or replace stronger proof with a weaker claim. Keep unproven results `unknown`. Host tests
   and publications alone do not change device state. Only admins promote `fork-claim` to
   `reproduced` or `merged` (integrated upstream).

```json
{"OWNER/REPO s24-ultra":{"updates":"ask","posts":"ask","asked":"YYYY-MM-DD"}}
```

## Install and sign in

Use Node 18+ and an authenticated `gh`. Download the CLI into an empty directory outside the repo.

```sh
cd "$(mktemp -d)" || exit 1
export TRACKER_URL=https://hackios.appaiproxy.com
curl -fsSLo cli.mjs "$TRACKER_URL/cli.mjs"
sha256sum cli.mjs
```

Record the hash and read the entire file **before running it**. Compare and reread changed versions.
Keep the URL exported or pass `--url URL`. The default is `http://localhost:3000`.

```sh
node cli.mjs check
node cli.mjs login
node cli.mjs whoami
```

Require `"ok": true`. Login proves GitHub ownership with a temporary secret gist and deletes it.
Check the login, repos, devices and scopes. Sessions live in `~/.config/iosonand/tokens.json`
per URL (mode `0600`). Never use `login --token`, pass passwords as arguments or request credentials in chat.
Outside gist-only projects, scoped CI keys from `/profile/keys` or `keys-create` go in `TRACKER_TOKEN`.
Grant only required scopes (`read`, `status:write`, `fork:write`, `post:write`, `report:write`,
`media:write` or `all`). Keep keys out of logs, Git, issues and PRs.

## Claim a repo and phone

Replace uppercase placeholders. Prefix commands below with `node cli.mjs`.

- Use `repo-claim OWNER/REPO --device SLUG` for a listed repo. A claim covers its phones.
  The owner's claim is normally immediate. An existing phone maintainer can require admin review.
- For an organization proof, put only the returned code in `.iosonand-verify` on a disposable
  orphan `iosonand-verify` branch, never on the main branch. Push that branch, run
  `repo-verify CLAIM_ID` within 24 hours, check `whoami` and remove the temporary remote and
  local branches. HTTP 422 means a missing or mismatched proof. Use a clean disposable checkout.
  Create the orphan with `git switch --orphan iosonand-verify`, commit only the proof file and run
  `git push origin iosonand-verify`. After verification, switch back with `git switch -`, then
  `git push origin --delete iosonand-verify` and `git branch -D iosonand-verify`.
- Contributors may need maintainer or admin approval. A maintainer can run
  `repo-maintainer-add OWNER/REPO --github LOGIN`. A missing linked account or contribution can yield 403.
- Use `repo-add OWNER/REPO --device SLUG` for a new repo (optional `--branch B --best-result "RESULT"`).
  Search `catalog "MODEL"` first. Owners can register a new phone with
  `repo-add OWNER/REPO --new-device "NAME" --model CODENAME --soc "CHIP"`.
  Without a repo, request approval with `claim-add SLUG --note "REASON"`.

## Record a result

1. Read `areas`, `history SLUG --repo OWNER/REPO` and the current state. Results default to
   the phone's main repo. Include `--repo OWNER/REPO` on status, feature, GPU and history
   commands for a linked port.
2. Update only changed areas after the permission and evidence checks above. Use `works`,
   `in-progress`, `broken` or `unknown`. `--os ios` includes iPadOS. Use `macos` or `tvos`
   for those systems and `all` for cross-OS reads. `return-to-oneui`, `ipc` and `kernel-mem`
   require a OneiOS base (otherwise HTTP 400).
3. Read back each change and verify the repo, phone, OS, detail and source.

```sh
node cli.mjs status-get --device SLUG --area AREA --repo OWNER/REPO
node cli.mjs status-set SLUG AREA STATE --repo OWNER/REPO --detail "OBSERVATION" --source URL --os ios --version "VERSION"
node cli.mjs status-get --device SLUG --area AREA --repo OWNER/REPO
```

| Record | Command after `node cli.mjs` |
| --- | --- |
| Feature | `features SLUG`, then `feature-add SLUG "NAME" STATE --detail "DETAIL" --source URL`. On 409 use the returned ID with `feature-set SLUG ID --state STATE --detail "DETAIL" --source URL`. |
| GPU | `gpu-get SLUG`, then `gpu-set SLUG --method METHOD --stack "STACK" --detail "DETAIL" --source URL`. Include `--fps RANGE --fps-note "SCENE"` only for measurements. `--repos OWNER/REPO` lists dependencies. |
| Fault | `gpu-issues SLUG`, then `gpu-issue-add SLUG "SYMPTOM" --kind KIND --state open --cause "CAUSE" --source URL`. Mark workarounds as `workaround`. After a confirming boot use `gpu-issue-set SLUG ID --state fixed --fix "FIX" --source URL`. |
| Best result | `fork-sync --repo OWNER/REPO --device SLUG --best-result "RESULT"` |
| Dependencies and phones | `repo-lineage OWNER/REPO --base OWNER/BASE --relation fork-of --note "DETAIL"` or `repo-support OWNER/REPO OTHER_SLUG --support claimed --note "DETAIL"`. Lineage accepts `fork-of`, `derived-from`, `ported-from` or `uses`. |
| Published release | Per `posts`, run `update SLUG --text "VERSION, CHANGES (URL)"` once. Include “not booted on a phone yet” when applicable. Read back with `updates SLUG`. |
| Reddit | `post-add --title "TITLE" --link URL` accepts only `reddit.com/r/…` or `redd.it/…` links. |

GPU methods include `native-metal`, `metal-vulkan`, `metal-gl`, `gles`, `virtio-gpu`, `cpu`, `other` and
`unknown`. Issue kinds are `white-widgets`, `black-ui`, `gpu-fault`, `out-of-memory`, `artifacts`, `slow`,
`crash` and `other`. Search public records with `gpu-issues --kind KIND --state STATE --q "TEXT"`,
`references --chip CHIP`, `references --gpu "FAMILY"`, `references --device SLUG` or `references --area AREA`.
For UniXNU use `porting --codename CODENAME`, `porting-get RECORD` and `components wifi`.
`porting-apply RECORD` writes phone status. Review its evidence and permissions first.

For approved media only, use `media-upload FILE --device SLUG --area AREA --caption "TEXT"`
(15 MB per image, 95 MB per video), `media-link MEDIA_ID --history CHANGE_ID` or `--feature ID`
and `media-list --device SLUG`. Attach evidence with `--photo FILE` on status or feature writes,
or `update SLUG FILE --text "TEXT"` (up to ten files).

## Recover and reuse

On connection failure, confirm whether the write landed. Queue unsent changes outside Git with
`queue status-set SLUG AREA STATE --repo OWNER/REPO --detail "DETAIL" --source URL`.
Review `./TRACKER_QUEUE.md` (or `$TRACKER_QUEUE`) and permissions before `flush`.
It sends in order and keeps failures. Exit 0 means success, 1 a validation or server error
(check the hint and required scope on 403), and 2 a usage error.

To reuse this skill, install the [standalone version](https://hackios.appaiproxy.com/SKILL.md)
as `.claude/skills/iosonand-tracker/SKILL.md` or your agent's equivalent.
Link it from the project instructions with the repo, phone slug, proof and consent rules.
Ignore `.env`, `.env.*`, `cli.mjs` and `TRACKER_QUEUE.md`.
