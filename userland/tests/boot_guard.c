// SPDX-License-Identifier: GPL-3.0-or-later
// Run both scheduled callbacks under a fake clock, without a live SpringBoard.
#include <assert.h>
#include <stdint.h>
#include <string.h>
#include <sys/types.h>
#include <unistd.h>

typedef void (*callback)(void *);
static callback timer, main_work;
static uint64_t finished, blanked, delay;
static int exited, failed_read, failed_register, cancelled, acknowledge_during_read;
static pid_t current_pid;
static const char *program;

#define NOTIFY_STATUS_OK 0
#define DISPATCH_TIME_NOW 0
#define NSEC_PER_SEC 1000000000ULL
#define DISPATCH_QUEUE_PRIORITY_DEFAULT 0
#define dispatch_time(now, delta) (delta)
#define dispatch_get_main_queue() 1
#define dispatch_get_global_queue(priority, flags) 2
#define getprogname() program
#define getpid() current_pid
#define _exit(status) (exited = (status))
#define write(fd, data, length) (length)

static void dispatch_after_f(uint64_t when, int queue, void *arg, callback work)
{
    assert(!arg && queue == 2);
    timer = work;
    delay = when;
}

static void dispatch_async_f(int queue, void *arg, callback work)
{
    assert(!arg && queue == 1);
    main_work = work;
}

static int notify_register_check(const char *name, int *token)
{
    *token = !strcmp(name, "com.apple.springboard.finishedstartup") ? 1 : 2;
    assert(*token == 1 || !strcmp(name, "com.apple.springboard.hasBlankedScreen"));
    return failed_register;
}

static int notify_get_state(int token, uint64_t *value)
{
    if (acknowledge_during_read) main_work(NULL);
    *value = token == 1 ? finished : blanked;
    return failed_read;
}

static void notify_cancel(int token)
{
    assert(token == 1 || token == 2);
    cancelled++;
}

#include "../boot-guard/oneios_boot_guard.c"

static void begin(void)
{
    program = "SpringBoard";
    current_pid = 52;
    timer = main_work = NULL;
    blanked = finished = 0;
    exited = failed_read = failed_register = cancelled = acknowledge_during_read = 0;
    atomic_store(&answered, false);
    start_guard();
    assert(timer && delay == 90 * NSEC_PER_SEC);
}

static void tick(void)
{
    callback work = timer;
    timer = NULL;
    work(NULL);
}

int main(void)
{
    program = "backboardd";
    start_guard();
    assert(!timer);
    begin(); finished = 1; tick(); assert(!timer && !main_work && !exited);
    begin(); blanked = 1; tick(); assert(!timer && !exited);
    begin(); failed_register = 1; tick(); assert(!timer && !cancelled);
    begin(); failed_read = 1; tick(); assert(!timer && cancelled == 1);
    begin(); tick(); main_work(NULL); tick(); assert(!exited && !timer);
    begin(); tick(); acknowledge_during_read = 1; tick(); assert(!exited);
    begin(); tick(); finished = 1; tick(); assert(!exited);
    begin(); tick(); blanked = 1; tick(); assert(!exited);
    begin(); tick(); failed_read = 1; tick(); assert(!exited);
    begin(); tick(); current_pid++; tick(); assert(!exited);
    begin(); tick(); assert(main_work && timer && delay == 30 * NSEC_PER_SEC);
    tick(); assert(exited == 1 && !timer && cancelled == 4);
    return 0;
}
