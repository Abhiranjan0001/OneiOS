# Account service integration

Use [SAPD](../sapd.md) for kit selection, [account diagnostics](../guest-store.md)
for failures and [source pins](../references.md#account-and-store-sources) for
licenses. The [original integration proposal](https://github.com/akshaynexus/OneiOS/commit/54dc7716bf964ec630b7da6cccd544b4c8c2e3d2)
predates the current installers and runtime.

## 1. Defaults

| Component | Current contract |
| --- | --- |
| SAPD | Enabled service sets require the signer. An explicit disable or missing kit can prevent startup. Check the selected source and each engine's health separately. |
| Guest compatibility | Hosted 0124 and 0136 have separate gates. [Native process selection](../../runtime/ikernel/src/proc.rs) depends on installed libraries and policy. |
| Account and install services | Complete kits include both signed daemons. [Build exclusions](../build/options.md#check-outputs) affect packaging. The switch catalog alone cannot confirm whether launchd will start a service. |
| Store integration | `oneios-store-download` defaults to 1 for free or previously owned items. It grants no purchase authority. Hosted environment policy is separate. |
| Software device interfaces | [Hosted and native selectors](../guest-store.md#fairplay-service-boundaries) differ. A local reply establishes neither hardware attestation nor server authorization. |

Keep the listener addresses on loopback. Do not publish service state, device
identifiers, credentials, unredacted logs or Apple assets. Preserve the return
to One UI even if a worker fails. For rollback, restore the previous verified
kit and matching runtime, respecting explicit disables. See the
[compatibility checks](../guest-store.md#compatibility-rollback-and-validation).

## Implementation records

The original changes below record design decisions and host tests. Use the
linked implementations for current behavior. Each device claim needs evidence
from the corresponding engine, build and operation.

| Original change | Result and remaining limits |
| --- | --- |
| [Local provider](https://github.com/akshaynexus/OneiOS/commit/7a2d4f8b3cc461003c224910cf1a3892fb57fa1c) | [Anisette](../../userland/anisette/README.md) owns the local account service. Keep its persistent state separate from the signer and the [install service](../../userland/fairplay/README.md). Optional upstream test fixtures affect host coverage. |
| [Signer engines](https://github.com/akshaynexus/OneiOS/commit/41f39e5b61ce8fc7c7b1e11e08bd65c910d36d47) | [Android asset support](../../tools/sapd/src/android_sap.rs) and the [IPSW adapter](../../tools/sapd/src/ipsw.rs) now exist. File verification, engine readiness and acceptance by a remote service are distinct results. |
| [Compatibility libraries](https://github.com/akshaynexus/OneiOS/commit/9bcdd0876f770612d00a90e3c846026a6d51f339) | Keep the loopback restriction, bounded requests and method signature checks. Preserve the original implementation on incompatible ABIs. Review [timing and fallback](../guest-store.md#provider-timing-and-safeguards) before changing policy. |
| [Hosted XNU](https://github.com/akshaynexus/OneiOS/commit/f219436ea7fe7588124b45d0589c0a9ad29a1762) | [Patches 0136–0139](stream-D-notes.md) apply only to hosted builds. The Rust kernel builder now includes the pager. |
| [Native iKernel](https://github.com/akshaynexus/OneiOS/commit/bdc49f4257763b0355255bee4f7715dde05c9728) | Keep [device-tree identity](../../runtime/loader/src/machine.rs) behind `identity-udid-version` and `identity-production-fuses`. The unconditional change in [#547](https://github.com/akshaynexus/OneiOS/pull/547) would override those choices. [Restart requests](../../runtime/xnuhost/src/ikernel_host/control_link.rs) use `restart.request`. Tear down guards before returning `EXIT_RESTART` to the supervisor. Never re-exec in place. |
| [Account dependencies](https://github.com/akshaynexus/OneiOS/commit/80f76f7fa387077383add44a39f5a6ee5855dfc8) | [Account support](../../tools/sapd/src/nac.rs) includes the arm64 path. Keep the GPL-3.0-or-later iauth port separate from permissive files. Host tests cannot confirm qualification, sign-in, sign-out or playback. |

## Attribution

Keep upstream headers, local adaptation notes, [credits](../../CREDITS.md)
and release notices together. UniXNU/AppleAuthStore `ceacc01` defaults to
MPL-2.0 with per-file MIT exceptions. Its reference checkout, vendored
files and submodule have [different pins](../references.md#account-and-store-sources).
Preserve MIT apple-auth and iOSStore notices, the BSD-2-Clause-Patent
compatibility sources and the GPL-3.0-or-later OneiOS and iauth files.
See [component boundaries](../guest-store.md#source-and-license-boundaries).
