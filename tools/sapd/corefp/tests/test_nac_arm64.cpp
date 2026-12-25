// SPDX-License-Identifier: GPL-3.0-or-later
//
// Host unit tests for tools/sapd/corefp/nac_arm64.{h,cpp}.
// Compiles and runs standalone without Unicorn or Apple binaries:
//   g++ -std=c++17 -Wall -Wextra -Werror -Itools/sapd/corefp
//       tools/sapd/corefp/nac_arm64.cpp tools/sapd/corefp/tests/test_nac_arm64.cpp
//       -pthread -o /tmp/test_nac_arm64 && /tmp/test_nac_arm64

#include "nac_arm64.h"

#include <cassert>
#include <cstdarg>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <map>
#include <string>
#include <vector>

namespace {

std::vector<std::string> g_logs;

static std::string to_hex(const uint8_t *data, size_t len) {
    static const char kHex[] = "0123456789abcdef";
    std::string out;
    out.reserve(len * 2);
    for (size_t i = 0; i < len; ++i) {
        out.push_back(kHex[data[i] >> 4]);
        out.push_back(kHex[data[i] & 0x0f]);
    }
    return out;
}

static void push_u16_le(std::vector<uint8_t> &v, uint16_t x) {
    v.push_back(static_cast<uint8_t>(x & 0xffu));
    v.push_back(static_cast<uint8_t>((x >> 8) & 0xffu));
}

static void push_u32_le(std::vector<uint8_t> &v, uint32_t x) {
    for (int i = 0; i < 4; ++i) v.push_back(static_cast<uint8_t>((x >> (8 * i)) & 0xffu));
}

static void push_u64_le(std::vector<uint8_t> &v, uint64_t x) {
    for (int i = 0; i < 8; ++i) v.push_back(static_cast<uint8_t>((x >> (8 * i)) & 0xffu));
}

static void push_u32_be(std::vector<uint8_t> &v, uint32_t x) {
    for (int i = 3; i >= 0; --i) v.push_back(static_cast<uint8_t>((x >> (8 * i)) & 0xffu));
}

static void push_name16(std::vector<uint8_t> &v, const char *s) {
    uint8_t buf[16] = {};
    std::strncpy(reinterpret_cast<char *>(buf), s, 16);
    v.insert(v.end(), buf, buf + 16);
}

static uint32_t read_u32_le(const uint8_t *p) {
    return static_cast<uint32_t>(p[0]) | (static_cast<uint32_t>(p[1]) << 8) | (static_cast<uint32_t>(p[2]) << 16) |
           (static_cast<uint32_t>(p[3]) << 24);
}

static uint64_t read_u64_le(const uint8_t *p) {
    return static_cast<uint64_t>(read_u32_le(p)) | (static_cast<uint64_t>(read_u32_le(p + 4)) << 32);
}

}  // namespace

extern "C" void oneios_nac_log(const char *msg) {
    if (msg) g_logs.emplace_back(msg);
}

#ifndef ONEIOS_TEST_WITH_REAL_UNICORN
// Minimal in-memory mock of Unicorn 2.1.x ARM64 C API so we can test Mach-O
// loading, PAC stripping in mapped text, prelinked data patching, and engine
// lifecycle without needing libunicorn or an Apple binary.
struct uc_struct {
    int arch = 0;
    int mode = 0;
    int cpu_model = -1;
    uint32_t tcg_buf_size = 0;
    std::map<uint64_t, std::vector<uint8_t>> regions;
    std::map<int, uint64_t> regs;
    size_t hook_count = 0;
};

static uc_struct *g_last_uc = nullptr;

