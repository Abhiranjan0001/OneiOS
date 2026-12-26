// SPDX-License-Identifier: GPL-3.0-or-later
//
// Vendored from tiann/iauth@88c16e9be61b92914ad474b30f35a6ed5fa58670 (GPL-3.0-or-later); adapted for OneiOS.
//
// iOS-27 clean sign-in / sign-out compatibility hooks, ported from iauth's src/auth_compat.mm
// (the AuthKit/BAA, CDP, IDSSignInController, AppleAccount sign-out and MobileActivation parts).
// On a hosted-XNU phone with no Apple SEP, no hardware APNs registration and missing cloud/backup
// daemons, iOS otherwise stalls Apple-ID sign-in for ~180 s (IDSSignInController), loops cdpd
// repair, blocks sign-out on absent dataclass daemons, and refuses AppleAccount removal
// (ACErrorDeniedByPlugin). These hooks make the no-Mac, on-device flow complete.
//
// This file is kept GPL-3.0-or-later and separate from the BSD-2-Clause-Patent OneiOSAppleID.mm on
// purpose: iauth is GPL and its code is never laundered into a permissive file. The only coupling is
// that OneiOSAppleID.mm exposes three thin bridges (oneios_signin_replace_method /
// oneios_signin_anisette_* / oneios_signin_build_baa) so these hooks reuse OneiOS's ABI check and
// on-device Anisette provider instead of duplicating them. Every hook goes through that ABI check and
// is class-gated, so it is a no-op where the framework is absent and refused-and-logged once on an
// unexpected ABI (OneiOS's "guarded, logged-once, never force-patched" rule).

#if defined(__APPLE__) && defined(__OBJC__)

#import "OneiOSSignInCompat.h"

#import <dispatch/dispatch.h>
#import <objc/message.h>
#import <os/log.h>
#import <pthread.h>
#import <time.h>

#define SIGNIN_LOG(fmt, ...) os_log(OS_LOG_DEFAULT, "OneiOSSignInCompat: " fmt, ##__VA_ARGS__)

namespace {

// Standard self/_cmd prefix tables for the ABI check.
const char *const kArgs0[] = {"@", ":"};
const char *const kArgs1Obj[] = {"@", ":", "@"};
const char *const kArgs2Obj[] = {"@", ":", "@", "@"};                   // obj, completion
const char *const kArgs3Obj[] = {"@", ":", "@", "@", "@"};              // obj, obj, completion
const char *const kArgsCtxForceComp[] = {"@", ":", "@", "BOOL", "@"};   // ctx, forceFetch, completion
const char *const kArgsCanRemove[] = {"@", ":", "@", "@", "^@"};        // account, store, NSError**
const char *const kArgsSignInCred[] = {"@", ":", "@", "@", "INT", "BOOL", "@"};
const char *const kArgsSignInUser[] = {"@", ":", "@", "INT", "BOOL", "@"};
const char *const kArgsExcludeBaa[] = {"@", ":", "@", "@", "@"};        // procName, hostName, completion

int64_t parse_u64_obj(id obj) {
  if ([obj isKindOfClass:[NSNumber class]]) return [(NSNumber *)obj unsignedLongLongValue];
  if ([obj isKindOfClass:[NSString class]]) return strtoull([(NSString *)obj UTF8String], nullptr, 10);
  return 0;
}

bool is_internal_key(NSString *k) {
  // The provider also returns GSA-scoped client-info / device-id helper keys; never forward those.
  return [k hasPrefix:@"X-Idroid-"] || [k hasPrefix:@"X-Redwood-"] || [k hasPrefix:@"X-OneiOS-"];
}

bool baa_has_mid_otp(id obj) {
  if (!obj) return false;
  SEL midSel = sel_registerName("machineID");
  SEL otpSel = sel_registerName("oneTimePassword");
  if (![obj respondsToSelector:midSel] || ![obj respondsToSelector:otpSel]) return false;
  id mid = ((id (*)(id, SEL))objc_msgSend)(obj, midSel);
  id otp = ((id (*)(id, SEL))objc_msgSend)(obj, otpSel);
  return [mid isKindOfClass:[NSString class]] && [(NSString *)mid length] > 0 &&
         [otp isKindOfClass:[NSString class]] && [(NSString *)otp length] > 0;
}

void baa_fill_from_hdrs(id baa, NSDictionary *hdrs) {
  if (!baa || !hdrs) return;
  id mid = hdrs[@"X-Apple-I-MD-M"];
  id otp = hdrs[@"X-Apple-I-MD"];
  if (![mid isKindOfClass:[NSString class]] || [(NSString *)mid length] == 0 ||
      ![otp isKindOfClass:[NSString class]] || [(NSString *)otp length] == 0) {
    return;
  }
  uint64_t rinfo = (uint64_t)parse_u64_obj(hdrs[@"X-Apple-I-MD-RINFO"]);
  SEL setMid = sel_registerName("setMachineID:");
  SEL setOtp = sel_registerName("setOneTimePassword:");
  SEL setRi = sel_registerName("setRoutingInfo:");
  SEL setExcl = sel_registerName("setClientOrHostExcludesBAA:");
  if ([baa respondsToSelector:setMid]) ((void (*)(id, SEL, id))objc_msgSend)(baa, setMid, mid);
  if ([baa respondsToSelector:setOtp]) ((void (*)(id, SEL, id))objc_msgSend)(baa, setOtp, otp);
  if ([baa respondsToSelector:setRi]) ((void (*)(id, SEL, uint64_t))objc_msgSend)(baa, setRi, rinfo);
  if ([baa respondsToSelector:setExcl]) ((void (*)(id, SEL, BOOL))objc_msgSend)(baa, setExcl, YES);
}

void reply_ok_bool_async(void (^completion)(BOOL, NSError *), BOOL ok) {
  if (!completion) return;
  void (^cb)(BOOL, NSError *) = [completion copy];
  dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{ cb(ok, nil); });
}

