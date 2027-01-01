# Real local clocks on native iPhone

The [Boot 42 trace](airplay-ptp.md) showed LAN activation in 1.855 s followed by
nine failed clock-manager lookups. Both Mach clocks shared one port.
A reused boot ID and mismatched shared-page and sysctl epochs also
obscured log attribution.

## Clock sources

The [comm page](../../runtime/ikernel/src/commpage.rs) scales the ARM counter to 24 MHz. Before fork, select
the tightest counter bracket around a wall sample and initialize one
epoch and a new boot ID. Direct and kernel reads share this origin.
Separate Mach ports provide host real time for calendar reads and
elapsed ticks (125/3 ns each) for system time.

Absolute waits round the remaining interval up. Validate timer units
and deadlines before replacing a timer. Translate absolute wall deadlines
at registration ([XNU timer validation](https://github.com/apple-oss-distributions/xnu/blob/main/bsd/kern/kern_event.c#L1316-L1487)). The [local TimeSync provider](../../runtime/ikernel/src/iokit/time_sync.rs)
uses one counter for base and translation clocks. External sync is absent.
Unsupported network operations fail without claiming a grandmaster or peer lock.

## Native 24C69 clock daemon

After the [workloop correction](airplay-workloop.md), S24 Ultra still hit a CoreMedia
watchdog. Snapshots 18.8 s apart showed `FigBufferedAirPlayOutputCreate`
waiting for a synchronous reply, blocking the renderer’s routing queue.
Two processes showed this wait. The daemon had one parked worker and
a main thread waiting for service match before `com.apple.timesync.expositor`.

- Publish `IOTimeSyncDaemonService` and `IOTimeSyncgPTPManager` alongside
  the clock manager. Register processes and open local clock clients by
  registry ID. Forward scalar calls to the same Mach implementation.
  Retire connection-local handles on close or unregister.
- Count manager acquisition/release (5/6) per handle. Map/release both
  clocks (3/4) in one CoreAudio domain. Notification pairs are 6/7 for
  type 42 clocks and 0/1 for type 24 sync clients. Constant local rates
  and lock state produce no changes. There is no external domain or port.

The [device trace](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/boot42-clock.md#native-24c69-clock-daemon) matched all three
services within 7 ms and started XPC 33 ms after first match. Initial
subscription, acquisition and mapping failures cleared after the selector
fix. Only periodic gPTP interface statistics (9) remained unsupported.
The receiver started buffered audio about 330 ms after preroll. Safari
still decoded locally. Verify playback beyond the 100 s watchdog,
remote track changes and peer lock independently.

## Verification on the S24 Ultra

The [guest fixture](clockcheck.md) caught the shared-port defect. Boot 43
showed a unique session, epoch within launch and one media clock manager.
YouTube Music in Safari played locally. Between 910.3 and 990.3 s the
played counter advanced 3,838,016 frames, channels differed and no new
underruns, drops or sample slips appeared.
