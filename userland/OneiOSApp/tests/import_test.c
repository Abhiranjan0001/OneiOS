// SPDX-License-Identifier: MIT
// cc -std=c11 -Wall -Wextra -Werror userland/OneiOSApp/tests/import_test.c -lz -o /tmp/oneios-import-test
// /tmp/oneios-import-test [optional arm64e OneiOS executable]
#define _GNU_SOURCE
#include <assert.h>
#include <ftw.h>
#include <signal.h>
#include <stdio.h>
#ifdef __linux__
#define renameatx_np renameat2
#define RENAME_EXCL RENAME_NOREPLACE
#endif
#include "../LinuxUIKit/OneiOSImport.m"

static void put16(uint8_t *p, uint16_t value) {
    p[0] = value;
    p[1] = value >> 8;
}

static void put32(uint8_t *p, uint32_t value) {
    put16(p, value);
    put16(p + 2, value >> 16);
}

static void patch(int fd, off_t at, uint32_t value) {
    uint8_t bytes[4];
    put32(bytes, value);
    assert(pwrite(fd, bytes, 4, at) == 4);
}

static int discard(const char *path, const struct stat *st, int type, struct FTW *info) {
    (void)st; (void)type; (void)info;
    return remove(path);
}

static uint8_t body[2 * Chunk + 39];
static const char *const nested = "Payload/Demo.app/Assets/test";
static int zip, part;
static off_t central, endRecord;

// A stored plist, a configurable first entry and a non-payload entry. Build
// their local and central records independently so tests can corrupt either.
static void fixture(const char *path, mode_t mode, unsigned method, unsigned flags) {
    assert(!mkdir("job.part", 0700));
    part = open("job.part", DirectoryFlags);
    zip = open("input", O_CREAT | O_TRUNC | O_RDWR, 0600);
    assert(part >= 0 && zip >= 0);
    const char *names[] = {path, "./Payload/Demo.app/Info.plist", "SwiftSupport/skip"};
    uint8_t cd[3][46] = {0};
    for (unsigned i = 0; i < 3; ++i) {
        uint8_t local[30] = {0};
        if (i) { mode = S_IFREG; method = flags = 0; }
        uint32_t len = i ? 5 : S_ISDIR(mode) ? 0 : sizeof(body);
        uint32_t packed = len, crc = (uint32_t)crc32(0, body, len);
        uint8_t compressed[sizeof(body) + 256], *data = body;
        if (method == 8) {
            z_stream stream = {0};
            assert(deflateInit2(&stream, 6, Z_DEFLATED, -MAX_WBITS, 8, Z_DEFAULT_STRATEGY) == Z_OK);
            stream.next_in = body;
            stream.avail_in = len;
            stream.next_out = compressed;
            stream.avail_out = sizeof(compressed);
            assert(deflate(&stream, Z_FINISH) == Z_STREAM_END);
            packed = stream.total_out;
            assert(deflateEnd(&stream) == Z_OK);
            data = compressed;
        }
        size_t n = strlen(names[i]);
        put32(cd[i], 0x02014b50);
        put16(cd[i] + 4, 0x0314);
        put16(cd[i] + 6, 20);
        put16(cd[i] + 8, flags);
        put16(cd[i] + 10, method);
        put32(cd[i] + 16, crc);
        put32(cd[i] + 20, packed);
        put32(cd[i] + 24, len);
        put16(cd[i] + 28, n);
        put16(cd[i] + 40, mode);
        put32(cd[i] + 42, lseek(zip, 0, SEEK_CUR));
        put32(local, 0x04034b50);
        memcpy(local + 4, cd[i] + 6, 24);
        if (flags & 8) memset(local + 14, 0, 12);
        assert(writeBytes(zip, local, sizeof(local)));
        assert(writeBytes(zip, (const uint8_t *)names[i], n));
        assert(writeBytes(zip, data, packed));
        if (flags & 8) {
            assert(writeBytes(zip, (const uint8_t *)"PK\007\010", 4));
            assert(writeBytes(zip, cd[i] + 16, 12));
        }
    }
    central = lseek(zip, 0, SEEK_CUR);
    for (unsigned i = 0; i < 3; ++i) {
        assert(writeBytes(zip, cd[i], sizeof(cd[i])));
        assert(writeBytes(zip, (const uint8_t *)names[i], strlen(names[i])));
    }
    endRecord = lseek(zip, 0, SEEK_CUR);
    uint8_t eocd[25] = {0};
    put32(eocd, 0x06054b50);
    put16(eocd + 8, 3);
    put16(eocd + 10, 3);
    put32(eocd + 12, endRecord - central);
    put32(eocd + 16, central);
    put16(eocd + 20, 3);
    assert(writeBytes(zip, eocd, sizeof(eocd)));
}

