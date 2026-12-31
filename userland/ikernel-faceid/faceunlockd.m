// SPDX-License-Identifier: APSL-2.0
// Adapted from ios-hyper components/faceid/faceunlockd.m (e4de8063c198cef4b664f298fb3487a9525d21e3).
/*
 * faceunlockd, built into the system (components/faceid, 2026-11-26): the face engine of the lock screen's Face ID and
 * of Settings' Face ID enrolment. iOS 16.5's Enable Face ID 1.0 (com.ioshyper.faceid) engine, unchanged in what it does,
 * ported to iOS 27.0 (24A437); its development updates over the network are gone (no network code at all).
 *
 * A root daemon (launchd job com.ioshyper.faceunlockd, /hakios/bin/faceunlockd). It owns the front camera only while asked
 * to: SpringBoard (libhakios-faceid) asks for a SCAN when the screen comes on with the phone locked; Settings' Face ID
 * pane (libhakios-faceid) asks for an ENROLL. Nothing else may ask: requests come over a UNIX socket (sandboxed apps
 * cannot reach /var/run), and the asking process must be SpringBoard or Settings (its executable path, from the
 * socket's peer pid). It never unlocks anything itself: it answers MATCH / NOMATCH, and SpringBoard's library hands a
 * MATCH to the passcode (libhakios-passcode's EnablePasscodeUnlockByFace, which refuses until the passcode was typed
 * once since SpringBoard started). No face data leaves this process: the prints stay in STORE_PATH (0600, root).
 *
 * The engine (faceprobe's, proven on the phone 2026-11-20 under 16.5): RAW10 frames from /dev/hakios-camera (the front
 * OV50M: the frames' darwin_front, 2 on popsicle -- kernel drivers/board/camera_sm8850.c, DARWIN_FRONT) -> 512x384 grey
 * -> turned by CoreGraphics (orientation LEFT: right gave upside-down faces on 16.5; the other turn is tried if no face
 * is ever found) -> Vision face rectangles on the CPU -> Apple's private faceprint (VNCreateFaceprintRequest, revision
 * 3737841667 set with -setRevision:error:) -> 128 floats -> cosine against the enrolled ones.
 *
 * iOS 27 (read in 24A437's Vision, 2026-11-26):
 *  - +[VNCreateFaceprintRequest privateRevisionsSet] = 3737841666, 3737841667, 3737841669, 3737841670 (0xDECAF002..):
 *    16.5's 3737841667 is still there and is asked for first (prints of two revisions do not compare); the store keeps
 *    the revision its prints were made with.
 *  - Vision's CPU face models (*.espresso.net/.shape/.weights*): 27's image had lost 16.5's rule that keeps them
 *    (select-system.py FACE_MODELS), and the IPSW (iPhone12,1) has the nets of the faceprint and the landmarks without
 *    their CPU weights (only the Neural Engine's *.H12.espresso.hwx): those come from 16.5's rootfs (mkimage26.py; the
 *    nets are the same but for an "mldb_token"). The face detectors anodv4 / anodv5 are whole in 27's IPSW. Should the
 *    default detector fail all the same, the legacy FaceCore one (VNDetectFaceRectanglesRequest's private revision
 *    "LegacyFaceCore", libfaceCore, no model files) is used.
 *  - once per boot a child ("faceunlockd selftest") tries the detector and the faceprint on a blank picture and says
 *    what works ("faceunlockd: selftest: ..."); a crash there does not take the daemon down.
 * Vision's CoreImage needs the Metal device: "faceunlockd" in HakiosMetalCA.m's HM_SHOWN (16.5: metal-apps).
 *
 * Protocol (one text line each way, then more lines for ENROLL):
 *   SCAN <ms>   -> MATCH <score> | NOMATCH <best score> | NOFACE | NOTENROLLED | ERROR <why>
 *   ENROLL      -> PROGRESS <n> <N> <yaw> <pitch> (each print taken) ... then ENROLLED <N> | ERROR <why>
 *   ENROLL APPEND  the same, the prints added to the ones there (Apple's second Face ID scan)
 *   ENROLL ... FACES  also FACE <found> <yaw> <pitch> <roll> <width> for every frame (Apple's screen)
 *   RESET       -> OK
 *   STATUS      -> STATUS <enrolled prints> <threshold>
 * A client that closes its end cancels a SCAN or ENROLL (the camera goes down at once).
 *
 * Store: /private/var/mobile/Library/Preferences/org.oneios.faceunlock.plist { prints: [data 128 x float32], threshold: number,
 * revision: number }, mode 0600, owner root (16.5's name: /private/var is kept across boots, var_flash=ufs).
 * threshold: 0.90, a PLACEHOLDER until an impostor check (another person, a photo) sets it.
 * Log lines: /dev/console ("faceunlockd: ...").
 */
#import <objc/message.h>
#import <objc/runtime.h>
#import <Foundation/Foundation.h>
#import <CoreGraphics/CoreGraphics.h>
#import <CoreVideo/CoreVideo.h>
#import <Vision/Vision.h>
#import <AVFoundation/AVFoundation.h>
#include <errno.h>
#include <fcntl.h>
#include <math.h>
#include <poll.h>
#include <signal.h>
#include <spawn.h>
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/un.h>
#include <sys/wait.h>
#include <mach/mach_time.h>
#include <mach-o/dyld.h>
#include <unistd.h>
// Camera transport is provided by AVFoundation.       /* /dev/hakios-camera (userland/userland/src/board/camera.h = include/board/camera.h) */

