#!/bin/bash
cd ~/OneiOS-S23
export ANDROID_SERIAL=RFCX80Q2NQZ
T=tools/oneios-tool/Cargo.toml
rm -rf ~/iosout ~/iosout-live; mkdir -p ~/iosout ~/iosout-live
echo "=== --native ==="
timeout 240 cargo run --release --manifest-path $T -- phone pull-log --native ~/iosout 2>&1 | tail -15
echo "=== --live ==="
timeout 120 cargo run --release --manifest-path $T -- phone pull-log --live ~/iosout-live 2>&1 | tail -15
ls -la ~/iosout ~/iosout-live
grep -hiE 'CommCenter|baseband|qmux|NoBBRadio|ParseHardwareModel|hardware model|SubscriberSim|kOnline|pdp_ip|ATCS' ~/iosout/*.txt ~/iosout-live/*.txt 2>/dev/null | head -60
