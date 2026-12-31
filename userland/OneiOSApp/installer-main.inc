// SPDX-License-Identifier: GPL-3.0-or-later
// OneiOS uses only iDroid's user-app transaction engine. Do not start the
// clipboard, orientation, Bluetooth or package-control services here.
static BOOL prepareInboxDirectory(NSString *path) {
    const char *p = path.fileSystemRepresentation;
    if (mkdir(p, 0700) && errno != EEXIST) return NO;
    int fd = open(p, O_RDONLY | O_DIRECTORY | O_NOFOLLOW | O_CLOEXEC);
    if (fd < 0) return NO;
    BOOL ok = !fchmod(fd, 0700) && !fchown(fd, 501, 501);
    close(fd);
    return ok;
}

int main(void) {
    @autoreleasepool {
        int enabled = 0;
        size_t size = sizeof enabled;
        if (sysctlbyname("kern.oneios_jailbreak", &enabled, &size, NULL, 0) ||
            size != sizeof enabled || enabled != 1) {
            // KeepAlive job. Leave the inbox untouched and block until shutdown.
            dispatch_main();
        }
        dlopen("/System/Library/PrivateFrameworks/MobileContainerManager.framework/MobileContainerManager", RTLD_NOW);
        if (!prepareInboxDirectory(kInbox) ||
            !prepareInboxDirectory([kInbox stringByAppendingPathComponent:@".results"])) return 1;
        NSString *wake = [kInbox stringByAppendingPathComponent:@".wake"];
        const char *path = wake.fileSystemRepresentation;
        if (mkfifo(path, 0600) && errno != EEXIST) return 1;
        int fd = open(path, O_RDWR | O_NOFOLLOW | O_CLOEXEC);
        struct stat st;
        if (fd < 0 || fstat(fd, &st) || !S_ISFIFO(st.st_mode) || fchmod(fd, 0600) || fchown(fd, 501, 501)) return 1;
        for (;;) {
            @autoreleasepool { scan(); }
            char buf[64];
            ssize_t count;
            do { count = read(fd, buf, sizeof buf); } while (count < 0 && errno == EINTR);
            if (count <= 0) return 1;
        }
    }
}