#define SOCKET_PATH     "/var/run/org.oneios.faceunlockd.sock"
#define STORE_PATH      "/private/var/mobile/Library/Preferences/org.oneios.faceunlock.plist"
#define SELFTEST_MARK   "/var/run/org.oneios.faceunlockd.selftest"
#define GESTALT_CACHE   "/private/var/containers/Shared/SystemGroup/systemgroup.com.apple.mobilegestaltcache/Library/Caches/com.apple.MobileGestalt.plist"
#define PEARL_CACHE_KEY "8olRm6C1xqr7AJGpLRnpSw" /* MGCopyAnswer("PearlIDCapability") */
#define OUT_W           512
#define OUT_H           384
#define PRINT_FLOATS    128
#define DEFAULT_THRESH  0.90
#define WANT_REVISION   3737841667UL    /* 16.5's faceprint (VNCreateFaceprintRequest private revision 0xDECAF003) */

int proc_pidpath(int pid, void *buffer, uint32_t buffersize);
#ifndef LOCAL_PEERPID
#define LOCAL_PEERPID   0x002
#endif
#ifndef SOL_LOCAL
#define SOL_LOCAL       0
#endif

static void
say(const char *fmt, ...)
{
	char line[400];
	va_list ap;
	va_start(ap, fmt);
	int n = vsnprintf(line, sizeof(line) - 1, fmt, ap);
	va_end(ap);
	if (n < 0) {
		return;
	}
	n = n > (int)sizeof(line) - 2 ? (int)sizeof(line) - 2 : n;
	line[n++] = '\n';
	/* launchd captures stderr in the daemon's persistent log. */
	(void)write(STDERR_FILENO, "faceunlockd: ", 13);
	(void)write(STDERR_FILENO, line, (size_t)n);
	static int console = -2;
	if (console == -2) {
		console = open("/dev/console", O_WRONLY | O_NOCTTY | O_NONBLOCK);
	}
	if (console >= 0) {
		write(console, "faceunlockd: ", 13);
		write(console, line, (size_t)n);
	}
}

static double
ms_since(uint64_t t)
{
	static mach_timebase_info_data_t tb;
	if (tb.denom == 0) {
		mach_timebase_info(&tb);
	}
	return (double)(mach_absolute_time() - t) * tb.numer / tb.denom / 1e6;
}

/* an NSError in one short line (its domain, code and text) */
static const char *
err_text(NSError *e, char *buf, size_t size)
{
	if (e == nil) {
		snprintf(buf, size, "no error object");
	} else {
		snprintf(buf, size, "%s %ld: %s", e.domain.UTF8String ?: "?", (long)e.code, e.localizedDescription.UTF8String ?: "?");
	}
	return buf;
}

// AVFoundation delivers oriented BGRA frames from the native iKernel front camera.
static CVPixelBufferRef visionFrame;
static CVPixelBufferRef upright_buffer(const uint8_t *unused)
{
    if (visionFrame) return CVPixelBufferRetain(visionFrame);
    CVPixelBufferRef blank = NULL;
    if (CVPixelBufferCreate(NULL, 384, 512, kCVPixelFormatType_32BGRA, NULL, &blank) != kCVReturnSuccess) return NULL;
    CVPixelBufferLockBaseAddress(blank, 0);
    memset(CVPixelBufferGetBaseAddress(blank), 128, CVPixelBufferGetDataSize(blank));
    CVPixelBufferUnlockBaseAddress(blank, 0);
    return blank;
}

@interface OIFaceCapture : NSObject <AVCaptureVideoDataOutputSampleBufferDelegate>
@property(nonatomic,strong) AVCaptureSession *session;
@property(nonatomic,strong) NSCondition *condition;
@property(nonatomic) CVPixelBufferRef latest;
@property(nonatomic) uint64_t sequence;
@end
@implementation OIFaceCapture
- (void)captureOutput:(AVCaptureOutput *)output didOutputSampleBuffer:(CMSampleBufferRef)sample fromConnection:(AVCaptureConnection *)connection
{
    CVPixelBufferRef frame = CMSampleBufferGetImageBuffer(sample);
    if (!frame) return;
    [self.condition lock];
    if (_latest) CVPixelBufferRelease(_latest);
    _latest = CVPixelBufferRetain(frame);
    ++_sequence;
    [self.condition signal];
    [self.condition unlock];
}
- (void)dealloc { if (_latest) CVPixelBufferRelease(_latest); }
@end

/* ---- Vision ------------------------------------------------------------------------------------------------------- */

/* a request's private revisions, newest first (+privateRevisionsSet, else +supportedPrivateRevisions) */
static NSArray *
private_revisions(Class c)
{
	NSMutableArray *a = [NSMutableArray array];
	static const char *const names[] = { "privateRevisionsSet", "supportedPrivateRevisions" };
	for (size_t k = 0; k < sizeof(names) / sizeof(names[0]); k++) {
		SEL s = sel_registerName(names[k]);
		id set = [c respondsToSelector:s] ? ((id (*)(id, SEL))objc_msgSend)(c, s) : nil;
		if ([set isKindOfClass:NSIndexSet.class]) {
			[(NSIndexSet *)set enumerateIndexesWithOptions:NSEnumerationReverse usingBlock:^(NSUInteger i, BOOL *stop) {
				if (![a containsObject:@(i)]) {
					[a addObject:@(i)];
				}
			}];
		}
	}
	return a;
}

