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

/* --- Paired macOS 27.0.1 (26A434) FairPlayIOKit + fairplayd Unicorn ARM64 runtime --- */

/* Expected pinned size and SHA-256 of the macOS 27.0.1 (26A434) arm64e fairplayd slice. */
#define ONEIOS_FAIRPLAY_DAEMON_26A434_SIZE 17389744ULL
#define ONEIOS_FAIRPLAY_DAEMON_26A434_SHA256 \
    "1e58d37e9602dd0ca5e24b14762063b6c310248b4d3a94272771d815e4ea1784"

/* Create a paired FairPlayIOKit kext + fairplayd daemon Unicorn ARM64 runtime.
 * `host_uuid_16` may be NULL to use a deterministic fallback UUID.
 * Boots FairPlayIOKit (start/setup/init) and fairplayd (+0x332040 until CFRunLoopRun).
 * Returns 0 on success and writes an opaque handle to `*out`. */
int oneios_fairplay_rt_create(const uint8_t *fairplayd_image,
                              size_t fairplayd_len,
                              const uint8_t *kext_image,
                              size_t kext_len,
                              const uint8_t *host_uuid_16,
                              void **out,
                              char *err_buf,
                              size_t err_cap);

/* Destroy a runtime created by `oneios_fairplay_rt_create` (NULL-safe). */
void oneios_fairplay_rt_destroy(void *rt);

/* Dispatch a Mach RPC request to the resident fairplayd CFMachPort callback.
 * Allocates `*out_reply` (`*out_reply_len` bytes); free with `oneios_nac_arm64_free_buf`. */
int oneios_fairplay_rt_mach_rpc(void *rt,
                                const uint8_t *request,
                                size_t request_len,
                                size_t receive_cap,
                                uint8_t **out_reply,
                                size_t *out_reply_len,
                                char *err_buf,
                                size_t err_cap);

/* Dispatch a serialized "FPME" Mach RPC envelope (supporting complex OOL descriptors)
 * to the resident fairplayd CFMachPort callback and return an "FPME" reply envelope.
 * Allocates `*out_env` (`*out_env_len` bytes); free with `oneios_nac_arm64_free_buf`. */
int oneios_fairplay_rt_mach_rpc_envelope(void *rt,
                                         const uint8_t *env,
                                         size_t env_len,
                                         size_t receive_cap,
                                         uint8_t **out_env,
                                         size_t *out_env_len,
                                         char *err_buf,
                                         size_t err_cap);

/* Dispatch a serialized "FPXE" XPC dictionary RPC envelope to the resident
 * fairplayd `com.apple.fairplayd.xpc` listener/peer event handler and return
 * an "FPXE" reply dictionary envelope. Allocates `*out_env` (`*out_env_len` bytes);
 * free with `oneios_nac_arm64_free_buf`. */
int oneios_fairplay_rt_xpc_rpc(void *rt,
                               const uint8_t *env,
                               size_t env_len,
                               uint8_t **out_env,
                               size_t *out_env_len,
                               char *err_buf,
                               size_t err_cap);

/* Copy a concise summary of VFS/IOKit events from the most recent RPC into `out_buf`. */
size_t oneios_fairplay_rt_last_trace(void *rt, char *out_buf, size_t out_cap);

/* Back the Unicorn fairplayd VFS (`/var/db/fpsd/SC Info`, `/var/db/fpsd/adi`, etc.)
 * with a persistent directory on disk. Loads existing files into memory immediately
 * and flushes subsequent writes/renames/unlinks atomically. Returns 0 on success. */
int oneios_fairplay_rt_set_vfs_dir(void *rt,
                                   const char *dir_path,
                                   char *err_buf,
                                   size_t err_cap);

/* Seed a file into the Unicorn fairplayd VFS (e.g. `/var/db/fpsd/SC Info/SC Info.sidb`)
 * and persist it to the configured VFS directory when set. Returns 0 on success. */