void reply_ok_err_async(void (^completion)(NSError *)) {
  if (!completion) return;
  void (^cb)(NSError *) = [completion copy];
  dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{ cb(nil); });
}

NSString *acct_type_ident(id account) {
  if (!account || ![account respondsToSelector:sel_registerName("accountType")]) return nil;
  id at = ((id (*)(id, SEL))objc_msgSend)(account, sel_registerName("accountType"));
  if (!at || ![at respondsToSelector:sel_registerName("identifier")]) return nil;
  id ident = ((id (*)(id, SEL))objc_msgSend)(at, sel_registerName("identifier"));
  return [ident isKindOfClass:[NSString class]] ? (NSString *)ident : nil;
}

// --- BAA attestation exemption ---------------------------------------------------------------

__thread int t_in_baa_hook = 0;

IMP g_orig_ak_device_strong_id = nullptr;
BOOL g_h_ak_device_strong_id = NO;
BOOL hook_ak_device_strong_id(id, SEL) { return NO; }

IMP g_orig_ak_should_exclude_baa = nullptr;
BOOL g_h_ak_should_exclude_baa = NO;
void hook_ak_should_exclude_baa(id, SEL, id, id, void (^completion)(BOOL, NSError *)) {
  if (!completion) return;
  void (^cb)(BOOL, NSError *) = [completion copy];
  dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{ cb(YES, nil); });
}

IMP g_orig_nat_vm_baa_exempt = nullptr;
BOOL g_h_nat_vm_baa_exempt = NO;
BOOL hook_nat_vm_baa_exempt(id, SEL) { return YES; }

typedef void (*baa_update_fn)(id, SEL, id);
IMP g_orig_baa_update = nullptr;
BOOL g_h_baa_update = NO;
void hook_baa_update(id self, SEL _cmd, id anisetteData) {
  auto orig = reinterpret_cast<baa_update_fn>(g_orig_baa_update);
  if (t_in_baa_hook > 0) {
    if (orig) orig(self, _cmd, anisetteData);
    return;
  }
  t_in_baa_hook++;
  NSDictionary *hdrs = nil;
  id useData = anisetteData;
  if (!baa_has_mid_otp(useData) && oneios_signin_anisette_available()) {
    hdrs = oneios_signin_anisette_headers();
    id made = oneios_signin_build_baa(hdrs);  // an AKBAAAttestationData carrying the same mid/otp
    if (made) useData = made;
  }
  if (orig) orig(self, _cmd, useData);
  if (!baa_has_mid_otp(self)) {
    if (!hdrs) hdrs = oneios_signin_anisette_headers();
    baa_fill_from_hdrs(self, hdrs);
  }
  t_in_baa_hook--;
}

typedef void (*baa_encode_fn)(id, SEL, id);
IMP g_orig_baa_encode = nullptr;
BOOL g_h_baa_encode = NO;
void hook_baa_encode(id self, SEL _cmd, id coder) {
  auto orig = reinterpret_cast<baa_encode_fn>(g_orig_baa_encode);
  if (t_in_baa_hook == 0 && !baa_has_mid_otp(self) && oneios_signin_anisette_available()) {
    t_in_baa_hook++;
    baa_fill_from_hdrs(self, oneios_signin_anisette_headers());
    t_in_baa_hook--;
  }
  if (orig) orig(self, _cmd, coder);
}

typedef NSDictionary *(*baa_headers_fn)(id, SEL);
IMP g_orig_baa_headers = nullptr;
BOOL g_h_baa_headers = NO;
NSDictionary *hook_baa_headers(id self, SEL _cmd) {
  auto orig = reinterpret_cast<baa_headers_fn>(g_orig_baa_headers);
  if (t_in_baa_hook > 0) return orig ? orig(self, _cmd) : nil;
  t_in_baa_hook++;
  NSDictionary *hdrs = nil;
  if (!baa_has_mid_otp(self) && oneios_signin_anisette_available()) {
    hdrs = oneios_signin_anisette_headers();
    baa_fill_from_hdrs(self, hdrs);
  }
  NSDictionary *origDict = orig ? orig(self, _cmd) : nil;
  bool origIsDict = [origDict isKindOfClass:[NSDictionary class]];
  bool hasMd = origIsDict && [origDict[@"X-Apple-I-MD"] isKindOfClass:[NSString class]] &&
               [(NSString *)origDict[@"X-Apple-I-MD"] length] > 0;
  bool hasMdm = origIsDict && [origDict[@"X-Apple-I-MD-M"] isKindOfClass:[NSString class]] &&
                [(NSString *)origDict[@"X-Apple-I-MD-M"] length] > 0;
  bool hasRinfo = origIsDict && origDict[@"X-Apple-I-MD-RINFO"] != nil;
  NSDictionary *res = origDict;
  if ((!origIsDict || !hasMd || !hasMdm || !hasRinfo) && oneios_signin_anisette_available()) {
    if (!hdrs) hdrs = oneios_signin_anisette_headers();
    if (hdrs) {
      NSMutableDictionary *merged =
          origIsDict ? [NSMutableDictionary dictionaryWithDictionary:origDict]
                     : [NSMutableDictionary dictionaryWithCapacity:hdrs.count];
      for (NSString *k in hdrs) {
        if (is_internal_key(k)) continue;
        id v = hdrs[k];
        if ([v isKindOfClass:[NSString class]] && [(NSString *)v length] > 0) merged[k] = v;
      }
      res = merged;
    }
  }
  t_in_baa_hook--;
  return res;
}

IMP g_orig_svc_refresh_baa = nullptr;
BOOL g_h_svc_refresh_baa = NO;
void hook_svc_refresh_baa(id, SEL, void (^completion)(NSError *)) { reply_ok_err_async(completion); }

