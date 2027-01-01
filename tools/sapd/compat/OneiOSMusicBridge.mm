// SPDX-License-Identifier: BSD-2-Clause-Patent
// OneiOS in-process FairPlay Streaming bridge for stock iOS Music.app.
// Ported from UniXNU/scripts/music-bridge/MusicBridge.mm and adapted for iOS
// MediaPlaybackCore (MPCModelGenericAVItem / MPAVItem / MPCLeaseController) +
// sapd's native AArch64 corefp-helper (`POST http://127.0.0.1:8099/corefp/rpc`).
//
// Replaces FairPlay-encrypted catalog/radio HLS AVURLAssets with local DRM-free
// silent WAV assets of matching duration so native queue, lyrics, scrubber, and
// Now Playing clocks run natively while MusicFairPlayController fetches the HLS
// stream, exchanges SPC->CKC via iTunesCloud ICSecureKeyDeliveryRequest, decrypts
// fMP4 audio sample batches via sapd's Android libCoreLSKD.so/libstoreapi.so
// helper, and outputs clear AAC/ALAC via AVSampleBufferAudioRenderer.

#import <AVFoundation/AVFoundation.h>
#import <CoreFoundation/CoreFoundation.h>
#import <CoreMedia/CoreMedia.h>
#import <Foundation/Foundation.h>
#import <dispatch/dispatch.h>
#import <objc/message.h>
#import <objc/runtime.h>

#include "MusicFairPlayController.hpp"

#include <dirent.h>
#include <arpa/inet.h>
#include <errno.h>
#include <fcntl.h>
#include <math.h>
#include <netinet/in.h>
#include <os/lock.h>
#include <os/log.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/time.h>
#include <time.h>
#include <unistd.h>

#include <algorithm>
#include <atomic>
#include <string>
#include <vector>

@interface OneiOSBridgedTrackMeta : NSObject
@property (nonatomic, copy) NSString *hlsUrl;
@property (nonatomic, copy) NSString *certUrl;
@property (nonatomic, copy) NSString *ksmUrl;
@property (nonatomic, strong) id storeRequestContext;
@property (nonatomic, assign) int64_t keyServerProtocolType;
@property (nonatomic, assign) int64_t keyServerAdamID;
@property (nonatomic, assign) int64_t secondaryAdamID;
@property (nonatomic, assign) BOOL isStoreKeyServer;
@property (nonatomic, assign) BOOL isLiveStream;
@end

@implementation OneiOSBridgedTrackMeta
- (instancetype)init {
    self = [super init];
    if (self) {
        _keyServerProtocolType = -1;
        _isStoreKeyServer = YES;
        _isLiveStream = NO;
    }
    return self;
}
@end

