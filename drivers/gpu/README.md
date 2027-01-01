# Hosted graphics

[Hosted XNU](../../docs/gpu-paths.md#hosted-xnu-graphics) uses the
[virtio-gpu transport](../../runtime/xnuhost/src/virtio_gpu.rs) and
[guest GPU archive](../../docs/gpu-kernel.md). Check the installed Metal
bundle before diagnosing [Adreno or Xclipse](../../docs/gpu.md). Native
iKernel uses a separate [graphics service](../../runtime/ikernel-gpuhost/PROTOCOL.md).
