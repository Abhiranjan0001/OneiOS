// SPDX-License-Identifier: MIT
// The Apps tab supplies a confirmed local copy. idroid-installd owns installation,
// registration, and recovery. The ZIP reader and receipt parser also run in
// the host test without Foundation.
#include <errno.h>
#include <fcntl.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>
#include <zlib.h>

#ifdef __OBJC__
#import "OneiOSImport.h"
#import "OneiOSAppsTab.h"
#include <notify.h>
#include <removefile.h>
#endif

enum {
    MaxEntries = 32768, MaxDepth = 32, MaxPath = 768, MaxComponent = 255,
    MaxFile = 1 << 30, MaxPlist = 16 << 20, Chunk = 64 << 10, MaxReceipt = 4096
};
static const uint64_t MaxBytes = 2ULL << 30;
static const int DirectoryFlags = O_RDONLY | O_DIRECTORY | O_NOFOLLOW | O_CLOEXEC;
static const int ReadFlags = O_RDONLY | O_NOFOLLOW | O_CLOEXEC | O_NONBLOCK;

static uint16_t le16(const uint8_t *p) {
    return p[0] | (uint16_t)p[1] << 8;
}

static uint32_t le32(const uint8_t *p) {
    return le16(p) | (uint32_t)le16(p + 2) << 16;
}

static bool readAt(int fd, void *bytes, size_t size, off_t offset) {
    while (size) {
        ssize_t n = pread(fd, bytes, size, offset);
        if (n < 0 && errno == EINTR) continue;
        if (n <= 0) return false;
        bytes = (uint8_t *)bytes + n;
        size -= n;
        offset += n;
    }
    return true;
}

static bool writeBytes(int fd, const uint8_t *bytes, size_t size) {
    while (size) {
        ssize_t n = write(fd, bytes, size);
        if (n < 0 && errno == EINTR) continue;
        if (n <= 0) return false;
        bytes += n;
        size -= n;
    }
    return true;
}

static bool safeComponent(const char *name, size_t n) {
    if (!n || n > MaxComponent || (n == 1 && name[0] == '.') || (n == 2 && !memcmp(name, "..", 2))) return false;
    for (size_t i = 0; i < n; ++i) {
        unsigned char c = name[i];
        if (c < 32 || c == 127 || c == '/' || c == '\\' || c == ':') return false;
    }
    return true;
}

// Validate raw names before any C string conversion. Only the single top-level
// application is extracted. Skip AppleDouble sidecars, SwiftSupport, artwork, etc.
static bool payloadPath(char *name, size_t n, char *app, char **output) {
    *output = NULL;
    if (!n || memchr(name, 0, n)) return false;
    name[n] = 0;
    while (!strncmp(name, "./", 2)) name += 2;
    if (!*name) return true;
    unsigned depth = 0;
    for (const char *p = name; *p;) {
        size_t len = strcspn(p, "/");
        if (!safeComponent(p, len) || ++depth > MaxDepth) return false;
        p += len;
        if (*p) ++p;
    }
    if (strncmp(name, "Payload/", 8) || !name[8]) return true;
    const char *bundle = name + 8;
    size_t length = strcspn(bundle, "/");
    if (length <= 4 || memcmp(bundle + length - 4, ".app", 4) || !strncmp(bundle, "._", 2)) return true;
    if (bundle[0] == '.' || bundle[length] != '/') return false;
    if (*app && (strlen(app) != length || memcmp(bundle, app, length))) return false;
    memcpy(app, bundle, length);
    app[length] = 0;
    if (!strstr(name, "/._")) *output = name;
    return true;
}

