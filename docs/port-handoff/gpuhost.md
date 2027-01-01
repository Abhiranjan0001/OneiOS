# Rust GPU host

[ikernel-gpuhost](../../runtime/ikernel-gpuhost/src/) ports iDroid’s `gpu/host`
(initially `3bf37771`). Its [scanout protocol](../../runtime/ikernel-gpuhost/PROTOCOL.md)
defines buffer lifetime, wire layout, fence transfers and peer disconnects.
Keep [headers and libraries](gpu-patches.md) at the same revision.

## Presentation

- `display_out.rs` uses `ndk::native_handle_dmabuf` and sends DMA-BUFs
  and acquire fences from native windows or
  `AImageReader` to `scanout.rs`. `AImage_deleteAsync` accepts the release fence.
  No CPU pixel copy or acquire-fence polling is needed for scanout.
- Send each buffer once per connection. Limit held frames with `--scanout-images`
  and a condition wait. On disconnect, release every held image. Retry a path
  or `@name` no more than once per 500 ms at frame arrival. Never retry `fd:N`.
- The separate `--display RELAY` path uses `AHardwareBuffer_sendHandleToUnixSocket`.
  Mali/PanVK uses linear buffers, an unlocked 500 ms monotonic acquire-fence
  deadline and a `panvk_polling` barrier during reader replacement.

## Scheduling and diagnostics

[Frame hints](../../runtime/ikernel-gpuhost/src/frame_hint.rs) use the NDK when
registered or the vendor `IPower/default` HAL during takeover. A worker batches
reports off the frame path. Separate host and guest sessions target three quarters
of a refresh. Prefer active vGPU queues, the compositor and recent app main threads.
Limit each roster to 31 IDs to fit the vendor’s 128-byte field. After a refusal,
check exits, try the advertised limit and halve down to one.
[Upstream #4143](https://github.com/tiann/iDroid/pull/4143) covers the exit check.

Close on realtime promotion, SIGHUP or SIGTERM. `ikernel-features=-frame-hint`
disables hints. SIGUSR1 dumps ring state and SIGUSR2 dumps thread stacks.

`host.rs` separates block reclamation from the host lock and unwatches freed
submit/complete rings. `Submit` retains two generations of size entries and
caches refusals. Check `rgfx_queue_publish` and the completion latency histogram
for batch regressions. `gpulink::FRAME_THREAD` (17) verifies peers.
The [original test record](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/gpuhost.md) covers mock devices and wire checks.
See [S24 Ultra validation](gpu-patches.md#s24-ultra-validation) for device evidence.
