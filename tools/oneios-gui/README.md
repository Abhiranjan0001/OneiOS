# oneios-gui: OneiOS Studio

Use Studio to inspect devices, build [OneiOS](../../docs/building.md), manage an
authorized session and analyze logs. Check the active serial, engine and requested
operation before choosing an action. A detected package or profile cannot establish
device support.

## The window

1. Select a device in the sidebar. **Rescan** refreshes devices and logs. The title
   shows the mode, xnuhost PID or idle state, palette, console and appearance.
   Green means Treble Boot (iOS, `ro.oneios.treble.standalone=1`), blue Samsung /
   OneOS, purple Treble / Android One in Android, amber Fastboot.
2. On **Home**, confirm serial, SoC, slot, root, log count and current state. Review
   the suggested action, workflow steps and recent phone or saved logs.
3. Choose the page for the operation. The console provides **Stop**, **Copy** and
   **Clear**. Stopping a process does not revert completed writes. Check the log and
   bottom-right notifications. Errors remain visible longer.

| Page | Available actions and limits |
|---|---|
| **Samsung / OneOS** | [Status, checksums, image check, switch](../oneios-tool/commands/phone.md) (optional version code), return, display restart and log pull. Both runtime staging modes replace a complete package. `manifest DIR --stage` updates individual files. App install, script staging, version and doctor are separate actions. Filter the switch catalog and inspect, set, unset or clear mutable settings. |
| **Treble / Android One** | Inspect mode, slot, dynamic `super`, FBE, iKernel build, PIDs and telemetry. The five groups cover hardware and partitions (`phone gsi probe`, `phone hw` and `bridgectl treble`), 24C69 payload staging, local GSI image creation, Fastboot/Fastbootd and A/B controls, and standalone start, stop and status. |
| **Build** | One-click `oneios-tool build all --profile 24C69 --with-ikernel` includes fetch, kernel, guest, iKernel, runtime package and image. Separate actions cover iKernel, GSI image, `build runtime STAGE`, kernel, prelink, image, manager APK and host tests. Rows and console show phase, work, speed, ETA or elapsed time and result. Building alone leaves the device unchanged. |
| **Logs** | Follow or pull `/data/local/tmp/oneios/logs/` and `session/`, open `out/session-logs/`, `out/logs/` or any file. Quick streams include xnuhost, ioslog, dmesg, display and treble-init. Check LIVE/FILE, source and counts. Search, filter, follow, select a line or Shift-click a range. Save a snapshot or copy selected, shown or all rows. Review copied Markdown **Bug report** content for private data before sharing. |

