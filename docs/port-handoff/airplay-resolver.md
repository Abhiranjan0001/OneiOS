# AirPlay receiver resolution on native iKernel

On S24 Ultra 24B156 [Boot 39](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/airplay-resolver.md#what-boot-39-proves), both mDNS
groups joined and two AirPlay services and one RAOP service appeared.
Both visible receivers failed to connect. Traffic registrations cleared
within 0.2–2.2 s. The logs cannot identify the query path or establish
a pairing error. Boot 40 with [PR 275](https://github.com/akshaynexus/OneiOS/pull/275) resolved discovery names through
stock Bonjour.

## Routing and migration

The [browse check](airplay-browse.md) uses the Unix socket. In a prepared-root replica,
[the previous launchd policy](https://github.com/akshaynexus/OneiOS/commit/5d02fc97) kept that socket with mDNSResponder but
assigned `com.apple.dnssd.service` to `dev.idroid.dns`. The [earlier helper](https://github.com/tiann/iDroid/blob/3bf37771725bf09e4e95c1e4a2e5e5575ac6e889/guest/dns/idroid-dns.c#L35-L114)
supported only `getaddrinfo` and `stop`, routed via unicast IPv4 and
reported interface zero. Other commands returned −65544. It could not
consult the multicast cache.

- [Rust fwprep](../../tools/oneios-tool/crates/oneios-fwprep/src/launchd.rs) leaves both transports and other listeners with stock
  `com.apple.mDNSResponder.reloaded`. The [guest build](../../tools/oneios-tool/crates/oneios-tool/src/build_ikernel_guest.rs) removes helper
  XPC from the build cache. The mobile KeepAlive job serves UDP at
  127.0.0.1:53 and [publishes the lease](boot40-routability.md).
- Ordinary A queries use [native DNS](native-dns.md). Refuse unicast names
  ending in the label `local` case-insensitively. The sysctl protects
  older callers too. See [temporary failures](boot42-dns.md).
- The queue marker `dev.idroid.dns.udp.oneios.v1` permits restoring stock
  Mach ownership without a backup plist. Legacy binaries retain their job
  until upgraded. Removal restores stock ownership. Use `--fwprep-ref`
  on both reference guest and Go fwprep builds.

## Validation and staging

1. From the repository root with the [guest toolchain](../build/ikernel.md),
   run host tests, then build and verify the helper.

   ```sh
   cargo test --locked --offline --manifest-path tools/oneios-tool/Cargo.toml -p oneios-fwprep --lib
   cargo test --locked --offline --manifest-path tools/oneios-tool/Cargo.toml -p oneios-tool --bin oneios-tool build_ikernel_guest::tests
   oneios-tool build ikernel guest --guest-parts dns
   DNS=out/ikernel/guest/usr/libexec/idroid-dns
   oneios-tool ios codesign --verify "$DNS"
   oneios-tool ios macho-check "$DNS"
   ```

2. For an authorized [full V54 sync](../build/v54.md#refresh-guest-policy-and-helpers)
   only, back up affected files including helper and launchd cache with iOS
   stopped. Use the matching iKernel for the sysctl guard. Run
   `oneios-tool phone ikernel sync-v54 --dns "$DNS"`. Verify helper
   and sole stock Mach ownership. To roll back restore helper, job cache,
   iKernel and other changed files together.
3. On a requested boot run `oneios-tool phone wifi bonjour --browse --seconds 6`.
   Check both groups and receiver callbacks. Test fresh hostnames on Wi-Fi,
   cellular, offline and rejoin, including applicable VPN or Private DNS.
   Confirm scoped resolution, connection, audible playback, moving TV video,
   stop and reconnect [independently](airplay-main.md).

Host fixtures cover fresh, legacy, upgraded, repeated, reverted and removed
jobs and byte-identical reapplication. ASan/UBSan replay of nine UDP packets
covered ordered A records, empty answers, local A/SRV/TXT refusal and similar
non-local names. Live configd and upstream service require device checks.
