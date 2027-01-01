# Check an Xclipse RadeonSI candidate on A56 or A57

<a id="xclipse-radeonsi-test-candidate-a56--a57"></a>

[PR #155](https://github.com/akshaynexus/OneiOS/pull/155) removed Darwin
stderr redirection after `dup2` killed the A57 fork's sandboxed compositor.
The cause of the [A56 black screen](https://github.com/akshaynexus/OneiOS/issues/98)
remains uncertain. v0.1.69 reused v0.1.68 guest binaries. A runtime swap
alone could not test this change.

## Build a local pair

Use a clean checkout, [20F66 stubs and pinned Mesa](build/guest.md#galaxy-a56-guest-mesa)
and new, shell-safe output paths. Keep Apple stubs, caches and images private.
From the repository root build both arm64 bundles together.

```sh
d="$PWD/out/xclipse-20F66-test"
IOS_TBD="$PWD/out/ios16-tbd" oneios-tool build guest radeon --out "$d"
oneios-tool ios addon "$d/candidate.gpuaddon" \
  --metal "$d/OneiOSRadeonMetal.bundle" --gl "$d/gl/OneiOSRadeonGL.bundle"
```

Check both `oneios-target` files for `iPhone10,3 20F66`, the [Mach-O reports](build/guest.md#verify-xclipse-metal-and-opengl-es)
and `candidate.gpuaddon.cdhashes` for Metal, AIR and GL. Keep the source and
Mesa commits and [0005](../userland/metal-amd/patches/mesa/0005-oneios-radeonsi-screen.patch)
digest with the result.

## Verify an existing test archive

The [older wrapper](../userland/metal-amd/build-test-candidate.sh) expects a
CDHash list from [`ios gpuaddon`](../tools/oneios-tool/crates/oneios-ios/src/metal.rs),
which writes only the archive. Use `ios addon` above for the pair and list.
For an existing [#168 archive](https://github.com/akshaynexus/OneiOS/pull/168)
in the wrapper's original flat layout, use
`bash userland/metal-amd/build-test-candidate.sh verify DIR`.
It requires regular nonempty files, no symlinked bundles, matching targets,
`SOURCE.txt` (`kind=test-only`, `guest=iPhone10,3 20F66` and a 40-digit
lowercase hex commit) and `SHA256SUMS`. It recomputes hashes from a fixed
file list, ignoring paths supplied by the archive.
The [host fixture](../userland/metal-amd/tests/host.sh) uses dummy files.
Neither check authenticates signatures or proves a boot.

## Compare an authorized hosted test

Use only an existing SM-A566E or fork SM-A576B hosted installation matching
the target. Preserve image, kernel, settings, original pair, sidecar and trust
data. Check compositor survival through GL startup, visible frames, touch
and return. On failure restore the originals and retain separate guest and
host logs. This adds no upstream A57 profile or release assets.
