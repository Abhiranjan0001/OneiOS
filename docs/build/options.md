# Choose build components

[Build the CLI](../building.md#build-from-one-cli) · [Prerequisites](host.md) · [Command reference](../../tools/oneios-tool/README.md)

## Build from one CLI

Use [a single target](../building.md#build-from-one-cli) for an individual component.
For a complete local build with an image, run `oneios-tool build all --profile 24B156`.
[The orchestrator](../../tools/oneios-tool/crates/oneios-tool/src/build_all.rs) fetches
once, runs independent builders in parallel, packages the Android runtime once and
assembles the image from their outputs. The default version is `0.0.0-dev`.
[Run tests separately](runtime.md).

| `build all` option | Effect |
| --- | --- |
| `--no-fetch` | Use prepared IPSW members. Other dependencies and missing kernel inputs may still need network access. |
| `--no-image` or `--no-pack` | Skip image assembly entirely or keep the unpacked image without its archive. |
| `--no-package` | Write the standalone runtime to `out/runtime/VERSION/`. |
| `--no-camera` | Omit the camera plug-in. |
| `--no-fairplay` | Skip local guest material checks and image placement. The compatibility libraries and daemon still build. |
| `--no-anisette` | Skips both daemon builds but conflicts with the [required compatibility payload](#check-outputs) on a fresh build. |
| `--no-kit` or `--no-sapd` | Skip just the SAPD archive or both the kit and image service. |
| `--with-ikernel` | Add the [native stack](ikernel.md) with Reims and NativeMetal. Incompatible with Metal fallbacks. |
| `--with-gunyah-guest-kit` | Add [VM host, loaders and kernel seed](../gunyah.md#on-phone-setup-with-the-guest-kit). |
| `--with-radeon` | Add the experimental iOS 16.5 [Radeon build](guest.md). |

For component-only work, pass `--no-image`. On a clean tree, `--no-camera`,
`--no-sapd` or `--no-fairplay` can leave image assembly without files that
the input fingerprint still reads (camera plug-in, SAPD binaries and
libraries, or `fairplay-kit.json`).

### Check outputs

An existing verified set can be reused. Choose `--image-out DIR` under a
fresh parent to isolate both the set and its archive. An existing archive
can pass verification independently of the selected set.

When replacing `DIR`, the builder clears `.DIR.candidate`, builds there,
renames the old set to `.DIR.previous-<pid>` and publishes the candidate.
After interruption, preserve both siblings before retrying. Check each
with `oneios-tool image verify PATH` and restore the verified previous set
if publication failed.

- Expect [hosted kernel and collection](kernel.md), `out/guest-24B156/`, core
  helpers under `out/userland/helpers/` and [the image set](image.md).
  Check `oneios-target` and the Metal runtime marker before using a cached bundle.
  Hosted builds default to UniXNU/NativeMetal (`NativeAdrenoMetalV2`).
- `oneios-tool build guest compat` writes three signed shims (Apple ID,
  activation and location) **plus** the FairPlay companion to `out/compat/`.
  [The four build specs](../../tools/oneios-tool/crates/oneios-tool/src/build_sapd.rs)
  include the companion even when CLI help counts only the shims. `build guest all`
  reuses the SAPD build when enabled. `--no-compat` on that command omits them.
  A complete [compatibility directory](../../tools/oneios-tool/crates/oneios-ios/src/addon.rs)
  also needs signed `oneios-anisetted` and `oneios-fairplayd`. The standalone shim
  build does not supply these. `--no-anisette` skips both daemon builds and can
  leave stale copies in an existing output directory. Only for a deliberately
  reduced `build guest all` kit, pair it with `--no-compat`. The top-level
  `build all` lacks `--no-compat`. Keep the default for a complete build.
  Releases [check the actual add-on CDHashes](../release-package.md#hosted-xnu-and-gpu-plug-ins).
- For failures, read the failed phase and exit status before reusing earlier
  results. Fix the input and rebuild the affected component. Keep the previous
  verified files for rollback. Building alone never authorizes a phone update.

### Jobs and cache reuse

Pass `--jobs N` to limit workers per lane. Android divides its budget between
static and dynamic builds. Camera sources compile independently. Fetch uses
parallel ranges per member. Decryption processes one image at a time so the
key cache and input records have a single writer.

Follow [job rules](../agent-workflows.md#long-jobs) and
[progress output](../../tools/oneios-tool/commands/progress.md). With tmux,
`scripts/bg.sh NAME COMMAND` saves `logs/NAME.log` and `logs/NAME.exit`.
Check that the server passes through the required environment.

Keep [Git line endings](../../.gitattributes) intact. Scripts, wrappers, patches
and Dockerfiles use LF. The edk2 virtio patch preserves CRLF source context.
