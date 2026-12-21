// SPDX-License-Identifier: MIT
//
// OneiOS runtime-independent iOS 27 hooks compiled alongside UniXNU/NativeMetal
// (NativeAdrenoMetalV2) into NativeAdrenoMetal.bundle. Each .inc installs its own
// __attribute__((constructor)) for backboardd / SpringBoard / UIKit clients without
// patching upstream NativeAdrenoMetalV2.mm.
#import <Foundation/Foundation.h>
#include <dlfcn.h>
#include <mach/mach.h>
#include <ptrauth.h>
#include <stdlib.h>
#include <string.h>
#include <sys/sysctl.h>
#include "OneiOSHooksTarget.h"
// Left out for iPad17,3 24C69 (iKernel only, its own backlight path): BacklightMode.inc's NO to
// useSyncBrightnessTransactionForDisplay: sends CoreBrightness to Display.m's legacy path, where backboardd aborts
// (context.display) without the hosted kernel's backlight display. build_nativemetal.rs defines the switch.
#if !ONEIOS_HOOKS_NO_BACKLIGHT_MODE
#include "drivers/brightness/BacklightMode.inc"
#endif
#include "userland/metal/DisplayWide.inc"
#include "userland/metal/ScreenRecord.inc"
#include "userland/metal/DisplayLinks.inc"
#include "userland/metal/SnapshotFormat.inc"
