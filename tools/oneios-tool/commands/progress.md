# Progress output and guest build options

[CLI reference](../README.md)

Use `oneios-tool build --progress text COMPONENT` for unattended jobs. Preserve
`T3CODE_*` and `AKCODE_*` variables. Interactive `build all` normally uses `bars`.

| Consumer | Output |
| --- | --- |
| Desktop GUI | `build --progress json` writes `@@BUILD_PROGRESS ` records to stderr with phase, completed units, measured rate and ETA when available. |
| AK Code and interactive terminals | [Shared reporter](../crates/oneios-common/src/progress.rs) uses `akcode-progress` 0.3.2 (`BuildReporter`, `LaneHandle`) over HTTP or OSC 9;4 for stages, parallel lanes, smoothed ETAs, child PIDs and process-tree CPU, RAM and disk I/O. Dropping the reporter clears progress even on failure. |
| Captured stderr or `T3CODE_THREAD_ID` | `[oneios progress]` milestones at transitions, increments of at least 10%, after 15 s or at completion or error. Child tool output still passes through. |

Builds, releases, fetches, GSI, image, firmware preparation and long phone operations
share reporting. For non-loopback local listeners the reporter checks `T3CODE_HOST`,
`T3CODE_PORT` and `T3CODE_PROGRESS_URL` or `AKCODE_PROGRESS_URL` before sending a session token.
Loopback needs no host override. `--quiet`, `-q`, `--json`, `--progress off`, `--progress json`
and `AKCODE_PROGRESS=0` suppress AK Code and milestone output. Keep stdout clean for `serve` and `mcp`.

## Guest builds

[Build commands](../../../docs/building.md#build-from-one-cli) validate artifacts and normally skip test suites.
Hosted `xnuhost` uses UniXNU/NativeMetal (`NativeAdrenoMetalV2`) without metal2vulkan or Turnip linkage.
`--metal-rt` or `--metal-runtime rt` selects metal2vulkan-rt with Turnip.
`--no-metal-rt` selects legacy `624bab3`. A shipping downgrade requires owner approval.

- `oneios-tool build guest nativemetal test` checks NativeMetal and `xnuhost`'s `VirtGpuChannel`.
- `oneios-tool build guest metal-rt test` includes the large render-constant shader regression.
  It needs `llvm-as` with opaque pointers and `spirv-val` with Vulkan 1.3 support, no phone or iOS SDK.

`build image` and `image build` accept `--patch-fairplay DIR` and `--patch-sapd DIR`
for a new Data seed and overlay. [SAPD](../../../docs/sapd.md) enables the service without
editing the OS launchd cache. Hosted patch 0124 gates the add-on Mescal hook for Store
and AMS daemons on the enabled marker and sets `DYLD_INSERT_LIBRARIES` at exec.
