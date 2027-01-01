# External references

[Port credits](../CREDITS.md) · [Graphics engines](gpu-paths.md) · [Hardware](hardware.md) · [Licenses](#5-licences-and-rules)

## Find the active revision

| Source of truth | Scope |
| --- | --- |
| [Kernel pins](../kernel/pins.sh) | XNU `ac9718f` (`xnu-12377.121.6`), the four source repositories, Linux toolchain pins and the AppleKeyStoreState override |
| [Reference tables](../scripts/setup/get-references.sh) | Main build inputs and research checkouts under `external/`. Extra entries are optional. |
| [Submodules](../.gitmodules) and `git ls-files --stage` | `app` (akshaynexus/OneOS `f09d403`), `userland/OneInstaller` (denis0001-dev/OneInstaller `30a127f`), [iDroid](#native-runtime-reference-pin), [AppleAuthStore and iOSStore](#account-and-store-sources) |
| [Guest builders](build/guest.md), [iKernel](#native-runtime-reference-pin) and [Gunyah](../tools/oneios-tool/crates/oneios-tool/src/build_gunyah/mod.rs) | Backend-specific pins. Gunyah uses separate crosvm `da64725`, virglrenderer `b6c49d3`, virtio-media `3fe8fb5` and host-module revisions. |

Use the reference script for sources and `oneios-tool build fetch PROFILE` for image inputs.

1. From a Git checkout, run `scripts/setup/get-references.sh -l` to compare pins.
2. Fetch missing entries by name (`scripts/setup/get-references.sh XnuPrelink`),
   without arguments for the main table or with `-a` for both tables.
3. Recheck with `-l`. Existing directories stay untouched. For `differs`,
   preserve local work and fetch into an empty `REF_DIR`. The script also
   verifies the KB fixture commit and blob in existing directories.

## Apple Music compatibility

- [UniXNU/UniXNU-sheng](https://github.com/UniXNU/UniXNU-sheng) reports Apple Music via MusicBridge (EME)
  on macOS 27.3, Xiaomi Pad 6S Pro 12.4 (SM8550). It lists native FairPlay separately.
- [cheditx/apple-music-rust](https://github.com/cheditx/apple-music-rust) covers Apple Music, FairPlay and SAP in Rust.

## Kernel and driver survey

The [November 10, 2026 survey](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/references.md#kernel-and-driver-survey)
targeted hosted XNU on Galaxy S24 Ultra (SM8650 “pineapple”, Cortex-X4/A720/A520
with PAC, Adreno 750, GKI 6.1), iPhone18,2 iOS 27.0.1 `24A446`.
Linux owns GMU, SMMU, UFS, DSI and radios. The guest uses virtio-mmio to
reach KGSL, SurfaceFlinger, evdev, AAudio and sockets through xnuhost.

## 1. Why hosted XNU uses virtio-gpu

Droid-VM ran iPadOS 27.0.1 `24A446` on a OnePlus Pad Pro (“5567”, OPD2404,
6.1.118, KGSL `0x43051401`, GPU ID 6770). Its `droidvm-meta-repo/PROGRESS.md`
reported Metal and hardware video encode/decode on November 4, then
MetalCheck 41/41, GFXBench completion and correct UI blur on November 8.
`plans/IOS_DRM2KGSL_MIGRATION.md` sections 0 and M6 describe the path.

```text
 Metal app -> NativeMetal plug-in -> metal2vulkan -> Turnip (darwin backend, tu_knl_darwin_virtgpu)
   -> IOKit user client 0x4149, methods 0x7200+ (NativeAdreno/DroidVMVirtgpuABI.h)
   -> guest kernel: UniXNU-droidvm package/DroidVMVirtioGpu3D.cpp (virtio-gpu, DRM native context, capset 6)
   -> host: virglrenderer src/drm/drm2kgsl/drm2kgsl_renderer.c (msm wire protocol served on KGSL ioctls)
   -> /dev/kgsl-3d0
```

Droid-VM retired its `crosvm --droidvm-gpu` KGSL proxy (`0x4147`) on
October 25. With the same MetalCheck result, GFXBench ALU 2 rose from
about 22 to 50 fps. `UniXNU-droidvm/package/DroidVMGpu.cpp` stubs the
hardware classes. OneiOS added the 3D transport to its former 2D device.
[Hosted XNU](gpu-paths.md#hosted-xnu-graphics) now defaults to
NativeAdrenoMetalV2 on Adreno. The optional [native iKernel driver](gpu-paths.md#native-ikernel-graphics)
uses `0x4147` for a different ABI.

## 2. Component sources

### GPU (Metal on the Adreno 750)

| Layer | Upstream files | Pin | License | OneiOS use |
| --- | --- | --- | --- | --- |
| Host: KGSL | `src/drm/drm2kgsl/drm2kgsl_renderer.c`, `msm_kgsl.h`, with virglrenderer's `drm_context`, `drm_fence`, `msm/msm_proto.h` | `virglrenderer` 7e17c8e (Droid-VM, `wip/hackintosh`) | MIT | [drm2kgsl-sys](../runtime/xnuhost/drm2kgsl/build.rs) patches copies and builds the renderer with selected virglrenderer and Mesa utilities. [Rust adapter](../runtime/xnuhost/src/gpu3d_kgsl.rs). |
| Host: device model | `devices/src/virtio/gpu/{protocol.rs,virtio_gpu.rs,boot_pool.rs}`, `rutabaga_gfx/src/virgl_renderer.rs`, `aarch64/src/fdt.rs` (the drm-host pool node) | `crosvm` f82707d | BSD-3-Clause | [virtio_gpu.rs](../runtime/xnuhost/src/virtio_gpu.rs) follows capset 6, `CTX_CREATE`, `RESOURCE_CREATE_BLOB` (HOST3D, HOST3D_GUEST + `CREATE_GUEST_HANDLE`), `MAP_BLOB` / `MAP_INFO_POOL` and `SUBMIT_3D` ring fences. |
| Guest kernel: transport and user client | `package/DroidVMVirtioGpu.cpp`, `DroidVMVirtioGpu3D.cpp`, `DroidVMVirtioGpuDisplay.cpp`, `DroidVMGpu.cpp`; `ipados27/scripts/build-droidvm-gpu.py`, `link-droidvm-gpu-sources.py` | `UniXNU-droidvm` f9121cd (already in `kernel/pins.sh`) | BSD-2-Clause-Patent | [The kernel builder](../tools/oneios-tool/crates/oneios-kernel/src/build_oneios_gpu.rs) adapts the transport and user client. The scripts describe the upstream build. |
| Guest kernel: accelerator | `NativeAdrenoUserClient.cpp`, `NativeAdrenoPublish.cpp`, `NativeAdrenoSubmit.cpp`, `NativeAdrenoMemory.cpp`, `NativeAdrenoAccelerator.cpp`, `DroidVMVirtgpuABI.h`, `NativeAdrenoABI.h` | `NativeAdreno` 627836d (= `drivers/Adreno740` of the kernel base 62d0b11) | MIT | Use the virtio subset. The GMU, SMMU, ring and firmware sources target sheng. |
| Guest kernel: policy | `droidvm-gpu-sandbox-first.patch`, `droidvm-gpu-grant-apps.patch`, `droidvm-surface-gpu-wait.patch`, `droidvm-osmetaclass-adopt-superclass.patch`, `zzw-native-sandbox-grant-patterns.patch` | `UniXNU-droidvm` | BSD-2-Clause-Patent | [Ordered patch series](../kernel/device/patches/xnu-12377/series) |
| Hosted default (`NativeAdrenoMetalV2`) | `objc/NativeAdrenoMetalV2`, `cpp/air-to-nir`, `cpp/pm4-a740`, `rust/metal-plan`, `rust/backend-xnu-adreno`, `rust/native-metal-v2-ffi` + `userland/metal/nativemetal/patches/` | `UniXNU-NativeMetal` `24d15979` ([UniXNU/NativeMetal](https://github.com/UniXNU/NativeMetal)) | BSD-2-Clause-Patent | Standalone Adreno 740/750 AIR → NIR → IR3 + PM4 via `0001-xnuhost-virtgpu-transport.patch` (`0x4149` / drm2kgsl). No metal2vulkan, Turnip or libLLVM. The initial `arm64e-apple-ios27.0` cross-build had host tests only. |
| Static NIR/IR3 | `libnir.a`, `libfreedreno_ir3.a`, `libir3encode.a`, `libir3decode.a`, `libisaspec.a`, `libcompiler.a`, `libfreedreno_common.a`, `libmesa_util*.a`, `libblake3.a` | `mesa-unixnu` `85fda3b36405` ([Mesa](https://gitlab.freedesktop.org/mesa/mesa)) | MIT | Static compiler dependencies of `cpp/air-to-nir`. Excludes the Vulkan driver. |
| Plug-in (fallback `rt`/`624bab3`) | `NativeAdrenoMetalPlugin.mm`, `NativeBridgeMetalFrontend.mm`, `bridge/`, `shaders/`, `tools/` | `NativeMetal` b0d6a07 (= `drivers/AdrenoMetal` of the kernel base) | MIT | Re-identify QuartzCore and RenderBox hooks per [iPhone shared cache](gpu-metal.md#quartzcore-hook-identity). Upstream method in `macOS-DroidVM/docs/TODO-gpu.md`. |
| Native iKernel translator | metal2vulkan `2d78d33a` | [steelbrain/metal2vulkan](https://github.com/steelbrain/metal2vulkan/commit/2d78d33a4aeacb7a25ba39c3d42dea265a008d6a) | GPL-2.0 / LGPL-3.0 parts | Built by `oneios-tool build ikernel gpu` from the [iDroid GPU lock and manifests](#native-runtime-reference-pin). |
| Legacy translator | metal2vulkan `624bab3` (`development`), initial `patches/metal2vulkan/0001..0038` | steelbrain/metal2vulkan, `Droid-VM-UniXNU` 62d0b11 `scripts/data/gpu-metal-vulkan-inputs.json` | GPL-2.0 / LGPL-3.0 parts | `external/metal2vulkan` (~1.8 GB with fixtures). OneiOS adds `userland/metal/m2v-spare-command-pools.patch` and `m2v-idle-memory.patch`. |
| `rt` translator | `metal2vulkan-runtime` 0.2, `userland/metal/rt/patches` (initially 0001–0038) | steelbrain/metal2vulkan `d8735b75` (`development`) | GPL-2.0 / LGPL-3.0 parts | `oneios-tool build guest metal-rt source` uses the same clone and a worktree in `out/m2v-rt/src`. See [rt](../userland/metal/rt/README.md). |
| Turnip | `patches/mesa/*`, including `turnip-darwin-kmd`, `turnip-darwin-virtgpu`, `-virtgpu-resets`, `-lazy-bos`, `-bo-slot-before-reuse` and A8xx backports | [Droid-VM/mesa](https://github.com/Droid-VM/mesa) `cecc0e9` (`mesa-droidvm`, `droidvm`), `scripts/data/adreno-compiler-inputs.json`. `gpu-metal-vulkan-inputs.json` references upstream `c823a83e` and 30 patches in `Droid-VM-UniXNU`. | MIT | Mesa lists A750 (`0x43051400` family). Check for phone-side `9452b5e9090` (BR-only `RB_CCU` writes) if KGSL reports `CP: AHB bus error` each frame. See `plans/ACCEPTANCE_REPORT_20260816.md`. |
| Tests | `package/metalcheck`, `package/gfxprobe`, `package/gfxbench` | `UniXNU-droidvm` | BSD-2-Clause-Patent | Upstream acceptance tools for Metal and GFXBench. See [hosted GPU tests](gpu-kernel.md). |
| NativeAdreno compile checks | PM4 encoding and page-table types from the kernel base's `kits/` | [AdrenoPM4](https://github.com/UniXNU/AdrenoPM4) `282606b`, [ArmSmmu4K](https://github.com/UniXNU/ArmSmmu4K) `83969cd` | AdrenoPM4 MIT. Check ArmSmmu4K separately. | Compile [hosted GPU sources](../kernel/patches/oneios-hosted/gpu/). |

Use [oneios-tool](build/guest.md) for builds. Upstream scripts
`scripts/build-turnip-darwin.py`, `build-adreno-metal-plugin.py`,
`build-adreno-metal-bridge.py` and `add-gpu-plugin-data.py` document the fallback.
After `5d725aeec` replaced the runtime, `6462199fa` lacked 47 types and accepted
only 1 of 51 bridge patches. See [legacy and rt](gpu-metal.md#legacy-translation-and-mobile-rendering).

| Resource | Upstream contract in `drm2kgsl_renderer.c` (header, lines 300–1020, 2419, 2821, 2880) and crosvm |
| --- | --- |
| VBO per context | `KGSL_MEMFLAGS_VBO`, `IOCTL_KGSL_GPUMEM_BIND_RANGES`. Droid-VM's SM8650 returned 128 GiB in 64 client slices of 2 GiB. [Samsung needs import headroom](gpu-kernel.md#41-why-the-first-s24-ultra-import-ran-out-of-memory). |
| DMA buffers | Seal guest RAM memfd with `F_SEAL_SHRINK`. Import `/dev/udmabuf` windows via `GPUOBJ_IMPORT` (`KGSL_USER_MEM_TYPE_DMABUF`). Host BOs use `/dev/dma_heap/system`. |
| Fences | Guest fence numbers become `KGSL_CONTEXT_USER_GENERATED_TS` timestamps. |
| Responses | 16 KiB per context from 8 MiB in `/arm-io/virtio-gpu` `drm-host-pool` (`UniXNU-droidvm/ipados27/scripts/make-droidvm-adt.py`, crosvm `--pre-alloc drm-host-mb=8`). |
| Controls | `DRM2KGSL_PRIORITIES=3` (separate render-server ring), `DRM2KGSL_PWR_CONSTRAINT`, `NCTX_NO_WAITTS`. |

### Frame rate and camera sources

| Ours | Taken from | File license | Adaptation |
|---|---|---|---|
| `userland/metal/DisplayLinks.inc` | [qiumochen/UniXNU-zizhan](https://github.com/qiumochen/UniXNU-zizhan) 42629e5 `userland/ui_compat18.c` `display_link_rates` (itself from hakios 7caa457) | SPDX MIT in the file (the repo's LICENSE is BSD-2-Clause-Patent) | the in-process animation manager's display links at the panel's rate; matched by part of the class name for iOS 27's AnimationKit, all three link makers hooked |
| `userland/metal/SnapshotFormat.inc` | [rafsanbasunia/ios-garnet](https://github.com/rafsanbasunia/ios-garnet) f6276db `userland/src/inject_sb.c` `snapshot_output_format` | MIT (the HakiOS authors; `userland/src/` of its two-licence LICENSE) | SpringBoard saves app snapshots as JPEG or PNG instead of ATX. |
| `userland/camera/OneiOSCaptureDevice.c` `post()` | [jesvi-eulah/Jesvi-iOS](https://github.com/jesvi-eulah/Jesvi-iOS) a13e406 `userland/src/camera_device.c` `post()` | MIT (the HakiOS authors) | the stream's Start and Stop notifications |

The zizhan ASTC changes (`73df2a4`, `e3be892`) and 60–120 Hz Core Animation
interpretation informed `astc=` with NativeMetal's layout and `sheng-vsync-min`.
No code came from those changes.

### Galaxy A56 Xclipse 540

[Hosted iOS 16.5](a56-gpu.md) uses an experimental Radeon path.
Galaxy A-series iKernel remains unsupported.

| Layer | Source | Pin | License | OneiOS use |
| --- | --- | --- | --- | --- |
| Metal on Gallium, no Vulkan | `tools/mesa/air/` (AIR frontend, `air_metal.c`), `userland/src/redwoodmetal.m`, `metal_plugin.plist` | `Jesvi-iOS` a13e406 (main table) | MIT (outside `xnu/`; `xnu/` is APSL) | Adapted to radeonsi from Panfrost with notices preserved. The source port kept CoreAnimation off Metal. Exclude `prebuilt/` and upstream tools. |
| Host: amdgpu native context | `runtime/xnuhost/amdgpu/src/amdgpu_renderer.c`, `src/gpu3d_xclipse.c` (commit `e7d56f2`) | `OneiOS-A56` c83b9ca (main table) | MIT per file (the repository states none) | Rust rewrite in [gpu3d_amdgpu.rs](../runtime/xnuhost/src/gpu3d_amdgpu.rs). |
| Guest: amdgpu virtio, radeonsi, ACO | `src/amd/common/virtio`, `src/virtio/vdrm`, `src/gallium/drivers/radeonsi`, `src/gallium/winsys/amdgpu` | `mesa-droidvm` cecc0e9 | MIT | Built for Darwin arm64 (iOS 16.5) with a Darwin vdrm backend over `DroidVMVirtgpuABI.h` |
| Guest: libdrm for Darwin | `xf86drm.h`, `include/drm`, `amdgpu/` (the VA manager) | libdrm 2.4.133, the release Mesa's `subprojects/libdrm.wrap` pins (sha256 checked; fetched by `userland/metal-amd/build.sh`, not by `get-references.sh`) | MIT | Headers and libdrm_amdgpu built for iOS 16.5; the DRM calls are `src/oneios/oneios_drm.c` of the Mesa patches (a56-gpu.md 3) |
| Research only | Pixel 6a Panfrost on Darwin, HakiOS XNU, Mali for XNU | [pixelios-kernel](https://github.com/PixOS-Project/pixelios-kernel) `f084ce5`, [pixelios-userland](https://github.com/PixOS-Project/pixelios-userland) `d5b2079`, `hakios-xnu-kernel` `62e09f8`, [mapple_gpu_mali](https://github.com/open-mapple/mapple_gpu_mali) `f893fed` | Pixel sources MIT. GitHub detected no HakiOS license. See row 18 for the README terms. Mali GPL-3.0. | No code copied. |

### Display

| Upstream files or settings | Source | License | OneiOS use |
| --- | --- | --- | --- |
| `NativeLegacyDisplay.cpp`, `NativeMobileDisplay.cpp`, `NativeGOPPresenter.cpp`, `OriginalMobileFramebufferABI.h` under `IOMobileFramebufferLegacy`. Upstream `ipados27/scripts/build-droidvm-legacy-display.py` with `legacy-display-24A446.json`. | `NativeMobileDisplay` ed08bd4, UniXNU/GopFramebuffer fork (`drivers/GopFramebuffer`) | BSD-2-Clause-Patent | [Display generator](../tools/oneios-tool/crates/oneios-kernel/src/build_oneios_display.rs) stages Legacy and GOP with per-build iPhone layouts. |
| `package/DroidVMVirtioGpuDisplay.cpp` (scanout client: retains each IOSurface's pages until `RESOURCE_UNREF`), `LegacyDisplayProbe.cpp` | `UniXNU-droidvm` | BSD-2-Clause-Patent | `virtio_gpu.rs` handles scanout. |
| Boot arguments `offline-legacy-*`, `droidvm-display-hz=120`, `ca-triple-buffer=1`, `offline-legacy-unit-scale` | `UniXNU-droidvm/ipados27/board.toml` `[payload] kernel_args` |  | Use the iPhone18,2 @3x scale (`device-iphone18,2.toml`). The iPad rule is @2x. |
| Host scanout without a copy: `plans/SCANOUT_INPUT_REWIRE.md`, `DISPLAY_PIPELINE_DECOUPLING.md`; the guest frame is a dma-buf the host presents | `droidvm-meta-repo` a18ec72 | GPL-2.0-or-later (docs) | Design reference only. The original zero-copy AHardwareBuffer/SurfaceControl proposal assumed a directly presentable KGSL import. See [actual display paths](../runtime/display/README.md). |

### Input

| Upstream files or settings | Source | License | OneiOS use |
| --- | --- | --- | --- |
| `NativeHidInput.cpp` (digitizer, Home/side buttons, keyboard, pen) under the original IOHIDFamily; `ipados27/scripts/build-droidvm-hid-input.py`, `hid-device-24A446.json`, `package/HidInputProbe.cpp` | `NativeHidInput` 24f1f3f (UniXNU/ShengHidInput arm64e for iPadOS 27). The feed's 5f3a37c targets arm64 iOS 17. | BSD-2-Clause-Patent | [Hosted HID](../kernel/patches/oneios-hosted/hid/README.md) uses `OriginalHidDeviceABI.h`. Only discriminators match the iPad fixture. Recompute addresses. |
| `IOHIDFamily/IOHIDDevice.h`, `IOHIDDeviceTypes.h`, `IOHIDDevice.cpp`, `IOHIDEventDriver.cpp`: the declarations `OriginalHidDeviceABI.h` is reduced from, and what the family does with a report | `IOHIDFamily` e31e90a (apple-oss-distributions, tag IOHIDFamily-2238.120.5, the OS profile's pin) | APSL-2.0 | Reference for the header and HID boot failures. No compiled sources. |
| `package/DroidVMVirtioInput.c` (virtio-input: multi-touch protocol B, pen, trackpad, keys, motion sensors, vibrator), `DroidVMMotion.c`, `DroidVMSensorProcessor.cpp` | `UniXNU-droidvm` | BSD-2-Clause-Patent | [virtio_input.rs](../runtime/xnuhost/src/virtio_input.rs) delivers events from `/dev/input/event*`. |
| Boot arguments for iOS 27: `sheng-touch-split` (the touch screen must be a HID device of its own: backboardd takes digitizer events only from a Digitizer service) | `UniXNU-droidvm/ipados27/board.toml` |  | Separate from iPad-specific `DroidVMTrackpadHid.inc` and `AppleTopCaseDriverV2` roots. See [S Pen and Pencil recognition](hardware-input.md#7f-s-pen). |
| Sensor, GNSS, haptics host notes | `droidvm-meta-repo/todo/input-sensors.md` | | Reference |

### Audio

| Upstream design | Source | License | OneiOS use |
| --- | --- | --- | --- |
| `package/DroidVMAudio.cpp` publishes `Speaker` and `Mic` as routable `IOAudio2Device`s for VirtualAudio. `DroidVMVirtioSnd.c` carries 48 kHz S16 in 240-frame periods. | `UniXNU-droidvm`, built by `ipados27/scripts/build-droidvm-devices.py` | BSD-2-Clause-Patent | [Hosted XNU audio](hardware-audio.md#hosted-xnu-timing) has its own virtio-snd and AAudio bridge plus an [Actuator](hardware-haptics.md) device. Compare crosvm `devices/src/virtio/snd/` and the unpinned DroidVM app's GPL-3.0 AAudio helper. |
| Why UID "Codec" is the wrong target, DSP chain notes | `droidvm-meta-repo/todo/audio-media.md`, `macOS-DroidVM/docs/k27-audio.md` | | Reference |
| `kMinDb`, `toDb` implement −36 × (1 − s)² dB. At ⅓ and ½ volume, about −16 and −9 dB versus −42.5 and −32 dB on the earlier linear −64…0 dB range. | [UniXNU/UniXNU-sheng](https://github.com/UniXNU/UniXNU-sheng) c8f92b2 `hal/ShengAudioPlugIn.c` 204-210 (iPadOS 27.0.1 24A446) | BSD-2-Clause-Patent | [Speaker curve](hardware-audio-capture.md#speaker-volume) in staged `DroidVMAudio.cpp` (`staged/audio.rs`, `fix-audio-curve`, `oneios-audio-curve`). |

### Network

| Upstream design | Source | License | OneiOS use |
| --- | --- | --- | --- |
| `package/DroidVMVirtioNet.c` (virtio-net transport, interrupt-driven receive), `DroidVMVirtioEthernet.cpp` + `DroidVMVirtioNetIf.cpp` (IOEthernetController on IONetworkingFamily-177: `en0`, DHCP by iOS itself) | `UniXNU-droidvm` | BSD-2-Clause-Patent | [Stage the transport](../tools/oneios-tool/crates/oneios-kernel/src/build_oneios_net.rs) with multicast receive. OneiOS supplies its own controller for `en0`. |
| `package/DroidVMWifi.inc`: an `IO80211Controller` with no radio so wifid and Settings have a Wi-Fi interface; `droidvm-wifi-ssid=NAME` shows one joined network | `UniXNU-droidvm`; request layouts from `UniXNU-sheng` `package/WifiNet.cpp` (extra table) | BSD-2-Clause-Patent | Reference. The [hosted station](hardware-wifi.md#hosted-radio-and-frame-path) uses real SSID, signal, scan results and `AF_PACKET`. Private subnet modes use tap and NAT. |
| IONetworkingFamily-188's headers (`IOEthernetController.h`, `IOEthernetInterface.h` and what they include), to compile subclasses of the kernelcache's original classes | [apple-oss-distributions/IONetworkingFamily](https://github.com/apple-oss-distributions/IONetworkingFamily) `bb910e2` (tag `IONetworkingFamily-188`), cloned by `oneios-tool kernel gen net` into `out/sources/IONetworkingFamily` | APSL 2.0 | Compare each vtable slot with the [kernelcache layout](../kernel/patches/oneios-hosted/net/README.md) at build time. |
| The supplicant's stable AIDL interface, version 2 (method order = transaction codes, parcelables' fields), and libbinder's wire format (`Parcel.cpp`, `Status.cpp`, `Stability.cpp`) | AOSP `hardware/interfaces/wifi/supplicant/aidl/aidl_api/android.hardware.wifi.supplicant/2` (hash `5e5c6d9e...`, the one the phone's supplicant answers), `frameworks/native/libs/binder` | Apache 2.0 | Independent implementation in `runtime/bridges/wifi/supplicant.rs` and `runtime/bridges/hal/{aidl,binder}.rs`. |
| 24A446's association request (656 bytes) and ASSOC_DONE event (540 bytes), the ASSOCIATE_RESULT codes 9 and 21, the key ciphers 6 and 10 | `UniXNU-sheng` `package/WifiNet.cpp` (6bc0ce1), a driver that joins real networks on this OS build | BSD-2-Clause-Patent | Layouts and numbers taken into `kernel/patches/oneios-hosted/net/OneiOSWifi.cpp` |
| The Skywalk UART pipe iOS 27's bluetoothd opens (`com.apple.uart.sk.bluetooth`: the control's options, the kernel pipe provider, the ring rules) | [UniXNU/QcaBluetooth](https://github.com/UniXNU/QcaBluetooth) `986d631` `src/qbt_transport.c` (from daimile2's Renoir XNU Bluetooth); `native-ios27.md` for what its bluetoothd adapter changes | APSL-2.0 (that file; the repository's Linux parts are GPL-2.0 and are not used) | [oneios_bt_sk.c](../drivers/bluetooth/oneios_bt_sk.c) (APSL-2.0) uses the bridge transport. The phone HAL owns the controller. Exclude GENI UART, firmware and bluetoothd patches. |

#### Switch AWDL sources

[brunostjohn/ios-on-switch-lmao](https://github.com/brunostjohn/ios-on-switch-lmao) `fdf962b832` (`main`)
reports AirDrop on iOS 27, Nintendo Switch (Tegra X1 / BCM4356). The repository LICENSE is
GPL-2.0-only. `SwitchAppleID`, `SwitchLocation`, `NativeKeyStoreEvents`,
`NativeMobileDisplay`, `SwitchBluetooth/SwitchCoex.h` and `SwitchWLAN/awdl/*`
carry per-file `SPDX-License-Identifier: BSD-2-Clause-Patent`.
`test/switch_apple_frames.h` supplies [MIT fixtures](../drivers/net/awdl/test/apple_frames.h).
OneiOS ported BSD-2-Clause-Patent driver files only. It copied no GPL-2.0-only sources.

| Audited Switch changes | OneiOS integration |
| --- | --- |
| Clean-room C11 `drivers/SwitchWLAN/awdl/*`, `SwitchWLANAwdl*.{cpp,c,h}`, RFC 1042 jumbo MPDUs (`0b26efb5b8`) | [drivers/net/awdl](../drivers/net/awdl/) and `kernel/patches/oneios-hosted/net/OneiOSAwdl*.{cpp,c,h}` for `awdl0`. |
| NECP `SIGNING_IDENTIFIER` drop-flag `0x08` retry (`0150b66424`) | [0113](../kernel/patches/oneios-hosted/0113-necp-signing-identifier-retry.patch) |
| `drivers/SwitchBluetooth/SwitchCoex.h` (`fcb9e9c885`, `f9dfdec090`, `a841150da5`) | [Bluetooth LE scan limits](../drivers/bluetooth/oneios_bt_coex.h) select `NONE`, `AWDL_5G` or `2G` via `oneios_awdl_active()` and `oneios_awdl_infra_freq()` for 5 GHz / 2.4 GHz coexistence. |
| Audit also included `d2895be2d8`, `689af8c5a9`, `9e92dc2526` and `b215cb3f18` | Wildcard versus peer registrations, `"wifip2pd,wifid"` grant, role-only election logs, compile-gated `SWITCH_AWDL_TCP_TRACE`, AirDrop/`_asquic` priority packing, clean-room `offload_af`/`offload_data`. |

`runtime/bridges/wifi/awdl.rs` uses Samsung/Google Wonder 1.5/1.6 in place
of Broadcom firmware hooks. The November 28–29 and December 7 imports had
host coverage only. See [later device evidence](hardware-airdrop.md).

### Kernel, CPU, storage, power

| Upstream component | Source | License | OneiOS use |
| --- | --- | --- | --- |
| XNU base and iPadOS 27 patch series | `Droid-VM-UniXNU` 62d0b11, `UniXNU-droidvm` f9121cd (both in `kernel/pins.sh`) | BSD-2-Clause-Patent | Kernel base and board patches. See [additional kernel notices](../kernel/NOTICE.kernel). |
| PAC facts for this SoC: all three core types pass (`ID_AA64ISAR2` APA3=5, GPA3=1; SVE and SME hidden) | `droidvm-meta-repo/plans/IPADOS27_BUMP.md` |  | Preserve arm64e and PAC. |
| Disks: `NativeVirtioBlock` + patches `ipados27/patches/VirtioMmioBlock/0001..0006`, `DroidVMDataStore.c`, `DroidVMSourceStorage.cpp`, `build-droidvm-source-storage.py`, root policies (`build-droidvm-root-policies.py`) | `UniXNU-droidvm`; UniXNU/VirtioMmioBlock, RamBlock, VerifiedRoot | BSD-2-Clause-Patent | [Rust virtio-blk](../runtime/xnuhost/src/virtio_blk.rs) |
| `DroidVMBattery.cpp` (goldfish battery -> `IOPMPowerSource`), `DroidVMCpufreq.c` (XNU's perf-control class -> host uclamp per vCPU thread) | `UniXNU-droidvm`; device side `crosvm/devices/src/bat.rs`, `virtcpufreq_v2.rs` | BSD-2-Clause-Patent / BSD-3-Clause | [OneiOSBattery](../drivers/battery/README.md) receives bridge messages instead of polling goldfish. [Board cpufreq](booter-devices.md) adapts per-vCPU uclamp. Upstream governor response was 0.2–7 ms versus 40–116 ms. |
| `AppleKeyStoreState`, `SoftwareAES` (`DroidVMSoftwareAES.cpp`, `SoftwareAES-24A446.S`), `KeyStoreProbe.cpp`, `KeyStoreWrap.inc` | UniXNU components in `external/Droid-VM-UniXNU/drivers/`, plus `UniXNU-droidvm`. `drivers/SoftwareAES` 4a45326. | BSD-2-Clause-Patent | `kernel/lib/stage.sh` and the Rust builder fetch `AKS_COMMIT` 25b0619 over the older `AppleKeyStoreState` gitlink. Neither driver has a reference-table entry. |
| Video codecs: `DroidVMVTHost.cpp`, `DroidVMVTParavirt.cpp`, `DroidVMVirtioMedia.c` over virtio-media | `UniXNU-droidvm`; Droid-VM/virtio-media `32d7366` | BSD-2-Clause-Patent | [Codec archive](../kernel/patches/oneios-hosted/codec/) and [MediaCodec helper](../runtime/bridges/encoder/README.md) enable [VideoToolbox HEVC and CMPhoto HEIC](hardware-video.md). Edit 7 adapts `96e8c1f` (lateautumn233, completion interrupts) and `2cd4c8e` (HuJK, either ADT interrupt name and polling fallback), both after `f9121cd`. |
| iPhone identity on iOS 27: `profiles/os/ios-27.0.1-24A446-iphone17,1/profile.toml` | `UniXNU-shennong` 363cc77 (extra table) | none stated: read only | Compare prelink pins and roots with `kernel/unixnu/profiles/os/ios-27.0.1-24A446`. The surveyed board stopped in `_arm_init`. |
| Debug shell and tools in the guest | `ownervisor` 65fc2c7, `applebox` 6e3b471 | MIT / Apple open-source licences | Direct (userland overlay, owner trust bundle) |

The [hosted software key store](../kernel/patches/oneios-hosted/keystore/README.md)
provides compatibility without a SEP. `25b0619` supplies state, selector 31
configuration DER and 43 software reference keys using `native_aks_device_id`.
OneiOS retains RFC 5649 per-class [AES](../kernel/patches/oneios-hosted/aes/)
wrap/unwrap (10/11), v8 bag UUID (23) and migration replies (34/93).
Droid-VM's `KeyStoreWrap.inc` adds only a header.

## 3. Ranked survey

Ranks reflect relevance to hosted S24 Ultra. Device results are upstream
reports from 2026. Survey revisions can differ from build pins.

| Rank | Upstream and revision | License | Result and relevance |
| --- | --- | --- | --- |
| 1 | [Droid-VM/UniXNU-droidvm](https://github.com/Droid-VM/UniXNU-droidvm) f9121cd `wip/hackintosh` | BSD-2-Clause-Patent | Gunyah/crosvm guest drivers for GPU, display, input, audio, net, disks, battery, cpufreq and codecs, plus XNU patches and ADT. SM8650/A750 and SM8850/A840 hosts. iPadOS 27.0.1 reached the home screen with Metal, sound, networking and persistent Data. |
| 2 | [Droid-VM/virglrenderer](https://github.com/Droid-VM/virglrenderer) 7e17c8e `wip/hackintosh` | MIT | msm protocol over A7xx/A8xx KGSL. Measured on SM8650 and adapted for xnuhost. |
| 3 | [Droid-VM/NativeAdreno](https://github.com/Droid-VM/NativeAdreno) 627836d | MIT | Guest user client, memory and ABI headers for virtio-gpu. Its native code targets A740/SM8550. |
| 4 | [Droid-VM/NativeMetal](https://github.com/Droid-VM/NativeMetal) b0d6a07 | MIT | Turnip plug-in. MetalCheck 41/41 on A750, WebGL 2 and WebGPU samples. Recheck iPhone hooks. |
| 5 | [Droid-VM/UniXNU](https://github.com/Droid-VM/UniXNU) 62d0b11 `wip/droidvm` | BSD-2-Clause-Patent | Build base for row 1. XNU arm64e series, Mesa and metal2vulkan patch sets and build scripts. |
| 6 | [Droid-VM/NativeMobileDisplay](https://github.com/Droid-VM/NativeMobileDisplay) ed08bd4 | BSD-2-Clause-Patent | Working IOMobileFramebuffer backend, vsync and direct scanout. |
| 7 | [UniXNU/ShengHidInput](https://github.com/UniXNU/ShengHidInput) 24f1f3f | BSD-2-Clause-Patent | iOS 27 digitizer, buttons and keyboard with `sheng-touch-split`. |
| 8 | [Droid-VM/crosvm](https://github.com/Droid-VM/crosvm) f82707d `wip/hackintosh` | BSD-3-Clause | Working virtio models used as references for Rust devices in xnuhost. |
| 9 | [Droid-VM/droidvm-meta-repo](https://github.com/Droid-VM/droidvm-meta-repo) a18ec72 `wip/hackintosh` | GPL-2.0-or-later with extra permissions | SM8650/8750/8850 plans, measurements and guest Mesa patches. `plans/IOS_SUBSYSTEM_ANDROID_FEASIBILITY.md` recommends a small ABI test bed. |
| 10 | [Droid-VM/macOS-DroidVM](https://github.com/Droid-VM/macOS-DroidVM) 77f7614 | none stated: read only | macOS 27 desktop. xnu-12377 port notes, GPU TODO, vtpv contract and Linux toolchain layer. |
| 11 | [Droid-VM/gunyah_host_mod](https://github.com/Droid-VM/gunyah_host_mod) 44e8ae5 | GPL-2.0 | GKI 6.1/6.6/6.12 Gunyah sharing and 6.1 `udmabuf`. OPD2404 6.1.118 worked. Module loading depends on the device. |
| 11a | [UniXNU/XnuPrelink](https://github.com/UniXNU/XnuPrelink) 9b950f2 (`get-references.sh XnuPrelink`, `external/XnuPrelink`) | see repo | [Rust matcher and fileset emitter](../kernel/prelink/README.md) track this pin. `2b7baca` retargeted `<stub>.original` branches missed by submodule `b74ed7c` (507 stubs past the collection). `f1d80d3` and `9b950f2` bound iPhone18,2 24A446 imports. |
| 11b | [UniXNU/XnuPrelink](https://github.com/UniXNU/XnuPrelink/commit/e1b222b7403073fbfd79fedbcbbb2632a313abbd) e1b222b (`external/XnuPrelink-kb-fixtures`) | see repo | [KB fixture](port-handoff/kb-fixtures.md) for 26C5035r, missing in `9b950f2`. Fetched alongside the engine for 24A446 and 24B156 pairing. |
| 12 | [UniXNU/UniXNU](https://github.com/UniXNU/UniXNU) 1446f44 (survey head 00f47f6) | BSD-2-Clause-Patent | Upstream of row 5. DarwinBoot, XnuPrelink, VerifiedRoot, AdrenoMetal, Adreno740, AirNir and AdrenoPM4. Native Metal worked on sheng (SM8550/A740). The survey found no SM8650/A750 component. |
| 13 | [YX2748198202-lab/UniXNU-shennong](https://github.com/YX2748198202-lab/UniXNU-shennong) 363cc77 | none | Bare-metal SM8650 stopped in `_arm_init`. Compare iPhone17,1 iOS 27.0.1 profile only. |
| 14 | [lonzzi/UniXNU-houji](https://github.com/lonzzi/UniXNU-houji) 99beb10 | mixed | Bare-metal SM8650/A750 GMU and command submission ported from A740. iOS 16 desktop had frame drops and color faults. |
| 15 | [SM8650 boards](#bare-metal-sm8650-boards) | BSD-2-Clause-Patent or none | UEFI, UFS, touch and Wi-Fi on giulia. At best a CPU-rendered iOS 16 or iPadOS 17 desktop. |
| 16 | [ediwiuwj/tahoe-on-linux](https://github.com/ediwiuwj/tahoe-on-linux) 2595c97 | MIT | macOS 26 x86_64 on Linux. User-space BSD and Mach trap translation (original approach 1a) ran launchd as PID 1, about 400 services and WindowServer. |
| 17 | [YahiaAngelo/vphone-linux](https://github.com/YahiaAngelo/vphone-linux) 9c75e88 | see repo | QEMU on PC ran Apple ParavirtualizedGraphics via reims-vgpu and metal2vulkan. Original fallback reference. |
| 18 | [oosexgang/hakios-xnu-kernel](https://github.com/oosexgang/hakios-xnu-kernel) `62e09f8` | MIT for its own work, APSL-2.0 for what extends XNU or came from HakiOS (its README "Licence"; GitHub detects none) | HakiOS loader and drivers on SM7325, xnu-8796 and iOS 16.5. `hakios-metal` without Vulkan reached 110 fps in page swipes on A642L. See [separate storefront revisions](#account-and-store-sources). |
| 19 | [dipa-studio/ios-sweet](https://github.com/dipa-studio/ios-sweet) 45263be and its forks | MIT | SM7150 and other bare-metal targets reached the iOS 16 home screen on xnu-8796. CPU rendering, no PAC userland or GPU via Linux. |
| 20 | [DenialOfGravity/ios-redfin](https://github.com/DenialOfGravity/ios-redfin) 23019ab4 `main` (cefcd91 `redfin-int`) | MIT | Pixel 5 SM7250, iOS 16.7.16. Sensors, automatic brightness, cameras, two-way audio and App Store sign-in, purchases and downloads. See [sensor sources](#sensor-sources) and [store hooks](#account-and-store-sources). |
| 21 | [coreycusick/ios-guacamole](https://github.com/coreycusick/ios-guacamole) 53e6c5e `ios27` | MIT (camera files HakiOS MIT) | SM8150 OnePlus 7 Pro speakers and November 18 live preview/photos. iOS 27.2 `userland/camera/` FigCaptureDevice plug-in and `capture_hooks.c` graph startup informed the [camera port](ports-2026-11-25-hw.md). |
| 22 | [brunostjohn/ios-on-switch-lmao](https://github.com/brunostjohn/ios-on-switch-lmao) `fdf962b832` `main` | GPL-2.0-only repository with BSD-2-Clause-Patent driver files and MIT fixtures | [Switch AWDL sources](#switch-awdl-sources) |

### Bare-metal SM8650 boards

- [tycykp/UniXNU-OnePlus-Ace5](https://github.com/tycykp/UniXNU-OnePlus-Ace5) aaa100d
- [kerrinz/UniXNU-zorn](https://github.com/kerrinz/UniXNU-zorn) ef13dcc
- [Asultop/UniXNU-NX769J](https://github.com/Asultop/UniXNU-NX769J) 2a265af
- [loolooc/UniXNU-meizu21](https://github.com/loolooc/UniXNU-meizu21) f6b6aab
- [Axiang-dev/UniXNU-caihong](https://github.com/Axiang-dev/UniXNU-caihong) 1e3d718
- [SangLuoCN/UniXNU-Nubia-Z60U](https://github.com/SangLuoCN/UniXNU-Nubia-Z60U) df60483
- [peiyuesheng666/UniXNU-PHY120](https://github.com/peiyuesheng666/UniXNU-PHY120) 0dfaf5f
- [Fearless109/hakios-sm8650](https://github.com/Fearless109/hakios-sm8650) ea80367

### Sensor sources

[The hardware survey](ports-2026-11-25-hw.md) covers camera, Bluetooth and audio too.
See [sensor credits](../CREDITS.md#sensors-and-auto-brightness) and [later phone checks](hardware-input.md#7i-motion-ambient-light-pressure-and-proximity).

| Source and file | License | Integration |
| --- | --- | --- |
| DenialOfGravity/ios-redfin 23019ab4 `phone/sensors/sns.c`, `pb.c`, `sensor.c`, `test_sensd.c`, `phone/wifi/qmi.c` (Copyright (c) 2026 dipa-studio) | MIT | `runtime/bridges/sensors/sns.rs`, `pb.rs`, `mod.rs`, `tests.rs` (MIT): Qualcomm SEE client, QMI service 400 and protobuf over Linux `AF_QIPCRTR` |
| ios-redfin `23019ab4`, `xnu/patches/1298-redfin-auto-brightness-true-tone.patch` and SPU HID `0971`/`0972` | MIT | `drivers/brightness/OneiOSALSDevice.cpp` (MIT) reposts within 15 ms of wake. `kernel/patches/oneios-hosted/hid/OneiOSALSEvents.cpp` uses 0971's usage pairs and illuminance `setIntegerValue`. Upstream 1298 also covered True Tone. |
| Droid-VM/UniXNU-droidvm f9121cd `package/DroidVMMotionHid.inc`, `DroidVMSensorProcessor.cpp`, `DroidVMMotion.c` (row 1, the pinned checkout) | BSD-2-Clause-Patent | staged into the HID archive by `oneios-tool kernel gen hid` (`staged/hid_motion.rs`: the compass kind, frame-driven ticks, the transport's magnetometer axes) |
| UniXNU/ShengHidInput 24f1f3f `NativeHidInput.cpp` (row 7): the event driver's vtable copy with its 220 checked discriminators | BSD-2-Clause-Patent | `kernel/patches/oneios-hosted/hid/OneiOSALSEvents.cpp` wraps the light sensor's event driver the same way (the table exported from the staged copy) |
| jesvi-eulah/Jesvi-iOS a13e406 `userland/src/inject_sensors.c` (pinned in `scripts/setup/get-references.sh`) | MIT (`userland/`) | what CoreBrightness checks on an ALS service (Built-In, VendorID 0x5ac, `ALSCurveInfo`, field 0xC000B): `drivers/brightness/OneiOSALSDevice.cpp` |

### Account and store sources

[Credits](../CREDITS.md#other-ports-code-taken-file-by-file) maps the files
and SPDX headers. [SAPD](sapd.md) covers integration. December 2026 import
checks were host-only.

| Upstream and revision | License | Scope |
| --- | --- | --- |
| oosexgang/hakios-xnu-kernel (row 18) | MIT for its own injection code. See row 18 for XNU and inherited work. | `62e09f8` is the optional November 25 survey checkout. The December 3 storefront kit used `63fc2b4` (`inject_mescal.m`, `inject_store.c`, STOREFRONT switches). The [Rust builder](../tools/oneios-tool/crates/oneios-tool/src/build_sapd.rs) now defaults to `507298ae`. `scripts/sapd/build.sh` is a wrapper. |
| DenialOfGravity/ios-redfin (row 20) | MIT, Copyright (c) 2026 dipa-studio | [Store hooks](../CREDITS.md#apple-id-sign-in-and-app-store-hooks) from `phone/store/sapd/libmescal.m` cover AppStore/accountsd/appstored, SSV/Mescal, purchases and STDRDL/STDQ downloads with iOS-version `externalVersionId` lookup. |
| [majd/ipatool](https://github.com/majd/ipatool) v2.7.0 | MIT | `internal/sap` SAP/Mescal state machine (CoreFP under Unicorn) independently implemented in Rust for `tools/sapd`. Source of `patches/unicorn-ios.patch` and asset offsets. |
| [EFForg/apkeep](https://github.com/EFForg/apkeep) 3356f13 (v1.1.0; `get-references.sh Apkeep`, `external/Apkeep`) | MIT | [oneios-tool corefp fetch](../tools/oneios-tool/crates/oneios-corefp/src/fetch.rs) follows `src/download_sources/apkpure.rs`. APKPure versions GET (`x-cv`/`x-sv`/`x-abis`/`x-gp`) yields URLs newest first. Stream GETs because HEAD returns 405. When Apple Music is absent, retain the first APK/XAPK with `lib/arm64-v8a/libCoreFP.so` for `image corefp-place --apk`. Discard other builds. Never install the mirror APK. |
| [UniXNU/AppleAuthStore](https://github.com/UniXNU/AppleAuthStore) `ceacc01` (`anisetted/`, `compat/`, `sapd/`, `kernel-pager/`, `patches/xnu/`, `scripts/`, `tests/`) | MPL-2.0 (per-file MIT on `anisetted/{unixnu_anisetted.mm,anisetted_http.h}`, `compat/*`, `kernel-pager/*`, `tests/*`) | Original iOS 27 Apple ID, iCloud, App Store and FairPlay integration without a Secure Enclave. [File map](../CREDITS.md#native-apple-id-and-fairplay-with-appleauthstore-and-iauth) covers Anisette/ADI, `fpdec`, Absinthe/NAC, Android CoreFP, AuthKit, AMFI, `csops` and hosted pager patches 0136–0139. |
| [apple-auth/apple-auth](https://github.com/apple-auth/apple-auth/commit/e8d4002c6eb51944d5aa05b0f45d035205939e0b) v0.1.6 `e8d4002` (`get-references.sh apple-auth`, `external/apple-auth`) | MIT | ADI / GrandSlam Anisette / Store-AMD / MD / KBSYNC (`src/adi/*`, `src/store/core.cpp`, `src/crypto/crypto.cpp`). `oneios-tool build guest anisette` applies the submodule patch `AppleAuthStore/anisetted/apple-auth-store-v1-md.patch` and builds `libapple_auth_adi.a` for `oneios-anisetted`. The clone stays outside Git. |
| [tiann/iauth](https://github.com/tiann/iauth/commit/88c16e9be61b92914ad474b30f35a6ed5fa58670) `88c16e9` | GPL-3.0-or-later | KernelSU author’s iDroid `src/idroid_nacd.mm` and `src/auth_compat.mm` for iOS 27 sign-in/sign-out. Xiaomi 17 ran iCloud/App Store without Mac or `adb reverse`. The Unicorn ARM64 `AppleAccount` path uses a synthetic Mac identity for `X-MMe-Nas-Qualify`. |
| [WindySha/iOSStore](https://github.com/WindySha/iOSStore/commit/9883225cbacb7af257477d009eaa2ef1dda2abba) `9883225` | MIT | HTTP Range IPSW/AEA/APFS and split dyld cache v5 `__LINKEDIT` export (`assets/{dyld_export,sap_system_os}.cpp`) → `tools/oneios-tool/crates/oneios-sapd/src/nac_fetch.rs` (`oneios-tool sapd nac-fetch`, `oneios-image`). arm64e Mach-O loader, PAC stripping, prelinked trampolines and `SapShims` (`sap/{machimage,arm64_compat,sap_prelinked,sap_shims}.cpp`) → `tools/sapd/corefp/nac_arm64.cpp`. |
| WindySha/iOSStore `9883225`, `userland/fairplay/iOSStore` submodule | MIT (per-file SPDX kept) | The FairPlay IPA decryption engine (`app/src/main/cpp/fairplay/*.cpp`, `fairplay/current/*`, `core/` subset: `plist`, `zip`, `crypto_*`, `der`, `json`, `bytes`, `compress`, `error`, `fmt`, `fs`, `io`, `operation`, `strings`, `timeutil`) and its public vectors (`tests/data/fairplay/`). `oneios-tool build guest fairplayd` builds `oneios-fairplayd`. `userland/fairplay/tests/host-test.sh` also runs via `userland/anisette/tests/host-test.sh` and `kernel/tests/host.sh`. |
| [UniXNU/AppleAuthStore](https://github.com/UniXNU/AppleAuthStore) PR [#12](https://github.com/UniXNU/AppleAuthStore/pull/12) (`39ff0b8`, `Allenwdk/AppleAuthStore`) | MPL-2.0 repo; `redwood_fp_enroll*` GPL-3.0-or-later from GIT-LINCC/nx789j-hakios-ios26, tables from hyperion-cs/appleseum (Apache-2.0) | `userland/anisette/AppleAuthStore` submodule. Zero-VM FairPlay machine authorization (`kbsync`, `commerce/machine/authorize`, keybag, 16-byte `.cred`) without Mac or Configurator. `oneios-anisetted` compiles `AppleAuthStore/anisetted/redwood_fp_enroll.cpp`. |
| [tiann/iauth](https://github.com/tiann/iauth/commit/dc9228b5911317964c0e497ba459767aba7d352a) `dc9228b` / [`9e2a1e3`](https://github.com/tiann/iauth/commit/9e2a1e3) (FairPlay daemon and install hooks) | GPL-3.0-or-later | `src/idroid_fairplayd.mm` and `src/auth_compat.mm` → `userland/fairplay/oneios_fairplayd.mm` and `tools/sapd/compat/OneiOSFairPlayCompat.{h,mm}`, separate from the BSD shim. Loopback `:6968`, `IPATFPA1` `.fpauth` and 16-byte credentials, state under `/private/var/oneios/fairplay`. `OneiOSCompatLogic.h` identifies `installd`. |

For the two gitlinks, run `git submodule update --init userland/fairplay/iOSStore userland/anisette/AppleAuthStore`.
The optional reference checkout for AppleAuthStore points to PR #10. The
submodule uses Allenwdk's PR #12.

**Apple input pin.** Apple `UniversalMac_27.0.1_26A434_Restore.ipsw` (`updates.cdn-apple.com/2026FallFCS/59241290-5d51-4ca8-9df4-31624b9a4eac/`)
supplies the macOS 27.0.1 arm64 framework for `tools/sapd/src/ipsw.rs`.
Keep Apple files in ignored `out/`, never in Git or a release. The CDN path
can rotate. Verify `/System/Library/PrivateFrameworks/AppleAccount.framework/Versions/A/AppleAccount`
by size (`4,771,992 B`) and SHA-256
`3ce4f8abcfadbd1728983b7f55b23098ef2ac14a3ea6f821d43e47dd79bbd145`
from `tiann/iauth@88c16e9` `docs/compatibility.md`.

### Apple sign-in updates (2026-12-26)

- [AppleAuthStore #10](https://github.com/UniXNU/AppleAuthStore/pull/10) ([`6721554`](https://github.com/UniXNU/AppleAuthStore/commit/6721554e9f47249c95f2895f1f7b8e636168aee5), MIT file).
  `OneiOSAppleID.mm` retains the two-argument AuthKit callback and paired iCloud web sign-in fields.
  Use `scripts/setup/get-references.sh AppleAuthStore` for the reference.
- [iAuth #6](https://github.com/tiann/iauth/pull/6) ([`dc9228b`](https://github.com/tiann/iauth/commit/dc9228b5911317964c0e497ba459767aba7d352a), GPL-3.0-or-later).
  `OneiOSSignInCompat.mm` and `OneiOSSignInRetry.h` limit native resets and silent
  renewals only with `ONEIOS_APPLEID_SIGNIN_RETRY_LIMIT=1`. Default throttling
  stalled sign-in with “An Unknown Error Occurred”. Preserve failures and never
  replay cached success. Use `scripts/setup/get-references.sh iauth` for the reference.

### The ios-sweet fork network

On November 10 the API counted 900 forks and listed 492. Filtering descriptions,
forks and stars found no Galaxy S24, SM8650 or Adreno 750 target.

| Group | Survey findings |
| --- | --- |
| Nearby chips | `LumenMarch/ios-nuwa` (SM8550), `palazik/ios-dodge` (SM8750, xnu-8796), `xNekom/ios-mondrian` and `vizPilot/ios-b4q` (SM8475). |
| Samsung | `syncmodz/ios-s9` 646570b (Galaxy S9, SDM845, MIT) reached a CPU-rendered home screen after TWRP flashed `boot`. `tomaswarner/ios-dm3q` (S23 Ultra, SM8550) and `vizPilot/ios-b4q` (Z Flip 4) retained upstream READMEs without boot evidence. Also `chenzikang/z3q-port`, `dmyslisz/ios-a71` and Exynos `ios-great-exynos`, `ios-o1s`, `ios-z3s-opus`. |
| Samsung UniXNU | `kmu1757/UniXNU-y2q` (Tab S7+/S20+, SM8250, iPadOS 18.7), `RigoLigoRLC/unixnu-adreno6xx` (Tab S7 FE, A642L). The surveyed Samsung ports require an unlocked bootloader and replace Android. |
| Emulators | `lgrachov/ios-qemu`, `alxb421/ios-vm` and `MRHRTZ/ios-emulator` use iOS 16 on QEMU's virt board. |
| `iOSPlus10/scripts/setup/get-references.sh` | ios-flame, ios-sailfish and hackios used bare-metal iOS 16 Mesa freedreno + EAGL shims. UniXNU-pong (A730) and UniXNU-sheng (A740) pioneered native Turnip on XNU before Droid-VM. The UniXNU-zeta non-PAC cache rewrite is out of scope. Also Bergamota/Chlorophyll, ios-topaz and ios-apollo. |

[Portsmith-iOS](https://github.com/Chromitsune/Portsmith-iOS) `8794f29`
listed eight SM8650 boards among 265 `ports/catalog/unixnu-devices.toml`
records (row 15 and houji forks). None listed Metal.

### Ports read for the GPU, heat and stability (2026-11-25)

The [GPU survey](ports-2026-11-25-gpu.md) records switches and evidence.
These revisions left the build pins unchanged. Initial ports had no phone
boot. They included Turnip submit splitting (`fb9fb47`,
`userland/metal/turnip-submit-split.patch`), the reflection fix (`3c46b5e`,
`ios metal-stage-edit` frontend) and write-only present buffers
(`cdb297bbf`, Rust rewrite in `runtime/display/src/xhd/present.rs`).

| Upstream revision | License | Finding |
| --- | --- | --- |
| [Droid-VM/NativeMetal](https://github.com/Droid-VM/NativeMetal) `935c468` (`wip/hackintosh`, 153 commits past our b0d6a07) | MIT | purgeable discard, single-sample default, system shader cache, YCbCr planes, wallpaper freeze, the cameracaptured reflection crash fix `3c46b5e` |
| [UniXNU/NativeMetal](https://github.com/UniXNU/NativeMetal) `24d1597` (NativeMetal V2) | BSD-2-Clause-Patent | the direct Metal -> AIR -> NIR -> IR3 -> PM4 driver for Adreno 740/750 (no metal2vulkan, Turnip or LLVM); our KGSL backend and `pm4-runner --kgsl` patch it (`userland/nativemetal-v2/patches`, `docs/nativemetal-v2.md`) |
| [Droid-VM/UniXNU](https://github.com/Droid-VM/UniXNU) `8789b8d` (`wip/hackintosh`, 32 past our 62d0b11) | BSD-2-Clause-Patent | the stack on metal2vulkan `555b13d5` (`421e982`); Turnip's submit split at command buffers (`fb9fb47`, the render-server start hang) |
| [Droid-VM/UniXNU-droidvm](https://github.com/Droid-VM/UniXNU-droidvm) `283f251` (70 past our f9121cd) | BSD-2-Clause-Patent | virtio-media and virtio-snd on completion interrupts (`96e8c1f`, `793bb45`, `2cd4c8e`) |
| [Droid-VM/virglrenderer](https://github.com/Droid-VM/virglrenderer) `2529a9f` (`wip/hackintosh`) | MIT | no guest queue in Android UI's KGSL ringbuffer (`5faa56f`) |
| [Droid-VM/NativeAdreno](https://github.com/Droid-VM/NativeAdreno) `cdaa0bb` | MIT | native sheng driver work only |
| [Droid-VM/droidvm-meta-repo](https://github.com/Droid-VM/droidvm-meta-repo) `1b5dda8` | GPL-2.0-or-later (docs) | PROGRESS.md: the measurements behind the rows above |
| [YumikoHayamato/OneiOS](https://github.com/YumikoHayamato/OneiOS) `273ed5e` (`s25-ultra-sm8750`) | none stated (a fork of this repo) | the display helper's write-only buffers (`cdb297bbf`); XNU in a crosvm VM under Gunyah on the S25 Ultra (`docs/native.md` there) |
| [qiumochen/UniXNU-zizhan](https://github.com/qiumochen/UniXNU-zizhan) `88f4eeb` | BSD-2-Clause-Patent | the GPU's lowest level with the display off (`17ccd80`) |
| [Allenwdk/UniXNU-uke](https://github.com/Allenwdk/UniXNU-uke) `55909f4` (`docs/GPU-IOS27.md`), [Allenwdk/AdrenoMetal](https://github.com/Allenwdk/AdrenoMetal), [UniXNU/AdrenoMetal](https://github.com/UniXNU/AdrenoMetal) | BSD-2-Clause-Patent; MIT; MIT | a 293-entry 24A446 priming list; the "R2507" runtime line |
| [DenialOfGravity/ios-redfin](https://github.com/DenialOfGravity/ios-redfin) `23019ab` (NOTES.md), [oosexgang/hakios-metal](https://github.com/oosexgang/hakios-metal) | MIT | native-driver ideas only; the ALS repost on wake (1298) |
| [superboyyy/hakios-arm64e-dada](https://github.com/superboyyy/hakios-arm64e-dada) `f1ae906` (`gpu2/`) | none stated | nothing new beyond 0101/0102 |
| [kerrinz/UniXNU-zorn](https://github.com/kerrinz/UniXNU-zorn), [tenku-png/UniXNU-caihong](https://github.com/tenku-png/UniXNU-caihong), [alpersamur3/asoft-ios-android](https://github.com/alpersamur3/asoft-ios-android), [UniXNU/UniXNU-sheng](https://github.com/UniXNU/UniXNU-sheng) | BSD-2-Clause-Patent; none; MIT; BSD-2-Clause-Patent | nothing to take for these areas |

## 4. S24 Ultra implementation status

The [original gaps](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/references.md#4-what-the-s24-ultra-still-lacks-that-nobody-has-published)
predated the hosted port. Use these references for current limits.

| Original question | Current implementation and evidence |
| --- | --- |
| User-mode XNU without crosvm or a bare-metal Samsung board | [Hosted XNU](architecture.md) runs XNU in a Linux process and uses the renderer subset described above. |
| One UI 9 KGSL VBO, bind ranges and `/dev/udmabuf` access | OnePlus 6.1.118's `drm2kgsl_renderer_probe` was insufficient evidence. The [S24 Ultra import](gpu-kernel.md#41-why-the-first-s24-ultra-import-ran-out-of-memory) exhausted a 256 GiB aperture. Leave headroom, chunk imports and check SELinux access. See [SVM and heap alternatives](gpu-kernel.md#42-guest-memory-import-options), including `KGSL_USER_MEM_TYPE_ADDR`. |
| iPhone18,2 instead of iPad17,3 or iPad7,1 | Verify [QuartzCore/RenderBox identity](gpu-metal.md#quartzcore-hook-identity), per-build display and HID layouts, @3x scale and Dynamic Island metrics. Hosted XNU runs [CommCenter-noncellular](cellular.md) without a baseband. |
| Presentation without the DroidVM app | [Display helper](../runtime/display/README.md) and SurfaceFlinger paths. |
| Android device models and radio bridges | [Audio](hardware-audio.md), [Wi-Fi and network](hardware-wifi.md), [battery](hardware-power.md) (`/sys/class/power_supply`), [telephony](cellular.md), [GNSS](hardware-radio.md) and [haptics](hardware-haptics.md) distinguish implementation from device evidence. |

## 5. Licences and rules

- Retain per-file notices. Credit adapted code with upstream repository, file
  and commit. [Kernel notices](../kernel/NOTICE.kernel) cover XNU and other
  APSL-2.0 sources, BSD-2-Clause-Patent drivers and Apache-2.0 libfirehose_kernel.
  Some drivers use MIT. Keep the original BSD, CMU Mach, NetBSD and FreeBSD notices.
- Mesa (MIT plus its component licenses) and metal2vulkan (GPL-2.0-or-later
  or LGPL-3.0-or-later) stay in user space, outside `kernel.kc`.
  [Runtime packages](releases.md) have shipped binary guest plug-ins since
  November 24, 2026. The [packager](../tools/oneios-tool/crates/oneios-tool/src/build_package.rs)
  records source URLs, revisions and license texts in `lib/guest/NOTICE` for the
  selected backend. Use `userland/metal/` at the `runtime.json` commit for
  OneiOS patches. The survey did not audit each transitive crate in
  metal2vulkan's `Cargo.lock`. MIT or Apache-2.0 was an unverified expectation.
- Keep GPL material from `droidvm-meta-repo` and `gunyah_host_mod` out of
  MIT files. Treat `macOS-DroidVM`, `UniXNU-shennong`, `hakios-sm8650`,
  `UniXNU-NX769J`, `UniXNU-meizu21` and `UniXNU-PHY120` as read-only.
  The survey found no license.
- The reference script fetches no firmware, proprietary Apple files or release assets.
  `UniXNU/AdrenoFirmware` describes GMU HFI in source and is unnecessary here.
- Change pins in the owning table, update this index and explain the change
  in the commit. Keep each upstream and local patch separate.

## Native runtime reference pin

The GPL-3.0-or-later [iDroid submodule](https://github.com/tiann/iDroid/tree/1a7bdada05131e92e64c99215f5cbeb6381c6528)
at `external/ikernel-oneios` and [IDROID_COMMIT](../tools/oneios-tool/crates/oneios-tool/src/build_ikernel.rs)
both pin `1a7bdada05131e92e64c99215f5cbeb6381c6528`. Update the gitlink and constant together.
These supply the C++ reference, iOS guest sources and tests, and optional Go firmware tool.
The runtime uses Rust `bin/ikernel`. `oneios-tool build ikernel ref` separately
builds the C++ reference. For a stale submodule URL or missing checkout,
preserve local edits before updating the submodule.

```sh
git submodule sync -- external/ikernel-oneios
git submodule update --init --checkout -- external/ikernel-oneios
```

Unless `--src` selects a local source, the [builder](building.md#native-runtime-build-ikernel-and-phone-ikernel) archives the exact commit
from `IDROID_REF`, the submodule, `out/ref/idroid` or `out/ikernel-cache/idroid.git`, in that order.
Missing revisions are shallow-fetched from upstream into the last store. A checkout is optional.

The [GPU builder](../tools/oneios-tool/crates/oneios-tool/src/build_ikernel_gpu.rs)
reads [the lock at 1a7bdada](https://github.com/tiann/iDroid/blob/1a7bdada05131e92e64c99215f5cbeb6381c6528/gpu/sources.lock).
It pairs [Reims 3b899cbd](https://github.com/steelbrain/reims-vgpu/commit/3b899cbdf39314775630789ea9969b660c89e82a)
with [Metal2Vulkan 2d78d33a](https://github.com/steelbrain/metal2vulkan/commit/2d78d33a4aeacb7a25ba39c3d42dea265a008d6a).
Mesa remains at `fe24cbae` and libadrenotools at `8fae8ce2`. Each upstream patch is applied
in [manifest order](port-handoff/gpu-patches.md), followed by the numbered Android
and userland patches. Hosted XNU bridges have separate pins. See
[Native iOS runtime](native-runtime.md) for licensing and driver boundaries.

| Audit | Scope |
| --- | --- |
| December 16 | [Decoder thread priority](https://github.com/tiann/iDroid/commit/8f09d15), [threadgroup addresses on phi edges](https://github.com/tiann/iDroid/commit/58dfe83), [Adreno render area alignment](https://github.com/tiann/iDroid/commit/32bc7ab) and [PanVK host memory imports](https://github.com/tiann/iDroid/commit/a0ccdf0f4ab30422ed59f0c8723cf93fed50dfda). The [queue overlay](../runtime/ikernel-gpuhost/patches/reims-vgpu/0024-apply-queue-policy-after-decoder-hints.patch) applies OneiOS priorities after the upstream hint. |
| [December 18](port-handoff/idroid-ab9709aa.md) | [Present at writer submission](https://github.com/tiann/iDroid/pull/3422) and 68 other GPU patches. Android [defaults](../runtime/xnuhost/src/ikernel_host/run.rs) to `IKERNEL_QUEUE_DISPLAY=1` via `queued-present`, preserving an explicit environment value. |
| [December 19](port-handoff/idroid-225b97ce.md) | 24 more patches at `225b97ce`. `60710777` added the Reims Metal shell test fixture (#3903) and `kqrearm` paired socket filter checks (#3897). |
| [December 21 rebase](https://github.com/tiann/iDroid/pull/4215) | Replaced six local patches and kept ReplayKit, AirPlay, Maps and XR10 fixes in manifest order. |
| [First 117 commits](port-handoff/idroid-2ec513e1.md) after `60710777` | Native ports, earlier equivalents and integration limits. |
| [25 commits after the AirPlay sender](port-handoff/idroid-40914818.md) | Native scheduler, IOKit, motion and GPU helpers. |
| [Next 440 changes](port-handoff/idroid-1a7bdada.md) | Ten through the previous gitlink and 430 more to the current pin. |
