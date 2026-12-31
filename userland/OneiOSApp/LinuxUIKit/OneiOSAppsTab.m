// SPDX-License-Identifier: MIT
//
// Adapted from the OneiOS Apps tab by Elijah (elijahinfocus), PR #632, commit 023d6fc3d.
// The list, search, install menu and app actions derive from TSAppTableViewController
// and TSInstallationController in https://github.com/opa334/TrollStore at
// 88424f683b2a08f34a3f88985f790f97d84ce1df.
// Copyright (c) 2022-2026 Lars Fröder (opa334). The full MIT notice in
// LICENSE.TrollStore must stay with copies of this code.

#import "OneiOSAppsTab.h"
#import "OneiOSImport.h"
#import <UniformTypeIdentifiers/UniformTypeIdentifiers.h>
#include <sys/stat.h>
#include <sys/sysctl.h>
#include <unistd.h>

BOOL OneiOSAppsEnabled(void) {
    int enabled = 0;
    size_t size = sizeof(enabled);
    struct stat installer;
    return sysctlbyname("kern.oneios_jailbreak", &enabled, &size, NULL, 0) == 0 &&
           size == sizeof(enabled) && enabled == 1 &&
           stat("/usr/libexec/idroid-installd", &installer) == 0 && S_ISREG(installer.st_mode) &&
           (installer.st_mode & (S_IXUSR | S_IXGRP | S_IXOTH)) != 0;
}

// Only a successful installer receipt adds an identifier. LaunchServices can
// temporarily lose registrations during a rebuild, so a lookup never erases one.
static NSString *const kInstalledIDs = @"OneiOSInstalledBundleIDs";

static void OIARecordInstall(NSString *identifier) {
    NSUserDefaults *prefs = NSUserDefaults.standardUserDefaults;
    NSArray *ids = [prefs stringArrayForKey:kInstalledIDs] ?: @[];
    if (![ids containsObject:identifier]) {
        [prefs setObject:[ids arrayByAddingObject:identifier] forKey:kInstalledIDs];
    }
}

// Resolve the guest's LaunchServices interfaces at runtime.
@interface LSApplicationProxy : NSObject
+ (instancetype)applicationProxyForIdentifier:(NSString *)identifier;
- (NSString *)bundleIdentifier;
- (NSString *)applicationType;
- (NSURL *)bundleURL;
- (BOOL)isInstalled;
- (BOOL)isPlaceholder;
- (NSString *)localizedName;
- (NSString *)shortVersionString;
- (NSString *)bundleVersion;
@end

@interface LSApplicationWorkspace : NSObject
+ (instancetype)defaultWorkspace;
- (BOOL)openApplicationWithBundleID:(NSString *)identifier;
@end

@interface UIImage (OneiOSAppIcons)
+ (UIImage *)_applicationIconImageForBundleIdentifier:(NSString *)identifier format:(NSInteger)format scale:(CGFloat)scale;
@end

static LSApplicationProxy *OIAUserApp(NSString *identifier) {
    Class cls = NSClassFromString(@"LSApplicationProxy");
    if (![cls respondsToSelector:@selector(applicationProxyForIdentifier:)]) return nil;
    LSApplicationProxy *app = [cls applicationProxyForIdentifier:identifier];
    if (![app respondsToSelector:@selector(bundleIdentifier)] || ![app.bundleIdentifier isEqual:identifier] ||
        ![app respondsToSelector:@selector(applicationType)] || ![app.applicationType isEqual:@"User"] ||
        ![app respondsToSelector:@selector(bundleURL)] || !app.bundleURL.isFileURL ||
        ([app respondsToSelector:@selector(isInstalled)] && !app.isInstalled) ||
        ([app respondsToSelector:@selector(isPlaceholder)] && app.isPlaceholder)) return nil;
    return app;
}

@interface OneiOSAppEntry : NSObject
@property(nonatomic, copy) NSString *identifier;
@property(nonatomic, copy) NSString *name;
@property(nonatomic, copy) NSString *version;
@property(nonatomic, copy) NSString *build;
@property(nonatomic, strong) UIImage *icon;
@property(nonatomic) BOOL requestedIcon;
@end

