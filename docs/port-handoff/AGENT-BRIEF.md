# iKernel port conventions

Compare [each subsystem](README.md#parts) with the [pinned upstream](idroid-1a7bdada.md)
under the [project rules](../../CLAUDE.md). The initial port used iDroid `2340844`.

1. Preserve behavior, constants, layouts, failures and log text. Use Rust names.
   Review unsafe memory, syscall boundaries and shared state against the original.
2. Run [host tests](host-tests.md) and verify static Android ARM64 builds with
   `panic = "abort"`. Record gaps and failing checks.
3. For authorized device comparisons, use `oneios-tool phone ikernel diff PROGRAM`
   on a prepared root with both executables. This runs the guest program twice.
   See [validation levels](README.md#proof).
