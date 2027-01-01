# Native Turnip compilation under memory pressure

A Galaxy S26 Ultra capture shows a global Linux OOM kill of
`ikernel-gpuhost` PID 13623 with custom Reims `34a1ebae`
(`libreims_vgpu.so` SHA-256 prefix `141f81781949`).
The [source comparison](gpu-patches.md#original-source-pins) used
[Reims abc5591](https://github.com/steelbrain/reims-vgpu/commit/abc5591f05303feed659d4236edfdef15c03aec7) and [metal2vulkan ea3ae5c](https://github.com/steelbrain/metal2vulkan/commit/ea3ae5c095719234b213ec521b67e16b5dffc6d5). Neither establishes the
same driver or ABI for another fork.

## Memory evidence

Keep these `/proc/uptime` samples (KiB) separate from xnuhost and kernel time.

| Uptime (s) | GPU host RssAnon | GPU host VmRSS | System MemAvailable |
| ---: | ---: | ---: | ---: |
| 359470.15 | 161,408 | 389,532 | 6,552,004 |
| 359471.62 | 576,904 | 867,540 | 5,906,504 |
| 359473.25 | 2,544,076 | 2,834,632 | 3,755,828 |
| 359475.08 | 4,685,760 | 4,965,952 | 1,728,832 |
| 359487.93 | 6,396,640 | 6,630,132 | 382,404 |

- Between samples one and four TIDs 13671–13674 added 508,229, 611,169,
  47,540 and 613,629 minor faults respectively. Startup order and
  `reims-vgpu.grap` suggest compiler workers. Other threads share that
  prefix. Faults include reused pages. No stacks or pipeline IDs identify
  individual allocations.
- Last complete `smaps` walk showed 4,290,884 KiB Scudo primary and
  636,712 KiB secondary anonymous memory. Walks followed status while
  allocation continued. The last walk failed. VmSwap stayed zero. Both
  kernel DMA-BUF reports showed 49 buffers totaling 356,128 KiB.
- At 282389.686 the CPU sensor reached 105.2 °C, case 39.9 °C and battery
  34.3 °C with trapping pressure. At 282406.291 an audio allocation
  triggered the host kill (6,426,932 KiB anonymous). The subsequent
  `vkCreateGraphicsPipelines` signal 11 at 282407.089 and peer closure
  at 282408.173 cannot establish a driver fault as the trigger.

| Other captures | Sequence and limits |
|---|---|
| 0.1.87, unidentified GPU | Shedding +66 s, pipeline signal 11 +119 s, host signal 9 +125 s. No Turnip A840 marker. |
| 0.1.86–0.1.88 | Four sessions with 3–4 pipeline failures near +75–80 s, `mprotect failed on atexit array: Out of memory`, signal 9 and exit 4. Two normal exits at 536 and 517 s. [Reconnect behavior](gpu-host-reconnect.md). |
| S25 Ultra 0.1.90, [Issue #314](https://github.com/akshaynexus/OneiOS/issues/314) | First frame ~9 s. 218 sheds from +32 s, 427 MiB available, busy graphics thread in mmap and active swap daemon. Signal 9 +87 s, then BackBoard failure. Return log had an earlier OOM kill only. |
| S24 Ultra 0.1.89 | First frame 9.8 s. 104 sheds from +160 s, 517 MiB available, signal 9 +171 s. Earlier `/data` preflight failures under 2 GiB were storage limits. |

Both Ultra sessions exited 4 without identifying the signal sender.

## Concurrent render work

Each Reims `CompilePool` requests two to four workers. [iDroid's Reims patch 0017](https://github.com/tiann/iDroid/blob/3bf37771725bf09e4e95c1e4a2e5e5575ac6e889/gpu/patches/reims-vgpu/0017-No-process-s-compiles-take-the-pool-s-last-thread.patch)
lets one context occupy three of four, reserving the last for others.
Libraries take priority because pipelines can depend on them.

`GraphicsControl::settle` posts Metal reflection before `store_made` checks
the ticket and calls `RtRenderPipeline::finish` on that worker. A new
request can overlap `RenderPipelineState::finish_pipeline` in the host.
The separate `reims-vgpu-compile` limit covers oversized compute only.

`KernelMap::keep_render` shares content keys. `Main::make_ahead` suppresses
duplicate variants. Distinct variants and first-draw compilation outside
the pool can overlap. This explains a possible spike without attributing
it to an app or shader.

## Pressure checks

1. [Overlay 0017](https://github.com/akshaynexus/OneiOS/pull/304) deferred overlapping speculative render finishes.
   [Reims overlay 0018](../../runtime/ikernel-gpuhost/patches/reims-vgpu/0018-android-reclaim-unused-turnip-heap-after-heavy-compiles.patch) extended reclamation from Adreno 840
   `0x44050a31`/`0x44050a21` to Android `MESA_TURNIP` and permits a retry
   after optional trim-thread refusal. See the separate [GPU client worker fix](https://github.com/akshaynexus/OneiOS/pull/303).
2. Estimate private footprint as resident minus shared `/proc/self/statm`
   pages. At ≥1 GiB use the smaller of MemAvailable and applicable cgroup
   v2 headroom. Request `mallopt(M_PURGE, 0)` only when headroom is at
   most that footprint. Missing data skips purge. Only the final two
   samples would qualify after a heavy completion.
3. [Reims overlay 0019](../../runtime/ikernel-gpuhost/patches/reims-vgpu/0019-android-check-turnip-pressure-during-compilation.patch) checks even the first speculative finish. Share a
   100 ms sample. Defer when the footprint test fires or available
   headroom falls below 12% of physical memory. The latter alone cannot
   purge. Missing headroom allows compilation. Required first draws can
   pay the deferred cost. Keep all workers.
4. A ≥250 ms completion triggers trim. Also sample every 250 ms while
   compiling and once after a burst. Block without a timer when idle.
   Coalesce for 1 s after a purge. Workers never wait for purge, though
   Bionic can contend. Live allocations cannot be trimmed. See
   [IR3 expansion](turnip-loop-expansion.md) and [scratch](turnip-scratch.md).

## Host checks

```sh
oneios-tool build ikernel gpuhost gpu --gpu-parts lib,driver --out out/s26-gpu
(cd runtime/ikernel-gpuhost && cargo test --locked --offline --workspace)
(cd tools/oneios-tool && cargo test --locked --offline -p oneios-tool --bin oneios-tool build_ikernel_gpu::tests)
```

The single speculative finish test reproduced the pre-0019 failure.
[Checks](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/s26-compile.md#host-checks-and-validation) covered phone readings,
active jobs, short bursts, idle disarming and worker failure. Android
library and driver exports matched.

## S24 Ultra evidence on 24B156

December 14–15 runs had different loads and starting temperatures.
All showed hardware double-tap wake and real content. Times start at the
first timestamped line. The combined 0.1.88 run used `f42c0444` with
rebuilt host, helper and library.

| Session | First frame | Logged seconds | Best 10 s flips | First 30 s case / SoC |
| --- | ---: | ---: | ---: | ---: |
| 0.1.83 baseline | 11.26 s | 13,516 | 1,201 | 39.0 / 93.9 °C |
| 0.1.88 with broader reclaim only | 12.29 s | 484 | 1,201 | 44.6 / 95.0 °C |
| Combined GPU build | 12.74 s | 154 | 1,188 | 30.6 / 91.1 °C |

The combined run logged `Turnip active, Android heap reclaim under memory pressure`.
Complete scanout windows at 120 Hz yielded these counters.

| Drag | Frames / seconds | FPS | Notes |
|---|---|---:|---|
| 20 s | 1,594 / 18.64 | 85.52 | Two presents >50 ms |
| 26 s | 2,500 / 24.16 | 103.48 | No drops or release waits in any drag |
| 20 s after lock/wake | 1,883 / 18.11 | 103.98 | Physical panel FPS unmeasured |

Host RSS was 467.2, 460.4 and 470.6 MiB, peak 30 s case sample 39.5 °C.
No purge. Exit 0 restored enforcing One UI.

A separate 115 s run on 0.1.88 changed only helper, library and driver
(Mesa 0008, Reims 0019), before the [boost changes](ikernel-power.md).
Direct 1440×3120 frame at +13.9 s from session ABI. The 20 s unlocked
bench sent 2,400 moves. Fifteen windows delivered 1,504 scanouts in
16.05 s (93.71 FPS, lowest 3.96), zero drops, release waits or distinct
50 ms warnings. RSS 390.7 MiB, anonymous 169.0 MiB, available 5,915 MiB.
Case readings 26.2, 32.2 and 34.9 °C. No shedding or purge. Exit 0
restored enforcing One UI. All 127 restored sums matched, including 121
runtime files. Only staging time changed. This handset did not reproduce
the pressure or the 171 s failure window.

## Reproduction on the affected device

Back up the existing runtime before authorized deployment. Under
`out/s26-gpu/` match `bin/ikernel-gpuhost`, `gpu/bin/reims-vgpu-compile`,
`gpu/lib/libreims_vgpu.so` and `gpu/driver/libvulkan_freedreno.so`.

1. Verify the Turnip activation line. Other drivers keep their own policy.
2. Repeat the cold workload past the original failure with comparable
   temperature and memory. Compare RSS, RssAnon, Scudo, faults,
   MemAvailable and temperatures. `heap trimmed on compile pressure check`
   and `heap-trim-returned-kib` can report zero reclaimed.
3. Verify continuous display and safe return. Check both driver faults and
   kernel OOM records. Restore the matched backup after comparison.
   To reproduce 0.1.90 behavior at the original pin, rebuild library and
   compiler through Reims 0018 and driver through Mesa 0007 together.
