# Native session startup

[Native runtime](native-runtime.md) · [Engine selection](architecture.md#engine-selection) · [Supervision](native-supervision.md)

<a id="xnuhost---mode-ikernel-supervisor-driver-bridge-and-zero-copy-scanout"></a>
With `engine=ikernel`, MIT-licensed xnuhost supervises the separate GPL
`ikernel` and `ikernel-gpuhost` processes. See the [bridge and scanout contract](architecture.md#native-session-supervision).
An existing installation keeps its selected engine and root.

## First switch and loader check

For a new installation, follow the [first switch guide](build/phone.md#first-ikernel-switch-on-iphone182-24b156).
For an existing root, retain the root, `disks/`, Data and any interrupted
preparation. A failure needs diagnosis before another install.

1. Check the last completed stage. On [SM-S938B #299](https://github.com/akshaynexus/OneiOS/issues/299),
   0.1.84 passed hosted volume checks and started the GPU host. Native exec
   lacked `System/Cryptexes/OS/System/Library/Caches/com.apple.dyld`.
   Launcher exit 134 led to supervisor exit 4 and return to One UI.
2. Check [preparation](../tools/oneios-tool/crates/oneios-phone/src/ikernel/prepare_v54.rs).
   It builds a missing default root and sibling disk in private staging.
   `ikernel --root DIR --check-root` follows guest paths for launchd, dyld and
   the shared cache. It checks arm64 Mach-O headers, cache mappings, subcaches
   and UUIDs without mapping the cache or running launchd. Publication moves
   the disk first and rolls it back if the root rename fails.
3. On first install look for `iKernel root prepared`, then a fresh `Preflight passed`.
   Confirm launchd survives, the panel presents a frame and One UI recovers.
   A subsequent switch should reuse the root without extraction.

**Host evidence for #299.** Linux replay rejected a missing `.01` subcache and
accepted its restoration. Five bundled service files installed once. AirPlay
preferences, job backup and service overrides stayed byte-identical. The replay
substituted the disk signature for Android formatting. [No S25 Ultra retest in this replay](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/native-startup.md#L238-L262).

## Android boot and SELinux labels

On [SM-S918B #681](https://github.com/akshaynexus/OneiOS/issues/681), `post-fs-data`
spent over two minutes walking `/data` before zygote. [Preparation](build/phone.md#android-boot-after-ikernel-installation)
runs Android's `restorecon -R` separately for the verified default V54 root
and each verified private copy. [Android](https://android.googlesource.com/platform/external/selinux/+/refs/heads/main/libselinux/src/android/android_device.c)
alone writes and compares `security.sehash`. A matching digest lets init skip
that subtree. New policy can require another walk.

[The retry record](../tools/oneios-tool/crates/oneios-phone/src/ikernel/prepare_v54/upgrade/labels.rs)
`.oneios-restorecon` sits beside each root. A missing record, lost digest,
changed Android fingerprint, root inode or guest stamp triggers another check,
even without a hosted image. Failure permits one automatic retry per key.
The guest stamp covers the selected payload, installer and camera tool.
Host-only changes normally leave it valid. Payload replacement still requires
integrity checks.

**Host-tested only.** `security.sehash present` confirms success and a 20-byte
digest. Only Android can confirm a match. Check command status and system errors
on failure. Compare `restorecon --recursive --skip-ce /data` times on successive
boots. Look for `Skipping restorecon on directory` and check whether `Could not stat`
under `ikernel-root` recurs.

## Ordering DNS answers

When libinfo compares destinations, [iKernel](../runtime/ikernel/src/bsd_net/netsrc.rs)
answers [XNU netsrc](https://github.com/apple-oss-distributions/xnu/blob/main/bsd/net/netsrc.c)
requests on the connected `com.apple.netsrc` socket. V1 returns 40 bytes
with source and preference, or `EHOSTUNREACH`. V2 returns 56 bytes including
interface and route flags, clearing `ROUTABLE` for unreachable candidates.
Threads reuse physical interface data for up to 20 ms and check tunnel routes
per destination. The Linux check `runtime/ikernel/test-host.sh netsrc` covers
error 57 on first send after connect.

On S24 Ultra 24C69, YouTube `si_destination_compare` errors fell from 32 to
zero. All 29 early `FigVideoQueueGMStats` entries still reported zero frames.
AV1 1280×720 opened after about seven minutes. The first attempt failed.
Retry displayed 360 frames in six seconds without drops, then playback stopped
at 65.110 s. [Startup delay and interruption remain unexplained](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/native-startup.md#L70-L92).

## Network Extension tunnel support

See [guest consent](userland.md#vpn-consent-on-the-software-guest),
[NECP sockets](native-services.md#ipv4-mapped-networkframework-connections)
and [route lookups](booter-native.md#native-ikernel-route-lookups).

### Routing and identity

- [NECP policy sessions](../runtime/ikernel/src/bsd_net/policy_session.rs) share
  applied policies across processes and evaluate connects and sends. Unsupported
  results or conditions fail. Account, domain, entitlement, actual endpoints,
  delegate and platform status participate. Interface flags use XNU per-word
  overlap and negation. IP tunnel names follow the four-byte secondary result.
- Socket cookies share domain attributes across aliases. A process releases
  its reference on last descriptor or fileport close, or on teardown. Inherited
  copies survive fork. Final release withdraws policy and invalidates caches.
  Each tunnel change queues independent results for Wi-Fi-scoped TCP and
  connected UDP flows, including QUIC.
- [utun](../runtime/ikernel/src/bsd_net/utun.rs) uses private IPv4 and IPv6
  tables and output-interface rules. Android defaults stay intact. Longest
  prefix wins, including physical exceptions. `RTM_CHANGE` replaces a route.
  `IP_BOUND_IF`, `IPV6_BOUND_IF` and `connectx` install scoped routes before use.
  IPv4-mapped addresses use IPv4. IPv6 sends choose the guest path before
  testing reachability, so an IPv4 uplink can carry tunneled IPv6.
- `COPY_INTERFACE` reports name, index, MTU, delegate, multicast and scoped
  defaults. Explicit scopes follow configured families. Wi-Fi and unbound
  queries follow the selected route. IPv4 viability checks the current source.
  Policy parameters and delegated interfaces are separate.
- Only guest effective UID 0 can change routes, addresses, flags or MTU, even
  through inherited descriptors. Queries remain available. `SIOCSIFISVPN`
  sets the VPN flag. `SIOCGIFXFLAGS` and `SIOCGIFDELEGATE` report state.
- `LOCAL_PEERPID` and `LOCAL_PEEREPID` translate Linux connection or socketpair
  credentials into guest PIDs. Unknown PIDs fail. Later transfers and delegation
  do not update those credentials. This lets mDNSResponder identify providers.
- A live provider requires `tunnel` in its extension name and the
  `packet-tunnel-provider` entitlement. This software check does not authenticate
  the publisher. Providers, descendants identified within eight parents and
  privileged, lifetime-checked delegated sockets retain the physical uplink
  to prevent routing loops. Loopback stays local. Other apps' DNS follows guest routes.

### Packet delivery and cleanup

Bind can reserve a unit. Connect creates a nonpersistent Linux TUN with the
target's `TUNSETIFF` and starts the worker before replacing the descriptor.
The handoff preserves nonblocking mode and kqueue filters, including preconnected
`EV_CLEAR` on netagent. NetworkExtension needs `recvmsg_x` and `sendmsg_x`.
Unread packets kept `identityservicesd` waking on a readable socket.

The proxy buffers one packet per direction and waits for write readiness.
Temporary read failures resume the wait. EOF or permanent errors stop it.
Fork closes private endpoints in the child and preserves guest descriptors.
Close or owner death retires the matching interface, routes and cache entries.
A late exit cannot retire a reused unit. [The supervisor](booter-native.md#native-ikernel-vpn-shutdown)
removes only matching orphan rules.

Netagent supports token counts and low-water queries and configuration.
Token storage and consumption remain open. Last alias close clears associations
and assertions so a restarted agent can reuse its UUID.

### S25 Ultra results

[Short SM-S938B Happ sessions](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/native-startup.md#L93-L232) on iOS 27.2.1 did not establish
long-term stability.

| December 2026 | Observation |
| --- | --- |
| 26, 24B156 | VPN flag, peer PID and route tests passed. Xray TUN and SOCKS both returned HTTP 200. Safari initially stalled despite valid DNS replies and Telegram connectivity. Network.framework reported `utun4` unsatisfied. After the NECP and netagent changes Safari loaded, agent flags were `0x3` and the Lithuania profile logged DNS and HTTPS via `[tun >> proxy]`. |
| 28 | Two Android ARM64 batch tests passed. Safari loaded apple.com and example.com without the earlier recurring high-rate events. |
| 29 | Primary `utun1` returned two answers for UDP DNS from `198.18.0.1`. Safari loaded example.org and wikipedia.org. The owner confirmed YouTube. |

## Existing phone baseline

Historical S24 Ultra hosted app cycles used OneiOS 0.1.83 and 24B156.
FPS counts KMS presentations. Percentiles are the worst windows.

| Run | FPS | p95 / p99 (ms) | Case / SoC peak (°C) |
| --- | ---: | ---: | ---: |
| ab-perf7-1 | 31.99 | 100.7 / 183.1 | 48.6 / 95.3 |
| ab-perf7-2 | 32.09 | 117.4 / 199.8 | 50.1 / 97.0 |
| ab-perf9-1 | 32.90 | 117.4 / 199.7 | 47.2 / 94.6 |

<a id="first-deliverable-and-cutover-gates"></a>
<a id="graphics-first-and-the-motion-bridge"></a>
For a [matched comparison](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/native-startup.md#L10-L67), keep hardware, image, panel mode,
workload, charging and starting temperatures equal. Draft #274's 25.29 and
29.60 FPS runs started at different temperatures. On Adreno 750, 1440×3120
at 120 Hz gives 8.33 ms per refresh. Count confirmed flips, misses, input
latency, app transitions, heat, resource pressure and recovery after both
normal and failed runs. A 120 Hz mode alone cannot demonstrate 120 FPS.

The Qualcomm motion worker drains the latest SSC sample per channel independently
of protocol I/O. The private snapshot stream preserves units and clock domain.
Hosted XNU uses virtio input.
