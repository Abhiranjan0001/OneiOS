#!/bin/bash
cd ~/OneiOS-S23
echo "=== docs/cellular.md ==="; cat docs/cellular.md | head -400
echo "=== привязка к устройству ==="
grep -rIn --exclude-dir=target --exclude-dir=.git --exclude-dir=prelink --exclude='*.log' -E 'native.cellular|native_cellular|S948B|s948b|cellular_worker|bridges/baseband' runtime tools docs/*.md 2>/dev/null | grep -v '^docs/cellular.md' | head -60
echo "=== runtime/bridges/baseband ==="
ls -la runtime/bridges/baseband 2>/dev/null
echo "=== devices.json: s23 ==="
grep -n -iE -B2 -A12 'dm1q|s911' devices.json 2>/dev/null | head -60
