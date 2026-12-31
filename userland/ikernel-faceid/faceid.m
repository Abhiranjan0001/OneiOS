// SPDX-License-Identifier: APSL-2.0
// Adapted from ios-hyper components/faceid/faceid.m (e4de8063c198cef4b664f298fb3487a9525d21e3).
/*
 * Face ID, built into the system: liboneios-faceid.dylib, put into SpringBoard and Settings (Preferences) by the kernel
 * (etc/inject.conf), with its engine faceunlockd (components/faceid/faceunlockd.m, job org.oneios.faceunlockd).
 * iOS 16.5's Enable Face ID 1.0 (com.ioshyper.faceid, ~/port/tweaks/EnableFaceID/Tweak.x) the same way, ported to iOS 27.0
 * (24A437, 2026-11-26) without Logos or a hooking library: plain Objective-C runtime replacements, as libhakios-passcode;
 * the classes that are subclasses of BiometricKit's are made at run time (BiometricKit is only there once loaded).
 *
 * The owner's decisions on 16.5 (kept): camera face unlock; Apple's own Settings pane and enrolment screens with our
 * engine; LOCK SCREEN ONLY (identification, login, Apple Pay: no; the App Store and AutoFill rows are switches only); the
 * CLASSIC enrolment screen, not the Dynamic Island one; the scan screen LIGHT; a still drawn smiley in the circle until
 * Metal can draw Apple's turning face; Done next to Cancel; the three "Use Face ID For" switches off without a face, on
 * when one is added, off on Reset; the passcode once per SpringBoard start.
 *
 * SECURITY: the only thing this library does to the lock is OneiOSPasscodeUnlockByFace (libhakios-passcode, found with
 * dlsym), after faceunlockd said MATCH; libhakios-passcode refuses it until the passcode was typed once since SpringBoard
 * started. Nothing here reads, changes or stores the passcode. The faces stay in faceunlockd (root, 0600).
 *
 * In SpringBoard: when the screen comes on (backboardd's com.apple.springboard.hasBlankedScreen) and the phone is locked,
 * faceunlockd is asked for a SCAN; on MATCH the phone is unlocked (swipe up opens it, as Face ID); with the PIN pad up it
 * opens at once, and while the pad is up the face is looked for again and again (at most PAD_SECONDS). The padlock (lock
 * screen and Dynamic Island) shows scanning, opens, or shakes.
 * In Settings: a stand-in Face ID device (BiometricKit's BKDevicePearl answered from faceunlockd), so Apple's "Face ID &
 * Passcode" pane (iOS 27: PasscodeAndBiometricsSettings' PABSPearlPasscodeController, 16.5's PSUIPearlPasscodeController)
 * and its enrolment screens (BiometricKitUI) run with our engine.
 *
 * Every class and selector used was looked up in 24A437 (work/agents-1125/r8-faceid/REPORT.md); one that is not there is
 * left alone and logged. Lines on /dev/console: "oneios-faceid: ...". Data files (16.5's names):
 * /var/mobile/Library/Preferences/org.oneios.faceunlock.ui.plist (the switches, mobile's; no face data in it).
 */
#import <Foundation/Foundation.h>
#import <UIKit/UIKit.h>
#import <QuartzCore/QuartzCore.h>
#import <objc/message.h>
#import <objc/runtime.h>
#import <mach-o/dyld.h>
#include <dlfcn.h>
#include <fcntl.h>
#include <notify.h>
#include <stdarg.h>
#include <sys/socket.h>
#include <sys/un.h>
#include <unistd.h>

#define SOCKET_PATH     "/var/run/org.oneios.faceunlockd.sock"
#define SCAN_MS         4000
#define PAD_SECONDS     20
#define UI_PREFS        @"org.oneios.faceunlock.ui"
#define UI_CHANGED      "org.oneios.faceunlock.ui-changed"
#define IDENTITY_UUID   @"2E1C2B6A-6F3B-4D7E-9C55-FACE0000F1D0"   /* the one face's identity, stable across boots (16.5's) */
#define TWEAK_165       "/var/jb/usr/lib/TweakInject/EnableFaceID.dylib"

/* what is sent with message syntax to classes known only at run time (so ARC counts init/alloc right) */
@protocol OIFaceRuntime
- (instancetype)initWithDevice:(id)device;
- (instancetype)initWithPresenceState:(BOOL)state;
- (instancetype)initWithPercents:(long long)percents;
- (instancetype)initWithDictionary:(NSDictionary *)d effective:(BOOL)effective;
@end

static BOOL in_sb, in_prefs;

// Settings reads MobileGestalt's cached answer through its own function pointer.
// The faceunlockd cache job supplies PearlIDCapability before Settings opens.

static void
say(const char *fmt, ...)
{
	static int said;
	char line[320];
	int n = snprintf(line, sizeof(line), "oneios-faceid: %s: ", in_sb ? "SpringBoard" : "Settings");
	va_list ap;
	if (said++ > 600) {
		return;
	}
	va_start(ap, fmt);
	n += vsnprintf(line + n, sizeof(line) - (size_t)n, fmt, ap);
	va_end(ap);
	if (n > (int)sizeof(line) - 2) {
		n = sizeof(line) - 2;
	}
	line[n++] = '\n';
	line[n] = '\0';
	/* Settings' unified log makes the selected private hooks visible to ioslog. */
	NSLog(@"%s", line);
	int fd = open("/dev/console", O_WRONLY | O_NOCTTY | O_NONBLOCK);
	if (fd >= 0) {
		write(fd, line, (size_t)n);
		close(fd);
	}
}

/* ---- the runtime hooks (libhakios-passcode's replace(): a method of the class itself, added when inherited) ---------- */

static int hooks_done, hooks_missing;

static BOOL
replace(Class cls, const char *name, IMP mine, IMP *orig)
{
	SEL sel = sel_registerName(name);
	Method m = cls != Nil ? class_getInstanceMethod(cls, sel) : NULL;
	if (m == NULL) {
		hooks_missing++;
		say("NOT FOUND: %c[%s %s]: left alone", cls != Nil && class_isMetaClass(cls) ? '+' : '-',
		    cls != Nil ? class_getName(cls) : "?", name);
		return NO;
	}
	IMP old = method_getImplementation(m);
	if (orig) {
		*orig = old;    /* (before: another thread may call the new one at once) */
	}
	if (!class_addMethod(cls, sel, mine, method_getTypeEncoding(m))) {
		method_setImplementation(class_getInstanceMethod(cls, sel), mine);
	}
	hooks_done++;
	return YES;
}

static BOOL
replace_class(Class cls, const char *name, IMP mine, IMP *orig)
{
	return replace(cls != Nil ? object_getClass(cls) : Nil, name, mine, orig);
}

/* ---- the engine (faceunlockd) ------------------------------------------------------------------------------------------- */

static int
engine_connect(void)
{
	int s = socket(AF_UNIX, SOCK_STREAM, 0);
	struct sockaddr_un a = { .sun_family = AF_UNIX };
	strlcpy(a.sun_path, SOCKET_PATH, sizeof(a.sun_path));
	if (s >= 0 && connect(s, (struct sockaddr *)&a, sizeof(a)) == 0) {
		int on = 1;
		setsockopt(s, SOL_SOCKET, SO_NOSIGPIPE, &on, sizeof(on));
		return s;
	}
	if (s >= 0) {
		close(s);
	}
	return -1;
}

static NSString *
engine_line(int s)
{
	char buf[128];
	size_t n = 0;
	while (n < sizeof(buf) - 1) {
		ssize_t r = recv(s, buf + n, 1, 0);
		if (r <= 0) {
			if (!n) {
				return nil;
			}
			break;
		}
		if (buf[n] == '\n') {
			break;
		}
		n++;
	}
	return [[NSString alloc] initWithBytes:buf length:n encoding:NSUTF8StringEncoding];
}

static NSString *
engine_ask(NSString *request)
{
	int s = engine_connect();
	if (s < 0) {
		return nil;
	}
	struct timeval tv = { .tv_sec = 3 };    /* (RESET / STATUS answer at once unless a scan holds the engine) */
	setsockopt(s, SOL_SOCKET, SO_RCVTIMEO, &tv, sizeof(tv));
	NSString *line = [request stringByAppendingString:@"\n"];
	send(s, line.UTF8String, strlen(line.UTF8String), 0);
	NSString *answer = engine_line(s);
	close(s);
	return answer;
}

/* whether a face is enrolled: asked of the engine at most every 2 s, and not while an enrolment holds it (the engine
 * answers one client at a time: Settings' main thread would wait for the scan) */
static volatile int enrolling;
static int enrolled_known = -1;
static CFAbsoluteTime enrolled_asked;

static void
enrolled_forget(void)
{
	enrolled_known = -1;
}

static BOOL
engine_enrolled(void)
{
	if (enrolling && enrolled_known >= 0) {
		return enrolled_known;
	}
	if (enrolled_known >= 0 && CFAbsoluteTimeGetCurrent() - enrolled_asked < 2) {
		return enrolled_known;
	}
	unsigned long n = 0;
	double th = 0;
	NSString *st = engine_ask(@"STATUS");
	if (!st) {
		return enrolled_known > 0;
	}
	enrolled_known = sscanf(st.UTF8String, "STATUS %lu %lf", &n, &th) == 2 && n > 0;
	enrolled_asked = CFAbsoluteTimeGetCurrent();
	return enrolled_known;
}

static NSUserDefaults *
ui_prefs(void)
{
	static NSUserDefaults *d;
	if (!d) {
		d = [[NSUserDefaults alloc] initWithSuiteName:UI_PREFS];
		[d registerDefaults:@{ @"unlockEnabled": @NO, @"purchasesEnabled": @NO, @"autofillEnabled": @NO,
		    @"attentionDetectionEnabled": @YES }];
	}
	return d;
}

/* =========================================== SpringBoard ================================================================= */

static BOOL (*ep_is_locked)(void);
static BOOL (*ep_unlock_by_face)(BOOL open_now);

