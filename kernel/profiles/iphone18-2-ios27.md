# iPhone18,2 kernel profile for iOS 27.0.1 (24A446)

The [OS profile](../unixnu/profiles/os/ios-27.0.1-24A446/profile.toml) pairs
XNU 12377.121.6 (Darwin 25.5.0) with Darwin 26 syscall, KPI, shared-region and
boot-progress patches. Use the [matching image profile](../../profiles/ios-27.0.1-iPhone18,2.toml)
and [reviewed prelink tables](../prelink/README.md). The [Galaxy S25 Gunyah seed](../native-vm/gunyah/README.md)
uses its own native overlay and retains EL1 instructions.

## Identity

| Field | UniXNU iPadOS reference | OneiOS iOS |
| --- | --- | --- |
| IPSW | `iPad17,1,iPad17,2,iPad17,3,iPad17,4_27.0.1_24A446_Restore.ipsw` | `iPhone18,2_27.0.1_24A446_Restore.ipsw` |
| Product and board | iPad17,3, j820ap | iPhone18,2, v54ap |
| Chip and board ID | 33090 (0x8142), 12 | 33104 (0x8150), 14 |
| ADT model, target type, board compatible | iPad17,3, J820, J820AP | iPhone18,2, V54, V54AP |
| Artwork idiom | `pad`, `ipad_identity = true` | `phone`, no iPad override |
| Panel | 2048×2732 at 2× | iPhone 1320×2868 at 3×, S24 Ultra 1440×3120 at 3× |

Both profiles use `/chosen` security domain 1, production status 0, security mode 1
and `amfi-only-platform-code=1`. MobileGestalt infers device class from the prefix
of `hw.product`. Keep the root model and userland in the same family.

The [hosted loader](../../runtime/loader/src/machine.rs) requires `model`, `target-type`
and `/product` in a supplied identity tree. Jetsam uses the target type to locate
properties. The root `compatible` preserves the first identity string and appends
`oneios,xnuhost`, or uses the latter alone. Check new identities for platform
drivers matching absent hardware. Use `DeviceTree.v54ap.im4p` for artwork subtype,
scale, gamut, fallback and buttons (home type 2, no `menu`).

Keep the camera model separate. The hosted camera default `ONEIOSV54AP` preserves
the numeric suffix CommCenter requires. `V54AP` triggers an unwanted webcam audio
subport and stops sound. `OneiOSAP` lacks digits and caused 24B156 radio startup
to abort. [Patch 0088](../patches/oneios-hosted/0088-cmcapture-model-folder.patch)
supplies the matching CMCapture folder.

## Kernelcache pins

The IPSW member `kernelcache.release.v54` is 23,390,449 bytes (IM4P SHA-384
`8180aef0…f86198`). The decoded 78,135,296-byte cache must match the OS profile's
SHA-256 `349c4692a6a85df0d396681f28d2d48dc04b95c6d60df0f94d84501e3d0c57e3`.
The J820 digest (`38e6d9fa…1780a`) belongs to a different cache.

The generic profile lists a `-0x1000000` slide, optional RELEASE reference and
31 roots. OneiOS uses the Rust [root selection policy](../../tools/oneios-tool/crates/oneios-prelink/src/roots.rs)
and these per-build inputs, even where the upstream template still says “to pin”.

- [Reviewed placements](../prelink/reviewed-24A446-v54.json) include the iPhone
  AMFI initialization wrapper at `0xfffffe00092329cc`. J820 uses `0xfffffe00092551ac`.
- [Class addresses](../prelink/classes-24A446-v54.json), [pairs](../prelink/pairs-24A446.json)
  and [stub reasons](../prelink/stubs-24A446.json) bind the 24A446 collection.
  Regenerate and review them for each new OS build. Keep Apple code local.
- The image build derives volume UUIDs and digests from the matching images.
  The iPad's TopCase and Magic Trackpad roots do not define the iPhone set.

## Display

The hosted backend uses the original IOMobileFramebufferLegacy class with the
[host display](../patches/oneios-hosted/display/README.md). The S24 Ultra fallback
is 1440×3120 at 120 Hz, or 480×1040 points at 3× and 720×1560 at 2×. The helper
scales mismatched frames. The iPhone's native canvas is 440×956 points at 3×.

QuartzCore normally selects 2× on a virtual device or a panel taller than 1080.
For 3×, [xnuhost](../../runtime/xnuhost/src/config.rs) supplies build-specific
fixups for the virtual floor and height result when original bytes match.
Check each new cache. The iPad GOP and CPU-present flags and pointer fixes
(`0c3fa5d`, `b7396ee`, `8d8f023`) belong to the upstream backend.
Dynamic Island, always-on display and corner geometry depend on product data
and need separate validation.

