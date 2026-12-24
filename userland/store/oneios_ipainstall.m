// SPDX-License-Identifier: BSD-2-Clause-Patent
// LSApplicationWorkspace wrapper for installing, uninstalling, and listing iOS user apps.

#import <Foundation/Foundation.h>
#import <objc/message.h>
#import <objc/runtime.h>

#include "oneios_ipainstall.h"

#include <dlfcn.h>
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

@protocol OneiOSLSApplicationProxy <NSObject>
@optional
- (NSString *)applicationIdentifier;
- (NSString *)bundleIdentifier;
- (NSString *)applicationType;
- (NSString *)localizedName;
- (NSString *)itemName;
- (NSString *)shortVersionString;
- (NSString *)bundleVersion;
- (NSURL *)bundleURL;
- (NSURL *)containerURL;
- (NSString *)bundleExecutable;
- (NSString *)vendorName;
- (NSString *)teamID;
- (BOOL)isDeletable;
- (NSDictionary *)groupContainerURLs;
- (NSArray *)plugInKitPlugins;
- (NSSet *)claimedURLSchemes;
@end

@protocol OneiOSLSPlugInKitProxy <NSObject>
@optional
- (NSString *)bundleIdentifier;
- (NSURL *)dataContainerURL;
@end

@protocol OneiOSLSApplicationWorkspace <NSObject>
@optional
+ (id<OneiOSLSApplicationWorkspace>)defaultWorkspace;
- (BOOL)installApplication:(NSURL *)path withOptions:(NSDictionary *)options error:(NSError **)error;
- (BOOL)_LSPrivateRebuildApplicationDatabasesForSystemApps:(BOOL)system internal:(BOOL)internal user:(BOOL)user;
- (BOOL)uninstallApplication:(NSString *)identifier withOptions:(NSDictionary *)options error:(NSError **)error;
- (BOOL)uninstallApplication:(NSString *)identifier withOptions:(NSDictionary *)options;
- (BOOL)unregisterApplication:(NSURL *)url;
- (NSArray<id<OneiOSLSApplicationProxy>> *)allInstalledApplications;
- (NSArray<id<OneiOSLSApplicationProxy>> *)allApplications;
@end

@protocol OneiOSMIInstallOptions <NSObject>
@optional
- (instancetype)initWithLegacyOptionsDictionary:(NSDictionary *)dict;
- (void)setInstallTargetType:(unsigned long long)type;
- (void)setUserInitiated:(BOOL)v;
- (void)setAllowLocalProvisioned:(BOOL)v;
- (void)setSkipWatchAppInstall:(BOOL)v;
- (void)setSkipBlacklist:(BOOL)v;
@end

@protocol OneiOSIXAppInstallCoordinator <NSObject>
@optional
+ (void)installApplication:(NSURL *)url
             consumeSource:(BOOL)consumeSource
                   options:(id)options
                completion:(void (^)(id result, NSError *error))completion;
+ (BOOL)uninstallAppWithBundleID:(NSString *)bundleID error:(NSError **)error;
@end

static NSString *format_error_chain(NSError *error) {
    if (!error) {
        return @"unknown error";
    }
    NSMutableString *s = [NSMutableString string];
    NSError *cur = error;
    int depth = 0;
    while (cur && depth < 5) {
        if (depth > 0) {
            [s appendString:@" <- "];
        }
        [s appendFormat:@"%@ (domain=%@ code=%ld)",
                        cur.localizedDescription ?: @"?",
                        cur.domain ?: @"none",
                        (long)cur.code];
        cur = cur.userInfo[NSUnderlyingErrorKey];
        depth++;
    }
    return s;
}

static void __attribute__((format(printf, 3, 4))) set_err(char *err_buf, size_t err_cap, const char *fmt, ...) {
    if (!err_buf || err_cap == 0) {
        return;
    }
    va_list ap;
    va_start(ap, fmt);
    vsnprintf(err_buf, err_cap, fmt, ap);
    va_end(ap);
}

