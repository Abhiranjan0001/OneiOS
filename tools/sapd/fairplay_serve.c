// SPDX-License-Identifier: MIT
/*
 * liboneios-fairplay.dylib: FairPlay daemon companion for fairplayd.H2 on hosted iOS boots.
 *
 * Modes:
 * - Native passthrough + exit safety net (default when the kernel registers
 *   com_apple_driver_FairPlayIOKit or AvpFairPlayDriver via 0118): lets Apple's real fairplayd.H2
 *   run unmodified against our software FairPlayIOKit bridge so legitimate Apple ID / Music /
 *   App Store flows are never artificially denied by our stub. If real fairplayd.H2 returns from
 *   main() (which goes through dyld -> libSystem exit(), bypassing __DATA,__interpose on exit/_exit
 *   as observed in S24 Ultra boot12) or calls exit()/_exit() during startup (within 15 s) before
 *   staying resident, an atexit() handler + __attribute__((destructor)) + interposed exit/_exit
 *   catches the exit and falls back to the fast-fail MIG serve loop (reusing any live
 *   Mach receive ports fairplayd.H2 already checked in to) so AMS/Music/AppStore/Weather never hang:
 *   the 24C69 on-demand instances return from main() in 0-22 ms (launchd pushes the respawn out by
 *   10 seconds), and without the instant KERN_FAILURE the requests racing the exit are lost with no
 *   failure signal, so AMS waits on them forever and every Apple-auth flow stalls at loading.
 * - Fast-fail MIG responder (automatic on older kernels without com_apple_driver_FairPlayIOKit or
 *   AvpFairPlayDriver, or when ONEIOS_FP_FORCE_STUB=1 is set): checks in to com.apple.fairplayd
 *   and com.apple.fairplayd.versioned on direct per-port mach_msg worker threads (avoiding
 *   Protobox's Mach trap 20 denial), replies KERN_FAILURE, and calls mach_msg_destroy() to release
 *   complex OOL VM descriptors/vouchers on MIG 1200/1202.
 *
 * The driver probe is tri-state (AppleAuthStore's guard logic, rw_fp_classify_hw_iokit): it checks
 * IOResources FIRST so an IOKit registry that is briefly unreachable at constructor time is treated
 * as indeterminate -- real fairplayd runs with the 15 s exit fallback armed -- rather than as a
 * false "absent" that would send us into the fast-fail loop and permanently reject FairPlay. Only a
 * reachable registry with no FairPlay driver fast-fails (so AMS fails fast instead of hanging).
 *
 * No DRM bypass, no fake licenses, no private framework imports, no hardcoded shared-cache offsets.
 * Set ONEIOS_FP_WATCH_ONLY=1 to opt out completely (pure passthrough, no exit fallback).
 */
#include <CoreFoundation/CoreFoundation.h>
#include <IOKit/IOKitLib.h>
#include <arpa/inet.h>
#include <dispatch/dispatch.h>
#include <dlfcn.h>
#include <errno.h>
#include <fcntl.h>
#include <mach/mach.h>
#include <netinet/in.h>
#include <os/log.h>
#include <pthread.h>
#include <stdarg.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/time.h>
#include <time.h>
#include <unistd.h>

#include "compat/compat_policy.h" /* rw_fp_classify_hw_iokit tri-state classifier (SPDX MIT) */

extern mach_port_t bootstrap_port;
extern kern_return_t bootstrap_check_in(mach_port_t bp, const char *service_name, mach_port_t *server_port);

#define ONEIOS_INTERPOSE(replacement, replacee) \
	__attribute__((used)) static const struct { \
		const void *replacement_fn; \
		const void *replacee_fn; \
	} _oneios_interpose_##replacee \
	__attribute__((section("__DATA,__interpose"))) = { \
		(const void *)(replacement), \
		(const void *)(replacee) \
	};

typedef struct {
	mach_msg_header_t Head;
	NDR_record_t NDR;
	kern_return_t RetCode;
} oneios_mig_reply_error_t;

typedef struct {
	const char *name;
	const char *sapd_path;
	mach_port_t port;
	uint32_t unicorn_port;
	bool heap_allocated;
} fairplay_port_ctx_t;

static bool g_is_lskd;
static bool g_bridge_passthrough;
static bool g_fallback_entered;
static struct timespec g_start_ts;

/* Ports checked in by real fairplayd.H2 before an unexpected startup exit, reused on fallback. */
static pthread_mutex_t g_checked_mu = PTHREAD_MUTEX_INITIALIZER;
static struct {
	char name[64];
	mach_port_t port;
} g_checked_ports[4];
static size_t g_checked_count;

static void
record_checked_port(const char *service_name, mach_port_t port)
{
	if (service_name == NULL || !MACH_PORT_VALID(port)) {
		return;
	}
	pthread_mutex_lock(&g_checked_mu);
	for (size_t i = 0; i < g_checked_count; ++i) {
		if (strcmp(g_checked_ports[i].name, service_name) == 0) {
			g_checked_ports[i].port = port;
			pthread_mutex_unlock(&g_checked_mu);
			return;
		}
	}
	if (g_checked_count < sizeof(g_checked_ports) / sizeof(g_checked_ports[0])) {
		strlcpy(g_checked_ports[g_checked_count].name, service_name,
		    sizeof(g_checked_ports[g_checked_count].name));
		g_checked_ports[g_checked_count].port = port;
		g_checked_count++;
	}
	pthread_mutex_unlock(&g_checked_mu);
}

static mach_port_t
find_checked_port(const char *service_name)
{
	mach_port_t found = MACH_PORT_NULL;
	pthread_mutex_lock(&g_checked_mu);
	for (size_t i = 0; i < g_checked_count; ++i) {
		if (strcmp(g_checked_ports[i].name, service_name) == 0) {
			found = g_checked_ports[i].port;
			break;
		}
	}
	pthread_mutex_unlock(&g_checked_mu);
	return found;
}

static long
elapsed_ms_since_start(void)
{
	struct timespec now;
	if (clock_gettime(CLOCK_MONOTONIC, &now) != 0) {
		return 0;
	}
	return (now.tv_sec - g_start_ts.tv_sec) * 1000L +
	    (now.tv_nsec - g_start_ts.tv_nsec) / 1000000L;
}

static void
say(const char *format, ...)
{
	static bool console_denied;
	char line[320];
	va_list ap;
	int n, fd;

	va_start(ap, format);
	n = vsnprintf(line, sizeof(line), format, ap);
	va_end(ap);
	if (n <= 0) {
		return;
	}
	if (n > (int)sizeof(line) - 1) {
		n = (int)sizeof(line) - 1;
	}
	os_log_with_type(OS_LOG_DEFAULT, OS_LOG_TYPE_DEFAULT, "%{public}s", line);
	if (!__atomic_load_n(&console_denied, __ATOMIC_RELAXED)) {
		fd = open("/dev/console", O_WRONLY | O_NOCTTY);
		if (fd >= 0) {
			(void)write(fd, line, (size_t)n);
			close(fd);
		} else if (errno == EPERM || errno == EACCES) {
			__atomic_store_n(&console_denied, true, __ATOMIC_RELAXED);
		}
	}
}

/*
 * Probe whether the hosted kernel's software FairPlayIOKit bridge (0118) registers Apple's real
 * driver classes (`com_apple_driver_FairPlayIOKit` for non-VMM or `AvpFairPlayDriver` for VMM).
 * Uses dlopen/dlsym so liboneios-fairplay.dylib stays linked to libSystem only.
 *
 * Tri-state (rw_fp_classify_hw_iokit, from AppleAuthStore's guard logic): check IOResources FIRST.
 * If the IOKit registry is unreachable this early (e.g. matching returns no service transiently),
 * the result is RW_FP_HW_PROBE_INDETERMINATE rather than a false "absent" that would send us into
 * the fast-fail loop and permanently reject FairPlay even though the bridge is coming up. Only a
 * reachable registry with no FairPlay driver is RW_FP_HW_PROBE_ABSENT (genuinely no kext -> fail
 * fast so AMS does not hang).
 */
