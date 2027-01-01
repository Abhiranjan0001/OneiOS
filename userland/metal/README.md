# Build a hosted Metal guest bundle

<a id="metal-guest-build"></a>

With [the guest toolchain](../../docs/build/guest.md) and [pinned sources](../../docs/references.md)
ready, run `oneios-tool build guest metal --build 24B156` from the repository root.
This produces a local bundle and boot add-on. Native iKernel has a
[separate GPU build](../../docs/build/ikernel.md).

| Hosted backend | Selection after `oneios-tool build guest metal` |
| --- | --- |
| [UniXNU/NativeMetal](nativemetal/README.md), default | `--metal-runtime nativemetal` or omit |
| [Metal2Vulkan RT](rt/README.md) and Turnip | `--metal-rt` or `--metal-runtime rt` |
| Legacy 624bab3 | Explicit `--no-metal-rt` or `--metal-runtime 624bab3` |

Match guest stubs to `--build` and the [target hooks](hooks/). This checkout
has `24A446`, `24B156` (default) and `24C69` (Gunyah). The CLI also accepts
Duo (`24B91034`), but both hosted builders reject staging without its
`iPhone19,4-24B91034.json`. `--out`, `--work` and `--external` select
directories. Keep edits out of staging trees. Changes to pinned source or patches
can reset them.

**Compatibility launchers.** [The older bundle launcher](build.sh)
defaults to 24A446 and legacy `624bab3`. Even `METAL_RUNTIME=rt` omits
`--metal-rt`, allowing the CLI to choose NativeMetal. Use the explicit
guest command above and verify `NativeAdrenoMetal.runtime`. The [RT launcher](rt/build.sh)
forwards only standalone `metal-rt` actions.

## Components and checks

Use `--component stage`, `--component turnip,plugin` or `--component finish,addon`
for selected stages with prerequisites available. For [NativeMetal](../../tools/oneios-tool/crates/oneios-tool/src/build_nativemetal.rs)
`turnip` builds static Mesa compiler archives. `plugin` also builds those
archives and links the Rust FFI. No Vulkan driver is bundled on this path.
`JOBS=N` bounds standalone work. `build all --jobs N` sets the full-build
budget. NativeMetal shares it between Mesa and Rust, RT between Turnip
and the bridge.

Check `NativeAdrenoMetal.build.json`, `NativeAdrenoMetal.runtime`, the signed
bundle and NGPUADD2 with CDHashes. Finish checks Mach-O bindings against
guest stubs, falling back to SDK stubs when unavailable. Target and runtime
markers must agree. Run tests separately.

| Task | Command after `oneios-tool build guest` |
| --- | --- |
| NativeMetal workspace and A750 transport | `nativemetal test` |
| Build RT host tools and ABI smoke binary | `metal-rt check` |
| Run RT tests or build arm64e archive | `metal-rt test` or `metal-rt ios --out OUT.a` |

`build guest all` also builds camera, compatibility shims, SAPD and Anisette
and checks local FairPlay/CoreFP materials. [Guest options](../../docs/build/options.md#check-outputs)
are interdependent. A fresh compatibility payload needs both daemons, even
when `--no-fairplay` skips the material check.
Kernel and image wiring are separate. Follow
[release policy](../../CLAUDE.md#runtime-and-kernel-changes) before any downgrade.
