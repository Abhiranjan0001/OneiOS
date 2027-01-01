# oneios-tool

Use the Rust CLI to build components, inspect an installation or diagnose a session.
Start with `oneios-tool --help`, then `oneios-tool phone addon --help` for a specific operation.
The [command index](../../docs/agent-workflows.md#command-index) lists command groups.

## Build and tests

From the repository root on a [supported host](../../docs/building.md#0-prerequisites), run the
following commands. Adjust `PATH` for a custom Cargo target directory.

```sh
cargo build --locked --release --manifest-path tools/oneios-tool/Cargo.toml -p oneios-tool
export PATH="$PWD/tools/oneios-tool/target/release:$PATH"
oneios-tool --help
cargo test --locked --release --manifest-path tools/oneios-tool/Cargo.toml
```

See [fixtures and exit codes](commands/tests.md) and [historical results](commands/migration.md).

## The command line

Use UTF-8 paths. Choose a component with `oneios-tool build --help`. The full runtime
builder requires a local destination, for example `oneios-tool build runtime out/runtime-stage`.
`build all` also prepares an image. Deploy only the requested files.

| Task | Reference |
| --- | --- |
| Build locally | [Build guide](../../docs/building.md#build-from-one-cli), [progress](commands/progress.md), [iKernel targets](commands/ikernel.md), [source pins](commands/sources.md) |
| Check settings or support | [Catalogs, JSON and configuration](commands/configuration.md) |
| Prepare a guest component | [Toolchain](commands/ios.md), [components and kits](commands/components.md) |
| Integrate a client | [Android protocol](commands/serve.md), [MCP](commands/mcp.md) |
| Prepare a release | [Local artifacts and previews](commands/release.md), [release checks](../../docs/agent-workflows.md#releases) |

## phone

Confirm the device with `oneios-tool phone --serial SERIAL status`. Check [installed components](../../CLAUDE.md#existing-phone-installations)
before writes. Keep the installed engine. For hosted XNU or iKernel follow the
[switch and return checks](commands/phone.md#boot-and-return). For [Gunyah](commands/components.md#gunyah-preflight-and-return),
full preflight can load a module and reserve RAM. Its normal return reboots the phone.

See [native updates](commands/native.md), [session controls](commands/session.md) and
[full store transfer](commands/transfer.md). For logs alone use `phone pull-log DIR`.

## cycle

`oneios-tool cycle --dry-run` previews a [test cycle](commands/cycle.md) that can build,
stage, switch, return and collect logs.

## app

Check the [Android manager](commands/cycle.md#app) with `app version` and `app doctor`.

## log

Use `oneios-tool log summary FILE` for a saved `xnuhost.log`.
See [host traces and redacted log bundles](commands/log.md#log).

## ioslog: iOS's unified log from the phone's Data store

Use `phone ioslog` for live output and [ioslog](commands/ioslog.md) for saved logs.

## sym kernel

[Match the panic to its kernel build](commands/symbols.md#sym-kernel) before symbolizing.

## kernel

Use `build kernel` for normal builds and [kernel](commands/kernel.md) for internal stages.

## prelink

See [kernel collection assembly and validation](commands/prelink.md).

## image

See [local image operations](commands/image.md) and [archive and package checks](commands/package.md).

## Platform-specific references

- [Treble GSI](commands/gsi.md) for standalone systems
- [ARM64 compatibility](commands/a64.md) for non-PAC devices
- [CoreFP](commands/corefp.md) for companion tooling
