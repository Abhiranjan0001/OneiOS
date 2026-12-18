#!/bin/bash
adb.exe -s RFCX80Q2NQZ shell 'su -c "grep -iE \"cellular|baseband|qmux|qrtr|pdp_ip|CommCenter|NoBBRadio|host state\" /data/local/tmp/oneios/session/xnuhost.log | head -120"'
