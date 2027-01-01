# Verify native camera capture

On the Galaxy S24 Ultra (SM-S928B, iOS 27.3 24C69), Camera saved JPEGs on all
five routes in one session. A later build rendered RAW16 through `CIRAWFilter`
twice on ultrawide and once on wide. The 3× stream configured RAW16 only.
5× and front RAW rendering and **all post-RAW saves** remain unverified.
See [HAL IDs, fixed apertures, dimensions and EXIF](port-handoff/rear-hal.md).

## Next phone session

1. With One UI active, compare `oneios-tool phone camera-modes` and
   `oneios-tool phone camera-modes --backend ndk`. Neither exposed 50 or 200 MP
   stills on SM-S928B. Require a saved file with genuine sensor detail before
   claiming higher resolution. For authorized changes, use the
   [camera-only update](build/v54.md#updating-native-v54-camera-support).
2. In Camera, repeat a still on every lens. Use front expand for full width.
   4× and 8× digitally crop 3× and 5×. A larger shared output adds no detail.
   Match the physical ID, RAW16 still, `RAW16 guest render ok (Apple CIRAWFilter)`
   and **one new photo** per shutter. Record [fallbacks](booter.md#native-camera-stream-changes).
   Verify orientation, dimensions, EXIF, color and sharpness.
3. Alternate near text and a distant textured target in good light. Test single,
   continuous, macro and manual focus where supported, including video.
   A dim wall produced failed locks and scan timeouts.
4. Vary exposure both ways, lock and release AE/AF and change lenses. Compare
   requested bias, HAL compensation and EXIF. Zoom just after the shutter and
   check the saved crop. Check [flash behavior](../runtime/bridges/camera/README.md#native-ikernel-focus-exposure-and-flash).
5. Count requests, renders and saves during rapid shots. Measure preview pauses,
   [movie size, cadence, focus and audio sync](hardware-camera.md#ikernel-rear-video-and-43-capture)
   and thermal pressure. Confirm return to One UI with SELinux enforcing.
   Keep photos, logs and identifiers private.

## Engineering follow-up

- Isolate RAW development from preview reads. Limit concurrent photos end to end.
  Bounded request tags cannot protect the single still slot from a later still.
  Keep the submitted zoom with each shot.
- Distinguish failed AF from a lock in guest feedback. Handle worker creation
  failure without a partial frame or helper exit.
- Validate different telephoto ratios, missing lenses, fixed-focus fronts and YUV-only
  devices. Host tests cover eight ultrawide/telephoto combinations.
  [In-memory DNG development](userland.md#native-sensor-still-processing) and NV12
  preview leave ProRAW export, Deep Fusion and RAW video unverified.
