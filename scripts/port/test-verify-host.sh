#!/bin/sh
# Host test of scripts/port/verify-host.sh against stand-in phones: a getprop that answers from the environment and a
# sysfs/dev tree in a temporary folder. Run by runtime/host-tests.sh (part "port") and by hand.
set -eu
HERE=$(cd "$(dirname "$0")" && pwd)
T=$(mktemp -d)
trap 'rm -rf "$T"' EXIT
cat > "$T/getprop" <<'EOF'
#!/bin/sh
case "$1" in
  ro.product.model) echo "$FAKE_MODEL" ;;
  ro.product.device) echo "$FAKE_DEVICE" ;;
  ro.soc.model) echo "$FAKE_SOC" ;;
  ro.soc.manufacturer) echo "$FAKE_SOC_VENDOR" ;;
  ro.board.platform) echo "$FAKE_BOARD" ;;
esac
EOF
chmod +x "$T/getprop"
pass=0
fail() { echo "FAIL: $*" >&2; exit 1; }

# phone MODEL DEVICE SOC BOARD GPU(kgsl|amdgpu|none) [SOC_VENDOR]: a fresh stand-in root
phone() {
  rm -rf "$T/root"
  mkdir -p "$T/root/sys/module/udmabuf/parameters" "$T/root/sys/devices/system/cpu/cpu0" "$T/root/sys/devices/system/cpu/cpu7"
  echo 64 > "$T/root/sys/module/udmabuf/parameters/size_limit_mb"
  echo 1024 > "$T/root/sys/module/udmabuf/parameters/list_limit"
  case "$5" in
    kgsl) mkdir -p "$T/root/sys/class/kgsl/kgsl-3d0/device"; echo 0x44050000 > "$T/root/sys/class/kgsl/kgsl-3d0/device/chipid" ;;
    amdgpu)
      mkdir -p "$T/root/dev/dri" "$T/root/sys/class/drm/renderD128/device"
      : > "$T/root/dev/dri/renderD128"
      echo DRIVER=sgpu > "$T/root/sys/class/drm/renderD128/device/uevent" ;;
  esac
  FAKE_MODEL=$1 FAKE_DEVICE=$2 FAKE_SOC=$3 FAKE_BOARD=$4 FAKE_SOC_VENDOR=${6:-}
  export FAKE_MODEL FAKE_DEVICE FAKE_SOC FAKE_BOARD FAKE_SOC_VENDOR
}
run() { VERIFY_HOST_GETPROP="$T/getprop" VERIFY_HOST_ROOT="$T/root" sh "$HERE/verify-host.sh" > "$T/out" 2>&1; }
# expect EXIT TEXT NAME
expect() {
  rc=0; run || rc=$?
  [ "$rc" = "$1" ] || { cat "$T/out" >&2; fail "$3: exit $rc, expected $1"; }
  grep -qF -- "$2" "$T/out" || { cat "$T/out" >&2; fail "$3: no '$2'"; }
  pass=$((pass + 1)); echo "ok $pass: $3"
}

phone SM-S928U e3q SM8650 pineapple kgsl;  expect 0 "profile ok (s24-ultra)" "the S24 Ultra passes"
grep -qF "kgsl chipid: 0x44050000" "$T/out" && grep -qF "udmabuf list_limit: 1024" "$T/out" && grep -qF "cpus: 2" "$T/out" || fail "S24 facts"
# Every other S24 Ultra model number (runtime/bridges/hw/host_device.c's record): the same check, the same profile.
for m in SM-S928B SM-S928U1 SM-S928W SM-S928N SM-S9280; do
  phone "$m" e3q SM8650 pineapple kgsl;    expect 0 "profile ok (s24-ultra)" "the S24 Ultra $m passes"
