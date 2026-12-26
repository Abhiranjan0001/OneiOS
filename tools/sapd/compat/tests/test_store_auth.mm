// SPDX-License-Identifier: BSD-2-Clause-Patent
// Offline Darwin fixture. Build on macOS with clang++ -std=c++17 -fobjc-arc -fblocks
// -framework Foundation -framework Security -framework CoreFoundation -lz test_store_auth.mm
// Include the implementation so the fixture can select the process role without loading
// a shim into a real account daemon. The test build omits its constructor and provider.
#define ONEIOS_APPLEID_TEST 1
#import "../OneiOSAppleID.mm"
#include <assert.h>

typedef void (^Created)(id);
typedef void (^Completed)(id, NSError *);
static unsigned long long const kSignpost = 0x12345678abcdef01ULL;

@interface StoreSessionFixture : NSObject
@property(nonatomic, strong) NSURLRequest *received;
@property(nonatomic, strong) id activity;
@property(nonatomic, strong) NSError *failure;
@end

@implementation StoreSessionFixture
- (id)dataTaskWithRequest:(NSURLRequest *)request
{
    return request;
}

- (void)createDataTaskWithRequest:(NSURLRequest *)request
                       signpostID:(unsigned long long)signpost
                         activity:(id)activity
dataTaskCreationCompletionHandler:(Created)created
         requestCompletionHandler:(Completed)completed
{
    assert(signpost == kSignpost && activity == self.activity);
    self.received = request;
    created(self);
    completed(nil, self.failure);
}

- (void)createDataTaskWithRequest:(NSURLRequest *)request
                         activity:(id)activity
dataTaskCreationCompletionHandler:(Created)created
         requestCompletionHandler:(Completed)completed
{
    // iOS 27.3 forwards this form to the longer one.
    [self createDataTaskWithRequest:request signpostID:kSignpost activity:activity
        dataTaskCreationCompletionHandler:created requestCompletionHandler:completed];
    assert(request == self.received);
}
@end

int main(void)
{
    @autoreleasepool {
        oneios_accountsd_signin = YES;
        NSError *error = nil;
        assert(oneios_appleid_activate_store_user_agent(StoreSessionFixture.class, &error));
        assert(!error && oneios_ams_create_task_hooked && oneios_ams_create_task_signpost_hooked);
        StoreSessionFixture *session = [StoreSessionFixture new];
        session.activity = [NSObject new];
        session.failure = [NSError errorWithDomain:@"fixture" code:42 userInfo:nil];
        NSURL *url = [NSURL URLWithString:@"https://auth.itunes.apple.com:443/auth/v1/native?q=a%2Bb&x=&q=b"];
        NSMutableURLRequest *request = [NSMutableURLRequest requestWithURL:url];
        request.HTTPMethod = @"POST";
        request.HTTPBody = [@"fixture" dataUsingEncoding:NSUTF8StringEncoding];
        request.HTTPShouldHandleCookies = NO;
        request.allHTTPHeaderFields = @{@"User-Agent": @"fixture", @"X-Fixture": @"keep"};
        NSDictionary *headers = request.allHTTPHeaderFields;
        __block int calls = 0;
        Created created = ^(id task) {
            assert(task == session && calls == 0);
            ++calls;
        };
        Completed completed = ^(id result, NSError *failure) {
            assert(!result && failure == session.failure && calls == 1);
            ++calls;
        };
        [session createDataTaskWithRequest:request activity:session.activity
            dataTaskCreationCompletionHandler:created requestCompletionHandler:completed];
        NSURLRequest *sent = session.received;
        assert(calls == 2 && sent != request && [request.URL isEqual:url]);
        assert([sent.URL.absoluteString isEqual:@"https://auth.itunes.apple.com:443/auth/v1/native/fast?q=a%2Bb&x=&q=b"]);
        assert([sent.HTTPMethod isEqual:@"POST"] && [sent.HTTPBody isEqual:request.HTTPBody]);
        assert(!sent.HTTPShouldHandleCookies && [sent.allHTTPHeaderFields isEqual:headers]);
        assert([session dataTaskWithRequest:sent] == sent);
        NSURLRequest *legacy = [session dataTaskWithRequest:request];
        assert(legacy != request && [legacy.URL isEqual:sent.URL]);
        assert([legacy.allHTTPHeaderFields isEqual:headers] && [request.allHTTPHeaderFields isEqual:headers]);

        calls = 0;
        NSInputStream *stream = [NSInputStream inputStreamWithData:request.HTTPBody];
        request.HTTPBodyStream = stream;
        [session createDataTaskWithRequest:request signpostID:kSignpost activity:session.activity
            dataTaskCreationCompletionHandler:created requestCompletionHandler:completed];
        assert(calls == 2 && session.received.HTTPBodyStream == stream);
        assert(stream.streamStatus == NSStreamStatusNotOpen);

        request.URL = [NSURL URLWithString:@"https://auth.itunes.apple.com/auth/v1/native/challenge"];
        assert([session dataTaskWithRequest:request] == request);
        assert([request.allHTTPHeaderFields isEqual:headers]);
        request.URL = url;
        oneios_accountsd_signin = NO;
        assert([session dataTaskWithRequest:request] == request);
        assert([request.allHTTPHeaderFields isEqual:headers]);
    }
    return 0;
}