static id<OneiOSLSApplicationWorkspace> get_workspace(char *err_buf, size_t err_cap) {
    Class cls = NSClassFromString(@"LSApplicationWorkspace");
    if (!cls) {
        dlopen("/System/Library/Frameworks/CoreServices.framework/CoreServices", RTLD_LAZY | RTLD_GLOBAL);
        cls = NSClassFromString(@"LSApplicationWorkspace");
    }
    if (!cls) {
        dlopen("/System/Library/Frameworks/MobileCoreServices.framework/MobileCoreServices", RTLD_LAZY | RTLD_GLOBAL);
        cls = NSClassFromString(@"LSApplicationWorkspace");
    }
    if (!cls) {
        set_err(err_buf, err_cap, "LSApplicationWorkspace class unavailable");
        return nil;
    }
    id<OneiOSLSApplicationWorkspace> ws = [(id)cls defaultWorkspace];
    if (!ws) {
        set_err(err_buf, err_cap, "[LSApplicationWorkspace defaultWorkspace] returned nil");
        return nil;
    }
    return ws;
}

int oneios_iparegister_apps(size_t count, char *const paths[], char *err_buf, size_t err_cap) {
    @autoreleasepool {
        NSMutableDictionary<NSString *, NSString *> *pending = [NSMutableDictionary dictionary];
        for (size_t i = 0; i < count; ++i) {
            NSString *source = [[NSString stringWithUTF8String:paths[i]] stringByResolvingSymlinksInPath];
            NSString *parent = source.stringByDeletingLastPathComponent;
            BOOL package = [parent isEqualToString:@"/var/jb/Applications"] ||
                           [parent isEqualToString:@"/private/var/jb/Applications"];
            if (![source.pathExtension isEqualToString:@"app"]) {
                set_err(err_buf, err_cap, "expected an .app bundle: %s", paths[i]);
                return -1;
            }
            NSString *infoPath = [source stringByAppendingPathComponent:@"Info.plist"];
            NSDictionary *info = [NSDictionary dictionaryWithContentsOfFile:infoPath];
            NSString *identifier = info[@"CFBundleIdentifier"];
            if (![identifier isKindOfClass:[NSString class]] || identifier.length == 0) {
                set_err(err_buf, err_cap, "missing CFBundleIdentifier in %s", infoPath.UTF8String);
                return -1;
            }
            // Package apps are mounted read-only at /Applications before registration,
            // so verify them there; every other bundle verifies at its own path, like
            // the original uicache's registerApplicationDictionary: does.
            NSString *path = package ? [@"/Applications" stringByAppendingPathComponent:source.lastPathComponent] : source;
            pending[path] = identifier;
        }

        id<OneiOSLSApplicationWorkspace> ws = get_workspace(err_buf, err_cap);
        if (!ws) return -1;
        if (![ws respondsToSelector:@selector(_LSPrivateRebuildApplicationDatabasesForSystemApps:internal:user:)] ||
            ![ws respondsToSelector:@selector(allApplications)]) {
            set_err(err_buf, err_cap, "LaunchServices rescan or app listing unavailable");
            return -1;
        }
        if (![ws _LSPrivateRebuildApplicationDatabasesForSystemApps:YES internal:YES user:YES]) {
            set_err(err_buf, err_cap, "LaunchServices rejected the application rescan");
            return -1;
        }
        for (id<OneiOSLSApplicationProxy> app in [ws allApplications]) {
            if (![app respondsToSelector:@selector(bundleURL)]) continue;
            NSString *path = [app bundleURL].path.stringByResolvingSymlinksInPath;
            if (!path) continue;
            NSString *found = [app respondsToSelector:@selector(applicationIdentifier)] ? [app applicationIdentifier] : nil;
            if ([found isEqualToString:pending[path]]) [pending removeObjectForKey:path];
        }
        NSString *missing = pending.allKeys.firstObject;
        if (!missing) return 0;
        set_err(err_buf, err_cap, "LaunchServices did not list %s at %s after rescan",
                pending[missing].UTF8String, missing.UTF8String);
        return -1;
    }
}

