// SPDX-License-Identifier: MIT
// Vendored from UniXNU/AppleAuthStore@ceacc01 (sapd/unixnu_sapd.mm, MIT); adapted for OneiOS.
//
// Portable C++17 Unicorn ARM64 FairPlay SAP (v1 / mode 200) engine for Apple
// Music's arm64-v8a libCoreFP.so + libstoreapi.so. Exposes a minimal extern "C"
// ABI for tools/sapd/src/android_sap.rs with zero Objective-C or Foundation
// dependencies.

#ifndef ONEIOS_ANDROID_SAP_ARM64_H
#define ONEIOS_ANDROID_SAP_ARM64_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* Create the Android arm64-v8a SAP engine: open Unicorn ARM64, map heap/stack/
 * TLS/stub regions, load libCoreFP.so + libstoreapi.so from `lib_dir`, run
 * static init_array entries, resolve the five SAP exports, and call
 * N8jdR29h(lib_dir). Returns 0 on success and writes an opaque handle to `*out`. */
int oneios_android_sap_create(const char *lib_dir, void **out);

/* Destroy an engine handle created by oneios_android_sap_create (no-op if NULL). */
void oneios_android_sap_destroy(void *eng);

/* Call cp2g1b9ro(&session, &hw_info). `hw_info` is the raw 1..20 byte hardware
 * identifier (packed into the 24-byte FairPlayHWInfo struct internally).
 * Returns 0 on success and stores the opaque session handle in `*out_session`. */
int oneios_android_sap_init(void *eng,
                            const uint8_t *hw_info,
                            size_t hw_len,
                            uint64_t *out_session);

/* Call Mib5yocT(version, &hw_info, session, input, input_len, &out, &out_len, &state).
 * Returns 0 on success, sets `*out_state` (1 = continue exchange, 0 = done),
 * and when the guest returns output bytes allocates `*out_data` (freed via
 * oneios_android_sap_free_buf) and sets `*out_len`. */
int oneios_android_sap_exchange(void *eng,
                                uint32_t version,
                                const uint8_t *hw_info,
                                size_t hw_len,
                                uint64_t session,
                                const uint8_t *input,
                                size_t input_len,
                                uint8_t **out_data,
                                size_t *out_len,
                                int32_t *out_state);

/* Call Fc3vhtJDvr(session, data, data_len, &sig, &sig_len).
 * Returns 0 on success and allocates `*out_sig` (freed via
 * oneios_android_sap_free_buf). */
int oneios_android_sap_sign(void *eng,
                            uint64_t session,
                            const uint8_t *data,
                            size_t data_len,
                            uint8_t **out_sig,
                            size_t *out_sig_len);

/* Call IPaI1oem5iL(session) to tear down a SAP session. Returns 0 on success. */
int oneios_android_sap_teardown(void *eng, uint64_t session);

/* Free an output buffer returned by exchange or sign (no-op if NULL). */
void oneios_android_sap_free_buf(uint8_t *buf);

/* Pure-logic helpers (usable offline without Unicorn for self-tests): */

/* Validate an ELF64 little-endian AArch64 image and its program/section header
 * bounds. Returns 0 if valid, negative error code otherwise. */
int oneios_android_sap_validate_elf64(const uint8_t *buf, size_t len);

/* Translate Linux AArch64 open(2) flags to host POSIX open(2) flags. */
int oneios_android_sap_translate_oflags(int linux_flags);

/* Pack a 1..20 byte hardware identifier into the 24-byte FairPlayHWInfo struct
 * (little-endian uint32_t idLength + zero-padded id[20]). Returns 0 on success. */
int oneios_android_sap_build_hwinfo(const uint8_t *hw_id,
                                    size_t hw_len,
                                    uint8_t out_block[24]);

#ifdef __cplusplus
}
#endif

#endif /* ONEIOS_ANDROID_SAP_ARM64_H */
