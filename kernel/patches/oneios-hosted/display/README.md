# Hosted framebuffer and virtio GPU scanout

[Display helper](../../../../runtime/display/README.md) · [GPU](../../../../docs/gpu.md) · [Boot devices](../../../../docs/booter-devices.md)

`backboardd` opens the original IOMobileFramebufferLegacy user client. Apple's
IOMobileGraphicsFamily owns the swap queue, logical power state, vsync clients
and properties. The hosted subclass provides the mode, swap validation, frame
transfer, completion and refresh attributes through 24 panel slots.

## Build and registration

The [kernel builder](../../../README.md) enables `CONFIG_XNU_NATIVE_LEGACY_DISPLAY`
in the staged defconfig and runs `oneios-tool kernel gen display` after the GPU.
The [generator](../../../../tools/oneios-tool/crates/oneios-kernel/src/build_oneios_display.rs)
builds `libNativeLegacyDisplay.late.a` using these components.

| Source | Contract |
| --- | --- |
| UniXNU NativeMobileDisplay | `NativeLegacyDisplay.cpp` implements the subclass. `NativeGOPPresenter.cpp` handles presentation. |
| [Staged code](../../../../tools/oneios-tool/crates/oneios-kernel/src/staged/display.rs) | Adapt the subclass and Droid-VM's `LegacyDisplayProbe.cpp` and `DroidVMVirtioGpuDisplay.cpp` for timing, registration, pixel formats, swap retirement and logging. |
| [OneiOSDisplay.cpp](OneiOSDisplay.cpp) | Validate the parent, wrap both probe entries, publish defaults and alignments, and handle power and optional notifications. |
| [0020](../0020-display.patch) | Enable graphics-family loading and registration by default. Map the boot video in `kernel_map` using `xh_info.video`. The framebuffer lies above the normal RAM window and otherwise faults repeatedly. |

1. `bsd_init` calls `native_legacy_display_probe` after loading the graphics family.
   Stage 3 with `init 1` means the object exists. The probe compares the live
   metaclass address and size with the binding plus slide. It adjusts the
   superclass link before `postModLoad`.
2. After `bsd_autoconf`, IOSurface can match IOBSD. The late probe attaches
   `gop-display` under `/arm-io` with device type `display-subsystem` and exposes
   boot video as device memory. Other archives initialize their own devices.
3. Stage 10 means the service started. Stages 6–8 identify startup failures.
   Check IOSurface load, root, tree node, probe match, start, `scale status 0`
   and scanout state 2. The service publishes 64-byte horizontal and vertical
   linear stride requirements and plane alignment to match Adreno 750.

## Firmware bindings

Keep IOMobileGraphicsFamily and IOSurface as roots. Each build needs a matching
class and display record. The generator rejects disagreements in kernelcache,
class size, vtable or slot count.

| iPhone18,2 build | Parent bytes | Power offset | Request options offset |
| --- | ---: | ---: | ---: |
| [24A446](legacy-display-24A446-v54.json) | `0x1dd8` | 7180 | 996 |
| [24B156](legacy-display-24B156-v54.json) | `0x1de0` | 7180 | 996 |
| [24C69](legacy-display-24C69-v54.json) | `0x23a0` | 8652 | 1156, inferred |

