#import <Foundation/Foundation.h>
#import <Security/Security.h>
#import <AppKit/AppKit.h>
#import <CommonCrypto/CommonDigest.h>

static NSURL *fileURL(const char *path) {
    return [NSURL fileURLWithFileSystemRepresentation:path isDirectory:NO relativeToURL:nil];
}

// 1: not on this Mac yet, and now downloading. 2: here, but iCloud also keeps another
// version from a sync conflict. The current one can be read; edits wait for a choice.
static int availability(NSURL *url) {
    NSNumber *conflict = nil;
    NSString *status = nil;
    [url getResourceValue:&status forKey:NSURLUbiquitousItemDownloadingStatusKey error:nil];
    if ([status isEqual:NSURLUbiquitousItemDownloadingStatusNotDownloaded]) {
        [NSFileManager.defaultManager startDownloadingUbiquitousItemAtURL:url error:nil];
        return 1;
    }
    [url getResourceValue:&conflict forKey:NSURLUbiquitousItemHasUnresolvedConflictsKey error:nil];
    return conflict.boolValue ? 2 : 0;
}

int vt_status(const char *path) {
    @autoreleasepool { return availability(fileURL(path)); }
}

bool vt_icloud(const char *path) {
    @autoreleasepool { return [fileURL(path).path containsString:@"/Library/Mobile Documents/"] || [NSFileManager.defaultManager isUbiquitousItemAtURL:fileURL(path)]; }
}

// Swap in new contents atomically. Unlike an atomic NSData write, this keeps the
// original file's creation date, permissions, Finder tags and other attributes.
static bool replaceContents(NSURL *url, NSData *data) {
    NSFileManager *files = NSFileManager.defaultManager;
    NSURL *dir = [files URLForDirectory:NSItemReplacementDirectory inDomain:NSUserDomainMask
                      appropriateForURL:url create:YES error:nil];
    // Some network and external volumes have no replacement directory.
    if (!dir) return [data writeToURL:url options:NSDataWritingAtomic error:nil];
    NSURL *staged = [dir URLByAppendingPathComponent:url.lastPathComponent];
    bool ok = [data writeToURL:staged options:0 error:nil]
        && [files replaceItemAtURL:url withItemAtURL:staged backupItemName:nil options:0
                  resultingItemURL:nil error:nil];
    [files removeItemAtURL:dir error:nil];
    return ok;
}

// Compare against the exact bytes Rust edited *inside* the coordination window.
// A null input means absent, a null output requests a conditional rollback.
int vt_commit(const char *path, const void *old, size_t oldLen, const void *next, size_t nextLen) {
    @autoreleasepool {
        NSURL *original = fileURL(path);
        __block int result = 4;
        void (^write)(NSURL *) = ^(NSURL *url) {
            if (![url.path isEqual:original.path]) return;
            int status = availability(url);
            if (status) { result = status; return; }
            NSError *error = nil;
            NSData *current = [NSData dataWithContentsOfURL:url options:0 error:&error];
            if (!current && !([error.domain isEqual:NSCocoaErrorDomain] && error.code == NSFileReadNoSuchFileError)) return;
            if (old ? (!current || current.length != oldLen || (oldLen && memcmp(current.bytes,old,oldLen))) : current != nil) {
                result = 3;
                return;
            }
            if (!next) {
                if ([NSFileManager.defaultManager removeItemAtURL:url error:nil]) result = 0;
                return;
            }
            NSData *data = [NSData dataWithBytes:next length:nextLen];
            if (current ? replaceContents(url, data) : [data writeToURL:url options:NSDataWritingAtomic error:nil]) result = 0;
        };
        if (vt_icloud(original.URLByDeletingLastPathComponent.fileSystemRepresentation)) {
            NSFileCoordinator *coordinator = [[NSFileCoordinator alloc] initWithFilePresenter:nil];
            [coordinator coordinateWritingItemAtURL:original options:next ? 0 : NSFileCoordinatorWritingForDeleting
                                             error:nil byAccessor:write];
        } else {
            write(original);
        }
        return result;
    }
}

