# Capture the native iKernel display

Android screenshots miss direct DRM scanout. Use a runtime with the
[GPU snapshot listener](../tools/oneios-tool/crates/oneios-phone/src/snapshot.rs)
in an authorized, awake, upright SDR session. Choose a **new** host path.

```sh
oneios-tool phone --serial SERIAL screenshot --out screen.png
```

Check the private sRGB PNG. If capture fails, verify the active iKernel session,
compatible GPU host and SDR output. Keep DRM enabled. Exclude capture and copying
from benchmark timings. Never share a screenshot without explicit permission.

## Test iOS Photos only

Use `--photos` only for an explicit test of iOS's own screenshot workflow.
It triggers the button chord on a supported unlocked Samsung takeover, flashes
the screen and leaves a copy in Photos. Select SDR and thumbnail previews in
**Settings > General > Screen Capture**. [Full-screen previews](https://support.apple.com/guide/iphone/take-a-screenshot-iphc872c0115/27/ios/27)
need manual saving. The helper never dismisses a view or downloads an old file.
It fails unless exactly one new DCIM PNG persists within the timeout.