static BOOL
find_passcode(void)
{
	if (!ep_is_locked) {
		ep_is_locked = (BOOL (*)(void))dlsym(RTLD_DEFAULT, "OneiOSPasscodeIsLocked");
		ep_unlock_by_face = (BOOL (*)(BOOL))dlsym(RTLD_DEFAULT, "OneiOSPasscodeUnlockByFace");
	}
	return ep_is_locked && ep_unlock_by_face;
}

/* the padlock -- on the lock screen and in the Dynamic Island -- as Face ID moves it: SpringBoardUIServices'
 * SBUIProudLockContainerViewController (one per padlock) is told the scan started, the face matched (its icon drawn
 * again from "authenticated?"), or a face was seen but not matched (its shake) */
static NSHashTable *locks, *island_locks;

static void
find_locks_in(UIView *v, Class icon, Class container, NSMutableSet *out)
{
	if ([v isKindOfClass:icon]) {
		for (UIResponder *r = v.nextResponder; r; r = r.nextResponder) {
			if ([r isKindOfClass:container]) {
				[out addObject:r];
				break;
			}
		}
	}
	for (UIView *sub in v.subviews) {
		find_locks_in(sub, icon, container, out);
	}
}

static NSArray *
find_locks(void)
{
	Class icon = NSClassFromString(@"SBUIProudLockIconView"), container = NSClassFromString(@"SBUIProudLockContainerViewController");
	NSMutableSet *out = [NSMutableSet setWithArray:locks.allObjects ?: @[]];
	if (icon && container) {
		for (UIScene *sc in [UIApplication sharedApplication].connectedScenes) {
			if ([sc isKindOfClass:UIWindowScene.class]) {
				for (UIWindow *w in ((UIWindowScene *)sc).windows) {
					find_locks_in(w, icon, container, out);
				}
			}
		}
	}
	return out.allObjects;
}

static void
locks_do(SEL sel, int arg)
{
	for (id c in find_locks()) {
		if (![c respondsToSelector:sel]) {
			continue;
		}
		if (arg < 0) {
			((void (*)(id, SEL))objc_msgSend)(c, sel);
		} else {
			((void (*)(id, SEL, BOOL))objc_msgSend)(c, sel, arg != 0);
		}
	}
}

/* the Dynamic Island's padlock is SpringBoard's SBLockElementViewProvider: -setAuthenticated:, -shake, -_setAcquiring: */
static void
island_do(SEL sel, int arg)
{
	for (id e in island_locks.allObjects) {
		if (![e respondsToSelector:sel]) {
			continue;
		}
		if (arg < 0) {
			((void (*)(id, SEL))objc_msgSend)(e, sel);
		} else {
			((void (*)(id, SEL, BOOL))objc_msgSend)(e, sel, arg != 0);
		}
	}
}

static void
lock_scanning(void)
{
	island_do(sel_registerName("_setAcquiring:"), 1);
	locks_do(sel_registerName("setCanShowScanningState:"), 1);
	locks_do(sel_registerName("_updateLockForMatchStarted"), -1);
}

static void
lock_matched(void)
{
	island_do(sel_registerName("_setAcquiring:"), 0);
	island_do(sel_registerName("setAuthenticated:"), 1);
	locks_do(sel_registerName("_updateIconViewStateAnimated:"), 1);
	say("padlock: %lu + island %lu told: matched", (unsigned long)find_locks().count, (unsigned long)island_locks.allObjects.count);
}

static void
lock_failed(void)
{
	island_do(sel_registerName("_setAcquiring:"), 0);
	island_do(sel_registerName("shake"), -1);
	locks_do(sel_registerName("updateLockForBiometricMatchFailure"), -1);
}

static int scan_fd = -1;                /* the request under way, -1 if none (main thread only) */
static unsigned scan_number;
static CFAbsoluteTime pad_since;        /* 0: no PIN pad scanning */
static int pads_up;                     /* PIN pad views in a window now */

static void start_scan(void);

static void
cancel_scan(void)
{
	if (scan_fd >= 0) {
		shutdown(scan_fd, SHUT_RDWR);   /* (closed by the scan's own block) */
		scan_fd = -1;
	}
}

static void
pad_retry(void)
{
	if (!pad_since || CFAbsoluteTimeGetCurrent() - pad_since > PAD_SECONDS || pads_up <= 0 || !find_passcode() ||
	    !ep_is_locked()) {
		pad_since = 0;
		return;
	}
	dispatch_after(dispatch_time(DISPATCH_TIME_NOW, 300 * NSEC_PER_MSEC), dispatch_get_main_queue(), ^{
		if (pad_since && pads_up > 0) {
			start_scan();
		}
	});
}

static void
finished(unsigned number, NSString *answer)
{
	if (number != scan_number) {
		return;                 /* an old scan, cancelled meanwhile */
	}
	scan_fd = -1;
	say("scan %u: %s", number, answer.UTF8String ?: "(no answer)");
	if (![answer hasPrefix:@"MATCH "] || !find_passcode() || !ep_is_locked()) {
		island_do(sel_registerName("_setAcquiring:"), 0);
		if ([answer hasPrefix:@"NOMATCH"]) {
			lock_failed();
		}
		if (answer && ![answer hasPrefix:@"NOTENROLLED"] && ![answer hasPrefix:@"ERROR"]) {
			pad_retry();
		}
		return;
	}
	pad_since = 0;
	BOOL pad = pads_up > 0;
	BOOL done = ep_unlock_by_face(pad);         /* (the one thing done to the lock; refused before the first PIN) */
	if (done) {
		lock_matched();
	}
	say("unlocked by face: %d (PIN pad %s)", done, pad ? "up: opened" : "not up: swipe up to open");
}

static void
start_scan(void)
{
	if (scan_fd >= 0 || !find_passcode() || !ep_is_locked()) {
		return;
	}
	/* (12-11) no scan before the first passcode since the start: its misses shook the island at every boot */
	static BOOL (*face_allowed)(void);
	if (!face_allowed) {
		face_allowed = (BOOL (*)(void))dlsym(RTLD_DEFAULT, "OneiOSPasscodeFaceAllowed");
	}
	if (face_allowed && !face_allowed()) {
		static BOOL said;
		if (!said) {
			said = YES;
			say("no scan before the first passcode since the start (as iOS after a restart)");
		}
		return;
	}
	if (![ui_prefs() boolForKey:@"unlockEnabled"]) {
		static BOOL said;
		if (!said) {
			said = YES;
			say("Face ID for iPhone Unlock is off in Settings: no scan");
		}
		return;
	}
	int s = engine_connect();
	if (s < 0) {
		say("no face engine (%s)", SOCKET_PATH);
		return;
	}
	scan_fd = s;
	unsigned number = ++scan_number;
	lock_scanning();
	dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INTERACTIVE, 0), ^{
		char req[32], buf[96];
		int n = snprintf(req, sizeof(req), "SCAN %d\n", SCAN_MS);
		size_t got = 0;
		if (send(s, req, (size_t)n, 0) == n) {
			while (got < sizeof(buf) - 1) {
				ssize_t r = recv(s, buf + got, 1, 0);
				if (r <= 0 || buf[got] == '\n') {
					break;
				}
				got++;
			}
		}
		buf[got] = 0;
		close(s);
		NSString *answer = got ? [NSString stringWithUTF8String:buf] : nil;
		dispatch_async(dispatch_get_main_queue(), ^{
			finished(number, answer);
		});
	});
}

/* -[SBLockElementViewProvider init] (SpringBoard.framework): the island's padlocks, kept (weakly) */
static IMP o_island_init;

static id __attribute__((ns_returns_retained))
my_island_init(__attribute__((ns_consumed)) id self, SEL _cmd)
{
	void *raw = ((void *(*)(void *, SEL))o_island_init)((__bridge_retained void *)self, _cmd);
	id r = (__bridge_transfer id)raw;
	if (r) {
		if (!island_locks) {
			island_locks = [NSHashTable weakObjectsHashTable];
		}
		[island_locks addObject:r];
	}
	return r;
}

/* -[SBUIProudLockContainerViewController viewDidLoad] (SpringBoardUIServices) */
static IMP o_lock_load;

static void
my_lock_load(id self, SEL _cmd)
{
	((void (*)(id, SEL))o_lock_load)(self, _cmd);
	if (!locks) {
		locks = [NSHashTable weakObjectsHashTable];
	}
	[locks addObject:self];
}

/* -[SBUIPasscodeLockViewBase didMoveToWindow] (SpringBoardUIServices): the PIN pad's views counted (16.5: SpringBoard's
 * -isPasscodeLockVisible said NO with the pad up) */
static IMP o_pad_move;

static void
my_pad_move(id self, SEL _cmd)
{
	((void (*)(id, SEL))o_pad_move)(self, _cmd);
	static NSHashTable *shown;
	if (!shown) {
		shown = [NSHashTable weakObjectsHashTable];
	}
	UIWindow *w = [(UIView *)self window];
	if (w) {
		[shown addObject:self];
	} else {
		[shown removeObject:self];
	}
	pads_up = (int)shown.allObjects.count;
	if (w && find_passcode() && ep_is_locked()) {
		if (!pad_since) {
			say("PIN pad up: looking for the face");
		}
		pad_since = CFAbsoluteTimeGetCurrent();
		if (scan_fd < 0) {
			start_scan();
		}
	} else if (!w && pads_up == 0) {
		pad_since = 0;
	}
}

static BOOL sb_hooked;

static void
hook_springboard(void)
{
	Class island = objc_getClass("SBLockElementViewProvider"), lock = objc_getClass("SBUIProudLockContainerViewController");
	Class pad = objc_getClass("SBUIPasscodeLockViewBase");
	if (sb_hooked || island == Nil || lock == Nil || pad == Nil) {
		return;
	}
	sb_hooked = YES;
	int before = hooks_done;
	replace(island, "init", (IMP)my_island_init, &o_island_init);
	replace(lock, "viewDidLoad", (IMP)my_lock_load, &o_lock_load);
	replace(pad, "didMoveToWindow", (IMP)my_pad_move, &o_pad_move);
	say("%d of 3 hooked; asks %s when the screen comes on, locked, and while the PIN pad is up", hooks_done - before, SOCKET_PATH);
}

