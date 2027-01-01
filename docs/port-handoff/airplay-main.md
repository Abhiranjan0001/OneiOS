# AirPlay from hosted XNU to native iKernel

The [hosted TV result](https://github.com/akshaynexus/OneiOS/commit/ebfd438a)
on S24 Ultra superseded the [untested handoff](https://github.com/akshaynexus/OneiOS/commit/7f180c9f).
Both receivers worked on hosted XNU. Native 24B156 initially stalled
before discovery. Use [current device evidence](../airplay-todo.md)
for later receiver results.

## Boot 38 evidence

[The native logs](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/airplay-main.md#boot-38-evidence) show DHCP, two multicast
routes and `allmulti=on`, then two leaves. One wildcard UDP 5353 bind
per family coexisted with zero wlan0 memberships and no DNS-SD status.
[Live inspection](../airdrop.md#boot-38-and-multicast-membership) found `SysEventCallBack` waiting on a 284-byte receive
under the mDNS lock. The only HEVC session was a 96×96 warm-up.

## Hosted and native differences

| Layer | Hosted XNU | Native iKernel |
| --- | --- | --- |
| Multicast | [Packet socket](https://github.com/akshaynexus/OneiOS/commit/924a0d9a) requests [all multicast](https://github.com/akshaynexus/OneiOS/commit/998b45d3). XNU manages memberships. | Linux joins per socket. [Routing and ancillary data](https://github.com/akshaynexus/OneiOS/commit/6fc91bac) and [Darwin 80/81](https://github.com/akshaynexus/OneiOS/commit/e542ab03) translate packed `group_req`. |
| Events | [Apple submission](https://github.com/akshaynexus/OneiOS/commit/04ab8940) and [large association events](https://github.com/akshaynexus/OneiOS/commit/a034098c) | Retire stale readiness after another reader drains the queue. Only stock mDNSResponder gets EAGAIN on an empty event queue. Verify next wake. |
| VMM | `owner-hide-vmm` includes [wifip2pd](https://github.com/akshaynexus/OneiOS/commit/98977e93) and [airplayd](https://github.com/akshaynexus/OneiOS/commit/fc833875). | [Named and numeric sysctls](https://github.com/akshaynexus/OneiOS/commit/8c862337) return 1 only for bridged bluetoothd. Boot 38 confirmed 1 there and 0 for both discovery callers. |
| NECP | [Patch 0113](https://github.com/akshaynexus/OneiOS/commit/c84c4159) retries signing-identifier policy on flagged drops ([PR 99](https://github.com/akshaynexus/OneiOS/pull/99)). | [Synthesized paths](https://github.com/akshaynexus/OneiOS/commit/0fd53f03) require scoped binding, lease updates and multicast capability. Test infrastructure en0 with cellular primary separately from AWDL. |

## Receiver checks

Use an authorized receiver and keep names, addresses, credentials and
logs private. Verify each step separately.

1. After DHCP run the [guest browse](airplay-browse.md) from [202d9a59](https://github.com/akshaynexus/OneiOS/commit/202d9a59).
   Require status and receiver callbacks, then picker visibility after
   rejoin. Verify scoped SRV/TXT and A/AAAA via [stock DNS-SD](airplay-resolver.md).
2. Check [socket binding](airplay-connect.md) and [pair normally](airplay-services.md).
   Hosted [pruning changes](https://github.com/akshaynexus/OneiOS/commit/95889eee)
   differ from [native on-demand migration](https://github.com/akshaynexus/OneiOS/commit/4e8f8e39).
   Preserve prompts, trust, restrictions and user choices.
3. Compare local audio and haptics around route changes. Hosted [fc833875](https://github.com/akshaynexus/OneiOS/commit/fc833875)
   linked hidden VMM in `mediaplaybackd` with PTP stalls. [db553c07](https://github.com/akshaynexus/OneiOS/commit/db553c07)
   exposed VMM to `audiomxd` for haptics. Native returns zero to both.
   Test [local PCM](https://github.com/akshaynexus/OneiOS/commit/6290c0e0) and
   [remote clock lock](airplay-ptp.md) independently. Listen on the
   receiver across track changes.
4. Verify moving video using [VideoToolbox delivery](airplay-codec.md#phone-verification).
   [Hosted controls](https://github.com/akshaynexus/OneiOS/commit/0cc96d48) and native
   [BGRA](https://github.com/akshaynexus/OneiOS/commit/ec43aad8),
   [timestamps](https://github.com/akshaynexus/OneiOS/commit/3490d56e) and
   [keyframe changes](https://github.com/akshaynexus/OneiOS/commit/a097aac2)
   have separate histories. Stop, reconnect and return to One UI.

[PR 275](https://github.com/akshaynexus/OneiOS/pull/275)'s [initial host checks](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/airplay-main.md#validation) passed 274
tests including loopback listeners, mapped byte order and synthetic
counter classification. See [native updates](../build/v54.md#choose-the-component)
for matching iKernel, xnuhost or encoder changes.