IMP g_orig_apc_refresh_baa = nullptr;
BOOL g_h_apc_refresh_baa = NO;
void hook_apc_refresh_baa(id, SEL, void (^completion)(NSError *)) { reply_ok_err_async(completion); }

// --- GSA HTTP 433/434 Anisette reset/sync loop breaker (tiann/iauth dc9228b) -----------------

int64_t monotonic_ms() {
  struct timespec ts = {};
  clock_gettime(CLOCK_MONOTONIC, &ts);
  return (int64_t)ts.tv_sec * 1000LL + (int64_t)(ts.tv_nsec / 1000000LL);
}

// GSA can answer a request with "provision again" (HTTP 433) or "sync" (434). AuthKit then erases or
// syncs, and sends the same request once more for as long as it is told that succeeded. Back off with
// 0, 1, 2, 4, 8, 16 s waits and fail on the 7th order so the sign-in sheet ends instead of spinning.
constexpr int64_t kResetRunGapMs = 60000;
constexpr uint32_t kResetRunMax = 6;

pthread_mutex_t g_reset_mu = PTHREAD_MUTEX_INITIALIZER;
int64_t g_last_reset_ms = 0;
uint32_t g_reset_run = 0;

void answer_anisette_reset(const char *reason, void (^completion)(BOOL, NSError *)) {
  if (!completion) return;
  void (^cb)(BOOL, NSError *) = [completion copy];
  int64_t now = monotonic_ms();
  pthread_mutex_lock(&g_reset_mu);
  if (g_last_reset_ms == 0 || now - g_last_reset_ms > kResetRunGapMs) g_reset_run = 0;
  g_last_reset_ms = now;
  uint32_t run = ++g_reset_run;
  bool give_up = run > kResetRunMax;
  if (give_up) g_reset_run = 0;
  pthread_mutex_unlock(&g_reset_mu);

  dispatch_queue_t q = dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0);
  if (give_up) {
    SIGNIN_LOG("%s: GSA refused the identity %u times in a row, giving up", reason, run);
    dispatch_async(q, ^{
      cb(NO, [NSError errorWithDomain:@"AKAnisetteError" code:-8004 userInfo:nil]);
    });
    return;
  }
  if (run == 1) {
    dispatch_async(q, ^{
      BOOL ok = oneios_signin_anisette_available() && oneios_signin_anisette_headers() != nil;
      cb(ok, ok ? nil : [NSError errorWithDomain:@"AKAnisetteError" code:-8004 userInfo:nil]);
    });
    return;
  }
  int64_t wait_s = 1LL << (run - 2);
  SIGNIN_LOG("%s: order %u in a row, keeping the identity, retry in %lld s", reason, run,
             static_cast<long long>(wait_s));
  dispatch_after(dispatch_time(DISPATCH_TIME_NOW, wait_s * static_cast<int64_t>(NSEC_PER_SEC)), q, ^{
    BOOL ok = oneios_signin_anisette_available() && oneios_signin_anisette_headers() != nil;
    cb(ok, ok ? nil : [NSError errorWithDomain:@"AKAnisetteError" code:-8004 userInfo:nil]);
  });
}

IMP g_orig_nat_sync = nullptr;
BOOL g_h_nat_sync = NO;
void hook_nat_sync(id, SEL, id, void (^completion)(BOOL, NSError *)) {
  answer_anisette_reset("nat_sync", completion);
}

IMP g_orig_nat_erase = nullptr;
BOOL g_h_nat_erase = NO;
void hook_nat_erase(id, SEL, void (^completion)(BOOL, NSError *)) {
  answer_anisette_reset("nat_erase", completion);
}

IMP g_orig_svc_sync_ctx = nullptr;
BOOL g_h_svc_sync_ctx = NO;
void hook_svc_sync_ctx(id, SEL, id, id, void (^completion)(BOOL, NSError *)) {
  answer_anisette_reset("svc_sync_ctx", completion);
}

IMP g_orig_svc_sync_dev = nullptr;
BOOL g_h_svc_sync_dev = NO;
void hook_svc_sync_dev(id, SEL, id, id, void (^completion)(BOOL, NSError *)) {
  answer_anisette_reset("svc_sync_dev", completion);
}

IMP g_orig_svc_erase_dev = nullptr;
BOOL g_h_svc_erase_dev = NO;
void hook_svc_erase_dev(id, SEL, id, void (^completion)(BOOL, NSError *)) {
  answer_anisette_reset("svc_erase_dev", completion);
}

IMP g_orig_apc_sync_comp = nullptr;
BOOL g_h_apc_sync_comp = NO;
void hook_apc_sync_comp(id, SEL, id, void (^completion)(BOOL, NSError *)) {
  answer_anisette_reset("apc_sync_comp", completion);
}

IMP g_orig_apc_erase_comp = nullptr;
BOOL g_h_apc_erase_comp = NO;
void hook_apc_erase_comp(id, SEL, void (^completion)(BOOL, NSError *)) {
  answer_anisette_reset("apc_erase_comp", completion);
}

// --- Per-account ACDAccountStore renewal throttle (tiann/iauth dc9228b) ----------------------

pthread_mutex_t g_aa_renew_mu = PTHREAD_MUTEX_INITIALIZER;
NSMutableDictionary<NSString *, NSArray<NSNumber *> *> *g_aa_renewed = nil;
constexpr int64_t kRenewFreshMs = 60000;
constexpr long long kRenewFreshAnswers = 5;

NSString *acct_ident(id account) {
  if (!account || ![account respondsToSelector:sel_registerName("identifier")]) return nil;
  id v = ((id (*)(id, SEL))objc_msgSend)(account, sel_registerName("identifier"));
  return ([v isKindOfClass:[NSString class]] && [(NSString *)v length] > 0) ? [(NSString *)v copy] : nil;
}