/* ============================================= Settings ================================================================== */
/*
 * Settings shows Face ID only when BiometricKit hands it a Face ID device (+[BKDevice deviceWithDescriptor:error:] for
 * descriptor type 2). This phone has none, so a STAND-IN takes its place: an NSProxy that passes as a BKDevicePearl and
 * answers what Settings and BiometricKitUI ask from faceunlockd. Its enrol operation (OIFaceEnrollOperation, a
 * BKEnrollPearlOperation made at run time) runs faceunlockd's ENROLL / ENROLL APPEND and feeds Apple's ring.
 * Anything not answered is logged ("pearl: NOT ANSWERED ...") and gets zero / nil.
 */

static void
set_unlock_enabled(BOOL on, const char *why)
{
	/* the three "Use Face ID For" switches together (the owner's rule, 16.5) */
	[ui_prefs() setBool:on forKey:@"purchasesEnabled"];
	[ui_prefs() setBool:on forKey:@"autofillEnabled"];
	[ui_prefs() setBool:on forKey:@"unlockEnabled"];
	[ui_prefs() synchronize];
	notify_post(UI_CHANGED);
	say("pane: iPhone Unlock %s (%s)", on ? "ON" : "OFF", why);
}

static id standin;

static NSString *
describe(id o)
{
	if (!o) {
		return @"nil";
	}
	NSString *d = [NSString stringWithFormat:@"%@: %@", NSStringFromClass([o class]), o];
	return d.length > 120 ? [[d substringToIndex:120] stringByAppendingString:@"..."] : d;
}

static id
the_identity(void)
{
	Class C = objc_getClass("BKIdentity");
	SEL make = sel_registerName("identity");
	id i = [C respondsToSelector:make] ? ((id (*)(id, SEL))objc_msgSend)(C, make) : [[C alloc] init];
	@try {
		[i setValue:[[NSUUID alloc] initWithUUIDString:IDENTITY_UUID] forKey:@"uuid"];
		[i setValue:@501 forKey:@"userID"];
		[i setValue:@1 forKey:@"type"];
		[i setValue:@"Face" forKey:@"name"];
		NSDate *when = [ui_prefs() objectForKey:@"enrolledAt"];
		[i setValue:[when isKindOfClass:NSDate.class] ? when : [NSDate date] forKey:@"creationTime"];
		[i setValue:standin forKey:@"device"];
	} @catch (NSException *e) {
		say("pearl: identity not filled: %s", e.reason.UTF8String ?: "?");
	}
	return i;
}

static id
configuration(void)
{
	Class C = objc_getClass("BKUserProtectedConfiguration");
	id c = [C instancesRespondToSelector:@selector(initWithDictionary:effective:)] ?
	    [(id<OIFaceRuntime>)[C alloc] initWithDictionary:@{} effective:NO] : [[C alloc] init];
	NSUserDefaults *d = ui_prefs();
	@try {
		[c setValue:@([d boolForKey:@"unlockEnabled"]) forKey:@"unlockEnabled"];
		[c setValue:@([d boolForKey:@"attentionDetectionEnabled"]) forKey:@"attentionDetectionEnabled"];
		[c setValue:@NO forKey:@"identificationEnabled"];       /* (lock screen only: the owner's choice, 11-18) */
		[c setValue:@NO forKey:@"loginEnabled"];
		[c setValue:@NO forKey:@"applePayEnabled"];
		[c setValue:@NO forKey:@"periocularFaceIDMatchEnabled"];
	} @catch (NSException *e) {
		say("pearl: configuration not filled: %s", e.reason.UTF8String ?: "?");
	}
	return c;
}

static void
keep_configuration(id c)
{
	NSUserDefaults *d = ui_prefs();
	@try {
		NSNumber *u = [c valueForKey:@"unlockEnabled"], *a = [c valueForKey:@"attentionDetectionEnabled"];
		if ([u isKindOfClass:NSNumber.class]) {
			[d setBool:u.boolValue forKey:@"unlockEnabled"];
		}
		if ([a isKindOfClass:NSNumber.class]) {
			[d setBool:a.boolValue forKey:@"attentionDetectionEnabled"];
		}
		say("pearl: configuration kept: unlock %d, attention %d", [d boolForKey:@"unlockEnabled"],
		    [d boolForKey:@"attentionDetectionEnabled"]);
	} @catch (NSException *e) {
		say("pearl: configuration not read: %s", e.reason.UTF8String ?: "?");
	}
	notify_post(UI_CHANGED);
}

/* BiometricKit's "...reply:" calls: the reply block is called by its own type signature, with success (YES, nil error),
 * on a background queue (a caller waiting on the main thread does not lock up) */
struct hk_block_desc {
	unsigned long reserved, size;
	void *rest[];
};
struct hk_block {
	void *isa;
	int flags, reserved;
	void *invoke;
	struct hk_block_desc *desc;
};

static const char *
block_signature(id block)
{
	struct hk_block *b = (__bridge struct hk_block *)block;
	if (!b || !(b->flags & (1 << 30))) {
		return NULL;
	}
	int i = (b->flags & (1 << 25)) ? 2 : 0;     /* copy / dispose helpers first */
	return (const char *)b->desc->rest[i];
}

static NSString *
block_args(id block)
{
	const char *sig = block_signature(block);
	NSMethodSignature *ms = nil;
	@try {
		ms = sig ? [NSMethodSignature signatureWithObjCTypes:sig] : nil;
	} @catch (NSException *e) {
		ms = nil;
	}
	if (!ms) {
		return nil;
	}
	NSMutableString *args = [NSMutableString string];
	for (NSUInteger i = 1; i < ms.numberOfArguments; i++) {
		const char *t = [ms getArgumentTypeAtIndex:i];
		[args appendFormat:@"%c", t[0] == '@' ? '@' : (t[0] == 'B' || t[0] == 'c') ? 'B' : '?'];
	}
	return args;
}

static void
reply_ok(id block, const char *what)
{
	if (!block) {
		return;
	}
	NSString *args = block_args(block);
	if (!args) {
		say("pearl: %s: reply block without a signature: NOT called", what);
		return;
	}
	id copy = [block copy];
	void *fn = ((__bridge struct hk_block *)copy)->invoke;
	dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{
		if (args.length == 0) {
			((void (*)(id))fn)(copy);
		} else if ([args isEqualToString:@"@"]) {
			((void (*)(id, id))fn)(copy, nil);
		} else if ([args isEqualToString:@"B"]) {
			((void (*)(id, BOOL))fn)(copy, YES);
		} else if ([args isEqualToString:@"B@"]) {
			((void (*)(id, BOOL, id))fn)(copy, YES, nil);
		} else if ([args isEqualToString:@"@B"]) {
			((void (*)(id, id, BOOL))fn)(copy, nil, YES);
		} else if ([args isEqualToString:@"@@"]) {
			((void (*)(id, id, id))fn)(copy, nil, nil);
		} else {
			say("pearl: %s: reply arguments \"%s\" not known: NOT called", what, args.UTF8String);
		}
	});
}

/* ---- the device ---- */

static Class
pearl_class(void)
{
	Class c = objc_getClass("BKDevicePearl");
	return c ? c : objc_getClass("BKDevice");
}

@interface OIFacePearlStandIn : NSProxy
@property (nonatomic, strong) id hkDescriptor;
@property (nonatomic, weak) id hkDelegate;
@property (nonatomic, strong) id hkQueue;
@end

static void reset_face(const char *why);

@implementation OIFacePearlStandIn