static rw_fp_hw_probe_t
kernel_fairplay_driver_probe(bool *has_main, bool *has_avp)
{
	typedef void *(*matching_fn_t)(const char *);
	typedef mach_port_t (*get_service_fn_t)(mach_port_t, void *);
	typedef kern_return_t (*obj_release_fn_t)(mach_port_t);

	*has_main = false;
	*has_avp = false;
	void *iokit = dlopen("/System/Library/Frameworks/IOKit.framework/IOKit", RTLD_LAZY);
	void *h = (iokit != NULL) ? iokit : RTLD_DEFAULT;
	matching_fn_t fn_matching = (matching_fn_t)dlsym(h, "IOServiceMatching");
	get_service_fn_t fn_get = (get_service_fn_t)dlsym(h, "IOServiceGetMatchingService");
	obj_release_fn_t fn_release = (obj_release_fn_t)dlsym(h, "IOObjectRelease");
	if (!fn_matching || !fn_get || !fn_release) {
		return RW_FP_HW_PROBE_INDETERMINATE;
	}

	/* 1=present, 0=absent, -1=matching-dict alloc failure (unreachable). */
#define FP_EXISTS(name, out_flag)                                                                  \
	do {                                                                                       \
		void *m = fn_matching(name);                                                       \
		if (m == NULL) {                                                                    \
			(out_flag) = -1;                                                            \
		} else {                                                                           \
			mach_port_t svc = fn_get(MACH_PORT_NULL, m); /* consumes m */               \
			if (MACH_PORT_VALID(svc)) {                                                \
				(out_flag) = 1;                                                    \
				(void)fn_release(svc);                                            \
			} else {                                                                   \
				(out_flag) = 0;                                                    \
			}                                                                          \
		}                                                                                  \
	} while (0)

	int has_res = 0;
	FP_EXISTS("IOResources", has_res);
	if (has_res <= 0) {
		return rw_fp_classify_hw_iokit(has_res, 0, 0);
	}
	int main_flag = 0;
	int avp_flag = 0;
	FP_EXISTS("com_apple_driver_FairPlayIOKit", main_flag);
	FP_EXISTS("AvpFairPlayDriver", avp_flag);
#undef FP_EXISTS
	*has_main = (main_flag > 0);
	*has_avp = (avp_flag > 0);
	int has_fp = (main_flag > 0 || avp_flag > 0) ? 1 : 0;
	/* Reuse the vendored classifier: res reachable + FairPlay driver present/absent. */
	return rw_fp_classify_hw_iokit(has_res, has_fp, has_fp);
}

/*
 * Minimal libSystem-only loopback HTTP/1.1 POST client to sapd (127.0.0.1:8099).
 * Used to bridge FairPlay Mach MIG messages (`/fairplay/mach`, "FPME" envelope) and
 * relayed FairPlayIOKit calls (`/fairplay/iokit`) to sapd's paired Unicorn FairPlayIOKit +
 * fairplayd runtime without pulling in Foundation or CFNetwork.
 */
static int
fairplay_sapd_post(const char *path, const uint8_t *body, size_t body_len, uint8_t **out_body, size_t *out_len)
{
	if (!path || !out_body || !out_len) {
		return -1;
	}
	*out_body = NULL;
	*out_len = 0;

	int fd = socket(AF_INET, SOCK_STREAM, 0);
	if (fd < 0) {
		return -1;
	}
#ifdef SO_NOSIGPIPE
	int one = 1;
	(void)setsockopt(fd, SOL_SOCKET, SO_NOSIGPIPE, &one, sizeof(one));
#endif
	struct timeval tv;
	tv.tv_sec = 5;
	tv.tv_usec = 0;
	(void)setsockopt(fd, SOL_SOCKET, SO_RCVTIMEO, &tv, sizeof(tv));
	(void)setsockopt(fd, SOL_SOCKET, SO_SNDTIMEO, &tv, sizeof(tv));

	struct sockaddr_in addr;
	memset(&addr, 0, sizeof(addr));
	addr.sin_family = AF_INET;
	addr.sin_port = htons(8099);
	addr.sin_addr.s_addr = htonl(INADDR_LOOPBACK);
	if (connect(fd, (struct sockaddr *)&addr, sizeof(addr)) != 0) {
		close(fd);
		return -1;
	}

	char hdr[256];
	int hlen = snprintf(hdr, sizeof(hdr),
	    "POST %s HTTP/1.1\r\nHost: 127.0.0.1:8099\r\nContent-Type: application/octet-stream\r\n"
	    "Content-Length: %zu\r\nConnection: close\r\n\r\n",
	    path, body_len);
	if (hlen <= 0 || (size_t)hlen >= sizeof(hdr)) {
		close(fd);
		return -1;
	}

	size_t sent = 0;
	while (sent < (size_t)hlen) {
		ssize_t n = send(fd, hdr + sent, (size_t)hlen - sent, 0);
		if (n < 0 && errno == EINTR) {
			continue;
		}
		if (n <= 0) {
			close(fd);
			return -1;
		}
		sent += (size_t)n;
	}
	sent = 0;
	while (sent < body_len) {
		ssize_t n = send(fd, body + sent, body_len - sent, 0);
		if (n < 0 && errno == EINTR) {
			continue;
		}
		if (n <= 0) {
			close(fd);
			return -1;
		}
		sent += (size_t)n;
	}

	size_t cap = 4096;
	size_t len = 0;
	uint8_t *buf = (uint8_t *)malloc(cap);
	if (!buf) {
		close(fd);
		return -1;
	}
	for (;;) {
		if (len + 4096 > cap) {
			if (cap >= (2u << 20)) {
				free(buf);
				close(fd);
				return -1;
			}
			cap *= 2;
			uint8_t *next = (uint8_t *)realloc(buf, cap);
			if (!next) {
				free(buf);
				close(fd);
				return -1;
			}
			buf = next;
		}
		ssize_t n = recv(fd, buf + len, cap - len, 0);
		if (n < 0 && errno == EINTR) {
			continue;
		}
		if (n < 0) {
			free(buf);
			close(fd);
			return -1;
		}
		if (n == 0) {
			break;
		}
		len += (size_t)n;
	}
	close(fd);

	/* Find HTTP header end ("\r\n\r\n") and parse status code. */
	size_t hend = 0;
	for (size_t i = 0; i + 3 < len; ++i) {
		if (buf[i] == '\r' && buf[i + 1] == '\n' && buf[i + 2] == '\r' && buf[i + 3] == '\n') {
			hend = i + 4;
			break;
		}
	}
	if (hend == 0 || hend < 12 || strncmp((const char *)buf, "HTTP/1.", 7) != 0) {
		free(buf);
		return -1;
	}
	int status = atoi((const char *)buf + 9);
	if (status != 200) {
		free(buf);
		return status > 0 ? status : -1;
	}
	size_t rlen = len - hend;
	uint8_t *resp = (uint8_t *)malloc(rlen ? rlen : 1);
	if (!resp) {
		free(buf);
		return -1;
	}
	if (rlen > 0) {
		memcpy(resp, buf + hend, rlen);
	}
	free(buf);
	*out_body = resp;
	*out_len = rlen;
	return 200;
}

static size_t
fairplay_desc_stride(uint8_t dtype)
{
	/* User-space arm64 Mach: port descriptor (type 0) is 12 bytes; OOL/OOL_PORTS/GUARDED are 16 bytes. */
	return dtype == MACH_MSG_PORT_DESCRIPTOR ? 12u : 16u;
}

typedef struct {
	uint32_t unicorn_port;
	mach_port_t real_port;
} fairplay_bridged_port_t;

static pthread_mutex_t g_bridged_ports_mu = PTHREAD_MUTEX_INITIALIZER;
static fairplay_bridged_port_t g_bridged_ports[64];
static size_t g_bridged_port_count = 0;

static void *serve_one_port(void *arg);

