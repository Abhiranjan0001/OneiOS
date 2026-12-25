// SPDX-License-Identifier: MIT
// Vendored from UniXNU/AppleAuthStore@ceacc01 (sapd/unixnu_sapd.mm, MIT); adapted for OneiOS.
//
// Portable C++17 Unicorn ARM64 FairPlay SAP (v1 / mode 200) engine for Apple
// Music's arm64-v8a libCoreFP.so + libstoreapi.so.
//
// Zero Objective-C, Foundation, or os_log dependencies: builds identically on
// Linux host and aarch64-apple-ios targets, declaring the minimal Unicorn 2.1.x
// C API directly so host builds do not require <unicorn/unicorn.h>.

#include "android_sap_arm64.h"

#include <errno.h>
#include <fcntl.h>
#include <stdarg.h>
#include <stddef.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <sys/time.h>
#include <time.h>
#include <unistd.h>

#if defined(__linux__)
#include <sys/random.h>
#endif

#include <algorithm>
#include <map>
#include <memory>
#include <string>
#include <vector>

// Implemented in tools/sapd/src/android_sap.rs (routes to sapd's logger).
extern "C" void oneios_android_sap_log(const char *msg);

// ============================================================================
// Minimal Unicorn 2.1.x C API (verified against pinned Unicorn 2.1.4 headers)
// ============================================================================
#ifdef ONEIOS_ANDROID_SAP_USE_UNICORN_HEADERS
#include <unicorn/unicorn.h>
#include <unicorn/arm64.h>
#else
extern "C" {

struct uc_struct;
typedef struct uc_struct uc_engine;
typedef size_t uc_hook;
typedef int uc_err;
typedef int uc_mem_type;

enum {
    UC_ERR_OK = 0,
    UC_ARCH_ARM64 = 2,
    UC_MODE_ARM = 0,
    UC_PROT_READ = 1,
    UC_PROT_WRITE = 2,
    UC_PROT_EXEC = 4,
    UC_PROT_ALL = 7,
    UC_HOOK_CODE = 1 << 2,
    UC_HOOK_MEM_UNMAPPED = (1 << 4) | (1 << 5) | (1 << 6), // 112
    // UC_CTL_WRITE(UC_CTL_TCG_BUFFER_SIZE, 1) in Unicorn 2.1.x
    UC_CTL_SET_TCG_BUFFER_SIZE = 13 | (1 << 26) | (1 << 30),

    // Unicorn 2.1.x ARM64 register identifiers (unicorn/arm64.h)
    UC_ARM64_REG_X29 = 1,
    UC_ARM64_REG_X30 = 2,
    UC_ARM64_REG_LR = 2,
    UC_ARM64_REG_SP = 4,
    UC_ARM64_REG_X0 = 199,
    UC_ARM64_REG_X1 = 200,
    UC_ARM64_REG_X2 = 201,
    UC_ARM64_REG_X3 = 202,
    UC_ARM64_REG_X4 = 203,
    UC_ARM64_REG_X5 = 204,
    UC_ARM64_REG_X6 = 205,
    UC_ARM64_REG_X7 = 206,
    UC_ARM64_REG_PC = 260,
    UC_ARM64_REG_CPACR_EL1 = 261,
    UC_ARM64_REG_TPIDR_EL0 = 262,
};

extern uc_err uc_open(int arch, int mode, uc_engine **uc);
extern uc_err uc_close(uc_engine *uc);
extern uc_err uc_ctl(uc_engine *uc, int control, ...);
extern uc_err uc_mem_map(uc_engine *uc, uint64_t address, size_t size, uint32_t perms);
extern uc_err uc_mem_write(uc_engine *uc, uint64_t address, const void *bytes, size_t size);
extern uc_err uc_mem_read(uc_engine *uc, uint64_t address, void *bytes, size_t size);
extern uc_err uc_reg_write(uc_engine *uc, int regid, const void *value);
extern uc_err uc_reg_read(uc_engine *uc, int regid, void *value);
extern uc_err uc_emu_start(uc_engine *uc, uint64_t begin, uint64_t until, uint64_t timeout, size_t count);
extern uc_err uc_emu_stop(uc_engine *uc);
extern uc_err uc_hook_add(uc_engine *uc, uc_hook *hh, int type, void *callback, void *user_data,
                          uint64_t begin, uint64_t end, ...);
extern uc_err uc_hook_del(uc_engine *uc, uc_hook hh);
extern const char *uc_strerror(uc_err code);

} // extern "C"
#define uc_ctl_set_tcg_buffer_size(uc, size) uc_ctl((uc), UC_CTL_SET_TCG_BUFFER_SIZE, (size))
#endif

namespace {

static constexpr uint32_t kTcgBufferBytes = 64U << 20; // 64 MiB (matches unicorn.rs for iOS W^X JIT)
static constexpr size_t kMaxGuestCopy = 64ULL << 20;
static constexpr size_t kMaxOutputSize = 16ULL << 20;

static void sap_logf(const char *fmt, ...) {
    char buf[512];
    va_list ap;
    va_start(ap, fmt);
    vsnprintf(buf, sizeof(buf), fmt, ap);
    va_end(ap);
    oneios_android_sap_log(buf);
}

static void fill_random(uint8_t *buf, size_t len) {
    if (!buf || len == 0) return;
#if defined(__APPLE__)
    arc4random_buf(buf, len);
#else
    size_t off = 0;
#if defined(__linux__)
    while (off < len) {
        ssize_t n = getrandom(buf + off, len - off, 0);
        if (n > 0) {
            off += static_cast<size_t>(n);
            continue;
        }
        if (n < 0 && errno == EINTR) continue;
        break;
    }
#endif
    if (off < len) {
        int fd = ::open("/dev/urandom", O_RDONLY);
        if (fd >= 0) {
            while (off < len) {
                ssize_t n = ::read(fd, buf + off, len - off);
                if (n > 0) {
                    off += static_cast<size_t>(n);
                    continue;
                }
                if (n < 0 && errno == EINTR) continue;
                break;
            }
            ::close(fd);
        }
    }
    if (off < len) {
        uint64_t s = static_cast<uint64_t>(time(nullptr)) ^ reinterpret_cast<uintptr_t>(buf);
        while (off < len) {
            s = s * 6364136223846793005ULL + 1442695040888963407ULL;
            buf[off++] = static_cast<uint8_t>(s >> 32);
        }
    }
#endif
}

static uint32_t random_u32() {
    uint32_t v = 0;
    fill_random(reinterpret_cast<uint8_t *>(&v), sizeof(v));
    return v;
}

// ============================================================================
// ELF64 structures (AArch64)
// ============================================================================
struct Elf64_Ehdr {
    uint8_t  e_ident[16];
    uint16_t e_type, e_machine;
    uint32_t e_version;
    uint64_t e_entry, e_phoff, e_shoff;
    uint32_t e_flags;
    uint16_t e_ehsize, e_phentsize, e_phnum, e_shentsize, e_shnum, e_shstrndx;
};
struct Elf64_Phdr {
    uint32_t p_type, p_flags;
    uint64_t p_offset, p_vaddr, p_paddr, p_filesz, p_memsz, p_align;
};
struct Elf64_Shdr {
    uint32_t sh_name, sh_type;
    uint64_t sh_flags, sh_addr, sh_offset, sh_size;
    uint32_t sh_link, sh_info;
    uint64_t sh_addralign, sh_entsize;
};
struct Elf64_Sym {
    uint32_t st_name;
    uint8_t  st_info, st_other;
    uint16_t st_shndx;
    uint64_t st_value, st_size;
};
struct Elf64_Rela {
    uint64_t r_offset, r_info;
    int64_t  r_addend;
};

static_assert(sizeof(Elf64_Ehdr) == 64, "Elf64_Ehdr must be 64 bytes");
static_assert(sizeof(Elf64_Phdr) == 56, "Elf64_Phdr must be 56 bytes");
static_assert(sizeof(Elf64_Shdr) == 64, "Elf64_Shdr must be 64 bytes");
static_assert(sizeof(Elf64_Sym) == 24, "Elf64_Sym must be 24 bytes");
static_assert(sizeof(Elf64_Rela) == 24, "Elf64_Rela must be 24 bytes");

static constexpr uint16_t kEmAarch64 = 183;
static constexpr uint32_t kPtLoad = 1;
static constexpr uint32_t kShtRela = 4;
static constexpr uint32_t kShtDynsym = 11;
static constexpr uint32_t kShtInitArray = 14;
static constexpr uint32_t kRAarch64Abs64 = 257;
static constexpr uint32_t kRAarch64GlobDat = 1025;
static constexpr uint32_t kRAarch64JumpSlot = 1026;
static constexpr uint32_t kRAarch64Relative = 1027;

// Linux AArch64 struct stat (128 bytes, asm-generic/stat.h)
struct linux_aarch64_stat {
    uint64_t st_dev;
    uint64_t st_ino;
    uint32_t st_mode;
    uint32_t st_nlink;
    uint32_t st_uid;
    uint32_t st_gid;
    uint64_t st_rdev;
    uint64_t __pad1;
    int64_t  st_size;
    int32_t  st_blksize;
    int32_t  __pad2;
    int64_t  st_blocks;
    int64_t  st_atim_sec, st_atim_nsec;
    int64_t  st_mtim_sec, st_mtim_nsec;
    int64_t  st_ctim_sec, st_ctim_nsec;
    uint32_t __pad3[2];
};

static_assert(sizeof(linux_aarch64_stat) == 128, "linux_aarch64_stat must be 128 bytes");

struct FairPlayHWInfo {
    uint32_t idLength;
    uint8_t  id[20];
};

static_assert(sizeof(FairPlayHWInfo) == 24, "FairPlayHWInfo must be 24 bytes");

static uint64_t page_align_down(uint64_t x) { return x & ~0xFFFULL; }
static uint64_t page_align_up(uint64_t x) { return (x + 0xFFFULL) & ~0xFFFULL; }

static bool range_fits(uint64_t off, uint64_t sz, size_t total) {
    if (off > total) return false;
    return sz <= static_cast<uint64_t>(total) - off;
}

// ============================================================================
// Unicorn ARM64 Guest Runtime with Free-List Heap Allocator
// ============================================================================
static constexpr uint64_t kHeapBase        = 0x30000000ULL;
static constexpr uint64_t kHeapSize        = 0x01000000ULL; // 16 MiB
static constexpr uint64_t kStackBase       = 0x40000000ULL;
static constexpr uint64_t kStackSize       = 0x00200000ULL; // 2 MiB
static constexpr uint64_t kTlsBase         = 0x42000000ULL;
static constexpr uint64_t kTlsSize         = 0x00010000ULL;
static constexpr uint64_t kErrnoAddr       = 0x42001000ULL;
static constexpr uint64_t kStubBase        = 0x50000000ULL;
static constexpr uint64_t kStubSize        = 0x00020000ULL;
static constexpr uint64_t kOnceRetSentinel = 0x5001FFE0ULL;
static constexpr uint64_t kRetSentinel     = 0x5001FFF0ULL;
static constexpr uint32_t kArm64RetInsn    = 0xd65f03c0U;

struct HeapBlock {
    uint64_t addr;
    size_t   size;
    bool     used;
};

struct LoadedElf {
    std::string name;
    uint64_t base = 0;
    uint64_t size = 0;
    std::map<std::string, uint64_t> exports;
    std::vector<uint64_t> init_funcs;
};

struct GuestEngine {
    uc_engine *uc = nullptr;
    uc_hook stub_hook = 0;
    uc_hook unmapped_hook = 0;
    std::string lib_dir;
    std::string serial = "ONEIOS24A446001";

