# GPU and CPU frame handoff

OneiOS adapts [iDroid](https://github.com/tiann/iDroid) scheduling ideas to
hosted XNU. The changes preserve the kernel, resolution, clocks, thermal
policy and renderer. [Pacing](gpu-pacing.md) distinguishes guest flushes
from confirmed panel flips.

## Takeover: skip redundant CPU work

- [The mailbox](../runtime/xnuhost/src/display.rs) wakes the copy worker on
  the first pending job. Replacement retains damage without another wake
  or batching delay. Each stale buffer accumulates changes since its last
  write. Copy them before one flip.
- [DamageSet](../runtime/xnuhost/src/display/damage.rs) keeps eight rectangles.
  Merge exact neighbours first. On overflow merge the pair adding the fewest
  clean pixels. Two distant 64×64 tiles can cost 8,192 pixels against a
  full 4,492,800-pixel bounding box. Full-screen changes save nothing.
- [virtio-gpu](../runtime/xnuhost/src/virtio_gpu.rs) returns simultaneously
  retired chains under one device lock with a reset-generation check and
  one used-queue signal attempt. Singles return immediately. Level-triggered
  IRQs may already coalesce. GPU execution time is unchanged.

### DRM tile tracking

Async `display=drm` hashes 64×64 scanout tiles excluding row padding, using
four copy workers for eligible frames. Compare with the last valid frame.
The guest flush rectangle is a hint. Unchanged frames skip copy and KMS
commit. Inspect `damage: N% copied, M frames skipped`.

At <40 ms between frames and ≥50% changed pixels, bypass hashing for up
to 24 frames and copy whole, even on identical frames. A ≥40 ms gap resumes
hashing. Bypass, failed hash/copy, synchronous console/2D/Camera frames and
`DIRTYFB` fallback invalidate the baseline. Rebuild with a whole-frame copy.
`DIRTYFB` can copy disjoint regions. Synchronous `scanout_write` and `flush`
use one bounding rectangle.

The [historical single-core M4 release comparison](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/idroid-frame-handoff.md#what-to-measure)
measured ~0.4 ms at 720×1560 and ~1.5 ms at 1440×3120 per hash pass.
The hash is noncryptographic. [Vulkan copies and scanout ownership](gpu-pacing.md#native-drm-takeover-experimental-vulkan-damage-copy)
require compatible formats/modifiers, proven import and real completion.
Keep CPU fallback. A timeout cannot release a GPU-owned buffer.

## Hosted: wait on the release fences

When every AHardwareBuffer is busy, the [display helper](../runtime/display/README.md)
waits on release fences or completion. This removes the old 0–4 ms recheck
delay. Compositor release latency remains. DRM takeover uses separate fences.

## Metal RT: render-pass blur experiment

Only a rebuilt [RT plug-in](../userland/metal/rt/RtSwitches.inc) with
`boot-args-add=oneios-blur-render-pass=1` requests alternate QuartzCore blur
in backboardd. An existing `CA_DISABLE_COMPUTE_BLUR` wins. Distinguish
`render-pass blur option set` from `requested in environment only`.
[iDroid's ~4.5 ms](https://github.com/tiann/iDroid/blob/main/scripts/boot-gpu.sh#L33-L47)
measured its own emulated compute pass. OneiOS visual and performance
validation remains open. Compare App Library edge flings, widgets and
translucent overlays against stock. Expect no gain on frames without blur.

## What to measure

For an authorized fix comparison use the same S24 Ultra at 1440×3120,
120 Hz, matching brightness, guest/runtime, power source and starting case
temperature. Compare repeated launches and returns, scrolling, partial
redraws and settled idle. Include fast handback and camera/display use.

Retain long gaps in confirmed KMS flip intervals. Compare p95, copied bytes,
copy time, CPU time, GPU busy time and identical case/SoC sensor IDs.
No sustained FPS or thermal gain has been established.