## Board patch selection

At the [pinned revisions](../pins.sh), all 24 Droid-VM board patches applied to its
fork. Ten failed on upstream, where `zzz-boot-progress` expected `XNU_SHENG_PMGR`
from the SM8550 SoC series. The fork also has [SM8650 iPadOS boot evidence](https://github.com/Droid-VM/UniXNU-droidvm/blob/f9121cdc629d64cbd148980cdeef1f069c7f0068/README.md#state).

The [board series](../device/patches/xnu-12377/series) follows the fork's arm64e
BCM2837 base. Keep the following dependencies when updating it.

| Patch group | Contract |
| --- | --- |
| Bring-up, native4k, dyld peek, text bitmap | 16 KiB userland over 4 KiB kernel pages. Preserve signature preparation, fixup granularity and validated-page tracking. |
| Native PAC user JOP and IB | Support arm64 applications with user keys off. |
| Timebase, pressure and free targets | Expose 24 MHz and account for GPU memory. |
| GPU sandbox grants and surface waits | Authorize clients and wait for GPU work before locking IOSurface. |
| OSMetaClass superclass adoption | Allow source drivers under original families. |
| Storage and launch hooks | Start storage after IOKit and apply launch policy before launchd. |
| AMP | Edge scheduler and two performance levels. Every CPU needs a cluster type even though Linux controls placement. |
| pmap sync | Write back write-combined pages before reuse. Retained for parity with the tested series. |
| Portable kalloc, host tool discovery and ptrauth | [Linux compiler and ABI differences](../README.md#linux) |
| `oneios-no-apple-iig` and `oneios-board-start` | Unsupported kernel completion creation, no TestDextRematch, late board startup and weak storage, driver and OSKext PGO hooks. |

The hosted layer supplies thread startup, idle, interrupts and diagnostics in place
of four Gunyah vCPU patches, `droidvm-sched-trace` and `droidvm-early-panic`.
The Mi A3 iOS 26 emulation and OnePlus 10 Pro NEGRONI series target other SoCs.

The fork's `native-pac-keys` and iOSPlus10's 0005 both modify `PAC_INIT_KEY_STATE`
for a single key set. The fork additionally sets `ml_default_jop_pid` to 1 for the
shared-region and dyld pagers and leaves the user-JOP toggles inert. Native EL1
initializes ten key registers. Hosted tasks inherit Linux process keys across fork.
See the [machine layer](../../docs/booter-machine.md) for trap behavior.

## Upstream references

- UniXNU upstream `1446f44`: [iPadOS 27.0.1 OS profile](https://github.com/UniXNU/UniXNU/blob/1446f449b6ac98b8a386752f520e402866ddbe99/profiles/os/ipados-27.0.1-24A446/profile.toml),
  [arm64e profile](https://github.com/UniXNU/UniXNU/tree/1446f449b6ac98b8a386752f520e402866ddbe99/profiles/arch/arm64e),
  [xnu-12377 patches](https://github.com/UniXNU/UniXNU/tree/1446f449b6ac98b8a386752f520e402866ddbe99/patches/xnu-12377),
  [MobileGestalt identity](https://github.com/UniXNU/UniXNU/blob/1446f449b6ac98b8a386752f520e402866ddbe99/docs/guide/mobilegestalt.md),
  [target IPSWs](https://github.com/UniXNU/UniXNU/blob/1446f449b6ac98b8a386752f520e402866ddbe99/docs/guide/requirements.md#target-ipsw),
  [kernel build](https://github.com/UniXNU/UniXNU/blob/1446f449b6ac98b8a386752f520e402866ddbe99/docs/guide/build-kernel.md),
  [boot chain](https://github.com/UniXNU/UniXNU/blob/1446f449b6ac98b8a386752f520e402866ddbe99/docs/concepts/boot-chain.md).
- Droid-VM's fork of UniXNU `62d0b11` (branch `wip/droidvm`), the build base:
  [tree](https://github.com/Droid-VM/UniXNU/tree/62d0b11773ec17561fb409ed6e4c5adfa29ff45b).
- Droid-VM's board `f9121cd`: [ipados27/board.toml](https://github.com/Droid-VM/UniXNU-droidvm/blob/f9121cdc629d64cbd148980cdeef1f069c7f0068/ipados27/board.toml),
  [its XNU patches](https://github.com/Droid-VM/UniXNU-droidvm/tree/f9121cdc629d64cbd148980cdeef1f069c7f0068/ipados27/patches/xnu-12377),
  [defconfig](https://github.com/Droid-VM/UniXNU-droidvm/blob/f9121cdc629d64cbd148980cdeef1f069c7f0068/ipados27/configs/droidvm_ipados27_defconfig).