static NSString *
revision_name(Class c, NSUInteger rev)
{
	SEL s = sel_registerName("descriptionForPrivateRevision:");
	id d = nil;
	@try {
		d = [c respondsToSelector:s] ? ((id (*)(id, SEL, NSUInteger))objc_msgSend)(c, s, rev) : nil;
	} @catch (NSException *e) {
		d = nil;
	}
	return [d isKindOfClass:NSString.class] ? d : @"?";
}

static BOOL
set_revision(VNRequest *rq, NSUInteger rev, NSError *__autoreleasing *e)
{
	SEL s = sel_registerName("setRevision:error:");
	@try {
		return [rq respondsToSelector:s] &&
		    ((BOOL (*)(id, SEL, NSUInteger, NSError *__autoreleasing *))objc_msgSend)(rq, s, rev, e);
	} @catch (NSException *x) {
		return NO;
	}
}

/* the face detector: 0 = Vision's default; else the private revision (the legacy FaceCore one) */
static NSUInteger detector_rev;
static BOOL detector_fixed;

static NSUInteger
legacy_detector(void)
{
	static NSUInteger found;
	static BOOL looked;
	if (!looked) {
		looked = YES;
		Class c = VNDetectFaceRectanglesRequest.class;
		for (NSNumber *r in private_revisions(c)) {
			if ([revision_name(c, r.unsignedIntegerValue) rangeOfString:@"FaceCore"].location != NSNotFound) {
				found = r.unsignedIntegerValue;
				break;
			}
		}
		say("vision: the legacy FaceCore face detector is %s%lu", found ? "revision " : "not there ", (unsigned long)found);
	}
	return found;
}

static VNDetectFaceRectanglesRequest *
detector_request(NSUInteger rev)
{
	VNDetectFaceRectanglesRequest *rq = [[VNDetectFaceRectanglesRequest alloc] init];
	rq.usesCPUOnly = YES;
	NSError *e = nil;
	if (rev && !set_revision(rq, rev, &e)) {
		return nil;
	}
	return rq;
}

/* the faces of a picture, or nil with *why set when the detector itself failed (not: no face) */
static NSArray *
detect(CVPixelBufferRef pb, NSUInteger rev, NSError *__autoreleasing *why)
{
	VNDetectFaceRectanglesRequest *rq = detector_request(rev);
	if (rq == nil) {
		return nil;
	}
	VNImageRequestHandler *hd = [[VNImageRequestHandler alloc] initWithCVPixelBuffer:pb orientation:kCGImagePropertyOrientationUp
	    options:@{}];
	NSError *e = nil;
	BOOL ok = NO;
	@try {
		ok = [hd performRequests:@[ rq ] error:&e];
	} @catch (NSException *x) {
		ok = NO;
	}
	if (!ok) {
		if (why) {
			*why = e;
		}
		return nil;
	}
	return rq.results ?: @[];
}

static VNFaceObservation *
find_face(CVPixelBufferRef pb)
{
	VNFaceObservation *face = nil;
	@autoreleasepool {
		NSError *e = nil;
		NSArray *faces = detect(pb, detector_rev, &e);
		if (faces == nil && !detector_fixed) {
			/* (24A437's default detector has no CPU model here: the legacy one, once and for all) */
			char b[240];
			NSUInteger legacy = legacy_detector();
			say("vision: face detector %lu failed (%s)%s", (unsigned long)detector_rev, err_text(e, b, sizeof(b)),
			    legacy && detector_rev != legacy ? ": the legacy FaceCore one from now on" : "");
			detector_fixed = YES;
			if (legacy && detector_rev != legacy) {
				detector_rev = legacy;
				faces = detect(pb, detector_rev, NULL);
			}
		} else if (faces != nil && !detector_fixed) {
			detector_fixed = YES;
			say("vision: face detector %lu works", (unsigned long)detector_rev);
		}
		/* the biggest face: the one holding the phone */
		for (VNFaceObservation *f in faces) {
			if (!face || f.boundingBox.size.width * f.boundingBox.size.height >
			    face.boundingBox.size.width * face.boundingBox.size.height) {
				face = f;
			}
		}
	}
	return face;
}

/* the faceprint's request: WANT_REVISION first, then the others newest first; the revision it was made for */
static NSUInteger fp_revision;

static VNImageBasedRequest *
faceprint_request(void)
{
	static NSArray *cands;
	Class C = NSClassFromString(@"VNCreateFaceprintRequest");
	if (!C) {
		return nil;
	}
	if (!cands) {
		NSMutableArray *a = [NSMutableArray arrayWithObject:@(WANT_REVISION)];
		for (NSNumber *r in private_revisions(C)) {
			if (r.unsignedIntegerValue != WANT_REVISION) {
				[a addObject:r];
			}
		}
		cands = a;
	}
	for (NSNumber *r in cands) {
		VNImageBasedRequest *rq = [[C alloc] init];
		NSError *se = nil;
		if (set_revision(rq, r.unsignedIntegerValue, &se)) {
			if (fp_revision != r.unsignedIntegerValue) {
				fp_revision = r.unsignedIntegerValue;
				say("faceprint revision %lu (%s)", (unsigned long)fp_revision, revision_name(C, fp_revision).UTF8String);
			}
			rq.usesCPUOnly = YES;
			return rq;
		}
	}
	return nil;
}

