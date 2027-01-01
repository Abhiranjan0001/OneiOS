# Native HDR presentation

**Experimental, host-tested only.** Native iKernel defaults to SDR. [S24 Ultra
boots 22 and 23](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/hdr.md) imported XB24, with `HELLO 1440x3120 fourcc AB24` and
`fourcc XB24 modifier 0x0000000000000000` on Boot 22. Neither proves HDR.

## What qualifies

For an authorized test, `ikernel-hdr=1` enables negotiation. Preserve the
[existing setting](../CLAUDE.md#existing-phone-installations) for rollback.
All gates must pass.

1. [KMS discovery](../runtime/xnuhost/src/display/kms/hdr.rs) requires checksummed
   EDID with digital depth ≥10 bits or HDMI 30-bit deep color, CTA BT.2020 RGB
   **and** YCC, static metadata type 1 and PQ or HLG. Require `Colorspace=BT2020_RGB`
   as an available option, `max bpc` supporting 10, initially empty
   `HDR_OUTPUT_METADATA`, AB30 on both active planes if split, and a completion
   fence. Leave connectors already using BT.2020 RGB alone.
2. The direct window tests a disposable RGB10A2 buffer with atomic `TEST_ONLY`
   for SDR and each candidate without displaying it. Failure, timeout, missing
   callback or missing Vulkan format leaves the SDR swapchain available.
3. Patched `libreims_vgpu.so` needs `A2B10G10R10_UNORM_PACK32` with
   `SRGB_NONLINEAR` on the private [Android Vulkan window](https://android.googlesource.com/platform/frameworks/native/+/refs/heads/main/vulkan/libvulkan/swapchain.cpp).
   It carries raw UNORM. KMS handles signaling outside Android composition.
4. The [final swap](../runtime/ikernel/src/iosurface.rs) must be non-planar,
   zero-offset `l10r` or `RGhA`. Under the selector 27/trap 9 lock, iKernel
   snapshots attachment bytes 59/60 as CICP 9/16 (PQ) or 9/18 (HLG).
   Stock backboardd tagging remains unverified. Main10, YCbCr matrix, XR,
   untagged FP16 and 8-bit framebuffers cannot establish the transfer.
5. `kPresent` scalar four and `RgfxPresentSurface.flags` carry 2 or 4.
   An unfenced SDR present uses three scalars. Event-bearing presents use
   seven, including transfer (zero for SDR), event, value and timeout.
   Reims tags the sampled RGB10A2Unorm,
   BGR10A2Unorm or RGBA16Float hold. A color stage, host cursor or overlay
   suppresses it. Scope the callback to synchronous render-thread present.
   [Scanout](../runtime/ikernel-gpuhost/PROTOCOL.md) keeps tag, AB30 frame and
   acquire fence together through replacement and busy retries.

## Panel transitions and limits

Commit frame, BT.2020 RGB, 10 bpc limit and [HDR metadata](https://docs.kernel.org/gpu/drm-kms.html#standard-connector-properties)
atomically. Unspecified mastering and content-light fields stay zero.
The first SDR or black lock/teardown frame restores connector values.
Retry before dropping DRM master. Steady flips remain nonblocking.

A rejected live HDR commit releases the fenced frame and withdraws that
transfer for the connection. Later frames with that tag drop. Return to SDR
content or restart with `ikernel-hdr=0`. Restore prior settings after the test.

Vendor-only SDE/DSPP or missing EDID leaves DSI on SDR. Samsung pipelines
remain unverified. No tone mapping, mixed composition, synthesized tags,
dynamic metadata, Dolby Vision or CPU conversion. Backlight, thermal policy,
Android advertisement, guest XR, AImageReader and hosted XNU stay unchanged.

## Build and verification

For a requested build use `oneios-tool build ikernel rust gpuhost gpu --gpu-parts lib`
and a matching [xnuhost runtime](build/runtime.md). A [targeted update](build/v54.md#update-a-stopped-native-v54-root)
needs `xnuhost`, `ikernel`, `ikernel-gpuhost` and `libreims_vgpu.so` together.
No image or kernel rebuild. Historical Android ARM64 builds and xnuhost check
passed. Host tests covered attachments, negotiation, fences, split planes,
both fence positions, invalid EDID, replacement, failed flips and restoration.

For device evidence compare SDR → reference PQ → HLG → SDR, lock, wake and
return. Compare `frame:`, `touch:` and `thermal:` with SDR.

- `display: KMS HDR connector=... AB30 transfer mask=...` and
  `AB30 KMS TEST_ONLY transfer mask=...` must include the target (0x2 PQ,
  0x4 HLG, 0x6 both, zero unsupported).
- Require actual `fourcc AB30` imports, `KMS color committed fb=... transfer=BT2020 PQ`
  or `BT2020 HLG` at content boundaries and `transfer=SDR restored` on exit.
- Verify connector readback and panel color and luminance with reference
  patterns. Buffer precision and successful commits alone are insufficient.
