// SPDX-License-Identifier: MIT
// OneiOS software screen lock. Selector mapping reference: ios-hyper components/passcode/passcode.m.
#import "store.h"

#include <dispatch/dispatch.h>
#include <errno.h>
#include <dlfcn.h>
#include <mach-o/dyld.h>
#include <math.h>
#include <notify.h>
#include <objc/message.h>
#include <objc/runtime.h>
#include <os/lock.h>
#include <signal.h>
#include <stdatomic.h>
#include <unistd.h>

static const char StorePath[] = "/private/var/mobile/Library/Preferences/org.oneios.passcode";
static const char Changed[] = "org.oneios.passcode.changed";
static const char Ready[] = "org.oneios.passcode.springboard";
static const uint64_t ReadyVersion = UINT64_C(1) << 32;
static BOOL springboard;
static atomic_bool installed;
static int readyToken = -1;
static int changedToken = -1;

static void event(const char *message)
{
    NSLog(@"oneios-passcode: %s", message);
}

static NSError *passcodeError(NSInteger code, NSString *message)
{
    return [NSError errorWithDomain:@"org.oneios.Passcode" code:code
                            userInfo:@{NSLocalizedDescriptionKey: message}];
}

static NSError *wrongCode(void)
{
    Class cls = objc_getClass("LAPSErrorBuilder");
    SEL sel = @selector(invalidPasscodeError);
    if ([cls respondsToSelector:sel]) return ((id (*)(id, SEL))objc_msgSend)(cls, sel);
    return passcodeError(1, @"The passcode is incorrect.");
}

// Each hook is checked before any of the process's hooks are installed. Ignore
// frame offsets but require argument count, return type and argument encodings.
typedef struct {
    const char *className;
    const char *selector;
    const char *signature;
    IMP replacement;
    IMP *original;
} Hook;

static BOOL typeMatches(const char *actual, char expected)
{
    while (*actual && strchr("rnNoORV", *actual)) ++actual;
    if (expected == 'o') return actual[0] == '@' && actual[1] != '?';
    if (expected == 'k') return strcmp(actual, "@?") == 0;
    if (expected == 'e') return strcmp(actual, "^@") == 0;
    if (expected == 'x') return actual[0] == '^' || actual[0] == '@';
    if (expected == 'p') return strcmp(actual, "^i") == 0;
    if (expected == 'l') return strcmp(actual, "q") == 0 || strcmp(actual, "Q") == 0;
    return actual[0] == expected && actual[1] == '\0';
}

static BOOL matches(Method method, const char *signature)
{
    if (!method || method_getNumberOfArguments(method) != strlen(signature) + 1) return NO;
    char type[128];
    method_getReturnType(method, type, sizeof(type));
    if (!typeMatches(type, *signature++)) return NO;
    for (unsigned index = 2; *signature; ++index, ++signature) {
        method_getArgumentType(method, index, type, sizeof(type));
        if (!typeMatches(type, *signature)) return NO;
    }
    return YES;
}

static BOOL install(const Hook *hooks, size_t count)
{
    for (size_t i = 0; i < count; ++i) {
        const Hook *hook = &hooks[i];
        Class cls = objc_getClass(hook->className);
        if (!cls) return NO; // Settings loads its bundles on demand.
        Method m = class_getInstanceMethod(cls, sel_registerName(hook->selector));
        if (!matches(m, hook->signature)) {
            NSLog(@"oneios-passcode: unsupported %s %s", hook->className, hook->selector);
            return NO;
        }
    }
    for (size_t i = 0; i < count; ++i) {
        const Hook *hook = &hooks[i];
        Class cls = objc_getClass(hook->className);
        SEL selector = sel_registerName(hook->selector);
        Method method = class_getInstanceMethod(cls, selector);
        *hook->original = method_getImplementation(method);
        class_replaceMethod(cls, selector, hook->replacement, method_getTypeEncoding(method));
    }
    return YES;
}

#define HOOK(cls, sel, signature, name) {cls, sel, signature, (IMP)name, &original_##name}
#define COUNT(array) (sizeof(array) / sizeof((array)[0]))
#define SEND(type, object, selector) ((type (*)(id, SEL))objc_msgSend)(object, selector)

