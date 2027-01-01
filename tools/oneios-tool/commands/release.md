# Local release builds and previews

[CLI reference](../README.md)

Use [release-notes](#preview-release-notes) to read public text without building or publishing.

## Local releases

1. Run host tests separately. Use a clean tracked checkout and meet the
   [release prerequisites](../../../docs/releases.md#releasing-from-a-build-machine).
   Save any previous `out/release-local/VERSION/` first. Even a local run clears that directory.
2. Run `oneios-tool release VERSION --skip-tests --build-only`. Keep `--build-only` for
   local work. Omitting it requests **publication**. `--skip-tests` skips the test lane and
   Gradle unit tests. Package and add-on checks still run.
3. Inspect `logs/`, `files/`, `notes.md` and `kit-notes.md` under the version directory.

| Lane | Default result and checks |
| --- | --- |
| Runtime | Hosted XNU, iKernel, Gunyah host, pinned kernels and guest plug-ins. `--gunyah-guest-kit` adds the guest seed. |
| SAPD | Compares all five compatibility libraries, `oneios-anisetted` and `oneios-fairplayd` in every runtime add-on with the verified kit. A byte mismatch blocks publication even when signatures pass. |
| APK | Checks `com.akshaynexus.oneios`, version and signer. Writes `OneiOS-<app-version>-debug.apk` and SHA-256. |

For an APK-only release add **both** `--apk-only --no-kit`. When explicitly published,
the draft promotion keeps the latest runtime release in place.

## Preview release notes

```sh
oneios-tool release-notes 0.1.121 --apk-version 0.5.259 --apk-code 388
oneios-tool release-notes 0.1.121 --kit
```

The CLI prints Markdown from `docs/changelogs/v<VERSION>.md` or
`docs/changelogs/sapd-kit-<VERSION>.md`. Missing or empty bodies use a fixes and updates
summary when a previous tag exists. The main footer links the comparison or source and
the kit unless `--no-kit` is set. Kit notes link back to the main release.

Pass both APK arguments only for main notes with an APK. The updater reads
`versionName **0.5.259**, versionCode **388**`. The CLI rejects `versionCode` in source text.
GitHub supplies the title. Follow the [public notes format](../../../docs/building.md#public-release-notes).
