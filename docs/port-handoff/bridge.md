# Native supervisor and hardware bridge

In `--mode ikernel`, [xnuhost](../../runtime/xnuhost/src/ikernel_host/) owns
takeover and DRM. It skips hosted XNU kernel, disk and RAM sizing. See
[session supervision](../native-supervision.md) and the [return contract](../../oneos/interface.md).

1. `run.rs` enables all online CPUs, becomes a child subreaper and registers stop
   signals and SIGCHLD on a signalfd. The main return guard may use FIFO 50.
2. Bind `@oneios-scanout` before starting the GPU host. Allow 15 seconds for
   readiness. [Automatic profiles](../../runtime/ikernel-gpuhost/PROTOCOL.md)
   also require hardware Metal confirmation. Spawn iKernel with bounded
   [realtime priority](g5.md) and `PR_SET_PDEATHSIG`. Drain child logs separately.
3. `bridge.rs` connects the [host links](g5.md). `panel.rs` converts fallback
   RGBA to BGRX on persistent parallel strips. Touch and side keys remain ungrabbed.
   Sensors follow guest rates. `IDPW` controls backlight and touch power.
4. Battery and torch listeners use inotify and `PATH.lock`. `IDTR` and `IDTS`
   relay through `bin/oneios-camera`. `IDVL` scales aligned `IDAU` PCM for
   `bin/oneios-audio`.
5. On stop, allow graceful exit, reap remaining descendants, release imported
   framebuffers and restore panel and input power.

The [initial host checks](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/bridge.md) covered the supervisor and scanout receiver.
On the S24 Ultra, verify `ikernel: cpus=`, buffer modifiers, 120 Hz KMS flips,
touch, audio, brightness and return separately. See [device results](gpu-patches.md#s24-ultra-validation).