done
phone SM-S938B pa3q SM8750 sun kgsl;       expect 0 "profile ok (s25-ultra)" "the S25 Ultra passes"
phone SM-S931B pa1q SM8750 sun kgsl;       expect 0 "profile ok (s25)" "the base S25 passes"
phone SM-S936B pa2q SM8750 sun kgsl;       expect 0 "profile ok (s25-plus)" "the S25+ passes"
phone SM-S936B pa1q SM8750 sun kgsl;       expect 2 "device=pa1q (expected pa2q)" "an S25+ model with the base S25's codename is refused"
phone SM-F741B b6q SM8650 pineapple kgsl; expect 0 "profile ok (flip6)" "the Galaxy Z Flip6 passes"
phone SM-F741B e3q SM8650 pineapple kgsl; expect 2 "device=e3q (expected b6q)" "a Flip6 model with the S24 Ultra codename is refused"
phone SM-F741B b6q SM8750 pineapple kgsl; expect 2 "soc=SM8750 (expected SM8650)" "a Flip6 model on another SoC is refused"
# The Pixel 6 Pro (docs/pixel6pro.md): raven, ro.soc.model=Tensor.
phone "Pixel 6 Pro" raven Tensor gs101 none;  expect 0 "profile ok (pixel-6-pro)" "the Pixel 6 Pro passes"
phone "Pixel 6 Pro" oriole Tensor gs101 none; expect 2 "device=oriole (expected raven)" "a Pixel 6 Pro model with another codename is refused"
# The Galaxy S23 (issue #111): SM-S911, dm1q, SM8550, kalama.
phone SM-S911B dm1q SM8550 kalama kgsl;    expect 0 "profile ok (s23)" "the base S23 (SM8550) passes"
phone SM-S911U dm1q SM8550 kalama kgsl;    expect 0 "profile ok (s23)" "a US S23 model passes"
phone SM-S911B dm2q SM8550 kalama kgsl;    expect 2 "device=dm2q (expected dm1q)" "a base S23 model with the S23+'s codename is refused"
phone SM-S911B dm1q SM8650 kalama kgsl;    expect 2 "soc=SM8650 (expected SM8550)" "an S23 model on an SM8650 is refused"
# The Galaxy Tab S9 Wi-Fi (docs/tab-s9.md): SM-X710, gts9wifi, SM8550, kalama.
phone SM-X710 gts9wifi SM8550 kalama kgsl; expect 0 "profile ok (tab-s9-wifi)" "the Galaxy Tab S9 Wi-Fi (SM-X710) passes"
phone SM-X710 dm1q SM8550 kalama kgsl;     expect 2 "device=dm1q (expected gts9wifi)" "a Tab S9 model with the S23 codename is refused"
phone SM-X710 gts9wifi SM8650 kalama kgsl; expect 2 "soc=SM8650 (expected SM8550)" "a Tab S9 model on an SM8650 is refused"
# The Galaxy S23 Ultra (issue #531): SM-S918, dm3q, SM8550, kalama.
phone SM-S918U1 dm3q SM8550 kalama kgsl;   expect 0 "profile ok (s23-ultra)" "the US unlocked S23 Ultra (SM-S918U1) passes"
phone SM-S918B dm3q SM8550 kalama kgsl;    expect 0 "profile ok (s23-ultra)" "the global S23 Ultra (SM-S918B) passes"
phone SM-S918U1 dm1q SM8550 kalama kgsl;   expect 2 "device=dm1q (expected dm3q)" "an S23 Ultra model with the base S23's codename is refused"
phone SM-S918U1 dm3q SM8650 kalama kgsl;   expect 2 "soc=SM8650 (expected SM8550)" "an S23 Ultra model on an SM8650 is refused"
# The Galaxy S22 for au (#652) and REDMAGIC 11 Pro+ (#642) require exact identities.
phone SCG13 SCG13 SM8450 taro kgsl
mv "$T/root/sys/module/udmabuf" "$T/no-udmabuf"
expect 0 "profile ok (s22)" "the au S22 passes without udmabuf"
phone scg13 ScG13 sm8450 TARO none;       expect 0 "iKernel requires hardware Metal" "SCG13 casing is ignored and missing chipid does not imply 2D"
phone SCG130 SCG13 SM8450 taro kgsl;      expect 2 "unsupported model" "SCG13 is not a model prefix"
phone SCG13 g0q SM8450 taro kgsl;         expect 2 "expected SCG13" "SCG13 rejects the S22+ codename"
phone SCG13 SCG13 SM8550 taro kgsl;       expect 2 "expected SM8450" "SCG13 rejects a different SoC"
phone SCG13 SCG13 SM8450 kalama kgsl;     expect 2 "expected taro" "SCG13 rejects a different board"
phone NX809J NX809J SM8850 canoe kgsl QTI; expect 0 "profile ok (redmagic-11-pro-plus)" "the REDMAGIC 11 Pro+ passes"
phone nx809j Nx809J sm8850 Canoe none qti; expect 0 "iKernel requires hardware Metal" "NX809J casing is ignored and missing chipid does not imply 2D"
phone NX809JX NX809J SM8850 canoe kgsl QTI; expect 2 "unsupported model" "NX809J is not a model prefix"
phone NX809J m3q SM8850 canoe kgsl QTI;   expect 2 "expected NX809J" "NX809J rejects the S26 Ultra codename"
phone NX809J NX809J SM8750 canoe kgsl QTI; expect 2 "expected SM8850" "NX809J rejects a different SoC"
phone NX809J NX809J SM8850 "" kgsl QTI;   expect 2 "expected canoe" "NX809J requires the board"
phone NX809J NX809J SM8850 canoe kgsl;    expect 2 "expected QTI" "NX809J requires the SoC manufacturer"
phone NX809J NX809J SM8850 canoe kgsl nubia; expect 2 "expected QTI" "the phone manufacturer cannot substitute for the SoC manufacturer"
# The Galaxy S22+ (docs/s22.md): SM-S906, g0q, SM8450, taro; kernel 5.10, no udmabuf.
phone SM-S906U1 g0q SM8450 taro kgsl;      expect 0 "profile ok (s22-plus)" "the Galaxy S22+ (SM-S906U1) passes"
phone SM-S906B g0s s5e9925 s5e9925 kgsl;  expect 2 "expected SM8450" "the Exynos Galaxy S22+ is refused"
phone SM-S906U1 g1q SM8450 taro kgsl;      expect 2 "device=g1q (expected g0q)" "an S22+ model with another codename is refused"
phone SM-S906U1 g0q SM8550 taro kgsl;      expect 2 "soc=SM8550 (expected SM8450)" "an S22+ model on an SM8550 is refused"
# The Galaxy S22 Ultra (docs/s22-ultra.md): SM-S908, b0q, SM8450, taro; measured SM-S908U1.
phone SM-S908U1 b0q SM8450 taro kgsl;      expect 0 "profile ok (s22-ultra)" "the Galaxy S22 Ultra (SM-S908U1) passes"
phone SM-S908U b0q SM8450 taro kgsl;       expect 0 "profile ok (s22-ultra)" "the Galaxy S22 Ultra (SM-S908U) passes"
phone SM-S908B b0s s5e9925 s5e9925 kgsl;  expect 2 "expected SM8450" "the Exynos Galaxy S22 Ultra is refused"
phone SM-S908U1 g0q SM8450 taro kgsl;      expect 2 "device=g0q (expected b0q)" "an S22 Ultra model with the Plus codename is refused"
phone SM-S908U1 b0q SM8550 taro kgsl;      expect 2 "soc=SM8550 (expected SM8450)" "an S22 Ultra model on an SM8550 is refused"
phone SM-S928U pa3q SM8750 sun kgsl;       expect 2 "soc=SM8750 (expected SM8650)" "an S24 model on an SM8750 is refused"
phone SM-S948B m3q SM8850 canoe kgsl;      expect 0 "profile ok (s26-ultra)" "the S26 Ultra passes"
phone SM-S942B m1q SM8850 canoe kgsl;      expect 0 "profile ok (s26)" "the base S26 (SM8850) passes"
phone SC-51G m1q SM8850 canoe kgsl;        expect 0 "profile ok (s26)" "the docomo S26 (SC-51G) passes"
phone SM-S941B m1q SM8850 canoe kgsl;      expect 0 "profile ok (s26)" "the S26 SM-S941 (SM8850) passes"
phone SM-S942B m1s s5e9965 s5e9965 amdgpu; expect 0 "profile ok (s26-exynos)" "the base S26 (Exynos) passes"
phone SM-S948B m1q SM8850 canoe kgsl;      expect 2 "device=m1q (expected m3q)" "an S26 Ultra model with another codename is refused"
# The Exynos Galaxy S24 (docs/s24-exynos.md): SM-S921B, e1s, s5e9945; the Snapdragon SM-S921U is not this row.
phone SM-S921B e1s s5e9945 erd9945 amdgpu; expect 0 "profile ok (s24-exynos)" "the Exynos S24 (SM-S921B) passes"
grep -qF "amdgpu render node: /dev/dri/renderD128" "$T/out" || fail "the Exynos S24's render node line"
phone SM-S921B r12s s5e9945 erd9945 amdgpu; expect 2 "device=r12s (expected e1s)" "an S24 model with the S24 FE's codename is refused"
phone SM-S921U e1q SM8650 pineapple kgsl;  expect 2 "unsupported model" "the Snapdragon S24 is not the Exynos row"
phone SM-S921B e1s SM8650 pineapple kgsl; expect 2 "soc=SM8650 (expected s5e9945)" "an S24 model with the wrong SoC is refused"
phone SM-S921B/DS e1s s5e9945 erd9945 amdgpu; expect 2 "unsupported model" "unverified model suffix is refused"
phone SM-A566E a56x s5e8855 s5e8855 amdgpu; expect 0 "amdgpu render node: /dev/dri/renderD128" "the A56 passes, with its render node"
grep -qF "profile ok (a56)" "$T/out" || fail "A56 profile line"
phone SM-A566E a56x s5e8855 s5e8855 none;  expect 0 "amdgpu render node: none" "an A56 without the render node says so"
# The Galaxy A55 (docs/a55.md): SM-A556, a55x, s5e8845; its kernel reports sgpu on the amdgpu UAPI.
phone SM-A556B a55x s5e8845 s5e8845 amdgpu; expect 0 "profile ok (a55)" "the A55 (SM-A556B) passes"
grep -qF "drm driver: sgpu" "$T/out" || fail "the A55's DRM driver line"
for m in SM-A556E SM-A5560; do
  phone "$m" a55x s5e8845 s5e8845 amdgpu; expect 0 "profile ok (a55)" "the A55 $m passes"
