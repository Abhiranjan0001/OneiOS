# Native rear camera streams and photo quality

## Boot 47 evidence

On the S24 Ultra, the camera provider enumerated the following routes. The maximum
is the largest YUV output within the current 4096×3072 still lane. An open can negotiate
less if the HAL rejects that size alongside preview. The stock Camera attempts in
`before-camera.log` reached only role 2 on the helper. The 4000×3000 acknowledgement
is the expected maximum for that front sensor.

| Guest role | Android camera ID | Open through | 35 mm equivalent, rounded | Maximum still | Minimum focus distance, diopters |
| --- | --- | --- | --- | --- | --- |
| 1 wide | 0 | directly | 22 mm | 4080×3060 | 10 |
| 2 front | 1 | directly | 25 mm | 4000×3000 | 5 |
| 3 ultrawide | 2 | directly | 14 mm | 4000×3000 | 20 |
| 4 tele3 | 6 | parent 0 | 61 mm | 4000×3000 | 2.5 |
| 5 tele5 | 7 | parent 0 | 113 mm | 4080×3060 | 1.25 |

## Fixes

The native socket regression originally sent a 4000×3000 still limit on a live lens
change after the first lens acknowledged that size. With a lens advertising 4080×3060,
1920×1080 and 1440×1080, the same-aspect selection then chose 1440×1080. Every
`SelectRole` now requests the full lane, just as the first start does. The helper picks
the sensor size independently and reports the negotiated mode. The parallel packer
still honors the dimensions already sent to the iOS client.

An ordinary shutter request used the preview intent (1). The Android HAL now fetches
the provider's still template once for a configured photo stream and uses still intent
(2) on each shot, even without flash or bracketing. The helper preserves vendor defaults
and applies exposure, zoom and focus for the active lens. A missing or malformed photo
template falls back to preview defaults with photo intent. An explicit restore prevents
the next preview request from inheriting one-shot settings. The NDK path is unchanged.

## Verification

Run these commands from `runtime/`.

```sh
cargo test --locked -p onecamera
cargo test --locked -p xnuhost --lib camera_link::
cargo clippy --locked -p onecamera --all-targets -- -D warnings
```

Host-tested and Android arm64 cross-built. Phone verification is pending. Stage matching
`bin/xnuhost`, `bin/oneios-camera` and the guest ISP provider. For each lens compare
`hal: opening cam` and the physical ID with `role N started` and `role N streaming`.
Check for a logical retry separately. A logical zoom fallback cannot establish that
the requested telephoto sensor supplied the image. Verify the dimensions of the
dedicated `hal: still` and the saved photo, focus on near and far subjects, then check
preview recovery and color. The guest may encode a different size from the HAL output.
The host fixes do not explain a guest camera graph failure before the rear open.