// Security scoped access lives as long as the folder is connected in this process.
static NSMutableDictionary<NSString *, NSURL *> *vtScopes;
char *vt_bookmark(const char *path) {
    @autoreleasepool {
        NSURL *url = [NSURL fileURLWithFileSystemRepresentation:path isDirectory:YES relativeToURL:nil];
        NSData *data = [url bookmarkDataWithOptions:NSURLBookmarkCreationWithSecurityScope
                    includingResourceValuesForKeys:nil relativeToURL:nil error:nil];
        return data ? strdup([data base64EncodedStringWithOptions:0].UTF8String) : NULL;
    }
}
char *vt_resolve(const char *bookmark) {
    @autoreleasepool {
        NSData *data = [[NSData alloc] initWithBase64EncodedString:@(bookmark) options:0];
        if (!data) return NULL;
        BOOL stale = NO;
        NSURL *url = [NSURL URLByResolvingBookmarkData:data
            options:NSURLBookmarkResolutionWithSecurityScope | NSURLBookmarkResolutionWithoutUI | NSURLBookmarkResolutionWithoutMounting
            relativeToURL:nil bookmarkDataIsStale:&stale error:nil];
        if (!url.isFileURL || ![url startAccessingSecurityScopedResource]) return NULL;
        if (!vtScopes) vtScopes = [NSMutableDictionary new];
        [vtScopes[url.path] stopAccessingSecurityScopedResource];
        vtScopes[url.path] = url;
        return strdup(url.fileSystemRepresentation);
    }
}
void vt_release(const char *path) {
    @autoreleasepool {
        NSString *key = fileURL(path).path;
        [vtScopes[key] stopAccessingSecurityScopedResource];
        [vtScopes removeObjectForKey:key];
    }
}
void vt_free(char *ptr) {free(ptr);}

// Never carry an Authorization header, code or refresh token through a redirect.
@interface VTNoRedirect : NSObject <NSURLSessionTaskDelegate> @end
@implementation VTNoRedirect
- (void)URLSession:(NSURLSession *)session task:(NSURLSessionTask *)task
 willPerformHTTPRedirection:(NSHTTPURLResponse *)response newRequest:(NSURLRequest *)request
 completionHandler:(void (^)(NSURLRequest *))callback { callback(nil); }
@end

// Called only by a worker. Rust supplies one of two request shapes to fixed Microsoft hosts.
char *vt_request(const char *address, const char *auth, const char *form, int *status, int *retry) {
    @autoreleasepool {
        NSURL *url = [NSURL URLWithString:@(address)];
        if (![url.scheme isEqual:@"https"] || url.user || url.password || url.port) return NULL;
        NSMutableURLRequest *req = [NSMutableURLRequest requestWithURL:url];
        if (auth && !form && [url.host isEqual:@"graph.microsoft.com"] && [url.path hasPrefix:@"/v1.0/me/"]) {
            [req setValue:[@"Bearer " stringByAppendingString:@(auth)] forHTTPHeaderField:@"Authorization"];
            [req setValue:@"IdType=\"ImmutableId\"" forHTTPHeaderField:@"Prefer"];
        } else if (!auth && form && [url.absoluteString isEqual:@"https://login.microsoftonline.com/common/oauth2/v2.0/token"]) {
            req.HTTPMethod = @"POST";
            req.HTTPBody = [NSData dataWithBytes:form length:strlen(form)];
            [req setValue:@"application/x-www-form-urlencoded" forHTTPHeaderField:@"Content-Type"];
        } else return NULL;
        NSURLSessionConfiguration *config = NSURLSessionConfiguration.ephemeralSessionConfiguration;
        config.timeoutIntervalForRequest = 20;
        config.timeoutIntervalForResource = 45;
        config.HTTPCookieStorage = nil;
        config.URLCredentialStorage = nil;
        config.URLCache = nil;
        NSURLSession *session = [NSURLSession sessionWithConfiguration:config delegate:[VTNoRedirect new] delegateQueue:nil];
        dispatch_semaphore_t done = dispatch_semaphore_create(0);
        __block NSData *bytes = nil;
        __block NSHTTPURLResponse *http = nil;
        NSURLSessionDataTask *task = [session dataTaskWithRequest:req completionHandler:^(NSData *data, NSURLResponse *resp, NSError *error) {
            if (!error && [resp isKindOfClass:NSHTTPURLResponse.class]) {
                http = (NSHTTPURLResponse *)resp;
                bytes = data;
            }
            dispatch_semaphore_signal(done);
        }];
        [task resume];
        dispatch_semaphore_wait(done, DISPATCH_TIME_FOREVER);
        [session finishTasksAndInvalidate];
        *status = (int)http.statusCode;
        *retry = [[http valueForHTTPHeaderField:@"Retry-After"] intValue];
        if (!bytes || bytes.length > 8388608 || memchr(bytes.bytes,0,bytes.length)) return NULL;
        return strndup(bytes.bytes,bytes.length);
    }
}

