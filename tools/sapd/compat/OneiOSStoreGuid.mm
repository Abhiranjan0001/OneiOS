// SPDX-License-Identifier: BSD-2-Clause-Patent
//
// The store GUID. The sign-in and every purchase after it must carry the same one, so all the store processes take it
// from the same place: the on-device provider's state, served by sapd (GET /identity).

#if defined(__APPLE__) && defined(__OBJC__)

#import "OneiOSStoreGuid.h"

#import <os/lock.h>
#import <os/log.h>

#import "OneiOSCompatLogic.h"
#import "OneiOSSignInCompat.h"

namespace {

constexpr CFTimeInterval kRetrySeconds = 5;

// nil until the provider has provisioned; asked again at most every kRetrySeconds then.
NSString *store_guid() {
  static os_unfair_lock lock = OS_UNFAIR_LOCK_INIT;
  static NSString *known;
  static CFAbsoluteTime asked;
  os_unfair_lock_lock(&lock);
  NSString *guid = known;
  const CFAbsoluteTime now = CFAbsoluteTimeGetCurrent();
  const BOOL ask = !guid && (asked == 0 || now - asked >= kRetrySeconds || now < asked);
  if (ask) asked = now;
  os_unfair_lock_unlock(&lock);
  if (!ask) return guid;

  id candidate = oneios_signin_machine()[@"store_guid"];
  guid = [candidate isKindOfClass:NSString.class] && oneios_store_guid_is_valid_c(static_cast<NSString *>(candidate).UTF8String)
             ? static_cast<NSString *>(candidate)
             : nil;
  if (!guid) return nil;
  os_log(OS_LOG_DEFAULT, "OneiOSStoreGuid: the store GUID is the provisioned machine's");
  os_unfair_lock_lock(&lock);
  known = guid;
  os_unfair_lock_unlock(&lock);
  return guid;
}

const char *const kGetters[] = {"deviceGUID", "uniqueDeviceId"};
constexpr size_t kGetterCount = sizeof(kGetters) / sizeof(kGetters[0]);
IMP g_orig_getter[kGetterCount];
BOOL g_h_getter[kGetterCount];
IMP g_orig_ic_guid = nullptr;
BOOL g_h_ic_guid = NO;
IMP g_orig_ic_fp_guid_data = nullptr;
BOOL g_h_ic_fp_guid_data = NO;

int hex_nibble(char c) {
  if (c >= '0' && c <= '9') return c - '0';
  if (c >= 'a' && c <= 'f') return c - 'a' + 10;
  if (c >= 'A' && c <= 'F') return c - 'A' + 10;
  return -1;
}

NSData *store_guid_bytes() {
  NSString *guid = store_guid();
  if (!guid) return nil;
  const char *s = guid.UTF8String;
  if (!s || strlen(s) != 12) return nil;
  uint8_t bytes[6];
  for (size_t i = 0; i < 6; ++i) {
    int hi = hex_nibble(s[i * 2]);
    int lo = hex_nibble(s[i * 2 + 1]);
    if (hi < 0 || lo < 0) return nil;
    bytes[i] = static_cast<uint8_t>((hi << 4) | lo);
  }
  return [NSData dataWithBytes:bytes length:sizeof(bytes)];
}

template <size_t N>
id hook_getter(id self, SEL _cmd) {
  return store_guid() ?: reinterpret_cast<id (*)(id, SEL)>(g_orig_getter[N])(self, _cmd);
}
const IMP kGetterHooks[kGetterCount] = {reinterpret_cast<IMP>(hook_getter<0>), reinterpret_cast<IMP>(hook_getter<1>)};

id hook_ic_device_guid(id self, SEL _cmd) {
  return store_guid() ?: reinterpret_cast<id (*)(id, SEL)>(g_orig_ic_guid)(self, _cmd);
}

id hook_ic_fp_guid_data(id self, SEL _cmd) {
  return store_guid_bytes() ?: reinterpret_cast<id (*)(id, SEL)>(g_orig_ic_fp_guid_data)(self, _cmd);
}

}  // namespace

BOOL oneios_store_guid_known(void) { return store_guid() != nil; }

NSString *oneios_store_guid_value(void) { return store_guid(); }

BOOL oneios_store_guid_activate(NSError **error) {
  static const char *const kNoArgs[] = {"@", ":"};
  BOOL ok = YES;
  Class device = objc_getClass("AMSDevice");
  if (device) {
    for (size_t i = 0; i < kGetterCount; i++) {
      ok &= oneios_signin_replace_method(object_getClass(device), kGetters[i], "@", kNoArgs, 2, kGetterHooks[i],
                                         &g_orig_getter[i], &g_h_getter[i],
                                         [NSString stringWithFormat:@"+[AMSDevice %s]", kGetters[i]], error);
    }
  }
  // iTunesCloud (itunescloudd / Music) reads the store GUID from ICDeviceInfo rather than AMSDevice.
  // Support both the instance selector and a class-method variant; only install once.
  Class icDevice = objc_getClass("ICDeviceInfo");
  if (icDevice) {
    ok &= oneios_signin_replace_method(icDevice, "deviceGUID", "@", kNoArgs, 2,
                                       reinterpret_cast<IMP>(hook_ic_device_guid), &g_orig_ic_guid, &g_h_ic_guid,
                                       @"-[ICDeviceInfo deviceGUID]", error);
    if (!g_h_ic_guid) {
      ok &= oneios_signin_replace_method(object_getClass(icDevice), "deviceGUID", "@", kNoArgs, 2,
                                         reinterpret_cast<IMP>(hook_ic_device_guid), &g_orig_ic_guid, &g_h_ic_guid,
                                         @"+[ICDeviceInfo deviceGUID]", error);
    }
    ok &= oneios_signin_replace_method(icDevice, "deviceFairPlayGUIDData", "@", kNoArgs, 2,
                                       reinterpret_cast<IMP>(hook_ic_fp_guid_data), &g_orig_ic_fp_guid_data,
                                       &g_h_ic_fp_guid_data, @"-[ICDeviceInfo deviceFairPlayGUIDData]", error);
  }
  return ok;
}

#endif /* __APPLE__ && __OBJC__ */
