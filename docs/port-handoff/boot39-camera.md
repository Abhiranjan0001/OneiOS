# Native rear camera on SM-S928B, Boot 39

[Boot 39](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/boot39-camera.md#phone-evidence) used the [group Extrinsics fix](https://github.com/akshaynexus/OneiOS/commit/e28b0775f7fa1cd607fc65e2bdc69d5fc6ac44ab) and
[V54 pixel pitches](https://github.com/akshaynexus/OneiOS/commit/92ca226acd3fd78ccd5fdbfc7c8daf8b5ae4a293) on 24B156 (profile `ddf32d37…`, ISP `ac2b37be…`).
Only mode 7 reached the host. Front role 2 streamed 1920×1080 on camera 1.
In nine seconds 150 attempts to commit Camera’s graph failed with -12787.
Each Back stream property failure reached `BWFigVideoCaptureStream.m:543`
and then `BWFigVideoCaptureDevice.m:2728` and `:1584`, hence 300 device
assertions.

## Rear stream property

With `activePortTypes.count > 1`, `BWFigVideoCaptureStream` calls
`getProperty:error:` at unslid `0x1b0613d38` for
`SynchronizedStreamsSecondaryStreamConfiguration` and reads integer
`PrimaryToSecondaryFrameRateRatio`. CMCaptureCore’s Slave and Secondary
symbols share the two strings. The group’s `SecondaryStreamConfigurationByPortType`
inside `PrimaryStreamConfiguration` cannot satisfy an individual stream read.
Both the [pinned iDroid provider](https://github.com/tiann/iDroid/blob/3bf37771725bf09e4e95c1e4a2e5e5575ac6e889/guest/camera/provider.m) and [later multi-port provider](https://github.com/tiann/iDroid/blob/4f79795334eaa7c6323c096ebaf842e37a57a26e/guest/camera/provider.m) lacked it.

The [generated provider](../../tools/oneios-tool/crates/oneios-tool/src/build_ikernel_guest.rs)
advertises a read/write rear stream collection. Following
`_slaveConfigurationForStream:`, the NV12 single-lens default uses a 1:1
ratio without frame skipping, secondary output or history. A direct
`setMasterStream:allStreams:` write must supply a positive numeric ratio.
Copy under the stream lock and restore defaults on clear.

## Verification

[PR 275](https://github.com/akshaynexus/OneiOS/pull/275) host checks covered generated list, read, write and reset
branches plus C helper lens selection and control replay. Linux cannot
exercise CMCapture. The signed provider had CDHash
`2eb989960f4b71e38013bf18274281b0762cb520` and SHA-256
`f9d362e8a632579890a285176b9136c461b4fc79d5a3c66fcd29619ebb716534`.

```sh
cargo test --locked --manifest-path tools/oneios-tool/Cargo.toml -p oneios-tool --bin oneios-tool build_ikernel_guest::
```

Boot 47 used the provider installed on Boot 40. The lookup succeeded
but eight attempts lacked an input to a still sink. Only front opened.
See [the later 24C69 fix and phone tests](rear-hal.md) and
[scoped V54 camera update](../build/v54.md#updating-native-v54-camera-support).
Verify the Back copy and -12787 errors disappear before diagnosing the HAL.
