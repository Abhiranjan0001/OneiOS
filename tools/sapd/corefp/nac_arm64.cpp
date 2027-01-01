// SPDX-License-Identifier: GPL-3.0-or-later
//
// Standalone ARM64 Absinthe / NAC signing engine for macOS 27.0.1 (26A434)
// AppleAccount.framework inside Unicorn 2.1.x ARM64.
//
// Vendored & adapted from:
//   - tiann/iauth@88c16e9 (GPL-3.0-or-later): src/idroid_nacd.mm
//     (Arm64NacEngine, NacExtraShims, SyntheticIdentity, prelinked AppleAccount
//     branch-island tables and entry symbols)
//   - WindySha/iOSStore@9883225 (MIT): app/src/main/cpp/sap/
//     (machimage, machfixups, arm64_compat, sap_machine, sap_prelinked,
//     sap_shims, sap_util) and app/src/main/cpp/emu/unicorn_engine.{h,cpp}
//
// Portable C++17 implementation with zero Objective-C, Foundation, CommonCrypto,
// or Apple SDK dependencies. Compiles with both Linux g++/clang++ and Apple
// clang++ for macOS/iOS.

#include "nac_arm64.h"

#include <algorithm>
#include <array>
#include <cerrno>
#include <chrono>
#include <condition_variable>
#include <cstddef>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <ctime>
#include <dirent.h>
#include <exception>
#include <fcntl.h>
#include <functional>
#include <limits>
#include <map>
#include <memory>
#include <mutex>
#include <optional>
#include <set>
#include <stdexcept>
#include <string>
#include <string_view>
#include <sys/stat.h>
#include <thread>
#include <unistd.h>
#ifdef __APPLE__
#include <dlfcn.h>
#endif
#include <unordered_map>
#include <unordered_set>
#include <utility>
#include <vector>

#if defined(__linux__)
#include <sys/random.h>
#endif

static_assert(sizeof(oneios_nac_arm64_identity_t) == 320,
              "oneios_nac_arm64_identity_t ABI size must match Rust NacArm64Identity (320 bytes)");

// ----------------------------------------------------------------------------
// Unicorn 2.1.x ARM64 C ABI bindings (verified against Unicorn 2.1.4 headers).
// ----------------------------------------------------------------------------

#ifdef ONEIOS_NAC_USE_UNICORN_HEADERS
#include <unicorn/unicorn.h>

#define ONEIOS_UC_ARCH_ARM64 UC_ARCH_ARM64
#define ONEIOS_UC_MODE_ARM UC_MODE_ARM
#define ONEIOS_UC_CPU_ARM64_MAX UC_CPU_ARM64_MAX
#define ONEIOS_UC_CTL_SET_CPU_MODEL UC_CTL_WRITE(UC_CTL_CPU_MODEL, 1)
#define ONEIOS_UC_CTL_SET_TCG_BUFFER_SIZE UC_CTL_WRITE(UC_CTL_TCG_BUFFER_SIZE, 1)
#define ONEIOS_UC_PROT_ALL ((uint32_t)UC_PROT_ALL)
#define ONEIOS_UC_HOOK_CODE ((int)UC_HOOK_CODE)
#define ONEIOS_UC_HOOK_MEM_UNMAPPED ((int)UC_HOOK_MEM_UNMAPPED)
#define ONEIOS_UC_HOOK_INSN_INVALID ((int)UC_HOOK_INSN_INVALID)
#define ONEIOS_UC_ERR_OK UC_ERR_OK

#define ONEIOS_UC_ARM64_REG_X29 ((int)UC_ARM64_REG_X29)
#define ONEIOS_UC_ARM64_REG_X30 ((int)UC_ARM64_REG_X30)
#define ONEIOS_UC_ARM64_REG_NZCV ((int)UC_ARM64_REG_NZCV)
#define ONEIOS_UC_ARM64_REG_SP ((int)UC_ARM64_REG_SP)
#define ONEIOS_UC_ARM64_REG_X0 ((int)UC_ARM64_REG_X0)
#define ONEIOS_UC_ARM64_REG_X28 ((int)UC_ARM64_REG_X28)
#define ONEIOS_UC_ARM64_REG_V0 ((int)UC_ARM64_REG_V0)
#define ONEIOS_UC_ARM64_REG_V31 ((int)UC_ARM64_REG_V31)
#define ONEIOS_UC_ARM64_REG_PC ((int)UC_ARM64_REG_PC)
#define ONEIOS_UC_ARM64_REG_CPACR_EL1 ((int)UC_ARM64_REG_CPACR_EL1)
#define ONEIOS_UC_ARM64_REG_TPIDR_EL0 ((int)UC_ARM64_REG_TPIDR_EL0)
#else
struct uc_struct;
typedef struct uc_struct uc_engine;
typedef size_t uc_hook;
typedef int uc_err;

extern "C" {
uc_err uc_open(int arch, int mode, uc_engine **uc);
uc_err uc_close(uc_engine *uc);
uc_err uc_ctl(uc_engine *uc, int control, ...);
uc_err uc_mem_map(uc_engine *uc, uint64_t address, uint64_t size, uint32_t perms);
uc_err uc_mem_unmap(uc_engine *uc, uint64_t address, uint64_t size);
uc_err uc_mem_write(uc_engine *uc, uint64_t address, const void *bytes, uint64_t size);
uc_err uc_mem_read(uc_engine *uc, uint64_t address, void *bytes, uint64_t size);
uc_err uc_reg_write(uc_engine *uc, int regid, const void *value);
uc_err uc_reg_read(uc_engine *uc, int regid, void *value);
uc_err uc_emu_start(uc_engine *uc, uint64_t begin, uint64_t until, uint64_t timeout, size_t count);
uc_err uc_emu_stop(uc_engine *uc);
uc_err uc_hook_add(uc_engine *uc, uc_hook *hh, int type, void *callback, void *user_data, uint64_t begin,
                   uint64_t end, ...);
uc_err uc_hook_del(uc_engine *uc, uc_hook hh);
const char *uc_strerror(uc_err code);
}

/* Exact Unicorn 2.1.4 numeric constants (verified from include/unicorn/{unicorn,arm64}.h). */
#define ONEIOS_UC_ARCH_ARM64 2
#define ONEIOS_UC_MODE_ARM 0
#define ONEIOS_UC_CPU_ARM64_MAX 3
#define ONEIOS_UC_CTL_SET_CPU_MODEL 0x44000007
#define ONEIOS_UC_CTL_SET_TCG_BUFFER_SIZE 0x4400000d
#define ONEIOS_UC_PROT_ALL 7U
#define ONEIOS_UC_HOOK_CODE 4
#define ONEIOS_UC_HOOK_MEM_UNMAPPED 112
#define ONEIOS_UC_HOOK_INSN_INVALID 16384
#define ONEIOS_UC_ERR_OK 0

#define ONEIOS_UC_ARM64_REG_X29 1
#define ONEIOS_UC_ARM64_REG_X30 2
#define ONEIOS_UC_ARM64_REG_NZCV 3
#define ONEIOS_UC_ARM64_REG_SP 4
#define ONEIOS_UC_ARM64_REG_X0 199
#define ONEIOS_UC_ARM64_REG_X28 227
#define ONEIOS_UC_ARM64_REG_V0 228
#define ONEIOS_UC_ARM64_REG_V31 259
#define ONEIOS_UC_ARM64_REG_PC 260
#define ONEIOS_UC_ARM64_REG_CPACR_EL1 261
#define ONEIOS_UC_ARM64_REG_TPIDR_EL0 262
#endif

/* Implemented in tools/sapd/src/nac.rs (and stubbed in standalone host tests). */
extern "C" void oneios_nac_log(const char *msg);

namespace oneios::nac_arm64 {
namespace {

using Bytes = std::vector<uint8_t>;

struct ByteSpan {
    const uint8_t *ptr = nullptr;
    size_t len = 0;

    ByteSpan() = default;
    ByteSpan(const uint8_t *p, size_t n) : ptr(p), len(n) {}
    ByteSpan(const Bytes &v) : ptr(v.data()), len(v.size()) {}

    const uint8_t *data() const { return ptr; }
    size_t size() const { return len; }
    bool empty() const { return len == 0; }
    ByteSpan subspan(size_t off, size_t count) const { return {ptr + off, count}; }
    ByteSpan subspan(size_t off) const { return {ptr + off, len - off}; }
    const uint8_t *begin() const { return ptr; }
    const uint8_t *end() const { return ptr + len; }
};

struct MutableByteSpan {
    uint8_t *ptr = nullptr;
    size_t len = 0;

    MutableByteSpan() = default;
    MutableByteSpan(uint8_t *p, size_t n) : ptr(p), len(n) {}
    MutableByteSpan(Bytes &v) : ptr(v.data()), len(v.size()) {}

    uint8_t *data() const { return ptr; }
    size_t size() const { return len; }
    bool empty() const { return len == 0; }
    uint8_t &operator[](size_t i) const { return ptr[i]; }
};

[[noreturn]] void bail(const std::string &msg) { throw std::runtime_error(msg); }

std::string hex_u64(uint64_t v) {
    char buf[32];
    std::snprintf(buf, sizeof(buf), "0x%llx", static_cast<unsigned long long>(v));
    return buf;
}

inline uint16_t le16(const uint8_t *p) { return static_cast<uint16_t>(p[0] | (static_cast<uint16_t>(p[1]) << 8)); }
inline uint32_t le32(const uint8_t *p) {
    return static_cast<uint32_t>(p[0]) | (static_cast<uint32_t>(p[1]) << 8) | (static_cast<uint32_t>(p[2]) << 16) |
           (static_cast<uint32_t>(p[3]) << 24);
}
inline uint64_t le64(const uint8_t *p) {
    return static_cast<uint64_t>(le32(p)) | (static_cast<uint64_t>(le32(p + 4)) << 32);
}
inline uint32_t be32(const uint8_t *p) {
    return (static_cast<uint32_t>(p[0]) << 24) | (static_cast<uint32_t>(p[1]) << 16) |
           (static_cast<uint32_t>(p[2]) << 8) | static_cast<uint32_t>(p[3]);
}
inline uint64_t be64(const uint8_t *p) {
    return (static_cast<uint64_t>(be32(p)) << 32) | static_cast<uint64_t>(be32(p + 4));
}

inline void store_le32(uint8_t *p, uint32_t v) {
    p[0] = static_cast<uint8_t>(v & 0xffu);
    p[1] = static_cast<uint8_t>((v >> 8) & 0xffu);
    p[2] = static_cast<uint8_t>((v >> 16) & 0xffu);
    p[3] = static_cast<uint8_t>((v >> 24) & 0xffu);
}

inline void store_le64(uint8_t *p, uint64_t v) {
    for (int i = 0; i < 8; ++i) p[i] = static_cast<uint8_t>((v >> (8 * i)) & 0xffu);
}

inline void store_be32(uint8_t *p, uint32_t v) {
    p[0] = static_cast<uint8_t>((v >> 24) & 0xffu);
    p[1] = static_cast<uint8_t>((v >> 16) & 0xffu);
    p[2] = static_cast<uint8_t>((v >> 8) & 0xffu);
    p[3] = static_cast<uint8_t>(v & 0xffu);
}

inline void store_be64(uint8_t *p, uint64_t v) {
    for (int i = 0; i < 8; ++i) p[i] = static_cast<uint8_t>((v >> (56 - 8 * i)) & 0xffu);
}

bool valid_utf8(const uint8_t *data, size_t size) {
    size_t i = 0;
    while (i < size) {
        uint8_t c = data[i];
        if (c < 0x80u) {
            ++i;
            continue;
        }
        size_t extra = 0;
        uint32_t min_cp = 0;
        uint32_t cp = 0;
        if ((c & 0xe0u) == 0xc0u) {
            extra = 1;
            min_cp = 0x80u;
            cp = c & 0x1fu;
        } else if ((c & 0xf0u) == 0xe0u) {
            extra = 2;
            min_cp = 0x800u;
            cp = c & 0x0fu;
        } else if ((c & 0xf8u) == 0xf0u) {
            extra = 3;
            min_cp = 0x10000u;
            cp = c & 0x07u;
        } else {
            return false;
        }
        if (size - i <= extra) return false;
        for (size_t k = 1; k <= extra; ++k) {
            uint8_t next = data[i + k];
            if ((next & 0xc0u) != 0x80u) return false;
            cp = (cp << 6) | (next & 0x3fu);
        }
        if (cp < min_cp || cp > 0x10ffffu || (cp >= 0xd800u && cp <= 0xdfffu)) return false;
        i += extra + 1;
    }
    return true;
}

// ----------------------------------------------------------------------------
// Portable CSPRNG (arc4random_buf on Apple, getrandom + /dev/urandom on Linux)
// ----------------------------------------------------------------------------

void fill_random_bytes(uint8_t *buf, size_t len) {
    if (!buf || len == 0) return;
#if defined(__APPLE__)
    arc4random_buf(buf, len);
    return;
#else
    size_t off = 0;
#if defined(__linux__)
    while (off < len) {
        ssize_t n = getrandom(buf + off, len - off, 0);
        if (n < 0) {
            if (errno == EINTR) continue;
            if (errno == ENOSYS) break;
            bail("getrandom failed");
        }
        off += static_cast<size_t>(n);
    }
    if (off == len) return;
#endif
    int fd = open("/dev/urandom", O_RDONLY);
    if (fd < 0) bail("failed to open /dev/urandom");
    while (off < len) {
        ssize_t n = read(fd, buf + off, len - off);
        if (n < 0) {
            if (errno == EINTR) continue;
            close(fd);
            bail("failed to read /dev/urandom");
        }
        if (n == 0) {
            close(fd);
            bail("unexpected EOF reading /dev/urandom");
        }
        off += static_cast<size_t>(n);
    }
    close(fd);
#endif
}

uint32_t random_u32() {
    uint32_t v = 0;
    fill_random_bytes(reinterpret_cast<uint8_t *>(&v), sizeof(v));
    return v;
}

uint32_t random_uniform(uint32_t upper_bound) {
    if (upper_bound < 2u) return 0u;
    // Rejection sampling (identical to BSD arc4random_uniform)
    uint32_t min = (0u - upper_bound) % upper_bound;
    for (;;) {
        uint32_t r = random_u32();
        if (r >= min) return r % upper_bound;
    }
}

// ----------------------------------------------------------------------------
// Portable FIPS 180-4 SHA-256 (for guest _ccsha256_di / _ccdigest_* shims)
// ----------------------------------------------------------------------------

class Sha256 {
 public:
    Sha256() { reset(); }

    void reset() {
        state_ = {0x6a09e667u, 0xbb67ae85u, 0x3c6ef372u, 0xa54ff53au,
                  0x510e527fu, 0x9b05688cu, 0x1f83d9abu, 0x5be0cd19u};
        bit_len_ = 0;
        buf_len_ = 0;
    }

    void update(const uint8_t *data, size_t len) {
        if (!data || len == 0) return;
        bit_len_ += static_cast<uint64_t>(len) * 8ULL;
        size_t i = 0;
        if (buf_len_ > 0) {
            size_t take = std::min(len, size_t(64) - buf_len_);
            std::memcpy(buf_ + buf_len_, data, take);
            buf_len_ += take;
            i += take;
            if (buf_len_ == 64) {
                compress(buf_);
                buf_len_ = 0;
            }
        }
        while (i + 64 <= len) {
            compress(data + i);
            i += 64;
        }
        if (i < len) {
            buf_len_ = len - i;
            std::memcpy(buf_, data + i, buf_len_);
        }
    }

    void update(ByteSpan data) { update(data.data(), data.size()); }

    std::array<uint8_t, 32> finish() {
        uint8_t pad[64] = {};
        buf_[buf_len_++] = 0x80u;
        if (buf_len_ > 56) {
            std::memset(buf_ + buf_len_, 0, 64 - buf_len_);
            compress(buf_);
            buf_len_ = 0;
        }
        std::memset(buf_ + buf_len_, 0, 56 - buf_len_);
        store_be64(buf_ + 56, bit_len_);
        compress(buf_);
        (void)pad;

        std::array<uint8_t, 32> out{};
        for (size_t i = 0; i < 8; ++i) store_be32(out.data() + i * 4, state_[i]);
        reset();
        return out;
    }

 private:
    static inline uint32_t rotr(uint32_t x, uint32_t n) { return (x >> n) | (x << (32u - n)); }

    void compress(const uint8_t block[64]) {
        static constexpr uint32_t kK[64] = {
            0x428a2f98u, 0x71374491u, 0xb5c0fbcfu, 0xe9b5dba5u, 0x3956c25bu, 0x59f111f1u, 0x923f82a4u, 0xab1c5ed5u,
            0xd807aa98u, 0x12835b01u, 0x243185beu, 0x550c7dc3u, 0x72be5d74u, 0x80deb1feu, 0x9bdc06a7u, 0xc19bf174u,
            0xe49b69c1u, 0xefbe4786u, 0x0fc19dc6u, 0x240ca1ccu, 0x2de92c6fu, 0x4a7484aau, 0x5cb0a9dcu, 0x76f988dau,
            0x983e5152u, 0xa831c66du, 0xb00327c8u, 0xbf597fc7u, 0xc6e00bf3u, 0xd5a79147u, 0x06ca6351u, 0x14292967u,
            0x27b70a85u, 0x2e1b2138u, 0x4d2c6dfcu, 0x53380d13u, 0x650a7354u, 0x766a0abbu, 0x81c2c92eu, 0x92722c85u,
            0xa2bfe8a1u, 0xa81a664bu, 0xc24b8b70u, 0xc76c51a3u, 0xd192e819u, 0xd6990624u, 0xf40e3585u, 0x106aa070u,
            0x19a4c116u, 0x1e376c08u, 0x2748774cu, 0x34b0bcb5u, 0x391c0cb3u, 0x4ed8aa4au, 0x5b9cca4fu, 0x682e6ff3u,
            0x748f82eeu, 0x78a5636fu, 0x84c87814u, 0x8cc70208u, 0x90befffau, 0xa4506cebu, 0xbef9a3f7u, 0xc67178f2u,
        };
        uint32_t w[64];
        for (size_t i = 0; i < 16; ++i) w[i] = be32(block + i * 4);
        for (size_t i = 16; i < 64; ++i) {
            uint32_t s0 = rotr(w[i - 15], 7) ^ rotr(w[i - 15], 18) ^ (w[i - 15] >> 3);
            uint32_t s1 = rotr(w[i - 2], 17) ^ rotr(w[i - 2], 19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16] + s0 + w[i - 7] + s1;
        }
        uint32_t a = state_[0];
        uint32_t b = state_[1];
        uint32_t c = state_[2];
        uint32_t d = state_[3];
        uint32_t e = state_[4];
        uint32_t f = state_[5];
        uint32_t g = state_[6];
        uint32_t h = state_[7];
        for (size_t i = 0; i < 64; ++i) {
            uint32_t S1 = rotr(e, 6) ^ rotr(e, 11) ^ rotr(e, 25);
            uint32_t ch = (e & f) ^ ((~e) & g);
            uint32_t temp1 = h + S1 + ch + kK[i] + w[i];
            uint32_t S0 = rotr(a, 2) ^ rotr(a, 13) ^ rotr(a, 22);
            uint32_t maj = (a & b) ^ (a & c) ^ (b & c);
            uint32_t temp2 = S0 + maj;

            h = g;
            g = f;
            f = e;
            e = d + temp1;
            d = c;
            c = b;
            b = a;
            a = temp1 + temp2;
        }
        state_[0] += a;
        state_[1] += b;
        state_[2] += c;
        state_[3] += d;
        state_[4] += e;
        state_[5] += f;
        state_[6] += g;
        state_[7] += h;
    }

    std::array<uint32_t, 8> state_{};
    uint64_t bit_len_ = 0;
    uint8_t buf_[64] = {};
    size_t buf_len_ = 0;
};

// ----------------------------------------------------------------------------
// Unicorn ARM64 Engine wrapper (adapted from WindySha/iOSStore unicorn_engine)
// ----------------------------------------------------------------------------

constexpr int kRegX29 = ONEIOS_UC_ARM64_REG_X29;
constexpr int kRegX30 = ONEIOS_UC_ARM64_REG_X30;
constexpr int kRegSp = ONEIOS_UC_ARM64_REG_SP;
constexpr int kRegX0 = ONEIOS_UC_ARM64_REG_X0;
constexpr int kRegV0 = ONEIOS_UC_ARM64_REG_V0;
constexpr int kRegPc = ONEIOS_UC_ARM64_REG_PC;
constexpr uint32_t kTcgBufferBytes = 64u << 20;

class Arm64Engine;

class HookContext {
 public:
    explicit HookContext(Arm64Engine *engine) : engine_(engine) {}
    void stop() const;
    void mem_write(uint64_t address, ByteSpan data) const;
    Bytes mem_read(uint64_t address, size_t size) const;
    uint64_t reg_read(int reg) const;
    void reg_write(int reg, uint64_t value) const;

 private:
    Arm64Engine *engine_;
};

using CodeHook = std::function<void(const HookContext &, uint64_t address, uint32_t size)>;

class Arm64Engine {
 public:
    struct Hook {
        uc_hook handle = 0;
        Arm64Engine *engine = nullptr;
        CodeHook code;
        bool running = false;
        std::exception_ptr failure;
    };

    uc_engine *raw() const { return handle_; }

    static std::unique_ptr<Arm64Engine> create() {
        uc_engine *handle = nullptr;
        uc_err code = uc_open(ONEIOS_UC_ARCH_ARM64, ONEIOS_UC_MODE_ARM, &handle);
        if (code != ONEIOS_UC_ERR_OK || !handle) throw_uc(code, "uc_open(ARM64)");
        std::unique_ptr<Arm64Engine> eng(new Arm64Engine(handle));
        code = uc_ctl(handle, ONEIOS_UC_CTL_SET_CPU_MODEL, ONEIOS_UC_CPU_ARM64_MAX);
        if (code != ONEIOS_UC_ERR_OK) throw_uc(code, "uc_ctl(UC_CTL_CPU_MODEL, MAX)");
        // Keep TCG code cache bounded (64 MiB) for iOS W^X footprint; ignore if unsupported.
        (void)uc_ctl(handle, ONEIOS_UC_CTL_SET_TCG_BUFFER_SIZE, kTcgBufferBytes);
        return eng;
    }

    ~Arm64Engine() { close(); }

    Arm64Engine(const Arm64Engine &) = delete;
    Arm64Engine &operator=(const Arm64Engine &) = delete;

    void close() {
        stop_watchdog();
        if (!handle_) return;
        for (auto &hook : hooks_) {
            if (hook->handle != 0) uc_hook_del(handle_, hook->handle);
        }
        hooks_.clear();
        uc_engine *h = handle_;
        handle_ = nullptr;
        uc_close(h);
    }

    void mem_map(uint64_t address, size_t size) {
        check(uc_mem_map(handle_, address, static_cast<uint64_t>(size), ONEIOS_UC_PROT_ALL), "uc_mem_map");
    }

    void mem_write(uint64_t address, ByteSpan data) {
        if (data.empty()) return;
        check(uc_mem_write(handle_, address, data.data(), static_cast<uint64_t>(data.size())), "uc_mem_write");
    }

    void mem_read_into(uint64_t address, uint8_t *out, size_t size) const {
        if (size == 0) return;
        check(uc_mem_read(handle_, address, out, static_cast<uint64_t>(size)), "uc_mem_read");
    }

    Bytes mem_read(uint64_t address, size_t size) const {
        Bytes out(size);
        mem_read_into(address, out.data(), size);
        return out;
    }

    uint64_t reg_read(int reg) const {
        if (reg >= kRegV0 && reg < kRegPc) bail("attempt to scalar-read 128-bit V register");
        uint64_t value = 0;
        check(uc_reg_read(handle_, reg, &value), "uc_reg_read");
        return value;
    }

    void reg_write(int reg, uint64_t value) {
        if (reg >= kRegV0 && reg < kRegPc) bail("attempt to scalar-write 128-bit V register");
        check(uc_reg_write(handle_, reg, &value), "uc_reg_write");
    }

    std::array<uint8_t, 16> reg_read_128(int reg) const {
        std::array<uint8_t, 16> value{};
        check(uc_reg_read(handle_, reg, value.data()), "uc_reg_read_128");
        return value;
    }

    void reg_write_128(int reg, const std::array<uint8_t, 16> &value) {
        check(uc_reg_write(handle_, reg, value.data()), "uc_reg_write_128");
    }

    void stop() { check(uc_emu_stop(handle_), "uc_emu_stop"); }

    void add_code_hook(uint64_t begin, uint64_t end, CodeHook callback) {
        auto hook = std::make_unique<Hook>();
        hook->engine = this;
        hook->code = std::move(callback);
        uc_hook hh = 0;
        check(uc_hook_add(handle_, &hh, ONEIOS_UC_HOOK_CODE, reinterpret_cast<void *>(&code_trampoline), hook.get(),
                          begin, end),
              "uc_hook_add");
        hook->handle = hh;
        hooks_.push_back(std::move(hook));
    }

    void start_bounded(uint64_t begin, uint64_t end, std::chrono::milliseconds timeout) {
        if (timeout.count() <= 0) bail("Unicorn timeout must be positive");
        ensure_watchdog();
        arm_watchdog(timeout);
        uc_err code = uc_emu_start(handle_, begin, end, 0, 0);
        bool timed_out = disarm_watchdog();

        for (auto &hook : hooks_) {
            if (hook->failure) {
                auto failure = hook->failure;
                hook->failure = nullptr;
                std::rethrow_exception(failure);
            }
        }
        if (timed_out) {
            uint64_t pc = 0;
            uc_reg_read(handle_, kRegPc, &pc);
            bail("Unicorn ARM64 emulation timed out at pc=" + hex_u64(pc));
        }
        if (code != ONEIOS_UC_ERR_OK) {
            uint64_t pc = 0, lr = 0, sp = 0;
            uc_reg_read(handle_, kRegPc, &pc);
            uc_reg_read(handle_, kRegX30, &lr);
            uc_reg_read(handle_, kRegSp, &sp);
            const char *msg = uc_strerror(code);
            bail("uc_emu_start: err " + std::to_string(code) + " (" + (msg ? msg : "unknown") +
                 ") pc=" + hex_u64(pc) + " lr=" + hex_u64(lr) + " sp=" + hex_u64(sp));
        }
    }

 private:
    explicit Arm64Engine(uc_engine *handle) : handle_(handle) {}

    [[noreturn]] static void throw_uc(uc_err code, const char *what) {
        const char *msg = uc_strerror(code);
        std::string s = std::string(what ? what : "unicorn") + ": err " + std::to_string(code) + " (" +
                        (msg ? msg : "unknown") + ")";
        bail(s);
    }

    void check(uc_err code, const char *what) const {
        if (code != ONEIOS_UC_ERR_OK) throw_uc(code, what);
    }

    static void code_trampoline(uc_engine *uc, uint64_t address, uint32_t size, void *user_data) {
        auto *hook = static_cast<Hook *>(user_data);
        if (!hook || hook->failure) return;
        if (hook->running) {
            hook->failure = std::make_exception_ptr(std::runtime_error("reentrant Unicorn code hook"));
            uc_emu_stop(uc);
            return;
        }
        hook->running = true;
        try {
            hook->code(HookContext(hook->engine), address, size);
        } catch (...) {
            hook->failure = std::current_exception();
            uc_emu_stop(uc);
        }
        hook->running = false;
    }

    void ensure_watchdog() {
        if (wd_started_) return;
        wd_started_ = true;
        wd_thread_ = std::thread([this]() {
            std::unique_lock<std::mutex> lock(wd_mu_);
            while (!wd_quit_) {
                if (!wd_armed_) {
                    wd_cv_.wait(lock, [this]() { return wd_quit_ || wd_armed_; });
                    continue;
                }
                auto now = std::chrono::steady_clock::now();
                if (now >= wd_deadline_) {
                    wd_armed_ = false;
                    wd_fired_ = true;
                    uc_engine *h = handle_;
                    lock.unlock();
                    if (h) uc_emu_stop(h);
                    lock.lock();
                } else {
                    wd_cv_.wait_until(lock, wd_deadline_);
                }
            }
        });
    }

    void arm_watchdog(std::chrono::milliseconds timeout) {
        std::lock_guard<std::mutex> lock(wd_mu_);
        wd_deadline_ = std::chrono::steady_clock::now() + timeout;
        wd_fired_ = false;
        wd_armed_ = true;
        wd_cv_.notify_one();
    }

    bool disarm_watchdog() {
        std::lock_guard<std::mutex> lock(wd_mu_);
        wd_armed_ = false;
        bool fired = wd_fired_;
        wd_fired_ = false;
        wd_cv_.notify_one();
        return fired;
    }

    void stop_watchdog() {
        if (!wd_started_) return;
        {
            std::lock_guard<std::mutex> lock(wd_mu_);
            wd_quit_ = true;
            wd_armed_ = false;
            wd_cv_.notify_one();
        }
        if (wd_thread_.joinable()) wd_thread_.join();
        wd_started_ = false;
    }

    uc_engine *handle_ = nullptr;
    std::vector<std::unique_ptr<Hook>> hooks_;

    bool wd_started_ = false;
    std::mutex wd_mu_;
    std::condition_variable wd_cv_;
    bool wd_quit_ = false;
    bool wd_armed_ = false;
    bool wd_fired_ = false;
    std::chrono::steady_clock::time_point wd_deadline_{};
    std::thread wd_thread_;
};

void HookContext::stop() const { engine_->stop(); }
void HookContext::mem_write(uint64_t address, ByteSpan data) const { engine_->mem_write(address, data); }
Bytes HookContext::mem_read(uint64_t address, size_t size) const { return engine_->mem_read(address, size); }
uint64_t HookContext::reg_read(int reg) const { return engine_->reg_read(reg); }
void HookContext::reg_write(int reg, uint64_t value) const { engine_->reg_write(reg, value); }

template <typename Target>
void write_zeros(Target &target, uint64_t address, uint64_t size) {
    static constexpr size_t kZeroChunk = 64u << 10;
    alignas(64) static uint8_t kZeros[kZeroChunk];
    while (size != 0) {
        size_t count = static_cast<size_t>(std::min<uint64_t>(size, kZeroChunk));
        target.mem_write(address, ByteSpan(kZeros, count));
        address += count;
        size -= count;
    }
}

// ----------------------------------------------------------------------------
// ARM64e PAC stripper & instruction compatibility fallback
// (from WindySha/iOSStore@9883225 machimage.cpp & arm64_compat.cpp)
// ----------------------------------------------------------------------------

uint32_t without_pointer_authentication(uint32_t instruction) {
    constexpr uint32_t kNop = 0xd503201fu;
    switch (instruction & 0xfffffc00u) {
        case 0xd71f0800u:
        case 0xd71f0c00u:
        case 0xd61f0800u:
        case 0xd61f0c00u:
            return 0xd61f0000u | (instruction & 0x3e0u);
        case 0xd73f0800u:
        case 0xd73f0c00u:
        case 0xd63f0800u:
        case 0xd63f0c00u:
            return 0xd63f0000u | (instruction & 0x3e0u);
        case 0xdac10000u:
        case 0xdac10400u:
        case 0xdac10800u:
        case 0xdac10c00u:
        case 0xdac11000u:
        case 0xdac11400u:
        case 0xdac11800u:
        case 0xdac11c00u:
            return kNop;
        default:
            break;
    }
    switch (instruction) {
        case 0xd65f0bffu:
        case 0xd65f0fffu:
            return 0xd65f03c0u;
        case 0xd503211fu:
        case 0xd503215fu:
        case 0xd503219fu:
        case 0xd50321dfu:
        case 0xd503233fu:
        case 0xd503237fu:
        case 0xd50323bfu:
        case 0xd50323ffu:
        case 0xd50320ffu:
            return kNop;
        default:
            break;
    }
    switch (instruction & 0xffffffe0u) {
        case 0xdac123e0u:
        case 0xdac127e0u:
        case 0xdac12be0u:
        case 0xdac12fe0u:
        case 0xdac133e0u:
        case 0xdac137e0u:
        case 0xdac13be0u:
        case 0xdac13fe0u:
        case 0xdac143e0u:
        case 0xdac147e0u:
            return kNop;
        default:
            return instruction;
    }
}

int general_register(uint32_t index) {
    if (index <= 28u) return kRegX0 + static_cast<int>(index);
    if (index == 29u) return kRegX29;
    if (index == 30u) return kRegX30;
    bail("invalid arm64 general register");
}

bool emulate_invalid_instruction(Arm64Engine &engine) {
    constexpr uint32_t kAtomicMask = 0xffe0fc00u;
    constexpr uint32_t kCasal32 = 0x88e0fc00u;
    constexpr uint32_t kCasal64 = 0xc8e0fc00u;
    constexpr uint32_t kSwpal32 = 0xb8e08000u;
    constexpr uint32_t kSwpal64 = 0xf8e08000u;
    constexpr uint32_t kEor3Mask = 0xffe08000u;
    constexpr uint32_t kEor3 = 0xce000000u;

    uint64_t pc = engine.reg_read(kRegPc);
    uint8_t data[4];
    try {
        engine.mem_read_into(pc, data, 4);
    } catch (...) {
        return false;
    }
    uint32_t insn = le32(data);
    enum class Kind { None, Eor3, Casal, Swpal };
    Kind kind = Kind::None;
    size_t width = 0;
    if ((insn & kEor3Mask) == kEor3) {
        kind = Kind::Eor3;
    } else {
        switch (insn & kAtomicMask) {
            case kCasal32:
                kind = Kind::Casal;
                width = 4;
                break;
            case kCasal64:
                kind = Kind::Casal;
                width = 8;
                break;
            case kSwpal32:
                kind = Kind::Swpal;
                width = 4;
                break;
            case kSwpal64:
                kind = Kind::Swpal;
                width = 8;
                break;
            default:
                return false;
        }
    }

    if (kind == Kind::Eor3) {
        int dst = static_cast<int>(insn & 31u);
        int first = static_cast<int>((insn >> 5) & 31u);
        int third = static_cast<int>((insn >> 10) & 31u);
        int second = static_cast<int>((insn >> 16) & 31u);
        auto a = engine.reg_read_128(kRegV0 + first);
        auto b = engine.reg_read_128(kRegV0 + second);
        auto c = engine.reg_read_128(kRegV0 + third);
        std::array<uint8_t, 16> res{};
        for (size_t i = 0; i < 16; ++i) res[i] = static_cast<uint8_t>(a[i] ^ b[i] ^ c[i]);
        engine.reg_write_128(kRegV0 + dst, res);
    } else {
        uint32_t source = (insn >> 16) & 31u;
        uint32_t base = (insn >> 5) & 31u;
        uint32_t destination = insn & 31u;
        uint64_t addr = (base == 31u) ? engine.reg_read(kRegSp) : engine.reg_read(general_register(base));
        uint8_t padded[8] = {};
        engine.mem_read_into(addr, padded, width);
        uint64_t old_val = le64(padded);
        uint64_t src_val = (source == 31u) ? 0ULL : engine.reg_read(general_register(source));
        if (width == 4) src_val = static_cast<uint32_t>(src_val);
        auto write_mem = [&](uint64_t val) {
            uint8_t enc[8];
            store_le64(enc, val);
            engine.mem_write(addr, ByteSpan(enc, width));
        };
        if (kind == Kind::Casal) {
            uint64_t new_val = (destination == 31u) ? 0ULL : engine.reg_read(general_register(destination));
            if (width == 4) new_val = static_cast<uint32_t>(new_val);
            if (old_val == src_val) write_mem(new_val);
            if (source != 31u) engine.reg_write(general_register(source), old_val);
        } else {
            write_mem(src_val);
            if (destination != 31u) engine.reg_write(general_register(destination), old_val);
        }
    }
    uint64_t next = 0;
    if (__builtin_add_overflow(pc, uint64_t(4), &next)) bail("arm64 instruction address overflow");
    engine.reg_write(kRegPc, next);
    return true;
}

// ----------------------------------------------------------------------------
// Mach-O arm64e loader & chained fixups
// (from WindySha/iOSStore@9883225 machfixups.cpp & machimage.cpp)
// ----------------------------------------------------------------------------

struct ChainedImport {
    std::string name;
    int64_t addend = 0;
};

struct ChainedFixup {
    uint64_t file_offset = 0;
    bool bind = false;
    uint64_t target = 0;
    uint32_t import_idx = 0;
    int64_t addend = 0;
};

struct ChainedFixups {
    std::vector<ChainedImport> imports;
    std::vector<ChainedFixup> fixups;
};

ByteSpan checked_range(ByteSpan bytes, size_t offset, size_t length) {
    size_t end = 0;
    if (__builtin_add_overflow(offset, length, &end) || end > bytes.size()) bail("chained range exceeds data");
    return bytes.subspan(offset, length);
}

ChainedFixups parse_chained_fixups(ByteSpan data, uint32_t payload_offset, uint32_t payload_size,
                                     uint64_t preferred_base = 0) {
    constexpr uint16_t kArm64e = 1;
    constexpr uint16_t kArm64eUserland = 7;
    constexpr uint16_t kArm64eUserland24 = 12;
    constexpr uint32_t kImportFormat = 1;
    constexpr uint32_t kImportAddendFormat = 2;
    constexpr uint16_t kStartNone = 0xffffu;
    constexpr uint16_t kStartMulti = 0x8000u;
    constexpr size_t kMaxImports = size_t(1) << 20;
    constexpr size_t kMaxSegments = 1024;

    ByteSpan payload = checked_range(data, payload_offset, payload_size);
    if (payload.size() < 28) bail("chained-fixups header is truncated");

    auto u16_at = [](ByteSpan b, size_t off) { return le16(checked_range(b, off, 2).data()); };
    auto u32_at = [](ByteSpan b, size_t off) { return le32(checked_range(b, off, 4).data()); };
    auto u64_at = [](ByteSpan b, size_t off) { return le64(checked_range(b, off, 8).data()); };

    uint32_t version = u32_at(payload, 0);
    size_t starts_offset = u32_at(payload, 4);
    size_t imports_offset = u32_at(payload, 8);
    size_t symbols_offset = u32_at(payload, 12);
    size_t imports_count = u32_at(payload, 16);
    uint32_t imports_format = u32_at(payload, 20);
    uint32_t symbols_format = u32_at(payload, 24);
    if (version != 0 || (imports_format != kImportFormat && imports_format != kImportAddendFormat) ||
        symbols_format != 0) {
        bail("unsupported chained-fixups metadata format");
    }
    if (imports_count > kMaxImports) bail("too many chained imports");

    ChainedFixups result;
    {
        size_t stride = (imports_format == kImportAddendFormat) ? 8u : 4u;
        size_t table_size = 0;
        if (__builtin_mul_overflow(imports_count, stride, &table_size)) bail("import table overflow");
        ByteSpan bytes = checked_range(payload, imports_offset, table_size);
        if (symbols_offset > payload.size()) bail("chained symbol pool exceeds payload");
        ByteSpan strings = payload.subspan(symbols_offset);
        result.imports.reserve(imports_count);
        for (size_t i = 0; i < imports_count; ++i) {
            const uint8_t *entry = bytes.data() + i * stride;
            uint32_t encoded = le32(entry);
            size_t name_off = encoded >> 9;
            if (name_off > strings.size()) bail("chained import name exceeds pool");
            const uint8_t *tail = strings.data() + name_off;
            size_t tail_size = strings.size() - name_off;
            const void *nul = std::memchr(tail, 0, tail_size);
            if (!nul) bail("unterminated chained import name");
            size_t end = static_cast<size_t>(static_cast<const uint8_t *>(nul) - tail);
            if (!valid_utf8(tail, end)) bail("invalid chained import name");
            ChainedImport imp;
            imp.name.assign(reinterpret_cast<const char *>(tail), end);
            imp.addend = (stride == 8u) ? static_cast<int64_t>(static_cast<int32_t>(le32(entry + 4))) : 0;
            result.imports.push_back(std::move(imp));
        }
    }

    auto walk_chain = [&](uint64_t seg_offset, size_t page_index, size_t page_size, size_t start,
                          uint16_t ptr_format) {
        if (start >= page_size) bail("chained pointer starts outside its page");
        uint64_t page_off = 0;
        uint64_t page_base = 0;
        if (__builtin_mul_overflow(static_cast<uint64_t>(page_index), static_cast<uint64_t>(page_size), &page_off) ||
            __builtin_add_overflow(seg_offset, page_off, &page_base)) {
            bail("chained page overflow");
        }
        const uint64_t ord_mask = (ptr_format == kArm64eUserland24) ? 0x00ffffffULL : 0x0000ffffULL;
        size_t offset = start;
        for (size_t step = 0; step <= page_size / 8; ++step) {
            size_t end = 0;
            if (__builtin_add_overflow(offset, size_t(8), &end) || end > page_size) {
                bail("chained pointer leaves its page");
            }
            uint64_t file_off = 0;
            if (__builtin_add_overflow(page_base, static_cast<uint64_t>(offset), &file_off) || file_off > SIZE_MAX) {
                bail("chained pointer offset overflow");
            }
            uint64_t raw = u64_at(data, static_cast<size_t>(file_off));
            bool bound = ((raw >> 62) & 1u) != 0;
            bool auth = ((raw >> 63) & 1u) != 0;
            ChainedFixup fx;
            fx.file_offset = file_off;
            if (bound) {
                size_t ord = static_cast<size_t>(raw & ord_mask);
                if (ord >= result.imports.size()) bail("chained import ordinal is invalid");
                int64_t ptr_addend = 0;
                if (!auth) {
                    int64_t enc = static_cast<int64_t>((raw >> 32) & 0x7ffffu);
                    ptr_addend = (enc & 0x40000) != 0 ? (enc | ~int64_t(0x7ffff)) : enc;
                }
                int64_t addend = 0;
                if (__builtin_add_overflow(result.imports[ord].addend, ptr_addend, &addend)) {
                    bail("chained import addend overflow");
                }
                fx.bind = true;
                fx.import_idx = static_cast<uint32_t>(ord);
                fx.addend = addend;
            } else {
                if (auth) {
                    fx.target = raw & 0xffffffffULL;
                } else {
                    uint64_t t = raw & ((uint64_t(1) << 43) - 1);
                    if (ptr_format == kArm64e && preferred_base != 0 && t >= preferred_base) {
                        t -= preferred_base;
                    }
                    fx.target = t;
                }
            }
            result.fixups.push_back(fx);
            size_t next = static_cast<size_t>((raw >> 51) & 0x7ffu);
            if (next == 0) return;
            if (__builtin_add_overflow(offset, next * 8, &offset)) bail("chained pointer step overflow");
        }
        bail("chained pointer loop exceeds page");
    };

    size_t seg_count = u32_at(payload, starts_offset);
    if (seg_count > kMaxSegments) bail("too many chained-fixups segments");
    size_t table_size = 0;
    if (__builtin_mul_overflow(seg_count, size_t(4), &table_size)) bail("segment table overflow");
    ByteSpan offsets = checked_range(payload, starts_offset + 4, table_size);
    for (size_t si = 0; si < seg_count; ++si) {
        size_t rel = le32(offsets.data() + si * 4);
        if (rel == 0) continue;
        size_t start = 0;
        if (__builtin_add_overflow(starts_offset, rel, &start)) bail("segment start overflow");
        size_t seg_size = u32_at(payload, start);
        ByteSpan seg = checked_range(payload, start, seg_size);
        if (seg.size() < 22) bail("chained-fixups segment is truncated");
        size_t page_size = u16_at(seg, 4);
        uint16_t ptr_format = u16_at(seg, 6);
        uint64_t seg_offset = u64_at(seg, 8);
        size_t page_count = u16_at(seg, 20);
        if ((ptr_format != kArm64eUserland24 && ptr_format != kArm64eUserland && ptr_format != kArm64e) ||
            page_size == 0) {
            bail("unsupported chained pointer format " + std::to_string(ptr_format));
        }
        ByteSpan starts = checked_range(seg, 22, page_count * 2);
        for (size_t pi = 0; pi < page_count; ++pi) {
            uint16_t page_start = le16(starts.data() + pi * 2);
            if (page_start == kStartNone) continue;
            if ((page_start & kStartMulti) != 0) {
                size_t extra_idx = static_cast<size_t>(page_start & ~kStartMulti);
                for (;;) {
                    size_t entry_off = 0;
                    if (__builtin_mul_overflow(extra_idx, size_t(2), &entry_off)) bail("chain start overflow");
                    uint16_t entry = u16_at(seg, 22 + entry_off);
                    walk_chain(seg_offset, pi, page_size, static_cast<size_t>(entry & ~kStartMulti), ptr_format);
                    ++extra_idx;
                    if ((entry & kStartMulti) != 0) break;
                    if (extra_idx > seg_size / 2) bail("unterminated chained page starts");
                }
            } else {
                walk_chain(seg_offset, pi, page_size, page_start, ptr_format);
            }
        }
    }
    return result;
}

struct MachSegment {
    std::string name;
    uint64_t address = 0;
    uint64_t size = 0;
    uint64_t file_offset = 0;
    uint64_t file_size = 0;
};

struct MemoryRegion {
    uint64_t address = 0;
    uint64_t size = 0;
};

using SymbolResolver = std::function<uint64_t(const std::string &name)>;

class MachImage {
 public:
    static MachImage open(std::string name, ByteSpan input) {
        constexpr uint32_t kArm64Cpu = 0x0100000cu;
        constexpr uint32_t kMach64Magic = 0xfeedfacfu;
        constexpr uint32_t kSegment64Command = 0x19u;
        constexpr uint32_t kChainedFixupsCommand = 0x80000034u;
        constexpr uint32_t kPureInstructions = 0x80000000u;
        constexpr uint32_t kSomeInstructions = 0x400u;

        MachImage img;
        img.name_ = std::move(name);
        ByteSpan data = select_arm64_slice(input);
        if (read_le_u32(data, 0) != kMach64Magic) bail("expected 64-bit Mach-O");
        if (read_le_u32(data, 4) != kArm64Cpu) bail("expected arm64 Mach-O");

        size_t cmd_count = read_le_u32(data, 16);
        size_t cmds_size = read_le_u32(data, 20);
        size_t cmds_end = 0;
        if (__builtin_add_overflow(size_t(32), cmds_size, &cmds_end) || cmds_end > data.size()) {
            bail("load commands exceed Mach-O image");
        }

        bool has_chained = false;
        uint32_t chained_off = 0;
        uint32_t chained_sz = 0;
        size_t cmd_off = 32;
        for (size_t i = 0; i < cmd_count; ++i) {
            uint32_t cmd = read_le_u32(data, cmd_off);
            size_t sz = read_le_u32(data, cmd_off + 4);
            size_t cmd_end = 0;
            if (sz < 8 || __builtin_add_overflow(cmd_off, sz, &cmd_end) || cmd_end > cmds_end) {
                bail("invalid Mach-O load command");
            }
            if (cmd == kSegment64Command) {
                if (sz < 72) bail("truncated LC_SEGMENT_64 command");
                MachSegment seg;
                seg.name = read_seg_name(data, cmd_off + 8);
                seg.address = read_le_u64(data, cmd_off + 24);
                seg.size = read_le_u64(data, cmd_off + 32);
                seg.file_offset = read_le_u64(data, cmd_off + 40);
                seg.file_size = read_le_u64(data, cmd_off + 48);
                size_t sect_count = read_le_u32(data, cmd_off + 64);
                size_t required = 0;
                if (__builtin_mul_overflow(sect_count, size_t(80), &required) ||
                    __builtin_add_overflow(required, size_t(72), &required) || required > sz) {
                    bail("segment section table exceeds load command");
                }
                for (size_t s = 0; s < sect_count; ++s) {
                    size_t start = cmd_off + 72 + s * 80;
                    uint64_t sect_addr = read_le_u64(data, start + 32);
                    uint64_t sect_size = read_le_u64(data, start + 40);
                    uint64_t sect_off = read_le_u32(data, start + 48);
                    uint32_t flags = read_le_u32(data, start + 64);
                    if ((flags & (kPureInstructions | kSomeInstructions)) != 0) {
                        uint64_t end = 0;
                        if (__builtin_add_overflow(sect_off, sect_size, &end) || sect_off > data.size() ||
                            end > data.size()) {
                            bail("instruction section exceeds image");
                        }
                        uint64_t addr_end = 0;
                        if (__builtin_add_overflow(sect_addr, sect_size, &addr_end)) {
                            bail("instruction address overflows");
                        }
                        img.code_sections_.push_back({sect_addr, sect_off, sect_size});
                    }
                }
                img.segments_.push_back(std::move(seg));
            } else if (cmd == kChainedFixupsCommand) {
                if (sz < 16) bail("truncated LC_DYLD_CHAINED_FIXUPS command");
                has_chained = true;
                chained_off = read_le_u32(data, cmd_off + 8);
                chained_sz = read_le_u32(data, cmd_off + 12);
            }
            cmd_off = cmd_end;
        }

        bool found_base = false;
        for (const auto &seg : img.segments_) {
            if (seg.name == "__TEXT") {
                img.base_ = seg.address;
                found_base = true;
                break;
            }
        }
        if (!found_base) {
            for (const auto &seg : img.segments_) {
                if (seg.name == "__PAGEZERO" || seg.size == 0) continue;
                if (!found_base || seg.address < img.base_) {
                    img.base_ = seg.address;
                    found_base = true;
                }
            }
        }
        validate_segments(data.size(), img.segments_);
        img.source_ = data;
        if (has_chained) {
            img.fixups_ = parse_chained_fixups(data, chained_off, chained_sz, img.base_);
        }
        return img;
    }

    uint64_t base() const { return base_; }

    uint64_t export_address(std::string_view symbol, uint64_t load_base) const {
        size_t cmd_count = read_le_u32(source_, 16);
        size_t cmds_size = read_le_u32(source_, 20);
        size_t cmds_end = 32 + cmds_size;
        size_t cursor = 32;
        bool found = false;
        size_t sym_off = 0, sym_count = 0, str_off = 0, str_size = 0;
        for (size_t i = 0; i < cmd_count; ++i) {
            uint32_t kind = read_le_u32(source_, cursor);
            size_t sz = read_le_u32(source_, cursor + 4);
            if (sz < 8 || cursor + sz > cmds_end) bail("invalid Mach-O load commands");
            if (kind == 2u) {
                if (sz < 24) bail("truncated LC_SYMTAB command");
                sym_off = read_le_u32(source_, cursor + 8);
                sym_count = read_le_u32(source_, cursor + 12);
                str_off = read_le_u32(source_, cursor + 16);
                str_size = read_le_u32(source_, cursor + 20);
                found = true;
            }
            cursor += sz;
        }
        if (!found) bail("Mach-O has no symbol table");
        if (sym_count > (size_t(4) << 20)) bail("Mach-O has too many symbols");
        size_t syms_bytes = 0, syms_end = 0, strs_end = 0;
        if (__builtin_mul_overflow(sym_count, size_t(16), &syms_bytes) ||
            __builtin_add_overflow(sym_off, syms_bytes, &syms_end) || syms_end > source_.size() ||
            __builtin_add_overflow(str_off, str_size, &strs_end) || strs_end > source_.size()) {
            bail("Mach-O symbol table exceeds image");
        }
        ByteSpan syms = source_.subspan(sym_off, syms_bytes);
        ByteSpan strs = source_.subspan(str_off, str_size);
        for (size_t i = 0; i < sym_count; ++i) {
            const uint8_t *entry = syms.data() + i * 16;
            size_t name_off = le32(entry);
            if (name_off >= strs.size()) continue;
            const uint8_t *tail = strs.data() + name_off;
            const void *nul = std::memchr(tail, 0, strs.size() - name_off);
            if (!nul) continue;
            size_t name_len = static_cast<size_t>(static_cast<const uint8_t *>(nul) - tail);
            if (!equal_ignore_ascii_case(tail, name_len, symbol)) continue;
            uint64_t addr = le64(entry + 8);
            if (addr < base_) bail("symbol precedes image base");
            uint64_t result = 0;
            if (__builtin_add_overflow(load_base, addr - base_, &result)) bail("export address overflow");
            return result;
        }
        bail("symbol not found in Mach-O: " + std::string(symbol));
    }

    void prepare_prelinked(const std::vector<std::pair<uint64_t, std::string>> &external,
                           const SymbolResolver &resolve) {
        if (prepared_) bail("Mach-O image is already prepared");
        std::unordered_map<uint64_t, uint64_t> replacements;
        replacements.reserve(external.size());
        for (const auto &kv : external) replacements[kv.first] = resolve(kv.second);

        std::vector<std::pair<uint64_t, uint64_t>> patches;
        Bytes buffer;
        for (const auto &seg : segments_) {
            if (seg.name == "__TEXT" || seg.name == "__LINKEDIT" || seg.file_size < 8) continue;
            uint64_t offset = seg.file_offset;
            if (seg.address % 8 != 0) offset += 8 - (seg.address % 8);
            const uint64_t end = seg.file_offset + seg.file_size;
            while (offset + 8 <= end) {
                uint64_t words = std::min<uint64_t>((end - offset) / 8, kLoadChunk / 8);
                buffer.resize(static_cast<size_t>(words * 8));
                read_prepared(offset, MutableByteSpan(buffer));
                for (uint64_t idx = 0; idx < words; ++idx) {
                    uint64_t current = le64(buffer.data() + idx * 8);
                    auto it = replacements.find(current);
                    if (it != replacements.end()) patches.emplace_back(offset + idx * 8, it->second);
                }
                offset += words * 8;
            }
        }
        std::stable_sort(patches.begin(), patches.end(),
                         [](const auto &a, const auto &b) { return a.first < b.first; });
        patches_ = std::move(patches);
        prepared_ = true;
        loaded_base_ = base_;
    }

    std::vector<MemoryRegion> mapped_regions() const {
        constexpr uint64_t kPageSize = 4096;
        constexpr uint64_t kMaxImageSpan = uint64_t(1) << 30;
        const uint64_t load_base = prepared_ ? loaded_base_ : base_;
        std::vector<std::pair<uint64_t, uint64_t>> ranges;
        for (const auto &seg : segments_) {
            if (seg.name == "__PAGEZERO" || seg.size == 0) continue;
            if (seg.address < base_) bail("segment precedes image base");
            uint64_t address = 0, end = 0, aligned_end = 0;
            if (__builtin_add_overflow(load_base, seg.address - base_, &address) ||
                __builtin_add_overflow(address, seg.size, &end) ||
                __builtin_add_overflow(end, kPageSize - 1, &aligned_end)) {
                bail("segment mapped range overflows");
            }
            aligned_end &= ~(kPageSize - 1);
            ranges.emplace_back(address & ~(kPageSize - 1), aligned_end);
        }
        if (ranges.empty()) bail("Mach-O has no loadable segments");
        std::sort(ranges.begin(), ranges.end());
        std::vector<std::pair<uint64_t, uint64_t>> merged;
        for (const auto &r : ranges) {
            if (!merged.empty() && r.first <= merged.back().second) {
                merged.back().second = std::max(merged.back().second, r.second);
            } else {
                merged.push_back(r);
            }
        }
        uint64_t total = 0;
        std::vector<MemoryRegion> regions;
        regions.reserve(merged.size());
        for (const auto &r : merged) {
            uint64_t sz = r.second - r.first;
            if (__builtin_add_overflow(total, sz, &total) || total > kMaxImageSpan) {
                bail("mapped Mach-O segments exceed maximum span");
            }
            regions.push_back({r.first, sz});
        }
        return regions;
    }

    // Copies the segment file bytes without re-mapping (the caller pre-mapped padded ranges).
    void load_segments_only(Arm64Engine &engine) const {
        if (!prepared_) bail("Mach-O image must be prepared before loading");
        Bytes buffer;
        for (const auto &seg : segments_) {
            if (seg.name == "__PAGEZERO" || seg.file_size == 0) continue;
            uint64_t address = 0;
            if (__builtin_add_overflow(loaded_base_, seg.address - base_, &address)) {
                bail("segment relocated address overflows");
            }
            buffer.resize(static_cast<size_t>(std::min<uint64_t>(seg.file_size, kLoadChunk)));
            for (uint64_t done = 0; done < seg.file_size;) {
                uint64_t count = std::min<uint64_t>(seg.file_size - done, kLoadChunk);
                MutableByteSpan chunk(buffer.data(), static_cast<size_t>(count));
                read_prepared(seg.file_offset + done, chunk);
                engine.mem_write(address + done, ByteSpan(chunk.data(), static_cast<size_t>(count)));
                done += count;
            }
        }
    }

    void load(Arm64Engine &engine) const {
        if (!prepared_) bail("Mach-O image must be prepared before loading");
        for (const auto &region : mapped_regions()) {
            engine.mem_map(region.address, static_cast<size_t>(region.size));
        }
        Bytes buffer;
        for (const auto &seg : segments_) {
            if (seg.name == "__PAGEZERO" || seg.file_size == 0) continue;
            uint64_t address = 0;
            if (__builtin_add_overflow(loaded_base_, seg.address - base_, &address)) {
                bail("segment relocated address overflows");
            }
            buffer.resize(static_cast<size_t>(std::min<uint64_t>(seg.file_size, kLoadChunk)));
            for (uint64_t done = 0; done < seg.file_size;) {
                uint64_t count = std::min<uint64_t>(seg.file_size - done, kLoadChunk);
                MutableByteSpan chunk(buffer.data(), static_cast<size_t>(count));
                read_prepared(seg.file_offset + done, chunk);
                engine.mem_write(address + done, ByteSpan(chunk.data(), chunk.size()));
                done += count;
            }
        }
    }

 private:
    static constexpr size_t kLoadChunk = size_t(4) << 20;

    struct CodeSection {
        uint64_t address;
        uint64_t offset;
        uint64_t size;
    };

    static uint32_t read_le_u32(ByteSpan data, uint64_t offset) {
        if (offset > data.size() || data.size() - offset < 4) bail("truncated Mach-O");
        return le32(data.data() + offset);
    }
    static uint64_t read_le_u64(ByteSpan data, uint64_t offset) {
        if (offset > data.size() || data.size() - offset < 8) bail("truncated Mach-O");
        return le64(data.data() + offset);
    }
    static uint32_t read_be_u32(ByteSpan data, uint64_t offset) {
        if (offset > data.size() || data.size() - offset < 4) bail("truncated Mach-O");
        return be32(data.data() + offset);
    }
    static uint32_t read_fat_u32(ByteSpan data, uint64_t offset, bool little) {
        return little ? read_le_u32(data, offset) : read_be_u32(data, offset);
    }
    static uint64_t read_fat_u64(ByteSpan data, uint64_t offset, bool little) {
        if (offset > data.size() || data.size() - offset < 8) bail("truncated fat Mach-O");
        return little ? le64(data.data() + offset) : be64(data.data() + offset);
    }
    static std::string read_seg_name(ByteSpan data, uint64_t offset) {
        if (offset > data.size() || data.size() - offset < 16) bail("truncated Mach-O name");
        const char *bytes = reinterpret_cast<const char *>(data.data() + offset);
        size_t end = 0;
        while (end < 16 && bytes[end] != 0) ++end;
        return std::string(bytes, end);
    }

    static ByteSpan select_arm64_slice(ByteSpan input) {
        constexpr uint32_t kArm64Cpu = 0x0100000cu;
        constexpr uint32_t kArm64eSubtype = 2u;
        uint32_t magic = read_be_u32(input, 0);
        size_t arch_size = 0;
        bool is_64 = false;
        bool little = false;
        switch (magic) {
            case 0xcafebabeu:
                arch_size = 20;
                is_64 = false;
                little = false;
                break;
            case 0xcafebabfu:
                arch_size = 32;
                is_64 = true;
                little = false;
                break;
            case 0xbebafecau:
                arch_size = 20;
                is_64 = false;
                little = true;
                break;
            case 0xbfbafecau:
                arch_size = 32;
                is_64 = true;
                little = true;
                break;
            default:
                return input;
        }
        size_t count = read_fat_u32(input, 4, little);
        size_t table_bytes = 0, table_end = 0;
        if (__builtin_mul_overflow(count, arch_size, &table_bytes) ||
            __builtin_add_overflow(size_t(8), table_bytes, &table_end) || table_end > input.size()) {
            bail("fat Mach-O table exceeds input");
        }
        std::optional<ByteSpan> fallback_arm64;
        for (size_t idx = 0; idx < count; ++idx) {
            size_t offset = 8 + idx * arch_size;
            uint32_t cpu = read_fat_u32(input, offset, little);
            uint32_t subtype = read_fat_u32(input, offset + 4, little);
            if (cpu != kArm64Cpu) continue;
            uint64_t start = is_64 ? read_fat_u64(input, offset + 8, little) : read_fat_u32(input, offset + 8, little);
            uint64_t size = is_64 ? read_fat_u64(input, offset + 16, little) : read_fat_u32(input, offset + 12, little);
            uint64_t end = 0;
            if (__builtin_add_overflow(start, size, &end) || end > input.size()) {
                bail("arm64 slice exceeds input size");
            }
            ByteSpan slice = input.subspan(static_cast<size_t>(start), static_cast<size_t>(size));
            if ((subtype & 0x00ffffffu) == kArm64eSubtype) return slice;
            if (!fallback_arm64) fallback_arm64 = slice;
        }
        if (fallback_arm64) return *fallback_arm64;
        bail("universal binary has no arm64/arm64e slice");
    }

    static void validate_segments(size_t data_len, const std::vector<MachSegment> &segments) {
        for (const auto &seg : segments) {
            if (seg.file_size > seg.size) bail("Mach-O segment file_size exceeds vmsize");
            uint64_t end = 0;
            if (__builtin_add_overflow(seg.address, seg.size, &end)) bail("Mach-O segment address overflows");
            if (__builtin_add_overflow(seg.file_offset, seg.file_size, &end) || end > data_len) {
                bail("Mach-O segment data exceeds image");
            }
        }
    }

    static bool equal_ignore_ascii_case(const uint8_t *a, size_t size, std::string_view b) {
        if (size != b.size()) return false;
        for (size_t i = 0; i < size; ++i) {
            uint8_t x = a[i];
            uint8_t y = static_cast<uint8_t>(b[i]);
            if (x >= 'A' && x <= 'Z') x = static_cast<uint8_t>(x + 32);
            if (y >= 'A' && y <= 'Z') y = static_cast<uint8_t>(y + 32);
            if (x != y) return false;
        }
        return true;
    }

    void apply_instruction_rewrite(uint64_t offset, MutableByteSpan out) const {
        const uint64_t limit = offset + out.size();
        for (const auto &sect : code_sections_) {
            const uint64_t words = sect.size / 4;
            if (words == 0 || limit <= sect.offset) continue;
            uint64_t first = (offset > sect.offset) ? (offset - sect.offset) / 4 : 0;
            uint64_t last = (limit - sect.offset + 3) / 4;
            if (last > words) last = words;
            for (uint64_t k = first; k < last; ++k) {
                const uint64_t word_off = sect.offset + 4 * k;
                const uint32_t original = le32(source_.data() + word_off);
                const uint32_t prepared = without_pointer_authentication(original);
                if (prepared == original) continue;
                if (word_off >= offset && word_off + 4 <= limit) {
                    store_le32(out.data() + (word_off - offset), prepared);
                    continue;
                }
                uint8_t bytes[4];
                store_le32(bytes, prepared);
                for (uint64_t b = 0; b < 4; ++b) {
                    uint64_t pos = word_off + b;
                    if (pos >= offset && pos < limit) out[static_cast<size_t>(pos - offset)] = bytes[b];
                }
            }
        }
    }

    void apply_patches(uint64_t offset, MutableByteSpan out) const {
        if (patches_.empty()) return;
        const uint64_t limit = offset + out.size();
        const uint64_t from = (offset >= 7) ? (offset - 7) : 0;
        auto it = std::lower_bound(patches_.begin(), patches_.end(), from,
                                   [](const auto &patch, uint64_t v) { return patch.first < v; });
        for (; it != patches_.end() && it->first < limit; ++it) {
            const uint64_t patch_off = it->first;
            if (patch_off + 8 <= offset) continue;
            if (patch_off >= offset && patch_off + 8 <= limit) {
                store_le64(out.data() + (patch_off - offset), it->second);
                continue;
            }
            uint8_t bytes[8];
            store_le64(bytes, it->second);
            for (uint64_t b = 0; b < 8; ++b) {
                uint64_t pos = patch_off + b;
                if (pos >= offset && pos < limit) out[static_cast<size_t>(pos - offset)] = bytes[b];
            }
        }
    }

    void read_prepared(uint64_t offset, MutableByteSpan out) const {
        if (offset > source_.size() || source_.size() - offset < out.size()) {
            bail("prepared image range exceeds image");
        }
        if (!out.empty()) std::memcpy(out.data(), source_.data() + offset, out.size());
        apply_instruction_rewrite(offset, out);
        apply_patches(offset, out);
    }

    std::string name_;
    ByteSpan source_;
    uint64_t base_ = 0;
    std::vector<MachSegment> segments_;
    std::vector<CodeSection> code_sections_;
    ChainedFixups fixups_;
    std::vector<std::pair<uint64_t, uint64_t>> patches_;
    bool prepared_ = false;
    uint64_t loaded_base_ = 0;

 public:
    // Binds every chained-fixup import to `resolve(name)` and rewrites every rebase to its
    // slid vmaddr, so a standalone image can run outside dyld. Used by the fairplayd
    // Unicorn boot (oneios_fairplay_uc_boot).
    void apply_chained(Arm64Engine &engine, const SymbolResolver &resolve) {
        const int64_t delta = static_cast<int64_t>(loaded_base_) - static_cast<int64_t>(base_);
        std::vector<uint8_t> slot(8);
        for (const auto &fx : fixups_.fixups) {
            bool found = false;
            uint64_t vmaddr = 0;
            for (const auto &seg : segments_) {
                if (fx.file_offset >= seg.file_offset && fx.file_offset < seg.file_offset + seg.file_size) {
                    vmaddr = seg.address + (fx.file_offset - seg.file_offset);
                    found = true;
                    break;
                }
            }
            if (!found) bail("chained fixup outside every segment");
            uint64_t value = 0;
            if (fx.bind) {
                value = resolve(fixups_.imports.at(fx.import_idx).name);
            } else {
                // USERLAND24 rebases pack a vm offset from the image header; slide it too.
                value = loaded_base_ + fx.target;
                if (getenv("ONEIOS_FP_UC_DEBUG") && fx.target > (1ULL << 32)) {
                    std::fprintf(stderr, "huge rebase target %llx at file %llx\n",
                                 static_cast<unsigned long long>(fx.target),
                                 static_cast<unsigned long long>(fx.file_offset));
                }
            }
            uint64_t target = static_cast<uint64_t>(static_cast<int64_t>(value) + fx.addend);
            store_le64(slot.data(), target);
            engine.mem_write(vmaddr + static_cast<uint64_t>(delta), ByteSpan(slot.data(), slot.size()));
        }
    }

    size_t fixup_import_count() const { return fixups_.imports.size(); }

    std::string fixup_import_name(size_t index) const { return fixups_.imports.at(index).name; }


    uint64_t load_base() const { return loaded_base_; }

    // Prepares the image to load at `slide_to` (away from GuestMachine's fixed mappings);
    // apply_chained then rebases both binds' targets and the reloc targets by the same delta.
    void prepare_at(uint64_t slide_to) {
        if (prepared_) bail("Mach-O image is already prepared");
        prepared_ = true;
        loaded_base_ = slide_to;
    }

    bool contains_address(uint64_t address) const {
        for (const auto &seg : segments_) {
            if (seg.name == "__PAGEZERO" || seg.size == 0) continue;
            if (address >= seg.address && (address - seg.address) < seg.size) return true;
        }
        return false;
    }

    // Relocate DYLD_CHAINED_PTR_64_KERNEL_CACHE pointers embedded in a standalone kext
    // extracted from an MH_FILESET kernel collection (mirrors machimage/image.go).
    void relocate_kernel_cache_pointers(Arm64Engine &engine, uint64_t kernel_base, const SymbolResolver &resolve) {
        if (!prepared_) bail("Mach-O image must be prepared before kernel-cache relocation");
        std::unordered_map<uint64_t, std::string> external_symbols;
        {
            size_t cmd_count = read_le_u32(source_, 16);
            size_t cmds_size = read_le_u32(source_, 20);
            size_t cmds_end = 32 + cmds_size;
            size_t cursor = 32;
            size_t sym_off = 0, sym_count = 0, str_off = 0, str_size = 0;
            bool has_symtab = false;
            for (size_t i = 0; i < cmd_count; ++i) {
                uint32_t kind = read_le_u32(source_, cursor);
                size_t sz = read_le_u32(source_, cursor + 4);
                if (sz < 8 || cursor + sz > cmds_end) bail("invalid Mach-O load commands");
                if (kind == 2u) {
                    if (sz < 24) bail("truncated LC_SYMTAB command");
                    sym_off = read_le_u32(source_, cursor + 8);
                    sym_count = read_le_u32(source_, cursor + 12);
                    str_off = read_le_u32(source_, cursor + 16);
                    str_size = read_le_u32(source_, cursor + 20);
                    has_symtab = true;
                }
                cursor += sz;
            }
            if (has_symtab && sym_count > 0) {
                if (sym_count > (size_t(4) << 20)) bail("Mach-O has too many symbols");
                size_t syms_bytes = 0, syms_end = 0, strs_end = 0;
                if (__builtin_mul_overflow(sym_count, size_t(16), &syms_bytes) ||
                    __builtin_add_overflow(sym_off, syms_bytes, &syms_end) || syms_end > source_.size() ||
                    __builtin_add_overflow(str_off, str_size, &strs_end) || strs_end > source_.size()) {
                    bail("Mach-O symbol table exceeds image");
                }
                ByteSpan syms = source_.subspan(sym_off, syms_bytes);
                ByteSpan strs = source_.subspan(str_off, str_size);
                for (size_t i = 0; i < sym_count; ++i) {
                    const uint8_t *entry = syms.data() + i * 16;
                    uint64_t val = le64(entry + 8);
                    if (val == 0 || contains_address(val)) continue;
                    size_t name_off = le32(entry);
                    if (name_off >= strs.size()) continue;
                    const uint8_t *tail = strs.data() + name_off;
                    const void *nul = std::memchr(tail, 0, strs.size() - name_off);
                    if (!nul) continue;
                    size_t name_len = static_cast<size_t>(static_cast<const uint8_t *>(nul) - tail);
                    if (name_len == 0) continue;
                    external_symbols[val] = std::string(reinterpret_cast<const char *>(tail), name_len);
                }
            }
        }

        for (const auto &seg : segments_) {
            if (seg.name == "__TEXT" || seg.name == "__TEXT_EXEC" || seg.name == "__LINKEDIT" ||
                seg.name == "__PAGEZERO" || seg.file_size < 8) {
                continue;
            }
            uint64_t seg_vm = 0;
            if (seg.address < base_ || __builtin_add_overflow(loaded_base_, seg.address - base_, &seg_vm)) {
                bail("kernel-cache segment address overflows");
            }
            Bytes buf = engine.mem_read(seg_vm, static_cast<size_t>(seg.file_size));
            uint64_t rel_start = (seg.address % 4 != 0) ? (4 - (seg.address % 4)) : 0;
            bool dirty = false;
            for (uint64_t rel = rel_start; rel + 8 <= seg.file_size; rel += 4) {
                uint64_t raw = le64(buf.data() + rel);
                uint64_t target = raw & 0x3fffffffULL;
                uint64_t cache_level = (raw >> 30) & 3ULL;
                if (cache_level != 0 || target == 0) continue;
                uint64_t original = 0;
                if (__builtin_add_overflow(kernel_base, target, &original)) continue;
                uint64_t relocated = 0;
                if (contains_address(original)) {
                    if (__builtin_add_overflow(loaded_base_, original - base_, &relocated)) {
                        bail("kernel-cache internal pointer overflow");
                    }
                } else {
                    auto it = external_symbols.find(original);
                    if (it == external_symbols.end()) continue;
                    relocated = resolve(it->second);
                }
                store_le64(buf.data() + rel, relocated);
                dirty = true;
            }
            if (dirty) engine.mem_write(seg_vm, buf);
        }
    }
};

// ----------------------------------------------------------------------------
// GuestMachine (from WindySha/iOSStore@9883225 sap_machine.cpp)
// ----------------------------------------------------------------------------

constexpr uint64_t kReturnAddress = 0x0000000100000000ULL;
constexpr uint64_t kScratchBase = 0x0000300000000000ULL;
constexpr uint64_t kScratchSize = 32ULL << 20;
constexpr uint64_t kHeapBase = 0x0000400000000000ULL;
constexpr uint64_t kHeapSize = 64ULL << 20;
constexpr uint64_t kStackBase = 0x0000500000000000ULL;
constexpr uint64_t kStackSize = 8ULL << 20;
constexpr uint64_t kStackEnd = kStackBase + kStackSize;
constexpr std::chrono::milliseconds kGuestTimeout{60000};

class GuestMachine {
 public:
    GuestMachine() {
        engine_ = Arm64Engine::create();
        engine_->mem_map(kReturnAddress, 4096);
        engine_->mem_map(kScratchBase, static_cast<size_t>(kScratchSize));
        engine_->mem_map(kHeapBase, static_cast<size_t>(kHeapSize));
        engine_->mem_map(kStackBase, static_cast<size_t>(kStackSize));
        const uint8_t brk[4] = {0x00, 0x00, 0x20, 0xd4};  // brk #0
        engine_->mem_write(kReturnAddress, ByteSpan(brk, 4));
    }

    Arm64Engine &engine() { return *engine_; }

    void begin_call() { clear_scratch(); }

    uint64_t scratch(ByteSpan data, uint64_t size) {
        uint64_t reserved = 0;
        if (__builtin_add_overflow(std::max<uint64_t>(size, 1), uint64_t(15), &reserved)) {
            bail("NAC guest scratch size overflows");
        }
        reserved &= ~uint64_t(15);
        if (scratch_cursor_ > kScratchSize || reserved > kScratchSize - scratch_cursor_) {
            bail("NAC guest scratch space exhausted");
        }
        if (data.size() > size) bail("scratch data exceeds reservation");
        uint64_t address = kScratchBase + scratch_cursor_;
        scratch_cursor_ += reserved;
        if (data.empty() && size != 0) {
            write_zeros(*engine_, address, size);
        } else if (!data.empty()) {
            engine_->mem_write(address, data);
        }
        return address;
    }

    void clear_scratch() {
        if (scratch_cursor_ != 0) write_zeros(*engine_, kScratchBase, scratch_cursor_);
        scratch_cursor_ = 0;
    }

    uint64_t invoke(uint64_t function, std::initializer_list<uint64_t> args) {
        if (function == 0) bail("NAC guest entry point is unavailable");
        const uint64_t *argv = args.begin();
        const size_t argc = args.size();
        for (int i = 0; i < 8; ++i) {
            uint64_t val = (static_cast<size_t>(i) < argc) ? argv[i] : 0ULL;
            engine_->reg_write(kRegX0 + i, val);
        }
        size_t extra = (argc > 8) ? (argc - 8) : 0;
        size_t extra_bytes = extra * 8;
        if (extra_bytes > kStackSize) bail("NAC guest stack arguments exceed stack");
        uint64_t sp = (kStackEnd - extra_bytes) & ~uint64_t(15);
        for (size_t i = 8; i < argc; ++i) {
            uint8_t b[8];
            store_le64(b, argv[i]);
            engine_->mem_write(sp + (i - 8) * 8, ByteSpan(b, 8));
        }
        engine_->reg_write(kRegSp, sp);
        engine_->reg_write(kRegX30, kReturnAddress);

        uint64_t next = function;
        for (;;) {
            std::exception_ptr err;
            try {
                engine_->start_bounded(next, kReturnAddress, kGuestTimeout);
                break;
            } catch (...) {
                err = std::current_exception();
            }
            if (emulate_invalid_instruction(*engine_)) {
                next = engine_->reg_read(kRegPc);
                continue;
            }
            std::rethrow_exception(err);
        }
        uint64_t pc = engine_->reg_read(kRegPc);
        if (pc != kReturnAddress) bail("NAC guest stopped unexpectedly at pc=" + hex_u64(pc));
        return engine_->reg_read(kRegX0);
    }

    uint64_t read_u64(uint64_t address) {
        uint8_t b[8];
        engine_->mem_read_into(address, b, 8);
        return le64(b);
    }

    uint32_t read_u32(uint64_t address) {
        uint8_t b[4];
        engine_->mem_read_into(address, b, 4);
        return le32(b);
    }

 private:
    std::unique_ptr<Arm64Engine> engine_;
    uint64_t scratch_cursor_ = 0;
};

// ----------------------------------------------------------------------------
// SapShims (from WindySha/iOSStore@9883225 sap_shims.cpp)
// ----------------------------------------------------------------------------

constexpr uint64_t kShimBase = 0x00007ff880000000ULL;
constexpr uint64_t kShimCodeSize = 0x80000ULL;
constexpr uint64_t kShimSize = 0x100000ULL;

class SapShims {
 public:
    SapShims() : state_(std::make_shared<State>()) {
        static constexpr const char *kZeroAliases[] = {
            "_CFBundleGetMainBundle",
            "_CFDataGetBytePtr",
            "_CFDataGetLength",
            "_CFStringGetLength",
            "_CFStringGetMaximumSizeForEncoding",
            "_CFUUIDCreateString",
            "_IORegistryEntryFromPath",
            "_IORegistryEntrySearchCFProperty",
            "_IOServiceMatching",
            "_getenv",
            "_pthread_self",
            "_CFRelease",
            "_IOObjectRelease",
            "_close",
            "_close$UNIX2003",
            "_pthread_mutex_lock",
            "_pthread_mutex_unlock",
            "_pthread_rwlock_init",
            "_pthread_rwlock_init$UNIX2003",
            "_pthread_rwlock_unlock",
            "_pthread_rwlock_unlock$UNIX2003",
            "_pthread_rwlock_wrlock",
            "_pthread_rwlock_wrlock$UNIX2003",
        };
        static constexpr const char *kFakeAliases[] = {
            "_CFDictionaryGetValue",
            "_DADiskCopyDescription",
            "_DADiskCreateFromBSDName",
            "_DASessionCreate",
            "_IORegistryEntryCreateCFProperty",
        };
        static constexpr const char *kMinusOneAliases[] = {
            "_fcntl", "_fcntl$UNIX2003", "_lstat$INODE64", "_statfs", "_statfs$INODE64", "_sysctl",
        };
        static constexpr const char *kUnchangedAliases[] = {"___chkstk_darwin", "____chkstk_darwin"};

        State &st = *state_;
        for (const char *n : kZeroAliases) st.function(n, Handler::Return, 0);
        for (const char *n : kFakeAliases) st.function(n, Handler::Return, UINT64_MAX);
        for (const char *n : kMinusOneAliases) st.function(n, Handler::Return, UINT64_MAX);
        st.function("_IOServiceGetMatchingService", Handler::Return, UINT32_MAX);
        for (const char *n : kUnchangedAliases) st.function(n, Handler::Unchanged);
        st.function("_pthread_once", Handler::PthreadOnce);
        st.function("_dispatch_once", Handler::DispatchOnce);
        st.function("callback.complete", Handler::CallbackComplete);
        st.function("_malloc", Handler::Malloc);
        st.function("_malloc_good_size", Handler::MallocGoodSize);
        st.function("_malloc_size", Handler::MallocSize);
        st.function("_calloc", Handler::Calloc);
        st.function("_realloc", Handler::Realloc);
        st.function("_reallocf", Handler::Realloc);
        st.function("_free", Handler::Free);
        st.function("_arc4random", Handler::Arc4random);
        st.function("___error", Handler::ErrorPointer);
        st.function("_gettimeofday", Handler::Gettimeofday);
        st.function("_sysctlbyname", Handler::Sysctlbyname);
        st.function("_sysconf", Handler::Sysconf);
        st.function("_mmap", Handler::Mmap);
        st.function("_munmap", Handler::Munmap);
        st.function("_vm_allocate", Handler::VmAllocate);
        st.function("_vm_deallocate", Handler::VmDeallocate);
        st.function("_basename", Handler::Basename);
        st.function("_bootstrap_look_up", Handler::BootstrapLookUp);
        st.function("_abort", Handler::Abort);
        st.function("___stack_chk_fail", Handler::Abort);
        st.function("dyld_stub_binder", Handler::Abort);

        const uint8_t zeros[8] = {};
        st.add_data("guest.errno", ByteSpan(zeros, 8));
        const uint8_t guard[8] = {0xa5, 0x71, 0x3c, 0xd9, 0x86, 0x42, 0xef, 0x10};
        st.add_data("___stack_chk_guard", ByteSpan(guard, 8));
        for (const char *n :
             {"_kCFAllocatorDefault", "_kCFAllocatorNull", "_kDADiskDescriptionVolumeUUIDKey", "_kIOMasterPortDefault"}) {
            st.add_data(n, ByteSpan(zeros, 8));
        }
    }

    void install(Arm64Engine &engine) {
        if (installed_) bail("SAP guest services are already installed");
        engine.mem_map(kShimBase, static_cast<size_t>(kShimSize));
        Bytes code(static_cast<size_t>(kShimCodeSize), 0);
        for (size_t slot = 0; slot < code.size(); slot += kSlotSize) store_le32(code.data() + slot, 0xd65f03c0u);  // RET
        engine.mem_write(kShimBase, code);
        for (const auto &kv : state_->data) {
            engine.mem_write(kv.first, kv.second);
        }
        std::shared_ptr<State> st = state_;
        engine.add_code_hook(kShimBase, kShimBase + kShimCodeSize - 1,
                             [st](const HookContext &ctx, uint64_t address, uint32_t) {
                                 std::string failure;
                                 try {
                                     dispatch(ctx, *st, address);
                                     return;
                                 } catch (const std::exception &e) {
                                     failure = e.what();
                                 } catch (...) {
                                     failure = "unknown guest service failure";
                                 }
                                 if (!st->fault) st->fault = std::move(failure);
                                 try {
                                     ctx.stop();
                                 } catch (...) {
                                 }
                             });
        installed_ = true;
    }

    uint64_t resolve(const std::string &name) { return state_->function(name, Handler::Unsupported); }

    std::optional<std::string> take_fault() {
        std::optional<std::string> f = std::move(state_->fault);
        state_->fault.reset();
        return f;
    }

 private:
    static constexpr uint64_t kSlotSize = 16;
    static constexpr uint64_t kMaxTransfer = 64ULL << 20;
    static constexpr uint64_t kOnceDone = 0x4f4e4345ULL;

    enum class Handler {
        Return,
        Unchanged,
        PthreadOnce,
        DispatchOnce,
        CallbackComplete,
        Malloc,
        MallocGoodSize,
        MallocSize,
        Calloc,
        Realloc,
        Free,
        Arc4random,
        ErrorPointer,
        Abort,
        Gettimeofday,
        Sysctlbyname,
        Sysconf,
        Mmap,
        Munmap,
        VmAllocate,
        VmDeallocate,
        Basename,
        BootstrapLookUp,
        Unsupported,
    };

    struct Allocation {
        uint64_t size;
        uint64_t reserved;
    };
    struct FreeBlock {
        uint64_t address;
        uint64_t size;
    };
    struct Entry {
        std::string name;
        Handler handler;
        uint64_t value;
    };

    struct State {
        std::unordered_map<std::string, uint64_t> symbols;
        std::vector<Entry> entries;
        std::vector<std::pair<uint64_t, Bytes>> data;
        uint64_t code_cursor = kShimBase;
        uint64_t data_cursor = kShimBase + kShimCodeSize;
        std::optional<std::string> fault;
        std::vector<uint64_t> callback_returns;
        uint64_t heap_cursor = 0;
        std::unordered_map<uint64_t, Allocation> allocations;
        std::vector<FreeBlock> free_blocks;

        uint64_t function(const std::string &name, Handler handler, uint64_t value = 0) {
            if (auto it = symbols.find(name); it != symbols.end()) return it->second;
            uint64_t end = 0;
            if (__builtin_add_overflow(code_cursor, kSlotSize, &end) || end > kShimBase + kShimCodeSize) {
                bail("guest service code area is full");
            }
            uint64_t address = code_cursor;
            code_cursor = end;
            symbols.emplace(name, address);
            entries.push_back(Entry{name, handler, value});
            return address;
        }

        uint64_t add_data(const std::string &name, ByteSpan bytes) {
            if (auto it = symbols.find(name); it != symbols.end()) return it->second;
            uint64_t address = (data_cursor + 7) & ~uint64_t(7);
            uint64_t end = 0;
            if (__builtin_add_overflow(address, static_cast<uint64_t>(std::max<size_t>(bytes.size(), 8)), &end) ||
                end > kShimBase + kShimSize) {
                bail("guest service data area is full");
            }
            data_cursor = end;
            symbols.emplace(name, address);
            data.emplace_back(address, Bytes(bytes.begin(), bytes.end()));
            return address;
        }

        const Entry *entry(uint64_t address) const {
            if (address < kShimBase) return nullptr;
            uint64_t rel = address - kShimBase;
            if (rel % kSlotSize != 0) return nullptr;
            uint64_t idx = rel / kSlotSize;
            return (idx < entries.size()) ? &entries[static_cast<size_t>(idx)] : nullptr;
        }

        uint64_t allocate(uint64_t size) {
            if (size > kMaxTransfer) bail("guest allocation exceeds transfer limit");
            uint64_t reserved = (std::max<uint64_t>(size, 1) + 15) & ~uint64_t(15);
            for (size_t i = 0; i < free_blocks.size(); ++i) {
                FreeBlock &blk = free_blocks[i];
                if (blk.size < reserved) continue;
                uint64_t addr = blk.address;
                blk.address += reserved;
                blk.size -= reserved;
                if (blk.size == 0) free_blocks.erase(free_blocks.begin() + static_cast<std::ptrdiff_t>(i));
                allocations[addr] = Allocation{size, reserved};
                return addr;
            }
            if (reserved > (kHeapSize > heap_cursor ? kHeapSize - heap_cursor : 0)) bail("guest heap exhausted");
            uint64_t addr = kHeapBase + heap_cursor;
            heap_cursor += reserved;
            allocations[addr] = Allocation{size, reserved};
            return addr;
        }

        uint64_t allocate_aligned(uint64_t size, uint64_t alignment) {
            if (size > kMaxTransfer) bail("guest allocation exceeds transfer limit");
            uint64_t reserved = (std::max<uint64_t>(size, 1) + (alignment - 1)) & ~(alignment - 1);
            uint64_t cursor = (heap_cursor + (alignment - 1)) & ~(alignment - 1);
            if (cursor > kHeapSize || reserved > kHeapSize - cursor) bail("guest heap exhausted");
            uint64_t addr = kHeapBase + cursor;
            heap_cursor = cursor + reserved;
            allocations[addr] = Allocation{size, reserved};
            return addr;
        }

        void release(const HookContext &ctx, uint64_t address) {
            auto found = allocations.find(address);
            if (found == allocations.end()) bail("free unknown pointer " + hex_u64(address));
            Allocation alloc = found->second;
            write_zeros(ctx, address, alloc.reserved);
            allocations.erase(found);
            free_blocks.push_back(FreeBlock{address, alloc.reserved});
            std::sort(free_blocks.begin(), free_blocks.end(),
                      [](const FreeBlock &a, const FreeBlock &b) { return a.address < b.address; });
            std::vector<FreeBlock> merged;
            merged.reserve(free_blocks.size());
            for (const FreeBlock &blk : free_blocks) {
                if (!merged.empty() && merged.back().address + merged.back().size == blk.address) {
                    merged.back().size += blk.size;
                } else {
                    merged.push_back(blk);
                }
            }
            while (!merged.empty()) {
                const FreeBlock &last = merged.back();
                if (last.address + last.size != kHeapBase + heap_cursor) break;
                heap_cursor -= last.size;
                merged.pop_back();
            }
            free_blocks = std::move(merged);
        }
    };

    static uint64_t ctx_read_u64(const HookContext &ctx, uint64_t addr) {
        Bytes b = ctx.mem_read(addr, 8);
        return le64(b.data());
    }

    static void ctx_write_u64(const HookContext &ctx, uint64_t addr, uint64_t val) {
        uint8_t b[8];
        store_le64(b, val);
        ctx.mem_write(addr, ByteSpan(b, 8));
    }

    static std::string ctx_read_cstr(const HookContext &ctx, uint64_t addr) {
        constexpr uint64_t kLimit = 4096;
        std::string out;
        uint64_t off = 0;
        while (off < kLimit) {
            uint64_t pos = 0;
            if (__builtin_add_overflow(addr, off, &pos)) bail("guest string address overflows");
            uint64_t page_left = 4096 - (pos & 4095);
            uint64_t count = std::min(page_left, kLimit - off);
            Bytes chunk = ctx.mem_read(pos, static_cast<size_t>(count));
            for (uint8_t c : chunk) {
                if (c == 0) return out;
                out.push_back(static_cast<char>(c));
            }
            off += count;
        }
        bail("guest string exceeds 4096 bytes");
    }

    static void invoke_callback(const HookContext &ctx, State &st, uint64_t initializer) {
        uint64_t ret = ctx.reg_read(kRegX30);
        uint64_t completion = st.symbols.at("callback.complete");
        st.callback_returns.push_back(ret);
        ctx.reg_write(kRegX30, completion);
        ctx.reg_write(kRegPc, initializer);
    }

    static void dispatch(const HookContext &ctx, State &st, uint64_t address) {
        const Entry *entry = st.entry(address);
        if (!entry) bail("guest entered unknown service address " + hex_u64(address));
        const Handler handler = entry->handler;
        const uint64_t value = entry->value;
        const std::string name = entry->name;
        switch (handler) {
            case Handler::Return:
                ctx.reg_write(kRegX0, value);
                return;
            case Handler::Unchanged:
                return;
            case Handler::PthreadOnce: {
                uint64_t control = ctx.reg_read(kRegX0);
                uint64_t init_fn = ctx.reg_read(kRegX0 + 1);
                uint64_t cur = ctx_read_u64(ctx, control);
                if (cur == 0 || cur == kOnceDone) {
                    ctx.reg_write(kRegX0, 0);
                    return;
                }
                ctx_write_u64(ctx, control, kOnceDone);
                invoke_callback(ctx, st, init_fn);
                return;
            }
            case Handler::DispatchOnce: {
                uint64_t pred = ctx.reg_read(kRegX0);
                uint64_t block = ctx.reg_read(kRegX0 + 1);
                if (ctx_read_u64(ctx, pred) == UINT64_MAX) {
                    ctx.reg_write(kRegX0, 0);
                    return;
                }
                ctx_write_u64(ctx, pred, UINT64_MAX);
                uint64_t field = 0;
                if (__builtin_add_overflow(block, uint64_t(16), &field)) bail("dispatch block overflows");
                uint64_t init_fn = ctx_read_u64(ctx, field);
                ctx.reg_write(kRegX0, block);
                invoke_callback(ctx, st, init_fn);
                return;
            }
            case Handler::CallbackComplete: {
                if (st.callback_returns.empty()) bail("guest callback has no return address");
                uint64_t ret = st.callback_returns.back();
                st.callback_returns.pop_back();
                ctx.reg_write(kRegX30, ret);
                ctx.reg_write(kRegX0, 0);
                return;
            }
            case Handler::Malloc:
                ctx.reg_write(kRegX0, st.allocate(ctx.reg_read(kRegX0)));
                return;
            case Handler::MallocGoodSize: {
                uint64_t sz = std::max<uint64_t>(ctx.reg_read(kRegX0), 1);
                uint64_t rounded = 0;
                if (__builtin_add_overflow(sz, uint64_t(15), &rounded)) bail("malloc_good_size overflow");
                ctx.reg_write(kRegX0, rounded & ~uint64_t(15));
                return;
            }
            case Handler::MallocSize: {
                auto it = st.allocations.find(ctx.reg_read(kRegX0));
                ctx.reg_write(kRegX0, (it == st.allocations.end()) ? 0ULL : it->second.reserved);
                return;
            }
            case Handler::Calloc: {
                uint64_t count = ctx.reg_read(kRegX0);
                uint64_t item = ctx.reg_read(kRegX0 + 1);
                uint64_t sz = 0;
                if (__builtin_mul_overflow(count, item, &sz)) bail("calloc size overflows");
                uint64_t ptr = st.allocate(sz);
                if (sz != 0) write_zeros(ctx, ptr, sz);
                ctx.reg_write(kRegX0, ptr);
                return;
            }
            case Handler::Realloc: {
                uint64_t old = ctx.reg_read(kRegX0);
                uint64_t sz = ctx.reg_read(kRegX0 + 1);
                if (old == 0) {
                    ctx.reg_write(kRegX0, st.allocate(sz));
                    return;
                }
                auto it = st.allocations.find(old);
                if (it == st.allocations.end()) bail("realloc unknown pointer " + hex_u64(old));
                Allocation prev = it->second;
                if (sz <= prev.reserved) {
                    it->second.size = sz;
                    ctx.reg_write(kRegX0, old);
                    return;
                }
                uint64_t ptr = st.allocate(sz);
                Bytes bytes = ctx.mem_read(old, static_cast<size_t>(prev.size));
                ctx.mem_write(ptr, bytes);
                st.release(ctx, old);
                ctx.reg_write(kRegX0, ptr);
                return;
            }
            case Handler::Free: {
                uint64_t ptr = ctx.reg_read(kRegX0);
                if (ptr != 0) st.release(ctx, ptr);
                ctx.reg_write(kRegX0, 0);
                return;
            }
            case Handler::Arc4random:
                ctx.reg_write(kRegX0, random_u32());
                return;
            case Handler::ErrorPointer:
                ctx.reg_write(kRegX0, st.symbols.at("guest.errno"));
                return;
            case Handler::Abort:
                bail("guest aborted via " + name);
            case Handler::Gettimeofday: {
                uint64_t tv_addr = ctx.reg_read(kRegX0);
                uint64_t tz_addr = ctx.reg_read(kRegX0 + 1);
                auto now = std::chrono::system_clock::now().time_since_epoch();
                auto micros = std::chrono::duration_cast<std::chrono::microseconds>(now).count();
                if (micros < 0) micros = 0;
                if (tv_addr != 0) {
                    uint8_t val[16] = {};
                    store_le64(val, static_cast<uint64_t>(micros / 1000000));
                    store_le32(val + 8, static_cast<uint32_t>(micros % 1000000));
                    ctx.mem_write(tv_addr, ByteSpan(val, 16));
                }
                if (tz_addr != 0) ctx_write_u64(ctx, tz_addr, 0);
                ctx.reg_write(kRegX0, 0);
                return;
            }
            case Handler::Sysctlbyname: {
                uint64_t len_addr = ctx.reg_read(kRegX0 + 2);
                if (len_addr != 0) ctx_write_u64(ctx, len_addr, 0);
                ctx.reg_write(kRegX0, 0);
                return;
            }
            case Handler::Sysconf: {
                uint64_t res = UINT64_MAX;
                switch (ctx.reg_read(kRegX0)) {
                    case 29:
                        res = 4096;
                        break;
                    case 57:
                    case 58:
                        res = 1;
                        break;
                    case 200:
                        res = kHeapSize / 4096;
                        break;
                    default:
                        break;
                }
                ctx.reg_write(kRegX0, res);
                return;
            }
            case Handler::Mmap: {
                uint64_t sz = ctx.reg_read(kRegX0 + 1);
                uint64_t ptr = 0;
                try {
                    ptr = st.allocate_aligned(sz, 4096);
                } catch (...) {
                    ctx.reg_write(kRegX0, UINT64_MAX);
                    return;
                }
                write_zeros(ctx, ptr, sz);
                ctx.reg_write(kRegX0, ptr);
                return;
            }
            case Handler::Munmap: {
                uint64_t ptr = ctx.reg_read(kRegX0);
                uint64_t res = 0;
                try {
                    st.release(ctx, ptr);
                } catch (...) {
                    res = UINT64_MAX;
                }
                ctx.reg_write(kRegX0, res);
                return;
            }
            case Handler::VmAllocate: {
                uint64_t field = ctx.reg_read(kRegX0 + 1);
                uint64_t sz = ctx.reg_read(kRegX0 + 2);
                uint64_t ptr = 0;
                try {
                    ptr = st.allocate_aligned(sz, 4096);
                } catch (...) {
                    ctx.reg_write(kRegX0, 3);
                    return;
                }
                write_zeros(ctx, ptr, sz);
                ctx_write_u64(ctx, field, ptr);
                ctx.reg_write(kRegX0, 0);
                return;
            }
            case Handler::VmDeallocate: {
                uint64_t ptr = ctx.reg_read(kRegX0 + 1);
                uint64_t res = 0;
                try {
                    st.release(ctx, ptr);
                } catch (...) {
                    res = 1;
                }
                ctx.reg_write(kRegX0, res);
                return;
            }
            case Handler::Basename: {
                uint64_t ptr = ctx.reg_read(kRegX0);
                std::string path = ctx_read_cstr(ctx, ptr);
                size_t end = path.size();
                while (end > 0 && path[end - 1] == '/') --end;
                std::string_view trimmed(path.data(), end);
                size_t idx = trimmed.rfind('/');
                ctx.reg_write(kRegX0, (idx == std::string_view::npos) ? ptr : (ptr + idx + 1));
                return;
            }
            case Handler::BootstrapLookUp: {
                uint64_t svc = ctx.reg_read(kRegX0 + 2);
                if (svc != 0) {
                    uint8_t z[4] = {};
                    ctx.mem_write(svc, ByteSpan(z, 4));
                }
                ctx.reg_write(kRegX0, 5);
                return;
            }
            case Handler::Unsupported:
                bail("guest called unsupported import " + name);
        }
    }

    std::shared_ptr<State> state_;
    bool installed_ = false;
};

// ----------------------------------------------------------------------------
// Prelinked tables (from WindySha/iOSStore@9883225 sap_prelinked.cpp)
// ----------------------------------------------------------------------------

struct PrelinkedAddr {
    uint64_t address;
    const char *name;
};

constexpr std::array<PrelinkedAddr, 23> kPrelinkedFunctions = {{
    {0x180675ce8ULL, "_malloc"},
    {0x1806766f0ULL, "_free"},
    {0x1806cf570ULL, "_dispatch_once"},
    {0x18071acc8ULL, "_sysctlbyname"},
    {0x18071bec4ULL, "_gettimeofday"},
    {0x180721fb8ULL, "_arc4random"},
    {0x1807238a4ULL, "___memset_chk"},
    {0x1807903c4ULL, "_abort"},
    {0x180849604ULL, "___error"},
    {0x180889bc4ULL, "_pthread_once"},
    {0x18088a6f8ULL, "_pthread_rwlock_unlock"},
    {0x18088a7c0ULL, "_pthread_rwlock_wrlock"},
    {0x18088b2d8ULL, "_pthread_rwlock_init"},
    {0x180894b40ULL, "_strlen"},
    {0x1808cf540ULL, "_CFStringCreateWithCString"},
    {0x1808d4200ULL, "_CFStringGetLength"},
    {0x1808d44dcULL, "_CFStringGetCString"},
    {0x1808d7278ULL, "_CFRelease"},
    {0x1808e89e8ULL, "_CFDataGetLength"},
    {0x184d6b4ccULL, "_IOServiceMatching"},
    {0x184d6c168ULL, "_IOServiceGetMatchingServices"},
    {0x184d6c4fcULL, "_IOIteratorNext"},
    {0x184d6cb50ULL, "_IOObjectRelease"},
}};

constexpr std::array<PrelinkedAddr, 2> kPrelinkedSlots = {{
    {0x1e02205c0ULL, "___stack_chk_guard"},
    {0x1e800c958ULL, "___chkstk_darwin"},
}};

// ----------------------------------------------------------------------------
// SyntheticIdentity + NacExtraShims + Arm64NacEngine
// (from tiann/iauth@88c16e9 src/idroid_nacd.mm)
// ----------------------------------------------------------------------------

constexpr const char *kAppleAccountImagePath =
    "/System/Library/PrivateFrameworks/AppleAccount.framework/Versions/A/AppleAccount";

struct SyntheticIdentity {
    std::string os_version = "26A434";
    uint32_t os_revision = 199506u;
    std::string hw_model = "Mac14,2";
    std::string platform_uuid = "A1B2C3D4-E5F6-4789-ABCD-EF0123456789";
    std::string boot_uuid = "B2C3D4E5-F6A7-4890-BCDE-F0123456789A";
    std::string serial_number = "C02ZJ123MD";
    std::string mlb = "C0212340000123456";
    std::array<uint8_t, 4> board_id = {0x04, 0x00, 0x00, 0x00};
    std::array<uint8_t, 6> wifi_mac = {0x02, 0x11, 0x22, 0x33, 0x44, 0x55};
    std::array<uint8_t, 8> ecid_le = {0x77, 0x66, 0x55, 0x44, 0x33, 0x22, 0x11, 0x00};
    std::string unique_device_id = "00008112-0011223344556677";

    static SyntheticIdentity from_c(const oneios_nac_arm64_identity_t *in) {
        SyntheticIdentity id;
        if (!in) return id;
        auto copy_str = [](const char *src, size_t max_len, std::string &dst) {
            if (src[0] != '\0') {
                size_t n = 0;
                while (n < max_len && src[n] != '\0') ++n;
                dst.assign(src, n);
            }
        };
        auto any_nonzero = [](const uint8_t *p, size_t n) {
            for (size_t i = 0; i < n; ++i) {
                if (p[i] != 0) return true;
            }
            return false;
        };
        copy_str(in->os_version, sizeof(in->os_version), id.os_version);
        if (in->os_revision != 0) id.os_revision = in->os_revision;
        copy_str(in->hw_model, sizeof(in->hw_model), id.hw_model);
        copy_str(in->platform_uuid, sizeof(in->platform_uuid), id.platform_uuid);
        copy_str(in->boot_uuid, sizeof(in->boot_uuid), id.boot_uuid);
        copy_str(in->serial_number, sizeof(in->serial_number), id.serial_number);
        copy_str(in->mlb, sizeof(in->mlb), id.mlb);
        if (any_nonzero(in->board_id, sizeof(in->board_id))) {
            std::memcpy(id.board_id.data(), in->board_id, sizeof(in->board_id));
        }
        if (any_nonzero(in->wifi_mac, sizeof(in->wifi_mac))) {
            std::memcpy(id.wifi_mac.data(), in->wifi_mac, sizeof(in->wifi_mac));
        }
        if (any_nonzero(in->ecid_le, sizeof(in->ecid_le))) {
            std::memcpy(id.ecid_le.data(), in->ecid_le, sizeof(in->ecid_le));
        }
        copy_str(in->unique_device_id, sizeof(in->unique_device_id), id.unique_device_id);
        return id;
    }
};

struct NacExtraShims {
    static constexpr uint64_t kBase = 0x0000210000000000ULL;
    static constexpr uint64_t kSize = 0x10000ULL;
    static constexpr uint64_t kSlotSize = 16;

    using Fn = std::function<void(const HookContext &)>;
    std::map<std::string, uint64_t> by_name;
    std::vector<std::pair<std::string, Fn>> slots;
    uint64_t malloc_addr = 0;

    static std::string read_cstr(const HookContext &ctx, uint64_t addr, size_t max_len = 4096) {
        if (addr == 0) return {};
        std::string out;
        for (size_t off = 0; off < max_len;) {
            uint64_t p = addr + off;
            size_t chunk = std::min<size_t>(static_cast<size_t>(4096 - (p & 4095)), max_len - off);
            Bytes b = ctx.mem_read(p, chunk);
            for (uint8_t c : b) {
                if (c == 0) return out;
                out.push_back(static_cast<char>(c));
            }
            off += chunk;
        }
        return out;
    }

    uint64_t add(const std::string &name, Fn fn) {
        auto it = by_name.find(name);
        if (it != by_name.end()) return it->second;
        uint64_t addr = kBase + slots.size() * kSlotSize;
        if (addr + kSlotSize > kBase + kSize) bail("NacExtraShims slot table exhausted");
        by_name.emplace(name, addr);
        slots.emplace_back(name, std::move(fn));
        return addr;
    }

    void install(Arm64Engine &engine) {
        engine.mem_map(kBase, static_cast<size_t>(kSize));
        Bytes code(static_cast<size_t>(kSize), 0);
        for (size_t off = 0; off < code.size(); off += kSlotSize) {
            store_le32(code.data() + off, 0xd65f03c0u);  // RET
        }
        engine.mem_write(kBase, code);
        engine.add_code_hook(kBase, kBase + kSize - 1, [this](const HookContext &ctx, uint64_t addr, uint32_t) {
            uint64_t idx = (addr - kBase) / kSlotSize;
            if (idx >= slots.size()) bail("unknown extra shim slot");
            slots[static_cast<size_t>(idx)].second(ctx);
        });
    }
};

class Arm64NacEngine {
 public:
    Arm64NacEngine(ByteSpan image_bytes, SyntheticIdentity identity) : identity_(std::move(identity)) {
        MachImage image = MachImage::open("AppleAccount", image_bytes);
        fn_init_ = image.export_address("_KxmB0CKvgWt", image.base());
        fn_keyest_ = image.export_address("_nDYmeMqvWb", image.base());
        fn_sign_ = image.export_address("_t1BoNctgaUu66", image.base());
        fn_dispose_ = image.export_address("_IW1PcFszqNK", image.base());
        fn_free_ = image.export_address("_Be81a395Bf0", image.base());

        shims_.install(machine_.engine());
        extra_.malloc_addr = shims_.resolve("_malloc");

        constexpr uint64_t kExtraDataBase = 0x0000210100000000ULL;
        machine_.engine().mem_map(kExtraDataBase, 4096);
        {
            Bytes z(4096, 0);
            machine_.engine().mem_write(kExtraDataBase, z);
        }
        const uint64_t kIoMainPortValAddr = kExtraDataBase + 0x00;
        const uint64_t kCfAllocDefValAddr = kExtraDataBase + 0x10;
        const uint64_t kCfAllocNullValAddr = kExtraDataBase + 0x20;
        constexpr uint64_t kSha256DiAddr = kExtraDataBase + 0x100;

        extra_.add("_malloc_type_malloc",
                   [this](const HookContext &ctx) { ctx.reg_write(kRegPc, extra_.malloc_addr); });
        extra_.add("___memcpy_chk", [](const HookContext &ctx) {
            uint64_t dst = ctx.reg_read(kRegX0);
            uint64_t src = ctx.reg_read(kRegX0 + 1);
            uint64_t len = ctx.reg_read(kRegX0 + 2);
            if (len > 0) ctx.mem_write(dst, ctx.mem_read(src, static_cast<size_t>(len)));
            ctx.reg_write(kRegX0, dst);
        });
        extra_.add("___memset_chk", [](const HookContext &ctx) {
            uint64_t dst = ctx.reg_read(kRegX0);
            uint8_t val = static_cast<uint8_t>(ctx.reg_read(kRegX0 + 1) & 0xffu);
            uint64_t len = ctx.reg_read(kRegX0 + 2);
            if (len > 0) {
                Bytes tmp(static_cast<size_t>(len), val);
                ctx.mem_write(dst, tmp);
            }
            ctx.reg_write(kRegX0, dst);
        });
        extra_.add("___strcpy_chk", [](const HookContext &ctx) {
            uint64_t dst = ctx.reg_read(kRegX0);
            std::string s = NacExtraShims::read_cstr(ctx, ctx.reg_read(kRegX0 + 1));
            Bytes b(s.begin(), s.end());
            b.push_back(0);
            ctx.mem_write(dst, b);
            ctx.reg_write(kRegX0, dst);
        });
        extra_.add("_strlen", [](const HookContext &ctx) {
            ctx.reg_write(kRegX0, NacExtraShims::read_cstr(ctx, ctx.reg_read(kRegX0)).size());
        });
        extra_.add("__platform_strnlen", [](const HookContext &ctx) {
            uint64_t maxlen = ctx.reg_read(kRegX0 + 1);
            std::string s = NacExtraShims::read_cstr(
                ctx, ctx.reg_read(kRegX0), static_cast<size_t>(std::min<uint64_t>(maxlen, 65536)));
            ctx.reg_write(kRegX0, std::min<uint64_t>(s.size(), maxlen));
        });
        extra_.add("_time", [](const HookContext &ctx) {
            uint64_t out = ctx.reg_read(kRegX0);
            uint64_t now = static_cast<uint64_t>(std::time(nullptr));
            if (out != 0) {
                uint8_t b[8];
                store_le64(b, now);
                ctx.mem_write(out, ByteSpan(b, 8));
            }
            ctx.reg_write(kRegX0, now);
        });
        extra_.add("_arc4random_uniform", [](const HookContext &ctx) {
            uint32_t upper = static_cast<uint32_t>(ctx.reg_read(kRegX0));
            ctx.reg_write(kRegX0, upper ? random_uniform(upper) : 0u);
        });
        extra_.add("_getpid", [](const HookContext &ctx) { ctx.reg_write(kRegX0, 1234); });
        extra_.add("_proc_pidpath", [](const HookContext &ctx) {
            uint64_t buf = ctx.reg_read(kRegX0 + 1);
            uint32_t bufsz = static_cast<uint32_t>(ctx.reg_read(kRegX0 + 2));
            const std::string p = kAppleAccountImagePath;
            if (buf != 0 && bufsz > p.size()) {
                Bytes b(p.begin(), p.end());
                b.push_back(0);
                ctx.mem_write(buf, b);
                ctx.reg_write(kRegX0, p.size());
            } else {
                ctx.reg_write(kRegX0, 0);
            }
        });
        extra_.add("_sysctlbyname", [this](const HookContext &ctx) {
            std::string name = NacExtraShims::read_cstr(ctx, ctx.reg_read(kRegX0));
            uint64_t oldp = ctx.reg_read(kRegX0 + 1);
            uint64_t oldlenp = ctx.reg_read(kRegX0 + 2);
            uint64_t avail = oldlenp ? le64(ctx.mem_read(oldlenp, 8).data()) : 0;
            auto write_bytes = [&](ByteSpan b) -> bool {
                if (oldlenp == 0) return false;
                if (oldp != 0) {
                    if (avail < b.size()) return false;
                    ctx.mem_write(oldp, b);
                }
                uint8_t lbuf[8];
                store_le64(lbuf, b.size());
                ctx.mem_write(oldlenp, ByteSpan(lbuf, 8));
                return true;
            };
            if (name == "kern.osrevision") {
                uint8_t v[4];
                store_le32(v, identity_.os_revision);
                ctx.reg_write(kRegX0, write_bytes(ByteSpan(v, 4)) ? 0 : UINT64_MAX);
                return;
            }
            if (name == "kern.hv_vmm_present") {
                uint8_t v[4] = {};
                ctx.reg_write(kRegX0, write_bytes(ByteSpan(v, 4)) ? 0 : UINT64_MAX);
                return;
            }
            std::string answer;
            if (name == "kern.osversion") {
                answer = identity_.os_version;
            } else if (name == "hw.model") {
                answer = identity_.hw_model;
            } else if (name == "hw.machine") {
                answer = "arm64";
            } else if (name == "hw.targettype") {
                answer = "J413";
            } else if (name == "kern.osrelease") {
                answer = "27.0.0";
            } else if (name == "kern.osproductversion") {
                answer = "27.0.1";
            } else if (name == "kern.ostype") {
                answer = "Darwin";
            }
            if (!answer.empty()) {
                Bytes b(answer.begin(), answer.end());
                b.push_back(0);
                ctx.reg_write(kRegX0, write_bytes(b) ? 0 : UINT64_MAX);
                return;
            }
            ctx.reg_write(kRegX0, UINT64_MAX);
        });
        extra_.add("___snprintf_chk", [](const HookContext &ctx) {
            uint64_t dst = ctx.reg_read(kRegX0);
            uint64_t maxlen = ctx.reg_read(kRegX0 + 1);
            std::string fmt = NacExtraShims::read_cstr(ctx, ctx.reg_read(kRegX0 + 4));
            std::string result;
            if (fmt == "%s") {
                // Darwin ARM64 ABI passes variadic arguments on the stack at SP.
                uint64_t arg0 = le64(ctx.mem_read(ctx.reg_read(kRegSp), 8).data());
                result = NacExtraShims::read_cstr(ctx, arg0);
            }
            if (dst != 0 && maxlen > 0) {
                size_t n = std::min<size_t>(result.size(), static_cast<size_t>(maxlen - 1));
                Bytes b(result.begin(), result.begin() + static_cast<std::ptrdiff_t>(n));
                b.push_back(0);
                ctx.mem_write(dst, b);
            }
            ctx.reg_write(kRegX0, result.size());
        });
        extra_.add("_sscanf", [](const HookContext &ctx) {
            std::string str = NacExtraShims::read_cstr(ctx, ctx.reg_read(kRegX0));
            std::string fmt = NacExtraShims::read_cstr(ctx, ctx.reg_read(kRegX0 + 1));
            if (fmt == "%2x" || fmt == "%02x" || fmt == "%x") {
                // Darwin ARM64 ABI passes variadic arguments on the stack at SP.
                uint64_t out_ptr = le64(ctx.mem_read(ctx.reg_read(kRegSp), 8).data());
                unsigned int val = 0;
                int n = std::sscanf(str.c_str(), fmt.c_str(), &val);
                if (n == 1 && out_ptr != 0) {
                    uint8_t b[4];
                    store_le32(b, val);
                    ctx.mem_write(out_ptr, ByteSpan(b, 4));
                }
                ctx.reg_write(kRegX0, static_cast<uint64_t>(n));
                return;
            }
            ctx.reg_write(kRegX0, 0);
        });
        extra_.add("_IOMasterPort", [](const HookContext &ctx) {
            uint64_t out = ctx.reg_read(kRegX0 + 1);
            if (out != 0) {
                uint8_t z[4] = {};
                ctx.mem_write(out, ByteSpan(z, 4));
            }
            ctx.reg_write(kRegX0, 0);
        });
        extra_.add("_IOServiceMatching", [this](const HookContext &ctx) {
            uint32_t h = next_io_id_++;
            io_objs_[h] = NacExtraShims::read_cstr(ctx, ctx.reg_read(kRegX0));
            ctx.reg_write(kRegX0, h);
        });
        extra_.add("_IOServiceGetMatchingServices", [](const HookContext &ctx) {
            uint64_t out = ctx.reg_read(kRegX0 + 2);
            if (out != 0) {
                uint8_t b[4];
                store_le32(b, 0x2001u);
                ctx.mem_write(out, ByteSpan(b, 4));
            }
            ctx.reg_write(kRegX0, 0);
        });
        extra_.add("_IOIteratorNext", [](const HookContext &ctx) { ctx.reg_write(kRegX0, 0); });
        extra_.add("_IORegistryEntryFromPath", [this](const HookContext &ctx) {
            uint32_t h = next_io_id_++;
            io_objs_[h] = NacExtraShims::read_cstr(ctx, ctx.reg_read(kRegX0 + 1));
            ctx.reg_write(kRegX0, h);
        });
        extra_.add("_IORegistryEntryCreateCFProperty", [this](const HookContext &ctx) {
            uint64_t key_cf = ctx.reg_read(kRegX0 + 1);
            std::string kname;
            if (auto it = cf_objs_.find(key_cf); it != cf_objs_.end()) {
                kname.assign(it->second.data.begin(), it->second.data.end());
            }
            if (kname == "IOPlatformUUID") {
                ctx.reg_write(kRegX0, make_cf_string(identity_.platform_uuid));
            } else if (kname == "IOPlatformSerialNumber" || kname == "serial-number") {
                ctx.reg_write(kRegX0, make_cf_string(identity_.serial_number));
            } else if (kname == "boot-uuid") {
                Bytes b(identity_.boot_uuid.begin(), identity_.boot_uuid.end());
                b.push_back(0);
                ctx.reg_write(kRegX0, make_cf_data(std::move(b)));
            } else if (kname == "mac-address-wifi0") {
                ctx.reg_write(kRegX0, make_cf_data(Bytes(identity_.wifi_mac.begin(), identity_.wifi_mac.end())));
            } else if (kname == "mlb-serial-number") {
                Bytes b(identity_.mlb.begin(), identity_.mlb.end());
                b.push_back(0);
                ctx.reg_write(kRegX0, make_cf_data(std::move(b)));
            } else if (kname == "unique-chip-id") {
                ctx.reg_write(kRegX0, make_cf_data(Bytes(identity_.ecid_le.begin(), identity_.ecid_le.end())));
            } else if (kname == "board-id") {
                ctx.reg_write(kRegX0, make_cf_data(Bytes(identity_.board_id.begin(), identity_.board_id.end())));
            } else {
                // IOPower:/ kext-bound keys intentionally return NULL so AppleAccount
                // emits bitmask 0x03 without kext-bound hashes.
                ctx.reg_write(kRegX0, 0);
            }
        });
        extra_.add("_IOServiceOpen", [](const HookContext &ctx) { ctx.reg_write(kRegX0, 0xe00002c2ULL); });
        extra_.add("_IOConnectCallStructMethod", [](const HookContext &ctx) { ctx.reg_write(kRegX0, 0xe00002c2ULL); });
        extra_.add("_IOObjectRelease", [this](const HookContext &ctx) {
            io_objs_.erase(static_cast<uint32_t>(ctx.reg_read(kRegX0)));
            ctx.reg_write(kRegX0, 0);
        });

        // CoreFoundation string / data shims
        extra_.add("_CFStringCreateWithCString", [this](const HookContext &ctx) {
            ctx.reg_write(kRegX0, make_cf_string(NacExtraShims::read_cstr(ctx, ctx.reg_read(kRegX0 + 1))));
        });
        extra_.add("_CFStringCreateWithCStringNoCopy", [this](const HookContext &ctx) {
            ctx.reg_write(kRegX0, make_cf_string(NacExtraShims::read_cstr(ctx, ctx.reg_read(kRegX0 + 1))));
        });
        extra_.add("_CFGetTypeID", [this](const HookContext &ctx) {
            auto it = cf_objs_.find(ctx.reg_read(kRegX0));
            ctx.reg_write(kRegX0, (it != cf_objs_.end()) ? it->second.type_id : 0);
        });
        extra_.add("_CFStringGetTypeID", [](const HookContext &ctx) { ctx.reg_write(kRegX0, 7); });
        extra_.add("_CFDataGetTypeID", [](const HookContext &ctx) { ctx.reg_write(kRegX0, 19); });
        extra_.add("_CFStringGetLength", [this](const HookContext &ctx) {
            auto it = cf_objs_.find(ctx.reg_read(kRegX0));
            ctx.reg_write(kRegX0, (it != cf_objs_.end()) ? it->second.data.size() : 0);
        });
        extra_.add("_CFStringGetMaximumSizeForEncoding", [](const HookContext &ctx) {
            uint64_t len = ctx.reg_read(kRegX0);
            uint32_t enc = static_cast<uint32_t>(ctx.reg_read(kRegX0 + 1));
            uint64_t mult = (enc == 0 || enc == 0x0600u || enc == 0x0201u) ? 1 : 3;
            ctx.reg_write(kRegX0, len * mult);
        });
        extra_.add("_CFStringGetCString", [this](const HookContext &ctx) {
            auto it = cf_objs_.find(ctx.reg_read(kRegX0));
            uint64_t dst = ctx.reg_read(kRegX0 + 1);
            uint64_t bufsz = ctx.reg_read(kRegX0 + 2);
            if (it == cf_objs_.end() || dst == 0 || bufsz <= it->second.data.size()) {
                ctx.reg_write(kRegX0, 0);
                return;
            }
            Bytes b = it->second.data;
            b.push_back(0);
            ctx.mem_write(dst, b);
            ctx.reg_write(kRegX0, 1);
        });
        extra_.add("_CFDataGetLength", [this](const HookContext &ctx) {
            auto it = cf_objs_.find(ctx.reg_read(kRegX0));
            ctx.reg_write(kRegX0, (it != cf_objs_.end()) ? it->second.data.size() : 0);
        });
        extra_.add("_CFDataGetBytes", [this](const HookContext &ctx) {
            auto it = cf_objs_.find(ctx.reg_read(kRegX0));
            uint64_t loc = ctx.reg_read(kRegX0 + 1);
            uint64_t len = ctx.reg_read(kRegX0 + 2);
            uint64_t dst = ctx.reg_read(kRegX0 + 3);
            if (it != cf_objs_.end() && dst != 0 && loc <= it->second.data.size() &&
                len <= it->second.data.size() - loc && len > 0) {
                ctx.mem_write(dst, ByteSpan(it->second.data.data() + loc, static_cast<size_t>(len)));
            }
        });
        extra_.add("_CFRelease", [this](const HookContext &ctx) { cf_objs_.erase(ctx.reg_read(kRegX0)); });

        // corecrypto SHA-256 shims (ccsha256_di / ccdigest_init / ccdigest_update / di->final)
        uint64_t ccsha256_final_shim = extra_.add("_ccsha256_final", [this](const HookContext &ctx) {
            uint64_t c = ctx.reg_read(kRegX0 + 1);
            uint64_t out = ctx.reg_read(kRegX0 + 2);
            auto digest = sha256_ctxs_[c].finish();
            ctx.mem_write(out, ByteSpan(digest.data(), digest.size()));
            sha256_ctxs_.erase(c);
        });
        {
            uint8_t di[96] = {};
            store_le64(di + 0, 32);
            store_le64(di + 8, 32);
            store_le64(di + 16, 64);
            store_le64(di + 24, 11);
            store_le64(di + 56, ccsha256_final_shim);
            machine_.engine().mem_write(kSha256DiAddr, ByteSpan(di, sizeof(di)));
        }
        extra_.add("_ccsha256_di", [](const HookContext &ctx) { ctx.reg_write(kRegX0, kSha256DiAddr); });
        extra_.add("_ccdigest_init", [this](const HookContext &ctx) {
            sha256_ctxs_[ctx.reg_read(kRegX0 + 1)] = Sha256();
        });
        extra_.add("_ccdigest_update", [this](const HookContext &ctx) {
            uint64_t c = ctx.reg_read(kRegX0 + 1);
            uint64_t len = ctx.reg_read(kRegX0 + 2);
            uint64_t data = ctx.reg_read(kRegX0 + 3);
            if (len > 0) sha256_ctxs_[c].update(ctx.mem_read(data, static_cast<size_t>(len)));
        });
        extra_.add("_MGCopyAnswer", [this](const HookContext &ctx) {
            uint64_t key_cf = ctx.reg_read(kRegX0);
            std::string kname;
            if (auto it = cf_objs_.find(key_cf); it != cf_objs_.end()) {
                kname.assign(it->second.data.begin(), it->second.data.end());
            } else if (key_cf != 0) {
                try {
                    kname = NacExtraShims::read_cstr(ctx, le64(ctx.mem_read(key_cf + 16, 8).data()));
                } catch (...) {
                }
            }
            if (kname == "UniqueDeviceID") {
                ctx.reg_write(kRegX0, make_cf_string(identity_.unique_device_id));
            } else if (kname == "HardwareUUID") {
                ctx.reg_write(kRegX0, make_cf_string(identity_.platform_uuid));
            } else if (kname == "SerialNumber") {
                ctx.reg_write(kRegX0, make_cf_string(identity_.serial_number));
            } else {
                ctx.reg_write(kRegX0, 0);
            }
        });

        extra_.install(machine_.engine());

        SymbolResolver resolve = [this](const std::string &name) -> uint64_t {
            if (auto it = extra_.by_name.find(name); it != extra_.by_name.end()) return it->second;
            return shims_.resolve(name);
        };

        std::vector<std::pair<uint64_t, std::string>> all_funcs;
        all_funcs.reserve(kPrelinkedFunctions.size() + 35);
        for (const auto &entry : kPrelinkedFunctions) all_funcs.emplace_back(entry.address, entry.name);

        static constexpr PrelinkedAddr kAppleAccountFuncs[] = {
            {0x18069373cULL, "_malloc_type_malloc"},
            {0x18071a0a4ULL, "___snprintf_chk"},
            {0x18071aca0ULL, "___memcpy_chk"},
            {0x180721b44ULL, "_time"},
            {0x180723148ULL, "___strcpy_chk"},
            {0x1807257e8ULL, "_sscanf"},
            {0x180727cd4ULL, "_arc4random_uniform"},
            {0x180849164ULL, "_getpid"},
            {0x18084a8fcULL, "_proc_pidpath"},
            {0x180894aa0ULL, "__platform_strnlen"},
            {0x184d6cb74ULL, "_IOServiceOpen"},
            {0x184d6ddb0ULL, "_IOConnectCallStructMethod"},
            {0x184d91264ULL, "_IOMasterPort"},
            // Direct branch-island stubs called via BL from AppleAccount 26A434 NAC code
            {0x1a0103810ULL, "_CFGetTypeID"},
            {0x1a0103900ULL, "_CFRelease"},
            {0x1a0103bf0ULL, "_MGCopyAnswer"},
            {0x1a0104940ULL, "___stack_chk_fail"},
            {0x1a0104e60ULL, "_dispatch_once"},
            {0x1a0104fe0ULL, "_free"},
            {0x1a0105380ULL, "_malloc_type_malloc"},
            {0x1a0106540ULL, "_free"},
            {0x1a0108050ULL, "_CFDataGetBytes"},
            {0x1a0108060ULL, "_CFDataGetLength"},
            {0x1a0108070ULL, "_CFDataGetTypeID"},
            {0x1a010b480ULL, "_CFStringGetTypeID"},
            {0x1a010b810ULL, "_IOObjectRelease"},
            {0x1a010b850ULL, "_IORegistryEntryCreateCFProperty"},
            {0x1a010b860ULL, "_IORegistryEntryFromPath"},
            {0x1a010bed0ULL, "_CFStringGetCString"},
            {0x1a010bee0ULL, "_CFStringGetLength"},
            {0x1a010bef0ULL, "_CFStringGetMaximumSizeForEncoding"},
            {0x1a010c070ULL, "_ccdigest_init"},
            {0x1a010c080ULL, "_ccdigest_update"},
            {0x1a010c170ULL, "_ccsha256_di"},
            {0x1a0115f00ULL, "_CFStringCreateWithCStringNoCopy"},
        };
        for (const auto &entry : kAppleAccountFuncs) all_funcs.emplace_back(entry.address, entry.name);

        const std::pair<uint64_t, uint64_t> extra_slots[] = {
            {0x1e01b0bf0ULL, kCfAllocDefValAddr},
            {0x1e01b0c10ULL, kCfAllocNullValAddr},
            {0x1e01bee30ULL, kIoMainPortValAddr},
        };

        std::set<uint64_t> pages;
        for (const auto &kv : all_funcs) {
            pages.insert(kv.first & ~0xfffULL);
            pages.insert((kv.first + 15) & ~0xfffULL);
        }
        for (const auto &entry : kPrelinkedSlots) pages.insert(entry.address & ~0xfffULL);
        for (const auto &kv : extra_slots) pages.insert(kv.first & ~0xfffULL);
        for (uint64_t p : pages) machine_.engine().mem_map(p, 4096);

        for (const auto &kv : all_funcs) {
            uint8_t tramp[16];
            store_le32(tramp, 0x58000050u);      // ldr x16, #8
            store_le32(tramp + 4, 0xd61f0200u);  // br x16
            store_le64(tramp + 8, resolve(kv.second));
            machine_.engine().mem_write(kv.first, ByteSpan(tramp, 16));
        }
        for (const auto &entry : kPrelinkedSlots) {
            uint8_t b[8];
            store_le64(b, resolve(entry.name));
            machine_.engine().mem_write(entry.address, ByteSpan(b, 8));
        }
        for (const auto &kv : extra_slots) {
            uint8_t b[8];
            store_le64(b, kv.second);
            machine_.engine().mem_write(kv.first, ByteSpan(b, 8));
        }

        image.prepare_prelinked(all_funcs, resolve);
        image.load(machine_.engine());
    }

    int32_t init(ByteSpan cert, uint64_t &ctx_out, Bytes &req_out) {
        ctx_out = 0;
        req_out.clear();
        machine_.begin_call();
        uint64_t g_cert = machine_.scratch(cert, cert.size());
        uint64_t g_ctx = machine_.scratch({}, 8);
        uint64_t g_req = machine_.scratch({}, 8);
        uint64_t g_req_len = machine_.scratch({}, 4);
        int32_t rc = static_cast<int32_t>(
            machine_.invoke(fn_init_, {g_cert, static_cast<uint64_t>(cert.size()), g_ctx, g_req, g_req_len}));
        check_shim_fault();
        cf_objs_.clear();
        io_objs_.clear();
        sha256_ctxs_.clear();
        if (rc != 0) return rc;
        uint64_t c = machine_.read_u64(g_ctx);
        uint64_t rp = machine_.read_u64(g_req);
        uint32_t rl = machine_.read_u32(g_req_len);
        if (c == 0 || rp == 0 || rl == 0 || rl > (1u << 20)) return -1;
        req_out = machine_.engine().mem_read(rp, rl);
        machine_.invoke(fn_free_, {rp});
        ctx_out = c;
        return 0;
    }

    int32_t key_establishment(uint64_t ctx, ByteSpan session_info) {
        machine_.begin_call();
        uint64_t g_s = machine_.scratch(session_info, session_info.size());
        int32_t rc = static_cast<int32_t>(
            machine_.invoke(fn_keyest_, {ctx, g_s, static_cast<uint64_t>(session_info.size())}));
        check_shim_fault();
        return rc;
    }

    int32_t sign(uint64_t ctx, ByteSpan data, Bytes &sig_out) {
        sig_out.clear();
        machine_.begin_call();
        uint64_t g_in = machine_.scratch(data, std::max<size_t>(data.size(), 1));
        uint64_t g_sig = machine_.scratch({}, 8);
        uint64_t g_len = machine_.scratch({}, 4);
        int32_t rc = static_cast<int32_t>(
            machine_.invoke(fn_sign_, {ctx, g_in, static_cast<uint64_t>(data.size()), g_sig, g_len}));
        check_shim_fault();
        if (rc != 0) return rc;
        uint64_t sp = machine_.read_u64(g_sig);
        uint32_t sl = machine_.read_u32(g_len);
        if (sp == 0 || sl == 0 || sl > (1u << 20)) return -1;
        sig_out = machine_.engine().mem_read(sp, sl);
        machine_.invoke(fn_free_, {sp});
        return 0;
    }

    void dispose(uint64_t ctx) {
        if (ctx == 0) return;
        try {
            machine_.begin_call();
            machine_.invoke(fn_dispose_, {ctx});
        } catch (...) {
        }
    }

 private:
    struct CfObj {
        uint64_t type_id;
        Bytes data;
    };

    uint64_t make_cf_string(const std::string &s) {
        uint64_t h = next_cf_id_++;
        cf_objs_[h] = {7, Bytes(s.begin(), s.end())};
        return h;
    }
    uint64_t make_cf_data(Bytes b) {
        uint64_t h = next_cf_id_++;
        cf_objs_[h] = {19, std::move(b)};
        return h;
    }
    void check_shim_fault() {
        if (auto fault = shims_.take_fault()) bail("NAC shim fault: " + *fault);
    }

    SyntheticIdentity identity_;
    GuestMachine machine_;
    SapShims shims_;
    NacExtraShims extra_;
    std::map<uint64_t, CfObj> cf_objs_;
    uint64_t next_cf_id_ = 0x70000001ULL;
    std::map<uint32_t, std::string> io_objs_;
    uint32_t next_io_id_ = 0x3001u;
    std::map<uint64_t, Sha256> sha256_ctxs_;
    uint64_t fn_init_ = 0;
    uint64_t fn_keyest_ = 0;
    uint64_t fn_sign_ = 0;
    uint64_t fn_dispose_ = 0;
    uint64_t fn_free_ = 0;
};

void log_error(const char *where, const std::exception &e) {
    std::string msg = std::string("arm64 ") + where + ": " + e.what();
    oneios_nac_log(msg.c_str());
}

void log_unknown(const char *where) {
    std::string msg = std::string("arm64 ") + where + ": unknown C++ exception";
    oneios_nac_log(msg.c_str());
}

void copy_cstr_field(char *dst, size_t dst_sz, const std::string &src) {
    if (!dst || dst_sz == 0) return;
    size_t n = std::min(src.size(), dst_sz - 1);
    std::memcpy(dst, src.data(), n);
    dst[n] = '\0';
}

}  // namespace
}  // namespace oneios::nac_arm64

// ----------------------------------------------------------------------------
// Paired macOS 27.0.1 (26A434) FairPlayIOKit + fairplayd Unicorn ARM64 runtime
//
// Ported from the FairPlay kext + daemon core of ModernADI (londek/ipadecrypt
// via brunostjohn/ios-on-switch-lmao): runs FairPlayIOKit at 0x700000000510
// (kernelBase 0xfffffe0007004000) and fairplayd at 0x600000000000 (entry
// +0x332040, pausing at CFRunLoopRun) with bidirectional IOKit <-> Mach RPC
// dispatch and software IOAESAccelerator AES-128-CBC (key handle 0x89c).
// ----------------------------------------------------------------------------

namespace oneios::nac_arm64 {
namespace {

// Portable FIPS-197 AES-128 (encrypt + decrypt + CBC) for IOAESAccelerator emulation.
class Aes128 {
 public:
    explicit Aes128(const uint8_t key[16]) {
        static constexpr uint8_t kRcon[10] = {0x01, 0x02, 0x04, 0x08, 0x10, 0x20, 0x40, 0x80, 0x1b, 0x36};
        std::memcpy(rk_, key, 16);
        for (int i = 4; i < 44; ++i) {
            uint8_t t[4];
            std::memcpy(t, rk_ + (i - 1) * 4, 4);
            if (i % 4 == 0) {
                uint8_t tmp = t[0];
                t[0] = kSbox[t[1]] ^ kRcon[i / 4 - 1];
                t[1] = kSbox[t[2]];
                t[2] = kSbox[t[3]];
                t[3] = kSbox[tmp];
            }
            for (int j = 0; j < 4; ++j) rk_[i * 4 + j] = rk_[(i - 4) * 4 + j] ^ t[j];
        }
    }

    void encrypt_block(const uint8_t in[16], uint8_t out[16]) const {
        uint8_t s[16];
        std::memcpy(s, in, 16);
        add_round_key(s, 0);
        for (int r = 1; r <= 9; ++r) {
            for (int i = 0; i < 16; ++i) s[i] = kSbox[s[i]];
            shift_rows(s);
            mix_columns(s);
            add_round_key(s, r);
        }
        for (int i = 0; i < 16; ++i) s[i] = kSbox[s[i]];
        shift_rows(s);
        add_round_key(s, 10);
        std::memcpy(out, s, 16);
    }

    void decrypt_block(const uint8_t in[16], uint8_t out[16]) const {
        uint8_t s[16];
        std::memcpy(s, in, 16);
        add_round_key(s, 10);
        for (int r = 9; r >= 1; --r) {
            inv_shift_rows(s);
            for (int i = 0; i < 16; ++i) s[i] = kInvSbox[s[i]];
            add_round_key(s, r);
            inv_mix_columns(s);
        }
        inv_shift_rows(s);
        for (int i = 0; i < 16; ++i) s[i] = kInvSbox[s[i]];
        add_round_key(s, 0);
        std::memcpy(out, s, 16);
    }

 private:
    static uint8_t xtime(uint8_t x) { return static_cast<uint8_t>((x << 1) ^ ((x & 0x80u) ? 0x1bu : 0u)); }
    static uint8_t mul(uint8_t a, uint8_t b) {
        uint8_t p = 0;
        for (int i = 0; i < 8; ++i) {
            if (b & 1u) p ^= a;
            a = xtime(a);
            b >>= 1;
        }
        return p;
    }
    void add_round_key(uint8_t s[16], int round) const {
        const uint8_t *k = rk_ + round * 16;
        for (int i = 0; i < 16; ++i) s[i] ^= k[i];
    }
    static void shift_rows(uint8_t s[16]) {
        uint8_t t = s[1];
        s[1] = s[5];
        s[5] = s[9];
        s[9] = s[13];
        s[13] = t;
        std::swap(s[2], s[10]);
        std::swap(s[6], s[14]);
        t = s[15];
        s[15] = s[11];
        s[11] = s[7];
        s[7] = s[3];
        s[3] = t;
    }
    static void inv_shift_rows(uint8_t s[16]) {
        uint8_t t = s[13];
        s[13] = s[9];
        s[9] = s[5];
        s[5] = s[1];
        s[1] = t;
        std::swap(s[2], s[10]);
        std::swap(s[6], s[14]);
        t = s[3];
        s[3] = s[7];
        s[7] = s[11];
        s[11] = s[15];
        s[15] = t;
    }
    static void mix_columns(uint8_t s[16]) {
        for (int c = 0; c < 4; ++c) {
            uint8_t *p = s + c * 4;
            uint8_t a0 = p[0], a1 = p[1], a2 = p[2], a3 = p[3];
            uint8_t t = a0 ^ a1 ^ a2 ^ a3;
            p[0] ^= t ^ xtime(a0 ^ a1);
            p[1] ^= t ^ xtime(a1 ^ a2);
            p[2] ^= t ^ xtime(a2 ^ a3);
            p[3] ^= t ^ xtime(a3 ^ a0);
        }
    }
    static void inv_mix_columns(uint8_t s[16]) {
        for (int c = 0; c < 4; ++c) {
            uint8_t *p = s + c * 4;
            uint8_t a0 = p[0], a1 = p[1], a2 = p[2], a3 = p[3];
            p[0] = mul(a0, 0x0e) ^ mul(a1, 0x0b) ^ mul(a2, 0x0d) ^ mul(a3, 0x09);
            p[1] = mul(a0, 0x09) ^ mul(a1, 0x0e) ^ mul(a2, 0x0b) ^ mul(a3, 0x0d);
            p[2] = mul(a0, 0x0d) ^ mul(a1, 0x09) ^ mul(a2, 0x0e) ^ mul(a3, 0x0b);
            p[3] = mul(a0, 0x0b) ^ mul(a1, 0x0d) ^ mul(a2, 0x09) ^ mul(a3, 0x0e);
        }
    }

    static constexpr uint8_t kSbox[256] = {
        0x63, 0x7c, 0x77, 0x7b, 0xf2, 0x6b, 0x6f, 0xc5, 0x30, 0x01, 0x67, 0x2b, 0xfe, 0xd7, 0xab, 0x76,
        0xca, 0x82, 0xc9, 0x7d, 0xfa, 0x59, 0x47, 0xf0, 0xad, 0xd4, 0xa2, 0xaf, 0x9c, 0xa4, 0x72, 0xc0,
        0xb7, 0xfd, 0x93, 0x26, 0x36, 0x3f, 0xf7, 0xcc, 0x34, 0xa5, 0xe5, 0xf1, 0x71, 0xd8, 0x31, 0x15,
        0x04, 0xc7, 0x23, 0xc3, 0x18, 0x96, 0x05, 0x9a, 0x07, 0x12, 0x80, 0xe2, 0xeb, 0x27, 0xb2, 0x75,
        0x09, 0x83, 0x2c, 0x1a, 0x1b, 0x6e, 0x5a, 0xa0, 0x52, 0x3b, 0xd6, 0xb3, 0x29, 0xe3, 0x2f, 0x84,
        0x53, 0xd1, 0x00, 0xed, 0x20, 0xfc, 0xb1, 0x5b, 0x6a, 0xcb, 0xbe, 0x39, 0x4a, 0x4c, 0x58, 0xcf,
        0xd0, 0xef, 0xaa, 0xfb, 0x43, 0x4d, 0x33, 0x85, 0x45, 0xf9, 0x02, 0x7f, 0x50, 0x3c, 0x9f, 0xa8,
        0x51, 0xa3, 0x40, 0x8f, 0x92, 0x9d, 0x38, 0xf5, 0xbc, 0xb6, 0xda, 0x21, 0x10, 0xff, 0xf3, 0xd2,
        0xcd, 0x0c, 0x13, 0xec, 0x5f, 0x97, 0x44, 0x17, 0xc4, 0xa7, 0x7e, 0x3d, 0x64, 0x5d, 0x19, 0x73,
        0x60, 0x81, 0x4f, 0xdc, 0x22, 0x2a, 0x90, 0x88, 0x46, 0xee, 0xb8, 0x14, 0xde, 0x5e, 0x0b, 0xdb,
        0xe0, 0x32, 0x3a, 0x0a, 0x49, 0x06, 0x24, 0x5c, 0xc2, 0xd3, 0xac, 0x62, 0x91, 0x95, 0xe4, 0x79,
        0xe7, 0xc8, 0x37, 0x6d, 0x8d, 0xd5, 0x4e, 0xa9, 0x6c, 0x56, 0xf4, 0xea, 0x65, 0x7a, 0xae, 0x08,
        0xba, 0x78, 0x25, 0x2e, 0x1c, 0xa6, 0xb4, 0xc6, 0xe8, 0xdd, 0x74, 0x1f, 0x4b, 0xbd, 0x8b, 0x8a,
        0x70, 0x3e, 0xb5, 0x66, 0x48, 0x03, 0xf6, 0x0e, 0x61, 0x35, 0x57, 0xb9, 0x86, 0xc1, 0x1d, 0x9e,
        0xe1, 0xf8, 0x98, 0x11, 0x69, 0xd9, 0x8e, 0x94, 0x9b, 0x1e, 0x87, 0xe9, 0xce, 0x55, 0x28, 0xdf,
        0x8c, 0xa1, 0x89, 0x0d, 0xbf, 0xe6, 0x42, 0x68, 0x41, 0x99, 0x2d, 0x0f, 0xb0, 0x54, 0xbb, 0x16,
    };
    static constexpr uint8_t kInvSbox[256] = {
        0x52, 0x09, 0x6a, 0xd5, 0x30, 0x36, 0xa5, 0x38, 0xbf, 0x40, 0xa3, 0x9e, 0x81, 0xf3, 0xd7, 0xfb,
        0x7c, 0xe3, 0x39, 0x82, 0x9b, 0x2f, 0xff, 0x87, 0x34, 0x8e, 0x43, 0x44, 0xc4, 0xde, 0xe9, 0xcb,
        0x54, 0x7b, 0x94, 0x32, 0xa6, 0xc2, 0x23, 0x3d, 0xee, 0x4c, 0x95, 0x0b, 0x42, 0xfa, 0xc3, 0x4e,
        0x08, 0x2e, 0xa1, 0x66, 0x28, 0xd9, 0x24, 0xb2, 0x76, 0x5b, 0xa2, 0x49, 0x6d, 0x8b, 0xd1, 0x25,
        0x72, 0xf8, 0xf6, 0x64, 0x86, 0x68, 0x98, 0x16, 0xd4, 0xa4, 0x5c, 0xcc, 0x5d, 0x65, 0xb6, 0x92,
        0x6c, 0x70, 0x48, 0x50, 0xfd, 0xed, 0xb9, 0xda, 0x5e, 0x15, 0x46, 0x57, 0xa7, 0x8d, 0x9d, 0x84,
        0x90, 0xd8, 0xab, 0x00, 0x8c, 0xbc, 0xd3, 0x0a, 0xf7, 0xe4, 0x58, 0x05, 0xb8, 0xb3, 0x45, 0x06,
        0xd0, 0x2c, 0x1e, 0x8f, 0xca, 0x3f, 0x0f, 0x02, 0xc1, 0xaf, 0xbd, 0x03, 0x01, 0x13, 0x8a, 0x6b,
        0x3a, 0x91, 0x11, 0x41, 0x4f, 0x67, 0xdc, 0xea, 0x97, 0xf2, 0xcf, 0xce, 0xf0, 0xb4, 0xe6, 0x73,
        0x96, 0xac, 0x74, 0x22, 0xe7, 0xad, 0x35, 0x85, 0xe2, 0xf9, 0x37, 0xe8, 0x1c, 0x75, 0xdf, 0x6e,
        0x47, 0xf1, 0x1a, 0x71, 0x1d, 0x29, 0xc5, 0x89, 0x6f, 0xb7, 0x62, 0x0e, 0xaa, 0x18, 0xbe, 0x1b,
        0xfc, 0x56, 0x3e, 0x4b, 0xc6, 0xd2, 0x79, 0x20, 0x9a, 0xdb, 0xc0, 0xfe, 0x78, 0xcd, 0x5a, 0xf4,
        0x1f, 0xdd, 0xa8, 0x33, 0x88, 0x07, 0xc7, 0x31, 0xb1, 0x12, 0x10, 0x59, 0x27, 0x80, 0xec, 0x5f,
        0x60, 0x51, 0x7f, 0xa9, 0x19, 0xb5, 0x4a, 0x0d, 0x2d, 0xe5, 0x7a, 0x9f, 0x93, 0xc9, 0x9c, 0xef,
        0xa0, 0xe0, 0x3b, 0x4d, 0xae, 0x2a, 0xf5, 0xb0, 0xc8, 0xeb, 0xbb, 0x3c, 0x83, 0x53, 0x99, 0x61,
        0x17, 0x2b, 0x04, 0x7e, 0xba, 0x77, 0xd6, 0x26, 0xe1, 0x69, 0x14, 0x63, 0x55, 0x21, 0x0c, 0x7d,
    };
    uint8_t rk_[176] = {};
};

constexpr uint32_t kCommerceAesHandle = 0x89cu;

// Emulates IOAESAccelerator for the macOS 27 FairPlayIOKit device-key handle (0x89c,
// AES-128-CBC with zero 16-byte key, matching ioaes.go).
void emulate_ioaes_cbc(ByteSpan src, ByteSpan iv, uint32_t op, ByteSpan key_data, Bytes &dst,
                       std::array<uint8_t, 16> &out_iv) {
    if (src.empty() || (src.size() % 16) != 0 || iv.size() != 16 || key_data.size() != 40) {
        bail("invalid IOAES parameters");
    }
    uint32_t handle = le32(key_data.data() + 36);
    if (handle < 0x899u || handle > 0x89cu) {
        bail("unsupported IOAES key handle " + hex_u64(handle));
    }
    uint8_t key[16] = {};
    if (handle != kCommerceAesHandle) {
        // Deterministic per-slot 128-bit key for UID/GID slots 0x899..0x89b; 0x89c stays zero_key.
        key[0] = static_cast<uint8_t>(handle & 0xffu);
        key[1] = static_cast<uint8_t>((handle >> 8) & 0xffu);
        key[15] = 0x5au;
    }
    Aes128 aes(key);
    dst.resize(src.size());
    uint8_t chain[16];
    std::memcpy(chain, iv.data(), 16);
    if (op == 0) {
        for (size_t off = 0; off < src.size(); off += 16) {
            uint8_t blk[16];
            for (int i = 0; i < 16; ++i) blk[i] = src.data()[off + i] ^ chain[i];
            aes.encrypt_block(blk, dst.data() + off);
            std::memcpy(chain, dst.data() + off, 16);
        }
        std::memcpy(out_iv.data(), chain, 16);
    } else if (op == 1) {
        std::memcpy(out_iv.data(), src.data() + src.size() - 16, 16);
        for (size_t off = 0; off < src.size(); off += 16) {
            uint8_t dec[16];
            aes.decrypt_block(src.data() + off, dec);
            for (int i = 0; i < 16; ++i) dst[off + i] = dec[i] ^ chain[i];
            std::memcpy(chain, src.data() + off, 16);
        }
    } else {
        bail("unsupported IOAES operation " + std::to_string(op));
    }
}

constexpr uint64_t kFpFakeHandle = UINT64_MAX;
constexpr uint64_t kFpBoolFalseHandle = kFpFakeHandle - 1;
constexpr uint64_t kFpBoolTrueHandle = kFpFakeHandle - 2;
constexpr uint64_t kFpClientIdNumHandle = kFpFakeHandle - 3;
constexpr uint64_t kFpXpcDictType = 0xffff100000000001ULL;
constexpr uint64_t kFpDaemonBase = 0x0000600000000000ULL;
constexpr uint64_t kFpDaemonEntry = kFpDaemonBase + 0x332040ULL;
// Preserve FairPlayIOKit's prelinked 0x510 page offset so ADRP references keep the same slide.
constexpr uint64_t kFpKextBase = 0x0000700000000510ULL;
constexpr uint64_t kFpKernelBase = 0xfffffe0007004000ULL;
constexpr uint64_t kFpKextStart = kFpKextBase + 0x2bca984ULL;
constexpr uint64_t kFpKextSetup = kFpKextBase + 0x2c67e50ULL;
constexpr uint64_t kFpKextInit = kFpKextBase + 0x2bca714ULL;
constexpr uint64_t kFpKextEntry = kFpKextBase + 0x2cf978cULL;
constexpr uint64_t kFpKextRunVersioned = kFpKextBase + 0x2c67130ULL;  // _UeFdbi (selector 21)
constexpr uint64_t kFpKextGetVersion = kFpKextBase + 0x2c66f20ULL;    // _V2F1SYee (selector 22)
constexpr uint64_t kFpKextGetCaps = kFpKextBase + 0x2c68f5cULL;       // _QIWEiU (selector 23)
constexpr uint64_t kFpKextStackProbeAddr = kFpKextBase + 0xb8c028ULL;
constexpr uint64_t kFpKextStackProbeExpected = kFpKextBase + 0x2c66248ULL;

struct FairPlayIoReply {
    Bytes output;
    Bytes indirect;
    int32_t code = 0;
};

using FairPlayIoHandler =
    std::function<FairPlayIoReply(uint32_t selector, const Bytes &input, const Bytes &indirect, size_t out_cap)>;
using FairPlayMachRpcHandler = std::function<Bytes(const Bytes &request, size_t receive_size)>;

class FairPlayShims {
 public:
    static constexpr uint64_t kSlotSize = 16;
    static constexpr uint64_t kMaxTransfer = 64ULL << 20;
    static constexpr uint64_t kOnceDone = 0x4f4e4345ULL;

    struct Allocation {
        uint64_t size = 0;
        uint64_t reserved = 0;
    };
    struct FreeBlock {
        uint64_t address = 0;
        uint64_t size = 0;
    };
    enum class XpcValKind : uint8_t {
        Data = 1,
        Int64 = 2,
        Uint64 = 3,
        Bool = 4,
        String = 5,
    };
    struct XpcEntry {
        std::string key;
        XpcValKind kind = XpcValKind::Data;
        Bytes data;
        int64_t i64 = 0;
        uint64_t u64 = 0;
        bool b = false;
        std::string str;
        uint64_t guest_addr = 0;
    };
    enum class XpcObjKind : uint8_t {
        Dictionary = 0,
        Connection = 1,
        Int64 = 2,
        Uint64 = 3,
        Bool = 4,
        String = 5,
        Data = 6,
    };
    struct XpcObj {
        XpcObjKind kind = XpcObjKind::Dictionary;
        Bytes data;
        uint64_t data_addr = 0;
        bool has_data = false;
        int64_t i64 = 0;
        uint64_t u64 = 0;
        bool b = false;
        std::string str;
        std::vector<XpcEntry> entries;
        std::string service_name;
        bool is_listener = false;
        uint64_t event_handler_block = 0;
        int refs = 1;
        bool pinned = false;
    };

    using ShimFn = std::function<void(const HookContext &, FairPlayShims &)>;
    using XpcSyncHandler =
        std::function<bool(const std::string &service, std::vector<XpcEntry> req, std::vector<XpcEntry> &rep)>;
    struct Entry {
        std::string name;
        ShimFn fn;
    };

    explicit FairPlayShims(bool pause_run_loop)
        : pause_run_loop_(pause_run_loop), trace_shims_(std::getenv("ONEIOS_FP_TRACE_SHIMS") != nullptr) {
        register_memory_services();
        register_platform_services();
    }

    void install(Arm64Engine &engine) {
        if (installed_) bail("FairPlay guest services are already installed");
        engine_ = &engine;
        engine.mem_map(kShimBase, static_cast<size_t>(kShimSize));
        Bytes code(static_cast<size_t>(kShimCodeSize), 0);
        for (size_t slot = 0; slot < code.size(); slot += kSlotSize) store_le32(code.data() + slot, 0xd65f03c0u);
        engine.mem_write(kShimBase, code);
        for (const auto &kv : pending_data_) engine.mem_write(kv.first, kv.second);
        pending_data_.clear();
        installed_ = true;
        engine.add_code_hook(kShimBase, kShimBase + kShimCodeSize - 1,
                             [this](const HookContext &ctx, uint64_t address, uint32_t) {
                                 std::string failure;
                                 try {
                                     dispatch(ctx, address);
                                     return;
                                 } catch (const std::exception &e) {
                                     failure = e.what();
                                 } catch (...) {
                                     failure = "unknown FairPlay guest service failure";
                                 }
                                 if (!fault_) fault_ = std::move(failure);
                                 try {
                                     ctx.stop();
                                 } catch (...) {
                                 }
                             });
    }

    uint64_t resolve(const std::string &name) {
        if (auto it = symbols_.find(name); it != symbols_.end()) return it->second;
        return add_fn(name, [name](const HookContext &, FairPlayShims &) {
            bail("FairPlay guest called unsupported import " + name);
        });
    }

    void set_record_rpc_shims(bool on) { record_rpc_shims_ = on; }
    void set_client_identity(uint64_t fp_client_id, uint32_t pid, uint32_t euid, uint64_t ent_mask = 0ULL) {
        current_fp_client_id_ = fp_client_id ? fp_client_id : 1974055701ULL;
        current_client_pid_ = pid ? pid : 123u;
        current_client_euid_ = euid;
        current_ent_mask_ = ent_mask;
    }
    void clear_rpc_trace() { rpc_trace_.clear(); }
    const std::string &rpc_trace() const { return rpc_trace_; }
    void append_rpc_trace(const std::string &item) {
        if (rpc_trace_.size() >= 900) return;
        if (!rpc_trace_.empty()) rpc_trace_ += ';';
        rpc_trace_ += item;
    }

    void set_host_uuid(const std::array<uint8_t, 16> &uuid) { host_uuid_ = uuid; }
    void set_mac_override(const uint8_t mac[6]) {
        std::memcpy(mac_override_.data(), mac, 6);
        has_mac_override_ = true;
    }
    static std::string canonical_vfs_path(std::string p) {
        while (p.size() > 1 && p.back() == '/') p.pop_back();
        if (p == "/private/var") return "/var";
        if (p.rfind("/private/var/", 0) == 0) return p.substr(8);
        if (p == "/private/tmp") return "/tmp";
        if (p.rfind("/private/tmp/", 0) == 0) return p.substr(8);
        return p;
    }
    bool vfs_host_path(const std::string &guest_path, std::string &out_host) const {
        if (vfs_dir_.empty()) return false;
        std::string c = canonical_vfs_path(guest_path);
        if (c.empty() || c[0] != '/' || c.find('\0') != std::string::npos) return false;
        size_t pos = 1;
        while (pos <= c.size()) {
            size_t slash = c.find('/', pos);
            std::string seg = (slash == std::string::npos) ? c.substr(pos) : c.substr(pos, slash - pos);
            if (seg == "..") return false;
            if (slash == std::string::npos) break;
            pos = slash + 1;
        }
        out_host = vfs_dir_ + c;
        return true;
    }
    static bool ensure_host_dir_recursive(const std::string &dir) {
        if (dir.empty()) return false;
        struct stat st {};
        if (::stat(dir.c_str(), &st) == 0) return S_ISDIR(st.st_mode);
        size_t slash = dir.find_last_of('/');
        if (slash != std::string::npos && slash > 0) {
            if (!ensure_host_dir_recursive(dir.substr(0, slash))) return false;
        }
        if (::mkdir(dir.c_str(), 0700) == 0) return true;
        return errno == EEXIST && ::stat(dir.c_str(), &st) == 0 && S_ISDIR(st.st_mode);
    }
    void persist_vfs_file(const std::string &guest_path, const Bytes &data) const {
        std::string host;
        if (!vfs_host_path(guest_path, host)) return;
        size_t slash = host.find_last_of('/');
        if (slash != std::string::npos && slash > 0) {
            if (!ensure_host_dir_recursive(host.substr(0, slash))) return;
        }
        std::string tmp = host + ".tmp." + std::to_string(static_cast<unsigned long>(::getpid()));
        int fd = ::open(tmp.c_str(), O_WRONLY | O_CREAT | O_TRUNC | O_CLOEXEC, 0600);
        if (fd < 0) return;
        size_t off = 0;
        bool ok = true;
        while (off < data.size()) {
            ssize_t w = ::write(fd, data.data() + off, data.size() - off);
            if (w < 0 && errno == EINTR) continue;
            if (w <= 0) {
                ok = false;
                break;
            }
            off += static_cast<size_t>(w);
        }
        if (ok) (void)::fchmod(fd, 0600);
        ::close(fd);
        if (!ok || ::rename(tmp.c_str(), host.c_str()) != 0) {
            (void)::unlink(tmp.c_str());
        }
    }
    void remove_persisted_vfs_file(const std::string &guest_path) const {
        std::string host;
        if (!vfs_host_path(guest_path, host)) return;
        (void)::unlink(host.c_str());
    }
    void load_vfs_dir_recursive(const std::string &host_dir, const std::string &guest_prefix) {
        DIR *d = ::opendir(host_dir.c_str());
        if (!d) return;
        struct dirent *de = nullptr;
        while ((de = ::readdir(d)) != nullptr) {
            const char *name = de->d_name;
            if (!name || name[0] == '\0' || std::strcmp(name, ".") == 0 || std::strcmp(name, "..") == 0) continue;
            std::string hpath = host_dir + "/" + name;
            std::string gpath = canonical_vfs_path(guest_prefix + "/" + name);
            struct stat st {};
            if (::lstat(hpath.c_str(), &st) != 0) continue;
            if (S_ISDIR(st.st_mode)) {
                vfs_dirs_.insert(gpath);
                load_vfs_dir_recursive(hpath, gpath);
            } else if (S_ISREG(st.st_mode) && st.st_size >= 0 && st.st_size <= (4LL << 20)) {
                // Skip orphaned temporary files from interrupted writes.
                std::string nstr(name);
                if (nstr.find(".tmp.") != std::string::npos) continue;
                int fd = ::open(hpath.c_str(), O_RDONLY | O_CLOEXEC);
                if (fd < 0) continue;
                Bytes buf(static_cast<size_t>(st.st_size));
                size_t got = 0;
                bool ok = true;
                while (got < buf.size()) {
                    ssize_t r = ::read(fd, buf.data() + got, buf.size() - got);
                    if (r < 0 && errno == EINTR) continue;
                    if (r <= 0) {
                        ok = false;
                        break;
                    }
                    got += static_cast<size_t>(r);
                }
                ::close(fd);
                if (ok) adi_files_[gpath] = std::move(buf);
            }
        }
        ::closedir(d);
    }
    void set_vfs_dir(const std::string &dir_path) {
        std::string clean = dir_path;
        while (clean.size() > 1 && clean.back() == '/') clean.pop_back();
        if (clean.empty()) return;
        if (!ensure_host_dir_recursive(clean)) {
            bail("cannot create FairPlay VFS directory: " + clean);
        }
        vfs_dir_ = std::move(clean);
        load_vfs_dir_recursive(vfs_dir_, "");
    }
    void seed_vfs_file(const std::string &guest_path, ByteSpan data) {
        std::string c = canonical_vfs_path(guest_path);
        if (c.empty() || c[0] != '/') bail("invalid FairPlay VFS guest path");
        if (data.size() > (4u << 20)) bail("FairPlay VFS seed file exceeds 4 MiB limit");
        size_t slash = c.find_last_of('/');
        if (slash != std::string::npos && slash > 0) {
            vfs_dirs_.insert(c.substr(0, slash));
        }
        Bytes copy(data.begin(), data.end());
        persist_vfs_file(c, copy);
        adi_files_[std::move(c)] = std::move(copy);
    }
    size_t vfs_file_count() const { return adi_files_.size(); }
    void set_fairplay_handler(FairPlayIoHandler h) { fairplay_handler_ = std::move(h); }
    void set_mach_rpc_handler(FairPlayMachRpcHandler h) { mach_rpc_handler_ = std::move(h); }
    void set_xpc_sync_handler(XpcSyncHandler h) { xpc_sync_handler_ = std::move(h); }

    bool paused_run_loop() const { return paused_run_loop_; }
    void reset_call_state() {
        fault_.reset();
        paused_run_loop_ = false;
    }
    std::optional<std::string> take_fault() {
        std::optional<std::string> f = std::move(fault_);
        fault_.reset();
        return f;
    }
    struct CfMachPortEntry {
        uint64_t handle = 0;
        uint32_t port = 0;
        uint64_t callback = 0;
        uint64_t info = 0;
    };

    const CfMachPortEntry *lookup_mach_port(uint32_t port) const {
        auto it = cf_port_by_num_.find(port);
        return it != cf_port_by_num_.end() ? &it->second : nullptr;
    }

    uint64_t mach_port_callback() const { return mach_port_callback_; }
    uint64_t mach_port_info() const { return mach_port_info_; }
    void clear_mach_reply() { mach_message_reply_.clear(); }
    const Bytes &mach_reply() const { return mach_message_reply_; }
    uint64_t xpc_listener_conn() const { return xpc_listener_conn_; }
    uint64_t xpc_event_handler(uint64_t conn) const {
        auto it = xpc_objects_.find(conn);
        return it != xpc_objects_.end() ? it->second.event_handler_block : 0ULL;
    }
    uint64_t new_xpc_connection(const std::string &name, bool is_listener, bool pinned) {
        uint64_t id = ++xpc_next_;
        XpcObj obj;
        obj.kind = XpcObjKind::Connection;
        obj.service_name = name;
        obj.is_listener = is_listener;
        obj.pinned = pinned;
        xpc_objects_.emplace(id, std::move(obj));
        return id;
    }
    uint64_t new_xpc_dict_with_entries(std::vector<XpcEntry> entries) {
        uint64_t id = ++xpc_next_;
        XpcObj obj;
        obj.kind = XpcObjKind::Dictionary;
        obj.entries = std::move(entries);
        xpc_objects_.emplace(id, std::move(obj));
        return id;
    }
    void release_xpc_object_host(Arm64Engine &eng, uint64_t id) {
        auto it = xpc_objects_.find(id);
        if (it == xpc_objects_.end() || it->second.pinned) return;
        if (it->second.data_addr != 0 && is_allocated(it->second.data_addr)) {
            release_host(eng, it->second.data_addr);
            it->second.data_addr = 0;
        }
        for (auto &e : it->second.entries) {
            if (e.guest_addr != 0 && is_allocated(e.guest_addr)) {
                release_host(eng, e.guest_addr);
                e.guest_addr = 0;
            }
        }
        xpc_objects_.erase(it);
    }
    void clear_xpc_reply() {
        has_xpc_reply_ = false;
        xpc_reply_entries_.clear();
    }
    bool has_xpc_reply() const { return has_xpc_reply_; }
    const std::vector<XpcEntry> &xpc_reply_entries() const { return xpc_reply_entries_; }
    std::vector<std::pair<uint64_t, uint64_t>> take_spawned_threads() {
        auto out = std::move(spawned_threads_);
        spawned_threads_.clear();
        return out;
    }
    bool is_allocated(uint64_t address) const { return allocations_.count(address) > 0; }
    void release_host(Arm64Engine &eng, uint64_t address) {
        auto it = allocations_.find(address);
        if (it == allocations_.end()) return;
        Allocation alloc = it->second;
        write_zeros(eng, address, alloc.reserved);
        allocations_.erase(it);
        free_blocks_.push_back(FreeBlock{address, alloc.reserved});
        std::sort(free_blocks_.begin(), free_blocks_.end(),
                  [](const FreeBlock &a, const FreeBlock &b) { return a.address < b.address; });
        std::vector<FreeBlock> merged;
        merged.reserve(free_blocks_.size());
        for (const FreeBlock &blk : free_blocks_) {
            if (!merged.empty() && merged.back().address + merged.back().size == blk.address) {
                merged.back().size += blk.size;
            } else {
                merged.push_back(blk);
            }
        }
        while (!merged.empty()) {
            const FreeBlock &last = merged.back();
            if (last.address + last.size != kHeapBase + heap_cursor_) break;
            heap_cursor_ -= last.size;
            merged.pop_back();
        }
        free_blocks_ = std::move(merged);
    }

    uint64_t allocate(uint64_t size) {
        if (size > kMaxTransfer) bail("FairPlay guest allocation exceeds limit");
        uint64_t reserved = (std::max<uint64_t>(size, 1) + 15) & ~uint64_t(15);
        for (size_t i = 0; i < free_blocks_.size(); ++i) {
            FreeBlock &blk = free_blocks_[i];
            if (blk.size < reserved) continue;
            uint64_t addr = blk.address;
            blk.address += reserved;
            blk.size -= reserved;
            if (blk.size == 0) free_blocks_.erase(free_blocks_.begin() + static_cast<std::ptrdiff_t>(i));
            allocations_[addr] = Allocation{size, reserved};
            return addr;
        }
        if (reserved > (kHeapSize > heap_cursor_ ? kHeapSize - heap_cursor_ : 0)) bail("FairPlay guest heap exhausted");
        uint64_t addr = kHeapBase + heap_cursor_;
        heap_cursor_ += reserved;
        allocations_[addr] = Allocation{size, reserved};
        return addr;
    }

    uint64_t allocate_aligned(uint64_t size, uint64_t alignment) {
        if (size > kMaxTransfer) bail("FairPlay guest allocation exceeds limit");
        if (alignment == 0 || (alignment & (alignment - 1)) != 0) bail("invalid allocation alignment");
        uint64_t reserved = (std::max<uint64_t>(size, 1) + (alignment - 1)) & ~(alignment - 1);
        uint64_t cursor = (heap_cursor_ + (alignment - 1)) & ~(alignment - 1);
        if (cursor > kHeapSize || reserved > kHeapSize - cursor) bail("FairPlay guest heap exhausted");
        uint64_t addr = kHeapBase + cursor;
        heap_cursor_ = cursor + reserved;
        allocations_[addr] = Allocation{size, reserved};
        return addr;
    }

 private:
    uint64_t add_fn(const std::string &name, ShimFn fn) {
        if (auto it = symbols_.find(name); it != symbols_.end()) return it->second;
        uint64_t end = 0;
        if (__builtin_add_overflow(code_cursor_, kSlotSize, &end) || end > kShimBase + kShimCodeSize) {
            bail("FairPlay guest service code area is full");
        }
        uint64_t addr = code_cursor_;
        code_cursor_ = end;
        symbols_.emplace(name, addr);
        entries_.push_back(Entry{name, std::move(fn)});
        return addr;
    }

    void add_aliases(std::initializer_list<const char *> names, ShimFn fn) {
        for (const char *n : names) add_fn(n, fn);
    }

    uint64_t add_data(const std::string &name, ByteSpan bytes) {
        if (auto it = symbols_.find(name); it != symbols_.end()) return it->second;
        uint64_t addr = (data_cursor_ + 7) & ~uint64_t(7);
        uint64_t end = 0;
        if (__builtin_add_overflow(addr, static_cast<uint64_t>(std::max<size_t>(bytes.size(), 8)), &end) ||
            end > kShimBase + kShimSize) {
            bail("FairPlay guest service data area is full");
        }
        data_cursor_ = end;
        symbols_.emplace(name, addr);
        if (installed_ && engine_) {
            engine_->mem_write(addr, bytes);
        } else {
            pending_data_.emplace_back(addr, Bytes(bytes.begin(), bytes.end()));
        }
        return addr;
    }

    static uint64_t arg(const HookContext &ctx, int index) {
        if (index >= 0 && index < 8) return ctx.reg_read(kRegX0 + index);
        if (index < 0) bail("negative guest argument index");
        uint64_t sp = ctx.reg_read(kRegSp);
        Bytes b = ctx.mem_read(sp + static_cast<uint64_t>(index - 8) * 8, 8);
        return le64(b.data());
    }

    static uint32_t rd32(const HookContext &ctx, uint64_t addr) {
        Bytes b = ctx.mem_read(addr, 4);
        return le32(b.data());
    }

    static uint64_t rd64(const HookContext &ctx, uint64_t addr) {
        Bytes b = ctx.mem_read(addr, 8);
        return le64(b.data());
    }

    static void wr32(const HookContext &ctx, uint64_t addr, uint32_t val) {
        uint8_t b[4];
        store_le32(b, val);
        ctx.mem_write(addr, ByteSpan(b, 4));
    }

    static void wr64(const HookContext &ctx, uint64_t addr, uint64_t val) {
        uint8_t b[8];
        store_le64(b, val);
        ctx.mem_write(addr, ByteSpan(b, 8));
    }

    static std::string read_cstr(const HookContext &ctx, uint64_t addr) {
        constexpr uint64_t kLimit = 4096;
        std::string out;
        uint64_t off = 0;
        while (off < kLimit) {
            uint64_t pos = 0;
            if (__builtin_add_overflow(addr, off, &pos)) bail("guest string address overflows");
            uint64_t page_left = 4096 - (pos & 4095);
            uint64_t count = std::min(page_left, kLimit - off);
            Bytes chunk = ctx.mem_read(pos, static_cast<size_t>(count));
            for (uint8_t c : chunk) {
                if (c == 0) return out;
                out.push_back(static_cast<char>(c));
            }
            off += count;
        }
        bail("guest string exceeds 4096 bytes");
    }

    static size_t checked_sz(uint64_t v) {
        if (v > kMaxTransfer) bail("FairPlay guest transfer size exceeds limit");
        return static_cast<size_t>(v);
    }

    void release(const HookContext &ctx, uint64_t address) {
        auto it = allocations_.find(address);
        if (it == allocations_.end()) bail("free unknown pointer " + hex_u64(address));
        Allocation alloc = it->second;
        write_zeros(ctx, address, alloc.reserved);
        allocations_.erase(it);
        free_blocks_.push_back(FreeBlock{address, alloc.reserved});
        std::sort(free_blocks_.begin(), free_blocks_.end(),
                  [](const FreeBlock &a, const FreeBlock &b) { return a.address < b.address; });
        std::vector<FreeBlock> merged;
        merged.reserve(free_blocks_.size());
        for (const FreeBlock &blk : free_blocks_) {
            if (!merged.empty() && merged.back().address + merged.back().size == blk.address) {
                merged.back().size += blk.size;
            } else {
                merged.push_back(blk);
            }
        }
        while (!merged.empty()) {
            const FreeBlock &last = merged.back();
            if (last.address + last.size != kHeapBase + heap_cursor_) break;
            heap_cursor_ -= last.size;
            merged.pop_back();
        }
        free_blocks_ = std::move(merged);
    }

    void invoke_callback(const HookContext &ctx, uint64_t initializer) {
        uint64_t ret = ctx.reg_read(kRegX30);
        uint64_t completion = symbols_.at("callback.complete");
        callback_returns_.push_back(ret);
        ctx.reg_write(kRegX30, completion);
        ctx.reg_write(kRegPc, initializer);
    }

    uint64_t new_xpc_object(const Bytes *data, bool pinned = false) {
        uint64_t id = ++xpc_next_;
        XpcObj obj;
        if (data) {
            obj.data = *data;
            obj.has_data = true;
        }
        obj.pinned = pinned;
        xpc_objects_.emplace(id, std::move(obj));
        return id;
    }

    void release_xpc_object(const HookContext &ctx, uint64_t id) {
        auto it = xpc_objects_.find(id);
        if (it == xpc_objects_.end() || it->second.pinned) return;
        if (it->second.data_addr != 0) {
            try {
                release(ctx, it->second.data_addr);
            } catch (...) {
            }
            it->second.data_addr = 0;
        }
        for (auto &e : it->second.entries) {
            if (e.guest_addr != 0 && is_allocated(e.guest_addr)) {
                try {
                    release(ctx, e.guest_addr);
                } catch (...) {
                }
                e.guest_addr = 0;
            }
        }
        xpc_objects_.erase(it);
    }

    static bool is_adi_state_path(const std::string &path) { return path == "/var/db/fpsd/adi/adi.pb"; }

    uint64_t create_kernel_buffer_descriptor(const HookContext &ctx, uint64_t buffer, uint64_t capacity) {
        if (buffer_vtable_ == 0) {
            uint64_t unhandled = add_fn("$IOBufferMemoryDescriptor.unhandled", [](const HookContext &c, FairPlayShims &) {
                bail("unsupported IOMemoryDescriptor virtual method from " + hex_u64(c.reg_read(kRegX30)));
            });
            uint64_t prepare = add_fn("$IOBufferMemoryDescriptor.prepare", [](const HookContext &c, FairPlayShims &) {
                uint64_t desc = arg(c, 0);
                uint64_t buf = rd64(c, desc + 8);
                uint64_t cap = rd64(c, desc + 16);
                c.reg_write(kRegX0, (buf == 0 || cap == 0 || cap > kMaxTransfer) ? 3ULL : 0ULL);
            });
            uint64_t complete =
                add_fn("$IOBufferMemoryDescriptor.complete", [](const HookContext &c, FairPlayShims &) { c.reg_write(kRegX0, 0); });
            uint64_t address_fn = add_fn("$IOBufferMemoryDescriptor.getVirtualAddress",
                                         [](const HookContext &c, FairPlayShims &) {
                                             uint64_t desc = arg(c, 0);
                                             c.reg_write(kRegX0, rd64(c, desc + 8));
                                         });
            auto xfer = [](const HookContext &c, bool is_write) {
                uint64_t desc = arg(c, 0);
                uint64_t off = arg(c, 1);
                uint64_t addr = arg(c, 2);
                uint64_t len = arg(c, 3);
                uint64_t buf = rd64(c, desc + 8);
                uint64_t cap = rd64(c, desc + 16);
                if (off > cap || len > cap - off || len > kMaxTransfer) {
                    c.reg_write(kRegX0, 0);
                    return;
                }
                uint64_t src = is_write ? addr : (buf + off);
                uint64_t dst = is_write ? (buf + off) : addr;
                Bytes data = c.mem_read(src, static_cast<size_t>(len));
                c.mem_write(dst, data);
                c.reg_write(kRegX0, len);
            };
            uint64_t read_fn =
                add_fn("$IOMemoryDescriptor.readBytes", [xfer](const HookContext &c, FairPlayShims &) { xfer(c, false); });
            uint64_t write_fn =
                add_fn("$IOMemoryDescriptor.writeBytes", [xfer](const HookContext &c, FairPlayShims &) { xfer(c, true); });
            uint64_t release_fn =
                add_fn("$IOBufferMemoryDescriptor.release", [](const HookContext &c, FairPlayShims &) { c.reg_write(kRegX0, 0); });
            Bytes vtable(0x1000, 0);
            for (size_t off = 0; off < vtable.size(); off += 8) store_le64(vtable.data() + off, unhandled);
            store_le64(vtable.data() + 0x28, release_fn);
            store_le64(vtable.data() + 0xc8, read_fn);
            store_le64(vtable.data() + 0xd0, write_fn);
            store_le64(vtable.data() + 0xd8, prepare);
            store_le64(vtable.data() + 0xe0, complete);
            store_le64(vtable.data() + 0x148, address_fn);
            store_le64(vtable.data() + 0x218, prepare);
            store_le64(vtable.data() + 0x220, complete);
            store_le64(vtable.data() + 0x308, address_fn);
            buffer_vtable_ = add_data("kernel.iobuffer.vtable", vtable);
        }
        uint64_t desc = allocate(24);
        wr64(ctx, desc, buffer_vtable_);
        wr64(ctx, desc + 8, buffer);
        wr64(ctx, desc + 16, capacity);
        return desc;
    }

    void register_memory_services() {
        add_aliases({"_malloc", "_IOMalloc", "_IOMallocData"},
                    [](const HookContext &ctx, FairPlayShims &s) { ctx.reg_write(kRegX0, s.allocate(arg(ctx, 0))); });
        add_fn("_IOMallocAligned", [](const HookContext &ctx, FairPlayShims &s) {
            ctx.reg_write(kRegX0, s.allocate_aligned(arg(ctx, 0), arg(ctx, 1)));
        });
        add_fn("_IOMallocTypeImpl", [](const HookContext &ctx, FairPlayShims &s) {
            uint64_t view = arg(ctx, 0);
            uint32_t sz = rd32(ctx, view + 44) & 0x00ffffffu;
            ctx.reg_write(kRegX0, s.allocate(sz));
        });
        add_aliases({"_IOMallocTypeVarImpl", "_OSObject_typed_operator_new"},
                    [](const HookContext &ctx, FairPlayShims &s) { ctx.reg_write(kRegX0, s.allocate(arg(ctx, 1))); });
        add_aliases({"_IOLockAlloc", "_IORWLockAlloc"}, [](const HookContext &ctx, FairPlayShims &s) {
            uint64_t p = s.allocate(8);
            wr64(ctx, p, 0);
            ctx.reg_write(kRegX0, p);
        });
        add_fn("_malloc_good_size", [](const HookContext &ctx, FairPlayShims &) {
            uint64_t sz = std::max<uint64_t>(arg(ctx, 0), 1);
            ctx.reg_write(kRegX0, (sz + 15) & ~uint64_t(15));
        });
        add_fn("_malloc_size", [](const HookContext &ctx, FairPlayShims &s) {
            auto it = s.allocations_.find(arg(ctx, 0));
            ctx.reg_write(kRegX0, it == s.allocations_.end() ? 0ULL : it->second.reserved);
        });
        add_fn("_calloc", [](const HookContext &ctx, FairPlayShims &s) {
            uint64_t count = arg(ctx, 0), elem = arg(ctx, 1), total = 0;
            if (__builtin_mul_overflow(count, elem, &total)) bail("calloc overflow");
            uint64_t p = s.allocate(total);
            if (total != 0) write_zeros(ctx, p, total);
            ctx.reg_write(kRegX0, p);
        });
        add_aliases({"_realloc", "_reallocf"}, [](const HookContext &ctx, FairPlayShims &s) {
            uint64_t old = arg(ctx, 0), sz = arg(ctx, 1);
            if (old == 0) {
                ctx.reg_write(kRegX0, s.allocate(sz));
                return;
            }
            auto it = s.allocations_.find(old);
            if (it == s.allocations_.end()) bail("realloc unknown pointer " + hex_u64(old));
            Allocation prev = it->second;
            if (sz <= prev.reserved) {
                it->second.size = sz;
                ctx.reg_write(kRegX0, old);
                return;
            }
            uint64_t p = s.allocate(sz);
            Bytes bytes = ctx.mem_read(old, static_cast<size_t>(prev.size));
            ctx.mem_write(p, bytes);
            s.release(ctx, old);
            ctx.reg_write(kRegX0, p);
        });
        add_aliases({"_free", "_IOFree", "_IOFreeAligned", "_IOFreeData", "_IOLockFree", "_IORWLockFree",
                     "_OSObject_typed_operator_delete"},
                    [](const HookContext &ctx, FairPlayShims &s) {
                        uint64_t p = arg(ctx, 0);
                        if (p != 0) {
                            if (s.is_allocated(p)) {
                                s.release(ctx, p);
                            } else {
                                std::fprintf(stderr, "sapd[fairplay]: ignoring free of unknown pointer %s\n",
                                             hex_u64(p).c_str());
                            }
                        }
                        ctx.reg_write(kRegX0, 0);
                    });
        add_aliases({"_IOFreeTypeImpl", "_IOFreeTypeVarImpl"}, [](const HookContext &ctx, FairPlayShims &s) {
            uint64_t p = arg(ctx, 1);
            if (p != 0) {
                if (s.is_allocated(p)) {
                    s.release(ctx, p);
                } else {
                    std::fprintf(stderr, "sapd[fairplay]: ignoring typed free of unknown pointer %s\n",
                                 hex_u64(p).c_str());
                }
            }
            ctx.reg_write(kRegX0, 0);
        });
        add_fn("_mmap", [](const HookContext &ctx, FairPlayShims &s) {
            uint64_t len = arg(ctx, 1);
            try {
                uint64_t p = s.allocate_aligned(len, 4096);
                write_zeros(ctx, p, len);
                ctx.reg_write(kRegX0, p);
            } catch (...) {
                ctx.reg_write(kRegX0, UINT64_MAX);
            }
        });
        add_fn("_munmap", [](const HookContext &ctx, FairPlayShims &s) {
            try {
                s.release(ctx, arg(ctx, 0));
                ctx.reg_write(kRegX0, 0);
            } catch (...) {
                ctx.reg_write(kRegX0, UINT64_MAX);
            }
        });
        add_fn("_vm_allocate", [](const HookContext &ctx, FairPlayShims &s) {
            uint64_t field = arg(ctx, 1), sz = arg(ctx, 2);
            try {
                uint64_t p = s.allocate_aligned(sz, 4096);
                write_zeros(ctx, p, sz);
                wr64(ctx, field, p);
                ctx.reg_write(kRegX0, 0);
            } catch (...) {
                ctx.reg_write(kRegX0, 3);
            }
        });
        add_fn("_vm_deallocate", [](const HookContext &ctx, FairPlayShims &s) {
            try {
                s.release(ctx, arg(ctx, 1));
                ctx.reg_write(kRegX0, 0);
            } catch (...) {
                ctx.reg_write(kRegX0, 1);
            }
        });
        add_aliases({"_memcpy", "_memmove"}, [](const HookContext &ctx, FairPlayShims &) {
            uint64_t dst = arg(ctx, 0), src = arg(ctx, 1), len = arg(ctx, 2);
            size_t n = checked_sz(len);
            if (n != 0) {
                Bytes b = ctx.mem_read(src, n);
                ctx.mem_write(dst, b);
            }
            ctx.reg_write(kRegX0, dst);
        });
        add_fn("___memcpy_chk", [](const HookContext &ctx, FairPlayShims &) {
            uint64_t dst = arg(ctx, 0), src = arg(ctx, 1), len = arg(ctx, 2), cap = arg(ctx, 3);
            if (len > cap) bail("checked copy exceeds destination");
            size_t n = checked_sz(len);
            if (n != 0) {
                Bytes b = ctx.mem_read(src, n);
                ctx.mem_write(dst, b);
            }
            ctx.reg_write(kRegX0, dst);
        });
        add_fn("_memset", [](const HookContext &ctx, FairPlayShims &) {
            uint64_t dst = arg(ctx, 0), val = arg(ctx, 1), len = arg(ctx, 2);
            size_t n = checked_sz(len);
            if (n != 0) {
                Bytes b(n, static_cast<uint8_t>(val & 0xffu));
                ctx.mem_write(dst, b);
            }
            ctx.reg_write(kRegX0, dst);
        });
        add_fn("___memset_chk", [](const HookContext &ctx, FairPlayShims &) {
            uint64_t dst = arg(ctx, 0), val = arg(ctx, 1), len = arg(ctx, 2), cap = arg(ctx, 3);
            if (len > cap) bail("checked fill exceeds destination");
            size_t n = checked_sz(len);
            if (n != 0) {
                Bytes b(n, static_cast<uint8_t>(val & 0xffu));
                ctx.mem_write(dst, b);
            }
            ctx.reg_write(kRegX0, dst);
        });
        add_aliases({"___bzero", "_bzero"}, [](const HookContext &ctx, FairPlayShims &) {
            uint64_t dst = arg(ctx, 0), len = arg(ctx, 1);
            size_t n = checked_sz(len);
            if (n != 0) write_zeros(ctx, dst, n);
            ctx.reg_write(kRegX0, dst);
        });
        add_fn("_memcmp", [](const HookContext &ctx, FairPlayShims &) {
            size_t n = checked_sz(arg(ctx, 2));
            if (n == 0) {
                ctx.reg_write(kRegX0, 0);
                return;
            }
            Bytes a = ctx.mem_read(arg(ctx, 0), n);
            Bytes b = ctx.mem_read(arg(ctx, 1), n);
            int cmp = std::memcmp(a.data(), b.data(), n);
            ctx.reg_write(kRegX0, static_cast<uint64_t>(static_cast<int64_t>(cmp)));
        });
        add_fn("_strcmp", [](const HookContext &ctx, FairPlayShims &) {
            std::string a = read_cstr(ctx, arg(ctx, 0));
            std::string b = read_cstr(ctx, arg(ctx, 1));
            int cmp = a < b ? -1 : (a > b ? 1 : 0);
            ctx.reg_write(kRegX0, static_cast<uint64_t>(static_cast<int64_t>(cmp)));
        });
        add_fn("_strncmp", [](const HookContext &ctx, FairPlayShims &) {
            uint64_t left = arg(ctx, 0), right = arg(ctx, 1), len = arg(ctx, 2);
            (void)checked_sz(len);
            for (uint64_t off = 0; off < len;) {
                uint64_t la = left + off, ra = right + off;
                uint64_t chunk = std::min({len - off, 4096 - (la & 4095), 4096 - (ra & 4095)});
                Bytes a = ctx.mem_read(la, static_cast<size_t>(chunk));
                Bytes b = ctx.mem_read(ra, static_cast<size_t>(chunk));
                for (size_t i = 0; i < a.size(); ++i) {
                    if (a[i] != b[i]) {
                        ctx.reg_write(kRegX0, static_cast<uint64_t>(static_cast<int64_t>(int(a[i]) - int(b[i]))));
                        return;
                    }
                    if (a[i] == 0) {
                        ctx.reg_write(kRegX0, 0);
                        return;
                    }
                }
                off += chunk;
            }
            ctx.reg_write(kRegX0, 0);
        });
        add_fn("_strlen", [](const HookContext &ctx, FairPlayShims &) {
            ctx.reg_write(kRegX0, read_cstr(ctx, arg(ctx, 0)).size());
        });
        add_fn("_strnlen", [](const HookContext &ctx, FairPlayShims &) {
            uint64_t addr = arg(ctx, 0), limit = arg(ctx, 1);
            if (limit > kMaxTransfer) bail("strnlen limit exceeds maximum");
            for (uint64_t off = 0; off < limit;) {
                uint64_t chunk = std::min(limit - off, 4096 - ((addr + off) & 4095));
                Bytes b = ctx.mem_read(addr + off, static_cast<size_t>(chunk));
                for (size_t i = 0; i < b.size(); ++i) {
                    if (b[i] == 0) {
                        ctx.reg_write(kRegX0, off + i);
                        return;
                    }
                }
                off += chunk;
            }
            ctx.reg_write(kRegX0, limit);
        });
    }

    void register_platform_services() {
        auto ret_const = [](uint64_t v) -> ShimFn {
            return [v](const HookContext &ctx, FairPlayShims &) { ctx.reg_write(kRegX0, v); };
        };
        auto ret_unchanged = [](const HookContext &, FairPlayShims &) {};

        add_aliases({"_CFBundleGetMainBundle", "_CFUUIDCreateString",
                     "_IORegistryEntrySearchCFProperty", "_getenv", "_pthread_self",
                     "_CFFileDescriptorEnableCallBacks", "_CFFileDescriptorInvalidate", "_CFFileSecuritySetMode",
                     "_CFRunLoopAddSource", "_CFURLCopyResourcePropertyForKey", "_CFURLSetResourcePropertyForKey",
                     "_CSBackupIsItemExcluded", "_CSBackupSetItemExcluded", "_IOObjectRelease", "_IOLockLock",
                     "_IOLockUnlock", "_IOLockWakeup", "_IORWLockRead", "_IORWLockWrite", "_IORWLockUnlock",
                     "_lck_mtx_lock", "_lck_mtx_unlock", "_lck_rw_lock_exclusive", "_lck_rw_unlock_exclusive",
                     "_chmod", "_fchmod", "_fcntl", "_fcntl$UNIX2003", "_kevent",
                     "_lockf", "_pthread_mutex_lock", "_pthread_mutex_unlock", "_pthread_mutex_init",
                     "_pthread_mutex_destroy", "_pthread_rwlock_init", "_pthread_rwlock_init$UNIX2003",
                     "_pthread_rwlock_destroy", "_pthread_rwlock_rdlock", "_pthread_rwlock_rdlock$UNIX2003",
                     "_pthread_rwlock_unlock", "_pthread_rwlock_unlock$UNIX2003", "_pthread_rwlock_wrlock",
                     "_pthread_rwlock_wrlock$UNIX2003", "_pthread_set_qos_class_self_np", "_pthread_detach",
                     "_CFRunLoopStop", "_getpid", "_getuid", "_geteuid", "_getgid", "_getegid",
                     "_setuid", "_setgid", "_initgroups",
                     "_sandbox_init", "_sandbox_init_with_parameters", "_opendir", "_opendir$INODE64",
                     "_readdir", "_readdir$INODE64", "_closedir", "_notify_post", "_ptrace", "_sched_yield", "_signal",
                     "_umask", "_os_release", "_xpc_connection_activate", "_xpc_connection_cancel",
                     "_xpc_connection_resume", "_xpc_connection_set_target_queue",
                     "_xpc_transaction_begin", "_xpc_transaction_end", "_IOLog",
                     "_dispatch_semaphore_wait", "_dispatch_semaphore_signal", "_dispatch_group_enter",
                     "_dispatch_group_leave", "_dispatch_group_wait", "_dispatch_source_set_timer",
                     "_dispatch_source_set_event_handler", "_dispatch_resume", "_dispatch_release",
                     "_dispatch_time", "_dispatch_after", "_dispatch_set_target_queue",
                     "_MAEIssueDCRTMacOSWithCompletion", "_xpc_activity_register",
                     "_xpc_set_event_stream_handler", "_xpc_activity_set_state",
                     "__Block_object_dispose", "__Block_object_assign", "__Block_release", "_Block_release",
                     "_IOLogv", "_notify_cancel", "_atexit", "_audit_token_to_euid", "_mach_msg_destroy",
                     "_mach_msg_destroy_from_kernel_proper", "_mach_port_deallocate", "_mach_port_insert_right",
                     "_mig_dealloc_reply_port", "_mig_deallocate", "_mig_put_reply_port", "_os_log_impl",
                     "__os_log_impl", "_xpc_add_bundle", "_voucher_mach_msg_set",
                     "_bootpolicy_default_policy_volume_path_value",
                     "_bootpolicy_root_volume_uuid_value", "_objc_autoreleasePoolPop", "_objc_release",
                     "_objc_alloc", "_objc_msgSendSuper2", "_objc_opt_isKindOfClass",
                     "_SecCertificateCreateWithData", "_SecCertificateCopyProperties",
                     "_SecCertificateCopySubjectPublicKeyInfoSHA256Digest", "_SecCmsMessageContentLevelCount",
                     "_SecCmsMessageContentLevel", "_SecCmsMessageGetContent", "_SecCmsMessageDestroy",
                     "_SecCmsContentInfoGetContent", "_SecCmsContentInfoGetContentTypeTag",
                     "_SecCmsSignedDataGetCertificateList", "_SecPolicyCreateWithProperties",
                     "_SecCmsDecoderDestroy"},
                    ret_const(0));
        add_aliases({"_SecCmsDecoderCreate", "_SecCmsDecoderUpdate", "_SecCmsDecoderFinish",
                     "_SecTrustCreateWithCertificates", "_SecTrustSetPolicies", "_SecTrustSetAnchorCertificates",
                     "_SecTrustSetAnchorCertificatesOnly", "_SecTrustSetVerifyDate", "_SecTrustEvaluate"},
                    ret_const(static_cast<uint64_t>(static_cast<uint32_t>(-50))));
        add_aliases({"_CFFileDescriptorCreate", "_CFFileDescriptorCreateRunLoopSource",
                     "_CFMachPortCreateRunLoopSource", "_CFRunLoopGetCurrent", "_CFRunLoopGetMain",
                     "_CFURLCreateFromFileSystemRepresentation", "_DADiskCopyDescription", "_DADiskCreateFromBSDName",
                     "_DASessionCreate", "_dispatch_get_global_queue",
                     "_dispatch_queue_create", "_dispatch_queue_create_with_target", "_os_transaction_create",
                     "_dispatch_semaphore_create", "_dispatch_group_create", "_dispatch_source_create",
                     "_xpc_connection_create", "_SecTaskCreateWithAuditToken",
                     "_IOServiceMatching", "_IOBSDNameMatching"},
                    ret_const(kFpFakeHandle));
        add_aliases({"_IORegistryEntryFromPath"}, ret_const(1));
        add_aliases({"_CFNumberGetTypeID", "_IOServiceGetMatchingService", "_mig_get_reply_port",
                     "_os_log_type_enabled", "_objc_autoreleasePoolPush", "__set_user_dir_suffix"},
                    ret_const(1));
        add_aliases({"_CFStringGetTypeID"}, ret_const(2));
        add_aliases({"_CFDictionaryGetTypeID"}, ret_const(3));
        add_aliases({"_CFBooleanGetTypeID"}, ret_const(4));
        add_aliases({"_CFDataGetTypeID"}, ret_const(5));
        add_aliases({"_CFArrayGetTypeID"}, ret_const(6));
        add_aliases({"_CFFileDescriptorGetNativeDescriptor"}, ret_const(6));
        add_aliases({"_CFStringGetSystemEncoding"}, ret_const(0x08000100u));
        add_aliases({"_statfs", "_statfs$INODE64", "_sysctl"}, ret_const(UINT64_MAX));
        add_aliases({"___chkstk_darwin", "____chkstk_darwin", "__ZN9IOService15serviceMatchingEPKcP12OSDictionary",
                     "_objc_retain", "_objc_autorelease", "_objc_opt_class", "__Block_copy", "_Block_copy"},
                    ret_unchanged);
        add_fn("_CFBooleanGetValue", [](const HookContext &ctx, FairPlayShims &) {
            ctx.reg_write(kRegX0, arg(ctx, 0) == kFpBoolFalseHandle ? 0ULL : 1ULL);
        });
        add_fn("_CFGetTypeID", [](const HookContext &ctx, FairPlayShims &s) {
            uint64_t h = arg(ctx, 0);
            if (s.cf_dicts_.count(h)) {
                ctx.reg_write(kRegX0, 3);
            } else if (h == kFpBoolFalseHandle || h == kFpBoolTrueHandle) {
                ctx.reg_write(kRegX0, 4);
            } else if (s.cf_datas_.count(h)) {
                ctx.reg_write(kRegX0, 5);
            } else if (s.cf_arrays_.count(h)) {
                ctx.reg_write(kRegX0, 6);
            } else if (s.cf_strings_.count(h)) {
                ctx.reg_write(kRegX0, 2);
            } else {
                // Detect Mach-O __cfstring literal ([isa:8][flags:8][cstr:8][len:8]).
                bool is_cfstr = false;
                if (h >= 0x100000000ULL && h != kFpFakeHandle) {
                    try {
                        uint64_t flags = rd64(ctx, h + 8);
                        if ((flags & 0xfffu) == 0x7c8u || (flags & 0xfffu) == 0x7d0u) is_cfstr = true;
                    } catch (...) {
                    }
                }
                ctx.reg_write(kRegX0, is_cfstr ? 2ULL : 1ULL);
            }
        });
        add_fn("_CFRelease", [](const HookContext &ctx, FairPlayShims &s) {
            uint64_t h = arg(ctx, 0);
            if (auto it = s.cf_datas_.find(h); it != s.cf_datas_.end()) {
                if (it->second.guest_addr != 0 && s.is_allocated(it->second.guest_addr)) {
                    s.release(ctx, it->second.guest_addr);
                }
                s.cf_datas_.erase(it);
            } else if (auto pit = s.cf_mach_ports_.find(h); pit != s.cf_mach_ports_.end()) {
                s.cf_port_by_num_.erase(pit->second.port);
                s.cf_mach_ports_.erase(pit);
            } else if (s.cf_arrays_.erase(h) > 0 || s.cf_dicts_.erase(h) > 0) {
            } else if (s.cf_strings_.erase(h) > 0) {
                if (s.is_allocated(h)) s.release(ctx, h);
            }
            ctx.reg_write(kRegX0, 0);
        });
        add_fn("_CFMachPortCreate", [](const HookContext &ctx, FairPlayShims &s) {
            uint64_t callback = arg(ctx, 1);
            uint64_t context = arg(ctx, 2);
            uint64_t should_free = arg(ctx, 3);
            uint64_t info = 0;
            if (context != 0) {
                try {
                    info = rd64(ctx, context + 8);
                } catch (...) {
                    info = 0;
                }
            }
            if (should_free != 0) {
                uint8_t zero = 0;
                ctx.mem_write(should_free, ByteSpan(&zero, 1));
            }
            uint64_t handle = ++s.cf_next_;
            uint32_t port = ++s.next_mach_port_;
            CfMachPortEntry entry{handle, port, callback, info};
            s.cf_mach_ports_[handle] = entry;
            s.cf_port_by_num_[port] = entry;
            ctx.reg_write(kRegX0, handle);
        });
        add_fn("_CFMachPortGetPort", [](const HookContext &ctx, FairPlayShims &s) {
            auto it = s.cf_mach_ports_.find(arg(ctx, 0));
            ctx.reg_write(kRegX0, it != s.cf_mach_ports_.end() ? static_cast<uint64_t>(it->second.port) : 1ULL);
        });
        add_fn("_CFMachPortInvalidate", [](const HookContext &ctx, FairPlayShims &s) {
            if (auto it = s.cf_mach_ports_.find(arg(ctx, 0)); it != s.cf_mach_ports_.end()) {
                s.cf_port_by_num_.erase(it->second.port);
                s.cf_mach_ports_.erase(it);
            }
            ctx.reg_write(kRegX0, 0);
        });
        add_fn("_CFDataCreate", [](const HookContext &ctx, FairPlayShims &s) {
            uint64_t src = arg(ctx, 1);
            size_t len = checked_sz(arg(ctx, 2));
            CfData d;
            if (len > 0 && src != 0) {
                d.bytes = ctx.mem_read(src, len);
                d.guest_addr = s.allocate(len);
                ctx.mem_write(d.guest_addr, d.bytes);
            }
            uint64_t handle = ++s.cf_next_;
            s.cf_datas_.emplace(handle, std::move(d));
            ctx.reg_write(kRegX0, handle);
        });
        add_fn("_CFDataGetBytePtr", [](const HookContext &ctx, FairPlayShims &s) {
            auto it = s.cf_datas_.find(arg(ctx, 0));
            ctx.reg_write(kRegX0, it != s.cf_datas_.end() ? it->second.guest_addr : 0ULL);
        });
        add_fn("_CFDataGetLength", [](const HookContext &ctx, FairPlayShims &s) {
            auto it = s.cf_datas_.find(arg(ctx, 0));
            ctx.reg_write(kRegX0, it != s.cf_datas_.end() ? static_cast<uint64_t>(it->second.bytes.size()) : 0ULL);
        });
        add_fn("_CFDataGetBytes", [](const HookContext &ctx, FairPlayShims &s) {
            uint64_t h = arg(ctx, 0), loc = arg(ctx, 1), len = arg(ctx, 2), dst = arg(ctx, 3);
            auto it = s.cf_datas_.find(h);
            if (it != s.cf_datas_.end() && dst != 0 && loc <= it->second.bytes.size() &&
                len <= it->second.bytes.size() - loc && len > 0) {
                ctx.mem_write(dst, ByteSpan(it->second.bytes.data() + loc, static_cast<size_t>(len)));
            }
            ctx.reg_write(kRegX0, 0);
        });
        add_fn("_CFArrayCreateMutable", [](const HookContext &ctx, FairPlayShims &s) {
            uint64_t handle = ++s.cf_next_;
            s.cf_arrays_.emplace(handle, std::vector<uint64_t>{});
            ctx.reg_write(kRegX0, handle);
        });
        add_fn("_CFArrayAppendValue", [](const HookContext &ctx, FairPlayShims &s) {
            if (auto it = s.cf_arrays_.find(arg(ctx, 0)); it != s.cf_arrays_.end()) {
                it->second.push_back(arg(ctx, 1));
            }
            ctx.reg_write(kRegX0, 0);
        });
        add_fn("_CFArrayGetCount", [](const HookContext &ctx, FairPlayShims &s) {
            auto it = s.cf_arrays_.find(arg(ctx, 0));
            ctx.reg_write(kRegX0, it != s.cf_arrays_.end() ? static_cast<uint64_t>(it->second.size()) : 0ULL);
        });
        add_fn("_CFArrayGetValueAtIndex", [](const HookContext &ctx, FairPlayShims &s) {
            auto it = s.cf_arrays_.find(arg(ctx, 0));
            uint64_t idx = arg(ctx, 1);
            ctx.reg_write(kRegX0, (it != s.cf_arrays_.end() && idx < it->second.size()) ? it->second[idx] : 0ULL);
        });
        add_fn("_CFDictionaryCreateMutable", [](const HookContext &ctx, FairPlayShims &s) {
            uint64_t handle = ++s.cf_next_;
            s.cf_dicts_.emplace(handle, std::vector<std::pair<uint64_t, uint64_t>>{});
            ctx.reg_write(kRegX0, handle);
        });
        add_fn("_CFDictionaryCreateCopy", [](const HookContext &ctx, FairPlayShims &s) {
            uint64_t src = arg(ctx, 1);
            uint64_t handle = ++s.cf_next_;
            if (auto it = s.cf_dicts_.find(src); it != s.cf_dicts_.end()) {
                s.cf_dicts_.emplace(handle, it->second);
            } else {
                s.cf_dicts_.emplace(handle, std::vector<std::pair<uint64_t, uint64_t>>{});
            }
            ctx.reg_write(kRegX0, handle);
        });
        add_fn("_CFDictionaryAddValue", [](const HookContext &ctx, FairPlayShims &s) {
            if (auto it = s.cf_dicts_.find(arg(ctx, 0)); it != s.cf_dicts_.end()) {
                uint64_t k = arg(ctx, 1), v = arg(ctx, 2);
                bool exists = false;
                for (const auto &kv : it->second) {
                    if (kv.first == k) {
                        exists = true;
                        break;
                    }
                }
                if (!exists) it->second.emplace_back(k, v);
            }
            ctx.reg_write(kRegX0, 0);
        });
        auto cf_str_eq = [](const HookContext &ctx, FairPlayShims &s, uint64_t a, uint64_t b) -> bool {
            if (a == b) return true;
            auto get_s = [&](uint64_t h) -> std::optional<std::string> {
                if (h == 0 || h == kFpFakeHandle || h == kFpBoolFalseHandle || h == kFpBoolTrueHandle) return std::nullopt;
                if (s.cf_strings_.count(h)) {
                    try {
                        return read_cstr(ctx, h);
                    } catch (...) {
                        return std::nullopt;
                    }
                }
                if (h >= 0x100000000ULL) {
                    try {
                        uint64_t flags = rd64(ctx, h + 8);
                        if ((flags & 0xfffu) == 0x7c8u || (flags & 0xfffu) == 0x7d0u) {
                            uint64_t cp = rd64(ctx, h + 16) & 0x0000ffffffffffffULL;
                            if (cp >= 0x100000000ULL) return read_cstr(ctx, cp);
                        }
                    } catch (...) {
                    }
                }
                return std::nullopt;
            };
            auto sa = get_s(a), sb = get_s(b);
            return sa && sb && *sa == *sb;
        };
        add_fn("_CFDictionaryContainsKey", [cf_str_eq](const HookContext &ctx, FairPlayShims &s) {
            if (auto it = s.cf_dicts_.find(arg(ctx, 0)); it != s.cf_dicts_.end()) {
                uint64_t k = arg(ctx, 1);
                for (const auto &kv : it->second) {
                    if (cf_str_eq(ctx, s, kv.first, k)) {
                        ctx.reg_write(kRegX0, 1);
                        return;
                    }
                }
            }
            ctx.reg_write(kRegX0, 0);
        });
        add_fn("_CFDictionaryGetValue", [cf_str_eq](const HookContext &ctx, FairPlayShims &s) {
            uint64_t h = arg(ctx, 0), k = arg(ctx, 1);
            if (auto it = s.cf_dicts_.find(h); it != s.cf_dicts_.end()) {
                for (const auto &kv : it->second) {
                    if (cf_str_eq(ctx, s, kv.first, k)) {
                        ctx.reg_write(kRegX0, kv.second);
                        return;
                    }
                }
                ctx.reg_write(kRegX0, 0);
                return;
            }
            ctx.reg_write(kRegX0, kFpFakeHandle);
        });
        add_fn("_CFEqual", [cf_str_eq](const HookContext &ctx, FairPlayShims &s) {
            uint64_t a = arg(ctx, 0), b = arg(ctx, 1);
            if (a == b) {
                ctx.reg_write(kRegX0, 1);
                return;
            }
            auto da = s.cf_datas_.find(a), db = s.cf_datas_.find(b);
            if (da != s.cf_datas_.end() && db != s.cf_datas_.end()) {
                ctx.reg_write(kRegX0, da->second.bytes == db->second.bytes ? 1ULL : 0ULL);
                return;
            }
            ctx.reg_write(kRegX0, cf_str_eq(ctx, s, a, b) ? 1ULL : 0ULL);
        });
        add_fn("_CFStringGetLength", [](const HookContext &ctx, FairPlayShims &s) {
            uint64_t h = arg(ctx, 0);
            if (h == 0 || h == kFpFakeHandle || h == kFpBoolFalseHandle || h == kFpBoolTrueHandle) {
                ctx.reg_write(kRegX0, 0);
                return;
            }
            if (s.cf_strings_.count(h)) {
                try {
                    ctx.reg_write(kRegX0, read_cstr(ctx, h).size());
                    return;
                } catch (...) {
                }
            }
            try {
                uint64_t flags = rd64(ctx, h + 8);
                if ((flags & 0xfffu) == 0x7c8u || (flags & 0xfffu) == 0x7d0u) {
                    ctx.reg_write(kRegX0, rd64(ctx, h + 24));
                    return;
                }
            } catch (...) {
            }
            ctx.reg_write(kRegX0, 0);
        });
        add_fn("_CFStringGetMaximumSizeForEncoding", [](const HookContext &ctx, FairPlayShims &) {
            ctx.reg_write(kRegX0, arg(ctx, 0) * 4 + 1);
        });
        add_fn("_CFStringCreateWithFormat", [](const HookContext &ctx, FairPlayShims &s) {
            uint64_t fmt = arg(ctx, 2);
            std::string text;
            if (fmt != 0 && fmt != kFpFakeHandle) {
                try {
                    text = read_cstr(ctx, fmt);
                } catch (...) {
                }
            }
            uint64_t p = s.allocate(text.size() + 1);
            ctx.mem_write(p, ByteSpan(reinterpret_cast<const uint8_t *>(text.c_str()), text.size() + 1));
            s.cf_strings_.insert(p);
            ctx.reg_write(kRegX0, p);
        });
        add_fn("_CFGregorianDateGetAbsoluteTime", [](const HookContext &ctx, FairPlayShims &) {
            ctx.reg_write(kRegX0, 0);
        });
        add_fn("_pthread_create", [](const HookContext &ctx, FairPlayShims &s) {
            uint64_t tid = arg(ctx, 0);
            uint64_t fn = arg(ctx, 2) & 0x0000ffffffffffffULL;
            uint64_t fn_arg = arg(ctx, 3);
            if (tid != 0) wr64(ctx, tid, static_cast<uint64_t>(s.spawned_threads_.size() + 1));
            if (fn != 0) {
                s.spawned_threads_.emplace_back(fn, fn_arg);
            }
            ctx.reg_write(kRegX0, 0);
        });
        add_fn("_pthread_get_qos_class_np", [](const HookContext &ctx, FairPlayShims &) {
            uint64_t qos = arg(ctx, 1), rel = arg(ctx, 2);
            if (qos != 0) wr32(ctx, qos, 0x15u);
            if (rel != 0) wr32(ctx, rel, 0u);
            ctx.reg_write(kRegX0, 0);
        });
        add_fn("_strtol", [](const HookContext &ctx, FairPlayShims &) {
            uint64_t nptr = arg(ctx, 0), endptr = arg(ctx, 1);
            int base = static_cast<int>(arg(ctx, 2));
            std::string s = read_cstr(ctx, nptr);
            char *end = nullptr;
            long val = std::strtol(s.c_str(), &end, base);
            if (endptr != 0) {
                uint64_t consumed = end ? static_cast<uint64_t>(end - s.c_str()) : 0;
                wr64(ctx, endptr, nptr + consumed);
            }
            ctx.reg_write(kRegX0, static_cast<uint64_t>(val));
        });
        add_fn("_xpc_copy_description", [](const HookContext &ctx, FairPlayShims &s) {
            static constexpr const char kDesc[] = "{}";
            uint64_t p = s.allocate(sizeof(kDesc));
            ctx.mem_write(p, ByteSpan(reinterpret_cast<const uint8_t *>(kDesc), sizeof(kDesc)));
            ctx.reg_write(kRegX0, p);
        });
        add_fn("_csr_get_active_config", [](const HookContext &ctx, FairPlayShims &) {
            uint64_t out = arg(ctx, 0);
            if (out != 0) wr32(ctx, out, 0);
            ctx.reg_write(kRegX0, 0);
        });
        add_fn("_bootpolicy_get_security_mode", [](const HookContext &ctx, FairPlayShims &) {
            uint64_t out = arg(ctx, 0);
            if (out != 0) wr32(ctx, out, 1);
            ctx.reg_write(kRegX0, 0);
        });
        add_aliases({"_strcpy", "___strcpy_chk"}, [](const HookContext &ctx, FairPlayShims &) {
            uint64_t dst = arg(ctx, 0), src = arg(ctx, 1);
            std::string s = read_cstr(ctx, src);
            ctx.mem_write(dst, ByteSpan(reinterpret_cast<const uint8_t *>(s.c_str()), s.size() + 1));
            ctx.reg_write(kRegX0, dst);
        });
        add_fn("_xpc_dictionary_create",
               [](const HookContext &ctx, FairPlayShims &s) { ctx.reg_write(kRegX0, s.new_xpc_object(nullptr)); });

        add_aliases({"_CFRunLoopRun", "_dispatch_main"}, [](const HookContext &ctx, FairPlayShims &s) {
            if (!s.pause_run_loop_) {
                ctx.reg_write(kRegX0, 0);
                return;
            }
            s.paused_run_loop_ = true;
            ctx.reg_write(kRegX0, 0);
            ctx.reg_write(kRegPc, kReturnAddress);
            ctx.stop();
        });
        add_fn("_CFMachPortCreateWithPort", [](const HookContext &ctx, FairPlayShims &s) {
            uint64_t callback = arg(ctx, 2);
            uint64_t context = arg(ctx, 3);
            uint64_t should_free = arg(ctx, 4);
            s.mach_port_callback_ = callback;
            s.mach_port_context_ = context;
            if (context != 0) {
                try {
                    s.mach_port_info_ = rd64(ctx, context + 8);
                } catch (...) {
                    s.mach_port_info_ = 0;
                }
            }
            if (should_free != 0) {
                uint8_t zero = 0;
                ctx.mem_write(should_free, ByteSpan(&zero, 1));
            }
            ctx.reg_write(kRegX0, kFpFakeHandle);
        });
        auto make_fp_cf_string = [](const HookContext &ctx, FairPlayShims &s, const std::string &text) -> uint64_t {
            uint64_t p = s.allocate(text.size() + 1);
            ctx.mem_write(p, ByteSpan(reinterpret_cast<const uint8_t *>(text.c_str()), text.size() + 1));
            s.cf_strings_.insert(p);
            return p;
        };
        auto make_fp_cf_data = [](const HookContext &ctx, FairPlayShims &s, const Bytes &bytes) -> uint64_t {
            CfData d;
            d.bytes = bytes;
            if (!bytes.empty()) {
                d.guest_addr = s.allocate(bytes.size());
                ctx.mem_write(d.guest_addr, bytes);
            }
            uint64_t handle = ++s.cf_next_;
            s.cf_datas_.emplace(handle, std::move(d));
            return handle;
        };
        auto read_cf_string_key = [](const HookContext &ctx, FairPlayShims &s, uint64_t h) -> std::string {
            if (h == 0 || h == kFpFakeHandle || h == kFpBoolFalseHandle || h == kFpBoolTrueHandle) return {};
            if (s.cf_strings_.count(h)) {
                try {
                    return read_cstr(ctx, h);
                } catch (...) {
                    return {};
                }
            }
            // Mach-O __CFString literal: [isa:8][flags:8][cstr_ptr:8][len:8]
            try {
                uint64_t cstr_ptr = rd64(ctx, h + 16) & 0x0000ffffffffffffULL;
                if (cstr_ptr >= 0x100000000ULL) {
                    return read_cstr(ctx, cstr_ptr);
                }
            } catch (...) {
            }
            try {
                return read_cstr(ctx, h);
            } catch (...) {
                return {};
            }
        };
        add_fn("_CFStringCreateWithCString", [make_fp_cf_string](const HookContext &ctx, FairPlayShims &s) {
            uint64_t ptr = arg(ctx, 1);
            if (ptr == 0) {
                ctx.reg_write(kRegX0, 0);
                return;
            }
            std::string v = read_cstr(ctx, ptr);
            ctx.reg_write(kRegX0, make_fp_cf_string(ctx, s, v));
        });
        add_fn("_CFStringCreateWithCStringNoCopy", [](const HookContext &ctx, FairPlayShims &s) {
            uint64_t ptr = arg(ctx, 1);
            if (ptr != 0) {
                s.cf_strings_.insert(ptr);
                if (s.record_rpc_shims_) {
                    try {
                        std::string v = read_cstr(ctx, ptr);
                        if (!v.empty() && v.size() <= 64) s.append_rpc_trace("cfstr(" + v + ")");
                    } catch (...) {
                    }
                }
            }
            ctx.reg_write(kRegX0, ptr);
        });
        add_fn("_SecTaskCopyValueForEntitlement",
               [read_cf_string_key, make_fp_cf_string](const HookContext &ctx, FairPlayShims &s) {
                   std::string ent = read_cf_string_key(ctx, s, arg(ctx, 1));
                   if (ent == "fairplay-client") {
                       if (s.record_rpc_shims_) {
                           s.append_rpc_trace("ent(fairplay-client=" + std::to_string(s.current_fp_client_id_) + ")");
                       }
                       ctx.reg_write(kRegX0, kFpClientIdNumHandle);
                       return;
                   }
                   if ((s.current_ent_mask_ & (1ULL << 63)) != 0ULL) {
                       auto check_bit = [&](int bit, const char *label) {
                           bool has = (s.current_ent_mask_ & (1ULL << bit)) != 0ULL;
                           if (s.record_rpc_shims_) {
                               s.append_rpc_trace(std::string("ent(") + label + "=" + (has ? "1" : "0") + ")");
                           }
                           ctx.reg_write(kRegX0, has ? kFpBoolTrueHandle : 0ULL);
                       };
                       if (ent == "com.apple.private.fpsd.client") {
                           check_bit(0, "fpsd");
                           return;
                       }
                       if (ent == "FairPlay-CoreML-Client") {
                           check_bit(1, "coreml");
                           return;
                       }
                       if (ent == "FairPlay-Classic-Client") {
                           check_bit(2, "classic");
                           return;
                       }
                   }
                   if (s.record_rpc_shims_ && !ent.empty()) {
                       s.append_rpc_trace("ent(" + ent + ")");
                   }
                   if (ent == "com.apple.private.fairplay.FPDI") {
                       uint64_t dh = ++s.cf_next_;
                       uint64_t ah = ++s.cf_next_;
                       s.cf_arrays_.emplace(ah, std::vector<uint64_t>{});
                       std::vector<std::pair<uint64_t, uint64_t>> entries;
                       entries.emplace_back(make_fp_cf_string(ctx, s, "client-identifier"),
                                            make_fp_cf_string(ctx, s, "com.apple.Music"));
                       entries.emplace_back(make_fp_cf_string(ctx, s, "capabilities"), ah);
                       s.cf_dicts_.emplace(dh, std::move(entries));
                       ctx.reg_write(kRegX0, dh);
                       return;
                   }
                   ctx.reg_write(kRegX0, kFpBoolTrueHandle);
               });
        add_fn("_IORegistryEntryCreateCFProperty",
               [read_cf_string_key, make_fp_cf_string, make_fp_cf_data](const HookContext &ctx, FairPlayShims &s) {
                   std::string k = read_cf_string_key(ctx, s, arg(ctx, 1));
                   if (s.record_rpc_shims_ && !k.empty()) s.append_rpc_trace("ioprop(" + k + ")");
                   if (k == "IOPlatformSerialNumber" || k == "serial-number") {
                       ctx.reg_write(kRegX0, make_fp_cf_string(ctx, s, "C02ONEIOS26A4"));
                   } else if (k == "IOPlatformUUID") {
                       char uuid_str[40];
                       const auto &u = s.host_uuid_;
                       std::snprintf(uuid_str, sizeof(uuid_str),
                                     "%02X%02X%02X%02X-%02X%02X-%02X%02X-%02X%02X-%02X%02X%02X%02X%02X%02X",
                                     u[0], u[1], u[2], u[3], u[4], u[5], u[6], u[7], u[8], u[9], u[10], u[11], u[12],
                                     u[13], u[14], u[15]);
                       ctx.reg_write(kRegX0, make_fp_cf_string(ctx, s, uuid_str));
                   } else if (k == "IOMACAddress") {
                       if (s.has_mac_override_) {
                           ctx.reg_write(
                               kRegX0, make_fp_cf_data(ctx, s, Bytes(s.mac_override_.begin(), s.mac_override_.end())));
                       } else {
                           const auto &u = s.host_uuid_;
                           const uint8_t mac[6] = {0x02, u[0], u[1], u[2], u[3], u[4]};
                           ctx.reg_write(kRegX0, make_fp_cf_data(ctx, s, Bytes(mac, mac + 6)));
                       }
                   } else if (k == "IOBuiltin") {
                       ctx.reg_write(kRegX0, kFpBoolTrueHandle);
                   } else if (k == "board-id") {
                       const uint8_t bid[4] = {0x0a, 0x00, 0x00, 0x00};
                       ctx.reg_write(kRegX0, make_fp_cf_data(ctx, s, Bytes(bid, bid + 4)));
                   } else if (k == "unique-chip-id") {
                       ctx.reg_write(kRegX0, make_fp_cf_data(ctx, s, Bytes(s.host_uuid_.begin(), s.host_uuid_.begin() + 8)));
                   } else if (k == "model") {
                       static constexpr const char kModel[] = "Mac14,2";
                       ctx.reg_write(kRegX0,
                                     make_fp_cf_data(ctx, s, Bytes(kModel, kModel + sizeof(kModel))));
                   } else {
                       ctx.reg_write(kRegX0, kFpFakeHandle);
                   }
               });
        add_fn("_MGCopyAnswer",
               [read_cf_string_key, make_fp_cf_string](const HookContext &ctx, FairPlayShims &s) {
                   std::string k = read_cf_string_key(ctx, s, arg(ctx, 0));
                   if (s.record_rpc_shims_ && !k.empty()) s.append_rpc_trace("mg(" + k + ")");
                   const auto &u = s.host_uuid_;
                   if (k == "SerialNumber" || k == "VasUgeSzVyHdB27g2XpN0g") {
                       ctx.reg_write(kRegX0, make_fp_cf_string(ctx, s, "C02ONEIOS26A4"));
                   } else if (k == "ProductType") {
                       ctx.reg_write(kRegX0, make_fp_cf_string(ctx, s, "Mac14,2"));
                   } else if (k == "UniqueDeviceID") {
                       char udid[40];
                       std::snprintf(udid, sizeof(udid), "%02x%02x%02x%02x-%02x%02x%02x%02x%02x%02x%02x%02x",
                                     u[0], u[1], u[2], u[3], u[4], u[5], u[6], u[7], u[8], u[9], u[10], u[11]);
                       ctx.reg_write(kRegX0, make_fp_cf_string(ctx, s, udid));
                   } else if (k == "UniqueChipID" || k == "TF31PAB6aO8KAbPyNKSxKA") {
                       // CFNumber handle (kFpFakeHandle -> _CFNumberGetValue yields stable ECID).
                       ctx.reg_write(kRegX0, kFpFakeHandle);
                   } else if (k == "BluetoothAddress" || k == "k5lVWbXuiZHLA17KGiVUAA") {
                       char mac[24];
                       std::snprintf(mac, sizeof(mac), "02:%02x:%02x:%02x:%02x:%02x", u[1], u[2], u[3], u[4], u[5]);
                       ctx.reg_write(kRegX0, make_fp_cf_string(ctx, s, mac));
                   } else if (k == "WifiAddress" || k == "gI6iODv8MZuiP0IA+efJCw") {
                       char mac[24];
                       std::snprintf(mac, sizeof(mac), "02:%02x:%02x:%02x:%02x:%02x", u[0], u[1], u[2], u[3], u[4]);
                       ctx.reg_write(kRegX0, make_fp_cf_string(ctx, s, mac));
                   } else {
                       ctx.reg_write(kRegX0, 0);
                   }
               });
        add_fn("_CFStringGetCString", [read_cf_string_key](const HookContext &ctx, FairPlayShims &s) {
            uint64_t val_addr = arg(ctx, 0), buf = arg(ctx, 1), cap = arg(ctx, 2);
            if (buf == 0 || cap == 0) {
                ctx.reg_write(kRegX0, 0);
                return;
            }
            std::string v = read_cf_string_key(ctx, s, val_addr);
            if (v.size() + 1 > cap) {
                ctx.reg_write(kRegX0, 0);
                return;
            }
            ctx.mem_write(buf, ByteSpan(reinterpret_cast<const uint8_t *>(v.c_str()), v.size() + 1));
            ctx.reg_write(kRegX0, 1);
        });
        add_fn("_CFNumberGetValue", [](const HookContext &ctx, FairPlayShims &s) {
            uint64_t h = arg(ctx, 0);
            uint64_t num_type = arg(ctx, 1);
            uint64_t addr = arg(ctx, 2);
            uint64_t val = (h == kFpClientIdNumHandle) ? s.current_fp_client_id_ : 3184554750ULL;
            if (addr != 0) {
                // kCFNumberSInt64Type(4), kCFNumberLongType(10), kCFNumberLongLongType(11), kCFNumberCFIndexType(14)
                if (num_type == 4 || num_type == 10 || num_type == 11 || num_type == 14) {
                    wr64(ctx, addr, val);
                } else {
                    wr32(ctx, addr, static_cast<uint32_t>(val));
                }
            }
            ctx.reg_write(kRegX0, 1);
        });
        add_fn("__ZN9IOService14waitForServiceEP12OSDictionaryP13mach_timespec",
               [](const HookContext &ctx, FairPlayShims &s) {
                   std::string name = read_cstr(ctx, arg(ctx, 0));
                   if (name != "IOAESAccelerator") {
                       ctx.reg_write(kRegX0, 0);
                       return;
                   }
                   if (s.aes_service_ != 0) {
                       ctx.reg_write(kRegX0, s.aes_service_);
                       return;
                   }
                   uint64_t unhandled = s.add_fn("$IOAESAccelerator.unhandled",
                                                 [](const HookContext &c, FairPlayShims &) { c.reg_write(kRegX0, 0); });
                   uint64_t retain = s.add_fn("$IOAESAccelerator.retain", [](const HookContext &, FairPlayShims &) {});
                   uint64_t perform = s.add_fn("$IOAESAccelerator.performAES", [](const HookContext &c, FairPlayShims &) {
                       uint64_t src_desc = arg(c, 1);
                       uint64_t dst_desc = arg(c, 2);
                       uint64_t len = arg(c, 3);
                       uint64_t iv_addr = arg(c, 4);
                       uint64_t op = arg(c, 5);
                       uint64_t key_addr = arg(c, 6);
                       uint64_t src_off = arg(c, 7);
                       uint64_t dst_off = arg(c, 8);
                       if (len == 0 || len > kMaxTransfer || (len % 16) != 0) {
                           c.reg_write(kRegX0, 3);
                           return;
                       }
                       uint64_t src_base = rd64(c, src_desc + 8), src_cap = rd64(c, src_desc + 16);
                       uint64_t dst_base = rd64(c, dst_desc + 8), dst_cap = rd64(c, dst_desc + 16);
                       if (src_off > src_cap || len > src_cap - src_off || dst_off > dst_cap || len > dst_cap - dst_off) {
                           c.reg_write(kRegX0, 3);
                           return;
                       }
                       Bytes src = c.mem_read(src_base + src_off, static_cast<size_t>(len));
                       Bytes iv = c.mem_read(iv_addr, 16);
                       Bytes key = c.mem_read(key_addr, 40);
                       Bytes dst;
                       std::array<uint8_t, 16> out_iv{};
                       emulate_ioaes_cbc(src, iv, static_cast<uint32_t>(op), key, dst, out_iv);
                       c.mem_write(dst_base + dst_off, dst);
                       c.mem_write(iv_addr, ByteSpan(out_iv.data(), out_iv.size()));
                       c.reg_write(kRegX0, 0);
                   });
                   Bytes vtable(0x900, 0);
                   for (size_t off = 0; off < vtable.size(); off += 8) store_le64(vtable.data() + off, unhandled);
                   store_le64(vtable.data() + 0x20, retain);
                   store_le64(vtable.data() + 0x550, perform);
                   store_le64(vtable.data() + 0x890, perform);
                   s.aes_vtable_ = s.add_data("kernel.ioaes.vtable", vtable);
                   s.aes_service_ = s.allocate(16);
                   wr64(ctx, s.aes_service_, s.aes_vtable_);
                   ctx.reg_write(kRegX0, s.aes_service_);
               });
        add_fn("__ZN24IOBufferMemoryDescriptor17inTaskWithOptionsEP4taskjmm",
               [](const HookContext &ctx, FairPlayShims &s) {
                   uint64_t cap = arg(ctx, 2);
                   if (cap == 0 || cap > kMaxTransfer) {
                       ctx.reg_write(kRegX0, 0);
                       return;
                   }
                   uint64_t buf = s.allocate_aligned(cap, 16);
                   write_zeros(ctx, buf, cap);
                   ctx.reg_write(kRegX0, s.create_kernel_buffer_descriptor(ctx, buf, cap));
               });
        add_fn("__ZN18IOMemoryDescriptor16withAddressRangeEyyjP4task", [](const HookContext &ctx, FairPlayShims &s) {
            uint64_t buf = arg(ctx, 0), cap = arg(ctx, 1);
            if (buf == 0 || cap == 0 || cap > kMaxTransfer) {
                ctx.reg_write(kRegX0, 0);
                return;
            }
            ctx.reg_write(kRegX0, s.create_kernel_buffer_descriptor(ctx, buf, cap));
        });
        add_fn("_IOIteratorNext", [](const HookContext &ctx, FairPlayShims &s) {
            ++s.iterator_;
            ctx.reg_write(kRegX0, s.iterator_ % 2);
        });
        add_fn("_IOConnectCallStructMethod", [](const HookContext &ctx, FairPlayShims &s) {
            uint64_t selector = arg(ctx, 1);
            uint64_t in_addr = arg(ctx, 2);
            uint64_t in_size = arg(ctx, 3);
            uint64_t out_addr = arg(ctx, 4);
            uint64_t out_size_addr = arg(ctx, 5);
            uint64_t out_size = out_size_addr ? rd64(ctx, out_size_addr) : 0;
            if (in_size > (1ULL << 20) || out_size > (1ULL << 20)) bail("FairPlay IOKit buffer exceeds guest limit");
            Bytes input = in_size ? ctx.mem_read(in_addr, static_cast<size_t>(in_size)) : Bytes{};
            Bytes indirect;
            uint64_t indirect_addr = 0;
            if (selector == 26 && input.size() == 16) {
                indirect_addr = le64(input.data());
                uint64_t indirect_size = le64(input.data() + 8);
                if (indirect_size == 0 || indirect_size > (1ULL << 20)) bail("FairPlay IOKit indirect buffer invalid");
                indirect = ctx.mem_read(indirect_addr, static_cast<size_t>(indirect_size));
            }
            if (!s.fairplay_handler_) bail("emulated FairPlay IOKit handler is unavailable");
            FairPlayIoReply reply =
                s.fairplay_handler_(static_cast<uint32_t>(selector), input, indirect, static_cast<size_t>(out_size));
            s.append_rpc_trace("io(" + std::to_string(selector) + "," + std::to_string(in_size) + ")=" +
                               std::to_string(reply.code));
            if (s.trace_shims_) {
                std::fprintf(stderr, "fp-shim: _IOConnectCallStructMethod sel=%llu in=%llu ind=%zu out=%llu -> rc=%d\n",
                             static_cast<unsigned long long>(selector), static_cast<unsigned long long>(in_size),
                             indirect.size(), static_cast<unsigned long long>(out_size), reply.code);
            }
            if (reply.code != 0 && selector == 26 && indirect.size() >= 16 && input.size() == out_size) {
                reply.indirect = indirect;
                Sha256 h;
                h.update(reply.indirect.data(), reply.indirect.size() - 16);
                auto digest = h.finish();
                std::memcpy(reply.indirect.data() + reply.indirect.size() - 16, digest.data(), 16);
                reply.output = input;
                reply.code = 0;
            }
            if (!reply.indirect.empty() && indirect_addr != 0) {
                ctx.mem_write(indirect_addr, reply.indirect);
                if (reply.output.size() >= 8) store_le64(reply.output.data(), indirect_addr);
            }
            if (!reply.output.empty() && out_addr != 0) ctx.mem_write(out_addr, reply.output);
            if (out_size_addr != 0) wr64(ctx, out_size_addr, reply.output.size());
            ctx.reg_write(kRegX0, static_cast<uint64_t>(static_cast<uint32_t>(reply.code)));
        });
        add_fn("_IORegistryEntryGetParentEntry", [](const HookContext &ctx, FairPlayShims &) {
            uint64_t parent = arg(ctx, 2);
            if (parent == 0) bail("parent registry entry output is null");
            wr32(ctx, parent, UINT32_MAX);
            ctx.reg_write(kRegX0, 0);
        });
        add_fn("_IOServiceGetMatchingServices", [](const HookContext &ctx, FairPlayShims &s) {
            uint64_t iter = arg(ctx, 2);
            if (iter == 0) bail("matching services iterator output is null");
            s.iterator_ = 0;
            wr32(ctx, iter, UINT32_MAX);
            ctx.reg_write(kRegX0, 0);
        });
        add_aliases({"_IOMainPort", "_IOMasterPort"}, [](const HookContext &ctx, FairPlayShims &) {
            uint64_t port = arg(ctx, 1);
            if (port != 0) wr32(ctx, port, 1);
            ctx.reg_write(kRegX0, 0);
        });
        add_fn("_IOServiceOpen", [](const HookContext &ctx, FairPlayShims &) {
            uint64_t conn = arg(ctx, 3);
            if (conn != 0) wr32(ctx, conn, 7);
            ctx.reg_write(kRegX0, 0);
        });
        add_fn("_OSAtomicCompareAndSwap32Barrier", [](const HookContext &ctx, FairPlayShims &) {
            uint32_t old_v = static_cast<uint32_t>(arg(ctx, 0));
            uint32_t new_v = static_cast<uint32_t>(arg(ctx, 1));
            uint64_t addr = arg(ctx, 2);
            if (rd32(ctx, addr) != old_v) {
                ctx.reg_write(kRegX0, 0);
                return;
            }
            wr32(ctx, addr, new_v);
            ctx.reg_write(kRegX0, 1);
        });
        add_fn("___error", [](const HookContext &ctx, FairPlayShims &s) { ctx.reg_write(kRegX0, s.errno_); });
        add_aliases({"_abort", "___stack_chk_fail", "dyld_stub_binder"},
                    [](const HookContext &, FairPlayShims &) { bail("FairPlay guest aborted"); });
        add_fn("_arc4random", [](const HookContext &ctx, FairPlayShims &) { ctx.reg_write(kRegX0, random_u32()); });
        add_fn("_random", [](const HookContext &ctx, FairPlayShims &) { ctx.reg_write(kRegX0, random_u32() & 0x7fffffffu); });
        add_fn("_arc4random_uniform", [](const HookContext &ctx, FairPlayShims &) {
            uint32_t upper = static_cast<uint32_t>(arg(ctx, 0));
            ctx.reg_write(kRegX0, upper < 2 ? 0u : random_uniform(upper));
        });
        add_aliases({"_read_random", "_kernel_read_random"}, [](const HookContext &ctx, FairPlayShims &) {
            uint64_t addr = arg(ctx, 0);
            size_t len = checked_sz(arg(ctx, 1));
            if (len != 0) {
                Bytes buf(len);
                fill_random_bytes(buf.data(), buf.size());
                ctx.mem_write(addr, buf);
            }
            ctx.reg_write(kRegX0, 0);
        });
        add_fn("_notify_register_check", [](const HookContext &ctx, FairPlayShims &) {
            uint64_t tok = arg(ctx, 1);
            if (tok != 0) wr32(ctx, tok, 1);
            ctx.reg_write(kRegX0, 0);
        });
        add_fn("_notify_check", [](const HookContext &ctx, FairPlayShims &) {
            uint64_t ch = arg(ctx, 1);
            if (ch != 0) wr32(ctx, ch, 0);
            ctx.reg_write(kRegX0, 0);
        });
        add_fn("_notify_get_state", [](const HookContext &ctx, FairPlayShims &) {
            uint64_t st = arg(ctx, 1);
            if (st != 0) wr64(ctx, st, 0);
            ctx.reg_write(kRegX0, 0);
        });
        add_fn("_audit_token_to_au32", [](const HookContext &ctx, FairPlayShims &s) {
            const uint32_t vals[8] = {0, s.current_client_euid_, 0, s.current_client_euid_, 0, s.current_client_pid_,
                                      100000, 1};
            for (int i = 0; i < 8; ++i) {
                uint64_t addr = arg(ctx, i + 1);
                if (addr != 0) wr32(ctx, addr, vals[i]);
            }
            ctx.reg_write(kRegX0, 0);
        });
        add_fn("_basename", [](const HookContext &ctx, FairPlayShims &) {
            uint64_t ptr = arg(ctx, 0);
            std::string path = read_cstr(ctx, ptr);
            while (!path.empty() && path.back() == '/') path.pop_back();
            size_t slash = path.rfind('/');
            ctx.reg_write(kRegX0, slash == std::string::npos ? ptr : (ptr + slash + 1));
        });
        add_fn("_bootstrap_look_up", [](const HookContext &ctx, FairPlayShims &) {
            uint64_t svc = arg(ctx, 2);
            if (svc != 0) wr32(ctx, svc, 0);
            ctx.reg_write(kRegX0, 5);
        });
        add_fn("_bootstrap_check_in", [](const HookContext &ctx, FairPlayShims &s) {
            uint64_t name_ptr = arg(ctx, 1);
            uint64_t port = arg(ctx, 2);
            if (s.trace_shims_ && name_ptr != 0) {
                std::fprintf(stderr, "fp-shim: _bootstrap_check_in name='%s'\n", read_cstr(ctx, name_ptr).c_str());
            }
            if (port != 0) wr32(ctx, port, 1);
            ctx.reg_write(kRegX0, 0);
        });
        add_fn("_mach_msg_rpc_from_kernel_proper", [](const HookContext &ctx, FairPlayShims &s) {
            uint64_t msg = arg(ctx, 0), send_sz = arg(ctx, 1), recv_sz = arg(ctx, 2);
            if (send_sz == 0 || send_sz > (1ULL << 20) || recv_sz > (1ULL << 20)) {
                bail("kernel Mach RPC size is invalid");
            }
            if (!s.mach_rpc_handler_) bail("kernel Mach RPC handler is unavailable");
            Bytes req = ctx.mem_read(msg, static_cast<size_t>(send_sz));
            Bytes rep = s.mach_rpc_handler_(req, static_cast<size_t>(recv_sz));
            if (rep.empty() || rep.size() > recv_sz) bail("kernel Mach RPC reply is invalid");
            ctx.mem_write(msg, rep);
            ctx.reg_write(kRegX0, 0);
        });
        add_aliases({"_mach_msg", "_mach_msg2_internal"}, [](const HookContext &ctx, FairPlayShims &s) {
            uint64_t msg = arg(ctx, 0), send_sz = arg(ctx, 2);
            if (send_sz == 0 || send_sz > (1ULL << 20)) {
                ctx.reg_write(kRegX0, 0);
                return;
            }
            s.mach_message_reply_ = ctx.mem_read(msg, static_cast<size_t>(send_sz));
            ctx.reg_write(kRegX0, 0);
        });
        add_aliases({"_dispatch_sync", "_dispatch_async"}, [](const HookContext &ctx, FairPlayShims &s) {
            uint64_t block = arg(ctx, 1);
            if (block == 0) {
                ctx.reg_write(kRegX0, 0);
                return;
            }
            uint64_t fn = rd64(ctx, block + 16) & 0x0000ffffffffffffULL;
            if (fn == 0) {
                ctx.reg_write(kRegX0, 0);
                return;
            }
            ctx.reg_write(kRegX0, block);
            s.invoke_callback(ctx, fn);
        });
        add_fn("_dispatch_once", [](const HookContext &ctx, FairPlayShims &s) {
            uint64_t pred = arg(ctx, 0), block = arg(ctx, 1);
            if (rd64(ctx, pred) == UINT64_MAX) {
                ctx.reg_write(kRegX0, 0);
                return;
            }
            wr64(ctx, pred, UINT64_MAX);
            uint64_t init_fn = rd64(ctx, block + 16);
            ctx.reg_write(kRegX0, block);
            s.invoke_callback(ctx, init_fn);
        });
        add_fn("_pthread_once", [](const HookContext &ctx, FairPlayShims &s) {
            uint64_t ctrl = arg(ctx, 0), init_fn = arg(ctx, 1);
            uint64_t v = rd64(ctx, ctrl);
            if (v == 0 || v == kOnceDone) {
                ctx.reg_write(kRegX0, 0);
                return;
            }
            wr64(ctx, ctrl, kOnceDone);
            s.invoke_callback(ctx, init_fn);
        });
        add_fn("callback.complete", [](const HookContext &ctx, FairPlayShims &s) {
            if (s.callback_returns_.empty()) bail("guest callback completion has no return address");
            uint64_t ret = s.callback_returns_.back();
            s.callback_returns_.pop_back();
            ctx.reg_write(kRegX30, ret);
            ctx.reg_write(kRegX0, 0);
        });
        add_aliases({"_getpwuid", "_getpwnam"}, [](const HookContext &ctx, FairPlayShims &s) {
            if (s.passwd_guest_ == 0) {
                uint64_t name_p = s.allocate(8);
                uint64_t dir_p = s.allocate(16);
                uint64_t sh_p = s.allocate(16);
                ctx.mem_write(name_p, ByteSpan(reinterpret_cast<const uint8_t *>("root\0"), 5));
                ctx.mem_write(dir_p, ByteSpan(reinterpret_cast<const uint8_t *>("/var/root\0"), 10));
                ctx.mem_write(sh_p, ByteSpan(reinterpret_cast<const uint8_t *>("/bin/sh\0"), 8));
                uint64_t pw = s.allocate(72);
                write_zeros(ctx, pw, 72);
                wr64(ctx, pw + 0, name_p);   // pw_name
                wr64(ctx, pw + 8, name_p);   // pw_passwd
                wr32(ctx, pw + 16, 0u);      // pw_uid
                wr32(ctx, pw + 20, 0u);      // pw_gid
                wr64(ctx, pw + 48, dir_p);   // pw_dir
                wr64(ctx, pw + 56, sh_p);    // pw_shell
                s.passwd_guest_ = pw;
            }
            ctx.reg_write(kRegX0, s.passwd_guest_);
        });
        add_fn("_confstr", [](const HookContext &ctx, FairPlayShims &) {
            uint64_t buf = arg(ctx, 1), len = arg(ctx, 2);
            static constexpr const char kTmp[] = "/var/tmp";
            if (buf != 0 && len >= sizeof(kTmp)) {
                ctx.mem_write(buf, ByteSpan(reinterpret_cast<const uint8_t *>(kTmp), sizeof(kTmp)));
            }
            ctx.reg_write(kRegX0, sizeof(kTmp));
        });
        add_aliases({"_realpath", "_realpath$DARWIN_EXTSN"}, [](const HookContext &ctx, FairPlayShims &s) {
            std::string p = FairPlayShims::canonical_vfs_path(read_cstr(ctx, arg(ctx, 0)));
            uint64_t out = arg(ctx, 1);
            if (out == 0) out = s.allocate(p.size() + 1);
            ctx.mem_write(out, ByteSpan(reinterpret_cast<const uint8_t *>(p.c_str()), p.size() + 1));
            ctx.reg_write(kRegX0, out);
        });
        add_fn("_clock_gettime", [](const HookContext &ctx, FairPlayShims &) {
            uint64_t ts = arg(ctx, 1);
            auto ns = std::chrono::duration_cast<std::chrono::nanoseconds>(
                          std::chrono::system_clock::now().time_since_epoch())
                          .count();
            if (ns < 0) ns = 0;
            if (ts != 0) {
                uint8_t b[16] = {};
                store_le64(b, static_cast<uint64_t>(ns / 1000000000LL));
                store_le64(b + 8, static_cast<uint64_t>(ns % 1000000000LL));
                ctx.mem_write(ts, ByteSpan(b, 16));
            }
            ctx.reg_write(kRegX0, 0);
        });
        add_fn("_gettimeofday", [](const HookContext &ctx, FairPlayShims &) {
            uint64_t tv = arg(ctx, 0), tz = arg(ctx, 1);
            auto us = std::chrono::duration_cast<std::chrono::microseconds>(
                          std::chrono::system_clock::now().time_since_epoch())
                          .count();
            if (us < 0) us = 0;
            if (tv != 0) {
                uint8_t b[16] = {};
                store_le64(b, static_cast<uint64_t>(us / 1000000));
                store_le32(b + 8, static_cast<uint32_t>(us % 1000000));
                ctx.mem_write(tv, ByteSpan(b, 16));
            }
            if (tz != 0) wr64(ctx, tz, 0);
            ctx.reg_write(kRegX0, 0);
        });
        add_fn("_clock_get_calendar_microtime", [](const HookContext &ctx, FairPlayShims &) {
            uint64_t sec_addr = arg(ctx, 0), usec_addr = arg(ctx, 1);
            auto us = std::chrono::duration_cast<std::chrono::microseconds>(
                          std::chrono::system_clock::now().time_since_epoch())
                          .count();
            if (us < 0) us = 0;
            if (sec_addr != 0) wr32(ctx, sec_addr, static_cast<uint32_t>(us / 1000000));
            if (usec_addr != 0) wr32(ctx, usec_addr, static_cast<uint32_t>(us % 1000000));
            ctx.reg_write(kRegX0, 0);
        });
        add_fn("_time", [](const HookContext &ctx, FairPlayShims &) {
            uint64_t addr = arg(ctx, 0);
            uint64_t secs = static_cast<uint64_t>(std::max<int64_t>(
                0, std::chrono::duration_cast<std::chrono::seconds>(std::chrono::system_clock::now().time_since_epoch())
                       .count()));
            if (addr != 0) wr64(ctx, addr, secs);
            ctx.reg_write(kRegX0, secs);
        });
        add_fn("_gethostuuid", [](const HookContext &ctx, FairPlayShims &s) {
            uint64_t addr = arg(ctx, 0);
            if (addr != 0) ctx.mem_write(addr, ByteSpan(s.host_uuid_.data(), s.host_uuid_.size()));
            ctx.reg_write(kRegX0, 0);
        });
        add_fn("_objc_msgSend", [](const HookContext &ctx, FairPlayShims &) {
            std::string sel = read_cstr(ctx, arg(ctx, 1));
            ctx.reg_write(kRegX0, sel == "objectForKey:" ? kFpFakeHandle : 0ULL);
        });
        auto is_vfs_allowed = [](const std::string &path) -> bool {
            if (is_adi_state_path(path)) return true;
            static constexpr const char *kPrefixes[] = {
                "/var/db/fpsd", "/private/var/db/fpsd", "/Users/Shared/SC Info", "/var/root/Library",
                "/private/var/root/Library", "/var/mobile/Media/iTunes_Control",
                "/private/var/mobile/Media/iTunes_Control", "/var/mobile/Library/FairPlay",
                "/private/var/mobile/Library/FairPlay", "/var/mobile/Containers",
                "/private/var/mobile/Containers", "/tmp/", "/var/tmp/", "/private/var/tmp/",
                "/Library/Preferences/com.apple.",
            };
            for (const char *pfx : kPrefixes) {
                if (path.rfind(pfx, 0) == 0) return true;
            }
            static constexpr const char *kExts[] = {".sisv", ".sidb", ".sidn", ".sidd", ".sidt",
                                                    ".sids", ".sido", ".scinfo", ".pb", ".bin"};
            for (const char *ext : kExts) {
                size_t elen = std::strlen(ext);
                if (path.size() >= elen && path.compare(path.size() - elen, elen, ext) == 0) return true;
            }
            return false;
        };
        auto set_errno = [](const HookContext &ctx, FairPlayShims &s, uint32_t err) {
            if (s.errno_ != 0) wr32(ctx, s.errno_, err);
        };
        auto norm_vfs_path = [](std::string p) -> std::string {
            return FairPlayShims::canonical_vfs_path(std::move(p));
        };
        auto is_vfs_dir = [](const FairPlayShims &s, const std::string &path) -> bool {
            static constexpr const char *kDirs[] = {
                "/", "/var", "/private", "/private/var", "/var/db", "/private/var/db", "/var/db/fpsd",
                "/private/var/db/fpsd", "/var/db/fpsd/SC Info", "/private/var/db/fpsd/SC Info",
                "/var/db/fpsd/adi", "/private/var/db/fpsd/adi", "/var/db/fpsd/dvp",
                "/private/var/db/fpsd/dvp", "/var/setup", "/private/var/setup", "/Users", "/Users/Shared",
                "/Users/Shared/SC Info", "/var/root", "/var/root/Library", "/private/var/root",
                "/private/var/root/Library", "/var/mobile", "/private/var/mobile", "/var/mobile/Media",
                "/private/var/mobile/Media", "/var/mobile/Media/iTunes_Control",
                "/private/var/mobile/Media/iTunes_Control", "/var/mobile/Media/iTunes_Control/iTunes",
                "/private/var/mobile/Media/iTunes_Control/iTunes", "/var/mobile/Library",
                "/private/var/mobile/Library", "/var/mobile/Library/FairPlay",
                "/private/var/mobile/Library/FairPlay", "/tmp", "/var/tmp", "/private/var/tmp",
            };
            for (const char *d : kDirs) {
                if (path == d) return true;
            }
            if (s.vfs_dirs_.count(path) > 0) return true;
            std::string prefix = path + "/";
            for (const auto &kv : s.adi_files_) {
                if (kv.first.rfind(prefix, 0) == 0) return true;
            }
            return false;
        };
        auto write_darwin_stat = [](const HookContext &ctx, uint64_t res, const std::string &path, bool is_file,
                                    uint64_t size) {
            write_zeros(ctx, res, 144);
            wr32(ctx, res + 0, 1u);  // st_dev
            uint8_t mode[2] = {is_file ? uint8_t(0x80) : uint8_t(0xed),
                               is_file ? uint8_t(0x81) : uint8_t(0x41)};
            ctx.mem_write(res + 4, ByteSpan(mode, 2));
            uint8_t nlink[2] = {is_file ? uint8_t(1) : uint8_t(2), 0};
            ctx.mem_write(res + 6, ByteSpan(nlink, 2));
            uint64_t ino = 0x10000ULL | (static_cast<uint64_t>(std::hash<std::string>{}(path)) & 0xffffffffULL);
            wr64(ctx, res + 8, ino);
            if (is_file) wr64(ctx, res + 96, size);
            wr32(ctx, res + 112, 4096u);  // st_blksize
        };
        add_fn("_mkdir", [norm_vfs_path, set_errno](const HookContext &ctx, FairPlayShims &s) {
            std::string path = norm_vfs_path(read_cstr(ctx, arg(ctx, 0)));
            s.vfs_dirs_.insert(path);
            s.append_rpc_trace("mkdir(" + path + ")");
            set_errno(ctx, s, 0);
            ctx.reg_write(kRegX0, 0);
        });
        add_aliases({"_lstat", "_lstat$INODE64", "_stat", "_stat$INODE64"},
                    [norm_vfs_path, is_vfs_dir, write_darwin_stat, set_errno](const HookContext &ctx, FairPlayShims &s) {
                        std::string path = norm_vfs_path(read_cstr(ctx, arg(ctx, 0)));
                        bool is_dir = is_vfs_dir(s, path);
                        auto fit = s.adi_files_.find(path);
                        bool is_file = fit != s.adi_files_.end();
                        if (!is_dir && !is_file) {
                            s.append_rpc_trace("stat(" + path + ")=ENOENT");
                            set_errno(ctx, s, 2);  // ENOENT
                            ctx.reg_write(kRegX0, UINT64_MAX);
                            return;
                        }
                        write_darwin_stat(ctx, arg(ctx, 1), path, is_file, is_file ? fit->second.size() : 0ULL);
                        set_errno(ctx, s, 0);
                        ctx.reg_write(kRegX0, 0);
                    });
        add_fn("_access", [norm_vfs_path, is_vfs_dir, set_errno](const HookContext &ctx, FairPlayShims &s) {
            std::string path = norm_vfs_path(read_cstr(ctx, arg(ctx, 0)));
            if (is_vfs_dir(s, path) || s.adi_files_.count(path) > 0) {
                set_errno(ctx, s, 0);
                ctx.reg_write(kRegX0, 0);
                return;
            }
            set_errno(ctx, s, 2);  // ENOENT
            ctx.reg_write(kRegX0, UINT64_MAX);
        });
        add_aliases({"_open", "_open$UNIX2003"},
                    [norm_vfs_path, is_vfs_dir, is_vfs_allowed, set_errno](const HookContext &ctx, FairPlayShims &s) {
                        std::string path = norm_vfs_path(read_cstr(ctx, arg(ctx, 0)));
                        uint64_t flags = arg(ctx, 1);
                        if (is_vfs_dir(s, path)) {
                            set_errno(ctx, s, 0);
                            ctx.reg_write(kRegX0, 4);
                            return;
                        }
                        if (is_vfs_allowed(path)) {
                            auto it = s.adi_files_.find(path);
                            if (it == s.adi_files_.end()) {
                                if ((flags & 0x200u) == 0) {  // O_CREAT
                                    s.append_rpc_trace("open(" + path + ")=ENOENT");
                                    set_errno(ctx, s, 2);     // ENOENT
                                    ctx.reg_write(kRegX0, UINT64_MAX);
                                    return;
                                }
                                s.adi_files_[path] = Bytes{};
                                s.persist_vfs_file(path, s.adi_files_[path]);
                                s.append_rpc_trace("creat(" + path + ")");
                            } else if ((flags & 0x400u) != 0) {  // O_TRUNC
                                it->second.clear();
                                s.persist_vfs_file(path, it->second);
                            }
                            uint64_t fd = s.next_fd_++;
                            s.open_fds_[fd] = OpenFd{path, 0};
                            set_errno(ctx, s, 0);
                            ctx.reg_write(kRegX0, fd);
                            return;
                        }
                        s.append_rpc_trace("open(" + path + ")=DENY");
                        if (s.rejected_open_logs_ < 16) {
                            ++s.rejected_open_logs_;
                            std::fprintf(stderr, "sapd[fairplay]: open denied path=%s flags=%#llx\n", path.c_str(),
                                         static_cast<unsigned long long>(flags));
                        }
                        set_errno(ctx, s, 2);  // ENOENT
                        ctx.reg_write(kRegX0, UINT64_MAX);
                    });
        add_aliases({"_close", "_close$UNIX2003"}, [](const HookContext &ctx, FairPlayShims &s) {
            s.open_fds_.erase(arg(ctx, 0));
            ctx.reg_write(kRegX0, 0);
        });
        add_aliases({"_fsync", "_fdatasync"}, [set_errno](const HookContext &ctx, FairPlayShims &s) {
            auto it = s.open_fds_.find(arg(ctx, 0));
            if (it != s.open_fds_.end()) {
                auto fit = s.adi_files_.find(it->second.path);
                if (fit != s.adi_files_.end()) s.persist_vfs_file(fit->first, fit->second);
            }
            set_errno(ctx, s, 0);
            ctx.reg_write(kRegX0, 0);
        });
        add_fn("_lseek", [set_errno](const HookContext &ctx, FairPlayShims &s) {
            auto it = s.open_fds_.find(arg(ctx, 0));
            if (it == s.open_fds_.end()) {
                set_errno(ctx, s, 9);  // EBADF
                ctx.reg_write(kRegX0, UINT64_MAX);
                return;
            }
            int64_t off = static_cast<int64_t>(arg(ctx, 1));
            int whence = static_cast<int>(arg(ctx, 2));
            const Bytes &data = s.adi_files_[it->second.path];
            int64_t base = 0;
            if (whence == 0) {
                base = 0;
            } else if (whence == 1) {
                base = static_cast<int64_t>(it->second.offset);
            } else if (whence == 2) {
                base = static_cast<int64_t>(data.size());
            } else {
                set_errno(ctx, s, 22);  // EINVAL
                ctx.reg_write(kRegX0, UINT64_MAX);
                return;
            }
            int64_t next = base + off;
            if (next < 0) {
                set_errno(ctx, s, 22);  // EINVAL
                ctx.reg_write(kRegX0, UINT64_MAX);
                return;
            }
            it->second.offset = static_cast<size_t>(next);
            set_errno(ctx, s, 0);
            ctx.reg_write(kRegX0, static_cast<uint64_t>(next));
        });
        add_fn("_fstat", [write_darwin_stat, set_errno](const HookContext &ctx, FairPlayShims &s) {
            auto it = s.open_fds_.find(arg(ctx, 0));
            if (it == s.open_fds_.end()) {
                set_errno(ctx, s, 9);  // EBADF
                ctx.reg_write(kRegX0, UINT64_MAX);
                return;
            }
            write_darwin_stat(ctx, arg(ctx, 1), it->second.path, true, s.adi_files_[it->second.path].size());
            set_errno(ctx, s, 0);
            ctx.reg_write(kRegX0, 0);
        });
        add_fn("_ftruncate", [set_errno](const HookContext &ctx, FairPlayShims &s) {
            auto it = s.open_fds_.find(arg(ctx, 0));
            if (it == s.open_fds_.end()) {
                set_errno(ctx, s, 9);
                ctx.reg_write(kRegX0, UINT64_MAX);
                return;
            }
            uint64_t len = arg(ctx, 1);
            if (len > (4ULL << 20)) {
                set_errno(ctx, s, 22);
                ctx.reg_write(kRegX0, UINT64_MAX);
                return;
            }
            Bytes &data = s.adi_files_[it->second.path];
            data.resize(static_cast<size_t>(len), 0);
            if (it->second.offset > data.size()) it->second.offset = data.size();
            s.persist_vfs_file(it->second.path, data);
            set_errno(ctx, s, 0);
            ctx.reg_write(kRegX0, 0);
        });
        add_aliases({"_read", "_read$UNIX2003"}, [set_errno](const HookContext &ctx, FairPlayShims &s) {
            auto it = s.open_fds_.find(arg(ctx, 0));
            if (it == s.open_fds_.end()) {
                set_errno(ctx, s, 9);
                ctx.reg_write(kRegX0, UINT64_MAX);
                return;
            }
            uint64_t buf = arg(ctx, 1);
            size_t req = checked_sz(arg(ctx, 2));
            const Bytes &data = s.adi_files_[it->second.path];
            size_t rem = (it->second.offset < data.size()) ? (data.size() - it->second.offset) : 0;
            size_t n = std::min(req, rem);
            if (n != 0) {
                ctx.mem_write(buf, ByteSpan(data.data() + it->second.offset, n));
                it->second.offset += n;
            }
            set_errno(ctx, s, 0);
            ctx.reg_write(kRegX0, n);
        });
        add_aliases({"_pread", "_pread$UNIX2003"}, [set_errno](const HookContext &ctx, FairPlayShims &s) {
            auto it = s.open_fds_.find(arg(ctx, 0));
            if (it == s.open_fds_.end()) {
                set_errno(ctx, s, 9);
                ctx.reg_write(kRegX0, UINT64_MAX);
                return;
            }
            uint64_t buf = arg(ctx, 1);
            size_t req = checked_sz(arg(ctx, 2));
            int64_t off = static_cast<int64_t>(arg(ctx, 3));
            if (off < 0) {
                set_errno(ctx, s, 22);
                ctx.reg_write(kRegX0, UINT64_MAX);
                return;
            }
            const Bytes &data = s.adi_files_[it->second.path];
            size_t uoff = static_cast<size_t>(off);
            size_t rem = (uoff < data.size()) ? (data.size() - uoff) : 0;
            size_t n = std::min(req, rem);
            if (n != 0) ctx.mem_write(buf, ByteSpan(data.data() + uoff, n));
            set_errno(ctx, s, 0);
            ctx.reg_write(kRegX0, n);
        });
        add_fn("_write", [set_errno](const HookContext &ctx, FairPlayShims &s) {
            auto it = s.open_fds_.find(arg(ctx, 0));
            if (it == s.open_fds_.end()) {
                set_errno(ctx, s, 9);
                ctx.reg_write(kRegX0, UINT64_MAX);
                return;
            }
            uint64_t buf = arg(ctx, 1);
            size_t n = checked_sz(arg(ctx, 2));
            Bytes chunk = n ? ctx.mem_read(buf, n) : Bytes{};
            Bytes &data = s.adi_files_[it->second.path];
            if (it->second.offset + n > data.size()) data.resize(it->second.offset + n, 0);
            if (n != 0) std::memcpy(data.data() + it->second.offset, chunk.data(), n);
            it->second.offset += n;
            s.persist_vfs_file(it->second.path, data);
            set_errno(ctx, s, 0);
            ctx.reg_write(kRegX0, n);
        });
        add_aliases({"_pwrite", "_pwrite$UNIX2003"}, [set_errno](const HookContext &ctx, FairPlayShims &s) {
            auto it = s.open_fds_.find(arg(ctx, 0));
            if (it == s.open_fds_.end()) {
                set_errno(ctx, s, 9);
                ctx.reg_write(kRegX0, UINT64_MAX);
                return;
            }
            uint64_t buf = arg(ctx, 1);
            size_t n = checked_sz(arg(ctx, 2));
            int64_t off = static_cast<int64_t>(arg(ctx, 3));
            if (off < 0) {
                set_errno(ctx, s, 22);
                ctx.reg_write(kRegX0, UINT64_MAX);
                return;
            }
            size_t uoff = static_cast<size_t>(off);
            Bytes chunk = n ? ctx.mem_read(buf, n) : Bytes{};
            Bytes &data = s.adi_files_[it->second.path];
            if (uoff + n > data.size()) data.resize(uoff + n, 0);
            if (n != 0) std::memcpy(data.data() + uoff, chunk.data(), n);
            s.persist_vfs_file(it->second.path, data);
            set_errno(ctx, s, 0);
            ctx.reg_write(kRegX0, n);
        });
        add_fn("_rename", [norm_vfs_path, is_vfs_allowed, set_errno](const HookContext &ctx, FairPlayShims &s) {
            std::string src = norm_vfs_path(read_cstr(ctx, arg(ctx, 0)));
            std::string dst = norm_vfs_path(read_cstr(ctx, arg(ctx, 1)));
            auto it = s.adi_files_.find(src);
            if (!is_vfs_allowed(dst) || it == s.adi_files_.end()) {
                set_errno(ctx, s, 2);  // ENOENT
                ctx.reg_write(kRegX0, UINT64_MAX);
                return;
            }
            Bytes data = std::move(it->second);
            s.adi_files_.erase(it);
            s.remove_persisted_vfs_file(src);
            s.persist_vfs_file(dst, data);
            s.adi_files_[dst] = std::move(data);
            s.append_rpc_trace("rename(" + src + "->" + dst + ")");
            set_errno(ctx, s, 0);
            ctx.reg_write(kRegX0, 0);
        });
        add_fn("_unlink", [norm_vfs_path, is_vfs_allowed, set_errno](const HookContext &ctx, FairPlayShims &s) {
            std::string path = norm_vfs_path(read_cstr(ctx, arg(ctx, 0)));
            if (is_vfs_allowed(path) && s.adi_files_.erase(path) > 0) {
                s.remove_persisted_vfs_file(path);
                set_errno(ctx, s, 0);
                ctx.reg_write(kRegX0, 0);
                return;
            }
            set_errno(ctx, s, 2);
            ctx.reg_write(kRegX0, UINT64_MAX);
        });
        add_fn("_proc_pidpath", [](const HookContext &ctx, FairPlayShims &) {
            uint64_t buf = arg(ctx, 1), sz = arg(ctx, 2);
            static constexpr const char kPath[] =
                "/System/Library/PrivateFrameworks/CoreFP.framework/Versions/A/fairplayd";
            if (buf == 0 || sz < sizeof(kPath)) {
                ctx.reg_write(kRegX0, UINT64_MAX);
                return;
            }
            ctx.mem_write(buf, ByteSpan(reinterpret_cast<const uint8_t *>(kPath), sizeof(kPath)));
            ctx.reg_write(kRegX0, sizeof(kPath) - 1);
        });
        add_fn("_sysctlbyname", [](const HookContext &ctx, FairPlayShims &) {
            std::string name = read_cstr(ctx, arg(ctx, 0));
            uint64_t out = arg(ctx, 1), len_addr = arg(ctx, 2);
            Bytes val;
            if (name == "kern.monotonicclock" || name == "hw.ncpu" || name == "hw.logicalcpu" ||
                name == "hw.physicalcpu" || name == "hw.optional.arm64") {
                val.resize(4);
                store_le32(val.data(), 1);
            } else if (name == "hw.memsize") {
                val.resize(8);
                store_le64(val.data(), 8ULL << 30);
            } else if (name == "hw.machine") {
                val.assign({'a', 'r', 'm', '6', '4', '\0'});
            } else if (name == "hw.model") {
                static constexpr const char kM[] = "MacBookPro13,3";
                val.assign(kM, kM + sizeof(kM));
            } else if (name == "kern.osversion") {
                static constexpr const char kV[] = "16G29";
                val.assign(kV, kV + sizeof(kV));
            } else {
                ctx.reg_write(kRegX0, UINT64_MAX);
                return;
            }
            if (len_addr != 0) {
                uint64_t req = rd64(ctx, len_addr);
                if (out != 0 && req < val.size()) {
                    ctx.reg_write(kRegX0, UINT64_MAX);
                    return;
                }
                if (out != 0) ctx.mem_write(out, val);
                wr64(ctx, len_addr, val.size());
            }
            ctx.reg_write(kRegX0, 0);
        });
        add_fn("_sysconf", [](const HookContext &ctx, FairPlayShims &) {
            uint64_t res = UINT64_MAX;
            switch (arg(ctx, 0)) {
                case 29:
                    res = 4096;
                    break;
                case 57:
                case 58:
                    res = 1;
                    break;
                case 200:
                    res = kHeapSize / 4096;
                    break;
                default:
                    break;
            }
            ctx.reg_write(kRegX0, res);
        });
        add_fn("_kqueue", ret_const(6));
        add_fn("_dlopen", ret_const(0));
        add_fn("_dlsym", ret_const(0));
        add_fn("_xpc_connection_create_mach_service", [](const HookContext &ctx, FairPlayShims &s) {
            std::string name;
            uint64_t name_ptr = arg(ctx, 0);
            if (name_ptr != 0) {
                try {
                    name = read_cstr(ctx, name_ptr);
                } catch (...) {
                }
            }
            uint64_t flags = arg(ctx, 2);
            bool is_listener = (flags & 1ULL) != 0;
            uint64_t id = s.new_xpc_connection(name, is_listener, true);
            if (is_listener && (name == "com.apple.fairplayd.xpc" || s.xpc_listener_conn_ == 0)) {
                s.xpc_listener_conn_ = id;
                std::fprintf(stderr, "sapd[fairplay]: registered XPC listener '%s' (conn=%s flags=%llu)\n",
                             name.c_str(), hex_u64(id).c_str(), static_cast<unsigned long long>(flags));
            } else if (!is_listener && s.record_rpc_shims_ && !name.empty()) {
                s.append_rpc_trace("xpc_conn(" + name + ")");
            }
            ctx.reg_write(kRegX0, id);
        });
        add_fn("_xpc_connection_set_event_handler", [](const HookContext &ctx, FairPlayShims &s) {
            uint64_t conn = arg(ctx, 0), block = arg(ctx, 1);
            auto it = s.xpc_objects_.find(conn);
            if (it != s.xpc_objects_.end() && block != 0) {
                uint64_t stored = block;
                if (block >= kStackBase && block < kStackEnd) {
                    uint64_t desc = rd64(ctx, block + 24) & 0x0000ffffffffffffULL;
                    uint64_t sz = 64;
                    if (desc != 0) {
                        try {
                            uint64_t dsz = rd64(ctx, desc + 8);
                            if (dsz >= 32 && dsz <= 4096) sz = dsz;
                        } catch (...) {
                        }
                    }
                    Bytes raw = ctx.mem_read(block, static_cast<size_t>(sz));
                    stored = s.allocate(sz);
                    ctx.mem_write(stored, raw);
                }
                it->second.event_handler_block = stored;
            }
            ctx.reg_write(kRegX0, 0);
        });
        add_fn("_xpc_connection_send_message", [](const HookContext &ctx, FairPlayShims &s) {
            uint64_t msg = arg(ctx, 1);
            if (auto it = s.xpc_objects_.find(msg); it != s.xpc_objects_.end() && it->second.kind == XpcObjKind::Dictionary) {
                s.xpc_reply_entries_ = it->second.entries;
                s.has_xpc_reply_ = true;
            }
            ctx.reg_write(kRegX0, 0);
        });
        add_fn("_xpc_connection_send_message_with_reply_sync", [](const HookContext &ctx, FairPlayShims &s) {
            uint64_t conn_id = arg(ctx, 0);
            uint64_t req_id = arg(ctx, 1);
            std::string svc;
            if (auto cit = s.xpc_objects_.find(conn_id); cit != s.xpc_objects_.end()) {
                svc = cit->second.service_name;
            }
            std::vector<XpcEntry> req_entries;
            std::string req_keys;
            if (auto rit = s.xpc_objects_.find(req_id);
                rit != s.xpc_objects_.end() && rit->second.kind == XpcObjKind::Dictionary) {
                req_entries = rit->second.entries;
                for (const auto &e : req_entries) {
                    if (!req_keys.empty()) req_keys += ',';
                    req_keys += e.key;
                }
            }
            std::vector<XpcEntry> rep_entries;
            std::string rep_note = "empty";
            bool handled_inproc = false;
            (void)handled_inproc;
            if (!svc.empty() && s.xpc_sync_handler_) {
                try {
                    if (s.xpc_sync_handler_(svc, req_entries, rep_entries)) {
                        handled_inproc = true;
                        rep_note = "inproc(";
                        for (size_t i = 0; i < rep_entries.size(); ++i) {
                            if (i > 0) rep_note += ',';
                            rep_note += rep_entries[i].key;
                        }
                        rep_note += ')';
                    }
                } catch (const std::exception &e) {
                    rep_note = std::string("inproc_err:") + e.what();
                } catch (...) {
                    rep_note = "inproc_err";
                }
            }
#ifdef __APPLE__
            if (!handled_inproc && !svc.empty() && svc != "com.apple.fairplayd.xpc") {
                using xpc_obj_t = void *;
                using xpc_type_t = const void *;
                using create_conn_fn = xpc_obj_t (*)(const char *, void *, uint64_t);
                using set_eh_fn = void (*)(xpc_obj_t, void (^)(xpc_obj_t));
                using conn_op_fn = void (*)(xpc_obj_t);
                using send_sync_fn = xpc_obj_t (*)(xpc_obj_t, xpc_obj_t);
                using dict_create_fn = xpc_obj_t (*)(const char *const *, const xpc_obj_t *, size_t);
                using get_type_fn = xpc_type_t (*)(xpc_obj_t);
                using dict_apply_fn = bool (*)(xpc_obj_t, bool (^)(const char *, xpc_obj_t));
                using release_fn = void (*)(xpc_obj_t);
                using set_data_fn = void (*)(xpc_obj_t, const char *, const void *, size_t);
                using set_i64_fn = void (*)(xpc_obj_t, const char *, int64_t);
                using set_u64_fn = void (*)(xpc_obj_t, const char *, uint64_t);
                using set_bool_fn = void (*)(xpc_obj_t, const char *, bool);
                using set_str_fn = void (*)(xpc_obj_t, const char *, const char *);
                using data_ptr_fn = const void *(*)(xpc_obj_t);
                using data_len_fn = size_t (*)(xpc_obj_t);
                using i64_val_fn = int64_t (*)(xpc_obj_t);
                using u64_val_fn = uint64_t (*)(xpc_obj_t);
                using bool_val_fn = bool (*)(xpc_obj_t);
                using str_ptr_fn = const char *(*)(xpc_obj_t);

                auto fn_create = reinterpret_cast<create_conn_fn>(dlsym(RTLD_DEFAULT, "xpc_connection_create_mach_service"));
                auto fn_set_eh = reinterpret_cast<set_eh_fn>(dlsym(RTLD_DEFAULT, "xpc_connection_set_event_handler"));
                auto fn_resume = reinterpret_cast<conn_op_fn>(dlsym(RTLD_DEFAULT, "xpc_connection_resume"));
                auto fn_cancel = reinterpret_cast<conn_op_fn>(dlsym(RTLD_DEFAULT, "xpc_connection_cancel"));
                auto fn_send_sync = reinterpret_cast<send_sync_fn>(dlsym(RTLD_DEFAULT, "xpc_connection_send_message_with_reply_sync"));
                auto fn_dict_create = reinterpret_cast<dict_create_fn>(dlsym(RTLD_DEFAULT, "xpc_dictionary_create"));
                auto fn_get_type = reinterpret_cast<get_type_fn>(dlsym(RTLD_DEFAULT, "xpc_get_type"));
                auto fn_apply = reinterpret_cast<dict_apply_fn>(dlsym(RTLD_DEFAULT, "xpc_dictionary_apply"));
                auto fn_release = reinterpret_cast<release_fn>(dlsym(RTLD_DEFAULT, "xpc_release"));
                auto fn_set_data = reinterpret_cast<set_data_fn>(dlsym(RTLD_DEFAULT, "xpc_dictionary_set_data"));
                auto fn_set_i64 = reinterpret_cast<set_i64_fn>(dlsym(RTLD_DEFAULT, "xpc_dictionary_set_int64"));
                auto fn_set_u64 = reinterpret_cast<set_u64_fn>(dlsym(RTLD_DEFAULT, "xpc_dictionary_set_uint64"));
                auto fn_set_bool = reinterpret_cast<set_bool_fn>(dlsym(RTLD_DEFAULT, "xpc_dictionary_set_bool"));
                auto fn_set_str = reinterpret_cast<set_str_fn>(dlsym(RTLD_DEFAULT, "xpc_dictionary_set_string"));
                auto fn_data_ptr = reinterpret_cast<data_ptr_fn>(dlsym(RTLD_DEFAULT, "xpc_data_get_bytes_ptr"));
                auto fn_data_len = reinterpret_cast<data_len_fn>(dlsym(RTLD_DEFAULT, "xpc_data_get_length"));
                auto fn_i64_val = reinterpret_cast<i64_val_fn>(dlsym(RTLD_DEFAULT, "xpc_int64_get_value"));
                auto fn_u64_val = reinterpret_cast<u64_val_fn>(dlsym(RTLD_DEFAULT, "xpc_uint64_get_value"));
                auto fn_bool_val = reinterpret_cast<bool_val_fn>(dlsym(RTLD_DEFAULT, "xpc_bool_get_value"));
                auto fn_str_ptr = reinterpret_cast<str_ptr_fn>(dlsym(RTLD_DEFAULT, "xpc_string_get_string_ptr"));
                xpc_type_t t_dict = dlsym(RTLD_DEFAULT, "_xpc_type_dictionary");
                xpc_type_t t_data = dlsym(RTLD_DEFAULT, "_xpc_type_data");
                xpc_type_t t_i64 = dlsym(RTLD_DEFAULT, "_xpc_type_int64");
                xpc_type_t t_u64 = dlsym(RTLD_DEFAULT, "_xpc_type_uint64");
                xpc_type_t t_bool = dlsym(RTLD_DEFAULT, "_xpc_type_bool");
                xpc_type_t t_str = dlsym(RTLD_DEFAULT, "_xpc_type_string");
                xpc_type_t t_err = dlsym(RTLD_DEFAULT, "_xpc_type_error");

                if (fn_create && fn_set_eh && fn_resume && fn_cancel && fn_send_sync && fn_dict_create &&
                    fn_get_type && fn_apply && fn_release && t_dict) {
                    xpc_obj_t c = fn_create(svc.c_str(), nullptr, 0);
                    if (c != nullptr) {
                        fn_set_eh(c, ^(xpc_obj_t) {});
                        fn_resume(c);
                        xpc_obj_t m = fn_dict_create(nullptr, nullptr, 0);
                        for (const auto &e : req_entries) {
                            switch (e.kind) {
                                case XpcValKind::Data:
                                    if (fn_set_data) fn_set_data(m, e.key.c_str(), e.data.data(), e.data.size());
                                    break;
                                case XpcValKind::Int64:
                                    if (fn_set_i64) fn_set_i64(m, e.key.c_str(), e.i64);
                                    break;
                                case XpcValKind::Uint64:
                                    if (fn_set_u64) fn_set_u64(m, e.key.c_str(), e.u64);
                                    break;
                                case XpcValKind::Bool:
                                    if (fn_set_bool) fn_set_bool(m, e.key.c_str(), e.b);
                                    break;
                                case XpcValKind::String:
                                    if (fn_set_str) fn_set_str(m, e.key.c_str(), e.str.c_str());
                                    break;
                            }
                        }
                        xpc_obj_t r = fn_send_sync(c, m);
                        fn_release(m);
                        fn_cancel(c);
                        fn_release(c);
                        if (r != nullptr) {
                            xpc_type_t rt = fn_get_type(r);
                            if (rt == t_dict) {
                                std::vector<XpcEntry> *out_vec = &rep_entries;
                                fn_apply(r, ^bool(const char *k, xpc_obj_t v) {
                                    xpc_type_t vt = fn_get_type(v);
                                    XpcEntry ne;
                                    ne.key = k ? k : "";
                                    if (vt == t_data && fn_data_ptr && fn_data_len) {
                                        ne.kind = XpcValKind::Data;
                                        const uint8_t *bp = static_cast<const uint8_t *>(fn_data_ptr(v));
                                        size_t bl = fn_data_len(v);
                                        if (bp && bl > 0 && bl <= (4u << 20)) ne.data.assign(bp, bp + bl);
                                        out_vec->push_back(std::move(ne));
                                    } else if (vt == t_i64 && fn_i64_val) {
                                        ne.kind = XpcValKind::Int64;
                                        ne.i64 = fn_i64_val(v);
                                        out_vec->push_back(std::move(ne));
                                    } else if (vt == t_u64 && fn_u64_val) {
                                        ne.kind = XpcValKind::Uint64;
                                        ne.u64 = fn_u64_val(v);
                                        out_vec->push_back(std::move(ne));
                                    } else if (vt == t_bool && fn_bool_val) {
                                        ne.kind = XpcValKind::Bool;
                                        ne.b = fn_bool_val(v);
                                        out_vec->push_back(std::move(ne));
                                    } else if (vt == t_str && fn_str_ptr) {
                                        ne.kind = XpcValKind::String;
                                        const char *sp = fn_str_ptr(v);
                                        if (sp) ne.str = sp;
                                        out_vec->push_back(std::move(ne));
                                    }
                                    return true;
                                });
                                rep_note.clear();
                                for (const auto &e : rep_entries) {
                                    if (!rep_note.empty()) rep_note += ',';
                                    rep_note += e.key;
                                }
                                if (rep_note.empty()) rep_note = "dict0";
                            } else if (rt == t_err) {
                                rep_note = "xpc_err";
                            } else {
                                rep_note = "non_dict";
                            }
                            fn_release(r);
                        } else {
                            rep_note = "null";
                        }
                    }
                }
            }
#endif
            if (s.record_rpc_shims_) {
                s.append_rpc_trace("xpc_sync(" + svc + ":" + req_keys + ")->" + rep_note);
            }
            ctx.reg_write(kRegX0, s.new_xpc_dict_with_entries(std::move(rep_entries)));
        });
        add_aliases({"_xpc_dictionary_create", "_xpc_dictionary_create_empty", "_xpc_dictionary_create_reply"},
                    [](const HookContext &ctx, FairPlayShims &s) { ctx.reg_write(kRegX0, s.new_xpc_object(nullptr)); });
        add_fn("_xpc_dictionary_get_audit_token", [](const HookContext &ctx, FairPlayShims &s) {
            uint64_t tok = arg(ctx, 1);
            if (tok != 0) {
                uint8_t v[32] = {};
                store_le32(v + 0, UINT32_MAX);
                store_le32(v + 4, s.current_client_euid_);
                store_le32(v + 12, s.current_client_euid_);
                store_le32(v + 20, s.current_client_pid_);
                store_le32(v + 24, 100000);
                store_le32(v + 28, 1);
                ctx.mem_write(tok, ByteSpan(v, 32));
            }
            ctx.reg_write(kRegX0, 0);
        });
        add_fn("_xpc_dictionary_send_reply", [](const HookContext &ctx, FairPlayShims &s) {
            uint64_t msg = arg(ctx, 0);
            if (auto it = s.xpc_objects_.find(msg); it != s.xpc_objects_.end() && it->second.kind == XpcObjKind::Dictionary) {
                s.xpc_reply_entries_ = it->second.entries;
                s.has_xpc_reply_ = true;
            }
            ctx.reg_write(kRegX0, 0);
        });
        auto upsert_entry = [](XpcObj &dict, XpcEntry ent) {
            for (auto &cur : dict.entries) {
                if (cur.key == ent.key) {
                    cur = std::move(ent);
                    return;
                }
            }
            dict.entries.push_back(std::move(ent));
        };
        add_fn("_xpc_dictionary_set_data", [upsert_entry](const HookContext &ctx, FairPlayShims &s) {
            uint64_t obj = arg(ctx, 0), key_ptr = arg(ctx, 1), addr = arg(ctx, 2), len = arg(ctx, 3);
            if (len > (1ULL << 20)) bail("XPC data exceeds guest limit");
            std::string key = key_ptr ? read_cstr(ctx, key_ptr) : std::string();
            Bytes data = (len && addr) ? ctx.mem_read(addr, static_cast<size_t>(len)) : Bytes{};
            if (auto it = s.xpc_objects_.find(obj); it != s.xpc_objects_.end()) {
                it->second.data = data;
                it->second.has_data = true;
                if (!key.empty()) {
                    XpcEntry ent;
                    ent.key = std::move(key);
                    ent.kind = XpcValKind::Data;
                    ent.data = std::move(data);
                    upsert_entry(it->second, std::move(ent));
                }
            }
            ctx.reg_write(kRegX0, 0);
        });
        add_fn("_xpc_dictionary_set_int64", [upsert_entry](const HookContext &ctx, FairPlayShims &s) {
            uint64_t obj = arg(ctx, 0), key_ptr = arg(ctx, 1);
            int64_t val = static_cast<int64_t>(arg(ctx, 2));
            if (auto it = s.xpc_objects_.find(obj); it != s.xpc_objects_.end() && key_ptr != 0) {
                XpcEntry ent;
                ent.key = read_cstr(ctx, key_ptr);
                ent.kind = XpcValKind::Int64;
                ent.i64 = val;
                upsert_entry(it->second, std::move(ent));
            }
            ctx.reg_write(kRegX0, 0);
        });
        add_fn("_xpc_dictionary_set_uint64", [upsert_entry](const HookContext &ctx, FairPlayShims &s) {
            uint64_t obj = arg(ctx, 0), key_ptr = arg(ctx, 1), val = arg(ctx, 2);
            if (auto it = s.xpc_objects_.find(obj); it != s.xpc_objects_.end() && key_ptr != 0) {
                XpcEntry ent;
                ent.key = read_cstr(ctx, key_ptr);
                ent.kind = XpcValKind::Uint64;
                ent.u64 = val;
                upsert_entry(it->second, std::move(ent));
            }
            ctx.reg_write(kRegX0, 0);
        });
        add_fn("_xpc_dictionary_set_bool", [upsert_entry](const HookContext &ctx, FairPlayShims &s) {
            uint64_t obj = arg(ctx, 0), key_ptr = arg(ctx, 1);
            bool val = arg(ctx, 2) != 0;
            if (auto it = s.xpc_objects_.find(obj); it != s.xpc_objects_.end() && key_ptr != 0) {
                XpcEntry ent;
                ent.key = read_cstr(ctx, key_ptr);
                ent.kind = XpcValKind::Bool;
                ent.b = val;
                upsert_entry(it->second, std::move(ent));
            }
            ctx.reg_write(kRegX0, 0);
        });
        add_fn("_xpc_dictionary_set_string", [upsert_entry](const HookContext &ctx, FairPlayShims &s) {
            uint64_t obj = arg(ctx, 0), key_ptr = arg(ctx, 1), val_ptr = arg(ctx, 2);
            if (auto it = s.xpc_objects_.find(obj); it != s.xpc_objects_.end() && key_ptr != 0 && val_ptr != 0) {
                XpcEntry ent;
                ent.key = read_cstr(ctx, key_ptr);
                ent.kind = XpcValKind::String;
                ent.str = read_cstr(ctx, val_ptr);
                upsert_entry(it->second, std::move(ent));
            }
            ctx.reg_write(kRegX0, 0);
        });
        add_fn("_xpc_dictionary_set_value", [upsert_entry](const HookContext &ctx, FairPlayShims &s) {
            uint64_t obj = arg(ctx, 0), key_ptr = arg(ctx, 1), val_id = arg(ctx, 2);
            auto dit = s.xpc_objects_.find(obj);
            auto vit = s.xpc_objects_.find(val_id);
            if (dit != s.xpc_objects_.end() && vit != s.xpc_objects_.end() && key_ptr != 0) {
                XpcEntry ent;
                ent.key = read_cstr(ctx, key_ptr);
                if (vit->second.kind == XpcObjKind::Int64) {
                    ent.kind = XpcValKind::Int64;
                    ent.i64 = vit->second.i64;
                    upsert_entry(dit->second, std::move(ent));
                } else if (vit->second.kind == XpcObjKind::Uint64) {
                    ent.kind = XpcValKind::Uint64;
                    ent.u64 = vit->second.u64;
                    upsert_entry(dit->second, std::move(ent));
                } else if (vit->second.kind == XpcObjKind::Bool) {
                    ent.kind = XpcValKind::Bool;
                    ent.b = vit->second.b;
                    upsert_entry(dit->second, std::move(ent));
                } else if (vit->second.kind == XpcObjKind::String) {
                    ent.kind = XpcValKind::String;
                    ent.str = vit->second.str;
                    upsert_entry(dit->second, std::move(ent));
                } else if (vit->second.kind == XpcObjKind::Data || vit->second.has_data) {
                    ent.kind = XpcValKind::Data;
                    ent.data = vit->second.data;
                    upsert_entry(dit->second, std::move(ent));
                }
            }
            ctx.reg_write(kRegX0, 0);
        });
        add_fn("_xpc_dictionary_get_data", [](const HookContext &ctx, FairPlayShims &s) {
            uint64_t obj = arg(ctx, 0), key_ptr = arg(ctx, 1), len_addr = arg(ctx, 2);
            auto it = s.xpc_objects_.find(obj);
            if (it == s.xpc_objects_.end()) {
                if (len_addr != 0) wr64(ctx, len_addr, 0);
                ctx.reg_write(kRegX0, 0);
                return;
            }
            std::string key = key_ptr ? read_cstr(ctx, key_ptr) : std::string();
            for (auto &e : it->second.entries) {
                if (e.key == key && e.kind == XpcValKind::Data) {
                    if (e.guest_addr == 0) {
                        e.guest_addr = s.allocate(std::max<size_t>(e.data.size(), 1));
                        if (!e.data.empty()) ctx.mem_write(e.guest_addr, e.data);
                    }
                    if (len_addr != 0) wr64(ctx, len_addr, e.data.size());
                    ctx.reg_write(kRegX0, e.guest_addr);
                    return;
                }
            }
            if (!it->second.has_data) {
                if (len_addr != 0) wr64(ctx, len_addr, 0);
                ctx.reg_write(kRegX0, 0);
                return;
            }
            XpcObj &val = it->second;
            if (val.data_addr == 0) {
                val.data_addr = s.allocate(std::max<size_t>(val.data.size(), 1));
                if (!val.data.empty()) ctx.mem_write(val.data_addr, val.data);
            }
            if (len_addr != 0) wr64(ctx, len_addr, val.data.size());
            ctx.reg_write(kRegX0, val.data_addr);
        });
        add_fn("_xpc_dictionary_get_int64", [](const HookContext &ctx, FairPlayShims &s) {
            uint64_t obj = arg(ctx, 0), key_ptr = arg(ctx, 1);
            auto it = s.xpc_objects_.find(obj);
            if (it != s.xpc_objects_.end() && key_ptr != 0) {
                std::string key = read_cstr(ctx, key_ptr);
                for (const auto &e : it->second.entries) {
                    if (e.key == key && e.kind == XpcValKind::Int64) {
                        ctx.reg_write(kRegX0, static_cast<uint64_t>(e.i64));
                        return;
                    }
                }
            }
            ctx.reg_write(kRegX0, 0);
        });
        add_fn("_xpc_dictionary_get_uint64", [](const HookContext &ctx, FairPlayShims &s) {
            uint64_t obj = arg(ctx, 0), key_ptr = arg(ctx, 1);
            auto it = s.xpc_objects_.find(obj);
            if (it != s.xpc_objects_.end() && key_ptr != 0) {
                std::string key = read_cstr(ctx, key_ptr);
                for (const auto &e : it->second.entries) {
                    if (e.key == key && e.kind == XpcValKind::Uint64) {
                        ctx.reg_write(kRegX0, e.u64);
                        return;
                    }
                }
            }
            ctx.reg_write(kRegX0, 0);
        });
        add_fn("_xpc_dictionary_get_bool", [](const HookContext &ctx, FairPlayShims &s) {
            uint64_t obj = arg(ctx, 0), key_ptr = arg(ctx, 1);
            auto it = s.xpc_objects_.find(obj);
            if (it != s.xpc_objects_.end() && key_ptr != 0) {
                std::string key = read_cstr(ctx, key_ptr);
                for (const auto &e : it->second.entries) {
                    if (e.key == key && e.kind == XpcValKind::Bool) {
                        ctx.reg_write(kRegX0, e.b ? 1ULL : 0ULL);
                        return;
                    }
                }
            }
            ctx.reg_write(kRegX0, 0);
        });
        add_fn("_xpc_dictionary_get_string", [](const HookContext &ctx, FairPlayShims &s) {
            uint64_t obj = arg(ctx, 0), key_ptr = arg(ctx, 1);
            auto it = s.xpc_objects_.find(obj);
            if (it != s.xpc_objects_.end() && key_ptr != 0) {
                std::string key = read_cstr(ctx, key_ptr);
                for (auto &e : it->second.entries) {
                    if (e.key == key && e.kind == XpcValKind::String) {
                        if (e.guest_addr == 0) {
                            Bytes nul(e.str.begin(), e.str.end());
                            nul.push_back(0);
                            e.guest_addr = s.allocate(nul.size());
                            ctx.mem_write(e.guest_addr, nul);
                        }
                        ctx.reg_write(kRegX0, e.guest_addr);
                        return;
                    }
                }
            }
            ctx.reg_write(kRegX0, 0);
        });
        add_fn("_xpc_dictionary_get_value", [](const HookContext &ctx, FairPlayShims &s) {
            uint64_t obj = arg(ctx, 0), key_ptr = arg(ctx, 1);
            auto it = s.xpc_objects_.find(obj);
            if (it == s.xpc_objects_.end() || key_ptr == 0) {
                ctx.reg_write(kRegX0, 0);
                return;
            }
            std::string key = read_cstr(ctx, key_ptr);
            for (const auto &e : it->second.entries) {
                if (e.key != key) continue;
                uint64_t vid = ++s.xpc_next_;
                XpcObj v;
                switch (e.kind) {
                    case XpcValKind::Int64:
                        v.kind = XpcObjKind::Int64;
                        v.i64 = e.i64;
                        break;
                    case XpcValKind::Uint64:
                        v.kind = XpcObjKind::Uint64;
                        v.u64 = e.u64;
                        break;
                    case XpcValKind::Bool:
                        v.kind = XpcObjKind::Bool;
                        v.b = e.b;
                        break;
                    case XpcValKind::String:
                        v.kind = XpcObjKind::String;
                        v.str = e.str;
                        break;
                    case XpcValKind::Data:
                        v.kind = XpcObjKind::Data;
                        v.data = e.data;
                        v.has_data = true;
                        break;
                }
                s.xpc_objects_.emplace(vid, std::move(v));
                ctx.reg_write(kRegX0, vid);
                return;
            }
            ctx.reg_write(kRegX0, 0);
        });
        add_fn("_xpc_int64_get_value", [](const HookContext &ctx, FairPlayShims &s) {
            auto it = s.xpc_objects_.find(arg(ctx, 0));
            ctx.reg_write(kRegX0, (it != s.xpc_objects_.end() && it->second.kind == XpcObjKind::Int64)
                                      ? static_cast<uint64_t>(it->second.i64)
                                      : 0ULL);
        });
        add_fn("_xpc_uint64_get_value", [](const HookContext &ctx, FairPlayShims &s) {
            auto it = s.xpc_objects_.find(arg(ctx, 0));
            ctx.reg_write(kRegX0, (it != s.xpc_objects_.end() && it->second.kind == XpcObjKind::Uint64) ? it->second.u64
                                                                                                         : 0ULL);
        });
        add_fn("_xpc_bool_get_value", [](const HookContext &ctx, FairPlayShims &s) {
            auto it = s.xpc_objects_.find(arg(ctx, 0));
            ctx.reg_write(kRegX0, (it != s.xpc_objects_.end() && it->second.kind == XpcObjKind::Bool && it->second.b)
                                      ? 1ULL
                                      : 0ULL);
        });
        add_fn("_xpc_copy_description", [](const HookContext &ctx, FairPlayShims &s) {
            const char desc[] = "<xpc>";
            uint64_t p = s.allocate(sizeof(desc));
            ctx.mem_write(p, ByteSpan(reinterpret_cast<const uint8_t *>(desc), sizeof(desc)));
            ctx.reg_write(kRegX0, p);
        });
        add_fn("_xpc_get_type", [](const HookContext &ctx, FairPlayShims &s) {
            auto it = s.xpc_objects_.find(arg(ctx, 0));
            if (it == s.xpc_objects_.end()) {
                ctx.reg_write(kRegX0, 0ULL);
                return;
            }
            switch (it->second.kind) {
                case XpcObjKind::Dictionary:
                    ctx.reg_write(kRegX0, s.symbols_.at("__xpc_type_dictionary"));
                    break;
                case XpcObjKind::Int64:
                    ctx.reg_write(kRegX0, s.symbols_.at("__xpc_type_int64"));
                    break;
                case XpcObjKind::Connection:
                    ctx.reg_write(kRegX0, kFpXpcDictType + 10);
                    break;
                default:
                    ctx.reg_write(kRegX0, kFpXpcDictType + 11);
                    break;
            }
        });
        add_fn("_xpc_retain", [](const HookContext &ctx, FairPlayShims &s) {
            uint64_t id = arg(ctx, 0);
            if (auto it = s.xpc_objects_.find(id); it != s.xpc_objects_.end()) ++it->second.refs;
            ctx.reg_write(kRegX0, id);
        });
        add_fn("_xpc_release", [](const HookContext &ctx, FairPlayShims &s) {
            uint64_t id = arg(ctx, 0);
            if (auto it = s.xpc_objects_.find(id); it != s.xpc_objects_.end() && !it->second.pinned) {
                if (--it->second.refs <= 0) s.release_xpc_object(ctx, id);
            }
            ctx.reg_write(kRegX0, 0);
        });

        const uint8_t zeros[8] = {};
        errno_ = add_data("guest.errno", ByteSpan(zeros, 8));
        const uint8_t guard[8] = {0xa5, 0x71, 0x3c, 0xd9, 0x86, 0x42, 0xef, 0x10};
        add_data("___stack_chk_guard", ByteSpan(guard, 8));
        for (const char *n : {"_NDR_record", "_kCFAllocatorDefault", "_kCFAllocatorNull",
                              "_kDADiskDescriptionVolumeUUIDKey", "_kIOMasterPortDefault"}) {
            add_data(n, ByteSpan(zeros, 8));
        }
        auto add_u64_data = [&](const char *n, uint64_t v) {
            uint8_t b[8];
            store_le64(b, v);
            add_data(n, ByteSpan(b, 8));
        };
        add_u64_data("_kCFBooleanFalse", kFpBoolFalseHandle);
        add_u64_data("_kCFBooleanTrue", kFpBoolTrueHandle);
        add_u64_data("_kCFRunLoopDefaultMode", kFpFakeHandle);
        add_u64_data("_kIOMainPortDefault", 0);
        add_u64_data("_mach_task_self_", 1);
        add_u64_data("_bootstrap_port", 1);
        add_u64_data("_vm_page_size", 4096);
        add_u64_data("_vm_page_mask", 4095);
        add_u64_data("__os_log_default", kFpFakeHandle);
        add_u64_data("__xpc_type_dictionary", kFpXpcDictType);
        add_u64_data("__xpc_type_error", kFpXpcDictType + 1);
        add_u64_data("__xpc_error_connection_invalid", kFpXpcDictType + 2);
        add_u64_data("__xpc_type_int64", kFpXpcDictType + 3);
        add_u64_data("__xpc_error_connection_interrupted", kFpXpcDictType + 4);
        add_u64_data("__xpc_error_peer_code_signing_requirement", kFpXpcDictType + 5);
        add_u64_data("__xpc_error_termination_imminent", kFpXpcDictType + 6);
        const uint8_t zero64[64] = {};
        for (const char *n : {
                 "___CFConstantStringClassReference", "_kCFTypeArrayCallBacks",
                 "_kCFTypeDictionaryKeyCallBacks", "_kCFTypeDictionaryValueCallBacks", "__dispatch_main_q",
                 "__NSConcreteGlobalBlock", "__NSConcreteStackBlock", "__objc_empty_cache",
                 "_OBJC_METACLASS_$_NSObject", "_OBJC_CLASS_$_AKDevice", "_OBJC_CLASS_$_ASDRepairOptions",
                 "_OBJC_CLASS_$_ASDRepairService", "_OBJC_CLASS_$_NSBundle", "_OBJC_CLASS_$_NSData",
                 "_OBJC_CLASS_$_NSDate", "_OBJC_CLASS_$_NSFileManager", "_OBJC_CLASS_$_NSNumber",
                 "_OBJC_CLASS_$_NSObject", "_OBJC_CLASS_$_NSString", "_kSecPolicyAppleRevocation",
                 "_kSecPolicyAppleX509Basic", "_kSecPolicyMacAppStoreReceipt", "_kSecPolicyRevocationFlags",
                 "_kSecPropertyKeyLabel", "_kSecPropertyKeyValue",
             }) {
            add_data(n, ByteSpan(zero64, 64));
        }
    }

    void dispatch(const HookContext &ctx, uint64_t address) {
        if (address < kShimBase) bail("FairPlay guest entered invalid service address " + hex_u64(address));
        uint64_t rel = address - kShimBase;
        if (rel % kSlotSize != 0) bail("FairPlay guest entered misaligned service address " + hex_u64(address));
        size_t idx = static_cast<size_t>(rel / kSlotSize);
        if (idx >= entries_.size()) bail("FairPlay guest entered unknown service address " + hex_u64(address));
        if (trace_shims_) {
            std::fprintf(stderr, "fp-shim: %s(x0=%s x1=%s x2=%s)\n", entries_[idx].name.c_str(),
                         hex_u64(arg(ctx, 0)).c_str(), hex_u64(arg(ctx, 1)).c_str(), hex_u64(arg(ctx, 2)).c_str());
        }
        if (record_rpc_shims_) {
            const std::string &n = entries_[idx].name;
            bool noise = (n == "_malloc" || n == "_free" || n == "_calloc" || n == "_realloc" || n == "_memcpy" ||
                          n == "_memmove" || n == "_memset" || n == "_memcmp" || n == "___memcpy_chk" ||
                          n == "___memset_chk" || n == "___chkstk_darwin" || n == "_strlen" || n == "_strnlen" ||
                          n == "_arc4random" || n == "_gettimeofday" || n == "_CFRelease" ||
                          n == "_CFBooleanGetTypeID" || n == "_CFGetTypeID" || n == "_CFBooleanGetValue" ||
                          n == "_CFStringCreateWithCStringNoCopy" || n == "_SecTaskCreateWithAuditToken" ||
                          n == "_SecTaskCopyValueForEntitlement" || n == "_IORegistryEntryCreateCFProperty" ||
                          n == "_MGCopyAnswer" || n == "_xpc_get_type" || n == "_xpc_release" ||
                          n == "_xpc_dictionary_get_audit_token" || n == "_xpc_dictionary_get_data" ||
                          n == "_xpc_dictionary_create_reply" || n == "_xpc_dictionary_set_data" ||
                          n == "_xpc_dictionary_set_int64" || n == "_xpc_connection_send_message" ||
                          n.rfind("_pthread_rwlock_", 0) == 0 || n.rfind("_pthread_mutex_", 0) == 0);
            if (!noise) append_rpc_trace(n);
        }
        entries_[idx].fn(ctx, *this);
    }

    Arm64Engine *engine_ = nullptr;
    bool installed_ = false;
    bool pause_run_loop_ = false;
    bool paused_run_loop_ = false;
    bool trace_shims_ = false;
    bool record_rpc_shims_ = false;
    uint64_t code_cursor_ = kShimBase;
    uint64_t data_cursor_ = kShimBase + kShimCodeSize;
    std::unordered_map<std::string, uint64_t> symbols_;
    std::vector<Entry> entries_;
    std::vector<std::pair<uint64_t, Bytes>> pending_data_;
    std::optional<std::string> fault_;
    std::vector<uint64_t> callback_returns_;
    uint64_t errno_ = 0;
    uint64_t heap_cursor_ = 0;
    std::unordered_map<uint64_t, Allocation> allocations_;
    std::vector<FreeBlock> free_blocks_;
    uint32_t iterator_ = 0;
    uint64_t mach_port_callback_ = 0;
    uint64_t mach_port_context_ = 0;
    uint64_t mach_port_info_ = 0;
    Bytes mach_message_reply_;
    FairPlayIoHandler fairplay_handler_;
    FairPlayMachRpcHandler mach_rpc_handler_;
    XpcSyncHandler xpc_sync_handler_;
    std::array<uint8_t, 16> host_uuid_ = {0x4f, 0x6e, 0x65, 0x69, 0x4f, 0x53, 0x46, 0x50,
                                          0x26, 0x41, 0x34, 0x33, 0x34, 0x00, 0x00, 0x01};
    std::array<uint8_t, 6> mac_override_ = {};
    bool has_mac_override_ = false;
    std::string vfs_dir_;
    std::unordered_map<std::string, Bytes> adi_files_;
    uint64_t aes_vtable_ = 0;
    uint64_t aes_service_ = 0;
    uint64_t buffer_vtable_ = 0;
    uint64_t passwd_guest_ = 0;
    struct OpenFd {
        std::string path;
        size_t offset = 0;
    };
    struct CfData {
        Bytes bytes;
        uint64_t guest_addr = 0;
    };
    std::unordered_set<std::string> vfs_dirs_;
    std::unordered_map<uint64_t, OpenFd> open_fds_;
    uint64_t next_fd_ = 10;
    uint32_t rejected_open_logs_ = 0;
    std::unordered_map<uint64_t, XpcObj> xpc_objects_;
    uint64_t xpc_next_ = 0xffff000000000000ULL;
    uint64_t xpc_listener_conn_ = 0;
    bool has_xpc_reply_ = false;
    std::vector<XpcEntry> xpc_reply_entries_;
    std::vector<std::pair<uint64_t, uint64_t>> spawned_threads_;
    uint64_t cf_next_ = 0xffff200000000000ULL;
    uint32_t next_mach_port_ = 1;
    std::unordered_map<uint64_t, CfMachPortEntry> cf_mach_ports_;
    std::unordered_map<uint32_t, CfMachPortEntry> cf_port_by_num_;
    std::unordered_map<uint64_t, CfData> cf_datas_;
    std::unordered_map<uint64_t, std::vector<uint64_t>> cf_arrays_;
    std::unordered_map<uint64_t, std::vector<std::pair<uint64_t, uint64_t>>> cf_dicts_;
    std::unordered_set<uint64_t> cf_strings_;
    std::string rpc_trace_;
    uint64_t current_fp_client_id_ = 1974055701ULL;
    uint32_t current_client_pid_ = 123u;
    uint32_t current_client_euid_ = 0u;
    uint64_t current_ent_mask_ = 0ULL;
};

class FairPlayMachine {
 public:
    FairPlayMachine(std::string name, ByteSpan image_bytes, uint64_t load_base, uint64_t kernel_base,
                    bool pause_run_loop, const std::array<uint8_t, 16> &host_uuid)
        : shims_(pause_run_loop) {
        MachImage img = MachImage::open(std::move(name), image_bytes);
        img.prepare_at(load_base);
        shims_.set_host_uuid(host_uuid);
        shims_.install(guest_.engine());

        for (const auto &region : img.mapped_regions()) {
            guest_.engine().mem_map(region.address, static_cast<size_t>(region.size));
        }
        img.load_segments_only(guest_.engine());
        auto resolver = [this](const std::string &sym) { return shims_.resolve(sym); };
        img.apply_chained(guest_.engine(), resolver);
        if (kernel_base != 0) {
            img.relocate_kernel_cache_pointers(guest_.engine(), kernel_base, resolver);
        }
    }

    GuestMachine &guest() { return guest_; }
    FairPlayShims &shims() { return shims_; }

    uint64_t invoke(uint64_t fn, std::initializer_list<uint64_t> args) {
        shims_.reset_call_state();
        try {
            uint64_t result = guest_.invoke(fn, args);
            if (auto fault = shims_.take_fault()) bail(*fault);
            return result;
        } catch (...) {
            if (auto fault = shims_.take_fault()) bail(*fault);
            if (shims_.paused_run_loop()) return 0;
            throw;
        }
    }

 private:
    GuestMachine guest_;
    FairPlayShims shims_;
};

uint64_t find_macho_main_entry_off(ByteSpan bytes) {
    if (bytes.size() < 32 || le32(bytes.data()) != 0xfeedfacfu) bail("daemon image is not 64-bit Mach-O");
    uint32_t ncmds = le32(bytes.data() + 16);
    uint32_t sizeofcmds = le32(bytes.data() + 20);
    if (32u + sizeofcmds > bytes.size()) bail("daemon Mach-O load commands exceed image");
    size_t pos = 32;
    for (uint32_t i = 0; i < ncmds; ++i) {
        if (pos + 8 > 32u + sizeofcmds) break;
        uint32_t cmd = le32(bytes.data() + pos);
        uint32_t cmdsize = le32(bytes.data() + pos + 4);
        if (cmdsize < 8 || pos + cmdsize > 32u + sizeofcmds) bail("invalid Mach-O load command size");
        if (cmd == 0x80000028u && cmdsize >= 24) {  // LC_MAIN
            return le64(bytes.data() + pos + 8);
        }
        pos += cmdsize;
    }
    bail("daemon Mach-O has no LC_MAIN entry point");
}

class FairPlayRuntime {
 public:
    FairPlayRuntime(ByteSpan fairplayd_bytes, ByteSpan kext_bytes, const uint8_t *host_uuid_16) {
        uuid_ = {0x4f, 0x6e, 0x65, 0x69, 0x4f, 0x53, 0x46, 0x50,
                 0x26, 0x41, 0x34, 0x33, 0x34, 0x00, 0x00, 0x01};
        if (host_uuid_16) std::memcpy(uuid_.data(), host_uuid_16, 16);

        fairplay_ =
            std::make_unique<FairPlayMachine>("fairplayd", fairplayd_bytes, kFpDaemonBase, 0, true, uuid_);
        if (!kext_bytes.empty()) {
            kernel_ = std::make_unique<FairPlayMachine>("FairPlayIOKit", kext_bytes, kFpKextBase, kFpKernelBase, false,
                                                        uuid_);
            kernel_->shims().set_mach_rpc_handler([this](const Bytes &req, size_t recv_size) {
                return handle_mach_rpc_locked(req, recv_size);
            });
            init_kernel_locked();
        }
        fairplay_->shims().set_fairplay_handler(
            [this](uint32_t selector, const Bytes &in, const Bytes &indirect, size_t out_cap) {
                return handle_iokit_locked(selector, in, indirect, out_cap);
            });
        fairplay_->shims().set_xpc_sync_handler(
            [this](const std::string &svc, std::vector<FairPlayShims::XpcEntry> req,
                   std::vector<FairPlayShims::XpcEntry> &rep) { return handle_inproc_xpc_sync_locked(svc, std::move(req), rep); });
        (void)fairplay_->invoke(kFpDaemonEntry, {0, 0, 0});
        if (fairplay_->shims().mach_port_callback() == 0) {
            bail("macOS fairplayd did not register a CFMachPort callback during initialization");
        }
        auto threads = fairplay_->shims().take_spawned_threads();
        for (const auto &[fn, fn_arg] : threads) {
            std::fprintf(stderr, "sapd[fairplay]: running spawned init thread fn=%s arg=%s\n", hex_u64(fn).c_str(),
                         hex_u64(fn_arg).c_str());
            try {
                fairplay_->guest().begin_call();
                (void)fairplay_->invoke(fn, {fn_arg});
                fairplay_->guest().clear_scratch();
            } catch (const std::exception &e) {
                std::fprintf(stderr, "sapd[fairplay]: spawned init thread %s ended: %s\n", hex_u64(fn).c_str(),
                             e.what());
                fairplay_->guest().clear_scratch();
            }
        }
    }

    Bytes mach_rpc(ByteSpan request, size_t receive_cap) {
        std::lock_guard<std::mutex> lk(mu_);
        Bytes req(request.begin(), request.end());
        return handle_mach_rpc_locked(req, receive_cap);
    }

    // Wire format "FPME":
    //   [4B "FPME"][u32 msg_len][u32 ool_count][msg_bytes[msg_len]]
    //   followed by ool_count * [u32 desc_index][u32 blob_len][blob_bytes[blob_len]]
    Bytes mach_rpc_envelope(ByteSpan env, size_t receive_cap) {
        std::lock_guard<std::mutex> lk(mu_);
        return mach_rpc_envelope_on_locked(*fairplay_, "fairplayd", env, receive_cap, true);
    }

    Bytes lskd_mach_rpc_envelope(ByteSpan env, size_t receive_cap) {
        std::lock_guard<std::mutex> lk(mu_);
        if (!lskdd_) bail("macOS lskdd Unicorn daemon is not loaded");
        return mach_rpc_envelope_on_locked(*lskdd_, "lskdd", env, receive_cap, false);
    }

    Bytes mach_rpc_envelope_on_locked(FairPlayMachine &daemon, const char *daemon_name, ByteSpan env,
                                      size_t receive_cap, bool allow_remap_1203) {
        constexpr uint32_t kComplexBit = 0x80000000u;
        constexpr uint8_t kOolDescType = 1u;
        constexpr size_t kMaxBlob = 16u << 20;
        if (env.size() < 12 || std::memcmp(env.data(), "FPME", 4) != 0) bail("invalid FPME envelope header");
        uint32_t msg_len = le32(env.data() + 4);
        uint32_t ool_count = le32(env.data() + 8);
        if (msg_len < 24 || msg_len > (1u << 20) || ool_count > 64) bail("invalid FPME envelope sizes");
        size_t pos = 12;
        if (pos + msg_len > env.size()) bail("truncated FPME message body");
        Bytes msg(env.data() + pos, env.data() + pos + msg_len);
        pos += msg_len;

        std::vector<std::pair<uint32_t, Bytes>> in_ools;
        in_ools.reserve(ool_count);
        for (uint32_t i = 0; i < ool_count; ++i) {
            if (pos + 8 > env.size()) bail("truncated FPME OOL header");
            uint32_t desc_idx = le32(env.data() + pos);
            uint32_t blob_len = le32(env.data() + pos + 4);
            pos += 8;
            if (blob_len > kMaxBlob || pos + blob_len > env.size()) bail("truncated FPME OOL payload");
            in_ools.emplace_back(desc_idx, Bytes(env.data() + pos, env.data() + pos + blob_len));
            pos += blob_len;
        }

        uint64_t cb = daemon.shims().mach_port_callback();
        if (cb == 0) bail(std::string(daemon_name) + " installed no message callback");
        auto &g = daemon.guest();
        g.begin_call();
        std::vector<uint64_t> in_ool_addrs;
        struct Clear {
            GuestMachine &g;
            FairPlayShims &shims;
            std::vector<uint64_t> &ool_addrs;
            ~Clear() {
                for (uint64_t addr : ool_addrs) {
                    if (addr != 0 && shims.is_allocated(addr)) {
                        shims.release_host(g.engine(), addr);
                    }
                }
                g.clear_scratch();
            }
        } guard{g, daemon.shims(), in_ool_addrs};

        uint32_t bits = le32(msg.data());
        uint32_t msgh_size = le32(msg.data() + 4);
        uint32_t req_id = le32(msg.data() + 20);
        // iOS 27.3 fairplayd.H2 puts the 24-byte simple version/info MIG routine at 1203;
        // macOS 27.0.1 fairplayd_26A434 puts the identical routine at 1204 (reply 1304, 52 bytes).
        bool remap_1203 = allow_remap_1203 && (req_id == 1203u && (bits & kComplexBit) == 0 && msgh_size == 24u);
        if (remap_1203) {
            store_le32(msg.data() + 20, 1204u);
        }

        auto desc_stride = [](uint8_t dtype) -> size_t {
            // User-space arm64 Mach: mach_msg_port_descriptor_t (type 0) is 12 bytes;
            // OOL / OOL_PORTS / GUARDED_PORT descriptors (types 1, 2, 4) are 16 bytes.
            return dtype == 0u ? 12u : 16u;
        };

        if ((bits & kComplexBit) != 0 && msg.size() >= 28) {
            uint32_t desc_count = le32(msg.data() + 24);
            std::vector<size_t> desc_offsets;
            size_t doff = 28;
            for (uint32_t i = 0; i < desc_count && doff + 12 <= msg.size(); ++i) {
                uint8_t dtype = msg[doff + 11];
                size_t step = desc_stride(dtype);
                if (doff + step > msg.size()) break;
                desc_offsets.push_back(doff);
                doff += step;
            }
            for (const auto &ool : in_ools) {
                uint32_t idx = ool.first;
                if (idx >= desc_offsets.size()) bail("FPME OOL descriptor index out of range");
                size_t off = desc_offsets[idx];
                if (off + 16 > msg.size()) bail("FPME OOL descriptor truncated");
                uint64_t guest_buf = 0;
                if (!ool.second.empty()) {
                    guest_buf = daemon.shims().allocate_aligned(ool.second.size(), 4096);
                    g.engine().mem_write(guest_buf, ool.second);
                    in_ool_addrs.push_back(guest_buf);
                }
                store_le64(msg.data() + off, guest_buf);
                msg[off + 11] = kOolDescType;
                store_le32(msg.data() + off + 12, static_cast<uint32_t>(ool.second.size()));
            }
        }

        size_t call_size = (msgh_size >= 24 && msgh_size <= msg.size()) ? static_cast<size_t>(msgh_size) : msg.size();
        uint32_t local_port = le32(msg.data() + 12);
        uint64_t target_handle = kFpFakeHandle;
        uint64_t target_cb = cb;
        uint64_t target_info = daemon.shims().mach_port_info();
        if (const auto *sp = daemon.shims().lookup_mach_port(local_port)) {
            if (sp->callback != 0) {
                target_handle = sp->handle;
                target_cb = sp->callback;
                target_info = sp->info;
            }
        } else {
            // Request targets the primary checked-in service port (bootstrap_check_in returned port 1).
            // Rewrite msgh_local_port from the real iOS Mach port name (e.g. 0x4503) to port 1 so
            // the daemon's MIG port lookup recognizes the primary port instead of returning KERN_FAILURE (5).
            store_le32(msg.data() + 12, 1u);
        }
        size_t cap = std::max(msg.size(), receive_cap);
        uint64_t msg_addr = g.scratch(ByteSpan(), cap);
        g.engine().mem_write(msg_addr, msg);
        daemon.shims().clear_mach_reply();
        (void)daemon.invoke(target_cb, {target_handle, msg_addr, call_size, target_info});
        Bytes rep = daemon.shims().mach_reply();
        if (rep.empty()) bail(std::string(daemon_name) + " returned no Mach reply");
        if (remap_1203 && rep.size() >= 24 && le32(rep.data() + 20) == 1304u) {
            store_le32(rep.data() + 20, 1303u);
        }

        std::vector<std::pair<uint32_t, Bytes>> out_ools;
        if (rep.size() >= 28 && (le32(rep.data()) & kComplexBit) != 0) {
            uint32_t desc_count = le32(rep.data() + 24);
            size_t doff = 28;
            for (uint32_t i = 0; i < desc_count && doff + 12 <= rep.size(); ++i) {
                uint8_t dtype = rep[doff + 11];
                size_t step = desc_stride(dtype);
                if (doff + step > rep.size()) break;
                if (dtype == kOolDescType) {
                    uint64_t addr = le64(rep.data() + doff);
                    uint32_t sz = le32(rep.data() + doff + 12);
                    bool dealloc = rep[doff + 8] != 0;
                    Bytes blob;
                    if (addr != 0 && sz > 0 && sz <= kMaxBlob) {
                        blob = g.engine().mem_read(addr, sz);
                    }
                    if (dealloc && addr != 0 && daemon.shims().is_allocated(addr)) {
                        daemon.shims().release_host(g.engine(), addr);
                    }
                    store_le64(rep.data() + doff, 0);
                    out_ools.emplace_back(i, std::move(blob));
                }
                doff += step;
            }
        }

        size_t total = 12 + rep.size();
        for (const auto &ool : out_ools) total += 8 + ool.second.size();
        Bytes out;
        out.reserve(total);
        out.insert(out.end(), {'F', 'P', 'M', 'E'});
        uint8_t hdr[8];
        store_le32(hdr, static_cast<uint32_t>(rep.size()));
        store_le32(hdr + 4, static_cast<uint32_t>(out_ools.size()));
        out.insert(out.end(), hdr, hdr + 8);
        out.insert(out.end(), rep.begin(), rep.end());
        for (const auto &ool : out_ools) {
            store_le32(hdr, ool.first);
            store_le32(hdr + 4, static_cast<uint32_t>(ool.second.size()));
            out.insert(out.end(), hdr, hdr + 8);
            out.insert(out.end(), ool.second.begin(), ool.second.end());
        }
        return out;
    }

    // Wire format "FPXE":
    //   [4B "FPXE"][u32 entry_count]
    //   each entry: [u8 tag][u16 key_len][u32 val_len][key_bytes][val_bytes]
    //   tag: 1=DATA, 2=INT64(8B LE), 3=UINT64(8B LE), 4=BOOL(1B), 5=STRING
    Bytes xpc_rpc(ByteSpan env) {
        std::lock_guard<std::mutex> lk(mu_);
        auto req_entries = decode_fpxe_entries(env);
        std::vector<FairPlayShims::XpcEntry> rep;
        bool has_rep = dispatch_xpc_entries_locked(*fairplay_, xpc_peer_conn_, "com.apple.fairplayd.xpc.peer",
                                                   std::move(req_entries), true, rep);
        return encode_fpxe_entries(has_rep ? &rep : nullptr);
    }

    Bytes lskd_xpc_rpc(ByteSpan env) {
        std::lock_guard<std::mutex> lk(mu_);
        if (!lskdd_) bail("macOS lskdd Unicorn daemon is not loaded");
        auto req_entries = decode_fpxe_entries(env);
        std::vector<FairPlayShims::XpcEntry> rep;
        bool has_rep = dispatch_xpc_entries_locked(*lskdd_, lskdd_peer_conn_, "com.apple.lskdd.xpc.peer",
                                                   std::move(req_entries), true, rep);
        last_trace_ = lskdd_->shims().rpc_trace();
        return encode_fpxe_entries(has_rep ? &rep : nullptr);
    }

    void load_adid(ByteSpan adid_bytes) {
        std::lock_guard<std::mutex> lk(mu_);
        adid_ = boot_companion_daemon_locked("adid", adid_bytes);
        adid_peer_conn_ = 0;
    }

    void load_lskdd(ByteSpan lskdd_bytes) {
        std::lock_guard<std::mutex> lk(mu_);
        lskdd_ = boot_companion_daemon_locked("lskdd", lskdd_bytes);
        lskdd_peer_conn_ = 0;
    }

    bool has_adid() {
        std::lock_guard<std::mutex> lk(mu_);
        return adid_ != nullptr && adid_->shims().xpc_listener_conn() != 0;
    }

    bool has_lskdd() {
        std::lock_guard<std::mutex> lk(mu_);
        return lskdd_ != nullptr &&
               (lskdd_->shims().mach_port_callback() != 0 || lskdd_->shims().xpc_listener_conn() != 0);
    }

    std::string last_trace() {
        std::lock_guard<std::mutex> lk(mu_);
        if (!last_trace_.empty()) {
            std::string out = std::move(last_trace_);
            last_trace_.clear();
            return out;
        }
        return fairplay_ ? fairplay_->shims().rpc_trace() : std::string();
    }

    void set_vfs_dir(const std::string &dir_path) {
        std::lock_guard<std::mutex> lk(mu_);
        vfs_dir_ = dir_path;
        if (fairplay_) fairplay_->shims().set_vfs_dir(dir_path);
        if (adid_) adid_->shims().set_vfs_dir(dir_path);
        if (lskdd_) lskdd_->shims().set_vfs_dir(dir_path);
    }

    void seed_vfs_file(const std::string &guest_path, ByteSpan data) {
        std::lock_guard<std::mutex> lk(mu_);
        if (fairplay_) fairplay_->shims().seed_vfs_file(guest_path, data);
        if (adid_) adid_->shims().seed_vfs_file(guest_path, data);
        if (lskdd_) lskdd_->shims().seed_vfs_file(guest_path, data);
    }

    size_t vfs_file_count() {
        std::lock_guard<std::mutex> lk(mu_);
        return fairplay_ ? fairplay_->shims().vfs_file_count() : 0;
    }

    void set_mac_override(const uint8_t mac[6]) {
        std::lock_guard<std::mutex> lk(mu_);
        std::memcpy(mac_override_.data(), mac, 6);
        has_mac_override_ = true;
        if (fairplay_) fairplay_->shims().set_mac_override(mac);
        if (adid_) adid_->shims().set_mac_override(mac);
        if (lskdd_) lskdd_->shims().set_mac_override(mac);
    }

    FairPlayIoReply iokit_call(uint32_t selector, ByteSpan input, ByteSpan indirect, size_t out_cap) {
        std::lock_guard<std::mutex> lk(mu_);
        Bytes in_vec(input.begin(), input.end());
        Bytes ind_vec(indirect.begin(), indirect.end());
        FairPlayIoReply rep = handle_iokit_locked(selector, in_vec, ind_vec, out_cap);
        if (rep.code != 0 && selector == 26 && ind_vec.size() >= 16 && in_vec.size() == out_cap) {
            rep.indirect = ind_vec;
            Sha256 h;
            h.update(rep.indirect.data(), rep.indirect.size() - 16);
            auto digest = h.finish();
            std::memcpy(rep.indirect.data() + rep.indirect.size() - 16, digest.data(), 16);
            rep.output = in_vec;
            rep.code = 0;
        }
        return rep;
    }

 private:
    void init_kernel_locked() {
        auto &g = kernel_->guest();
        g.begin_call();
        struct Clear {
            GuestMachine &g;
            ~Clear() { g.clear_scratch(); }
        } guard{g};

        (void)kernel_->invoke(kFpKextStart, {});
        uint64_t status = kernel_->invoke(kFpKextSetup, {});
        if (static_cast<int32_t>(status) != 0) {
            bail("FairPlayIOKit setup failed: status " + std::to_string(static_cast<int32_t>(status)));
        }
        uint64_t output = g.scratch(ByteSpan(), 8);
        uint64_t task = kernel_->shims().allocate(0x1000);
        write_zeros(g.engine(), task, 0x1000);
        kernel_task_ = task;
        status = kernel_->invoke(kFpKextInit, {0, output, 0, task});
        if (static_cast<int32_t>(status) != 0) {
            bail("FairPlayIOKit session init failed: status " + std::to_string(static_cast<int32_t>(status)));
        }
        uint64_t ctx = g.read_u64(output);
        if (ctx == 0) bail("FairPlayIOKit returned null session context");
        kernel_context_ = ctx;
    }

    FairPlayIoReply handle_iokit_locked(uint32_t selector, const Bytes &input, const Bytes &indirect, size_t out_cap) {
        FairPlayIoReply reply;
        if (kernel_) {
            uint64_t probe = kernel_->guest().read_u64(kFpKextStackProbeAddr);
            if (probe != kFpKextStackProbeExpected) {
                bail("FairPlayIOKit stack probe mismatch: " + hex_u64(probe));
            }
            auto &g = kernel_->guest();
            g.begin_call();
            struct Clear {
                GuestMachine &g;
                ~Clear() { g.clear_scratch(); }
            } guard{g};
            if (selector == 1 && input.empty() && out_cap == 4) {
                uint32_t val = static_cast<uint32_t>(kernel_->invoke(kFpKextGetVersion, {}));
                reply.output.resize(4);
                store_le32(reply.output.data(), val ? val : 1u);
                reply.code = 0;
                return reply;
            }
            if ((selector == 6 || selector == 18) && input.size() == out_cap && out_cap > 0) {
                reply.output = input;
                reply.code = 0;
                return reply;
            }
            if (selector == 22 || selector == 23) {
                uint64_t fn = (selector == 22) ? kFpKextGetVersion : kFpKextGetCaps;
                uint32_t val = static_cast<uint32_t>(kernel_->invoke(fn, {}));
                reply.output.resize(std::min<size_t>(out_cap, 4));
                if (reply.output.size() == 4) store_le32(reply.output.data(), val);
                reply.code = 0;
                return reply;
            }
            if (selector == 21) {
                if (input.size() < 0x228 || out_cap < 0x228) {
                    reply.code = static_cast<int32_t>(0xe00002c2u);
                    return reply;
                }
                uint32_t in_payload_len = le32(input.data() + 0x220);
                if (in_payload_len > 0x200) {
                    reply.code = static_cast<int32_t>(0xe00002c2u);
                    return reply;
                }
                uint64_t in_addr = g.scratch(input, 0x228);
                uint64_t out_addr = g.scratch(ByteSpan(), 0x228);
                uint8_t init_out_len[4];
                store_le32(init_out_len, 0x200u);
                uint64_t out_len_addr = g.scratch(ByteSpan(init_out_len, 4), 4);
                uint64_t status = kernel_->invoke(
                    kFpKextRunVersioned,
                    {kernel_task_, static_cast<uint64_t>(le32(input.data() + 0)),
                     static_cast<uint64_t>(le32(input.data() + 4)), static_cast<uint64_t>(le32(input.data() + 8)),
                     in_addr + 0x0c, in_addr + 0x20, static_cast<uint64_t>(in_payload_len), out_addr + 0x0c,
                     out_addr + 0x20, out_len_addr});
                reply.output = g.engine().mem_read(out_addr, 0x228);
                store_le32(reply.output.data() + 0x224, static_cast<uint32_t>(status));
                if (static_cast<uint32_t>(status) == 0) {
                    store_le32(reply.output.data() + 0x220, g.read_u32(out_len_addr));
                }
                reply.code = 0;
                return reply;
            }
            uint64_t msg = g.scratch(indirect, indirect.size());
            uint64_t status = kernel_->invoke(kFpKextEntry, {msg, indirect.size(), kernel_context_});
            reply.indirect = indirect.empty() ? Bytes{} : g.engine().mem_read(msg, indirect.size());
            reply.output = input;
            if (reply.output.size() > out_cap) reply.output.resize(out_cap);
            reply.code = static_cast<int32_t>(status);
            return reply;
        }
        uint64_t cb = fairplay_->shims().mach_port_callback();
        if (cb == 0) bail("fairplayd installed no message callback");
        auto &g = fairplay_->guest();
        g.begin_call();
        struct Clear {
            GuestMachine &g;
            ~Clear() { g.clear_scratch(); }
        } guard{g};
        uint64_t msg = g.scratch(indirect, indirect.size());
        (void)fairplay_->invoke(cb, {kFpFakeHandle, msg, indirect.size(), fairplay_->shims().mach_port_info()});
        reply.indirect = indirect.empty() ? Bytes{} : g.engine().mem_read(msg, indirect.size());
        reply.output = input;
        if (reply.output.size() > out_cap) reply.output.resize(out_cap);
        reply.code = 0;
        return reply;
    }

    Bytes handle_mach_rpc_locked(const Bytes &request, size_t receive_size) {
        uint64_t cb = fairplay_->shims().mach_port_callback();
        if (cb == 0) bail("fairplayd installed no message callback");
        auto &g = fairplay_->guest();
        g.begin_call();
        struct Clear {
            GuestMachine &g;
            ~Clear() { g.clear_scratch(); }
        } guard{g};
        size_t cap = std::max(request.size(), receive_size);
        uint64_t msg = g.scratch(ByteSpan(), cap);
        if (!request.empty()) g.engine().mem_write(msg, request);
        fairplay_->shims().clear_mach_reply();
        (void)fairplay_->invoke(cb, {kFpFakeHandle, msg, request.size(), fairplay_->shims().mach_port_info()});
        const Bytes &rep = fairplay_->shims().mach_reply();
        if (rep.empty()) bail("fairplayd returned no Mach reply");
        return rep;
    }

    static std::vector<FairPlayShims::XpcEntry> decode_fpxe_entries(ByteSpan env) {
        if (env.size() < 8 || std::memcmp(env.data(), "FPXE", 4) != 0) bail("invalid FPXE envelope header");
        uint32_t count = le32(env.data() + 4);
        if (count > 64) bail("FPXE entry count exceeds limit");
        size_t pos = 8;
        std::vector<FairPlayShims::XpcEntry> req_entries;
        req_entries.reserve(count);
        for (uint32_t i = 0; i < count; ++i) {
            if (pos + 7 > env.size()) bail("truncated FPXE entry header");
            const uint8_t *p = env.data() + pos;
            uint8_t tag = p[0];
            uint16_t klen = static_cast<uint16_t>(p[1] | (static_cast<uint16_t>(p[2]) << 8));
            uint32_t vlen = le32(p + 3);
            pos += 7;
            if (klen == 0 || klen > 256 || vlen > (1u << 20) || pos + klen + vlen > env.size()) {
                bail("invalid FPXE entry bounds");
            }
            FairPlayShims::XpcEntry e;
            e.key.assign(reinterpret_cast<const char *>(env.data() + pos), klen);
            pos += klen;
            const uint8_t *vptr = env.data() + pos;
            pos += vlen;
            switch (tag) {
                case 1:
                    e.kind = FairPlayShims::XpcValKind::Data;
                    e.data.assign(vptr, vptr + vlen);
                    break;
                case 2:
                    if (vlen != 8) bail("invalid FPXE int64 length");
                    e.kind = FairPlayShims::XpcValKind::Int64;
                    e.i64 = static_cast<int64_t>(le64(vptr));
                    break;
                case 3:
                    if (vlen != 8) bail("invalid FPXE uint64 length");
                    e.kind = FairPlayShims::XpcValKind::Uint64;
                    e.u64 = le64(vptr);
                    break;
                case 4:
                    if (vlen != 1) bail("invalid FPXE bool length");
                    e.kind = FairPlayShims::XpcValKind::Bool;
                    e.b = vptr[0] != 0;
                    break;
                case 5:
                    e.kind = FairPlayShims::XpcValKind::String;
                    e.str.assign(reinterpret_cast<const char *>(vptr), vlen);
                    break;
                default:
                    bail("unsupported FPXE entry tag");
            }
            req_entries.push_back(std::move(e));
        }
        return req_entries;
    }

    static Bytes encode_fpxe_entries(const std::vector<FairPlayShims::XpcEntry> *rep) {
        Bytes out;
        out.insert(out.end(), {'F', 'P', 'X', 'E'});
        uint8_t hdr[4];
        if (!rep) {
            store_le32(hdr, 0u);
            out.insert(out.end(), hdr, hdr + 4);
            return out;
        }
        store_le32(hdr, static_cast<uint32_t>(rep->size()));
        out.insert(out.end(), hdr, hdr + 4);
        for (const auto &e : *rep) {
            uint8_t eh[7];
            eh[0] = static_cast<uint8_t>(e.kind);
            uint16_t klen = static_cast<uint16_t>(std::min<size_t>(e.key.size(), 256));
            eh[1] = static_cast<uint8_t>(klen & 0xffu);
            eh[2] = static_cast<uint8_t>((klen >> 8) & 0xffu);
            uint32_t vlen = 0;
            uint8_t num_buf[8];
            const uint8_t *vptr = nullptr;
            switch (e.kind) {
                case FairPlayShims::XpcValKind::Data:
                    vlen = static_cast<uint32_t>(e.data.size());
                    vptr = e.data.data();
                    break;
                case FairPlayShims::XpcValKind::Int64:
                    vlen = 8;
                    store_le64(num_buf, static_cast<uint64_t>(e.i64));
                    vptr = num_buf;
                    break;
                case FairPlayShims::XpcValKind::Uint64:
                    vlen = 8;
                    store_le64(num_buf, e.u64);
                    vptr = num_buf;
                    break;
                case FairPlayShims::XpcValKind::Bool:
                    vlen = 1;
                    num_buf[0] = e.b ? 1 : 0;
                    vptr = num_buf;
                    break;
                case FairPlayShims::XpcValKind::String:
                    vlen = static_cast<uint32_t>(e.str.size());
                    vptr = reinterpret_cast<const uint8_t *>(e.str.data());
                    break;
            }
            store_le32(eh + 3, vlen);
            out.insert(out.end(), eh, eh + 7);
            out.insert(out.end(), e.key.begin(), e.key.begin() + klen);
            if (vlen > 0 && vptr) out.insert(out.end(), vptr, vptr + vlen);
        }
        return out;
    }

    bool dispatch_xpc_entries_locked(FairPlayMachine &machine, uint64_t &peer_conn, const char *peer_name,
                                     std::vector<FairPlayShims::XpcEntry> req_entries, bool record_trace,
                                     std::vector<FairPlayShims::XpcEntry> &out_rep) {
        uint64_t listener = machine.shims().xpc_listener_conn();
        uint64_t listener_blk = listener ? machine.shims().xpc_event_handler(listener) : 0ULL;
        if (listener == 0 || listener_blk == 0) {
            bail(std::string(peer_name) + ": daemon registered no XPC listener handler");
        }
        auto &g = machine.guest();
        auto invoke_block = [&](uint64_t blk, uint64_t event_obj) {
            uint64_t fn = g.read_u64(blk + 16) & 0x0000ffffffffffffULL;
            if (fn == 0) bail(std::string(peer_name) + ": XPC block has null invoke pointer");
            (void)machine.invoke(fn, {blk, event_obj});
        };

        if (peer_conn == 0 || machine.shims().xpc_event_handler(peer_conn) == 0) {
            peer_conn = machine.shims().new_xpc_connection(peer_name, false, true);
            g.begin_call();
            invoke_block(listener_blk, peer_conn);
            g.clear_scratch();
        }
        uint64_t peer_blk = machine.shims().xpc_event_handler(peer_conn);
        if (peer_blk == 0) bail(std::string(peer_name) + ": XPC listener did not install peer event handler");

        uint64_t fp_client_id = 1974055701ULL;
        uint32_t client_pid = 123u;
        uint32_t client_euid = 0u;
        uint64_t ent_mask = 0ULL;
        std::vector<FairPlayShims::XpcEntry> filtered_entries;
        filtered_entries.reserve(req_entries.size());
        for (auto &e : req_entries) {
            if (e.key == "__oneios_fp_client" && e.kind == FairPlayShims::XpcValKind::Uint64) {
                if (e.u64 != 0) fp_client_id = e.u64;
            } else if (e.key == "__oneios_fp_pid" && e.kind == FairPlayShims::XpcValKind::Uint64) {
                client_pid = static_cast<uint32_t>(e.u64);
            } else if (e.key == "__oneios_fp_euid" && e.kind == FairPlayShims::XpcValKind::Uint64) {
                client_euid = static_cast<uint32_t>(e.u64);
            } else if (e.key == "__oneios_fp_ent_mask" && e.kind == FairPlayShims::XpcValKind::Uint64) {
                ent_mask = e.u64;
            } else {
                filtered_entries.push_back(std::move(e));
            }
        }
        machine.shims().set_client_identity(fp_client_id, client_pid, client_euid, ent_mask);

        uint64_t req_obj = machine.shims().new_xpc_dict_with_entries(std::move(filtered_entries));
        g.begin_call();
        struct XpcGuard {
            GuestMachine &g;
            FairPlayShims &shims;
            uint64_t req_obj;
            ~XpcGuard() {
                shims.set_record_rpc_shims(false);
                shims.release_xpc_object_host(g.engine(), req_obj);
                g.clear_scratch();
            }
        } xguard{g, machine.shims(), req_obj};

        if (record_trace) {
            machine.shims().clear_rpc_trace();
            machine.shims().set_record_rpc_shims(true);
        }
        machine.shims().clear_xpc_reply();
        invoke_block(peer_blk, req_obj);
        if (record_trace) machine.shims().set_record_rpc_shims(false);
        if (!machine.shims().has_xpc_reply()) return false;
        out_rep = machine.shims().xpc_reply_entries();
        return true;
    }

    std::unique_ptr<FairPlayMachine> boot_companion_daemon_locked(const char *name, ByteSpan image_bytes) {
        uint64_t entry_off = find_macho_main_entry_off(image_bytes);
        auto m = std::make_unique<FairPlayMachine>(name, image_bytes, kFpDaemonBase, 0, true, uuid_);
        if (has_mac_override_) m->shims().set_mac_override(mac_override_.data());
        if (!vfs_dir_.empty()) m->shims().set_vfs_dir(vfs_dir_);
        m->shims().set_fairplay_handler(
            [this](uint32_t selector, const Bytes &in, const Bytes &indirect, size_t out_cap) {
                return handle_iokit_locked(selector, in, indirect, out_cap);
            });
        m->shims().set_xpc_sync_handler(
            [this](const std::string &svc, std::vector<FairPlayShims::XpcEntry> req,
                   std::vector<FairPlayShims::XpcEntry> &rep) {
                return handle_inproc_xpc_sync_locked(svc, std::move(req), rep);
            });
        (void)m->invoke(kFpDaemonBase + entry_off, {0, 0, 0});
        auto threads = m->shims().take_spawned_threads();
        for (const auto &[fn, fn_arg] : threads) {
            try {
                m->guest().begin_call();
                (void)m->invoke(fn, {fn_arg});
                m->guest().clear_scratch();
            } catch (const std::exception &e) {
                std::fprintf(stderr, "sapd[%s]: spawned init thread %s ended: %s\n", name, hex_u64(fn).c_str(),
                             e.what());
                m->guest().clear_scratch();
            }
        }
        return m;
    }

    bool handle_inproc_xpc_sync_locked(const std::string &svc, std::vector<FairPlayShims::XpcEntry> req,
                                       std::vector<FairPlayShims::XpcEntry> &rep) {
        if (svc == "com.apple.adid" && adid_ && adid_->shims().xpc_listener_conn() != 0) {
            return dispatch_xpc_entries_locked(*adid_, adid_peer_conn_, "com.apple.adid.peer", std::move(req), false,
                                               rep);
        }
        if (svc == "com.apple.fairplayd.xpc" && fairplay_ && fairplay_->shims().xpc_listener_conn() != 0) {
            return dispatch_xpc_entries_locked(*fairplay_, xpc_peer_conn_, "com.apple.fairplayd.xpc.peer",
                                               std::move(req), false, rep);
        }
        return false;
    }

    std::mutex mu_;
    std::array<uint8_t, 16> uuid_{};
    std::array<uint8_t, 6> mac_override_{};
    bool has_mac_override_ = false;
    std::string vfs_dir_;
    std::string last_trace_;
    std::unique_ptr<FairPlayMachine> fairplay_;
    std::unique_ptr<FairPlayMachine> kernel_;
    std::unique_ptr<FairPlayMachine> adid_;
    std::unique_ptr<FairPlayMachine> lskdd_;
    uint64_t kernel_context_ = 0;
    uint64_t kernel_task_ = 0;
    uint64_t xpc_peer_conn_ = 0;
    uint64_t adid_peer_conn_ = 0;
    uint64_t lskdd_peer_conn_ = 0;
};

void write_err_buf(char *err_buf, size_t err_cap, const char *msg) {
    if (!err_buf || err_cap == 0) return;
    std::snprintf(err_buf, err_cap, "%s", msg ? msg : "unknown error");
}

}  // namespace
}  // namespace oneios::nac_arm64

// ----------------------------------------------------------------------------
// extern "C" ABI surface
// ----------------------------------------------------------------------------

extern "C" {

void oneios_nac_arm64_identity_default(oneios_nac_arm64_identity_t *out) {
    if (!out) return;
    std::memset(out, 0, sizeof(*out));
    oneios::nac_arm64::SyntheticIdentity def;
    oneios::nac_arm64::copy_cstr_field(out->os_version, sizeof(out->os_version), def.os_version);
    out->os_revision = def.os_revision;
    oneios::nac_arm64::copy_cstr_field(out->hw_model, sizeof(out->hw_model), def.hw_model);
    oneios::nac_arm64::copy_cstr_field(out->platform_uuid, sizeof(out->platform_uuid), def.platform_uuid);
    oneios::nac_arm64::copy_cstr_field(out->boot_uuid, sizeof(out->boot_uuid), def.boot_uuid);
    oneios::nac_arm64::copy_cstr_field(out->serial_number, sizeof(out->serial_number), def.serial_number);
    oneios::nac_arm64::copy_cstr_field(out->mlb, sizeof(out->mlb), def.mlb);
    std::memcpy(out->board_id, def.board_id.data(), sizeof(out->board_id));
    std::memcpy(out->wifi_mac, def.wifi_mac.data(), sizeof(out->wifi_mac));
    std::memcpy(out->ecid_le, def.ecid_le.data(), sizeof(out->ecid_le));
    oneios::nac_arm64::copy_cstr_field(out->unique_device_id, sizeof(out->unique_device_id), def.unique_device_id);
}

int oneios_nac_arm64_create(const uint8_t *image, size_t image_len, const oneios_nac_arm64_identity_t *identity,
                            void **out) {
    if (!out) return -1;
    *out = nullptr;
    if (!image || image_len == 0) return -1;
    try {
        auto id = oneios::nac_arm64::SyntheticIdentity::from_c(identity);
        auto *eng = new oneios::nac_arm64::Arm64NacEngine(oneios::nac_arm64::ByteSpan(image, image_len), std::move(id));
        *out = eng;
        return 0;
    } catch (const std::exception &e) {
        oneios::nac_arm64::log_error("create", e);
        return -1;
    } catch (...) {
        oneios::nac_arm64::log_unknown("create");
        return -1;
    }
}

void oneios_nac_arm64_destroy(void *eng) {
    if (!eng) return;
    try {
        delete static_cast<oneios::nac_arm64::Arm64NacEngine *>(eng);
    } catch (...) {
    }
}

int oneios_fairplay_rt_create(const uint8_t *fairplayd_image, size_t fairplayd_len, const uint8_t *kext_image,
                              size_t kext_len, const uint8_t *host_uuid_16, void **out, char *err_buf, size_t err_cap) {
    if (!out) return -1;
    *out = nullptr;
    if (!fairplayd_image || fairplayd_len == 0) {
        oneios::nac_arm64::write_err_buf(err_buf, err_cap, "missing fairplayd image");
        return -1;
    }
    try {
        auto *rt = new oneios::nac_arm64::FairPlayRuntime(
            oneios::nac_arm64::ByteSpan(fairplayd_image, fairplayd_len),
            kext_image && kext_len ? oneios::nac_arm64::ByteSpan(kext_image, kext_len)
                                   : oneios::nac_arm64::ByteSpan(),
            host_uuid_16);
        *out = rt;
        return 0;
    } catch (const std::exception &e) {
        oneios::nac_arm64::write_err_buf(err_buf, err_cap, e.what());
        oneios::nac_arm64::log_error("fairplay_create", e);
        return -1;
    } catch (...) {
        oneios::nac_arm64::write_err_buf(err_buf, err_cap, "unknown C++ exception");
        oneios::nac_arm64::log_unknown("fairplay_create");
        return -1;
    }
}

void oneios_fairplay_rt_destroy(void *rt) {
    if (!rt) return;
    try {
        delete static_cast<oneios::nac_arm64::FairPlayRuntime *>(rt);
    } catch (...) {
    }
}

int oneios_fairplay_rt_mach_rpc(void *rt, const uint8_t *request, size_t request_len, size_t receive_cap,
                                uint8_t **out_reply, size_t *out_reply_len, char *err_buf, size_t err_cap) {
    if (!rt || !request || request_len == 0 || !out_reply || !out_reply_len) {
        oneios::nac_arm64::write_err_buf(err_buf, err_cap, "invalid fairplay mach_rpc arguments");
        return -1;
    }
    *out_reply = nullptr;
    *out_reply_len = 0;
    try {
        auto *r = static_cast<oneios::nac_arm64::FairPlayRuntime *>(rt);
        oneios::nac_arm64::Bytes rep =
            r->mach_rpc(oneios::nac_arm64::ByteSpan(request, request_len), receive_cap);
        if (rep.empty()) {
            oneios::nac_arm64::write_err_buf(err_buf, err_cap, "empty fairplay mach reply");
            return -1;
        }
        uint8_t *buf = static_cast<uint8_t *>(std::malloc(rep.size()));
        if (!buf) {
            oneios::nac_arm64::write_err_buf(err_buf, err_cap, "out of memory");
            return -1;
        }
        std::memcpy(buf, rep.data(), rep.size());
        *out_reply = buf;
        *out_reply_len = rep.size();
        return 0;
    } catch (const std::exception &e) {
        oneios::nac_arm64::write_err_buf(err_buf, err_cap, e.what());
        oneios::nac_arm64::log_error("fairplay_mach_rpc", e);
        return -1;
    } catch (...) {
        oneios::nac_arm64::write_err_buf(err_buf, err_cap, "unknown C++ exception");
        oneios::nac_arm64::log_unknown("fairplay_mach_rpc");
        return -1;
    }
}

int oneios_fairplay_rt_mach_rpc_envelope(void *rt, const uint8_t *env, size_t env_len, size_t receive_cap,
                                         uint8_t **out_env, size_t *out_env_len, char *err_buf, size_t err_cap) {
    if (!rt || !env || env_len < 12 || !out_env || !out_env_len) {
        oneios::nac_arm64::write_err_buf(err_buf, err_cap, "invalid fairplay mach_rpc_envelope arguments");
        return -1;
    }
    *out_env = nullptr;
    *out_env_len = 0;
    try {
        auto *r = static_cast<oneios::nac_arm64::FairPlayRuntime *>(rt);
        oneios::nac_arm64::Bytes rep =
            r->mach_rpc_envelope(oneios::nac_arm64::ByteSpan(env, env_len), receive_cap);
        uint8_t *buf = static_cast<uint8_t *>(std::malloc(rep.size()));
        if (!buf) {
            oneios::nac_arm64::write_err_buf(err_buf, err_cap, "out of memory");
            return -1;
        }
        std::memcpy(buf, rep.data(), rep.size());
        *out_env = buf;
        *out_env_len = rep.size();
        return 0;
    } catch (const std::exception &e) {
        oneios::nac_arm64::write_err_buf(err_buf, err_cap, e.what());
        oneios::nac_arm64::log_error("fairplay_mach_rpc_env", e);
        return -1;
    } catch (...) {
        oneios::nac_arm64::write_err_buf(err_buf, err_cap, "unknown C++ exception");
        oneios::nac_arm64::log_unknown("fairplay_mach_rpc_env");
        return -1;
    }
}

int oneios_fairplay_rt_xpc_rpc(void *rt, const uint8_t *env, size_t env_len, uint8_t **out_env, size_t *out_env_len,
                               char *err_buf, size_t err_cap) {
    if (!rt || !env || env_len < 8 || !out_env || !out_env_len) {
        oneios::nac_arm64::write_err_buf(err_buf, err_cap, "invalid fairplay xpc_rpc arguments");
        return -1;
    }
    *out_env = nullptr;
    *out_env_len = 0;
    try {
        auto *r = static_cast<oneios::nac_arm64::FairPlayRuntime *>(rt);
        oneios::nac_arm64::Bytes rep = r->xpc_rpc(oneios::nac_arm64::ByteSpan(env, env_len));
        uint8_t *buf = static_cast<uint8_t *>(std::malloc(rep.size()));
        if (!buf) {
            oneios::nac_arm64::write_err_buf(err_buf, err_cap, "out of memory");
            return -1;
        }
        std::memcpy(buf, rep.data(), rep.size());
        *out_env = buf;
        *out_env_len = rep.size();
        return 0;
    } catch (const std::exception &e) {
        oneios::nac_arm64::write_err_buf(err_buf, err_cap, e.what());
        oneios::nac_arm64::log_error("fairplay_xpc_rpc", e);
        return -1;
    } catch (...) {
        oneios::nac_arm64::write_err_buf(err_buf, err_cap, "unknown C++ exception");
        oneios::nac_arm64::log_unknown("fairplay_xpc_rpc");
        return -1;
    }
}

size_t oneios_fairplay_rt_last_trace(void *rt, char *out_buf, size_t out_cap) {
    if (!rt || !out_buf || out_cap == 0) return 0;
    out_buf[0] = '\0';
    try {
        auto *r = static_cast<oneios::nac_arm64::FairPlayRuntime *>(rt);
        std::string t = r->last_trace();
        size_t n = std::min(t.size(), out_cap - 1);
        if (n > 0) std::memcpy(out_buf, t.data(), n);
        out_buf[n] = '\0';
        return n;
    } catch (...) {
        return 0;
    }
}

int oneios_fairplay_rt_set_vfs_dir(void *rt, const char *dir_path, char *err_buf, size_t err_cap) {
    if (!rt || !dir_path || dir_path[0] == '\0') {
        oneios::nac_arm64::write_err_buf(err_buf, err_cap, "invalid fairplay set_vfs_dir arguments");
        return -1;
    }
    try {
        auto *r = static_cast<oneios::nac_arm64::FairPlayRuntime *>(rt);
        r->set_vfs_dir(dir_path);
        return 0;
    } catch (const std::exception &e) {
        oneios::nac_arm64::write_err_buf(err_buf, err_cap, e.what());
        oneios::nac_arm64::log_error("fairplay_set_vfs_dir", e);
        return -1;
    } catch (...) {
        oneios::nac_arm64::write_err_buf(err_buf, err_cap, "unknown C++ exception");
        oneios::nac_arm64::log_unknown("fairplay_set_vfs_dir");
        return -1;
    }
}

int oneios_fairplay_rt_seed_vfs_file(void *rt, const char *guest_path, const uint8_t *data, size_t len, char *err_buf,
                                     size_t err_cap) {
    if (!rt || !guest_path || guest_path[0] == '\0' || (len > 0 && !data)) {
        oneios::nac_arm64::write_err_buf(err_buf, err_cap, "invalid fairplay seed_vfs_file arguments");
        return -1;
    }
    try {
        auto *r = static_cast<oneios::nac_arm64::FairPlayRuntime *>(rt);
        r->seed_vfs_file(guest_path, len ? oneios::nac_arm64::ByteSpan(data, len) : oneios::nac_arm64::ByteSpan());
        return 0;
    } catch (const std::exception &e) {
        oneios::nac_arm64::write_err_buf(err_buf, err_cap, e.what());
        oneios::nac_arm64::log_error("fairplay_seed_vfs_file", e);
        return -1;
    } catch (...) {
        oneios::nac_arm64::write_err_buf(err_buf, err_cap, "unknown C++ exception");
        oneios::nac_arm64::log_unknown("fairplay_seed_vfs_file");
        return -1;
    }
}

size_t oneios_fairplay_rt_vfs_file_count(void *rt) {
    if (!rt) return 0;
    try {
        auto *r = static_cast<oneios::nac_arm64::FairPlayRuntime *>(rt);
        return r->vfs_file_count();
    } catch (...) {
        return 0;
    }
}

int oneios_fairplay_rt_set_mac(void *rt, const uint8_t mac_6[6]) {
    if (!rt || !mac_6) return -1;
    try {
        auto *r = static_cast<oneios::nac_arm64::FairPlayRuntime *>(rt);
        r->set_mac_override(mac_6);
        return 0;
    } catch (...) {
        return -1;
    }
}

int oneios_fairplay_rt_load_adid(void *rt, const uint8_t *adid_image, size_t adid_len, char *err_buf, size_t err_cap) {
    if (!rt || !adid_image || adid_len < 64) {
        oneios::nac_arm64::write_err_buf(err_buf, err_cap, "invalid fairplay load_adid arguments");
        return -1;
    }
    try {
        auto *r = static_cast<oneios::nac_arm64::FairPlayRuntime *>(rt);
        r->load_adid(oneios::nac_arm64::ByteSpan(adid_image, adid_len));
        return 0;
    } catch (const std::exception &e) {
        oneios::nac_arm64::write_err_buf(err_buf, err_cap, e.what());
        oneios::nac_arm64::log_error("fairplay_load_adid", e);
        return -1;
    } catch (...) {
        oneios::nac_arm64::write_err_buf(err_buf, err_cap, "unknown C++ exception");
        oneios::nac_arm64::log_unknown("fairplay_load_adid");
        return -1;
    }
}

int oneios_fairplay_rt_load_lskdd(void *rt, const uint8_t *lskdd_image, size_t lskdd_len, char *err_buf,
                                  size_t err_cap) {
    if (!rt || !lskdd_image || lskdd_len < 64) {
        oneios::nac_arm64::write_err_buf(err_buf, err_cap, "invalid fairplay load_lskdd arguments");
        return -1;
    }
    try {
        auto *r = static_cast<oneios::nac_arm64::FairPlayRuntime *>(rt);
        r->load_lskdd(oneios::nac_arm64::ByteSpan(lskdd_image, lskdd_len));
        return 0;
    } catch (const std::exception &e) {
        oneios::nac_arm64::write_err_buf(err_buf, err_cap, e.what());
        oneios::nac_arm64::log_error("fairplay_load_lskdd", e);
        return -1;
    } catch (...) {
        oneios::nac_arm64::write_err_buf(err_buf, err_cap, "unknown C++ exception");
        oneios::nac_arm64::log_unknown("fairplay_load_lskdd");
        return -1;
    }
}

int oneios_fairplay_rt_lskd_mach_rpc_envelope(void *rt, const uint8_t *env, size_t env_len, size_t receive_cap,
                                              uint8_t **out_env, size_t *out_len, char *err_buf, size_t err_cap) {
    if (!rt || !env || env_len < 12 || !out_env || !out_len) {
        oneios::nac_arm64::write_err_buf(err_buf, err_cap, "invalid fairplay lskd_mach_rpc_envelope arguments");
        return -1;
    }
    *out_env = nullptr;
    *out_len = 0;
    try {
        auto *r = static_cast<oneios::nac_arm64::FairPlayRuntime *>(rt);
        oneios::nac_arm64::Bytes rep =
            r->lskd_mach_rpc_envelope(oneios::nac_arm64::ByteSpan(env, env_len), receive_cap);
        uint8_t *buf = static_cast<uint8_t *>(std::malloc(rep.empty() ? 1 : rep.size()));
        if (!buf) {
            oneios::nac_arm64::write_err_buf(err_buf, err_cap, "out of memory");
            return -1;
        }
        if (!rep.empty()) std::memcpy(buf, rep.data(), rep.size());
        *out_env = buf;
        *out_len = rep.size();
        return 0;
    } catch (const std::exception &e) {
        oneios::nac_arm64::log_error("fairplay_lskd_mach_rpc_env", e);
        oneios::nac_arm64::write_err_buf(err_buf, err_cap, e.what());
        return -1;
    } catch (...) {
        oneios::nac_arm64::log_unknown("fairplay_lskd_mach_rpc_env");
        oneios::nac_arm64::write_err_buf(err_buf, err_cap, "unknown C++ exception");
        return -1;
    }
}

int oneios_fairplay_rt_lskd_xpc_rpc(void *rt, const uint8_t *env, size_t env_len, uint8_t **out_env,
                                    size_t *out_env_len, char *err_buf, size_t err_cap) {
    if (!rt || !env || env_len < 8 || !out_env || !out_env_len) {
        oneios::nac_arm64::write_err_buf(err_buf, err_cap, "invalid fairplay lskd_xpc_rpc arguments");
        return -1;
    }
    *out_env = nullptr;
    *out_env_len = 0;
    try {
        auto *r = static_cast<oneios::nac_arm64::FairPlayRuntime *>(rt);
        oneios::nac_arm64::Bytes rep = r->lskd_xpc_rpc(oneios::nac_arm64::ByteSpan(env, env_len));
        uint8_t *buf = static_cast<uint8_t *>(std::malloc(rep.size()));
        if (!buf) {
            oneios::nac_arm64::write_err_buf(err_buf, err_cap, "out of memory");
            return -1;
        }
        std::memcpy(buf, rep.data(), rep.size());
        *out_env = buf;
        *out_env_len = rep.size();
        return 0;
    } catch (const std::exception &e) {
        oneios::nac_arm64::write_err_buf(err_buf, err_cap, e.what());
        oneios::nac_arm64::log_error("fairplay_lskd_xpc_rpc", e);
        return -1;
    } catch (...) {
        oneios::nac_arm64::write_err_buf(err_buf, err_cap, "unknown C++ exception");
        oneios::nac_arm64::log_unknown("fairplay_lskd_xpc_rpc");
        return -1;
    }
}

int oneios_fairplay_rt_has_adid(void *rt) {
    if (!rt) return 0;
    try {
        auto *r = static_cast<oneios::nac_arm64::FairPlayRuntime *>(rt);
        return r->has_adid() ? 1 : 0;
    } catch (...) {
        return 0;
    }
}

int oneios_fairplay_rt_has_lskdd(void *rt) {
    if (!rt) return 0;
    try {
        auto *r = static_cast<oneios::nac_arm64::FairPlayRuntime *>(rt);
        return r->has_lskdd() ? 1 : 0;
    } catch (...) {
        return 0;
    }
}

int oneios_fairplay_rt_iokit_call(void *rt, uint32_t selector, const uint8_t *input, size_t input_len,
                                  const uint8_t *indirect, size_t indirect_len, size_t output_cap, uint8_t **out_buf,
                                  size_t *out_len, uint8_t **out_indirect, size_t *out_indirect_len, int32_t *out_code,
                                  char *err_buf, size_t err_cap) {
    if (!rt || !out_code) {
        oneios::nac_arm64::write_err_buf(err_buf, err_cap, "invalid fairplay iokit_call arguments");
        return -1;
    }
    if (out_buf) *out_buf = nullptr;
    if (out_len) *out_len = 0;
    if (out_indirect) *out_indirect = nullptr;
    if (out_indirect_len) *out_indirect_len = 0;
    *out_code = -1;
    try {
        auto *r = static_cast<oneios::nac_arm64::FairPlayRuntime *>(rt);
        auto rep = r->iokit_call(selector,
                                 input && input_len ? oneios::nac_arm64::ByteSpan(input, input_len)
                                                    : oneios::nac_arm64::ByteSpan(),
                                 indirect && indirect_len ? oneios::nac_arm64::ByteSpan(indirect, indirect_len)
                                                          : oneios::nac_arm64::ByteSpan(),
                                 output_cap);
        if (out_buf && out_len && !rep.output.empty()) {
            uint8_t *b = static_cast<uint8_t *>(std::malloc(rep.output.size()));
            if (!b) oneios::nac_arm64::bail("out of memory");
            std::memcpy(b, rep.output.data(), rep.output.size());
            *out_buf = b;
            *out_len = rep.output.size();
        }
        if (out_indirect && out_indirect_len && !rep.indirect.empty()) {
            uint8_t *b = static_cast<uint8_t *>(std::malloc(rep.indirect.size()));
            if (!b) {
                if (out_buf && *out_buf) {
                    std::free(*out_buf);
                    *out_buf = nullptr;
                    *out_len = 0;
                }
                oneios::nac_arm64::bail("out of memory");
            }
            std::memcpy(b, rep.indirect.data(), rep.indirect.size());
            *out_indirect = b;
            *out_indirect_len = rep.indirect.size();
        }
        *out_code = rep.code;
        return 0;
    } catch (const std::exception &e) {
        oneios::nac_arm64::write_err_buf(err_buf, err_cap, e.what());
        oneios::nac_arm64::log_error("fairplay_iokit_call", e);
        return -1;
    } catch (...) {
        oneios::nac_arm64::write_err_buf(err_buf, err_cap, "unknown C++ exception");
        oneios::nac_arm64::log_unknown("fairplay_iokit_call");
        return -1;
    }
}

int oneios_fairplay_emulate_ioaes(const uint8_t *src, size_t len, const uint8_t iv[16], uint32_t op,
                                  const uint8_t key_data[40], uint8_t *dst, uint8_t out_iv[16]) {
    if (!src || !iv || !key_data || !dst || !out_iv) return -1;
    try {
        oneios::nac_arm64::Bytes out;
        std::array<uint8_t, 16> next_iv{};
        oneios::nac_arm64::emulate_ioaes_cbc(oneios::nac_arm64::ByteSpan(src, len),
                                             oneios::nac_arm64::ByteSpan(iv, 16), op,
                                             oneios::nac_arm64::ByteSpan(key_data, 40), out, next_iv);
        std::memcpy(dst, out.data(), out.size());
        std::memcpy(out_iv, next_iv.data(), 16);
        return 0;
    } catch (...) {
        return -1;
    }
}

int oneios_nac_arm64_init(void *eng, const uint8_t *cert, size_t cert_len, uint64_t *out_ctx, uint8_t **out_req,
                          size_t *out_req_len) {
    if (!eng || !cert || cert_len == 0 || !out_ctx || !out_req || !out_req_len) return -1;
    *out_ctx = 0;
    *out_req = nullptr;
    *out_req_len = 0;
    try {
        auto *e = static_cast<oneios::nac_arm64::Arm64NacEngine *>(eng);
        uint64_t ctx = 0;
        oneios::nac_arm64::Bytes req;
        int32_t rc = e->init(oneios::nac_arm64::ByteSpan(cert, cert_len), ctx, req);
        if (rc != 0 || ctx == 0 || req.empty()) return (rc != 0) ? rc : -1;
        auto *buf = static_cast<uint8_t *>(std::malloc(req.size()));
        if (!buf) {
            e->dispose(ctx);
            return -1;
        }
        std::memcpy(buf, req.data(), req.size());
        *out_ctx = ctx;
        *out_req = buf;
        *out_req_len = req.size();
        return 0;
    } catch (const std::exception &e) {
        oneios::nac_arm64::log_error("init", e);
        return -1;
    } catch (...) {
        oneios::nac_arm64::log_unknown("init");
        return -1;
    }
}

int oneios_nac_arm64_key_establishment(void *eng, uint64_t ctx, const uint8_t *session_info, size_t session_info_len) {
    if (!eng || ctx == 0 || !session_info || session_info_len == 0) return -1;
    try {
        auto *e = static_cast<oneios::nac_arm64::Arm64NacEngine *>(eng);
        return e->key_establishment(ctx, oneios::nac_arm64::ByteSpan(session_info, session_info_len));
    } catch (const std::exception &e) {
        oneios::nac_arm64::log_error("key_establishment", e);
        return -1;
    } catch (...) {
        oneios::nac_arm64::log_unknown("key_establishment");
        return -1;
    }
}

int oneios_nac_arm64_sign(void *eng, uint64_t ctx, const uint8_t *data, size_t data_len, uint8_t **out_sig,
                          size_t *out_sig_len) {
    if (!eng || ctx == 0 || !out_sig || !out_sig_len) return -1;
    if (data_len > 0 && !data) return -1;
    *out_sig = nullptr;
    *out_sig_len = 0;
    try {
        auto *e = static_cast<oneios::nac_arm64::Arm64NacEngine *>(eng);
        oneios::nac_arm64::Bytes sig;
        int32_t rc = e->sign(ctx, oneios::nac_arm64::ByteSpan(data, data_len), sig);
        if (rc != 0 || sig.empty()) return (rc != 0) ? rc : -1;
        auto *buf = static_cast<uint8_t *>(std::malloc(sig.size()));
        if (!buf) return -1;
        std::memcpy(buf, sig.data(), sig.size());
        *out_sig = buf;
        *out_sig_len = sig.size();
        return 0;
    } catch (const std::exception &e) {
        oneios::nac_arm64::log_error("sign", e);
        return -1;
    } catch (...) {
        oneios::nac_arm64::log_unknown("sign");
        return -1;
    }
}

int oneios_nac_arm64_dispose(void *eng, uint64_t ctx) {
    if (!eng) return -1;
    try {
        auto *e = static_cast<oneios::nac_arm64::Arm64NacEngine *>(eng);
        e->dispose(ctx);
        return 0;
    } catch (const std::exception &e) {
        oneios::nac_arm64::log_error("dispose", e);
        return -1;
    } catch (...) {
        oneios::nac_arm64::log_unknown("dispose");
        return -1;
    }
}

void oneios_nac_arm64_free_buf(uint8_t *buf) { std::free(buf); }

uint32_t oneios_nac_arm64_strip_pac_insn(uint32_t insn) {
    return oneios::nac_arm64::without_pointer_authentication(insn);
}

int oneios_nac_arm64_validate_macho(const uint8_t *buf, size_t len) {
    if (!buf || len == 0) return -1;
    try {
        auto img = oneios::nac_arm64::MachImage::open("validate", oneios::nac_arm64::ByteSpan(buf, len));
        (void)img.mapped_regions();
        return 0;
    } catch (...) {
        return -1;
    }
}

uint64_t oneios_nac_arm64_find_export(const uint8_t *buf, size_t len, const char *symbol) {
    if (!buf || len == 0 || !symbol) return 0;
    try {
        auto img = oneios::nac_arm64::MachImage::open("export", oneios::nac_arm64::ByteSpan(buf, len));
        return img.export_address(symbol, img.base());
    } catch (...) {
        return 0;
    }
}

void oneios_nac_arm64_sha256(const uint8_t *data, size_t len, uint8_t out_digest[32]) {
    if (!out_digest) return;
    oneios::nac_arm64::Sha256 h;
    if (data && len > 0) h.update(data, len);
    auto d = h.finish();
    std::memcpy(out_digest, d.data(), 32);
}

}  // extern "C"
