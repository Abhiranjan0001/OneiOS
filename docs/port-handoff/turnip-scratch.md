# Turnip scratch memory and render tables

On 0.1.92, `metal2vulkan-degrade-function-storage-assumed` preceded three
CollectionsPoster clients requesting display information within 14 ms.
[December 15 evidence](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/turnip-scratch.md#evidence) shows shedding at 1,026,184 KiB
available. Three `vkCreateGraphicsPipelines` calls ended with signals 6,
11 and 6 before allocation errors and host signal 6. [Report #326](https://github.com/akshaynexus/OneiOS/issues/326) also
showed the storage note and shedding but ended in signal 9.

The note means estimated vertex or fragment private storage exceeded
16 KiB per invocation. Optimization and spills change actual scratch.
Neither log identifies the shader, final allocation or cause of each signal.

## Coordinate large graphics compiles

A pressure sample can show available memory to three workers before any
allocates. [Speculation controls](s26-compile.md) cannot defer required draws.
[Reims overlay 0021](../../runtime/ikernel-gpuhost/patches/reims-vgpu/0021-coordinate-android-turnip-large-render-compiles.patch) enables [Metal overlay 0017](../../runtime/ikernel-gpuhost/patches/metal2vulkan/0017-coordinate-large-cold-turnip-render-compiles.patch) per Android Turnip
device for stages exceeding the private storage floor or inlined kernel
weight bound. This estimates risk independently of RSS.

When a large compile is active, another first tries the cache with compile
forbidden. Hits complete immediately. Only compile-required waits and
retries, without holding the cache lock. The first collision logs
`waiting for a large cold graphics compile`. Recovered driver signals
release the slot. This covers pipelines and shader libraries. Other work,
linking, compute, submissions and worker count stay unchanged. A cold
first draw may wait longer.

## Scratch and cache ownership

[Mesa overlay 0009](../../runtime/ikernel-gpuhost/patches/mesa/0009-turnip-grow-private-scratch-safely.patch) publishes buffer and layout together after successful
allocation. Previously capacity advanced before growth and a failure
exposed a freed or null buffer. Idle storage can be released before growth.
On failure retain shared capacity. Destroy failed shader variants and
suballocations. Release all acquired stages on interrupted compiles.

Use IR3's 512-byte stride for the first request over 16 KiB. Grow small
or still-shared large buffers geometrically. Keep 4 KiB per-SP alignment
and per-wave doubling. Check `a6xx.xml` field widths and compute totals
in 64 bits. In a synthetic six-SP, 4,096-fiber test, 17,000 bytes required
17,408-byte stride and 408 MiB versus 32,768 and 768 MiB. Neither size was
observed on device.

With `VK_PIPELINE_CREATE_FAIL_ON_PIPELINE_COMPILE_REQUIRED_BIT`,
[Mesa overlay 0010](../../runtime/ikernel-gpuhost/patches/mesa/0010-turnip-release-partial-cache-probes.patch) releases earlier stage hits when a later stage or
retained NIR misses before returning `VK_PIPELINE_COMPILE_REQUIRED`.
Regular compiles and successful hits retain normal ownership.

## Reproduction and verification

Use the [pinned toolchain](gpu-patches.md#replay-and-verify) without
`TURNIP` override. The [host test](../../runtime/ikernel-gpuhost/tests/turnip_scratch.cc) extracts the real driver branches
and simulates allocation failure and reference counts.

```sh
oneios-tool build ikernel gpu --gpu-parts sources,lib,driver
(cd out/ikernel-cache/gpu/src/metal2vulkan && cargo test --offline -p metal2vulkan-runtime --lib large_render_tests)
src=out/ikernel-cache/gpu/src/mesa/src/freedreno/vulkan
dest=$(mktemp -d)
sed -n '/^tu_setup_pvtmem(/,/^}/p' "$src/tu_shader.cc" > "$dest/tu_setup_pvtmem.inc"
sed -n '/^   if (!cache_hit) {$/,/^      }$/p' "$src/tu_pipeline.cc" > "$dest/tu_cache_probe.inc"
c++ -std=c++17 -Wall -Wextra -Werror -pedantic -fsanitize=undefined \
  -I"$dest" runtime/ikernel-gpuhost/tests/turnip_scratch.cc -o "$dest/test"
"$dest/test"
```

The old driver failed allocation rollback and `"$dest/test" --probe`
partial-hit checks. Patched tests cover retry, shared and idle growth,
zero scratch, distinct layouts, register bounds, totals >4 GiB and hits.
At the original pin isolate driver changes with Mesa through 0008.
To isolate coordination omit Reims 0021 and Metal 0017 and rebuild
library and compiler together.

### December 15 test on SM-S928B

Metal 0017, Reims 0021 and Mesa 0009–0010 preserved 0.1.92 exports.
Metal runtime passed 323 tests (two ignored), including shader selection,
warm hits and first-driver failure among three cold requests.

On iOS 27.2.1 24B156 with Earth Detail active, both graphics caches and
three Mercury preview caches were parked. Opening Settings → Wallpaper →
Add New Wallpaper after ~2 s produced 16, 16 and 17 completions from three
Mercury clients within 51 ms. Available memory was 5,212, 5,277 and
5,552 MiB. Final anonymous RSS samples were 194.9 and 194.7 MiB.
No storage warning or wait appeared. The burst remains unreproduced.

Aegir resumed after dim/wake. All 16,293 presents succeeded without jetsam,
GPU abort or wallpaper pipeline refusal. A separate camera compute refusal
remained. Peak 5 s samples were 96.5 °C SoC and 44.0 °C case. Enforcing
One UI returned in place and all five caches were restored. S25 Ultra
still needs a cold-cache comparison.

## Shared render tables

The phone run predates Metal 0018–0024. A synthetic indexed vertex table
reproduced the storage note. Writable private arrays still use scratch.

| Host input | Through 0017 | With 0018–0020 |
|---|---|---|
| 16 KiB typed | 16 KiB private, no warning | Same |
| 32 or 192 KiB typed | Corresponding private bytes, warning | Zero private bytes, no warning |
| 192 KiB byte-addressed | `Identity(ConstantBlob)` refusal | 300 SPIR-V words, zero private bytes |

- [0018](../../runtime/ikernel-gpuhost/patches/metal2vulkan/0018-back-large-render-blobs-with-device-addresses.patch) binds large vertex and fragment blobs by checked device address.
  Preserve pipeline bytes and digest even with identical shader code.
  [Metal2Vulkan 13d88d6e](https://github.com/steelbrain/metal2vulkan/commit/13d88d6e636b3b8052906604d8ec29a11eb212ec) raised semantics 2477→2478 and artifact format
  633→634. The [current mapping](../../runtime/ikernel-gpuhost/patches/metal2vulkan-base/README.md)
  uses 2533/649. Expect cold compiles after cache changes.
- [0019](../../runtime/ikernel-gpuhost/patches/metal2vulkan/0019-bind-render-tables-for-the-pipeline-lifetime.patch) uploads once per stage to coherent GPU memory. Zero-pad the final
  vector, enforce unpadded bounds and retain through submission completion.
  [0020](../../runtime/ikernel-gpuhost/patches/metal2vulkan/0020-share-large-indexed-render-tables.patch) shares read-only dynamically indexed arrays totaling >16 KiB
  up to 1 MiB per stage. Compute, writes and small constants are unchanged.
- 0021 updates test interfaces. 0022 draws with two pipelines after dropping
  caller handles and compares every pixel. [0023](../../runtime/ikernel-gpuhost/patches/metal2vulkan/0023-address-aligned-render-constant-loads.patch) selects the containing
  word for aligned loads. [0024](../../runtime/ikernel-gpuhost/patches/metal2vulkan/0024-use-narrow-render-table-loads.patch) uses supported byte/halfword loads and
  one trailing zero vector to bound out-of-range reads by address selection.

### Reproduce on the host

Use LLVM `llvm-as`, SPIRV-Tools and Mesa lavapipe. Set `VK_DRIVER_FILES`
to its ICD JSON path. The last test omits the optional Vulkan validation
layer. Translator cases separately use `spirv-val`.

```sh
oneios-tool build ikernel gpu --gpu-parts sources,lib
cd out/ikernel-cache/gpu/src/metal2vulkan
ONEIOS_REQUIRE_RENDER_TEST_TOOLS=1 cargo test --offline -p metal2vulkan --test render_constants
cargo test --offline -p metal2vulkan-runtime --lib -- --test-threads=1
VK_DRIVER_FILES="$VK_DRIVER_FILES" METAL2VULKAN_TEST_UNVALIDATED=1 \
  RUSTFLAGS='--cfg m2v_cpu_icd' cargo test --offline -p metal2vulkan-runtime --lib \
  every_device_draws_with_immutable_render_constants -- --nocapture
```

Five translator cases covered exact bytes, cache round trips, both bounds,
two 12 KiB arrays sharing 24 KiB and compute limits. Android retained
33 exports. Runtime passed 324 (two ignored), lavapipe 17/18. Both builds
counted three triangle barriers against one expected with 0021.

The earlier translator suite passed 2,729 (18 ignored, 11 failures).
Through 0017 it already showed the two-plane blend refusal, 51 differences
in eight fixtures and 674 changed golden cells. The global relocation
counter passed alone serially. Reference values stayed unchanged.

For device comparison keep `libreims_vgpu.so` and `reims-vgpu-compile`
matched. Repeat cold Wallpaper, lock and wake. Check preview pixels,
completions, warnings, available memory, jetsam, SoC, case temperature and
One UI return. Estimated private bytes exclude cached and GPU table memory.
For rollback restore both artifacts or rebuild both at this pin without
0018–0024. Preserve guest image and thermal thresholds.
