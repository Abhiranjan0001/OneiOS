#!/bin/bash
adb.exe -s RFCX80Q2NQZ shell 'su -c "grep -iE \"baseband|qmux|qrtr|PowerOnModem|radio power|startup callbacks|host state|CommCenter|ParseHardwareModel|NoBBRadio|camera: unique-model|cellular\" /data/local/tmp/oneios/session/xnuhost.log | tail -60; echo ====TAIL====; tail -40 /data/local/tmp/oneios/session/xnuhost.log"'
