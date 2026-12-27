// SPDX-License-Identifier: MIT
#import <Foundation/Foundation.h>

// Pass a confirmed local .ipa copy. Completion runs once on the main queue.
// On success detail is the installed bundle identifier from idroid-installd.
FOUNDATION_EXPORT void OneiOSImportIPA(NSURL *file, void (^done)(BOOL ok, NSString *detail));
