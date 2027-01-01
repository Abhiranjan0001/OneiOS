# XnuPrelink pairing tests

The [matcher](https://github.com/UniXNU/XnuPrelink/commit/9b950f2e104da77f494e8f2735c6f044f0e4db4d)
provides 23F84 and 24A446 fixtures. [PR #315](https://github.com/akshaynexus/OneiOS/pull/315)
pins [26C5035r](https://github.com/UniXNU/XnuPrelink/commit/e1b222b7403073fbfd79fedbcbbb2632a313abbd)
separately. For packaging, run `scripts/setup/get-references.sh XnuPrelink`.
The script verifies the supplement revision and blob. Existing matcher
directories take priority. Only the missing 26C5035r file comes from the supplement.

[Host tests](../../tools/oneios-tool/crates/oneios-phone/src/kb.rs) use
synthetic matchers with tracked 24A446 and 24B156 records to verify fallback,
duplicates and missing inputs without external checkouts.

```sh
cargo test --locked --manifest-path tools/oneios-tool/Cargo.toml \
  -p oneios-phone --lib kb::tests -- --test-threads=8
```

With real fixtures, [both builds](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/kb-fixtures.md) passed `oneios-tool app kb`
validation with six tracked inputs and three matchers per `kb.json`.