int oneios_ipainstall_app(const char *app_bundle_path,
                          const char *itunes_metadata_plist_path,
                          char *err_buf,
                          size_t err_cap) {
    if (!app_bundle_path || app_bundle_path[0] == '\0') {
        set_err(err_buf, err_cap, "empty app bundle path");
        return -1;
    }

    @autoreleasepool {
        NSString *appPath = [NSString stringWithUTF8String:app_bundle_path];
        NSURL *appURL = [NSURL fileURLWithPath:appPath isDirectory:YES];
        NSMutableDictionary *legacyOptions = [NSMutableDictionary dictionaryWithObject:@"User" forKey:@"PackageType"];

        if (itunes_metadata_plist_path && itunes_metadata_plist_path[0] != '\0') {
            NSString *metaPath = [NSString stringWithUTF8String:itunes_metadata_plist_path];
            NSData *metaData = [NSData dataWithContentsOfFile:metaPath];
            if (metaData && metaData.length > 0) {
                legacyOptions[@"iTunesMetadata"] = metaData;
            }
        }

        // iOS 17+/27 removed MobileInstallationInstallForLaunchServices, making
        // -[LSApplicationWorkspace installApplication:withOptions:error:] return OSStatus -4
        // (unimpErr). Prefer InstallCoordination's +[IXAppInstallCoordinator installApplication:...].
        dlopen("/System/Library/PrivateFrameworks/MobileInstallation.framework/MobileInstallation",
               RTLD_LAZY | RTLD_GLOBAL);
        dlopen("/System/Library/PrivateFrameworks/InstallCoordination.framework/InstallCoordination",
               RTLD_LAZY | RTLD_GLOBAL);

        Class ixCls = NSClassFromString(@"IXAppInstallCoordinator");
        if (ixCls && [ixCls respondsToSelector:@selector(installApplication:consumeSource:options:completion:)]) {
            id<OneiOSMIInstallOptions> miOpts = nil;
            Class miOptsCls = NSClassFromString(@"MIInstallOptions");
            if (miOptsCls) {
                id raw = [miOptsCls alloc];
                if ([raw respondsToSelector:@selector(initWithLegacyOptionsDictionary:)]) {
                    miOpts = [raw initWithLegacyOptionsDictionary:legacyOptions];
                } else {
                    miOpts = [raw init];
                }
                if (miOpts) {
                    if ([miOpts respondsToSelector:@selector(setUserInitiated:)]) {
                        [miOpts setUserInitiated:YES];
                    }
                    if ([miOpts respondsToSelector:@selector(setAllowLocalProvisioned:)]) {
                        [miOpts setAllowLocalProvisioned:YES];
                    }
                    if ([miOpts respondsToSelector:@selector(setSkipWatchAppInstall:)]) {
                        [miOpts setSkipWatchAppInstall:YES];
                    }
                    if ([miOpts respondsToSelector:@selector(setSkipBlacklist:)]) {
                        [miOpts setSkipBlacklist:YES];
                    }
                }
            }

            // iOS 27.2.1's _IXSimpleInstallerDelegate calls this completion with TWO arguments:
            // (result, nil) from coordinatorDidCompleteSuccessfully:forApplicationRecord: and
            // (nil, reason) from coordinator:canceledWithReason:client: (installd's refusal, e.g.
            // MIInstallerErrorDomain 86/77, is that reason). A one-argument block read `result` as the
            // error: every refused install answered "ok" and every successful one crashed oneios-ipa.
            dispatch_semaphore_t sem = dispatch_semaphore_create(0);
            __block NSError *installError = nil;
            __block BOOL completed = NO;
            [(id)ixCls installApplication:appURL
                            consumeSource:NO
                                  options:miOpts
                               completion:^(id result, NSError *error) {
                                   installError = [error isKindOfClass:[NSError class]] ? error : nil;
                                   (void)result;
                                   completed = YES;
                                   dispatch_semaphore_signal(sem);
                               }];
            dispatch_time_t deadline = dispatch_time(DISPATCH_TIME_NOW, (int64_t)180 * NSEC_PER_SEC);
            if (dispatch_semaphore_wait(sem, deadline) != 0 || !completed) {
                set_err(err_buf, err_cap, "IXAppInstallCoordinator installApplication timed out after 180s");
                return -1;
            }
            if (installError) {
                set_err(err_buf,
                        err_cap,
                        "IXAppInstallCoordinator failed: %s",
                        format_error_chain(installError).UTF8String);
                return -1;
            }
            // Success: the cancel path always hands over its reason, so no error means installed.
            return 0;
        }

        id<OneiOSLSApplicationWorkspace> ws = get_workspace(err_buf, err_cap);
        if (!ws) {
            return -1;
        }
        if (![ws respondsToSelector:@selector(installApplication:withOptions:error:)]) {
            set_err(err_buf, err_cap, "LSApplicationWorkspace missing installApplication:withOptions:error:");
            return -1;
        }

        NSError *error = nil;
        BOOL ok = [ws installApplication:appURL withOptions:legacyOptions error:&error];
        if (!ok) {
            set_err(err_buf, err_cap, "installApplication failed: %s", format_error_chain(error).UTF8String);
            return -1;
        }
        return 0;
    }
}