static mach_port_t
fairplay_bridge_reply_port(uint32_t unicorn_port, const char *sapd_path)
{
	if (unicorn_port == 0) {
		return MACH_PORT_NULL;
	}
	pthread_mutex_lock(&g_bridged_ports_mu);
	for (size_t i = 0; i < g_bridged_port_count; ++i) {
		if (g_bridged_ports[i].unicorn_port == unicorn_port) {
			mach_port_t existing = g_bridged_ports[i].real_port;
			pthread_mutex_unlock(&g_bridged_ports_mu);
			return existing;
		}
	}
	mach_port_t real_port = MACH_PORT_NULL;
	kern_return_t kr = mach_port_allocate(mach_task_self(), MACH_PORT_RIGHT_RECEIVE, &real_port);
	if (kr != KERN_SUCCESS || !MACH_PORT_VALID(real_port)) {
		pthread_mutex_unlock(&g_bridged_ports_mu);
		return MACH_PORT_NULL;
	}
	kr = mach_port_insert_right(mach_task_self(), real_port, real_port, MACH_MSG_TYPE_MAKE_SEND);
	if (kr != KERN_SUCCESS) {
		mach_port_mod_refs(mach_task_self(), real_port, MACH_PORT_RIGHT_RECEIVE, -1);
		pthread_mutex_unlock(&g_bridged_ports_mu);
		return MACH_PORT_NULL;
	}
	if (g_bridged_port_count < 64) {
		g_bridged_ports[g_bridged_port_count].unicorn_port = unicorn_port;
		g_bridged_ports[g_bridged_port_count].real_port = real_port;
		g_bridged_port_count++;
		fairplay_port_ctx_t *pctx = (fairplay_port_ctx_t *)calloc(1, sizeof(*pctx));
		if (pctx) {
			pctx->name = g_is_lskd ? "com.apple.lskdd.session" : "com.apple.fairplayd.session";
			pctx->sapd_path = sapd_path ? sapd_path : "/fairplay/mach";
			pctx->port = real_port;
			pctx->unicorn_port = unicorn_port;
			pctx->heap_allocated = true;
			pthread_t th;
			if (pthread_create(&th, NULL, serve_one_port, pctx) == 0) {
				pthread_detach(th);
			} else {
				free(pctx);
			}
		}
	}
	pthread_mutex_unlock(&g_bridged_ports_mu);
	return real_port;
}

static bool
fairplay_forward_mig_to_sapd(const mach_msg_header_t *req_hdr, size_t req_total_len, mach_port_t reply_port,
                             const char *sapd_path, kern_return_t *send_kr_out)
{
	if (getenv("ONEIOS_FP_FORCE_FASTFAIL") != NULL || !MACH_PORT_VALID(reply_port)) {
		return false;
	}
	const uint8_t *raw = (const uint8_t *)req_hdr;
	bool complex = (req_hdr->msgh_bits & MACH_MSGH_BITS_COMPLEX) != 0;
	uint32_t desc_count = 0;
	uint32_t ool_count = 0;
	size_t extra_bytes = 0;
	size_t req_desc_offs[32];
	uint32_t req_desc_parsed = 0;
	if (complex && req_total_len >= 28) {
		memcpy(&desc_count, raw + 24, 4);
		if (desc_count > 32) {
			return false;
		}
		size_t doff = 28;
		for (uint32_t i = 0; i < desc_count && doff + 12 <= req_total_len; ++i) {
			uint8_t dtype = raw[doff + 11];
			size_t step = fairplay_desc_stride(dtype);
			if (doff + step > req_total_len) {
				break;
			}
			req_desc_offs[req_desc_parsed++] = doff;
			if (dtype == MACH_MSG_OOL_DESCRIPTOR) {
				uint32_t bsz = 0;
				memcpy(&bsz, raw + doff + 12, 4);
				if (bsz > (1u << 20)) {
					return false;
				}
				ool_count++;
				extra_bytes += 8 + (size_t)bsz;
			}
			doff += step;
		}
	}

	size_t env_len = 12 + req_total_len + extra_bytes;
	uint8_t *env = (uint8_t *)malloc(env_len);
	if (!env) {
		return false;
	}
	memcpy(env, "FPME", 4);
	uint32_t u32_mlen = (uint32_t)req_total_len;
	memcpy(env + 4, &u32_mlen, 4);
	memcpy(env + 8, &ool_count, 4);
	memcpy(env + 12, raw, req_total_len);
	/* Map any bridged real Mach port descriptors back to their Unicorn port numbers in the envelope. */
	if (complex && req_desc_parsed > 0) {
		pthread_mutex_lock(&g_bridged_ports_mu);
		for (uint32_t i = 0; i < req_desc_parsed; ++i) {
			size_t doff = req_desc_offs[i];
			if (raw[doff + 11] != MACH_MSG_PORT_DESCRIPTOR) {
				continue;
			}
			uint32_t rport = 0;
			memcpy(&rport, raw + doff, 4);
			for (size_t j = 0; j < g_bridged_port_count; ++j) {
				if ((uint32_t)g_bridged_ports[j].real_port == rport) {
					uint32_t uport = g_bridged_ports[j].unicorn_port;
					memcpy(env + 12 + doff, &uport, 4);
					break;
				}
			}
		}
		pthread_mutex_unlock(&g_bridged_ports_mu);
	}
	size_t pos = 12 + req_total_len;
	if (complex && ool_count > 0) {
		for (uint32_t i = 0; i < req_desc_parsed; ++i) {
			size_t doff = req_desc_offs[i];
			if (raw[doff + 11] != MACH_MSG_OOL_DESCRIPTOR) {
				continue;
			}
			uint64_t ptr_val = 0;
			uint32_t bsz = 0;
			memcpy(&ptr_val, raw + doff, 8);
			memcpy(&bsz, raw + doff + 12, 4);
			memcpy(env + pos, &i, 4);
			memcpy(env + pos + 4, &bsz, 4);
			pos += 8;
			if (bsz > 0 && ptr_val != 0) {
				memcpy(env + pos, (const void *)(uintptr_t)ptr_val, bsz);
			}
			pos += bsz;
		}
	}

	uint8_t *rep_env = NULL;
	size_t rep_env_len = 0;
	const char *endpoint = sapd_path ? sapd_path : "/fairplay/mach";
	int http = fairplay_sapd_post(endpoint, env, env_len, &rep_env, &rep_env_len);
	free(env);
	if (http != 200 || !rep_env || rep_env_len < 12 || memcmp(rep_env, "FPME", 4) != 0) {
		free(rep_env);
		return false;
	}

	uint32_t rmsg_len = 0, rool_count = 0;
	memcpy(&rmsg_len, rep_env + 4, 4);
	memcpy(&rool_count, rep_env + 8, 4);
	if (rmsg_len < sizeof(mach_msg_header_t) || rmsg_len > 65536 || rool_count > 32 ||
	    12 + (size_t)rmsg_len > rep_env_len) {
		free(rep_env);
		return false;
	}

	uint8_t *rmsg = (uint8_t *)malloc(rmsg_len);
	if (!rmsg) {
		free(rep_env);
		return false;
	}
	memcpy(rmsg, rep_env + 12, rmsg_len);

	/* Walk reply descriptors sequentially (12-byte port descriptors vs 16-byte OOL descriptors). */
	size_t rep_desc_offs[32];
	uint32_t rep_desc_parsed = 0;
	bool rep_complex = (((const mach_msg_header_t *)rmsg)->msgh_bits & MACH_MSGH_BITS_COMPLEX) != 0;
	if (rep_complex && rmsg_len >= 28) {
		uint32_t rdesc_count = 0;
		memcpy(&rdesc_count, rmsg + 24, 4);
		if (rdesc_count > 32) {
			free(rep_env);
			free(rmsg);
			return false;
		}
		size_t doff = 28;
		for (uint32_t i = 0; i < rdesc_count && doff + 12 <= rmsg_len; ++i) {
			uint8_t dtype = rmsg[doff + 11];
			size_t step = fairplay_desc_stride(dtype);
			if (doff + step > rmsg_len) {
				break;
			}
			rep_desc_offs[rep_desc_parsed++] = doff;
			if (dtype == MACH_MSG_PORT_DESCRIPTOR) {
				uint32_t uport = 0;
				memcpy(&uport, rmsg + doff, 4);
				mach_port_t real_port = fairplay_bridge_reply_port(uport, endpoint);
				uint32_t rp = (uint32_t)real_port;
				memcpy(rmsg + doff, &rp, 4);
				rmsg[doff + 10] = MACH_PORT_VALID(real_port) ? MACH_MSG_TYPE_COPY_SEND : 0;
			}
			doff += step;
		}
	}

	void *ool_allocs[32];
	size_t ool_alloc_count = 0;
	size_t rpos = 12 + (size_t)rmsg_len;
	bool ok = true;
	for (uint32_t i = 0; i < rool_count; ++i) {
		if (rpos + 8 > rep_env_len) {
			ok = false;
			break;
		}
		uint32_t idx = 0, blen = 0;
		memcpy(&idx, rep_env + rpos, 4);
		memcpy(&blen, rep_env + rpos + 4, 4);
		rpos += 8;
		if (idx >= rep_desc_parsed) {
			ok = false;
			break;
		}
		size_t doff = rep_desc_offs[idx];
		if (rpos + blen > rep_env_len || doff + 16 > rmsg_len) {
			ok = false;
			break;
		}
		void *buf = NULL;
		if (blen > 0) {
			buf = malloc(blen);
			if (!buf) {
				ok = false;
				break;
			}
			memcpy(buf, rep_env + rpos, blen);
			ool_allocs[ool_alloc_count++] = buf;
		}
		uint64_t addr_val = (uint64_t)(uintptr_t)buf;
		memcpy(rmsg + doff, &addr_val, 8);
		rmsg[doff + 8] = 0; /* deallocate = FALSE */
		rmsg[doff + 9] = MACH_MSG_VIRTUAL_COPY;
		rmsg[doff + 10] = 0;
		rmsg[doff + 11] = MACH_MSG_OOL_DESCRIPTOR;
		memcpy(rmsg + doff + 12, &blen, 4);
		rpos += blen;
	}
	free(rep_env);

	if (ok) {
		mach_msg_header_t *rh = (mach_msg_header_t *)rmsg;
		mach_msg_bits_t cbit = rh->msgh_bits & MACH_MSGH_BITS_COMPLEX;
		rh->msgh_bits = cbit | MACH_MSGH_BITS(MACH_MSG_TYPE_MOVE_SEND_ONCE, 0);
		rh->msgh_size = rmsg_len;
		rh->msgh_remote_port = reply_port;
		rh->msgh_local_port = MACH_PORT_NULL;
		rh->msgh_voucher_port = MACH_PORT_NULL;
		kern_return_t kr = mach_msg(rh, MACH_SEND_MSG, rmsg_len, 0, MACH_PORT_NULL,
		    MACH_MSG_TIMEOUT_NONE, MACH_PORT_NULL);
		if (send_kr_out) {
			*send_kr_out = kr;
		}
		if (kr != KERN_SUCCESS) {
			say("oneios-fairplay-stub: sapd reply mach_msg send failed %#x (rmsg_len=%u rools=%u rdescs=%u) -- falling back\n",
			    kr, (unsigned)rmsg_len, (unsigned)rool_count, (unsigned)rep_desc_parsed);
			ok = false;
		}
	}
	for (size_t i = 0; i < ool_alloc_count; ++i) {
		free(ool_allocs[i]);
	}
	free(rmsg);
	return ok;
}

