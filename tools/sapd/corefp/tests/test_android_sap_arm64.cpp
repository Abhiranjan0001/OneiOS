// SPDX-License-Identifier: MIT
// Offline unit tests for tools/sapd/corefp/android_sap_arm64.cpp.
// Compiles and links without libunicorn by supplying minimal stub uc_* symbols,
// verifying the full translation unit plus ELF64 validation, Linux->POSIX open
// flag translation, FairPlayHWInfo packing, and argument validation.

#include "android_sap_arm64.h"

#include <assert.h>
#include <fcntl.h>
#include <stdarg.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include <vector>

// Minimal offline Unicorn + log stubs so android_sap_arm64.cpp can be linked
// and unit-tested standalone without libunicorn.
extern "C" {

struct uc_struct { int dummy; };
typedef struct uc_struct uc_engine;
typedef size_t uc_hook;
typedef int uc_err;

static int g_log_count = 0;

void oneios_android_sap_log(const char *msg) {
    if (msg && msg[0] != '\0') {
        g_log_count++;
    }
}

uc_err uc_open(int /*arch*/, int /*mode*/, uc_engine **uc) {
    if (uc) *uc = nullptr;
    return 1; // UC_ERR_NOMEM in stub mode
}
uc_err uc_close(uc_engine * /*uc*/) { return 0; }
uc_err uc_ctl(uc_engine * /*uc*/, int /*control*/, ...) { return 0; }
uc_err uc_mem_map(uc_engine * /*uc*/, uint64_t /*address*/, size_t /*size*/, uint32_t /*perms*/) { return 0; }
uc_err uc_mem_write(uc_engine * /*uc*/, uint64_t /*address*/, const void * /*bytes*/, size_t /*size*/) { return 0; }
uc_err uc_mem_read(uc_engine * /*uc*/, uint64_t /*address*/, void * /*bytes*/, size_t /*size*/) { return 0; }
uc_err uc_reg_write(uc_engine * /*uc*/, int /*regid*/, const void * /*value*/) { return 0; }
uc_err uc_reg_read(uc_engine * /*uc*/, int /*regid*/, void * /*value*/) { return 0; }
uc_err uc_emu_start(uc_engine * /*uc*/, uint64_t /*begin*/, uint64_t /*until*/,
                    uint64_t /*timeout*/, size_t /*count*/) { return 0; }
uc_err uc_emu_stop(uc_engine * /*uc*/) { return 0; }
uc_err uc_hook_add(uc_engine * /*uc*/, uc_hook * /*hh*/, int /*type*/, void * /*callback*/,
                   void * /*user_data*/, uint64_t /*begin*/, uint64_t /*end*/, ...) { return 0; }
uc_err uc_hook_del(uc_engine * /*uc*/, uc_hook /*hh*/) { return 0; }
const char *uc_strerror(uc_err /*code*/) { return "stub"; }

} // extern "C"

static void put_u16_le(std::vector<uint8_t> &b, size_t off, uint16_t v) {
    b[off] = static_cast<uint8_t>(v & 0xFFU);
    b[off + 1] = static_cast<uint8_t>((v >> 8) & 0xFFU);
}

static void put_u32_le(std::vector<uint8_t> &b, size_t off, uint32_t v) {
    b[off] = static_cast<uint8_t>(v & 0xFFU);
    b[off + 1] = static_cast<uint8_t>((v >> 8) & 0xFFU);
    b[off + 2] = static_cast<uint8_t>((v >> 16) & 0xFFU);
    b[off + 3] = static_cast<uint8_t>((v >> 24) & 0xFFU);
}

static void put_u64_le(std::vector<uint8_t> &b, size_t off, uint64_t v) {
    for (size_t i = 0; i < 8; ++i) {
        b[off + i] = static_cast<uint8_t>((v >> (i * 8)) & 0xFFU);
    }
}

static std::vector<uint8_t> make_valid_aarch64_elf() {
    // [Ehdr 64][Phdr 56][payload 16][shstrtab 16][Shdr x2 128]
    const size_t phoff = 64;
    const size_t data_off = phoff + 56;
    const size_t shstr_off = data_off + 16;
    const size_t shoff = shstr_off + 16;
    const size_t total = shoff + 2 * 64;
    std::vector<uint8_t> elf(total, 0);

    // Elf64_Ehdr
    memcpy(elf.data(), "\x7f""ELF", 4);
    elf[4] = 2; // ELFCLASS64
    elf[5] = 1; // ELFDATA2LSB
    elf[6] = 1; // EV_CURRENT
    put_u16_le(elf, 16, 3);    // ET_DYN
    put_u16_le(elf, 18, 183);  // EM_AARCH64
    put_u32_le(elf, 20, 1);    // EV_CURRENT
    put_u64_le(elf, 32, phoff);
    put_u64_le(elf, 40, shoff);
    put_u16_le(elf, 52, 64);   // e_ehsize
    put_u16_le(elf, 54, 56);   // e_phentsize
    put_u16_le(elf, 56, 1);    // e_phnum
    put_u16_le(elf, 58, 64);   // e_shentsize
    put_u16_le(elf, 60, 2);    // e_shnum
    put_u16_le(elf, 62, 1);    // e_shstrndx

    // Elf64_Phdr: PT_LOAD
    put_u32_le(elf, phoff + 0, 1);          // p_type = PT_LOAD
    put_u32_le(elf, phoff + 4, 5);          // p_flags = PF_R | PF_X
    put_u64_le(elf, phoff + 8, data_off);   // p_offset
    put_u64_le(elf, phoff + 16, 0x0);       // p_vaddr
    put_u64_le(elf, phoff + 24, 0x0);       // p_paddr
    put_u64_le(elf, phoff + 32, 16);        // p_filesz
    put_u64_le(elf, phoff + 40, 0x1000);    // p_memsz
    put_u64_le(elf, phoff + 48, 0x1000);    // p_align

    // .shstrtab bytes
    memcpy(elf.data() + shstr_off + 1, ".shstrtab", 10);

    // Section 1: .shstrtab
    size_t s1 = shoff + 64;
    put_u32_le(elf, s1 + 0, 1);             // sh_name
    put_u32_le(elf, s1 + 4, 3);             // SHT_STRTAB
    put_u64_le(elf, s1 + 24, shstr_off);    // sh_offset
    put_u64_le(elf, s1 + 32, 16);           // sh_size

    return elf;
}

