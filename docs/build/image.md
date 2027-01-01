# Prepare a fresh image

[Build guide](../building.md) · [Format and verification](../image-format.md) · [Existing installation](phone.md#boot-an-installed-system)

## 1. The iOS 27 image set

Use this procedure only for a requested new image. It creates local files.
[Kernel and add-on updates](../phone-staging-flow.md) reuse the installed set.
A new Data seed does not migrate or repair an existing store.

1. Install the [host tools](host.md) and check [input sizes and pins](../image-format.md#2-profile).
   Reserve space for inputs, decoded images, work files, output and any archive.
   Keep all Apple files and keys private under ignored `inputs/` and `out/`.
2. For the complete workflow, use [`build all`](options.md). For a standalone
   iPhone18,2 24B156 build, verify the profile against the IPSW, then fetch the
   selected members. Add `--source FILE` to reuse a local IPSW.

   ```sh
   P='profiles/ios-27.2.1-iPhone18,2.toml'
   oneios-tool build fetch --list "$P"
   oneios-tool build fetch "$P"
   ```

   Check `inputs/24B156/inputs.json`, `SHA256SUMS` and available profile hashes.
   The reader uses Apple's key service for encrypted volumes and caches keys in
   `.aea-keys/`. [Kernel preparation](kernel.md) checks the decoded kernelcache
   against its own SHA-256 pin.
3. Prepare the matching [kernel pair](kernel.md), [guest kit](guest.md),
   `oneios-tool build helpers core` and [local service inputs](#image-options).
   Choose an empty or absent destination. In the same shell, run

   ```sh
   oneios-tool build image "$P" --repo . --indir inputs/24B156 --no-fetch --pack \
     --out out/image/24B156 --kernel-kc out/kernel/24B156-cli/kernel.kc \
     --metal-plugin out/guest-24B156/NativeAdrenoMetal.bundle \
     --camera-plugin out/guest-24B156/camera --helpers out/userland/helpers
   ```

4. Require exit 0 and check the reported build, file count, bytes and hashes.
   [Verify both forms](../image-format.md#verify-the-archive-and-folder).

   ```sh
   oneios-tool image verify out/image/24B156
   oneios-tool image verify out/image/OneiOS_iOS27.2.1_24B156_iPhone18-2.tar.zst
   ```

   Stop on a failed pin, missing plug-in or audit error. Keep the last good
   output, correct the input and retry in a fresh directory. Do not stage an
   incomplete set. An archive has a separate `.sha256` file.

### Transfer a verified archive

Keep Apple content on authorized systems. For a requested private transfer, copy
the local archive over a trusted connection and compare its SHA-256 with the
original before selecting it in the manager. Installing it is a separate decision.

[Range serving](../../tools/oneios-tool/commands/package.md#serve-local-test-files)
binds to loopback. [serve-image.sh](../../scripts/serve/serve-image.sh) can expose the
archive through public Cloudflare tunnels. Random URLs provide no authentication.
Do not use them for private images. For an existing authorized test with disposable
public files, `logs/serve-urls.txt` lists the URLs and `logs/serve-tN.log` records
each tunnel. `scripts/serve/serve-image.sh --stop` stops **all** matching tmux
sessions. Coordinate shutdown and confirm the endpoints are closed.

### Image options

| Input | Selection |
| --- | --- |
| Kernel | `--kernel-kc FILE` takes the final collection. `--xnu FILE` with matching pairing files runs [prelink](../../kernel/prelink/README.md). `--no-kernel` is for image-only work. |
| Storage | The default tar seed uses the built-in APFS reader on Linux and macOS. External hooks may need read-only mounts. [Raw APFS seeds](../image-format.md#optional-raw-apfs-seed) require root on macOS. Standalone packing requires `--pack`. |
| Root tweaks | The built-in hook reads `/private/var`, builds the seed and writes an overlay. `--no-tweaks` omits the changes. See [Hook API 1](../image-format.md#hook-api-1). |
| Camera | For JPEG/H.264 defaults on fresh 24A446, 24B156 or 24C69 builds, add `--camera-most-compatible`. The parser also accepts 24B91034. Requires camera and tweaks. Existing preferences win. It neither disables hardware encoding nor repairs preview. |
| Services | With `--repo .` the builder expects private local materials in `inputs/corefp` or `out/corefp` (override `COREFP_SRC`), and [SAPD](../sapd.md) in `out/sapd`. Explicit omissions are `--no-fairplay` and `--no-sapd`. See [placement and checks](../../tools/oneios-tool/commands/corefp.md#placement-and-sapd). |
| Phone builder | [`serve make-image`](../../oneos/protocol.md) uses matching staged guest plug-ins when none are specified. Check the `Metal plug-in:` line. This is a separate operation on the phone. |

### Native VM images

Default `--vm-backend xnuhost` is hosted. For an explicitly requested
[VM build](../gunyah.md), use a separate native EL1 collection with its
own profile and output. For example, select `--vm-backend kvm` with the
24A446 profile and `--kernel-kc out/kernel-native-vm/24A446/kernel.kc`.
`gunyah` and `auto` are separate choices.

The [builder](../../tools/oneios-tool/crates/oneios-imagebuild/src/host.rs)
checks kernel records for hosted markers and writes `vm-backend` and
`hw-backend=auto` to the overlay. The mutable session config takes precedence.
Keep `--allow-hosted-kernel` for synthetic tests only. The host fixture
`bash scripts/image/test-vm-backend.sh` exercises the guard without a VM boot.

<a id="the-ios-165-20f66-image-set-for-the-galaxy-a56-and-a55-2026-11-23"></a>
### Galaxy A56 and A55 on iOS 16.5

Use the [shared hosted profile](../a56.md#image-and-kernel) and
[A55 device settings](../a55.md). Galaxy A-series iKernel is unsupported.
The iPhone X `20F66` userland needs a separate `24A446` collection and
pairing files, even when the runtime's default slot is 24B156.

```sh
P=profiles/ios-16.5-a56.toml
oneios-tool build fetch --list "$P"
oneios-tool build fetch "$P" -j 8
oneios-tool build kernel --profile 24A446 --out a56
oneios-tool build image "$P" --indir inputs/20F66 --out out/image/20F66 \
  --no-fetch --kernel-kc out/kernel/24A446-a56/kernel.kc
oneios-tool image verify out/image/20F66
oneios-tool image apfs-check out/image/20F66/os.img
```

This standalone example supplies the collection directly. The phone uses its
own local prelink and [Radeon add-on checks](../a56.md#image-and-kernel).

### Historical measurements

[Earlier image builds](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/build/image.md)
used different inputs. Compare like profiles and verify current hashes independently.

| Host and input | Evidence |
| --- | --- |
| Linux, 24A446 | Decoded 78,135,296-byte kernelcache in 0.7 s (`349c4692…0c57e3`). Local image 19–21 s, 30 s with remote check, peak 1.07 GB. Serialization changed seed `27ec4e10…` to `5406d527…` with equivalent entries and unchanged collection `276aadac…`. |
| macOS, 10.6 GiB download | 62 min including decryption at about 3 MB/s, 2 min assembly with 11.15 GB archive. The three images and trust files matched Linux. |
| Linux, 20F66 | 186 s fetch, 10 s build including 6 s for UDIF conversion. Manifest `9ef3423d…`, 165,519 of 179,361 OS files compressed, all readable. See [validation and licence evidence](../a56.md#build-and-license-evidence). |
