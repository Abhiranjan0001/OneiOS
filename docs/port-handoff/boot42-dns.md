# Native DNS failure handling after the Boot 42 capture

On [S24 Ultra Boot 42](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/boot42-dns.md#phone-evidence), two IPv4 en0
`receive_dns` failures after 2.423 and 2.426 s immediately preceded
WebKit `-1003`. Of 61 `NoSuchRecord` lines, 39 fell at 2.400–2.499 s.
One query can produce multiple lines. Guest and host dates differed
by a day. Two 1.2 s upstream timeouts could explain this duration.
Replies, exact deadlines and browser throughput impact remain unknown.

## Resolver contract

[PR 275](https://github.com/akshaynexus/OneiOS/pull/275) separated [upstream failure](native-dns.md) from a completed
negative lookup. Earlier [iKernel](../../runtime/ikernel/src/bsd_net.rs) and the [default guest helper](../../tools/oneios-tool/crates/oneios-tool/src/build_ikernel_guest.rs)
both converted failures to empty success.

| Upstream | `net.idroid.resolve4` | Loopback UDP |
| --- | --- | --- |
| A records | Ordered packed IPv4 addresses | Ordered A records, ≤16 within 512 bytes |
| NODATA or NXDOMAIN | Success, zero length | NOERROR, zero answers |
| No usable reply | Darwin EAGAIN, zero length | SERVFAIL, zero answers |

The private ABI combines both negative cases. [Native SAPD](../../tools/sapd/README.md#native-takeover-dns) propagates
errors, preserves order and can retry warm-up after a network change.
No SAPD update is needed. See [DNS-SD ownership and reference builds](airplay-resolver.md).

## Verification

With the host Unicorn dependency installed for SAPD, run

```sh
cargo test --locked --offline --manifest-path runtime/ikernel/Cargo.toml dns -- --test-threads=1
cargo test --locked --offline --manifest-path tools/sapd/Cargo.toml httpc::tests::native_dns
```

The previous helper failed the error fixture. ASan/UBSan replay of eight
packets covered two sysctl failures, an empty answer, two ordered addresses,
AAAA and local A, SRV and TXT. The signed arm64e helper resolved 73 imports.

For device validation update iKernel and the signed helper together using
[the migration and rollback procedure](airplay-resolver.md#validation-and-staging).
Require temporary failure on controlled upstream timeout and recovery
on the next healthy lookup. Verify WebKit and DNS-SD before and after
Wi-Fi rejoin separately. The fix has host evidence only.