@implementation OneiOSAppEntry
@end

static NSArray<OneiOSAppEntry *> *OIAInstalledApps(NSArray<NSString *> *identifiers) {
    NSMutableArray<OneiOSAppEntry *> *apps = [NSMutableArray array];
    for (NSString *identifier in identifiers) {
        LSApplicationProxy *proxy = OIAUserApp(identifier);
        if (!proxy) continue;
        OneiOSAppEntry *entry = [OneiOSAppEntry new];
        entry.identifier = identifier;
        entry.name = [proxy respondsToSelector:@selector(localizedName)] ? proxy.localizedName : nil;
        if (!entry.name.length) entry.name = identifier;
        entry.version = [proxy respondsToSelector:@selector(shortVersionString)] ? proxy.shortVersionString : nil;
        entry.build = [proxy respondsToSelector:@selector(bundleVersion)] ? proxy.bundleVersion : nil;
        if (!entry.version.length) entry.version = entry.build;
        [apps addObject:entry];
    }
    [apps sortUsingComparator:^NSComparisonResult(OneiOSAppEntry *a, OneiOSAppEntry *b) {
        return [a.name localizedStandardCompare:b.name];
    }];
    return apps;
}

static BOOL OIAIsHTTPS(NSURL *url) {
    return [url.scheme.lowercaseString isEqualToString:@"https"] && url.host.length && !url.user && !url.password;
}

// Match the importer's archive limit, including downloads without Content-Length.
static const int64_t kMaxDownloadBytes = 2LL << 30;

@interface OneiOSAppsViewController () <UISearchResultsUpdating, UIDocumentPickerDelegate, NSURLSessionDownloadDelegate>
@end

@implementation OneiOSAppsViewController {
    NSArray<OneiOSAppEntry *> *_apps;
    NSArray<OneiOSAppEntry *> *_shown;
    NSUInteger _reloadGeneration;
    UIAlertController *_downloadProgress;
    NSURLSessionDownloadTask *_download;
    int64_t _percent;
}

- (instancetype)init {
    self = [super initWithStyle:UITableViewStyleInsetGrouped];
    if (self) self.title = @"Apps";
    return self;
}

- (void)viewDidLoad {
    [super viewDidLoad];
    self.definesPresentationContext = YES;
    [self.tableView registerClass:UITableViewCell.class forCellReuseIdentifier:@"OneiOSAppCell"];
    UISearchController *search = [[UISearchController alloc] initWithSearchResultsController:nil];
    search.obscuresBackgroundDuringPresentation = NO;
    search.searchResultsUpdater = self;
    search.searchBar.placeholder = @"Name or bundle ID";
    self.navigationItem.searchController = search;
    self.navigationItem.hidesSearchBarWhenScrolling = NO;
    [self setUpInstallMenu];
    self.refreshControl = [UIRefreshControl new];
    [self.refreshControl addTarget:self action:@selector(reloadApps) forControlEvents:UIControlEventValueChanged];
    [NSNotificationCenter.defaultCenter addObserver:self selector:@selector(enteredForeground:)
                                              name:UISceneWillEnterForegroundNotification object:nil];
}

- (void)viewWillAppear:(BOOL)animated {
    [super viewWillAppear:animated];
    [self reloadApps];
}

- (void)enteredForeground:(NSNotification *)notification {
    // A user may have removed an app on the Home Screen.
    if (self.viewIfLoaded.window.windowScene == notification.object) [self reloadApps];
}

- (void)reloadApps {
    NSUInteger generation = ++_reloadGeneration;
    NSArray *ids = [NSUserDefaults.standardUserDefaults stringArrayForKey:kInstalledIDs];
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{
        NSArray *apps = OIAInstalledApps(ids);
        dispatch_async(dispatch_get_main_queue(), ^{
            if (generation != self->_reloadGeneration) return;
            self->_apps = apps;
            [self.refreshControl endRefreshing];
            [self updateSearchResultsForSearchController:self.navigationItem.searchController];
        });
    });
}