extern "C" {
int uc_open(int arch, int mode, uc_struct **uc) {
    auto *s = new uc_struct();
    s->arch = arch;
    s->mode = mode;
    *uc = s;
    g_last_uc = s;
    return 0;
}
int uc_close(uc_struct *uc) {
    if (g_last_uc == uc) g_last_uc = nullptr;
    delete uc;
    return 0;
}
int uc_ctl(uc_struct *uc, int control, ...) {
    va_list ap;
    va_start(ap, control);
    if (control == 0x44000007) {
        uc->cpu_model = va_arg(ap, int);
    } else if (control == 0x4400000d) {
        uc->tcg_buf_size = va_arg(ap, uint32_t);
    }
    va_end(ap);
    return 0;
}
int uc_mem_map(uc_struct *uc, uint64_t address, uint64_t size, uint32_t) {
    if ((address & 0xfffULL) != 0 || (size & 0xfffULL) != 0 || size == 0) return 15;
    uc->regions[address] = std::vector<uint8_t>(static_cast<size_t>(size), 0);
    return 0;
}
int uc_mem_unmap(uc_struct *uc, uint64_t address, uint64_t) {
    uc->regions.erase(address);
    return 0;
}
static std::vector<uint8_t> *find_region(uc_struct *uc, uint64_t addr, uint64_t size, uint64_t &off) {
    auto it = uc->regions.upper_bound(addr);
    if (it == uc->regions.begin()) return nullptr;
    --it;
    if (addr < it->first) return nullptr;
    off = addr - it->first;
    if (off + size > it->second.size()) return nullptr;
    return &it->second;
}
int uc_mem_write(uc_struct *uc, uint64_t address, const void *bytes, uint64_t size) {
    uint64_t off = 0;
    auto *reg = find_region(uc, address, size, off);
    if (!reg) return 7;
    std::memcpy(reg->data() + off, bytes, static_cast<size_t>(size));
    return 0;
}
int uc_mem_read(uc_struct *uc, uint64_t address, void *bytes, uint64_t size) {
    uint64_t off = 0;
    auto *reg = find_region(uc, address, size, off);
    if (!reg) return 6;
    std::memcpy(bytes, reg->data() + off, static_cast<size_t>(size));
    return 0;
}
int uc_reg_write(uc_struct *uc, int regid, const void *value) {
    uint64_t v = 0;
    std::memcpy(&v, value, sizeof(v));
    uc->regs[regid] = v;
    return 0;
}
int uc_reg_read(uc_struct *uc, int regid, void *value) {
    uint64_t v = uc->regs[regid];
    std::memcpy(value, &v, sizeof(v));
    return 0;
}
int uc_emu_start(uc_struct *uc, uint64_t, uint64_t until, uint64_t, size_t) {
    uc->regs[260] = until;  // PC = until
    return 0;
}
int uc_emu_stop(uc_struct *) { return 0; }
int uc_hook_add(uc_struct *uc, size_t *hh, int, void *, void *, uint64_t, uint64_t, ...) {
    *hh = ++uc->hook_count;
    return 0;
}
int uc_hook_del(uc_struct *, size_t) { return 0; }
const char *uc_strerror(int) { return "mock-uc-error"; }
}
#endif

