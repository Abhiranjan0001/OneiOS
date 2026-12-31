# Screenshots during DRM takeover

Android's standard ADB screenshot does not see the guest's direct DRM scanout. In an awake, upright native iKernel SDR session, `oneios-tool phone screenshot --out /tmp/oneios-screen.png` captures the compositor and writes a private sRGB PNG on the host. This requires the updated phone runtime.

To save an ordinary iOS screenshot in Photos, run the gesture capture while the supported Samsung phone is in takeover, unlocked, and displaying the intended guest screen.

```sh
oneios-tool phone --serial SERIAL screenshot --photos --out /tmp/oneios-screen.png
```

Use SDR screenshots with thumbnail previews, which iOS saves automatically. In Settings → General → Screen Capture, Full-Screen Previews require an explicit save action; the script intentionally does not tap or dismiss another view. See [Apple's screenshot guide](https://support.apple.com/guide/iphone/take-a-screenshot-iphc872c0115/27/ios/27). The helper currently accepts only one newly persisted DCIM PNG. If no unique PNG is committed within the bounded wait, it returns an error rather than downloading a previously saved image. The screenshot remains in guest Photos.

Do not record benchmark timings during the screenshot, Photos save, or copying. Keep screenshots private unless the owner explicitly asks to share one. No switch to SHM is needed.

## Panel capture (opt-in, owner decision 2026-12-24)

iOS's screenshot re-renders the layer tree, so it can be right while the panel is wrong. On the Tab S9 in landscape, iOS's screenshot showed the weather widget clean while the panel showed grey bands. To see what the panel actually scanned out, the GPU host can write one presented frame to a file. This reads raw scanout, so it is off unless its directory exists:

```sh
adb shell su -c 'mkdir -p /data/local/tmp/oneios/session/scanout-capture'
adb shell su -c 'kill -USR1 $(pidof ikernel-gpuhost)'
```

The SIGUSR1 that starts the scanout comparison (`runtime/ikernel-gpuhost/src/scanout/changes.rs`) then waits up to 2 s for a presented frame (an idle screen presents nothing: touch it) and writes the first one as `scanout-SEQ.ppm` (binary PPM, the visible width, RGB) into that directory and logs `the scanout: captured the panel to ...`. Inside the iKernel session the GPU host sees that directory as `/data/session/scanout-capture` (its `/data` is the OneiOS store), so its log names that path. It needs a linear AB24 or XB24 scanout (the Tab S9's 2560x1600 buffers are). The conversion runs in four parallel strips on the comparison's own thread, never on the present path. Remove the directory to turn it off again. The pictures stay on the device until pulled; keep them private as above. The NativeAdreno (V2) listener and its workers are `ikernel-gpuhost` processes too, so that `pidof` also names them; since 2026-12-24 they ignore SIGUSR1 and SIGUSR2. Before that the signal ended them (the default action), every V2 client lost its connection for the session (`NativeAdreno IOSurface submission failed (status 0xe00002bf)`, then `host import failed (status 0xe00002cd)`) and the panel froze, so panel captures, rotation and freeze results from V2 sessions that were sent SIGUSR1 before then are not reliable.
