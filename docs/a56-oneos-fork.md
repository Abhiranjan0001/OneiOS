# Galaxy A56 integration with OneOS

[Issue #73](https://github.com/akshaynexus/OneiOS/issues/73) led to an A56 path in the
[OneOS app fork](https://github.com/akshaynexus/OneOS/tree/oneios).
The maintained app uses the [device manifest](../devices.json), shared
[session contract](../oneos/interface.md) and [runtime switch](../runtime/scripts/oneios_switch.sh).
[Musicalista/OneiOS-A56](https://github.com/Musicalista/OneiOS-A56) used a
standalone manager. Its scripts and assets are incompatible with this layout.

## Responsibilities

| Component | A56 behavior |
| --- | --- |
| App | Offers only hosted iOS 16.5 (`20F66`) with an experimental warning. The A-series has no official iKernel support. |
| Image preparation | Uses [Apple's pinned members](../profiles/ios-16.5-a56.toml) and a separate `24A446` kernelcache for local prelink. |
| Switch | Identifies `SM-A566*`, `a56x` and `s5e8855`. Treat a mismatched image as a reason to stop even if the script only warns. |
| Runtime and guest | Supply [frame, GPU and compatibility defaults](a56.md) through the host table, image configuration and build-specific arguments. |

A normal boot uses the installed image and engine. For an authorized component
update, [save and verify only the affected files](../CLAUDE.md#existing-phone-installations).
An older manager rejected a `20F66` kernel update because the kernel build
was `24A446`. A mismatch does not authorize replacing the image.

## Differences from the standalone fork

- The original switch forced 1080×2340 at 3× and 120 Hz, SHM, 2D, 4096 MiB
  RAM, simulated Wi-Fi, scheduling and governor settings. It also proposed
  extending return from 600 to 1800 s. These are not maintained A56 defaults.
- The fork compared a bootstrap archive hash and replaced its tools and scripts
  only outside a session. Build checks pinned the root script and rejected
  missing shebangs, BOMs and CRLF. Its archive layout is specific to that app.
- The fork resumed split downloads over HTTP Range or imported local parts,
  streamed them into a temporary image directory and wrote its own metadata.
  OneiOS does not distribute prebuilt Apple images, collections, signing keys,
  APKs from that fork or bootstrap binaries. Use the [staging contract](../oneos/staging.md).

The [original comparison](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/a56-oneos-fork.md) records the earlier proposal. See
[A56 results](a56.md#device-results) for the actual switch and guest failures.
