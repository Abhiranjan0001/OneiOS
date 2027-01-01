# Android manager and session ABI 1

The [pinned manager](https://github.com/akshaynexus/OneOS/tree/f09d40318bc2d952a2df67ad896db61481661b51)
in `app/` calls [runtime scripts](../runtime/scripts/) and the packaged CLI. Match
the installed app revision, active scripts, engine and runtime before diagnosing an
ABI mismatch. See the [original fork and Gradle evidence](https://github.com/akshaynexus/OneiOS/blob/06aefb0ae31653b13d43756cb82443c01aa40c97/oneos/interface.md).

## Trace a session

1. [Inspect the installed system](../docs/build/phone.md#boot-an-installed-system).
   Compare [package, manifest and staging records](staging.md).
2. <a id="4-how-the-switch-starts-xnuhost"></a>Trace [engine selection and startup](startup.md#4-how-the-switch-starts-xnuhost)
   and [switch progress](protocol.md#current-switch-progress). Acknowledgment, readiness
   and a usable first frame are separate checks.
3. <a id="6-stop-and-return"></a>Verify [return to One UI](recovery.md#6-stop-and-return)
   and <a id="6a-usb-and-adb-during-a-session"></a>[USB reconnection](recovery.md#6a-usb-and-adb-during-a-session).
   [Gunyah](startup.md#4c-gunyah-readiness) owns its own return.

See [app requests and log markers](protocol.md) for the CLI protocol, configuration,
storage, <a id="native-ios-273-update"></a>[native upgrade](protocol.md#native-ios-273-update)
and [restart rules](protocol.md#native-ios-restart-and-preflight).
