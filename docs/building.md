# Building and testing OneiOS

Use the smallest build that produces the artifact you need. Building does not install it.
If you only need to start an [existing installation](#6-on-the-phone), skip the build.

## 0. Prerequisites

- Use Linux x86_64 for the full build. Apple Silicon macOS supports runtime builds and
  host tests in an ARM64 Linux container.
- Install Rust 1.95 or newer for the CLI and a C compiler. For Android runtime work,
  install NDK 28.2 and the `aarch64-linux-android` and `aarch64-unknown-none` Rust targets.
- Check [dependencies by component](build/host.md) before fetching large inputs. Check
  free space on the target volume. Keep Apple inputs and derivatives in ignored
  `inputs/` and `out/` directories. Never commit or publish them.

## Build from one CLI

From the repository root, build the host tool and inspect its available targets.

```sh
cargo build --locked --release --manifest-path tools/oneios-tool/Cargo.toml -p oneios-tool
T=tools/oneios-tool/target/release/oneios-tool
"$T" build --help
```

If you configured another Cargo target directory, adjust `T`. The examples below
use profile `24B156`. For commands shown as `oneios-tool`, add the CLI directory to
`PATH` with `export PATH="$PWD/$(dirname "$T"):$PATH"` for the default relative `T`.
Match the profile to the installed build before staging.

| Desired output | Run one command |
| --- | --- |
| Hosted XNU and matching kernel collection | `"$T" build kernel --profile 24B156 --out cli` |
| Android runtime in a local staging directory | `"$T" build runtime out/stage-24B156` |
| Native iKernel and GPU host | `"$T" build ikernel` |
| Guest components | `"$T" build guest all --build 24B156` |
| Local development package | `"$T" build package 0.0.0-dev` |
| Complete build with image assembly or reuse | `"$T" build all --profile 24B156` |

For a fresh set, pass `--image-out DIR` in a dedicated parent.
See [build options and recovery](build/options.md#check-outputs) before reusing outputs. Builds check their outputs. Run tests separately.

## 1. The iOS 27 image set

[Prepare a new image](build/image.md) when the task requires one. A kernel patch,
runtime update or settings change normally reuses the installed image.

## 2. The kernel

Use [the hosted kernel guide](build/kernel.md) for platform toolchains, pinned sources
and outputs. Native iKernel has a [different build](build/ikernel.md).

## 3. The kernel collection (`kernel.kc`)

The hosted kernel build prints the collection path. Keep `kernel.kc` and
`kernel.kc.hashes` together. See [prelink outputs](build/kernel.md#3-the-kernel-collection-kernelkc)
and the [prelink guide](../kernel/prelink/README.md).

## 4. The runtime (xnuhost, helpers, phone tools)

Run `"$T" build runtime --test` for the host suite. See [runtime checks](build/runtime.md),
[linkage and macOS testing](build/runtime-tests.md) and the [Rust crate map](../runtime/RUST.md).

### Native iKernel host tests

Use the [native smoke test](build/runtime.md#native-ikernel-host-tests) to check registry
initialization. The first frame still requires device evidence.

### Native runtime (`build ikernel` and `phone ikernel`)

Choose [native build targets](build/ikernel.md) for a new binary or a guest component.
Use the [stopped-root update guide](build/v54.md#update-a-stopped-native-v54-root) to stage a change.

## 5. Booting on the PC (qemu-aarch64)

[QEMU boot tests](build/qemu.md) are optional. Agents run them only on explicit request.

## 6. On the phone

For an existing system, follow [boot and return checks](build/phone.md#boot-an-installed-system).
Keep the installed selection. Even `PREFLIGHT OK` can precede first-time preparation or
a guest update. Stop if either is unexpected. For changes, choose the
[component and rollback procedure](../CLAUDE.md#existing-phone-installations).
A failed check never authorizes a restore, flash or reset.

| Task | Procedure |
| --- | --- |
| Hosted XNU | [Patch the kernel pair or replace a boot add-on](phone-staging-flow.md) |
| <a id="restart-native-ios-while-one-ui-stays-stopped"></a>Running native guest | [Restart or test a temporary binary](build/phone.md#restart-native-ios-while-one-ui-stays-stopped) |
| <a id="first-ikernel-switch-on-iphone182-24b156"></a>First iKernel switch | [Prepare iPhone18,2 on 24B156](build/phone.md#first-ikernel-switch-on-iphone182-24b156) |
| <a id="android-boot-after-ikernel-installation"></a>Android startup | [Check SELinux labels](build/phone.md#android-boot-after-ikernel-installation) |
| <a id="native-ios-storage"></a>Guest capacity | [Inspect storage or adjust the reported size](build/phone.md#native-ios-storage) |
| <a id="stage-a-native-273-upgrade"></a>Native firmware | [Stage an independent 27.3 installation](build/v54.md#stage-a-native-273-upgrade) |
| <a id="update-a-stopped-native-v54-root"></a>Installed V54 files | [Back up and update selected components](build/v54.md#update-a-stopped-native-v54-root) |
| <a id="updating-native-v54-camera-support"></a>Native camera | [Match camera binaries and profile](build/v54.md#updating-native-v54-camera-support) |
| <a id="native-phone-validation"></a>Session evidence | [Native validation](build/diagnostics.md#native-phone-validation), [hardware reports](build/hardware.md) and [session checks](build/session.md) |
| <a id="native-companion-icon"></a>Companion app | [Verify installation and icon](build/diagnostics.md#native-companion-icon) |
| <a id="oneinstaller-and-ssh-on-the-running-guest"></a>Guest management | [Use OneInstaller and SSH](build/session.md#oneinstaller-and-ssh-on-the-running-guest) |
| <a id="system-apps-after-an-ios-upgrade"></a>Missing system apps | [Check registration](build/session.md#system-apps-after-an-ios-upgrade) |

## 7. The OneOS fork app

### Install the OneiOS Android manager

[Install the manager or build the app submodule](build/app.md#install-the-oneios-android-manager).

## 8. Releases

Run host tests before packaging. For an unpublished build use
`"$T" release VERSION --skip-tests --build-only`. See [packaging and publication](build/release.md).

### Public release notes

Preview the [main and kit notes](build/release.md#public-release-notes) separately with
`"$T" release-notes VERSION` and `"$T" release-notes VERSION --kit`. Replace `VERSION`
with the release number. Include APK fields when applicable.

<a id="9-ios-user-space-code-executables-dylibs-bundles-xcode-on-macos-a-cross-toolchain-on-linux"></a>

## 9. Guest apps and plug-ins

[Prepare the guest toolchain and plug-ins](build/guest.md).

## 10. Rust tools (`oneios-tool`)

See the [CLI reference](../tools/oneios-tool/README.md) for syntax and
[tool integration](build/tools.md) for device and build examples.

## 11. Desktop GUI (`tools/oneios-gui`)

[Run OneiOS Studio](build/gui.md) with the same CLI and cache as the command line.
