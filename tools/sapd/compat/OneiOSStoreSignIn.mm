// SPDX-License-Identifier: BSD-2-Clause-Patent
//
// How the store sign-in is sent, the few repeats it gets when Apple drops it with an empty body, and the limit on how
// often iOS may sign in again. It goes to iOS's own address as Apple Configurator (ipatool signs in this way), like the
// purchases after it. The clients that work use HTTP/2 or older, so the sign-in is kept off HTTP/3.

#if defined(__APPLE__) && defined(__OBJC__)

#import "OneiOSStoreSignIn.h"

#import <dispatch/dispatch.h>
#import <dlfcn.h>
#import <os/lock.h>
#import <objc/message.h>
#import <stdint.h>
#import <stdlib.h>
#import <string.h>
#import <time.h>

#import "OneiOSCompatLogic.h"
#import "OneiOSSignInAnswer.h"
#import "OneiOSSignInCompat.h"

@protocol OneiOSStoreSession <NSObject>
- (id)dataTaskPromiseWithRequest:(id)request;
@end

@protocol OneiOSStorePromise <NSObject>
- (void)addFinishBlock:(void (^)(id result, NSError *error))block;
@end

namespace {

// The seconds to wait before sending the sign-in again, or -1. The count is this process's own and not the request's,
// so it still ends the repeats if AppleMediaServices drops what a request carries. It starts over with each final answer.
int next_repeat(long status) {
  static os_unfair_lock lock = OS_UNFAIR_LOCK_INIT;
  static int repeats;
  os_unfair_lock_lock(&lock);
  const int delay = oneios_store_signin_repeat_delay_c(status, repeats);
  repeats = delay < 0 ? 0 : repeats + 1;
  os_unfair_lock_unlock(&lock);
  return delay;
}

id property(id object, NSString *name) {
  return [object respondsToSelector:NSSelectorFromString(name)] ? [object valueForKey:name] : nil;
}

// void (^)(id, id): a block of any other shape must not be replaced by ours.
BOOL takes_result_and_error(id block) {
  static const char *(*signature_of)(void *) =
      reinterpret_cast<const char *(*)(void *)>(dlsym(RTLD_DEFAULT, "_Block_signature"));
  const char *types = signature_of ? signature_of((__bridge void *)block) : NULL;
  NSMethodSignature *signature = types ? [NSMethodSignature signatureWithObjCTypes:types] : nil;
  return signature.numberOfArguments == 3 && signature.methodReturnType[0] == 'v' &&
         [signature getArgumentTypeAtIndex:1][0] == '@' && [signature getArgumentTypeAtIndex:2][0] == '@';
}

os_unfair_lock g_budget_lock = OS_UNFAIR_LOCK_INIT;
oneios_store_signin_budget_t g_budget;
id g_cached_result;
NSString *g_cached_account;
uint64_t g_cached_cred_hash;
int g_cached_has_password_token;
long long g_cached_at;

long long now_seconds() { return static_cast<long long>(clock_gettime_nsec_np(CLOCK_MONOTONIC) / NSEC_PER_SEC); }

uint64_t fnv1a_utf8(NSString *value) {
  if (![value isKindOfClass:[NSString class]] || value.length == 0) return 0;
  NSData *utf8 = [value dataUsingEncoding:NSUTF8StringEncoding];
  const uint8_t *bytes = static_cast<const uint8_t *>(utf8.bytes);
  uint64_t hash = 14695981039346656037ULL;
  for (NSUInteger i = 0; i < utf8.length; ++i) {
    hash ^= bytes[i];
    hash *= 1099511628211ULL;
  }
  return hash ? hash : 1ULL;
}

// Extract normalized appleId (falling back to X-Dsid) and an in-memory credential fingerprint from the
// sign-in body (handling AMS gzip compression and plist or JSON encoding). Neither value is ever logged.
void signin_request_identity(id request, NSString *__autoreleasing *accountOut, uint64_t *credHashOut) {
  if (accountOut) *accountOut = nil;
  if (credHashOut) *credHashOut = 0;
  if (![request isKindOfClass:[NSURLRequest class]]) return;
  NSURLRequest *urlReq = static_cast<NSURLRequest *>(request);
  NSData *body = urlReq.HTTPBody;
  if (oneios_data_is_gzip_c(body.bytes, body.length)) {
    static const SEL decompress = sel_registerName("ams_decompressedData");
    if ([body respondsToSelector:decompress]) {
      id plain = reinterpret_cast<id (*)(id, SEL)>(objc_msgSend)(body, decompress);
      body = [plain isKindOfClass:[NSData class]] ? static_cast<NSData *>(plain) : nil;
    } else {
      body = nil;
    }
  }
  NSString *accountKey = nil;
  if (body.length > 0) {
    id parsed = [NSPropertyListSerialization propertyListWithData:body options:0 format:NULL error:nil]
                    ?: [NSJSONSerialization JSONObjectWithData:body options:0 error:nil];
    if ([parsed isKindOfClass:[NSDictionary class]]) {
      NSDictionary *dict = static_cast<NSDictionary *>(parsed);
      id appleId = dict[@"appleId"];
      if ([appleId isKindOfClass:[NSString class]] && static_cast<NSString *>(appleId).length > 0) {
        accountKey = [static_cast<NSString *>(appleId) lowercaseString];
      }
      id password = dict[@"password"];
      if ([password isKindOfClass:[NSString class]] && credHashOut) {
        *credHashOut = fnv1a_utf8(static_cast<NSString *>(password));
      }
    }
  }
  if (!accountKey) {
    NSString *dsid = [urlReq valueForHTTPHeaderField:@"X-Dsid"];
    if (dsid.length > 0) accountKey = [NSString stringWithFormat:@"dsid:%@", dsid];
  }
  if (accountOut) *accountOut = accountKey;
}

void inspect_signin_answer_plist(id result, id data, int *statusIsZeroOut, int *hasFailureTypeOut,
                                 int *hasPasswordTokenOut) {
  int statusIsZero = 0;
  int hasFailureType = 0;
  int hasPasswordToken = 0;
  id obj = property(result, @"object");
  if (![obj isKindOfClass:[NSDictionary class]] && [data isKindOfClass:[NSData class]] &&
      static_cast<NSData *>(data).length > 0) {
    obj = [NSPropertyListSerialization propertyListWithData:static_cast<NSData *>(data)
                                                    options:0
                                                     format:NULL
                                                      error:nil];
  }
  if ([obj isKindOfClass:[NSDictionary class]]) {
    NSDictionary *dict = static_cast<NSDictionary *>(obj);
    id failureType = dict[@"failureType"];
    if (failureType && failureType != [NSNull null]) hasFailureType = 1;
    id statusVal = dict[@"status"];
    if ([statusVal isKindOfClass:[NSNumber class]]) {
      statusIsZero = [static_cast<NSNumber *>(statusVal) integerValue] == 0 ? 1 : 0;
    } else if ([statusVal isKindOfClass:[NSString class]]) {
      statusIsZero = [static_cast<NSString *>(statusVal) isEqualToString:@"0"] ? 1 : 0;
    }
    id passwordToken = dict[@"passwordToken"];
    if ([passwordToken isKindOfClass:[NSString class]] && static_cast<NSString *>(passwordToken).length > 0) {
      hasPasswordToken = 1;
    }
  }
  if (statusIsZeroOut) *statusIsZeroOut = statusIsZero;
  if (hasFailureTypeOut) *hasFailureTypeOut = hasFailureType;
  if (hasPasswordTokenOut) *hasPasswordTokenOut = hasPasswordToken;
}

BOOL is_signin(id request) {
  if (![request isKindOfClass:[NSURLRequest class]]) return NO;
  NSURLRequest *sent = request;
  return oneios_store_is_auth_native_endpoint_c(sent.HTTPMethod.UTF8String, sent.URL.host.UTF8String,
                                                sent.URL.path.UTF8String);
}

NSMutableURLRequest *repeat_of(NSURLRequest *request) {
  NSMutableURLRequest *repeat = [request mutableCopy];
  // The one-time password may have run out during the wait.
  NSDictionary *machine = [repeat valueForHTTPHeaderField:@"X-Apple-AMD"] ? oneios_signin_store_amd_headers() : nil;
  for (NSString *name in machine) [repeat setValue:machine[name] forHTTPHeaderField:name];
  return repeat;
}

// Apple also answers a sign-in it did not take with an empty 200 (docs/sapd.md).
long front_door_status(id response, id data, NSError *error) {
  const long status = oneios_answer_status(response, error);
  const BOOL empty = ![data isKindOfClass:[NSData class]] || [data length] == 0;
  return status == 200 && !error && empty ? 204 : status;
}

IMP g_orig_session;
BOOL g_h_session;
IMP g_orig_session2;
BOOL g_h_session2;

id hook_session_common(id configuration) {
  static const SEL set = sel_registerName("set_allowsHTTP3:");
  id own = [configuration copy];
  if ([own respondsToSelector:set]) reinterpret_cast<void (*)(id, SEL, BOOL)>(objc_msgSend)(own, set, NO);
  return own;
}

id hook_session(id self, SEL _cmd, id configuration, id delegate, id queue) {
  id own = hook_session_common(configuration);
  return reinterpret_cast<id (*)(id, SEL, id, id, id)>(g_orig_session)(self, _cmd, own, delegate, queue);
}

id hook_session2(id self, SEL _cmd, id configuration) {
  id own = hook_session_common(configuration);
  return reinterpret_cast<id (*)(id, SEL, id)>(g_orig_session2)(self, _cmd, own);
}

}  // namespace

