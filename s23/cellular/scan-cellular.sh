#!/bin/bash
cd ~/OneiOS-S23
echo "=== репозиторий ==="
grep -rIil --exclude-dir=target --exclude-dir=.git --exclude-dir=node_modules -E 'rild|radio|modem|telephony|baseband|qmi|cellular|rmnet|ccmni|ril\.' . | head -50
echo "=== телефон: свойства ==="
adb.exe -s RFCX80Q2NQZ shell 'su -c "getprop | grep -iE \"ril|radio|gsm|operator|sim|vendor.ril\""'
echo "=== телефон: устройства модема ==="
adb.exe -s RFCX80Q2NQZ shell 'su -c "ls /dev | grep -iE \"smd|qrtr|umts|modem|rmnet|ccci|cdc|ipa|mhi\""'
echo "=== телефон: сетевые интерфейсы ==="
adb.exe -s RFCX80Q2NQZ shell 'su -c "ip -o link | cut -d: -f2"'
echo "=== телефон: сервисы радио ==="
adb.exe -s RFCX80Q2NQZ shell 'su -c "ps -A | grep -iE \"rild|radio|qcrild|qmuxd|netmgrd|cnss|ims\""'
