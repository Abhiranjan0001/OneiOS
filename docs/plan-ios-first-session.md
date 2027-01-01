# Android service costs during an iOS session

Use this guide to compare saved process reports and interpret the
[November 2026 S24 Ultra measurements](#s24-ultra-measurements).
For a boot, follow [the installed-system procedure](build/phone.md#boot-an-installed-system).
For failures, use [session health](booter-takeover.md) and
[return checks](../oneos/recovery.md#return-gates).

The [original design](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/plan-ios-first-session.md)
asked how much CPU, RAM and display time iOS could recover by stopping
Android services. The implementation keeps the stock Linux kernel,
security protections, recovery processes and vendor services needed by
the guest. The initial estimates predate DRM presentation.
Stage numbers match references in the switch and runtime sources.

## Safety boundaries

- Leave TrustZone, Knox, verified boot, the bootloader, hypervisor,
  SELinux mode and stock kernel intact. Use only operations authorized
  for root on the running system.
- Require the watcher, independent key readers and `oneios_session`
  wakelock before stopping the framework. Never grab side keys. Only hosted XNU's
  [exclusive touch path](booter-takeover.md#services-and-touch) may grab
  an eligible `sec_touchscreen`. [Native input](../runtime/xnuhost/src/ikernel_host/touch.rs)
  never grabs evdev nodes.
- **At 55 °C battery temperature or above, every Android takeover must
  request return and hold a 60% or stricter CPU ceiling until return.**
  The battery limits begin at 80% at 50 °C and 60% at 52 °C. Case and
  SoC policies can reduce clocks independently. Check
  [clock policy and restoration](hardware-power.md#takeover-clock-and-return-policy).
- Preserve return headroom and locked hosted RAM. Native iKernel uses
  Linux allocations with a separate return reserve. Keep helpers inside
  their namespace and cgroup. Only the external recovery path may reboot
  Android after a failed check.

<a id="1-the-inventory-what-of-android-still-runs-in-a-session"></a>
## The inventory

Both hosted XNU and iKernel stop the Android framework, including
zygote, system_server and apps. [Session mode](../oneos/startup.md#session-mode-and-takeover)
controls further stops and display ownership. Native iKernel requires
takeover with DRM. [Gunyah](gunyah.md) has a separate lifecycle.

| Component | Dependency during a session |
| --- | --- |
| `init`, `ueventd`, service managers, `logd`, `lmkd`, `adbd`, KernelSU and crash reporting | Preserve supervision, Binder lookups, authorized debugging and recovery. Keep the switch, watchdog, USB and return watchers independent of the guest. |
| `vold`, `keystore2`, KeyMint, Gatekeeper, Weaver, QSEE, VaultKeeper and Samsung TEE daemons | Preserve Android data and keys. Gate A checks original process identities. Never stop these services. |
| Thermal, health, charging and modem services | Keep hardware protections and radio state. Direct sysfs readings cannot replace thermal or charger policy. |
| SurfaceFlinger, composer, `oneios-display` | Shared-memory display uses all three. DRM needs exclusive panel ownership and omits the helper. |
| `audioserver` and the audio HAL | AAudio depends on them. Qualcomm AudioReach uses PAL and AGM to configure the ADSP graph, calibration and amplifier protection. Raw ALSA PCM lacks a safe route. See [audio routing](hardware-audio.md#android-output-and-safe-return). |
| Gralloc, camera provider and Codec2 HAL | Keep buffer allocation, ISP tuning, 3A and codec firmware access. The in-session camera can use the provider after `cameraserver` stops. |
| Vendor Wi-Fi, supplicant and Bluetooth HAL | Retain chip startup, WPA handshakes, Bluetooth firmware and UART ownership. Direct scans and frame I/O do not cover association. See [Wi-Fi](hardware-wifi.md). |
| Input, sensors, backlight, vibrator and GPU | Paths vary by device and engine. Inspect the [selected backend](hardware.md) before attributing a cost to a HAL. A direct kernel path alone never justifies a service stop. |

<a id="6-stage-1-as-built-oneios-tool-phone-procs"></a>
<a id="13-what-the-parent-has-to-measure-read-only"></a>
## Stage 1. Compare process reports

Start with existing captures. [`phone procs`](../tools/oneios-tool/crates/oneios-phone/src/procs.rs)
reads `--from` files locally without ADB. Run these examples from the
private directory containing the corresponding raw captures.

```sh
oneios-tool phone procs --from procs-oneui.raw --sort mem
oneios-tool phone procs --from procs-session-idle.raw --sort mem
oneios-tool phone procs --from procs-session-busy.raw --sort cpu
```

For an authorized device comparison, use a rooted phone with ADB, the
matching CLI and a fresh private output directory on the host. Run
each command only in the indicated state. The commands read the phone
and write host files. They do not start a session. Raw captures can
include the device serial, process arguments and service names. Keep
them private and redact any excerpts.

```sh
# One UI idle
oneios-tool phone procs --seconds 30 --raw > procs-oneui.raw
# Two minutes after session readiness, Home Screen idle
oneios-tool phone procs --seconds 30 --raw > procs-session-idle.raw
# Same session, scrolling and typing
oneios-tool phone procs --seconds 30 --raw > procs-session-busy.raw
```

1. Match device, engine, profile, build, display path and workload.
   Check the raw `@end` marker and the session PID. Without a second
   snapshot (`--seconds 0`), CPU values are unavailable. The default
   interval is five seconds.
2. Compare `Android and the vendor`, the session, watchers, ADB and
   kernel threads separately. 100% represents one CPU. Process CPU uses
   its own user and system ticks. Watcher and ADB groups also count
   commands reaped by their shell processes. Check the host total
   against `thermal: 30 s: host CPU`. Use `--kernel` for all kernel
   threads or `--top N` to limit Android rows.
3. Memory order uses `RssAnon + VmSwap`. Summing RSS double-counts
   shared pages. About one third of swapped bytes was a rough zram
   estimate. Measure `MemAvailable` before and after a stop to assess
   actual savings. Include the display helper under the session group.
4. Use `init.svc_debug_pid.NAME` and `NAME+` for a service and its
   descendants. Treat `role` as a hint. A dash means unclassified.
   Investigate unexplained processes over 20 MiB anonymous RAM or
   0.5% CPU and repeated restarts before proposing a change.

The collector reads named `/proc` files, `ps`, init properties and the
session/display PID files. It avoids `smaps` walks that stall mapping
under the process lock. When `ps` omits arguments, names can truncate to
15 characters. [Parser tests](../tools/oneios-tool/crates/oneios-phone/src/procs.rs)
and [stand-in checks](../tools/oneios-tool/tests/phone/procs.sh) cover the
report format. Verify service identity and costs on the actual ROM.

<a id="4-the-way-back"></a>
## The way back

[The switch](../runtime/scripts/oneios_switch.sh) incorporates the
reversible parts of [YMGPwcca's S26 work](s26.md). It keeps in-place
return and model-specific watchdog handling. Never lower OOM scores.
The return rules in section 4 of the proposal govern stages 2a and 2b.

1. Only the switch stops Android services for a session. No guest
   process may signal unrelated host processes or make persistent
   Android service changes.
2. Stage 2b uses zygote's restart list. Defaults select `cameraserver`,
   `mediaextractor`, `media.tuner`, `perfmond` and `wificond`.
   `mediametrics` stays up because AMediaCodec can block in
   libmediametrics. Keep `netd` and `media` until joins and encoding
   work without them. DRM adds SurfaceFlinger and the detected composer
   separately, even with `takeover-stops=none`.
3. Skip missing init definitions, `critical` services and services
   that are not `running`. Record each name in `control/base/stopped`
   **before** `ctl.stop`. Compare `Android takeover: stopped` with
   skips and any services still running after five seconds.
4. Stage 2a keeps the zygotes, boot animation and recorded names from
   `TAKEOVER_STOPPABLE` down. [Property waits](../runtime/xnuhost/src/propwait.rs)
   replaced 15 `getprop` launches per second. The 60-second wait wakes
   on changes, rechecking 0.2 s after a stop. Older runtimes and
   errors fall back to one check per second. See `control/stop-loop.log`.
5. [Return](../runtime/scripts/oneios_return.sh) restores the restart
   list and checks the recorded services before zygote. A stopped `netd`
   needs a direct start because `onrestart` does not run. Failure to
   restore a required service within ten seconds triggers failsafe.
   Confirm `Android takeover: its stops run again` when applicable.
6. Extending the list requires checking init dependencies, `critical`,
   `oneshot` and `onrestart`. The original criterion for an additional
   service was three successful restarts beside One UI before any
   session trial. Freezing a Binder service can block its callers.
   Neither a low CPU reading nor a successful process restart alone
   proves the HAL, its clients and recovery still work.

For hosted XNU or iKernel, hold **both volume keys for three seconds**
or use `oneios-tool phone return`. Confirm `One UI restored in place`
in a fresh return log, matching boot ID and responsive Android. If a
gate fails, preserve the outcome and logs. Follow [recovery](../oneos/recovery.md)
before further action. Never infer permission to restore, wipe or change
engines.

## Display and RAM decisions

- **Stage 3a.** [DRM inventory](../runtime/display/src/drm_probe.rs)
  inspects modes, planes, properties and atomic support without taking
  master. It cannot establish that a modeset or visible presentation
  will succeed.
- **Stages 3b–3d.** The first takeover boots showed a black panel.
  Double buffering with flip events addressed the initial path. The
  [KMS implementation](booter-devices.md#direct-drm-presentation) now
  supports atomic modesets, split planes, fences and recovery. On the
  S24 Ultra, check 1440×3120 at 120 Hz, confirmed flips, wake brightness,
  touch and the return of the composer and SurfaceFlinger. Distinguish
  [hosted copies](booter-devices.md#copies-and-damage) from
  [native DMA-BUF scanout](native-supervision.md#zero-copy-dma-buf-kms-scanout).
  An early proposal to import an 18 MB guest surface as a single udmabuf
  depended on SDE IOMMU support and the 1,024-run limit.
- **Stage 4.** Takeover stops services and normally reclaims caches
  before hosted RAM sizing. Compare `memory: the host at the start`,
  `ram=auto`, lock results and lowest `MemAvailable`. Compaction cannot
  recover live zram pages. Restore saved swappiness on return. Use
  [current RAM sizing](booter-machine.md#size-the-window), including
  the S24 Ultra's 2,048 MiB reserve. Keep the return margin even if the
  guest requests more RAM.

## S24 Ultra measurements

These historical hosted sessions predate current settings. They measured
shared costs across the host. They cannot isolate the gain from stopping
one service or predict native iKernel behavior.

| Sample | Observation | Interpretation |
| --- | --- | --- |
| [12 and 22 November](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/plan-ios-first-session.md#12-what-the-session-logs-show-f) | The earlier survey counted 3,139 threads. Six minutes of use on the 22nd showed 278–375% of 800% host CPU and 217–343% guest CPU. IRQ work alone used 9–15%. | The paired gap of 30–60% of a core includes host threads, kernel, display and all Android daemons. Attributing the entire gap to Android overstates savings. |
| 22 November RAM | 11,084 MiB total, 8,618 available, 549 swapped, 5,632 for the guest. After six minutes 1,763 MiB remained available and tables used 433 MiB. | 2,466 MiB was unavailable at entry. Other growth was about 790 MiB, including kernel, KGSL and helpers. |
| [Shared-memory display](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/plan-ios-first-session.md#21-display-drmkms-with-surfaceflinger-and-the-composer-stopped) | Buffer wait averaged 11.3 ms and peaked at 19.2 ms. Motion copied 24–43% of rows. | Avoiding the wait and the next latch suggested one to two frames at 120 Hz. This was an estimate. |
| [23 November hosted sessions](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/plan-ios-first-session.md#5b-stages-2a-2b-and-4-as-built-takeover-stages-2026-11-23-host-tested-not-run-on-a-phone) | Host 640–735%, xnuhost 260–430%, SoC 92–95 °C, case 44–50.1 °C, cell up to 43.6 °C. A report counted 150 Android/vendor processes and about 740 MiB swapped. | Session s2023 assigned 4,608 MiB from 8,499 available. The low was 2,257 MiB. No saved per-service breakdown accompanied that report. |

Two 5,632 MiB sessions showed heavy host swap-in at 1,077–1,265 MiB
available and little from 1,503 MiB. The resulting 1,536 MiB reserve and
separate task allowance replaced a model that estimated page-table
cost from guest RAM size alone.
See [measured pressure](booter-machine.md#evidence-behind-the-defaults)
and [the 10 GB feasibility calculation](booter-takeover.md#hosted-memory-evidence).
The 16 November kill remains unattributed without evidence distinguishing
`lmkd` from kernel OOM.

For a new regression, establish which daemon spins or blocks without
system_server and what each stop actually frees. Correlate matched
captures with Wi-Fi association, audio, photo encoding, display and
recovery records. A host test establishes parsing or policy behavior.
Only device evidence can confirm those dependencies on a particular ROM.
