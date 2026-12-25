#!/bin/bash
cd ~/OneiOS-S23
echo "=== drivers/net/README.md ==="; cat drivers/net/README.md
echo "=== oneos/interface.md (первые 150 строк) ==="; head -150 oneos/interface.md
echo "=== oneios_wifi_proto.h ==="; cat drivers/net/oneios_wifi_proto.h
echo "=== oneios_bridge_proto.h ==="; cat drivers/bridge/oneios_bridge_proto.h
echo "=== упоминания в kernel/ и docs/ ==="
grep -rIn --exclude-dir=target --exclude-dir=.git --exclude-dir=prelink -iE 'pdp_ip|CommCenter|cellular|rmnet|personal hotspot|bridge100' kernel docs drivers oneos runtime tools 2>/dev/null | head -60
echo "=== xnuhost.conf: сеть ==="
adb.exe -s RFCX80Q2NQZ shell 'su -c "grep -riE \"net|wifi|bridge|tap|tun\" /data/local/tmp/oneios*/config/xnuhost.conf 2>/dev/null | head -30"'
