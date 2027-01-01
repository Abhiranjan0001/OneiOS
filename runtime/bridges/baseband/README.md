# Native baseband transport

[PR #275](https://github.com/akshaynexus/OneiOS/pull/275) separates physical
QRTR discovery from guest QMUX traffic. `Backend::try_set_native_power`
acknowledges queue admission on the native worker. It never resets or
power-cycles the Android modem. See [cellular services](../../../docs/cellular.md)
for device gates, SIM policy, firmware handoff and validation.

## Discovery and guest clients

| Owner | Lifetime and responsibility |
|---|---|
| Private QMUX1 watcher | Starts on power-on, reuses the proxy across online requests and PCI closes, exits on explicit off. Watches NAS withdrawal and reannouncement. |
| Temporary NAS client | Reads Get Serving System, releases its ID and keeps replies private. A failed exchange discards the proxy and resumes discovery without retrying that exchange. |
| Guest interfaces 4 and 5 | Separate proxies and client ID tables. Closing one frees its clients, even those the guest leaked. Without a watcher, open channels report their own QRTR availability. Hosted XNU retains per-open discovery. |
| Backend generation | Session reset and shutdown retire all three proxies. Guest readers borrow the PDN owner until they join. Discovery has no PDN pointer. |

A validated serving sample expires after 30 seconds. Guest QMUX1 reports
can refresh it. NAS removal invalidates it even if another socket advertises
NAS. A searching modem can reply with no subscription.

After [Boot 37](../../../docs/cellular.md#s24-ultra-transport-evidence),
check for one `native QMUX1 startup NAS serving` per uninterrupted online
period, bidirectional `guest QMUX` and no `host state: link 0` solely from
PCI close. Count `ResetModem unsupported` separately, including during return.

## Native packet data session ownership

The [WDS worker](../../../docs/cellular.md#native-packet-data-on-s25-ultra-and-s26-ultra)
owns its client and copies the validated fallback APN at session creation.
It binds only a verified subscription. The packet reader never changes
link flags. [pdn_net.c](vendor/baseband/pdn_net.c) records link state and
undoes only successful creations on partial failure or shutdown. `EEXIST`
confers no ownership. Only `NetUplink` publishes resolver and uplink files.

## Native call notifications

Physical iKernel VOICE connections subscribe on open and reconnect. The
registration reply stays private. CommCenter can change the registration.
All Call Status indications and successful Get All Call Info replies with
a list update the audio route. Incoming setup, ringing and waiting leave
the ringtone with iOS.

Each QMUX interface tracks the latest query per subscription. A newer
query or valid indication on any VOICE client for that subscription
supersedes older snapshots. Rebinding discards that client's pending
snapshot. Replies still reach the guest with their original transaction IDs.

A physically matched NX809J uses Android policy `IN_CALL` and `NORMAL`
directly. Samsung `g_call_sim_slot` and `g_call_state` failures would block
the transition. A failed reset retries at the next cleanup. For
[REDMAGIC #642](../../../docs/hardware-radio.md#native-call-routing-on-redmagic),
verify ringing, answer, two-way speech, hangup and Android audio restoration
on the phone.

From the repository root, `sh runtime/tests/pdn.sh` exercises transactions,
handoff, registration, invalid replies and out-of-order VOICE snapshots
across clients and subscriptions without a modem. For Rust checks use
`cargo test --locked --manifest-path runtime/Cargo.toml -p onebridges -p xnuhost --lib baseband`.
