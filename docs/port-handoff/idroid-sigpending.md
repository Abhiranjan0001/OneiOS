# Pending signals in native iKernel

Darwin BSD call 52 previously missed a blocked `SIGUSR2` ([iDroid #4134](https://github.com/tiann/iDroid/pull/4134)).
The [signal code](../../runtime/ikernel/src/signals.rs) combines calling-thread, process and Linux pending
sets, translates Linux numbers and returns only deliverable signals
blocked by the caller. Reading preserves queues and mask. The [BSD call](../../runtime/ikernel/src/bsd_misc.rs)
writes exactly four bytes. Null, out-of-range and read-only destinations
return EFAULT.

## Verification

```sh
runtime/ikernel/test-host.sh sigpending -- --test-threads=8
runtime/ikernel/test-host.sh -- --test-threads=8 signals:: bsd_misc::
cargo check --manifest-path runtime/ikernel/Cargo.toml --locked --target aarch64-linux-android
```

Three Linux regressions passed for real blocked `SIGUSR1`, repeated reads,
internal filtering, overlapping bits and guarded unaligned output. Consume
the test signal and restore the mask. The 15-test subset needs IPC tables
under the shared test lock even for unknown suspension ports. Android arm64
checking passed.

Sessions 63, 65 and 66 show no associated phone failure. A device test must
confirm a blocked self-signal stays pending until consumed.
