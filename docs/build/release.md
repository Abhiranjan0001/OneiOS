# Validate release artifacts and notes

[Build guide](../building.md) · [Release checklist](../releases.md#cutting-a-release) · [Asset rules](../release-package.md)

## 8. Releases

Run and fix host and app tests separately. For a local rehearsal, start from
a clean commit and check [signing, SDKs and guest inputs](../release-local.md#releasing-from-a-build-machine).
Save any prior `out/release-local/VERSION/`. The next run clears it.

1. For a fresh Gunyah host, install the pinned toolchain before preflight.

   ```sh
   rustup toolchain install 1.85.1 --profile minimal --target aarch64-linux-android,aarch64-unknown-none-softfloat
   ```

   Skip this for APK-only, `--no-gunyah` or a prebuilt host. On Arch derivatives,
   interactive preflight offers to install missing packages with confirmation.
   CI prints the manual command. Explicit loaders and kernel seeds still need
   their own tools, including a complete CLANGPDB toolchain for `CLANG_BIN`.
   The module builder checks Docker access without starting it. For native Linux
   builds see [`--no-docker` and DDK inputs](../gunyah.md#the-build-in-order).
2. Choose [assets and overrides](../release-local.md#select-assets), preview both
   [public bodies](#public-release-notes), then run the local build.

   ```sh
   oneios-tool release VERSION --skip-tests --build-only
   ```

   Keep `--skip-tests`. Package, signing and companion checks still run.
   **Omitting `--build-only` requests publication.** The [CI workflow](../releases.md#ci-and-releases)
   has different defaults and uses a pinned hosted guest.
3. Check each lane under `out/release-local/VERSION/logs/` and the final exit
   status. Use `--progress text` for full output. Cache entries under
   `out/release-cache/NAME/KEY/` depend on inputs and toolchains. If one lane
   fails, others can finish. Correct the failing input before retrying.
4. Follow [artifact verification](../release-local.md#verify-the-result). Confirm
   `Built and checked (nothing published)` for a local build. If publication was
   authorized separately, verify the remote tag, release and checksums. Inspect
   drafts and public assets after an interruption. Never overwrite a published tag.

### Check component selection

- [Kernel slots](../release-package.md#runtimejson) follow the three
  [pins](../../kernel/release-kernel.txt). Local overrides require both
  `ONEIOS_RELEASE_KERNEL_24A446` and `ONEIOS_RELEASE_KERNEL_24B156` in distinct
  directories with `xnu.macho` and its build record. [That path](../../tools/oneios-tool/crates/oneios-tool/src/release/runtime.rs)
  returns only those two inputs. Verify actual coverage before claiming 24C69.
- Check [hosted plug-ins](../release-local.md#select-guest-builds), CDHashes and the
  runtime manifest. Compare `serve` hello's `tool` with the package version.
  Through v0.1.16 it reported `0.1.0` ([#75](https://github.com/akshaynexus/OneiOS/issues/75)).
- Use [the kit manifest](../release-package.md#the-sapd-kit) for `kit.log`. Standalone
  `oneios-tool build kit VERSION` needs the [guest toolchain](guest.md), `ldid`,
  `codesign_allocate`, pinned hakios sources and Unicorn 2.1.4. Keep Apple assets
  private. Check the archive with the phone-compatible reader and compare all four
  compatibility libraries (five, with the Music Radio observer) and both daemons against each runtime add-on. A mismatch
  blocks finalization, even locally.
- For an Android-only update, use `--apk-only --no-kit`. Confirm the manager ID,
  certificate and SHA-256. The runtime remains GitHub's latest release.

### Public release notes

Write the main body in `docs/changelogs/v<VERSION>.md` and kit changes alone in
`docs/changelogs/sapd-kit-<VERSION>.md`. GitHub supplies the titles. Lead with
migration warnings and compatibility limits. Use one sentence case `##` heading per
topic and short bullets linking each user-visible change to its PR or commit.
See the [0.1.121 example](../changelogs/v0.1.121.md).

Omit emojis, routine installation or matching-kit reminders, validation, phone status,
test counts, logs, checksums, build metadata and commit lists. Keep evidence in
technical docs, PRs and handoffs. The CLI adds comparison links and, for an APK,
the updater line `versionName **<name>**, versionCode **<code>**`. Without a source
file it generates a short grouped summary.

Preview locally with the actual version and APK metadata. For example, run

```sh
oneios-tool release-notes 0.1.121 --apk-version 0.5.259 --apk-code 388
oneios-tool release-notes 0.1.121 --kit
```

Without an APK, omit both APK options. Without a kit, add `--no-kit` to the
main preview and skip the second command. Check links and generated fields.
