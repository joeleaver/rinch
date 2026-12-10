/*
 * bo_trace: logs every amdgpu buffer object this process creates and frees,
 * with the call stack that created it, so VRAM and GTT can be attributed
 * past what wgpu's allocator report sees (swap images, the driver's own
 * buffers: descriptor pools, shader code, command streams).
 *
 *   cc -O2 -shared -fPIC -o bo_trace.so bo_trace.c -ldl
 *   BO_TRACE=/tmp/bo.log LD_PRELOAD=$PWD/bo_trace.so mem-probe --scene monitor
 *   python3 -I bo-report.py /tmp/bo.log target/release/mem-probe
 *
 * Each line of the log is one event:
 *   C <fd> <handle> <bytes> <domains> <flags> <frame>... (a GEM_CREATE)
 *   F <fd> <handle>                                     (a GEM_CLOSE)
 *   # mark <name>                                       (written by the probe)
 * A frame is `<object>+0x<offset>`, for addr2line on that object.
 *
 * Linux, amdgpu only. It only reads the ioctls' arguments; the calls are
 * passed through unchanged.
 */
#define _GNU_SOURCE
#include <dlfcn.h>
#include <execinfo.h>
#include <fcntl.h>
#include <pthread.h>
#include <stdarg.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ioctl.h>
#include <unistd.h>

/* DRM_IOWR(DRM_COMMAND_BASE + DRM_AMDGPU_GEM_CREATE, union drm_amdgpu_gem_create) */
#define BO_GEM_CREATE 0xC0206440UL
/* DRM_IOW(0x09, struct drm_gem_close) */
#define BO_GEM_CLOSE 0x40086409UL

struct gem_create {
	uint64_t bo_size;
	uint64_t alignment;
	uint64_t domains;
	uint64_t domain_flags;
};

static int (*real_ioctl)(int, unsigned long, ...);
static int log_fd = -1;
static pthread_mutex_t lock = PTHREAD_MUTEX_INITIALIZER;
static __thread int busy;

static void init(void)
{
	if (!real_ioctl)
		real_ioctl = (int (*)(int, unsigned long, ...))dlsym(RTLD_NEXT, "ioctl");
	if (log_fd < 0) {
		const char *path = getenv("BO_TRACE");
		if (path)
			log_fd = open(path, O_WRONLY | O_CREAT | O_APPEND | O_CLOEXEC, 0644);
	}
}

static void put(char *buf, size_t *n, size_t cap, const char *fmt, ...)
{
	va_list ap;
	va_start(ap, fmt);
	int w = vsnprintf(buf + *n, cap - *n, fmt, ap);
	va_end(ap);
	if (w > 0)
		*n = (*n + (size_t)w < cap) ? *n + (size_t)w : cap - 1;
}

int ioctl(int fd, unsigned long req, ...)
{
	va_list ap;
	va_start(ap, req);
	void *arg = va_arg(ap, void *);
	va_end(ap);
	init();
	/* The kernel writes the new handle over the request: keep it first. */
	struct gem_create in = {0};
	if (req == BO_GEM_CREATE && arg)
		memcpy(&in, arg, sizeof in);
	/* A close is logged before it happens: once it has, another thread may
	 * be given the same handle, and its create must come after this line. */
	if (req == BO_GEM_CLOSE && arg && log_fd >= 0 && !busy) {
		char line[64];
		int len = snprintf(line, sizeof line, "F %d %u\n", fd, *(const uint32_t *)arg);
		pthread_mutex_lock(&lock);
		(void)!write(log_fd, line, (size_t)len);
		pthread_mutex_unlock(&lock);
	}
	int ret = real_ioctl(fd, req, arg);
	if (log_fd < 0 || ret != 0 || busy)
		return ret;
	if (req == BO_GEM_CREATE) {
		busy = 1;
		uint64_t size = in.bo_size, domains = in.domains, flags = in.domain_flags;
		uint32_t handle = *(const uint32_t *)arg; /* out.handle */
		void *frames[28];
		int depth = backtrace(frames, 28);
		char line[4096];
		size_t n = 0;
		put(line, &n, sizeof line, "C %d %u %llu %llu %llu", fd, handle,
		    (unsigned long long)size, (unsigned long long)domains,
		    (unsigned long long)flags);
		for (int i = 1; i < depth; i++) {
			Dl_info info;
			if (dladdr(frames[i], &info) && info.dli_fname) {
				const char *name = strrchr(info.dli_fname, '/');
				name = name ? name + 1 : info.dli_fname;
				put(line, &n, sizeof line, " %s+0x%lx", name,
				    (unsigned long)((char *)frames[i] - (char *)info.dli_fbase));
			} else {
				put(line, &n, sizeof line, " ?+%p", frames[i]);
			}
		}
		put(line, &n, sizeof line, "\n");
		pthread_mutex_lock(&lock);
		(void)!write(log_fd, line, n);
		pthread_mutex_unlock(&lock);
		busy = 0;
	}
	return ret;
}