[Port a new build](../../../prelink/README.md#port-a-new-firmware-build) with
`oneios-tool prelink port` and review changed offsets. For the original iPad
fixture comparison, [port-legacy-display](../../../../tools/oneios-tool/crates/oneios-kernel/src/port_legacy_display.rs)
defaults to 24B156 and overwrites the tracked record unless given `--out`.
For example, after building the matching inputs, write a local 24A446 comparison.

```sh
oneios-tool kernel port-legacy-display \
  --kernelcache out/kernel-inputs/24A446/kernelcache.macho \
  --classes kernel/prelink/classes-24A446-v54.json \
  --out out/kernel-inputs/24A446/display-check.json
```

The iPad17,3 to iPhone18,2 24A446 comparison established these invariants.

- Of 379 slots, 215 in family text moved by −0x101d40. Read the other 164 from
  the target kernelcache. For pure virtual slots 214, 216 and 257, the caller's
  discriminator matters. Confirm its `movk` immediate at shift 48 in family code
  even when the `__cxa_pure_virtual` entry differs.
- The vsync sender and `setDisplayRefreshProperties` move with the family.
  Eight IOSurface byte checks agreed on −0x1005a0 for the descriptor, dimensions,
  stride, format, planes, creation and allocation. Recheck the instructions for
  the swap queue, client, surface and request fields.
- Each original call uses a `bti c` adapter branch to an absolute `.original`
  symbol. [Prelink](../../../prelink/README.md#board-drivers-and-original-classes)
  retargets those branches (428 in the original display). Absolute literals would
  retain unslid addresses.
- With `-fapple-kext`, qualified parent calls use a vtable loaded by address.
  The archive supplies `__ZTV25IOMobileFramebufferLegacy` with 379 slots signed
  for their own locations, IA key and diversity. Each points to a stub or kernel
  method. Firmware objects retain their own table.

## Mode and refresh

The mode follows `boot_args.Video`. The S24 Ultra fallback is 1440×3120 BGRX,
one full-panel layer, rotation zero. The guest composites before presentation
because a display scaler is unavailable. `scale=3` yields 480×1040 points and
`scale=2` yields 720×1560 at the same pixel count. Check `/chosen display-scale`
against `offline-legacy-unit-scale`. QuartzCore also needs the build-specific
[preferred-scale fixups](../../../profiles/iphone18-2-ios27.md#display).
`oneios-display=0` disables the hosted backend while leaving the console.

The work-loop timer supplies vblank while a client requests vsync. xnuhost passes
`sheng-vsync` at the panel rate (120 Hz on S24 Ultra). A standalone kernel
defaults to 60 Hz. `getRefreshAttributes` and `IOMFBDisplayRefresh` advertise the
interval before registration.

- **Fixed refresh is the default** (`sheng-vsync-fixed=1`). The S24 Ultra
  [A/B comparison](../../../../runtime/xnuhost/src/config.rs#L3843-L3852) found
  60–120 Hz variable refresh raised median touch-to-flush from 7.3–10.5 ms to
  100.7 ms (545 ms maximum). Median retire-to-flush reached 100.7 ms, with
  1.5–4.1 s maxima. A fixed timer and unsupported completion reports caused
  CoreAnimation to hold frames. Hardware idle refresh can still fall on LTPO.
- With `sheng-vsync-fixed=0`, `sheng-vsync-min` defaults to 60. Values 24 or 0
  restore the family's 24 Hz minimum. Check `oneios-display: refresh range`.
- `sheng-vsync-grid=1` schedules the next absolute beat before notifying clients.
  It counts and skips missed beats without a burst and timestamps the actual fire.
  With the grid off, a late tick restarts the cadence. The kernel default is off.
  xnuhost requests the grid for `display-ack=send` unless explicitly overridden,
  including the [S24 Ultra profile](../../../../runtime/bridges/hw/host_device.rs).

## Scanout and retirement

Accept a blank or one full-panel untransformed BGRA, `&BGA` or RGhA surface.
The scanout worker tracks up to 32 IOSurfaces by guest pages plus the boot video.
It waits for outstanding GPU work. A refused offer falls back to the boot video.
Avoid adding single-threaded per-frame CPU work.

| Path | Operations |
| --- | --- |
| 2D resource | `RESOURCE_CREATE_2D` using stride in pixels, `ATTACH_BACKING`, then `TRANSFER_TO_HOST_2D`, `SET_SCANOUT` and `RESOURCE_FLUSH` |
| Guest blob | `RESOURCE_BLOB` and `CREATE_GUEST_HANDLE` support allow `SET_SCANOUT_BLOB` then flush. Check over-fetch padding at a partial final 16 KiB guest page over 4 KiB kernel pages. |
| Shared-memory presentation | The [display helper](../../../../runtime/display/README.md#socket-protocol) receives updates through `session/display.sock`. A PC client can use `oneios-tool kernel display-capture --session DIR`. |

Scattered 4 KiB pages require 4,388 backing entries at 1440×3120 and 3,765 at
1320×2868. [virtio_gpu.rs](../../../../runtime/xnuhost/src/virtio_gpu.rs) permits
16,384 2D entries. The independent blob limit is 65,532 before lower configuration
limits. Do not infer readiness from console flushes. The [ready rule](../../../../runtime/xnuhost/src/ready.rs)
normally waits for a nonblack guest surface or 120 seconds after the first black one.

The S24 Ultra rotates two surfaces. Early guest retirement allowed the GPU to
overwrite one during `xh-drm-copy`, producing a horizontal band. The kernel now
waits for host completion by default while the second surface renders.
`oneios-complete-on-post=1` restores early retirement. A pipelined worker with an
in-flight swap must return to `land()` before sleeping, or `swap_wait_gated` can
stall for five seconds. Host `display-ack` separately controls when the direct
path acknowledges a flush.

### Optional 24B156 release notifications

[0128](../0128-display-relbuf-info.patch) and [OneiOSRelbufInfo.h](OneiOSRelbufInfo.h)
implement `IOMobileFramebufferRelbufInfo` behind `oneios-display-relbuf=1`
(default 0, host-tested). The header derives from
[brunostjohn/ios-on-switch-lmao](https://github.com/brunostjohn/ios-on-switch-lmao)
`SwitchRelbufInfo.h` at `e4b1b52919` and `a7bb323b42`, BSD-2-Clause-Patent.

`SupportRelbufInfoCb` advertises notification type 7 and enable selector 72.
Capture `swapId` at `kRequestMasks - 4` before completion. Up to eight clients
receive five words (ID and two low/high timestamp pairs). The work-loop gate
serializes changes. Retirement sends a droppable asynchronous result without
locking the callback path. See [payload tests](tests/test_relbuf_info.cpp).

## What iOS renders into

On 24A446, QuartzCore's `framebuffer_pixel_format` at `0x184461838` can select
half floats for EDR, forced FP16, mirroring, virtualization or compression cases.
Otherwise ICC and universal compression can select `b3a8` or `w40a`. The ordinary
fallback is BGRA. `CAGetColorSpace(36)` selects sRGB for composition.

| Surface | What reaches the helper |
| --- | --- |
| BGRA or `&BGA` | 8-bit sRGB. P3 and EDR values outside the range are clipped. |
| RGhA with default `display-format=bgrx` | `convertHalfRows` narrows linear half floats to the 8-bit boot video. |
| RGhA with `display-format=rgba16f` | Requires `display=shm` for panel presentation. `oneios-display-wide=1` offers format `0x52476841` unchanged, 8 bytes per pixel. Helper uses RGBA_FP16 and SCRGB_LINEAR when available. |
| `b3a8`, `w40a` or compressed XR | Unsupported here. Look for refusal reason 4. Advertising ICC can cause selection of an unsupported surface. |

[DisplayWide.inc](../../../../userland/metal/DisplayWide.inc) requests
`CA_FORCE_FP16_FRAMEBUFFER` in backboardd for the wide path. Confirm the actual
format and acceptance with `oneios-display: the compositor swaps format`.
Check `properties`, `half-float frames`, helper dataspace and brightness separately.
Half-float transport alone cannot establish panel HDR.

The original iPhone18,2 tree reported P3, OLED, APPLE10, EDR potential/reference
headroom 8/12, maximum EDR 1,600 nits, user maximum 1,060, boot 80 and gamma 2.2.
`/exbright` listed Lmax/Lmin 3,000/10 and DBV 117–2,047. Compare the actual host's
panel readings. xnuhost uses `identity.adt` if present, so verify which product
properties a session loaded. [Panel and material research](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/kernel/patches/oneios-hosted/display/README.md#L158-L262) inventories
the property keys. UIKit reported quality 100. Reduce Transparency, virtualization
and the GPU blur translation remain distinct from color clipping.

## Accepted swaps but no frames

On 24A446, selectors 4–6 succeeded but `kicks` and `swaps validated` stayed zero.
`swap_submit` releases a swap with success when the family's power word is zero.
The requested state at +7184 was 1 but the actual state at +7180 stayed zero.
Selector 12 requires platform power support. The reason the power manager did
not call back remains unresolved.

At stage 10 with logical power initialized, wait up to two seconds for the callback.
If absent, `oneios_display_power_on` invokes `setPowerState(1, display)`.
`oneios-display-power=0` disables that fallback. On the S24 Ultra at `a472a41`
the power word changed from zero to one and the boot logo appeared.
`getPowerState()` could still report zero.

**24C69 caveat.** The diagnostic reads offset 7180 before and after the call,
but the 24C69 record places `display.power` at 8652. Use actual swap and frame
counters to verify presentation on that build. The fallback decision uses the
callback count. [Original PC and device observations](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/kernel/patches/oneios-hosted/display/README.md#L307-L384) distinguish
successful client opens, console frames and the first guest swap.