static void checkFixture(bool valid) {
    char app[MaxComponent + 1];
    const char *problem = extractIPA(zip, part, app);
    assert(valid == (problem == NULL));
    if (valid) {
        assert(!strcmp(app, "Demo.app"));
        assert(access("job.part/SwiftSupport", F_OK) != 0);
        uint8_t content[sizeof(body)];
        int fd = openat(part, nested, ReadFlags);
        assert(fd >= 0 && readAt(fd, content, sizeof(content), 0) && !memcmp(content, body, sizeof(body)));
        close(fd);
        assert(!access("job.part/Payload/Demo.app/Info.plist", F_OK));
    }
    close(zip);
    close(part);
    assert(!nftw("job.part", discard, 16, FTW_DEPTH | FTW_PHYS));
}

static void archives(void) {
    for (size_t i = 0; i < sizeof(body); ++i) body[i] = (uint8_t)(i * 19);
    fixture(nested, S_IFREG, 0, 0);
    checkFixture(true);
    fixture(nested, S_IFREG, 8, 0x0808);
    checkFixture(true);
    // Exercise streams crossing both the compressed and expanded chunk boundaries.
    uint32_t random = 1;
    for (size_t i = 0; i < sizeof(body); ++i) {
        random = 1664525 * random + 1013904223;
        body[i] = random >> 24;
    }
    fixture(nested, S_IFREG, 8, 0);
    checkFixture(true);
    const char *bad[] = {
        "/Payload/Demo.app/file", "Payload/Demo.app/../other", "Payload/Demo.app/../../outside",
        "Payload/Demo.app/invalid\\name", "Payload//Demo.app", "C:/bad", "Payload/Demo.app/./name",
        "Payload/Demo.app/Info.plist", "Payload/Other.app/binary", "Payload/Demo.app/\n"
    };
    for (size_t i = 0; i < sizeof(bad) / sizeof(*bad); ++i) {
        fixture(bad[i], S_IFREG, 0, 0);
        checkFixture(false);
    }
    fixture(nested, S_IFLNK | 0777, 0, 0);
    checkFixture(false);
    fixture(nested, S_IFIFO, 0, 0);
    checkFixture(false);
    fixture(nested, S_IFREG, 8, 1); // encrypted
    checkFixture(false);
    fixture(nested, S_IFREG, 12, 0);
    checkFixture(false);
    fixture(nested, S_IFREG, 0, 0);
    patch(zip, 30, 0); // embedded NUL
    patch(zip, central + 46, 0);
    checkFixture(false);
    fixture(nested, S_IFREG, 0, 0);
    patch(zip, 30, 0x41414141); // local/central disagreement
    checkFixture(false);
    fixture(nested, S_IFREG, 0, 0);
    patch(zip, 30 + strlen(nested), 1); // CRC
    checkFixture(false);
    fixture(nested, S_IFREG, 8, 0);
    patch(zip, 22, 1);
    patch(zip, central + 24, 1); // understated actual expansion
    checkFixture(false);
    fixture(nested, S_IFREG, 8, 0);
    patch(zip, central + 24, 512U << 20); // excessive compression ratio
    patch(zip, 22, 512U << 20);
    checkFixture(false);
    fixture(nested, S_IFREG, 8, 0);
    patch(zip, central + 42, UINT32_MAX);
    checkFixture(false);
    // Move a complete local record inside another one. Both names and all
    // offsets remain in bounds, and the payload itself is otherwise valid.
    const char *outer = "SwiftSupport/outer";
    fixture(outer, S_IFREG, 0, 0);
    uint8_t inner[30 + sizeof("SwiftSupport/skip") - 1 + 5];
    assert(readAt(zip, inner, sizeof(inner), central - sizeof(inner)));
    off_t offset = 30 + strlen(outer);
    assert(pwrite(zip, inner, sizeof(inner), offset) == (ssize_t)sizeof(inner));
    patch(zip, endRecord - strlen("SwiftSupport/skip") - 4, offset);
    checkFixture(false);
    fixture(nested, S_IFREG, 0, 0);
    patch(zip, endRecord + 8, UINT32_MAX);
    checkFixture(false);
    fixture(nested, S_IFREG, 0, 0);
    assert(!ftruncate(zip, endRecord));
    checkFixture(false);
    fixture(nested, S_IFREG, 0, 0);
    assert(!mkdir("outside", 0700));
    assert(!symlinkat("../outside", part, "Payload"));
    checkFixture(false);
    assert(access("outside/Demo.app", F_OK) != 0);
}

