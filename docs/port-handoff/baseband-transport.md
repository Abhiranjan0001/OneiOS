# Native PCI transport on 24B156

In S24 Ultra [Boot 36](../cellular.md#host-managed-modem-startup), Android released its startup NAS client.
CommCenter opened QMUX1 2.87 s later and requested ResetModem after
another 8.16 s. No guest TX appeared.

`libPCITransport` maps bidirectional QMUX1/2 to interfaces 4/5.
`IOABPClass::open_nl` installs interest, opens the type-0 client and
calls selector 0. `pci::transport::th::init` starts each direction through
`bh::open`. `abpKernel::startChannelAsync` maps PCI 1/2 to ABP 0/1.
Only after both `bh::cmdCompletion` calls can notify and async reads run.
Both dispatch queue and run loop reach `IODispatchCalloutFromCFMessage`,
which ignored Mach ID 57. [The dispatcher fix](https://github.com/akshaynexus/OneiOS/commit/22dd3c7fc7a8868f788810f766ea2b560bca03e9) uses ID 53 with type 150.

## Boot 37 and the first reset

[Boot 37](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/baseband-transport.md#boot-37-and-the-first-reset) matched PCI control and
opened both channels. Aggregate counts reached 256 TX and 320 RX within
293 ms. After reading bootstage 3 the guest requested the first of
1,697 unsupported resets. Both closes and link down followed within 7 ms.
[Host close feedback](qmux-lifetime.md) amplified retries.

The guest also sent `0xe3ff8100` kind 0 on NAS transitions and to late
control listeners. `IOABPControlClass` treats kind as `abpErrorType`.
Variant 1 reaches `pci::event::Listener::notify` as
`kABPCompletionUnaligned`. The trace cannot establish which event
triggered the first reset. OBB1 now updates link and `bootstage`, retains
control subscriptions and power-acknowledged startup, and supplies no
synthetic ABP error.

## Interface contract

| Selector | 24B156 IOABP request | Async result after refcon and IOReturn |
| --- | --- | --- |
| 0, 1 | Sync open with one zero scalar, close without scalars | None |
| 2, 3 | Write, read. Two zero scalars and a structure for sync. Address and length for async. | One 64-bit byte count |
| 6, 7 | Async abort, start with one ABP direction scalar | No extra arguments |

[The bridge](../../runtime/ikernel/src/baseband.rs) takes MIG 2866 with
`[reserved, callback, refcon]`. In a simple message callback and refcon
start at 40 and 48, 32-bit result at 96, arguments at 100 without padding.
Lengths 100 and 108 determine command and single-count arity.

- One OBB1 open serves both directions. Start checks owner and running
  proxy without per-direction host acknowledgment. Abort on ABP 0
  completes pending reads with `kIOReturnAborted` and zero bytes first.
- A wake port without callback or short sync output (`kIOReturnNoSpace`)
  leaves the queued frame intact. Async overrun reports copied bytes.
  Oversized queue entries return `kIOReturnMessageTooLarge` (`0xe00002e1`).
- Image transfer (4), register reads (5), time sync (8), mapping (9–10)
  and time events (11–12) return unsupported without callback.

## Recheck

With a matching local cache and index, run
`oneios-tool sym find IOABPClass abpKernel 3pci9transport IODispatchCalloutFromCFMessage`.
For `sym dis` use [the unslid entry points](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/baseband-transport.md#recheck).
[Host tests](host-tests.md) cover early and late listeners, explicit
errors, read retry, overrun and cancellation through Mach copyout and
socket echo. See [Boot 38 replay](esim-settings.md#transport-evidence)
for subsequent device evidence.
