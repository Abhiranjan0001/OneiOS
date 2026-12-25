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
//     sap_shims, sap_util)
//
// Portable C++17 implementation with zero Objective-C, Foundation, CommonCrypto,
// or Apple SDK dependencies. Compiles with both Linux g++/clang++ and Apple
// clang++ for macOS/iOS.

#ifndef ONEIOS_NAC_ARM64_H
#define ONEIOS_NAC_ARM64_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* Expected SHA-256 of the extracted macOS 27.0.1 (26A434) arm64e AppleAccount
 * Mach-O binary (4,771,992 bytes). */
#define ONEIOS_NAC_ARM64_APPLEACCOUNT_SHA256 \
    "3ce4f8abcfadbd1728983b7f55b23098ef2ac14a3ea6f821d43e47dd79bbd145"

/* Synthetic per-device Apple Silicon identity supplied to AppleAccount's
 * sysctlbyname, IOKit, and MobileGestalt queries. Mirrors `SyntheticIdentity`
 * from tiann/iauth@88c16e9 and `NacArm64Identity` in tools/sapd/src/nac.rs. */
typedef struct oneios_nac_arm64_identity_t {
    char os_version[32];
    uint32_t os_revision;
    char hw_model[32];
    char platform_uuid[64];
    char boot_uuid[64];
    char serial_number[32];
    char mlb[32];
    uint8_t board_id[4];
    uint8_t wifi_mac[6];
    uint8_t ecid_le[8];
    char unique_device_id[40];
} oneios_nac_arm64_identity_t;

/* Fill `out` with the default Mac14,2 / macOS 27.0.1 (26A434) synthetic identity. */
void oneios_nac_arm64_identity_default(oneios_nac_arm64_identity_t *out);

/* Create an ARM64 NAC engine from an extracted macOS 27.0.1 (26A434) arm64e
 * AppleAccount Mach-O buffer. `identity` may be NULL to use defaults.
 * Returns 0 on success and writes an opaque handle to `*out`; non-zero on error. */
int oneios_nac_arm64_create(const uint8_t *image,
                            size_t image_len,
                            const oneios_nac_arm64_identity_t *identity,
                            void **out);

/* Destroy an engine created by `oneios_nac_arm64_create` (NULL-safe). */
void oneios_nac_arm64_destroy(void *eng);

/* NACInit (`_KxmB0CKvgWt`): run session initialization with Apple's NAC cert.
 * On success returns 0, writes the opaque guest context to `*out_ctx`, and
 * allocates `*out_req` (`*out_req_len` bytes). Caller frees `*out_req` with
 * `oneios_nac_arm64_free_buf`. */
int oneios_nac_arm64_init(void *eng,
                          const uint8_t *cert,
                          size_t cert_len,
                          uint64_t *out_ctx,
                          uint8_t **out_req,
                          size_t *out_req_len);

/* NACKeyEstablishment (`_nDYmeMqvWb`): complete the NAC handshake with Apple's
 * `session-info` blob. Returns 0 on success. */
int oneios_nac_arm64_key_establishment(void *eng,
                                       uint64_t ctx,
                                       const uint8_t *session_info,
                                       size_t session_info_len);

/* NACSign (`_t1BoNctgaUu66`): sign `data[0..data_len]` under session `ctx`.
 * On success returns 0 and allocates `*out_sig` (`*out_sig_len` bytes).
 * Caller frees `*out_sig` with `oneios_nac_arm64_free_buf`. */
int oneios_nac_arm64_sign(void *eng,
                          uint64_t ctx,
                          const uint8_t *data,
                          size_t data_len,
                          uint8_t **out_sig,
                          size_t *out_sig_len);

/* NACDispose (`_IW1PcFszqNK`): release a guest session context. Returns 0 on success. */
int oneios_nac_arm64_dispose(void *eng, uint64_t ctx);

/* Free a buffer returned by `oneios_nac_arm64_init` or `oneios_nac_arm64_sign`. */
void oneios_nac_arm64_free_buf(uint8_t *buf);

/* --- Pure-logic helpers (callable directly from host unit tests) --- */

/* Strip ARM64e pointer-authentication opcode to its non-PAC equivalent. */
uint32_t oneios_nac_arm64_strip_pac_insn(uint32_t insn);

/* Validate a thin or fat arm64/arm64e Mach-O image (header, load commands,
 * segments, instruction sections, chained fixups). Returns 0 if valid. */
int oneios_nac_arm64_validate_macho(const uint8_t *buf, size_t len);

/* Resolve a symbol's virtual address (ASCII case-insensitive) from a thin/fat
 * arm64/arm64e Mach-O image. Returns 0 if not found or invalid. */
uint64_t oneios_nac_arm64_find_export(const uint8_t *buf, size_t len, const char *symbol);

/* Compute SHA-256 of `data[0..len]` into `out_digest[32]`. */
void oneios_nac_arm64_sha256(const uint8_t *data, size_t len, uint8_t out_digest[32]);

#ifdef __cplusplus
}
#endif

#endif /* ONEIOS_NAC_ARM64_H */
