# S24 Ultra rear camera on native iKernel, Boot 38

[Boot 38 on SM-S928B](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/boot38-camera.md) used the Boot 29 provider on iPhone18,2
24B156. The 4000×3000 profile included wide, ultrawide, telephoto, front
and three rear groups. The HAL enumerated [all five lenses](rear-hal.md)
but received only mode 7. Front role 2 streamed after 494 ms. Boot 27
also requested only front. H13 slot 3 dotFix refused 191 seconds before
the Boot 38 request, yet the same error accompanied nine rear streams
and a 1920×1080 still on Boot 21. It cannot diagnose a rear HAL failure.

## Rear group initialization

After `setActiveStreams:`, `BWFigVideoCaptureSynchronizedStreamsGroup`
checks `CameraViewMatrix` on every member. The NV12 provider lacks poses,
so `_getViewAndPoseMatrices` reads group `Extrinsics`.
`BWFigCaptureSynchronizedStreamsGroup copyProperty:error:` rejected the
unlisted key with -12787 before provider dispatch. Only success or -12782
lets initialization reach zoom setup. The [group initialization fix](https://github.com/akshaynexus/OneiOS/commit/e28b0775f7fa1cd607fc65e2bdc69d5fc6ac44ab)
advertises a read-only collection and returns an empty dictionary.
The reader tolerates absent pairs. There are no measured transforms.
Front needs no rear group. [Boot 39](boot39-camera.md) exposed a
separate stream lookup failure.

The [upstream ultrawide change](https://github.com/tiann/iDroid/pull/722) after `3bf37771725b` added physical ports,
back preset fallback and mode 6 at logical wide minimum zoom. OneiOS
already had distinct Fig ports and fallback. Keep mode 5 for rear role
selection and replay focus, exposure, zoom, flash and torch controls.
[Upstream NV12 packing](https://github.com/tiann/iDroid/pull/1019) and the parallel Rust packer run after open.

## V54 lens geometry

Fig `PixelSize` takes micrometres per pixel. [CameraLink](https://github.com/tiann/iDroid/blob/4f79795334eaa7c6323c096ebaf842e37a57a26e/app/src/dev/idroid/panel/CameraLink.java) converts
width from millimetres first. The nominal S24 defaults for wide,
ultrawide, 3× and front are 2.4, 1.4, 1.12 and 1.12 µm. Wide uses
the binned 4080-column readout. At 4000×3000 all projections match
22, 14, 61 and 25 mm equivalents within 1 mm. Explicit inventory wins.

The [PR 275](https://github.com/akshaynexus/OneiOS/pull/275) host replay changed only those four properties. Stock,
live and repeated inputs yielded identical plist SHA-256
`ddf32d371d6a852c7b27fcc97e487fbb43e47600232e74a78fb0d415449cf434`.
Signed arm64e provider CDHash was `56612a545bb30ddedbe84eb69ae93dd1a31a8a06`.
See [provider regression checks](boot39-camera.md#verification).
