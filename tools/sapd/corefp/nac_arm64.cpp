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
#include <thread>
#include <unistd.h>
#include <unordered_map>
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
        check(code, "uc_emu_start");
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

ChainedFixups parse_chained_fixups(ByteSpan data, uint32_t payload_offset, uint32_t payload_size) {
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

    auto walk_chain = [&](uint64_t seg_offset, size_t page_index, size_t page_size, size_t start) {
        if (start >= page_size) bail("chained pointer starts outside its page");
        uint64_t page_off = 0;
        uint64_t page_base = 0;
        if (__builtin_mul_overflow(static_cast<uint64_t>(page_index), static_cast<uint64_t>(page_size), &page_off) ||
            __builtin_add_overflow(seg_offset, page_off, &page_base)) {
            bail("chained page overflow");
        }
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
                size_t ord = static_cast<size_t>(raw & 0x00ffffffu);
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
                fx.target = auth ? (raw & 0xffffffffULL) : (raw & ((uint64_t(1) << 43) - 1));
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
        if (ptr_format != kArm64eUserland24 || page_size == 0) bail("unsupported chained pointer format");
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
                    walk_chain(seg_offset, pi, page_size, static_cast<size_t>(entry & ~kStartMulti));
                    ++extra_idx;
                    if ((entry & kStartMulti) != 0) break;
                    if (extra_idx > seg_size / 2) bail("unterminated chained page starts");
                }
            } else {
                walk_chain(seg_offset, pi, page_size, page_start);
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

        for (const auto &seg : img.segments_) {
            if (seg.name == "__TEXT") {
                img.base_ = seg.address;
                break;
            }
        }
        validate_segments(data.size(), img.segments_);
        img.source_ = data;
        if (has_chained) {
            img.fixups_ = parse_chained_fixups(data, chained_off, chained_sz);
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
