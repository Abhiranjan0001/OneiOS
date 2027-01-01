# Host hardware bridges

Start with the [engine and symptom](../../docs/hardware.md). Hosted XNU
pairs these bridges with [guest drivers](../../drivers/README.md) over
virtio. [iKernel](../../docs/native-runtime.md) reuses host services through
native adapters. [onebridges](lib.rs) depends on `xh-core` and re-exports
`onehal`. The session owner, xnuhost, depends on the bridges.

## Source map

| Responsibility | Implementation and contracts |
| --- | --- |
| Profile and backend | [Host table](hw/host_device.rs), [selection](hw/hw_backend.rs) and [diagnostics](hw/hw_log.rs). Check the [effective per-bridge setting and fallback](../../docs/hardware-platform.md#7e-samsung-treble-and-automatic-backends). |
| HAL transport | [onehal](hal/mod.rs) handles Binder lookup, descriptor checks and AIDL/HIDL parcels without Android libraries. [Fake HALs](hal/fake.rs) read test values from files. |
| Wire ABI | [Rust protocols](proto/) mirror [bridge](../../drivers/bridge/oneios_bridge_proto.h) and [actuator](../../drivers/haptics/oneios_actuator.h) headers. [Tests](proto/test_proto.rs) compare constants, sizes and offsets via [cheader](proto/cheader.rs). [Wi-Fi](wifi/proto.rs) mirrors [station messages](../../drivers/net/oneios_wifi_proto.h). |
| CPU and sensors | [Placement](../../docs/hardware-platform.md#host-placement), [brightness](brightness/README.md), [motion and light](sensors/README.md), [battery](battery/README.md), [thermal protection](thermal/README.md). |
| Input and sound | [Haptic routing](../../docs/hardware-haptics.md), [playback](../../docs/hardware-audio.md), [volume and recording](../../docs/hardware-audio-capture.md). |
| Media | [onecamera](camera/README.md) shares frames with the guest. [oneencoder](encoder/README.md) handles both MediaCodec directions. |
| Mobile service | [Baseband](baseband/README.md), [onecell](cell/src/) and [data slot selection](../../docs/hardware-radio.md#identifying-the-mobile-data-slot). |
| Logging | [br_log!, br_error!, br_info! and br_debug!](log.rs) share `xh_core::log::set_sink` and truncate at a UTF-8 boundary within 511 bytes. Filter test `Capture` output because all threads contribute. |

<a id="into-xnuhost-bridges---booter"></a>

## Session lifecycle

[Hosted setup and teardown](../xnuhost/src/session/bridges.rs) own the following resources.

1. Read topology from `/sys` and build `CpuPlan::make_with` before publishing
   the device tree. The default order is E then P. Profiles can select fast
   cores first or all P. At `BOARD_CPUFREQ` each vCPU gets a `CPUFREQ_WINDOW`.
   `Cpufreq::with_apply` updates placement and utilization for the running
   threads. `uclamp-rule=all` uses `Cpufreq::new`.
2. Assign a separate MMIO window and interrupt to each [virtio device](devices/).
   Worker threads synchronize with the guest through `xh_core::virtio`.
   [Runtime switches](switches.rs) use relaxed atomic reads on the data path.
3. On return close resources explicitly. Device references can outlive session
   teardown, so destructors alone cannot restore Android state.

| Hosted node | Setup and failure behavior |
| --- | --- |
| `/arm-io/bridge` | `BridgeConfig` supplies optional HCI, haptics, brightness, battery, thermal, [Keystore 2](keystore.rs) and log endpoints. Backlog is 256 messages. Guest OS logs rotate at 64 MiB to `.1` with the previous nonempty boot in `.prev.log`. Failure to attach an opted-in keystore or an explicitly requested modem can fail startup. |
| `/arm-io/net` | `wifi::wlan::prepare` returns a station open callback and guest MAC. [Network backends](net/) also support a simulated radio, tap and the `wifi=cell` synthetic AP over NAT. [Frame path](../../docs/hardware-wifi.md#hosted-radio-and-frame-path). |
| `/arm-io/virtio-snd` | `AudioHelper` serves AAudio. If unavailable, `NullAudio` supplies silence. Check for the device and a real stream separately. |

The stop path closes cellular and keystore handles, stops sensor streams
and the motor, closes the camera, stops both audio directions and signals
the helper. `Bright::shutdown` restores the panel, touch and pen ICs and
sensor state. Battery and thermal readers stop and the internal thermal
ceiling resets to 1024. `wifi::wlan::close` releases the station. IRadio
callbacks detach before Android telephony restarts. [oneios-net.sh](net/oneios-net.sh)
removes tap routes, policy rules and NAT chains on `down`.

### Wi-Fi service selection

[Vendor Wi-Fi startup](../../docs/hardware-wifi.md#vendor-wi-fi-stack) uses
AIDL or a vendor HIDL station. Inspection can query HIDL without adding an
interface or disconnecting. Keep [scan generations](../ikernel/PORTING.md#wi-fi-scan-generations)
and [association replies](../../docs/hardware-wifi.md#native-wi-fi-join-results)
separate. Release the request queue lock during radio I/O. Each callback
retains its own session sink, a weak control reference and a teardown flag
to suppress late events ([iDroid](https://github.com/tiann/iDroid/commit/686d425c)).

Hosted [Wonder](../../docs/hardware-airdrop.md#hosted-xnu-transport) reserves
queue space for disable. Shutdown takes priority over queued work.
[Native AWDL](../../docs/hardware-airdrop.md#native-ikernel-awdl) uses a
session-owned Ethernet TAP and the same protocol core. Keep the Wi-Fi event
stream nonblocking so an empty read cannot hold mDNSResponder's resolver
lock. [Guest browse checks](../../docs/port-handoff/airplay-browse.md) test
multicast and DNS-SD independently.

### Native Bluetooth rings

[HAL ownership](../../docs/hardware-bluetooth.md#hal-selection-and-ownership)
and [H4 and Skywalk](../../docs/hardware-bluetooth.md#h4-and-skywalk) cover
channel reservations, partial sends and controller reset. The [simulator](bt/hci_sim.rs)
returns Bluetooth 5.4 Command Complete or Command Status, rejects vendor
commands, advertises `OneiOS sim` on LE scans and drops data.

### Native cellular

[Serving system discovery](baseband/backend/serving.rs) borrows a private
NAS client before forwarding guest QMUX1 requests. Only a validated physical
reply establishes [host-managed firmware](../../docs/cellular.md#host-managed-modem-startup).
The guest opens its own channel. A separate discovery context keeps the
NAS watcher alive across guest closes without periodic status polls.

### Native speaker recovery

On [MMAP fallback](../../docs/hardware-audio.md#recovering-a-disconnected-native-speaker)
the writer bounds unread accepted frames by the last valid endpoint capacity. It
tracks successful writes across
[stale positions](../../docs/hardware-audio.md#accounting-for-native-writes-during-recovery),
excludes helper silence from the replay and keeps any unsent guest tail
separately. Run `cargo test --locked -p onebridges --lib -- native_mmap_ native_recovery_`
in `runtime/` to check repeated and backwards positions, partial writes and normal
recovery. Retryable open failures keep the requested stream and use the same
backoff before or after the initial wait. If the speaker socket breaks,
`NativeSpeaker` starts a new helper on PCM demand and resends START and the
rejected packet once.

## Audio helper protocol

[Each SOCK_SEQPACKET message](audio/proto.rs) starts with four bytes
(`kind`, `output`, `channels`, `reserved`) and a little-endian 32-bit `value`.
Output 1 means speaker, 0 means microphone.

| Kind | Payload or value |
| --- | --- |
| 1 `AU_START`, 2 `AU_STOP` | Start at the given sample rate or stop. At the first complete IDAU frame, native 48 kHz stereo uses `AU_START_PASSTHROUGH` in `reserved` to disable hosted clock correction. |
| 3 `AU_PCM`, 4 `AU_STATE` | PCM carries up to 960 interleaved S16LE frames with count in `value`. State reports zero or errno. |
| 5 `AU_PROBE`, 6 `AU_LATENCY`, 7 `AU_TOLD` | Silent output probe, result in 48 kHz frames (0 unknown), then the latency published to iOS. |
| 16 `AU_NATIVE_LEVEL_PCM` | Unscaled stereo plus IDVL gain as f32 bits. Derive frames from packet length. A distinct type prevents an older helper playing unscaled PCM at full volume. |
| 17 `AU_PREPARE_INPUT` | `AudioHelper::spawn_native_mic` prepares a stopped 48 kHz mono AudioRecord. Input START, PCM and STATE echo a nonzero recording number in `reserved`. Hosted input uses zero. |

## Build and test on the host

From the repository root, [build the runtime](../../docs/build/runtime.md)
with `oneios-tool build runtime out/stage-24B156`. This writes a local
directory. [The builder](../../tools/oneios-tool/crates/oneios-tool/src/build_runtime.rs)
packages static `bridgectl`, `wifictl`, `brightctl`, `batteryctl`, `thermalctl`
and `sensorctl`, dynamic `oneios-audio`, `oneios-camera`, `camctl`,
`oneios-encoder` and `encctl`, and `oneios-net.sh` in `bin/`.

Use `oneios-tool build runtime --test` for the [host suite](../../docs/build/runtime-tests.md).
For focused checks, run the relevant command. Set `ONEIOS_HOST_PROPS` to a
private `getprop` dump when replaying a device profile.

```sh
cargo test --manifest-path runtime/Cargo.toml --locked -p onebridges
cargo test --manifest-path runtime/Cargo.toml --locked -p onebridges --test hal_binder --test test_hidl_binder --test test_aidl_binder
cargo test --manifest-path runtime/Cargo.toml --locked -p onebridges --lib -- audio::idle:: native_idle native_passthrough
ONEIOS_HOST_PROPS=FILE cargo run --manifest-path runtime/Cargo.toml --locked -p onebridges --bin bridgectl -- host
```

- [Binder tests](tests/) run without root using a private [binderfs](hal/binderfs.rs)
  in a Linux user namespace. Check for explicit skips if namespaces or
  `CONFIG_ANDROID_BINDERFS` are unavailable. Empty `CONFIG_ANDROID_BINDER_DEVICES`
  leaves just `binder-control`, so tests use `BINDER_CTL_ADD`. The fake
  service manager retries `BINDER_SET_CONTEXT_MGR`
  on `EBUSY` for up to 2 s between scenarios.
- `hal_binder` exercises fake health, thermal, power and vibrator services.
  `test_hidl_binder` covers HIDL Bluetooth and the AIDL-only layout on a
  second device (`ONEIOS_BINDER`). `test_aidl_binder` covers the supplicant.
- [Network tests](net/test-oneios-net.sh) check rule deletion by selector.
  [Wonder tests](wifi/test_wonder.rs) simulate nl80211. [Audio tests](audio/test_audio_helper.rs)
  deliver the full mixer or MMAP backlog before recovery, including the
  [Boot 39 case](../../docs/port-handoff/boot39-audio.md). The host
  fixture uses `ONEIOS_AUDIO_SYSTEM_SERVER=0` to model takeover. Leave
  system-server detection enabled beside Android.

## On the phone

Follow [hardware checks](../../docs/build/hardware.md#hardware-checks) first.
Use `oneios-tool phone status`, `oneios-tool phone cpu` and, for porting,
`oneios-tool phone hw --out out/private/phone-hw`. Keep device IDs,
networks, addresses and captures private. The [Android manager](../../docs/build/hardware.md#use-the-android-manager)
runs standard checks. `oneios-tool checks --json` lists them and
`oneios-tool checks classify bt --exit N < FILE` interprets saved output.

For helper-only checks use an authorized rooted phone with Android running,
iOS stopped and a matching runtime already staged. Set `ANDROID_SERIAL` to
the intended device and run `adb -s "$ANDROID_SERIAL" shell su -c sh`.
In that phone shell, select the runtime binaries. Run only the relevant checks.

```sh
cd /data/local/tmp/oneios/runtime/bin || exit 1
./bridgectl host
./wifictl status
```

`host` marks the selected profile with `*`. `automatic (untested)` shows
available GPU, panel and backend facts. Confirm acceleration separately.
`ONEIOS_HOST_DEVICE` accepts `auto`, `none` or a profile name. Test fixtures
can also set `ONEIOS_HOST_ROOT`. Explicit settings take precedence.

### Inspect and test haptics

The following checks read capabilities without playing or cancelling effects.

```sh
./bridgectl haptic-inspect
./bridgectl haptic-hal-inspect
./bridgectl haptic-hal-primitives
ONEIOS_HAPTIC_NATIVE_IMPACTS=1 ONEIOS_HW_BACKEND_HAPTICS=treble ONEIOS_HW_FALLBACK=0 ./bridgectl haptic-native-inspect
```

Compare evdev slots and periodic, sine, custom and gain support with HAL
version, composition limits, primitive durations and presets. Native impacts
require TICK, CLICK and HEAVY_CLICK. See the [fake motor checks](../../tools/oneios-tool/tests/phone/hw-backend.sh).

With permission to vibrate, choose one test while the motor is idle.
`ONEIOS_HAPTIC_ACTIVE_TEST=1 ./bridgectl haptic-hal-click` plays CLICK at
MEDIUM. Substitute `haptic-hal-heavy-click` for HEAVY_CLICK at STRONG.
Each requires an advertised preset and avoids a trailing `off()`.
`./bridgectl haptic 200 1000` and `./bridgectl haptic-pattern` (three taps
and a ramp) wait for the worker and fail on rejected or zero played effects.
S26 Ultra evdev rejected `FF_SINE` with `EINVAL` despite apparent success
in older tools. Its default uses IVibrator v3 (`0x3c`).
[S26 Ultra fork contributions and test history](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/runtime/bridges/README.md#L252-L274).

### Check Bluetooth ownership

1. Record the original setting and turn Bluetooth off in Android.
   `./bridgectl bt` takes the controller.
2. Check registration, initialization status 0, then both Command Complete
   events. Expect `0e 04 01 03 0c 00` (Reset) and `0e 0a 01 09 10 00` plus
   six address bytes in little-endian order. The tool counts events and
   can miss incorrect replies.
3. Separate service lookup denial, initialization rejection and a missing
   callback after 15 s. Check `hal_bluetooth` access denials. Restore the
   previous Bluetooth setting and verify Android can use the controller.

### Inspect Wi-Fi or test an isolated AP

- `./wifictl status [IFACE]` reads the MAC, supplicant network IDs and
  signal. `./wifictl chip status` checks HAL version, chip and interfaces.
  Chip start and stop disrupt Android. A missing station may mean Wi-Fi
  is off. A missing service can mean lookup denial.
- `./wifictl scan [SECONDS [IFACE]]` initiates a scan (6 s on `wlan0` by
  default). Check frequency, signal and security. For radio inventory and
  the separate active monitor test see [P2P and Wonder](../../docs/hardware-airdrop.md#radio-inventory-and-receive-test).
- Only with approval to disconnect Android, use
  `./wifictl join SSID [PASSPHRASE [SECONDS]]` on a test AP. Use disposable
  credentials because arguments are visible. The SSID limit is 32 bytes,
  a nonempty passphrase 8–63 bytes. The tool takes `wlan0`, clears IPv4 and
  changes supplicant and offload state. Expect `join: joined` within the
  32 s association wait and a DHCP offer in four attempts over 8 s. An
  offer does not prove a lease. The tool stays 5 s by default, then leaves
  and releases Wi-Fi. Verify Android reconnects.

### Restore Wi-Fi after a forced stop

Only after confirming no session owns the interface, inspect the settings
and identify the matching saved state. Preserve a copy before repair.
With authorization, run `./wifictl restore /data/local/tmp/oneios/session/wifi.state`
for a hosted session. A standalone join uses `/data/local/tmp/wifi.state`.
Restore consumes the file and attempts to restore GRO, supported hardware
GRO/LRO and IPv6 settings. Recheck them and verify Android reacquires its
network and IP address separately.

### Measure audio round trip

Choose a safe volume and restore it afterward. The helper keeps Android's
volume while `system_server` runs. Obtain consent before microphone use.

1. `./bridgectl audio ./oneios-audio` measures latency, then plays 440 Hz
   at −30 dBFS (2 s default, 1–30 s). A 500 ms gap precedes 500 ms of
   660 Hz to check stream reuse. Compare probe frames, actual sharing mode,
   underruns and [AAudio timestamps](../../docs/hardware-audio.md#measure-latency).
2. For capture, `./bridgectl audio ./oneios-audio 12 record` follows
   playback with 2 s of microphone input (96,000 expected frames).
   The tool fails on zero frames. All-zero samples can still pass despite silencing.
3. `./bridgectl audio-loop ./oneios-audio 10` records 1–20 clicks (default
   10) of 1 kHz at −30 dBFS, 20 ms each and 500 ms apart. Detection uses
   eight times the median 1 ms RMS noise level with a floor of 50 (~−56 dBFS)
   and a 400 ms window. The test fails if it detects fewer than half.
   Check volume and microphone access if none register.
4. Record count, median and range. This bounds speaker latency from above
   because it includes the air (~0.5 ms) and microphone path. Compare
   [earlier S24 Ultra results](../../docs/hardware-audio.md#reference-measurements)
   only under equivalent conditions.
