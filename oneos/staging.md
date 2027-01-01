# Package and staging contract

[Session ABI 1](interface.md) · [Release contents](../docs/release-package.md) · [Image format](../docs/image-format.md)

Since v0.1.121 the Android manager is `com.akshaynexus.oneios`. Its launcher is
`com.akshaynexus.oneios/com.fahadali.oneos.ui.MainActivity`. The probe adds `.probe`.
Android guest packages remain independent. The old `com.fahadali.oneos` can coexist.
[Migration](../docs/build/app.md) requires a matching signer and Android user for supported
preferences. Both managers share the root stage. Stop iOS and close the other manager first.

<a id="1-runtime-package-release-kernel-packs-it-booters-xnuhost-is-in-it"></a>
## Runtime package

The app accepts `oneios-runtime-<version>-arm64.tar.zst` from a release (latest or pinned)
or a local file. The adjacent `.sha256` contains one `<64 hex>  <filename>` line.
Versions match `[0-9A-Za-z][0-9A-Za-z._-]{0,39}`. Keep runtimes within 512 MiB compressed
and 2 GiB expanded. Never include Apple files. Kernel collections belong to private images.

`OneiOS-<versionName>-debug.apk` and its checksum are separate. APK-only releases keep
the previous runtime release latest. [Public notes](../docs/build/release.md#public-release-notes)
supply versionName and versionCode. From manager 0.5.271 an APK offer takes priority.
Runtime updates resume after installation or **Later**. A failed check without an APK
offer can still permit a known runtime update.

### Shared archive rules

- Use a zstd frame with window ≤2²⁷ bytes. Use ustar, pax or GNU tar with regular
  files and directories at top level or under one folder. Reject links and devices.
- [The manager](https://github.com/akshaynexus/OneOS/blob/f09d40318bc2d952a2df67ad896db61481661b51/app-android/core/model/src/main/kotlin/com/fahadali/oneos/core/model/Oneios.kt)
  accepts relative paths of 1–200 characters without `..`. Each segment matches
  `[A-Za-z0-9_][A-Za-z0-9._+-]*`. Files cannot double as directories.
- Put the manifest at the package root, preferably first for streaming. Limit it to
  4 MiB and 1–4,096 unique files of at most 16 GiB each. Exclude the manifest itself.
  Each entry has `path`, `size`, `sha256` and optional `mode` (`0644` by default or `0755`).
  Reject missing, extra or mismatched payloads. Unknown metadata keys are ignored.

### Runtime manifest

`runtime.json` names a listed mode-0755 executable. The switch requires the image
format in `image_formats`. The following illustrates the fields with a placeholder digest.

```json
{
  "format": 1, "name": "oneios-runtime", "version": "0.1.0", "arch": "arm64",
  "session_abi": 1, "image_formats": [1], "xnuhost": "bin/xnuhost",
  "files": [
    { "path": "bin/xnuhost", "size": 1234567, "sha256": "<64 hex>", "mode": "0755" }
  ]
}
```

| Entry | Contract |
| --- | --- |
| `kernel` | Default `path`, `build_id`, `sha256`, `xnu`, `profile` and `record`. `kernels` adds `build` for each, default first or empty if absent. Extra builds use `kernel/<build>/xnu.macho` and their own records. |
| `metal`, `camera` | Default `lib/guest/` plug-ins or null. Metal records `bundle`, `record`, `target` and `cdhashes`. Camera records `path` and `cdhash`. `metals` and `cameras` list all targets, default first, with camera targets from adjacent Metal bundles. Extra builds use `lib/guest/<build>/`. |
| `make-image` | Unless supplied explicitly, the tool selects matching plug-ins and kernel. [Pairing lookup](../docs/image-format.md#the-metal-plug-in-of-an-image-made-on-the-phone) tries runtime-relative `kbs[build].path`, then `runtime/lib/kb/<build>/`, then legacy `kb/` (default) or `kb-<build>/` (alternate). The app can name `xnu` and `kb` for 24B156. All bundled files, including `NativeAdrenoMetal.bundle`, `camera/H9ISP.mediacapture` and notices, undergo normal verification. |
| `--with-ikernel` | [Packaging](../tools/oneios-tool/crates/oneios-tool/src/build_package.rs) requires executable `bin/ikernel` and `bin/ikernel-gpuhost`, `LICENSE.ikernel` (GPL-3.0-or-later), the guest kit, verified Reims GPU stack and UniXNU/NativeMetal bundle and record. Retain `lib/LICENSES.ikernel-gpu.txt` and `NOTICE`. |

### Hardware check interface

The [manager's root script](https://github.com/akshaynexus/OneOS/blob/f09d40318bc2d952a2df67ad896db61481661b51/app-android/app/src/full/assets/root/oneios_root.sh)
runs `check <id>` only beside One UI. Coordinate output changes with `OneiosChecks.kt`.
A missing tool displays **Not in this runtime**. Success requires exit 0.

| Tool under `runtime/bin/` | Expected behavior |
| --- | --- |
| `bridgectl`, `gpuctl` | Final `ok`. Pass `oneios-audio` to the audio check. Default GPU tests include `routes` and `large`, about 100 MiB pinned briefly, route `PASS` or `FAIL` and `FAILED at: ...` on error. |
| `displayctl`, `brightctl` | Adjacent `oneios-display`, working folder under `$TMPDIR`. Expect `displayctl: ok` or `brightctl: ok`, `panel: ...` for info and `restored N` for levels. |
| [`camctl`](../runtime/bridges/camera/README.md) | `--out FILE.png`, `back end: NAME, N cameras`, `frames: N read, M missed`, `picture: ...`, `wrote FILE.png` or documented failure. |

On timeout root sends SIGTERM, then SIGKILL after 2 seconds. Display and brightness
tools must restore on SIGTERM. Root also restores backlight and light-sensor `enable`.

<a id="2-image-set-image-build"></a>
## Image set

Use a locally built or phone-built private image. Imported `.tar.zst` files follow
the same archive rules and must fit the device. `manifest.json` describes verified
files, including subdirectories. `oneios-tool phone image-check` skips `xnuhost.conf` and
`overlay/userland/xnuhost.conf` in that manifest, even if listed for older apps.
Switch preflight still checks every `image.sha256` entry and rejects extra files.
Use `oneios-tool phone conf` outside the image. The manager checks
format, sizes and hashes during import.
Root verifies each file as it writes it.

```json
{
  "format": 1, "name": "oneios-image", "os": "iOS",
  "version": "27.2.1", "build": "24B156", "device": "iPhone18,2",
  "files": [{ "path": "os.img", "size": 9876543210, "sha256": "<64 hex>" }]
}
```

<a id="3-stage-on-the-phone"></a>
## Phone stage

`/data/local/tmp/oneios` is root:root, mode 0700. The Android guest uses
`/data/local/tmp/oneos` separately.

| Relative path | Ownership and lifetime |
| --- | --- |
| `bin/oneios_root.sh`, `oneios_switch.sh`, `oneios_return.sh` | Active root and session scripts. The manager verifies scripts. Runtime `scripts/` copies must pass SHA-256 checks before installation at top level. |
| `runtime/`, `image/` | Unpacked payloads with manifests. Read-only in the session. Root tracks `runtime.conf`, `image.conf`, both `.sha256` lists and both `.ids` lists (`dev:inode:size:mtime`). |
| `config/xnuhost.conf` | Mutable settings from `oneios-tool phone conf` or app `do_conf`. Survives restaging. Read-only at `/data/config/xnuhost.conf` in session. |
| `data/`, `ikernel-root/`, `disks/` | Writable guest state survives runtime staging. Preserve the native root and its sibling disks as a pair. |
| `session/` | `xnuhost.pid`, `xnuhost.log`, `xnuhost.exit`, `ready`, `return.request` and `tmp/`. |
| `logs/` | Five previous `xnuhost-<epoch>.log` files. Epoch is the next switch's rotation time. Modification time reflects the prior session. |
| `switch.log`, `return.log`, `return.outcome`, `control/` | Session diagnostics, baseline, display, watchdog feeder and USB watcher logs. |
| `tool/`, `kb/`, `kb-<build>/` | `serve` temporary directory and persistent kernel pairing inputs, including decoded `kernelcache.macho` and `kernelcache.sha256` from `kbinput` and `kbcache`. |
| `make-kernel/` | IM4P inputs removed after decode, decoded cache and `out/` pending `finish kernel`. `kbclean` clears nonresumable work. |
| `make/` | Reusable `inputs/` with `inputs.json` and hard-linked volumes. The tool removes `build/` (var copy, seed, decoded cache, prelink work) on completion, cancellation or failure. |

Both `oneios-tool phone stage runtime DIR` and `runtime-asis DIR` stage the entire
listed runtime. The latter recomputes transfer sizes and digests but keeps the supplied
metadata and modes. `stage image DIR` attempts replacement when `image/` and `image.conf`
exist and import otherwise. Stop on partial installations or a final consistency warning.
Use [targeted patches](../docs/phone-staging-flow.md) for individual components.

During a hosted session, [`phone display-restart`](../tools/oneios-tool/crates/oneios-phone/src/session.rs)
replaces the helper in init's mount namespace and `oneios_session` cgroup, updates
`control/display.pid` and appends to `control/display.log`. **`--lib` and `--dex` persist**
in `runtime/bin/liboneios-display.so` and `runtime/lib/oneios-display.dex` with updated
hashes and existing identity records. Back up originals first. The restart was tested
with a stand-in. Verify device output and return separately.