/*
 * Serve a single FairPlay MachService port directly with mach_msg().
 *
 * Why one thread per port instead of a Mach port set: Apple's Protobox sandbox for fairplayd.H2
 * denies Mach trap 20 (_kernelrpc_mach_port_move_member_trap), which silently leaves a port set
 * empty while launchd's checked-in receive ports sit unread and every AMS client hangs forever.
 * Receiving directly on each checked-in port avoids port-set manipulation completely.
 */
static void *
serve_one_port(void *arg)
{
	fairplay_port_ctx_t ctx = *(const fairplay_port_ctx_t *)arg;
	if (ctx.heap_allocated) {
		free(arg);
	}
	unsigned long handled = 0;
	unsigned long proxied = 0;

	say("oneios-fairplay-stub: serving %s (port %#x, uport %u) via sapd FairPlay bridge (fast-fail fallback)\n",
	    ctx.name, (unsigned)ctx.port, (unsigned)ctx.unicorn_port);

	for (;;) {
		union {
			mach_msg_header_t Head;
			unsigned char space[8192];
		} req;
		mach_msg_option_t rcv_opts = MACH_RCV_MSG |
		    MACH_RCV_TRAILER_TYPE(MACH_MSG_TRAILER_FORMAT_0) |
		    MACH_RCV_TRAILER_ELEMENTS(MACH_RCV_TRAILER_AUDIT);
		kern_return_t kr = mach_msg(&req.Head, rcv_opts, 0, sizeof(req), ctx.port,
		    MACH_MSG_TIMEOUT_NONE, MACH_PORT_NULL);

		if (kr != KERN_SUCCESS) {
			if (handled < 32) {
				say("oneios-fairplay-stub: %s mach_msg recv failed %#x\n", ctx.name, kr);
			}
			if (kr == MACH_RCV_INVALID_NAME || kr == MACH_RCV_PORT_DIED ||
			    kr == MACH_RCV_PORT_CHANGED) {
				say("oneios-fairplay-stub: %s receive port invalid (%#x); stopping worker\n",
				    ctx.name, kr);
				break;
			}
			continue;
		}
		int id = req.Head.msgh_id;
		mach_msg_size_t req_size = req.Head.msgh_size;
		size_t total_len = req_size;
		if (total_len + sizeof(mach_msg_audit_trailer_t) <= sizeof(req)) {
			total_len += sizeof(mach_msg_audit_trailer_t);
		}
		bool complex = (req.Head.msgh_bits & MACH_MSGH_BITS_COMPLEX) != 0;
		mach_port_t reply = req.Head.msgh_remote_port;
		if (ctx.unicorn_port != 0) {
			req.Head.msgh_local_port = (mach_port_t)ctx.unicorn_port;
		}
		handled++;
		if (MACH_PORT_VALID(reply)) {
			kern_return_t send_kr = KERN_FAILURE;
			if (fairplay_forward_mig_to_sapd(&req.Head, total_len, reply, ctx.sapd_path, &send_kr)) {
				proxied++;
				if (proxied <= 32 || (proxied % 100) == 0) {
					say("oneios-fairplay-stub: %s MIG id %d (size %u%s) -> sapd FairPlay reply (send %#x, proxied %lu/%lu)\n",
					    ctx.name, id, (unsigned)req_size, complex ? ", complex" : "", send_kr,
					    proxied, handled);
				}
			} else {
				oneios_mig_reply_error_t rep;

				memset(&rep, 0, sizeof(rep));
				rep.Head.msgh_bits = MACH_MSGH_BITS(MACH_MSG_TYPE_MOVE_SEND_ONCE, 0);
				rep.Head.msgh_size = sizeof(rep);
				rep.Head.msgh_remote_port = reply;
				rep.Head.msgh_local_port = MACH_PORT_NULL;
				rep.Head.msgh_voucher_port = MACH_PORT_NULL;
				rep.Head.msgh_id = id + 100;
				rep.NDR = NDR_record;
				rep.RetCode = KERN_FAILURE;
				kr = mach_msg(&rep.Head, MACH_SEND_MSG, sizeof(rep), 0, MACH_PORT_NULL,
				    MACH_MSG_TIMEOUT_NONE, MACH_PORT_NULL);
				if (handled <= 32 || (handled % 100) == 0) {
					say("oneios-fairplay-stub: %s MIG id %d (size %u%s) -> KERN_FAILURE (send %#x, total %lu)\n",
					    ctx.name, id, (unsigned)req_size, complex ? ", complex" : "", kr, handled);
				}
			}
		} else if (handled <= 32) {
			say("oneios-fairplay-stub: %s MIG id %d (size %u%s) had no reply port (total %lu)\n",
			    ctx.name, id, (unsigned)req_size, complex ? ", complex" : "", handled);
		}
		/*
		 * Release all complex OOL buffers, port descriptors, and vouchers attached to the
		 * request (MIG 1200 and 1202 always carry OOL VM descriptors) without touching our
		 * checked-in receive port (msgh_local_port) or the already-moved reply port.
		 */
		req.Head.msgh_local_port = MACH_PORT_NULL;
		req.Head.msgh_remote_port = MACH_PORT_NULL;
		req.Head.msgh_bits &= ~(mach_msg_bits_t)(MACH_MSGH_BITS_LOCAL_MASK | MACH_MSGH_BITS_REMOTE_MASK);
		mach_msg_destroy(&req.Head);
	}
	return NULL;
}

typedef void *oneios_xpc_object_t;
typedef void *oneios_xpc_type_t;
typedef void (^oneios_xpc_handler_t)(oneios_xpc_object_t);
typedef bool (^oneios_xpc_applier_t)(const char *key, oneios_xpc_object_t val);

typedef struct {
	uint8_t *buf;
	size_t len;
	size_t cap;
	uint32_t count;
} fpxe_buf_t;

static bool
fpxe_reserve(fpxe_buf_t *b, size_t add)
{
	if (b->len + add <= b->cap) {
		return true;
	}
	size_t ncap = b->cap ? b->cap * 2 : 1024;
	while (ncap < b->len + add) {
		if (ncap > (2u << 20)) {
			return false;
		}
		ncap *= 2;
	}
	uint8_t *nb = (uint8_t *)realloc(b->buf, ncap);
	if (!nb) {
		return false;
	}
	b->buf = nb;
	b->cap = ncap;
	return true;
}