// Walk one component at a time. A pre-existing file, symlink (even an
// intermediate one), or duplicate file must never become an output target.
static int createOutput(int root, char *name, unsigned *directories) {
    int parent = dup(root);
    char *slash;
    while (parent >= 0 && (slash = strchr(name, '/'))) {
        *slash = 0;
        int child = openat(parent, name, DirectoryFlags);
        if (child < 0 && errno == ENOENT && ++*directories <= MaxEntries && mkdirat(parent, name, 0700) == 0)
            child = openat(parent, name, DirectoryFlags);
        close(parent);
        parent = child;
        name = slash + 1;
    }
    if (parent < 0 || !*name) return parent;
    int fd = openat(parent, name, O_RDWR | O_CREAT | O_EXCL | O_NOFOLLOW | O_CLOEXEC, 0600);
    close(parent);
    return fd;
}

typedef struct { uint32_t start, end; } LocalRecord;

static int recordOrder(const void *a, const void *b) {
    uint32_t x = ((const LocalRecord *)a)->start, y = ((const LocalRecord *)b)->start;
    return (x > y) - (x < y);
}

typedef struct {
    uint8_t input[Chunk + 22], output[Chunk], prefix[8];
    LocalRecord records[MaxEntries];
} Buffers;

static const uint32_t Mach64 = 0xfeedfacf, Arm64 = 0x0100000c, FatMagic = 0xbebafeca;
static bool plainMachO(int fd, bool mainExecutable);

// Raw DEFLATE or stored ZIP data. Check the actual output before each write,
// even if a corrupt central directory understates the expanded size.
static bool unpackFile(int zip, int fd, off_t offset, uint32_t packed, uint32_t size, uint32_t crc,
                       bool deflated, Buffers *buf) {
    z_stream stream = {0};
    if (deflated && inflateInit2(&stream, -MAX_WBITS) != Z_OK) return false;
    uint32_t sum = 0;
    size_t prefix = 0;
    bool ok = false;
    int status = Z_OK;
    do {
        if (!stream.avail_in && packed) {
            unsigned n = packed < Chunk ? packed : Chunk;
            if (!readAt(zip, buf->input, n, offset)) break;
            offset += n;
            packed -= n;
            stream.next_in = buf->input;
            stream.avail_in = n;
        }
        uint8_t *data = buf->input;
        unsigned n = stream.avail_in;
        if (deflated) {
            data = buf->output;
            stream.next_out = data;
            stream.avail_out = Chunk;
            status = inflate(&stream, Z_NO_FLUSH);
            if (status != Z_OK && status != Z_STREAM_END) break;
            n = Chunk - stream.avail_out;
        } else {
            stream.avail_in = 0;
            if (!packed) status = Z_STREAM_END;
        }
        if (n > size || !writeBytes(fd, data, n)) break;
        if (prefix < sizeof(buf->prefix)) {
            size_t left = sizeof(buf->prefix) - prefix;
            size_t copy = n < left ? n : left;
            memcpy(buf->prefix + prefix, data, copy);
            prefix += copy;
        }
        sum = (uint32_t)crc32(sum, data, n);
        size -= n;
        if (status == Z_STREAM_END) ok = !packed && !stream.avail_in && !size && sum == crc;
    } while (status != Z_STREAM_END);
    if (deflated) inflateEnd(&stream);
    return ok;
}

