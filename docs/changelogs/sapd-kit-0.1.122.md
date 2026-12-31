## Apple ID and App Store

- Routed [native App Store requests in `accountsd`](https://github.com/akshaynexus/OneiOS/commit/a841916a) while preserving Apple Media Services callbacks.
- Isolated [Store cooldowns and bounded pre-send retries](https://github.com/akshaynexus/OneiOS/commit/57c40962) so a transient failure does not delay unrelated sign-in requests.
