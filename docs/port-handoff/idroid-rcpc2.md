# ARM64 unscaled acquire and release

A CPU supporting `LDAPR` can still trap on `LDAPUR` or `STLUR` without
FEAT_LRCPC2. See [iDroid issue 3780](https://github.com/tiann/iDroid/issues/3780) and [iDroid 146cedc8](https://github.com/tiann/iDroid/commit/146cedc8e52cae2f658e84b094826f02cdbe780f).

When Android lacks `HWCAP_ILRCPC`, the [loader](../../runtime/ikernel/src/loader.rs)
can install nearby stubs on first trap. The fallback [decoder](../../runtime/ikernel/src/isa_compat/rcpc2.rs) checks
encoding, signed byte displacement, stack alignment and guest range.
Zero-register loads still access memory. Advance the PC only on success.

The [two ARM64 helpers](../../runtime/ikernel/src/entry.S) use `LDAR`/`STLR` for aligned operands. For
unaligned access, follow loads with `DMB ISHLD` and precede stores with
`DMB ISH`. The [signal dispatcher](../../runtime/ikernel/src/signals.rs) retries lazy and copy-on-write faults
before using CAS32 recovery.

## Validation

With the Android NDK configured, run from the repository root.

```sh
runtime/ikernel/test-host.sh isa_compat:: -- --test-threads=8
oneios-tool build ikernel rust
cargo test --manifest-path runtime/ikernel/Cargo.toml --locked --no-run --target aarch64-linux-android
```

Linux x86-64 previously rejected `0xd901c27f`. Eight tests passed with
checked copies, covering native gating, widths, reserved encodings, signed
offsets, W/X extension, unaligned and cross-page access and permissions.
Android helper tests linked with checked recovery bounds. They did not run.

S24 and S23 Ultra sessions 63 and 65 showed no matching fault. On a phone
without `HWCAP_ILRCPC` verify `RCpc2` in `software ARM64 instructions`,
guest progress past the instruction without signal 4 and return to One UI.