static bool
fpxe_append_entry(fpxe_buf_t *b, uint8_t tag, const char *key, const void *val, uint32_t vlen)
{
	size_t klen = key ? strlen(key) : 0;
	if (klen == 0 || klen > 256 || vlen > (1u << 20) || b->count >= 64) {
		return false;
	}
	if (!fpxe_reserve(b, 7 + klen + vlen)) {
		return false;
	}
	b->buf[b->len + 0] = tag;
	b->buf[b->len + 1] = (uint8_t)(klen & 0xffu);
	b->buf[b->len + 2] = (uint8_t)((klen >> 8) & 0xffu);
	memcpy(b->buf + b->len + 3, &vlen, 4);
	memcpy(b->buf + b->len + 7, key, klen);
	if (vlen > 0 && val) {
		memcpy(b->buf + b->len + 7 + klen, val, vlen);
	}
	b->len += 7 + klen + vlen;
	b->count++;
	return true;
}

static void
start_xpc_fast_fail(const char *service_name, const char *sapd_path)
{
	typedef oneios_xpc_object_t (*create_fn_t)(const char *, dispatch_queue_t, uint64_t);
	typedef void (*set_handler_fn_t)(oneios_xpc_object_t, oneios_xpc_handler_t);
	typedef void (*conn_op_fn_t)(oneios_xpc_object_t);
	typedef void (*send_msg_fn_t)(oneios_xpc_object_t, oneios_xpc_object_t);
	typedef oneios_xpc_type_t (*get_type_fn_t)(oneios_xpc_object_t);
	typedef bool (*dict_apply_fn_t)(oneios_xpc_object_t, oneios_xpc_applier_t);
	typedef oneios_xpc_object_t (*dict_reply_fn_t)(oneios_xpc_object_t);
	typedef void (*xpc_release_fn_t)(oneios_xpc_object_t);
	typedef const void *(*data_ptr_fn_t)(oneios_xpc_object_t);
	typedef size_t (*data_len_fn_t)(oneios_xpc_object_t);
	typedef int64_t (*i64_val_fn_t)(oneios_xpc_object_t);
	typedef uint64_t (*u64_val_fn_t)(oneios_xpc_object_t);
	typedef bool (*bool_val_fn_t)(oneios_xpc_object_t);
	typedef const char *(*str_ptr_fn_t)(oneios_xpc_object_t);
	typedef void (*set_data_fn_t)(oneios_xpc_object_t, const char *, const void *, size_t);
	typedef void (*set_i64_fn_t)(oneios_xpc_object_t, const char *, int64_t);
	typedef void (*set_u64_fn_t)(oneios_xpc_object_t, const char *, uint64_t);
	typedef void (*set_bool_fn_t)(oneios_xpc_object_t, const char *, bool);
	typedef void (*set_str_fn_t)(oneios_xpc_object_t, const char *, const char *);
	typedef void (*get_audit_fn_t)(oneios_xpc_object_t, audit_token_t *);
	typedef void *(*sectask_create_fn_t)(const void *, audit_token_t);
	typedef void *(*sectask_ent_fn_t)(void *, const void *, void **);
	typedef unsigned long (*cf_typeid_fn_t)(const void *);
	typedef unsigned long (*cf_get_typeid_fn_t)(void);
	typedef bool (*cf_num_val_fn_t)(const void *, long, void *);
	typedef bool (*cf_bool_val_fn_t)(const void *);
	typedef bool (*cf_str_cstr_fn_t)(const void *, char *, long, uint32_t);
	typedef void *(*cf_str_create_fn_t)(const void *, const char *, uint32_t);
	typedef void (*cf_release_fn_t)(const void *);

	create_fn_t fn_create = (create_fn_t)dlsym(RTLD_DEFAULT, "xpc_connection_create_mach_service");
	set_handler_fn_t fn_set_handler = (set_handler_fn_t)dlsym(RTLD_DEFAULT, "xpc_connection_set_event_handler");
	conn_op_fn_t fn_resume = (conn_op_fn_t)dlsym(RTLD_DEFAULT, "xpc_connection_resume");
	conn_op_fn_t fn_cancel = (conn_op_fn_t)dlsym(RTLD_DEFAULT, "xpc_connection_cancel");
	send_msg_fn_t fn_send = (send_msg_fn_t)dlsym(RTLD_DEFAULT, "xpc_connection_send_message");
	get_type_fn_t fn_get_type = (get_type_fn_t)dlsym(RTLD_DEFAULT, "xpc_get_type");
	dict_apply_fn_t fn_apply = (dict_apply_fn_t)dlsym(RTLD_DEFAULT, "xpc_dictionary_apply");
	dict_reply_fn_t fn_create_reply = (dict_reply_fn_t)dlsym(RTLD_DEFAULT, "xpc_dictionary_create_reply");
	xpc_release_fn_t fn_release = (xpc_release_fn_t)dlsym(RTLD_DEFAULT, "xpc_release");
	data_ptr_fn_t fn_data_ptr = (data_ptr_fn_t)dlsym(RTLD_DEFAULT, "xpc_data_get_bytes_ptr");
	data_len_fn_t fn_data_len = (data_len_fn_t)dlsym(RTLD_DEFAULT, "xpc_data_get_length");
	i64_val_fn_t fn_i64_val = (i64_val_fn_t)dlsym(RTLD_DEFAULT, "xpc_int64_get_value");
	u64_val_fn_t fn_u64_val = (u64_val_fn_t)dlsym(RTLD_DEFAULT, "xpc_uint64_get_value");
	bool_val_fn_t fn_bool_val = (bool_val_fn_t)dlsym(RTLD_DEFAULT, "xpc_bool_get_value");
	str_ptr_fn_t fn_str_ptr = (str_ptr_fn_t)dlsym(RTLD_DEFAULT, "xpc_string_get_string_ptr");
	set_data_fn_t fn_set_data = (set_data_fn_t)dlsym(RTLD_DEFAULT, "xpc_dictionary_set_data");
	set_i64_fn_t fn_set_i64 = (set_i64_fn_t)dlsym(RTLD_DEFAULT, "xpc_dictionary_set_int64");
	set_u64_fn_t fn_set_u64 = (set_u64_fn_t)dlsym(RTLD_DEFAULT, "xpc_dictionary_set_uint64");
	set_bool_fn_t fn_set_bool = (set_bool_fn_t)dlsym(RTLD_DEFAULT, "xpc_dictionary_set_bool");
	set_str_fn_t fn_set_str = (set_str_fn_t)dlsym(RTLD_DEFAULT, "xpc_dictionary_set_string");
	get_audit_fn_t fn_dict_audit = (get_audit_fn_t)dlsym(RTLD_DEFAULT, "xpc_dictionary_get_audit_token");
	get_audit_fn_t fn_conn_audit = (get_audit_fn_t)dlsym(RTLD_DEFAULT, "xpc_connection_get_audit_token");
	sectask_create_fn_t fn_sectask_create = (sectask_create_fn_t)dlsym(RTLD_DEFAULT, "SecTaskCreateWithAuditToken");
	sectask_ent_fn_t fn_sectask_ent = (sectask_ent_fn_t)dlsym(RTLD_DEFAULT, "SecTaskCopyValueForEntitlement");
	cf_typeid_fn_t fn_cf_typeid = (cf_typeid_fn_t)dlsym(RTLD_DEFAULT, "CFGetTypeID");
	cf_get_typeid_fn_t fn_cf_num_tid = (cf_get_typeid_fn_t)dlsym(RTLD_DEFAULT, "CFNumberGetTypeID");
	cf_num_val_fn_t fn_cf_num_val = (cf_num_val_fn_t)dlsym(RTLD_DEFAULT, "CFNumberGetValue");
	cf_get_typeid_fn_t fn_cf_bool_tid = (cf_get_typeid_fn_t)dlsym(RTLD_DEFAULT, "CFBooleanGetTypeID");
	cf_bool_val_fn_t fn_cf_bool_val = (cf_bool_val_fn_t)dlsym(RTLD_DEFAULT, "CFBooleanGetValue");
	cf_get_typeid_fn_t fn_cf_str_tid = (cf_get_typeid_fn_t)dlsym(RTLD_DEFAULT, "CFStringGetTypeID");
	cf_str_cstr_fn_t fn_cf_str_cstr = (cf_str_cstr_fn_t)dlsym(RTLD_DEFAULT, "CFStringGetCString");
	cf_str_create_fn_t fn_cf_str_create = (cf_str_create_fn_t)dlsym(RTLD_DEFAULT, "CFStringCreateWithCString");
	cf_release_fn_t fn_cf_release = (cf_release_fn_t)dlsym(RTLD_DEFAULT, "CFRelease");
	void *cf_ent_key = fn_cf_str_create ? fn_cf_str_create(NULL, "fairplay-client", 0x08000100u /* UTF8 */) : NULL;
	void *cf_ent_fpsd = fn_cf_str_create ? fn_cf_str_create(NULL, "com.apple.private.fpsd.client", 0x08000100u) : NULL;
	void *cf_ent_coreml = fn_cf_str_create ? fn_cf_str_create(NULL, "FairPlay-CoreML-Client", 0x08000100u) : NULL;
	void *cf_ent_classic = fn_cf_str_create ? fn_cf_str_create(NULL, "FairPlay-Classic-Client", 0x08000100u) : NULL;

	oneios_xpc_type_t type_conn = dlsym(RTLD_DEFAULT, "_xpc_type_connection");
	oneios_xpc_type_t type_dict = dlsym(RTLD_DEFAULT, "_xpc_type_dictionary");
	oneios_xpc_type_t type_data = dlsym(RTLD_DEFAULT, "_xpc_type_data");
	oneios_xpc_type_t type_i64 = dlsym(RTLD_DEFAULT, "_xpc_type_int64");
	oneios_xpc_type_t type_u64 = dlsym(RTLD_DEFAULT, "_xpc_type_uint64");
	oneios_xpc_type_t type_bool = dlsym(RTLD_DEFAULT, "_xpc_type_bool");
	oneios_xpc_type_t type_str = dlsym(RTLD_DEFAULT, "_xpc_type_string");

	if (!fn_create || !fn_set_handler || !fn_resume || !fn_cancel || !fn_get_type || !type_conn) {
		return;
	}
	bool can_bridge = (getenv("ONEIOS_FP_FORCE_FASTFAIL") == NULL) && fn_send && fn_apply && fn_create_reply &&
	                  fn_release && type_dict && fn_set_data && fn_set_i64;
	static oneios_xpc_object_t listener;
	dispatch_queue_t q = dispatch_queue_create("com.oneios.fairplay.xpc", DISPATCH_QUEUE_SERIAL);
	/* XPC_CONNECTION_MACH_SERVICE_LISTENER == (1 << 0) */
	listener = fn_create(service_name, q, 1ULL);
	if (listener == NULL) {
		return;
	}
	static unsigned long xpc_proxied = 0;
	fn_set_handler(listener, ^(oneios_xpc_object_t peer) {
		if (peer == NULL || fn_get_type(peer) != type_conn) {
			return;
		}
		if (!can_bridge) {
			fn_set_handler(peer, ^(__unused oneios_xpc_object_t msg) {});
			fn_resume(peer);
			fn_cancel(peer);
			return;
		}
		fn_set_handler(peer, ^(oneios_xpc_object_t msg) {
			if (msg == NULL || fn_get_type(msg) != type_dict) {
				return;
			}
			__block fpxe_buf_t req = {0};
			if (!fpxe_reserve(&req, 8)) {
				fn_cancel(peer);
				return;
			}
			memcpy(req.buf, "FPXE", 4);
			memset(req.buf + 4, 0, 4);
			req.len = 8;
			fn_apply(msg, ^bool(const char *key, oneios_xpc_object_t val) {
				oneios_xpc_type_t vt = fn_get_type(val);
				if (vt == type_data && fn_data_ptr && fn_data_len) {
					size_t dlen = fn_data_len(val);
					fpxe_append_entry(&req, 1, key, fn_data_ptr(val), (uint32_t)dlen);
				} else if (vt == type_i64 && fn_i64_val) {
					int64_t v = fn_i64_val(val);
					fpxe_append_entry(&req, 2, key, &v, 8);
				} else if (vt == type_u64 && fn_u64_val) {
					uint64_t v = fn_u64_val(val);
					fpxe_append_entry(&req, 3, key, &v, 8);
				} else if (vt == type_bool && fn_bool_val) {
					uint8_t v = fn_bool_val(val) ? 1 : 0;
					fpxe_append_entry(&req, 4, key, &v, 1);
				} else if (vt == type_str && fn_str_ptr) {
					const char *s = fn_str_ptr(val);
					if (s) {
						fpxe_append_entry(&req, 5, key, s, (uint32_t)strlen(s));
					}
				}
				return true;
			});
			audit_token_t tok;
			memset(&tok, 0, sizeof(tok));
			bool have_tok = false;
			if (fn_dict_audit) {
				fn_dict_audit(msg, &tok);
				have_tok = (tok.val[5] != 0);
			}
			if (!have_tok && fn_conn_audit) {
				fn_conn_audit(peer, &tok);
				have_tok = (tok.val[5] != 0);
			}
			if (have_tok) {
				uint64_t pid64 = (uint64_t)tok.val[5];
				uint64_t euid64 = (uint64_t)tok.val[1];
				fpxe_append_entry(&req, 3, "__oneios_fp_pid", &pid64, 8);
				fpxe_append_entry(&req, 3, "__oneios_fp_euid", &euid64, 8);
				if (fn_sectask_create && fn_sectask_ent && cf_ent_key && fn_cf_typeid && fn_cf_release) {
					void *task = fn_sectask_create(NULL, tok);
					if (task) {
						void *val = fn_sectask_ent(task, cf_ent_key, NULL);
						if (val) {
							uint64_t cid = 0;
							unsigned long tid = fn_cf_typeid(val);
							if (fn_cf_num_tid && fn_cf_num_val && tid == fn_cf_num_tid()) {
								int64_t n = 0;
								if (fn_cf_num_val(val, 4 /* kCFNumberSInt64Type */, &n) && n > 0) {
									cid = (uint64_t)n;
								}
							} else if (fn_cf_str_tid && fn_cf_str_cstr && tid == fn_cf_str_tid()) {
								char buf[64];
								if (fn_cf_str_cstr(val, buf, (long)sizeof(buf), 0x08000100u)) {
									cid = strtoull(buf, NULL, 10);
								}
							}
							if (cid != 0) {
								fpxe_append_entry(&req, 3, "__oneios_fp_client", &cid, 8);
							}
							fn_cf_release(val);
						}
						uint64_t ent_mask = (1ULL << 63);
						void *bool_keys[3] = {cf_ent_fpsd, cf_ent_coreml, cf_ent_classic};
						for (int bi = 0; bi < 3; ++bi) {
							if (!bool_keys[bi]) continue;
							void *bv = fn_sectask_ent(task, bool_keys[bi], NULL);
							if (bv) {
								bool ok = true;
								if (fn_cf_bool_tid && fn_cf_bool_val && fn_cf_typeid(bv) == fn_cf_bool_tid()) {
									ok = fn_cf_bool_val(bv);
								}
								if (ok) ent_mask |= (1ULL << bi);
								fn_cf_release(bv);
							}
						}
						fpxe_append_entry(&req, 3, "__oneios_fp_ent_mask", &ent_mask, 8);
						fn_cf_release(task);
					}
				}
			}
			memcpy(req.buf + 4, &req.count, 4);

			uint8_t *resp = NULL;
			size_t resp_len = 0;
			int status = fairplay_sapd_post(sapd_path, req.buf, req.len, &resp, &resp_len);
			free(req.buf);
			if (status != 200 || !resp || resp_len < 8 || memcmp(resp, "FPXE", 4) != 0) {
				free(resp);
				say("oneios-fairplay-stub: %s -> sapd failed (status %d); cancelling peer\n",
				    service_name, status);
				fn_cancel(peer);
				return;
			}
			uint32_t rcount = 0;
			memcpy(&rcount, resp + 4, 4);
			if (rcount == 0) {
				free(resp);
				return;
			}
			oneios_xpc_object_t reply = fn_create_reply(msg);
			if (!reply) {
				free(resp);
				return;
			}
			size_t pos = 8;
			for (uint32_t i = 0; i < rcount && pos + 7 <= resp_len; ++i) {
				uint8_t tag = resp[pos];
				uint16_t klen = (uint16_t)resp[pos + 1] | ((uint16_t)resp[pos + 2] << 8);
				uint32_t vlen = 0;
				memcpy(&vlen, resp + pos + 3, 4);
				pos += 7;
				if (klen == 0 || klen > 256 || pos + klen + vlen > resp_len) {
					break;
				}
				char key[257];
				memcpy(key, resp + pos, klen);
				key[klen] = '\0';
				pos += klen;
				const uint8_t *vptr = resp + pos;
				pos += vlen;
				if (tag == 1 && fn_set_data) {
					fn_set_data(reply, key, vptr, vlen);
				} else if (tag == 2 && vlen == 8 && fn_set_i64) {
					int64_t v = 0;
					memcpy(&v, vptr, 8);
					fn_set_i64(reply, key, v);
				} else if (tag == 3 && vlen == 8 && fn_set_u64) {
					uint64_t v = 0;
					memcpy(&v, vptr, 8);
					fn_set_u64(reply, key, v);
				} else if (tag == 4 && vlen == 1 && fn_set_bool) {
					fn_set_bool(reply, key, vptr[0] != 0);
				} else if (tag == 5 && fn_set_str) {
					char *s = (char *)malloc(vlen + 1);
					if (s) {
						memcpy(s, vptr, vlen);
						s[vlen] = '\0';
						fn_set_str(reply, key, s);
						free(s);
					}
				}
			}
			free(resp);
			fn_send(peer, reply);
			fn_release(reply);
			xpc_proxied++;
			if (xpc_proxied <= 32 || (xpc_proxied % 100) == 0) {
				say("oneios-fairplay-stub: %s -> sapd reply (keys %u, proxied %lu)\n",
				    service_name, rcount, xpc_proxied);
			}
		});
		fn_resume(peer);
	});
	fn_resume(listener);
	say("oneios-fairplay-stub: %s %s\n",
	    can_bridge ? "bridging" : "rejecting peers on (fast-fail)", service_name);
}