static NSString *asCode(id value)
{
    if ([value isKindOfClass:NSString.class]) return value;
    if ([value isKindOfClass:NSData.class]) return [[NSString alloc] initWithData:value encoding:NSUTF8StringEncoding];
    if (![value respondsToSelector:@selector(passcode)]) return nil;
    id code = SEND(id, value, @selector(passcode));
    return [code isKindOfClass:NSString.class] ? code : nil;
}

static BOOL ready(void)
{
    uint64_t state = 0;
    if (readyToken < 0 || notify_get_state(readyToken, &state) != NOTIFY_STATUS_OK
        || (state & UINT64_C(0xffffffff00000000)) != ReadyVersion || (uint32_t)state <= 1) {
        event("SpringBoard readiness unavailable");
        return NO;
    }
    // Sandboxed Settings may lack permission to signal SpringBoard even when
    // it is alive. EPERM still establishes that the process exists.
    if (kill((pid_t)(uint32_t)state, 0) == 0 || errno == EPERM) return YES;
    event("SpringBoard readiness process unavailable");
    return NO;
}

// SpringBoard owns volatile lock and retry state. Settings owns writes to the
// verifier and invalidates SpringBoard's snapshot after a successful change.
static os_unfair_lock stateLock = OS_UNFAIR_LOCK_INIT;
static PasscodeRecord current;
static PasscodeStoreResult storeState;
static BOOL locked;
static BOOL pinSinceStart;
static unsigned failures;
static double retryUntil;
static __weak id keybag;
static Ivar queueIvar;
static Ivar modelKeybagIvar;
static Class sepModel;

@interface NSObject (OneiOSPasscodeModel)
- (instancetype)initWithKeyBag:(id)bag;
@end

static double monotonicSeconds(void)
{
    return (double)clock_gettime_nsec_np(CLOCK_MONOTONIC_RAW) / NSEC_PER_SEC;
}

static void tellKeybag(void)
{
    os_unfair_lock_lock(&stateLock);
    id bag = keybag;
    os_unfair_lock_unlock(&stateLock);
    if (!bag) return;
    dispatch_queue_t queue = object_getIvar(bag, queueIvar);
    if (queue) dispatch_async(queue, ^{
        SEND(void, bag, @selector(_queue_handleKeybagStatusChanged));
    });
}

static void reload(BOOL startup)
{
    os_unfair_lock_lock(&stateLock);
    PasscodeRecord next;
    PasscodeStoreResult state = PasscodeRead(StorePath, &next);
    if (startup || storeState != state || memcmp(&current, &next, sizeof(next)) != 0) {
        current = next;
        storeState = state;
        failures = 0;
        retryUntil = 0;
        if (startup || state == PasscodeStoreInvalid) locked = state != PasscodeStoreEmpty;
        else if (state == PasscodeStoreEmpty) locked = NO;
    }
    os_unfair_lock_unlock(&stateLock);
}

static BOOL enrolled(PasscodeStyle *style)
{
    if (springboard) {
        os_unfair_lock_lock(&stateLock);
        BOOL configured = storeState != PasscodeStoreEmpty;
        if (style) *style = current.style;
        os_unfair_lock_unlock(&stateLock);
        return atomic_load(&installed) && configured;
    }
    PasscodeRecord record;
    PasscodeStoreResult state = PasscodeRead(StorePath, &record);
    if (style) *style = record.style;
    return state != PasscodeStoreEmpty;
}

static IMP original_bagInfo, original_bagHasCode, original_bagLock, original_bagUnlock, original_bagVerify;
static IMP original_setModel, original_screenType;

