# OneiOS releases

[Download a release](https://github.com/akshaynexus/OneiOS/releases) ·
[Install on a phone](../README.md#using-a-release-on-device) ·
[Check a past release](release-history.md)

## What a release is

Check each asset against its `.sha256`. Match the device, engine and iOS build to
[`runtime.json`](release-package.md#runtimejson) before updating.

| Asset | Contents |
| --- | --- |
| `oneios-runtime-<version>-arm64.tar.zst` | Runtime, guest components, helpers and prelink pairing files |
| `oneios-tool-<version>-android-arm64` | Same Android CLI as the runtime's `bin/oneios-tool` |
| `OneiOS-<versionName>-debug.apk` | Android manager. Installing it alone leaves the guest unchanged. |
| `sapd-kit-<version>.tar.zst` | Optional companion on a separate prerelease tag |

APK-only updates keep `releases/latest` pointing to a runtime. The app reads its own
version from the public notes. Check [signing compatibility](release-local.md#the-debug-key)
before replacing an older manager.

## Cutting a release

1. Follow the [release checklist](agent-workflows.md#releases). Confirm the requested
   assets, version, source and app revisions, [kernel pins](../kernel/release-kernel.txt)
   and guest provenance. Never move a tag or replace an asset with different bytes.
2. Run and fix host tests separately, including `runtime/host-tests.sh`,
   `kernel/tests/host.sh` and applicable app tests. Before shipping an S24 Ultra
   default change, [compare both phone boots](../CLAUDE.md#verification) for
   `frame:`, `touch:` and `thermal:` results.
3. Write [main and kit notes](build/release.md#public-release-notes) in
   `docs/changelogs/v<VERSION>.md` and `docs/changelogs/sapd-kit-<VERSION>.md`.
   Substitute the release number for `VERSION` to preview the text locally.
   Neither command builds or publishes.

   ```sh
   oneios-tool release-notes VERSION
   oneios-tool release-notes VERSION --kit
   ```

   For a main preview with an APK, add `--apk-version NAME --apk-code CODE` together.
   Without a kit, use `--no-kit` on the main preview and skip the second command.
4. Choose [local packaging](#releasing-from-a-build-machine) or [CI](#ci-and-releases).
   Publish only when requested. Verify the public tag, assets, checksums and app revision.
5. [Review all open issues](agent-workflows.md#issues) against the shipped files.
   Report host results and device evidence separately.

### Releasing from a build machine

Check [local prerequisites](release-local.md#releasing-from-a-build-machine) and save
any existing `out/release-local/VERSION/` first. The CLI clears it, even for a local build.

```sh
oneios-tool release VERSION --skip-tests --build-only
```

Review `files/`, `logs/`, `notes.md` and, if built, `kit-notes.md`. For authorized publication,
`oneios-tool release VERSION --skip-tests` **builds again and publishes**. Keep
`--skip-tests` on both runs. It skips the tests lane and Gradle unit tests. Package,
authentication add-on and APK signing checks still apply.

## CI and releases

Manual runs of [build and release](release-pipeline.md#ci-and-releases) **publish by default**.
Clear **Publish** for a dry run. CI resolves the app branch once, reuses a pinned hosted
guest and omits the separate SAPD kit.

## What is never in a release

Keep Apple firmware, kernelcaches, cryptexes, trust caches, kexts, `kernel.kc`, image
sets, OEM packages and private session data out of Git and all assets. See [package exclusions](release-package.md#what-is-never-in-a-release)
and [source-built kernels](release-pipeline.md#the-kernel-in-a-release).

## The SAPD kit

Use the [kit reference](release-package.md#the-sapd-kit) to check the matching
`sapd-kit-<version>` prerelease, runtime companions and private file exclusions.

## Built-in setup

Local full APK builds include the [Sileo bootstrap](jailbreak.md) unless
`ONEIOS_SKIP_JAILBREAK=1`. Combined CI builds take it from the iOS guest producer.
APK-only CI and standalone builds without it offer computer setup. Probe builds omit it.

Gradle checks size and SHA-256 against `out/ikernel-cache/jailbreak/manifest.txt`.
The [APK audit](../.github/scripts/check-apk.sh) accepts that digest only at
`assets/oneios/jb.tgz`. The runtime supplies the guest app and signed
`usr/libexec/idroid-installd`. The manager adapts setup and recovery from
[#631](https://github.com/akshaynexus/OneiOS/pull/631).