static void
serve_services(const char *const *services, size_t count, const char *mach_endpoint,
               const char *xpc_service, const char *xpc_endpoint)
{
	static fairplay_port_ctx_t active[4];
	size_t checked = 0;

	for (size_t i = 0; i < count && checked < 4; ++i) {
		mach_port_t sp = find_checked_port(services[i]);
		if (MACH_PORT_VALID(sp)) {
			mach_port_type_t ptype = 0;
			if (mach_port_type(mach_task_self(), sp, &ptype) == KERN_SUCCESS &&
			    (ptype & MACH_PORT_TYPE_RECEIVE) != 0) {
				active[checked].name = services[i];
				active[checked].sapd_path = mach_endpoint;
				active[checked].port = sp;
				checked++;
				say("oneios-fairplay-stub: reusing %s (port %#x) checked in by daemon\n",
				    services[i], (unsigned)sp);
				continue;
			}
			say("oneios-fairplay-stub: recorded %s port %#x no longer holds receive right; "
			    "re-checking in\n", services[i], (unsigned)sp);
		}
		kern_return_t kr = bootstrap_check_in(bootstrap_port, services[i], &sp);
		if (kr == KERN_SUCCESS && MACH_PORT_VALID(sp)) {
			active[checked].name = services[i];
			active[checked].sapd_path = mach_endpoint;
			active[checked].port = sp;
			checked++;
			say("oneios-fairplay-stub: checked in to %s (port %#x)\n",
			    services[i], (unsigned)sp);
		} else {
			say("oneios-fairplay-stub: bootstrap_check_in(%s) failed %#x\n", services[i], kr);
		}
	}
	if (checked == 0) {
		say("oneios-fairplay-stub: checked in to no Mach service; cannot enter fallback\n");
		return;
	}
	say("oneios-fairplay-stub: serving %zu MachService(s) via %s (direct per-port)\n",
	    checked, mach_endpoint);
	if (xpc_service != NULL && xpc_endpoint != NULL) {
		start_xpc_fast_fail(xpc_service, xpc_endpoint);
	}

	for (size_t i = 0; i + 1 < checked; ++i) {
		pthread_t tid;
		int err = pthread_create(&tid, NULL, serve_one_port, &active[i]);
		if (err != 0) {
			say("oneios-fairplay-stub: pthread_create(%s) failed %d\n", active[i].name, err);
		} else {
			pthread_detach(tid);
		}
	}
	serve_one_port(&active[checked - 1]);
}

