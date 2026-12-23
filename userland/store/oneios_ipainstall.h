// SPDX-License-Identifier: BSD-2-Clause-Patent
// LSApplicationWorkspace wrapper for installing, uninstalling, and listing iOS user apps.

#ifndef ONEIOS_IPAINSTALL_H
#define ONEIOS_IPAINSTALL_H

#include <stddef.h>

#ifdef __cplusplus
extern "C" {
#endif

// Installs the .app bundle at app_bundle_path via LSApplicationWorkspace
// installApplication:withOptions:error: with PackageType="User".
// If itunes_metadata_plist_path is non-NULL and readable, forwards its raw bytes
// under options[@"iTunesMetadata"].
// Returns 0 on success, -1 on error (with description in err_buf).
int oneios_ipainstall_app(const char *app_bundle_path,
                          const char *itunes_metadata_plist_path,
                          char *err_buf,
                          size_t err_cap);

// Rescans apps already visible to LaunchServices and checks each requested bundle.
int oneios_iparegister_apps(size_t count, char *const paths[], char *err_buf, size_t err_cap);

// Unregisters the app bundle at path (or the app with that bundle identifier when
// path is not a bundle on disk), as uicache -u does.
int oneios_ipaunregister_app_path(const char *path_or_bundle_id, char *err_buf, size_t err_cap);

// Lists every installed application as "bundleid : path" lines (uicache -l),
// newly allocated; caller must free(). Returns NULL on error.
char *oneios_ipalist_apps_text(char *err_buf, size_t err_cap);

// The uicache -i info block for a bundle identifier, newly allocated; caller must free().
char *oneios_ipainfo_app(const char *bundle_id, char *err_buf, size_t err_cap);

// Uninstalls the application with the given bundle_id via LSApplicationWorkspace.
// Returns 0 on success, -1 on error.
int oneios_ipauninstall_app(const char *bundle_id, char *err_buf, size_t err_cap);

// Lists installed User applications as a newly allocated UTF-8 JSON array string:
// [{"bundleId":"...","name":"...","version":"...","path":"..."}, ...]
// Caller must free() the returned string. Returns NULL on error.
char *oneios_ipalist_user_apps_json(char *err_buf, size_t err_cap);

#ifdef __cplusplus
}
#endif

#endif // ONEIOS_IPAINSTALL_H