- (id)identitiesWithError:(NSError **)e { if (e) *e = nil; return engine_enrolled() ? @[ the_identity() ] : @[]; }
- (id)identitiesForUser:(unsigned int)u error:(NSError **)e { return [self identitiesWithError:e]; }
- (id)identityForUUID:(NSUUID *)uuid error:(NSError **)e
{
	if (e) *e = nil;
	return engine_enrolled() && [uuid.UUIDString isEqualToString:IDENTITY_UUID] ? the_identity() : nil;
}
- (id)maxIdentityCountWithError:(NSError **)e { if (e) *e = nil; return @1; }
- (id)freeIdentityCountForUser:(unsigned int)u error:(NSError **)e { if (e) *e = nil; return @(engine_enrolled() ? 0 : 1); }
- (BOOL)bioLockoutState:(long long *)st forUser:(unsigned int)u error:(NSError **)e { if (st) *st = 0; if (e) *e = nil; return YES; }
- (BOOL)extendedBioLockoutState:(long long *)st forUser:(unsigned int)u error:(NSError **)e { if (st) *st = 0; if (e) *e = nil; return YES; }
- (BOOL)biometryAvailability:(long long *)st forUser:(unsigned int)u error:(NSError **)e { if (st) *st = 0; if (e) *e = nil; return YES; }
- (BOOL)expressModeState:(long long *)st forUser:(unsigned int)u error:(NSError **)e { if (st) *st = 0; if (e) *e = nil; return YES; }
- (BOOL)deviceHardwareState:(unsigned long long *)st error:(NSError **)e { if (st) *st = 0; if (e) *e = nil; return YES; }
- (id)supportsPeriocularEnrollmentWithError:(NSError **)e { if (e) *e = nil; return @NO; }
- (id)protectedConfigurationForUser:(unsigned int)u error:(NSError **)e { if (e) *e = nil; return configuration(); }
- (id)effectiveProtectedConfigurationForUser:(unsigned int)u error:(NSError **)e { if (e) *e = nil; return configuration(); }
- (BOOL)setProtectedConfiguration:(id)c forUser:(unsigned int)u credentialSet:(id)cs error:(NSError **)e
{
	keep_configuration(c);
	if (e) *e = nil;
	return YES;
}
- (BOOL)removeIdentity:(id)i error:(NSError **)e
{
	reset_face("the face was removed");
	if (e) *e = nil;
	return YES;
}
- (BOOL)removeAllIdentitiesForUser:(unsigned int)u error:(NSError **)e { return [self removeIdentity:nil error:e]; }
- (void)setProtectedConfiguration:(id)c forUser:(unsigned int)u credentialSet:(id)cs reply:(id)r
{
	keep_configuration(c);
	reply_ok(r, "setProtectedConfiguration:forUser:credentialSet:reply:");
}
- (void)setProtectedConfiguration:(id)c forUser:(unsigned int)u credentialSet:(id)cs async:(BOOL)a reply:(id)r
{
	keep_configuration(c);
	reply_ok(r, "setProtectedConfiguration:forUser:credentialSet:async:reply:");
}
- (void)removeIdentity:(id)i reply:(id)r { [self removeIdentity:i error:NULL]; reply_ok(r, "removeIdentity:reply:"); }
- (void)removeIdentity:(id)i async:(BOOL)a reply:(id)r { [self removeIdentity:i error:NULL]; reply_ok(r, "removeIdentity:async:reply:"); }
- (void)removeAllIdentitiesForUser:(unsigned int)u reply:(id)r { [self removeIdentity:nil error:NULL]; reply_ok(r, "removeAllIdentitiesForUser:reply:"); }
- (void)removeAllIdentitiesForUser:(unsigned int)u async:(BOOL)a reply:(id)r
{
	[self removeIdentity:nil error:NULL];
	reply_ok(r, "removeAllIdentitiesForUser:async:reply:");
}
- (BOOL)updateIdentity:(id)i error:(NSError **)e { if (e) *e = nil; return YES; }
- (void)updateIdentity:(id)i reply:(id)r { reply_ok(r, "updateIdentity:reply:"); }
- (void)updateIdentity:(id)i async:(BOOL)a reply:(id)r { reply_ok(r, "updateIdentity:async:reply:"); }
- (id)createEnrollOperationWithError:(NSError **)e
{
	if (e) *e = nil;
	Class C = objc_getClass("OIFaceEnrollOperation");
	id op = C ? [(id<OIFaceRuntime>)[C alloc] initWithDevice:(id)self] : nil;
	say("pearl: createEnrollOperationWithError: -> %s", describe(op).UTF8String);
	return op;
}
- (id)descriptor { return self.hkDescriptor; }
- (void)setDescriptor:(id)d { self.hkDescriptor = d; }
- (id)delegate { return self.hkDelegate; }
- (void)setDelegate:(id)d { self.hkDelegate = d; }
- (id)queue { return self.hkQueue; }
- (void)setQueue:(id)q { self.hkQueue = q; }
- (id)dispatchQueue { return self.hkQueue; }
- (long long)pearlState { return 0; }

/* -- the rest: logged, zero / nil -- */
- (NSMethodSignature *)methodSignatureForSelector:(SEL)sel
{
	NSMethodSignature *s = [pearl_class() instanceMethodSignatureForSelector:sel];
	if (!s) {
		s = [NSObject instanceMethodSignatureForSelector:sel];
	}
	if (!s) {
		say("pearl: UNKNOWN selector %s (answered nil)", sel_getName(sel));
		s = [NSMethodSignature signatureWithObjCTypes:"@@:"];
	}
	return s;
}

- (void)forwardInvocation:(NSInvocation *)inv
{
	static NSMutableDictionary *seen;
	if (!seen) {
		seen = [NSMutableDictionary dictionary];
	}
	NSString *name = NSStringFromSelector(inv.selector);
	NSUInteger n = [seen[name] unsignedIntegerValue] + 1;
	seen[name] = @(n);
	NSMethodSignature *sig = inv.methodSignature;
	if (n <= 2) {
		say("pearl: NOT ANSWERED -%s returns %s", name.UTF8String, sig.methodReturnType);
	}
	NSUInteger len = sig.methodReturnLength;
	if (len) {
		void *zero = calloc(1, len);
		[inv setReturnValue:zero];
		free(zero);
	}
}

- (BOOL)respondsToSelector:(SEL)sel { return [pearl_class() instancesRespondToSelector:sel]; }
- (BOOL)isKindOfClass:(Class)c { return [pearl_class() isSubclassOfClass:c]; }
- (BOOL)isMemberOfClass:(Class)c { return c == pearl_class(); }
- (BOOL)conformsToProtocol:(Protocol *)p { return [pearl_class() conformsToProtocol:p]; }
- (NSString *)description { return @"<BKDevicePearl stand-in (hakios Face ID)>"; }

@end

static void
reset_face(const char *why)
{
	say("pearl: %s -> engine %s", why, engine_ask(@"RESET").UTF8String ?: "absent");
	enrolled_forget();
	[ui_prefs() removeObjectForKey:@"enrolledAt"];
	set_unlock_enabled(NO, why);
}

static BOOL
is_pearl_descriptor(id d)
{
	@try {
		return d != nil && [[d valueForKey:@"type"] integerValue] == 2;
	} @catch (NSException *e) {
		return NO;
	}
}

static void
once(const char *what)
{
	static NSMutableSet *said;
	if (!said) {
		said = [NSMutableSet set];
	}
	NSString *k = @(what);
	if (![said containsObject:k]) {
		[said addObject:k];
		say("pearl: %s", what);
	}
}

static NSArray *
with_pearl(NSArray *devices)
{
	if (devices != nil && ![devices isKindOfClass:NSArray.class]) {
		return devices;
	}
	for (id d in devices) {
		if (is_pearl_descriptor(d)) {
			return devices;
		}
	}
	Class D = objc_getClass("BKDeviceDescriptor");
	SEL s = sel_registerName("deviceDescriptorForType:");
	id p = [D respondsToSelector:s] ? ((id (*)(id, SEL, long long))objc_msgSend)(D, s, 2) : nil;
	return p ? [(devices ?: @[]) arrayByAddingObject:p] : devices;
}

/* -- BiometricKit's class methods -- */
static IMP o_avail_failure, o_avail, o_dev_desc;

static BOOL
my_pearl_available(id self, SEL _cmd, BOOL *failure)    /* +[BKDevicePearl deviceAvailableWithFailure:] */
{
	once("+[BKDevicePearl deviceAvailableWithFailure:] -> YES");
	if (failure) {
		*failure = NO;
	}
	return YES;
}

static id
my_devices_failure(id self, SEL _cmd, BOOL *failure)    /* +[BKDeviceManager availableDevicesWithFailure:] */
{
	once("+[BKDeviceManager availableDevicesWithFailure:] -> with the Face ID device");
	id r = with_pearl(((id (*)(id, SEL, BOOL *))o_avail_failure)(self, _cmd, failure));
	if (failure) {
		*failure = NO;
	}
	return r;
}

static id
my_devices(id self, SEL _cmd)                           /* +[BKDeviceManager availableDevices] */
{
	once("+[BKDeviceManager availableDevices] -> with the Face ID device");
	return with_pearl(((id (*)(id, SEL))o_avail)(self, _cmd));
}

static id
my_device_with(id self, SEL _cmd, id d, NSError *__autoreleasing *e)    /* +[BKDevice deviceWithDescriptor:error:] */
{
	/* MobileGestalt may now advertise Pearl even though the hardware device
	 * cannot enroll. Route its descriptor to the software engine directly. */
	if (is_pearl_descriptor(d) && standin) {
		if (e) {
			*e = nil;
		}
		[standin setHkDescriptor:d];
		once("+[BKDevice deviceWithDescriptor:error:] -> the stand-in Face ID device");
		return standin;
	}
	return ((id (*)(id, SEL, id, NSError *__autoreleasing *))o_dev_desc)(self, _cmd, d, e);
}

static BOOL my_yes(id self, SEL _cmd) { return YES; }
static BOOL my_no(id self, SEL _cmd) { return NO; }

static BOOL
my_pearl_avail_ui(id self, SEL _cmd)    /* +[BKUIPearlEnrollController isPearlAvailable] */
{
	once("+[BKUIPearlEnrollController isPearlAvailable] -> YES");
	return YES;
}

/* the classic Face ID enrolment screen (the circular viewfinder on the page) instead of the Dynamic Island one (its
 * viewfinder grows out of the island and half covers Cancel -- the owner, 11-20): BKUIPearlJindoEnrollViewController is a
 * subclass of the classic one with no initializer of its own (24A437 too), so the classic one is handed out */
static id __attribute__((ns_returns_retained))
my_jindo_alloc(id self, SEL _cmd)
{
	once("the classic enrolment screen instead of the island one");
	return [objc_getClass("BKUIPearlEnrollViewController") alloc];
}

static id __attribute__((ns_returns_retained))
my_jindo_alloc_zone(id self, SEL _cmd, struct _NSZone *z)
{
	return [objc_getClass("BKUIPearlEnrollViewController") allocWithZone:z];
}

/* -- BKUIFaceIDEnrollOperationsHandler: LocalAuthentication cannot make the enrolment's passcode context here
 * ("ACMContextCreate failed: -5": no SEP): a plain LAContext's DATA takes its place (it goes into the operation's
 * credentialSet, an NSData copy property). The passcode itself is asked by Apple's pane (libhakios-passcode). -- */
static IMP o_auth1, o_auth2;

static id
plain_auth_context(NSError *__autoreleasing *e, const char *where)
{
	id ctx = [[NSClassFromString(@"LAContext") alloc] init];
	SEL s = sel_registerName("externalizedContext");
	NSData *data = [ctx respondsToSelector:s] ? ((id (*)(id, SEL))objc_msgSend)(ctx, s) : nil;
	if (![data isKindOfClass:NSData.class]) {
		data = [NSData data];
	}
	say("pearl: %s: no SEP context (%s) -> a plain LAContext's data (%lu bytes)", where,
	    e && *e ? [(*e).localizedDescription UTF8String] : "no error", (unsigned long)data.length);
	if (e) {
		*e = nil;
	}
	return data;
}

