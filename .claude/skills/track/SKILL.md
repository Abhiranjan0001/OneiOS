---
name: track
description: Register OneiOS or a fork with iOSOnAnd, or update an area's status when a phone boot proves a change. Use on a maintainer's request or under the project tracker policy.
---

# Track OneiOS

Use `/track OWNER/REPO DEVICE-SLUG` for setup or `/track update AREA STATE "DETAIL" SOURCE`
for one result. Defaults are this checkout's `origin` and `s24-ultra`.
Verify the repo and phone before writing. The upstream pair is `akshaynexus/OneiOS s24-ultra`.

Follow the [shared tracker procedure](../../../skills/iosonand/SKILL.md) with these project rules.

1. Download the CLI to an empty directory outside the repo, record its SHA-256 and read it
   before running it. Compare and reread any update. Sign in **only** with `node cli.mjs login`
   (GitHub gist proof). If `whoami` returns 401, skip the update and ask the maintainer to
   run `/track` once. Never ask for tokens or send personal data, the owner's email or Apple files.
2. Honor the separate `updates` and `posts` preferences for this repo and phone.
   Ask if missing or uncertain. Always get approval to change maintainer-set states.
   Show each file and caption and get consent before **every** image or video upload.
3. Compare [current status](../../../README.md), device and subsystem docs, issues and commits
   with `status-get` for the correct repo. A build, host test or release alone changes no state.
4. After a phone boot, push the evidence first. Cite a permanent link, phone model, release,
   date and decisive session lines (`oneios-*`, `thermal:`, `frame:` or `wifi:`).
   Update only affected areas, features, measured GPU results and confirmed faults or fixes.
   Record a new best result with `fork-sync`. Read back and report each change.
5. Once a [release record](../../../docs/releases.md) is public, follow `posts` for one
   text update with its fixes and release URL. Identify unbooted releases explicitly.
   Reserve `post-add` for Reddit links.