static const char *readArchive(int zip, int part, char *app, Buffers *buf) {
    const char *invalid = "The IPA is incomplete or uses an unsupported ZIP format.";
    const char *tooLarge = "The IPA exceeds the size, entry count or compression limit.";
    const char *unsafe = "The IPA contains an unsafe path, link or special file.";
    struct stat st;
    if (fstat(zip, &st) || !S_ISREG(st.st_mode) || st.st_size < 22) return invalid;
    if ((uint64_t)st.st_size > MaxBytes) return tooLarge;

    // Single-disk ZIP32. Find the end record including any archive comment.
    size_t tail = (uint64_t)st.st_size < sizeof(buf->input) ? (size_t)st.st_size : sizeof(buf->input);
    if (!readAt(zip, buf->input, tail, st.st_size - tail)) return invalid;
    size_t i = tail - 22;
    const uint8_t *end = buf->input + i;
    while (le32(end) != 0x06054b50 || i + 22 + le16(end + 20) != tail) {
        if (!i) return invalid;
        --i;
        --end;
    }
    unsigned entries = le16(end + 10);
    uint64_t directory = le32(end + 16), limit = directory + le32(end + 12);
    if (le32(end + 4) || le16(end + 8) != entries || limit != st.st_size - tail + i) return invalid;
    if (entries > MaxEntries) return tooLarge;

    uint64_t pos = directory, expanded = 0, compressed = 0;
    unsigned directories = 0;
    bool info = false;
    for (unsigned index = 0; index < entries; ++index) {
        uint8_t cd[46], local[30];
        if (pos + sizeof(cd) > limit || !readAt(zip, cd, sizeof(cd), pos) ||
            le32(cd) != 0x02014b50 || le16(cd + 34)) return invalid;
        uint16_t flags = le16(cd + 8), method = le16(cd + 10), n = le16(cd + 28);
        uint32_t packed = le32(cd + 20), size = le32(cd + 24), crc = le32(cd + 16);
        uint64_t header = le32(cd + 42);
        if (flags & 0x2041) return "Encrypted ZIP files cannot be installed.";
        if ((flags & ~0x080e) || (method != 0 && method != 8) || (!method && size != packed)) return invalid;
        expanded += size;
        compressed += packed;
        if (expanded > MaxBytes || size > MaxFile || compressed > directory ||
            size > 256ULL * packed + (1 << 20) || expanded > 256 * compressed + (1 << 20)) return tooLarge;
        pos += sizeof(cd);
        char name[MaxPath + 1], other[MaxPath];
        if (!n || n > MaxPath || pos + n > limit || !readAt(zip, name, n, pos)) return invalid;
        pos += n + le16(cd + 30) + le16(cd + 32);
        if (pos > limit || header + sizeof(local) + n > directory || !readAt(zip, local, sizeof(local), header) ||
            le32(local) != 0x04034b50 || le16(local + 26) != n || le16(local + 6) != flags ||
            le16(local + 8) != method || !readAt(zip, other, n, header + sizeof(local)) || memcmp(name, other, n))
            return invalid;
        uint64_t data = header + sizeof(local) + n + le16(local + 28);
        uint64_t recordEnd = data + packed;
        if (recordEnd > directory) return invalid;
        if (flags & 8) {
            // A streaming writer puts the sizes and checksum in a data descriptor.
            uint8_t descriptor[12];
            if (recordEnd + 12 > directory || !readAt(zip, descriptor, 12, recordEnd)) return invalid;
            if (memcmp(descriptor, cd + 16, 12)) {
                if (le32(descriptor) != 0x08074b50 || recordEnd + 16 > directory ||
                    !readAt(zip, descriptor, 12, recordEnd + 4) || memcmp(descriptor, cd + 16, 12)) return invalid;
                recordEnd += 4;
            }
            recordEnd += 12;
        } else if (memcmp(local + 14, cd + 16, 12)) return invalid;
        buf->records[index] = (LocalRecord){(uint32_t)header, (uint32_t)recordEnd};

        bool dir = name[n - 1] == '/';
        unsigned type = le16(cd + 40) & S_IFMT;
        if ((type && type != (dir ? S_IFDIR : S_IFREG)) || (le16(cd + 38) & 0x400) ||
            (dir && (size || crc)) || (!dir && (cd[38] & 0x10))) return unsafe;
        char *path;
        if (!payloadPath(name, n, app, &path)) return unsafe;
        if (!path) continue;
#ifdef __OBJC__
        if (![[NSString alloc] initWithUTF8String:path]) return unsafe;
#endif
        if (!strcmp(path + 8 + strlen(app) + 1, "Info.plist")) {
            if (!size || size > MaxPlist) return "The app has an invalid Info.plist.";
            info = true;
        }
        int out = createOutput(part, path, &directories);
        if (out < 0) return "Could not create a unique file or directory in the installer inbox.";
        bool ok = unpackFile(zip, out, data, packed, size, crc, method == 8, buf);
        // Check embedded extensions and frameworks, too. Peek at bytes already
        // streamed, so ordinary resources never need another file read.
        if (ok && size >= sizeof(buf->prefix)) {
            uint32_t magic = le32(buf->prefix), cpu = le32(buf->prefix + 4);
            bool thin = magic == Mach64 && cpu == Arm64;
            bool universal = magic == FatMagic && __builtin_bswap32(cpu) <= 32;
            if ((thin || universal) && !plainMachO(out, false)) {
                close(out);
                return "The IPA contains invalid or encrypted arm64 code.";
            }
        }
        if (close(out) || !ok) return "Extraction failed. Check the IPA and available storage.";
    }
    if (pos != limit) return invalid;
    // A central directory can be in any order, but no two entries may
    // share a local record or hide a header inside another file's data.
    qsort(buf->records, entries, sizeof(LocalRecord), recordOrder);
    for (unsigned index = 1; index < entries; ++index)
        if (buf->records[index].start < buf->records[index - 1].end) return invalid;
    return info ? NULL : "Choose an IPA containing one app and its Info.plist.";
}

