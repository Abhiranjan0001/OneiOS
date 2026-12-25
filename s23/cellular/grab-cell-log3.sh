#!/bin/bash
cd ~/OneiOS-S23
echo "=== как достать iOS-лог ==="
grep -rIn --exclude-dir=target --exclude-dir=.git -iE 'oslog|ioslog' tools/oneios-tool/README.md docs/*.md 2>/dev/null | head -20
cargo run --release --manifest-path tools/oneios-tool/Cargo.toml -- phone --help 2>&1 | head -60
echo "=== файлы session/logs и следы CommCenter ==="
adb.exe -s RFCX80Q2NQZ shell 'su -c "ls /data/local/tmp/oneios/session /data/local/tmp/oneios/logs; find /data/ikernel-root/private/var -maxdepth 6 \( -iname \"*CommCenter*\" -o -iname \"*.ips\" -o -iname \"*.crash\" \) 2>/dev/null | head -30"'
echo "=== host: launchd, jetsam, camera-model ==="
adb.exe -s RFCX80Q2NQZ shell 'su -c "grep -iE \"oslog|jetsam|launchd|crash|abort|camera: unique-model|oneios-cellular|cs_svc\" /data/local/tmp/oneios/session/xnuhost.log | head -40"'
echo "=== camera-model в репозитории ==="
grep -rn --exclude-dir=target --exclude-dir=.git 'CAMERA_MODEL' runtime/loader/src/machine.rs | head -5
