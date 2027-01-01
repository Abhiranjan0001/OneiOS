# OneiOS Studio

[Build guide](../building.md) · [Desktop reference](../../tools/oneios-gui/README.md)

## 11. Desktop GUI (`tools/oneios-gui`)

1. Follow [Studio setup and host checks](../../tools/oneios-gui/README.md#build-test-run).
   The [standalone workspace](../../tools/oneios-gui/Cargo.toml) carries Rune's
   crate overrides. Retain the [upstream pins and MIT credits](../../tools/oneios-gui/README.md#credits).
2. On **Build**, choose the smallest target. One-click builds run
   `oneios-tool build all --profile 24C69 --with-ikernel`. The CLI example
   [uses 24B156](options.md). Match the intended profile and check available space.
3. Read the console result and check the [output files](options.md#check-outputs).
   Stop on failure. Preserve earlier outputs and retry the affected component.

Building leaves the device unchanged. Before a separate device action, check
the serial, engine, mode and slot. Follow the [installed boot procedure](phone.md)
or [Treble guide](../treble.md) for that operation. Stopping a command cannot
undo completed writes. Review log exports for private data before sharing.

### Radeon compiler cache inputs

Restaging preserves the Mesa shader cache build ID. Changes to the Mesa pin,
patches or iOS toolchain invalidate it. The next Radeon build reconfigures
directories created without cache support. See [cache location, validation and rollback](../gpu-native.md#radeon-air-shader-reuse-and-persistent-cache).
