# Turnip indirect shader loops

In [Issue #314](https://github.com/akshaynexus/OneiOS/issues/314), Galaxy S25 Ultra 0.1.90 began shedding processes before
GPU host signal 9. An active graphics thread was in `mmap`.
[Memory evidence](s26-compile.md) identifies no shader or allocation.

[Mesa overlay](../../runtime/ikernel-gpuhost/patches/mesa/0008-bound-ir3-indirect-loop-expansion.patch) 0008 extends the Gen6+ IR3 estimated cost ceiling of
2,048 to `force_unroll` from loop-indexed local arrays. This path bypassed
0006's hint check and could clone an already expanded inner loop 32 times.
Expensive loops retain dynamic register or scratch indexing. Other targets
with a zero budget retain earlier behavior.

## Host verification

With the [native toolchain](../build/ikernel.md), Meson, Ninja and default
source cache, run from the repository root.

```sh
oneios-tool build ikernel gpu --gpu-parts driver
scratch=$(mktemp -d)
mkdir "$scratch/mesa"
git -C out/ikernel-cache/gpu/src/mesa archive HEAD | tar -x -C "$scratch/mesa"
meson setup "$scratch/native" "$scratch/mesa" -Dbuildtype=plain -Dbuild-tests=true \
  -Dgallium-drivers= -Dvulkan-drivers=freedreno -Dfreedreno-kmds=msm \
  -Dglx=disabled -Degl=disabled -Dplatforms= -Dllvm=disabled -Dopengl=false \
  -Dgles1=disabled -Dgles2=disabled -Dvideo-codecs= -Dc_args=-O1 -Dcpp_args=-O1
ninja -C "$scratch/native" src/compiler/nir/nir_tests
"$scratch/native/src/compiler/nir/nir_tests" --gtest_filter='nir_loop_unroll_test.*indirect*'
```

| 32-trip integer multiply fixture | Before / zero budget | IR3 budget |
|---|---:|---:|
| 128, hinted or unhinted | 4,096 | 128 |
| 32, small control | 1,024 | 1,024 |
| 32,768, unhinted | 1,048,576 | 32,768 |
| Stress process `ru_maxrss` | 343,296 KiB | 25,776 KiB |

Pinned NIR passed 6,175 tests (ten disabled) and ten builder tests passed.
The Android driver retained its 0.1.90 export. These figures measure a
synthetic host pass.

## Phone verification

The [S24 Ultra run](s26-compile.md) combined driver and Reims changes.
S25 Ultra still needs the same workload beyond 88 s. Verify the matching
driver at `lib/libvulkan_freedreno.so` includes 0008, even with `TURNIP`
override. Compare GPU host RSS, shedding, presents, rendering of complex
shaders and One UI return. To isolate dynamic indexing cost at the original
pin compare with a driver through 0007 and otherwise identical runtime.
