# Hosted account patches and build checks

Keep these changes separate and in [series order](../../kernel/patches/oneios-hosted/series).
Guard them with `XNU_HOSTED`. Check optional gates before evaluating arguments,
casting pointers or accessing process and signature data.

| Patch | Dependency and review check |
| --- | --- |
| 0136 | Follows 0124 in `kern_exec.c` and 0129 in `mac_base.c`. Keep the auth and store process lists scoped to their corresponding gates. |
| 0137 | `CS_OPS_ENTITLEMENTS_BLOB` and `CS_OPS_TEAMID` use validated embedded XML. Preserve null checks and length limits. |
| 0138 | Follows 0118 in `oneios_host.c`. Confirm the strong pager initializer is linked alongside the late-start service. |
| 0139 | Propagate `KERN_MEMORY_ERROR` on page failure. Never return a successful page for failed processing. |

The [switch catalog](../switches.md) lists `oneios-auth-compat`,
`oneios-store-compat` and `oneios-fp-pager`. All three default to 1.
0137 and 0139 have no independent boot arguments.

The [Rust kernel builder](../../tools/oneios-tool/crates/oneios-kernel/src/build_oneios_fairplay.rs)
compiles `FairPlayPager.c` as C and archives `FairPlayPager.o` with the
late-start object in `liboneiosfairplay.a`. Check for
`_oneios_fairplay_pager_init`. A separate archive is unnecessary.

The [original validation](https://github.com/akshaynexus/OneiOS/commit/f219436ea7fe7588124b45d0589c0a9ad29a1762)
used reconstructed hunk contexts and passed 39 host checks. Verify the
full series against [pinned XNU](../build/kernel.md) before changing it.
Keep the S24 Ultra A/B boot requirement for release defaults.

[UniXNU/AppleAuthStore](../references.md#account-and-store-sources) `ceacc01`
supplied the MPL-2.0 patch sources `apple-auth-store-inject.patch` and
`csops-entitlements-teamid.patch` for 0136 and 0137. `FairPlayPager.c` and
`FairPlayPagerCore.h` come from its MIT `kernel-pager/`. Keep the SPDX headers,
adaptation notices, [credits](../../CREDITS.md) and release notices.
