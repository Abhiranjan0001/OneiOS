# Galaxy S24 Ultra performance validation

Use this procedure to compare hosted XNU on **the same SM-S928B or SM-S928U**.
Measure Android presentation, input latency and heat together. The two captures below
differ in phone, power source, runtime, resolution and display path.

## Evidence and scope

| Capture | Display and load | Observations |
|---|---|---|
| [SM-S928U #172](https://github.com/akshaynexus/OneiOS/issues/172), OneOS 0.5.146, runtime 0.1.68, charging | SHM 1080×2340 at 120 Hz | Case peak 51.7 °C. The helper spent 3.8 ms per source read in a static window with 272 received frames and no posts. |
| SM-S928B, runtime 0.1.69, discharging | DRM 1440×3120 at 120 Hz | SoC 97.3 °C, case 53.2 °C, near-full host CPU use and up to 194 trims/min. Peak 101.8 presentations/s over about 10 s. |

Two active SM-S928U windows reached 42.9 and 46.1 guest frames/s. Host load reached
716% across eight cores, including 326% for `xnuhost`. SoC, case and battery measured
94.6, 50.9 and 43.0 °C. The GPU already ran at its top level for every counted
render frame. Android 17 rejected the native mode request. Check `control/display.log`
for the actual mode after the [array overload and layer geometry fix](https://github.com/akshaynexus/OneiOS/commit/b28a3080664382dfda7ef4e4cced0f7cea7a06a0).

[PR #173](https://github.com/akshaynexus/OneiOS/pull/173) passed host checks and a synthetic display comparison.
Neither capture measures that change. See the [original evidence](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/s24-ultra-performance-validation.md#L8-L61)
and [24B156 pacing measurements](gpu-pacing.md#s24-ultra-frame-pacing-during-the-24b156-upgrade-2026-12-04).

## Current controls

The [SM-S928 profile](../runtime/bridges/hw/host_device.rs) requests takeover,
`gpu-level=hold`, `gpu-anim-hold-ms=1200` and `cpu-ui-hold-ms=250`. Active work
can use 1000 MHz Adreno clocks and full CPU clocks. Idle releases GPU control to
KGSL and lets the work-based CPU clamp fall to zero. Boots 15k/15l settled at
30.2 °C case with 3.8–4.3 ms GPU frames. Boot 15k recorded 5.1 million user TLB
fills in 30 s at `fault-around=0`. The profile uses `oneios-fault-around=8`.

- The 50 °C case safeguard uses `thermal-cap-uclamp-max=640` and a 30 s dwell.
  Preserve the 55 °C battery return and latched 60% or stricter ceiling.
- Supported DRM takeover uses `gpu-kgsl-ui-rb=1` and parallel CPU display
  copies with `display-ack=send`. GPU rendering is independent. Experimental
  `display-drm-gpu-blit=1` delays ACK even on CPU fallback. Explicit settings win.
- Both models received excess motion samples. Compare actual input and guest
  delivery against the 20 Hz request. `s24-motion-coalesce=0` restores per-event delivery.
- OneOS **Switches → Display** applies choices next session. Compare balanced
  at 120 Hz to native at 120 Hz to isolate pixel count. Compare balanced at
  60 and 120 Hz separately. Record the resulting guest dimensions.

## Run the comparison

Use authorized hardware with a verified return path. Keep the installed image,
Data, engine, guest plug-ins and configuration fixed for runtime comparisons.
Save the original configuration and a verified rollback copy before any separate
update. Stop and return to One UI immediately on heat or safety warnings.

1. Record app, runtime, firmware, panel and guest modes, brightness, ambient,
   starting temperatures and charging state. Test unplugged. Match the same SoC
   zones in One UI and iOS. Log case and battery separately.
2. Repeat cold start, idle Home Screen, first input after wake, swipes, rotation,
   Safari scrolling and the same YouTube Music track with screen on and off.
   Verify normal in-place return. Start at 60 Hz if necessary.
3. For matched scroll windows with Perfetto available, use
   `oneios-tool phone cpu --trace 30 --out out/s24-scroll.pftrace`.
   Compare CPU-seconds/action, vCPU traps, migrations, wake-to-run p95/p99,
   first touch, frame p95, drops, GPU wait, energy and audio underruns.
4. Count KMS retirements on DRM or confirmed compositor presentations on SHM.
   Exclude guest flushes and idle frames. Compare `display: DRM stages` mailbox,
   writer/buffer wait, copy and preparation times against actual retirement.
5. Before tagging a default change, compare `frame:`, `touch:` and `thermal:` on
   both models. Report regressions, unchanged results and stopped runs explicitly.

### Medium-use acceptance target

At native 1440×3120 DRM and 120 Hz, the goal is **30–40 °C SoC** with at least
**100 presentations/s** during active scrolling after warm-up. Keep all thermal
limits intact. A 33 °C spot reading provides no matched baseline.

Use the steady portion of a supervised 15-minute run only while comfortable.
Report median, p95, sampled maximum and interval. The 30 s load log misses short
spikes. Include the best and worst fully active 10 s rolling windows and p99
inter-present gaps (goal ≤16.7 ms). Record if One UI exceeds 40 °C under matched load.

## Memory rollback and scope

With fresh low-stall PSI and sufficient reserve, [task reclaim](../runtime/xnuhost/src/task.rs)
favors larger page tables and longer idle times. It skips `VmPTE` ≤64 KiB and
stops starting orders after 12 orders, 32 MiB or 150 ms. An in-flight order can
finish later. Severe pressure, swap-in, stalls or stale samples allow unpaced
reclaim. `ONEIOS_TRIM_PACING=0` restores that policy while keeping trim and
locked RAM. Compare unmaps, PTE bytes, pressure, sampled faults and jetsam.
Linux cache refaults and guest faults have different meanings. Timing alone
cannot attribute a fault to trim.

For [metal2vulkan-rt](../userland/metal/rt/RtSwitches.inc) only, check
`OneiOS rt switches` and the `GM` census after swipes and app switches.
These host-tested limits bound reusable caches. Live IOSurfaces can exceed them.

| Process | Idle pool (MiB) | Turnip freed-buffer cache (MiB) |
|---|---:|---:|
| backboardd | 96 | 48/12 |
| SpringBoard | 32 | — |
| Wallpaper and poster | 4 | 8/4 |
| WebKit.GPU | 48 | 32/8 |

The wallpaper gallery previously spiked across processes. Verify allocation
churn and frame tails together before tightening these limits.

## Display scope

- SHM reads source rows because superseded frames can hide damage. Identical
  rows skip tile hashing after a full baseline. Compare submitted damage to
  actual copies on SHM and DRM, especially after missed frames or rotation.
  AHB skips unsignaled slots and retains the bounded window-buffer fallback.
- [Display links](../userland/metal/DisplayLinks.inc) match AnimationKit class
  hierarchies. SpringBoard's `interactive fallback` targets unclassified interactive
  ranges below 120 Hz and numeric 40–119 fps. Idle `10..120/10` and `15..120/15`,
  fixed low rates and known non-manager targets keep their rates. Confirm the
  log and actual presentations together.
- DRM shares immutable segment metadata. Only packed, full-width 8-bit fallback
  rows use one bulk copy. Check overflow, completion, unref, delayed releases,
  HDR and both split-plane formats before considering direct import.
- PCM skips inactive buffers and copies whole stereo frames into aligned host
  storage. Check partial frames, completion and late periods. The [implementation
  notes](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/s24-ultra-performance-validation.md#L119-L171) also cover MTU-sized TX scratch, jumbo filtering and
  per-vCPU spin timing. Separate tests are needed for SSC batching, the same-vCPU
  IPC prototype, [AirPlay](../runtime/bridges/encoder/README.md) and the SM-S928U camera.