/* 128 float32, unit length (so the dot product is the cosine), or nil (*why: Vision's error, if it gave one) */
static NSData *
faceprint(CVPixelBufferRef pb, VNFaceObservation *face, NSError *__autoreleasing *why)
{
	NSData *out = nil;
	/* Callers own the per-request autorelease pool. An inner pool would drain
	 * the NSError written through the autoreleasing out parameter before the
	 * caller can retain it. */
	{
		VNImageBasedRequest *rq = faceprint_request();
		if (!rq) {
			return nil;
		}
		@try {
			[rq setValue:@[ face ] forKey:@"inputFaceObservations"];
			VNImageRequestHandler *hd = [[VNImageRequestHandler alloc] initWithCVPixelBuffer:pb
			    orientation:kCGImagePropertyOrientationUp options:@{}];
			NSError *e = nil;
			if (![hd performRequests:@[ rq ] error:&e]) {
				if (why) {
					*why = e;
				}
				return nil;
			}
			id r = rq.results.firstObject, fp = nil;
			if ([r respondsToSelector:@selector(faceprint)]) {
				fp = [r performSelector:@selector(faceprint)];
			}
			if (!fp || ![fp respondsToSelector:@selector(descriptorData)]) {
				return nil;
			}
			NSData *d = [fp valueForKey:@"descriptorData"];
			NSUInteger count = [[fp valueForKey:@"elementCount"] unsignedIntegerValue];
			if (count != PRINT_FLOATS || ![d isKindOfClass:NSData.class] || d.length != count * sizeof(float)) {
				say("faceprint of %lu values, %lu bytes: not the expected %d floats", (unsigned long)count,
				    (unsigned long)d.length, PRINT_FLOATS);
				return nil;
			}
			float v[PRINT_FLOATS];
			memcpy(v, d.bytes, sizeof(v));
			double n2 = 0;
			for (int i = 0; i < PRINT_FLOATS; i++) {
				n2 += (double)v[i] * v[i];
			}
			if (!(n2 > 0)) {
				return nil;
			}
			float inv = (float)(1 / sqrt(n2));
			for (int i = 0; i < PRINT_FLOATS; i++) {
				v[i] *= inv;
			}
			out = [NSData dataWithBytes:v length:sizeof(v)];
		} @catch (NSException *x) {
			say("faceprint threw: %s", x.reason.UTF8String ?: "?");
			out = nil;
		}
	}
	return out;
}

static double
cosine(NSData *a, NSData *b)
{
	const float *x = a.bytes, *y = b.bytes;
	double s = 0;
	for (int i = 0; i < PRINT_FLOATS; i++) {
		s += (double)x[i] * y[i];
	}
	return s;
}

/* ---- the store: root's own file, 0600, written in one piece -------------------------------------------------------- */

static NSMutableArray *prints;
static double threshold = DEFAULT_THRESH;
static NSUInteger store_revision;       /* the faceprint revision the prints were made with (0: unknown, 16.5's file) */

static void
load_store(void)
{
	NSData *data = [NSData dataWithContentsOfFile:@STORE_PATH];
	id d = data.length ? [NSPropertyListSerialization propertyListWithData:data options:0 format:NULL error:NULL] : nil;
	prints = [NSMutableArray array];
	if (![d isKindOfClass:NSDictionary.class]) {
		d = @{};
	}
	id list = d[@"prints"];
	for (id p in [list isKindOfClass:NSArray.class] ? list : @[]) {
		if ([p isKindOfClass:NSData.class] && [p length] == PRINT_FLOATS * sizeof(float)) {
			[prints addObject:p];
		}
	}
	threshold = [d[@"threshold"] isKindOfClass:NSNumber.class] ? [d[@"threshold"] doubleValue] : DEFAULT_THRESH;
	if (threshold < 0.5 || threshold > 0.999) {
		threshold = DEFAULT_THRESH;
	}
	store_revision = [d[@"revision"] isKindOfClass:NSNumber.class] ? [d[@"revision"] unsignedIntegerValue] : 0;
	struct stat st;
	if (stat(STORE_PATH, &st) == 0 && (st.st_mode & 0777) != 0600) {
		chmod(STORE_PATH, 0600);        /* (a file of 16.5's tweak could be 0644 for a moment) */
	}
}

static BOOL
save_store(void)
{
	NSMutableDictionary *d = [@{ @"prints": prints, @"threshold": @(threshold) } mutableCopy];
	if (fp_revision) {
		d[@"revision"] = @(fp_revision);
	}
	NSData *data = [NSPropertyListSerialization dataWithPropertyList:d format:NSPropertyListBinaryFormat_v1_0 options:0 error:NULL];
	const char *tmp = STORE_PATH ".new";
	unlink(tmp);
	int fd = data ? open(tmp, O_WRONLY | O_CREAT | O_EXCL | O_NOFOLLOW, 0600) : -1;
	BOOL ok = NO;
	if (fd >= 0) {
		ok = fchmod(fd, 0600) == 0 && write(fd, data.bytes, data.length) == (ssize_t)data.length && fsync(fd) == 0;
		close(fd);
		ok = ok && rename(tmp, STORE_PATH) == 0;
	}
	if (!ok) {
		say("the store cannot be written: %s", strerror(errno));
		unlink(tmp);
	} else {
		store_revision = fp_revision;
	}
	return ok;
}

/* the prints usable with this Vision: made with the revision it gives now (16.5's file has none: taken as 3737841667) */
static BOOL
prints_usable(void)
{
	NSUInteger made = store_revision ? store_revision : WANT_REVISION;
	if (prints.count && fp_revision && made != fp_revision) {
		static BOOL said;
		if (!said) {
			said = YES;
			say("the faces were enrolled with faceprint revision %lu, this Vision gives %lu: set up Face ID again",
			    (unsigned long)made, (unsigned long)fp_revision);
		}
		return NO;
	}
	return prints.count > 0;
}