static id
my_auth1(id self, SEL _cmd, NSError *__autoreleasing *e)
{
	id r = ((id (*)(id, SEL, NSError *__autoreleasing *))o_auth1)(self, _cmd, e);
	return r ?: plain_auth_context(e, "getAuthContextForCredentialError:");
}

static id
my_auth2(id self, SEL _cmd, NSError *__autoreleasing *e, id __autoreleasing *ac)
{
	id r = ((id (*)(id, SEL, NSError *__autoreleasing *, id __autoreleasing *))o_auth2)(self, _cmd, e, ac);
	if (!r) {
		r = plain_auth_context(e, "getAuthContextForCredentialError:authContext:");
		if (ac) {
			*ac = r;
		}
	}
	return r;
}

/* -- BKUIPearlAudioSession: Apple's enrolment chime made AVFAudio abort Settings on 16.5 (channel count): skipped, its
 * completion still said; the haptics stay -- */
static void
my_audio1(id self, SEL _cmd, id buffer, id completion)
{
	once("enrolment sound skipped (AVFAudio channel count)");
	reply_ok(completion, "BKUIPearlAudioSession scheduleBuffer:completionHandler:");
}

static void
my_audio2(id self, SEL _cmd, id buffer, id when, unsigned long long options, id completion)
{
	reply_ok(completion, "BKUIPearlAudioSession scheduleBuffer:atTime:options:completionHandler:");
}

static void my_nothing(id self, SEL _cmd) { }

/* -- the scan screen LIGHT (the owner's wish, 11-20): white background, black text, black pills -- */
static BOOL
near_white(CGColorRef c)
{
	if (!c) {
		return NO;
	}
	UIColor *u = [UIColor colorWithCGColor:c];
	CGFloat r = 0, g = 0, b = 0, a = 0, w = 0;
	if ([u getRed:&r green:&g blue:&b alpha:&a]) {
		return a > 0.05 && r > 0.8 && g > 0.8 && b > 0.8;
	}
	if ([u getWhite:&w alpha:&a]) {
		return a > 0.05 && w > 0.8;
	}
	return NO;
}

static void
recolor_layer(CALayer *l)
{
	CGColorRef black = [UIColor blackColor].CGColor;
	if (near_white(l.backgroundColor)) {
		l.backgroundColor = black;
	}
	if ([l isKindOfClass:CAShapeLayer.class]) {
		CAShapeLayer *sh = (CAShapeLayer *)l;
		if (near_white(sh.fillColor)) {
			sh.fillColor = black;
		}
		if (near_white(sh.strokeColor)) {
			sh.strokeColor = black;
		}
	}
	for (CALayer *sub in l.sublayers) {
		recolor_layer(sub);
	}
}

static void
recolor_view(UIView *v)
{
	if (near_white(v.backgroundColor.CGColor)) {
		v.backgroundColor = [UIColor blackColor];
	}
	recolor_layer(v.layer);
}

/* -- the smiley in the circle (the owner's, tuned against reference/smiley.png on 16.5): still, grey, in the middle of the
 * ring (BKUIPearlPillContainerView, at its enrollViewCenter), only while the camera picture is not there (state 0..2) -- */
static int screen_state;
static NSHashTable *rings;
static const NSInteger kGlyphTag = 0xFACE1D;

static UIBezierPath *
circle_path(CGFloat r)
{
	return [UIBezierPath bezierPathWithOvalInRect:CGRectMake(-r, -r, 2 * r, 2 * r)];
}

static UIBezierPath *
features_path(CGFloat r, CGFloat nose_dy, CGFloat smile_dy)
{
	UIBezierPath *p = [UIBezierPath bezierPath];
	{
		const CGFloat x = 0.04 * r, bottom = 0.15 * r + nose_dy, rho = 0.12 * r;
		[p moveToPoint:CGPointMake(x, -0.30 * r + nose_dy)];
		[p addLineToPoint:CGPointMake(x, bottom - rho)];
		[p addArcWithCenter:CGPointMake(x - rho, bottom - rho) radius:rho startAngle:0 endAngle:M_PI_2 clockwise:YES];
		[p addLineToPoint:CGPointMake(-0.12 * r, bottom)];
	}
	[p moveToPoint:CGPointMake(-0.28 * r, 0.39 * r + smile_dy)];
	[p addQuadCurveToPoint:CGPointMake(0.28 * r, 0.39 * r + smile_dy) controlPoint:CGPointMake(0.0, 0.57 * r + smile_dy)];
	return p;
}

static UIBezierPath *
eyes_path(CGFloat r)
{
	UIBezierPath *p = [UIBezierPath bezierPath];
	[p moveToPoint:CGPointMake(-0.38 * r, -0.30 * r)];
	[p addLineToPoint:CGPointMake(-0.38 * r, -0.14 * r)];
	[p moveToPoint:CGPointMake(0.38 * r, -0.30 * r)];
	[p addLineToPoint:CGPointMake(0.38 * r, -0.14 * r)];
	return p;
}

static CAShapeLayer *
face_layer(void)
{
	CAShapeLayer *sh = [CAShapeLayer layer];
	sh.fillColor = UIColor.clearColor.CGColor;
	sh.lineCap = kCALineCapRound;
	sh.lineJoin = kCALineJoinRound;
	return sh;
}

static void
place_glyph(UIView *ring)
{
	UIView *g = [ring viewWithTag:kGlyphTag];
	if (!g) {
		g = [[UIView alloc] init];
		g.tag = kGlyphTag;
		g.userInteractionEnabled = NO;
		g.backgroundColor = UIColor.clearColor;
		[g.layer addSublayer:face_layer()];   /* circle */
		[g.layer addSublayer:face_layer()];   /* nose, smile */
		[g.layer addSublayer:face_layer()];   /* eyes */
		[ring addSubview:g];
	}
	CGPoint c = CGPointMake(CGRectGetMidX(ring.bounds), CGRectGetMidY(ring.bounds));
	CGFloat radius = MIN(ring.bounds.size.width, ring.bounds.size.height) / 2;
	@try {
		CGPoint ec = [[(NSObject *)ring valueForKey:@"enrollViewCenter"] CGPointValue];
		if (ec.x > 0 && ec.y > 0) {
			c = ec;
		}
		CGFloat r = [[(NSObject *)ring valueForKey:@"radius"] doubleValue];
		if (r > 10) {
			radius = r;
		}
	} @catch (NSException *e) {
	}
	CGFloat fr = radius * 0.26;
	CGFloat pad = 6;
	g.frame = CGRectMake(c.x - fr - pad, c.y - fr - pad, 2 * fr + 2 * pad, 2 * fr + 2 * pad);
	CGFloat px = 1.0 / (ring.window.screen.scale > 0 ? ring.window.screen.scale : [UIScreen mainScreen].scale);
	CGFloat width = MAX(1.0, radius * 0.0242);
	CGColorRef grey = [UIColor colorWithWhite:0 alpha:0.34].CGColor;
	CGAffineTransform move = CGAffineTransformMakeTranslation(fr + pad, fr + pad);
	NSArray *layers = g.layer.sublayers;
	if (layers.count < 3) {
		return;
	}
	CAShapeLayer *circle = layers[0], *features = layers[1], *eyes = layers[2];
	UIBezierPath *cp = circle_path(fr), *fp = features_path(fr, 1 * px, 6 * px), *ep = eyes_path(fr);
	[cp applyTransform:move];
	[fp applyTransform:move];
	[ep applyTransform:move];
	circle.frame = features.frame = eyes.frame = g.bounds;
	circle.path = cp.CGPath;
	features.path = fp.CGPath;
	eyes.path = ep.CGPath;
	circle.lineWidth = width * 1.05;
	features.lineWidth = width;
	eyes.lineWidth = width * 1.21;
	circle.strokeColor = features.strokeColor = eyes.strokeColor = grey;
	g.hidden = screen_state > 2;
	[ring bringSubviewToFront:g];
}

static void
glyphs_update(void)
{
	for (UIView *r in rings.allObjects) {
		place_glyph(r);
	}
}

static IMP o_ring_layout, o_pill_layout, o_pill_state, o_enroll_bg, o_instr_dark, o_vc_state, o_vc_left, o_vc_setdark,
    o_vc_forcedark, o_vc_layout;

static void
my_ring_layout(id self, SEL _cmd)       /* -[BKUIPearlPillContainerView layoutSubviews] */
{
	((void (*)(id, SEL))o_ring_layout)(self, _cmd);
	recolor_view((UIView *)self);
	if (!rings) {
		rings = [NSHashTable weakObjectsHashTable];
	}
	[rings addObject:self];
	place_glyph((UIView *)self);
}

static void
my_pill_layout(id self, SEL _cmd)       /* -[BKUIPearlPillView layoutSubviews] */
{
	((void (*)(id, SEL))o_pill_layout)(self, _cmd);
	recolor_view((UIView *)self);
}

static void
my_pill_state(id self, SEL _cmd, long long st, BOOL a)  /* -[BKUIPearlPillView setState:animated:] */
{
	((void (*)(id, SEL, long long, BOOL))o_pill_state)(self, _cmd, st, a);
	recolor_view((UIView *)self);
}

static void
my_enroll_bg(id self, SEL _cmd, UIColor *c)     /* -[BKUIPearlEnrollView setBackgroundColor:] */
{
	((void (*)(id, SEL, id))o_enroll_bg)(self, _cmd, [UIColor whiteColor]);
}

static void
my_instr_dark(id self, SEL _cmd, BOOL d)        /* -[BKUIPearlInstructionView setDarkMode:] */
{
	((void (*)(id, SEL, BOOL))o_instr_dark)(self, _cmd, NO);
}

/* -[BKUIPearlEnrollViewController _setState:animated:completion:] (the state's type read at run time: int or long long;
 * only its low 32 bits are used) */
