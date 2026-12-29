// SPDX-License-Identifier: MIT
// Host ASan+UBSan unit tests for anisetted/fpdec.c + byte-exact parity with
// kernel-pager/FairPlayPagerCore.h.
#include <assert.h>
#include <errno.h>
#include <fcntl.h>
#include <stdio.h>
#include <stdlib.h>
#include <stddef.h>
#include <string.h>
#include <stdint.h>
#include <unistd.h>

#include "../fpdec.h"

// OneiOS: the in-kernel FairPlay pager (Stream D) lives under
// kernel/patches/oneios-hosted/fairplay-pager/. When its userspace-includable core
// header is present we run the byte-exact parity assertions below; otherwise
// (e.g. this stream built standalone before Stream D lands) the fpdec.c
// assertions still run and the parity block compiles out. An integration
// harness can also drop/symlink FairPlayPagerCore.h next to this test.
#if defined(__has_include)
#  if __has_include("../../../kernel/patches/oneios-hosted/fairplay-pager/FairPlayPagerCore.h")
#    define ONEIOS_FP_PARITY 1
#    define ONEIOS_FP_USERSPACE 1
#    include "../../../kernel/patches/oneios-hosted/fairplay-pager/FairPlayPagerCore.h"
#  elif __has_include("FairPlayPagerCore.h")
#    define ONEIOS_FP_PARITY 1
#    define ONEIOS_FP_USERSPACE 1
#    include "FairPlayPagerCore.h"
#  endif
#endif
#ifndef ONEIOS_FP_PARITY
#  define ONEIOS_FP_PARITY 0
#endif