static id bagInfo(id self, SEL sel)
{
    id result = ((id (*)(id, SEL))original_bagInfo)(self, sel);
    os_unfair_lock_lock(&stateLock);
    keybag = self;
    BOOL active = atomic_load(&installed) && storeState != PasscodeStoreEmpty;
    BOOL isLocked = locked;
    unsigned long long delay = (unsigned long long)ceil(fmax(0, retryUntil - monotonicSeconds()));
    os_unfair_lock_unlock(&stateLock);
    if (!active) return result;
    NSMutableDictionary *info = [result isKindOfClass:NSDictionary.class] ? [result mutableCopy]
                                                                         : [NSMutableDictionary dictionary];
    info[@"kSBFKeyBagInfoExtendedLockState"] = @(isLocked ? 1 : 0);
    info[@"kSBFKeyBagInfoLockState"] = @(isLocked ? 1 : 0);
    info[@"kSBFKeyBagInfoBackOff"] = @(delay);
    // Use the finite retry delay above. The software lock cannot request an erase.
    info[@"kSBFKeyBagInfoFailedAttempts"] = @0;
    info[@"kSBFKeyBagInfoPermanentlyBlocked"] = @NO;
    info[@"kSBFKeyBagInfoShouldWipe"] = @NO;
    return info;
}

static BOOL bagHasCode(id self, SEL sel)
{
    return enrolled(NULL) || ((BOOL (*)(id, SEL))original_bagHasCode)(self, sel);
}

static void bagLock(id self, SEL sel, BOOL skipGrace, BOOL endContinuity)
{
    if (!enrolled(NULL)) {
        ((void (*)(id, SEL, BOOL, BOOL))original_bagLock)(self, sel, skipGrace, endContinuity);
        return;
    }
    os_unfair_lock_lock(&stateLock);
    BOOL wasLocked = locked;
    locked = YES;
    os_unfair_lock_unlock(&stateLock);
    if (!wasLocked) {
        event("screen locked");
        tellKeybag();
    }
}

static BOOL checkCode(NSString *code, BOOL unlock, NSError **error)
{
    if (error) *error = nil;
    if (code.length == 0) return NO;
    os_unfair_lock_lock(&stateLock);
    BOOL allowed = storeState == PasscodeStoreEnrolled && monotonicSeconds() >= retryUntil;
    BOOL matched = allowed && PasscodeMatches(&current, code);
    BOOL transition = matched && unlock && locked;
    if (matched) {
        failures = 0;
        retryUntil = 0;
        if (unlock) {
            locked = NO;
            pinSinceStart = YES;
        }
    } else if (allowed) {
        if (failures < 8) ++failures;
        retryUntil = monotonicSeconds() + PasscodeRetryDelay(failures);
    }
    os_unfair_lock_unlock(&stateLock);
    if (transition) event("screen unlocked");
    if (allowed && !matched) event("incorrect passcode rejected");
    if (!matched && error) *error = wrongCode();
    if (allowed) tellKeybag();
    return matched;
}

// SpringBoard interface for the optional face matcher. A match can only
// unlock an enrolled device after a successful passcode unlock this session.
__attribute__((visibility("default"), used)) BOOL OneiOSPasscodeIsLocked(void)
{
    os_unfair_lock_lock(&stateLock);
    BOOL result = springboard && atomic_load(&installed) && storeState == PasscodeStoreEnrolled && locked;
    os_unfair_lock_unlock(&stateLock);
    return result;
}

__attribute__((visibility("default"), used)) BOOL OneiOSPasscodeFaceAllowed(void)
{
    os_unfair_lock_lock(&stateLock);
    BOOL result = springboard && atomic_load(&installed) && storeState == PasscodeStoreEnrolled && pinSinceStart;
    os_unfair_lock_unlock(&stateLock);
    return result;
}

__attribute__((visibility("default"), used)) BOOL OneiOSPasscodeUnlockByFace(BOOL openNow)
{
    os_unfair_lock_lock(&stateLock);
    BOOL result = springboard && atomic_load(&installed) && storeState == PasscodeStoreEnrolled
        && pinSinceStart && locked && monotonicSeconds() >= retryUntil;
    if (result) {
        locked = NO;
        failures = 0;
        retryUntil = 0;
    }
    os_unfair_lock_unlock(&stateLock);
    if (!result) return NO;
    tellKeybag();
    event("screen unlocked by face");
    if (openNow) dispatch_async(dispatch_get_main_queue(), ^{
        Class cls = objc_getClass("SBLockScreenManager");
        SEL shared = @selector(sharedInstanceForMainDisplayIfExists);
        SEL unlock = @selector(lockScreenViewControllerRequestsUnlock);
        id manager = [cls respondsToSelector:shared] ? SEND(id, cls, shared) : nil;
        if ([manager respondsToSelector:unlock]) ((void (*)(id, SEL))objc_msgSend)(manager, unlock);
    });
    return YES;
}