NSString *acct_parent_type_ident(id account) {
  if (!account || ![account respondsToSelector:sel_registerName("parentAccount")]) return nil;
  id parent = ((id (*)(id, SEL))objc_msgSend)(account, sel_registerName("parentAccount"));
  return acct_type_ident(parent);
}

typedef void (*acd_renew_fn)(id, SEL, id, id, id);
IMP g_orig_acd_renew = nullptr;
BOOL g_h_acd_renew = NO;
void hook_acd_renew(id self, SEL _cmd, id account, id options, id comp) {
  auto orig = reinterpret_cast<acd_renew_fn>(g_orig_acd_renew);
  NSString *acctType = acct_type_ident(account);
  NSString *parentType = acct_parent_type_ident(account);
  bool isAA = [acctType isEqualToString:@"com.apple.account.AppleAccount"] ||
              [parentType isEqualToString:@"com.apple.account.AppleAccount"] ||
              [acctType isEqualToString:@"com.apple.account.CloudKit"] ||
              [acctType isEqualToString:@"com.apple.account.DeviceLocator"] ||
              [acctType isEqualToString:@"com.apple.account.FindMyFriends"];
  if (!isAA) {
    if (orig) orig(self, _cmd, account, options, comp);
    return;
  }
  NSString *acctIdent = acct_ident(account);
  id client = [self respondsToSelector:sel_registerName("client")]
                  ? ((id (*)(id, SEL))objc_msgSend)(self, sel_registerName("client"))
                  : nil;
  NSString *bid = (client && [client respondsToSelector:sel_registerName("bundleID")])
                      ? ((id (*)(id, SEL))objc_msgSend)(client, sel_registerName("bundleID"))
                      : nil;
  NSString *cname = (client && [client respondsToSelector:sel_registerName("name")])
                        ? ((id (*)(id, SEL))objc_msgSend)(client, sel_registerName("name"))
                        : nil;
  NSString *clientTag = ([bid isKindOfClass:[NSString class]] && bid.length > 0)
                            ? [bid copy]
                            : (([cname isKindOfClass:[NSString class]] && cname.length > 0) ? [cname copy] : @"unknown");
  const char *cstr = clientTag.UTF8String ?: "unknown";
  bool is_findmy_daemon = (strstr(cstr, "findmy") != nullptr || strstr(cstr, "searchpartyd") != nullptr);
  bool is_interactive = (strstr(cstr, "Preferences") != nullptr || strstr(cstr, "Setup") != nullptr ||
                         strstr(cstr, "PurpleBuddy") != nullptr);
  if (is_findmy_daemon) {
    if (comp) {
      void (^cb)(NSNumber *, NSError *) = [comp copy];
      cb(@(1), nil);  // ACAccountCredentialRenewResultRejected
    }
    return;
  }
  if (!is_interactive) {
    pthread_mutex_lock(&g_aa_renew_mu);
    NSArray<NSNumber *> *last = acctIdent ? g_aa_renewed[acctIdent] : nil;
    bool recent = last != nil && monotonic_ms() - last[0].longLongValue < kRenewFreshMs;
    long long answers = recent ? last[1].longLongValue + 1 : 0;
    if (recent && acctIdent) g_aa_renewed[acctIdent] = @[ last[0], @(answers) ];
    pthread_mutex_unlock(&g_aa_renew_mu);
    if (recent) {
      if (comp) {
        void (^cb)(NSNumber *, NSError *) = [comp copy];
        cb(@(answers <= kRenewFreshAnswers ? 0 : 1), nil);
      }
      return;
    }
    if ([options isKindOfClass:[NSDictionary class]] && ((NSDictionary *)options)[@"ShouldForce"]) {
      NSMutableDictionary *m = [(NSDictionary *)options mutableCopy];
      [m removeObjectForKey:@"ShouldForce"];
      options = m;
    }
  }
  void (^origCb)(NSNumber *, NSError *) = comp ? [comp copy] : nil;
  void (^wrap)(NSNumber *, NSError *) = ^(NSNumber *resObj, NSError *err) {
    long rv = [resObj respondsToSelector:@selector(longValue)] ? [resObj longValue] : -1L;
    if (rv == 0L && acctIdent) {
      pthread_mutex_lock(&g_aa_renew_mu);
      if (!g_aa_renewed) g_aa_renewed = [NSMutableDictionary dictionaryWithCapacity:4];
      g_aa_renewed[acctIdent] = @[ @(monotonic_ms()), @0 ];
      pthread_mutex_unlock(&g_aa_renew_mu);
    }
    if (origCb) origCb(resObj, err);
  };
  if (orig) orig(self, _cmd, account, options, wrap);
}

// --- cdpd repair-loop prevention -------------------------------------------------------------

typedef void (*cdpd_state_fn)(id, SEL, id, id, void (^)(BOOL, BOOL, NSError *));
IMP g_orig_cdpd_handle_state = nullptr;
BOOL g_h_cdpd_handle_state = NO;
void hook_cdpd_handle_state(id self, SEL _cmd, id ctx, id uiProvider, void (^completion)(BOOL, BOOL, NSError *)) {
  auto orig = reinterpret_cast<cdpd_state_fn>(g_orig_cdpd_handle_state);
  if (uiProvider != nil) {
    SIGNIN_LOG("cdpd handleCloudDataProtectionState interactive -> short-circuit (YES,NO,nil)");
    if (completion) {
      void (^cb)(BOOL, BOOL, NSError *) = [completion copy];
      dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{ cb(YES, NO, nil); });
    }
    return;
  }
  if (orig) orig(self, _cmd, ctx, uiProvider, completion);
}

