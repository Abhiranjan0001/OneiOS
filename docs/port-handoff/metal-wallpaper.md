# Metal wallpaper and shared IOSurface views

On S24 Ultra Boot 38, the wallpaper picker and unlock [captures](https://github.com/akshaynexus/OneiOS/blob/4e0c38219f1709bcfb8823f015e35b182bde7372/docs/port-handoff/metal-wallpaper.md)
showed six XB24 imports, BGRA scanout and 25,825/25,825 presents. Four
Mercury clients held 35 blocks with 109 downloads. Both logs include the
same nine MercuryPosterExtension guest faults at PC `0x2484380cc`.
The counters cannot identify the view or explain the color change.

## Reims surface cache

[Overlay 0014](../../runtime/ikernel-gpuhost/patches/reims-vgpu/0014-retain-iosurface-writers-across-image-moves.patch) in [PR 275](https://github.com/akshaynexus/OneiOS/pull/275) preserves writer identity across promotions.

- On each move, redirect **all** inherited references to the new cache entry.
  Otherwise a deferred surface moved to its pages and then to a private image
  leaves the original writer marking the intermediate image dirty. The next
  CPU lock sees stale data.
- Widen using the original format and storage needs. Carry forward promoted
  views’ formats and usages. A read-only RGBA view used to replace a BGRA
  writer’s descriptor, preventing the GPU copy and splitting the buffers.
  Each reader now gets its view of the same bytes and guest resource indices.

## Validation

Two regressions failed before the fix. The isolated surface suite passed
383 cases covering download after two moves, both channel orders, read-only
render-target views and promotion. Isolate global logger and counter tests
in separate processes. From the patched `reims-vgpu` tree with the matching
`metal2vulkan` sibling and pinned Rust toolchain, run

```sh
cargo test --offline --no-default-features --features testkit -p reims-vgpu --lib -- \
  a_surface_writer_ a_promotion_keeps_the_views_needed_for_a_later_move_in_place
```

[Boot 39](boot39-wallpaper.md) included the writer fix. To isolate it in
an approved A/B test, build `oneios-tool build ikernel gpu --gpu-parts lib`.
[Update and roll back](../build/v54.md#choose-the-component) the matching
`gpu/lib/libreims_vgpu.so` and `gpu/bin/reims-vgpu-compile` as runtime
`lib/` and `bin/` files together. The guest bundle and image stay unchanged.
Use [the same picker sequence](boot39-wallpaper.md#phone-verification)
and compare `gpu-host: surfaces:`, color and flashing as well as presents.