// Build a synthetic valid thin 64-bit arm64e Mach-O with:
//   - __TEXT at 0x190000000 (size 0x2000), containing a __text section with PACIASP + RETAB
//   - __DATA at 0x190002000 (size 0x1000), containing a prelinked external pointer (0x180675ce8 = _malloc)
//   - LC_SYMTAB exporting the 5 AppleAccount NAC entry symbols
static std::vector<uint8_t> make_synthetic_arm64e_macho(uint32_t cputype = 0x0100000cu) {
    constexpr uint64_t kTextBase = 0x190000000ULL;
    constexpr uint64_t kDataBase = 0x190002000ULL;
    constexpr uint32_t kTextOff = 0x1000u;
    constexpr uint32_t kTextCodeSize = 16u;
    constexpr uint32_t kDataOff = 0x2000u;
    constexpr uint32_t kDataSize = 0x1000u;
    constexpr uint32_t kSymtabOff = 0x3000u;

    // 3 load commands: LC_SEGMENT_64(__TEXT, 1 section = 152B), LC_SEGMENT_64(__DATA, 0 sections = 72B), LC_SYMTAB (24B)
    constexpr uint32_t kCmdsSize = 152u + 72u + 24u;

    std::vector<uint8_t> img;
    // mach_header_64 (32 bytes)
    push_u32_le(img, 0xfeedfacfu);  // MH_MAGIC_64
    push_u32_le(img, cputype);      // CPU_TYPE_ARM64
    push_u32_le(img, 0x80000002u);  // CPU_SUBTYPE_ARM64E | ptrauth ABI
    push_u32_le(img, 6u);           // MH_DYLIB
    push_u32_le(img, 3u);           // ncmds
    push_u32_le(img, kCmdsSize);    // sizeofcmds
    push_u32_le(img, 0u);           // flags
    push_u32_le(img, 0u);           // reserved

    // LC_SEGMENT_64 __TEXT (72 + 80 = 152 bytes)
    push_u32_le(img, 0x19u);
    push_u32_le(img, 152u);
    push_name16(img, "__TEXT");
    push_u64_le(img, kTextBase);
    push_u64_le(img, 0x2000ULL);
    push_u64_le(img, 0ULL);
    push_u64_le(img, 0x2000ULL);
    push_u32_le(img, 5u);
    push_u32_le(img, 5u);
    push_u32_le(img, 1u);  // nsects
    push_u32_le(img, 0u);

    // section_64 __text (80 bytes)
    push_name16(img, "__text");
    push_name16(img, "__TEXT");
    push_u64_le(img, kTextBase + kTextOff);
    push_u64_le(img, kTextCodeSize);
    push_u32_le(img, kTextOff);
    push_u32_le(img, 2u);
    push_u32_le(img, 0u);
    push_u32_le(img, 0u);
    push_u32_le(img, 0x80000400u);  // S_ATTR_PURE_INSTRUCTIONS | S_ATTR_SOME_INSTRUCTIONS
    push_u32_le(img, 0u);
    push_u32_le(img, 0u);
    push_u32_le(img, 0u);

    // LC_SEGMENT_64 __DATA (72 bytes)
    push_u32_le(img, 0x19u);
    push_u32_le(img, 72u);
    push_name16(img, "__DATA");
    push_u64_le(img, kDataBase);
    push_u64_le(img, kDataSize);
    push_u64_le(img, kDataOff);
    push_u64_le(img, kDataSize);
    push_u32_le(img, 3u);
    push_u32_le(img, 3u);
    push_u32_le(img, 0u);
    push_u32_le(img, 0u);

    // Build symbol table + string table
    const std::pair<const char *, uint64_t> syms[] = {
        {"_KxmB0CKvgWt", kTextBase + kTextOff + 0},
        {"_nDYmeMqvWb", kTextBase + kTextOff + 4},
        {"_t1BoNctgaUu66", kTextBase + kTextOff + 8},
        {"_IW1PcFszqNK", kTextBase + kTextOff + 12},
        {"_Be81a395Bf0", kTextBase + kTextOff + 12},
    };
    std::vector<uint8_t> strtab = {0};
    std::vector<uint8_t> nlists;
    for (const auto &s : syms) {
        uint32_t strx = static_cast<uint32_t>(strtab.size());
        const char *p = s.first;
        strtab.insert(strtab.end(), p, p + std::strlen(p) + 1);
        push_u32_le(nlists, strx);
        nlists.push_back(0x0fu);  // N_SECT | N_EXT
        nlists.push_back(1u);
        push_u16_le(nlists, 0u);
        push_u64_le(nlists, s.second);
    }
    const uint32_t strtab_off = kSymtabOff + static_cast<uint32_t>(nlists.size());

    // LC_SYMTAB (24 bytes)
    push_u32_le(img, 2u);
    push_u32_le(img, 24u);
    push_u32_le(img, kSymtabOff);
    push_u32_le(img, 5u);
    push_u32_le(img, strtab_off);
    push_u32_le(img, static_cast<uint32_t>(strtab.size()));

    assert(img.size() == 32u + kCmdsSize);

    // Pad to kTextOff and emit 4 ARM64e instructions:
    //   +0: PACIASP (0xd503233f) -> should become NOP (0xd503201f)
    //   +4: BRAAZ X16 (0xd61f0800 | (16 << 5)) -> should become BR X16 (0xd61f0200)
    //   +8: MOV X0, #0 (0xd2800000) -> unchanged
    //  +12: RETAB (0xd65f0fff) -> should become RET (0xd65f03c0)
    img.resize(kTextOff, 0);
    push_u32_le(img, 0xd503233fu);
    push_u32_le(img, 0xd61f0800u | (16u << 5));
    push_u32_le(img, 0xd2800000u);
    push_u32_le(img, 0xd65f0fffu);

    // Pad to kDataOff and store prelinked `_malloc` pointer (0x180675ce8) at offset +0
    img.resize(kDataOff, 0);
    push_u64_le(img, 0x180675ce8ULL);

    // Pad to kSymtabOff and append nlists + strtab
    img.resize(kSymtabOff, 0);
    img.insert(img.end(), nlists.begin(), nlists.end());
    img.insert(img.end(), strtab.begin(), strtab.end());
    return img;
}