- (void)updateSearchResultsForSearchController:(UISearchController *)search {
    NSString *query = [search.searchBar.text stringByTrimmingCharactersInSet:NSCharacterSet.whitespaceAndNewlineCharacterSet];
    _shown = _apps;
    if (query.length) {
        NSPredicate *match = [NSPredicate predicateWithBlock:^BOOL(OneiOSAppEntry *app, __unused NSDictionary *bindings) {
            return [app.name localizedStandardContainsString:query] || [app.identifier localizedStandardContainsString:query];
        }];
        _shown = [_apps filteredArrayUsingPredicate:match];
    }
    UIContentUnavailableConfiguration *empty = nil;
    if (_apps && !_shown.count) {
        if (query.length) {
            empty = UIContentUnavailableConfiguration.searchConfiguration;
            empty.text = @"No Matching Apps";
            empty.secondaryText = @"Try another name or bundle ID.";
        } else {
            empty = UIContentUnavailableConfiguration.emptyConfiguration;
            empty.image = [UIImage systemImageNamed:@"square.grid.2x2"];
            empty.text = @"No Apps Yet";
            empty.secondaryText = @"Tap + to install an IPA from Files or an HTTPS link.";
        }
    }
    self.contentUnavailableConfiguration = empty;
    [self.tableView reloadData];
}

- (NSInteger)tableView:(UITableView *)tableView numberOfRowsInSection:(NSInteger)section {
    return (NSInteger)_shown.count;
}

- (NSString *)tableView:(UITableView *)tableView titleForFooterInSection:(NSInteger)section {
    if (!_shown.count) return nil;
    return @"Only apps installed through OneiOS appear here. To delete an app, touch and hold its icon on the Home Screen, "
            "then choose Remove App and Delete App.";
}

- (UITableViewCell *)tableView:(UITableView *)tableView cellForRowAtIndexPath:(NSIndexPath *)indexPath {
    UITableViewCell *cell = [tableView dequeueReusableCellWithIdentifier:@"OneiOSAppCell" forIndexPath:indexPath];
    OneiOSAppEntry *app = _shown[indexPath.row];
    UIListContentConfiguration *content = UIListContentConfiguration.subtitleCellConfiguration;
    content.text = app.name;
    content.secondaryText = app.version.length ? [NSString stringWithFormat:@"%@ · %@", app.version, app.identifier] : app.identifier;
    content.secondaryTextProperties.color = UIColor.secondaryLabelColor;
    content.image = app.icon ?: [UIImage systemImageNamed:@"app.dashed"];
    content.imageProperties.maximumSize = content.imageProperties.reservedLayoutSize = CGSizeMake(40, 40);
    content.imageProperties.cornerRadius = 9;
    cell.contentConfiguration = content;
    cell.accessoryType = UITableViewCellAccessoryDisclosureIndicator;
    if (!app.requestedIcon && [UIImage respondsToSelector:@selector(_applicationIconImageForBundleIdentifier:format:scale:)]) {
        app.requestedIcon = YES;
        CGFloat scale = self.traitCollection.displayScale;
        dispatch_async(dispatch_get_global_queue(QOS_CLASS_UTILITY, 0), ^{
            UIImage *icon = [UIImage _applicationIconImageForBundleIdentifier:app.identifier format:10 scale:scale];
            if (!icon) return;
            dispatch_async(dispatch_get_main_queue(), ^{
                app.icon = icon;
                NSUInteger row = [self->_shown indexOfObjectIdenticalTo:app];
                if (row != NSNotFound) {
                    [tableView reconfigureRowsAtIndexPaths:@[[NSIndexPath indexPathForRow:(NSInteger)row inSection:0]]];
                }
            });
        });
    }
    return cell;
}

- (void)presentPanel:(UIViewController *)panel completion:(void (^)(void))completion {
    UISearchController *search = self.navigationItem.searchController;
    UIViewController *presenter = search.isActive ? search : self;
    UIViewController *previous = presenter.presentedViewController;
    if (previous.isBeingDismissed && [previous.transitionCoordinator animateAlongsideTransition:nil
        completion:^(__unused id<UIViewControllerTransitionCoordinatorContext> context) {
            [presenter presentViewController:panel animated:YES completion:completion];
        }]) return;
    [presenter presentViewController:panel animated:YES completion:completion];
}

