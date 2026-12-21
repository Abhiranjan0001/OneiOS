# NativeMetal V2 on KGSL (Galaxy Tab S9)

[UniXNU/NativeMetal](https://github.com/UniXNU/NativeMetal) is a direct Metal to Adreno 740/750 driver:
`NativeAdrenoMetalV2` (Objective-C frontend) -> `air-to-nir` (AIR -> NIR -> IR3, no LLVM) -> `metal-plan` ->
`pm4-a740` -> a GPU backend. It has no metal2vulkan, Vulkan or Turnip layer, unlike the NativeMetal pin our
`NativeAdrenoMetal.bundle` builds today (Droid-VM/NativeMetal b0d6a07: Metal -> metal2vulkan -> Turnip, `docs/gpu.md`).

Its backends sit behind `metal_plan::GpuBackendPrimitives` (Contract 1: `allocate_or_import`, `make_gpu_visible`,
`make_cpu_visible`, `submit`, `wait`, `retire`). Upstream has `backend-xnu-adreno` (UniXNU's own XNU GPU driver)
and `backend-linux-msm` (freedreno's `/dev/dri/renderD128`). Neither runs on the Tab S9, whose Android kernel
drives the GPU through Qualcomm KGSL (`/dev/kgsl-3d0`).

## What we add

`userland/nativemetal-v2/patches/`, applied in order to the pin in `.github/workflows/nativemetal-kgsl.yml`
(`NATIVEMETAL_REV`, currently `24d1597`):

1. `0001` `backend-android-kgsl`: Contract 1 over KGSL. GPU objects come from `IOCTL_KGSL_GPUOBJ_ALLOC`, are
   mapped at `id << PAGE_SHIFT` and addressed by `IOCTL_KGSL_GPUOBJ_INFO`; submits are `IOCTL_KGSL_GPU_COMMAND`
   on one draw context (the flags OneiOS's NativeAdreno host uses); fences are that context's timestamps, waited
   with `IOCTL_KGSL_DEVICE_WAITTIMESTAMP_CTXTID`; faults are `KGSL_PROP_GPU_RESET_STAT` and `EPROTO`/`EDEADLK`/`EIO`.
   Owned-coherent buffers are write-back + IO-coherent (write-combined if KGSL refuses). UBWC and external
   imports are refused for now. `BackendKind` gains `AndroidKgsl = 3`. Host tests: ioctl numbers and struct
   sizes against `msm_kgsl.h`, timestamp wrap, millisecond rounding, the PM4 type-7 header, the chip check.
2. `0002` `pm4-runner --kgsl`: the NMRP server (`runner-tablet`) picks drm/msm or KGSL by node, so upstream's
   `nm-harness` smoke tests run unchanged on the tablet. `--kgsl-selftest` is a harness-free check: one
   `CP_MEM_WRITE` into a fresh buffer, submitted, waited and read back.
3. `0003` `nm-harness` links the NDK's libc++ (static) when built for Android; the workflow builds
   `cpp/pm4-a740` with the NDK's clang++ (`CXX`, `AR`).

## Building

CI only for now: the `nativemetal-kgsl` workflow runs the host tests and uploads `pm4-runner` and `nm-harness`
for `aarch64-linux-android` (artifact `nativemetal-kgsl-aarch64-android`). This is a bring-up build; once the
backend passes on the tablet it moves into `oneios-tool build` (the one Rust build interface), and the workflow
calls that.

## Running on the tablet (Android, no iOS session)

```sh
adb push pm4-runner nm-harness /data/local/tmp/nm/
adb shell su -c '/data/local/tmp/nm/pm4-runner --probe-only /dev/kgsl-3d0'
adb shell su -c '/data/local/tmp/nm/pm4-runner --kgsl-selftest'
adb shell su -c '/data/local/tmp/nm/pm4-runner --kgsl --serve 127.0.0.1:7400'   # then, in another shell:
adb shell su -c '/data/local/tmp/nm/nm-harness --rpc-smoke-3d 127.0.0.1:7400'
```

Proof lines: the probe's `chip_id_matches_a740: true`; the self-test's `"pass":true`; `nm-harness` results.

## Status

Host-tested in CI only; not yet run on the tablet. Next after the harness passes: build the V2 Metal bundle for
iPadOS 27 and run it in place of `NativeAdrenoMetal.bundle` for one app.