typedef void (*cdpd_repair_fn)(id, SEL, id, id, void (^)(BOOL, NSError *));
IMP g_orig_cdpd_repair_cdp = nullptr;
BOOL g_h_cdpd_repair_cdp = NO;
void hook_cdpd_repair_cdp(id self, SEL _cmd, id ctx, id uiProvider, void (^completion)(BOOL, NSError *)) {
  auto orig = reinterpret_cast<cdpd_repair_fn>(g_orig_cdpd_repair_cdp);
  if (uiProvider != nil) {
    SIGNIN_LOG("cdpd repairCloudDataProtectionState interactive -> short-circuit");
    reply_ok_bool_async(completion, YES);
    return;
  }
  if (orig) orig(self, _cmd, ctx, uiProvider, completion);
}

IMP g_orig_cdpd_repair_pdp = nullptr;
BOOL g_h_cdpd_repair_pdp = NO;
void hook_cdpd_repair_pdp(id self, SEL _cmd, id ctx, id uiProvider, void (^completion)(BOOL, NSError *)) {
  auto orig = reinterpret_cast<cdpd_repair_fn>(g_orig_cdpd_repair_pdp);
  if (uiProvider != nil) {
    SIGNIN_LOG("cdpd repairPDPState interactive -> short-circuit");
    reply_ok_bool_async(completion, YES);
    return;
  }
  if (orig) orig(self, _cmd, ctx, uiProvider, completion);
}

IMP g_orig_cdpd_should_repair = nullptr;
BOOL g_h_cdpd_should_repair = NO;
void hook_cdpd_should_repair(id, SEL, id, BOOL, void (^completion)(BOOL, NSError *)) {
  reply_ok_bool_async(completion, NO);
}

IMP g_orig_cdpd_should_auth_repair = nullptr;
BOOL g_h_cdpd_should_auth_repair = NO;
void hook_cdpd_should_auth_repair(id, SEL, id, BOOL, void (^completion)(BOOL, NSError *)) {
  reply_ok_bool_async(completion, NO);
}

IMP g_orig_cdpd_should_silent = nullptr;
BOOL g_h_cdpd_should_silent = NO;
void hook_cdpd_should_silent(id, SEL, id, BOOL, void (^completion)(BOOL, NSError *)) {
  reply_ok_bool_async(completion, NO);
}

IMP g_orig_cdpd_allow_enroll = nullptr;
BOOL g_h_cdpd_allow_enroll = NO;
BOOL hook_cdpd_allow_enroll(id, SEL) { return NO; }

// --- IDSSignInController: avoid the 180 s APNs registration stall -----------------------------

typedef double (*ids_timeout_fn)(id, SEL);
IMP g_orig_ids_timeout = nullptr;
BOOL g_h_ids_timeout = NO;
double hook_ids_timeout(id self, SEL _cmd) {
  auto orig = reinterpret_cast<ids_timeout_fn>(g_orig_ids_timeout);
  double v = orig ? orig(self, _cmd) : 5.0;
  return (v > 5.0 || v <= 0.0) ? 5.0 : v;
}

typedef void (*ids_cred_fn)(id, SEL, id, id, unsigned long long, BOOL, id);
IMP g_orig_ids_cred = nullptr;
BOOL g_h_ids_cred = NO;
void hook_ids_cred(id self, SEL _cmd, id user, id cred, unsigned long long svc, BOOL waitReg, id comp) {
  auto orig = reinterpret_cast<ids_cred_fn>(g_orig_ids_cred);
  if (waitReg) SIGNIN_LOG("IDSSignInController svc=%llu waitUntilRegistered=1 -> NO (avoid 180s APNs stall)", svc);
  if (orig) orig(self, _cmd, user, cred, svc, NO, comp);
}

typedef void (*ids_user_fn)(id, SEL, id, unsigned long long, BOOL, id);
IMP g_orig_ids_user = nullptr;
BOOL g_h_ids_user = NO;
void hook_ids_user(id self, SEL _cmd, id user, unsigned long long svc, BOOL waitReg, id comp) {
  auto orig = reinterpret_cast<ids_user_fn>(g_orig_ids_user);
  if (waitReg) SIGNIN_LOG("IDSSignInController(noCred) svc=%llu waitUntilRegistered=1 -> NO", svc);
  if (orig) orig(self, _cmd, user, svc, NO, comp);
}

// --- Find-My veto override: ACDAccountNotifier canRemoveAccount ------------------------------

typedef BOOL (*acd_can_remove_fn)(id, SEL, id, id, NSError *__autoreleasing *);
IMP g_orig_acd_can_remove = nullptr;
BOOL g_h_acd_can_remove = NO;
BOOL hook_acd_can_remove(id self, SEL _cmd, id account, id store, NSError *__autoreleasing *error) {
  auto orig = reinterpret_cast<acd_can_remove_fn>(g_orig_acd_can_remove);
  NSError *localErr = nil;
  BOOL ok = orig ? orig(self, _cmd, account, store, &localErr) : YES;
  NSString *acctType = acct_type_ident(account);
  if (!ok) {
    // Missing Find-My SEP / backupd can make a notification plugin reject AppleAccount removal
    // with ACErrorDeniedByPlugin (17); override only that exact case.
    if ([acctType isEqualToString:@"com.apple.account.AppleAccount"] && localErr &&
        [localErr.domain isEqualToString:@"com.apple.accounts"] && localErr.code == 17L) {
      SIGNIN_LOG("ACDAccountNotifier.canRemoveAccount override AppleAccount ACErrorDeniedByPlugin -> YES");
      if (error) *error = nil;
      return YES;
    }
  }
  if (error) *error = localErr;
  return ok;
}

// --- Fast legacy sign-out path ---------------------------------------------------------------

IMP g_orig_aa_better_signout = nullptr;
BOOL g_h_aa_better_signout = NO;
BOOL hook_aa_better_signout(id, SEL) { return NO; }

IMP g_orig_aaui_signout_redesign = nullptr;
BOOL g_h_aaui_signout_redesign = NO;
BOOL hook_aaui_signout_redesign(id, SEL) { return NO; }

