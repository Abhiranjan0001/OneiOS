# Native media daemon snapshots

During an authorized live native takeover with root, run
`oneios-tool phone media-waits` before changing routes and again
during a stall. The default [snapshot](../../tools/oneios-tool/crates/oneios-phone/src/media_wait.rs)
is read-only and requires no install or restart. Discard results if
the session marker, xnuhost, its direct iKernel launchd child or
daemon identities change. [Boot 45](boot45-playback.md#boot-45)
demonstrates why a replacement daemon cannot explain a prior wait.

## Reading a snapshot

Match `boot_s` (epoch seconds), host, launchd and daemon PIDs and start
ticks since boot. Host PIDs can differ from guest log PIDs. Each exact
`mediaplaybackd`, `mediaparserd`, `airplayd` and `clocksyncd` instance
gets its own row. WebKit names collide after Linux truncation.

| Field | Interpretation |
| --- | --- |
| `threads` | One group per observed thread. Running includes runnable. Other groups cover futex, epoll, sigsuspend, poll, timer, socket, disk, unknown (hidden/absent) and other (unrecognized). |
| `rchar`, `wchar`, `syscr`, `syscw` | Cumulative read/write bytes and calls |
| `read_bytes`, `write_bytes`, `cancelled_write_bytes` | Storage accounting. Caches, shared memory and other processes can differ from HTTP totals. |
| `missing`, `reused`, `exited` | No matching direct child, identity mismatch or dead child |
| `inaccessible` | Incomplete data. An unreadable child name prevents declaring a daemon missing. |

A single sample cannot establish deadlock. The snapshot exports fixed
names and groups, numeric identities, counters and status only. It
excludes raw wait channels, command lines, addresses, ports, inodes,
memory and media or packet contents.

### App downloads

Add `--client YouTube` or `--client Music` for a player fetching its
own data. Use a distinct exact name of 1–14 ASCII letters, digits,
dots, underscores or hyphens. This adds TCP details and UDP socket
count plus instantaneous queue memory (`udp_tx_bytes`, `udp_rx_bytes`).
Empty queues can mean packets were already consumed.

### AirPlay TCP queues

The command matches open sockets of each verified `airplayd` and
selected client against IPv4 and IPv6 TCP tables in its namespace.
Each socket appears once under its lowest `fd`. Descriptors can be
reused. `tcp=0` means no matches, `tcp=inaccessible` means unreadable
tables.

| Field | Meaning |
| --- | --- |
| `state` | Hex 01 established, 08 close-wait, 0A listening |
| `tx_bytes`, `rx_bytes` | Queues including unacknowledged sends. Listener receive count means pending connections. |
| `timer`, `expires_ticks` | 1 retransmit, 4 zero-window probe, time remaining in ticks |
| `retrans`, `probes` | Consecutive unrecovered timeouts and outstanding probes. Both can fall. |

Compare motion and stall snapshots. Persistent backlog with rising
retransmits suggests missing ACKs. A zero-window timer suggests receiver
backpressure. [The S24 Ultra run](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/media-waits.md#airplay-tcp-queues) stalled
after 127 writes with sink overflow and a 30 s `NetSocket_WriteV` timeout.

### Playback and clock thread stacks

1. Outside performance measurements, run `oneios-tool phone media-waits --stacks`
   for `mediaplaybackd` or `--clock-stacks` for `clocksyncd`. Client
   selection cannot redirect this request. The tool requires one live
   target with Linux SIGPWR caught, rechecks identity and signals once.
   This can interrupt waits.
2. `stacks=requested` confirms only dispatch. Follow the asynchronous
   dump with `oneios-tool phone log --follow`. Store it privately with
   `oneios-tool phone log --save out/private/playback.log`. It includes
   registers, addresses and thread IDs.
3. Match guest PID to the unified log. Symbolize with the running build's
   shared cache.

## Validation

On S24 Ultra Boot 45 [PR 275](https://github.com/akshaynexus/OneiOS/pull/275) collected counters and 12 playback,
10 parser and 20 AirPlay threads. In `tools/oneios-tool` run
`cargo test --locked --offline -p oneios-phone media_wait` for identity,
reuse, grouped waits, redaction, session change, mock signal and socket
fixtures. The original package suite passed 259 with four ignored.
