# Native guest helpers

Use `oneios-tool build ikernel guest` with [the guest toolchain](../build/ikernel.md).
The [Rust builder](../../tools/oneios-tool/crates/oneios-tool/src/build_ikernel_guest.rs)
selects sources, architectures, minimum OS versions and entitlements, signs in
parallel and caches SHA-256 input stamps. `--guest-parts` limits the local build.

## Original service contracts

The [iDroid 2340844 inventory](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/guest.md) describes these interfaces. The
[OneiOS bridge](bridge.md) replaces Android activity integrations.

| Part | Target and guest path | Interface |
| --- | --- | --- |
| `audio` | arm64e iOS 27, `/Library/Audio/Plug-Ins/HAL/iDroidAudio.driver` | `/dev/idroid-audio` carries a 16-byte `IDAU` header and interleaved 48 kHz stereo 16-bit PCM. Loopback TCP uses panel port + 1 (default 27043). `/dev/idroid-volume` carries 8-byte `IDVL` records (u32 tag and f32 gain). The actuator uses `/dev/idroid-haptic`. |
| `camera` | arm64e iOS 16, `/System/Library/MediaCapture/ISP.mediacapture` | `provider.m` and `preview-layer.m` read NV12 from `/dev/idroid-camera-stream` or `/dev/idroid-camera-front-stream`. See [HAL routes](rear-hal.md) and [torch](g6-battery-torch.md). |
| `clipboard` | arm64 iOS 15, `Payload/Clip.app` | The foreground app uses UIPasteboard. Owner-only `Library/Caches/idroid-clip-in` and `idroid-clip-out` FIFOs accept messages up to 4,096 bytes including a nine-byte header. |
| `dns` | arm64e iOS 27, `/usr/libexec/idroid-dns` | Publishes en0 DNS to configd, accepts UDP on `127.0.0.1:53` and calls `net.idroid.resolve4` for packed IPv4 answers. Only the [reference setup](airplay-resolver.md) keeps the helper’s Mach listener. |
| `installer` | arm64e iOS 27, `/usr/libexec/idroid-installd` | Installs bundles into guest containers and requests LaunchServices registration. Publish complete entries by rename under `/private/var/mobile/Media/iDroidInbox`, then signal `.wake`. |

The installer tracks jobs in `/private/var/idroid/install-jobs`, writes
`/private/var/idroid/home-ready` after SpringBoard startup and reads
`/dev/idroid-quick-actions`. The [1a7bdada pin](idroid-1a7bdada.md)
also builds signed arm64e [status-bar support](../userland.md#split-status-bar)
from `guest/panel/StatusBar.m`.
