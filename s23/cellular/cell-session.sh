#!/bin/bash
cd ~/OneiOS-S23
export ANDROID_SERIAL=RFCX80Q2NQZ ANDROID_SDK_ROOT=~/Android/Sdk
T=tools/oneios-tool/Cargo.toml
rm -rf ~/iosout; mkdir -p ~/iosout
cargo run --release --manifest-path $T -- phone switch 2>&1 | tail -3
echo ">>> жду загрузку iOS и CommCenter (150 с); смотри статус-бар"
sleep 150
cargo run --release --manifest-path $T -- phone pull-log --native ~/iosout 2>&1 | tail -10
adb.exe -s RFCX80Q2NQZ shell 'su -c "grep -iE \"baseband|qmux|PowerOnModem|radio power|startup callbacks|host state|cellular\" /data/local/tmp/oneios/session/xnuhost.log | tail -40"'
ls -la ~/iosout
grep -hiE 'CommCenter|baseband|qmux|NoBBRadio|ParseHardwareModel|hardware model|SubscriberSim|kOnline|pdp_ip|ATCS' ~/iosout/*.txt 2>/dev/null | head -80
cargo run --release --manifest-path $T -- phone return 2>&1 | tail -3