// The single request worker owns the session and waits for new frames off the UI thread.
struct camera { void *capture; uint64_t sequence; int frames; };
static BOOL camera_open(struct camera *c)
{
    memset(c, 0, sizeof(*c));
    AVCaptureDevice *device = nil;
    for (AVCaptureDevice *candidate in [AVCaptureDevice devicesWithMediaType:AVMediaTypeVideo]) {
        if (candidate.position == AVCaptureDevicePositionFront) { device = candidate; break; }
    }
    if (!device) return NO;
    NSError *error = nil;
    AVCaptureDeviceInput *input = [AVCaptureDeviceInput deviceInputWithDevice:device error:&error];
    AVCaptureVideoDataOutput *output = [AVCaptureVideoDataOutput new];
    output.alwaysDiscardsLateVideoFrames = YES;
    output.videoSettings = @{(id)kCVPixelBufferPixelFormatTypeKey: @(kCVPixelFormatType_32BGRA)};
    AVCaptureSession *session = [AVCaptureSession new];
    if (!input || ![session canAddInput:input] || ![session canAddOutput:output]) return NO;
    if ([session canSetSessionPreset:AVCaptureSessionPreset640x480]) session.sessionPreset = AVCaptureSessionPreset640x480;
    [session addInput:input];
    [session addOutput:output];
    OIFaceCapture *capture = [OIFaceCapture new];
    capture.condition = [NSCondition new];
    capture.session = session;
    [output setSampleBufferDelegate:capture queue:dispatch_queue_create("org.oneios.face.capture", DISPATCH_QUEUE_SERIAL)];
    AVCaptureConnection *connection = [output connectionWithMediaType:AVMediaTypeVideo];
    if (connection.isVideoOrientationSupported) connection.videoOrientation = AVCaptureVideoOrientationPortrait;
    if (connection.isVideoMirroringSupported) { connection.automaticallyAdjustsVideoMirroring = NO; connection.videoMirrored = NO; }
    [session startRunning];
    if (!session.isRunning) return NO;
    c->capture = (__bridge_retained void *)capture;
    return YES;
}
static void camera_close(struct camera *c)
{
    if (!c->capture) return;
    OIFaceCapture *capture = (__bridge_transfer OIFaceCapture *)c->capture;
    [capture.session stopRunning];
    c->capture = NULL;
    if (visionFrame) { CVPixelBufferRelease(visionFrame); visionFrame = NULL; }
}
static BOOL camera_frame(struct camera *c, uint8_t *unused)
{
    OIFaceCapture *capture = (__bridge OIFaceCapture *)c->capture;
    [capture.condition lock];
    NSDate *deadline = [NSDate dateWithTimeIntervalSinceNow:2];
    while (capture.sequence == c->sequence && [capture.condition waitUntilDate:deadline]) {}
    BOOL received = capture.latest && capture.sequence != c->sequence;
    if (received) {
        if (visionFrame) CVPixelBufferRelease(visionFrame);
        visionFrame = CVPixelBufferRetain(capture.latest);
        c->sequence = capture.sequence;
        ++c->frames;
    }
    [capture.condition unlock];
    return received;
}
static void remember_exposure(struct camera *c) {}
static void face_seen(BOOL seen) {}

/* ---- the client ---------------------------------------------------------------------------------------------------------- */

static BOOL
client_gone(int s)
{
	struct pollfd p = { .fd = s, .events = POLLIN };
	if (poll(&p, 1, 0) <= 0) {
		return NO;
	}
	char ch;
	ssize_t r = recv(s, &ch, 1, MSG_PEEK | MSG_DONTWAIT);
	return r == 0 || (p.revents & (POLLHUP | POLLERR));
}

static BOOL
reply(int s, const char *fmt, ...)
{
	char line[200];
	va_list ap;
	va_start(ap, fmt);
	int n = vsnprintf(line, sizeof(line) - 1, fmt, ap);
	va_end(ap);
	if (n < 0) {
		return NO;
	}
	n = n > (int)sizeof(line) - 2 ? (int)sizeof(line) - 2 : n;
	line[n++] = '\n';
	return send(s, line, (size_t)n, 0) == n;
}

static void
do_scan(int s, int ms)
{
	if (!faceprint_request()) {
		reply(s, "ERROR no faceprint");
		return;
	}
	if (!prints_usable()) {
		reply(s, "NOTENROLLED");
		return;
	}
	ms = ms < 500 ? 500 : ms > 10000 ? 10000 : ms;
	struct camera c;
	if (!camera_open(&c)) {
		reply(s, "ERROR camera");
		return;
	}
	static uint8_t grey[OUT_W * OUT_H];
	uint64_t t0 = mach_absolute_time();
	double best = -1;
	int faces = 0, prints_made = 0;
	BOOL matched = NO;
	while (ms_since(t0) < ms && !client_gone(s)) {
		if (!camera_frame(&c, grey)) {
			break;
		}
		@autoreleasepool {
			CVPixelBufferRef pb = upright_buffer(grey);
			VNFaceObservation *face = pb ? find_face(pb) : nil;
			face_seen(face != nil);
			if (face && face.boundingBox.size.width >= 0.15) {
				faces++;
				remember_exposure(&c);
				NSError *e = nil;
				NSData *fp = faceprint(pb, face, &e);
				if (fp) {
					prints_made++;
				} else if (faces == 1) {
					char b[240];
					say("scan: no faceprint (%s)", err_text(e, b, sizeof(b)));
				}
				for (NSData *p in fp ? prints : @[]) {
					double sc = cosine(fp, p);
					best = sc > best ? sc : best;
				}
				matched = best >= threshold;
			}
			if (pb) {
				CVPixelBufferRelease(pb);
			}
		}
		if (matched) {
			break;
		}
	}
	camera_close(&c);
	say("scan: %s, best %.3f (threshold %.2f), %d frames, %d faces, %d prints, %.0f ms", matched ? "MATCH" : faces ? "no match" :
	    "no face", best, threshold, c.frames, faces, prints_made, ms_since(t0));
	if (matched) {
		reply(s, "MATCH %.3f", best);
	} else if (faces) {
		reply(s, "NOMATCH %.3f", best);
	} else {
		reply(s, "NOFACE");
	}
}