static void test_identity_defaults() {
    oneios_nac_arm64_identity_t id;
    std::memset(&id, 0xaa, sizeof(id));
    oneios_nac_arm64_identity_default(&id);
    assert(std::strcmp(id.os_version, "26A434") == 0);
    assert(id.os_revision == 199506u);
    assert(std::strcmp(id.hw_model, "Mac14,2") == 0);
    assert(std::strcmp(id.platform_uuid, "A1B2C3D4-E5F6-4789-ABCD-EF0123456789") == 0);
    assert(std::strcmp(id.boot_uuid, "B2C3D4E5-F6A7-4890-BCDE-F0123456789A") == 0);
    assert(std::strcmp(id.serial_number, "C02ZJ123MD") == 0);
    assert(std::strcmp(id.mlb, "C0212340000123456") == 0);
    assert(id.board_id[0] == 0x04 && id.board_id[1] == 0x00);
    assert(id.wifi_mac[0] == 0x02 && id.wifi_mac[5] == 0x55);
    assert(id.ecid_le[0] == 0x77 && id.ecid_le[7] == 0x00);
    assert(std::strcmp(id.unique_device_id, "00008112-0011223344556677") == 0);
}

static void test_pac_stripper() {
    constexpr uint32_t kNop = 0xd503201fu;
    constexpr uint32_t kRet = 0xd65f03c0u;

    // Hint-space PAC instructions -> NOP
    assert(oneios_nac_arm64_strip_pac_insn(0xd503233fu) == kNop);  // PACIASP
    assert(oneios_nac_arm64_strip_pac_insn(0xd503237fu) == kNop);  // PACIBSP
    assert(oneios_nac_arm64_strip_pac_insn(0xd50323bfu) == kNop);  // AUTIASP
    assert(oneios_nac_arm64_strip_pac_insn(0xd50323ffu) == kNop);  // AUTIBSP
    assert(oneios_nac_arm64_strip_pac_insn(0xd50320ffu) == kNop);  // XPACLRI
    assert(oneios_nac_arm64_strip_pac_insn(0xd503211fu) == kNop);  // PACIA1716
    assert(oneios_nac_arm64_strip_pac_insn(0xd50321dfu) == kNop);  // AUTIB1716

    // RETAA / RETAB -> RET
    assert(oneios_nac_arm64_strip_pac_insn(0xd65f0bffu) == kRet);
    assert(oneios_nac_arm64_strip_pac_insn(0xd65f0fffu) == kRet);

    // BRAA/BRAB/BRAAZ/BRABZ Xn -> BR Xn
    assert(oneios_nac_arm64_strip_pac_insn(0xd71f0800u | (16u << 5) | 17u) == (0xd61f0000u | (16u << 5)));
    assert(oneios_nac_arm64_strip_pac_insn(0xd61f0c00u | (8u << 5)) == (0xd61f0000u | (8u << 5)));

    // BLRAA/BLRAB/BLRAAZ/BLRABZ Xn -> BLR Xn
    assert(oneios_nac_arm64_strip_pac_insn(0xd73f0c00u | (9u << 5) | 10u) == (0xd63f0000u | (9u << 5)));
    assert(oneios_nac_arm64_strip_pac_insn(0xd63f0800u | (16u << 5)) == (0xd63f0000u | (16u << 5)));

    // Data-processing PAC/AUT/XPAC -> NOP
    assert(oneios_nac_arm64_strip_pac_insn(0xdac10000u | 0x20u) == kNop);  // PACIA X0, X1
    assert(oneios_nac_arm64_strip_pac_insn(0xdac11c00u | 0x41u) == kNop);  // AUTDB X1, X2
    assert(oneios_nac_arm64_strip_pac_insn(0xdac123e0u | 0u) == kNop);     // PACIZA X0
    assert(oneios_nac_arm64_strip_pac_insn(0xdac143e0u | 30u) == kNop);    // XPACI X30
    assert(oneios_nac_arm64_strip_pac_insn(0xdac147e0u | 16u) == kNop);    // XPACD X16

    // Ordinary ARM64 instructions must be untouched
    assert(oneios_nac_arm64_strip_pac_insn(kRet) == kRet);
    assert(oneios_nac_arm64_strip_pac_insn(kNop) == kNop);
    assert(oneios_nac_arm64_strip_pac_insn(0xd2800020u) == 0xd2800020u);  // MOV X0, #1
    assert(oneios_nac_arm64_strip_pac_insn(0x8b020020u) == 0x8b020020u);  // ADD X0, X1, X2
    assert(oneios_nac_arm64_strip_pac_insn(0x94000010u) == 0x94000010u);  // BL #64
}

