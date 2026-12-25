// SPDX-License-Identifier: GPL-3.0-or-later
// OneiOS adaptation (not vendored): binds the vendored Absinthe/NAC engine's
// Unicorn vtable (fuxi_uc_api_t) to the Unicorn 2.1 library that sapd already
// links (tools/sapd/build.rs, tools/sapd/src/unicorn.rs), and supplies the
// platform callbacks (CSPRNG, clock, log). The engine itself stays
// platform-neutral; this shim keeps every Unicorn ABI concern in C so the Rust
// side (tools/sapd/src/nac.rs) only sees opaque fuxi_nac_engine_t*.
//
// The AppleAuthStore reference wires the same vtable inside unixnu_sapd.mm; this
// is the equivalent for the OneiOS Rust signer.

#include "absinthe_nac.h"

#include <stdint.h>
#include <stddef.h>
#include <stdio.h>
#include <string.h>
#include <sys/time.h>

#if defined(__APPLE__)
#include <stdlib.h> /* arc4random_buf */
#elif defined(__linux__)
#include <sys/random.h> /* getrandom */
#include <errno.h>
#endif

/* Unicorn 2.1 C ABI (unicorn/unicorn.h). We forward-declare only what the
 * vtable needs so the host build does not require Unicorn's headers; the
 * numeric arch/mode/reg/hook constants used by the engine come from
 * absinthe_nac.h and match Unicorn 2.1.x. fuxi_uc_engine == struct uc_struct ==
 * Unicorn's uc_engine. */
typedef size_t uc_hook_t;

extern int uc_open(int arch, int mode, fuxi_uc_engine **uc);
extern int uc_close(fuxi_uc_engine *uc);
extern int uc_mem_map(fuxi_uc_engine *uc, uint64_t address, size_t size, uint32_t perms);
extern int uc_mem_write(fuxi_uc_engine *uc, uint64_t address, const void *bytes, size_t size);
extern int uc_mem_read(fuxi_uc_engine *uc, uint64_t address, void *bytes, size_t size);
extern int uc_reg_write(fuxi_uc_engine *uc, int regid, const void *value);
extern int uc_reg_read(fuxi_uc_engine *uc, int regid, void *value);
extern int uc_emu_start(fuxi_uc_engine *uc, uint64_t begin, uint64_t until, uint64_t timeout, size_t count);
extern int uc_emu_stop(fuxi_uc_engine *uc);
extern int uc_hook_add(fuxi_uc_engine *uc, uc_hook_t *hh, int type, void *callback, void *user_data, uint64_t begin,
                       uint64_t end, ...);
extern const char *uc_strerror(int code);

/* Implemented in tools/sapd/src/nac.rs so engine diagnostics reach the one sapd
 * log sink (stderr + /dev/console mirror). */
extern void oneios_nac_log(const char *msg);

static fuxi_uc_err shim_uc_open(int arch, int mode, fuxi_uc_engine **uc) {
    return (fuxi_uc_err)uc_open(arch, mode, uc);
}
static fuxi_uc_err shim_uc_close(fuxi_uc_engine *uc) {
    return (fuxi_uc_err)uc_close(uc);
}
static fuxi_uc_err shim_uc_mem_map(fuxi_uc_engine *uc, uint64_t address, uint64_t size, uint32_t perms) {
    return (fuxi_uc_err)uc_mem_map(uc, address, (size_t)size, perms);
}
static fuxi_uc_err shim_uc_mem_write(fuxi_uc_engine *uc, uint64_t address, const void *bytes, uint64_t size) {
    return (fuxi_uc_err)uc_mem_write(uc, address, bytes, (size_t)size);
}
static fuxi_uc_err shim_uc_mem_read(fuxi_uc_engine *uc, uint64_t address, void *bytes, uint64_t size) {
    return (fuxi_uc_err)uc_mem_read(uc, address, bytes, (size_t)size);
}
static fuxi_uc_err shim_uc_reg_write(fuxi_uc_engine *uc, int regid, const void *value) {
    return (fuxi_uc_err)uc_reg_write(uc, regid, value);
}
static fuxi_uc_err shim_uc_reg_read(fuxi_uc_engine *uc, int regid, void *value) {
    return (fuxi_uc_err)uc_reg_read(uc, regid, value);
}
static fuxi_uc_err shim_uc_emu_start(fuxi_uc_engine *uc, uint64_t begin, uint64_t until, uint64_t timeout,
                                     size_t count) {
    return (fuxi_uc_err)uc_emu_start(uc, begin, until, timeout, count);
}
static fuxi_uc_err shim_uc_emu_stop(fuxi_uc_engine *uc) {
    return (fuxi_uc_err)uc_emu_stop(uc);
}
static fuxi_uc_err shim_uc_hook_add(fuxi_uc_engine *uc, fuxi_uc_hook *hh, int type, void *callback, void *user_data,
                                    uint64_t begin, uint64_t end, ...) {
    return (fuxi_uc_err)uc_hook_add(uc, (uc_hook_t *)hh, type, callback, user_data, begin, end);
}
static const char *shim_uc_strerror(fuxi_uc_err code) {
    return uc_strerror((int)code);
}