// Many dataclass daemons (backupd, homed, healthd, ...) are absent, so dataclassActionsForAccountDeletion:
// blocks for minutes. Returning empty @{} lets AAUISignOutController proceed to confirmation & removal.
IMP g_orig_aaui_so_dataclass = nullptr;
BOOL g_h_aaui_so_dataclass = NO;
id hook_aaui_so_dataclass(id, SEL) { return @{}; }

// --- mobileactivationd local activation state ------------------------------------------------

IMP g_orig_mad_should_hactivate = nullptr;
BOOL g_h_mad_should_hactivate = NO;
BOOL hook_mad_should_hactivate(id, SEL) { return YES; }

typedef void (*mad_get_state_fn)(id, SEL, void (^)(id, id));
IMP g_orig_mad_get_state = nullptr;
BOOL g_h_mad_get_state = NO;
void hook_mad_get_state(id self, SEL _cmd, void (^completion)(id, id)) {
  auto orig = reinterpret_cast<mad_get_state_fn>(g_orig_mad_get_state);
  if (!orig) {
    if (completion) completion(@"Activated", nil);
    return;
  }
  if (!completion) {
    orig(self, _cmd, completion);
    return;
  }
  void (^cb)(id, id) = [completion copy];
  orig(self, _cmd, ^(id state, id err) {
    if ([state isKindOfClass:[NSDictionary class]]) {
      NSDictionary *d = (NSDictionary *)state;
      id cur = d[@"ActivationState"];
      if ([cur isKindOfClass:[NSString class]] && [(NSString *)cur isEqualToString:@"Activated"] && !err) {
        cb(state, nil);
        return;
      }
      NSMutableDictionary *md = [d mutableCopy];
      md[@"ActivationState"] = @"Activated";
      cb(md, nil);
      return;
    }
    if ([state isKindOfClass:[NSString class]]) {
      cb(@"Activated", nil);
      return;
    }
    cb(state ?: @"Activated", state ? err : nil);
  });
}

// --- registration helpers --------------------------------------------------------------------

// Instance-method replacement through OneiOS's ABI check.
// Takes a __strong pointer (`firstError`) owned outside the @autoreleasepool so any ABI-refusal
// NSError survives the pool pop before being handed back through the __autoreleasing out-param.
void reg(Class target, const char *sel, const char *ret, const char *const *args, unsigned argc, IMP imp,
         IMP *origOut, BOOL *hooked, NSString *label, NSError *__strong *firstError) {
  if (!target) return;
  NSError *e = nil;
  if (!oneios_signin_replace_method(target, sel, ret, args, argc, imp, origOut, hooked, label, &e)) {
    if (firstError && !*firstError) *firstError = e;  // report the first refusal; keep installing the rest
  }
}

}  // namespace

