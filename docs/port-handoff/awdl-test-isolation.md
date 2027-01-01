# AWDL and baseband test isolation

Concurrent mock baseband activity could add or remove a 36-byte `pdp_ip0` record
before `awdl0`, shifting every boundary in the `SIOCGIFCONF` short-buffer test.
[PR #315](https://github.com/akshaynexus/OneiOS/pull/315) isolated the fixture.
Routing and interface-list tests now supply the same probe for absent,
unaddressed and addressed cellular links. Live calls still check the actual
socket unless an address exists. Tests sharing a process-wide socket or client
hold the baseband lock and clear overrides on exit.

From the repository root, with Cargo dependencies cached, run the mixed group.

```sh
bash runtime/ikernel/test-host.sh --offline --bin ikernel -- --test-threads=8 baseband::tests:: bsd_fs::tests:: bsd_if::tests::
```

[December 15, 2026 host results](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/awdl-test-isolation.md) went from 8 failures in 64 runs
to 256 clean runs, then 64 after integration. Twelve full parallel runs, six
integration tests and Android ARM64 compilation passed. These results cover
the test fixture. They establish no phone AirDrop result.
