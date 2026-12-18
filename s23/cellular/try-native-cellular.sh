#!/bin/bash
set -e
cd ~/OneiOS-S23
export ANDROID_SERIAL=RFCX80Q2NQZ
export ANDROID_SDK_ROOT=~/Android/Sdk
adb.exe -s RFCX80Q2NQZ shell 'su -c "cp /data/local/tmp/oneios/config/xnuhost.conf /data/local/tmp/oneios/config/xnuhost.conf.bak-before-cellular"'
cargo run --release --manifest-path tools/oneios-tool/Cargo.toml -- phone conf set native-cellular=1
adb.exe -s RFCX80Q2NQZ shell 'su -c "cat /data/local/tmp/oneios/config/xnuhost.conf"'
echo "--- sed: native_cellular_request ---"
sed -n 3195,3240p runtime/xnuhost/src/config.rs
