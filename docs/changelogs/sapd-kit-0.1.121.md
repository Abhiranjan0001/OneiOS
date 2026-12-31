## Apple ID and iCloud

- Fixed a [connection lifetime bug](https://github.com/akshaynexus/OneiOS/pull/612) that could crash Settings, the App Store or Apple ID services.
- [iCloud sign-in](https://github.com/akshaynexus/OneiOS/commit/050de038) now returns the original result or error to the app.
- [Repeated sign-in and renewal requests](https://github.com/akshaynexus/OneiOS/commit/00c81174) back off automatically. You can still sign in manually.
