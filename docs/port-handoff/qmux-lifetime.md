# Native QMUX lifetime on the S24 Ultra

After the [PCI transport fix](https://github.com/akshaynexus/OneiOS/commit/22dd3c7f), the first [Boot 37 reset](baseband-transport.md#boot-37-and-the-first-reset)
preceded closes of interfaces 5 and 4. Both reopened. Within 34 ms of
link loss another private NAS exchange raised the link and delivered
12 platform callbacks. The [power-on path](https://github.com/akshaynexus/OneiOS/commit/111ff45b) shared guest QMUX1, so
closing it lost the [startup observation](https://github.com/akshaynexus/OneiOS/commit/7a08ffd5). Closing both dropped all
NAS watchers.

The [24B156 capture](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/qmux-lifetime.md) had one guest connection and online
request, 1,694 QMUX1 opens, 1,693 private NAS exchanges and 399 link
drops. QMUX1 kept reopening with QMUX2 open. Resets persisted another
62.08 s after the final drop. This explains amplification only.

## Power and channel ownership

In [PR 275](https://github.com/akshaynexus/OneiOS/pull/275) the [worker](https://github.com/akshaynexus/OneiOS/commit/88397026) owns [private NAS discovery](../../runtime/bridges/baseband/README.md) for the powered
session. Both OBB1 power directions use `try_set_native_power`. Queue
rejection returns `-EAGAIN` and preserves the reported preference.

- Release the temporary QMI client after startup. Only a fresh physical
  response establishes [host-managed firmware](../cellular.md#host-managed-modem-startup).
- A guest close releases its channel’s clients. Reopen with a clean channel
  and no new discovery. Explicit power off drops the watcher independently.
- Last guest disconnect or server shutdown stops the backend. Real NAS
  loss can still drop the link.

## Verification

From `runtime/` with the pinned virglrenderer checkout available, run
`cargo test --locked --offline -p xnuhost -p onebridges --lib baseband -- --test-threads=1`.
Regressions check link survival across both closes, DMS client 1 reuse
on reopen and power rejection by a stopped worker.

For an authorized [update](../build/v54.md#choose-the-component),
`xnuhost` contains the host bridge and `ikernel` the [PCI error callback fix](baseband-transport.md).
Within one online period expect one `native QMUX1 startup NAS serving`.
After `opens qmux1` require interface 4 guest TX, RX and `rx iface=4`
delivery. A close alone must cause neither `host state: link 0` nor
another `platform startup callbacks=12 late=0`. Count resets separately
and verify clean One UI return. [Bidirectional traffic](esim-settings.md)
leaves registration, calls and data service unverified.
