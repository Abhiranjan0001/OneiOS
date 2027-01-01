// SPDX-License-Identifier: BSD-2-Clause-Patent
// The MusicBridge add-on observes the result of a station request. Music owns
// request construction, authorization, the playback queue and the audio session.
#import <Foundation/Foundation.h>
#include <atomic>
#include <dispatch/dispatch.h>
#include <fcntl.h>
#include <mach-o/dyld.h>
#include <objc/runtime.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>

@protocol OneiOSRadioRequest <NSObject>
- (NSString *)stationStringID;
@end

@protocol OneiOSRadioResponse <NSObject>
- (NSArray *)tracks;
@end

namespace {
using ResponseHandler = void (^)(id, NSError *);
using Perform = void (*)(id, SEL, ResponseHandler);
static std::atomic<Perform> originalPerform{nullptr};

// Create an empty file when installed so the first benchmark has a starting offset.
static void appendResult(NSString *line)
{
    NSString *path = [NSTemporaryDirectory() stringByAppendingPathComponent:@"oneios-music-bridge.log"];
    if (!path)
        return;
    int fd = open(path.fileSystemRepresentation, O_WRONLY | O_APPEND | O_CREAT | O_CLOEXEC | O_NOFOLLOW | O_NONBLOCK,
                  0600);
    if (fd < 0)
        return;
    struct stat st;
    if (line && fstat(fd, &st) == 0 && S_ISREG(st.st_mode) && st.st_nlink == 1) {
        const char *bytes = line.UTF8String;
        if (bytes)
            (void)write(fd, bytes, strlen(bytes));
    }
    close(fd);
}

static NSError *underlying(NSError *error)
{
    id cause = error.userInfo[NSUnderlyingErrorKey];
    return [cause isKindOfClass:[NSError class]] ? cause : nil;
}

// Capture the public station ID without retaining a request that may own its completion block.
static NSString *stationID(id<OneiOSRadioRequest> request)
{
    @try {
        NSString *station = [request respondsToSelector:@selector(stationStringID)] ? request.stationStringID : nil;
        if ([station isKindOfClass:[NSString class]] && [station hasPrefix:@"ra."] && station.length > 3 &&
            station.length <= 32) {
            const char *value = station.UTF8String;
            if (value && strspn(value + 3, "0123456789") == station.length - 3)
                return [station copy];
        }
    } @catch (NSException *) {
        // The identifier is optional.
    }
    return @"-";
}

// Keep the historical log format without request bodies, URLs or localized error descriptions.
static void recordResult(NSString *station, id<OneiOSRadioResponse> response, NSError *error)
{
    @try {
        if (error || !response) {
            NSError *first = underlying(error);
            NSError *second = underlying(first);
            appendResult([NSString stringWithFormat:
                @"[bridge] ICRadioGetTracksRequest(%@) FAILED err=%@/%ld u1=%@/%ld u2=%@/%ld\n",
                station, error.domain ?: @"-", (long)error.code, first.domain ?: @"-", (long)first.code,
                second.domain ?: @"-", (long)second.code]);
        } else if ([response respondsToSelector:@selector(tracks)]) {
            NSArray *tracks = response.tracks;
            if ([tracks isKindOfClass:[NSArray class]])
                appendResult([NSString stringWithFormat:@"[bridge] ICRadioGetTracksRequest(%@) OK tracks=%lu\n",
                              station, (unsigned long)tracks.count]);
        }
    } @catch (NSException *) {
        // An unfamiliar response shape must never change the result delivered to Music.
    }
}

static void observe(id request, SEL selector, ResponseHandler handler)
{
    Perform perform = originalPerform.load();
    if (!handler) {
        perform(request, selector, nil);
        return;
    }
    NSString *station = stationID(request);
    perform(request, selector, ^(id response, NSError *error) {
        handler(response, error);
        dispatch_async(dispatch_get_global_queue(QOS_CLASS_UTILITY, 0), ^{
            recordResult(station, response, error);
        });
    });
}

static void imageAdded(const struct mach_header *, intptr_t)
{
    if (originalPerform.load())
        return;
    Class cls = objc_lookUpClass("ICRadioGetTracksRequest");
    if (!cls)
        return;
    SEL selector = sel_registerName("performWithResponseHandler:");
    Method method = class_getInstanceMethod(cls, selector);
    if (!method || method_getNumberOfArguments(method) != 3)
        return;
    char result[8] = {}, argument[8] = {};
    method_getReturnType(method, result, sizeof(result));
    method_getArgumentType(method, 2, argument, sizeof(argument));
    if (strcmp(result, "v") || strcmp(argument, "@?"))
        return;
    // If inherited, install the observer on this subclass alone. Never replace the base request method.
    Perform expected = nullptr;
    Perform original = reinterpret_cast<Perform>(method_getImplementation(method));
    if (!original || !originalPerform.compare_exchange_strong(expected, original))
        return;
    class_replaceMethod(cls, selector, reinterpret_cast<IMP>(observe), method_getTypeEncoding(method));
    dispatch_async(dispatch_get_main_queue(), ^{ appendResult(nil); });
}
} // namespace

__attribute__((constructor)) static void oneios_music_bridge_init(void)
{
    const char *name = getprogname();
    const char *disabled = getenv("ONEIOS_MUSIC_BRIDGE_DISABLE");
    if (name && !strcmp(name, "Music") && (!disabled || strcmp(disabled, "1")))
        _dyld_register_func_for_add_image(imageAdded);
}
