// SPDX-License-Identifier: GPL-3.0-or-later
// Translate the software guest's unavailable device-owner policy to the
// public no-passcode error for nehelper. Never grant authentication.
#import <Foundation/Foundation.h>
#import <LocalAuthentication/LocalAuthentication.h>
#import <IOKit/IOKitLib.h>
#import <objc/runtime.h>
#import <os/log.h>
#import <stdlib.h>
#import <string.h>

static BOOL noGuestPasscode(void)
{
    io_service_t service = IOServiceGetMatchingService(kIOMainPortDefault, IOServiceMatching("AppleKeyStore"));
    if (!service) {
        os_log_error(OS_LOG_DEFAULT, "OneiOS VPN auth: AppleKeyStore unavailable");
        return NO;
    }
    io_connect_t connection = 0;
    kern_return_t result = IOServiceOpen(service, mach_task_self(), 0, &connection);
    IOObjectRelease(service);
    if (result != KERN_SUCCESS) {
        os_log_error(OS_LOG_DEFAULT, "OneiOS VPN auth: AppleKeyStore open failed %{public}x", result);
        return NO;
    }
    uint64_t handle = 0, flags = 0;
    uint32_t count = 1;
    result = IOConnectCallScalarMethod(connection, 7, &handle, 1, &flags, &count);
    IOServiceClose(connection);
    // The guest must explicitly report no passcode and unlocked since boot.
    return result == KERN_SUCCESS && count == 1 && flags == 6;
}

static BOOL (*originalCanEvaluate)(id, SEL, LAPolicy, NSError **);

static BOOL canEvaluate(id self, SEL selector, LAPolicy policy, NSError **error)
{
    if (policy != LAPolicyDeviceOwnerAuthentication || !noGuestPasscode())
        return originalCanEvaluate(self, selector, policy, error);
    os_log(OS_LOG_DEFAULT, "OneiOS VPN auth: reporting guest passcode not set");
    if (error) *error = [NSError errorWithDomain:LAErrorDomain code:LAErrorPasscodeNotSet userInfo:nil];
    return NO;
}

__attribute__((constructor))
static void install(void)
{
    if (!getprogname() || strcmp(getprogname(), "nehelper") != 0) return;
    Method method = class_getInstanceMethod(LAContext.class, @selector(canEvaluatePolicy:error:));
    if (!method || method_getNumberOfArguments(method) != 4) return;
    originalCanEvaluate = (void *)method_getImplementation(method);
    if (originalCanEvaluate) {
        method_setImplementation(method, (IMP)canEvaluate);
        os_log(OS_LOG_DEFAULT, "OneiOS VPN auth: installed in nehelper");
    }
}