static BOOL submit(id options, BOOL unlock, NSError **error)
{
    id value = [options respondsToSelector:@selector(passcode)] ? SEND(id, options, @selector(passcode)) : nil;
    // Read again at submission so a missed notification cannot validate a stale code.
    reload(NO);
    return checkCode(asCode(value), unlock, error);
}

static BOOL bagUnlock(id self, SEL sel, id options, NSError **error)
{
    if (enrolled(NULL)) return submit(options, YES, error);
    return ((BOOL (*)(id, SEL, id, NSError **))original_bagUnlock)(self, sel, options, error);
}

static BOOL bagVerify(id self, SEL sel, id options, NSError **error)
{
    if (enrolled(NULL)) return submit(options, NO, error);
    return ((BOOL (*)(id, SEL, id, NSError **))original_bagVerify)(self, sel, options, error);
}

static void setModel(id self, SEL sel, id model)
{
    if (atomic_load(&installed) && ![model isKindOfClass:sepModel]) {
        id bag = object_getIvar(self, modelKeybagIvar);
        if (bag) {
            // This model consumes the retry state from SBFMobileKeyBag.
            id candidate = [[sepModel alloc] initWithKeyBag:bag];
            if (candidate) model = candidate;
        }
    }
    ((void (*)(id, SEL, id))original_setModel)(self, sel, model);
}

static int screenType(id self, SEL sel, int *simple)
{
    PasscodeStyle style;
    if (!enrolled(&style)) return ((int (*)(id, SEL, int *))original_screenType)(self, sel, simple);
    if (simple) *simple = style <= PasscodeSixDigits ? (int)style : -1;
    return style <= PasscodeSixDigits ? 0 : style == PasscodeCustomDigits ? 1 : 2;
}

static const Hook SpringBoardHooks[] = {
    HOOK("SBFMobileKeyBag", "_queue_keyBagInfo", "o", bagInfo),
    HOOK("SBFMobileKeyBag", "hasPasscodeSet", "B", bagHasCode),
    HOOK("SBFMobileKeyBag", "lockSkippingGracePeriod:endingContinuityUnlock:", "vBB", bagLock),
    HOOK("SBFMobileKeyBag", "unlockWithOptions:error:", "Boe", bagUnlock),
    HOOK("SBFMobileKeyBag", "verifyWithOptions:error:", "Boe", bagVerify),
    HOOK("SBFUserAuthenticationController", "_setModel:", "vo", setModel),
    HOOK("MCProfileConnection", "unlockScreenTypeWithOutSimplePasscodeType:", "ip", screenType),
};

typedef void (^VerificationReply)(id context, NSError *error);
typedef void (^CredentialReply)(NSData *credential, NSError *error);

static char localCredentialKey;
static IMP original_hasCode, original_codeType, original_codeDate, original_canChange, original_canRemove;
static IMP original_change, original_verify, original_checkNew, original_defaultType, original_report;
static IMP original_verifySheet, original_getCredential, original_getCredentialSync, original_setCredential;
static IMP original_exportContext, original_paneHasCode, original_syncKeychain;
static IMP original_passwordInit, original_passwordData, original_passwordDataError, original_passwordContext;
static IMP original_passwordUnsafeContext, original_passwordWithContext, original_passwordCopy;
static IMP original_passwordObject, original_passwordEncode;

static NSData *localCredential(id object)
{
    return objc_getAssociatedObject(object, &localCredentialKey);
}