static const char *extractIPA(int zip, int part, char app[MaxComponent + 1]) {
    Buffers *buf = malloc(sizeof(*buf));
    if (!buf) return "There is not enough memory to extract the IPA.";
    app[0] = 0;
    const char *problem = readArchive(zip, part, app, buf);
    free(buf);
    return problem;
}

// Preflight code without loading it. Match the daemon's thin
// arm64 and universal Mach-O formats and reject encrypted or truncated slices.
static bool plainSlice(int fd, off_t start, uint64_t length, bool mainExecutable) {
    uint8_t header[32];
    if (length < sizeof(header) || !readAt(fd, header, sizeof(header), start) ||
        le32(header) != Mach64 || le32(header + 4) != Arm64 || (mainExecutable && le32(header + 12) != 2)) return false;
    uint32_t count = le32(header + 16), size = le32(header + 20);
    if (!count || count > size / 8 || size > length - sizeof(header) || size > (4 << 20)) return false;
    uint8_t *commands = malloc(size);
    if (!commands) return false;
    bool ok = readAt(fd, commands, size, start + sizeof(header));
    size_t offset = 0;
    for (uint32_t i = 0; ok && i < count; ++i) {
        if (size - offset < 8) { ok = false; break; }
        const uint8_t *cmd = commands + offset;
        uint32_t kind = le32(cmd), n = le32(cmd + 4);
        ok = n >= 8 && n <= size - offset && !(n & 7);
        // LC_ENCRYPTION_INFO / LC_ENCRYPTION_INFO_64, cryptid.
        if (kind == 0x21 || kind == 0x2c) ok = ok && n >= 20 && !le32(cmd + 16);
        offset += n;
    }
    free(commands);
    return ok && offset == size;
}

static bool plainMachO(int fd, bool mainExecutable) {
    struct stat st;
    uint8_t head[8];
    if (fstat(fd, &st) || !S_ISREG(st.st_mode) || st.st_nlink != 1 || !readAt(fd, head, 8, 0)) return false;
    if (le32(head) != FatMagic) return plainSlice(fd, 0, st.st_size, mainExecutable);
    uint32_t count = __builtin_bswap32(le32(head + 4));
    if (!count || count > 32) return false;
    bool arm = false;
    for (unsigned i = 0; i < count; ++i) {
        uint8_t arch[20];
        if (!readAt(fd, arch, sizeof(arch), 8 + i * sizeof(arch))) return false;
        uint64_t offset = __builtin_bswap32(le32(arch + 8)), length = __builtin_bswap32(le32(arch + 12));
        if (offset < 8 + count * sizeof(arch) || offset + length > (uint64_t)st.st_size) return false;
        if (__builtin_bswap32(le32(arch)) == Arm64) {
            if (!plainSlice(fd, offset, length, mainExecutable)) return false;
            arm = true;
        }
    }
    return arm || !mainExecutable;
}

