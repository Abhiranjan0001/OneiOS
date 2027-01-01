# Hosted interrupts, drivers and memory

[Patch index](README.md) · [Boot devices](../../../docs/booter-devices.md) · [Hardware bridges](../../../docs/hardware.md)

## SMP, interrupts and device faults

[0003](0003-smp-timer-irq.patch) extends the [hosted machine layer](notes-boot.md).
ArmCpu starts secondaries with `sheng-smp=1`. The host GIC supports both SGIs and
`armcpu-spi-ipi=1`. A synthetic topology such as `clusters=EEPPPPPP` belongs to
a bench without host topology.

| Path | Contract |
| --- | --- |
| PSCI `CPU_ON` | `LowResetVectorBase` branches to `hosted_cpu_start`. `hosted_secondary_entry` uses `xh_cpu.index` (CPU node `reg`) to select the interrupt stack and call `arm_init_cpu`. |
| CPU identity | Linux returns a constant MPIDR at EL0, so ArmCpu otherwise parks a secondary on affinity mismatch. [Post-link fixup](../../../tools/oneios-tool/crates/oneios-kernel/src/hosted_fixup.rs) rewrites MPIDR reads to load the index from x18. [Prelink](../../../tools/oneios-tool/crates/oneios-prelink/src/hosted.rs) handles kexts. Run fixup before any required seal. A boot-time rewrite failed the source POST with −2074. |
| Virtual timer | `hosted_timer_*` uses `timer_set` instead of trapping CNTV_TVAL. INTID 27 still reaches ArmCpu and `rtclock_intr`. Resuming an unmasked frame with a pending line must reassert it. |
| Device mapping | For an IOKit data abort in `xh_info.io_phys/io_size`, `hosted_kernel_device` selects `mmio_emulate` instead of `kernel_map`. Resume after the emulated instruction. Stop with register state on an unsupported access to avoid refaulting. `xh_frame.signo` distinguishes SIGTRAP from undefined instructions when ESR is zero. |

The standalone four-vCPU test passed POST and stopped at Image4 before ArmCpu.
See [collection evidence](notes-boot.md) for the subsequent eight-CPU boot.

## Driver registration

[OneiOSBridge.c](../../../drivers/bridge/OneiOSBridge.c) calls the linked archives
from `oneios_drivers_start`. Weak defaults let builds omit a device. Camera precedes
HID, then networking, audio, codec and baseband. HID follows backlight so the light
sensor can subscribe to readings. Use `oneios-tool build kernel` to generate the
archives and prelink them with a matching collection.

| Component | Dependency and failure signal |
| --- | --- |
| [AppleKeyStore](keystore/README.md), 0022 | Separate board late start. Keep the original SEP class outside the collection. `DONE MKB_INIT` proves boot-task completion. The software service provides no hardware security. [KeyMint](../../../docs/keystore-tee.md) is opt-in for new wraps. |
| [GPU](../../../docs/gpu-kernel.md), 0005 and 0024 | `oneios_gpu3d_start` starts NativeAdreno (AGXAccelerator under IOAcceleratorES, AGXDeviceUserClient). `hosted_pa_in_gpu_pool` permits both kernel and task maps between guest RAM and the boot framebuffer. The [board](../../../runtime/xnuhost/src/session/board.rs) reserves 8 MiB for 3D responses and 48 MiB for media when enabled. The combined limit is 64 MiB. |
| [HID](hid/README.md) | Touch, buttons and ALS share the checked IOHIDDevice layout. A bad `IOReportLegend::addReporterLegend` binding caused a PAC failure at start. Missing `IOSharedDataQueue::getQueueSize/setQueueSize` bindings reached panic stubs when backboardd opened services. |
| [VideoToolbox](codec/README.md) | `oneios_codec_start` registers the paravirtual driver and client. Publication requires the virtio-media device and guest enablement. Check `ONEIOS CODEC:` separately from an actual HEIC or video encode. |
| [Camera](../../../userland/camera/README.md), 0056 and 0090 | `AppleH9CamIn` leads CMCapture to `H9ISP.mediacapture` and `H9ISPCaptureDeviceCreate`. Before icon handling, `native_gpu_addon_mount` binds the Data add-on over `/System/Library/MediaCapture` read-only (scratch offset 0xa00). `oneios-camera-addon:` stage 5 status 0 confirms the view. Stage 1 status 2 means missing plug-in. `oneios-camera-plugin=0` disables service and mount. `sheng-gpu-addon=0` also skips the mount. |