    uint64_t next_elf_base = 0x10000000ULL;
    std::vector<HeapBlock> heap_blocks;
    std::map<std::string, LoadedElf> elfs;
    std::map<uint64_t, std::string> dl_handles;
    uint64_t next_dl_handle = 0x70000001ULL;

    std::vector<std::string> stub_names;
    std::map<std::string, uint64_t> stub_addrs;
    std::map<uint32_t, uint64_t> tls_keys;
    std::vector<uint64_t> once_lr_stack;
    uint32_t next_tls_key = 1;

    ~GuestEngine() {
        if (uc) {
            if (stub_hook) {
                uc_hook_del(uc, stub_hook);
                stub_hook = 0;
            }
            if (unmapped_hook) {
                uc_hook_del(uc, unmapped_hook);
                unmapped_hook = 0;
            }
            uc_close(uc);
            uc = nullptr;
        }
    }

    void init_heap() {
        heap_blocks.clear();
        heap_blocks.push_back({kHeapBase, static_cast<size_t>(kHeapSize), false});
    }

    uint64_t gmalloc(size_t sz) {
        if (sz == 0) sz = 16;
        if (sz > kHeapSize) return 0;
        sz = (sz + 15ULL) & ~15ULL;
        for (size_t i = 0; i < heap_blocks.size(); ++i) {
            if (!heap_blocks[i].used && heap_blocks[i].size >= sz) {
                uint64_t addr = heap_blocks[i].addr;
                size_t rem = heap_blocks[i].size - sz;
                heap_blocks[i].size = sz;
                heap_blocks[i].used = true;
                if (rem >= 16) {
                    heap_blocks.insert(heap_blocks.begin() + static_cast<ptrdiff_t>(i) + 1,
                                       {addr + sz, rem, false});
                }
                return addr;
            }
        }
        return 0;
    }

    uint64_t gcalloc(size_t n, size_t sz) {
        if (n != 0 && sz > SIZE_MAX / n) return 0;
        size_t total = n * sz;
        uint64_t addr = gmalloc(total);
        if (addr && total) {
            std::vector<uint8_t> zeros(total, 0);
            uc_mem_write(uc, addr, zeros.data(), total);
        }
        return addr;
    }

    size_t gsize(uint64_t addr) const {
        for (const auto &b : heap_blocks) {
            if (b.used && b.addr == addr) return b.size;
        }
        return 0;
    }

    void gfree(uint64_t addr) {
        if (!addr) return;
        for (size_t i = 0; i < heap_blocks.size(); ++i) {
            if (heap_blocks[i].addr == addr && heap_blocks[i].used) {
                heap_blocks[i].used = false;
                if (i + 1 < heap_blocks.size() && !heap_blocks[i + 1].used) {
                    heap_blocks[i].size += heap_blocks[i + 1].size;
                    heap_blocks.erase(heap_blocks.begin() + static_cast<ptrdiff_t>(i) + 1);
                }
                if (i > 0 && !heap_blocks[i - 1].used) {
                    heap_blocks[i - 1].size += heap_blocks[i].size;
                    heap_blocks.erase(heap_blocks.begin() + static_cast<ptrdiff_t>(i));
                }
                return;
            }
        }
    }

    uint64_t grealloc(uint64_t old_addr, size_t new_sz) {
        if (!old_addr) return gmalloc(new_sz);
        if (new_sz == 0) {
            gfree(old_addr);
            return 0;
        }
        size_t old_sz = gsize(old_addr);
        if (old_sz >= new_sz) return old_addr;
        uint64_t fresh = gmalloc(new_sz);
        if (!fresh) return 0;
        if (old_sz > 0) {
            std::vector<uint8_t> tmp(old_sz);
            uc_mem_read(uc, old_addr, tmp.data(), old_sz);
            uc_mem_write(uc, fresh, tmp.data(), old_sz);
        }
        gfree(old_addr);
        return fresh;
    }

    std::string read_cstr(uint64_t addr, size_t maxLen = 4096) {
        if (!addr) return "";
        std::string s;
        char buf[256];
        while (s.size() < maxLen) {
            size_t chunk = std::min(sizeof(buf), maxLen - s.size());
            if (uc_mem_read(uc, addr + s.size(), buf, chunk) != UC_ERR_OK) break;
            for (size_t i = 0; i < chunk; ++i) {
                if (buf[i] == '\0') return s;
                s.push_back(buf[i]);
            }
        }
        return s;
    }

    uint64_t alloc_cstr(const std::string &s) {
        uint64_t addr = gmalloc(s.size() + 1);
        if (addr) uc_mem_write(uc, addr, s.c_str(), s.size() + 1);
        return addr;
    }