static void setLocalCredential(id object, NSData *bytes)
{
    objc_setAssociatedObject(object, &localCredentialKey, bytes, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
}

static BOOL hasCode(id self, SEL sel)
{
    return enrolled(NULL);
}

static id codeType(id self, SEL sel)
{
    static const char *const selectors[] = {
        "numericFourDigitsType", "numericSixDigitsType", "numericCustomDigitsType", "alphanumericType",
    };
    PasscodeStyle style;
    SEL type = sel_registerName(enrolled(&style) ? selectors[style] : "noneType");
    Class cls = objc_getClass("LACPasscode");
    if ([cls respondsToSelector:type]) return SEND(id, cls, type);
    return ((id (*)(id, SEL))original_codeType)(self, sel);
}

static id defaultType(id self, SEL sel)
{
    Class cls = objc_getClass("LACPasscode");
    if ([cls respondsToSelector:@selector(numericSixDigitsType)]) return SEND(id, cls, @selector(numericSixDigitsType));
    return ((id (*)(id, SEL))original_defaultType)(self, sel);
}

static id codeDate(id self, SEL sel)
{
    PasscodeRecord record;
    if (PasscodeRead(StorePath, &record) != PasscodeStoreEnrolled) return nil;
    return [NSDate dateWithTimeIntervalSince1970:(NSTimeInterval)record.created];
}

static BOOL canChange(id self, SEL sel)
{
    return ready();
}

static BOOL canRemove(id self, SEL sel, NSError **error)
{
    BOOL available = ready();
    if (error) *error = available ? nil : passcodeError(4, @"The software passcode lock is unavailable.");
    return available;
}

static BOOL change(id self, SEL sel, id old, id next, BOOL recovery, NSError **error)
{
    if (!canRemove(self, sel, error)) return NO;
    NSString *currentCode = asCode(old);
    NSString *newCode = next ? asCode(next) : @"";
    if (old && !currentCode) {
        if (error) *error = wrongCode();
        return NO;
    }
    if (!PasscodeChange(StorePath, currentCode, newCode, error)) return NO;
    notify_post(Changed);
    dispatch_async(dispatch_get_main_queue(), ^{
        [NSNotificationCenter.defaultCenter postNotificationName:@"PSProfileConnectionPasscodeChangedNotification"
                                                          object:nil];
    });
    event(newCode.length == 0 ? "passcode removed" : currentCode.length == 0 ? "passcode set" : "passcode changed");
    return YES;
}

static BOOL checkNew(id self, SEL sel, id value, NSError **error)
{
    BOOL valid = PasscodeValid(asCode(value));
    if (error) *error = valid ? nil : passcodeError(2, @"Use a passcode of at least four characters and at most 256 UTF-8 bytes.");
    return valid;
}

static BOOL matchesStored(NSString *code)
{
    PasscodeRecord record;
    return PasscodeRead(StorePath, &record) == PasscodeStoreEnrolled && PasscodeMatches(&record, code);
}

static id verify(id self, SEL sel, id value, id user, void *context)
{
    PasscodeRecord record;
    if (PasscodeRead(StorePath, &record) == PasscodeStoreEmpty)
        return ((id (*)(id, SEL, id, id, void *))original_verify)(self, sel, value, user, context);
    return matchesStored(asCode(value)) ? nil : wrongCode();
}

static void report(id self, SEL sel, id value, void (^reply)(NSError *))
{
    // This verifier is local to OneiOS. Complete the local change without forwarding the code.
    if (reply) reply(nil);
}

static BOOL setCredential(id self, SEL sel, NSData *data, long long type)
{
    if (type == -9 && [data isKindOfClass:NSData.class] && matchesStored(asCode(data))) {
        setLocalCredential(self, [data copy]);
        return YES;
    }
    return ((BOOL (*)(id, SEL, id, long long))original_setCredential)(self, sel, data, type);
}

static void getCredential(id self, SEL sel, long long type, CredentialReply reply)
{
    NSData *bytes = type == -9 ? localCredential(self) : nil;
    if (!bytes) {
        ((void (*)(id, SEL, long long, CredentialReply))original_getCredential)(self, sel, type, reply);
        return;
    }
    if (reply) dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{ reply(bytes, nil); });
}

static id getCredentialSync(id self, SEL sel, long long type, NSError **error)
{
    NSData *bytes = type == -9 ? localCredential(self) : nil;
    if (!bytes) return ((id (*)(id, SEL, long long, NSError **))original_getCredentialSync)(self, sel, type, error);
    if (error) *error = nil;
    return bytes;
}

static id exportContext(id self, SEL sel)
{
    return localCredential(self) ? nil : ((id (*)(id, SEL))original_exportContext)(self, sel);
}