BOOL oneios_store_signin_activate(NSError **error) {
  static const char *const kArgs[] = {"@", ":", "@", "@", "@"};
  static const char *const kArgs2[] = {"@", ":", "@"};
  const char *name = getprogname();
  if (!name || strcmp(name, "accountsd")) return YES;
  BOOL ok = oneios_signin_replace_method(object_getClass([NSURLSession class]),
                                         "sessionWithConfiguration:delegate:delegateQueue:", "@", kArgs, 5,
                                         reinterpret_cast<IMP>(hook_session), &g_orig_session, &g_h_session,
                                         @"+[NSURLSession sessionWithConfiguration:delegate:delegateQueue:]", error);
  ok &= oneios_signin_replace_method(object_getClass([NSURLSession class]), "sessionWithConfiguration:", "@", kArgs2,
                                     3, reinterpret_cast<IMP>(hook_session2), &g_orig_session2, &g_h_session2,
                                     @"+[NSURLSession sessionWithConfiguration:]", error);
  return ok;
}

BOOL oneios_store_signin_refuse(id request, id completionHandler) {
  if (!completionHandler || !is_signin(request) || !takes_result_and_error(completionHandler)) return NO;
  NSString *accountKey = nil;
  uint64_t credHash = 0;
  signin_request_identity(request, &accountKey, &credHash);
  const long long now = now_seconds();
  id replay = nil;
  BOOL allowed = NO;
  os_unfair_lock_lock(&g_budget_lock);
  allowed = oneios_store_signin_allowed_c(&g_budget, now) != 0;
  const int hasCached = g_cached_result != nil ? 1 : 0;
  const int sameAccount =
      (hasCached && accountKey.length > 0 && g_cached_account.length > 0 &&
       [accountKey isEqualToString:g_cached_account])
          ? 1
          : 0;
  const int sameCred = (sameAccount && credHash != 0 && credHash == g_cached_cred_hash) ? 1 : 0;
  if (oneios_store_signin_can_replay_cache_ex_c(hasCached, sameAccount, sameCred, allowed ? 1 : 0,
                                                g_cached_has_password_token, g_cached_at, now)) {
    replay = g_cached_result;
  }
  os_unfair_lock_unlock(&g_budget_lock);
  if (replay != nil) {
    oneios_signin_note(allowed ? @"store sign-in: coalesced duplicate within 30 s"
                               : @"store sign-in: replayed recent accepted session (budget full)");
    void (^done)(id, id) = [completionHandler copy];
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{ done(replay, nil); });
    return YES;
  }
  if (allowed) return NO;
  oneios_signin_note([NSString stringWithFormat:@"store sign-in: not sent, %d accepted in the last %d s already",
                                                ONEIOS_STORE_SIGNIN_BURST, ONEIOS_STORE_SIGNIN_WINDOW]);
  void (^done)(id, id) = [completionHandler copy];
  NSError *error = [NSError errorWithDomain:NSURLErrorDomain code:NSURLErrorResourceUnavailable userInfo:nil];
  dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{ done(nil, error); });
  return YES;
}

