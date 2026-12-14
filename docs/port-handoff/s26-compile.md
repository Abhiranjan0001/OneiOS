# S26 Ultra native iKernel GPU memory failure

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

## What changed on the OneiOS pins

The [Reims overlay](../../runtime/ikernel-gpuhost/patches/reims-vgpu/0016-android-reclaim-unused-a840-heap-under-pressure.patch)
enables background heap reclamation for the Android device selected at Vulkan startup when
the driver ID is `MESA_TURNIP` and the device ID is `0x44050a31` or
`0x44050a21`. These match the two Adreno 840 entries in the pinned
`freedreno_devices.py`. Turnip sets `deviceID` from the chip ID in
`tu_device.cc`. The submitted trace confirms `libvulkan_freedreno.so`
on SM-S948B but does not report its Vulkan device ID.

The original compiler pool and all Vulkan pipeline creation paths remain
unchanged. A completed compile that took at least 250 ms signals the existing
background trim worker. That thread reads resident minus shared pages from
`/proc/self/statm`. For a footprint of at least 1 GiB it checks the smaller
of system `MemAvailable` and any applicable cgroup v2 headroom. It requests
`mallopt(M_PURGE, 0)` only when that headroom is at or below the private
footprint. Missing measurements skip the purge. A one-second cooldown after
a request combines further signals. Compiler workers never wait for a purge
to complete, although bionic may contend with other allocator activity.

At the first three samples the worker would leave the pages available for
reuse. The last two meet the threshold if a heavy compile completes. The
capture cannot establish whether there was such a completion in time, or
how many unused pages Scudo could release. This cannot control the footprint
of live allocations or recover a driver fault. Thermal protection and the
One UI return path are unchanged.

## Host checks and S26 Ultra validation

The build uses the existing GPU toolchain and the pins above.

```sh
oneios-tool build ikernel gpu --gpu-parts lib --out out/s26-gpu
(cd runtime/ikernel-gpuhost && cargo test --locked --offline --workspace)
(cd tools/oneios-tool && cargo test --locked --offline -p oneios-tool --bin oneios-tool build_ikernel_gpu::tests)
```

Host checks cover the GPU host, builder, device selection, memory and
cgroup parsing, threshold replay and request coalescing. The replay uses
the five supplied samples. It verifies when the worker would request a purge.
The amount reclaimed and any effect on frame timing require a phone run.

**Not booted.** This change is separate from 0.1.85. Keep the previous
runtime for rollback. On a matching OneiOS build, replace the runtime's
`lib/libreims_vgpu.so` with `out/s26-gpu/gpu/lib/libreims_vgpu.so` before
staging the runtime. For another fork, apply the Reims overlay against that
fork's sources and rebuild its matching library. Do not assume ABI or
driver compatibility from a similar product name.

1. Check for `reims-vgpu: Turnip A840 active, Android heap reclaim under memory pressure`
   at device creation. An unmatched device retains its existing policy.
2. Repeat the same cold workload with comparable starting temperature and
   available memory. Compare GPU host RSS, RssAnon, Scudo mappings, faults,
   system MemAvailable and thermal readings through startup and steady state.
   Check the `heap trimmed after` message when info logs are enabled and
   the `heap-trim-returned-kib` counter. A purge can return zero.
3. Verify continued display output and One UI recovery. Check both the
   Vulkan pipeline fault and the kernel OOM record. A lower memory peak
   alone does not establish that the driver fault is gone.