static void verifySheet(id self, SEL sel, id value, VerificationReply reply)
{
    if (!enrolled(NULL)) {
        ((void (*)(id, SEL, id, VerificationReply))original_verifySheet)(self, sel, value, reply);
        return;
    }
    if (!reply) return;
    NSString *code = asCode(value);
    NSData *bytes = matchesStored(code) ? [code dataUsingEncoding:NSUTF8StringEncoding] : nil;
    id context = bytes ? [[objc_getClass("LAContext") alloc] init] : nil;
    if (context) setLocalCredential(context, bytes);
    NSError *error = context ? nil : wrongCode();
    dispatch_async(dispatch_get_main_queue(), ^{ reply(context, error); });
}

static BOOL paneHasCode(id self, SEL sel)
{
    return enrolled(NULL);
}

static BOOL noAppleIDAuthentication(id self, SEL sel)
{
    return NO;
}

static void authorizeLocalChange(id self, SEL sel, void (^reply)(NSError *))
{
    // The local passcode has no SEP recovery context to authorize.
    if (reply) reply(nil);
}

static id simplestType(id self, SEL sel)
{
    Class cls = objc_getClass("LACPasscode");
    if ([cls respondsToSelector:@selector(numericFourDigitsType)]) return SEND(id, cls, @selector(numericFourDigitsType));
    return nil;
}

static BOOL noRecovery(id self, SEL sel)
{
    return NO;
}

// Settings also asks ManagedConfiguration and its pane controller about
// enrollment. Those classes may arrive after the LocalAuthentication classes.
static IMP original_mcPasscodeSet, original_panePasscodeSet, original_paneAppleID;
static IMP original_authorizeLocalChange, original_simplestType, original_recoverySupported;
static IMP original_recoveryAvailable, original_recoveryEnabled;

static void installPaneHooks(void)
{
    const Hook hooks[] = {
        {"MCProfileConnection", "isPasscodeSet", "B", (IMP)paneHasCode, &original_mcPasscodeSet},
        {"PABSPasscodeLockController", "isPasscodeSet", "B", (IMP)paneHasCode, &original_panePasscodeSet},
        {"PABSPasscodeLockController", "shouldPresentAppleIDAuthenticationForTogglingPasscode", "B",
         (IMP)noAppleIDAuthentication, &original_paneAppleID},
        {"LAPSPasscodeChangeAuthorizerDTOAdapter", "authorizeWithCompletion:", "vk",
         (IMP)authorizeLocalChange, &original_authorizeLocalChange},
        {"LAPSPasscodePersistenceAdapter", "simplestAllowedNewPasscodeType", "o", (IMP)simplestType,
         &original_simplestType},
        {"LAPSPasscodePersistenceAdapter", "isPasscodeRecoverySupported", "B", (IMP)noRecovery,
         &original_recoverySupported},
        {"LAPSPasscodePersistenceAdapter", "isPasscodeRecoveryAvailable", "B", (IMP)noRecovery,
         &original_recoveryAvailable},
        {"LAPSPasscodePersistenceAdapter", "isPasscodeRecoveryEnabled", "B", (IMP)noRecovery,
         &original_recoveryEnabled},
    };
    for (size_t i = 0; i < COUNT(hooks); ++i) {
        Class cls = objc_getClass(hooks[i].className);
        Method method = cls ? class_getInstanceMethod(cls, sel_registerName(hooks[i].selector)) : NULL;
        if (!*hooks[i].original && matches(method, hooks[i].signature)) install(&hooks[i], 1);
    }
}

static id syncKeychain(id self, SEL sel, id context)
{
    if (!localCredential(context))
        return ((id (*)(id, SEL, id))original_syncKeychain)(self, sel, context);
    Class future = objc_getClass("NAFuture");
    SEL failure = @selector(futureWithError:);
    if ([future respondsToSelector:failure]) {
        NSError *error = passcodeError(4, @"The OneiOS passcode is stored locally.");
        return ((id (*)(id, SEL, id))objc_msgSend)(future, failure, error);
    }
    return nil;
}

