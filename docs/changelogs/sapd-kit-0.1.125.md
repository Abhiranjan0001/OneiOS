## Apple ID sign-in

- [Sign-in timeouts](https://github.com/akshaynexus/OneiOS/commit/30d49d64) now start with each request, so device uptime can no longer cause an immediate timeout.
- [Failed connection attempts](https://github.com/akshaynexus/OneiOS/commit/e05f52fb) now share a four-second limit before the sign-in service tries the system network client.