int oneios_ipauninstall_app(const char *bundle_id, char *err_buf, size_t err_cap) {
    if (!bundle_id || bundle_id[0] == '\0') {
        set_err(err_buf, err_cap, "empty bundle identifier");
        return -1;
    }

    @autoreleasepool {
        id<OneiOSLSApplicationWorkspace> ws = get_workspace(err_buf, err_cap);
        if (!ws) {
            return -1;
        }
        NSString *bid = [NSString stringWithUTF8String:bundle_id];
        if ([ws respondsToSelector:@selector(uninstallApplication:withOptions:error:)]) {
            NSError *error = nil;
            BOOL ok = [ws uninstallApplication:bid withOptions:nil error:&error];
            if (!ok) {
                set_err(err_buf,
                        err_cap,
                        "uninstallApplication(%s) failed: %s",
                        bundle_id,
                        error ? error.localizedDescription.UTF8String : "unknown error");
                return -1;
            }
            return 0;
        }
        if ([ws respondsToSelector:@selector(uninstallApplication:withOptions:)]) {
            BOOL ok = [ws uninstallApplication:bid withOptions:nil];
            if (!ok) {
                set_err(err_buf, err_cap, "uninstallApplication(%s) returned NO", bundle_id);
                return -1;
            }
            return 0;
        }
        set_err(err_buf, err_cap, "LSApplicationWorkspace missing uninstallApplication selector");
        return -1;
    }
}

static NSString *safe_string(NSString *s) {
    return ([s isKindOfClass:[NSString class]]) ? s : @"";
}