// The Settings passcode sheet uses these objects as password containers. Use
// local storage only when the normal initializer cannot produce a context.
static id __attribute__((ns_returns_retained))
passwordInit(__attribute__((ns_consumed)) id self, SEL sel, NSData *bytes, NSError **error)
{
    Class cls = object_getClass(self);
    id object = (__bridge_transfer id)((void *(*)(void *, SEL, id, NSError **))original_passwordInit)(
        (__bridge_retained void *)self, sel, bytes, error);
    if (object || ![bytes isKindOfClass:NSData.class]) return object;
    if (bytes.length > 256) return nil;
    object = [cls alloc];
    setLocalCredential(object, [bytes copy]);
    if (error) *error = nil;
    return object;
}

static id passwordData(id self, SEL sel)
{
    return localCredential(self) ?: ((id (*)(id, SEL))original_passwordData)(self, sel);
}

static id passwordDataError(id self, SEL sel, NSError **error)
{
    NSData *bytes = localCredential(self);
    if (!bytes) return ((id (*)(id, SEL, NSError **))original_passwordDataError)(self, sel, error);
    if (error) *error = nil;
    return bytes;
}

static void *passwordContext(id self, SEL sel)
{
    return localCredential(self) ? NULL : ((void *(*)(id, SEL))original_passwordContext)(self, sel);
}

static void *passwordUnsafeContext(id self, SEL sel)
{
    return localCredential(self) ? NULL : ((void *(*)(id, SEL))original_passwordUnsafeContext)(self, sel);
}

static void passwordWithContext(id self, SEL sel, void (^reply)(void *))
{
    if (localCredential(self)) {
        if (reply) reply(NULL);
    } else {
        ((void (*)(id, SEL, void (^)(void *)))original_passwordWithContext)(self, sel, reply);
    }
}

static id __attribute__((ns_returns_retained)) passwordCopy(id self, SEL sel)
{
    NSData *bytes = localCredential(self);
    if (!bytes) return ((id (*)(id, SEL))original_passwordCopy)(self, sel);
    id copy = [object_getClass(self) alloc];
    setLocalCredential(copy, bytes);
    return copy;
}

static id passwordObject(id self, SEL sel)
{
    return localCredential(self) ? nil : ((id (*)(id, SEL))original_passwordObject)(self, sel);
}

static void passwordEncode(id self, SEL sel, id coder)
{
    if (!localCredential(self)) ((void (*)(id, SEL, id))original_passwordEncode)(self, sel, coder);
}

static const Hook SettingsHooks[] = {
    HOOK("LAPSPasscodePersistenceAdapter", "hasPasscode", "B", hasCode),
    HOOK("LAPSPasscodePersistenceAdapter", "passcodeType", "o", codeType),
    HOOK("LAPSPasscodePersistenceAdapter", "passcodeCreationDate", "o", codeDate),
    HOOK("LAPSPasscodePersistenceAdapter", "canChangePasscode", "B", canChange),
    HOOK("LAPSPasscodePersistenceAdapter", "canRemovePasscode:", "Be", canRemove),
    HOOK("LAPSPasscodePersistenceAdapter", "changePasscode:to:enableRecovery:error:", "BooBe", change),
    HOOK("LAPSPasscodePersistenceAdapter", "verifyPasscode:userId:contextRef:", "ooox", verify),
    HOOK("LAPSPasscodePersistenceAdapter", "verifyNewPasscodeMeetsPlatformRequirements:error:", "Boe", checkNew),
    HOOK("LAPSPasscodePersistenceAdapter", "defaultNewPasscodeType", "o", defaultType),
    HOOK("LAPSPasscodePersistenceAdapter", "reportPasscodeDidChangeTo:completion:", "vok", report),
    HOOK("LAPSPasscodeChangeController", "verifyPasscode:completion:", "vok", verifySheet),
    HOOK("LAContext", "credentialOfType:reply:", "vlk", getCredential),
    HOOK("LAContext", "credentialOfType:error:", "ole", getCredentialSync),
    HOOK("LAContext", "setCredential:type:", "Bol", setCredential),
    HOOK("LAContext", "externalizedContext", "o", exportContext),
    HOOK("PABSPasscodeLockController", "isPasscodeSet", "B", paneHasCode),
    HOOK("PABSPasscodeLockController", "_extractCredentialAndSyncKeychain:", "oo", syncKeychain),
    HOOK("LACSExtractablePassword", "initWithData:error:", "ooe", passwordInit),
    HOOK("LACSExtractablePassword", "data", "o", passwordData),
    HOOK("LACSExtractablePassword", "data:", "oe", passwordDataError),
    HOOK("LACSExtractablePassword", "contextRef", "x", passwordContext),
    HOOK("LACSExtractablePassword", "unsafeContextRef", "x", passwordUnsafeContext),
    HOOK("LACSExtractablePassword", "withContextRef:", "vk", passwordWithContext),
    HOOK("LACSExtractablePassword", "secureCopy", "o", passwordCopy),
    HOOK("LACSExtractablePassword", "password", "o", passwordObject),
    HOOK("LACSExtractablePassword", "encodeWithCoder:", "vo", passwordEncode),
};