int vt_key(const char *account, int action, const char *value, char **out) {
    @autoreleasepool {
        NSMutableDictionary *q = [@{(__bridge id)kSecClass:(__bridge id)kSecClassGenericPassword,
            (__bridge id)kSecAttrService:@"Vault Tasks · Microsoft Outlook",
            (__bridge id)kSecAttrAccount:@(account),
            (__bridge id)kSecAttrSynchronizable:@NO} mutableCopy];
        if (action == 2) {
            OSStatus rc = SecItemDelete((__bridge CFDictionaryRef)q);
            return rc == errSecItemNotFound ? 0 : rc;
        }
        if (action == 1) {
            NSDictionary *change = @{(__bridge id)kSecValueData:[NSData dataWithBytes:value length:strlen(value)]};
            OSStatus rc = SecItemUpdate((__bridge CFDictionaryRef)q, (__bridge CFDictionaryRef)change);
            if (rc != errSecItemNotFound) return rc;
            [q addEntriesFromDictionary:change];
            q[(__bridge id)kSecAttrAccessible] = (__bridge id)kSecAttrAccessibleWhenUnlockedThisDeviceOnly;
            return SecItemAdd((__bridge CFDictionaryRef)q,NULL);
        }
        q[(__bridge id)kSecReturnData] = @YES;
        q[(__bridge id)kSecMatchLimit] = (__bridge id)kSecMatchLimitOne;
        CFTypeRef result = NULL;
        OSStatus rc = SecItemCopyMatching((__bridge CFDictionaryRef)q,&result);
        NSData *data = CFBridgingRelease(result);
        if (!rc && data.length) *out = strndup(data.bytes,data.length);
        return rc;
    }
}
bool vt_random(unsigned char *buffer,size_t len) {
    return SecRandomCopyBytes(kSecRandomDefault,len,buffer)==errSecSuccess;
}
void vt_digest(const unsigned char *input, unsigned int len, unsigned char *out) {
    CC_SHA256(input,len,out);
}
bool vt_open(const char *address) {
    @autoreleasepool {
        NSURL *url = [NSURL URLWithString:@(address)];
        return url && [url.scheme isEqual:@"https"] && [NSWorkspace.sharedWorkspace openURL:url];
    }
}

// Read cloud documents under the provider's coordination window. Never interpret
// a coordination failure as a missing (and therefore safe-to-create) document.
int vt_cloud_read(const char *path, void **out, size_t *length) {
    @autoreleasepool {
        NSURL *original = fileURL(path);
        __block int result = 4;
        NSFileCoordinator *coordinator = [[NSFileCoordinator alloc] initWithFilePresenter:nil];
        [coordinator coordinateReadingItemAtURL:original options:0 error:nil byAccessor:^(NSURL *url) {
            if (![url.path isEqual:original.path]) return;
            int status = availability(url);
            if (status == 1) { result = status; return; }
            NSData *bytes = [NSData dataWithContentsOfURL:url options:0 error:nil];
            if (!bytes) return;
            *length = bytes.length;
            *out = malloc(MAX(bytes.length,1));
            if (!*out) return;
            if (bytes.length) memcpy(*out,bytes.bytes,bytes.length);
            result = 0;
        }];
        return result;
    }
}

// Plays a built-in sound. Each one is decoded once and kept, so it starts at once.
// Called on the main thread; NSSound plays in the background.
void vt_play_sound(int slot, const uint8_t *bytes, size_t len) {
    static NSSound *sounds[4];
    if (slot < 0 || slot >= 4) return;
    @autoreleasepool {
        if (!sounds[slot]) sounds[slot] = [[NSSound alloc] initWithData:[NSData dataWithBytes:bytes length:len]];
        NSSound *s = sounds[slot];
        if (!s) return;
        [s stop];  // start again if it is still playing
        [s play];
    }
}
