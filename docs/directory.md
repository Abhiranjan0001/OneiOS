# Engineering reference directory

For installation, builds and troubleshooting, start with the [task index](README.md).
Use these records to check a specific device, implementation or experiment. A plan or a
successful host test does not establish that a feature works on the phone.

## Device reports and measurements

| Target | Evidence and next checks |
| --- | --- |
| S22 and S23 | [S22 and S22+](s22.md), [S22 Ultra](s22-ultra.md), [S23 variants and Android 17 return failures](s23.md) |
| S24 Ultra | [Frame timing](phone-benchmark.md), [standby](phone-standby.md), [heat and camera](s24-fps-heat-camera.md), [validation plan](s24-ultra-performance-validation.md) |
| S24 Exynos | [SM-S921B results](s24-exynos.md) |
| S25 family | [Device variants](s25.md), [performance backport](s25-ultra-performance-backport.md), [UI geometry](../userland/s25u-ui/README.md), [Gunyah patches](../kernel/native-vm/gunyah/README.md) |
| S26 family | [Profiles](s26.md), [backport audit](s26-ultra-backport-audit.md) |
| Galaxy A series | [A35](a35.md), [A55](a55.md), [A56](a56.md), [A56 manager](a56-oneos-fork.md), [Xclipse test candidate](xclipse-test-candidate.md) |
| Other phones | [Model list](../README.md#devices), [Treble](treble.md), [Mi A3](laurel-sprout.md), [Pixel 6 Pro](pixel6pro.md), [REDMAGIC](redmagic.md), [foldables](foldables.md), [fork surveys](forks.md) |

## Implementation notes

| Area | References |
| --- | --- |
| Kernel | [iPhone profile](../kernel/profiles/iphone18-2-ios27.md), [patch series](../kernel/patches/oneios-hosted/README.md), [prelink](../kernel/prelink/README.md) |
| Early patches | [0002 user mode](../kernel/patches/oneios-hosted/0002-README.md), [0004 root mount](../kernel/patches/oneios-hosted/0004-README.md), [0025 text fixup](../kernel/patches/oneios-hosted/0025-README.md) |
| Hosted devices | [Display](../kernel/patches/oneios-hosted/display/README.md), [Wi-Fi](../kernel/patches/oneios-hosted/net/README.md), [baseband](../kernel/patches/oneios-hosted/baseband/README.md) |
| Resources | [Thermal driver](../drivers/thermal/README.md), [native memory](../runtime/native/memory/README.md), [host power management](hardware-power.md) |
| Guest | [Helpers](../userland/helpers/README.md), [Metal](../userland/metal/README.md), [iKernel overlays](../userland/metal/ikernel-patches/metal2vulkan/README.md) |
| Port validation | [Subsystem records](port-handoff/README.md), [build timings](rust-build-benchmark.md), [Rust CLI migration](../tools/oneios-tool/todo_rust.md) |

## App and service records

These records describe individual components and earlier integration work. For the status
of a released build, use the [known issues](../README.md#known-issues) and release notes.

| Area | Documents |
| --- | --- |
| Account services | [Integration and defaults](research/appleauthstore-integration-plan.md), [Anisette](../userland/anisette/README.md), [guest service](../userland/fairplay/README.md) |
| Kernel references | [Service interface](../kernel/patches/oneios-hosted/fairplay/README.md), [pager](../kernel/patches/oneios-hosted/fairplay-pager/README.md) |
| ABI records | [Media services](../kernel/patches/oneios-hosted/fairplay/ABI-applemediaservices.md), [daemon](../kernel/patches/oneios-hosted/fairplay/ABI-fairplayd.md), [identity](../kernel/patches/oneios-hosted/fairplay/ABI-identityd-lockdownd.md) |
| Account service history | [Decisions and evidence](research/appleauthstore-integration-plan.md#implementation-records), [hosted patch checks](research/stream-D-notes.md) |

## Historical records

- [Hosted design](plan.md), [Android service costs](plan-ios-first-session.md), [first boot investigation](newtodo.md) and [project board](agents.md)
- [23 November handoff](HANDOFF-2026-11-23.md) and [25 November handoff](HANDOFF-2026-11-25.md)
- [Apple Music and attestation](apple-music-attestation-plan.md) and [research records](research/)
- [Release history](release-history.md) and [published note sources](changelogs/), including [0.1.69](changelogs/v0.1.69.md) and [0.1.72](changelogs/v0.1.72.md)

For tracker changes, follow the [project policy](agent-workflows.md#public-device-tracker).
The [tracker integration](../.claude/skills/iosonand-tracker/SKILL.md) covers the shared CLI.

Use the [current project rules](../CLAUDE.md) for active work. Older records can refer to
retired commands or different defaults.
