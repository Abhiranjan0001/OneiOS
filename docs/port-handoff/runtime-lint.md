# Runtime lint regressions

[PR #275](https://github.com/akshaynexus/OneiOS/pull/275) exposed 77 Clippy
errors per target in `xnuhost` with Rust 1.100.0, including 22 in tests.
The [runtime suite](../../runtime/host-tests.sh) keeps `-D warnings` on
Linux and Android ARM64. Install the [runtime prerequisites](../build/host.md)
and run `oneios-tool build runtime --test`. Check both lint results.
An absent NDK can skip Android lint.

- AWDL callbacks document buffer ownership and radio access. Codec and
  Bluetooth operations document bounds and lifetime.
- `H4Framer::push` distinguishes `InvalidHeader` and `TooLarge`. Count
  rejected frames and resume at the next indicator. Test the next HCI reset.
- `pack_nv12_rotated` takes `(width, height)` and retains parallel strips.
  Fixed slices must preserve UV pairs, PCM samples, SHA-256 tails and odd
  IP checksum bytes.
- Camera and AWDL share socket helpers. Haptic tests close the write half
  after the waveform and wait up to two seconds for completion.

[Linux and Android checks](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/runtime-lint.md) passed on December 14, 2026.
The bridge simulation took 153 seconds under the shared environment lock.
A 60-second notice alone does not indicate failure. The Android checks
compiled test targets without running them.
