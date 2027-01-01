# Historical image and runtime build times

[PR #118](https://github.com/akshaynexus/OneiOS/pull/118) compared the retired shell
builders with the Rust CLI on a shared Linux Core i9-12900H host (20 logical CPUs,
Btrfs). Bash elapsed times include verification. Inputs were local, outputs fresh,
and registry and filesystem caches available.

| Work | Shell | Rust | Rust elapsed reduction |
|---|---:|---:|---:|
| 24B156 image set, first run of each | 23.381 s | 21.757 s | 6.9% |
| 24B156 image set, second run of each | 22.075 s | 20.228 s | 8.4% |
| 24B156 image set, mean of the two runs | 22.728 s | 20.993 s | 7.6% |
| Android runtime, empty Cargo target directories | 26.133 s | 17.271 s | 33.9% |
| Android runtime, reused Cargo target directories | 1.637 s | 1.498 s | 8.5% |

## Controls and interpretation

- **Images.** Two pairs ran in reverse order, without clearing the OS cache.
  Each used the same Metal bundle and kernel collection with a fresh Data seed
  and overlay. All 22 paths, sizes and SHA-256s matched across four runs
  (18,335,129,073 payload bytes). A profile comment changed the manifest's profile hash.
- **Runtime.** Each used CPUs `0,2,4,6,8,10,12,13`, NDK 28.2.13676358,
  Rust 1.100.0 and virglrenderer `7e17c8e814e963912fc1e4e737137a31b5efa027`.
  Both built drm2kgsl, Android helpers, display DEX and Gunyah. All stages had 19 paths
  and passed API 30 ELF checks on six dynamic and eleven static binaries.
- **Limitations.** The cold runtime result is one pair across commits with different
  scheduling. Rust used 91.296 user CPU seconds versus 83.004 for shell. Timings
  exclude fetching, kernel compilation, prelink, guest plug-ins, archive compression
  and full-build concurrency. No guest boot was measured.

## Reproduce

Use the [original isolated comparison commands and hashes](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/rust-build-benchmark.md#reproduce)
with those revisions only. The image baseline was `b6a1ddf8`. The runtime baseline
was `5dba3648` because `b6a1ddf8` already delegated runtime work to Rust.
Both used `c51bf439` for comparison. Keep separate Cargo targets for each snapshot
and reuse them only for its warm run. Preserve logs and exit status. Compare payloads
with `oneios-tool json lines MANIFEST files path size sha256`. Keep Apple inputs
and outputs private. For current commands see [Building OneiOS](building.md).
