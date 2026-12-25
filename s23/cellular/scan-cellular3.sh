#!/bin/bash
cd ~/OneiOS-S23
echo "=== bridges.rs: native_cellular_host ==="; sed -n 800,870p runtime/xnuhost/src/session/bridges.rs
echo "=== native_cellular_host_status ==="; grep -n -A40 'fn native_cellular_host_status' runtime/xnuhost/src/session/bridges.rs
echo "=== board.rs 455-500 ==="; sed -n 455,500p runtime/xnuhost/src/session/board.rs
echo "=== config.rs: s26_ultra_cellular_profile ==="; grep -n -B2 -A12 'fn s26_ultra_cellular_profile' runtime/xnuhost/src/config.rs
echo "=== S24/S25 в коде ==="
grep -rIn --exclude-dir=target --exclude-dir=.git -E 'SM-S928|SM-S938|e3q|pa3q|galaxy-s24|galaxy-s25' runtime/xnuhost/src runtime/bridges/baseband runtime/loader/src 2>/dev/null | head -40
echo "=== baseband README и backend ==="
cat runtime/bridges/baseband/README.md; ls -la runtime/bridges/baseband/backend runtime/bridges/baseband/vendor
echo "=== телефон ==="
adb.exe -s RFCX80Q2NQZ shell 'su -c "grep -i qipcrtr /proc/net/protocols; ls /dev | grep -i qrtr; getprop ro.board.platform; settings get global mobile_data; ip -4 route get 1.1.1.1; ip -4 -o addr show | grep -E \"rmnet|wlan\""'