static void test_sha256_vectors() {
    uint8_t digest[32];

    oneios_nac_arm64_sha256(nullptr, 0, digest);
    assert(to_hex(digest, 32) == "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");

    const char *abc = "abc";
    oneios_nac_arm64_sha256(reinterpret_cast<const uint8_t *>(abc), 3, digest);
    assert(to_hex(digest, 32) == "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");

    const char *two_block = "abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq";
    oneios_nac_arm64_sha256(reinterpret_cast<const uint8_t *>(two_block), std::strlen(two_block), digest);
    assert(to_hex(digest, 32) == "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1");

    std::vector<uint8_t> million_a(1000000, 'a');
    oneios_nac_arm64_sha256(million_a.data(), million_a.size(), digest);
    assert(to_hex(digest, 32) == "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0");
}

static void test_macho_validation_and_exports() {
    // Reject invalid inputs
    assert(oneios_nac_arm64_validate_macho(nullptr, 0) != 0);
    const uint8_t tiny[4] = {0xcf, 0xfa, 0xed, 0xfe};
    assert(oneios_nac_arm64_validate_macho(tiny, sizeof(tiny)) != 0);

    // Reject x86-64 Mach-O
    auto x86_img = make_synthetic_arm64e_macho(0x01000007u);
    assert(oneios_nac_arm64_validate_macho(x86_img.data(), x86_img.size()) != 0);

    // Accept valid thin arm64e Mach-O
    auto arm_img = make_synthetic_arm64e_macho();
    assert(oneios_nac_arm64_validate_macho(arm_img.data(), arm_img.size()) == 0);

    // Export resolution (exact and ASCII case-insensitive)
    assert(oneios_nac_arm64_find_export(arm_img.data(), arm_img.size(), "_KxmB0CKvgWt") == 0x190001000ULL);
    assert(oneios_nac_arm64_find_export(arm_img.data(), arm_img.size(), "_kxmb0ckvgwt") == 0x190001000ULL);
    assert(oneios_nac_arm64_find_export(arm_img.data(), arm_img.size(), "_nDYmeMqvWb") == 0x190001004ULL);
    assert(oneios_nac_arm64_find_export(arm_img.data(), arm_img.size(), "_t1BoNctgaUu66") == 0x190001008ULL);
    assert(oneios_nac_arm64_find_export(arm_img.data(), arm_img.size(), "_IW1PcFszqNK") == 0x19000100cULL);
    assert(oneios_nac_arm64_find_export(arm_img.data(), arm_img.size(), "_Be81a395Bf0") == 0x19000100cULL);
    assert(oneios_nac_arm64_find_export(arm_img.data(), arm_img.size(), "_missing_sym") == 0);

    // Wrap inside a fat universal binary (x86_64 dummy + arm64e slice)
    std::vector<uint8_t> fat;
    push_u32_be(fat, 0xcafebabeu);
    push_u32_be(fat, 2u);
    // arch 0: x86_64
    push_u32_be(fat, 0x01000007u);
    push_u32_be(fat, 3u);
    push_u32_be(fat, 0x1000u);
    push_u32_be(fat, 16u);
    push_u32_be(fat, 12u);
    // arch 1: arm64e
    push_u32_be(fat, 0x0100000cu);
    push_u32_be(fat, 0x80000002u);
    push_u32_be(fat, 0x2000u);
    push_u32_be(fat, static_cast<uint32_t>(arm_img.size()));
    push_u32_be(fat, 14u);
    fat.resize(0x2000u, 0);
    fat.insert(fat.end(), arm_img.begin(), arm_img.end());
    assert(oneios_nac_arm64_validate_macho(fat.data(), fat.size()) == 0);
    assert(oneios_nac_arm64_find_export(fat.data(), fat.size(), "_t1BoNctgaUu66") == 0x190001008ULL);

    // Reject truncated image
    assert(oneios_nac_arm64_validate_macho(arm_img.data(), 0x1500u) != 0);
}