## Hosted audio contract

[OneiOSAudio.c](audio/OneiOSAudio.c) starts UniXNU-droidvm's dynamic virtio-snd
transport. `droidvm_audio_attach` runs the IOAudio2Device initializer at module load.
Read the final [staged replacements](../../../tools/oneios-tool/crates/oneios-kernel/src/staged/audio.rs)
in order. Earlier edits in the same file use different buffer sizes.

| Interface | Default and constraints |
| --- | --- |
| Speaker and Mic | `oneios-audio-out-uid` and `oneios-audio-in-uid` select the UIDs. `none` omits the microphone. `oneios-audio-ring` and `oneios-audio-mic-ring` default to 12,000 frames (960–16,384). Both safety offsets (`oneios-audio-safety`, `oneios-audio-mic-safety`) default to 480 frames (240–4,096). |
| Clock | At 48 kHz a 240-frame period takes 5 ms. Each engine publishes sample and host times together. Split wraps use a bounce buffer. The old 8,192-frame ring could overrun by 208 frames and update zero time only every 245,760 frames. The HAL buffer limit is 3/8 of the ring up to 4,096. xnuhost supplies `oneios-audio-latency` from the helper unless overridden (kernel fallback 720 frames). |
| Scheduling | `oneios-audio-rt=1` requests 5 ms period and constraint, 2.5 ms computation and `TIMEOUT_URGENCY_SYS_CRITICAL` for the guest engines. Setting 0 uses kernel priority 81 and `clock_delay_until`. These are XNU policies. Hosted Linux vCPUs stay ordinary threads. |
| Speaker volume | The default curve follows UniXNU-sheng `c8f92b2`, `hal/ShengAudioPlugIn.c` (BSD-2-Clause-Patent), −36 × (1 − step/128)² dB. Half volume is −9 dB. `oneios-audio-curve=0` selects linear −64 to 0 dB (half −32). `oneios-audio-zero-step=N` mutes steps 0 through N on either curve (0–127, default 0). |
| Mic routing | Source ID 2 exposes `slct/dsrc/inpt` items `mc01`–`mc04` with selectors 2 and 8. Keep `dsrc` and `vlme` in one flat array. Without the source selection and volume controls, HAL drops Mic or fails `ssrc` with AURemoteIO −10851 or Safari −66637. |
| Actuator | When the host provides an actuator, UID `Actuator` routes mono S16 at 48 kHz to `oneios_haptic_actuator_play` instead of virtio-snd. Only then publish `/product/haptics closed-loop`. `oneios-actuator=0` disables it and `oneios-actuator-channels=2` selects stereo. |

[0052](0052-rt-computation-held.patch), adapted from macOS-DroidVM xnu-12377
0039, clamps computation to `max_rt_quantum` if the constraint permits it.
The HAL requested 1,200,000 ticks for 50 ms at 24 MHz. A 19.2 MHz counter allows
960,000. Refusing the request stopped I/O at zero frames and cost 3 s per mixer timeout.

The S24 Ultra published and played through audiomxd with `66faa3e8` on 12 November
2026. On 24 November, `e79886d9` showed average speaker lateness of 1.4–1.6 ms and
a 98 ms maximum while `VM_pageout_scan` consumed 14.7 s in 30 s. Kernel priority 81
trailed pageout and compressor (91) and high thread calls (93). Compare
`ONEIOS AUDIO: late periods:` for partial writes, speaker and actuator timing and
policy acceptance. See [audio measurements](../../../docs/hardware-audio.md).

## Guest freezer and host RAM

**Keep hosted RAM fixed, prefaulted and locked.** [0067](0067-ram-fixed.patch)
retains 0058's free-queue ordering while `XH_FEATURE_RAM_FIXED` disables giveback.
[Host discard](../../../runtime/xnuhost/src/discard.rs) also enforces fixed RAM.
XNU's internal freezer and the Linux host's RAM policy are separate.

### Freezer files

[0057](0057-swap-folder.patch) creates or repairs `/private/var/vm` as root:wheel
0755 before launchd, leaves unexpected files or links untouched and can be disabled
with `oneios-swap-folder=0`. New seeds include the directory. `vm_swapfile_open`
uses `O_CREAT | O_TRUNC | O_NOFOLLOW_ANY`. `oneios-swap:` logs the first and
every 64th failure per errno with the deepest existing directory, mount flags and
calendar time since guest boot. The absolute counter reflects host uptime.

