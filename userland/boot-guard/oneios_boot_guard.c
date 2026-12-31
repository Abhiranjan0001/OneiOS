// SPDX-License-Identifier: GPL-3.0-or-later
// Report 142 (#621) reached BackBoard's boot animation and then stopped.
// A working scanout alone cannot tell us whether SpringBoard started. Check
// the same Darwin states as oneios-bootstat and require a blocked main queue.
// iKernel loads this into the first SpringBoard only, never its replacement.
#include <stdbool.h>
#include <stdint.h>
#include <stdatomic.h>
#include <string.h>
#include <sys/types.h>
#include <unistd.h>

#ifndef ONEIOS_HOST_TEST
#include <dispatch/dispatch.h>
#include <notify.h>
#include <stdlib.h>
#endif

static pid_t owner;
static atomic_bool answered;

static bool state_is_clear(const char *name)
{
    int token;
    if (notify_register_check(name, &token) != NOTIFY_STATUS_OK)
        return false;
    uint64_t state;
    bool clear = notify_get_state(token, &state) == NOTIFY_STATUS_OK && state == 0;
    notify_cancel(token);
    return clear;
}

static bool still_starting(void)
{
    return getpid() == owner &&
           state_is_clear("com.apple.springboard.hasBlankedScreen") &&
           state_is_clear("com.apple.springboard.finishedstartup");
}

static void main_queue_alive(void *unused)
{
    (void)unused;
    atomic_store(&answered, true);
}

static void check_again(void *unused)
{
    (void)unused;
    // Readiness can change while querying notifyd. Let an acknowledgement
    // that arrived during those calls win as well.
    if (atomic_load(&answered) || !still_starting() || atomic_exchange(&answered, true))
        return;
    static const char reason[] = "oneios-boot-guard: SpringBoard startup blocked, returning to launchd\n";
    (void)write(STDERR_FILENO, reason, sizeof(reason) - 1);
    _exit(1);
}

static void check_startup(void *unused)
{
    (void)unused;
    if (!still_starting())
        return;
    dispatch_async_f(dispatch_get_main_queue(), NULL, main_queue_alive);
    dispatch_after_f(dispatch_time(DISPATCH_TIME_NOW, 30 * NSEC_PER_SEC),
                     dispatch_get_global_queue(DISPATCH_QUEUE_PRIORITY_DEFAULT, 0), NULL, check_again);
}

#ifndef ONEIOS_HOST_TEST
__attribute__((constructor))
#endif
static void start_guard(void)
{
    const char *name = getprogname();
    if (!name || strcmp(name, "SpringBoard") != 0)
        return;
    owner = getpid();
    dispatch_after_f(dispatch_time(DISPATCH_TIME_NOW, 90 * NSEC_PER_SEC),
                     dispatch_get_global_queue(DISPATCH_QUEUE_PRIORITY_DEFAULT, 0), NULL, check_startup);
}