- (void)showMessage:(NSString *)title detail:(NSString *)detail {
    UIAlertController *alert = [UIAlertController alertControllerWithTitle:title message:detail
                                                           preferredStyle:UIAlertControllerStyleAlert];
    [alert addAction:[UIAlertAction actionWithTitle:@"Close" style:UIAlertActionStyleDefault handler:nil]];
    [self presentPanel:alert completion:nil];
}

- (void)openApp:(OneiOSAppEntry *)app {
    Class cls = NSClassFromString(@"LSApplicationWorkspace");
    LSApplicationWorkspace *workspace = [cls respondsToSelector:@selector(defaultWorkspace)] ? [cls defaultWorkspace] : nil;
    if (!OIAUserApp(app.identifier) || ![workspace respondsToSelector:@selector(openApplicationWithBundleID:)] ||
        ![workspace openApplicationWithBundleID:app.identifier]) {
        [self showMessage:@"Unable to Open" detail:[NSString stringWithFormat:@"%@ could not be opened.", app.name]];
        [self reloadApps];
    }
}

- (void)tableView:(UITableView *)tableView didSelectRowAtIndexPath:(NSIndexPath *)indexPath {
    OneiOSAppEntry *app = _shown[indexPath.row];
    [tableView deselectRowAtIndexPath:indexPath animated:YES];
    UIAlertController *sheet = [UIAlertController alertControllerWithTitle:app.name message:app.identifier
                                                           preferredStyle:UIAlertControllerStyleActionSheet];
    [sheet addAction:[UIAlertAction actionWithTitle:@"Open" style:UIAlertActionStyleDefault handler:^(__unused UIAlertAction *action) {
        [self openApp:app];
    }]];
    [sheet addAction:[UIAlertAction actionWithTitle:@"Show Details" style:UIAlertActionStyleDefault
                                           handler:^(__unused UIAlertAction *action) {
        NSMutableArray *lines = [NSMutableArray arrayWithObject:app.identifier];
        if (app.version.length) [lines addObject:[NSString stringWithFormat:@"Version %@", app.version]];
        if (app.build.length && ![app.build isEqual:app.version]) {
            [lines addObject:[NSString stringWithFormat:@"Build %@", app.build]];
        }
        [lines addObject:@"Installed as a user app"];
        [self showMessage:app.name detail:[lines componentsJoinedByString:@"\n"]];
    }]];
    [sheet addAction:[UIAlertAction actionWithTitle:@"Cancel" style:UIAlertActionStyleCancel handler:nil]];
    sheet.popoverPresentationController.sourceView = tableView;
    sheet.popoverPresentationController.sourceRect = [tableView rectForRowAtIndexPath:indexPath];
    [self presentPanel:sheet completion:nil];
}

#pragma mark - Install from Files or HTTPS

- (void)setUpInstallMenu {
    __weak typeof(self) weakSelf = self;
    UIAction *fromFile = [UIAction actionWithTitle:@"Install IPA File" image:[UIImage systemImageNamed:@"doc.badge.plus"]
                                      identifier:nil handler:^(__unused UIAction *action) {
        [weakSelf pickIPA];
    }];
    UIAction *fromURL = [UIAction actionWithTitle:@"Install from URL" image:[UIImage systemImageNamed:@"link.badge.plus"]
                                     identifier:nil handler:^(__unused UIAction *action) {
        [weakSelf askForURL];
    }];
    UIMenu *menu = [UIMenu menuWithChildren:@[fromFile, fromURL]];
    self.navigationItem.rightBarButtonItem = [[UIBarButtonItem alloc] initWithBarButtonSystemItem:UIBarButtonSystemItemAdd menu:menu];
    self.navigationItem.rightBarButtonItem.accessibilityLabel = @"Install App";
}

- (void)pickIPA {
    UTType *ipa = [UTType typeWithIdentifier:@"com.apple.itunes.ipa"] ?: [UTType typeWithFilenameExtension:@"ipa"];
    NSArray *types = ipa.isDeclared ? @[ipa] : @[UTTypeData];
    UIDocumentPickerViewController *picker = [[UIDocumentPickerViewController alloc] initForOpeningContentTypes:types asCopy:YES];
    picker.shouldShowFileExtensions = YES;
    picker.delegate = self;
    [self presentPanel:picker completion:nil];
}

