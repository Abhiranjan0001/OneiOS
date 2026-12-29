// SPDX-License-Identifier: MIT
#import <Foundation/Foundation.h>

typedef NS_ENUM(NSInteger, PasscodeStyle) {
    PasscodeFourDigits,
    PasscodeSixDigits,
    PasscodeCustomDigits,
    PasscodeAlphanumeric,
};

typedef NS_ENUM(NSInteger, PasscodeStoreResult) {
    PasscodeStoreInvalid = -1,
    PasscodeStoreEmpty = 0,
    PasscodeStoreEnrolled = 1,
};

typedef struct {
    uint8_t version;
    uint8_t style;
    uint8_t reserved[6];
    int64_t created;
    uint8_t salt[32];
    uint8_t digest[64];
} PasscodeRecord;

FOUNDATION_EXPORT PasscodeStoreResult PasscodeRead(const char *path, PasscodeRecord *record);
FOUNDATION_EXPORT BOOL PasscodeMatches(const PasscodeRecord *record, NSString *code);
FOUNDATION_EXPORT BOOL PasscodeValid(NSString *code);
FOUNDATION_EXPORT NSInteger PasscodeRetryDelay(unsigned failures);
// An empty replacement removes the code. Nil is an invalid replacement.
FOUNDATION_EXPORT BOOL PasscodeChange(const char *path, NSString *old, NSString *replacement, NSError **error);