static void test_elf64_validation() {
    auto valid = make_valid_aarch64_elf();
    assert(oneios_android_sap_validate_elf64(valid.data(), valid.size()) == 0);

    // Null and short buffers
    assert(oneios_android_sap_validate_elf64(nullptr, 64) < 0);
    assert(oneios_android_sap_validate_elf64(valid.data(), 63) < 0);

    // Bad magic
    auto bad_magic = valid;
    bad_magic[0] = 'X';
    assert(oneios_android_sap_validate_elf64(bad_magic.data(), bad_magic.size()) < 0);

    // Wrong class (ELF32)
    auto elf32 = valid;
    elf32[4] = 1;
    assert(oneios_android_sap_validate_elf64(elf32.data(), elf32.size()) < 0);

    // Wrong endianness (big-endian)
    auto elf_be = valid;
    elf_be[5] = 2;
    assert(oneios_android_sap_validate_elf64(elf_be.data(), elf_be.size()) < 0);

    // Wrong machine (x86-64 = 62)
    auto x86 = valid;
    put_u16_le(x86, 18, 62);
    assert(oneios_android_sap_validate_elf64(x86.data(), x86.size()) < 0);

    // PT_LOAD filesz > memsz
    auto bad_load = valid;
    put_u64_le(bad_load, 64 + 32, 0x2000);
    assert(oneios_android_sap_validate_elf64(bad_load.data(), bad_load.size()) < 0);

    // Truncated section table
    assert(oneios_android_sap_validate_elf64(valid.data(), valid.size() - 4) < 0);

    // Out-of-range shstrndx
    auto bad_shstr = valid;
    put_u16_le(bad_shstr, 62, 9);
    assert(oneios_android_sap_validate_elf64(bad_shstr.data(), bad_shstr.size()) < 0);
}

static void test_oflags_translation() {
    assert(oneios_android_sap_translate_oflags(0) == O_RDONLY);
    assert(oneios_android_sap_translate_oflags(1) == O_WRONLY);
    assert(oneios_android_sap_translate_oflags(2) == O_RDWR);

    int combined = oneios_android_sap_translate_oflags(2 | 0x0040 | 0x0080 | 0x0200 | 0x0400 | 0x0800 | 0x80000);
    assert((combined & O_ACCMODE) == O_RDWR);
    assert((combined & O_CREAT) == O_CREAT);
    assert((combined & O_EXCL) == O_EXCL);
    assert((combined & O_TRUNC) == O_TRUNC);
    assert((combined & O_APPEND) == O_APPEND);
    assert((combined & O_NONBLOCK) == O_NONBLOCK);
    assert((combined & O_CLOEXEC) == O_CLOEXEC);
}

static void test_hwinfo_packing() {
    uint8_t block[24];
    memset(block, 0xAA, sizeof(block));
    const uint8_t hwid[7] = { 0x02, 'O', 'N', 'E', 'I', 'O', 'S' };
    assert(oneios_android_sap_build_hwinfo(hwid, sizeof(hwid), block) == 0);
    assert(block[0] == 7 && block[1] == 0 && block[2] == 0 && block[3] == 0);
    assert(memcmp(block + 4, hwid, sizeof(hwid)) == 0);
    for (size_t i = 4 + sizeof(hwid); i < 24; ++i) {
        assert(block[i] == 0);
    }

    // 20-byte maximum accepted
    uint8_t max_id[20];
    memset(max_id, 0x5A, sizeof(max_id));
    assert(oneios_android_sap_build_hwinfo(max_id, sizeof(max_id), block) == 0);
    assert(block[0] == 20);
    assert(memcmp(block + 4, max_id, 20) == 0);

    // Invalid lengths and null pointers rejected
    assert(oneios_android_sap_build_hwinfo(hwid, 0, block) < 0);
    assert(oneios_android_sap_build_hwinfo(max_id, 21, block) < 0);
    assert(oneios_android_sap_build_hwinfo(nullptr, 6, block) < 0);
    assert(oneios_android_sap_build_hwinfo(hwid, 6, nullptr) < 0);
}

static void test_api_guards() {
    void *eng = reinterpret_cast<void *>(0x1234);
    assert(oneios_android_sap_create(nullptr, &eng) < 0);
    assert(oneios_android_sap_create("", &eng) < 0);
    assert(oneios_android_sap_create("/nonexistent-oneios-sap-dir", &eng) < 0);
    assert(eng == nullptr);
    assert(g_log_count > 0);

    uint64_t sess = 42;
    const uint8_t hwid[6] = { 1, 2, 3, 4, 5, 6 };
    assert(oneios_android_sap_init(nullptr, hwid, sizeof(hwid), &sess) < 0);
    assert(oneios_android_sap_teardown(nullptr, 1) < 0);
    oneios_android_sap_destroy(nullptr);
    oneios_android_sap_free_buf(nullptr);
}

int main() {
    test_elf64_validation();
    test_oflags_translation();
    test_hwinfo_packing();
    test_api_guards();
    printf("test_android_sap_arm64: all tests passed\n");
    return 0;
}