static void test_engine_lifecycle_and_rewrites() {
    // Reject bad create args cleanly
    void *eng = reinterpret_cast<void *>(1);
    assert(oneios_nac_arm64_create(nullptr, 0, nullptr, &eng) != 0);
    assert(eng == nullptr);
    assert(oneios_nac_arm64_create(nullptr, 0, nullptr, nullptr) != 0);
    oneios_nac_arm64_destroy(nullptr);
    oneios_nac_arm64_free_buf(nullptr);

    auto arm_img = make_synthetic_arm64e_macho();
    oneios_nac_arm64_identity_t id;
    oneios_nac_arm64_identity_default(&id);
    int rc = oneios_nac_arm64_create(arm_img.data(), arm_img.size(), &id, &eng);
    assert(rc == 0 && eng != nullptr);

#ifndef ONEIOS_TEST_WITH_REAL_UNICORN
    assert(g_last_uc != nullptr);
    // Verify exact Unicorn 2.1.4 ARM64 constants used at open/ctl
    assert(g_last_uc->arch == 2);          // UC_ARCH_ARM64
    assert(g_last_uc->mode == 0);          // UC_MODE_ARM
    assert(g_last_uc->cpu_model == 3);     // UC_CPU_ARM64_MAX
    assert(g_last_uc->tcg_buf_size == (64u << 20));

    // Verify PAC instructions in __TEXT were rewritten before mapping
    uint8_t text_code[16] = {};
    assert(uc_mem_read(g_last_uc, 0x190001000ULL, text_code, 16) == 0);
    assert(read_u32_le(text_code + 0) == 0xd503201fu);   // PACIASP -> NOP
    assert(read_u32_le(text_code + 4) == 0xd61f0200u);   // BRAAZ X16 -> BR X16
    assert(read_u32_le(text_code + 8) == 0xd2800000u);   // MOV X0, #0 unchanged
    assert(read_u32_le(text_code + 12) == 0xd65f03c0u);  // RETAB -> RET

    // Verify prelinked _malloc pointer in __DATA was redirected into SapShims range
    uint8_t data_ptr[8] = {};
    assert(uc_mem_read(g_last_uc, 0x190002000ULL, data_ptr, 8) == 0);
    uint64_t patched = read_u64_le(data_ptr);
    assert(patched >= 0x00007ff880000000ULL && patched < 0x00007ff880080000ULL);
#endif

    // Verify bad init/sign/keyest/dispose arguments fail cleanly without crashing
    uint64_t ctx = 0;
    uint8_t *buf = nullptr;
    size_t len = 0;
    assert(oneios_nac_arm64_init(eng, nullptr, 0, &ctx, &buf, &len) != 0);
    assert(oneios_nac_arm64_key_establishment(eng, 0, reinterpret_cast<const uint8_t *>("x"), 1) != 0);
    assert(oneios_nac_arm64_sign(eng, 0, reinterpret_cast<const uint8_t *>("x"), 1, &buf, &len) != 0);
    assert(oneios_nac_arm64_dispose(eng, 0) == 0);

    oneios_nac_arm64_destroy(eng);
}

int main() {
    test_identity_defaults();
    test_pac_stripper();
    test_sha256_vectors();
    test_macho_validation_and_exports();
    test_engine_lifecycle_and_rewrites();
    std::printf("test_nac_arm64: all tests passed!\n");
    return 0;
}