int main(void) {
    // 1. Credential parsing: raw 16-byte binary (model_key == cred ^ 0x30) & 32-hex ASCII
    uint8_t raw16[16];
    for (unsigned i = 0u; i < 16u; i++) raw16[i] = (uint8_t)(0x10u + i);

    rw_fpdec_cred_t cred_bin;
    memset(&cred_bin, 0, sizeof(cred_bin));
    assert(rw_fpdec_parse_cred(raw16, sizeof(raw16), &cred_bin) == RW_FPDEC_OK);
    assert(cred_bin.kind == RW_FPDEC_CRED_RAW16);
    for (unsigned i = 0u; i < 16u; i++) {
        assert(cred_bin.aes_key[i] == (uint8_t)(raw16[i] ^ 0x30u));
    }

    const char *hex32 = "101112131415161718191a1b1c1d1e1f\n";
    rw_fpdec_cred_t cred_hex;
    memset(&cred_hex, 0, sizeof(cred_hex));
    assert(rw_fpdec_parse_cred((const uint8_t *)hex32, strlen(hex32), &cred_hex) == RW_FPDEC_OK);
    assert(cred_hex.kind == RW_FPDEC_CRED_HEX32);
    assert(memcmp(cred_hex.aes_key, cred_bin.aes_key, 16u) == 0);

    // 2. Selector & safe relative path validation
    uint32_t uid = 0u, kid = 0u;
    assert(rw_fpdec_parse_selector_str("1234abcd:90ef5678", &uid, &kid));
    assert(uid == 0x1234abcdu && kid == 0x90ef5678u);
    assert(!rw_fpdec_parse_selector_str("bad-selector", &uid, &kid));
    assert(rw_fpdec_relpath_safe("Frameworks/Demo.framework/Demo"));
    assert(!rw_fpdec_relpath_safe("../escape"));
    assert(!rw_fpdec_relpath_safe("/abs/path"));

    // 3. Crypto primitive parity between fpdec.c and FairPlayPagerCore.h
    const uint8_t key[16] = {
        0x2b,0x7e,0x15,0x16,0x28,0xae,0xd2,0xa6,0xab,0xf7,0x15,0x88,0x09,0xcf,0x4f,0x3c
    };
    const uint8_t blk[16] = {
        0x6b,0xc1,0xbe,0xe2,0x2e,0x40,0x9f,0x96,0xe9,0x3d,0x7e,0x11,0x73,0x93,0x17,0x2a
    };
    uint8_t e1[16];
    assert(rw_fpdec_aes128_ecb_encrypt(key, blk, e1) == 0);

    uint8_t h1_md5[16];
    rw_fpdec_md5((const uint8_t *)"fairplay-parity", 15u, h1_md5);

    uint8_t h1_sha1[20];
    rw_fpdec_sha1((const uint8_t *)"fairplay-parity", 15u, h1_sha1);

    uint8_t h1_sha256[32];
    rw_fpdec_sha256((const uint8_t *)"fairplay-parity", 15u, h1_sha256);

    // 4. Byte-exact per-page FairPlay key derivation (fpdec.c).
    const uint8_t work16[16] = {
        0xde,0xad,0xbe,0xef,0x01,0x23,0x45,0x67,0x89,0xab,0xcd,0xef,0xfe,0xdc,0xba,0x98
    };
    const uint8_t wrapped16[16] = {
        0x00,0x11,0x22,0x33,0x44,0x55,0x66,0x77,0x88,0x99,0xaa,0xbb,0xcc,0xdd,0xee,0xff
    };
    const uint64_t page_off = 0x4000ULL + 7ULL * 4096ULL;

    uint8_t pk_user[16];
    assert(rw_fpdec_derive_page_key(wrapped16, page_off, work16, pk_user) == 0);

#if ONEIOS_FP_PARITY
    // Cross-check the userspace fpdec.c primitives against the in-kernel pager
    // core (Stream D): byte-exact AES-128-ECB, MD5, SHA-1, SHA-256 and per-page
    // key derivation must match, so the pager and the offline decryptor agree.
    uint8_t e2[16];
    assert(oneios_fp_aes128_ecb_encrypt(key, blk, e2) == ONEIOS_FP_OK);
    assert(memcmp(e1, e2, 16u) == 0);

    uint8_t h2_md5[16];
    oneios_fp_md5((const uint8_t *)"fairplay-parity", 15u, h2_md5);
    assert(memcmp(h1_md5, h2_md5, 16u) == 0);

    uint8_t h2_sha1[20];
    oneios_fp_sha1((const uint8_t *)"fairplay-parity", 15u, h2_sha1);
    assert(memcmp(h1_sha1, h2_sha1, 20u) == 0);

    uint8_t h2_sha256[32];
    oneios_fp_sha256((const uint8_t *)"fairplay-parity", 15u, h2_sha256);
    assert(memcmp(h1_sha256, h2_sha256, 32u) == 0);

    uint8_t pk_kern[16];
    uint8_t work_rk[ONEIOS_FP_AES128_RK_BYTES];
    oneios_fp_aes128_expand_key(work16, work_rk);
    assert(oneios_fp_derive_page_key_rk(wrapped16, page_off, work_rk, pk_kern) == ONEIOS_FP_OK);
    assert(memcmp(pk_user, pk_kern, 16u) == 0);
#endif

    // 4b. Default kernel pager device path (kernel/patches/oneios-hosted/fairplay-pager/FairPlayPager.c)
    {
        const char *dev = RW_FPDEC_DEFAULT_KERNEL_DEV;
        const char *want = "/dev/oneios_fp";
        size_t dl = strlen(dev), wl = strlen(want);
        assert(dl >= wl && strcmp(dev + dl - wl, want) == 0);
    }
#if ONEIOS_FP_PARITY
    // Userspace ioctl ABI parity: fpdec.c's struct hakios_fp_reg_req layout must
    // equal FairPlayPagerCore.h's struct oneios_fp_reg_req (96 bytes, same
    // field offsets, magic and flag bits).
    {
        struct hakios_fp_reg_req_like {
            uint32_t magic;
            uint32_t version;
            uint32_t flags;
            uint32_t dev;
            uint64_t ino;
            uint64_t file_size;
            uint64_t slice_offset;
            uint32_t cpu_type;
            uint32_t cpu_subtype;
            uint32_t cryptoff;
            uint32_t cryptsize;
            uint32_t page_count;
            uint32_t reserved0;
            uint8_t work16[16];
            uint64_t records_user_addr;
            uint64_t records_bytes;
        };
        _Static_assert(sizeof(struct hakios_fp_reg_req_like) == sizeof(struct oneios_fp_reg_req),
                       "hakios_fp_reg_req size differs from oneios_fp_reg_req");
        _Static_assert(sizeof(struct hakios_fp_reg_req_like) == 96u, "reg_req must be 96 bytes");
        _Static_assert(offsetof(struct hakios_fp_reg_req_like, magic) == offsetof(struct oneios_fp_reg_req, magic), "magic offset");
        _Static_assert(offsetof(struct hakios_fp_reg_req_like, flags) == offsetof(struct oneios_fp_reg_req, flags), "flags offset");
        _Static_assert(offsetof(struct hakios_fp_reg_req_like, ino) == offsetof(struct oneios_fp_reg_req, ino), "ino offset");
        _Static_assert(offsetof(struct hakios_fp_reg_req_like, file_size) == offsetof(struct oneios_fp_reg_req, file_size), "file_size offset");
        _Static_assert(offsetof(struct hakios_fp_reg_req_like, slice_offset) == offsetof(struct oneios_fp_reg_req, slice_offset), "slice_offset offset");
        _Static_assert(offsetof(struct hakios_fp_reg_req_like, page_count) == offsetof(struct oneios_fp_reg_req, page_count), "page_count offset");
        _Static_assert(offsetof(struct hakios_fp_reg_req_like, work16) == offsetof(struct oneios_fp_reg_req, work16), "work16 offset");
        _Static_assert(offsetof(struct hakios_fp_reg_req_like, records_user_addr) == offsetof(struct oneios_fp_reg_req, records_user_addr), "records_user_addr offset");
        _Static_assert(offsetof(struct hakios_fp_reg_req_like, records_bytes) == offsetof(struct oneios_fp_reg_req, records_bytes), "records_bytes offset");
        assert(0x554E4650u == ONEIOS_FP_ABI_MAGIC);
        assert(1u == ONEIOS_FP_ABI_VERSION);
        assert(ONEIOS_FP_FLAG_NONE == 0u);
        assert(ONEIOS_FP_FLAG_REPLACE == (1u << 0));
    }
#endif

    // 5. TeamID & entitlement XML extraction
    assert(rw_fpdec_teamid_is_valid("AB12CD34EF"));
    assert(!rw_fpdec_teamid_is_valid("bad team!"));
    const char *ent_xml =
        "<?xml version=\"1.0\"?><plist><dict>"
        "<key>com.apple.developer.team-identifier</key><string>9Z8Y7X6W5V</string>"
        "</dict></plist>";
    char team[64];
    assert(rw_fpdec_extract_ent_teamid((const uint8_t *)ent_xml, strlen(ent_xml), team, sizeof(team)) == RW_FPDEC_OK);
    assert(strcmp(team, "9Z8Y7X6W5V") == 0);

    // 6. High-level credential import & count in an isolated temp directory
    char tmpl[] = "/tmp/unixnu_fpdec_test_XXXXXX";
    char *dir = mkdtemp(tmpl);
    assert(dir != NULL);
    char saved[512];
    assert(fuxi_fpdec_count_creds(dir) == 0u);
    assert(fuxi_fpdec_import_cred_bytes(raw16, sizeof(raw16), dir, "1234abcd:90ef5678", saved, sizeof(saved)) == RW_FPDEC_OK);
    assert(fuxi_fpdec_count_creds(dir) == 1u);
    assert(unlink(saved) == 0);
    assert(rmdir(dir) == 0);

    // 7. Backend selection & AUTO -> OFFLINE fallback policy
    assert(rw_fpdec_resolve_backend(NULL) == RW_FPDEC_BACKEND_AUTO);
    assert(rw_fpdec_resolve_backend("") == RW_FPDEC_BACKEND_AUTO);
    assert(rw_fpdec_resolve_backend("auto") == RW_FPDEC_BACKEND_AUTO);
    assert(rw_fpdec_resolve_backend("AUTO") == RW_FPDEC_BACKEND_AUTO);
    assert(rw_fpdec_resolve_backend("offline") == RW_FPDEC_BACKEND_OFFLINE);
    assert(rw_fpdec_resolve_backend("OFFLINE") == RW_FPDEC_BACKEND_OFFLINE);
    assert(rw_fpdec_resolve_backend("kernel") == RW_FPDEC_BACKEND_KERNEL);
    assert(rw_fpdec_resolve_backend("KERNEL") == RW_FPDEC_BACKEND_KERNEL);
    assert(rw_fpdec_resolve_backend("unknown") == RW_FPDEC_BACKEND_AUTO);

    assert(rw_fpdec_should_fallback_offline(RW_FPDEC_BACKEND_AUTO, false, ENOENT, 0u));
    assert(rw_fpdec_should_fallback_offline(RW_FPDEC_BACKEND_AUTO, true, ENXIO, 0u));
    assert(rw_fpdec_should_fallback_offline(RW_FPDEC_BACKEND_AUTO, true, ENODEV, 0u));
    assert(rw_fpdec_should_fallback_offline(RW_FPDEC_BACKEND_AUTO, true, ENOTTY, 0u));
    assert(!rw_fpdec_should_fallback_offline(RW_FPDEC_BACKEND_AUTO, true, ENXIO, 1u));
    assert(!rw_fpdec_should_fallback_offline(RW_FPDEC_BACKEND_AUTO, true, ENOMEM, 0u));
    assert(!rw_fpdec_should_fallback_offline(RW_FPDEC_BACKEND_AUTO, true, E2BIG, 0u));
    assert(!rw_fpdec_should_fallback_offline(RW_FPDEC_BACKEND_KERNEL, false, ENOENT, 0u));
    assert(!rw_fpdec_should_fallback_offline(RW_FPDEC_BACKEND_KERNEL, true, ENXIO, 0u));
    assert(!rw_fpdec_should_fallback_offline(RW_FPDEC_BACKEND_OFFLINE, false, ENOENT, 0u));

    // 8. Built-in in-process ad-hoc CodeDirectory re-hasher (fallback when liboneios-ldid.dylib is absent)
    {
        char mpath[] = "/tmp/unixnu_fpdec_rehash_XXXXXX";
        int mfd = mkstemp(mpath);
        assert(mfd >= 0);
        const size_t code_limit = 4096u;
        const size_t cd_len = 44u + 32u;
        const size_t sb_len = 12u + 8u + cd_len;
        uint8_t img[4096u + 12u + 8u + 44u + 32u];
        memset(img, 0, sizeof(img));
        // Mach-O 64-bit header + 1 LC_CODE_SIGNATURE (0x1D, size 16)
        img[0] = 0xCF; img[1] = 0xFA; img[2] = 0xED; img[3] = 0xFE;
        img[4] = 0x0C; img[7] = 0x01; // CPU_TYPE_ARM64
        img[16] = 1; // ncmds = 1
        img[20] = 16; // sizeofcmds = 16
        img[32] = 0x1D; img[36] = 16; // LC_CODE_SIGNATURE
        img[40] = (uint8_t)(code_limit & 0xFF); img[41] = (uint8_t)((code_limit >> 8) & 0xFF); // dataoff = 4096
        img[44] = (uint8_t)(sb_len & 0xFF); // datasize = sb_len
        img[128] = 0x42; // decrypted payload byte
        // CS_SuperBlob at offset 4096
        uint8_t *sb = img + code_limit;
        sb[0] = 0xFA; sb[1] = 0xDE; sb[2] = 0x0C; sb[3] = 0xC0;
        sb[7] = (uint8_t)sb_len;
        sb[11] = 1; // count = 1
        sb[19] = 20; // blob offset = 20
        // CS_CodeDirectory at sb + 20
        uint8_t *cd = sb + 20;
        cd[0] = 0xFA; cd[1] = 0xDE; cd[2] = 0x0C; cd[3] = 0x02;
        cd[7] = (uint8_t)cd_len;
        cd[19] = 44; // hashOffset = 44
        cd[31] = 1;  // nCodeSlots = 1
        cd[34] = (uint8_t)((code_limit >> 8) & 0xFF); // codeLimit = 4096
        cd[36] = 32; // hashSize = 32
        cd[37] = 2;  // hashType = SHA-256
        cd[39] = 12; // pageSize = 1 << 12 = 4096
        assert(write(mfd, img, sizeof(img)) == (ssize_t)sizeof(img));
        close(mfd);

        assert(rw_fpdec_rehash_adhoc_file(mpath) == RW_FPDEC_OK);
        uint8_t out_img[sizeof(img)];
        int rfd = open(mpath, O_RDONLY);
        assert(rfd >= 0);
        assert(read(rfd, out_img, sizeof(out_img)) == (ssize_t)sizeof(out_img));
        close(rfd);
        assert(unlink(mpath) == 0);

        uint8_t expected_slot[32];
        rw_fpdec_sha256(img, code_limit, expected_slot);
        const uint8_t *out_cd = out_img + code_limit + 20;
        assert((out_cd[15] & 0x02u) == 0x02u); // CS_ADHOC set
        assert(memcmp(out_cd + 44, expected_slot, 32u) == 0);
    }

    puts(ONEIOS_FP_PARITY ? "PASS: test_fpdec_crypto (with kernel-pager parity)"
                          : "PASS: test_fpdec_crypto (fpdec.c only; kernel-pager parity skipped)");
    return 0;
}
