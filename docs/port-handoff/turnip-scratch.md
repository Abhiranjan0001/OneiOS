# Turnip shader scratch memory and cache lookups

## Evidence

In the December 15 report on runtime 0.1.92, a graphics pipeline first
reported `metal2vulkan-degrade-function-storage-assumed` at 21241.450.
Three `CollectionsPoster` processes requested display information within
14 ms. By 21248.157 iKernel was shedding processes with 1026184 KiB
available. Three calls to `vkCreateGraphicsPipelines` ended with signals
6, 11 and 6 at 21249.696–697. The GPU host reported allocation failures
and exited with signal 6.

[Report #326](https://github.com/akshaynexus/OneiOS/issues/326) also
logged that storage note before shedding processes. Its GPU host ended with
signal 9. The note identifies a vertex or fragment function whose translator
estimated more than 16 KiB of private storage per invocation. Optimizations
and register spills can change the actual scratch requirement. Neither
report identifies the shader, its final allocation or the cause of each
driver signal.

## Concurrent graphics compilation

A memory sample can show room to each of three workers before any has
allocated its working set. Reims also cannot defer a required first draw
through its speculative finish check. [Reims overlay 0021](../../runtime/ikernel-gpuhost/patches/reims-vgpu/0021-coordinate-android-turnip-large-render-compiles.patch)
enables a per-device check in [Metal overlay 0017](../../runtime/ikernel-gpuhost/patches/metal2vulkan/0017-coordinate-large-cold-turnip-render-compiles.patch)
for Android Turnip. It covers graphics stages above the translator's
private storage floor or its existing inlined kernel weight bound.
These criteria estimate risk. They do not measure resident memory.

When one large graphics compile is active, another large request tries
the Vulkan pipeline cache with compilation forbidden. A hit completes
immediately. Only a compile-required result waits and retries normally.
The first such collision logs `waiting for a large cold graphics compile`.
The waiter holds no pipeline cache lock. A recovered driver signal also
releases the slot. Whole pipelines and shader libraries use the same check.
Light work, linking, compute, GPU submissions and the number of workers
are unchanged. A cold first draw may wait longer for another large shader.

## Driver changes

[Mesa overlay 0009](../../runtime/ikernel-gpuhost/patches/mesa/0009-turnip-grow-private-scratch-safely.patch)
changes the private memory buffer shared by shaders of the same layout.
Turnip used to publish the new capacity and release the old buffer before
requesting its replacement. A failed allocation left later shader uploads
able to select a null or released buffer.

The cache now publishes the buffer and layout together after allocation.
An idle buffer can be released before growth. If another shader still uses
the buffer, a failed growth leaves its old capacity available. A failed
shader upload releases its variant data and suballocation through the
shader destructor. An interrupted multi-stage compile drops the references
it acquired, including those to previously cached stages.

For the first request above 16 KiB, Turnip uses the 512-byte stride required
by IR3. Small requests and further increases while a large buffer is still
shared use geometric growth to avoid retaining a buffer per size step.
The per-SP size remains aligned to 4 KiB and the per-wave doubling quirk
still applies. The driver checks the field widths in Mesa's
`src/freedreno/registers/adreno/a6xx.xml` and computes the total in 64 bits.
With six shader processors and 4096 fibers each, a 17000-byte request in
the host test takes a 17408-byte stride and requests 408 MiB, down from
768 MiB with a 32768-byte stride. Those numbers describe a synthetic
request. No allocation of that size was measured in the supplied log.

[Mesa overlay 0010](../../runtime/ikernel-gpuhost/patches/mesa/0010-turnip-release-partial-cache-probes.patch)
handles a graphics pipeline lookup with
`VK_PIPELINE_CREATE_FAIL_ON_PIPELINE_COMPILE_REQUIRED_BIT`. When a later
stage or retained NIR misses, the driver releases references to earlier
hits before returning `VK_PIPELINE_COMPILE_REQUIRED`. Successful lookups
and regular compiles retain their usual ownership.

## Reproduction and verification

Build from the pinned source without a prebuilt `TURNIP` override. The
[host test](../../runtime/ikernel-gpuhost/tests/turnip_scratch.cc) uses the
actual setup function and cache-only refusal branch from the prepared
driver, with simulated allocation failures and reference counts.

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

The old files failed the first allocation rollback assertion and, with
`"$dest/test" --probe`, the partial-hit reference check. Both passed with
the overlays applied. The test also checks shared and idle growth, retry,
zero scratch, layout separation, register limits, a total above 4 GiB and
ordinary cache hits. These are host checks. On hardware, repeat
Settings > Wallpaper with cold previews, check for successful presents, and compare
GPU host memory, guest jetsam, temperature and the return to One UI.
To isolate the driver changes, rebuild the pinned driver through overlay
0008 and keep the rest of the runtime identical. To remove the compile
coordination, omit Reims 0021 and Metal 0017 and rebuild the library
and compiler helper together.

### December 15 test on SM-S928B

The pinned Android builds included Metal 0017, Reims 0021 and Mesa
0009–0010. Both shared libraries exported the same symbols as 0.1.92.
The complete patched Metal runtime suite passed 323 tests with two
ignored. The three new cases cover shader selection, a warm hit and
real failure under contention, and three simultaneous cold requests
where the first returns a driver error.

With Earth Detail active on iOS 27.2.1 (24B156), both graphics caches
and three saved Mercury preview caches were parked. In Settings the
tester opened Wallpaper and tapped Add New Wallpaper about two seconds
later. GPU host delivery showed 16, 16 and 17 completions from three
Mercury clients at 443779.735, 443779.746 and 443779.786. Available
memory measured 5212, 5277 and 5552 MiB during entry and the next few
seconds. GPU host anonymous RSS was 194.9 and 194.7 MiB in the last
two samples. Neither the large-storage warning nor the wait message
appeared in this sequence. This exercises the original concurrent
preview path but does not prove the reported allocation burst is fixed.

After dimming and wake, Aegir submitted work again. At 443973.512 the
framebuffer reported 16293 successful GPU presents in 16293 attempts.
The session had no jetsam, GPU host abort or wallpaper pipeline refusal.
An unrelated camera compute pipeline was refused. The peak sampled
SoC and case temperatures were 96.5 °C and 44.0 °C. The S24 Ultra uses
the existing 5 s sensor cadence. One UI returned in place with SELinux
enforcing, then all three preview caches and both graphics caches were
restored. The reporting S25 Ultra still needs a cold-cache comparison.