BOOL oneios_appleid_activate_signin_compat(NSError **error) {
  NSError *firstError = nil;
  @autoreleasepool {
    // BAA attestation exemption.
    Class akDevice = objc_getClass("AKDevice");
    reg(akDevice, "isStrongDeviceIdentitySupported", "BOOL", kArgs0, 2,
        reinterpret_cast<IMP>(hook_ak_device_strong_id), &g_orig_ak_device_strong_id, &g_h_ak_device_strong_id,
        @"-[AKDevice isStrongDeviceIdentitySupported]", &firstError);

    Class signer = objc_getClass("AKStrongDeviceIdentitySigner");
    reg(signer, "_shouldExcludeBAAForProcessName:requestHostName:completion:", "v", kArgsExcludeBaa, 5,
        reinterpret_cast<IMP>(hook_ak_should_exclude_baa), &g_orig_ak_should_exclude_baa,
        &g_h_ak_should_exclude_baa,
        @"-[AKStrongDeviceIdentitySigner _shouldExcludeBAAForProcessName:requestHostName:completion:]", &firstError);

    Class nat = objc_getClass("AKNativeAnisetteService");
    reg(nat, "_isProcessExemptedFromVMBAA", "BOOL", kArgs0, 2, reinterpret_cast<IMP>(hook_nat_vm_baa_exempt),
        &g_orig_nat_vm_baa_exempt, &g_h_nat_vm_baa_exempt,
        @"-[AKNativeAnisetteService _isProcessExemptedFromVMBAA]", &firstError);

    Class baa = objc_getClass("AKBAAAttestationData");
    reg(baa, "updateFromAnisetteData:", "v", kArgs1Obj, 3, reinterpret_cast<IMP>(hook_baa_update),
        &g_orig_baa_update, &g_h_baa_update, @"-[AKBAAAttestationData updateFromAnisetteData:]", &firstError);
    reg(baa, "encodeWithCoder:", "v", kArgs1Obj, 3, reinterpret_cast<IMP>(hook_baa_encode), &g_orig_baa_encode,
        &g_h_baa_encode, @"-[AKBAAAttestationData encodeWithCoder:]", &firstError);
    reg(baa, "allHeaders", "@", kArgs0, 2, reinterpret_cast<IMP>(hook_baa_headers), &g_orig_baa_headers,
        &g_h_baa_headers, @"-[AKBAAAttestationData allHeaders]", &firstError);

    Class svc = objc_getClass("AKAnisetteProvisioningService");
    reg(svc, "refreshBAADeviceTokenWithCompletion:", "v", kArgs1Obj, 3,
        reinterpret_cast<IMP>(hook_svc_refresh_baa), &g_orig_svc_refresh_baa, &g_h_svc_refresh_baa,
        @"-[AKAnisetteProvisioningService refreshBAADeviceTokenWithCompletion:]", &firstError);
    Class apc = objc_getClass("AKAnisetteProvisioningController");
    reg(apc, "refreshBAADeviceTokenWithCompletion:", "v", kArgs1Obj, 3,
        reinterpret_cast<IMP>(hook_apc_refresh_baa), &g_orig_apc_refresh_baa, &g_h_apc_refresh_baa,
        @"-[AKAnisetteProvisioningController refreshBAADeviceTokenWithCompletion:]", &firstError);

    // GSA HTTP 433/434 Anisette reset/sync loop breaker.
    reg(nat, "syncAnisetteWithSIMData:completion:", "v", kArgs2Obj, 4, reinterpret_cast<IMP>(hook_nat_sync),
        &g_orig_nat_sync, &g_h_nat_sync, @"-[AKNativeAnisetteService syncAnisetteWithSIMData:completion:]",
        &firstError);
    reg(nat, "eraseAnisetteWithCompletion:", "v", kArgs1Obj, 3, reinterpret_cast<IMP>(hook_nat_erase),
        &g_orig_nat_erase, &g_h_nat_erase, @"-[AKNativeAnisetteService eraseAnisetteWithCompletion:]", &firstError);
    reg(svc, "syncAnisetteForContext:withSIMData:completion:", "v", kArgs3Obj, 5,
        reinterpret_cast<IMP>(hook_svc_sync_ctx), &g_orig_svc_sync_ctx, &g_h_svc_sync_ctx,
        @"-[AKAnisetteProvisioningService syncAnisetteForContext:withSIMData:completion:]", &firstError);
    reg(svc, "syncAnisetteWithSIMData:device:completion:", "v", kArgs3Obj, 5,
        reinterpret_cast<IMP>(hook_svc_sync_dev), &g_orig_svc_sync_dev, &g_h_svc_sync_dev,
        @"-[AKAnisetteProvisioningService syncAnisetteWithSIMData:device:completion:]", &firstError);
    reg(svc, "eraseAnisetteForDevice:completion:", "v", kArgs2Obj, 4, reinterpret_cast<IMP>(hook_svc_erase_dev),
        &g_orig_svc_erase_dev, &g_h_svc_erase_dev,
        @"-[AKAnisetteProvisioningService eraseAnisetteForDevice:completion:]", &firstError);
    reg(apc, "syncWithSIMData:completion:", "v", kArgs2Obj, 4, reinterpret_cast<IMP>(hook_apc_sync_comp),
        &g_orig_apc_sync_comp, &g_h_apc_sync_comp, @"-[AKAnisetteProvisioningController syncWithSIMData:completion:]",
        &firstError);
    reg(apc, "eraseWithCompletion:", "v", kArgs1Obj, 3, reinterpret_cast<IMP>(hook_apc_erase_comp),
        &g_orig_apc_erase_comp, &g_h_apc_erase_comp, @"-[AKAnisetteProvisioningController eraseWithCompletion:]",
        &firstError);

    // Per-account renewal throttle (accountsd).
    Class acdStore = objc_getClass("ACDAccountStore");
    reg(acdStore, "renewCredentialsForAccount:options:completion:", "v", kArgs3Obj, 5,
        reinterpret_cast<IMP>(hook_acd_renew), &g_orig_acd_renew, &g_h_acd_renew,
        @"-[ACDAccountStore renewCredentialsForAccount:options:completion:]", &firstError);

    // cdpd repair-loop prevention.
    Class cdpd = objc_getClass("CDPDClientHandler");
    reg(cdpd, "handleCloudDataProtectionStateWithContext:uiProvider:completion:", "v", kArgs3Obj, 5,
        reinterpret_cast<IMP>(hook_cdpd_handle_state), &g_orig_cdpd_handle_state, &g_h_cdpd_handle_state,
        @"-[CDPDClientHandler handleCloudDataProtectionStateWithContext:uiProvider:completion:]", &firstError);
    reg(cdpd, "repairCloudDataProtectionStateWithContext:uiProvider:completion:", "v", kArgs3Obj, 5,
        reinterpret_cast<IMP>(hook_cdpd_repair_cdp), &g_orig_cdpd_repair_cdp, &g_h_cdpd_repair_cdp,
        @"-[CDPDClientHandler repairCloudDataProtectionStateWithContext:uiProvider:completion:]", &firstError);
    reg(cdpd, "repairPDPStateWithContext:uiProvider:completion:", "v", kArgs3Obj, 5,
        reinterpret_cast<IMP>(hook_cdpd_repair_pdp), &g_orig_cdpd_repair_pdp, &g_h_cdpd_repair_pdp,
        @"-[CDPDClientHandler repairPDPStateWithContext:uiProvider:completion:]", &firstError);
    reg(cdpd, "shouldPerformRepairForContext:forceFetch:completion:", "v", kArgsCtxForceComp, 5,
        reinterpret_cast<IMP>(hook_cdpd_should_repair), &g_orig_cdpd_should_repair, &g_h_cdpd_should_repair,
        @"-[CDPDClientHandler shouldPerformRepairForContext:forceFetch:completion:]", &firstError);
    reg(cdpd, "shouldPerformAuthenticatedRepairForContext:forceFetch:completion:", "v", kArgsCtxForceComp, 5,
        reinterpret_cast<IMP>(hook_cdpd_should_auth_repair), &g_orig_cdpd_should_auth_repair,
        &g_h_cdpd_should_auth_repair,
        @"-[CDPDClientHandler shouldPerformAuthenticatedRepairForContext:forceFetch:completion:]", &firstError);
    reg(cdpd, "shouldPerformSilentEscrowRecordRepairWithContext:usingCache:completion:", "v", kArgsCtxForceComp,
        5, reinterpret_cast<IMP>(hook_cdpd_should_silent), &g_orig_cdpd_should_silent, &g_h_cdpd_should_silent,
        @"-[CDPDClientHandler shouldPerformSilentEscrowRecordRepairWithContext:usingCache:completion:]", &firstError);
    Class cdpsm = objc_getClass("CDPDStateMachine");
    reg(cdpsm, "shouldAllowCDPEnrollment", "BOOL", kArgs0, 2, reinterpret_cast<IMP>(hook_cdpd_allow_enroll),
        &g_orig_cdpd_allow_enroll, &g_h_cdpd_allow_enroll, @"-[CDPDStateMachine shouldAllowCDPEnrollment]",
        &firstError);

    // IDSSignInController APNs stall kill.
    Class ids = objc_getClass("IDSSignInController");
    reg(ids, "signInTimeout", "d", kArgs0, 2, reinterpret_cast<IMP>(hook_ids_timeout), &g_orig_ids_timeout,
        &g_h_ids_timeout, @"-[IDSSignInController signInTimeout]", &firstError);
    reg(ids, "signInUsername:withProvidedCredential:onService:waitUntilRegistered:completion:", "v",
        kArgsSignInCred, 7, reinterpret_cast<IMP>(hook_ids_cred), &g_orig_ids_cred, &g_h_ids_cred,
        @"-[IDSSignInController signInUsername:withProvidedCredential:onService:waitUntilRegistered:completion:]",
        &firstError);
    reg(ids, "signInUsername:onService:waitUntilRegistered:withCompletion:", "v", kArgsSignInUser, 6,
        reinterpret_cast<IMP>(hook_ids_user), &g_orig_ids_user, &g_h_ids_user,
        @"-[IDSSignInController signInUsername:onService:waitUntilRegistered:withCompletion:]", &firstError);

    // Find-My veto override.
    Class notifier = objc_getClass("ACDAccountNotifier");
    reg(notifier, "canRemoveAccount:inStore:error:", "BOOL", kArgsCanRemove, 5,
        reinterpret_cast<IMP>(hook_acd_can_remove), &g_orig_acd_can_remove, &g_h_acd_can_remove,
        @"-[ACDAccountNotifier canRemoveAccount:inStore:error:]", &firstError);

    // Fast legacy sign-out path (class methods -> metaclass target).
    Class aaFlags = objc_getClass("AAFeatureFlags");
    if (aaFlags)
      reg(object_getClass(aaFlags), "isBetterSignOutEnabled", "BOOL", kArgs0, 2,
          reinterpret_cast<IMP>(hook_aa_better_signout), &g_orig_aa_better_signout, &g_h_aa_better_signout,
          @"+[AAFeatureFlags isBetterSignOutEnabled]", &firstError);
    Class aauiFlags = objc_getClass("AAUIFeatureFlags");
    if (aauiFlags)
      reg(object_getClass(aauiFlags), "isSignOutRedesignEnabled", "BOOL", kArgs0, 2,
          reinterpret_cast<IMP>(hook_aaui_signout_redesign), &g_orig_aaui_signout_redesign,
          &g_h_aaui_signout_redesign, @"+[AAUIFeatureFlags isSignOutRedesignEnabled]", &firstError);
    Class aauiSO = objc_getClass("AAUISignOutController");
    reg(aauiSO, "_dataclassOptions", "@", kArgs0, 2, reinterpret_cast<IMP>(hook_aaui_so_dataclass),
        &g_orig_aaui_so_dataclass, &g_h_aaui_so_dataclass, @"-[AAUISignOutController _dataclassOptions]",
        &firstError);

    // mobileactivationd local activation state.
    Class devType = objc_getClass("DeviceType");
    reg(devType, "should_hactivate", "BOOL", kArgs0, 2, reinterpret_cast<IMP>(hook_mad_should_hactivate),
        &g_orig_mad_should_hactivate, &g_h_mad_should_hactivate, @"-[DeviceType should_hactivate]", &firstError);
    Class mad = objc_getClass("MobileActivationDaemon");
    reg(mad, "getActivationStateWithCompletionBlock:", "v", kArgs1Obj, 3,
        reinterpret_cast<IMP>(hook_mad_get_state), &g_orig_mad_get_state, &g_h_mad_get_state,
        @"-[MobileActivationDaemon getActivationStateWithCompletionBlock:]", &firstError);
  }
  if (error && firstError) *error = firstError;
  return firstError == nil;
}