static void
my_vc_state(id self, SEL _cmd, long long st, BOOL a, id completion)
{
	((void (*)(id, SEL, long long, BOOL, id))o_vc_state)(self, _cmd, st, a, completion);
	screen_state = (int)st;
	glyphs_update();
	/* (Done follows the state too: Apple may set its Cancel only once, before the scan) */
	SEL left = sel_registerName("_updateLeftBarButtonItem");
	if ([self respondsToSelector:left]) {
		((void (*)(id, SEL))objc_msgSend)(self, left);
	}
}

static void
my_face_done(UIViewController *controller, SEL _cmd, id sender)
{
	if (controller.presentingViewController) {
		[controller dismissViewControllerAnimated:YES completion:nil];
	} else {
		[controller.navigationController popViewControllerAnimated:YES];
	}
}

/* a "Done" at the top right next to Apple's "Cancel" (its escape hatch) on the scan page, doing the same: the owner's way to
 * finish (11-20) */
static void
my_vc_left(id self, SEL _cmd)
{
	((void (*)(id, SEL))o_vc_left)(self, _cmd);
	UIViewController *vc = (UIViewController *)self;
	NSMutableArray *items = [NSMutableArray arrayWithObject:vc.navigationItem];
	for (UIViewController *p = vc.parentViewController; p; p = p.parentViewController) {
		[items addObject:p.navigationItem];
	}
	for (UINavigationItem *ni in items) {
		if (!ni.leftBarButtonItem || screen_state < 3) {
			if (screen_state < 3 && ni.rightBarButtonItem.tag == kGlyphTag) {
				ni.rightBarButtonItem = nil;
			}
			continue;
		}
		if (ni.rightBarButtonItem.tag != kGlyphTag) {
			// Use the actual Cancel action installed by this version of BiometricKitUI.
			// The older escapeHatchButtonPressed selector is not present on all versions.
			UIBarButtonItem *cancel = ni.leftBarButtonItem;
			SEL action = cancel.action;
			id target = cancel.target;
			if (!action) {
				action = sel_registerName("oneios_faceDone:");
				class_addMethod([self class], action, (IMP)my_face_done, "v@:@");
				target = self;
			}
			UIBarButtonItem *done = [[UIBarButtonItem alloc] initWithTitle:@"Done" style:UIBarButtonItemStyleDone
			    target:target action:action];
			done.tag = kGlyphTag;
			ni.rightBarButtonItem = done;
			say("pane: Done added next to Cancel");
		}
	}
}

static void
my_vc_setdark(id self, SEL _cmd, BOOL d)        /* -setDarkBackground: */
{
	((void (*)(id, SEL, BOOL))o_vc_setdark)(self, _cmd, NO);
}

static void
light(UIViewController *vc)
{
	vc.overrideUserInterfaceStyle = UIUserInterfaceStyleLight;
	if (vc.viewIfLoaded) {
		vc.view.backgroundColor = [UIColor whiteColor];
	}
}

static void
my_vc_forcedark(id self, SEL _cmd, BOOL d, BOOL a)      /* -forceDarkBackground:animated: */
{
	((void (*)(id, SEL, BOOL, BOOL))o_vc_forcedark)(self, _cmd, NO, a);
	light((UIViewController *)self);
}

static void
my_vc_layout(id self, SEL _cmd)                 /* -viewDidLayoutSubviews */
{
	((void (*)(id, SEL))o_vc_layout)(self, _cmd);
	light((UIViewController *)self);
}

/* -- Apple's pane (iOS 27: PABSBiometricController / PABSPearlPasscodeController, PasscodeAndBiometricsSettings):
 * its own list of faces (-storedBiometricTemplates, filled by -fetchBiometricTemplateUUIDsWithCompletion: from the
 * Secure Enclave: none here) answered from faceunlockd; the "Use Face ID For" switches kept in UI_PREFS -- */
static NSArray *
templates(void)
{
	return engine_enrolled() ? @[ [[NSUUID alloc] initWithUUIDString:IDENTITY_UUID] ] : @[];
}

static void
reload_pane(id controller)
{
	dispatch_async(dispatch_get_main_queue(), ^{
		if ([controller respondsToSelector:@selector(reloadSpecifiers)]) {
			[controller performSelector:@selector(reloadSpecifiers)];
		}
	});
}

static IMP o_stored, o_fetch, o_unlock_get, o_purch_get, o_purch_set, o_fill_get, o_fill_set, o_unlock_set, o_unlock_set_pearl,
    o_enroll_avail, o_enrolled, o_delete_all, o_delete_check;

static id
my_stored(id self, SEL _cmd)
{
	return templates();
}

static void
my_fetch(id self, SEL _cmd, id block)           /* -fetchBiometricTemplateUUIDsWithCompletion: */
{
	if (!block) {
		return;
	}
	NSString *args = block_args(block);
	NSArray *list = templates();
	say("pane: fetchBiometricTemplateUUIDsWithCompletion: -> %lu template(s) (block \"%s\")", (unsigned long)list.count,
	    args.UTF8String ?: "?");
	id copy = [block copy];
	void *fn = ((__bridge struct hk_block *)copy)->invoke;
	dispatch_async(dispatch_get_main_queue(), ^{
		if ([args isEqualToString:@"@"]) {
			((void (*)(id, id))fn)(copy, list);
		} else if ([args isEqualToString:@"@@"]) {
			((void (*)(id, id, id))fn)(copy, list, nil);
		} else if ([args isEqualToString:@"B@"]) {
			((void (*)(id, BOOL, id))fn)(copy, YES, list);
		} else if (args && args.length == 0) {
			((void (*)(id))fn)(copy);
		} else {
			say("pane: fetch block arguments \"%s\" not known: NOT called", args.UTF8String ?: "?");
		}
	});
}

static id
my_unlock_get(id self, SEL _cmd, id specifier)  /* -isTouchIDUnlockEnabled: */
{
	return @([ui_prefs() boolForKey:@"unlockEnabled"]);
}

static id
my_purch_get(id self, SEL _cmd, id specifier)
{
	return @([ui_prefs() boolForKey:@"purchasesEnabled"]);
}

static void
my_purch_set(id self, SEL _cmd, id value, id specifier)
{
	[ui_prefs() setBool:[value boolValue] forKey:@"purchasesEnabled"];
	say("pane: iTunes & App Store switched %s (a switch only: no Face ID in apps)", [value boolValue] ? "ON" : "OFF");
	reload_pane(self);
}

static id
my_fill_get(id self, SEL _cmd, id specifier)
{
	return @([ui_prefs() boolForKey:@"autofillEnabled"]);
}

static void
my_fill_set(id self, SEL _cmd, id value, id specifier)
{
	[ui_prefs() setBool:[value boolValue] forKey:@"autofillEnabled"];
	say("pane: Password AutoFill switched %s (a switch only)", [value boolValue] ? "ON" : "OFF");
	reload_pane(self);
}

static void
my_unlock_set(id self, SEL _cmd, id value, id specifier)        /* -setBiometricUnlockEnabled:specifier: */
{
	BOOL on = [value boolValue];
	say("pane: iPhone Unlock switched %s", on ? "ON" : "OFF");
	[ui_prefs() setBool:on forKey:@"unlockEnabled"];
	[ui_prefs() synchronize];
	notify_post(UI_CHANGED);
	reload_pane(self);
}

static BOOL
my_enroll_avail(id self, SEL _cmd)
{
	once("-[PABSPearlPasscodeController isEnrollmentAvailable] -> YES");
	return YES;
}

static BOOL
my_enrolled(id self, SEL _cmd)
{
	return engine_enrolled();
}

static void
my_delete_all(id self, SEL _cmd)        /* -[PABSPearlPasscodeController deleteAllIdentities]: Reset Face ID */
{
	reset_face("Reset Face ID");
	reload_pane(self);
}

static void
my_delete_check(id self, SEL _cmd, id specifier)
{
	say("pane: Reset Face ID pressed (%lu template(s))", (unsigned long)templates().count);
	((void (*)(id, SEL, id))o_delete_check)(self, _cmd, specifier);
}

/* ---- the enrol operation: OIFaceEnrollOperation, a BKEnrollPearlOperation made at run time ---- */

static const void *k_socket = &k_socket, *k_pass = &k_pass;

static int
op_socket(id op)
{
	NSNumber *n = objc_getAssociatedObject(op, k_socket);
	return n ? n.intValue : -1;
}

static void
op_set_socket(id op, int s)
{
	objc_setAssociatedObject(op, k_socket, @(s), OBJC_ASSOCIATION_RETAIN);
}

static id
op_get(id op, const char *name)
{
	SEL s = sel_registerName(name);
	return [op respondsToSelector:s] ? ((id (*)(id, SEL))objc_msgSend)(op, s) : nil;
}

static void
op_tell(id me, SEL sel, id arg)
{
	id d = op_get(me, "delegate");
	dispatch_queue_t q = (dispatch_queue_t)op_get(me, "queue") ?: dispatch_get_main_queue();
	if (!d) {
		return;         /* (Apple's screen is done with this operation) */
	}
	if (![d respondsToSelector:sel]) {
		say("pearl: enrol delegate %s does not take %s", describe(d).UTF8String, sel_getName(sel));
		return;
	}
	dispatch_async(q, ^{
		((void (*)(id, SEL, id, id))objc_msgSend)(d, sel, me, arg);
	});
}

static void
op_tell_number(id me, SEL sel, long long why)
{
	id d = op_get(me, "delegate");
	dispatch_queue_t q = (dispatch_queue_t)op_get(me, "queue") ?: dispatch_get_main_queue();
	if (![d respondsToSelector:sel]) {
		return;
	}
	dispatch_async(q, ^{
		((void (*)(id, SEL, id, long long))objc_msgSend)(d, sel, me, why);
	});
}