- (void)documentPicker:(UIDocumentPickerViewController *)controller didPickDocumentsAtURLs:(NSArray<NSURL *> *)urls {
    NSURL *file = urls.firstObject;
    dispatch_async(dispatch_get_main_queue(), ^{
        if (!file.isFileURL || ![file.pathExtension.lowercaseString isEqual:@"ipa"]) {
            if (file.isFileURL) unlink(file.fileSystemRepresentation);
            [self showMessage:@"Invalid File" detail:@"Choose an IPA file from Files."];
            return;
        }
        [self confirmInstall:file downloadedFrom:nil];
    });
}

- (void)askForURL {
    UIAlertController *prompt = [UIAlertController alertControllerWithTitle:@"Install from URL"
                                                                   message:@"Enter a direct HTTPS link to an IPA file."
                                                            preferredStyle:UIAlertControllerStyleAlert];
    [prompt addTextFieldWithConfigurationHandler:^(UITextField *field) {
        field.placeholder = @"https://example.com/app.ipa";
        field.keyboardType = UIKeyboardTypeURL;
        field.autocapitalizationType = UITextAutocapitalizationTypeNone;
        field.autocorrectionType = UITextAutocorrectionTypeNo;
        field.clearButtonMode = UITextFieldViewModeWhileEditing;
    }];
    __weak UITextField *input = prompt.textFields.firstObject;
    [prompt addAction:[UIAlertAction actionWithTitle:@"Download" style:UIAlertActionStyleDefault
                                            handler:^(__unused UIAlertAction *action) {
        NSString *text = [input.text stringByTrimmingCharactersInSet:NSCharacterSet.whitespaceAndNewlineCharacterSet];
        NSURL *url = [NSURL URLWithString:text ?: @"" encodingInvalidCharacters:NO];
        if (!OIAIsHTTPS(url)) {
            [self showMessage:@"Invalid URL" detail:@"Use an HTTPS link without a username or password."];
            return;
        }
        [self downloadIPA:url];
    }]];
    [prompt addAction:[UIAlertAction actionWithTitle:@"Cancel" style:UIAlertActionStyleCancel handler:nil]];
    [self presentPanel:prompt completion:nil];
}

- (void)downloadIPA:(NSURL *)url {
    NSURLSessionConfiguration *config = NSURLSessionConfiguration.ephemeralSessionConfiguration;
    config.URLCredentialStorage = nil;
    config.HTTPShouldSetCookies = NO;
    config.timeoutIntervalForResource = 900;
    NSURLSession *session = [NSURLSession sessionWithConfiguration:config delegate:self delegateQueue:NSOperationQueue.mainQueue];
    _download = [session downloadTaskWithURL:url];
    _percent = 0;
    _downloadProgress = [UIAlertController alertControllerWithTitle:@"Downloading IPA…" message:url.host
                                                   preferredStyle:UIAlertControllerStyleAlert];
    [_downloadProgress addAction:[UIAlertAction actionWithTitle:@"Cancel" style:UIAlertActionStyleCancel
                                                       handler:^(__unused UIAlertAction *action) {
        [self->_download cancel];
        self->_download = nil;
        self->_downloadProgress = nil;
    }]];
    [self presentPanel:_downloadProgress completion:^{
        [self->_download resume];
        [session finishTasksAndInvalidate];
    }];
}

- (void)URLSession:(NSURLSession *)session task:(NSURLSessionTask *)task
    willPerformHTTPRedirection:(NSHTTPURLResponse *)response newRequest:(NSURLRequest *)request
             completionHandler:(void (^)(NSURLRequest *))completionHandler {
    completionHandler(OIAIsHTTPS(request.URL) ? request : nil);
}

- (void)finishDownload:(NSURL *)file error:(NSString *)error {
    NSURL *source = _download.response.URL;
    _download = nil;
    [_downloadProgress dismissViewControllerAnimated:YES completion:^{
        if (file) [self confirmInstall:file downloadedFrom:source];
        else [self showMessage:@"Download Failed" detail:error];
    }];
    _downloadProgress = nil;
}