static bool plainExecutable(int fd) {
    return plainMachO(fd, true);
}

// The first, nonblocking writer requires a live daemon. Keep our own read
// endpoint on that same FIFO across the write so even a daemon exit cannot
// raise SIGPIPE. No process-wide change to signal handling or blocking opens.
static int openWake(int inbox) {
    struct stat a, b;
    int flags = O_NOFOLLOW | O_NONBLOCK | O_CLOEXEC;
    int writer = openat(inbox, ".wake", O_WRONLY | flags);
    if (writer < 0) return -1;
    int wake = -1;
    if (!fstat(writer, &a) && S_ISFIFO(a.st_mode) && a.st_nlink == 1) {
        wake = openat(inbox, ".wake", O_RDWR | flags);
        if (wake >= 0 && (fstat(wake, &b) || !S_ISFIFO(b.st_mode) || b.st_dev != a.st_dev || b.st_ino != a.st_ino)) {
            close(wake);
            wake = -1;
        }
    }
    close(writer);
    return wake;
}

static bool publishIPA(int inbox, const char *partial, const char *job, int wake) {
    if (renameatx_np(inbox, partial, inbox, job, RENAME_EXCL)) return false;
    // A full FIFO already has a wake pending. If the daemon has claimed
    // the job, let it finish even when this write fails.
    if (writeBytes(wake, (const uint8_t *)"1", 1) || errno == EAGAIN) return true;
    return renameatx_np(inbox, job, inbox, partial, RENAME_EXCL) != 0;
}

typedef enum { ReceiptPending, ReceiptInstalled, ReceiptFailed, ReceiptInvalid } Receipt;

static Receipt consumeReceipt(int results, const char *job, const char *expected, char detail[MaxReceipt + 1]) {
    int fd = openat(results, job, ReadFlags);
    // The daemon atomically replaces the receipt, then hands ownership to mobile.
    if (fd < 0) return errno == ENOENT || errno == EACCES ? ReceiptPending : ReceiptInvalid;
    struct stat st;
    char text[MaxReceipt + 1];
    bool ok = !fstat(fd, &st) && S_ISREG(st.st_mode) && st.st_nlink == 1 && st.st_size > 0 &&
              st.st_size <= MaxReceipt && readAt(fd, text, st.st_size, 0);
    close(fd);
    if (!ok || memchr(text, 0, st.st_size)) return ReceiptInvalid;
    text[st.st_size] = 0;
    char *message = strchr(text, '\n');
    if (!message) return ReceiptInvalid;
    *message++ = 0;
    if (!strcmp(text, "checking") || !strcmp(text, "moving") || !strcmp(text, "registering") ||
        !strcmp(text, "restoring") || !strcmp(text, "waiting")) return ReceiptPending;
    bool success = !strcmp(text, "installed");
    if (success) {
        if (!*message || strcmp(message, expected)) return ReceiptInvalid;
    } else if (strcmp(text, "invalid") && strcmp(text, "failed") && strcmp(text, "restored") &&
               strcmp(text, "recovery")) return ReceiptInvalid;
    memcpy(detail, message, strlen(message) + 1);
    unlinkat(results, job, 0);
    return success ? ReceiptInstalled : ReceiptFailed;
}