/*
 * The end of an enrolment. iOS 27's BKUIFaceIDEnrollOperationsHandler takes -enrollOperation:finishedWithEnrollResult:
 * (24A437 @0x255b3e2f0: the result's enrolledIdentity, then its delegate's -enrollOperation:finishedWithIdentity:
 * animateImmediately:); 16.5's -enrollOperation:finishedWithIdentity: is said where a delegate still takes it.
 */
static void
op_finish(id me)
{
	id i = the_identity();
	id d = op_get(me, "delegate");
	say("pearl: enrolment finished: %s", describe(i).UTF8String);
	SEL with_result = sel_registerName("enrollOperation:finishedWithEnrollResult:");
	Class R = objc_getClass("BKEnrollPearlResultInfo") ?: objc_getClass("BKEnrollResultInfo");
	if ([d respondsToSelector:with_result] && R) {
		id result = [[R alloc] init];
		@try {
			[result setValue:i forKey:@"enrolledIdentity"];
		} @catch (NSException *e) {
			say("pearl: enrol result not filled: %s", e.reason.UTF8String ?: "?");
		}
		op_tell(me, with_result, result);
	} else {
		op_tell(me, sel_registerName("enrollOperation:finishedWithIdentity:"), i);
	}
	op_tell_number(me, sel_registerName("operation:finishedWithReason:"), 0);
}

static void
op_run_pass(id me)
{
	int pass = [objc_getAssociatedObject(me, k_pass) intValue] + 1;
	objc_setAssociatedObject(me, k_pass, @(pass), OBJC_ASSOCIATION_RETAIN);
	enrolled_forget();
	(void)engine_enrolled();        /* (asked now, while the engine is free; the pane gets this answer during the scan) */
	int s = engine_connect();
	if (s < 0) {
		say("pearl: enrol pass %d: no face engine", pass);
		op_tell_number(me, sel_registerName("enrollOperation:failedWithReason:"), 1);
		return;
	}
	op_set_socket(me, s);
	enrolling++;
	const char *req = pass == 1 ? "ENROLL FACES\n" : "ENROLL APPEND FACES\n";
	send(s, req, strlen(req), 0);
	say("pearl: enrol pass %d started (%s)", pass, pass == 1 ? "ENROLL" : "ENROLL APPEND");
	dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{
		NSString *line;
		BOOL done = NO;
		int grid[3][3] = { { 0 } };
		while ((line = engine_line(s))) {
			unsigned long k = 0, of = 0;
			int found = 0;
			double yaw = 0, pitch = 0, roll = 0, width = 0;
			if (sscanf(line.UTF8String, "FACE %d %lf %lf %lf %lf", &found, &yaw, &pitch, &roll, &width) == 5) {
				/* Apple's "position your face within the frame" waits for these: BKFaceDetectStateInfo, the head's
				 * angles in degrees, the distance guessed from the face's width (about 30 cm at 45 %) */
				Class F = objc_getClass("BKFaceDetectStateInfo");
				id info = [F instancesRespondToSelector:@selector(initWithPresenceState:)] ?
				    [(id<OIFaceRuntime>)[F alloc] initWithPresenceState:found != 0] : [[F alloc] init];
				@try {
					[info setValue:@(found != 0) forKey:@"faceDetected"];
					if (found) {
						[info setValue:@(yaw * 180 / M_PI) forKey:@"yaw"];
						/* (16.5: Vision's pitch is + for looking down; Apple's coaching wants the other sign) */
						[info setValue:@(-pitch * 180 / M_PI) forKey:@"pitch"];
						[info setValue:@(roll * 180 / M_PI) forKey:@"roll"];
						[info setValue:@(width > 0 ? 300.0 * 0.45 / width : 0) forKey:@"distance"];
						[info setValue:@(width > 0.75) forKey:@"tooCloseToCamera"];
						[info setValue:@(width > 0 && width < 0.2) forKey:@"tooFarFromCamera"];
					}
				} @catch (NSException *e) {
					say("pearl: face info not filled: %s", e.reason.UTF8String ?: "?");
				}
				if (info) {
					op_tell(me, sel_registerName("operation:faceDetectStateChanged:"), info);
				}
			} else if (sscanf(line.UTF8String, "PROGRESS %lu %lu %lf %lf", &k, &of, &yaw, &pitch) >= 2 && of) {
				long long pc = (long long)(k * 100 / of);
				Class P = objc_getClass("BKEnrollPearlProgressInfo");
				id info = [P instancesRespondToSelector:@selector(initWithPercents:)] ? [(id<OIFaceRuntime>)[P alloc]
				    initWithPercents:pc] : nil;
				/* the pose grid Apple's handler checks (-_validateEnrolledPoses:, 24A437 @0x255b3e9f4 as on 16.5:
				 * exactly 3 rows of 3, else the scan ends): rows = head up / level / down, columns = turned left /
				 * straight / right; a done cell is 3 (-operation:faceDetectStateChanged: @0x255b3db78: centerBinComplete
				 * = poseStatus[8] == 3). (27) A cell taken already: the next free one, the centre first (the legacy
				 * detector gives no head angles) */
				int row = pitch < -0.12 ? 0 : pitch > 0.12 ? 2 : 1, col = yaw < -0.12 ? 0 : yaw > 0.12 ? 2 : 1;
				if (grid[row][col] == 3) {
					static const int order[9][2] = { { 1, 1 }, { 0, 1 }, { 1, 2 }, { 2, 1 }, { 1, 0 }, { 0, 0 }, { 0, 2 },
					    { 2, 2 }, { 2, 0 } };
					for (int o = 0; o < 9; o++) {
						if (grid[order[o][0]][order[o][1]] != 3) {
							row = order[o][0];
							col = order[o][1];
							break;
						}
					}
				}
				grid[row][col] = 3;
				if (k >= of) {
					for (int r = 0; r < 3; r++) {
						for (int c = 0; c < 3; c++) {
							grid[r][c] = 3;
						}
					}
				}
				NSMutableArray *rows = [NSMutableArray array];
				for (int r = 0; r < 3; r++) {
					[rows addObject:@[ @(grid[r][0]), @(grid[r][1]), @(grid[r][2]) ]];
				}
				@try {
					[info setValue:rows forKey:@"enrolledPoses"];
				} @catch (NSException *e) {
					say("pearl: poses not set: %s", e.reason.UTF8String ?: "?");
				}
				say("pearl: enrol pass %d: %lld %%, pose row %d col %d", pass, pc, row, col);
				if (info) {
					op_tell(me, sel_registerName("enrollOperation:progressedWithInfo:"), info);
				}
				op_tell_number(me, sel_registerName("enrollOperation:percentCompleted:"), pc);
			} else if ([line hasPrefix:@"ENROLLED"]) {
				done = YES;
				break;
			} else {
				say("pearl: enrol pass %d: %s", pass, line.UTF8String);
				break;
			}
		}
		close(s);
		dispatch_async(dispatch_get_main_queue(), ^{
			op_set_socket(me, -1);
			enrolling--;
			enrolled_forget();
			if (!done) {
				op_tell_number(me, sel_registerName("enrollOperation:failedWithReason:"), 1);
				return;
			}
			say("pearl: enrol pass %d complete", pass);
			[ui_prefs() setObject:[NSDate date] forKey:@"enrolledAt"];
			set_unlock_enabled(YES, "a face was added");
			if (pass >= 2) {
				op_finish(me);
			}
		});
	});
}

static BOOL
op_start(id self, SEL _cmd, NSError *__autoreleasing *e)
{
	id type = nil;
	@try {
		type = [self valueForKey:@"enrollmentType"];
	} @catch (NSException *x) {
	}
	say("pearl: -startWithError: (enrolment type %lld)", [type longLongValue]);
	if (e) {
		*e = nil;
	}
	op_set_socket(self, -1);
	objc_setAssociatedObject(self, k_pass, @0, OBJC_ASSOCIATION_RETAIN);
	op_run_pass(self);
	return YES;
}

static void
op_start_reply(id self, SEL _cmd, id reply)
{
	say("pearl: -startWithReply: starting the software enrollment");
	(void)op_start(self, _cmd, NULL);
	reply_ok(reply, "startWithReply:");
}

static BOOL
op_suspend(id self, SEL _cmd, NSError *__autoreleasing *e)
{
	say("pearl: -suspendWithError:");
	if (e) {
		*e = nil;
	}
	return YES;
}

static BOOL
op_resume(id self, SEL _cmd, NSError *__autoreleasing *e)
{
	say("pearl: -resumeWithError: -> the second scan");
	if (e) {
		*e = nil;
	}
	if (op_socket(self) < 0) {
		op_run_pass(self);
	}
	return YES;
}

static BOOL
op_complete(id self, SEL _cmd, NSError *__autoreleasing *e)
{
	say("pearl: -completeWithError:");
	if (e) {
		*e = nil;
	}
	op_finish(self);
	return YES;
}

static void
op_cancel(id self, SEL _cmd)
{
	say("pearl: -cancel");
	int s = op_socket(self);
	if (s >= 0) {
		shutdown(s, SHUT_RDWR);
	}
}

static BOOL
make_enroll_class(Class base)
{
	if (objc_getClass("OIFaceEnrollOperation")) {
		return YES;
	}
	Class c = objc_allocateClassPair(base, "OIFaceEnrollOperation", 0);
	if (c == Nil) {
		return NO;
	}
	struct { const char *sel; IMP imp; } m[] = {
		{ "startWithError:", (IMP)op_start }, { "startWithReply:", (IMP)op_start_reply },
		{ "suspendWithError:", (IMP)op_suspend }, { "resumeWithError:", (IMP)op_resume },
		{ "completeWithError:", (IMP)op_complete }, { "cancel", (IMP)op_cancel },
	};
	int added = 0;
	for (size_t i = 0; i < sizeof(m) / sizeof(m[0]); i++) {
		Method sup = class_getInstanceMethod(base, sel_registerName(m[i].sel));
		if (sup == NULL) {
			say("NOT FOUND: -[%s %s]: the enrol operation goes without it", class_getName(base), m[i].sel);
			continue;
		}
		added += class_addMethod(c, sel_registerName(m[i].sel), m[i].imp, method_getTypeEncoding(sup));
	}
	objc_registerClassPair(c);
	say("the enrol operation OIFaceEnrollOperation (a %s): %d of 6 methods", class_getName(base), added);
	return YES;
}

