# Native media route selection on 24B156

`com.apple.intelligentroutingd` is the sole stock provider of
`com.apple.intelligentroutingd.xpc.media`. The S24 Ultra prepared
cache lacked this job and the disabled plist set it true. Count only
launchd failures for this name requested by `mediaremoted`, once per
lookup in [one capture per boot](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/media-routing.md#trace-evidence).

| Boot | Result |
| --- | --- |
| 45 | 89 failures including three during the 11:08:13 UTC route change and one at 11:08:42 |
| 46 | 152 failures in two startup seconds, 184 by 11:39:14, six more during successful local playback |
| 47 | Stock job spawned on Mach demand at 11:59:18. Peers connected with zero failures or job exits through the track switch. |

The retries establish a missing listener. Its contribution to the
[remote track stall](boot45-playback.md) remains unknown. Test [pairing](airplay-services.md),
[clock negotiation](boot42-clock.md) and caching independently.

## Restore the stock listener

[Rust fwprep](../../tools/oneios-tool/crates/oneios-fwprep/src/launchd.rs) in [PR 275](https://github.com/akshaynexus/OneiOS/pull/275) restored iPhone on-demand policy with
the original mobile identity, service, transactions and pressured exit.
Watch and macOS keep their own policies. Preserve authentication,
trust and DRM checks.

1. For authorized changes [back up the stopped root](../build/v54.md#update-a-stopped-native-v54-root).
   Review the [full sync scope](../build/v54.md#refresh-guest-policy-and-helpers).
   `oneios-tool phone ikernel sync-v54` uses existing cellular settings.
   Runtime preparation can also restore the listener on an update.
2. Restore missing jobs from `System/Library/xpc/launchd.plist.orig`,
   clearing the disable only while restoring. Preserve later explicit
   disables. If both copies are absent, stop and preserve the root.
3. Verify one matching listener, then check the [native trace](native-pull-log.md) for
   accepted connections. Roll back cache, disabled plist and any changed
   prune stamp together with other affected files.

Offline `oneios-tool fwprep job -root DIR` applies cellular defaults
and [current v35 policy](fwprep.md). The original v27 migration
upgraded v14–26. In `tools/oneios-tool` run
`cargo test --locked --offline -p oneios-fwprep --lib`. The initial
102 tests included Watch exclusion, v17/18 migration, cellular variants,
custom entries and subsequent disable. Offline stock and Boot 46 copies
gained only the missing job and repeated runs were byte-identical.
