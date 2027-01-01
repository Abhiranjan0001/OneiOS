# iKernel port records

For current behavior, see the [native runtime](../native-runtime.md),
[compatibility contracts](../../runtime/ikernel/PORTING.md) and
[build guide](../build/ikernel.md). These records explain the
[initial port](https://github.com/akshaynexus/OneiOS/pull/275) and subsequent
changes. [Earlier source comparisons](https://github.com/akshaynexus/OneiOS/tree/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff)
capture the evidence available at each revision.

## Parts

| Area | Implementation and evidence |
| --- | --- |
| Port verification | [Conventions](AGENT-BRIEF.md), [function survey](coverage.md), [host tests](host-tests.md), [runtime lint](runtime-lint.md) |
| Upstream | [1a7bdada audit](idroid-1a7bdada.md), [40914818 and earlier](idroid-40914818.md), [GPU replay](gpu-patches.md) |
| Build | [CLI](tooling.md), [firmware preparation](fwprep.md), [guest helpers](guest.md), [pairing fixtures](kb-fixtures.md) |
| Startup | [Entry points](base.md), [CPU and identity](small-ports.md), [loading and traps](g7.md), [indexing](boot41-index.md), [WebKit memory](boot42-webkit.md) |
| Guest services | [BSD dispatch](g1.md), [filesystem and sockets](g2.md), [Mach IPC](g3.md), [memory and processes](g4.md), [events and threads](g5.md) |
| Hardware | [Supervisor](bridge.md), [GPU host](gpuhost.md), [IOKit and surfaces](g6.md), [battery and torch](g6-battery-torch.md), [double-tap wake](boot39-tap.md) |
| Network | [AirPlay timeout](airplay-timeout.md), [WebKit sockets and DNS](boot42-quic.md), [AWDL testing](awdl-test-isolation.md) |

OneiOS builds pinned Reims, Metal2Vulkan and Mesa sources with ordered patches
and compiles guest helpers for iOS. The supervisor replaces iDroid’s Android
activity. See [licensing and ownership](../native-implementation.md).

## Proof

Compare matching reference and Rust traces separately from launchd startup,
a responsive SpringBoard, actual KMS flips and safe return. Hold device, build,
resolution and refresh rate constant for performance comparisons.
