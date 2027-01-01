# Guest compatibility at iDroid c5efe1f5

At [iDroid c5efe1f5](https://github.com/tiann/iDroid/tree/c5efe1f58703263a01c37bf9b2a7309d6f10f957) the [guest builder](../../tools/oneios-tool/crates/oneios-tool/src/build_ikernel_guest.rs) needed new `speaker WriteMix`
and `StreamState fields` patch locations and the relocated clipboard entry
point and plist.

- [Multi-port capture](https://github.com/tiann/iDroid/pull/722) added an ultrawide device. OneiOS kept front and
  back streams, V54 groups and rear lens selection over the back stream.
  The format gained [maximum exposure duration](https://github.com/tiann/iDroid/pull/1950) without control changes.
- After [iPad downmixing](https://github.com/tiann/iDroid/pull/1551), apply the record writer at stereo output and
  retain the [clock lifecycle](boot42-audio-clock.md). The [optional microphone](https://github.com/tiann/iDroid/pull/609)
  required two endpoints absent at this revision.
- After [the share sheet change](https://github.com/tiann/iDroid/pull/1295), the [OneiOS foreground app](../../userland/ikernel-clipboard/Clip.m) calls
  `startClipboard` in `dev.idroid.clip`. Include `network_check.h` in the
  installer stamp.
- Link [motion](https://github.com/tiann/iDroid/pull/2104), [poster](https://github.com/tiann/iDroid/pull/1626) and [PVRTC](https://github.com/tiann/iDroid/pull/1502) test frameworks. Sign the
  [location test](https://github.com/tiann/iDroid/pull/888) with and without its reader entitlement.

## Host verification

```sh
cargo test --locked --offline --manifest-path tools/oneios-tool/Cargo.toml -p oneios-tool --bin oneios-tool build_ikernel_guest
oneios-tool build ikernel guest --out out/idroid-guest-c5efe1f5
```

The [comparison](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/idroid-guest-c5efe1f5.md#host-verification) passed 13 builder tests and
verified audio, camera, DNS, clipboard and installer signatures. All five
also built against [3bf37771](https://github.com/tiann/iDroid/tree/3bf37771725bf09e4e95c1e4a2e5e5575ac6e889). The [follow-up xtool build](idroid-next.md) included four
initially skipped shaders.

## Phone verification

The [SM-S928B boot](idroid-c5efe1f5.md#phone-verification) on 24B156 enumerated five cameras and delivered
`first PCM, 960 frames, passthrough=true` to 48 kHz stereo AAudio.
At 20 s the speaker reported one underrun and zero overflows. That run
left per-lens frames, stills, audio restart and clipboard unverified.
