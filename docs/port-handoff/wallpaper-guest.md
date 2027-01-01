# Wallpaper gallery and guest IOSurface lifetime

Report 13 of [issue #326](https://github.com/akshaynexus/OneiOS/issues/326) (S24 Ultra, 0.1.92) recorded six heap purges
and 127 jetsam kills in about nine seconds. Available memory fell to
530,752 KiB of 11,350,576 KiB. Two Mercury clients completed GPU work
71 ms apart before jetsam killed PID 206. RunningBoard requested termination
of 207 and 208. The GPU host received SIGKILL. Its sender, abandoned
surface memory and cause of collapse remain unknown.

## Guest reclamation

- The one-second host sample drives `EVFILT_MEMORYSTATUS` transitions.
  Available memory below 16% warns and below 10% becomes critical. Recover
  at 13% and 19%. Ignore missing `MemAvailable`. The host test
  `pressure_edges_and_report_326_burst` replays eight readings with one
  critical edge and simulates earlier warning and recovery. Client response
  time remains unknown.
- Create, lookup and temporary holds share a reference count. A killed task
  once lost its local table while IPC released only Mach rights. Track
  mapping counts by task under the surface lock. Drain before task slot
  reuse and on exec, pin inherited mappings at fork and preserve other owners
  and rights. Final GPU teardown and RAM release run after unlocking.
- A reclaim can open shared GPU RAM in launchd. Spawned children drop the
  inherited cached descriptor before file actions reuse it. Each child maps
  via its own connection. The parent retains its descriptor.

## Lock-screen reclaim under pressure

S23 Ultra [#469](https://github.com/akshaynexus/OneiOS/issues/469) and [#470](https://github.com/akshaynexus/OneiOS/issues/470) share one 24C69 capture. Of 35 extension kills,
victims included WeatherPoster, WeatherFace, WeatherWidget and
WeatherAppIntents. Mercury submitted at 9173.257, died after wake at
9173.960, submitted under a new host PID at 9176.944 and died at 9194.650.
The trace lacks priority values.

Within each [reclaim tier](../../runtime/ikernel/PORTING.md#memory-pressure-after-a-restart),
use RunningBoard’s latest requested or assertion-driven band, then slot
order. Skip newly promoted or ineligible victims before signalling.
An idle widget precedes a foreground poster, which remains eligible as
a last resort. The host suite covers the ABI, permissions, promotion,
eight-victim batches, reaping, shared owners and slot reuse. Check
`ikernel: jetsam:` bands, poster PIDs and first-second scanout after wake
on device.

## S24 Ultra phone checks (24B156)

The [SM-S928B runs](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/wallpaper-guest.md#verification) separated four gallery failures.
None reproduced the reported kill burst.

| Symptom | Diagnosis and result |
| --- | --- |
| Astronomy and Weather offered Get | Restoring `.pruned` bundles alone left AegirProxyApp placeholders and failed LSApplicationRecord and PosterInstaller requests. A LaunchServices rescan found both under `/Applications`. The original gallery held 58 GPU imports (984.5 MiB). |
| Astronomy crashed | 26 AegirPoster breakpoints began with BGR10XRSRGB (555) rejection, then a `calliope_star_fsh` attachment rejection. Report 13 lacked this failure. Format translation opened the editor. The spawn descriptor fix reduced mapping failures from 277 to zero and cleared the breakpoints. |
| Missing tiles | With iOS stopped, renaming image-less descriptor snapshots to `.incomplete-326` preserved saved configurations. Gradient, Kaleidoscope, Pride, Unity and Weather rebuilt 49 composites. Of version 0 snapshots, 20 parked held only `Contents/Info.plist` and empty Resources. All 62 live held `Resources/Composite.atx`. Automatic repair has host coverage only, including mixed caches, unrelated providers and existing backups. |
| Emoji updater killed during reload | An uninstall request preceded Cocoa 4099. Moving download metadata failed and was reversed. Removing the duplicate AppPlaceholders entry and rescanning reduced downloads from seven to six, yielding 21 Emoji descriptors, 26 composites and GPU work. Migrating the other six passed the stopped-root check. The rescan reported `available=0 installed=8`. iOS rejected another offload with IXErrorDomain 22 before updater termination. |

The saved Earth Detail pair survived rescan and rendered on lock. Home
swipes delivered 119–121 frames per 1.00–1.01 s with some intervals above
12.5 ms. The location prompt dropped to 22 frames/s. Kaleidoscope, Pride,
Weather and Color rendered in the editor. Pride’s initially black featured
tile recovered. GPU records also included Unity2025Poster and Mercury.
Photo wallpapers, individual designs, sustained pacing and live weather
with Location Services remain unverified.

With the panel dimmed at 1 Hz, WeatherPoster produced about 30 GPU
completions/s. Producer pacing reduced this to 7–8 per 1.0–1.1 s and
restored 30–31/s on wake. Case temperatures reached 45 °C and 42 °C
respectively. Different durations and background loads limit comparison.
Completions count command buffers, independent of displayed frame rate.

### Gallery pressure checks

| Setup | Available memory | Peak case / SoC | Result |
| --- | --- | --- | --- |
| Notifications active | 5,435,368 → 3,951,808 KiB | 42.6 / 95.8 °C | Two Mercury clients. Stopped for cooling above the notification threshold. |
| Cold graphics caches | 5,459 → 3,160 MiB | 43.3 / 96.9 °C | Two clients after cooling. Rebuilt 5,469 KiB Turnip and 55,927 KiB Reims. Restored 10,092 and 79,659 KiB respectively. |
| Cold saved-pair previews | 5,648 → 4,262 → 4,957 MiB | 45.1 / 96.5 °C | Three clients completed within 109 ms. Earth Detail rendered after wake but both current previews stayed gray after unlock. |

Both cold runs returned to One UI with SELinux enforcing. The saved-pair
run restored all three caches and used updated iKernel and GPU host with
0.1.92 Reims guest and Vulkan libraries. Concurrent rendering reproduced
without jetsam or GPU host failure. Cache release under pressure remains open.

## Repeating the test

1. For an iKernel fix, build `oneios-tool build ikernel rust` and follow
   the [stopped-root update and rollback](../build/v54.md#update-a-stopped-native-v54-root).
2. For a separately approved cold preview test, park generated Mercury
   previews with `oneios-tool phone ikernel cold-mercury-cache` while iOS
   is stopped. Keep the on-device recovery directory intact.
3. On an authorized boot repeat Settings → Wallpaper → Add New Wallpaper
   with Astronomy or Weather. Compare available memory, poster restarts,
   jetsam and GPU host survival across entries, previews and dismissals.
4. After return or interrupted parking, run
   `oneios-tool phone ikernel cold-mercury-cache --restore` with iOS stopped
   and verify restoration.