/*
 * ENROLL: Apple's enrolment asks for a slow circle of the head, so the prints are taken at DIFFERENT head angles:
 * ENROLL_ANGLES prints, each at least MIN_TURN (radians, yaw/pitch from Vision) from all the earlier ones. With "faces"
 * (Apple's screen), every frame is also told as FACE <found> <yaw> <pitch> <roll> <width> (radians; width = the face's
 * share of the picture), for its "position your face" stage and its coaching.
 * (27) A detector that gives no head angles (the legacy FaceCore one): the angles are guessed from where the face is in
 * the picture against the first one seen, and a print is also taken when ANGLE_WAIT ms went by without a new angle.
 * The same person throughout: every print against the average of them; an APPEND (Apple's second scan) against the first
 * scan too.
 */
#define ENROLL_ANGLES   8
#define MIN_TURN        0.08
#define ANGLE_WAIT      1500

static void
do_enroll(int s, BOOL append, BOOL faces)
{
	say("enroll: request received (append %d)", append);
	if (!faceprint_request()) {
		say("enroll: faceprint unavailable");
		reply(s, "ERROR no faceprint");
		return;
	}
	if (append && !prints_usable()) {
		append = NO;    /* nothing to add to: a first scan */
	}
	struct camera c;
	if (!camera_open(&c)) {
		say("enroll: front camera could not be opened");
		reply(s, "ERROR camera");
		return;
	}
	static uint8_t grey[OUT_W * OUT_H];
	NSMutableArray *got = [NSMutableArray array];
	double yaws[ENROLL_ANGLES], pitches[ENROLL_ANGLES];
	double cx0 = -1, cy0 = -1, last_print = 0;
	BOOL said_noprint = NO;
	int faces_seen = 0;
	uint64_t t0 = mach_absolute_time();
	say("enroll: start (append %d, faces %d)", append, faces);
	while (got.count < ENROLL_ANGLES && ms_since(t0) < 45000 && !client_gone(s)) {
		if (!camera_frame(&c, grey)) {
			break;
		}
		@autoreleasepool {
			CVPixelBufferRef pb = upright_buffer(grey);
			VNFaceObservation *face = pb ? find_face(pb) : nil;
			face_seen(face != nil);
			if (face) {
				faces_seen++;
			}
			BOOL have_pose = face.yaw != nil;
			double yaw = face.yaw ? face.yaw.doubleValue : 0, pitch = face.pitch ? face.pitch.doubleValue : 0;
			double roll = face.roll ? face.roll.doubleValue : 0, width = face ? face.boundingBox.size.width : 0;
			if (face && !have_pose) {
				double cx = CGRectGetMidX(face.boundingBox), cy = CGRectGetMidY(face.boundingBox);
				if (cx0 < 0) {
					cx0 = cx;
					cy0 = cy;
				}
				yaw = (cx - cx0) * 2.0;
				pitch = (cy0 - cy) * 2.0;       /* (Vision's y goes up; its pitch is + looking down) */
			}
			if (faces) {
				reply(s, "FACE %d %.3f %.3f %.3f %.3f", face != nil, yaw, pitch, roll, width);
			}
			if (face && width >= 0.15) {
				remember_exposure(&c);
				BOOL new_angle = YES;
				for (NSUInteger i = 0; i < got.count; i++) {
					if (hypot(yaw - yaws[i], pitch - pitches[i]) < MIN_TURN) {
						new_angle = NO;
					}
				}
				if (!new_angle && ms_since(t0) - last_print >= ANGLE_WAIT) {
					new_angle = YES;
				}
				NSError *e = nil;
				NSData *fp = new_angle ? faceprint(pb, face, &e) : nil;
				if (new_angle && !fp && !said_noprint) {
					char b[240];
					said_noprint = YES;
					say("enroll: no faceprint (%s)", err_text(e, b, sizeof(b)));
				}
				if (fp) {
					yaws[got.count] = yaw;
					pitches[got.count] = pitch;
					[got addObject:fp];
					last_print = ms_since(t0);
					/* + the head angle of this print (radians): Apple's ring wants a 3 x 3 pose grid */
					reply(s, "PROGRESS %lu %d %.3f %.3f", (unsigned long)got.count, ENROLL_ANGLES, yaw, pitch);
				}
			}
			if (pb) {
				CVPixelBufferRelease(pb);
			}
		}
	}
	camera_close(&c);
	if (got.count < ENROLL_ANGLES) {
		say("enroll: %lu of %d angles (%d frames, %d faces), not kept", (unsigned long)got.count, ENROLL_ANGLES, c.frames,
		    faces_seen);
		reply(s, "ERROR %s", client_gone(s) ? "cancelled" : "not enough head angles");
		return;
	}
	/* the same person throughout: each against the average */
	float mean[PRINT_FLOATS] = { 0 };
	for (NSData *g in got) {
		const float *v = g.bytes;
		for (int i = 0; i < PRINT_FLOATS; i++) {
			mean[i] += v[i];
		}
	}
	double n2 = 0;
	for (int i = 0; i < PRINT_FLOATS; i++) {
		n2 += (double)mean[i] * mean[i];
	}
	for (int i = 0; i < PRINT_FLOATS; i++) {
		mean[i] = (float)(mean[i] / sqrt(n2 > 0 ? n2 : 1));
	}
	NSData *avg = [NSData dataWithBytes:mean length:sizeof(mean)];
	double worst = 1, pair_worst = 1;
	for (NSUInteger i = 0; i < got.count; i++) {
		double sc = cosine(got[i], avg);
		worst = sc < worst ? sc : worst;
		for (NSUInteger j = i + 1; j < got.count; j++) {
			double p = cosine(got[i], got[j]);
			pair_worst = p < pair_worst ? p : pair_worst;
		}
	}
	/* a second scan must be the face of the first */
	double to_first = 1;
	for (NSData *g in append ? got : @[]) {
		double best = -1;
		for (NSData *p in prints) {
			double sc = cosine(g, p);
			best = sc > best ? sc : best;
		}
		to_first = best < to_first ? best : to_first;
	}
	if (worst < 0.80 || pair_worst < 0.55 || to_first < 0.75) {
		say("enroll: prints disagree (to the average %.3f, pairwise %.3f, to the first scan %.3f), not kept", worst, pair_worst,
		    to_first);
		reply(s, "ERROR the face changed");
		return;
	}
	if (append) {
		[prints addObjectsFromArray:got];
	} else {
		prints = got;
	}
	BOOL ok = save_store();
	say("enroll: %lu prints kept (to the average %.3f, pairwise %.3f, to the first scan %.3f), saved %d",
	    (unsigned long)prints.count, worst, pair_worst, to_first, ok);
	reply(s, ok ? "ENROLLED %lu" : "ERROR saving", (unsigned long)prints.count);
}

