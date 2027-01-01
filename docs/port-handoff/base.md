# Native iKernel build and entry points

The initial Rust port covered 31 modules at iDroid [2340844](https://github.com/tiann/iDroid/tree/2340844/kernel).
The [2026-12-13 build](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/base.md) linked a 5.0 MB static Android 30 ARM64 ELF.
See the [name survey](coverage.md) for coverage limits and [host checks](host-tests.md)
for current validation.

- [Cargo.toml](../../runtime/ikernel/Cargo.toml) keeps `main` as a compatibility
  feature. Non-test builds include the entry point by default. Both profiles abort on panic.
- [build.rs](../../runtime/ikernel/build.rs) generates trap and MIG names from the pinned
  tables and assembles `src/entry.S` as `libidroid_entry.a` for ARM64.
  Host tests on x86-64 skip guest entry.
- [Mach and MIG](g3.md) forward user-client traps and service messages to [IOKit](g6.md).
  Tests that remap the shared arena must hold `shm::TEST_LOCK`, including
  `arena_alloc_free_reuse` and `process_table_lifecycle`.