    uint64_t get_or_create_stub(const std::string &name) {
        auto it = stub_addrs.find(name);
        if (it != stub_addrs.end()) return it->second;
        uint64_t idx = stub_names.size();
        uint64_t addr = kStubBase + idx * 4;
        if (addr >= kOnceRetSentinel) {
            sap_logf("stub table full when resolving %s", name.c_str());
            return 0;
        }
        stub_names.push_back(name);
        stub_addrs[name] = addr;
        uint32_t ret_insn = kArm64RetInsn;
        uc_mem_write(uc, addr, &ret_insn, 4);
        return addr;
    }

    uint64_t resolve_symbol(const std::string &name) {
        for (auto &kv : elfs) {
            auto it = kv.second.exports.find(name);
            if (it != kv.second.exports.end()) return it->second;
        }
        return get_or_create_stub(name);
    }

    bool load_elf(const std::string &filename, LoadedElf **out = nullptr) {
        auto existing = elfs.find(filename);
        if (existing != elfs.end()) {
            if (out) *out = &existing->second;
            return true;
        }
        std::string full = (filename.find('/') != std::string::npos) ? filename : (lib_dir + "/" + filename);
        FILE *f = fopen(full.c_str(), "rb");
        if (!f) {
            sap_logf("failed to open ELF %s errno=%d", full.c_str(), errno);
            return false;
        }
        if (fseek(f, 0, SEEK_END) != 0) {
            fclose(f);
            return false;
        }
        long fsz = ftell(f);
        if (fseek(f, 0, SEEK_SET) != 0 || fsz <= 0) {
            fclose(f);
            return false;
        }
        std::vector<uint8_t> data(static_cast<size_t>(fsz));
        if (fread(data.data(), 1, data.size(), f) != data.size()) {
            fclose(f);
            return false;
        }
        fclose(f);

        int vrc = oneios_android_sap_validate_elf64(data.data(), data.size());
        if (vrc != 0) {
            sap_logf("invalid ELF64 AArch64 %s (rc=%d)", filename.c_str(), vrc);
            return false;
        }

        const auto *eh = reinterpret_cast<const Elf64_Ehdr *>(data.data());
        uint64_t min_va = UINT64_MAX, max_va = 0;
        for (uint16_t i = 0; i < eh->e_phnum; ++i) {
            const auto *ph = reinterpret_cast<const Elf64_Phdr *>(
                data.data() + eh->e_phoff + static_cast<uint64_t>(i) * eh->e_phentsize);
            if (ph->p_type == kPtLoad && ph->p_memsz > 0) {
                if (ph->p_vaddr < min_va) min_va = ph->p_vaddr;
                if (ph->p_vaddr + ph->p_memsz > max_va) max_va = ph->p_vaddr + ph->p_memsz;
            }
        }
        if (min_va == UINT64_MAX || max_va <= min_va) {
            sap_logf("ELF %s has no loadable segments", filename.c_str());
            return false;
        }

        uint64_t min_page = page_align_down(min_va);
        uint64_t base = next_elf_base;
        uint64_t load_bias = base - min_page;
        uint64_t map_size = page_align_up(max_va - min_page);
        next_elf_base = page_align_up(base + map_size + 0x01000000ULL);

        uc_err err = uc_mem_map(uc, base, static_cast<size_t>(map_size), UC_PROT_ALL);
        if (err != UC_ERR_OK) {
            sap_logf("uc_mem_map(%s) failed: %s", filename.c_str(), uc_strerror(err));
            return false;
        }

        for (uint16_t i = 0; i < eh->e_phnum; ++i) {
            const auto *ph = reinterpret_cast<const Elf64_Phdr *>(
                data.data() + eh->e_phoff + static_cast<uint64_t>(i) * eh->e_phentsize);
            if (ph->p_type == kPtLoad && ph->p_filesz > 0) {
                err = uc_mem_write(uc, load_bias + ph->p_vaddr,
                                   data.data() + ph->p_offset,
                                   static_cast<size_t>(ph->p_filesz));
                if (err != UC_ERR_OK) {
                    sap_logf("uc_mem_write(%s) failed: %s", filename.c_str(), uc_strerror(err));
                    return false;
                }
            }
        }

        LoadedElf &elf = elfs[filename];
        elf.name = filename;
        elf.base = load_bias;
        elf.size = map_size;

        if (eh->e_shnum == 0 || eh->e_shoff == 0) {
            if (out) *out = &elf;
            return true;
        }

        const auto *shs = reinterpret_cast<const Elf64_Shdr *>(data.data() + eh->e_shoff);
        const auto &shstr_hdr = shs[eh->e_shstrndx];
        const char *shstr = reinterpret_cast<const char *>(data.data() + shstr_hdr.sh_offset);
        const size_t shstr_len = static_cast<size_t>(shstr_hdr.sh_size);

        const Elf64_Shdr *dynsym_sh = nullptr;
        const Elf64_Shdr *dynstr_sh = nullptr;
        std::vector<const Elf64_Shdr *> rela_shs;

        for (uint16_t i = 0; i < eh->e_shnum; ++i) {
            const auto &sh = shs[i];
            const char *sn = (sh.sh_name < shstr_len) ? (shstr + sh.sh_name) : "";
            if (sh.sh_type == kShtDynsym && range_fits(sh.sh_offset, sh.sh_size, data.size())) {
                dynsym_sh = &sh;
                if (sh.sh_link < eh->e_shnum) {
                    const auto &lsh = shs[sh.sh_link];
                    if (range_fits(lsh.sh_offset, lsh.sh_size, data.size())) {
                        dynstr_sh = &lsh;
                    }
                }
            } else if (!dynstr_sh && strcmp(sn, ".dynstr") == 0 &&
                       range_fits(sh.sh_offset, sh.sh_size, data.size())) {
                dynstr_sh = &sh;
            } else if (sh.sh_type == kShtRela && range_fits(sh.sh_offset, sh.sh_size, data.size())) {
                rela_shs.push_back(&sh);
            } else if (sh.sh_type == kShtInitArray && range_fits(sh.sh_offset, sh.sh_size, data.size())) {
                // Note: Android arm64 libraries such as libstoreservicescore.so store zeroed
                // .init_array slots populated only via R_AARCH64_RELATIVE; skip unrelocated
                // entries here (and avoid executing unrelated C++ module constructors).
                for (uint64_t o = 0; o + 8 <= sh.sh_size; o += 8) {
                    uint64_t fn = 0;
                    memcpy(&fn, data.data() + sh.sh_offset + o, 8);
                    if (fn && fn != UINT64_MAX) elf.init_funcs.push_back(load_bias + fn);
                }
            }
        }

        const auto *syms = dynsym_sh
                               ? reinterpret_cast<const Elf64_Sym *>(data.data() + dynsym_sh->sh_offset)
                               : nullptr;
        const size_t nsyms = dynsym_sh ? static_cast<size_t>(dynsym_sh->sh_size / sizeof(Elf64_Sym)) : 0;
        const char *dynstr = dynstr_sh
                                 ? reinterpret_cast<const char *>(data.data() + dynstr_sh->sh_offset)
                                 : "";
        const size_t dynstr_len = dynstr_sh ? static_cast<size_t>(dynstr_sh->sh_size) : 0;

        for (size_t i = 0; i < nsyms; ++i) {
            if (syms[i].st_name && syms[i].st_name < dynstr_len &&
                syms[i].st_shndx != 0 && syms[i].st_value != 0) {
                elf.exports[dynstr + syms[i].st_name] = load_bias + syms[i].st_value;
            }
        }

        for (const auto *rsh : rela_shs) {
            size_t count = static_cast<size_t>(rsh->sh_size / sizeof(Elf64_Rela));
            const auto *relas = reinterpret_cast<const Elf64_Rela *>(data.data() + rsh->sh_offset);
            for (size_t i = 0; i < count; ++i) {
                uint32_t rtype = static_cast<uint32_t>(relas[i].r_info & 0xFFFFFFFFULL);
                uint32_t rsym = static_cast<uint32_t>(relas[i].r_info >> 32);
                uint64_t target_addr = load_bias + relas[i].r_offset;
                uint64_t val = 0;
                if (rtype == kRAarch64Relative) {
                    val = load_bias + static_cast<uint64_t>(relas[i].r_addend);
                } else if (rtype == kRAarch64GlobDat || rtype == kRAarch64JumpSlot || rtype == kRAarch64Abs64) {
                    if (rsym < nsyms && syms[rsym].st_name < dynstr_len) {
                        const char *sname = dynstr + syms[rsym].st_name;
                        if (syms[rsym].st_shndx != 0 && syms[rsym].st_value != 0) {
                            val = load_bias + syms[rsym].st_value + static_cast<uint64_t>(relas[i].r_addend);
                        } else {
                            val = resolve_symbol(sname) + static_cast<uint64_t>(relas[i].r_addend);
                        }
                    }
                } else {
                    continue;
                }
                uc_mem_write(uc, target_addr, &val, 8);
            }
        }

        sap_logf("loaded %s @ 0x%llx (size=0x%llx, exports=%zu)",
                 filename.c_str(),
                 static_cast<unsigned long long>(base),
                 static_cast<unsigned long long>(map_size),
                 elf.exports.size());
        if (out) *out = &elf;
        return true;
    }