static void
fairplay_serve(void)
{
	static const char *const services[] = {
		"com.apple.fairplayd",
		"com.apple.fairplayd.versioned",
	};
	serve_services(services, sizeof(services) / sizeof(services[0]),
	    "/fairplay/mach", "com.apple.fairplayd.xpc", "/fairplay/xpc");
}

static void
lskd_serve(void)
{
	static const char *const services[] = {
		"com.apple.lskdd",
	};
	serve_services(services, sizeof(services) / sizeof(services[0]),
	    "/fairplay/lskd-mach", "com.apple.lskdd.xpc", "/fairplay/lskd-xpc");
}

static kern_return_t
oneios_bootstrap_check_in(mach_port_t bp, const char *service_name, mach_port_t *server_port)
{
	kern_return_t kr = bootstrap_check_in(bp, service_name, server_port);
	if (kr == KERN_SUCCESS && service_name != NULL && server_port != NULL &&
	    MACH_PORT_VALID(*server_port)) {
		record_checked_port(service_name, *server_port);
	}
	return kr;
}

static void
maybe_enter_startup_fallback(const char *trigger, int status)
{
	if (!__atomic_load_n(&g_bridge_passthrough, __ATOMIC_ACQUIRE)) {
		return;
	}
	long ms = elapsed_ms_since_start();
	if (ms >= 15000L) {
		return;
	}
	if (__atomic_exchange_n(&g_fallback_entered, true, __ATOMIC_ACQ_REL)) {
		return;
	}
	/*
	 * Always take over. The 24C69 evidence: fairplayd.H2's on-demand instances return from main()
	 * in 0-22 ms (launchd: "Service only ran for 0 seconds. Pushing respawn out by 10 seconds"),
	 * so requests racing the exit are lost with no failure signal and AMS hangs forever on them
	 * (App Store, Music, AirPlay stuck at loading). The fast-fail KERN_FAILURE is what lets the
	 * Apple ID shim's dt:1 fallback recover. A clean exit is still logged with its status.
	 */
	say("oneios-fairplay-stub: real %s exited early via %s(%d) after %ld ms -- "
	    "entering sapd MIG/XPC bridge fallback\n",
	    g_is_lskd ? "lskdd" : "fairplayd", trigger, status, ms);
	if (g_is_lskd) {
		lskd_serve();
	} else {
		fairplay_serve();
	}
}

static void
oneios_atexit_fallback(void)
{
	maybe_enter_startup_fallback("atexit/main-return", 0);
}

__attribute__((destructor))
static void
oneios_fairplay_stub_fini(void)
{
	maybe_enter_startup_fallback("destructor", 0);
}

static void __attribute__((noreturn))
oneios_exit(int status)
{
	maybe_enter_startup_fallback("exit", status);
	exit(status);
}

static void __attribute__((noreturn))
oneios__exit(int status)
{
	maybe_enter_startup_fallback("_exit", status);
	_exit(status);
}

ONEIOS_INTERPOSE(oneios_bootstrap_check_in, bootstrap_check_in)
ONEIOS_INTERPOSE(oneios_exit, exit)
ONEIOS_INTERPOSE(oneios__exit, _exit)

// ---- The kernel relay (owner, 2026-12-10) -------------------------------------------------------------------
// The FairPlay bridge hands every call it does not implement in software to this process and returns what this
// process answers: "next" (selector 1) gives [u32 id][u32 selector][u32 len][bytes], "answer" (selector 2) takes
// [u32 id][u32 status][u32 len][bytes]. Nothing is invented in the kernel; what a request means and what answers
// it is decided here, where sapd's signer (127.0.0.1:8099), CoreADI and the rest of user space are at hand.
#define ONEIOS_FP_RELAY_TYPE 0x4f4e45u   // the type the kernel's relay user client is opened with ("ONE")
#define ONEIOS_FP_RELAY_MAX  552u         // the bridge's largest frame (kScopedMaxInput)
#define ONEIOS_FP_RELAY_HEAD 12u

static io_connect_t g_relay = IO_OBJECT_NULL;
static pthread_t g_relay_thread;

