# Native iKernel GPU memory pressure on Android Turnip

## Phone evidence before the change

The supplied S26 Ultra capture shows a global Linux OOM kill of
`ikernel-gpuhost` (PID 13623). The session used a custom Reims build
(reported revision `34a1ebae`, `libreims_vgpu.so` SHA-256 prefix
`141f81781949`). The source trace below follows
[OneiOS's pinned GPU sources](gpu-patches.md), including
[Reims abc5591](https://github.com/steelbrain/reims-vgpu/commit/abc5591f05303feed659d4236edfdef15c03aec7)
and [metal2vulkan ea3ae5c](https://github.com/steelbrain/metal2vulkan/commit/ea3ae5c095719234b213ec521b67e16b5dffc6d5).
The captured library's precise source changes are unverified.

The memory monitor records `/proc/uptime`. Keep this clock separate from
the timestamps in `xnuhost.log` and `kmsg.log`. All sizes below are KiB.

| Uptime (s) | GPU host RssAnon | GPU host VmRSS | System MemAvailable |
| ---: | ---: | ---: | ---: |
| 359470.15 | 161,408 | 389,532 | 6,552,004 |
| 359471.62 | 576,904 | 867,540 | 5,906,504 |
| 359473.25 | 2,544,076 | 2,834,632 | 3,755,828 |
| 359475.08 | 4,685,760 | 4,965,952 | 1,728,832 |
| 359487.93 | 6,396,640 | 6,630,132 | 382,404 |

* Between the first and fourth samples, the minor fault counters of TIDs
  13671, 13672 and 13674 grew by 508,229, 611,169 and 613,629. The fourth
  adjacent thread, 13673, added 47,540. All four appeared at device startup.
  Their truncated Linux name `reims-vgpu.grap`, creation order and activity
  fit the compile pool. Other Reims graphics threads share that prefix.
  The capture has no per-thread stacks or pipeline IDs. Faults can include
  reused pages, so the counts cannot establish each job's resident size.
* The last complete `smaps` walk counted 4,290,884 KiB anonymous in
  `[anon:scudo:primary]` and 636,712 KiB in `[anon:scudo:secondary]`.
  The monitor reads these mappings after the status sample while allocations
  continue. The last walk failed. GPU host `VmSwap` stayed at zero.
  The kernel's two DMA-BUF reports at 282394.428 and 282404.536 both counted
  49 buffers totaling 356,128 KiB for the host.
* At 282389.686 xnuhost reported 105.2 °C on a CPU sensor, case 39.9 °C
  and battery 34.3 °C. The runtime reported trapping thermal pressure.
* At 282406.291 the kernel reported `Out of memory: Killed process 13623
  (ikernel-gpuhost)` with `anon-rss:6426932kB`. The audio process made the
  allocation that triggered the OOM killer. The host log recorded
  `the driver ended vkCreateGraphicsPipelines with signal 11` at 282407.089
  and `scanout: connection ended (peer closed)` at 282408.173. That sequence
  cannot establish a driver fault as the initial trigger.

## Where pipeline creation runs

Reims creates one `CompilePool` per graphics device. The pool requests two
to four workers according to available CPU parallelism.
[iDroid's Reims patch 0017](https://github.com/tiann/iDroid/blob/3bf37771725bf09e4e95c1e4a2e5e5575ac6e889/gpu/patches/reims-vgpu/0017-No-process-s-compiles-take-the-pool-s-last-thread.patch)
lets one context hold up to three of four workers for pipeline creates
and prepasses. Other contexts can use the fourth. Library work has priority
because a pipeline may depend on it.

On a render create, `GraphicsControl::settle` posts the Metal reflection
reply, then `store_made` checks the pending ticket and calls
`RtRenderPipeline`'s `finish` on the same worker. This calls
`RenderPipelineState::finish_pipeline` in the GPU host process. The next
create can arrive while the previous driver compile is still running.
The separate `reims-vgpu-compile` helper handles oversized compute kernels.
Its memory limit does not cover these render compiles.

metal2vulkan's `KernelMap::keep_render` shares a cached content key and
`Main::make_ahead` skips a variant already made or in progress. Distinct
variants can still overlap. The first draw can also create a missing
variant on its own thread, outside the pool. A pool limit alone would
miss that path. The logs support concurrent in-process compilation as a
likely source of the spike. They do not identify a particular app, shader
or repeated descriptor.

## December crash reports

One 0.1.87 session started shedding guest processes at +66 s. The driver
reported signal 11 during `vkCreateGraphicsPipelines` around +119 s and
the GPU host ended with signal 9 at +125 s. The log lacks the previous
`Turnip A840 active` line and does not identify the GPU.

A second archive contained six sessions. Four on 0.1.86 through 0.1.88
reported three or four pipeline failures together around +75 to +80 s,
`mprotect failed on atexit array: Out of memory`, then GPU-host signal 9
and exit 4. The last two sessions ran for 536 and 517 seconds and exited
normally. These logs show memory exhaustion but lack per-allocation stacks
and the kernel kill record. They cannot establish the culprit shader,
the amount of reusable heap or the sender of signal 9.

## What changed on the OneiOS pins

[Reims overlay 0018](../../runtime/ikernel-gpuhost/patches/reims-vgpu/0018-android-reclaim-unused-turnip-heap-after-heavy-compiles.patch)
uses the Vulkan driver's `MESA_TURNIP` identity for both memory policies.
Previously only Adreno 840 IDs `0x44050a31` and `0x44050a21` could request
heap reclamation. [Overlay 0017](https://github.com/akshaynexus/OneiOS/pull/304)
already defers overlapping speculative render finishes under pressure.
Required draws can still compile and the compile pool retains all workers.

A completed compile that took at least 250 ms signals the existing
background trim worker. That thread reads resident minus shared pages from
`/proc/self/statm`. For a footprint of at least 1 GiB it checks the smaller
of system `MemAvailable` and any applicable cgroup v2 headroom. It requests
`mallopt(M_PURGE, 0)` only when that headroom is at or below the private
footprint. Missing measurements skip the purge. A one-second cooldown after
a request combines further signals. Compiler workers never wait for a purge
to complete, although bionic may contend with other allocator activity.

A refused optional thread start used to call the fatal thread launcher.
The next heavy make can now retry the start. This is separate from the
[GPU client worker fix](https://github.com/akshaynexus/OneiOS/pull/303).
Neither fix guarantees that a process already out of memory can recover.

At the first three samples the worker would leave the pages available for
reuse. The last two meet the threshold if a heavy compile completes. The
capture cannot establish whether there was such a completion in time, or
how many unused pages Scudo could release. This cannot control the footprint
of live allocations or recover a driver fault. Thermal protection and the
One UI return path are unchanged.

## Host checks and S26 Ultra validation

The build uses the existing GPU toolchain and the pins above.

```sh
oneios-tool build ikernel gpuhost gpu --gpu-parts lib --out out/s26-gpu
(cd runtime/ikernel-gpuhost && cargo test --locked --offline --workspace)
(cd tools/oneios-tool && cargo test --locked --offline -p oneios-tool --bin oneios-tool build_ikernel_gpu::tests)
```

Host checks passed for the GPU host (73), builder (10), Reims pressure,
driver and worker failure cases (15) and compile pool (12). All 33 dynamic
library exports matched the previous build.

### S24 Ultra, 24B156, December 14–15

The first two sessions are historical comparisons. They had different
workloads and starting temperatures. The final session used 0.1.88 with
the rebuilt GPU host, compiler helper and library on top of `f42c0444`.
All three logs showed `touch: hardware double-tap wake enabled` and a
content-bearing first frame. Times start at the first timestamped line.

| Session | First frame | Logged seconds | Best 10 s flips | First 30 s case / SoC |
| --- | ---: | ---: | ---: | ---: |
| 0.1.83 baseline | 11.26 s | 13,516 | 1,201 | 39.0 / 93.9 °C |
| 0.1.88 with broader reclaim only | 12.29 s | 484 | 1,201 | 44.6 / 95.0 °C |
| Combined GPU build | 12.74 s | 154 | 1,188 | 30.6 / 91.1 °C |

The combined build logged `Turnip active, Android heap reclaim under memory pressure`.
The three 120 Hz touch runs used `oneios-tool phone ikernel bench` with
`--seconds 20`, `26` and `20` respectively. Complete windows yielded
1,594 frames in 18.64 s (85.52 FPS), 2,500 in 24.16 s (103.48 FPS) and
1,883 in 18.11 s (103.98 FPS after lock and wake). The first run had
two logged presents over 50 ms. All had zero reported drops and release
waits. These are scanout counters, not a physical panel measurement.

GPU-host RSS samples were 467.2, 460.4 and 470.6 MiB. No pressure-triggered
purge was observed. The peak 30 s case sample was 39.5 °C. The session
exited 0 and One UI returned in place with SELinux enforcing.

### Reproduction on the affected device

**Not booted on the reporting phones.** Keep the previous runtime for
rollback. On a matching OneiOS build, stage `bin/ikernel-gpuhost` from
`out/s26-gpu/` with `bin/reims-vgpu-compile` and `lib/libreims_vgpu.so`
from `out/s26-gpu/gpu/`. For another fork, apply the Reims overlay against that
fork's sources and rebuild its matching library. Do not assume ABI or
driver compatibility from a similar product name.

1. Check for `reims-vgpu: Turnip active, Android heap reclaim under memory pressure`
   at device creation. A non-Turnip device retains its existing policy.
2. Repeat the same cold workload with comparable starting temperature and
   available memory. Compare GPU host RSS, RssAnon, Scudo mappings, faults,
   system MemAvailable and thermal readings through startup and steady state.
   Check the `heap trimmed after` message when info logs are enabled and
   the `heap-trim-returned-kib` counter. A purge can return zero.
3. Verify continued display output and One UI recovery. Check both the
   Vulkan pipeline fault and the kernel OOM record. A lower memory peak
   alone does not establish that the driver fault is gone.
