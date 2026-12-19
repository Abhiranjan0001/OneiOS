#!/bin/bash
cd ~/OneiOS-S23
echo "=== ikernel_host/run.rs 200-260 ==="; sed -n 200,260p runtime/xnuhost/src/ikernel_host/run.rs
echo "=== ikernel_host/run.rs 560-600 ==="; sed -n 560,600p runtime/xnuhost/src/ikernel_host/run.rs
echo "=== bridge.rs 60-100 ==="; sed -n 60,100p runtime/xnuhost/src/ikernel_host/bridge.rs
echo "=== где вызывается native_cellular_host_status ==="
grep -rn 'native_cellular_host_status\|native_cellular_candidate' runtime --include=*.rs | head -20
echo "=== ikernel: baseband ==="
ls runtime/ikernel/src | head -80
grep -rIln --exclude-dir=target 'baseband' runtime/ikernel/src | head -20
echo "=== host row galaxy-s23 ==="
grep -rn --exclude-dir=target 'galaxy-s23' runtime/xnuhost/src runtime/loader/src runtime/switches 2>/dev/null | head -20
echo "=== call_audio.rs ==="; sed -n 1,80p runtime/bridges/baseband/call_audio.rs
echo "=== телефон ==="
adb.exe -s RFCX80Q2NQZ shell 'getprop ro.build.version.release; getprop ro.build.version.sdk; getprop ro.build.version.oneui; getprop ro.product.device; getprop ro.soc.model; getprop ril.cs_svc; getprop ril.ims.ltevoicesupport; getprop persist.sys.ims_volte_enable'
adb.exe -s RFCX80Q2NQZ shell 'su -c "ls /dev | grep -iE \"qrtr|ipa\"; cat /proc/net/qrtr 2>/dev/null | head; ls /sys/kernel/debug 2>/dev/null | grep -i qrtr"'
