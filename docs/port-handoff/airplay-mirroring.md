# Native screen mirroring and recording

## Network policy handoff

For the [iDroid sender](https://github.com/tiann/iDroid/commit/2ec513e1), [NECP](../../runtime/ikernel/src/bsd_net/delegation.rs) retains ADD parameters (1–2,048
bytes). COPY_PARAMETERS returns all bytes without consuming readiness.
CLAIM requires the guest unique ID from TLV 210, as reported by
`PROC_PIDUNIQIDENTIFIERINFO`. Only root or an executable entitled
`com.apple.private.network.socket-delegate` can name another process.

- Local claims transfer unread state, flows and socket aliases.
  Inherited descriptors share their mapping.
- Across processes the session supports 32 offers in 72 KiB shared
  space. Rebuild the recipient policy from original parameters with an
  unread result. The producer reconciles on next NECP call or route
  tick, even without a route or DNS change.
- Lock mappings in address order before the offer table. Removal or
  last close withdraws offers. Reject unclaimed offers from dead
  producers. Preserve route, peer and [QUIC checks](boot42-quic.md).

## Video datagrams

The [socket layer](../../runtime/ikernel/src/bsd_net.rs) skips unsupported queue hints such as per-packet
`SO_TRAFFIC_CLASS` for IPv4 and IPv6 UDP. Linux schedules transmission.
Reject unknown IPv6 options on IPv6, truncated headers, invalid packet
info and malformed local controls. Converted loopback UDP omits controls.
Validate descriptors on local rights transfers.

Network.framework can request packet-sized `SO_SNDLOWAT` after a blocked
send. Linux rejects this setter. Retain the guest mark but use Linux
readiness. Apply receive marks on the host too. Defaults are 2,048
send bytes and one receive byte. Shrinking buffers permanently lowers
excess marks. Tracked duplicates share settings. `kern.ipc.maxsockbuf`
caps reported size at 8 MiB independent of TCP autotuning, UDP floor
and Linux bookkeeping.

## Android encoder output

The [guest codec](airplay-codec.md#negotiated-hevc-frames) and decoder share one VideoToolbox service and
socket. Keep one `oneios-encoder` endpoint. For [Packed AVC](https://github.com/tiann/iDroid/commit/89f12b6e) and
[HEVC](https://github.com/tiann/iDroid/commit/2ec513e1), the [MediaCodec backend](../../runtime/bridges/encoder/backend_ndk.rs) reads the owned format, accepts
split or packed AVC pairs and complete HEVC triples with three- or
four-byte start codes. Missing or malformed formats retain in-band
fallback.

Android 16 checks hardware acceleration and NV12 capability at actual
size, rate and bitrate. Retain vendor fallback on query or configuration
failure. This includes AVC recording. Preserve P010, still-image and
[ReplayKit](fwprep.md#replaykit-recording-on-updated-roots) behavior.

## VideoProcessing rate control

Apple's HEVC controller expects per-picture statistics MediaCodec cannot
supply, causing `-12902`. [Earlier S24 measurements](airplay-codec.md)
used AVC. [The loader](../../runtime/ikernel/src/loader/airplay.rs) selects host rate control after exec, before
guest code, including reused caches. Require the stock
`/usr/libexec/avconferenced` or its Cryptex path, codec availability,
exact cache UUID and SHA-256 match over 196 bytes spanning the decision
and both branches.

| V54 build | VideoProcessing subcache | HEVC decision | Ordinary encoder path |
| --- | --- | --- | --- |
| 24B156 | `.38` | `0x22c7a5298` | `0x22c7a5314` |
| 24C69 | `.40` | `0x230435f28` | `0x230435fa4` |

Both V54 caches match the original instruction pattern with relocated
calls and UUIDs distinct from the iPhone 14 cache. Unknown or altered
code stays intact. Only the sender's private mapping changes. Exec
remaps a dirty cache. Restoring the previous runtime reverses the change
next session without reinstalling firmware.

## Verification

```sh
bash runtime/ikernel/test-host.sh -- bsd_net:: bsd_sysctl::tests proc::tests::process_table_lifecycle
bash runtime/ikernel/test-host.sh loader::airplay
(cd runtime && cargo test --offline --locked -p oneencoder)
```

For stock fixtures set `ONEIOS_TEST_CACHE_24B156` and
`ONEIOS_TEST_CACHE_24C69` to private directories with main cache and
listed subcache. Append `-- --include-ignored` to the loader command.
The three loader tests included both caches and altered destination bytes.

[Original host results](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/airplay-mirroring.md) covered delegation, fork and eventfd
(62 passed, four ignored), UDP and TCP readiness (59 passed, one ignored)
and encoder output, duplicate or truncated sets, offsets, short buffers
and release (65 passed, one ignored).

On hardware verify `ikernel: avconferenced: using host rate control for HEVC streams`
alongside [actual delivery](airplay-codec.md#phone-verification).
Require rising receiver bytes, motion through rotation, recovery after
a brief stall and a clean second connection. Host tests cannot establish
receiver behavior.
