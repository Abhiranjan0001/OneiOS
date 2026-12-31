// SPDX-License-Identifier: MIT
#import "store.h"

#include <CommonCrypto/CommonKeyDerivation.h>
#include <CommonCrypto/CommonCryptoError.h>
#include <fcntl.h>
#include <sys/file.h>
#include <sys/stat.h>
#include <unistd.h>

static NSString *const ErrorDomain = @"org.oneios.Passcode";
static const uint8_t RecordVersion = 1;
static const unsigned Rounds = 100000;

_Static_assert(sizeof(PasscodeRecord) == 112, "persistent record layout");

static BOOL transfer(int fd, void *buffer, size_t size, BOOL writing)
{
    size_t done = 0;
    while (done != size) {
        char *bytes = buffer;
        ssize_t count = writing ? write(fd, bytes + done, size - done) : read(fd, bytes + done, size - done);
        if (count < 0 && errno == EINTR) continue;
        if (count <= 0) return NO;
        done += (size_t)count;
    }
    return YES;
}

static BOOL privateFile(const struct stat *info)
{
    return S_ISREG(info->st_mode) && (info->st_mode & 0777) == 0600 && info->st_uid == geteuid()
        && info->st_nlink == 1;
}

PasscodeStoreResult PasscodeRead(const char *path, PasscodeRecord *record)
{
    memset(record, 0, sizeof(*record));
    int fd = open(path, O_RDONLY | O_CLOEXEC | O_NOFOLLOW | O_NONBLOCK);
    if (fd < 0) return errno == ENOENT ? PasscodeStoreEmpty : PasscodeStoreInvalid;
    struct stat info;
    BOOL valid = fstat(fd, &info) == 0 && privateFile(&info) && info.st_size == sizeof(*record)
        && transfer(fd, record, sizeof(*record), NO) && record->version == RecordVersion
        && record->style <= PasscodeAlphanumeric && record->created > 0;
    close(fd);
    if (!valid) memset(record, 0, sizeof(*record));
    return valid ? PasscodeStoreEnrolled : PasscodeStoreInvalid;
}

BOOL PasscodeValid(NSString *code)
{
    NSUInteger bytes = [code lengthOfBytesUsingEncoding:NSUTF8StringEncoding];
    return code.length >= 4 && bytes >= 4 && bytes <= 256;
}

static BOOL derive(NSString *code, const uint8_t salt[32], uint8_t digest[64])
{
    if (!PasscodeValid(code)) return NO;
    NSData *bytes = [code dataUsingEncoding:NSUTF8StringEncoding];
    return bytes != nil && CCKeyDerivationPBKDF(kCCPBKDF2, bytes.bytes, bytes.length, salt, 32,
                                               kCCPRFHmacAlgSHA512, Rounds, digest, 64) == kCCSuccess;
}

BOOL PasscodeMatches(const PasscodeRecord *record, NSString *code)
{
    uint8_t digest[64] = {0};
    BOOL matches = record->version == RecordVersion && derive(code, record->salt, digest)
        && timingsafe_bcmp(digest, record->digest, sizeof(digest)) == 0;
    memset_s(digest, sizeof(digest), 0, sizeof(digest));
    return matches;
}

NSInteger PasscodeRetryDelay(unsigned failures)
{
    if (failures >= 8) return 900;
    if (failures == 7) return 300;
    if (failures >= 5) return 60;
    return 0;
}

static PasscodeStyle style(NSString *code)
{
    NSCharacterSet *nondigits = [[NSCharacterSet characterSetWithCharactersInString:@"0123456789"] invertedSet];
    if ([code rangeOfCharacterFromSet:nondigits].location != NSNotFound) return PasscodeAlphanumeric;
    if (code.length == 4) return PasscodeFourDigits;
    return code.length == 6 ? PasscodeSixDigits : PasscodeCustomDigits;
}

static BOOL save(const char *path, PasscodeRecord *record)
{
    char temporary[PATH_MAX];
    int length = snprintf(temporary, sizeof(temporary), "%s.XXXXXX", path);
    if (length < 0 || (size_t)length >= sizeof(temporary)) return NO;
    int fd = mkstemp(temporary);
    if (fd < 0) return NO;
    BOOL written = fchmod(fd, 0600) == 0 && transfer(fd, record, sizeof(*record), YES) && fsync(fd) == 0;
    if (close(fd) != 0) written = NO;
    if (written && rename(temporary, path) == 0) return YES;
    unlink(temporary);
    return NO;
}

static BOOL fail(NSError **error, NSInteger code, NSString *message)
{
    if (error) *error = [NSError errorWithDomain:ErrorDomain code:code
                                       userInfo:@{NSLocalizedDescriptionKey: message}];
    return NO;
}

BOOL PasscodeChange(const char *path, NSString *old, NSString *replacement, NSError **error)
{
    if (error) *error = nil;
    if (!replacement || (replacement.length && !PasscodeValid(replacement))) {
        return fail(error, 2, @"Use a passcode of at least four characters and at most 256 UTF-8 bytes.");
    }

    char lockPath[PATH_MAX];
    int length = snprintf(lockPath, sizeof(lockPath), "%s.lock", path);
    if (length < 0 || (size_t)length >= sizeof(lockPath)) return fail(error, 3, @"Cannot open passcode storage.");
    int lock = open(lockPath, O_RDWR | O_CREAT | O_NOFOLLOW | O_CLOEXEC | O_NONBLOCK, 0600);
    if (lock < 0) return fail(error, 3, @"Cannot open passcode storage.");

    struct stat info;
    BOOL locked = fstat(lock, &info) == 0 && privateFile(&info) && flock(lock, LOCK_EX) == 0;
    PasscodeRecord record, next = {0};
    PasscodeStoreResult state = locked ? PasscodeRead(path, &record) : PasscodeStoreInvalid;
    BOOL ok;
    if (state == PasscodeStoreInvalid) {
        ok = fail(error, 3, @"Cannot read passcode storage.");
    } else if ((state == PasscodeStoreEnrolled && !PasscodeMatches(&record, old))
               || (state == PasscodeStoreEmpty && old.length)) {
        ok = fail(error, 1, @"The current passcode is incorrect.");
    } else if (replacement.length == 0) {
        ok = state == PasscodeStoreEmpty || unlink(path) == 0;
    } else {
        next.version = RecordVersion;
        next.style = (uint8_t)style(replacement);
        next.created = (int64_t)[NSDate date].timeIntervalSince1970;
        arc4random_buf(next.salt, sizeof(next.salt));
        ok = next.created > 0 && derive(replacement, next.salt, next.digest) && save(path, &next);
    }
    memset_s(&record, sizeof(record), 0, sizeof(record));
    memset_s(&next, sizeof(next), 0, sizeof(next));
    close(lock);
    if (!ok && (!error || !*error)) return fail(error, 3, @"Cannot save the passcode.");
    return ok;
}