char *oneios_ipalist_user_apps_json(char *err_buf, size_t err_cap) {
    @autoreleasepool {
        id<OneiOSLSApplicationWorkspace> ws = get_workspace(err_buf, err_cap);
        if (!ws) {
            return NULL;
        }

        NSArray<id<OneiOSLSApplicationProxy>> *apps = nil;
        if ([ws respondsToSelector:@selector(allInstalledApplications)]) {
            apps = [ws allInstalledApplications];
        } else if ([ws respondsToSelector:@selector(allApplications)]) {
            apps = [ws allApplications];
        } else {
            set_err(err_buf, err_cap, "LSApplicationWorkspace missing allInstalledApplications selector");
            return NULL;
        }

        NSMutableArray<NSDictionary *> *out = [NSMutableArray array];
        for (id<OneiOSLSApplicationProxy> app in apps) {
            NSString *type = [app respondsToSelector:@selector(applicationType)] ? [app applicationType] : nil;
            if (![type isKindOfClass:[NSString class]] || ![type isEqualToString:@"User"]) {
                continue;
            }

            NSString *bundleId = nil;
            if ([app respondsToSelector:@selector(applicationIdentifier)]) {
                bundleId = [app applicationIdentifier];
            }
            if ((!bundleId || bundleId.length == 0) && [app respondsToSelector:@selector(bundleIdentifier)]) {
                bundleId = [app bundleIdentifier];
            }

            NSString *name = nil;
            if ([app respondsToSelector:@selector(localizedName)]) {
                name = [app localizedName];
            }
            if ((!name || name.length == 0) && [app respondsToSelector:@selector(itemName)]) {
                name = [app itemName];
            }

            NSString *version = nil;
            if ([app respondsToSelector:@selector(shortVersionString)]) {
                version = [app shortVersionString];
            }
            if ((!version || version.length == 0) && [app respondsToSelector:@selector(bundleVersion)]) {
                version = [app bundleVersion];
            }

            NSURL *url = [app respondsToSelector:@selector(bundleURL)] ? [app bundleURL] : nil;
            NSString *path = ([url isKindOfClass:[NSURL class]] && url.path) ? url.path : @"";

            [out addObject:@{
                @"bundleId": safe_string(bundleId),
                @"name": safe_string(name),
                @"version": safe_string(version),
                @"path": safe_string(path),
            }];
        }

        [out sortUsingComparator:^NSComparisonResult(NSDictionary *a, NSDictionary *b) {
            return [a[@"bundleId"] compare:b[@"bundleId"]];
        }];

        NSError *jsonErr = nil;
        NSData *jsonData = [NSJSONSerialization dataWithJSONObject:out
                                                           options:NSJSONWritingPrettyPrinted
                                                             error:&jsonErr];
        if (!jsonData) {
            set_err(err_buf,
                    err_cap,
                    "JSON serialization failed: %s",
                    jsonErr ? jsonErr.localizedDescription.UTF8String : "unknown");
            return NULL;
        }
        char *res = (char *)malloc(jsonData.length + 1U);
        if (!res) {
            set_err(err_buf, err_cap, "out of memory");
            return NULL;
        }
        memcpy(res, jsonData.bytes, jsonData.length);
        res[jsonData.length] = '\0';
        return res;
    }
}

int oneios_ipaunregister_app_path(const char *path_or_bundle_id, char *err_buf, size_t err_cap) {
    if (!path_or_bundle_id || path_or_bundle_id[0] == '\0') {
        set_err(err_buf, err_cap, "empty path or bundle identifier");
        return -1;
    }

    @autoreleasepool {
        id<OneiOSLSApplicationWorkspace> ws = get_workspace(err_buf, err_cap);
        if (!ws) {
            return -1;
        }
        if (![ws respondsToSelector:@selector(unregisterApplication:)]) {
            set_err(err_buf, err_cap, "LSApplicationWorkspace missing unregisterApplication:");
            return -1;
        }

        NSString *path = [NSString stringWithUTF8String:path_or_bundle_id];
        // Like uicache -u: a path that no longer exists is resolved through its bundle id.
        if (![[NSFileManager defaultManager] fileExistsAtPath:path]) {
            Class proxyCls = NSClassFromString(@"LSApplicationProxy");
            if (proxyCls && [proxyCls respondsToSelector:@selector(applicationProxyForIdentifier:)]) {
                id proxy = ((id (*)(id, SEL, id))objc_msgSend)(proxyCls,
                                                               @selector(applicationProxyForIdentifier:),
                                                               path);
                NSURL *bundleURL = [proxy respondsToSelector:@selector(bundleURL)] ? [proxy bundleURL] : nil;
                if ([bundleURL isKindOfClass:[NSURL class]]) {
                    path = [bundleURL path];
                }
            }
        }
        if (![[NSFileManager defaultManager] fileExistsAtPath:path]) {
            set_err(err_buf, err_cap, "no app bundle or registered app for %s", path_or_bundle_id);
            return -1;
        }
        if (![ws unregisterApplication:[NSURL fileURLWithPath:path]]) {
            set_err(err_buf, err_cap, "unregisterApplication(%s) returned NO", path.UTF8String);
            return -1;
        }
        return 0;
    }
}

