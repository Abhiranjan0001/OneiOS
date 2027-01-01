# Experimental cellular guest services

[OneiOSBaseband.cpp](OneiOSBaseband.cpp) adapts [ASoftware asoft-hosted](https://github.com/alpersamur3/asoft-hosted/tree/f3af69576aff59c8b54058586c95236e7c290244/kernel/hosted-patches/baseband)
under the accompanying MIT notices. The hosted kernel builds the archive by default.

Before enabling the 24A446 IOKit interface on another image, verify kernel and
session compatibility, worker startup and the `com.apple.driver.AppleBasebandPCI.user-access`
entitlement. Late registration requires `oneios-native-cellular=1`, a bridge hello
with channel 9 (7 belongs to keystore) and no conflicting baseband classes.

Control registers before operating interfaces and AppleBaseband. Firmware download
interfaces stay unpublished. Keep arguments, property values and packets out of logs.
Preserve signing, entitlement and activation checks. The [SM-S948B experiment](../../../../docs/cellular.md#opt-in-native-radio-on-the-galaxy-s26-ultra)
uses this protocol. Registration alone cannot establish carrier service.