[Install OneiOS](../../docs/building.md#install-the-oneios-android-manager)
(`com.akshaynexus.oneios`) manually alongside legacy `com.fahadali.oneos` and grant
root separately. The CLI prefers OneiOS. Scans ignore probe and guest packages.
Package detection is host-tested only. Check [pending work](../oneios-tool/commands/native.md#preparation)
before a switch. [Gunyah](../oneios-tool/commands/components.md#gunyah-preflight-and-return)
can change hugepage reservations during full preflight and normally reboots on return.
Samsung workflows include S24 Ultra, S25, S26 and A56. Galaxy A-series iKernel is unsupported.

For the Mi A3 (`laurel_sprout`), distinguish standalone Treble Boot from the `_b`
[GSI](../oneios-tool/commands/gsi.md). **Arm partition/slot writes** gates flash,
`install-slot-b`, `switch-ios`, `switch-android` and `mark-good`. Flash selects a slot
even without reboot. Reboot, verity changes and product deletion are separate controls.
`export-img` reads `system_b`. Arming does **not** guard runtime or guest staging.
GSI excludes Gunyah and Apple files. On non-PAC ARMv8.0–8.2, fwprep shared-cache
preparation and on-demand iKernel translation require no A64 sidecar.

Log filters include All, Errors, GPU, Display, CPU/Perf, Non-PAC and Input with live
counts. Use [host analyzers](../oneios-tool/commands/log.md) for summary, timeline,
GPU, CPU, display, perf, stacks and panic. For [iOS analysis](../oneios-tool/commands/ioslog.md)
use `phone pull-log` or Live iOS log (`--live`) and health, keyboard or haptics.

## Shortcuts

`Mod` means Ctrl on Linux/Windows and Cmd on macOS. A unit test parses every
[Rune chord](src/ui/mod.rs).

| Shortcut | Action |
|---|---|
| Mod+1 through Mod+5 | Home, Samsung / OneOS, Treble / Android One, Build, Logs |
| Mod+K, arrows, Enter or click, Esc | Open, navigate, choose or dismiss the palette |
| Mod+B, Mod+J | Toggle sidebar or console |
| Mod+R | Rescan adb, Fastboot and logs |
| Mod+Shift+T | Toggle dark/light, initially system |

## Build, test, run

Studio has its own Cargo workspace, lock and target directory to isolate CLI features
such as `serde_json/preserve_order`. Install Linux Vulkan, Wayland or X11 and font
dependencies (`vulkan-loader`, `wayland`, `libxkbcommon`, `libx11`, `libxcb`,
`fontconfig`, `freetype2`). The first build fetches Rune and patched winit, wgpu-hal,
naga, sctk-adwaita, parley_engine and AccessKit.

```sh
cargo test --locked --manifest-path tools/oneios-gui/Cargo.toml
cargo clippy --locked --manifest-path tools/oneios-gui/Cargo.toml --all-targets -- -D warnings
cargo build --locked --manifest-path tools/oneios-gui/Cargo.toml --release
./tools/oneios-gui/target/release/oneios-gui
```

`ONEIOS_REPO` overrides discovery. CLI lookup checks `ONEIOS_TOOL`, the repo's
`tools/oneios-tool/target/release/oneios-tool`, PATH, then Cargo. Runtime, kernel and
CLI host tests give no phone proof. Choose a distinct `HOSTED_OUT`. Prelink reads
`xnu.macho.build.json` and falls back to 24C69 only if missing. The image action
uses local inputs (`--no-fetch --pack`) and omits the kernel when no path is supplied.

### Release builds for Linux, Windows and macOS (from Linux)

[`cross-build.sh`](cross-build.sh) accepts an optional numeric version (default crate
version) and targets `linux`, `windows` or `macos` (default all). Parallel locked builds
use `target-<name>/`. Check `out/gui-release/VERSION/logs/<target>.log` and exit status.
The version directory receives `SHA256SUMS` and selected archives. Keep the SDK local.

| Archive | Requirements |
|---|---|
| Linux x86_64 `.tar.zst` | Native toolchain and zstd |
| Windows x86_64 `.zip` | MinGW-w64 `x86_64-w64-mingw32-gcc` and Rust `x86_64-pc-windows-gnu` |
| macOS universal `.tar.zst` | Clang `-isysroot` with xtool `MacOSX26.5.sdk` (`ONEIOS_MACOS_SDK`), cctools-port ld64 and lipo (`ONEIOS_CCTOOLS`), Rust `aarch64-apple-darwin` and `x86_64-apple-darwin`. `ONEIOS_MACOS_MIN` defaults to 11.0. Unsigned and unnotarized. First launch may require right-click **Open**. |

## Performance

Workers scan devices, discover, load, classify, save or pull logs and read settings.
One forwarder per stream batches up to 1,024 events and parses lines before waking
the window. `poll` drains messages once per frame. `LogView` updates rows and counts
on append and eviction at 30,000 lines, rebuilding only on search or filter changes.
ASCII-insensitive matching allocates nothing. Rune virtualizes visible rows by line
number, preserves keys on append and rekeys replacements. Snapshots, copies and reports
share `Arc<str>`. Hover, press and scroll redraw without rebuilding unchanged views.

## Layout of the code

[Device detection](src/device.rs), [commands and log fallbacks](src/commands.rs),
[logs](src/logs.rs), [configuration](src/conf.rs), [paths](src/paths.rs) and
[streaming runner](src/runner.rs) feed [UI state, actions and page modules](src/ui/).
The [shell](src/ui/shell.rs) uses a 44 pt title bar, 240 pt sidebar, 28 pt rows
with hover keycaps and live dot, 48 pt page headers, 10 pt frame corners, 8 pt
inset and 280 pt log panel.

## Credits

Studio adapts [anomalyco/opencode-rune](https://github.com/anomalyco/opencode-rune)
(MIT, Copyright (c) 2026 Anomaly) on [Rune](https://github.com/anomalyco/rune)
(MIT, Copyright (c) Anomaly). `rune`, `rune-kit` and `rune-theme-opencode` use
`45e2375524e64ba4b45ea3f1800056c8a6774f91`.

- [Theme](assets/opencode-theme.json) copies `apps/desktop/assets/theme.json` unchanged.
- [Palette](src/ui/pal.rs) adapts `crates/opencode-ui/src/palette.rs` (Pal, build,
  elevation, Elevate, ring_out), style.rs and widgets.rs (UI, UI_MED, UI_SMALL,
  BODY, H1, H2, CODE).
- [Widgets](src/ui/widgets.rs) adapt buttons, badges, statuses, modal, panel chrome,
  filters, tree rows, keymap chips, toasts and desktop title, navigation, sidebar,
  header, Home and session frame. [Shell](src/ui/shell.rs) uses desktop shell/view
  layout and toast placement. See the [component attribution map](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/tools/oneios-gui/README.md#credits).