void oneios_signin_compat_reset_for_test(void) {
  BOOL *flags[] = {&g_h_ak_device_strong_id, &g_h_ak_should_exclude_baa, &g_h_nat_vm_baa_exempt, &g_h_baa_update,
                   &g_h_baa_encode, &g_h_baa_headers, &g_h_svc_refresh_baa, &g_h_apc_refresh_baa, &g_h_nat_sync,
                   &g_h_nat_erase, &g_h_svc_sync_ctx, &g_h_svc_sync_dev, &g_h_svc_erase_dev, &g_h_apc_sync_comp,
                   &g_h_apc_erase_comp, &g_h_acd_renew,
                   &g_h_cdpd_handle_state, &g_h_cdpd_repair_cdp, &g_h_cdpd_repair_pdp, &g_h_cdpd_should_repair,
                   &g_h_cdpd_should_auth_repair, &g_h_cdpd_should_silent, &g_h_cdpd_allow_enroll, &g_h_ids_timeout,
                   &g_h_ids_cred, &g_h_ids_user, &g_h_acd_can_remove, &g_h_aa_better_signout,
                   &g_h_aaui_signout_redesign, &g_h_aaui_so_dataclass, &g_h_mad_should_hactivate,
                   &g_h_mad_get_state};
  for (BOOL *f : flags) *f = NO;
  pthread_mutex_lock(&g_reset_mu);
  g_last_reset_ms = 0;
  g_reset_run = 0;
  pthread_mutex_unlock(&g_reset_mu);
  pthread_mutex_lock(&g_aa_renew_mu);
  g_aa_renewed = nil;
  pthread_mutex_unlock(&g_aa_renew_mu);
}

#endif /* __APPLE__ && __OBJC__ */