    bool call_checked(uint64_t fn, uint64_t *out_ret,
                      uint64_t a0 = 0, uint64_t a1 = 0, uint64_t a2 = 0, uint64_t a3 = 0,
                      uint64_t a4 = 0, uint64_t a5 = 0, uint64_t a6 = 0, uint64_t a7 = 0) {
        once_lr_stack.clear();
        uint64_t sp = kStackBase + kStackSize - 0x4000;
        uint64_t lr = kRetSentinel;
        uc_reg_write(uc, UC_ARM64_REG_SP, &sp);
        uc_reg_write(uc, UC_ARM64_REG_LR, &lr);
        uc_reg_write(uc, UC_ARM64_REG_X0, &a0);
        uc_reg_write(uc, UC_ARM64_REG_X1, &a1);
        uc_reg_write(uc, UC_ARM64_REG_X2, &a2);
        uc_reg_write(uc, UC_ARM64_REG_X3, &a3);
        uc_reg_write(uc, UC_ARM64_REG_X4, &a4);
        uc_reg_write(uc, UC_ARM64_REG_X5, &a5);
        uc_reg_write(uc, UC_ARM64_REG_X6, &a6);
        uc_reg_write(uc, UC_ARM64_REG_X7, &a7);

        uc_err err = uc_emu_start(uc, fn, kRetSentinel, 0, 0);
        if (err != UC_ERR_OK) {
            uint64_t pc = 0;
            uc_reg_read(uc, UC_ARM64_REG_PC, &pc);
            sap_logf("uc_emu_start(0x%llx) error=%s pc=0x%llx",
                     static_cast<unsigned long long>(fn), uc_strerror(err),
                     static_cast<unsigned long long>(pc));
            if (out_ret) *out_ret = 0;
            return false;
        }
        uint64_t ret = 0;
        uc_reg_read(uc, UC_ARM64_REG_X0, &ret);
        if (out_ret) *out_ret = ret;
        return true;
    }
};

// ============================================================================
// Linux AArch64 <-> Host POSIX helpers & Bionic HLE Stub Dispatcher
// ============================================================================
static void fill_linux_stat(const struct stat &st, linux_aarch64_stat &lst) {
    memset(&lst, 0, sizeof(lst));
    lst.st_dev = static_cast<uint64_t>(st.st_dev);
    lst.st_ino = static_cast<uint64_t>(st.st_ino);
    lst.st_mode = static_cast<uint32_t>(st.st_mode);
    lst.st_nlink = static_cast<uint32_t>(st.st_nlink);
    lst.st_uid = static_cast<uint32_t>(st.st_uid);
    lst.st_gid = static_cast<uint32_t>(st.st_gid);
    lst.st_rdev = static_cast<uint64_t>(st.st_rdev);
    lst.st_size = static_cast<int64_t>(st.st_size);
    lst.st_blksize = static_cast<int32_t>(st.st_blksize);
    lst.st_blocks = static_cast<int64_t>(st.st_blocks);
#if defined(__APPLE__)
    lst.st_atim_sec = st.st_atimespec.tv_sec;
    lst.st_atim_nsec = st.st_atimespec.tv_nsec;
    lst.st_mtim_sec = st.st_mtimespec.tv_sec;
    lst.st_mtim_nsec = st.st_mtimespec.tv_nsec;
    lst.st_ctim_sec = st.st_ctimespec.tv_sec;
    lst.st_ctim_nsec = st.st_ctimespec.tv_nsec;
#else
    lst.st_atim_sec = st.st_atim.tv_sec;
    lst.st_atim_nsec = st.st_atim.tv_nsec;
    lst.st_mtim_sec = st.st_mtim.tv_sec;
    lst.st_mtim_nsec = st.st_mtim.tv_nsec;
    lst.st_ctim_sec = st.st_ctim.tv_sec;
    lst.st_ctim_nsec = st.st_ctim.tv_nsec;
#endif
}

static void set_guest_errno(GuestEngine *eng, int e) {
    int32_t v = e;
    uc_mem_write(eng->uc, kErrnoAddr, &v, 4);
}

static void stub_dispatcher(uc_engine *uc, uint64_t address, uint32_t /*size*/, void *user_data) {
    auto *eng = static_cast<GuestEngine *>(user_data);
    if (address == kRetSentinel) {
        uc_emu_stop(uc);
        return;
    }
    if (address == kOnceRetSentinel) {
        uint64_t saved_lr = kRetSentinel;
        if (!eng->once_lr_stack.empty()) {
            saved_lr = eng->once_lr_stack.back();
            eng->once_lr_stack.pop_back();
        }
        // POSIX pthread_once() must return 0 once the init routine finishes.
        uint64_t zero = 0;
        uc_reg_write(uc, UC_ARM64_REG_X0, &zero);
        uc_reg_write(uc, UC_ARM64_REG_LR, &saved_lr);
        uc_reg_write(uc, UC_ARM64_REG_PC, &saved_lr);
        return;
    }
    uint64_t idx = (address - kStubBase) / 4;
    if (idx >= eng->stub_names.size()) return;
    const std::string &sym = eng->stub_names[idx];

    uint64_t x[8] = {};
    const int regs[8] = {
        UC_ARM64_REG_X0, UC_ARM64_REG_X1, UC_ARM64_REG_X2, UC_ARM64_REG_X3,
        UC_ARM64_REG_X4, UC_ARM64_REG_X5, UC_ARM64_REG_X6, UC_ARM64_REG_X7
    };
    for (int i = 0; i < 8; ++i) uc_reg_read(uc, regs[i], &x[i]);
    uint64_t ret = 0;

    if (sym == "malloc") {
        ret = eng->gmalloc(static_cast<size_t>(x[0]));
    } else if (sym == "calloc") {
        ret = eng->gcalloc(static_cast<size_t>(x[0]), static_cast<size_t>(x[1]));
    } else if (sym == "realloc") {
        ret = eng->grealloc(x[0], static_cast<size_t>(x[1]));
    } else if (sym == "free") {
        eng->gfree(x[0]);
    } else if (sym == "posix_memalign") {
        uint64_t ptr = eng->gmalloc(static_cast<size_t>(x[2]));
        if (x[0]) uc_mem_write(uc, x[0], &ptr, 8);
        ret = ptr ? 0 : ENOMEM;
    } else if (sym == "memcpy" || sym == "memmove" || sym == "__memcpy_chk") {
        if (x[2] > 0 && x[2] <= kMaxGuestCopy) {
            std::vector<uint8_t> buf(static_cast<size_t>(x[2]));
            uc_mem_read(uc, x[1], buf.data(), buf.size());
            uc_mem_write(uc, x[0], buf.data(), buf.size());
        }
        ret = x[0];
    } else if (sym == "memset" || sym == "__memset_chk") {
        if (x[2] > 0 && x[2] <= kMaxGuestCopy) {
            std::vector<uint8_t> buf(static_cast<size_t>(x[2]), static_cast<uint8_t>(x[1] & 0xFF));
            uc_mem_write(uc, x[0], buf.data(), buf.size());
        }
        ret = x[0];
    } else if (sym == "memcmp") {
        if (x[2] == 0 || x[2] > kMaxGuestCopy) {
            ret = 0;
        } else {
            std::vector<uint8_t> a(static_cast<size_t>(x[2])), b(static_cast<size_t>(x[2]));
            uc_mem_read(uc, x[0], a.data(), a.size());
            uc_mem_read(uc, x[1], b.data(), b.size());
            ret = static_cast<uint64_t>(static_cast<int64_t>(memcmp(a.data(), b.data(), a.size())));
        }
    } else if (sym == "memchr" || sym == "__memchr_chk") {
        if (x[2] == 0 || x[2] > kMaxGuestCopy) {
            ret = 0;
        } else {
            std::vector<uint8_t> a(static_cast<size_t>(x[2]));
            uc_mem_read(uc, x[0], a.data(), a.size());
            void *p = memchr(a.data(), static_cast<int>(x[1] & 0xFF), a.size());
            ret = p ? (x[0] + static_cast<uint64_t>(static_cast<uint8_t *>(p) - a.data())) : 0;
        }
    } else if (sym == "strncpy") {
        if (x[2] > 0 && x[2] <= kMaxGuestCopy) {
            std::string src = eng->read_cstr(x[1], static_cast<size_t>(x[2]));
            std::vector<char> dst(static_cast<size_t>(x[2]), 0);
            memcpy(dst.data(), src.data(), std::min(src.size(), dst.size()));
            uc_mem_write(uc, x[0], dst.data(), dst.size());
        }
        ret = x[0];
    } else if (sym == "strlcpy") {
        std::string src = eng->read_cstr(x[1], 65536);
        size_t cap = static_cast<size_t>(x[2]);
        if (cap > 0 && cap <= kMaxGuestCopy) {
            size_t copy = std::min(src.size(), cap - 1);
            std::vector<char> dst(copy + 1, 0);
            if (copy > 0) memcpy(dst.data(), src.data(), copy);
            uc_mem_write(uc, x[0], dst.data(), dst.size());
        }
        ret = src.size();
    } else if (sym == "strlen") {
        ret = eng->read_cstr(x[0], 65536).size();
    } else if (sym == "strnlen") {
        ret = eng->read_cstr(x[0], static_cast<size_t>(x[1])).size();
    } else if (sym == "strcmp") {
        ret = static_cast<uint64_t>(static_cast<int64_t>(
            strcmp(eng->read_cstr(x[0]).c_str(), eng->read_cstr(x[1]).c_str())));
    } else if (sym == "strncmp") {
        ret = static_cast<uint64_t>(static_cast<int64_t>(
            strncmp(eng->read_cstr(x[0], static_cast<size_t>(x[2])).c_str(),
                    eng->read_cstr(x[1], static_cast<size_t>(x[2])).c_str(),
                    static_cast<size_t>(x[2]))));
    } else if (sym == "arc4random") {
        ret = random_u32();
    } else if (sym == "arc4random_buf") {
        if (x[0] && x[1] > 0 && x[1] <= kMaxGuestCopy) {
            std::vector<uint8_t> buf(static_cast<size_t>(x[1]));
            fill_random(buf.data(), buf.size());
            uc_mem_write(uc, x[0], buf.data(), buf.size());
        }
        ret = 0;
    } else if (sym == "getrandom") {
        if (x[0] && x[1] > 0 && x[1] <= kMaxGuestCopy) {
            std::vector<uint8_t> buf(static_cast<size_t>(x[1]));
            fill_random(buf.data(), buf.size());
            uc_mem_write(uc, x[0], buf.data(), buf.size());
            ret = x[1];
        } else {
            ret = 0;
        }
    } else if (sym == "rand") {
        ret = static_cast<uint64_t>(random_u32() & 0x7fffffffU);
    } else if (sym == "srand") {
        ret = 0;
    } else if (sym == "time") {
        time_t t = time(nullptr);
        if (x[0]) {
            int64_t v = static_cast<int64_t>(t);
            uc_mem_write(uc, x[0], &v, 8);
        }
        ret = static_cast<uint64_t>(static_cast<int64_t>(t));
    } else if (sym == "gettimeofday") {
        struct timeval tv;
        int rc = gettimeofday(&tv, nullptr);
        if (rc == 0 && x[0]) {
            int64_t out[2] = { static_cast<int64_t>(tv.tv_sec), static_cast<int64_t>(tv.tv_usec) };
            uc_mem_write(uc, x[0], out, sizeof(out));
        }
        ret = static_cast<uint64_t>(static_cast<int64_t>(rc));
    } else if (sym == "clock_gettime") {
        struct timespec ts;
        clockid_t cid = (x[0] == 1 || x[0] == 7) ? CLOCK_MONOTONIC : CLOCK_REALTIME;
        int rc = clock_gettime(cid, &ts);
        if (rc == 0 && x[1]) {
            int64_t out[2] = { static_cast<int64_t>(ts.tv_sec), static_cast<int64_t>(ts.tv_nsec) };
            uc_mem_write(uc, x[1], out, sizeof(out));
        }
        ret = static_cast<uint64_t>(static_cast<int64_t>(rc));
    } else if (sym == "__errno") {
        ret = kErrnoAddr;
    } else if (sym == "__system_property_get") {
        std::string prop = eng->read_cstr(x[0]);
        std::string val;
        if (prop == "ro.product.model") val = "SM-S928B";
        else if (prop == "ro.build.version.release") val = "14";
        else if (prop == "ro.build.version.sdk") val = "34";
        else if (prop == "ro.serialno" || prop == "ro.boot.serialno" || prop == "ril.serialnumber") {
            val = eng->serial;
        }
        if (x[1]) uc_mem_write(uc, x[1], val.c_str(), val.size() + 1);
        ret = val.size();
    } else if (sym == "open") {
        std::string path = eng->read_cstr(x[0]);
        int flags = oneios_android_sap_translate_oflags(static_cast<int>(x[1]));
        mode_t mode = static_cast<mode_t>(x[2] & 0777);
        int fd = ::open(path.c_str(), flags, mode ? mode : 0644);
        if (fd < 0) set_guest_errno(eng, errno);
        ret = static_cast<uint64_t>(static_cast<int64_t>(fd));
    } else if (sym == "close") {
        int rc = ::close(static_cast<int>(x[0]));
        if (rc < 0) set_guest_errno(eng, errno);
        ret = static_cast<uint64_t>(static_cast<int64_t>(rc));
    } else if (sym == "read") {
        if (x[2] == 0) {
            ret = 0;
        } else if (x[2] > kMaxGuestCopy) {
            set_guest_errno(eng, EINVAL);
            ret = static_cast<uint64_t>(-1LL);
        } else {
            std::vector<uint8_t> buf(static_cast<size_t>(x[2]));
            ssize_t n = ::read(static_cast<int>(x[0]), buf.data(), buf.size());
            if (n > 0) uc_mem_write(uc, x[1], buf.data(), static_cast<size_t>(n));
            if (n < 0) set_guest_errno(eng, errno);
            ret = static_cast<uint64_t>(static_cast<int64_t>(n));
        }
    } else if (sym == "pread") {
        if (x[2] == 0) {
            ret = 0;
        } else if (x[2] > kMaxGuestCopy) {
            set_guest_errno(eng, EINVAL);
            ret = static_cast<uint64_t>(-1LL);
        } else {
            std::vector<uint8_t> buf(static_cast<size_t>(x[2]));
            ssize_t n = ::pread(static_cast<int>(x[0]), buf.data(), buf.size(), static_cast<off_t>(x[3]));
            if (n > 0) uc_mem_write(uc, x[1], buf.data(), static_cast<size_t>(n));
            if (n < 0) set_guest_errno(eng, errno);
            ret = static_cast<uint64_t>(static_cast<int64_t>(n));
        }
    } else if (sym == "write") {
        if (x[2] == 0) {
            ret = 0;
        } else if (x[2] > kMaxGuestCopy) {
            set_guest_errno(eng, EINVAL);
            ret = static_cast<uint64_t>(-1LL);
        } else {
            std::vector<uint8_t> buf(static_cast<size_t>(x[2]));
            uc_mem_read(uc, x[1], buf.data(), buf.size());
            ssize_t n = ::write(static_cast<int>(x[0]), buf.data(), buf.size());
            if (n < 0) set_guest_errno(eng, errno);
            ret = static_cast<uint64_t>(static_cast<int64_t>(n));
        }
    } else if (sym == "fstat") {
        struct stat st;
        int rc = ::fstat(static_cast<int>(x[0]), &st);
        if (rc == 0 && x[1]) {
            linux_aarch64_stat lst;
            fill_linux_stat(st, lst);
            uc_mem_write(uc, x[1], &lst, sizeof(lst));
        } else if (rc < 0) {
            set_guest_errno(eng, errno);
        }
        ret = static_cast<uint64_t>(static_cast<int64_t>(rc));
    } else if (sym == "lstat" || sym == "stat") {
        std::string path = eng->read_cstr(x[0]);
        struct stat st;
        int rc = (sym == "lstat") ? ::lstat(path.c_str(), &st) : ::stat(path.c_str(), &st);
        if (rc == 0 && x[1]) {
            linux_aarch64_stat lst;
            fill_linux_stat(st, lst);
            uc_mem_write(uc, x[1], &lst, sizeof(lst));
        } else if (rc < 0) {
            set_guest_errno(eng, errno);
        }
        ret = static_cast<uint64_t>(static_cast<int64_t>(rc));
    } else if (sym == "mkdir") {
        std::string path = eng->read_cstr(x[0]);
        int rc = ::mkdir(path.c_str(), static_cast<mode_t>(x[1] ? x[1] : 0755));
        if (rc < 0) set_guest_errno(eng, errno);
        ret = static_cast<uint64_t>(static_cast<int64_t>(rc));
    } else if (sym == "chmod") {
        std::string path = eng->read_cstr(x[0]);
        int rc = ::chmod(path.c_str(), static_cast<mode_t>(x[1]));
        if (rc < 0) set_guest_errno(eng, errno);
        ret = static_cast<uint64_t>(static_cast<int64_t>(rc));
    } else if (sym == "ftruncate") {
        int rc = ::ftruncate(static_cast<int>(x[0]), static_cast<off_t>(x[1]));
        if (rc < 0) set_guest_errno(eng, errno);
        ret = static_cast<uint64_t>(static_cast<int64_t>(rc));
    } else if (sym == "unlink") {
        std::string path = eng->read_cstr(x[0]);
        int rc = ::unlink(path.c_str());
        if (rc < 0) set_guest_errno(eng, errno);
        ret = static_cast<uint64_t>(static_cast<int64_t>(rc));
    } else if (sym == "umask") {
        ret = static_cast<uint64_t>(::umask(static_cast<mode_t>(x[0])));
    } else if (sym == "getpagesize") {
        ret = 4096;
    } else if (sym == "dlopen") {
        std::string path = eng->read_cstr(x[0]);
        std::string baseName = path;
        auto slash = path.rfind('/');
        if (slash != std::string::npos) baseName = path.substr(slash + 1);
        LoadedElf *loaded = nullptr;
        if (eng->load_elf(baseName, &loaded)) {
            uint64_t h = eng->next_dl_handle++;
            eng->dl_handles[h] = baseName;
            ret = h;
        } else {
            ret = 0;
        }
    } else if (sym == "dlsym") {
        std::string sname = eng->read_cstr(x[1]);
        auto hit = eng->dl_handles.find(x[0]);
        if (hit != eng->dl_handles.end()) {
            auto &elf = eng->elfs[hit->second];
            auto sit = elf.exports.find(sname);
            if (sit != elf.exports.end()) ret = sit->second;
        }
        if (!ret) ret = eng->resolve_symbol(sname);
    } else if (sym == "dlclose" || sym == "dlerror") {
        ret = 0;
    } else if (sym == "pthread_key_create") {
        uint32_t k = eng->next_tls_key++;
        eng->tls_keys[k] = 0;
        if (x[0]) uc_mem_write(uc, x[0], &k, 4);
        ret = 0;
    } else if (sym == "pthread_getspecific") {
        ret = eng->tls_keys[static_cast<uint32_t>(x[0])];
    } else if (sym == "pthread_setspecific") {
        eng->tls_keys[static_cast<uint32_t>(x[0])] = x[1];
        ret = 0;
    } else if (sym == "pthread_once") {
        uint32_t ctrl = 0;
        uc_mem_read(uc, x[0], &ctrl, 4);
        if (ctrl == 0 && x[1] != 0) {
            ctrl = 1;
            uc_mem_write(uc, x[0], &ctrl, 4);
            uint64_t caller_lr = 0;
            uc_reg_read(uc, UC_ARM64_REG_LR, &caller_lr);
            eng->once_lr_stack.push_back(caller_lr);
            uint64_t tramp = kOnceRetSentinel;
            uc_reg_write(uc, UC_ARM64_REG_LR, &tramp);
            uc_reg_write(uc, UC_ARM64_REG_PC, &x[1]);
            return;
        }
        ret = 0;
    } else if (sym.rfind("pthread_", 0) == 0 || sym == "__cxa_atexit" || sym == "__cxa_finalize" ||
               sym == "__register_atfork" || sym == "flock" || sym == "openlog" || sym == "closelog" ||
               sym == "__android_log_vprint") {
        ret = 0;
    } else if (sym == "atoi") {
        ret = static_cast<uint64_t>(static_cast<int64_t>(atoi(eng->read_cstr(x[0]).c_str())));
    } else if (sym == "atoll") {
        ret = static_cast<uint64_t>(static_cast<int64_t>(atoll(eng->read_cstr(x[0]).c_str())));
    } else {
        sap_logf("unhandled stub %s(0x%llx, 0x%llx)",
                 sym.c_str(),
                 static_cast<unsigned long long>(x[0]),
                 static_cast<unsigned long long>(x[1]));
        ret = 0;
    }

    uc_reg_write(uc, UC_ARM64_REG_X0, &ret);
}

static bool unmapped_mem_hook(uc_engine *uc, uc_mem_type type, uint64_t address,
                              int size, int64_t value, void * /*user_data*/) {
    uint64_t pc = 0, lr = 0;
    uc_reg_read(uc, UC_ARM64_REG_PC, &pc);
    uc_reg_read(uc, UC_ARM64_REG_LR, &lr);
    sap_logf("UNMAPPED type=%d addr=0x%llx size=%d val=0x%llx pc=0x%llx lr=0x%llx",
             static_cast<int>(type),
             static_cast<unsigned long long>(address),
             size,
             static_cast<unsigned long long>(value),
             static_cast<unsigned long long>(pc),
             static_cast<unsigned long long>(lr));
    return false;
}

struct AndroidSapEngine {
    GuestEngine eng;
    uint64_t fn_load = 0;
    uint64_t fn_init = 0;
    uint64_t fn_exch = 0;
    uint64_t fn_sign = 0;
    uint64_t fn_tear = 0;
};

} // namespace

