/* The `monitor` scene of rinch's mem-probe (examples/mem-probe/src/monitor.rs),
 * for the GTK and Qt copies: the same 20 graphs, the same 300-point rings,
 * the same values and labels, the same one step a second, and the same
 * driver (settle 3 s, then a `series` line every 15 steps, stop after 900).
 *
 * The external sampler (measure.py) reads the `series` lines on stdout and
 * samples the process at points 0 (start), 300 (filled) and 900 (end). */
#ifndef MEM_PROBE_COMPARE_SCENE_H
#define MEM_PROBE_COMPARE_SCENE_H

#include <math.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define SCENE_HISTORY 300
#define SCENE_GRAPHS 20
#define SCENE_STEPS (3 * SCENE_HISTORY)
#define SCENE_TOP 100.0f
#define SCENE_SERIES_EVERY 15
#define SCENE_SETTLE_MS 3000
#define SCENE_WIDTH 1280
#define SCENE_HEIGHT 800

static const char *const SCENE_COLOURS[5] = {"#2f6fdf", "#d9480f", "#2b8a3e", "#ae3ec9", "#e8590c"};
static const char *const SCENE_NAMES[5] = {"CPU", "Memory", "Network", "Disk", "GPU"};

/* Each graph's history, oldest first, as a ring. */
typedef struct {
    float v[SCENE_HISTORY];
    int head; /* index of the oldest point */
    int len;
} SceneRing;

typedef struct {
    SceneRing rings[SCENE_GRAPHS];
    uint64_t tick;  /* steps taken: what the labels read */
    unsigned period;
    unsigned settle; /* ticks before the first step */
    unsigned long t; /* timer ticks so far */
    const char *renderer;
} Scene;

/* Graph g's value at step i: monitor.rs's `value`, bit for bit in the hash. */
static inline float scene_value(size_t g, size_t i) {
    uint64_t h = (((uint64_t)g + 1) * 0x9E3779B97F4A7C15ULL) ^ (uint64_t)i;
    h ^= h >> 33;
    h *= 0xFF51AFD7ED558CCDULL;
    h ^= h >> 33;
    float noise = (float)(h % 1000) / 1000.0f;
    float wave = sinf(((float)i / (20.0f + (float)g * 3.0f)) + (float)g);
    float v = 50.0f + 30.0f * wave + 18.0f * (noise - 0.5f);
    return v < 0.0f ? 0.0f : (v > SCENE_TOP ? SCENE_TOP : v);
}

/* Point k (oldest first) of graph g. */
static inline float scene_point(const Scene *s, int g, int k) {
    const SceneRing *r = &s->rings[g];
    return r->v[(r->head + k) % SCENE_HISTORY];
}

/* The x of history slot k of len, in the graph's 0..299 viewBox: the newest
 * point is at the right edge. */
static inline int scene_x(int k, int len) { return SCENE_HISTORY - len + k; }

static inline void scene_step(Scene *s, size_t i) {
    for (int g = 0; g < SCENE_GRAPHS; g++) {
        SceneRing *r = &s->rings[g];
        float v = scene_value((size_t)g, i);
        if (r->len == SCENE_HISTORY) {
            r->v[r->head] = v;
            r->head = (r->head + 1) % SCENE_HISTORY;
        } else {
            r->v[(r->head + r->len) % SCENE_HISTORY] = v;
            r->len++;
        }
    }
    s->tick = (uint64_t)i + 1;
}

static inline float scene_total(const Scene *s) {
    float t = 0.0f;
    for (int g = 0; g < SCENE_GRAPHS; g++)
        if (s->rings[g].len) t += scene_point(s, g, s->rings[g].len - 1);
    return t;
}

/* The labels, as monitor.rs formats them. */
static inline void scene_title(char *buf, size_t n, int g) {
    snprintf(buf, n, "%s %d", SCENE_NAMES[g % 5], g / 5);
}
static inline void scene_reading(const Scene *s, char *buf, size_t n, int g) {
    const SceneRing *r = &s->rings[g];
    if (r->len)
        snprintf(buf, n, "%.1f %%", (double)scene_point(s, g, r->len - 1));
    else
        snprintf(buf, n, "\xe2\x80\x93"); /* – */
}
static inline void scene_clock(const Scene *s, char *buf, size_t n) {
    uint64_t t = s->tick;
    snprintf(buf, n, "up %02llu:%02llu:%02llu", (unsigned long long)(t / 3600),
             (unsigned long long)((t / 60) % 60), (unsigned long long)(t % 60));
}
static inline void scene_load(const Scene *s, char *buf, size_t n) {
    snprintf(buf, n, "load %.2f", (double)(scene_total(s) / 400.0f));
}
static inline void scene_processes(const Scene *s, char *buf, size_t n) {
    snprintf(buf, n, "%llu processes", (unsigned long long)(300 + (s->tick * 7) % 41));
}
static inline void scene_in_use(const Scene *s, char *buf, size_t n) {
    snprintf(buf, n, "%.1f GiB in use", (double)(8.0f + scene_total(s) / 250.0f));
}

/* `--period MS` (1000 by default: one step a second; 20 is the fast mode). */
static inline void scene_init(Scene *s, int argc, char **argv, const char *renderer) {
    memset(s, 0, sizeof *s);
    s->period = 1000;
    for (int a = 1; a + 1 < argc; a++)
        if (!strcmp(argv[a], "--period")) s->period = (unsigned)atoi(argv[a + 1]);
    if (s->period == 0) s->period = 1;
    s->settle = SCENE_SETTLE_MS / s->period;
    if (s->settle < 8) s->settle = 8;
    s->renderer = renderer;
}

/* The value after `flag`, or NULL. */
static inline const char *scene_arg(int argc, char **argv, const char *flag) {
    for (int a = 1; a + 1 < argc; a++)
        if (!strcmp(argv[a], flag)) return argv[a + 1];
    return NULL;
}

static inline int scene_has_flag(int argc, char **argv, const char *flag) {
    for (int a = 1; a < argc; a++)
        if (!strcmp(argv[a], flag)) return 1;
    return 0;
}

/* One timer tick, monitor_probe.rs's `drive`: returns 1 when a step was
 * taken (the caller then updates the window), 0 otherwise. Prints a
 * `series` line every SCENE_SERIES_EVERY steps and at the last; after the
 * last step the scene stays as it is until the sampler ends the process. */
static inline int scene_tick(Scene *s) {
    unsigned long t = s->t++;
    if (t < s->settle) return 0;
    unsigned long i = t - s->settle;
    if (i > SCENE_STEPS) return 0;
    if (i % SCENE_SERIES_EVERY == 0 || i == SCENE_STEPS) {
        printf("{\"scene\":\"monitor\",\"renderer\":\"%s\",\"step\":\"series\",\"points\":%lu}\n",
               s->renderer, i);
        fflush(stdout);
    }
    if (i < SCENE_STEPS) {
        scene_step(s, i);
        return 1;
    }
    return 0;
}

#endif