static int shim_fill_random(void *ctx, uint8_t *buf, size_t len) {
    (void)ctx;
    if (!buf || len == 0) {
        return 0;
    }
#if defined(__APPLE__)
    arc4random_buf(buf, len);
    return 0;
#elif defined(__linux__)
    size_t off = 0;
    while (off < len) {
        ssize_t n = getrandom(buf + off, len - off, 0);
        if (n < 0) {
            if (errno == EINTR) {
                continue;
            }
            return -1;
        }
        off += (size_t)n;
    }
    return 0;
#else
    /* Let the engine fall back to its own PRNG. */
    return -1;
#endif
}

static uint64_t shim_now_unix_usec(void *ctx) {
    (void)ctx;
    struct timeval tv;
    if (gettimeofday(&tv, NULL) != 0) {
        return 0;
    }
    return (uint64_t)tv.tv_sec * 1000000ULL + (uint64_t)tv.tv_usec;
}

static void shim_log(void *ctx, const char *msg) {
    (void)ctx;
    if (msg) {
        oneios_nac_log(msg);
    }
}

/* Per-device NAC identity, filled on the Rust side from oneios-anisetted's provisioned
 * state.json (tools/sapd/src/nac.rs) and passed down to bind the NAC identity to the device:
 * IOPlatformUUID == X-Mme-Device-Id, with a per-device Apple-silicon serial, MLB and Wi-Fi MAC
 * derived from the provisioned hardware id. A `has_*` flag of 0 leaves the engine's default
 * (MacBookPro13,3) value for that field. Mirrored by `NacIdentityFields` in nac.rs. */
typedef struct {
    char serial_number[32];
    char mlb[32];
    char platform_uuid[64];
    uint8_t mac_address[6];
    uint8_t has_serial;
    uint8_t has_mlb;
    uint8_t has_uuid;
    uint8_t has_mac;
} oneios_nac_identity_fields_t;

static void shim_fill_api_plat(fuxi_uc_api_t *api, fuxi_nac_platform_t *plat) {
    memset(api, 0, sizeof(*api));
    api->open = shim_uc_open;
    api->close = shim_uc_close;
    api->mem_map = shim_uc_mem_map;
    api->mem_write = shim_uc_mem_write;
    api->mem_read = shim_uc_mem_read;
    api->reg_write = shim_uc_reg_write;
    api->reg_read = shim_uc_reg_read;
    api->emu_start = shim_uc_emu_start;
    api->emu_stop = shim_uc_emu_stop;
    api->hook_add = shim_uc_hook_add;
    api->strerror = shim_uc_strerror;

    memset(plat, 0, sizeof(*plat));
    plat->user_ctx = NULL;
    plat->fill_random = shim_fill_random;
    plat->now_unix_usec = shim_now_unix_usec;
    plat->log_msg = shim_log;
}

static void shim_copy_field(char *dst, size_t dst_sz, const char *src) {
    if (!dst || dst_sz == 0) {
        return;
    }
    size_t n = 0;
    while (src != NULL && src[n] != '\0' && n + 1 < dst_sz) {
        dst[n] = src[n];
        n++;
    }
    dst[n] = '\0';
}

/* Create the NAC engine with OneiOS's Unicorn vtable and platform callbacks and a per-device
 * identity (or the engine's default MacBookPro13,3 identity when `f` is NULL). Keeps all fuxi_*
 * struct layout on the C side; Rust holds only the opaque engine pointer. Returns the engine's
 * own status code (0 on success). */
int oneios_nac_engine_create_id(const uint8_t *aoskit, size_t aoskit_len,
                                const oneios_nac_identity_fields_t *f, fuxi_nac_engine_t **out) {
    fuxi_uc_api_t api;
    fuxi_nac_platform_t plat;
    shim_fill_api_plat(&api, &plat);

    if (f == NULL) {
        return fuxi_nac_engine_create(&api, &plat, aoskit, aoskit_len, NULL, out);
    }

    fuxi_nac_identity_t id;
    fuxi_nac_identity_default(&id);
    if (f->has_serial) {
        shim_copy_field(id.serial_number, sizeof(id.serial_number), f->serial_number);
    }
    if (f->has_mlb) {
        shim_copy_field(id.mlb, sizeof(id.mlb), f->mlb);
    }
    if (f->has_uuid) {
        shim_copy_field(id.platform_uuid, sizeof(id.platform_uuid), f->platform_uuid);
    }
    if (f->has_mac) {
        memcpy(id.mac_address, f->mac_address, sizeof(id.mac_address));
    }
    return fuxi_nac_engine_create(&api, &plat, aoskit, aoskit_len, &id, out);
}

/* Back-compat wrapper: the engine's default identity. */
int oneios_nac_engine_create(const uint8_t *aoskit, size_t aoskit_len, fuxi_nac_engine_t **out) {
    return oneios_nac_engine_create_id(aoskit, aoskit_len, NULL, out);
}
