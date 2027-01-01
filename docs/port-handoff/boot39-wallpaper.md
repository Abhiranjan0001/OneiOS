# Boot 39 wallpaper preview and media wake

S24 Ultra [Boot 39](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/boot39-wallpaper.md#what-the-captures-show) included [image writer retry](https://github.com/akshaynexus/OneiOS/commit/0dafc86e8c94c237378e8fc9a20c5a41994be334)
and [IOSurface writer tracking](https://github.com/akshaynexus/OneiOS/commit/8475974e40d371c4af6341de9742409758bf58b5) from [PR 275](https://github.com/akshaynexus/OneiOS/pull/275). It predates the
[Reims 0015 change](../../runtime/ikernel-gpuhost/patches/reims-vgpu/0015-ios-accept-copyable-linear-texture-rows.patch).

| Capture | Observation | Limit |
| --- | --- | --- |
| Control Center | Ten 50 ms present warnings in 6.8 s | Logging samples every 256th timeout after ten. |
| Likely preview interval | Heavy thermal pressure. PosterBoard and BackBoard completion-to-delivery p99 ≤27 ms. Scanout 12/12 in 1.12 s, no drops or release waits. BackBoard used 111.1 ms GPU over 1.2 s. | Few new presents reached scanout. |
| CoreAnimation | `nil linear texture from buffer` appeared 1,245 times for BackBoard and once elsewhere, plus 224 earlier BackBoard records. | Separate clocks and overlapping captures. Several errors can share a frame. |
| Wake after playback | VP9 closed after 1,541 pictures, no drops. Scanout 121/121 in 1.01 s, no drops or release waits. BackBoard and MediaRemoteUI then logged 121 and 120 completions. | Counters cannot explain alternating black and blurred frames. |

## Linear texture layout

Both buffer texture selectors returned nil before serialization if offset
or pitch missed `rgfxAtLinearAlignment`. A 66 × 66 R8 image needs
65 × 96 + 66 = 6,306 bytes in its 16 KiB buffer despite missing 64-byte
pitch alignment. The iOS fallback accepts 16-byte aligned offsets and pitches
for uncompressed 2D color with one level, sample and slice. Wide arithmetic
checks row width and final texel. Reims preserves offset, pitch and span.
Metal2Vulkan’s `Buffer::new_texture` uses direct placement or GPU copies.
Alignment queries, capabilities, scheduling and release waits stay unchanged.

## Host checks

All 1,470 recorded layouts missed Turnip’s ordinary 64-texel alignment.
Formats were inferred from the last row. All passed at recorded and exact
lengths and failed one byte short. `RgfxBuffer.mm` compiled for arm64e after
0014. The portable cases also reject short rows, bad alignment, overflow,
arrays and compressed formats.

The GPU host passed 71 tests and Metal2Vulkan passed 16 on lavapipe.
Two-pattern blits in both directions preserved padding and matched readback
for 23 × 23 RG8 (direct), 66 × 66 R8, 288 × 64 R8 at offset 64,
194 × 237 BGRA8 and 204 × 204 RGBA16Float (GPU copy). This measures
correctness on CPU Vulkan. Adreno timing and the 0015 phone fix remain unverified.

Use patched sources, the pinned Rust toolchain and `VK_DRIVER_FILES` set
to the local lavapipe ICD manifest. Run from the repository root.

```sh
scratch=$(mktemp -d "$PWD/out/linear-test.XXXXXX")
export CARGO_TARGET_DIR="$scratch/target"
rvg=out/ikernel-cache/gpu/src/reims-vgpu
clang++ -std=c++17 -Wall -Wextra -Werror -I "$rvg/guest/bundle/src" \
  -I "$rvg/guest/bundle/tests" -I "$rvg/crates/reims-vgpu-graphics/include" \
  -x c++ - -o "$scratch/layout" <<'EOF'
#include <cassert>
#define CHECK assert
#include "rgfx_linear_layout_tests.hpp"
int main() { rgfxTestLinearLayouts(); }
EOF
"$scratch/layout"
(cd runtime/ikernel-gpuhost && cargo fmt --all --check && cargo test --locked --offline --workspace)
(cd out/ikernel-cache/gpu/src/metal2vulkan &&
  VK_DRIVER_FILES="${VK_DRIVER_FILES:?set the lavapipe ICD path}" METAL2VULKAN_TEST_UNVALIDATED=1 \
  RUSTFLAGS='--cfg m2v_cpu_icd' RUSTC_WRAPPER='' cargo test \
  --locked --offline -p metal2vulkan-runtime --lib -- tests::over:: tests::over_causes:: \
  tests::copy_over:: --test-threads=1)
```

## Phone verification

1. Build `oneios-tool build ikernel gpu --gpu-parts bundle` for the signed
   `out/ikernel/guest/System/Library/Extensions/reims-graphics.bundle/`.
   This leaves the Android libraries and image unchanged.
2. For a matching layout, use the [targeted Reims update](../build/v54.md#choose-the-component).
   For a layout change, obtain approval for a **full runtime replacement**
   and any [guest refresh](../build/v54.md#refresh-guest-policy-and-helpers).
   Back up the complete matching runtime and affected guest files with iOS
   stopped. A partial `ikernel backup` cannot restore a runtime.
3. For the full replacement only, stage a verified complete runtime with
   `oneios-tool phone stage runtime-asis DIR`. Require the signed executable,
   `Info.plist` and `wire-version-3` in `lib/guest/reims-graphics.bundle/`,
   plus matching `lib/guest/reims-graphics.build.json`. Check hashes,
   `prepare-v54 --check` and preflight. On failure restore the saved runtime
   and any changed guest files and repeat the checks.
4. In an [authorized boot](../build/phone.md#boot-an-installed-system),
   edit, cancel and apply a wallpaper. Check poster selection and color,
   CoreAnimation errors, host texture refusals and Mercury faults. Separately
   wake during playback and inspect blur and artwork. Compare `delivery`,
   `the scanout:`, `framebuffer:`, `frame:`, `touch:` and `thermal:`.