int oneios_fairplay_rt_seed_vfs_file(void *rt,
                                     const char *guest_path,
                                     const uint8_t *data,
                                     size_t len,
                                     char *err_buf,
                                     size_t err_cap);

/* Return the number of files currently loaded in the Unicorn fairplayd VFS. */
size_t oneios_fairplay_rt_vfs_file_count(void *rt);

/* Override the 6-byte IOMACAddress returned to Unicorn fairplayd (e.g. from an
 * imported IPATFPA1 .fpauth hardware binding) so SC Info.sidb binds cleanly. */
int oneios_fairplay_rt_set_mac(void *rt, const uint8_t mac_6[6]);

/* Load and boot the paired macOS 27.0.1 (26A434) `adid` daemon inside the same
 * FairPlayRuntime, sharing FairPlayIOKit, host UUID, MAC, and persistent VFS.
 * Outbound `com.apple.adid` XPC sync calls from fairplayd then route in-process. */
int oneios_fairplay_rt_load_adid(void *rt,
                                 const uint8_t *adid_image,
                                 size_t adid_len,
                                 char *err_buf,
                                 size_t err_cap);

/* Load and boot the paired macOS 27.0.1 (26A434) `lskdd` daemon inside the same
 * FairPlayRuntime for `com.apple.lskdd.xpc` FairPlay Streaming key delivery. */
int oneios_fairplay_rt_load_lskdd(void *rt,
                                  const uint8_t *lskdd_image,
                                  size_t lskdd_len,
                                  char *err_buf,
                                  size_t err_cap);

/* Dispatch a serialized "FPME" Mach MIG envelope to the resident `lskdd`
 * `com.apple.lskdd` CFMachPort handler and return an "FPME" reply envelope. */
int oneios_fairplay_rt_lskd_mach_rpc_envelope(void *rt,
                                              const uint8_t *env,
                                              size_t env_len,
                                              size_t receive_cap,
                                              uint8_t **out_env,
                                              size_t *out_len,
                                              char *err_buf,
                                              size_t err_cap);

/* Dispatch a serialized "FPXE" XPC dictionary envelope to the resident `lskdd`
 * `com.apple.lskdd.xpc` listener/peer handler and return an "FPXE" reply envelope. */
int oneios_fairplay_rt_lskd_xpc_rpc(void *rt,
                                    const uint8_t *env,
                                    size_t env_len,
                                    uint8_t **out_env,
                                    size_t *out_env_len,
                                    char *err_buf,
                                    size_t err_cap);

/* Return 1 if paired macOS `adid` / `lskdd` is loaded and ready, 0 otherwise. */
int oneios_fairplay_rt_has_adid(void *rt);
int oneios_fairplay_rt_has_lskdd(void *rt);

/* Forward an IOKit struct-method call (e.g. selector 26 with optional indirect buffer)
 * to the emulated FairPlayIOKit kext. Allocates `*out_buf` and optionally `*out_indirect`;
 * free non-NULL outputs with `oneios_nac_arm64_free_buf`. */
int oneios_fairplay_rt_iokit_call(void *rt,
                                  uint32_t selector,
                                  const uint8_t *input,
                                  size_t input_len,
                                  const uint8_t *indirect,
                                  size_t indirect_len,
                                  size_t output_cap,
                                  uint8_t **out_buf,
                                  size_t *out_len,
                                  uint8_t **out_indirect,
                                  size_t *out_indirect_len,
                                  int32_t *out_code,
                                  char *err_buf,
                                  size_t err_cap);

/* Pure-logic helper: emulate IOAESAccelerator AES-128-CBC (key handle 0x89c, zero key).
 * `op`: 0 = encrypt, 1 = decrypt. Returns 0 on success. */
int oneios_fairplay_emulate_ioaes(const uint8_t *src,
                                  size_t len,
                                  const uint8_t iv[16],
                                  uint32_t op,
                                  const uint8_t key_data[40],
                                  uint8_t *dst,
                                  uint8_t out_iv[16]);

#ifdef __cplusplus
}
#endif

#endif /* ONEIOS_NAC_ARM64_H */
