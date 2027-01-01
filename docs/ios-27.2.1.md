# Hosted iOS 27.2.1 (24B156) and 27.0.1 (24A446)

<a id="ios-2721-24b156-beside-2701-24a446"></a>

The [24B156 profile](../profiles/ios-27.2.1-iPhone18,2.toml) is the
[default hosted build](https://github.com/akshaynexus/OneiOS/commit/3e71860d3d92278c88ced970e7174cf710c10d7a).
The [24A446 profile](../profiles/ios-27.0.1-iPhone18,2.toml) remains available.
Match the installed build before any update. See [image pins](image-format.md#2-profile)
and the [S24 Ultra migration result](migration-24b156-2026-12-04.md#s24-ultra-upgrade-result).

## What must match

- **Kernel.** Both profiles use hosted XNU 12377.121.6 with Apple kexts from the
  13432 branch. The HID, network, display, AES and GPU archives embed build-specific
  addresses (`<stub>.original` N_ABS, metaclasses and vtables). Each needs its own
  `xnu.macho`, kernelcache, pairing records and `kernel.kc`.
- **Runtime.** [The package](../oneos/staging.md) describes the default `kernel` and
  additional `kernels`, `metals` and `cameras` by target. The [packager](../tools/oneios-tool/crates/oneios-tool/src/build_package.rs)
  includes `lib/kb/<build>/` for [24A446, 24B156 and 24C69](../tools/oneios-tool/crates/oneios-phone/src/kb.rs).
  Check [current pins](../kernel/release-kernel.txt) and the [selection order](image-format.md#the-metal-plug-in-of-an-image-made-on-the-phone).
- **Guest.** The [24B156 Metal hooks](../userland/metal/hooks/iPhone18,2-24B156.json)
  and scale fixups differ. The original capture plug-in shared code without fixed
  addresses. Mixing a 27.2.1 kernel or Metal plug-in with 27.0.1 caused repeated
  `backboardd` crashes. Restore the matching component from backup.

For a host build, use `oneios-tool build kernel --profile 24B156 --out cli` with
the [kernel prerequisites](build/kernel.md). Substitute `24A446` only for that
target. Use the reported collection path and keep its hash list alongside it.
Building does not change a phone. A [kernel patch](../CLAUDE.md#existing-phone-installations)
preserves the installed seed, Data, engine and unrelated add-ons.

<a id="parallel-changes-on-25-november-2026"></a>

### Why older paths differ

The [first dual-build layout](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/ios-27.2.1.md#L43-L62) kept 24A446 as the default and put
24B156 in `kernel/24B156/xnu.macho` and `kb-24B156/`. Starting with v0.1.73,
`kernel.profile` normally identifies 24B156. For a legacy manifest without a
profile, [`serve`](../tools/oneios-tool/crates/oneios-serve/src/cmds.rs) assumes
24A446 when resolving default pairing files. Check the staged manifest before
diagnosing a mismatch from a directory name.

<a id="state-at-the-hand-off-of-2026-11-25"></a>
<a id="after-the-hand-off-2026-11-25-the-implementation-sub-agent"></a>

## Port evidence from 2026-11-25

The [initial profile](https://github.com/akshaynexus/OneiOS/commit/9abcce765c23e25e69033c7939df8a8d8b62eb07)
used a 78,512,128-byte decoded kernelcache (`f6f31ac4…e9a5939`).
Apple moved from `xnu-13432.2.10~2` to `xnu-13432.42.3~28`. Of 301 fileset
entries, 91 changed text size. Kernel text grew 32 KiB.

[Class records](../kernel/prelink/classes-24B156-v54.json) agreed with
[24A446](../kernel/prelink/classes-24A446-v54.json) on size, slot count and
slot diversity for eight of eleven classes. These were the exceptions.

| Class | 24A446 bytes / slots | 24B156 bytes / slots | Consequence |
| --- | --- | --- | --- |
| `IOMobileFramebufferLegacy` | `0x1dd8` / 379 | `0x1de0` / 379 | Correct the [instance size](../kernel/patches/oneios-hosted/display/legacy-display-24B156-v54.json). Used field offsets stayed fixed. |
| `IOGPU` | `0x2e8` / 216 | `0x2f0` / 217 | NativeAdreno subclasses unchanged `IOAcceleratorES`. |
| `AGXAccelerator` | `0xcdf8` / 474 | `0xce00` / 475 | Excluded from this collection. |

[The matcher](../tools/oneios-tool/crates/oneios-prelink/src/port.rs) paired 211,361
functions. `early_security_init` matched the independent result `0xfffffe000927b430`.
The first pass kept/omitted 2,703/9 pairs, 100/1 stubs, 650/2 reviewed, 308/0 lead,
4/0 user and 397/0 display records. Handling `linked` addresses and object-valued HID
slots fixed two port errors. Rereading AES, GPU, HID and network layouts confirmed
the mapped addresses and slide `0x1f000000000`. An early combined class query missed
`IOAESAccelerator`. Query classes individually if that recurs.

After reviewing ten collection audit failures, the 24,718,272-byte hosted kernel
(`3439037c…a9f0`, 457 s) yielded a 96,698,368-byte collection (`09df2833…`).
Audit failures fell to zero. `stubs-check` reported 666 good, zero bad. The app's
format-2 `kb-24B156` assets reproduced the same bytes. See the
[prelink guide](../kernel/prelink/README.md) for current checks and later corrections.

[Release v0.1.29](https://github.com/akshaynexus/OneiOS/releases/tag/v0.1.29)
paired the rebuilt kernel with app 0.5.93. v0.1.28 shipped the kernel with the older app.
[Original build and test evidence](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/ios-27.2.1.md#L89-L127) predates the December phone result.