// ============================================================================
// Public C ABI
// ============================================================================
extern "C" {

int oneios_android_sap_translate_oflags(int linux_flags) {
    int host_flags = linux_flags & 3;
    if (linux_flags & 0x0040) host_flags |= O_CREAT;
    if (linux_flags & 0x0080) host_flags |= O_EXCL;
    if (linux_flags & 0x0200) host_flags |= O_TRUNC;
    if (linux_flags & 0x0400) host_flags |= O_APPEND;
    if (linux_flags & 0x0800) host_flags |= O_NONBLOCK;
    if (linux_flags & 0x80000) host_flags |= O_CLOEXEC;
    return host_flags;
}

int oneios_android_sap_build_hwinfo(const uint8_t *hw_id, size_t hw_len, uint8_t out_block[24]) {
    if (!hw_id || !out_block || hw_len == 0 || hw_len > 20) {
        return -1;
    }
    memset(out_block, 0, 24);
    uint32_t len32 = static_cast<uint32_t>(hw_len);
    out_block[0] = static_cast<uint8_t>(len32 & 0xFFU);
    out_block[1] = static_cast<uint8_t>((len32 >> 8) & 0xFFU);
    out_block[2] = static_cast<uint8_t>((len32 >> 16) & 0xFFU);
    out_block[3] = static_cast<uint8_t>((len32 >> 24) & 0xFFU);
    memcpy(out_block + 4, hw_id, hw_len);
    return 0;
}

int oneios_android_sap_validate_elf64(const uint8_t *buf, size_t len) {
    if (!buf || len < sizeof(Elf64_Ehdr)) return -1;
    if (memcmp(buf, "\x7f""ELF", 4) != 0) return -2;
    if (buf[4] != 2 || buf[5] != 1) return -3; // ELFCLASS64, ELFDATA2LSB

    Elf64_Ehdr eh;
    memcpy(&eh, buf, sizeof(eh));
    if (eh.e_machine != kEmAarch64) return -4;

    if (eh.e_phnum == 0 || eh.e_phentsize < sizeof(Elf64_Phdr)) return -5;
    uint64_t ph_total = static_cast<uint64_t>(eh.e_phnum) * eh.e_phentsize;
    if (!range_fits(eh.e_phoff, ph_total, len)) return -6;

    bool has_load = false;
    for (uint16_t i = 0; i < eh.e_phnum; ++i) {
        Elf64_Phdr ph;
        memcpy(&ph, buf + eh.e_phoff + static_cast<uint64_t>(i) * eh.e_phentsize, sizeof(ph));
        if (ph.p_type == kPtLoad) {
            if (ph.p_filesz > ph.p_memsz) return -7;
            if (!range_fits(ph.p_offset, ph.p_filesz, len)) return -8;
            if (ph.p_memsz > 0) has_load = true;
        }
    }
    if (!has_load) return -9;

    if (eh.e_shnum > 0) {
        if (eh.e_shentsize < sizeof(Elf64_Shdr)) return -10;
        uint64_t sh_total = static_cast<uint64_t>(eh.e_shnum) * eh.e_shentsize;
        if (!range_fits(eh.e_shoff, sh_total, len)) return -11;
        if (eh.e_shstrndx >= eh.e_shnum) return -12;
        Elf64_Shdr shstr;
        memcpy(&shstr, buf + eh.e_shoff + static_cast<uint64_t>(eh.e_shstrndx) * eh.e_shentsize, sizeof(shstr));
        if (!range_fits(shstr.sh_offset, shstr.sh_size, len)) return -13;
    }

    return 0;
}

int oneios_android_sap_create(const char *lib_dir, void **out) {
    if (!lib_dir || lib_dir[0] == '\0' || !out) return -1;
    *out = nullptr;

    std::string dir(lib_dir);
    std::string core_path = dir + "/libCoreFP.so";
    std::string store_path = dir + "/libstoreapi.so";
    if (access(core_path.c_str(), R_OK) != 0 || access(store_path.c_str(), R_OK) != 0) {
        sap_logf("libCoreFP.so or libstoreapi.so not readable in %s", dir.c_str());
        return -2;
    }

    std::unique_ptr<AndroidSapEngine> handle(new (std::nothrow) AndroidSapEngine());
    if (!handle) return -3;
    GuestEngine &eng = handle->eng;
    eng.lib_dir = dir;

    uc_err err = uc_open(UC_ARCH_ARM64, UC_MODE_ARM, &eng.uc);
    if (err != UC_ERR_OK || !eng.uc) {
        sap_logf("uc_open(ARM64) failed: %s", uc_strerror(err));
        return -4;
    }

    // Cap Unicorn's TCG code cache to 64 MiB (matches unicorn.rs for iOS W^X JIT).
    (void)uc_ctl_set_tcg_buffer_size(eng.uc, kTcgBufferBytes);

    uint64_t cpacr = (3ULL << 20);
    uc_reg_write(eng.uc, UC_ARM64_REG_CPACR_EL1, &cpacr);

    if (uc_mem_map(eng.uc, kHeapBase, kHeapSize, UC_PROT_READ | UC_PROT_WRITE) != UC_ERR_OK ||
        uc_mem_map(eng.uc, kStackBase, kStackSize, UC_PROT_READ | UC_PROT_WRITE) != UC_ERR_OK ||
        uc_mem_map(eng.uc, kTlsBase, kTlsSize, UC_PROT_READ | UC_PROT_WRITE) != UC_ERR_OK ||
        uc_mem_map(eng.uc, kStubBase, kStubSize, UC_PROT_READ | UC_PROT_EXEC) != UC_ERR_OK) {
        sap_logf("uc_mem_map for guest runtime regions failed");
        return -5;
    }

    uint64_t tpidr = kTlsBase + 0x100;
    uc_reg_write(eng.uc, UC_ARM64_REG_TPIDR_EL0, &tpidr);

    uint32_t ret_insn = kArm64RetInsn;
    uc_mem_write(eng.uc, kOnceRetSentinel, &ret_insn, 4);
    uc_mem_write(eng.uc, kRetSentinel, &ret_insn, 4);

    err = uc_hook_add(eng.uc, &eng.stub_hook, UC_HOOK_CODE,
                      reinterpret_cast<void *>(stub_dispatcher), &eng,
                      kStubBase, kStubBase + kStubSize - 1);
    if (err != UC_ERR_OK) {
        sap_logf("uc_hook_add(stub_hook) failed: %s", uc_strerror(err));
        return -6;
    }
    err = uc_hook_add(eng.uc, &eng.unmapped_hook, UC_HOOK_MEM_UNMAPPED,
                      reinterpret_cast<void *>(unmapped_mem_hook), &eng, 1, 0);
    if (err != UC_ERR_OK) {
        sap_logf("uc_hook_add(unmapped_hook) failed: %s", uc_strerror(err));
        return -7;
    }

    eng.init_heap();

    LoadedElf *corefp = nullptr;
    LoadedElf *storeapi = nullptr;
    if (!eng.load_elf("libCoreFP.so", &corefp) || !eng.load_elf("libstoreapi.so", &storeapi)) {
        return -8;
    }

    for (uint64_t fn : corefp->init_funcs) {
        if (!eng.call_checked(fn, nullptr)) return -9;
    }
    for (uint64_t fn : storeapi->init_funcs) {
        if (!eng.call_checked(fn, nullptr)) return -9;
    }

    auto find_export = [](const LoadedElf *elf, const char *name) -> uint64_t {
        auto it = elf->exports.find(name);
        return (it != elf->exports.end()) ? it->second : 0;
    };

    handle->fn_load = find_export(storeapi, "N8jdR29h");
    handle->fn_init = find_export(storeapi, "cp2g1b9ro");
    handle->fn_exch = find_export(storeapi, "Mib5yocT");
    handle->fn_sign = find_export(storeapi, "Fc3vhtJDvr");
    handle->fn_tear = find_export(storeapi, "IPaI1oem5iL");
    if (!handle->fn_load || !handle->fn_init || !handle->fn_exch || !handle->fn_sign) {
        sap_logf("missing required libstoreapi.so SAP exports");
        return -10;
    }

    uint64_t dir_g = eng.alloc_cstr(eng.lib_dir);
    if (!dir_g) return -11;
    uint64_t load_ret = 0;
    bool ok = eng.call_checked(handle->fn_load, &load_ret, dir_g);
    eng.gfree(dir_g);
    int32_t lrc = static_cast<int32_t>(load_ret);
    if (!ok || lrc != 0) {
        sap_logf("N8jdR29h(%s) failed ok=%d rc=%d", eng.lib_dir.c_str(), ok ? 1 : 0, lrc);
        return (lrc != 0) ? lrc : -12;
    }

    sap_logf("Unicorn ARM64 SAP engine ready (dir=%s)", eng.lib_dir.c_str());
    *out = handle.release();
    return 0;
}

void oneios_android_sap_destroy(void *eng) {
    delete static_cast<AndroidSapEngine *>(eng);
}

int oneios_android_sap_init(void *eng_ptr,
                            const uint8_t *hw_info,
                            size_t hw_len,
                            uint64_t *out_session) {
    if (!eng_ptr || !out_session) return -1;
    *out_session = 0;

    uint8_t hw_block[24];
    if (oneios_android_sap_build_hwinfo(hw_info, hw_len, hw_block) != 0) return -1;

    auto *handle = static_cast<AndroidSapEngine *>(eng_ptr);
    GuestEngine &eng = handle->eng;

    uint64_t hw_g = eng.gmalloc(sizeof(hw_block));
    uint64_t ctx_ptr = eng.gmalloc(8);
    if (!hw_g || !ctx_ptr) {
        eng.gfree(hw_g);
        eng.gfree(ctx_ptr);
        return -2;
    }

    uint64_t zero = 0;
    uc_mem_write(eng.uc, hw_g, hw_block, sizeof(hw_block));
    uc_mem_write(eng.uc, ctx_ptr, &zero, 8);

    uint64_t call_ret = 0;
    bool ok = eng.call_checked(handle->fn_init, &call_ret, ctx_ptr, hw_g);
    uint64_t ctx = 0;
    uc_mem_read(eng.uc, ctx_ptr, &ctx, 8);

    eng.gfree(ctx_ptr);
    eng.gfree(hw_g);

    int32_t rc = static_cast<int32_t>(call_ret);
    if (!ok) return -3;
    if (rc != 0) {
        sap_logf("cp2g1b9ro (FairPlaySAPInit) failed rc=%d", rc);
        return rc;
    }
    if (!ctx) {
        sap_logf("cp2g1b9ro returned null session context");
        return -4;
    }
    *out_session = ctx;
    return 0;
}

int oneios_android_sap_exchange(void *eng_ptr,
                                uint32_t version,
                                const uint8_t *hw_info,
                                size_t hw_len,
                                uint64_t session,
                                const uint8_t *input,
                                size_t input_len,
                                uint8_t **out_data,
                                size_t *out_len,
                                int32_t *out_state) {
    if (!eng_ptr || !session || !out_data || !out_len || !out_state) return -1;
    if (input_len > 0 && !input) return -1;
    *out_data = nullptr;
    *out_len = 0;
    *out_state = 0;

    uint8_t hw_block[24];
    if (oneios_android_sap_build_hwinfo(hw_info, hw_len, hw_block) != 0) return -1;

    auto *handle = static_cast<AndroidSapEngine *>(eng_ptr);
    GuestEngine &eng = handle->eng;

    uint64_t hw_g = eng.gmalloc(sizeof(hw_block));
    uint64_t in_g = eng.gmalloc(input_len ? input_len : 1);
    uint64_t out_ptr_g = eng.gmalloc(8);
    uint64_t out_len_g = eng.gmalloc(8);
    uint64_t ret_val_g = eng.gmalloc(8);
    if (!hw_g || !in_g || !out_ptr_g || !out_len_g || !ret_val_g) {
        eng.gfree(hw_g);
        eng.gfree(in_g);
        eng.gfree(out_ptr_g);
        eng.gfree(out_len_g);
        eng.gfree(ret_val_g);
        return -2;
    }

    uint64_t zero = 0;
    uc_mem_write(eng.uc, hw_g, hw_block, sizeof(hw_block));
    if (input_len > 0) uc_mem_write(eng.uc, in_g, input, input_len);
    uc_mem_write(eng.uc, out_ptr_g, &zero, 8);
    uc_mem_write(eng.uc, out_len_g, &zero, 8);
    uc_mem_write(eng.uc, ret_val_g, &zero, 8);

    uint64_t call_ret = 0;
    bool ok = eng.call_checked(handle->fn_exch, &call_ret,
                               static_cast<uint64_t>(version), hw_g, session,
                               in_g, static_cast<uint64_t>(input_len),
                               out_ptr_g, out_len_g, ret_val_g);

    uint64_t out_p = 0;
    uint32_t out_l = 0;
    int32_t rv = 0;
    uc_mem_read(eng.uc, out_ptr_g, &out_p, 8);
    uc_mem_read(eng.uc, out_len_g, &out_l, 4);
    uc_mem_read(eng.uc, ret_val_g, &rv, 4);

    eng.gfree(hw_g);
    eng.gfree(in_g);
    eng.gfree(out_ptr_g);
    eng.gfree(out_len_g);
    eng.gfree(ret_val_g);

    int32_t rc = static_cast<int32_t>(call_ret);
    if (!ok || rc != 0) {
        if (out_p) eng.gfree(out_p);
        sap_logf("Mib5yocT (FairPlaySAPExchange) failed ok=%d rc=%d len=%u rv=%d",
                 ok ? 1 : 0, rc, out_l, rv);
        return (rc != 0) ? rc : -3;
    }

    if (out_l > kMaxOutputSize) {
        if (out_p) eng.gfree(out_p);
        sap_logf("Mib5yocT output too large: %u bytes", out_l);
        return -4;
    }

    if (out_p && out_l > 0) {
        auto *buf = static_cast<uint8_t *>(malloc(out_l));
        if (!buf) {
            eng.gfree(out_p);
            return -5;
        }
        uc_err rerr = uc_mem_read(eng.uc, out_p, buf, out_l);
        eng.gfree(out_p);
        if (rerr != UC_ERR_OK) {
            free(buf);
            return -6;
        }
        *out_data = buf;
        *out_len = out_l;
    } else if (out_p) {
        eng.gfree(out_p);
    }

    *out_state = rv;
    return 0;
}

int oneios_android_sap_sign(void *eng_ptr,
                            uint64_t session,
                            const uint8_t *data,
                            size_t data_len,
                            uint8_t **out_sig,
                            size_t *out_sig_len) {
    if (!eng_ptr || !session || !out_sig || !out_sig_len) return -1;
    if (data_len > 0 && !data) return -1;
    *out_sig = nullptr;
    *out_sig_len = 0;

    auto *handle = static_cast<AndroidSapEngine *>(eng_ptr);
    GuestEngine &eng = handle->eng;

    uint64_t msg_g = eng.gmalloc(data_len ? data_len : 1);
    uint64_t out_ptr_g = eng.gmalloc(8);
    uint64_t out_len_g = eng.gmalloc(8);
    if (!msg_g || !out_ptr_g || !out_len_g) {
        eng.gfree(msg_g);
        eng.gfree(out_ptr_g);
        eng.gfree(out_len_g);
        return -2;
    }

    uint64_t zero = 0;
    if (data_len > 0) uc_mem_write(eng.uc, msg_g, data, data_len);
    uc_mem_write(eng.uc, out_ptr_g, &zero, 8);
    uc_mem_write(eng.uc, out_len_g, &zero, 8);

    uint64_t call_ret = 0;
    bool ok = eng.call_checked(handle->fn_sign, &call_ret,
                               session, msg_g, static_cast<uint64_t>(data_len),
                               out_ptr_g, out_len_g);

    uint64_t sig_p = 0;
    uint32_t sig_len = 0;
    uc_mem_read(eng.uc, out_ptr_g, &sig_p, 8);
    uc_mem_read(eng.uc, out_len_g, &sig_len, 4);

    eng.gfree(msg_g);
    eng.gfree(out_ptr_g);
    eng.gfree(out_len_g);

    int32_t rc = static_cast<int32_t>(call_ret);
    if (!ok || rc != 0) {
        if (sig_p) eng.gfree(sig_p);
        sap_logf("Fc3vhtJDvr (FairPlaySAPSign) failed ok=%d rc=%d len=%u",
                 ok ? 1 : 0, rc, sig_len);
        return (rc != 0) ? rc : -3;
    }

    if (!sig_p || sig_len == 0 || sig_len > kMaxOutputSize) {
        if (sig_p) eng.gfree(sig_p);
        sap_logf("Fc3vhtJDvr returned invalid signature (ptr=0x%llx len=%u)",
                 static_cast<unsigned long long>(sig_p), sig_len);
        return -4;
    }

    auto *buf = static_cast<uint8_t *>(malloc(sig_len));
    if (!buf) {
        eng.gfree(sig_p);
        return -5;
    }
    uc_err rerr = uc_mem_read(eng.uc, sig_p, buf, sig_len);
    eng.gfree(sig_p);
    if (rerr != UC_ERR_OK) {
        free(buf);
        return -6;
    }

    *out_sig = buf;
    *out_sig_len = sig_len;
    return 0;
}

int oneios_android_sap_teardown(void *eng_ptr, uint64_t session) {
    if (!eng_ptr) return -1;
    if (!session) return 0;
    auto *handle = static_cast<AndroidSapEngine *>(eng_ptr);
    if (!handle->fn_tear) return 0;

    uint64_t call_ret = 0;
    bool ok = handle->eng.call_checked(handle->fn_tear, &call_ret, session);
    if (!ok) return -2;
    return static_cast<int>(static_cast<int32_t>(call_ret));
}

void oneios_android_sap_free_buf(uint8_t *buf) {
    free(buf);
}

} // extern "C"