namespace {

const void *kBridgedTrackIDKey = &kBridgedTrackIDKey;
const void *kBridgedAdamIDKey = &kBridgedAdamIDKey;
const void *kBridgedDurationKey = &kBridgedDurationKey;
const void *kBridgedTrackMetaKey = &kBridgedTrackMetaKey;
const void *kMPAVPlayerItemKey = &kMPAVPlayerItemKey;

thread_local __unsafe_unretained id tl_loadingMPAVItem = nil;
thread_local int tl_creatingSilentAsset = 0;
thread_local int tl_internalSeekDepth = 0;

struct ScopedInternalSeek {
    ScopedInternalSeek() { ++tl_internalSeekDepth; }
    ~ScopedInternalSeek() { --tl_internalSeekDepth; }
};

struct UnfairLockGuard {
    os_unfair_lock *lk;
    explicit UnfairLockGuard(os_unfair_lock &l) : lk(&l) { os_unfair_lock_lock(lk); }
    ~UnfairLockGuard() { os_unfair_lock_unlock(lk); }
};

os_log_t bridgeLog() {
    static os_log_t log = os_log_create("org.oneios.music-bridge", "bridge");
    return log;
}

double monotonicSeconds() {
    struct timespec ts {};
    clock_gettime(CLOCK_MONOTONIC, &ts);
    return static_cast<double>(ts.tv_sec) + static_cast<double>(ts.tv_nsec) * 1e-9;
}

std::string resolveCoreFpEndpointUrl() {
    if (const char *envUrl = getenv("ONEIOS_COREFP_URL"); envUrl && envUrl[0] != '\0') {
        return std::string(envUrl);
    }
    return "http://127.0.0.1:8099/corefp/rpc";
}

os_unfair_lock g_lock = OS_UNFAIR_LOCK_INIT;
os_unfair_lock g_fpInitLock = OS_UNFAIR_LOCK_INIT;
os_unfair_lock g_probeLock = OS_UNFAIR_LOCK_INIT;
std::atomic<unixnu::music::MusicFairPlayController *> g_fpPtr{nullptr};
std::atomic<bool> g_terminating{false};
std::atomic<bool> g_terminationStopSent{false};
std::atomic<int> g_corefpAvailState{0}; // 0=unknown, 1=ready, -1=unavailable
double g_corefpLastProbeMono = -1000.0;

int64_t g_activeTrackID = 0;
std::string g_activeHlsUrl;
bool g_activeIsLive = false;
float g_desiredVolume = 1.0f;
bool g_lastSentPlaying = false;
bool g_hasSentPlayState = false;
double g_targetStartSec = 0.0;
double g_seekGraceUntilMono = 0.0;
double g_lastLoadSentMono = 0.0;
double g_playMismatchSinceMono = 0.0;
double g_lastPlayStateResendMono = 0.0;

struct WeakState {
    __weak AVPlayerItem *activePlayerItem = nil;
    __weak AVPlayer *observedPlayer = nil;
};

WeakState &weakStateLocked() {
    static WeakState *s = new WeakState();
    return *s;
}

// Clock sync, buffer hold, and play-state reconciliation (ported from UniXNU MusicBridge.mm).
constexpr double kClockResyncThreshold = 0.45;
constexpr double kClockResyncImmediateThreshold = 1.0;
constexpr double kClockResyncPersistSeconds = 0.65;
constexpr double kClockResyncGrace = 2.0;
constexpr double kClockResyncCooldown = 6.0;
constexpr double kClockPostPlayThreshold = 0.18;
constexpr double kClockPostPlaySettle = 0.8;
constexpr double kMaxSampleAge = 1.5;
constexpr double kSeekLeadInitial = 0.5;
constexpr double kSeekLeadMax = 1.2;
constexpr double kClockFollowUpThreshold = 0.3;
constexpr double kBufferHoldThreshold = 0.6;
constexpr double kBufferHoldMinInterval = 0.8;
constexpr double kBufferHoldSettleDelay = 0.5;
constexpr double kBufferHoldMaxSeconds = 20.0;
constexpr double kLoadResendInterval = 10.0;
constexpr double kPlayStateMismatchSeconds = 3.0;
constexpr double kPlayStateResendInterval = 5.0;

struct ClockSyncState {
    double lead = kSeekLeadInitial;
    bool leadCheckPending = false;
    bool followUpAllowed = false;
    bool postPlaySyncPending = false;
    double graceUntil = 0.0;
    double cooldownUntil = 0.0;
    double playingSince = -1.0;
    double driftSince = -1.0;
    int driftSign = 0;
};

struct BufferHoldState {
    bool active = false;
    double targetStart = 0.0;
    double sinceMono = 0.0;
    double lastPinMono = -1.0;
};

bool clockSyncStep(ClockSyncState &st, double localTime, double backendTime, double sampleAgeSec, bool backendPlaying,
                   bool idMatch, double nowMono, double *target) {
    if (!backendPlaying || !idMatch) {
        st.postPlaySyncPending = true;
        st.playingSince = -1.0;
        st.leadCheckPending = false;
        st.followUpAllowed = false;
        st.driftSince = -1.0;
        st.driftSign = 0;
        return false;
    }
    if (st.playingSince < 0.0) {
        st.playingSince = nowMono;
    }
    if (nowMono < st.graceUntil) {
        st.driftSince = -1.0;
        st.driftSign = 0;
        return false;
    }
    if (!isfinite(localTime) || !isfinite(backendTime) || backendTime < 0.0 || !isfinite(sampleAgeSec) ||
        sampleAgeSec < 0.0 || sampleAgeSec > kMaxSampleAge) {
        return false;
    }
    double expected = backendTime + sampleAgeSec;
    double residual = localTime - expected;
    bool followUp = false;
    if (st.leadCheckPending) {
        double prevLead = st.lead;
        st.lead = std::min(kSeekLeadMax, std::max(0.0, st.lead - residual));
        st.leadCheckPending = false;
        followUp = st.followUpAllowed && fabs(residual) > kClockFollowUpThreshold &&
                   fabs(st.lead - prevLead) > 0.05;
        st.followUpAllowed = false;
    }
    bool postPlaySync = false;
    if (!followUp && st.postPlaySyncPending) {
        if ((nowMono - st.playingSince) < kClockPostPlaySettle) {
            st.driftSince = -1.0;
            st.driftSign = 0;
            return false;
        }
        st.postPlaySyncPending = false;
        if (fabs(residual) > kClockPostPlayThreshold) {
            postPlaySync = true;
        }
    }
    bool steadySync = false;
    if (!followUp && !postPlaySync) {
        if (nowMono < st.cooldownUntil) {
            st.driftSince = -1.0;
            st.driftSign = 0;
            return false;
        }
        double absRes = fabs(residual);
        if (absRes <= kClockResyncThreshold) {
            st.driftSince = -1.0;
            st.driftSign = 0;
            return false;
        }
        int sign = (residual > 0.0) ? 1 : -1;
        if (absRes > kClockResyncImmediateThreshold) {
            steadySync = true;
        } else {
            if (st.driftSign != sign || st.driftSince < 0.0) {
                st.driftSign = sign;
                st.driftSince = nowMono;
                return false;
            }
            if ((nowMono - st.driftSince) < kClockResyncPersistSeconds) {
                return false;
            }
            steadySync = true;
        }
    }
    if (!followUp && !postPlaySync && !steadySync) {
        return false;
    }
    st.postPlaySyncPending = false;
    if (!followUp) {
        st.followUpAllowed = true;
        st.cooldownUntil = nowMono + kClockResyncCooldown;
    } else {
        st.cooldownUntil = std::max(st.cooldownUntil, nowMono + kClockResyncCooldown);
    }
    st.driftSince = -1.0;
    st.driftSign = 0;
    *target = expected + st.lead;
    st.graceUntil = nowMono + kClockResyncGrace;
    st.leadCheckPending = true;
    return true;
}

bool bufferHoldStep(BufferHoldState &st, bool wantPlaying, bool backendPlayingThisTrack, bool trackEnded,
                    bool backendError, double localTime, double nowMono, double *pinTarget) {
    if (!st.active) {
        return false;
    }
    if (!wantPlaying || backendPlayingThisTrack || trackEnded || backendError) {
        st.active = false;
        return false;
    }
    if ((nowMono - st.sinceMono) >= kBufferHoldMaxSeconds) {
        st.active = false;
        return false;
    }
    if ((nowMono - st.sinceMono) < kBufferHoldSettleDelay) {
        return false;
    }
    if (st.lastPinMono >= 0.0 && (nowMono - st.lastPinMono) < kBufferHoldMinInterval) {
        return false;
    }
    if (!isfinite(localTime) || localTime <= st.targetStart + kBufferHoldThreshold) {
        return false;
    }
    st.lastPinMono = nowMono;
    *pinTarget = st.targetStart;
    return true;
}

enum class PlayStateAction { None = 0, Play = 1, Pause = 2 };
enum class BackendPlayState { Other = 0, Playing = 1, Paused = 2 };

PlayStateAction playStateAction(bool wantPlaying, bool idMatch, bool loading, BackendPlayState state,
                                double mismatchSeconds, double secondsSinceLastResend) {
    if (!idMatch || loading || mismatchSeconds < kPlayStateMismatchSeconds ||
        secondsSinceLastResend < kPlayStateResendInterval) {
        return PlayStateAction::None;
    }
    if (wantPlaying && state == BackendPlayState::Paused) {
        return PlayStateAction::Play;
    }
    if (!wantPlaying && state == BackendPlayState::Playing) {
        return PlayStateAction::Pause;
    }
    return PlayStateAction::None;
}

double sampleAgeSeconds(double sampledAt, double nowWall) {
    return sampledAt > 0.0 ? nowWall - sampledAt : 0.0;
}

bool shouldResendLoad(bool authorized, bool idMatch, bool loading, bool wantPlaying, double secondsSinceLastLoad) {
    return authorized && !idMatch && !loading && wantPlaying && secondsSinceLastLoad >= kLoadResendInterval;
}

ClockSyncState &clockSyncLocked() {
    static ClockSyncState *s = new ClockSyncState();
    return *s;
}

BufferHoldState &bufferHoldLocked() {
    static BufferHoldState *s = new BufferHoldState();
    return *s;
}

void armPlaybackSyncLocked(ClockSyncState &cs, BufferHoldState &bh, double targetStart, double nowMono,
                           bool wantPlay, bool resetHoldTimer) {
    cs.leadCheckPending = false;
    cs.followUpAllowed = false;
    cs.playingSince = -1.0;
    cs.driftSince = -1.0;
    cs.driftSign = 0;
    if (wantPlay) {
        cs.postPlaySyncPending = true;
        cs.cooldownUntil = 0.0;
        if (resetHoldTimer) {
            bh.active = true;
            bh.targetStart = targetStart;
            bh.sinceMono = nowMono;
            bh.lastPinMono = -1.0;
        }
    } else {
        cs.postPlaySyncPending = false;
        bh.active = false;
        bh.sinceMono = 0.0;
        bh.lastPinMono = -1.0;
    }
}

void clearPlaybackSyncLocked(ClockSyncState &cs, BufferHoldState &bh) {
    cs.leadCheckPending = false;
    cs.followUpAllowed = false;
    cs.postPlaySyncPending = false;
    cs.playingSince = -1.0;
    cs.driftSince = -1.0;
    cs.driftSign = 0;
    bh.active = false;
    bh.sinceMono = 0.0;
    bh.lastPinMono = -1.0;
}

// Probe sapd's native corefp-helper readiness with a bounded cache (5 s negative TTL).
bool coreFpFairPlayAvailable() {
    int st = g_corefpAvailState.load(std::memory_order_acquire);
    if (st == 1) {
        return true;
    }
    double now = monotonicSeconds();
    {
        UnfairLockGuard guard(g_probeLock);
        st = g_corefpAvailState.load(std::memory_order_relaxed);
        if (st == 1) {
            return true;
        }
        if (st == -1 && (now - g_corefpLastProbeMono) < 5.0) {
            return false;
        }
        g_corefpLastProbeMono = now;
    }
    double timeout = [NSThread isMainThread] ? 0.18 : 0.6;
    bool avail = unixnu::music::probeCoreFpFairPlayAvailable(resolveCoreFpEndpointUrl(), timeout);
    g_corefpAvailState.store(avail ? 1 : -1, std::memory_order_release);
    if (avail) {
        os_log(bridgeLog(), "OneiOS MusicBridge: sapd corefp-helper kd_fps_decrypt=ready");
    }
    return avail;
}

id invokeObjSelector(id obj, SEL sel) {
    if (!obj || !sel || ![obj respondsToSelector:sel]) {
        return nil;
    }
    return reinterpret_cast<id (*)(id, SEL)>(objc_msgSend)(obj, sel);
}

BOOL invokeBoolSelector(id obj, SEL sel) {
    if (!obj || !sel || ![obj respondsToSelector:sel]) {
        return NO;
    }
    return reinterpret_cast<BOOL (*)(id, SEL)>(objc_msgSend)(obj, sel);
}

int64_t invokeInt64Selector(id obj, SEL sel) {
    if (!obj || !sel || ![obj respondsToSelector:sel]) {
        return 0;
    }
    Method m = class_getInstanceMethod(object_getClass(obj), sel);
    if (!m) {
        return 0;
    }
    char retType[16] = {};
    method_getReturnType(m, retType, sizeof(retType));
    if (retType[0] == '@') {
        id v = reinterpret_cast<id (*)(id, SEL)>(objc_msgSend)(obj, sel);
        if ([v isKindOfClass:[NSNumber class]]) {
            return static_cast<NSNumber *>(v).longLongValue;
        }
        if ([v isKindOfClass:[NSString class]]) {
            const char *s = static_cast<NSString *>(v).UTF8String;
            return s ? atoll(s) : 0;
        }
        return 0;
    }
    if (retType[0] == 'q' || retType[0] == 'Q' || retType[0] == 'l' || retType[0] == 'L' ||
        retType[0] == 'i' || retType[0] == 'I') {
        return reinterpret_cast<int64_t (*)(id, SEL)>(objc_msgSend)(obj, sel);
    }
    return 0;
}

double invokeDoubleSelector(id obj, SEL sel) {
    if (!obj || !sel || ![obj respondsToSelector:sel]) {
        return 0.0;
    }
    Method m = class_getInstanceMethod(object_getClass(obj), sel);
    if (!m) {
        return 0.0;
    }
    char retType[16] = {};
    method_getReturnType(m, retType, sizeof(retType));
    if (retType[0] == 'd') {
        return reinterpret_cast<double (*)(id, SEL)>(objc_msgSend)(obj, sel);
    }
    if (retType[0] == 'f') {
        return static_cast<double>(reinterpret_cast<float (*)(id, SEL)>(objc_msgSend)(obj, sel));
    }
    return 0.0;
}

id safeReadObjIvar(id obj, const char *ivarName) {
    if (!obj || !ivarName) {
        return nil;
    }
    Ivar iv = class_getInstanceVariable(object_getClass(obj), ivarName);
    if (!iv) {
        return nil;
    }
    const char *enc = ivar_getTypeEncoding(iv);
    if (!enc || enc[0] != '@') {
        return nil;
    }
    return object_getIvar(obj, iv);
}

BOOL safeReadBoolIvar(id obj, const char *ivarName) {
    if (!obj || !ivarName) {
        return NO;
    }
    Ivar iv = class_getInstanceVariable(object_getClass(obj), ivarName);
    if (!iv) {
        return NO;
    }
    const char *enc = ivar_getTypeEncoding(iv);
    if (!enc || (enc[0] != 'B' && enc[0] != 'c')) {
        return NO;
    }
    const uint8_t *base = reinterpret_cast<const uint8_t *>((__bridge const void *)obj);
    return base[ivar_getOffset(iv)] != 0;
}

std::string nsToStd(NSString *s) {
    if (!s || s.length == 0) {
        return "";
    }
    const char *u = s.UTF8String;
    return u ? std::string(u) : std::string();
}

int64_t parseProtocolTypeObj(id val) {
    if (!val) {
        return -1;
    }
    if ([val isKindOfClass:[NSNumber class]]) {
        return static_cast<NSNumber *>(val).longLongValue;
    }
    if ([val isKindOfClass:[NSString class]]) {
        NSString *s = static_cast<NSString *>(val);
        if (s.length == 0) return -1;
        NSString *low = s.lowercaseString;
        if ([low isEqualToString:@"1"] || [low containsString:@"enhanced"] || [low containsString:@"fps2"]) {
            return 1;
        }
        if ([low isEqualToString:@"0"] || [low containsString:@"legacy"]) {
            return 0;
        }
        char *end = nullptr;
        long long n = strtoll(s.UTF8String, &end, 10);
        if (end && end != s.UTF8String) {
            return n;
        }
    }
    return -1;
}

int64_t syntheticTrackIdForUrl(NSString *urlStr) {
    const char *s = urlStr ? urlStr.UTF8String : "";
    uint64_t h = 1469598103934665603ULL;
    while (*s) {
        h ^= static_cast<uint8_t>(*s++);
        h *= 1099511628211ULL;
    }
    // Keep positive and distinct from real catalog Adam IDs (set bit 61).
    return static_cast<int64_t>((h & 0x1FFFFFFFFFFFFFFFULL) | (1ULL << 61));
}

void pruneSilenceCacheDir(const std::string &dirPath) {
    DIR *d = opendir(dirPath.c_str());
    if (!d) {
        return;
    }
    struct Entry {
        std::string path;
        time_t mtime;
    };
    std::vector<Entry> entries;
    while (struct dirent *ent = readdir(d)) {
        if (strncmp(ent->d_name, "silence_", 8) != 0) {
            continue;
        }
        std::string full = dirPath + "/" + ent->d_name;
        struct stat st {};
        if (lstat(full.c_str(), &st) == 0 && S_ISREG(st.st_mode)) {
            entries.push_back({full, st.st_mtime});
        }
    }
    closedir(d);
    if (entries.size() <= 16) {
        return;
    }
    std::sort(entries.begin(), entries.end(), [](const Entry &a, const Entry &b) {
        return a.mtime < b.mtime;
    });
    for (size_t i = 0; i + 16 < entries.size(); ++i) {
        unlink(entries[i].path.c_str());
    }
}

NSURL *ensureSilentWavForDuration(double seconds) {
    if (!isfinite(seconds) || seconds <= 0.5) {
        seconds = 240.0;
    } else if (seconds > 14400.0) {
        seconds = 14400.0;
    }
    uint32_t tenths = static_cast<uint32_t>(llround(seconds * 10.0));
    if (tenths < 5) {
        tenths = 5;
    }
    constexpr uint32_t kSampleRate = 8000;
    uint32_t dataBytes = tenths * (kSampleRate / 10);
    uint32_t totalBytes = 44 + dataBytes;

    NSString *nsDir = [NSTemporaryDirectory() stringByAppendingPathComponent:@"oneios-music-bridge"];
    [[NSFileManager defaultManager] createDirectoryAtPath:nsDir withIntermediateDirectories:YES attributes:nil error:nil];
    std::string dirPath = nsToStd(nsDir);
    if (dirPath.empty()) {
        return nil;
    }

    std::string wavPath = dirPath + "/silence_" + std::to_string(tenths) + ".wav";
    struct stat fileSt {};
    if (lstat(wavPath.c_str(), &fileSt) == 0 && S_ISREG(fileSt.st_mode) &&
        static_cast<uint64_t>(fileSt.st_size) == totalBytes) {
        return [NSURL fileURLWithPath:[NSString stringWithUTF8String:wavPath.c_str()]];
    }

    std::string tmpTpl = dirPath + "/.tmp_XXXXXX";
    std::vector<char> tplBuf(tmpTpl.begin(), tmpTpl.end());
    tplBuf.push_back('\0');
    int fd = mkstemp(tplBuf.data());
    if (fd < 0) {
        return nil;
    }
    fchmod(fd, 0600);

    uint8_t header[44];
    uint32_t riffChunkSize = 36 + dataBytes;
    uint32_t fmtSize = 16;
    uint16_t audioFmt = 1;
    uint16_t numChannels = 1;
    uint32_t byteRate = kSampleRate;
    uint16_t blockAlign = 1;
    uint16_t bitsPerSample = 8;
    memcpy(header + 0, "RIFF", 4);
    memcpy(header + 4, &riffChunkSize, 4);
    memcpy(header + 8, "WAVEfmt ", 8);
    memcpy(header + 16, &fmtSize, 4);
    memcpy(header + 20, &audioFmt, 2);
    memcpy(header + 22, &numChannels, 2);
    memcpy(header + 24, &kSampleRate, 4);
    memcpy(header + 28, &byteRate, 4);
    memcpy(header + 32, &blockAlign, 2);
    memcpy(header + 34, &bitsPerSample, 2);
    memcpy(header + 36, "data", 4);
    memcpy(header + 40, &dataBytes, 4);

    bool ok = (write(fd, header, sizeof(header)) == sizeof(header));
    std::vector<uint8_t> chunk(std::min<uint32_t>(dataBytes, 65536u), 0x80u);
    uint32_t remaining = dataBytes;
    while (ok && remaining > 0) {
        uint32_t piece = std::min<uint32_t>(remaining, static_cast<uint32_t>(chunk.size()));
        ssize_t w = write(fd, chunk.data(), piece);
        if (w != static_cast<ssize_t>(piece)) {
            ok = false;
            break;
        }
        remaining -= piece;
    }
    close(fd);
    if (!ok || rename(tplBuf.data(), wavPath.c_str()) != 0) {
        unlink(tplBuf.data());
        if (lstat(wavPath.c_str(), &fileSt) != 0 || static_cast<uint64_t>(fileSt.st_size) != totalBytes) {
            return nil;
        }
    }
    pruneSilenceCacheDir(dirPath);
    return [NSURL fileURLWithPath:[NSString stringWithUTF8String:wavPath.c_str()]];
}

unixnu::music::MusicFairPlayController *getOrCreateFairPlayController() {
    if (auto *p = g_fpPtr.load(std::memory_order_acquire)) {
        return p;
    }
    UnfairLockGuard guard(g_fpInitLock);
    if (auto *p = g_fpPtr.load(std::memory_order_relaxed)) {
        return p;
    }
    unixnu::music::FairPlayConfig cfg;
    cfg.corefpSocketPath = resolveCoreFpEndpointUrl();
    if (const char *v = getenv("ONEIOS_MUSIC_QUALITY"); v && v[0] != '\0') {
        cfg.qualityPreference = v;
    }
    NSString *logFile = [NSTemporaryDirectory() stringByAppendingPathComponent:@"oneios-music-bridge.log"];
    cfg.logPath = nsToStd(logFile);
    auto *ctrl = new unixnu::music::MusicFairPlayController(cfg);
    ctrl->setAppFinishedLaunching(true);
    ctrl->warmup();
    g_fpPtr.store(ctrl, std::memory_order_release);
    os_log(bridgeLog(), "OneiOS MusicBridge: started MusicFairPlayController (endpoint=%{public}s)",
           cfg.corefpSocketPath.c_str());
    return ctrl;
}

void sendTerminationStopOnce() {
    g_terminating.store(true, std::memory_order_release);
    bool expected = false;
    if (!g_terminationStopSent.compare_exchange_strong(expected, true, std::memory_order_acq_rel)) {
        return;
    }
    {
        UnfairLockGuard guard(g_lock);
        g_activeTrackID = 0;
        g_activeHlsUrl.clear();
        g_activeIsLive = false;
        weakStateLocked().activePlayerItem = nil;
        g_hasSentPlayState = false;
        g_lastSentPlaying = false;
        g_playMismatchSinceMono = 0.0;
        clearPlaybackSyncLocked(clockSyncLocked(), bufferHoldLocked());
    }
    if (auto *fp = g_fpPtr.load(std::memory_order_acquire)) {
        fp->shutdown();
    }
}

bool isAppleMusicHlsUrl(NSURL *url) {
    if (!url || url.isFileURL) {
        return false;
    }
    NSString *scheme = url.scheme.lowercaseString;
    if (![scheme isEqualToString:@"https"] && ![scheme isEqualToString:@"http"]) {
        return false;
    }
    NSString *host = url.host.lowercaseString ?: @"";
    NSString *path = url.path.lowercaseString ?: @"";
    NSString *abs = url.absoluteString.lowercaseString ?: @"";
    if ([path hasSuffix:@".m3u8"] || [abs containsString:@".m3u8"]) {
        if ([host containsString:@"apple.com"] || [host containsString:@"mzstatic.com"] ||
            [host containsString:@"itunes"] || [host containsString:@"aod"] ||
            [host containsString:@"mvod"] || [host containsString:@"akamaized.net"] ||
            [host containsString:@"apple-dns"]) {
            return true;
        }
    }
    return false;
}

int64_t resolveAdamIDFromItem(id item) {
    if (!item) {
        return 0;
    }
    int64_t idVal = invokeInt64Selector(item, sel_registerName("storeSubscriptionAdamID"));
    if (idVal <= 0) {
        idVal = invokeInt64Selector(item, sel_registerName("storeItemInt64ID"));
    }
    if (idVal <= 0) {
        idVal = invokeInt64Selector(item, sel_registerName("_keyServerAdamID"));
    }
    if (idVal <= 0) {
        idVal = invokeInt64Selector(item, sel_registerName("storeAdamID"));
    }
    return idVal;
}

void populateMetaFromLoadResult(id loadResult, OneiOSBridgedTrackMeta *meta) {
    if (!loadResult || !meta) {
        return;
    }
    id assetUrl = invokeObjSelector(loadResult, sel_registerName("assetURL"));
    if ([assetUrl isKindOfClass:[NSURL class]] && static_cast<NSURL *>(assetUrl).absoluteString.length > 0 &&
        meta.hlsUrl.length == 0) {
        meta.hlsUrl = static_cast<NSURL *>(assetUrl).absoluteString;
    }
    id certUrl = invokeObjSelector(loadResult, sel_registerName("streamingKeyCertificateURL"));
    if ([certUrl isKindOfClass:[NSURL class]] && static_cast<NSURL *>(certUrl).absoluteString.length > 0) {
        meta.certUrl = static_cast<NSURL *>(certUrl).absoluteString;
    }
    id ksmUrl = invokeObjSelector(loadResult, sel_registerName("streamingKeyServerURL"));
    if ([ksmUrl isKindOfClass:[NSURL class]] && static_cast<NSURL *>(ksmUrl).absoluteString.length > 0) {
        meta.ksmUrl = static_cast<NSURL *>(ksmUrl).absoluteString;
    }
    int64_t ksId = invokeInt64Selector(loadResult, sel_registerName("streamingKeyAdamID"));
    if (ksId > 0) {
        meta.keyServerAdamID = ksId;
    }
    id protoObj = invokeObjSelector(loadResult, sel_registerName("keyServerProtocolType"));
    int64_t proto = parseProtocolTypeObj(protoObj);
    if (proto >= 0) {
        meta.keyServerProtocolType = proto;
    }
    if ([loadResult respondsToSelector:sel_registerName("isiTunesStoreStream")]) {
        meta.isStoreKeyServer = invokeBoolSelector(loadResult, sel_registerName("isiTunesStoreStream"));
    }
}

void populateMetaFromItem(id item, OneiOSBridgedTrackMeta *meta) {
    if (!item || !meta) {
        return;
    }
    int64_t itemID = invokeInt64Selector(item, sel_registerName("storeItemInt64ID"));
    int64_t subID = invokeInt64Selector(item, sel_registerName("storeSubscriptionAdamID"));
    if (itemID > 0 && subID > 0 && itemID != subID) {
        meta.secondaryAdamID = itemID;
    }
    if (meta.keyServerAdamID <= 0) {
        int64_t ks = invokeInt64Selector(item, sel_registerName("_keyServerAdamID"));
        if (ks > 0) {
            meta.keyServerAdamID = ks;
        }
    }
    if (!meta.storeRequestContext) {
        // MPCModelGenericAVItem stores its ICStoreRequestContext in `__storeRequestContext` (double underscore).
        id ctx = safeReadObjIvar(item, "__storeRequestContext");
        if (!ctx) ctx = safeReadObjIvar(item, "_storeRequestContext");
        if (!ctx) ctx = invokeObjSelector(item, sel_registerName("storeRequestContext"));
        if (ctx) {
            meta.storeRequestContext = ctx;
        }
    }
    if (meta.certUrl.length == 0) {
        id cert = safeReadObjIvar(item, "_streamingKeyCertificateURL");
        if ([cert isKindOfClass:[NSURL class]] && static_cast<NSURL *>(cert).absoluteString.length > 0) {
            meta.certUrl = static_cast<NSURL *>(cert).absoluteString;
        }
    }
    if (meta.ksmUrl.length == 0) {
        id ksm = safeReadObjIvar(item, "_streamingKeyServerURL");
        if ([ksm isKindOfClass:[NSURL class]] && static_cast<NSURL *>(ksm).absoluteString.length > 0) {
            meta.ksmUrl = static_cast<NSURL *>(ksm).absoluteString;
        }
    }
    if (safeReadBoolIvar(item, "_radioStreamPlayback")) {
        meta.isLiveStream = YES;
    }
    id liveNum = safeReadObjIvar(item, "_playerItemIsAlwaysLive");
    if ([liveNum isKindOfClass:[NSNumber class]] && static_cast<NSNumber *>(liveNum).boolValue) {
        meta.isLiveStream = YES;
    }
    id hlsInfo = invokeObjSelector(item, sel_registerName("hlsAssetInfo"));
    if (!hlsInfo) {
        id storeAsset = safeReadObjIvar(item, "_storeAsset");
        if (storeAsset) {
            hlsInfo = invokeObjSelector(storeAsset, sel_registerName("hlsAssetInfo"));
        }
    }
    if (hlsInfo) {
        NSURL *cert = invokeObjSelector(hlsInfo, sel_registerName("keyCertificateURL"));
        if ([cert isKindOfClass:[NSURL class]] && cert.absoluteString.length > 0 && meta.certUrl.length == 0) {
            meta.certUrl = cert.absoluteString;
        }
        NSURL *ksm = invokeObjSelector(hlsInfo, sel_registerName("keyServerURL"));
        if ([ksm isKindOfClass:[NSURL class]] && ksm.absoluteString.length > 0 && meta.ksmUrl.length == 0) {
            meta.ksmUrl = ksm.absoluteString;
        }
        if (meta.keyServerAdamID <= 0) {
            int64_t ksId = invokeInt64Selector(hlsInfo, sel_registerName("keyServerAdamID"));
            if (ksId > 0) {
                meta.keyServerAdamID = ksId;
            }
        }
        if (meta.keyServerProtocolType < 0) {
            int64_t proto = parseProtocolTypeObj(invokeObjSelector(hlsInfo, sel_registerName("keyServerProtocolType")));
            if (proto >= 0) {
                meta.keyServerProtocolType = proto;
            }
        }
    }
}

void copyBridgedAssociations(id src, id dst) {
    if (!src || !dst) return;
    OneiOSBridgedTrackMeta *meta = objc_getAssociatedObject(src, kBridgedTrackMetaKey);
    if (meta) {
        objc_setAssociatedObject(dst, kBridgedTrackMetaKey, meta, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
    }
    if (NSNumber *tid = objc_getAssociatedObject(src, kBridgedTrackIDKey)) {
        objc_setAssociatedObject(dst, kBridgedTrackIDKey, tid, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
    }
    if (NSNumber *adam = objc_getAssociatedObject(src, kBridgedAdamIDKey)) {
        objc_setAssociatedObject(dst, kBridgedAdamIDKey, adam, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
    }
    if (NSNumber *dur = objc_getAssociatedObject(src, kBridgedDurationKey)) {
        objc_setAssociatedObject(dst, kBridgedDurationKey, dur, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
    }
}

void activateBridgedPlayerItem(AVPlayerItem *pi, bool wantPlay, bool isResend = false) {
    if (!pi) {
        return;
    }
    OneiOSBridgedTrackMeta *meta = objc_getAssociatedObject(pi, kBridgedTrackMetaKey);
    if (!meta || meta.hlsUrl.length == 0) {
        return;
    }
    NSNumber *trackIdNum = objc_getAssociatedObject(pi, kBridgedTrackIDKey);
    NSNumber *adamNum = objc_getAssociatedObject(pi, kBridgedAdamIDKey);
    NSNumber *durNum = objc_getAssociatedObject(pi, kBridgedDurationKey);
    int64_t adamID = adamNum ? adamNum.longLongValue : 0;
    int64_t trackID = (trackIdNum && trackIdNum.longLongValue > 0)
                          ? trackIdNum.longLongValue
                          : (adamID > 0 ? adamID : syntheticTrackIdForUrl(meta.hlsUrl));
    double dur = durNum ? durNum.doubleValue : (meta.isLiveStream ? 3600.0 : 240.0);
    std::string hls = nsToStd(meta.hlsUrl);

    double startSec = meta.isLiveStream ? 0.0 : CMTimeGetSeconds(pi.currentTime);
    if (!isfinite(startSec) || startSec < 0.0) {
        startSec = 0.0;
    }
    float vol = 1.0f;
    bool needToggleOnly = false;
    {
        UnfairLockGuard guard(g_lock);
        double now = monotonicSeconds();
        bool sameItem = (g_activeTrackID == trackID && weakStateLocked().activePlayerItem == pi && g_activeHlsUrl == hls);
        if (!isResend && sameItem && g_hasSentPlayState) {
            if (g_lastSentPlaying != wantPlay) {
                g_lastSentPlaying = wantPlay;
                g_seekGraceUntilMono = now + 0.5;
                g_playMismatchSinceMono = 0.0;
                if (wantPlay) {
                    g_targetStartSec = startSec;
                }
                armPlaybackSyncLocked(clockSyncLocked(), bufferHoldLocked(), g_targetStartSec, now, wantPlay, wantPlay);
                needToggleOnly = true;
            } else {
                return;
            }
        } else {
            if (isResend && sameItem && bufferHoldLocked().active) {
                startSec = g_targetStartSec;
            }
            g_activeTrackID = trackID;
            g_activeHlsUrl = hls;
            g_activeIsLive = (meta.isLiveStream != NO);
            weakStateLocked().activePlayerItem = pi;
            g_lastSentPlaying = wantPlay;
            g_hasSentPlayState = true;
            g_targetStartSec = startSec;
            g_seekGraceUntilMono = now + 0.9;
            g_lastLoadSentMono = now;
            g_playMismatchSinceMono = 0.0;
            bool resetHoldTimer = !isResend || !sameItem;
            armPlaybackSyncLocked(clockSyncLocked(), bufferHoldLocked(), startSec, now, wantPlay,
                                  !meta.isLiveStream && resetHoldTimer);
            vol = g_desiredVolume;
        }
    }

    if (g_terminating.load(std::memory_order_acquire)) {
        return;
    }
    auto *fp = getOrCreateFairPlayController();
    if (!fp) {
        return;
    }
    if (needToggleOnly) {
        if (wantPlay) fp->play();
        else fp->pause();
        return;
    }

    unixnu::music::FairPlayTrackRequest req;
    req.adamId = std::to_string(trackID);
    if (meta.keyServerAdamID > 0) {
        req.keyServerAdamId = std::to_string(meta.keyServerAdamID);
    } else if (adamID > 0) {
        req.keyServerAdamId = std::to_string(adamID);
    }
    if (meta.secondaryAdamID > 0) {
        req.secondaryAdamId = std::to_string(meta.secondaryAdamID);
    }
    req.hlsUrl = hls;
    req.certUrl = nsToStd(meta.certUrl);
    req.ksmUrl = nsToStd(meta.ksmUrl);
    req.keyServerProtocolType = meta.keyServerProtocolType;
    req.isStoreKeyServer = (meta.isStoreKeyServer != NO);
    req.durationSec = dur;
    req.startTimeSec = startSec;
    req.play = wantPlay;
    req.volume = static_cast<double>(vol);
    req.storeRequestContext = meta.storeRequestContext;

    os_log(bridgeLog(), "OneiOS MusicBridge: loadPlay id=%lld adam=%lld live=%d dur=%.1fs play=%d hls=%{public}s",
           static_cast<long long>(trackID), static_cast<long long>(adamID), meta.isLiveStream ? 1 : 0, dur,
           wantPlay ? 1 : 0, hls.c_str());
    fp->loadPlay(req);
}

void stopActiveIfObserved(AVPlayer *player, AVPlayerItem *prevItem, bool rateZero) {
    bool shouldStop = false;
    {
        UnfairLockGuard guard(g_lock);
        AVPlayer *obs = weakStateLocked().observedPlayer;
        if (obs == nil || player != obs) {
            return;
        }
        AVPlayerItem *activeItem = weakStateLocked().activePlayerItem;
        AVPlayerItem *cur = player.currentItem;
        if (g_activeTrackID != 0 &&
            (cur != nil || prevItem == activeItem || activeItem == nil || rateZero)) {
            g_activeTrackID = 0;
            g_activeHlsUrl.clear();
            g_activeIsLive = false;
            weakStateLocked().activePlayerItem = nil;
            g_hasSentPlayState = false;
            g_lastSentPlaying = false;
            g_playMismatchSinceMono = 0.0;
            clearPlaybackSyncLocked(clockSyncLocked(), bufferHoldLocked());
            shouldStop = true;
        }
    }
    if (shouldStop && !g_terminating.load(std::memory_order_acquire)) {
        if (auto *fp = g_fpPtr.load(std::memory_order_acquire)) {
            fp->stop();
        }
    }
}

void notifyPlayerRate(AVPlayer *player, float newRate) {
    if (!player) {
        return;
    }
    bool playing = (newRate > 0.01f);
    AVPlayerItem *cur = player.currentItem;
    OneiOSBridgedTrackMeta *meta = cur ? objc_getAssociatedObject(cur, kBridgedTrackMetaKey) : nil;
    if (!meta || meta.hlsUrl.length == 0) {
        // Guard against foreign AVPlayerLooper instances (animated album artwork) stopping bridged audio.
        bool isMPItem = cur && (objc_getAssociatedObject(cur, kMPAVPlayerItemKey) != nil);
        {
            UnfairLockGuard guard(g_lock);
            if (weakStateLocked().observedPlayer == nil && isMPItem) {
                weakStateLocked().observedPlayer = player;
            }
        }
        stopActiveIfObserved(player, nil, !playing);
        return;
    }
    {
        UnfairLockGuard guard(g_lock);
        weakStateLocked().observedPlayer = player;
    }
    activateBridgedPlayerItem(cur, playing);
}

void forwardVolume(float vol) {
    if (!isfinite(vol)) {
        return;
    }
    float clamped = std::clamp(vol, 0.0f, 1.0f);
    {
        UnfairLockGuard guard(g_lock);
        if (fabsf(g_desiredVolume - clamped) < 0.002f) {
            return;
        }
        g_desiredVolume = clamped;
        if (g_activeTrackID <= 0) {
            return;
        }
    }
    if (!g_terminating.load(std::memory_order_acquire)) {
        if (auto *fp = g_fpPtr.load(std::memory_order_acquire)) {
            fp->setVolume(static_cast<double>(clamped));
        }
    }
}

// --- Method hooks -----------------------------------------------------------

using IMP_Void = void (*)(id, SEL);
using IMP_Bool = BOOL (*)(id, SEL);
using IMP_Int64 = int64_t (*)(id, SEL);
using IMP_Obj1 = void (*)(id, SEL, id);
using IMP_LoadTaskComp = void (*)(id, SEL, id, id);
using IMP_CachableAsset = id (*)(id, SEL, NSURL *, BOOL, NSDictionary *);
using IMP_PrepareHLS = void (*)(id, SEL, id, id, id, id, id, unsigned long long, BOOL);
using IMP_PrepareLease2 = void (*)(id, SEL, BOOL, id);
using IMP_PrepareLease3 = void (*)(id, SEL, BOOL, BOOL, id);
using IMP_LeaseReq = void (*)(id, SEL, id, id);
using IMP_ImportKB2 = void (*)(id, SEL, id, id);
using IMP_ImportKB3 = void (*)(id, SEL, id, id, id);
using IMP_UrlAssetCls = id (*)(id, SEL, NSURL *, NSDictionary *);
typedef NS_RETURNS_RETAINED id (*IMP_UrlAssetInit)(__attribute__((ns_consumed)) id, SEL, NSURL *, NSDictionary *);
typedef NS_RETURNS_RETAINED id (*IMP_PlayerItemInit)(__attribute__((ns_consumed)) id, SEL, AVAsset *, NSArray<NSString *> *);
using IMP_Seek = void (*)(id, SEL, CMTime, CMTime, CMTime, void (^)(BOOL));
using IMP_Float = void (*)(id, SEL, float);
using IMP_ReplaceItem = void (*)(id, SEL, AVPlayerItem *);

IMP_LoadTaskComp g_orig_MPC_loadWithTaskComp = nullptr;
IMP_LoadTaskComp g_orig_MP_loadWithTaskComp = nullptr;
IMP_CachableAsset g_orig_MPC_cachableAsset = nullptr;
IMP_PrepareHLS g_orig_MPC_prepareHLS = nullptr;
IMP_Void g_orig_MPC_didBecomeActive = nullptr;
IMP_Void g_orig_MPC_didResignActive = nullptr;
IMP_Void g_orig_MP_didBecomeActive = nullptr;
IMP_Void g_orig_MP_didResignActive = nullptr;

// Lease prevention hooks (active only when corefp-helper is available)
IMP_Bool g_orig_MPC_shouldPrevent = nullptr;
IMP_Int64 g_orig_MPC_preventionState = nullptr;
IMP_PrepareLease3 g_orig_MPC_prepareLease3 = nullptr;
IMP_PrepareLease2 g_orig_MPC_prepareLease2 = nullptr;
IMP_LeaseReq g_orig_LeaseCtrl_request = nullptr;
IMP_LeaseReq g_orig_LeaseMgr_prepare = nullptr;
IMP_Bool g_orig_LeaseStatus_takenPrev = nullptr;
IMP_Bool g_orig_LeaseStatus_hasOnline = nullptr;
IMP_ImportKB3 g_orig_FP_importKBLease = nullptr;
IMP_ImportKB2 g_orig_FP_importKB = nullptr;

IMP_UrlAssetCls g_orig_AVURLAsset_class = nullptr;
IMP_UrlAssetInit g_orig_AVURLAsset_init = nullptr;
IMP_Obj1 g_orig_CKS_addRecipient = nullptr;
IMP_PlayerItemInit g_orig_AVPlayerItem_init = nullptr;
IMP_Seek g_orig_AVPlayerItem_seek = nullptr;
IMP_Float g_orig_AVPlayer_setRate = nullptr;
IMP_Void g_orig_AVPlayer_play = nullptr;
IMP_Void g_orig_AVPlayer_pause = nullptr;
IMP_Float g_orig_AVPlayer_setVolume = nullptr;
IMP_ReplaceItem g_orig_AVPlayer_replaceCurrentItem = nullptr;
IMP_ReplaceItem g_orig_AVQueuePlayer_replaceCurrentItem = nullptr;
IMP_Void g_orig_AVQueuePlayer_advanceToNextItem = nullptr;
IMP_Void g_orig_AVQueuePlayer_removeAllItems = nullptr;
IMP_Float g_orig_MPC_setRelVol = nullptr;

id createSilentAssetForHlsUrl(id item, NSURL *url, id (^createSilent)(NSURL *silentURL)) {
    if (tl_creatingSilentAsset > 0 || !url || url.isFileURL || !coreFpFairPlayAvailable()) {
        return nil;
    }
    int64_t adamID = resolveAdamIDFromItem(item);
    double dur = item ? invokeDoubleSelector(item, sel_registerName("durationFromExternalMetadata")) : 0.0;
    OneiOSBridgedTrackMeta *meta = item ? objc_getAssociatedObject(item, kBridgedTrackMetaKey) : nil;
    if (!meta) {
        meta = [[OneiOSBridgedTrackMeta alloc] init];
    }
    meta.hlsUrl = url.absoluteString;
    populateMetaFromItem(item, meta);
    if (dur <= 0.5) {
        dur = meta.isLiveStream ? 3600.0 : 240.0;
    }
    NSURL *silentURL = ensureSilentWavForDuration(dur + 1.0);
    if (!silentURL) {
        return nil;
    }
    int64_t trackID = (adamID > 0) ? adamID : syntheticTrackIdForUrl(meta.hlsUrl);

    ++tl_creatingSilentAsset;
    id silentAsset = createSilent(silentURL);
    --tl_creatingSilentAsset;
    if (!silentAsset) {
        return nil;
    }
    objc_setAssociatedObject(silentAsset, kBridgedTrackMetaKey, meta, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
    objc_setAssociatedObject(silentAsset, kBridgedTrackIDKey, @(trackID), OBJC_ASSOCIATION_RETAIN_NONATOMIC);
    objc_setAssociatedObject(silentAsset, kBridgedAdamIDKey, @(adamID), OBJC_ASSOCIATION_RETAIN_NONATOMIC);
    objc_setAssociatedObject(silentAsset, kBridgedDurationKey, @(dur), OBJC_ASSOCIATION_RETAIN_NONATOMIC);
    if (item) {
        copyBridgedAssociations(silentAsset, item);
    }
    os_log(bridgeLog(), "OneiOS MusicBridge: intercepted HLS asset id=%lld adam=%lld live=%d dur=%.1fs url=%{public}s",
           static_cast<long long>(trackID), static_cast<long long>(adamID), meta.isLiveStream ? 1 : 0, dur,
           url.absoluteString.UTF8String ?: "");
    return silentAsset;
}

id swz_MPC_cachableAsset(id self, SEL _cmd, NSURL *url, BOOL isHLS, NSDictionary *options) {
    if (tl_creatingSilentAsset == 0 && url && !url.isFileURL && (isHLS || isAppleMusicHlsUrl(url))) {
        id bridged = createSilentAssetForHlsUrl(self, url, ^id(NSURL *silentURL) {
            return g_orig_MPC_cachableAsset(self, _cmd, silentURL, NO, nil);
        });
        if (bridged) {
            return bridged;
        }
    }
    return g_orig_MPC_cachableAsset(self, _cmd, url, isHLS, options);
}

void swz_MPC_prepareHLS(id self, SEL _cmd, id asset, id loadResult, id destURL, id storeCtx, id urlBag,
                        unsigned long long accountID, BOOL isStoreKeyServer) {
    OneiOSBridgedTrackMeta *meta = asset ? objc_getAssociatedObject(asset, kBridgedTrackMetaKey) : nil;
    if (!meta) {
        meta = objc_getAssociatedObject(self, kBridgedTrackMetaKey);
    }
    if (meta) {
        populateMetaFromLoadResult(loadResult, meta);
        populateMetaFromItem(self, meta);
        if (storeCtx) {
            meta.storeRequestContext = storeCtx;
        }
        meta.isStoreKeyServer = isStoreKeyServer;
        if (asset) {
            copyBridgedAssociations(self, asset);
            objc_setAssociatedObject(asset, kBridgedTrackMetaKey, meta, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
        }
        objc_setAssociatedObject(self, kBridgedTrackMetaKey, meta, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
        os_log(bridgeLog(),
               "OneiOS MusicBridge: captured HLS loadResult metadata (cert=%d ksm=%d ctx=%d ksAdam=%lld) and skipped native AVContentKeySession",
               meta.certUrl.length > 0 ? 1 : 0, meta.ksmUrl.length > 0 ? 1 : 0,
               meta.storeRequestContext ? 1 : 0, static_cast<long long>(meta.keyServerAdamID));
        return;
    }
    g_orig_MPC_prepareHLS(self, _cmd, asset, loadResult, destURL, storeCtx, urlBag, accountID, isStoreKeyServer);
}

void runLoadWithTaskComp(IMP_LoadTaskComp orig, id self, SEL _cmd, id task, id completion) {
    id prev = tl_loadingMPAVItem;
    tl_loadingMPAVItem = self;
    id wrappedComp = completion;
    if (completion) {
        void (^origComp)(id, id) = [completion copy];
        id itemRef = self;
        wrappedComp = [^(id a, id b) {
            AVPlayerItem *pi = invokeObjSelector(itemRef, sel_registerName("playerItem"));
            if (pi) {
                objc_setAssociatedObject(pi, kMPAVPlayerItemKey, @YES, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
                copyBridgedAssociations(itemRef, pi);
            }
            origComp(a, b);
        } copy];
    }
    orig(self, _cmd, task, wrappedComp);
    tl_loadingMPAVItem = prev;
}

void swz_MPC_loadWithTaskComp(id self, SEL _cmd, id task, id completion) {
    runLoadWithTaskComp(g_orig_MPC_loadWithTaskComp, self, _cmd, task, completion);
}

void swz_MP_loadWithTaskComp(id self, SEL _cmd, id task, id completion) {
    runLoadWithTaskComp(g_orig_MP_loadWithTaskComp, self, _cmd, task, completion);
}

void handleItemDidBecomeActive(id self) {
    AVPlayerItem *pi = invokeObjSelector(self, sel_registerName("playerItem"));
    if (!pi) return;
    objc_setAssociatedObject(pi, kMPAVPlayerItemKey, @YES, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
    copyBridgedAssociations(self, pi);
    OneiOSBridgedTrackMeta *meta = objc_getAssociatedObject(pi, kBridgedTrackMetaKey);
    if (!meta || meta.hlsUrl.length == 0) {
        // Non-bridged local item became active: stop any active bridged track.
        bool shouldStop = false;
        {
            UnfairLockGuard guard(g_lock);
            if (g_activeTrackID != 0) {
                g_activeTrackID = 0;
                g_activeHlsUrl.clear();
                g_activeIsLive = false;
                weakStateLocked().activePlayerItem = nil;
                g_hasSentPlayState = false;
                g_lastSentPlaying = false;
                g_playMismatchSinceMono = 0.0;
                clearPlaybackSyncLocked(clockSyncLocked(), bufferHoldLocked());
                shouldStop = true;
            }
        }
        if (shouldStop && !g_terminating.load(std::memory_order_acquire)) {
            if (auto *fp = g_fpPtr.load(std::memory_order_acquire)) {
                fp->stop();
            }
        }
        return;
    }
    populateMetaFromItem(self, meta);
    bool wantPlay = true;
    {
        UnfairLockGuard guard(g_lock);
        AVPlayer *obs = weakStateLocked().observedPlayer;
        if (obs != nil) {
            wantPlay = (obs.rate > 0.01f);
        }
    }
    activateBridgedPlayerItem(pi, wantPlay);
}

void handleItemDidResignActive(id self) {
    AVPlayerItem *pi = invokeObjSelector(self, sel_registerName("playerItem"));
    if (!pi) return;
    UnfairLockGuard guard(g_lock);
    if (weakStateLocked().activePlayerItem == pi) {
        weakStateLocked().activePlayerItem = nil;
    }
}

void swz_MPC_didBecomeActive(id self, SEL _cmd) {
    g_orig_MPC_didBecomeActive(self, _cmd);
    handleItemDidBecomeActive(self);
}

void swz_MPC_didResignActive(id self, SEL _cmd) {
    g_orig_MPC_didResignActive(self, _cmd);
    handleItemDidResignActive(self);
}

void swz_MP_didBecomeActive(id self, SEL _cmd) {
    g_orig_MP_didBecomeActive(self, _cmd);
    handleItemDidBecomeActive(self);
}

void swz_MP_didResignActive(id self, SEL _cmd) {
    g_orig_MP_didResignActive(self, _cmd);
    handleItemDidResignActive(self);
}

// --- Lease prevention hooks (prevent local fairplayd keybag check from blocking MusicFairPlayController) ---

BOOL swz_MPC_shouldPrevent(id self, SEL _cmd) {
    if (coreFpFairPlayAvailable()) {
        return NO;
    }
    return g_orig_MPC_shouldPrevent(self, _cmd);
}

int64_t swz_MPC_preventionState(id self, SEL _cmd) {
    if (coreFpFairPlayAvailable()) {
        return 0;
    }
    return g_orig_MPC_preventionState(self, _cmd);
}

id wrapErrorOnlyCompletion(id completion, const char *label) {
    if (!completion) return nil;
    void (^orig)(NSError *) = [completion copy];
    return [^(NSError *err) {
        if (err && coreFpFairPlayAvailable()) {
            os_log(bridgeLog(), "OneiOS MusicBridge: %{public}s ignored local FairPlay/lease error %{public}@/%ld (corefp-helper active)",
                   label, err.domain ?: @"?", static_cast<long>(err.code));
            orig(nil);
            return;
        }
        orig(err);
    } copy];
}

void swz_MPC_prepareLease3(id self, SEL _cmd, BOOL req, BOOL sent, id completion) {
    g_orig_MPC_prepareLease3(self, _cmd, req, sent, wrapErrorOnlyCompletion(completion, "prepareLease3"));
}

void swz_MPC_prepareLease2(id self, SEL _cmd, BOOL req, id completion) {
    g_orig_MPC_prepareLease2(self, _cmd, req, wrapErrorOnlyCompletion(completion, "prepareLease2"));
}

void swz_LeaseCtrl_request(id self, SEL _cmd, id item, id completion) {
    g_orig_LeaseCtrl_request(self, _cmd, item, wrapErrorOnlyCompletion(completion, "MPCLeaseController"));
}

void swz_LeaseMgr_prepare(id self, SEL _cmd, id account, id completion) {
    g_orig_LeaseMgr_prepare(self, _cmd, account, wrapErrorOnlyCompletion(completion, "_MPCLeaseManager"));
}

BOOL swz_LeaseStatus_takenPrev(id self, SEL _cmd) {
    if (coreFpFairPlayAvailable()) {
        return NO;
    }
    return g_orig_LeaseStatus_takenPrev(self, _cmd);
}

BOOL swz_LeaseStatus_hasOnline(id self, SEL _cmd) {
    if (coreFpFairPlayAvailable()) {
        return YES;
    }
    return g_orig_LeaseStatus_hasOnline(self, _cmd);
}

static void appendBridgeDiagLine(NSString *line);

// --- Native libCoreFP.so + libCoreADI.so Subscription FairPlay bridge (sapd POST /corefp/rpc) ---

struct CoreFpRpcHdr {
    uint32_t magic;
    uint16_t version;
    uint16_t opcode;
    uint32_t status;
    uint32_t session_id;
    uint32_t payload_len;
    uint32_t reserved;
};

static bool coreFpRpcCall(uint16_t opcode, uint32_t sessionId, const void *payload, uint32_t payloadLen,
                          uint32_t *outStatus, uint32_t *outSid, std::vector<uint8_t> *outBody) {
    if (outStatus) *outStatus = 6;
    if (outSid) *outSid = 0;
    if (outBody) outBody->clear();

    int fd = socket(AF_INET, SOCK_STREAM, 0);
    if (fd < 0) return false;
    int one = 1;
    setsockopt(fd, SOL_SOCKET, SO_NOSIGPIPE, &one, sizeof(one));
    struct timeval tv {};
    tv.tv_sec = 10;
    setsockopt(fd, SOL_SOCKET, SO_RCVTIMEO, &tv, sizeof(tv));
    setsockopt(fd, SOL_SOCKET, SO_SNDTIMEO, &tv, sizeof(tv));

    struct sockaddr_in addr {};
    addr.sin_family = AF_INET;
    addr.sin_port = htons(8099);
    addr.sin_addr.s_addr = htonl(INADDR_LOOPBACK);
    if (connect(fd, reinterpret_cast<struct sockaddr *>(&addr), sizeof(addr)) != 0) {
        close(fd);
        return false;
    }

    CoreFpRpcHdr req {};
    req.magic = 0x43465031u;
    req.version = 1;
    req.opcode = opcode;
    req.session_id = sessionId;
    req.payload_len = payloadLen;

    size_t bodyLen = sizeof(req) + payloadLen;
    char hdr[256];
    int hlen = snprintf(hdr, sizeof(hdr),
                        "POST /corefp/rpc HTTP/1.1\r\nHost: 127.0.0.1:8099\r\nContent-Type: application/octet-stream\r\n"
                        "Content-Length: %zu\r\nConnection: close\r\n\r\n",
                        bodyLen);
    if (hlen <= 0 || static_cast<size_t>(hlen) >= sizeof(hdr)) {
        close(fd);
        return false;
    }
    auto sendAll = [&](const void *p, size_t n) -> bool {
        const uint8_t *b = static_cast<const uint8_t *>(p);
        size_t off = 0;
        while (off < n) {
            ssize_t w = send(fd, b + off, n - off, 0);
            if (w < 0 && errno == EINTR) continue;
            if (w <= 0) return false;
            off += static_cast<size_t>(w);
        }
        return true;
    };
    bool ok = sendAll(hdr, static_cast<size_t>(hlen)) && sendAll(&req, sizeof(req)) &&
              (payloadLen == 0 || sendAll(payload, payloadLen));
    if (!ok) {
        close(fd);
        return false;
    }
    std::vector<uint8_t> raw;
    raw.reserve(2048);
    uint8_t chunk[4096];
    for (;;) {
        ssize_t n = recv(fd, chunk, sizeof(chunk), 0);
        if (n < 0 && errno == EINTR) continue;
        if (n <= 0) break;
        if (raw.size() + static_cast<size_t>(n) > 4u * 1024u * 1024u) {
            close(fd);
            return false;
        }
        raw.insert(raw.end(), chunk, chunk + n);
    }
    close(fd);

    size_t hend = 0;
    for (size_t i = 0; i + 3 < raw.size(); ++i) {
        if (raw[i] == '\r' && raw[i + 1] == '\n' && raw[i + 2] == '\r' && raw[i + 3] == '\n') {
            hend = i + 4;
            break;
        }
    }
    if (hend < 12 || memcmp(raw.data(), "HTTP/1.", 7) != 0) return false;
    if (atoi(reinterpret_cast<const char *>(raw.data()) + 9) != 200) return false;
    if (raw.size() < hend + sizeof(CoreFpRpcHdr)) return false;

    CoreFpRpcHdr rep {};
    memcpy(&rep, raw.data() + hend, sizeof(rep));
    if (rep.magic != 0x43465031u || rep.version != 1) return false;
    size_t avail = raw.size() - hend - sizeof(CoreFpRpcHdr);
    if (avail < rep.payload_len) return false;
    if (outStatus) *outStatus = rep.status;
    if (outSid) *outSid = rep.session_id;
    if (outBody && rep.payload_len > 0) {
        outBody->assign(raw.data() + hend + sizeof(CoreFpRpcHdr),
                        raw.data() + hend + sizeof(CoreFpRpcHdr) + rep.payload_len);
    }
    return true;
}

static NSData *syncUrlRequest(NSURLRequest *req, NSInteger *outCode) {
    if (outCode) *outCode = 0;
    dispatch_semaphore_t sem = dispatch_semaphore_create(0);
    __block NSData *outData = nil;
    __block NSInteger code = 0;
    NSURLSession *sess = [NSURLSession sharedSession];
    NSURLSessionDataTask *task = [sess dataTaskWithRequest:req
        completionHandler:^(NSData *d, NSURLResponse *r, NSError *e) {
            (void)e;
            outData = d;
            if ([r isKindOfClass:[NSHTTPURLResponse class]]) {
                code = static_cast<NSHTTPURLResponse *>(r).statusCode;
            }
            dispatch_semaphore_signal(sem);
        }];
    [task resume];
    (void)dispatch_semaphore_wait(sem, dispatch_time(DISPATCH_TIME_NOW, 15LL * NSEC_PER_SEC));
    if (outCode) *outCode = code;
    return outData;
}

static bool ensureCoreFpStoreAdiProvisioned() {
    static os_unfair_lock sProvLock = OS_UNFAIR_LOCK_INIT;
    static std::atomic<bool> sProvisioned{false};
    if (sProvisioned.load(std::memory_order_acquire)) {
        return true;
    }
    UnfairLockGuard guard(sProvLock);
    if (sProvisioned.load(std::memory_order_relaxed)) {
        return true;
    }
    const uint64_t kStoreDsid = UINT64_MAX; // -1 = Store ADI (auth.itunes.apple.com/auth/v1/otp/1.5/finish)
    uint32_t st = 0;
    std::vector<uint8_t> body;
    if (coreFpRpcCall(14 /* ADI_STATUS */, 0, &kStoreDsid, 8, &st, nullptr, &body) && st == 0 && body.size() >= 4) {
        int32_t rc = 0;
        memcpy(&rc, body.data(), 4);
        if (rc == 0) {
            sProvisioned.store(true, std::memory_order_release);
            return true;
        }
    }

    @autoreleasepool {
        NSDateFormatter *df = [[NSDateFormatter alloc] init];
        df.locale = [NSLocale localeWithLocaleIdentifier:@"en_US_POSIX"];
        df.timeZone = [NSTimeZone timeZoneWithAbbreviation:@"UTC"];
        df.dateFormat = @"yyyy-MM-dd'T'HH:mm:ss'Z'";
        NSString *nowUtc = [df stringFromDate:[NSDate date]] ?: @"2026-12-31T12:00:00Z";

        NSString *devId = @"4D3F77E8-9A8E-4E55-A1AB-BB3D4A15FCF6";
        NSString *guidStr = @"024d3f77e89a";
        Class devInfoCls = objc_getClass("ICDeviceInfo");
        if (devInfoCls && [devInfoCls respondsToSelector:sel_registerName("currentDeviceInfo")]) {
            id di = invokeObjSelector(devInfoCls, sel_registerName("currentDeviceInfo"));
            NSString *g = invokeObjSelector(di, sel_registerName("deviceGUID"));
            if ([g isKindOfClass:[NSString class]] && g.length >= 12) {
                guidStr = g;
            }
        }
        auto makeGsaReq = ^NSMutableURLRequest *(NSString *urlStr, NSString *method, NSData *reqBody) {
            NSMutableURLRequest *r = [NSMutableURLRequest requestWithURL:[NSURL URLWithString:urlStr]];
            r.HTTPMethod = method;
            r.timeoutInterval = 15.0;
            r.HTTPBody = reqBody;
            [r setValue:@"AppleMusic/6.0" forHTTPHeaderField:@"User-Agent"];
            [r setValue:@"application/x-www-form-urlencoded" forHTTPHeaderField:@"Content-Type"];
            [r setValue:devId forHTTPHeaderField:@"X-Mme-Device-Id"];
            [r setValue:@"0000000000000000000000000000000000000000000000000000000000000001"
                forHTTPHeaderField:@"X-Apple-I-MD-LU"];
            [r setValue:@"<Pixel 8 Pro> <Android;14;UQ1A.240205.004> <com.apple.AuthKit/1 (com.apple.android.music/6.0)>"
                forHTTPHeaderField:@"X-MMe-Client-Info"];
            [r setValue:@"Music" forHTTPHeaderField:@"X-Apple-Client-App-Name"];
            [r setValue:nowUtc forHTTPHeaderField:@"X-Apple-I-Client-Time"];
            [r setValue:@"UTC" forHTTPHeaderField:@"X-Apple-I-TimeZone"];
            return r;
        };

        NSInteger code = 0;
        NSData *bagData = syncUrlRequest(makeGsaReq(@"https://gsa.apple.com/grandslam/GsService2/lookup", @"GET", nil), &code);
        if (code != 200 || bagData.length == 0) {
            appendBridgeDiagLine([NSString stringWithFormat:@"corefp Store ADI lookup failed http=%ld", static_cast<long>(code)]);
            return false;
        }
        NSDictionary *bag = [NSPropertyListSerialization propertyListWithData:bagData options:0 format:nil error:nil];
        NSString *startUrl = [bag[@"urls"] isKindOfClass:[NSDictionary class]] ? bag[@"urls"][@"midStartProvisioning"] : nil;
        if (![startUrl isKindOfClass:[NSString class]] || startUrl.length == 0) {
            appendBridgeDiagLine(@"corefp Store ADI lookup missing midStartProvisioning");
            return false;
        }
        NSData *startXml = [@"<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\"><dict><key>Header</key><dict/><key>Request</key><dict/></dict></plist>" dataUsingEncoding:NSUTF8StringEncoding];
        NSData *spimResp = syncUrlRequest(makeGsaReq(startUrl, @"POST", startXml), &code);
        if (code != 200 || spimResp.length == 0) {
            appendBridgeDiagLine([NSString stringWithFormat:@"corefp Store ADI start failed http=%ld", static_cast<long>(code)]);
            return false;
        }
        NSDictionary *spimPl = [NSPropertyListSerialization propertyListWithData:spimResp options:0 format:nil error:nil];
        NSString *spimB64 = [spimPl[@"Response"] isKindOfClass:[NSDictionary class]] ? spimPl[@"Response"][@"spim"] : nil;
        NSData *spim = [spimB64 isKindOfClass:[NSString class]] ? [[NSData alloc] initWithBase64EncodedString:spimB64 options:0] : nil;
        if (spim.length == 0) {
            appendBridgeDiagLine(@"corefp Store ADI start missing spim");
            return false;
        }

        std::vector<uint8_t> p1(8 + spim.length);
        memcpy(p1.data(), &kStoreDsid, 8);
        memcpy(p1.data() + 8, spim.bytes, spim.length);
        uint32_t sid = 0;
        std::vector<uint8_t> cpim;
        if (!coreFpRpcCall(17 /* ADI_PROV_START */, 0, p1.data(), static_cast<uint32_t>(p1.size()), &st, &sid, &cpim) ||
            st != 0 || cpim.empty()) {
            appendBridgeDiagLine([NSString stringWithFormat:@"corefp ADI_PROV_START failed st=%u", st]);
            return false;
        }
        NSString *cpimB64 = [[NSData dataWithBytes:cpim.data() length:cpim.size()] base64EncodedStringWithOptions:0];
        NSString *endXmlStr = [NSString stringWithFormat:
            @"<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n"
            @"<plist version=\"1.0\"><dict><key>clientData</key><string>%@</string><key>guid</key><string>%@</string></dict></plist>",
            cpimB64, guidStr];
        NSMutableURLRequest *finReq = [NSMutableURLRequest requestWithURL:[NSURL URLWithString:@"https://auth.itunes.apple.com/auth/v1/otp/1.5/finish"]];
        finReq.HTTPMethod = @"POST";
        finReq.timeoutInterval = 15.0;
        finReq.HTTPBody = [endXmlStr dataUsingEncoding:NSUTF8StringEncoding];
        [finReq setValue:@"Music/6.0 Android/14 model/Pixel 8 Pro build/UQ1A.240205.004 (dt:66)"
            forHTTPHeaderField:@"User-Agent"];
        [finReq setValue:@"application/x-apple-plist" forHTTPHeaderField:@"Content-Type"];
        [finReq setValue:@"en-US" forHTTPHeaderField:@"Accept-Language"];
        NSData *finResp = syncUrlRequest(finReq, &code);
        if (code != 200 || finResp.length == 0) {
            appendBridgeDiagLine([NSString stringWithFormat:@"corefp Store ADI finish failed http=%ld", static_cast<long>(code)]);
            return false;
        }
        NSDictionary *finPl = [NSPropertyListSerialization propertyListWithData:finResp options:0 format:nil error:nil];
        NSString *siB64 = finPl[@"settingInfo"];
        NSString *tkB64 = finPl[@"transportKey"];
        NSData *si = [siB64 isKindOfClass:[NSString class]] ? [[NSData alloc] initWithBase64EncodedString:siB64 options:0] : nil;
        NSData *tk = [tkB64 isKindOfClass:[NSString class]] ? [[NSData alloc] initWithBase64EncodedString:tkB64 options:0] : nil;
        if (si.length == 0 || tk.length == 0) {
            appendBridgeDiagLine(@"corefp Store ADI finish missing settingInfo/transportKey");
            return false;
        }
        uint32_t siLen = static_cast<uint32_t>(si.length);
        std::vector<uint8_t> p2(4 + si.length + tk.length);
        memcpy(p2.data(), &siLen, 4);
        memcpy(p2.data() + 4, si.bytes, si.length);
        memcpy(p2.data() + 4 + si.length, tk.bytes, tk.length);
        std::vector<uint8_t> r2;
        if (!coreFpRpcCall(18 /* ADI_PROV_END */, sid, p2.data(), static_cast<uint32_t>(p2.size()), &st, nullptr, &r2) ||
            st != 0) {
            appendBridgeDiagLine([NSString stringWithFormat:@"corefp ADI_PROV_END failed st=%u", st]);
            return false;
        }
        sProvisioned.store(true, std::memory_order_release);
        appendBridgeDiagLine(@"corefp Store ADI provisioned OK (adi.pb persisted)");
        return true;
    }
}

struct OneiOSFPSubscriptionInfo {
    uint64_t accountID;
    int32_t state;
};

using IMP_FPGenBag = void (*)(id, SEL, uint64_t, uint32_t, id, id);
using IMP_FPGenLease = void (*)(id, SEL, uint64_t, uint32_t, id, id, id);
using IMP_FPKeyStatusForAcct = id (*)(id, SEL, uint64_t, NSError **);
using IMP_FPKeyStatusList = void (*)(id, SEL, id);
using IMP_FPStopLease = void (*)(id, SEL, id);

IMP_FPGenBag g_orig_FP_genBag = nullptr;
IMP_FPGenLease g_orig_FP_genLease = nullptr;
IMP_FPKeyStatusForAcct g_orig_FP_keyStatusForAcct = nullptr;
IMP_FPKeyStatusList g_orig_FP_keyStatusList = nullptr;
IMP_FPStopLease g_orig_FP_stopLease = nullptr;

static id buildKeyStatusObj(uint64_t accountID, int32_t state) {
    Class ksCls = objc_getClass("ICMusicSubscriptionFairPlayKeyStatus");
    if (!ksCls) return nil;
    id obj = [ksCls alloc];
    SEL initSel = sel_registerName("initWithFairPlaySubscriptionInfo:");
    if ([obj respondsToSelector:initSel]) {
        OneiOSFPSubscriptionInfo info { accountID, state };
        typedef NS_RETURNS_RETAINED id (*InitFn)(__attribute__((ns_consumed)) id, SEL, OneiOSFPSubscriptionInfo);
        return reinterpret_cast<InitFn>(objc_msgSend)(obj, initSel, info);
    }
    return nil;
}

void swz_FP_genBag(id self, SEL _cmd, uint64_t accountID, uint32_t txType, id machineIDData, id completion) {
    if (!coreFpFairPlayAvailable() || !completion) {
        g_orig_FP_genBag(self, _cmd, accountID, txType, machineIDData, completion);
        return;
    }
    void (^cb)(NSData *, NSError *) = [completion copy];
    NSData *mid = [machineIDData isKindOfClass:[NSData class]] ? [static_cast<NSData *>(machineIDData) copy] : nil;
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{
        if (!ensureCoreFpStoreAdiProvisioned()) {
            cb(nil, [NSError errorWithDomain:@"ICFairPlayError" code:-45061 userInfo:nil]);
            return;
        }
        NSData *useMid = mid;
        if (useMid.length == 0) {
            uint64_t storeDsid = UINT64_MAX;
            uint32_t ost = 0;
            std::vector<uint8_t> obody;
            if (coreFpRpcCall(19 /* ADI_OTP_REQUEST */, 0, &storeDsid, 8, &ost, nullptr, &obody) && ost == 0 && obody.size() > 8) {
                uint32_t mlen = 0;
                memcpy(&mlen, obody.data(), 4);
                if (mlen > 0 && 4 + mlen <= obody.size()) {
                    useMid = [NSData dataWithBytes:obody.data() + 4 length:mlen];
                }
            }
        }
        uint32_t mlen = static_cast<uint32_t>(useMid.length);
        std::vector<uint8_t> payload(16 + mlen);
        memcpy(payload.data() + 0, &accountID, 8);
        memcpy(payload.data() + 8, &txType, 4);
        memcpy(payload.data() + 12, &mlen, 4);
        if (mlen > 0) memcpy(payload.data() + 16, useMid.bytes, mlen);
        uint32_t st = 0;
        std::vector<uint8_t> resp;
        if (coreFpRpcCall(38 /* FP_SUB_BAG_REQ */, 0, payload.data(), static_cast<uint32_t>(payload.size()), &st, nullptr, &resp) &&
            st == 0 && resp.size() > 4) {
            NSData *bagReq = [NSData dataWithBytes:resp.data() + 4 length:resp.size() - 4];
            appendBridgeDiagLine([NSString stringWithFormat:@"FP_SUB_BAG_REQ acct=%llu tx=%u mid=%uB -> %luB OK",
                                  static_cast<unsigned long long>(accountID), txType, mlen,
                                  static_cast<unsigned long>(bagReq.length)]);
            cb(bagReq, nil);
            return;
        }
        int32_t rc = (resp.size() >= 4) ? *reinterpret_cast<const int32_t *>(resp.data()) : -42110;
        appendBridgeDiagLine([NSString stringWithFormat:@"FP_SUB_BAG_REQ acct=%llu tx=%u mid=%uB FAILED st=%u rc=%d",
                              static_cast<unsigned long long>(accountID), txType, mlen, st, rc]);
        cb(nil, [NSError errorWithDomain:@"ICFairPlayError" code:rc userInfo:nil]);
    });
}

void swz_FP_genLease(id self, SEL _cmd, uint64_t accountID, uint32_t txType, id certData, id assetData, id completion) {
    if (!coreFpFairPlayAvailable() || !completion) {
        g_orig_FP_genLease(self, _cmd, accountID, txType, certData, assetData, completion);
        return;
    }
    // iTunesCloud's generateSubscriptionLeaseRequest completion takes 3 args:
    //   void (^)(NSData *leaseRequestData, NSData *keybagRequestData, NSError *error)
    void (^cb)(NSData *, NSData *, NSError *) = [completion copy];
    NSData *cert = [certData isKindOfClass:[NSData class]] ? [static_cast<NSData *>(certData) copy] : nil;
    NSData *asset = [assetData isKindOfClass:[NSData class]] ? [static_cast<NSData *>(assetData) copy] : nil;
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{
        if (!ensureCoreFpStoreAdiProvisioned()) {
            cb(nil, nil, [NSError errorWithDomain:@"ICFairPlayError" code:-45061 userInfo:nil]);
            return;
        }
        uint32_t clen = static_cast<uint32_t>(cert.length);
        uint32_t alen = static_cast<uint32_t>(asset.length);
        std::vector<uint8_t> payload(20 + clen + alen);
        memcpy(payload.data() + 0, &accountID, 8);
        memcpy(payload.data() + 8, &txType, 4);
        memcpy(payload.data() + 12, &clen, 4);
        memcpy(payload.data() + 16, &alen, 4);
        if (clen > 0) memcpy(payload.data() + 20, cert.bytes, clen);
        if (alen > 0) memcpy(payload.data() + 20 + clen, asset.bytes, alen);
        uint32_t st = 0;
        std::vector<uint8_t> resp;
        if (coreFpRpcCall(40 /* FP_SUB_LEASE_REQ */, 0, payload.data(), static_cast<uint32_t>(payload.size()), &st, nullptr, &resp) &&
            st == 0 && resp.size() >= 8) {
            uint32_t llen = 0;
            memcpy(&llen, resp.data() + 4, 4);
            if (8 + llen <= resp.size()) {
                uint32_t elen = static_cast<uint32_t>(resp.size() - 8 - llen);
                NSData *leaseReq = (llen > 0) ? [NSData dataWithBytes:resp.data() + 8 length:llen] : nil;
                NSData *kbReq = (elen > 0) ? [NSData dataWithBytes:resp.data() + 8 + llen length:elen] : nil;
                appendBridgeDiagLine([NSString stringWithFormat:@"FP_SUB_LEASE_REQ acct=%llu tx=%u -> lease=%uB keybag=%uB OK",
                                      static_cast<unsigned long long>(accountID), txType, llen, elen]);
                cb(leaseReq, kbReq, nil);
                return;
            }
        }
        int32_t rc = (resp.size() >= 4) ? *reinterpret_cast<const int32_t *>(resp.data()) : -42110;
        appendBridgeDiagLine([NSString stringWithFormat:@"FP_SUB_LEASE_REQ acct=%llu tx=%u FAILED st=%u rc=%d",
                              static_cast<unsigned long long>(accountID), txType, st, rc]);
        cb(nil, nil, [NSError errorWithDomain:@"ICFairPlayError" code:rc userInfo:nil]);
    });
}

void swz_FP_importKBLease(id self, SEL _cmd, id kbData, id leaseData, id completion) {
    if (!coreFpFairPlayAvailable() || ![kbData isKindOfClass:[NSData class]]) {
        g_orig_FP_importKBLease(self, _cmd, kbData, leaseData, completion);
        return;
    }
    void (^cb)(NSError *) = completion ? [completion copy] : nil;
    NSData *kb = [static_cast<NSData *>(kbData) copy];
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{
        (void)ensureCoreFpStoreAdiProvisioned();
        uint32_t blen = static_cast<uint32_t>(kb.length);
        std::vector<uint8_t> payload(4 + blen);
        memcpy(payload.data(), &blen, 4);
        if (blen > 0) memcpy(payload.data() + 4, kb.bytes, blen);
        uint32_t st = 0;
        std::vector<uint8_t> resp;
        if (coreFpRpcCall(39 /* FP_SUB_IMPORT_BAG */, 0, payload.data(), static_cast<uint32_t>(payload.size()), &st, nullptr, &resp) &&
            st == 0) {
            appendBridgeDiagLine([NSString stringWithFormat:@"FP_SUB_IMPORT_BAG(%uB) OK", blen]);
            if (cb) cb(nil);
            return;
        }
        int32_t rc = (resp.size() >= 4) ? *reinterpret_cast<const int32_t *>(resp.data()) : -42110;
        appendBridgeDiagLine([NSString stringWithFormat:@"FP_SUB_IMPORT_BAG(%uB) FAILED st=%u rc=%d", blen, st, rc]);
        if (cb) cb([NSError errorWithDomain:@"ICFairPlayError" code:rc userInfo:nil]);
    });
}

void swz_FP_importKB(id self, SEL _cmd, id kbData, id completion) {
    swz_FP_importKBLease(self, _cmd, kbData, nil, completion);
}

id swz_FP_keyStatusForAcct(id self, SEL _cmd, uint64_t accountID, NSError **errorOut) {
    if (!coreFpFairPlayAvailable()) {
        return g_orig_FP_keyStatusForAcct(self, _cmd, accountID, errorOut);
    }
    uint32_t st = 0;
    std::vector<uint8_t> resp;
    if (coreFpRpcCall(41 /* FP_SUB_STATUS */, 0, nullptr, 0, &st, nullptr, &resp) && st == 0 && resp.size() >= 8) {
        uint32_t count = 0;
        memcpy(&count, resp.data() + 4, 4);
        for (uint32_t i = 0; i < count && 8 + (i + 1) * 16 <= resp.size(); ++i) {
            uint64_t aid = 0;
            int32_t state = 0;
            memcpy(&aid, resp.data() + 8 + i * 16, 8);
            memcpy(&state, resp.data() + 8 + i * 16 + 8, 4);
            if (aid == accountID) {
                if (errorOut) *errorOut = nil;
                return buildKeyStatusObj(aid, state);
            }
        }
        if (errorOut) *errorOut = nil;
        return buildKeyStatusObj(accountID, 0);
    }
    return g_orig_FP_keyStatusForAcct(self, _cmd, accountID, errorOut);
}

void swz_FP_keyStatusList(id self, SEL _cmd, id completion) {
    if (!coreFpFairPlayAvailable() || !completion) {
        g_orig_FP_keyStatusList(self, _cmd, completion);
        return;
    }
    void (^cb)(NSArray *, NSError *) = [completion copy];
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{
        uint32_t st = 0;
        std::vector<uint8_t> resp;
        if (coreFpRpcCall(41 /* FP_SUB_STATUS */, 0, nullptr, 0, &st, nullptr, &resp) && st == 0 && resp.size() >= 8) {
            uint32_t count = 0;
            memcpy(&count, resp.data() + 4, 4);
            NSMutableArray *arr = [NSMutableArray arrayWithCapacity:count];
            for (uint32_t i = 0; i < count && 8 + (i + 1) * 16 <= resp.size(); ++i) {
                uint64_t aid = 0;
                int32_t state = 0;
                memcpy(&aid, resp.data() + 8 + i * 16, 8);
                memcpy(&state, resp.data() + 8 + i * 16 + 8, 4);
                id ks = buildKeyStatusObj(aid, state);
                if (ks) [arr addObject:ks];
            }
            cb(arr, nil);
            return;
        }
        cb(@[], nil);
    });
}

void swz_FP_stopLease(id self, SEL _cmd, id completion) {
    if (!coreFpFairPlayAvailable()) {
        g_orig_FP_stopLease(self, _cmd, completion);
        return;
    }
    void (^cb)(NSError *) = completion ? [completion copy] : nil;
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{
        uint32_t st = 0;
        std::vector<uint8_t> resp;
        (void)coreFpRpcCall(42 /* FP_SUB_STOP_LEASE */, 0, nullptr, 0, &st, nullptr, &resp);
        if (cb) cb(nil);
    });
}

static void appendBridgeDiagLine(NSString *line) {
    if (!line || line.length == 0) return;
    NSString *logFile = [NSTemporaryDirectory() stringByAppendingPathComponent:@"oneios-music-bridge.log"];
    int fd = open(logFile.fileSystemRepresentation, O_CREAT | O_WRONLY | O_APPEND, 0644);
    if (fd < 0) return;
    NSString *out = [NSString stringWithFormat:@"[bridge] %@\n", line];
    const char *u = out.UTF8String;
    if (u) {
        (void)write(fd, u, strlen(u));
    }
    close(fd);
}

static os_unfair_lock g_catalogLock = OS_UNFAIR_LOCK_INIT;
static NSString *g_catalogJwt = nil;
static NSString *g_catalogStorefront = @"us";

static NSString *storefrontFromHeader(NSString *sfHdr) {
    if (!sfHdr || sfHdr.length < 6) return nil;
    NSString *prefix = [sfHdr substringToIndex:6];
    static NSDictionary<NSString *, NSString *> *map = nil;
    static dispatch_once_t once;
    dispatch_once(&once, ^{
        map = @{
            @"143441": @"us", @"143444": @"gb", @"143455": @"ca", @"143460": @"au",
            @"143467": @"in", @"143443": @"de", @"143442": @"fr", @"143462": @"jp",
            @"143465": @"cn", @"143466": @"kr", @"143503": @"br", @"143468": @"mx",
            @"143454": @"es", @"143450": @"it", @"143452": @"nl", @"143456": @"se",
            @"143459": @"ch", @"143464": @"sg", @"143463": @"hk", @"143470": @"tw",
        };
    });
    return map[prefix];
}

static NSString *ensureCatalogDeveloperJwt() {
    {
        UnfairLockGuard guard(g_catalogLock);
        if (g_catalogJwt.length > 40) return g_catalogJwt;
    }
    @autoreleasepool {
        NSMutableURLRequest *r1 = [NSMutableURLRequest requestWithURL:[NSURL URLWithString:@"https://music.apple.com"]];
        r1.timeoutInterval = 10.0;
        [r1 setValue:@"Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/124.0.0.0 Safari/537.36"
            forHTTPHeaderField:@"User-Agent"];
        NSInteger code = 0;
        NSData *htmlData = syncUrlRequest(r1, &code);
        if (code != 200 || htmlData.length == 0) return nil;
        NSString *html = [[NSString alloc] initWithData:htmlData encoding:NSUTF8StringEncoding];
        if (!html) return nil;
        NSRegularExpression *reJs = [NSRegularExpression regularExpressionWithPattern:@"/assets/index~[^\"'\\s]+\\.js"
                                                                              options:0 error:nil];
        NSTextCheckingResult *mJs = [reJs firstMatchInString:html options:0 range:NSMakeRange(0, html.length)];
        if (!mJs || mJs.range.location == NSNotFound) return nil;
        NSString *jsPath = [html substringWithRange:mJs.range];
        NSString *jsUrl = [@"https://music.apple.com" stringByAppendingString:jsPath];
        NSMutableURLRequest *r2 = [NSMutableURLRequest requestWithURL:[NSURL URLWithString:jsUrl]];
        r2.timeoutInterval = 12.0;
        [r2 setValue:@"Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/124.0.0.0 Safari/537.36"
            forHTTPHeaderField:@"User-Agent"];
        NSData *jsData = syncUrlRequest(r2, &code);
        if (code != 200 || jsData.length == 0) return nil;
        NSString *js = [[NSString alloc] initWithData:jsData encoding:NSUTF8StringEncoding];
        if (!js) return nil;
        NSRegularExpression *reJwt = [NSRegularExpression regularExpressionWithPattern:@"eyJ[A-Za-z0-9_-]+\\.[A-Za-z0-9_-]+\\.[A-Za-z0-9_-]+"
                                                                               options:0 error:nil];
        NSTextCheckingResult *mJwt = [reJwt firstMatchInString:js options:0 range:NSMakeRange(0, js.length)];
        if (!mJwt || mJwt.range.location == NSNotFound) return nil;
        NSString *jwt = [js substringWithRange:mJwt.range];
        if (jwt.length > 40) {
            UnfairLockGuard guard(g_catalogLock);
            g_catalogJwt = jwt;
            appendBridgeDiagLine([NSString stringWithFormat:@"catalog dev JWT ready (%lu chars)",
                                  static_cast<unsigned long>(jwt.length)]);
            return jwt;
        }
    }
    return nil;
}

static NSString *resolveCatalogEnhancedHlsUrl(int64_t adamId, NSString *storefrontHint) {
    if (adamId <= 0) return nil;
    NSString *jwt = ensureCatalogDeveloperJwt();
    if (jwt.length == 0) {
        appendBridgeDiagLine([NSString stringWithFormat:@"resolveCatalogEnhancedHls(%lld): no dev JWT",
                              static_cast<long long>(adamId)]);
        return nil;
    }
    NSString *sf = storefrontHint;
    if (sf.length == 0) {
        UnfairLockGuard guard(g_catalogLock);
        sf = g_catalogStorefront ?: @"us";
    }
    @autoreleasepool {
        NSString *urlStr = [NSString stringWithFormat:
            @"https://amp-api.music.apple.com/v1/catalog/%@/songs/%lld?extend=extendedAssetUrls",
            sf, static_cast<long long>(adamId)];
        NSMutableURLRequest *req = [NSMutableURLRequest requestWithURL:[NSURL URLWithString:urlStr]];
        req.timeoutInterval = 10.0;
        [req setValue:[@"Bearer " stringByAppendingString:jwt] forHTTPHeaderField:@"Authorization"];
        [req setValue:@"https://music.apple.com" forHTTPHeaderField:@"Origin"];
        [req setValue:@"application/json" forHTTPHeaderField:@"Accept"];
        NSInteger code = 0;
        NSData *respData = syncUrlRequest(req, &code);
        if (code != 200 || respData.length == 0) {
            appendBridgeDiagLine([NSString stringWithFormat:@"resolveCatalogEnhancedHls(%lld, sf=%@): http=%ld",
                                  static_cast<long long>(adamId), sf, static_cast<long>(code)]);
            return nil;
        }
        id parsed = [NSJSONSerialization JSONObjectWithData:respData options:0 error:nil];
        if (![parsed isKindOfClass:[NSDictionary class]]) return nil;
        NSArray *dataArr = static_cast<NSDictionary *>(parsed)[@"data"];
        if (![dataArr isKindOfClass:[NSArray class]] || dataArr.count == 0) return nil;
        NSDictionary *song = [dataArr[0] isKindOfClass:[NSDictionary class]] ? dataArr[0] : nil;
        NSDictionary *attrs = [song[@"attributes"] isKindOfClass:[NSDictionary class]] ? song[@"attributes"] : nil;
        NSDictionary *ext = [attrs[@"extendedAssetUrls"] isKindOfClass:[NSDictionary class]] ? attrs[@"extendedAssetUrls"] : nil;
        NSString *hls = ext[@"enhancedHls"] ?: ext[@"plus"];
        if ([hls isKindOfClass:[NSString class]] && hls.length > 0) {
            appendBridgeDiagLine([NSString stringWithFormat:@"resolveCatalogEnhancedHls(%lld, sf=%@) -> %@",
                                  static_cast<long long>(adamId), sf, hls]);
            return hls;
        }
        appendBridgeDiagLine([NSString stringWithFormat:@"resolveCatalogEnhancedHls(%lld, sf=%@): no enhancedHls",
                              static_cast<long long>(adamId), sf]);
    }
    return nil;
}

typedef NS_RETURNS_RETAINED id (*IMP_ICURLRespInit)(__attribute__((ns_consumed)) id, SEL, id, id, id, id);
IMP_ICURLRespInit g_orig_ICURLResp_init = nullptr;

NS_RETURNS_RETAINED id swz_ICURLResp_init(__attribute__((ns_consumed)) id self, SEL _cmd, id urlResp, id urlReq, id bodyData, id perf) {
    NSData *overrideBody = nil;
    if ([urlReq isKindOfClass:[NSURLRequest class]]) {
        NSURLRequest *rq = static_cast<NSURLRequest *>(urlReq);
        NSURL *u = rq.URL;
        NSString *host = u.host.lowercaseString ?: @"";
        NSString *path = u.path ?: @"";

        // Capture active Music.app storefront and media JWT from amp-api calls.
        if ([host containsString:@"amp-api.music.apple.com"]) {
            NSString *auth = [rq valueForHTTPHeaderField:@"Authorization"];
            if ([auth hasPrefix:@"Bearer "] && auth.length > 50) {
                NSString *tok = [auth substringFromIndex:7];
                UnfairLockGuard guard(g_catalogLock);
                g_catalogJwt = tok;
            }
            if ([path hasPrefix:@"/v1/catalog/"]) {
                NSArray<NSString *> *parts = [path componentsSeparatedByString:@"/"];
                if (parts.count >= 4 && parts[3].length == 2) {
                    UnfairLockGuard guard(g_catalogLock);
                    g_catalogStorefront = parts[3].lowercaseString;
                }
            }
        }

        if ([host containsString:@"play.itunes.apple.com"] || [host containsString:@"radio.itunes.apple.com"]) {
            NSString *sfFromHdr = storefrontFromHeader([rq valueForHTTPHeaderField:@"X-Apple-Store-Front"]);
            if (sfFromHdr.length == 2) {
                UnfairLockGuard guard(g_catalogLock);
                g_catalogStorefront = sfFromHdr;
            }
            NSInteger code = [urlResp isKindOfClass:[NSHTTPURLResponse class]]
                                 ? static_cast<NSHTTPURLResponse *>(urlResp).statusCode
                                 : 0;
            NSData *bd = [bodyData isKindOfClass:[NSData class]] ? static_cast<NSData *>(bodyData) : nil;
            id parsed = nil;
            if (bd.length > 0) {
                parsed = [NSJSONSerialization JSONObjectWithData:bd options:0 error:nil];
                if (!parsed) {
                    parsed = [NSPropertyListSerialization propertyListWithData:bd options:0 format:nil error:nil];
                }
            }
            if ([parsed isKindOfClass:[NSDictionary class]]) {
                NSDictionary *d = static_cast<NSDictionary *>(parsed);
                id ft = d[@"failureType"] ?: d[@"errorNumber"] ?: d[@"status"];
                id msg = d[@"customerMessage"] ?: d[@"dialog"] ?: d[@"message"];
                BOOL hasAssets = (d[@"songList"] != nil || d[@"tracks"] != nil || d[@"stations"] != nil);
                if (code != 200 || ft != nil || !hasAssets) {
                    BOOL hasSig = [rq valueForHTTPHeaderField:@"X-Apple-ActionSignature"].length > 0;
                    BOOL hasAmd = [rq valueForHTTPHeaderField:@"X-Apple-AMD"].length > 0;
                    NSString *reqKeys = @"-";
                    int64_t reqAdamId = 0;
                    if (rq.HTTPBody.length > 0) {
                        id rp = [NSPropertyListSerialization propertyListWithData:rq.HTTPBody options:0 format:nil error:nil];
                        if (!rp) rp = [NSJSONSerialization JSONObjectWithData:rq.HTTPBody options:0 error:nil];
                        if ([rp isKindOfClass:[NSDictionary class]]) {
                            NSDictionary *rd = static_cast<NSDictionary *>(rp);
                            NSString *rg = [rd[@"guid"] description] ?: @"-";
                            reqKeys = [NSString stringWithFormat:@"guid=%@ keys=%@", rg, [[rd allKeys] componentsJoinedByString:@","]];
                            id adamObj = rd[@"salableAdamId"] ?: rd[@"adamId"] ?: rd[@"songId"];
                            if ([adamObj respondsToSelector:@selector(longLongValue)]) {
                                reqAdamId = [adamObj longLongValue];
                            }
                        }
                    }
                    appendBridgeDiagLine([NSString stringWithFormat:@"ICURLResponse %@%@ http=%ld len=%lu ft=%@ msg=%@ keys=%@ | req(sig=%d amd=%d %@)",
                                          host, path, static_cast<long>(code), static_cast<unsigned long>(bd.length),
                                          ft ?: @"-", msg ?: @"-", [[d allKeys] componentsJoinedByString:@","],
                                          hasSig ? 1 : 0, hasAmd ? 1 : 0, reqKeys]);

                    // When subPlaybackDispatch omits songList (e.g. failureType=5115) for a catalog
                    // salableAdamId, resolve the official enhancedHls manifest from amp-api.music.apple.com
                    // so MPCModelGenericAVItem builds an AVURLAsset routed into our native FairPlay
                    // Streaming controller (libCoreLSKD.so + ICSecureKeyDeliveryRequest).
                    if ([path containsString:@"subPlaybackDispatch"] && reqAdamId > 0 && coreFpFairPlayAvailable()) {
                        NSString *enhancedHls = resolveCatalogEnhancedHlsUrl(reqAdamId, sfFromHdr);
                        if (enhancedHls.length > 0) {
                            NSDictionary *synth = @{
                                @"leaseDuration": @3600,
                                @"songList": @[
                                    @{
                                        @"songId": @(reqAdamId),
                                        @"hls-playlist-url": enhancedHls,
                                        @"hls-key-cert-url": @"https://s.mzstatic.com/skdtool_2021_certbundle.bin",
                                        @"hls-key-server-url": @"https://play.itunes.apple.com/WebObjects/MZPlay.woa/music/fps",
                                        @"hls-key-server-protocol": @"itunes",
                                        @"assets": @[
                                            @{
                                                @"flavor": @"28:ctrp256",
                                                @"URL": enhancedHls,
                                            }
                                        ],
                                    }
                                ],
                            };
                            NSData *plData = [NSPropertyListSerialization dataWithPropertyList:synth
                                                                                        format:NSPropertyListXMLFormat_v1_0
                                                                                       options:0
                                                                                         error:nil];
                            if (plData.length > 0) {
                                overrideBody = plData;
                                appendBridgeDiagLine([NSString stringWithFormat:@"subPlaybackDispatch synthesized songList for adamId=%lld (%lu B)",
                                                      static_cast<long long>(reqAdamId),
                                                      static_cast<unsigned long>(plData.length)]);
                            }
                        }
                    } else if ([path containsString:@"subPlaybackDispatch"] && reqAdamId == 0 && ft != nil &&
                               coreFpFairPlayAvailable()) {
                        NSDictionary *synthLease = @{ @"leaseDuration": @3600 };
                        NSData *plData = [NSPropertyListSerialization dataWithPropertyList:synthLease
                                                                                    format:NSPropertyListXMLFormat_v1_0
                                                                                   options:0
                                                                                     error:nil];
                        if (plData.length > 0) {
                            overrideBody = plData;
                            appendBridgeDiagLine(@"subPlaybackDispatch synthesized lease-start OK");
                        }
                    }
                }
            } else if (code != 200 || bd.length == 0) {
                appendBridgeDiagLine([NSString stringWithFormat:@"ICURLResponse %@%@ http=%ld len=%lu (non-dict)",
                                      host, path, static_cast<long>(code), static_cast<unsigned long>(bd.length)]);
            }
        }
    }
    return g_orig_ICURLResp_init(self, _cmd, urlResp, urlReq, overrideBody ?: bodyData, perf);
}

using IMP_ICRadioPerform = void (*)(id, SEL, id);
IMP_ICRadioPerform g_orig_ICRadio_perform = nullptr;

void swz_ICRadio_perform(id self, SEL _cmd, id responseHandler) {
    NSString *stId = invokeObjSelector(self, sel_registerName("stationStringID"));
    if (![stId isKindOfClass:[NSString class]]) stId = @"-";
    void (^origCb)(id, NSError *) = responseHandler ? [responseHandler copy] : nil;
    void (^wrapped)(id, NSError *) = ^(id resp, NSError *err) {
        if (err || !resp) {
            NSError *u1 = err.userInfo[NSUnderlyingErrorKey];
            NSError *u2 = [u1 isKindOfClass:[NSError class]] ? u1.userInfo[NSUnderlyingErrorKey] : nil;
            appendBridgeDiagLine([NSString stringWithFormat:@"ICRadioGetTracksRequest(%@) FAILED err=%@/%ld(%@) u1=%@/%ld u2=%@/%ld",
                                  stId, err.domain ?: @"-", static_cast<long>(err.code),
                                  err.localizedDescription ?: @"-",
                                  [u1 isKindOfClass:[NSError class]] ? u1.domain : @"-",
                                  [u1 isKindOfClass:[NSError class]] ? static_cast<long>(u1.code) : 0L,
                                  [u2 isKindOfClass:[NSError class]] ? u2.domain : @"-",
                                  [u2 isKindOfClass:[NSError class]] ? static_cast<long>(u2.code) : 0L]);
        } else {
            NSArray *tr = invokeObjSelector(resp, sel_registerName("tracks"));
            appendBridgeDiagLine([NSString stringWithFormat:@"ICRadioGetTracksRequest(%@) OK tracks=%lu",
                                  stId, [tr isKindOfClass:[NSArray class]] ? static_cast<unsigned long>(tr.count) : 0UL]);
        }
        if (origCb) origCb(resp, err);
    };
    g_orig_ICRadio_perform(self, _cmd, wrapped);
}

// --- AVFoundation hooks -----------------------------------------------------

id swz_AVURLAsset_class(id self, SEL _cmd, NSURL *url, NSDictionary *options) {
    if (tl_creatingSilentAsset == 0 && isAppleMusicHlsUrl(url)) {
        id bridged = createSilentAssetForHlsUrl(tl_loadingMPAVItem, url, ^id(NSURL *silentURL) {
            return g_orig_AVURLAsset_class(self, _cmd, silentURL, nil);
        });
        if (bridged) {
            return bridged;
        }
    }
    return g_orig_AVURLAsset_class(self, _cmd, url, options);
}

NS_RETURNS_RETAINED id swz_AVURLAsset_init(__attribute__((ns_consumed)) id self, SEL _cmd, NSURL *url, NSDictionary *options) {
    if (tl_creatingSilentAsset == 0 && isAppleMusicHlsUrl(url)) {
        __block id consumedSelf = self;
        id bridged = createSilentAssetForHlsUrl(tl_loadingMPAVItem, url, ^id(NSURL *silentURL) {
            id s = consumedSelf;
            consumedSelf = nil;
            return g_orig_AVURLAsset_init(s, _cmd, silentURL, nil);
        });
        if (bridged) {
            return bridged;
        }
        if (consumedSelf) {
            return g_orig_AVURLAsset_init(consumedSelf, _cmd, url, options);
        }
        return nil;
    }
    return g_orig_AVURLAsset_init(self, _cmd, url, options);
}

void swz_CKS_addRecipient(id self, SEL _cmd, id recipient) {
    if (recipient && objc_getAssociatedObject(recipient, kBridgedTrackMetaKey) != nil) {
        return;
    }
    g_orig_CKS_addRecipient(self, _cmd, recipient);
}

NS_RETURNS_RETAINED id swz_AVPlayerItem_init(__attribute__((ns_consumed)) id self, SEL _cmd, AVAsset *asset, NSArray<NSString *> *keys) {
    id pi = g_orig_AVPlayerItem_init(self, _cmd, asset, keys);
    if (pi && asset) {
        copyBridgedAssociations(asset, pi);
        if (objc_getAssociatedObject(asset, kBridgedTrackMetaKey) != nil) {
            objc_setAssociatedObject(pi, kMPAVPlayerItemKey, @YES, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
        }
    }
    return pi;
}

void swz_AVPlayerItem_seek(id self, SEL _cmd, CMTime time, CMTime before, CMTime after, void (^comp)(BOOL)) {
    g_orig_AVPlayerItem_seek(self, _cmd, time, before, after, comp);
    if (tl_internalSeekDepth > 0) {
        return;
    }
    AVPlayerItem *pi = static_cast<AVPlayerItem *>(self);
    if (!pi || !objc_getAssociatedObject(pi, kBridgedTrackMetaKey)) {
        return;
    }
    double sec = CMTimeGetSeconds(time);
    if (!isfinite(sec) || sec < 0.0) {
        return;
    }
    bool isActive = false;
    {
        UnfairLockGuard guard(g_lock);
        if (pi == weakStateLocked().activePlayerItem && g_activeTrackID > 0 && !g_activeIsLive) {
            isActive = true;
            double now = monotonicSeconds();
            g_targetStartSec = sec;
            g_seekGraceUntilMono = now + 0.85;
            armPlaybackSyncLocked(clockSyncLocked(), bufferHoldLocked(), sec, now, g_lastSentPlaying,
                                  g_lastSentPlaying);
        }
    }
    if (isActive && !g_terminating.load(std::memory_order_acquire)) {
        if (auto *fp = g_fpPtr.load(std::memory_order_acquire)) {
            fp->seek(sec);
        }
    }
}

void swz_AVPlayer_setRate(id self, SEL _cmd, float rate) {
    g_orig_AVPlayer_setRate(self, _cmd, rate);
    notifyPlayerRate(static_cast<AVPlayer *>(self), rate);
}

void swz_AVPlayer_play(id self, SEL _cmd) {
    g_orig_AVPlayer_play(self, _cmd);
    notifyPlayerRate(static_cast<AVPlayer *>(self), 1.0f);
}

void swz_AVPlayer_pause(id self, SEL _cmd) {
    g_orig_AVPlayer_pause(self, _cmd);
    notifyPlayerRate(static_cast<AVPlayer *>(self), 0.0f);
}

void swz_AVPlayer_setVolume(id self, SEL _cmd, float vol) {
    g_orig_AVPlayer_setVolume(self, _cmd, vol);
    AVPlayer *player = static_cast<AVPlayer *>(self);
    AVPlayerItem *cur = player ? player.currentItem : nil;
    if (!cur || !objc_getAssociatedObject(cur, kBridgedTrackMetaKey)) {
        return;
    }
    {
        UnfairLockGuard guard(g_lock);
        AVPlayer *obs = weakStateLocked().observedPlayer;
        if (obs != nil && player != obs) {
            return;
        }
    }
    forwardVolume(vol);
}

void handlePlayerItemChanged(AVPlayer *player, AVPlayerItem *prevItem) {
    if (!player) return;
    AVPlayerItem *cur = player.currentItem;
    if (cur && objc_getAssociatedObject(cur, kBridgedTrackMetaKey)) {
        {
            UnfairLockGuard guard(g_lock);
            weakStateLocked().observedPlayer = player;
        }
        activateBridgedPlayerItem(cur, player.rate > 0.01f);
        return;
    }
    stopActiveIfObserved(player, prevItem, player.rate <= 0.01f);
}

void swz_AVPlayer_replaceCurrentItem(id self, SEL _cmd, AVPlayerItem *item) {
    AVPlayer *player = static_cast<AVPlayer *>(self);
    AVPlayerItem *prevItem = player ? player.currentItem : nil;
    g_orig_AVPlayer_replaceCurrentItem(self, _cmd, item);
    handlePlayerItemChanged(player, prevItem);
}

void swz_AVQueuePlayer_replaceCurrentItem(id self, SEL _cmd, AVPlayerItem *item) {
    AVPlayer *player = static_cast<AVPlayer *>(self);
    AVPlayerItem *prevItem = player ? player.currentItem : nil;
    g_orig_AVQueuePlayer_replaceCurrentItem(self, _cmd, item);
    handlePlayerItemChanged(player, prevItem);
}

void swz_AVQueuePlayer_advanceToNextItem(id self, SEL _cmd) {
    AVPlayer *player = static_cast<AVPlayer *>(self);
    AVPlayerItem *prevItem = player ? player.currentItem : nil;
    g_orig_AVQueuePlayer_advanceToNextItem(self, _cmd);
    handlePlayerItemChanged(player, prevItem);
}

void swz_AVQueuePlayer_removeAllItems(id self, SEL _cmd) {
    AVPlayer *player = static_cast<AVPlayer *>(self);
    AVPlayerItem *prevItem = player ? player.currentItem : nil;
    g_orig_AVQueuePlayer_removeAllItems(self, _cmd);
    handlePlayerItemChanged(player, prevItem);
}

void swz_MPC_setRelVol(id self, SEL _cmd, float vol) {
    g_orig_MPC_setRelVol(self, _cmd, vol);
    forwardVolume(vol);
}

// --- Poll & clock-sync loop (full UniXNU MusicBridge parity) ----------------

dispatch_queue_t g_pollQueue = nil;
dispatch_source_t g_pollTimer = nil;

void pollFairPlayAndSyncClock() {
    if (g_terminating.load(std::memory_order_acquire)) {
        return;
    }
    auto *fp = g_fpPtr.load(std::memory_order_acquire);
    if (!fp) return;

    int64_t activeTrack = 0;
    bool initialWantPlaying = false;
    bool initialHoldActive = false;
    bool isLive = false;
    {
        UnfairLockGuard guard(g_lock);
        activeTrack = g_activeTrackID;
        initialWantPlaying = g_lastSentPlaying;
        initialHoldActive = bufferHoldLocked().active;
        isLive = g_activeIsLive;
    }
    if (activeTrack <= 0) {
        return;
    }

    unixnu::music::EmeStateSnapshot st = fp->getState();
    bool stateOk = st.ok;
    bool ready = stateOk && st.chromeReady;
    bool authorized = stateOk && st.authorized;
    std::string playStateStd = stateOk ? st.playbackState : "none";
    double fpTime = stateOk ? st.currentTime : 0.0;
    double sampledAt = stateOk ? st.timeSampledAt : 0.0;
    std::string expectedID = std::to_string(activeTrack);
    bool idMatch = stateOk && (st.nowPlayingId == expectedID);
    bool loading = stateOk && (playStateStd == "loading");
    bool backendError = stateOk && (playStateStd == "error") &&
                        (st.adamId.empty() || st.adamId == expectedID);
    bool fpPlaying = stateOk && (playStateStd == "playing");
    bool trackEnded = !isLive && idMatch && (playStateStd == "ended" || playStateStd == "completed");

    if (backendError) {
        bool clearedHold = false;
        {
            UnfairLockGuard guard(g_lock);
            if (g_activeTrackID == activeTrack && bufferHoldLocked().active) {
                bufferHoldLocked().active = false;
                clearedHold = true;
            }
        }
        initialHoldActive = false;
        if (clearedHold) {
            os_log(bridgeLog(), "OneiOS MusicBridge: release playhead hold for %lld: FairPlay error (%{public}s)",
                   static_cast<long long>(activeTrack), st.error.c_str());
        }
    }

    // Re-send loadPlay if controller lost the track while Music is playing it.
    if (stateOk) {
        bool wantPlaying = false;
        double sinceLoad = 0.0;
        {
            UnfairLockGuard guard(g_lock);
            wantPlaying = g_lastSentPlaying;
            sinceLoad = monotonicSeconds() - g_lastLoadSentMono;
        }
        if (shouldResendLoad(authorized, idMatch, loading, wantPlaying, sinceLoad)) {
            dispatch_async(dispatch_get_main_queue(), ^{
                if (g_terminating.load(std::memory_order_acquire)) return;
                AVPlayerItem *pi = nil;
                {
                    UnfairLockGuard guard(g_lock);
                    if (g_activeTrackID != activeTrack || !g_lastSentPlaying ||
                        monotonicSeconds() - g_lastLoadSentMono < kLoadResendInterval) {
                        return;
                    }
                    pi = weakStateLocked().activePlayerItem;
                }
                if (pi) {
                    os_log(bridgeLog(), "OneiOS MusicBridge: resending loadPlay for %lld (state=%{public}s)",
                           static_cast<long long>(activeTrack), playStateStd.c_str());
                    activateBridgedPlayerItem(pi, true, /*isResend=*/true);
                }
            });
            return;
        }
    }

    // Reconcile play/pause mismatch between Music.app and FairPlay controller.
    if (stateOk && ready && authorized) {
        BackendPlayState bps = BackendPlayState::Other;
        if (fpPlaying) {
            bps = BackendPlayState::Playing;
        } else if (playStateStd == "paused" || playStateStd == "stopped") {
            bps = BackendPlayState::Paused;
        }
        double now = monotonicSeconds();
        PlayStateAction act = PlayStateAction::None;
        {
            UnfairLockGuard guard(g_lock);
            bool wantPlaying = g_lastSentPlaying;
            bool mismatch = g_hasSentPlayState && idMatch && !loading &&
                            ((wantPlaying && bps == BackendPlayState::Paused) ||
                             (!wantPlaying && bps == BackendPlayState::Playing));
            if (!mismatch) {
                g_playMismatchSinceMono = 0.0;
            } else if (g_playMismatchSinceMono == 0.0) {
                g_playMismatchSinceMono = now;
            }
            double mismatchFor = mismatch ? now - g_playMismatchSinceMono : 0.0;
            act = playStateAction(wantPlaying, idMatch, loading, bps, mismatchFor, now - g_lastPlayStateResendMono);
            if (act != PlayStateAction::None) {
                g_lastPlayStateResendMono = now;
                g_playMismatchSinceMono = 0.0;
                if (act == PlayStateAction::Play) {
                    clockSyncLocked().postPlaySyncPending = true;
                }
            }
        }
        if (act == PlayStateAction::Play && !g_terminating.load(std::memory_order_acquire)) {
            os_log(bridgeLog(), "OneiOS MusicBridge: resending play for %lld", static_cast<long long>(activeTrack));
            fp->play();
        } else if (act == PlayStateAction::Pause && !g_terminating.load(std::memory_order_acquire)) {
            os_log(bridgeLog(), "OneiOS MusicBridge: resending pause for %lld", static_cast<long long>(activeTrack));
            fp->pause();
        }
    }

    if (isLive) {
        return;
    }

    if (!stateOk || !ready || !authorized) {
        bool needMainHold = initialWantPlaying && initialHoldActive;
        if (!needMainHold) {
            UnfairLockGuard guard(g_lock);
            ClockSyncState &cs = clockSyncLocked();
            if (g_activeTrackID == activeTrack && cs.playingSince >= 0.0) {
                cs.postPlaySyncPending = true;
                cs.playingSince = -1.0;
                cs.leadCheckPending = false;
                cs.followUpAllowed = false;
                cs.driftSince = -1.0;
                cs.driftSign = 0;
            }
            return;
        }
    }

    dispatch_async(dispatch_get_main_queue(), ^{
        if (g_terminating.load(std::memory_order_acquire)) return;
        AVPlayerItem *pi = nil;
        bool wantPlaying = false;
        bool holdActive = false;
        double holdTarget = 0.0;
        double holdSince = 0.0;
        {
            UnfairLockGuard guard(g_lock);
            if (g_activeTrackID != activeTrack) return;
            pi = weakStateLocked().activePlayerItem;
            wantPlaying = g_lastSentPlaying;
            const BufferHoldState &bh = bufferHoldLocked();
            holdActive = bh.active;
            holdTarget = bh.targetStart;
            holdSince = bh.sinceMono;
        }
        if (!pi || !wantPlaying) return;

        double now = monotonicSeconds();
        double localTime = CMTimeGetSeconds(pi.currentTime);
        if (!isfinite(localTime)) return;

        bool fpPlayingThisTrack =
            stateOk && ready && authorized && idMatch && fpPlaying &&
            (!holdActive || fabs(fpTime - holdTarget) < 5.0 || (now - holdSince) >= 2.0);

        double pinTarget = 0.0;
        bool shouldPin = false;
        {
            UnfairLockGuard guard(g_lock);
            if (g_activeTrackID != activeTrack) return;
            shouldPin = bufferHoldStep(bufferHoldLocked(), wantPlaying, fpPlayingThisTrack, trackEnded,
                                       backendError, localTime, now, &pinTarget);
            if (shouldPin) {
                g_seekGraceUntilMono = std::max(g_seekGraceUntilMono, now + 0.9);
            }
        }
        if (shouldPin) {
            ScopedInternalSeek seekGuard;
            CMTime holdAt = CMTimeMakeWithSeconds(pinTarget, 1000);
            [pi seekToTime:holdAt toleranceBefore:kCMTimeZero toleranceAfter:kCMTimeZero completionHandler:^(BOOL) {}];
            return;
        }

        if (!stateOk || !ready || !authorized) {
            UnfairLockGuard guard(g_lock);
            ClockSyncState &cs = clockSyncLocked();
            if (cs.playingSince >= 0.0) {
                cs.postPlaySyncPending = true;
                cs.playingSince = -1.0;
                cs.leadCheckPending = false;
                cs.followUpAllowed = false;
                cs.driftSince = -1.0;
                cs.driftSign = 0;
            }
            return;
        }

        double sampleAge = sampleAgeSeconds(sampledAt, [[NSDate date] timeIntervalSince1970]);
        double target = 0.0;
        bool realign = false;
        {
            UnfairLockGuard guard(g_lock);
            if (g_activeTrackID != activeTrack) return;
            ClockSyncState &cs = clockSyncLocked();
            cs.graceUntil = std::max(cs.graceUntil, g_seekGraceUntilMono);
            realign = clockSyncStep(cs, localTime, fpTime, sampleAge, fpPlayingThisTrack, idMatch, now, &target);
            g_seekGraceUntilMono = std::max(g_seekGraceUntilMono, cs.graceUntil);
        }
        if (realign) {
            ScopedInternalSeek seekGuard;
            CMTime at = CMTimeMakeWithSeconds(target, 1000);
            [pi seekToTime:at toleranceBefore:kCMTimeZero toleranceAfter:kCMTimeZero completionHandler:^(BOOL) {}];
            return;
        }
        if (trackEnded) {
            CMTime dur = pi.duration;
            double durSec = CMTimeGetSeconds(dur);
            if (isfinite(durSec) && durSec > 1.0 && localTime > 1.0 && (durSec - localTime) > 0.15) {
                ScopedInternalSeek seekGuard;
                [pi seekToTime:dur toleranceBefore:kCMTimeZero toleranceAfter:kCMTimeZero completionHandler:^(BOOL) {}];
            }
        }
    });
}

// --- Hook installation ------------------------------------------------------

template <typename FnPtr>
bool hookInstanceMethod(Class cls, SEL sel, FnPtr replacement, FnPtr *origOut) {
    if (!cls) return false;
    Method m = class_getInstanceMethod(cls, sel);
    if (!m) return false;
    *origOut = reinterpret_cast<FnPtr>(method_setImplementation(m, reinterpret_cast<IMP>(replacement)));
    return (*origOut != nullptr);
}

template <typename FnPtr>
bool hookClassMethod(Class cls, SEL sel, FnPtr replacement, FnPtr *origOut) {
    if (!cls) return false;
    Method m = class_getClassMethod(cls, sel);
    if (!m) return false;
    *origOut = reinterpret_cast<FnPtr>(method_setImplementation(m, reinterpret_cast<IMP>(replacement)));
    return (*origOut != nullptr);
}

void installHooks() {
    static dispatch_once_t onceToken;
    dispatch_once(&onceToken, ^{
        int hookedCount = 0;
        Class mpcItem = objc_getClass("MPCModelGenericAVItem");
        Class mpItem = objc_getClass("MPAVItem");

        // MPCModelGenericAVItem / MPAVItem asset load & HLS interception.
        SEL loadCompSel = sel_registerName("loadAssetAndPlayerItemWithTask:completion:");
        Method mpcLoadM = mpcItem ? class_getInstanceMethod(mpcItem, loadCompSel) : nullptr;
        Method mpLoadM = mpItem ? class_getInstanceMethod(mpItem, loadCompSel) : nullptr;
        if (mpcLoadM) {
            if (hookInstanceMethod(mpcItem, loadCompSel, swz_MPC_loadWithTaskComp, &g_orig_MPC_loadWithTaskComp)) {
                ++hookedCount;
            }
        }
        if (mpLoadM && mpLoadM != mpcLoadM) {
            if (hookInstanceMethod(mpItem, loadCompSel, swz_MP_loadWithTaskComp, &g_orig_MP_loadWithTaskComp)) {
                ++hookedCount;
            }
        }
        if (hookInstanceMethod(mpcItem, sel_registerName("cachableAssetWithURL:isHLS:options:"),
                               swz_MPC_cachableAsset, &g_orig_MPC_cachableAsset)) {
            ++hookedCount;
        }
        if (hookInstanceMethod(
                mpcItem,
                sel_registerName("_prepareAssetForHLSPlayback:loadResult:destinationURL:storeRequestContext:urlBag:accountIdentifier:isStoreKeyServer:"),
                swz_MPC_prepareHLS, &g_orig_MPC_prepareHLS)) {
            ++hookedCount;
        }

        SEL becomeSel = sel_registerName("_didBecomeActivePlayerItem");
        SEL resignSel = sel_registerName("_didResignActivePlayerItem");
        Method mpcBecome = mpcItem ? class_getInstanceMethod(mpcItem, becomeSel) : nullptr;
        Method mpBecome = mpItem ? class_getInstanceMethod(mpItem, becomeSel) : nullptr;
        if (mpcBecome && hookInstanceMethod(mpcItem, becomeSel, swz_MPC_didBecomeActive, &g_orig_MPC_didBecomeActive)) {
            ++hookedCount;
        }
        if (mpBecome && mpBecome != mpcBecome &&
            hookInstanceMethod(mpItem, becomeSel, swz_MP_didBecomeActive, &g_orig_MP_didBecomeActive)) {
            ++hookedCount;
        }
        Method mpcResign = mpcItem ? class_getInstanceMethod(mpcItem, resignSel) : nullptr;
        Method mpResign = mpItem ? class_getInstanceMethod(mpItem, resignSel) : nullptr;
        if (mpcResign && hookInstanceMethod(mpcItem, resignSel, swz_MPC_didResignActive, &g_orig_MPC_didResignActive)) {
            ++hookedCount;
        }
        if (mpResign && mpResign != mpcResign &&
            hookInstanceMethod(mpItem, resignSel, swz_MP_didResignActive, &g_orig_MP_didResignActive)) {
            ++hookedCount;
        }

        // Local fairplayd lease-prevention hooks (gated on corefp-helper availability).
        if (hookInstanceMethod(mpcItem, sel_registerName("shouldPreventPlayback"),
                               swz_MPC_shouldPrevent, &g_orig_MPC_shouldPrevent)) {
            ++hookedCount;
        }
        if (hookInstanceMethod(mpcItem, sel_registerName("leasePlaybackPreventionState"),
                               swz_MPC_preventionState, &g_orig_MPC_preventionState)) {
            ++hookedCount;
        }
        if (hookInstanceMethod(
                mpcItem,
                sel_registerName("_prepareLeaseWithShouldRequireLeaseAcquisition:completesWhenRequestSent:completionHandler:"),
                swz_MPC_prepareLease3, &g_orig_MPC_prepareLease3)) {
            ++hookedCount;
        }
        if (hookInstanceMethod(
                mpcItem,
                sel_registerName("_prepareLeaseWithShouldRequireLeaseAcquisition:completionHandler:"),
                swz_MPC_prepareLease2, &g_orig_MPC_prepareLease2)) {
            ++hookedCount;
        }
        if (hookInstanceMethod(objc_getClass("MPCLeaseController"), sel_registerName("requestLeaseForItem:completion:"),
                               swz_LeaseCtrl_request, &g_orig_LeaseCtrl_request)) {
            ++hookedCount;
        }
        if (hookInstanceMethod(objc_getClass("_MPCLeaseManager"),
                               sel_registerName("prepareForPlaybackWithAccount:completion:"),
                               swz_LeaseMgr_prepare, &g_orig_LeaseMgr_prepare)) {
            ++hookedCount;
        }
        Class leaseStatusCls = objc_getClass("ICMusicSubscriptionLeaseStatus");
        if (hookInstanceMethod(leaseStatusCls, sel_registerName("isTakenDueToLeasePrevention"),
                               swz_LeaseStatus_takenPrev, &g_orig_LeaseStatus_takenPrev)) {
            ++hookedCount;
        }
        // Keep hasOnlinePlaybackKeys real so Music.app runs the real subscription keybag
        // acquisition flow through our native libCoreFP.so ICMusicSubscriptionFairPlayController hooks.
        (void)g_orig_LeaseStatus_hasOnline;
        (void)swz_LeaseStatus_hasOnline;
        Class fpCtrlCls = objc_getClass("ICMusicSubscriptionFairPlayController");
        if (hookInstanceMethod(fpCtrlCls,
                               sel_registerName("generateSubscriptionBagRequestWithAccountUniqueIdentifier:transactionType:machineIDData:completionHandler:"),
                               swz_FP_genBag, &g_orig_FP_genBag)) {
            ++hookedCount;
        }
        if (hookInstanceMethod(fpCtrlCls,
                               sel_registerName("generateSubscriptionLeaseRequestWithAccountUniqueID:transactionType:certificateData:assetIDData:completionHandler:"),
                               swz_FP_genLease, &g_orig_FP_genLease)) {
            ++hookedCount;
        }
        if (hookInstanceMethod(fpCtrlCls, sel_registerName("importSubscriptionKeyBagData:leaseInfoData:completionHandler:"),
                               swz_FP_importKBLease, &g_orig_FP_importKBLease)) {
            ++hookedCount;
        }
        if (hookInstanceMethod(fpCtrlCls, sel_registerName("importSubscriptionKeyBagData:completionHandler:"),
                               swz_FP_importKB, &g_orig_FP_importKB)) {
            ++hookedCount;
        }
        if (hookInstanceMethod(fpCtrlCls, sel_registerName("getKeyStatusForAccountUniqueIdentifier:error:"),
                               swz_FP_keyStatusForAcct, &g_orig_FP_keyStatusForAcct)) {
            ++hookedCount;
        }
        if (hookInstanceMethod(fpCtrlCls, sel_registerName("getKeyStatusListWithCompletionHandler:"),
                               swz_FP_keyStatusList, &g_orig_FP_keyStatusList)) {
            ++hookedCount;
        }
        if (hookInstanceMethod(fpCtrlCls, sel_registerName("stopSubscriptionLeaseWithCompletion:"),
                               swz_FP_stopLease, &g_orig_FP_stopLease)) {
            ++hookedCount;
        }
        if (hookInstanceMethod(objc_getClass("ICURLResponse"),
                               sel_registerName("initWithURLResponse:urlRequest:bodyData:performanceMetrics:"),
                               swz_ICURLResp_init, &g_orig_ICURLResp_init)) {
            ++hookedCount;
        }
        if (hookInstanceMethod(objc_getClass("ICRadioGetTracksRequest"),
                               sel_registerName("performWithResponseHandler:"),
                               swz_ICRadio_perform, &g_orig_ICRadio_perform)) {
            ++hookedCount;
        }

        // AVFoundation fallback interception + playback state sync.
        if (hookClassMethod([AVURLAsset class], @selector(URLAssetWithURL:options:),
                            swz_AVURLAsset_class, &g_orig_AVURLAsset_class)) {
            ++hookedCount;
        }
        if (hookInstanceMethod([AVURLAsset class], @selector(initWithURL:options:),
                               swz_AVURLAsset_init, &g_orig_AVURLAsset_init)) {
            ++hookedCount;
        }
        if (hookInstanceMethod(objc_getClass("AVContentKeySession"),
                               sel_registerName("addContentKeyRecipient:"),
                               swz_CKS_addRecipient, &g_orig_CKS_addRecipient)) {
            ++hookedCount;
        }
        if (hookInstanceMethod([AVPlayerItem class],
                               @selector(initWithAsset:automaticallyLoadedAssetKeys:),
                               swz_AVPlayerItem_init, &g_orig_AVPlayerItem_init)) {
            ++hookedCount;
        }
        if (hookInstanceMethod([AVPlayerItem class],
                               @selector(seekToTime:toleranceBefore:toleranceAfter:completionHandler:),
                               swz_AVPlayerItem_seek, &g_orig_AVPlayerItem_seek)) {
            ++hookedCount;
        }

        hookInstanceMethod([AVPlayer class], @selector(setRate:), swz_AVPlayer_setRate, &g_orig_AVPlayer_setRate);
        hookInstanceMethod([AVPlayer class], @selector(play), swz_AVPlayer_play, &g_orig_AVPlayer_play);
        hookInstanceMethod([AVPlayer class], @selector(pause), swz_AVPlayer_pause, &g_orig_AVPlayer_pause);
        hookInstanceMethod([AVPlayer class], @selector(setVolume:), swz_AVPlayer_setVolume, &g_orig_AVPlayer_setVolume);

        SEL replaceSel = @selector(replaceCurrentItemWithPlayerItem:);
        Method avReplace = class_getInstanceMethod([AVPlayer class], replaceSel);
        Method qpReplace = class_getInstanceMethod([AVQueuePlayer class], replaceSel);
        hookInstanceMethod([AVPlayer class], replaceSel,
                           swz_AVPlayer_replaceCurrentItem, &g_orig_AVPlayer_replaceCurrentItem);
        if (qpReplace && qpReplace != avReplace) {
            hookInstanceMethod([AVQueuePlayer class], replaceSel,
                               swz_AVQueuePlayer_replaceCurrentItem, &g_orig_AVQueuePlayer_replaceCurrentItem);
        }
        hookInstanceMethod([AVQueuePlayer class], @selector(advanceToNextItem),
                           swz_AVQueuePlayer_advanceToNextItem, &g_orig_AVQueuePlayer_advanceToNextItem);
        hookInstanceMethod([AVQueuePlayer class], @selector(removeAllItems),
                           swz_AVQueuePlayer_removeAllItems, &g_orig_AVQueuePlayer_removeAllItems);
        hookInstanceMethod(objc_getClass("MPCPlaybackEngine"), sel_registerName("setRelativeVolume:"),
                           swz_MPC_setRelVol, &g_orig_MPC_setRelVol);

        [[NSNotificationCenter defaultCenter]
            addObserverForName:AVPlayerRateDidChangeNotification
                        object:nil
                         queue:nil
                    usingBlock:^(NSNotification *note) {
                        if ([note.object isKindOfClass:[AVPlayer class]]) {
                            AVPlayer *p = static_cast<AVPlayer *>(note.object);
                            notifyPlayerRate(p, p.rate);
                        }
                    }];
        [[NSNotificationCenter defaultCenter]
            addObserverForName:@"UIApplicationWillTerminateNotification"
                        object:nil
                         queue:nil
                    usingBlock:^(NSNotification *note) {
                        (void)note;
                        sendTerminationStopOnce();
                    }];
        atexit(sendTerminationStopOnce);

        g_pollQueue = dispatch_queue_create("org.oneios.music-bridge.poll", DISPATCH_QUEUE_SERIAL);
        g_pollTimer = dispatch_source_create(DISPATCH_SOURCE_TYPE_TIMER, 0, 0, g_pollQueue);
        dispatch_source_set_timer(g_pollTimer,
                                  dispatch_time(DISPATCH_TIME_NOW, 250 * NSEC_PER_MSEC),
                                  250 * NSEC_PER_MSEC,
                                  40 * NSEC_PER_MSEC);
        dispatch_source_set_event_handler(g_pollTimer, ^{
            pollFairPlayAndSyncClock();
        });
        dispatch_resume(g_pollTimer);

        // Warm up corefp-helper probe off the main thread shortly after launch.
        dispatch_after(dispatch_time(DISPATCH_TIME_NOW, 1200 * NSEC_PER_MSEC),
                       dispatch_get_global_queue(QOS_CLASS_UTILITY, 0), ^{
                           if (!g_terminating.load(std::memory_order_acquire) && coreFpFairPlayAvailable()) {
                               (void)getOrCreateFairPlayController();
                           }
                       });

        os_log(bridgeLog(), "OneiOS MusicBridge: installed %d iOS Music.app FairPlay Streaming & lease hooks",
               hookedCount);
    });
}

} // namespace

__attribute__((constructor))
static void oneios_music_bridge_init(void) {
    const char *prog = getprogname();
    if (!prog || strcmp(prog, "Music") != 0) {
        return;
    }
    const char *disabled = getenv("ONEIOS_MUSIC_BRIDGE_DISABLE");
    if (disabled && strcmp(disabled, "1") == 0) {
        return;
    }
    installHooks();
}
