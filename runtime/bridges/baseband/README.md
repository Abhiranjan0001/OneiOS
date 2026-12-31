# Native baseband transport

The [native radio in PR 275](https://github.com/akshaynexus/OneiOS/pull/275)
uses separate QRTR sockets for platform discovery and guest QMUX traffic.
The host calls `Backend::try_set_native_power` on the native worker. Acceptance
means that the power request entered the queue. This API never resets or
power-cycles the Android modem.

## Discovery and guest clients

Power-on opens a private QMUX1 proxy. Once QRTR advertises NAS, the worker
allocates a temporary client, reads Get Serving System and releases the client.
The proxy continues listening for NAS removal and reannouncement. A failed
exchange discards the proxy and restarts discovery without retrying the exchange.
Private replies never enter the guest queues. Only a validated reply supplies
a serving sample, which expires after 30 seconds. Guest QMUX1 serving reports
can refresh it. NAS removal clears it even if another socket still advertises NAS.

Guest interfaces 4 and 5 have independent proxies and client ID tables.
A close frees the corresponding clients, including any unreleased by the guest.
Closing both interfaces leaves powered discovery intact. Repeated online
requests reuse the watcher. Explicit off releases it. With no watcher, open
guest channels report their own QRTR availability. Session reset and shutdown
release all three proxies. Hosted XNU keeps its per-open behavior.

The [firmware handoff](../../../docs/cellular.md#host-managed-modem-startup)
requires a live physical modem response. A searching modem can answer with no
active subscription. Neither transport discovery nor a successful QMUX exchange
proves carrier registration. The native guest's eUICC restrictions apply on
both interfaces.

## Native packet data session ownership

The [native packet data worker](../../../docs/cellular.md#native-packet-data-on-s25-ultra-and-s26-ultra)
owns the WDS client and cleanup for the whole backend generation. It binds
only the selected SIM, or a single verified SIM when no slot is selected.
Discovery has no PDN pointer. Guest interfaces borrow the session until their
readers exit. The packet reader never changes link flags.

The S25 Ultra enables this path by default. The S26 Ultra uses `s26-cellular=1`.
The S23 Ultra, [S24 Ultra](../../../docs/cellular.md#s24-ultra-packet-data-in-ikernel)
and named or automatic NX809J profiles require explicit `native-cellular=1`.
Each needs a matching physical board. The S24 Ultra check requires `SM-S928*`,
`e3q` and `SM8650` together and has only been host-tested. These profiles use
the worker's modem DNS and bearer identity when Wi-Fi drops.
`ONEIOS_S25_PDN=0` restores legacy link discovery.

The worker copies the optional `native-cellular-apn` at session creation. It is used
only if the attach APN is unavailable. The host configuration parser checks the
same 100-byte total and 63-byte label limits as the C session constructor.

`vendor/baseband/pdn_net.c` records link state before changing it and deletes
only addresses, routes and rules created by that transaction. An exclusive
add returning `EEXIST` grants no ownership. Partial setup failures and normal
shutdown use the same cleanup. The worker removes only its own unchanged
`pdn-dns.state` sidecar; `NetUplink` publishes the resolver and uplink files.
Run `sh runtime/tests/pdn.sh` from the repository root to exercise the
transactions and concurrent handoff without a modem. The revised S25 Ultra
code has not been phone-booted.

## Boot 37 and validation

On the S24 Ultra, `boot37/before-return.log` lines 310–324 show a reset request,
two PCI closes, link down, another private NAS exchange and 12 startup callbacks.
One online request produced 1,693 private exchanges. Later resets continued
without further link drops. This change addresses the repeated discovery and
link transitions. The initial reset remains unexplained.

Host-tested only, **not booted**. From `runtime`, the following checks passed.

```sh
cargo test --locked --offline -p onebridges -p xnuhost --lib baseband
cargo clippy --locked --offline -p onebridges --all-targets -- -D warnings
cargo check --locked --offline -p onebridges --lib --target aarch64-linux-android
```

Stage the rebuilt `bin/xnuhost` with the host power-request integration.
Check for one `native QMUX1 startup NAS serving` per uninterrupted online period,
bidirectional `guest QMUX` traffic and no `host state: link 0` caused by a PCI
close alone. Check `ResetModem unsupported` separately.

## Native call notifications

On a physical iKernel VOICE endpoint the proxy requests call notifications
after opening or reconnecting the socket. The registration reply stays private.
CommCenter can still change the registration. All Call Status indications and
successful Get All Call Info replies with a call list update the audio route.
Each QMUX interface tracks the latest request separately for each subscription.
A newer query or a valid indication on any VOICE client of that subscription
supersedes older snapshots. Rebinding a client discards its pending snapshot.
The proxy still forwards each reply to the guest with its original transaction ID.
Incoming setup, ringing and waiting leave the ringtone with iOS.

On a physically matched NX809J the worker sends Android audio policy
`IN_CALL` on a routed call and `NORMAL` on teardown. It skips Samsung's
`g_call_sim_slot` and `g_call_state` parameters, whose failure would otherwise
abort the mode change. A failed reset is retried on the next cleanup.

For [REDMAGIC 11 Pro+ #642](https://github.com/akshaynexus/OneiOS/issues/642),
the submitted log shows AudioRecord preparation with capture stopped. It cannot
confirm microphone samples or the vendor's call route. Host fixtures in
`runtime/tests/pdn.sh` cover registration, invalid replies and out-of-order
snapshots across multiple clients on two subscriptions.
Verify incoming ringing, answer, two-way speech, hangup and Android audio
restoration on NX809J before claiming device support.