#ifdef __OBJC__
static NSString *checkApp(int app, NSString **identifier) {
    int fd = openat(app, "Info.plist", ReadFlags);
    struct stat st;
    NSMutableData *data = nil;
    if (fd >= 0) {
        if (!fstat(fd, &st) && S_ISREG(st.st_mode) && st.st_nlink == 1 && st.st_size > 0 && st.st_size <= MaxPlist) {
            data = [NSMutableData dataWithLength:(NSUInteger)st.st_size];
            if (!readAt(fd, data.mutableBytes, data.length, 0)) data = nil;
        }
        close(fd);
    }
    NSDictionary *info = data ? [NSPropertyListSerialization propertyListWithData:data options:NSPropertyListImmutable
                                                                           format:NULL error:NULL] : nil;
    if (![info isKindOfClass:NSDictionary.class]) return @"The app has no readable Info.plist.";
    NSString *bundle = info[@"CFBundleIdentifier"], *exe = info[@"CFBundleExecutable"];
    NSCharacterSet *allowed = [NSCharacterSet characterSetWithCharactersInString:
        @"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789.-"];
    if (![bundle isKindOfClass:NSString.class] || !bundle.length || bundle.length > MaxComponent ||
        [bundle rangeOfCharacterFromSet:allowed.invertedSet].location != NSNotFound ||
        [bundle hasPrefix:@"."] || [bundle hasSuffix:@"."] || [bundle containsString:@".."])
        return @"The app has an invalid bundle identifier.";
    if (![exe isKindOfClass:NSString.class] || !exe.UTF8String ||
        !safeComponent(exe.UTF8String, [exe lengthOfBytesUsingEncoding:NSUTF8StringEncoding]))
        return @"The app has an invalid executable name.";
    fd = openat(app, exe.UTF8String, ReadFlags);
    if (fd < 0) return @"The app executable is missing.";
    bool plain = plainExecutable(fd);
    close(fd);
    if (!plain) return @"The app needs a valid, unencrypted arm64 executable.";
    *identifier = bundle;
    return nil;
}

static NSString *stageIPA(NSURL *file, int part, NSString **identifier) {
    BOOL scoped = [file startAccessingSecurityScopedResource];
    NSFileCoordinator *coordinator = [[NSFileCoordinator alloc] initWithFilePresenter:nil];
    __block NSString *problem = @"Could not read the selected IPA.";
    // coordinateReadingItemAtURL calls its accessor before returning.
    char name[MaxComponent + 1];
    char *appName = name;
    [coordinator coordinateReadingItemAtURL:file options:NSFileCoordinatorReadingWithoutChanges error:NULL
                                byAccessor:^(NSURL *url) {
        int zip = open(url.fileSystemRepresentation, ReadFlags);
        if (zip < 0) return;
        const char *error = extractIPA(zip, part, appName);
        close(zip);
        problem = error ? [NSString stringWithUTF8String:error] : nil;
    }];
    if (scoped) [file stopAccessingSecurityScopedResource];
    if (problem) return problem;
    int payload = openat(part, "Payload", DirectoryFlags);
    if (payload < 0) return @"The IPA has no Payload directory.";
    int app = openat(payload, appName, DirectoryFlags);
    close(payload);
    if (app < 0) return @"The IPA has no app directory.";
    problem = checkApp(app, identifier);
    close(app);
    return problem;
}

static const char Inbox[] = "/private/var/mobile/Library/OneiOSInbox";
static NSString *const Disabled = @"Installing apps requires an active jailbreak and the OneiOS installer.";
static NSString *const Offline = @"The OneiOS installer is unavailable.";
typedef void (^ImportDone)(BOOL, NSString *);

// All state changes, including notification delivery and the deadline, share
// a serial queue. A single active job also bounds concurrent extraction.
static BOOL importing;