done
phone SM-A556B a55x s5e8845 s5e8845 none;   expect 0 "amdgpu render node: none" "an A55 without the render node says so"
phone SM-A556B a56x s5e8845 s5e8845 amdgpu; expect 2 "device=a56x (expected a55x)" "an A55 model with the A56's codename is refused"
phone SM-A556B a55x s5e8855 s5e8855 amdgpu; expect 2 "soc=s5e8855 (expected s5e8845)" "an A55 model on the A56's SoC is refused"
phone SM-A356B a35x s5e8835 s5e8835 none; expect 0 "profile ok (a35)" "the SM-A356B A35 passes"
phone SM-A356E a35x s5e8835 s5e8835 none; expect 2 "unsupported model" "unverified A35 variants are refused"
phone SM-A356B a54x s5e8835 s5e8835 none; expect 2 "expected a35x" "an A35 model with the wrong codename is refused"
phone SM-A356B a35x s5e8845 s5e8845 none; expect 2 "expected s5e8835" "an A35 model with the wrong SoC is refused"
phone "Mi A3" laurel_sprout SM6125 trinket kgsl; expect 0 "profile ok (xiaomi-mi-a3)" "the Xiaomi Mi A3 (SM6125) passes"
phone "Mi A3" laurel_sprout "" trinket kgsl;     expect 0 "profile ok (xiaomi-mi-a3)" "the Xiaomi Mi A3 with empty ro.soc.model and board=trinket passes"
phone "Mi A3" laurel_sprout Trinket trinket kgsl; expect 0 "profile ok (xiaomi-mi-a3)" "the Xiaomi Mi A3 (Trinket) passes"
phone "Mi A3" laurel_sprout "" pineapple kgsl;   expect 2 "expected SM6125/Trinket or board=trinket" "a Mi A3 with empty ro.soc.model and wrong board is refused"
phone "Mi A3" laurel_sprout SM8650 trinket kgsl; expect 2 "expected SM6125/Trinket or board=trinket" "a Mi A3 on another SoC is refused"
phone "Mi A3" other_dev SM6125 trinket kgsl;     expect 2 "device=other_dev (expected laurel_sprout)" "a Mi A3 with another codename is refused"
phone SM-S931B pa1q SM8750 sun none;       expect 0 "kgsl chipid: none" "a KGSL-less Snapdragon says 2D"
phone SM-S928U pa3q SM8750 sun kgsl;       expect 2 "soc=SM8750 (expected SM8650)" "an S24 model on an SM8750 is refused"
phone SM-S931B pa3q SM8750 sun kgsl;       expect 2 "device=pa3q (expected pa1q)" "a base S25 model with the Ultra's codename is refused"
phone SM-A566E a56x SM8650 x kgsl;         expect 2 "expected s5e8855" "an A56 model on another SoC is refused"
phone SM-G991B o1s s5e9840 exynos2100 none; expect 2 "unsupported model" "another phone is refused"
echo "verify-host tests: $pass passed"
