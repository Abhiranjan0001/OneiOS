# REDMAGIC 11 Pro+ (NX809J)

[#642](https://github.com/akshaynexus/OneiOS/issues/642) reports Android 17, iOS 27.3 (`24C69`) and runtime 0.1.123
on the **automatic iKernel profile**. Home Screen, display, touch, SMS and
return to Android worked. The log confirms hardware Metal via Turnip Adreno 840.

## Profile and playback

The [named profile](../runtime/bridges/hw/host_device.rs) is host-tested only.
`host-device=auto` matches `NX809J` for both model and device, `canoe`, `SM8850`
and `QTI`. It requires iKernel takeover and hardware Metal and warns that takeover
is untested. Defaults include Treble bridges and haptics, fallback, 20 Hz sensors,
2048 MiB return reserve and 1216×2688 with automatic refresh (Android reported 144 Hz).

All four exclusive MMAP sessions stalled for 300 ms and recovered on the shared
mixer. `ONEIOS_AUDIO_MMAP=off` now starts there. `exclusive` restores the earlier
attempt. Verify `host: redmagic-11-pro-plus`, `gpu-host: hardware Metal ready`,
`sharing shared, mmap 0`, audible playback, touch and return.

## Cellular checks still open

- Pages stalled with `primary=cellular nameservers=0`. The [data fix](https://github.com/akshaynexus/OneiOS/commit/39d2a9517)
  requires matching hardware and `native-cellular=1`. Verify [packet data](cellular.md#native-packet-data-on-s25-ultra-and-s26-ultra),
  nonzero nameservers, page loads without Wi-Fi and Android data after return.
- Incoming calls failed and outgoing calls stayed on “Calling” without two-way
  audio. The [routing fix](https://github.com/akshaynexus/OneiOS/commit/813bc206a) uses Android audio policy without Samsung
  parameters. A stale VOICE client's list cannot replace a newer notification on
  that SIM. Host tests cover reply order and independent SIMs. Verify both call
  directions, two-way speech and a separate microphone recording.