static void submitIPA(NSURL *file, dispatch_queue_t queue, ImportDone done) {
    NSString *job = NSUUID.UUID.UUIDString;
    NSString *partial = [job stringByAppendingString:@".part"];
    NSString *identifier = nil;
    NSString *problem = nil;
    if (!OneiOSAppsEnabled()) problem = Disabled;
    else if (!file.isFileURL || (file.host.length && ![file.host.lowercaseString isEqualToString:@"localhost"]) ||
             ![file.pathExtension.lowercaseString isEqualToString:@"ipa"]) problem = @"Choose a local .ipa file.";

    int inbox = problem ? -1 : open(Inbox, DirectoryFlags);
    int results = inbox < 0 ? -1 : openat(inbox, ".results", DirectoryFlags);
    if (!problem && results < 0) problem = Offline;
    BOOL staged = !problem && mkdirat(inbox, partial.UTF8String, 0700) == 0;
    if (!problem && !staged) problem = @"Could not create an installer staging directory.";
    if (staged) {
        int part = openat(inbox, partial.UTF8String, DirectoryFlags);
        if (part < 0) problem = Offline;
        else {
            problem = stageIPA(file, part, &identifier);
            close(part);
        }
    }

    __block int token = NOTIFY_TOKEN_INVALID;
    __block ImportDone callback = done;
    ImportDone finish = ^(BOOL ok, NSString *detail) {
        if (!callback) return;
        if (token != NOTIFY_TOKEN_INVALID) notify_cancel(token);
        if (results >= 0) close(results);
        importing = NO;
        ImportDone deliver = callback;
        callback = nil;
        dispatch_async(dispatch_get_main_queue(), ^{ deliver(ok, detail); });
    };
    void (^check)(BOOL) = ^(BOOL deadline) {
        if (!callback) return;
        char detail[MaxReceipt + 1];
        Receipt status = consumeReceipt(results, job.UTF8String, identifier.UTF8String, detail);
        if (status == ReceiptPending) {
            if (deadline) finish(NO, @"The installer has not confirmed the result. Check the Home Screen before retrying.");
        } else if (status == ReceiptInvalid) {
            finish(NO, @"The installer returned an invalid receipt.");
        } else {
            NSString *message = [NSString stringWithUTF8String:detail];
            finish(status == ReceiptInstalled, message.length ? message : @"The installer rejected the IPA.");
        }
    };

    // Subscribe before publication. A notification only prompts us to read
    // this job's receipt. Only a matching installed record can report success.
    int wake = problem ? -1 : openWake(inbox);
    if (!problem && wake < 0) problem = Offline;
    struct stat existing;
    if (!problem && (!fstatat(results, job.UTF8String, &existing, AT_SYMLINK_NOFOLLOW) || errno != ENOENT))
        problem = @"Could not reserve a unique installer receipt.";
    if (!problem && notify_register_dispatch("org.oneios.installer.receipt", &token, queue, ^(int ignored) {
        (void)ignored;
        check(NO);
    }) != NOTIFY_STATUS_OK) problem = @"Could not subscribe to installer receipts.";
    if (!problem && !OneiOSAppsEnabled()) problem = Disabled;
    if (!problem) {
        staged = !publishIPA(inbox, partial.UTF8String, job.UTF8String, wake);
        if (staged) problem = @"Could not submit the IPA to the installer.";
    }
    if (wake >= 0) close(wake);
    if (staged) removefileat(inbox, partial.UTF8String, NULL, REMOVEFILE_RECURSIVE);
    if (inbox >= 0) close(inbox);
    if (problem) finish(NO, problem);
    else dispatch_after(dispatch_time(DISPATCH_TIME_NOW, 120 * NSEC_PER_SEC), queue, ^{ check(YES); });
}

void OneiOSImportIPA(NSURL *file, void (^done)(BOOL ok, NSString *detail)) {
    if (!done) return;
    static dispatch_once_t once;
    static dispatch_queue_t queue;
    dispatch_once(&once, ^{ queue = dispatch_queue_create("org.oneios.import", DISPATCH_QUEUE_SERIAL); });
    dispatch_async(queue, ^{
        @autoreleasepool {
            if (importing) {
                dispatch_async(dispatch_get_main_queue(), ^{ done(NO, @"An installation is already in progress."); });
                return;
            }
            importing = YES;
            submitIPA(file, queue, done);
        }
    });
}
#endif
