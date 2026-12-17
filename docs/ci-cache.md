# CI compile caches

The Linux host-test and runtime jobs restore Cargo artifacts after selecting the
Rust toolchain. The cache includes workspace crates, the machine-smoke Android
targets, and the native iKernel and GPU host build targets. Only trusted pushes
to main save these caches.

Cargo still checks its inputs and rebuilds stale crates. The test and package
commands continue to run on a cache hit. A first run is cold; compare the
Cargo step durations and cache restore time against the next applicable run.

## Linux Reims/Metal and Turnip

The runtime job restores distinct Reims/Metal and Turnip build caches. Each key
tracks the corresponding patch series, source pins, build recipe, compiler
environment and absolute build paths. Changes to one overlay series do not
evict the other cache. The builder still checks the patched source, invokes
Cargo and Meson/Ninja, stages outputs and verifies the finished package.

Neither cache stores the packaged runtime or the signed iOS guest. A cache
miss is a normal source build, not a reason to skip a check.

## Parallel package tests

The existing package suite starts as soon as the workflow plan succeeds,
alongside macOS Reims. It never reads the Mac build artifacts. Its cache is
separate from production packaging because the test suite builds a synthetic
version. The existing `runtime` check passes only if both the package suite
and the verified runtime package job pass. The release still requires that
same check.