static void executables(void) {
    uint8_t bin[56] = {0};
    put32(bin, 0xfeedfacf);
    put32(bin + 4, 0x0100000c);
    put32(bin + 12, 2);
    put32(bin + 16, 1);
    put32(bin + 20, 24);
    put32(bin + 32, 0x2c);
    put32(bin + 36, 24);
    memcpy(body, bin, sizeof(bin));
    put32(body + 12, 6); // an embedded Mach-O dylib
    fixture(nested, S_IFREG, 8, 0);
    checkFixture(true);
    put32(body + 48, 1);
    fixture("Payload/Demo.app/Frameworks/Embedded.dylib", S_IFREG, 8, 0);
    checkFixture(false);
    int fd = open("bin", O_CREAT | O_EXCL | O_RDWR, 0600);
    assert(fd >= 0 && writeBytes(fd, bin, sizeof(bin)) && plainExecutable(fd));
    patch(fd, 48, 1);
    assert(!plainExecutable(fd));
    patch(fd, 36, 0);
    assert(!plainExecutable(fd));
    uint8_t fat[28] = {0xca, 0xfe, 0xba, 0xbe, 0, 0, 0, 1, 1, 0, 0, 12};
    fat[19] = sizeof(fat);
    fat[23] = sizeof(bin);
    assert(lseek(fd, 0, SEEK_SET) == 0 && writeBytes(fd, fat, sizeof(fat)));
    assert(writeBytes(fd, bin, sizeof(bin)) && plainExecutable(fd));
    patch(fd, sizeof(fat) + 48, 1);
    assert(!plainExecutable(fd));
    assert(!ftruncate(fd, sizeof(fat)) && !plainExecutable(fd));
    close(fd);
}

static void handoff(void) {
    int inbox = open(".", DirectoryFlags);
    assert(inbox >= 0 && openWake(inbox) < 0);
    assert(!symlink("input", ".wake") && openWake(inbox) < 0 && !unlink(".wake"));
    assert(!mkfifo(".wake", 0600) && openWake(inbox) < 0);
    int reader = open(".wake", ReadFlags);
    int wake = openWake(inbox);
    assert(reader >= 0 && wake >= 0);
    assert(!mkdir("id.part", 0700) && !mkdir("id", 0700));
    assert(!publishIPA(inbox, "id.part", "id", wake)); // never overwrite
    assert(!rmdir("id") && !publishIPA(inbox, "id.part", "id", -1)); // failed write retracts the drop
    assert(!access("id.part", F_OK) && access("id", F_OK) < 0);
    assert(publishIPA(inbox, "id.part", "id", wake));
    char c;
    assert(read(reader, &c, 1) == 1 && c == '1');
    assert(access("id.part", F_OK) < 0 && !access("id", F_OK));
    close(reader);
    signal(SIGPIPE, SIG_DFL);
    assert(write(wake, "1", 1) == 1); // peer disappeared
    close(wake);
    close(inbox);
}

static void receipt(int dir, const char *text, Receipt want, const char *message) {
    int fd = openat(dir, "job", O_WRONLY | O_CREAT | O_TRUNC, 0600);
    assert(fd >= 0 && writeBytes(fd, (const uint8_t *)text, strlen(text)));
    close(fd);
    char detail[MaxReceipt + 1];
    assert(consumeReceipt(dir, "job", "org.demo", detail) == want);
    if (message) {
        assert(!strcmp(detail, message));
        assert(consumeReceipt(dir, "job", "org.demo", detail) == ReceiptPending);
    }
}

static void receipts(void) {
    assert(!mkdir(".results", 0700));
    int dir = open(".results", DirectoryFlags);
    char detail[MaxReceipt + 1];
    assert(dir >= 0 && consumeReceipt(dir, "job", "org.demo", detail) == ReceiptPending);
    receipt(dir, "checking\n", ReceiptPending, NULL);
    receipt(dir, "registering\n", ReceiptPending, NULL);
    receipt(dir, "installed\nother.app", ReceiptInvalid, NULL);
    receipt(dir, "installed", ReceiptInvalid, NULL);
    receipt(dir, "installed\norg.demo", ReceiptInstalled, "org.demo");
    receipt(dir, "invalid\nBad app", ReceiptFailed, "Bad app");
    receipt(dir, "restored\nPrevious app restored", ReceiptFailed, "Previous app restored");
    char large[MaxReceipt + 2];
    memset(large, 'a', sizeof(large));
    memcpy(large, "failed\n", 7);
    large[sizeof(large) - 1] = 0;
    receipt(dir, large, ReceiptInvalid, NULL);
    assert(!unlinkat(dir, "job", 0));
    assert(!symlinkat("../input", dir, "job"));
    assert(consumeReceipt(dir, "job", "org.demo", detail) == ReceiptInvalid);
    assert(!unlinkat(dir, "job", 0) && !mkfifoat(dir, "job", 0600));
    assert(consumeReceipt(dir, "job", "org.demo", detail) == ReceiptInvalid);
    close(dir);
}

int main(int argc, char **argv) {
    if (argc == 2) {
        int fd = open(argv[1], ReadFlags);
        assert(fd >= 0 && plainExecutable(fd));
        close(fd);
    }
    char temp[] = "/tmp/oneios-ipa-XXXXXX";
    assert(mkdtemp(temp) && !chdir(temp));
    archives();
    executables();
    handoff();
    receipts();
    assert(!chdir("/") && !nftw(temp, discard, 16, FTW_DEPTH | FTW_PHYS));
    puts("OneiOS import: ZIP, Mach-O, FIFO publication and receipts passed");
    return 0;
}
