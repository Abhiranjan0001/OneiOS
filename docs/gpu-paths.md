# Graphics engines and device requirements

[Graphics and display](gpu.md) · [Device coverage](../README.md#devices) · [Engine selection](architecture.md#engine-selection)

Identify the installed path before interpreting logs. Build defaults describe new
artifacts. A boot request authorizes no engine, setting, image or add-on changes.
Check [switch behavior](build/phone.md#boot-an-installed-system) for automatic updates.

| Path | Guest and host |
| --- | --- |
| Native iKernel, default | `reims-graphics.bundle` → `ikernel-gpuhost` → Metal2Vulkan and bundled Turnip or vendor Vulkan → DRM |
| Native iKernel, opt-in NativeMetal | `NativeAdrenoMetal.bundle` → iKernel's native Adreno ABI (`0x4147`) → KGSL |
| Hosted XNU, default Adreno build | NativeAdrenoMetalV2 → hosted virtio-gpu (`0x4149`) → drm2kgsl → KGSL |
| Hosted XNU, experimental Xclipse | [Radeon Metal and OpenGL ES](a56-gpu.md) → radeonsi → virtio amdgpu |

## Automatic profile graphics

An automatic profile requires iKernel, DRM and hardware Metal. Before takeover
the [switch](../runtime/scripts/oneios_switch.sh) rejects known incompatible
models and codenames. Others get a live Metal check. [Reims 0029](../runtime/ikernel-gpuhost/patches/reims-vgpu/0029-android-require-hardware-metal.patch)
requires integrated or discrete hardware and excludes virtual, CPU and known
software drivers. See the [preflight contract](../runtime/ikernel-gpuhost/PROTOCOL.md#automatic-profile-startup)
and [readiness and first-frame logs](gpu.md#automatic-profile-graphics).

- [Galaxy A34](https://github.com/akshaynexus/OneiOS/issues/614) Mali-G68 MC4 lacked
  `shaderOutputLayer` and allowed 512 of 1024 required workgroup invocations.
  [Tab A9](https://github.com/akshaynexus/OneiOS/issues/613) reported Vulkan 1.3
  but failed. The switch also rejects [A07](https://github.com/akshaynexus/OneiOS/issues/620)
  (`SM-A075F` or `a07`) and [A24](https://github.com/akshaynexus/OneiOS/issues/640)
  (`SM-A245F` or `a24`). See [Mali #549](https://github.com/akshaynexus/OneiOS/issues/549).
- On [Snapdragon S22](s22.md#galaxy-s22-vulkan-checks) SCG13 and SM-S9010
  matching SM8450, Android's Vulkan 1.1 declaration describes the system driver.
  The app defers to the live check because iKernel can load Turnip.
- The native GSI window reserves eight callback slots after standard 64-bit
  ANativeWindow operations. Unsupported vendor queries return `-ENOSYS`.
  Host tests check offset and size. OEM loader calls still need device evidence.

An S25 Ultra SM-S938B macOS session reached a visible desktop with WindowServer,
a committed flip and zero reported drops. An S24 Ultra SM-S928B on iOS 27.2.1
produced a 1440×3120 [SDR snapshot](../runtime/ikernel-gpuhost/PROTOCOL.md#one-shot-screen-snapshot)
showing the blue Apple Account accent in 1.44 s with the optimized host CLI.
Reims uses a separate target even with compressed scanout. Neither observation
establishes sustained performance.

## Hosted XNU graphics

`oneios-tool build guest metal`, `build all` and [release packaging](../tools/oneios-tool/crates/oneios-tool/src/release/runtime.rs)
default to [UniXNU/NativeMetal](../userland/metal/nativemetal/README.md).
The [guest build](../userland/metal/README.md) also supports explicit
`metal2vulkan-rt` and legacy selections. Check installed build markers before
using historical results. The [December 20 build](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/gpu-paths.md#hosted-xnu-graphics) was
host-tested only. Compare `frame:`, `touch:` and `thermal:` on S24 Ultra
before shipping a default change.

[Galaxy A56](a56.md) (Xclipse 540) and [A55](a55.md) (530) use hosted
iOS 16.5 `20F66`. `gpu=auto` tries the experimental Radeon path and can
fall back to 2D. Keep `ram-heap=1` on A55 even in 2D. Its [reported DRM
version](a56-gpu.md#screen-failure-and-corrections) is below the guest
RadeonSI minimum. The integrated default awaits a phone retest.
Galaxy A-series iKernel remains unsupported.

## Native iKernel graphics

The [runtime packager](../tools/oneios-tool/crates/oneios-tool/src/build_ikernel.rs)
and [V54 preparation](../tools/oneios-tool/crates/oneios-phone/src/ikernel/prepare_v54/guest.rs)
verify both bundles for iOS. `ikernel-gpu-engine=reims` is the default.
The guest connects through `--gpu @oneios-ikernel-gpu`. A configured host
exiting before readiness ends setup and initiates recovery.

### NativeMetal on Adreno 740 and 750

For an explicitly selected `ikernel-gpu-engine=nativemetal`, [xnuhost](../runtime/xnuhost/src/ikernel_host/options.rs)
checks `KGSL_PROP_DEVICE_INFO` on `/dev/kgsl-3d0` and the bundle in `ikernel-root`.
Adreno 740/750 (SM8550/SM8650) run `ikernel --gpu-engine nativemetal`
without `ikernel-gpuhost`. A missing bundle, unsupported chip or failed probe logs
`ikernel: gpu engine: nativemetal requested but unavailable (...)` and falls back to Reims.

[The native driver](../runtime/ikernel/src/nativemetal.rs) publishes `AGXAccelerator`
on `IOAcceleratorES` with `MetalPluginName=NativeAdrenoMetal` and
`MetalPluginClassName=NativeAdrenoMetalDevice`. NativeAdrenoABI v2 uses
open type `0x4147` and tunnel magic `0x4E544E4C`, checks 32 GiB VBO headroom
and imports IOSurfaces through `/dev/udmabuf` without copying. Other imports
try direct addresses before shadow synchronization, parallel for large buffers.

Look for `ikernel: gpu engine: nativemetal (Adreno …, chip_id=…)` and
`ikernel: gpu engine nativemetal ready`. At v0.1.120, [S24 Ultra #597](https://github.com/akshaynexus/OneiOS/issues/597)
(24B156) and [S23 Ultra #598](https://github.com/akshaynexus/OneiOS/issues/598)
(24C69) reached readiness, then hit `context.display` through `oneiosInitBLControl`
and CoreBrightness `handleCADisplay:`. The [window-server brightness fix](../drivers/brightness/README.md#native-ikernel-display-discovery)
lets CoreBrightness select its path. Host-tested only. With matching `bin/ikernel`
and the existing bundle, verify `guest ready: first frame`, visible content,
advancing `ikernel: panel frames`, no backboardd restart, brightness, touch and return.

### Mi A3 standalone GSI

The [Mi A3](laurel-sprout.md) uses wire-v3 Reims and staged Turnip.
The flashed GSI defaults to `TU_DEBUG=sysmem,noubwc`. Explicit environment wins.
`ikernel-turnip-uncompressed=0` restores `nocb,sysmem`. `TU_DEBUG=nocb` permits
automatic tile selection. A compressed system-memory run reset after SpringBoard
launch and Setup with `TZ-xpu-uio`. The cause remains open.

Both one-shot presets reached Home on 24C69. They apply only to an authorized
service start on an existing slot B GSI with the service stopped. They preserve
the persistent preset and acceleration. Neither authorizes a slot or installation change.

| Option after `oneios-tool phone gsi service start` | Effect |
| --- | --- |
| `--turnip-sysmem-once` | `sysmem,noubwc` disables internal UBWC and omits `nocb`. Cannot isolate compression. |
| `--turnip-auto-once` | `noubwc` lets the same driver choose GMEM or system memory per pass. |

Compare paced and timed-out SwapBegin counts, coalescing, SwapEnd gaps and
KMS intervals under identical sustained input and panel settings.
[Swap pacing](gpu-measurements.md#s24-ultra-swap-pacing) bounds unfenced work
on standalone GSIs with the staged driver. `ikernel-swap-pacing=0` restores
unrestricted submission. Event-bearing swaps keep their fences.

### Reims device-specific failures

[Camera2 preview](https://github.com/tiann/iDroid/commit/826e0b9e) tracks the
process that answered the handshake. Socket close preserves preview. Peer exit
withdraws `AppleCamera/iDroidCamera` from IOKit during return. NativeMetal
and hostless discovery stay unchanged. Peer exit and registry tests passed,
live camera behavior remains unverified.

For [#319](https://github.com/akshaynexus/OneiOS/issues/319), [overlay 0015](../runtime/ikernel-gpuhost/patches/metal2vulkan/0015-fetch-two-plane-render-targets.patch)
permits current-pixel fetch on `RGB8_444_2P` (542) and `RGB8_420_2P` (540)
through an RGBA32Float input attachment or Vulkan feedback until GPU two-plane
store. Other checks remain. `fetch_two_plane_codes_reads_the_render_target`
reproduced refusal and verified luma/chroma on lavapipe without validation.
On December 15, S24 Ultra 24B156 queued a 1440×3120 direct frame and passed
1,700 swaps. WidgetRenderer's use of 542 and the backboardd abort cause remain
unknown. Camera still requested slot 3 storage format. Check [the separate
compute fix](../runtime/ikernel-gpuhost/patches/metal2vulkan/README.md#integer-imageblock-writes)
and widgets after lock/wake on S25 Ultra. The original rollback omitted 0015
and rebuilt `oneios-tool build ikernel gpu --gpu-parts lib`. For an installed
runtime restore the matching saved library.

For [#463, item 1](https://github.com/akshaynexus/OneiOS/issues/463), S25 Ultra
report 60 measured delays before display work.

| Monotonic time | Longest SwapEnd gap | Longest present | Release waits |
| --- | ---: | ---: | ---: |
| 17017.073 (13 frames/1.02 s) | 282.843 ms | 2.454 ms | 0 |
| 17043.889 | 1,225.153 ms | 35.693 ms | 0 |

MediaRemoteUI's ordinary queue logged a 49 ms median upper bound across 35
completions in 100.6 s, including split-buffer gaps. The caller owns the 50 ms
warning. The interrupt worker waits without a timer. Reclaim at 17044.813 ran
separately. These measurements cannot identify the delay or SpringBoard restart.

A fake device reproduced a different stall when a full control ring blocked
reply delivery. The host now serializes submissions separately, registers replies
before publishing and rechecks the surface before blanking. Host tests passed.
Report 60 did not establish ring occupancy. With matching `xnuhost` and
`ikernel-gpuhost`, compare Safari video with audio, Home and Now Playing expansion
against `SwapEnd`, `present`, `gpu-host: delivery`, `the scanout:` and
`thermal: bg backoff`. S25 Ultra SoC-only heavy pressure requires confirmation
after 1 s. Trapping acts immediately. Five seconds below heavy release the clamp.
Check responsiveness and return.

For [#324](https://github.com/akshaynexus/OneiOS/issues/324), S25 Ultra 0.1.91
reported pipeline, `mmap`, `mprotect` and 1,224-byte allocation failures before
GPU host signal 6. The [PSI worker](../runtime/ikernel-gpuhost/src/pressure.rs)
opens `/proc/meminfo` once, rereads 4 KiB into stack storage per notification
and requires complete data with less than 12% available. Turnip compile-time
reclaim works without PSI permission. Host and Android build checks passed.
SM-S928B 0.1.92 logged `memory pressure: PSI reclaim armed`, proving
registration only. No forced OOM. For an authorized S25 Ultra fix
comparison check repeated Settings
launches and closes, continued presents and allocation errors. Resolution
remains unproven.

See [native surfaces, compilation and power](gpu-native.md) and
[the original device notes](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/gpu-paths.md#native-ikernel-graphics) for supporting evidence.

### Shared region, pressure and writeback

On SM-S928B a Geekbench 7.1.0 Metal run exhausted a 40,239,104-byte allocation
three times. Linux reported a global OOM kill of Geekbench on the retry while the
GPU host was already purging bionic. The first run's log does not distinguish
fragmentation from exhaustion.

- The host picks the smallest free span in the shared Reims region that fits the
  size and alignment. A refusal logs total free bytes, largest span and alignment.
  Live buffers stay in place.
- On the S24 Ultra with Turnip, KGSL and one iKernel display the host requests a
  [sparse 2 GiB region](../runtime/ikernel-gpuhost/patches/reims-vgpu/README.md#sparse-region-for-single-display-ikernel).
  It reserves no physical RAM. Grants beyond the original usable space are counted
  against a fresh `MemAvailable` sample, keeping both the One UI reserve and 12%
  free. An unavailable reading blocks extra grants.
  `ikernel-gpu-wide-region=0` restores the 1 GiB layout on the next switch.
- The PSI worker acts at or below `ram-session-reserve` (passed to both native
  processes as `ONEIOS_RETURN_RESERVE_BYTES`) or below 12% available.
  `rvg_android_reclaim_unused`, where present, requests an idle pool trim and
  purges Reims' jemalloc heap. Bionic reclaim runs independently. A trim request
  does not measure bytes freed.
- The IOSurface memory file is registered with Reims so eligible pages can be
  imported on demand. Without sealing Reims gets the mapping alone. A driver that
  rejects the import still uses synchronized copies.
- Android releases idle Vulkan allocations after three seconds when a memory class
  holds over 64 MiB of spare capacity beyond its reserve. Allocations in use or
  awaiting retirement stay.
- Writeback compares eight bytes at a time and writes only changed bytes the other
  side left untouched. Contiguous file mappings merge runs of at least 256 KiB on
  the completion thread and up to three helpers before the baseline lock is
  released. Potentially aliased mappings stay ordered. Compute dispatches merge
  only the shader's writable slots. A host regression with a 4 KiB output cut
  completion comparisons from 270,336 to 4,096 bytes.

To verify, check the complete Metal result and the host and kernel logs for
allocation refusals and OOM victims.

## Gunyah guest plug-in

For iOS 27.3 `24C69` only the Gunyah guest kit carries this [hook set](../userland/metal/hooks/iPhone18,2-24C69.json).
Cache UUID `5ECB9505-32B9-32AF-BB5B-EEE0FF200944` keeps 24B156 options 129
and 159. `CA_FP16_MIN_HEADROOM` moved from `debug_values[81]` to `[83]`.
Built and checked against pinned source December 19, 2026. Guest untested.
See [Gunyah](gunyah.md).
