# Install or build the Android manager

[Build guide](../building.md) · [Manager and runtime ABI](../../oneos/interface.md) · [Release signing](../release-local.md#the-debug-key)

## 7. The OneOS fork app

The OneiOS manager, its runtime and the guest are separate updates. For a
[normal boot](phone.md#boot-an-installed-system), use the installed versions.

### Install the OneiOS Android manager

1. Choose an authorized phone with Android running, root access via ADB and the
   guest stopped. Close OneOS. Record the existing package version and signer and
   keep the previous trusted APK. On first migration, **leave OneOS installed**.
2. Choose a [OneiOS release](https://github.com/akshaynexus/OneiOS/releases)
   with an APK. Use the full tag with `gh` and `adb`. This example installs
   the APK from v0.1.121 without a source checkout. Set `ANDROID_SERIAL` to
   the verified device ID.

   ```sh
   export ANDROID_SERIAL=SERIAL
   oneios-tool phone status
   oneios-tool app install --release v0.1.121
   ```

   [The installer](../../tools/oneios-tool/crates/oneios-phone/src/app.rs) requires
   exactly one `OneiOS-<app-version>-debug.apk` and its matching SHA-256 before
   contacting the phone. It downloads to `out/app` (`--dir DIR`). `--repo OWNER/REPO`
   overrides the source. A bare version such as `0.4.86` selects the legacy
   `akshaynexus/OneOS` release `oneios-0.4.86`. The APK version can differ from the tag.
3. Check `installed now`, the version code and `oneios-tool phone status`.
   Grant root to `com.akshaynexus.oneios` separately and enable notifications
   for long operations on Android 13+. Android component names retain the old
   namespace, for example `com.akshaynexus.oneios/com.fahadali.oneos.ui.MainActivity`.
4. For [settings import](https://github.com/akshaynexus/OneOS/blob/f09d40318bc2d952a2df67ad896db61481661b51/docs/ios-migration.md),
   use the same Android user and matching signer sets. The legacy package
   `com.fahadali.oneos` and OneiOS have separate app data but share the
   [phone stage](../../oneos/staging.md#phone-stage). Confirm the imported settings
   before retiring OneOS. Never run both managers against the stage concurrently.

An in-place update checks the target package's certificate. On mismatch, **do not
uninstall**. That erases app data. Obtain a compatible signed update. If migration
fails, close OneiOS and retain the old manager and shared stage for recovery.
A differently signed legacy app can coexist but cannot import private settings.

<a id="the-checkout-the-submodule-app"></a>
### Build the pinned app

The [submodule](../../.gitmodules) tracks the `oneios` branch of
[akshaynexus/OneOS](https://github.com/akshaynexus/OneOS). Use an empty or clean
`app/` for the recorded revision. From the OneiOS root, run

```sh
git submodule update --init app
git ls-tree HEAD app
git -C app rev-parse HEAD
oneios-tool app dir --oneos app
oneios-tool app version --oneos app --no-phone
oneios-tool app doctor --oneos app
```

- Compare the two commits. `git submodule update --remote app` selects the
  branch tip and can leave a changed gitlink. Use it only for an intentional
  update. [CI](../release-pipeline.md) resolves the branch revision independently.
  Runtime jobs exclude the manager checkout.
- Explicit `--oneos DIR` and `ONEOS_DIR` take precedence. An invalid explicit path
  fails. Automatic lookup tries the current directory, this checkout's `app/`,
  the main checkout's `app/`, then its sibling `OneOS`. Both Gradle metadata and
  the full root script must exist. `cycle` uses the same lookup.
- `app doctor` checks JDK 21, SDK platform 37 and package credentials. Use
  `ghUsername` and `ghAccessToken` in private `~/.config/twidget/github.properties`
  or `GH_PACKAGES_USER` and `GH_PACKAGES_TOKEN` with `read:packages`. A presence
  check cannot establish registry access. Never share tokens. For Maven Central
  fallback, apply the [Gradle init script](../../.github/scripts/gradle-central.gradle)
  to both `:guest:assembleDebug` and the host build.

Run `oneios-tool app build --oneos app`. It runs Gradle `test assembleFullDebug`
unless `--no-test` omits tests. Check the reported size, hash, version and signer
of `app-android/app/build/outputs/apk/full/debug/app-full-debug.apk` in the fork.
For an authorized local install, use `oneios-tool app install --oneos app` with
the same device checks above.

### Update scripts independently

Only for a requested script update with iOS stopped, preserve the three active
scripts and hashes. `oneios-tool app stage-scripts --oneos app` takes the switch
and return scripts from [`runtime/scripts/`](../../runtime/scripts/) when available,
falling back to the fork's `switcher/assets/`. The fork supplies `bin/oneios_root.sh`.
Check the before and after SHA-256 for each file. Replacement is per file. On a
partial update, restore the matching set and verify all three before switching.

### Verify the manager integration

Use the [serve protocol](../../oneos/protocol.md#tool-requests-from-oneos) and
`OneiosToolSessionTest`, `OneiosToolScriptTest` and `OneiosToolRealTest` to check
requests and results. Keep host fixtures distinct from phone evidence.

- For read-only flows, check runtime and image sums, CPU rows and saved logs.
  A missing image or log can produce `not-found`. Check the selected session,
  `session/xnuhost.exit` and [return evidence](../../oneos/protocol.md#failures-and-exit-records).
- For a separately authorized [new image](../../oneos/protocol.md#image-creation),
  `make-image` handles space, fetch and root tweaks together. Confirm progress,
  pause and resume. Recovery from a network loss must respect a manual pause.
  On interruption preserve resumable inputs. A stopped job must leave no worker
  and no partial active image. Do not delete the installation to test a refusal.

[Earlier manager measurements](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/build/app.md#the-checkout-the-submodule-app)
explain why watchdog discovery lists descriptors per process. Per-descriptor
lookup took 48 s for 1,522 descriptors against a 60 s budget.
