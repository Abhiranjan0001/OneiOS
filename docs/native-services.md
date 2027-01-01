# Native process and network services

[Native runtime](native-runtime.md) · [Hardware](hardware.md) · [DNS](native-startup.md#ordering-dns-answers) · [Tunnels](native-startup.md#network-extension-tunnel-support)

## Executable UUIDs in native process queries

On S24 Ultra 24B156, akd and adid logs had all-zero UUIDText lookups.
[The loader](../runtime/ikernel/src/loader.rs) takes `LC_UUID` from the selected
Mach-O slice for `PROC_PIDUNIQIDENTIFIERINFO` and `PROC_PIDT_BSDINFOWITHUNIQID`.
Fork inherits the UUID. Exec publishes path and UUID together before notifying
observers. A missing or invalid command yields zero.

Host checks cover command bounds, both layouts, short buffers, exec and slot reuse.
The S24 Ultra v24 log resolved akd, adid and spaceattributiond messages. Older
traces retain their UUIDs. [Account verification](guest-store.md) is independent.

## Settings and Bluetooth power changes on 24C69

[S24 Ultra #646](https://github.com/akshaynexus/OneiOS/issues/646) captured four
105 s Preferences exit watchdogs. One main thread waited on CoreBluetooth during
pairing-agent creation. Three waited in `CBXpcConnection _sendBarrier` on backgrounding.
bluetoothd made 17 null calls after HCI initialization (LR `0x100318218`). These
stacks explain the Bluetooth dependency in those hangs only.

The [H4 guard](hardware-bluetooth.md#native-bluetooth-h4-callback-on-24c69) checks
the exact 24C69 dispatcher, empty callback slot `+0x60` and populated close slot
`+0x20` before changing the private mapping. Transport close still runs.
Each [Skywalk control](../runtime/ikernel/src/bt.rs) reserves one channel. A late
open cannot replace a newer control. Disconnect clears `CSM_ACTIVE` before waking
UART and keeps the mapping until close to drain remaining events.

The [host link](../runtime/xnuhost/src/ikernel_host/bt_link.rs) watches for hangup
during HAL startup and HCI Reset. Pending Reset gets 250 ms on close without
duplication. A rejected command ends the session so the guest can reconnect.

**Validation is host-only.** With the matching `bin/ikernel` and `bin/xnuhost`,
check for `guarded absent H4 callback (24C69)`, `bt: sk init ok` and `controller ready`.
Verify Bluetooth toggling, discovery, Settings foreground/background transitions,
`HAL closed` and return to One UI. Watch for further null calls, restarts or watchdogs.

## Skywalk nexus controller syscalls and user-pipe channels

In [24B156 pairing failures](https://github.com/akshaynexus/OneiOS/issues/444),
bluetoothd dereferenced a null nexus controller. The
[XNU 12377 ABI implementation](../runtime/ikernel/src/skywalk_nexus.rs) handles
syscalls 503–509 for guarded open, register/deregister, create/destroy and option
get/set. `guarded_close_np` checks the descriptor guard. Syscalls 510–514 serve
`NEXUS_TYPE_USER_PIPE` with direct or user packet pools, bidirectional TX-to-RX
delivery, socketpair wakeups and `nxp_reject_on_close`. Host coverage only.

## Native kevent delivery rates

[The collector](../runtime/ikernel/src/kevent.rs) synchronizes each knote once
when busy delivery ends, including deletion while the lock was released.
`ikernel: kevent high rate:` records 4,096 deliveries in at most one second,
at most once per process per 30 s. It samples every 64th filter. The last
identifier and flags may belong to a different filter. High rate alone cannot
identify a fault.

## IPv4-mapped Network.framework connections

[NECP](../runtime/ikernel/src/bsd_net.rs) accepts `SO_NECP_CLIENTUUID` before
`connectx` for IPv4 and IPv6 TCP or UDP. Registration records ownership.
Assignment requires a connected socket. Normalize IPv4-mapped addresses before
interface checks and publication. IPv6 uses 28-byte Darwin `sockaddr_in6` endpoints.
Wi-Fi requires a local `en0` address and a routable IPv6 path. `COPY_INTERFACE`
reads MTU and IPv6 routing in one snapshot.

Linux tests cover the original Darwin error 42, dual-stack loopback, route flags,
refused connections, descriptor reuse, fileports and short-read updates. For the
focused host checks, run from the repository root with the [host prerequisites](build/host.md).

```sh
runtime/ikernel/test-host.sh necp_
runtime/ikernel/test-host.sh --bin ikernel -- bt:: h4_callback
(cd runtime && cargo test --locked -p xnuhost --lib ikernel_host::bt_link::)
```
