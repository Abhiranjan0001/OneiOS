# S24 Ultra Wi-Fi during a download

`oneios-tool phone wifi lan --phone-listen` sends 64 MiB over the LAN
with the same Linux receiver beside One UI and during native takeover.
Both endpoints shared channel 44, consuming airtime for two wireless
hops. ADB controls the test. Browser internet downloads used one hop.

[Boot 43](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/boot43-awdl.md#measurement) took 37.02 s at 14.50 Mbps despite
5220 MHz and 866 Mbps RX PHY. [Sender diagnostics](boot42-lan.md#boot-43-on-the-s24-ultra)
showed 1,755 retransmissions, 17 timeouts and 11.324 s recovering.
Safari separately showed 15 Mbps. The LAN failure reproduces without
WebKit, DNS or a remote server. [One UI and Boot 44 results](boot44-wonder.md)
include the 271.15 and 183.86 Mbps controls.

## Boot 44 and the radio lifetime

Longer home windows gave 64 simulated retunes over 251.66 s, but real
downloads fell from 122.85 Mbps before discovery to 7.35 Mbps with
35 timeouts while Wonder held a wildcard. Retain the [prior channel plan](boot42-awdl.md)
while searching.

- On native SM-S928 sharing legal 5 GHz social channel 44 or 149, release
  a passive wildcard after 24 sequences (25.17 s) or sooner at a busy
  boundary. Keep the subscription and report inactive.
- Retry after four surveys (about 101 s extra unsolicited discovery delay).
  Failed acquisition stays inactive and retries one survey later.
  Roaming, a named registration, service request, explicit activation
  or TAP traffic can resume sooner. Power-off, explicit off and
  unregister cancel. Peers, data, pending transmissions and fixed
  sequences exclude passive release.

[Host tests](boot42-awdl.md#host-validation) caught the missing release
and exercised 384 indications, timed and failed restarts, cancellation,
registration, browse, TAP and channel change under ASan and UBSan.

## Boot 45 on SM-S928

[Automatic channel 44 results](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/boot43-awdl.md#boot-45-on-sm-s928) include
[vendor command handling](boot44-wonder.md). First intervals closed after 6.26 and
0.92 s. A scheduled idle survey lasted 25.961 s, sent 653 actions
with 64 retunes, no data, peer receptions or errors, and reopened on wake.

| Local download | Mbps | Retransmissions / timeouts |
| --- | ---: | ---: |
| One UI before takeover | 201.83 | 0 / 0 |
| Native after release | 249.71 | 0 / 0 |
| Native following a survey | 240.75 | 0 / 0 |
| Native at scheduled open | 220.93 | 0 / 0 |

The last interval released after 1.94 s within a 2.43 s transfer.
Unsent and unacknowledged counts reached zero. Two separate Safari
runs showed 440 Mbps each. During the second, wlan0 received 494,890,997
bytes in 9.92 s (399 Mbps) at 866 Mbps PHY. Exclude overlapping tests.
Socket and resolver changes prevent single-fix attribution.

For a [targeted update or rollback](../build/v54.md#choose-the-component)
change only `xnuhost`. Compare LAN, thermal behavior, roaming, discovery,
[bidirectional AirDrop](airdrop-boot47.md), AirPlay and return separately.
These transfers involved no TV or peer.