static void imageAdded(const struct mach_header *header, intptr_t slide)
{
    // dyld serializes image callbacks. All required classes can be looked up
    // without loading another image or running their initializers.
    if (!springboard) installPaneHooks();
    if (atomic_load(&installed)) return;
    if (springboard) {
        Class bag = objc_getClass("SBFMobileKeyBag");
        Class auth = objc_getClass("SBFUserAuthenticationController");
        if (!bag || !auth) return;
        queueIvar = class_getInstanceVariable(bag, "_queue");
        modelKeybagIvar = class_getInstanceVariable(auth, "_keybag");
        sepModel = objc_getClass("SBFUserAuthenticationModelSEP");
        if (!queueIvar || !modelKeybagIvar
            || ivar_getTypeEncoding(queueIvar)[0] != '@' || ivar_getTypeEncoding(modelKeybagIvar)[0] != '@'
            || !matches(class_getInstanceMethod(bag, @selector(_queue_handleKeybagStatusChanged)), "v")
            || !matches(class_getInstanceMethod(sepModel, @selector(initWithKeyBag:)), "oo")) return;
        if (!install(SpringBoardHooks, COUNT(SpringBoardHooks))) return;
        atomic_store(&installed, true);
        notify_set_state(readyToken, ReadyVersion | (uint32_t)getpid());
        event("SpringBoard hooks ready");
    } else if (install(SettingsHooks, COUNT(SettingsHooks))) {
        atomic_store(&installed, true);
        event("Settings hooks ready");
    }
}

static void startFaceId(void)
{
    const char *path = "/usr/local/lib/liboneios-faceid.dylib";
    if (access(path, R_OK) != 0) return; // Optional guest component.
    void *handle = dlopen(path, RTLD_NOW | RTLD_LOCAL);
    if (!handle) {
        NSLog(@"oneios-passcode: Face ID load failed: %s", dlerror());
        return;
    }
    void (*startFace)(void) = (void (*)(void))dlsym(handle, "oneios_faceid_start");
    if (!startFace) {
        NSLog(@"oneios-passcode: Face ID entry point missing: %s", path);
        dlclose(handle);
        return;
    }
    // Keep the handle alive for the lifetime of the installed hooks.
    startFace();
}

__attribute__((constructor))
static void start(void)
{
    springboard = strcmp(getprogname(), "SpringBoard") == 0;
    if (!springboard && strcmp(getprogname(), "Preferences") != 0) return;
    @autoreleasepool {
        if (notify_register_check(Ready, &readyToken) != NOTIFY_STATUS_OK) {
            event("readiness notification unavailable");
            return;
        }
        if (springboard) {
            if (notify_register_dispatch(Changed, &changedToken, dispatch_get_main_queue(), ^(int token) {
                reload(NO);
                tellKeybag();
                NSString *const *name = (NSString *const *)dlsym(RTLD_DEFAULT, "MCUnlockScreenTypeDidChangeNotification");
                if (name && *name) notify_post((*name).UTF8String);
            }) != NOTIFY_STATUS_OK) {
                event("verifier notification unavailable");
                return;
            }
            reload(YES);
            os_unfair_lock_lock(&stateLock);
            BOOL corrupt = storeState == PasscodeStoreInvalid;
            os_unfair_lock_unlock(&stateLock);
            if (corrupt) event("saved verifier could not be read");
        }
        _dyld_register_func_for_add_image(imageAdded);
        if (springboard && !atomic_load(&installed)) event("SpringBoard hooks pending or incompatible");
        dispatch_async(dispatch_get_main_queue(), ^{ startFaceId(); });
    }
}