static NSString *proxy_string(id app, SEL selector) {
    if (![app respondsToSelector:selector]) {
        return nil;
    }
    id value = ((id (*)(id, SEL))objc_msgSend)(app, selector);
    return [value isKindOfClass:[NSString class]] ? value : nil;
}

char *oneios_ipalist_apps_text(char *err_buf, size_t err_cap) {
    @autoreleasepool {
        id<OneiOSLSApplicationWorkspace> ws = get_workspace(err_buf, err_cap);
        if (!ws) {
            return NULL;
        }
        if (![ws respondsToSelector:@selector(allApplications)]) {
            set_err(err_buf, err_cap, "LSApplicationWorkspace missing allApplications selector");
            return NULL;
        }
        NSMutableArray<NSString *> *lines = [NSMutableArray array];
        for (id<OneiOSLSApplicationProxy> app in [ws allApplications]) {
            NSString *bundleId = proxy_string(app, @selector(bundleIdentifier));
            if (!bundleId) {
                continue;
            }
            NSURL *url = [app respondsToSelector:@selector(bundleURL)] ? [app bundleURL] : nil;
            NSString *path = ([url isKindOfClass:[NSURL class]] && url.path) ? url.path : @"";
            [lines addObject:[NSString stringWithFormat:@"%@ : %@", bundleId, path]];
        }
        [lines sortUsingComparator:^NSComparisonResult(NSString *a, NSString *b) { return [a compare:b]; }];
        NSString *text = [lines componentsJoinedByString:@"\n"];
        if (text.length > 0) {
            text = [text stringByAppendingString:@"\n"];
        }
        NSData *data = [text dataUsingEncoding:NSUTF8StringEncoding];
        if (!data) {
            set_err(err_buf, err_cap, "out of memory");
            return NULL;
        }
        char *res = (char *)malloc(data.length + 1U);
        if (!res) {
            set_err(err_buf, err_cap, "out of memory");
            return NULL;
        }
        memcpy(res, data.bytes, data.length);
        res[data.length] = '\0';
        return res;
    }
}

