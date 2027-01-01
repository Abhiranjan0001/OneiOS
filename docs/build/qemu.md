# Optional QEMU boot tests

[Build guide](../building.md) · [Synthetic kernel tests](runtime-tests.md#the-test-kernels-boots-runtimexnuhostcheck-arm64sh)

## 5. Booting on the PC (qemu-aarch64)

**Run only on explicit request.** Use [host tests](runtime.md) for routine checks.
QEMU user mode sends syscalls to the Linux host. It cannot establish real timing,
seccomp behavior, GPU or panel operation, HAL support, SELinux policy or KernelSU
return. The setup below describes the historical C-host iOS experiment. The
[synthetic ARM64 checks](runtime-tests.md) cover Rust xnuhost separately.

### Reproduce the hosted experiment

1. On Linux, prepare a matching [24A446 image](image.md), collection and
   [static ARM64 runtime](runtime.md). Verify the local copy and keep the last
   good image untouched. Use private, empty scratch directories with free disk
   space for guest Data, logs and possible core dumps. Reserve host memory for
   QEMU itself. This example uses 4 GiB for the guest.
2. Set `STAGE` to the local runtime directory. Run with a bounded timeout,
   `--no-input` to avoid opening host input devices and `cortex-a710` for
   pointer authentication. QEMU's `max` used a 512-byte DC ZVA that broke
   XNU's `bzero`. Check `PAC yes` at startup. The tested Mac container lacked PAC.

   ```sh
   mkdir -p out/run/data out/run/session
   timeout -s TERM -k 5 3600 qemu-aarch64 -cpu cortex-a710 "$STAGE/bin/xnuhost" \
     --mode bench --image out/image/24A446 --kernel out/kernel/24A446-cli/kernel.kc \
     --data out/run/data --session out/run/session --cpus 8 --ram 4G --display none \
     --no-input --set clusters=EEPPPPPP \
     --boot-args "debug=0x14e serial=3 -v kt_fixed_zones=120 -no_slto_panic ml-timeout-lock-panic-scale=40 tlto_us=0 armcpu-self-ipi=1 armcpu-spi-ipi=1 use_contiguous_hint=0 interrupt-masked-debug-mode=0 sched_preemption_disable_debug_mode=0 wdt=-1 sheng-smp=1 oneios-data-wait=3000" \
     >out/run/boot.log 2>&1
   ```

3. Inspect the command status and `guest` console lines. The 3,000 s Data wait
   allowed for emulated hashing of 4 KiB shared-cache pages. A timeout can leave
   the newest APFS checkpoint incomplete. Preserve logs and use a fresh scratch
   area for a retry. Never copy these bench arguments into a phone profile.

[Historical results](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/build/qemu.md)
include SpringBoard at 420 s with a 14,080 MiB guest. In the older give-back
experiment, held memory at 16.5 min fell from 12 GiB to 5 GiB after patch 0058.
Patch 0066 separated lock waits and host-call time. Check `oneios-mem:` and
`memory:` for actual usage. A host with an 8 MiB lock limit reported ENOMEM
and skipped prefaulting. Keep phone RAM fixed, prefaulted and locked.

### Interpret simulated devices

Keep Android bridges off. Add one `--set` option for the subsystem under test.

| Setting | Evidence and limits |
| --- | --- |
| `wifi=sim` | Two test networks. Follow `ONEIOS WIFI:`, configd naming `en0` and wifid attachment. A loaded four-CPU host took 13–26 min. Allow 4,000 s for slow boots. |
| `bluetooth=sim` | Transport encoding 1. Check controller connection, `ONEIOS BT:` and BlueTool lookups. `-v` shows commands such as `0x0c03`. First connection took about 30 min. |
| `haptics=sim` | Check `/product/haptics`, `Actuator=1`, audiomxd opens, effects and counters. Compare XPC timeouts with `oneios-cpu:`. |
| `encoder=auto` | Stand-in backend, 48 MiB pool, four sessions. Check virtio-media stage 2 and NV12 to HEVC/H.264. A generated decoder picture cannot prove decoding. Stage 1 with no devices means the service was not published. |

With `--input-script` use a [scripted load](../../runtime/xnuhost/tools/) and
keep `--no-input`. `input-demo.script` repeats a tap, swipe and side keys.
`--set pen=auto` adds hover, two strokes and a button on `/arm-io/input-1`.
`keyboard-typing.script` waits seven minutes and taps 40 keys at 0.5 s intervals.
`input-typing.script` waits 18 minutes and taps 100 keys over 70 s.
`input-apps.script` waits 18 minutes and allows 40 s per app. Compare CPU, trap,
fault and shared-region activity with `oneios-top:` and `oneios-srprot:`.

### Check frames and diagnose stalls

- Use `--display shm` instead of `none` for a simulated display. On Linux run
  `oneios-tool kernel display-capture --session out/run/session --out out/run/frame`
  alongside it. Check `frame-NNN.png`, compositor swaps and the capture handshake.
  Framebuffer stage 10 alone is insufficient. `session/ready` can follow 120 s of
  black guest frames. Check actual content.
- The fallback panel is 1440×3120 at 120 Hz. Check `--width`, `--height`, `--hz`
  and `--scale` against the workload. The default pixels are BGRX sRGB.
  `--display-format rgba16f` uses half floats. Capture clamps to 0–1 for sRGB PNG.
  [Metal self-tests](../gpu.md) check matching, open and a call without KGSL.
- For a stall, use `oneios-ubt=NAME` with `oneios-ubt-at` (420 s by default),
  `oneios-ubt-every` and `oneios-ubt-count` to bound samples. Avoid process-wide
  signals. SIGQUIT terminated QEMU 11.1.3 with exit 131 and a 470 MB core.
  For crashes, `sheng-exc-name` selects registers and backtraces. Use the
  [matching symbol cache](tools.md#interpret-the-host-log).
- `hosted_mapcheck=1` checks stale mappings, unflushed overwrites and freed
  pages at extra CPU and memory cost. `oneios-iouc=NAME` traces client selectors
  and status changes. `oneios-sysfail=NAME` logs failed paths and errno, excluding
  ENOENT unless `oneios-sysfail-enoent=1`. Treat these logs as private.
  `oneios-display-report=SECONDS` records ticks, swaps, kicks and power events.
  See [display diagnostics](../../kernel/patches/oneios-hosted/display/README.md)
  for build-specific offsets.
- After stopping, use [`ioslog` on the saved Data image](tools.md#read-saved-ios-logs).
  For launchd policy, mount a copy read-only with
  `apfs-fuse -o ro,vol=2 out/run/data/data.img MNT`. Inspect
  `MNT/root/log/com.apple.xpc.launchd/launchd.log`, run
  `oneios-tool image tweaks boot-check --data MNT/root` and unmount with
  `fusermount3 -u MNT` before reuse.
