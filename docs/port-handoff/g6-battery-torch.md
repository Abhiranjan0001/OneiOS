# Native battery and torch

## Battery

[battery.rs](../../runtime/ikernel/src/battery.rs) shares the first reading across
forks, waits up to two seconds, estimates full charge and notifies IOKit listeners.
The `IDBT` transport includes a 36-byte report. The packed interest body is 84 bytes.
[IOKit](g6.md) calls `battery::current` for registry properties and
`battery::add_interest` for registrations. IPC manages notifier lifetime.

## Torch

[torch.rs](../../runtime/ikernel/src/torch.rs) serves `/dev/idroid-torch`. One-way
opens use packet-mode pipes. Duplex opens use a credential-checked sequenced-packet
socket. Readers receive initial status, then `eventfd` wakeups. The host exchanges
12-byte `IDTR` requests and 16-byte `IDTS` statuses, with separate command and
status generations and explicit disconnect handling.

[BSD](g1.md) checks inherited writable handles and rejects unsafe descriptor
transfers. Fork cleanup preserves handle identity. Process exit, reaping and
[host-link](g5.md) owner death release the controller.

The [Linux harness](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/g6-battery-torch.md) covered charge estimation, notifications, all
open modes, disconnect, close and inheritance. It used an IPC double and native
pthreads. Hardware behavior needs separate evidence.