// Forward relayed FairPlayIOKit calls to sapd's Unicorn FairPlayIOKit runtime
// (`POST /fairplay/iokit`), falling back to kIOReturnNotReady when the runtime is not staged.
static void
oneios_fairplay_handle_request(uint32_t selector, const uint8_t *in, size_t len, uint8_t *out, uint32_t *outLen,
                               uint32_t *status)
{
	*outLen = 0;
	*status = kIOReturnNotReady;
	if (getenv("ONEIOS_FP_FORCE_FASTFAIL") != NULL || len > ONEIOS_FP_RELAY_MAX) {
		return;
	}
	uint8_t req_buf[16 + ONEIOS_FP_RELAY_MAX];
	uint32_t in_len = 0;
	uint32_t ind_len = (uint32_t)len;
	uint32_t out_cap = ONEIOS_FP_RELAY_MAX;
	memcpy(req_buf + 0, &selector, 4);
	memcpy(req_buf + 4, &in_len, 4);
	memcpy(req_buf + 8, &ind_len, 4);
	memcpy(req_buf + 12, &out_cap, 4);
	if (len > 0) {
		memcpy(req_buf + 16, in, len);
	}
	uint8_t *resp = NULL;
	size_t resp_len = 0;
	int http = fairplay_sapd_post("/fairplay/iokit", req_buf, 16 + len, &resp, &resp_len);
	if (http == 200 && resp && resp_len >= 12) {
		int32_t code = 0;
		uint32_t olen = 0, ilen = 0;
		memcpy(&code, resp + 0, 4);
		memcpy(&olen, resp + 4, 4);
		memcpy(&ilen, resp + 8, 4);
		if (12 + (size_t)olen + (size_t)ilen <= resp_len) {
			const uint8_t *payload = ilen > 0 ? (resp + 12 + olen) : (resp + 12);
			uint32_t plen = ilen > 0 ? ilen : olen;
			if (plen <= ONEIOS_FP_RELAY_MAX) {
				if (plen > 0) {
					memcpy(out, payload, plen);
				}
				*outLen = plen;
				*status = (uint32_t)code;
				free(resp);
				return;
			}
		}
	}
	free(resp);
	say("oneios-fairplay-relay: selector %u (%zu bytes, head %02x %02x %02x %02x): sapd iokit unavailable (http %d)\n",
	    selector, len, len > 0 ? in[0] : 0, len > 1 ? in[1] : 0, len > 2 ? in[2] : 0, len > 3 ? in[3] : 0, http);
}

static void *
oneios_fairplay_relay_loop(void *arg)
{
	(void)arg;
	uint8_t request[ONEIOS_FP_RELAY_HEAD + ONEIOS_FP_RELAY_MAX];
	uint8_t answer[ONEIOS_FP_RELAY_HEAD + ONEIOS_FP_RELAY_MAX];
	for (;;) {
		size_t outSize = sizeof request;
		kern_return_t kr = IOConnectCallStructMethod(g_relay, 1, NULL, 0, request, &outSize);
		if (kr == kIOReturnTimeout) {
			continue;                                  // nothing queued: the kernel's "next" waits a second
		}
		if (kr != KERN_SUCCESS) {
			break;
		}
		if (outSize < ONEIOS_FP_RELAY_HEAD) {
			continue;
		}
		uint32_t id = 0, selector = 0, len = 0;
		memcpy(&id, request, 4);
		memcpy(&selector, request + 4, 4);
		memcpy(&len, request + 8, 4);
		if (len > ONEIOS_FP_RELAY_MAX || ONEIOS_FP_RELAY_HEAD + (size_t)len > outSize) {
			continue;
		}
		uint32_t outLen = 0, status = kIOReturnNotReady;
		oneios_fairplay_handle_request(selector, request + ONEIOS_FP_RELAY_HEAD, len,
		                               answer + ONEIOS_FP_RELAY_HEAD, &outLen, &status);
		if (outLen > ONEIOS_FP_RELAY_MAX) {
			outLen = ONEIOS_FP_RELAY_MAX;
		}
		memcpy(answer, &id, 4);
		memcpy(answer + 4, &status, 4);
		memcpy(answer + 8, &outLen, 4);
		IOConnectCallStructMethod(g_relay, 2, answer, ONEIOS_FP_RELAY_HEAD + outLen, NULL, NULL);
	}
	return NULL;
}

static void
oneios_fairplay_relay_start(void)
{
	CFMutableDictionaryRef match = IOServiceMatching("FairPlayIOKit");
	if (match == NULL) {
		return;
	}
	io_service_t service = IOServiceGetMatchingService(kIOMainPortDefault, match);   // consumes `match`
	if (service == IO_OBJECT_NULL) {
		return;
	}
	kern_return_t kr = IOServiceOpen(service, mach_task_self(), ONEIOS_FP_RELAY_TYPE, &g_relay);
	IOObjectRelease(service);
	if (kr != KERN_SUCCESS) {
		g_relay = IO_OBJECT_NULL;
		return;
	}
	kr = IOConnectCallMethod(g_relay, 0, NULL, 0, NULL, 0, NULL, NULL, NULL, NULL);   // register
	if (kr != KERN_SUCCESS || pthread_create(&g_relay_thread, NULL, oneios_fairplay_relay_loop, NULL) != 0) {
		IOServiceClose(g_relay);
		g_relay = IO_OBJECT_NULL;
		return;
	}
	pthread_detach(g_relay_thread);
	say("oneios-fairplay-relay: registered with the kernel bridge; every call it does not implement comes here\n");
}

__attribute__((constructor))
static void
oneios_fairplay_stub_init(void)
{
	const char *name = getprogname();

	if (name == NULL) {
		return;
	}
	if (strcmp(name, "lskdP7d") == 0 || strcmp(name, "lskdd") == 0) {
		g_is_lskd = true;
		(void)clock_gettime(CLOCK_MONOTONIC, &g_start_ts);
		if (getenv("ONEIOS_FP_WATCH_ONLY") != NULL) {
			say("oneios-fairplay-stub: opt-out (ONEIOS_FP_WATCH_ONLY); letting %s run unmodified\n", name);
			return;
		}
		if (getenv("ONEIOS_FP_FORCE_STUB") != NULL) {
			say("oneios-fairplay-stub: ONEIOS_FP_FORCE_STUB set in %s; entering lskdd serve loop\n", name);
			lskd_serve();
			return;
		}
		__atomic_store_n(&g_bridge_passthrough, true, __ATOMIC_RELEASE);
		int rc = atexit(oneios_atexit_fallback);
		say("oneios-fairplay-stub: armed lskdP7d/lskdd 15 s exit fallback in %s (atexit=%d + destructor + interpose)\n",
		    name, rc);
		return;
	}
	if (strncmp(name, "fairplayd", 9) != 0) {
		return;
	}
	(void)clock_gettime(CLOCK_MONOTONIC, &g_start_ts);
	if (getenv("ONEIOS_FP_WATCH_ONLY") != NULL) {
		say("oneios-fairplay-stub: opt-out (ONEIOS_FP_WATCH_ONLY); letting %s run unmodified\n", name);
		return;
	}
	if (getenv("ONEIOS_FP_FORCE_STUB") != NULL) {
		say("oneios-fairplay-stub: ONEIOS_FP_FORCE_STUB set in %s; entering fast-fail MIG serve loop\n", name);
		fairplay_serve();
		return;
	}
	bool has_main = false, has_avp = false;
	rw_fp_hw_probe_t probe = kernel_fairplay_driver_probe(&has_main, &has_avp);
	if (probe == RW_FP_HW_PROBE_PRESENT) {
		__atomic_store_n(&g_bridge_passthrough, true, __ATOMIC_RELEASE);
		int rc = atexit(oneios_atexit_fallback);
		say("oneios-fairplay-stub: kernel bridge present (%s%s%s) -- letting real %s run natively "
		    "(15 s startup exit fallback armed: atexit=%d + destructor + interpose)\n",
		    has_main ? "com_apple_driver_FairPlayIOKit" : "",
		    (has_main && has_avp) ? " + " : "",
		    has_avp ? "AvpFairPlayDriver" : "",
		    name, rc);
		oneios_fairplay_relay_start();
		return;
	}
	if (probe == RW_FP_HW_PROBE_INDETERMINATE) {
		/*
		 * IOKit registry was not reachable this early (IOResources match unavailable). Do NOT
		 * commit to the fast-fail loop -- that permanently rejects FairPlay even if the bridge
		 * is still coming up. Let real fairplayd run with the 15 s startup-exit fallback armed,
		 * so AMS neither hangs (fallback catches an early exit) nor is rejected on a transient
		 * probe miss. The relay is not opened (no reachable FairPlayIOKit to attach to yet).
		 */
		__atomic_store_n(&g_bridge_passthrough, true, __ATOMIC_RELEASE);
		int rc = atexit(oneios_atexit_fallback);
		say("oneios-fairplay-stub: IOKit registry unreachable at startup -- letting real %s run with "
		    "the 15 s exit fallback armed (atexit=%d + destructor + interpose) instead of fast-failing\n",
		    name, rc);
		return;
	}
	say("oneios-fairplay-stub: IOKit reachable but neither com_apple_driver_FairPlayIOKit nor "
	    "AvpFairPlayDriver present -- entering fast-fail MIG serve loop in %s\n", name);
	fairplay_serve();
}
