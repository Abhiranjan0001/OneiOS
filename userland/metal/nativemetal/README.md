# NativeMetal for hosted XNU

<a id="nativemetal-unixnunativemetal-nativeadrenometalv2"></a>

[Guest build](../README.md) · [Native iKernel alternative](../../../docs/gpu-paths.md#native-ikernel-graphics)

## Pipeline

`NativeAdrenoMetalV2` runs inside backboardd, SpringBoard and apps.

1. `NativeAdrenoMetal.bundle` loads `NativeAdrenoMetalV2.mm` and [OneiOS hooks](OneiOSHooks.mm).
   `cpp/air-to-nir` lowers AIR 2.9 through static Mesa NIR to Adreno IR3
   with an atomic v3 disk cache.
2. `rust/metal-plan` and `cpp/pm4-a740` emit 740/750 PM4 indirect buffers
   with UBWC 4.0. The bundle links no Metal2Vulkan, Vulkan, Turnip or libLLVM.
3. `rust/backend-xnu-adreno` submits through `AGXDeviceUserClient` type
   `0x4149` (`DROIDVM_VIRTGPU_OPEN_TYPE`) → DroidVMVirtioGpu3D → virtio-gpu → [xnuhost drm2kgsl](../../../docs/gpu-host.md)
   → `/dev/kgsl-3d0`.

## Pinned sources (`scripts/setup/get-references.sh`)

| Checkout | Revision and license |
| --- | --- |
| `external/UniXNU-NativeMetal` | [24d15979](https://github.com/UniXNU/NativeMetal/commit/24d15979cf470f90b312c2c5db42f41a80638e0b), BSD-2-Clause-Patent |
| `external/mesa-unixnu` | [85fda3b36405](https://gitlab.freedesktop.org/mesa/mesa/-/commit/85fda3b36405bcaea8bffc64aa4f2651dc90770d), MIT/Mesa, NIR and freedreno IR3 archives only |

## Patch series (`userland/metal/nativemetal/patches/`)

The [builder](../../../tools/oneios-tool/crates/oneios-tool/src/build_nativemetal.rs)
applies individual patches in filename order.

1. [Transport](patches/0001-xnuhost-virtgpu-transport.patch) implements
   `XnuAdrenoTransport` in `virtgpu.rs`. `VirtGpuChannel` mirrors Turnip's
   `tu_knl_darwin_virtgpu` with `DROIDVM_VIRTGPU_*` and `MSM_CCMD_*`.
   `IoKitAdrenoTransport::open` tries it if `0x4147` is unavailable.
   `ONEIOS_NM_VIRTGPU=1` forces it and `0` disables it. `MockVirtGpuOps`
   exercises A750 `0x43051401`.
2. [iOS 27 integration](patches/0002-ios27-compat-publish-and-clients.patch)
   adapts `MTLBarrierScopeRenderTargets`, `MTLResourceStorageModeManaged` and
   `textureBarrier`. `nm_check_publish_marker()` supports the flat iOS bundle
   and hosted 0039's sibling `NativeAdrenoMetal.clients` allowlist.

[Target hook data](../hooks) supplies addresses to BacklightMode, DisplayWide,
ScreenRecord, DisplayLinks and SnapshotFormat alongside the upstream frontend.

## Build and fallback commands

Fetch missing references with `scripts/setup/get-references.sh UniXNU-NativeMetal mesa-unixnu`.
Use the [guest commands](../README.md) for source, tests and bundles. `--metal-rt`
also selects RT for `oneios-tool build all --profile 24B156` and an explicitly
authorized `oneios-tool release VERSION --skip-tests`.

## Rollback and device validation

[December 20 host checks](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/gpu-paths.md#hosted-xnu-graphics)
covered workspace, transport and CLI. Signed `arm64e-apple-ios27.0` 24B156
bound 603/603 symbols, 18,503,056 bytes, CDHash
`8994b73d70c1dd73c968bd731ec0e93041f48b65`. No S24 Ultra boot for this build.
Require [A/B evidence](../../../CLAUDE.md#verification) before changing a shipping
default. For authorized rollback restore the [saved add-on and trust](../../../CLAUDE.md#existing-phone-installations).