| QEMU observation, 12 November 2026 | Meaning |
| --- | --- |
| errno 2 at +4 s, unnumbered `swapfile` | Freezer budget probe before root. The default daily budget remains. |
| errno 30 at +7 s, `swapfile0` | The sealed root is read-only before Data mounts. Creation retries on demand after at least 15 s. |
| `/private/var` read-write at +11 s (+365 s on first start) | Check failures **after** this point. `VM Swap Subsystem is ON` alone does not establish use. Check guest `vm.swapusage` or an actual file. |

A 2 GiB, 20 min run reached SpringBoard without a file. In `VM_PAGER_FREEZER_WITH_SWAP`
(mode 32), frozen and donated segments qualify, plus ripe segments with the optional
scavenger. General compressed segments require `VM_CONFIG_SWAP_IS_ACTIVE`.
The directory alone cannot solve the phone's 95%-of-one-vCPU pageout scan.

### Historical free-page reporting

[0058](0058-free-page-report.patch) puts recently freed pages first and untouched
or reported pages last. `vmp_hosted_reported`, the held count and the first reported
page track each color under the queue lock. Stock FIFO cycled allocations through
the entire memfd even with ample guest free memory. `oneios-free-report=0` restores
FIFO while retaining accounting. [0066 and 0067](notes-startup.md) supersede the
original 64-page batch size and giveback default.

The [reporting tunables](0066-free-page-runs.patch#L156-L167) use the prefix
`oneios-free-report-`. `oneios-free-report-ms` is 1,000 ms and
`oneios-free-report-log` is 30 s (zero disables periodic lines).
`oneios-free-report-keep` adds 32 MiB to the free target and
`oneios-free-report-hysteresis` adds 16 MiB. Patch 0066 raises
`oneios-free-report-batch` to 1,024 pages and sets `oneios-free-report-run`
to 256 pages. These limits do not enable giveback under fixed RAM.

In the nonfixed experiment, the utility thread took only cold regular free pages above
target plus keep and hysteresis. It removed each batch under the lock, dropped the
lock for masked `ram_discard` calls, then restored queue entries, woke waiters and
updated memorystatus. Off-queue pages could not be allocated. Cached, compressed
and wired pages stayed untouched. Deferred task unmaps had to finish before the
task resumed. `hosted_mapcheck=1` checked every 4 KiB part and `pmap_verify_free`.
Keep the [host rules](../../../runtime/xnuhost/include/xnuhost/free_report.h)
in sync with the kernel.

The [24A446 QEMU comparison](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/kernel/patches/oneios-hosted/notes-drivers.md) used eight vCPUs, 14,080 MiB and fresh Data
on 12 November 2026. Values are MiB. Both configurations exposed 13,761 MiB to XNU
with zero compressor occupancy.

| Metric | FIFO 420 s | 0058 420 s | FIFO 990 s | 0058 990 s |
| --- | ---: | ---: | ---: | ---: |
| Host memfd resident | 8,567 | 3,160 | 12,266 | 4,973 |
| Host available | 4,588 | 8,903 | 1,084 | 3,769 |
| Guest free | 11,310 | 11,032 | 9,048 | 9,084 |
| Active / inactive | 78 / 78 | 137 / 85 | 942 / 165 | 929 / 157 |
| Speculative / wired | 2,099 / 481 | 2,306 / 485 | 3,259 / 629 | 3,258 / 616 |

Queue order alone explained the difference. The reporter returned **zero** pages.
Launchd started at 306 versus 292 s and SpringBoard at 361 versus 333 s. The
control stopped at 1,003 s below 1,000 MiB host available. A 4 GiB stress run
(`ff87a7ee`, zero keep, 1 MiB hysteresis) returned 893 MiB in 3,650 batches
and 215,240 runs with no audit or ordering failures. The reporter consumed 35 s
of 840 s. A normal 4 GiB run returned nothing.

Historical QEMU costs were 5.2 µs per 16 KiB discard or 90 µs per contiguous
MiB. Reuse cost 11.7 µs per 16 KiB versus 6.0 resident, about 0.36 ms extra
per MiB. These figures do not establish phone behavior. Shmem huge pages can
split or remain allocated. GPU imports can pin old backing across guest reuse.
