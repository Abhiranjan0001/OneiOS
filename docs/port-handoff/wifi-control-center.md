# Control Center and Settings Wi-Fi state

Control Center can disconnect the station while leaving the radio on.
Settings can turn the radio off. Both clients must see the same state
immediately after the host acknowledges either command.

## Evidence

Session 63 on the S24 Ultra recorded a join and a locally generated reason 3
disconnect in `xnuhost-session.log` at lines 507, 755 and 5159. Sessions 65
and 66 contain the same S23 Ultra recording at lines 258, 500 and 5851.
None records the Control Center command or a sequence of three toggles.
Reason 3 alone does not identify which client asked to disconnect.

The host test used two local command sockets sharing one simulated radio.
After the writer disconnected, the reader still returned a current network
for Apple80211 request 103. The reader had a connected snapshot in its
250 ms cache, and the AP remained visible in discovery results. The writer
could only invalidate its own process's copy. A second problem persisted
past the cache timeout. A process that had turned the radio off could
continue hiding another client's successful power-on.

## Guest behavior

The native guest refreshes state, SSID, BSSID and current network through
the control socket on both Apple80211 ioctl and IO80211 selector 0. Power
and association result also use fresh replies. The other requests in a
burst can share the latest snapshot. A local leave invalidates the cache
after any outstanding state read has finished publishing its answer.

Only a live association can supply a current network. An entry retained
in the scan can still describe a visible AP and supply its beacon data on
reconnect. Disassociation and deauthentication leave scanning available.
The host's acknowledged power state is authoritative across clients. The
last known power still applies when the control socket is unavailable.

## Interface media

The old native en0 media query returned status 3 (valid and active) for
an idle radio while an IPv4 address was still present. The host regression
reproduced this with a synthetic radio and a guest ioctl. It also checks
the reverse transition when the station has associated and is awaiting DHCP.

Both `SIOCGIFMEDIA` and `SIOCGIFXMEDIA` now read the current association
for en0. The [hosted driver](../../kernel/patches/oneios-hosted/net/OneiOSWifi.cpp#L551)
also raises the link before DHCP starts. An idle station returns status 1
and keeps the IEEE 802.11 medium, so IO80211 can still find the radio.
Without a control socket the original IPv4-based fallback applies. The
media query changes neither address assignment nor route availability.

## Verification

The regression in `runtime/ikernel/src/wifi.rs` exercises a second socket
disconnecting and reconnecting inside the cache interval, a rapid power
cycle, both guest leave commands, a visible AP while disconnected and
both en0 media requests on each link transition.
Run `runtime/ikernel/test-host.sh -- wifi::tests::` and
`(cd runtime/ikernel && cargo check --locked --target aarch64-linux-android)`.

Host-tested only. The change has not been booted on a phone. Stage the
updated native guest and xnuhost together. Join in Settings and tap Wi-Fi
once in Control Center. Check for `wifi: guest leave req=` and
`wifi control: leave`. Settings should immediately drop the checkmark
while its switch stays on and networks remain visible. Rejoin the same
AP and check for `wifi: supplicant: completed: joined`, an acknowledged
lease and working traffic. Turning Wi-Fi off in Settings should instead
turn off the radio and hide scan results. Confirm that a quick off/on
restores scanning without an extra tap.