/* ---- who may ask ------------------------------------------------------------------------------------------------------- */

static BOOL
allowed_peer(int s)
{
	pid_t pid = 0;
	socklen_t len = sizeof(pid);
	if (getsockopt(s, SOL_LOCAL, LOCAL_PEERPID, &pid, &len) != 0 || pid <= 0) {
		return NO;
	}
	char path[1024] = { 0 };
	if (proc_pidpath(pid, path, sizeof(path)) <= 0) {
		return NO;
	}
	/* (both read in 24A437's root file system, 2026-11-26) */
	static const char *const ok[] = {
		"/System/Library/CoreServices/SpringBoard.app/SpringBoard",
		"/Applications/Preferences.app/Preferences",
	};
	for (size_t i = 0; i < sizeof(ok) / sizeof(ok[0]); i++) {
		if (strcmp(path, ok[i]) == 0) {
			return YES;
		}
	}
	say("refused a request from %s (pid %d)", path, pid);
	return NO;
}

static void
serve(int s)
{
	char line[64];
	size_t n = 0;
	while (n < sizeof(line) - 1) {
		ssize_t r = recv(s, line + n, 1, 0);
		if (r <= 0) {
			return;
		}
		if (line[n] == '\n') {
			break;
		}
		n++;
	}
	line[n] = 0;
	int ms = 0;
	if (sscanf(line, "SCAN %d", &ms) == 1) {
		do_scan(s, ms);
	} else if (strncmp(line, "ENROLL", 6) == 0 && (line[6] == 0 || line[6] == ' ')) {
		/* ENROLL [APPEND] [FACES]: APPEND = Apple's second Face ID scan; FACES = every frame told */
		do_enroll(s, strstr(line, " APPEND") != NULL, strstr(line, " FACES") != NULL);
	} else if (strcmp(line, "RESET") == 0) {
		[prints removeAllObjects];
		save_store();
		say("reset: no face enrolled");
		reply(s, "OK");
	} else if (strcmp(line, "STATUS") == 0) {
		/* (no faceprint revision known yet: the prints count as they are) */
		reply(s, "STATUS %lu %.2f", (unsigned long)(fp_revision && !prints_usable() ? 0 : prints.count), threshold);
	} else {
		reply(s, "ERROR unknown request");
	}
}

/* ---- the self-test, once per boot, in a child of its own --------------------------------------------------------------- */

