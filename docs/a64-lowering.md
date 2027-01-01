# ARM64 compatibility on older Treble phones

The [OneiOS ARM64 tools](../tools/oneios-tool/crates/oneios-a64/) adapt iOS 26/27
userland instruction sets to older [Treble](treble.md) CPUs. The MIT-licensed port
comes from [iOSPlus10](https://github.com/akshaynexus/iOSPlus10),
`laurel-sprout`, `tools/op10tool/src/`. The Galaxy S24 Ultra retains native arm64e.

Use the [command reference](../tools/oneios-tool/commands/a64.md) for inputs,
dependencies and output selection. The [Mi A3 evidence](laurel-sprout.md#hosted-instruction-diagnostics-and-validation-limits)
covers hosted XNU on SM6125. Its table does not describe iKernel’s separate
[compatibility layer](../runtime/ikernel/src/isa_compat.rs).

## Why instruction support matters

ARMv8.0–8.2 CPUs can lack instructions used by arm64e Mach-O files and split
dyld caches. A model name alone cannot establish CPU capabilities. An unsupported
operation can produce `SIGILL`, while frequent emulation traps can dominate startup.
The [decoder](../tools/oneios-tool/crates/oneios-a64/src/a64.rs) distinguishes
six rule groups. `all` is the default.

| Group | Coverage and limitations |
| --- | --- |
| `pac` | Pointer authentication instructions outside hint space. Hint-space PAC and BTI already behave as hints on ARMv8.0. |
| `rcpc` | LDAPR and the zero-offset, non-sign-extending LDAPUR and STLUR forms. |
| `lse` | Compare-and-swap, swap and atomic arithmetic, bitwise, min and max operations. Tests check load-linked/store-conditional semantics. |
| `fp16` | Scalar FCMP, FCMPE and immediate FMOV. The [task stub](../runtime/xnuhost/stub/src/fp16.rs) handles residual scalar FP16 and FJCVTZS. |
| `sysreg` | DIT register access and the SB barrier. |
| `slide` | Version 5 shared-cache rebases. |

On ARMv8.0 a paired load or store guarantees single-copy atomicity for each
64-bit half, not the 128-bit pair. A partially published `libobjc` cache bucket
can expose a null implementation. The `objc_msgSend` regression checks a retry
instead of a branch to address zero. Other A13 classes include FCMA, FHM, DotProd,
RDM, SHA3, AdvSIMD FP16 and RCpc2. See [runtime coverage](../runtime/xnuhost/src/arm64_emu_a13.rs).

## File and ABI invariants

- Offline processing writes copies into a fresh or empty output directory. Keep
  originals and private derivatives outside Git and releases. The runtime path
  leaves sealed `os.img` and `systemos.img` unchanged.
- Function starts, control flow and LLVM decoding distinguish executable words
  from data. Compare the Cortex-A73 and full A-profile decoders. Preserve cache
  headers, mapping tables, image and subcache tables, and data-in-code islands.
- An image with load-time code is unsafe to reuse even if no application launches
  it directly. Reject initializer and offset sections (`0x09`, `0x15`, `0x16`),
  `__objc_nlclslist` and `__objc_nlcatlist`. A linked daemon can trigger `+load`.
- The 176-byte trampoline frame reserves Darwin’s 128-byte red zone and 48 spill
  bytes. Live `x30` sites require separate preservation below the red zone. Tests
  compare register state, NZCV, FPSR, memory and the red zone.
- Verify changed words, targets, signatures, header consistency and slide chains.
  Check thin and fat CPU subtypes together. Keep header and integrity exclusions
  intact. Malformed tables, conflicting edits and hash collisions must fail closed.

## What the tests establish

| Case | Evidence |
| --- | --- |
| Offline copies | Host tests cover deterministic output, branch reach, initializer rejection, synthetic Mach-O inputs and per-subcache diagnostics. No matching offline-copy phone boot was recorded. |
| [A64T v1](../tools/oneios-tool/crates/oneios-a64/src/table.rs) | The Mi A3 used an approximately 24 MiB table for original 4 KiB pages. The hosted runtime checks original hashes and words. Keep matching runtime, stub and table for rollback. |
| 24B156 cache header handling | The host rebuild included 103 additional cached dylib pages. [Counts and hashes](laurel-sprout.md#hosted-instruction-diagnostics-and-validation-limits) distinguish the phone table from the later host result. Standalone signed headers retain their 16 KiB exclusion. |
| Device acceptance | Require successful preflight for every subcache, no verification errors and a device log showing all expected mappings without illegal-instruction failures. Host tests alone cannot establish this. |

[Historical test record](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/a64-lowering.md#L112-L150)
and [regression tests](../tools/oneios-tool/crates/oneios-a64/src/lower.rs) distinguish
offline output, runtime table compatibility and the later cached-header change.