/* ---- Settings' hooks, put in when their classes are there (the pane's frameworks come late) ---- */

static BOOL done_bk, done_bkui, done_pabs;

static void
hook_settings(void)
{
	Class pearl = objc_getClass("BKDevicePearl"), manager = objc_getClass("BKDeviceManager"), device = objc_getClass("BKDevice");
	Class op = objc_getClass("BKEnrollPearlOperation");
	if (!done_bk && pearl && manager && device && op) {
		done_bk = YES;
		int before = hooks_done;
		make_enroll_class(op);
		replace_class(pearl, "deviceAvailableWithFailure:", (IMP)my_pearl_available, NULL);
		replace_class(manager, "availableDevicesWithFailure:", (IMP)my_devices_failure, &o_avail_failure);
		replace_class(manager, "availableDevices", (IMP)my_devices, &o_avail);
		replace_class(device, "deviceWithDescriptor:error:", (IMP)my_device_with, &o_dev_desc);
		say("BiometricKit: %d of 4 hooked", hooks_done - before);
	}
	Class ec = objc_getClass("BKUIPearlEnrollController"), handler = objc_getClass("BKUIFaceIDEnrollOperationsHandler");
	Class vc = objc_getClass("BKUIPearlEnrollViewController");
	if (!done_bkui && ec && handler && vc) {
		done_bkui = YES;
		int before = hooks_done;
		replace_class(ec, "isPearlAvailable", (IMP)my_pearl_avail_ui, NULL);
		replace_class(ec, "isPearlInterlocked", (IMP)my_no, NULL);
		Class jindo = objc_getClass("BKUIPearlJindoEnrollViewController");
		if (jindo) {
			replace_class(jindo, "alloc", (IMP)my_jindo_alloc, NULL);
			replace_class(jindo, "allocWithZone:", (IMP)my_jindo_alloc_zone, NULL);
		}
		replace(handler, "getAuthContextForCredentialError:", (IMP)my_auth1, &o_auth1);
		replace(handler, "getAuthContextForCredentialError:authContext:", (IMP)my_auth2, &o_auth2);
		Class audio = objc_getClass("BKUIPearlAudioSession");
		replace(audio, "scheduleBuffer:completionHandler:", (IMP)my_audio1, NULL);
		replace(audio, "scheduleBuffer:atTime:options:completionHandler:", (IMP)my_audio2, NULL);
		replace(audio, "play", (IMP)my_nothing, NULL);
		replace(objc_getClass("BKUIPearlPillContainerView"), "layoutSubviews", (IMP)my_ring_layout, &o_ring_layout);
		replace(objc_getClass("BKUIPearlPillView"), "layoutSubviews", (IMP)my_pill_layout, &o_pill_layout);
		replace(objc_getClass("BKUIPearlPillView"), "setState:animated:", (IMP)my_pill_state, &o_pill_state);
		replace(objc_getClass("BKUIPearlEnrollView"), "setBackgroundColor:", (IMP)my_enroll_bg, &o_enroll_bg);
		replace(objc_getClass("BKUIPearlInstructionView"), "setDarkMode:", (IMP)my_instr_dark, &o_instr_dark);
		replace(objc_getClass("BKUIPearlInstructionView"), "darkMode", (IMP)my_no, NULL);
		replace(vc, "_setState:animated:completion:", (IMP)my_vc_state, &o_vc_state);
		replace(vc, "_updateLeftBarButtonItem", (IMP)my_vc_left, &o_vc_left);
		replace(vc, "darkBackground", (IMP)my_no, NULL);
		replace(vc, "setDarkBackground:", (IMP)my_vc_setdark, &o_vc_setdark);
		replace(vc, "forceDarkBackground:animated:", (IMP)my_vc_forcedark, &o_vc_forcedark);
		replace(vc, "viewDidLayoutSubviews", (IMP)my_vc_layout, &o_vc_layout);
		say("BiometricKitUI: %d of %d hooked", hooks_done - before, jindo ? 21 : 19);
	}
	Class bio = objc_getClass("PABSBiometricController"), pp = objc_getClass("PABSPearlPasscodeController");
	if (!done_pabs && bio && pp) {
		done_pabs = YES;
		int before = hooks_done;
		replace(bio, "storedBiometricTemplates", (IMP)my_stored, &o_stored);
		replace(bio, "fetchBiometricTemplateUUIDsWithCompletion:", (IMP)my_fetch, &o_fetch);
		replace(bio, "isTouchIDUnlockEnabled:", (IMP)my_unlock_get, &o_unlock_get);
		replace(bio, "isTouchIDForPurchasesEnabled:", (IMP)my_purch_get, &o_purch_get);
		replace(bio, "setTouchIDForPurchasesEnabled:specifier:", (IMP)my_purch_set, &o_purch_set);
		replace(bio, "safariAutoFillEnabled:", (IMP)my_fill_get, &o_fill_get);
		replace(bio, "setSafariAutoFillEnabled:specifier:", (IMP)my_fill_set, &o_fill_set);
		replace(bio, "setBiometricUnlockEnabled:specifier:", (IMP)my_unlock_set, &o_unlock_set);
		/* (27: the Face ID controller has its own -setBiometricUnlockEnabled:specifier: and -isEnrollmentAvailable) */
		replace(pp, "setBiometricUnlockEnabled:specifier:", (IMP)my_unlock_set, &o_unlock_set_pearl);
		replace(pp, "isEnrollmentAvailable", (IMP)my_enroll_avail, &o_enroll_avail);
		replace(pp, "isEnrolled", (IMP)my_enrolled, &o_enrolled);
		replace(pp, "deleteAllIdentities", (IMP)my_delete_all, &o_delete_all);
		replace(pp, "deleteFaceIDIdentitiesCheckWithSpecifier:", (IMP)my_delete_check, &o_delete_check);
		say("Face ID & Passcode pane: %d of 13 hooked", hooks_done - before);
		/*
		 * (r9) iOS 27 does not ask BiometricKit which pane to show: PasscodeAndBiometricsSettings takes
		 * PABSPearlPasscodeController and the title "Face ID & Passcode" only when MobileGestalt answers PearlIDCapability
		 * (MobileGestalt_get_pearlIDCapability; else "Passcode", the passcode rows only). That answer is put into
		 * MobileGestalt's cache at boot (darwin/userland/mg_extra.c, island-boot); said here, later (not in dyld's callback).
		 */
		dispatch_async(dispatch_get_main_queue(), ^{
			void *mg = dlopen("/usr/lib/libMobileGestalt.dylib", RTLD_LAZY | RTLD_NOLOAD);
			Boolean (*mg_bool)(CFStringRef) = mg ? (Boolean (*)(CFStringRef))dlsym(mg, "MGGetBoolAnswer") : NULL;
			if (mg_bool == NULL) {
				say("pane: MobileGestalt not found: PearlIDCapability not asked");
			} else if (mg_bool(CFSTR("PearlIDCapability"))) {
				say("pane: MobileGestalt PearlIDCapability YES: the \"Face ID & Passcode\" pane (PABSPearlPasscodeController)");
			} else {
				say("pane: MobileGestalt PearlIDCapability NO: Settings shows the \"Passcode\" pane only (mg_extra island-boot sets it)");
			}
		});
	}
}

static void
image_added(const struct mach_header *mh, intptr_t slide)
{
	if (in_sb) {
		hook_springboard();
	} else if (!(done_bk && done_bkui && done_pabs)) {
		hook_settings();
	}
}

// Called by the passcode shim once the process has entered its main run loop.
// Inserted libraries can be mapped without their initializers being called by
// the guest's early dyld path.
__attribute__((visibility("default"))) void
oneios_faceid_start(void)
{
	static BOOL started;
	if (started) {
		return;
	}
	in_sb = strcmp(getprogname(), "SpringBoard") == 0;
	in_prefs = strcmp(getprogname(), "Preferences") == 0;
	if (!in_sb && !in_prefs) {
		return;
	}
	started = YES;
	/* 16.5's package on the /var that is kept: left to it until it is removed (two sets of the same hooks otherwise) */
	if (access(TWEAK_165, F_OK) == 0) {
		say("Enable Face ID (the package) is still installed: left to it until it is removed");
		return;
	}
	@autoreleasepool {
		if (in_prefs) {
			/* (16.5 loaded these at the start too: the device hooks are in before the pane asks) */
			dlopen("/System/Library/PrivateFrameworks/BiometricKit.framework/BiometricKit", RTLD_LAZY);
			dlopen("/System/Library/PrivateFrameworks/BiometricKitUI.framework/BiometricKitUI", RTLD_LAZY);
			standin = [OIFacePearlStandIn alloc];
			hook_settings();
			_dyld_register_func_for_add_image(image_added);
			say("built in (liboneios-faceid 1): the Face ID pane with faceunlockd behind it");
			return;
		}
		/* SpringBoard: the screen, state 0 = on, 1 = blanked (backboardd posts it) */
		int token;
		notify_register_dispatch("com.apple.springboard.hasBlankedScreen", &token, dispatch_get_main_queue(), ^(int t) {
			uint64_t blanked = 0;
			notify_get_state(t, &blanked);
			if (blanked) {
				cancel_scan();
				pad_since = 0;
				island_do(sel_registerName("setAuthenticated:"), 0);
				island_do(sel_registerName("_setAcquiring:"), 0);
			} else {
				start_scan();
			}
		});
		hook_springboard();
		_dyld_register_func_for_add_image(image_added);
		say("built in (liboneios-faceid 1): passcode functions %s", find_passcode() ? "found" : "not found yet");
	}
}