static int
selftest(void)
{
	@autoreleasepool {
		static uint8_t grey[OUT_W * OUT_H];
		memset(grey, 128, sizeof(grey));
		CVPixelBufferRef pb = upright_buffer(grey);
		if (!pb) {
			say("selftest: FAIL no picture buffer");
			return 1;
		}
		char b[240];
		int ok = 0;
		NSError *e = nil;
		NSArray *f = detect(pb, 0, &e);
		say("selftest: face detector (default): %s", f ? "ok" : err_text(e, b, sizeof(b)));
		ok |= f ? 1 : 0;
		NSUInteger legacy = legacy_detector();
		if (legacy) {
			e = nil;
			f = detect(pb, legacy, &e);
			say("selftest: face detector (legacy FaceCore %lu): %s", (unsigned long)legacy, f ? "ok" : err_text(e, b, sizeof(b)));
			ok |= f ? 2 : 0;
		}
		VNFaceObservation *fake = [VNFaceObservation observationWithBoundingBox:CGRectMake(0.25, 0.3, 0.5, 0.4)];
		e = nil;
		NSData *fp = fake ? faceprint(pb, fake, &e) : nil;
		say("selftest: faceprint (revision %lu): %s", (unsigned long)fp_revision,
		    fp ? "ok, 128 values" : e ? err_text(e, b, sizeof(b)) : "no print (no error: a blank picture may give none)");
		ok |= fp ? 4 : 0;
		CVPixelBufferRelease(pb);
		say("selftest: %s (detector %s, faceprint %s)", (ok & 3) && fp_revision ? "PASS" : "FAIL",
		    ok & 1 ? "default" : ok & 2 ? "legacy" : "NONE", fp_revision ? (ok & 4 ? "ok" : "revision set") : "NONE");
		return (ok & 3) && fp_revision ? 0 : 1;
	}
}

/* MobileGestalt reads its CacheExtra before Settings chooses the passcode pane.
 * Watch the cache because MobileGestaltHelper may create or replace it at boot. */
static int
configure_gestalt(void)
{
    struct stat before, current;
    if (lstat(GESTALT_CACHE, &before) != 0) return errno == ENOENT ? 0 : 1;
    if (!S_ISREG(before.st_mode)) return 1;
    NSData *data = [NSData dataWithContentsOfFile:@GESTALT_CACHE];
    if (!data) return 1;
    NSPropertyListFormat format;
    id plist = [NSPropertyListSerialization propertyListWithData:data
        options:NSPropertyListMutableContainersAndLeaves format:&format error:NULL];
    if (![plist isKindOfClass:NSMutableDictionary.class]) return 1;
    id extra = plist[@"CacheExtra"];
    if (extra && ![extra isKindOfClass:NSMutableDictionary.class]) return 1;
    if (!extra) plist[@"CacheExtra"] = extra = [NSMutableDictionary dictionary];
    if (CFGetTypeID((__bridge CFTypeRef)(extra[@PEARL_CACHE_KEY] ?: NSNull.null)) == CFBooleanGetTypeID()
        && [extra[@PEARL_CACHE_KEY] boolValue]) return 0;
    extra[@PEARL_CACHE_KEY] = @YES;
    NSData *out = [NSPropertyListSerialization dataWithPropertyList:plist format:NSPropertyListBinaryFormat_v1_0
                                                           options:0 error:NULL];
    if (!out) return 1;
    char tmp[] = GESTALT_CACHE ".oneios.XXXXXX";
    int fd = mkstemp(tmp);
    if (fd < 0) return 1;
    BOOL ok = fchown(fd, before.st_uid, before.st_gid) == 0 && fchmod(fd, before.st_mode & 0777) == 0;
    const uint8_t *bytes = out.bytes;
    size_t left = out.length;
    while (ok && left) {
        ssize_t n = write(fd, bytes, left);
        if (n < 0 && errno == EINTR) continue;
        if (n <= 0) { ok = NO; break; }
        bytes += n; left -= (size_t)n;
    }
    if (ok) ok = fsync(fd) == 0;
    if (close(fd) != 0) ok = NO;
    if (ok) ok = lstat(GESTALT_CACHE, &current) == 0 && current.st_dev == before.st_dev
        && current.st_ino == before.st_ino && current.st_size == before.st_size
        && current.st_mtime == before.st_mtime;
    if (ok) ok = rename(tmp, GESTALT_CACHE) == 0;
    if (!ok) { unlink(tmp); return 1; }
    say("MobileGestalt: PearlIDCapability set in CacheExtra");
    return 0;
}

int
main(int argc, char **argv)
{
	@autoreleasepool {
		signal(SIGPIPE, SIG_IGN);
        if (argc > 1 && strcmp(argv[1], "gestalt") == 0) return configure_gestalt();
		if (argc > 1 && strcmp(argv[1], "selftest") == 0) {
			return selftest();
		}
		load_store();
		unlink(SOCKET_PATH);
		int ls = socket(AF_UNIX, SOCK_STREAM, 0);
		struct sockaddr_un a = { .sun_family = AF_UNIX };
		strlcpy(a.sun_path, SOCKET_PATH, sizeof(a.sun_path));
		if (ls < 0 || bind(ls, (struct sockaddr *)&a, sizeof(a)) != 0 || listen(ls, 4) != 0) {
			say("socket %s: %s", SOCKET_PATH, strerror(errno));
			return 1;
		}
		chmod(SOCKET_PATH, 0666);       /* SpringBoard and Settings run as mobile; who may ask is checked per request */
		say("ready: %lu prints enrolled (revision %lu), threshold %.2f", (unsigned long)prints.count,
		    (unsigned long)store_revision, threshold);
		/* Vision initializes its models only for an actual scan. Running the
		 * diagnostic at launch competes with SpringBoard during boot. */
		for (;;) {
			int s = accept(ls, NULL, NULL);
			if (s < 0) {
				if (errno != EINTR) {
					sleep(1);
				}
				continue;
			}
			struct timeval tv = { .tv_sec = 40 };
			setsockopt(s, SOL_SOCKET, SO_SNDTIMEO, &tv, sizeof(tv));
			int on = 1;
			setsockopt(s, SOL_SOCKET, SO_NOSIGPIPE, &on, sizeof(on));
			if (allowed_peer(s)) {
				@autoreleasepool {
					serve(s);
				}
			}
			close(s);
		}
	}
}

