# Native rear camera streams and photo quality

On SM-S928B, iOS 27.3 (24C69), Camera kept the Back source active while
switching physical lenses. [Run 7](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/rear-hal.md) saved all five JPEGs and
returned to One UI with SELinux enforcing. Rear scaling to the common size
adds no detail. The 4× and 8× buttons include digital zoom.

| Role | Button | HAL ID | 35 mm equivalent | Closest focus (D) | HAL still | Saved JPEG | EXIF |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 1 wide | 1× | 0 | 22 mm | 10 | 4080×3060 | 4080×3060 | 6.3 mm f/1.7 |
| 2 front | Expanded | 1 | 25 mm | 5 | 4000×3000 | 4000×3000 | 3.3 mm f/2.2 |
| 3 ultrawide | 0.5× | 2 | 14 mm | 20 | 4000×3000 | 4080×3060 | 2.2 mm f/2.2 |
| 4 tele3 | 4× | 6 via 0 | 61 mm | 2.5 | 4000×3000 | 4080×3060 | 7.9 mm f/2.4 |
| 5 tele5 | 8× | 7 via 0 | 113 mm | 1.25 | 4080×3060 | 4080×3060 | 18.6 mm f/3.4 |

The [Boot 47 inventory](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/rear-hal.md#boot-47-evidence) already showed these
YUV maxima but only front opened. Simultaneous preview may negotiate less.
With One UI active, `oneios-tool phone camera-modes` and its `--backend ndk`
variant showed one aperture per route and no larger JPEG or YUV.
Maximum-pixel-mode rows for IDs 5 and 7 stopped at 1920×1080.

## From graph failure to saved photos

- After [the stream property fix](boot39-camera.md), the 24C69 baseline
  failed 240 graph builds with -16401. Single-stream preview removed the
  secondary-frame requirement. Shared Fig geometry resolved wide mode
  across rear ports. Restoring output configurations fixed the 420f pool
  exception.
- Replacing three competing rear connections with one yielded 300 Back
  PrimaryScaler frames in 10 s and zero on both standby nodes. Role 1
  streamed 1920×1080 NV12 and advertised 4080×3060. Role 3 opened ID 2.
  Rear viewfinder and shutter still failed. At 1.585× front saved
  2522×1892 from 4000×3000. Expanding to 1× preserved all pixels.
- Limiting active sources to Back enabled preview, tap autofocus and a
  wide JPEG. After switching to 0.5×, `AeBiasMilliEv(1274)` yielded
  `ae_comp=13` but the shutter stalled at `Switch-over in progress (primary:1`.
  Choosing BackSuperWide waits for a secondary frame that one socket
  cannot deliver. Keep Back selected while routing roles.

## Sensor feedback

The [low-light trials](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/rear-hal.md) used 1920×1080 preview at a requested
30 fps and NV12 through run 11. Focus accuracy, motion, optical resolution,
P010 and Samsung high-megapixel modes remain unverified.

| Test | Evidence |
| --- | --- |
| Crop and EV | At 3× and 5× the requests on IDs 6 and 7 were 1.004× and 1.0×. The latter reported 1.00×. Converting raw Q8 gain fixed an invalid 345 EV tag. Wide +0.5 and expanded front −0.9 EV matched HAL +5 and −9 steps. A +0.4 setting also encoded as +1/3 EV. |
| Touch | Rear tap at 38%, 35% sent identical AF and AE bounds (1781, 4951)–(3656, 7451) in 10,000 units. All routes received regions. Wide returned `af_state=4 ae_state=3 ae_comp=4`. Front long-press and tap sent `AeLock(true)` then `AeLock(false)`. |
| Focus and quality | 3× locked. Front and 5× also ended scans unlocked (5). Wide frame 323 used HIGH_QUALITY for all six controls. Front used five with aberration off. Its single retry at 334 ended in `FailedLock` at 349. |
| Result queue | Before reading from frame zero, ultrawide frame 57 missed both stamps and 692 locked. After the fix, the shot starting at 12 was ready at 28 with AF 4 and AE 2 at 22. Wide locked at 34. Both teles were still scanning at 850 ms and front retry failed despite six JPEG saves. The [HAL](../../runtime/bridges/camera/backend_hal.rs) allows 1,700 ms only with settled exposure and motion or active single-shot scan. |

### Apple RAW development on the phone

[Run 13](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/rear-hal.md#apple-raw-development-on-the-phone) logged format 2
(calibrated Bayer) and `RAW16 guest render ok (Apple CIRAWFilter)` twice
on ultrawide 2 at 4000×3000 and once on wide 0 at 4080×3060. Physical 6
configured 4000×3000 RAW16. Render acknowledgment precedes ISP delivery.
Telephoto and front development and all post-RAW Photos saves remain
[open](../camera-todo.md).

## Lens inventory

For the V54 record format use `bin/camctl --backend auto inventory` in
the staged runtime with iOS stopped. [Auto](../../runtime/bridges/camera/core.rs)
prefers Camera2 NDK with the framework running. For physical IDs hidden
by logical cameras, `bin/camctl --backend hal inventory` tries AIDL then
HIDL. Enumeration skips the capture core, stand-in, callbacks and open.
Exit 1 means failure or no assigned roles. Only explicit `--backend test`
permits synthetic host data.

[stdout](../../runtime/bridges/camera/meta.rs) contains one ASCII
`oneios-camera-v1` line per assigned role with whitespace-separated
`key=value` pairs. Optional unknown values use `-`. The live helper prefixes
`oneios-camera: ` and splits video and FPS data into separate records.
Never mix sessions or backends.

| Field | Meaning |
| --- | --- |
| `role`, `facing`, `logical` | Role name from the table, front/back, 1 for logical multi-camera or 0 |
| `id_hex`, `parent_hex` | Lowercase hex UTF-8 IDs up to 31 bytes. Direct routes lack a parent. |
| `orientation` | Clockwise mount in degrees, including zero |
| `still_w`, `still_h` | Largest even YUV within 4096×3072 before concurrent preview |
| `min_focus_d` | Diopters, zero for fixed focus. Positive values give rounded `1000 / D` mm. Actual controls depend on request keys. |
| `equiv35_mm` | First focal length × 43.27 mm / sensor diagonal |
| `pixel_um` | Physical width in µm / full default pixel-array width. Preserve pitch even for binned arrays. Crop, scaling and Bayer grouping cannot establish further YUV binning. |
| `focal_mm`, `aperture` | First physical focal length and smallest positive f-number |
| `videoModes`, `fpsRanges` | Compact JSON arrays of modes with minimum frame durations and frame-rate ranges. The parser also accepts `measuredVideoModes`. |

### Native firmware profile selection

[parse_inventory](../../tools/oneios-tool/crates/oneios-fwprep/src/camera_inventory.rs)
requires a complete stream with usable wide and front. Duplicate roles
or IDs, contradictory parents or facing, partial records and invalid
geometry reject the input. An unassigned logical parent may be absent.
Keep Android IDs out of the plist. Include ultrawide if present. Both
teles share one V54 port with 3× base optics, or use the lone 5× directly.
The runtime switches sensors. [Fallback policy](../build/v54.md#camera-profile-limits)
belongs to the caller.

## Capture invariants

- On Camera2/provider fallback rematch role and facing before size, rate
  and orientation. A fixture reused primary ID 3 instead of secondary
  6 via 0. Another accepted 5× with only wide and front. Preserve the
  original error on a missing alternate and retry the primary next time.
  Explicit substitution on smaller devices reports the chosen role.
- Every `SelectRole` requests the full still lane. A stale 4000×3000
  limit forced 1440×1080 instead of 4080×3060 when 1920×1080 was also
  available. Report the negotiated size. Parallel packing honors dimensions
  already promised to the guest.
- Fetch the HAL still template once per configured stream. Apply active
  lens controls and intent 2 even for ordinary shots. If invalid, use
  preview defaults with intent 2. Restore preview intent 1 and settings
  afterward. The NDK path is independent.

## One private Camera capture

In an authorized live native session, open Camera in Photo mode, verify
lens, shutter and non-sensitive scene. Choose a fresh base in an existing
directory without links. Substitute shutter percentages across and down.

```sh
oneios-tool phone camera-photo out/rear-wide --tap X Y
```

The tool checks takeover, lit panel and engine PID, taps once and allows
12 seconds for one recent HEIC or JPEG in numbered Photos folders. Stale
or multiple additions, interrupted sessions, links, collisions and malformed
containers block copying. The private `.HEIC` or `.JPG` copy (0600) retains
metadata including possible location. The original remains in Photos.
Check there before any retry. Keep photos, logs, screenshots and firmware private.

## Verification

```sh
cargo test --locked --manifest-path runtime/Cargo.toml -p onecamera
cargo test --locked --manifest-path runtime/Cargo.toml -p xnuhost --lib camera_link::
cargo clippy --locked --manifest-path runtime/Cargo.toml -p onecamera --all-targets -- -D warnings
cargo test --locked --manifest-path tools/oneios-tool/Cargo.toml -p oneios-fwprep camera_inventory::
```

Fixtures cover all eight optional rear-lens subsets, escaped IDs, fixed
focus, missing data, optics, framing, repeat profile updates, bad routes
and byte-identical HEIC/JPEG copies. Only SM-S928B verified these JPEGs.
For another phone use the [matching host and ISP](../build/v54.md#updating-native-v54-camera-support).
Check mode 5, `hal: opening cam 0`, role 1 streaming and visible preview.
For each role distinguish physical selection from logical zoom retry.
Compare `hal: still` and saved dimensions, near/far focus, exposure,
color, flash, torch off and preview recovery.