- (void)URLSession:(NSURLSession *)session downloadTask:(NSURLSessionDownloadTask *)task
      didWriteData:(int64_t)bytesWritten totalBytesWritten:(int64_t)received totalBytesExpectedToWrite:(int64_t)expected {
    if (task != _download) return;
    if (received > kMaxDownloadBytes || expected > kMaxDownloadBytes) {
        [task cancel];
        [self finishDownload:nil error:@"The IPA exceeds the 2 GiB size limit."];
    } else if (expected > 0 && received * 100 / expected > _percent) {
        _percent = received * 100 / expected;
        _downloadProgress.message = [NSString stringWithFormat:@"%@ · %lld%%", task.response.URL.host, _percent];
    }
}

- (void)URLSession:(NSURLSession *)session downloadTask:(NSURLSessionDownloadTask *)task didFinishDownloadingToURL:(NSURL *)location {
    if (task != _download) return;
    NSHTTPURLResponse *response = (NSHTTPURLResponse *)task.response;
    if (![response isKindOfClass:NSHTTPURLResponse.class] || !OIAIsHTTPS(response.URL) || response.statusCode != 200) {
        [self finishDownload:nil error:@"The server did not return an IPA over HTTPS. Check the link and try again."];
        return;
    }
    // URLSession removes its temporary file when this method returns. Keep our
    // own copy only through confirmation and the installer's completion.
    NSFileManager *fm = NSFileManager.defaultManager;
    NSString *name = [NSUUID.UUID.UUIDString stringByAppendingPathExtension:@"ipa"];
    NSURL *file = [fm.temporaryDirectory URLByAppendingPathComponent:name];
    NSError *error = nil;
    BOOL moved = [fm moveItemAtURL:location toURL:file error:&error];
    [self finishDownload:moved ? file : nil error:error.localizedDescription];
}

- (void)URLSession:(NSURLSession *)session task:(NSURLSessionTask *)task didCompleteWithError:(NSError *)error {
    if (task == _download) [self finishDownload:nil error:error.localizedDescription ?: @"The server sent no file."];
}

- (void)confirmInstall:(NSURL *)file downloadedFrom:(NSURL *)source {
    NSString *name = source ? source.lastPathComponent : file.lastPathComponent;
    NSString *origin = source ? [NSString stringWithFormat:@"%@\n%@", source.host, name] : name;
    NSString *message = [NSString stringWithFormat:@"%@\n\nInstall this as a user app only if you trust its source.", origin];
    UIAlertController *confirm = [UIAlertController alertControllerWithTitle:@"Install App?" message:message
                                                             preferredStyle:UIAlertControllerStyleAlert];
    // Both inputs are disposable copies. The picker never hands us the original.
    void (^cleanup)(void) = ^{
        unlink(file.fileSystemRepresentation);
    };
    [confirm addAction:[UIAlertAction actionWithTitle:@"Cancel" style:UIAlertActionStyleCancel
                                             handler:^(__unused UIAlertAction *action) {
        cleanup();
    }]];
    [confirm addAction:[UIAlertAction actionWithTitle:@"Install" style:UIAlertActionStyleDefault
                                             handler:^(__unused UIAlertAction *action) {
        if (!OneiOSAppsEnabled()) {
            cleanup();
            [self showMessage:@"Installer Unavailable" detail:@"The jailbreak and guest installer must be active."];
            return;
        }
        UIAlertController *progress = [UIAlertController alertControllerWithTitle:@"Installing App…" message:name
                                                                    preferredStyle:UIAlertControllerStyleAlert];
        [self presentPanel:progress completion:^{
            OneiOSImportIPA(file, ^(BOOL ok, NSString *detail) {
                cleanup();
                if (ok && detail.length) {
                    OIARecordInstall(detail);
                    [self reloadApps];
                }
                progress.title = ok ? @"App Installed" : @"Install Failed";
                progress.message = detail;
                [progress addAction:[UIAlertAction actionWithTitle:@"Done" style:UIAlertActionStyleDefault handler:nil]];
            });
        }];
    }]];
    [self presentPanel:confirm completion:nil];
}

@end
