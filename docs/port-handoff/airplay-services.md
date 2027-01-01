# Native AirPlay pairing services on 24B156

[Boot 39 discovery](airplay-resolver.md) did not establish pairing.
[The 24B156 shared cache](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/airplay-services.md#evidence-and-scope) shows
`_apsession_ensurePaired` calling `_apsession_createPairingClient`,
which can select `_APPairingClientCoreUtilsCreate`. Setup and
verification can call `savePairedPeer:` then CUPairingManager
`savePairedPeer:options:completion:`. Its worker uses `_ensureXPCStarted`
with `com.apple.PairingManager` by default. Identity lookup may also
use that manager. Hosted mediaremoted connected to this service.

## Stock V54 listeners

| Path | Stock owner and listener | Native v17 |
| --- | --- | --- |
| AirPlay discovery and streaming | `airplayd` publishes `com.apple.airplay.discoverybroker`, `com.apple.airplay.endpoint.xpc` and `com.apple.coremedia.endpointstream.xpc` | Retained |
| AV routing | `audiomxd` publishes `com.apple.coremedia.routingcontext.xpc` and `com.apple.coremedia.routingsessionmanager.xpc` | Retained |
| MediaRemote | `mediaremoted` publishes `com.apple.airplay.receiver.mediaremote.agent.services` | Retained |
| PIN and secure pairing | `sharingd` publishes `com.apple.sharing.pinpairing` and `securepairingd` publishes `com.apple.securepairingd` | Retained |
| Network clock | `clocksyncd` publishes `com.apple.timesync.ptp.manager` and `com.apple.timesync.manager` | Retained |
| CoreUtils pairing | `rapportd` alone publishes `com.apple.PairingManager` and also publishes `com.apple.rapport.RPPairing` | Pruned and disabled |

## Migration and verification

[PR 275](https://github.com/akshaynexus/OneiOS/pull/275) restored stock iPhone `rapportd` on demand at v18.
Strip `LaunchEvents`, `RunAtLoad` and `KeepAlive` while retaining
user, listeners and restrictions. [Current policy](../../tools/oneios-tool/crates/oneios-fwprep/src/launchd.rs)
also includes `homed`, `identityservicesd` and `cloudpaird` on demand.
Watch policy is independent.

1. Follow [stopped-root policy migration](media-routing.md#restore-the-stock-listener)
   with either cellular setting. An executable copy alone cannot restore
   launchd. Back up and restore the cache, disabled plist and prune stamp
   together. Preserve explicit disables, trust checks and normal prompts.
2. In `tools/oneios-tool` run `cargo test --locked --offline -p oneios-fwprep`.
   Fresh and v17 fixtures produced one PairingManager listener without
   eager triggers. The original backup and repeat outputs stayed
   byte-identical.
3. Check [guest logs](native-pull-log.md) for listener startup, peer
   acceptance and repeated exits. S24 Ultra Boot 40 confirmed a peer
   connection. [Boot 45](boot45-playback.md#boot-45) reached pair
   verification. Verify [clock lock](airplay-ptp.md), audible playback
   and [moving video](airplay-main.md#receiver-checks) independently.
