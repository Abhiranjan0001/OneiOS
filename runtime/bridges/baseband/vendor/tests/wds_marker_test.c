// SPDX-License-Identifier: MIT
// Exercise the one-session metadata marker without opening a modem.
#define _GNU_SOURCE
#include <assert.h>
#include <errno.h>
#include <fcntl.h>
#include <sys/stat.h>
#include <sys/wait.h>
#include "../shim.c"

qmi_transport *br_bb_sim_open(void *ctx) { (void)ctx; return NULL; }
void qmux_proxy_config_default(qmux_proxy_config *cfg) { (void)cfg; }
qmux_proxy *qmux_proxy_create(const qmux_proxy_config *cfg, void (*out)(void *, const uint8_t *, size_t), void *ctx)
{ (void)cfg; (void)out; (void)ctx; return NULL; }
void qmux_proxy_from_guest(qmux_proxy *p, const uint8_t *data, size_t len) { (void)p; (void)data; (void)len; }
void qmux_proxy_destroy(qmux_proxy *p) { (void)p; }
br_celldata *br_celldata_create(const br_celldata_config *cfg, br_cd_send_fn send, void *ctx)
{ (void)cfg; (void)send; (void)ctx; return NULL; }
void br_celldata_from_guest(br_celldata *c, unsigned unit, const uint8_t *data, size_t len)
{ (void)c; (void)unit; (void)data; (void)len; }
void br_celldata_destroy(br_celldata *c) { (void)c; }

static void check_session(bool expected) {
    pid_t pid = fork();
    assert(pid >= 0);
    if (pid == 0) {
        assert(wds_trace_for_session() == expected);
        assert(wds_trace_for_session() == expected);
        _exit(0);
    }
    int status;
    assert(waitpid(pid, &status, 0) == pid && WIFEXITED(status) && WEXITSTATUS(status) == 0);
}

int main(void) {
    char root[] = "/tmp/oneios-wds-marker-XXXXXX";
    assert(mkdtemp(root));
    char scratch[4096], marker[4096];
    assert(snprintf(scratch, sizeof scratch, "%s/ikernel-scratch", root) > 0);
    assert(mkdir(scratch, 0700) == 0);
    assert(snprintf(marker, sizeof marker, "%s/.wds-trace-once", scratch) > 0);
    assert(setenv("ONEIOS_DATA", root, 1) == 0);
    check_session(false);
    int fd = open(marker, O_WRONLY | O_CREAT | O_EXCL, 0600);
    assert(fd >= 0 && close(fd) == 0);
    check_session(true);
    assert(access(marker, F_OK) < 0 && errno == ENOENT);
    check_session(false);
    assert(rmdir(scratch) == 0 && rmdir(root) == 0);
    puts("WDS one-session marker tests passed");
}