id oneios_store_signin_completion(id session, id request, id completionHandler) {
  if (!completionHandler || !is_signin(request) || !takes_result_and_error(completionHandler)) return completionHandler;
  void (^done)(id, id) = [completionHandler copy];
  const BOOL may_repeat = [session respondsToSelector:@selector(dataTaskPromiseWithRequest:)];
  NSURLRequest *sent = [request copy];
  NSString *accountKey = nil;
  uint64_t credHash = 0;
  signin_request_identity(sent, &accountKey, &credHash);
  return [^(id result, id error) {
    id response = property(result, @"response");
    id data = property(result, @"data");
    oneios_signin_note_answer(@"store sign-in", response, data, error);
    // An empty 204 comes without an error, and iOS then just shows the choice of sign-in method again.
    const long status = front_door_status(response, data, error);
    int plistStatusIsZero = 0;
    int hasFailureType = 0;
    int hasPasswordToken = 0;
    inspect_signin_answer_plist(result, data, &plistStatusIsZero, &hasFailureType, &hasPasswordToken);
    const size_t dataLen = [data isKindOfClass:[NSData class]] ? static_cast<NSData *>(data).length : 0;
    if (status == 200) {
      const long long now = now_seconds();
      os_unfair_lock_lock(&g_budget_lock);
      oneios_store_signin_accepted_c(&g_budget, now);
      if (oneios_store_signin_cache_eligible_c(status, plistStatusIsZero, hasFailureType, dataLen) &&
          result != nil && accountKey.length > 0) {
        const int hasCached = g_cached_result != nil ? 1 : 0;
        const int sameAccount =
            (hasCached && g_cached_account.length > 0 && [accountKey isEqualToString:g_cached_account]) ? 1 : 0;
        if (oneios_store_signin_should_replace_cache_c(hasCached, sameAccount, g_cached_has_password_token,
                                                       hasPasswordToken, g_cached_at, now)) {
          g_cached_result = result;
          g_cached_account = accountKey;
          g_cached_cred_hash = credHash;
          g_cached_has_password_token = hasPasswordToken;
          g_cached_at = now;
        }
      } else if (hasFailureType) {
        g_cached_result = nil;
        g_cached_account = nil;
        g_cached_cred_hash = 0;
        g_cached_has_password_token = 0;
        g_cached_at = 0;
      }
      os_unfair_lock_unlock(&g_budget_lock);
    } else if (status >= 400 && status != 429) {
      os_unfair_lock_lock(&g_budget_lock);
      g_cached_result = nil;
      g_cached_account = nil;
      g_cached_cred_hash = 0;
      g_cached_has_password_token = 0;
      g_cached_at = 0;
      os_unfair_lock_unlock(&g_budget_lock);
    }
    const int delay = may_repeat ? next_repeat(status) : -1;
    if (delay < 0) {
      done(result, error);
      return;
    }
    oneios_signin_note([NSString stringWithFormat:@"store sign-in: sent again in %d s", delay]);
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW, delay * static_cast<int64_t>(NSEC_PER_SEC)),
                   dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{
                     id<OneiOSStorePromise> promise = [session dataTaskPromiseWithRequest:repeat_of(sent)];
                     if (![promise respondsToSelector:@selector(addFinishBlock:)]) {
                       done(result, error);
                       return;
                     }
                     // The promise only holds the session weakly.
                     __block id kept = session;
                     [promise addFinishBlock:^(id again, NSError *failure) {
                       (void)kept;
                       kept = nil;
                       done(again, failure);
                     }];
                   });
  } copy];
}

#endif /* __APPLE__ && __OBJC__ */