char *oneios_ipainfo_app(const char *bundle_id, char *err_buf, size_t err_cap) {
    if (!bundle_id || bundle_id[0] == '\0') {
        set_err(err_buf, err_cap, "empty bundle identifier");
        return NULL;
    }

    @autoreleasepool {
        Class proxyCls = NSClassFromString(@"LSApplicationProxy");
        if (!proxyCls || ![proxyCls respondsToSelector:@selector(applicationProxyForIdentifier:)]) {
            set_err(err_buf, err_cap, "LSApplicationProxy unavailable");
            return NULL;
        }
        id app = ((id (*)(id, SEL, id))objc_msgSend)(proxyCls,
                                                     @selector(applicationProxyForIdentifier:),
                                                     [NSString stringWithUTF8String:bundle_id]);
        if (!app) {
            set_err(err_buf, err_cap, "%s is not a registered bundle id", bundle_id);
            return NULL;
        }

        NSMutableString *out = [NSMutableString string];
        NSString *name = proxy_string(app, @selector(localizedName));
        if (!name) {
            name = proxy_string(app, @selector(itemName));
        }
        [out appendFormat:@"Name: %@\n", name ?: @"(null)"];
        [out appendFormat:@"Bundle Identifier: %@\n", proxy_string(app, @selector(bundleIdentifier)) ?: [NSString stringWithUTF8String:bundle_id]];
        [out appendFormat:@"Executable Name: %@\n", proxy_string(app, @selector(bundleExecutable)) ?: @"(null)"];
        NSURL *bundleURL = [app respondsToSelector:@selector(bundleURL)] ? [app bundleURL] : nil;
        [out appendFormat:@"Path: %@\n", ([bundleURL isKindOfClass:[NSURL class]] && bundleURL.path) ? bundleURL.path : @"(null)"];
        NSURL *containerURL = [app respondsToSelector:@selector(containerURL)] ? [app containerURL] : nil;
        [out appendFormat:@"Container Path: %@\n",
                          ([containerURL isKindOfClass:[NSURL class]] && containerURL.path) ? containerURL.path : @"(null)"];
        [out appendFormat:@"Vendor Name: %@\n", proxy_string(app, @selector(vendorName)) ?: @"(null)"];
        [out appendFormat:@"Team ID: %@\n", proxy_string(app, @selector(teamID)) ?: @"(null)"];
        [out appendFormat:@"Type: %@\n", proxy_string(app, @selector(applicationType)) ?: @"(null)"];
        BOOL deletable = [app respondsToSelector:@selector(isDeletable)] ? [app isDeletable] : NO;
        [out appendFormat:@"Removable: %@\n", deletable ? @"true" : @"false"];

        if ([app respondsToSelector:@selector(groupContainerURLs)]) {
            NSDictionary *groups = [app groupContainerURLs];
            if ([groups isKindOfClass:[NSDictionary class]]) {
                NSArray *keys = [groups.allKeys sortedArrayUsingSelector:@selector(compare:)];
                for (NSString *key in keys) {
                    NSURL *url = groups[key];
                    if ([url isKindOfClass:[NSURL class]]) {
                        [out appendFormat:@"Group Container: %@ -> %@\n", key, url.path ?: @"(null)"];
                    }
                }
            }
        }
        if ([app respondsToSelector:@selector(plugInKitPlugins)]) {
            NSArray *plugins = [app plugInKitPlugins];
            if ([plugins isKindOfClass:[NSArray class]]) {
                for (id<OneiOSLSPlugInKitProxy> plugin in plugins) {
                    NSString *pluginId = plugin ? proxy_string(plugin, @selector(bundleIdentifier)) : nil;
                    NSURL *pluginURL = plugin && [plugin respondsToSelector:@selector(dataContainerURL)] ? [plugin dataContainerURL] : nil;
                    if (pluginId && [pluginURL isKindOfClass:[NSURL class]]) {
                        [out appendFormat:@"App Plugin Container: %@ -> %@\n", pluginId, pluginURL.path ?: @"(null)"];
                    }
                }
            }
        }
        if ([app respondsToSelector:@selector(claimedURLSchemes)]) {
            NSSet *schemes = [app claimedURLSchemes];
            if ([schemes isKindOfClass:[NSSet class]]) {
                for (NSString *scheme in [schemes.allObjects sortedArrayUsingSelector:@selector(compare:)]) {
                    if ([scheme isKindOfClass:[NSString class]]) {
                        [out appendFormat:@"URL Scheme: %@\n", scheme];
                    }
                }
            }
        }

        NSData *data = [out dataUsingEncoding:NSUTF8StringEncoding];
        if (!data) {
            set_err(err_buf, err_cap, "out of memory");
            return NULL;
        }
        char *res = (char *)malloc(data.length + 1U);
        if (!res) {
            set_err(err_buf, err_cap, "out of memory");
            return NULL;
        }
        memcpy(res, data.bytes, data.length);
        res[data.length] = '\0';
        return res;
    }
}
