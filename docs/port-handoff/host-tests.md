# Native iKernel host tests

Run from the repository root with the [host prerequisites](../build/host.md).

```sh
bash runtime/ikernel/test-host.sh -- --test-threads=8
cargo fmt --manifest-path runtime/ikernel/Cargo.toml --all --check
cargo clippy --locked --manifest-path runtime/ikernel/Cargo.toml
```

Filter a regression with `bash runtime/ikernel/test-host.sh wifi::tests::`.
Wi-Fi fixtures serialize socket, connection and cache overrides and resolve
scratch paths without changing the process-wide shared memory path.
For intermittent failures check the [AWDL fixture](awdl-test-isolation.md)
and [fileport limits](fileport-limits.md). See [native validation](../native-validation.md)
for what the host cannot test.
