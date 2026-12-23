# Screenshots during DRM takeover

Android's standard ADB screenshot does not see the guest's direct DRM scanout. This helper asks iOS to take its normal screenshot and downloads only the new image from the guest's Data store. It does not read raw scanout or bypass iOS capture policy; only the opt-in panel capture below does.

Run it while the supported Samsung phone is in takeover, unlocked, and displaying the intended guest screen:

```sh
oneios-tool phone --serial SERIAL screenshot --out /tmp/oneios-screen.png
```

Use SDR screenshots with thumbnail previews, which iOS saves automatically. In Settings → General → Screen Capture, Full-Screen Previews require an explicit save action; the script intentionally does not tap or dismiss another view. See [Apple's screenshot guide](https://support.apple.com/guide/iphone/take-a-screenshot-iphc872c0115/27/ios/27). The helper currently accepts only one newly persisted DCIM PNG. If no unique PNG is committed within the bounded wait, it returns an error rather than downloading a previously saved image. The screenshot remains in guest Photos.

Do not record benchmark timings during the screenshot, Photos save, or copying. Keep screenshots private unless the owner explicitly asks to share one. No switch to SHM is needed.

## Panel capture (opt-in, owner decision 2026-12-24)

iOS's screenshot re-renders the layer tree, so it can be right while the panel is wrong. On the Tab S9 in landscape, iOS's screenshot showed the weather widget clean while the panel showed grey bands. To see what the panel actually scanned out, the GPU host can write one presented frame to a file. This reads raw scanout, so it is off unless its directory exists:

```sh
adb shell su -c 'mkdir -p /data/local/tmp/oneios/session/scanout-capture'
adb shell su -c 'kill -USR1 $(pidof ikernel-gpuhost)'
```

The SIGUSR1 that starts the scanout comparison (`runtime/ikernel-gpuhost/src/scanout/changes.rs`) then waits up to 2 s for a presented frame (an idle screen presents nothing: touch it) and writes the first one as `scanout-SEQ.ppm` (binary PPM, the visible width, RGB) into that directory and logs `the scanout: captured the panel to ...`. Inside the iKernel session the GPU host sees that directory as `/data/session/scanout-capture` (its `/data` is the OneiOS store), so its log names that path. It needs a linear AB24 or XB24 scanout (the Tab S9's 2560x1600 buffers are). The conversion runs in four parallel strips on the comparison's own thread, never on the present path. Remove the directory to turn it off again. The pictures stay on the device until pulled; keep them private as above. The same SIGUSR1 also writes the GPU host's ring and client dump (`Host::dump` in `runtime/ikernel-gpuhost/src/host.rs`); it gathers those lines under its locks and writes them only after releasing them. Before 2026-12-24 it wrote them while holding the locks, and with NativeMetal V2 every capture was followed by `NativeAdreno IOSurface submission failed (status 0xe00002bf)`: a V2 call outlived the guest's 3 s timeout and that client stayed closed for the rest of the session, which also stalled the rounds' landscape step. Panel captures and rotation results from V2 rounds before that fix are not reliable.
