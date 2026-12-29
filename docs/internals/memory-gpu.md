# GPU renderer memory (2026-12-10)

Read this page when your task touches: what the GPU renderer costs in resident
memory, VRAM or GTT, the `monitor` scene of the memory probe, attributing VRAM
to who made it (`bo-trace`), Vello's buffers and compute passes, or the
threads that compile Vello's shaders, or how rinch compares with the same
window in GTK 4 and Qt 6 ("Against GTK and Qt"). The probe itself and the CPU-side
findings are on `memory.md`.

## Why

An app that stays open all day pays the GPU renderer for as long as it runs:
a system monitor on rinch measured 92 MB of VRAM, against `vkcube` 4.6 MB and a
GTK4 Vulkan window 8.3 MB (#2466), and 108 MB resident at start against 39 MB
on the software renderer. The panel, the launcher and the notifications are the
same kind of process.

## Measuring: `mem-probe --scene monitor`

The scene is a system monitor's window: 1280x800, opaque, a header of labels
and 20 cards, each an inline SVG graph fed one point a step from a ring of 300
(it fills, then scrolls). Even graphs are a filled band and a line (`<path d>`,
`vector-effect: non-scaling-stroke`), odd ones a `<polyline points>`; every
card has a reading label. `points`/`d` and the labels are reactive closures.
900 steps; one a second by default, `--period 20` fills the history in seconds.

It prints a `series` line every 15 steps and a `detail` line at four points:
`start` (after settling, before the first step), `filled` (the ring full),
`end` and `trimmed` (after `malloc_trim`). A `detail` shares the sample of the
`series` line at its step, so its `hwm_kb` covers the 15 steps before it, as
the series line's does (`trimmed` covers the trim). Beside the usual sample:

- `vram_kb`, `gtt_kb`, `drm`: the process's DRM fdinfo, one entry per client
  (`gpu_mem.rs`), which says which device it opened. `vram_kb` and `gtt_kb`
  are `null` where no client reports them (the software renderer, a driver
  without those keys), as `wgpu_allocated_kb` is without a device. Only
  memory keys are read as sizes: `drm-engine-*` and `drm-cycles-*` (xe,
  i915) are time and cycles.
- `wgpu_allocated_kb`, `wgpu_reserved_kb`, `wgpu_blocks`, `labels`:
  `Device::generate_allocator_report`, by resource label.
- `maps`: `/proc/self/smaps` by class (`maps.rs`): `heap`, glibc `arena`s,
  `stack`, other `anon`, `dri`, `shmem`, `file`, `reserved` (anonymous `---p`
  address space: guard pages, arenas' unused tails), `special` (`[vdso]`,
  `[vvar]`, named anonymous mappings), and the resident files by name, each
  with RSS, PSS, private dirty and swap. The classes sum to the process's
  RSS. An arena is a 64 MiB reservation on a 64 MiB boundary; when the
  kernel merges its read-write part with an anonymous mapping below it, the
  part from the boundary up is the arena (its pages counted with `mincore`)
  and the rest `anon`, once glibc's `heap_info` at the boundary (read
  through `/proc/self/mem`) says the heap is read-write to the mapping's end:
  any large `---p` reservation above a boundary has the same layout.
- `malloc`: each glibc arena from `malloc_info` (`MEM_PROBE_MALLOC_XML=PATH`
  keeps the XML). `secondary_mapped_kb` is what glibc says the secondary
  arenas map read-write, which is what the `arena` class should measure
  (`maps.rs`'s test checks the two agree).

```text
RINCH_RENDERER=gpu RINCH_GPU_PREFERENCE=high-performance \
    MESA_SHADER_CACHE_DIR=$HOME/.cache/mem-probe-mesa \
    scripts/isolated-session.sh --kwin --width 1920 --height 1080 -- \
    target/release/mem-probe --scene monitor --period 20 > gpu.jsonl
```

**Name the GPU.** The numbers on this page are the discrete RX 9070 XT's.
Since #3364 rinch uses the GPU Mesa's device-select layer lists first, and
under the headless KWin that is the Ryzen's iGPU on that machine (measured
2026-12-14; in the desktop session it is the 9070 XT, which drives the
display). `RINCH_GPU_PREFERENCE=high-performance` keeps a run on the
discrete GPU (`run.sh` sets it unless the variable is already set). Check the
`adapter=` line in the log.

**Warm the driver's shader cache first.** `isolated-session.sh` gives each
run a fresh `XDG_CACHE_HOME`, and Mesa keeps its shader cache there, so
without `MESA_SHADER_CACHE_DIR` every run compiles every shader cold: the
start a user meets once after each Mesa update, not the one they meet every
day. A cold start keeps 12–16 MB of glibc arenas and about 12 MB more
anonymous memory (see the arenas below, #3289). Run the command once to fill
the directory, then measure; a `Renderer::new` under 20 ms says the cache was
warm.

**Who made each buffer object** (`examples/mem-probe/bo-trace/`): `bo_trace.so`
is an `LD_PRELOAD` shim over `ioctl` that logs every amdgpu `GEM_CREATE` (size,
domains, the call stack) and `GEM_CLOSE`; the probe writes its points into the
log when `BO_TRACE` names it. `bo-report.py LOG BINARY` lists the objects live
at each point by domain, grouped by the first wgpu frames under the driver.
That reaches what wgpu's report cannot: swap images, the driver's command
streams, descriptor pools and shader code.

**Load.** The machine is never idle. RSS, PSS by mapping, fdinfo and the
allocator report are counts of what is held, not timings, and do not move with
load. What load can move is when a file page is reclaimed or an anonymous one
swapped (the machine had 15 GiB in swap during these runs), so file-backed RSS
is reported apart, as reclaimable. Fast-mode runs (`--period 20`) are three or
more per configuration; the spread is given.

## What it measured (RX 9070 XT, RADV, Mesa 26.2.4, develop `9ee4369d0`, release)

Fast mode, headless KWin, three GPU runs and one software run; MB are MiB.
**These GPU runs had a cold shader cache** (the trap above). With a warm one
the start (4 threads) measured RSS 111–117, anonymous 20.7–20.8, arenas 3.2–3.3 resident,
glibc free 1.9–2.0 (develop `18e05f623`, three runs; the arenas below).

| | software start | GPU start | GPU settled |
|---|---|---|---|
| RSS | 42.0 | 116–134 | 105–137 |
| file-backed | 29.0 | 85–99 | 85–99 |
| anonymous | 12.9 | 31–35 | 24–40 |
| glibc arenas (14 on GPU, 4 software), resident | 0.6 | 12.3–16.0 | the same |
| glibc free (`malloc_info`) | 1.0 | 36–39 | 36–39 |
| VRAM (fdinfo) | | 60–62 | 89–92 |
| GTT | | 17–18 | 17–18 |
| wgpu allocated / reserved | | 22 / 32 | 30 / 48 |

### (a) What the GPU start's RSS is

Against the software renderer, the GPU start adds about 86 MB of RSS with a
cold driver cache, and about 70 MB with a warm one (the arenas below are most of
the difference):

- **File-backed, about 65 MB, reclaimable and shared.** `libLLVM.so.22.1`
  41 MB resident (PSS 10–22 MB, as other Mesa users map it too), linked by
  `libvulkan_radeon.so` itself (`ldd`: RADV needs it to load at all, whatever
  compiler it uses), so `VK_LOADER_DRIVERS_SELECT='*radeon*'` leaves it at
  42.4 MB; `libvulkan_radeon.so` 11 MB; the rest of the probe's binary the GPU
  path touches (wgpu, naga, Vello) about 10 MB; the other ICDs the Vulkan loader
  opens on `vkCreateInstance` (lavapipe 1.9–2.4 MB, asahi 1.8 MB). Of it only
  private dirty pages (2.2 MB of LLVM's relocations, 0.4 MB of each ICD's) are
  the process's own.
- **glibc arenas: 12–16 MB with a cold driver cache, 3 MB with a warm one.**
  The four threads compiling Vello's shaders each get an arena; what their
  compilers free stays in each arena's top chunk, which `malloc_trim` cannot
  give back on an arena other than the main one (it returned 1.2 MB), and
  glibc's dynamic trim threshold, raised by the compiler's large frees, keeps
  `free` from shrinking it. By thread count and cache, three runs each
  (develop `18e05f623`; the time printed around `gpu_init::new_renderer`):

  | cache | init threads | arenas resident | anonymous RSS | RSS at start | `Renderer::new` |
  |---|---|---|---|---|---|
  | warm | 1 | 0.6 MB | 19.9–20.3 MB | 110–117 MB | 5–19 ms |
  | warm | 4 (the default) | 3.2–3.3 MB | 20.7–20.8 MB | 111–117 MB | 3–7 ms |
  | cold | 1 | 1.7–2.2 MB | 23.3–23.9 MB | 120–128 MB | 132–219 ms |
  | cold | 4 (the default) | 13.9–15.4 MB | 31.9–33.4 MB | 135–137 MB | 73–98 ms |

  **Where the time goes** (#3289; `perf` on the compile threads of a bare
  `Renderer::new`, the same shaders and device): cold, the driver (RADV's ACO
  compiler) takes about 180 ms of CPU and naga's work in wgpu (decoding the
  build-time IR, validating, writing SPIR-V) 5 ms; warm, naga's 5 ms is about
  half of it, the kernel 5 ms and the driver under 1 ms. So
  translating the shaders to SPIR-V at build time cannot buy the time back:
  there is at most 5 ms of CPU to save, spread over the threads. A
  `wgpu::PipelineCache` kept on disk (129 KB) makes a start warm with Mesa's
  cache disabled (3–7 ms), but it is the same cache as Mesa's: both are keyed
  on the driver's build, so a Mesa update empties both, and that update is the
  one cold start a user meets.

  So the arenas are the price of a fast cold start only. On a warm cache, the
  start a user meets every day, four threads cost about 0.7 MB of anonymous
  memory over one and save a few milliseconds; on a cold one they cost about
  9 MB and save 60–120 ms. The default is #3289's question.
- **The rest, about 5 MB of anonymous memory**: the main heap grows 4.4 MB
  (driver state, wgpu's tracking), stacks and the driver's mappings.

Rinch could avoid the cold start's arenas (#3289) and, at most, the two ICDs it does not use
(about 4 MB of shared file pages, by filtering the loader's drivers, which
would also hide adapters an app may want). LLVM comes with RADV. What was done
about the file pages, and what was written off, is the next section.

### (a2) The start's pages, released (#3295, 2026-12-10)

Measured on `mem-probe --scene monitor --period 20`, develop `18e05f623` plus
#3295, one binary with `RINCH_RELEASE_STARTUP_PAGES=0` or on, three runs each,
MB of RSS:

| | GPU start | GPU after 300 steps | software start | software after 300 steps |
|---|---|---|---|---|
| kept (`=0`) | 136.7–137.1 | 140.7–145.7 | 49.0–49.1 | 57.4–57.8 |
| released | 44.9–47.2 | 61.5–64.0 | 23.7–23.9 | 41.5–41.9 |
| file-backed, kept → released | 111 → 20 | 111 → 34 | 39.5 → 14.2 | 39.5 → 23.1 |
| file PSS, kept → released | 38.7 → 13.9 | 38.7 → 24.0 | 24.8 → 9.0 | 24.9 → 17.0 |

**What it is.** Two seconds after the first presented frame (later if the
font warm-up still runs), `crates/rinch/src/startup_pages.rs` walks every
loaded object (`dl_iterate_phdr`) and runs `madvise(MADV_DONTNEED)` on each
`PT_LOAD` segment without `PF_W`, less any mapping `/proc/self/smaps` shows
with a private copy of a page, resident or swapped out (text relocations,
breakpoints). It holds each object and checks its load address first. Under a
tracer or without `/proc` it does nothing, and it runs on glibc only. It advises 302 MB of address space on the GPU path and 93 MB on the
software path, and takes 7.6–10.1 ms on the UI thread on GPU (4.3 ms on
software), once. The pages stay in the page cache. What the app still runs
comes back on a minor fault: the probe's binary re-faults 8.4 → 18 MB, RADV
0.8 → 3.2 MB and LLVM nothing. That costs no measurable frame time (three
runs each, `RINCH_PERF`, style + layout + paint + present): the first frame
after the release took 0.2–4.5 ms released against 3.6–5.0 ms kept, and frames
4–40 averaged 2.3–3.5 ms against 3.5–3.9 ms. It is on by default, and an app turns it off with
`App::release_startup_pages(false)` or `RINCH_RELEASE_STARTUP_PAGES=0`.

**Alternatives measured (a small Vulkan program building the same wgpu
stack; RSS of the driver objects):**

- `MADV_COLD`: no change. It only ages the pages in the LRU.
- `MADV_PAGEOUT`: only the private dirty pages go, to swap (relro, 3.5 MB).
  Shared file pages are skipped, since other processes map them.
- `MADV_DONTNEED` on the never-written segments: 51.5 → 3.5 MB of driver
  RSS, PSS 18.8 → 10.2 MB. A second renderer stack built afterwards takes
  30–32 ms, against 30–37 ms with nothing advised, and faults back 9 MB.

**The ICDs the loader probes (item 1, written off).** `vkCreateInstance`
loads every ICD manifest on the system. Here that is nine, and lavapipe and
asahi stay mapped. Selecting only the one in use (`VK_LOADER_DRIVERS_SELECT=
'*radeon*'`, three runs) saved 4.9 MB of file pages, 1 MB of anonymous memory
(the C heap) and 1.06 MB of private dirty pages, and cut instance plus
adapter creation from 19–33 ms to 10–17 ms. With the pages released, the
file pages' share is gone already (lavapipe and asahi are no longer
resident), so what is left to gain is about 2 MB and 10 ms. Getting it means
setting the loader's environment variable in the process, which glibc does
not make safe against a concurrent `getenv`. That is sound only before the
first thread starts (mem-probe has 1 thread at `try_run`, ui-zoo-desktop
already 6). It also means guessing which ICD the adapter will come from
(an NVIDIA hybrid laptop, an app's own adapter, `external_gpu`). The loader's
`VK_LUNARG_direct_driver_loading` in exclusive mode is worse: every ICD the
loader preloads for `vkEnumerateInstanceExtensionProperties` (all nine) stays
mapped, 78 MB RSS against 70.7 MB. Not worth an API and an
environment-variable race for 2 MB.

**The binary's startup-only pages (item 2, written off).** Released with
everything else above (the probe's binary 17–28 MB → 8.4 MB at start). What
comes back is what the app runs: sampled in the steady state (`perf`), the
functions it ran total 3.5 MB of code spread over 215 64 KB fault-around
windows (13.4 MB), which matches the 14 MB the binary re-faults. Ordering hot
code together (lld's `--symbol-ordering-file` from a profile) could save
about 9 MB of that. It can only be done in each app's own link step, from
that app's own profile, so it is left to an app that wants it.

**The GPU path's heap (item 4).** The `[heap]` mapping is 8.8 MB on GPU and
4.4 MB on software. dhat at the run's end found 6.2 MB of live Rust heap on
GPU and 7.5 MB on software (the software one includes its pixmaps). Of the
GPU side, naga holds 1.94 MB: wgpu-core keeps each shader module's naga IR
for as long as a pipeline uses the module, and Vello keeps its pipelines
(0.94 MB through `WgpuEngine::create_compute_pipeline`, 0.57 MB through
`create_shader_module`). Vello's encoding holds 0.23 MB and wgpu-core/hal
0.2 MB. The C side (`mallinfo2` used less Rust's live heap) is about 5.0 MB on
GPU and 1.1 MB on software: the Vulkan loader and RADV. Selecting only RADV
(above) takes 1 MB of that back. Dropping the naga IR once the pipelines are
built is a change in wgpu-core, through a fork, not in rinch.

### (b) What VRAM is, and why it grows from 60 to 89 MB

At the end of a run, the buffer objects traced at the ioctl (91.9 MiB in the 437
VRAM objects, of 442 in all; VRAM with GTT fallback):

| who | at start | settled |
|---|---|---|
| wgpu's memory blocks for buffers (8 MiB each at the time, #2473) | 20.5 MiB | 36.9 MiB |
| wgpu's block for textures: the render texture (4.4 MiB) and Vello's image atlas (4.1 MiB) | 8 MiB | 8 MiB |
| swap chain images (6 objects) | 13.7 MiB | 13.7 MiB |
| RADV's own buffers made at the first `Queue::submit` (rings, scratch) | 11.0 MiB | 11.0 MiB |
| RADV command streams (`begin_encoding`) | 8.3 MiB, 136 objects | 21.8 MiB, 405 objects |
| compute pipelines, descriptor pools | 0.3 MiB | 0.3 MiB |

Two things grow:

- **Vello's working buffers grow to the scene's high-water mark and stay.**
  As the graphs fill, `segments_buf` goes 2 → 6 MiB, `lines_buf` 0.75 → 3,
  `seg_counts_buf` 0.75 → 2; wgpu reserves 32 → 48 MiB of blocks for 22 → 30
  MiB allocated. That is what the scene needs; Vello keeps the largest size it
  has needed (before #3300, which now learns and shrinks them), which is right for a scene that stays as large. Superseded size
  classes of the other buffers (4 `scene`, 5 `tagmonoid_buf`) hold under 1 MiB.
- **RADV keeps a command stream for every Vulkan command buffer ever
  recorded.** Vello opened a compute pass per dispatch, wgpu-core records each
  pass into two command buffers (the pass and its barriers), so a frame's ~15
  dispatches were ~30 command buffers per encoder, and every encoder alive at
  once had its own (#2688). The fix is one compute pass for consecutive
  dispatches (joeleaver/vello-fork#18), measured with it patched in: 3 passes
  a frame, 111 command-stream objects (6.7 MiB) where there were 405
  (21.8 MiB).

| | before (3 runs) | one pass (2 runs) |
|---|---|---|
| VRAM at start | 60 MiB | 57 MiB |
| VRAM settled | 89 MiB | 75–76 MiB |
| buffer objects at the end | 442 | 148 |

**What is left after #18, item by item** (2026-12-10; `monitor` at 1280x800,
`--period 20`, 3 runs each, bo-trace and the allocator's block report). At
75.3–75.5 MiB settled, the VRAM was wgpu's buffer blocks (36.9 MiB, 5
objects), the swap chain (13.7 MiB, 6 objects), RADV's first-submit buffers
(11.0 MiB), the texture block (8 MiB) and command streams (6.7 MiB).

- **Swap chain: no cut possible.** There are 3 images, not 6: each is 4.4 MiB
  in VRAM (4480 KiB with DCC metadata), and the other objects are their
  metadata. Mesa's Wayland WSI asks at least 3 images for FIFO with the
  `fifo-v1` protocol (4 without it, or for MAILBOX), and wgpu asks
  `desired_maximum_frame_latency + 1`, clamped to that minimum, so rinch's
  latency of 2 is already the fewest. vkcube uses 3 too. The GTT copies
  (3 × 3.9 MiB) are the headless compositor's linear copies.
- **RADV's 11 MiB at the first submit is `ge_rings`** (11010048 bytes), the
  attribute/position/primitive ring that RADV gives every graphics (GENERAL)
  queue on GFX11 and later, unconditionally (`radv_queue.c`). Nothing in
  rinch's device setup causes it: vkcube gets the same object (it reads
  15.1 MiB of VRAM here, so #2466's 4.6 MB vkcube was another GPU). Avoiding it
  would take a compute-only queue, which wgpu cannot select and which could
  not present (#3298).
- **Allocator blocks: 8 → 4 MiB.** The blocks held 3.5 MiB free beside the
  atlas, and small superseded pool buffers kept otherwise empty blocks open.
  4 MiB alone: −1.5 MiB settled. gpu-allocator keeps the last block of each
  memory type, so two empty 4 MiB host blocks stay (one in ReBAR VRAM, one in
  GTT); 4 MiB is its smallest block (#3299). They cannot be freed from rinch:
  gpu-allocator 0.28's `MemoryType::free` destroys an empty block only when it
  is dedicated or not the last general block, with no setting and no trim
  call, and wgpu-hal 30's Vulkan device always allocates through it
  (`AllocationScheme::GpuAllocatorManaged`) and exposes neither. Changing that
  takes a `[patch]` of gpu-allocator or a wgpu fork again, which the
  dependency policy (`dependencies.md`) rules out for 8 MiB.
- **Image atlas: first size 1024 → 256** (joeleaver/vello-fork#19). rinch
  draws glyphs as alpha masks in it, so it is in use (63 KiB in this scene),
  and it grows by doubling within the resolve when a scene needs more. Alone it
  frees 4 MiB of allocation but no block; with 4 MiB blocks it frees both.
- **Vello's working buffers are learned per renderer** (#3300,
  joeleaver/vello-fork#20). `BumpSizes::initial`'s rules were 3–14× this
  scene's need (ptcl 8 MiB for 1 MiB used). Now each renderer keeps a
  `BumpPolicy`:
  - The rules are the first size, and the ceiling unless a frame needed more.
  - After 120 fitted frames, a frame gets twice the high-water need per rule
    unit (path tags, target tiles). That is never less than the most any
    recorded calibration frame needed per unit, so a calm app that opens a
    page of dense curves still fits its first frame. It is never more than
    the rule, except where a frame itself needed more (see
    `app-and-windows.md`, "Bump buffers", item 5).
  - Every 120 frames, a size shrinks to the most that window asked for, where
    that is under ¾ of it.
  - An overflow goes back to the rules (or what the failed stage asked +25%),
    and its redraw fits, as before.
  - The engine's pool now frees a buffer's other sizes, so a shrink returns
    memory.

  Bump buffers, KiB, before → after:
  - ptcl 8193 → 2049
  - segments 6145 → 3073
  - lines 3073 → 2049
  - tiles 2049 → 1025
  - seg_counts 2049 → 769

  Tighter fixed rule constants, tried first, got the scene to 59.5–65.0 MiB alone and 55.7–55.9 MiB with the two pool fixes, lower than learned sizes settle, but with no margin for a denser scene than the calibration's.
  But the calibration scenes need the rules' margins, which is why each
  renderer learns its own. Releasing pooled buffers idle for 64 recordings
  measured no change (the superseded classes are under 1 MiB), so it was not
  kept.
- **Render texture**: stays (above).

| `monitor`, 3 runs each | VRAM at start | VRAM settled | wgpu allocated / reserved | paint p50 / p95 | present p50 / p95 |
|---|---|---|---|---|---|
| before (8 MiB blocks, 1024 atlas) | 57.8 MiB | 75.3–75.5 MiB | 31 / 48 MiB | 0.72 / 1.23 ms | 0.67 / 1.21 ms |
| 4 MiB blocks + 256 atlas | 54.1–54.2 MiB | 69.6–69.9 MiB | 27 / 42 MiB | 0.63 / 0.99 ms | 0.57 / 0.92 ms |
| + learned bump sizes (#3300), interleaved with the row above re-run | 54.1–55.4 MiB | 59.6–59.8 MiB | 14.7 / 32.4 MiB | 0.51–0.54 / 0.69–0.73 ms | 0.50–0.53 / 0.78–0.81 ms |
| develop at b2f7089d8, interleaved with the row below | 54.1–55.4 MiB | 64.0–64.1 MiB | 19.1 / 36.8 MiB | | |
| + a read bump download goes back to the pool (#3299) | 54.1–54.2 MiB | 64.0–64.2 MiB | 19.1 / 36.8 MiB | | |
| develop at 7197b818c, interleaved with the row below | 54.1–55.5 MiB | 64.0–64.2 MiB | 19.1 / 36.8 MiB | | |
| + the partial-frame target dropped after 120 frames unused (#3334) | 54.2–55.5 MiB | 59.6–59.9 MiB | 14.7 / 32.4 MiB | | |

Timing is `RINCH_PERF=1` over about 2650 frames per configuration.
The last two rows (#3299) are `--period 20`, three runs each with bo-trace
on, isolated KWin at 1920x1080 and a warm shader cache; they measure memory,
not time. By then develop itself settled 4.2–4.5 MiB above #3300's row, with
4.4 MiB more allocated, which #3334 found and fixed (below). Vello
used to make a `download` buffer for the bump counters every frame and drop
it once read; a read one now goes back to the renderer's pool, so after the
first frame it makes none while the bump sizes hold
(`frames_after_the_first_make_no_buffer`: 22
buffers after the first frame and after nine; with the download dropped
instead, 30 after nine). It saves no memory, as #3299
expected: bo-trace sees the one 1 KiB `download` allocation live for the whole
run instead of a create and free each frame (172 → 178 creates in one run
each, within the RADV command streams' spread; 41 closes in both). Buffer
objects at start / filled / end were 116–135 / 150–158 / 150–158 before and
116 / 150–164 / 150–164 after, a spread that is the command streams in both.
For #3300 the two builds were run in turn, three runs each, 903 frames a
run. The 4 MiB-block build measured 54.1–55.4 / 69.6–69.8 MiB, paint
0.59–0.65 / 0.82–1.03 ms and present 0.51–0.68 / 0.81–0.97 ms in the same
sitting. Neither build overflowed. The learned build settled at 59.6 MiB in all three runs. Three later runs on the fork's head after review fixes settled at 59.6–59.8 MiB. Those review fixes change only scenes past their rules. The learned build's VRAM at start is
unchanged by design: the first frames get the rules.
`bump-calibration` loses no frame before or after. Its `--shared` run (one
renderer per size: ui-zoo eight times, then curves, ui-zoo, curves, at 720p
and 4K) also loses none. Before the "most recorded" floor, the first curves
frame after the calm ui-zoo frames was lost at each size.
The `zoo` scene draws far more glyphs (`atlas_kb` 2047 at the end), so its
atlas grows from 256 in its first frames: its VRAM high-water mark from bo-trace was
85.1–93.3 MiB before and 87.4–92.9 MiB after (3 runs each), and its first
frame painted in 3.0 ms either way. The frame medians over its 21 frames
were within run-to-run noise.

**The 4.4 MiB after #3300 was a second render texture** (#3334). Bisected
over develop's merges, three or four runs each as above: the #3310 merge
(`0d5bf1d26`) settled at 59.6 MiB, 14.7 / 32.4 MiB allocated / reserved; the
#3311 merge (`88509ef38`), the #3319 merge (`b2f7089d8`) and develop at
`7197b818c` at 64.0–64.1 MiB, 19.1 / 36.8 MiB, every run alike. The
allocator report's one difference is two `rinch-dom render texture`s, 8960
KiB, where there had been one of 4480. #3311 made an SVG shape's damage the
ink it drew, so the scene's first frames (7 to 96, while the graphs are
short) became partial frames, 49 of 901 (`RINCH_PERF`'s `repaint_partial`;
before, every frame was `repaint_full_region_too_large`). A partial frame
renders into `WgpuRenderer::partial_target`, which reaches from the surface
origin to the damage's far corner, here the whole window, and was kept for
the renderer's lifetime though every later frame was full. It is now dropped
after `PARTIAL_TARGET_IDLE_FRAMES` (120) painted frames that did not use it,
full or unchanged (a window that stops painting keeps it; the embed overlay has such a target too, and, from the first frame that could draw less than everything, keeps the UI in a second surface-sized texture unless the host called `set_texture_read_only(true)`; a viewport split needs that texture anyway, #3933), and made again by the next partial frame; the last two table rows
are that fix against develop, interleaved. `gpu_partial_target_is_dropped_once_frames_stop_using_it_3334`
(`test-gpu`) pins it through the same allocator report.

The render texture stays: Vello writes its output through a storage texture,
which a swap chain image cannot be, and partial frames (#1718) need the last
frame kept. GTT (17 MiB) is the swap chain's linear copies for the headless
compositor (12 MiB, shared) and one 4 MiB host-visible block; on a real KDE
session the monitor app measured 6.1 MB.

### (c) Software: start and settled

At the app's own pace (a step a second, 15 minutes), the software renderer
reproduces the field's shape (38.7 MB at start, 21.7 MB at 10 minutes):

| software, real pace | start | 3 min | 9 min |
|---|---|---|---|
| RSS | 47.6 | 49 | 32 |
| file-backed | 34.7 | 32 | 16 |
| anonymous | 12.9 | 8 | 8 |
| shmem (softbuffer's buffers) | 0 | 7.8 | 7.8 |
| rinch's heap | 7.4 | 7.5 | 7.5 |

- **File-backed pages are reclaimed: −19 MB.** The binary's and libraries'
  pages that only starting up touched (initialization, font discovery) stay
  mapped until the kernel needs the memory. On this machine
  (15 GiB in swap) that happened between minutes 7 and 9; on an idle machine
  it may not happen at all. Not memory rinch holds; since #3295 rinch unmaps
  them itself two seconds after the first frame (see (a2)), so they no longer
  wait for memory pressure.
- **Anonymous memory falls 5 MB.** Startup's transient heap is freed (the
  `[heap]` mapping 4.4 → 3.6 MB) and cold anonymous pages go to swap (2.3 MB
  swapped by minute 5).
- **Shmem rises 7.8 MB.** At `start` the window had been idle 8 ticks, so
  the idle trim (#2843) had dropped softbuffer's two buffers; a window
  updating every second keeps both (1280x800, 4 MB each).

The GPU renderer settles the same way, and further, measured at real pace
(a cold driver cache, as above; warm, the arenas are about 3 MB):

| GPU, real pace | start | 2 min | 4 min to 15 min |
|---|---|---|---|
| RSS | 122 | 75 | 27–29 |
| file-backed | 89 | 64 | 16–17 |
| anonymous | 33 | 11 | 10–11 |
| glibc arenas resident (swapped) | 15.1 (0) | | 1.9 (13.2) |
| VRAM | 60 | 89 | 89 |

LLVM's and RADV's code is touched once, at device creation, and is the first
to go; the shader-compile arenas (#3289) are never touched again, so they are
swapped out whole. That is the field's 108 → 26.6 MB. So on a machine under
memory pressure the GPU renderer's steady RSS is close to the software
renderer's (27 against 32 MB here; the software renderer keeps softbuffer's
7.8 MB of shared buffers); what it holds for good is VRAM, and the 13 MB of
arenas in swap after a cold start (about 3 MB after a warm one). On a machine with free memory nothing is reclaimed and the
start's numbers stand.

## Against GTK and Qt (2026-12-10)

The same window in GTK 4 and Qt 6, measured the same way as rinch:
`examples/mem-probe/compare/` (its README says how to build and run them).
GTK draws its graphs with Cairo in `GtkDrawingArea`s (or `GskPath`s,
`gtk-vulkan-gskpath`), Qt Widgets with `QPainter`, Qt Quick with
`QtQuick.Shapes` (curve renderer). `measure.py` samples every app from
outside, from `/proc` (the process stopped while it reads), at the probe's
own points, three runs each at the real pace (one step a second, 15 minutes),
in a headless KWin 1920x1080. System GTK 4.22.4 and Qt 6.10.2, RX 9070 XT,
RADV, Mesa 26.2.4, release builds, the machine swapping (13 GiB in swap).
MiB, the median of three runs, their range in brackets where its ends
differ at one decimal.

Which code each row ran:

- **GTK and Qt rows:** measured with develop `18e05f623`'s scripts, all eight
  configurations and both rinch ones of a run at once.
- **rinch rows, two commits:** each ran as a pair, rinch GPU and rinch
  software at once.
  - **develop `c387a973a`:** with #3292 (one compute pass, vello-fork#18).
  - **develop `166e8741a`:** with #3297 as well (the start's pages released,
    (a2) above) and #3302 (4 MiB allocator blocks, Vello's 256 first atlas).
  - The first rinch rows, from `18e05f623` before #3292, read 89.9 MiB of
    VRAM and 37.5 private; these replace them.

Running as a pair, rather than among ten, should move only PSS file (fewer
processes share the libraries), not private dirty + swap; no same-commit run
here checks that.

**Settled (900 steps, 15 minutes):**

| app | private dirty + swap | PSS + swap | RSS anon | RSS file | shmem | VRAM | GTT |
|---|---|---|---|---|---|---|---|
| **rinch software** `166e8741a` | **13.7** (13.7–13.8) | 22.1 (20.4–24.7) | 8.4 (8.0–8.4) | 11.8 (8.9–16.9) | 7.8 | | |
| rinch software `c387a973a` | 13.7 (13.7–13.8) | 21.4 (21.1–28.2) | 8.3 (8.2–8.5) | 19.8 (19.1–30.5) | 7.8 | | |
| GTK 4, Cairo renderer | 9.0 (8.3–9.0) | 13.9 (13.1–14.3) | 3.5 | 17.8 (16.1–22.6) | 7.8 | | |
| Qt Widgets | 17.0 | 23.9 (22.0–26.2) | 2.8 | 67.9 (32.5–101.6) | 7.6 | 4.0 | 4.0 |
| Qt Quick, software | 34.8 (31.6–34.9) | 40.0 (39.0–40.6) | 19.3 (16.2–19.4) | 65.2 (36.3–107.1) | 6.9 | 4.0 | 4.0 |
| **rinch GPU** (Vello, Vulkan) `166e8741a` | **33.0** (32.9–33.5) | 45.0 (40.1–51.1) | 8.3 (8.1–8.3) | 18.7 (14.2–23.8) | | **69.6** (69.6–69.9) | 17.7 |
| rinch GPU `c387a973a` | 33.1 (31.8–33.6) | 50.3 (48.4–73.6) | 8.3 (8.2–9.2) | 69.0 (67.4–87.3) | | 75.4 | 17.7 |
| GTK 4, Vulkan | 52.6 (52.5–53.3) | 55.8 (53.8–60.0) | 4.0 | 58.1 (21.6–78.7) | | 21.9 | 10.4 |
| GTK 4, Vulkan, `GskPath` graphs | 52.5 (52.4–52.5) | 55.6 (53.8–59.1) | 4.3 (4.2–4.3) | 54.8 (21.6–78.6) | | 17.9 (17.9–21.9) | 15.4 (11.4–15.4) |
| GTK 4, NGL | 96.9 (95.9–97.1) | 100.4 (98.5–100.6) | 5.3 (5.2–5.4) | 61.3 (28.1–81.5) | | 32.4 (28.0–32.4) | 24.4 (24.4–28.8) |
| Qt Quick, OpenGL | 69.1 (68.1–70.6) | 74.4 (71.1–74.8) | 36.3 (36.2–36.4) | 74.1 (40.8–115.9) | | 60.2 (55.8–62.2) | 20.4 (18.4–26.8) |
| Qt Quick, Vulkan | 59.1 (58.9–59.2) | 63.0 (61.1–68.1) | 40.8 (40.8–40.9) | 68.9 (38.0–122.0) | | 87.3 (87.3–87.4) | 36.6 |

**At start (settled 3 s, the history empty), nothing swapped yet:**

| app | PSS | PSS anon | PSS file | RSS anon | RSS file | VRAM | GTT |
|---|---|---|---|---|---|---|---|
| rinch software `166e8741a` | 16.6 (16.2–16.7) | 13.0 | 3.5 (3.2–3.6) | 13.0 | 8.8 (8.7–9.0) | | |
| rinch software `c387a973a` | 24.0 (23.6–24.0) | 12.9 (12.9–13.0) | 10.9 (10.7–11.0) | 12.9 (12.9–13.0) | 34.3 (33.4–34.3) | | |
| GTK 4, Cairo | 13.5 (12.8–13.8) | 8.1 (7.3–8.1) | 3.5 (3.4–3.7) | 8.1 (7.3–8.1) | 31.4 (31.2–32.6) | | |
| Qt Widgets | 26.2 (26.2–28.8) | 16.8 | 5.6 (5.5–6.2) | 16.8 | 103.2 (100.2–108.4) | 4.0 | 4.0 |
| Qt Quick, software | 28.5 (28.3–29.4) | 18.9 | 5.6 (5.5–6.6) | 18.9 | 109.0 (99.2–114.3) | 4.0 | 4.0 |
| rinch GPU `166e8741a` | 36.3 (36.2–36.6) | 31.8 (31.7–32.3) | 4.4 (4.4–4.6) | 31.8 (31.7–32.3) | 10.6 (10.4–10.8) | 54.1 (54.1–54.2) | 17.7 |
| rinch GPU `c387a973a` | 58.8 (58.7–59.7) | 31.9 (30.6–32.4) | 27.8 (26.3–28.0) | 31.9 (30.6–32.4) | 94.8 (93.5–95.1) | 57.8 | 17.7 |
| GTK 4, Vulkan | 61.5 (61.3–62.0) | 52.5 (52.4–53.2) | 8.8 (8.3–9.6) | 52.5 (52.4–53.2) | 89.7 (87.4–91.4) | 21.9 | 10.5 |
| GTK 4, Vulkan, `GskPath` graphs | 61.2 (60.8–62.1) | 52.4 (52.3–52.5) | 8.7 (8.4–9.6) | 52.4 (52.3–52.5) | 89.6 (84.0–91.7) | 21.9 | 3.5 |
| GTK 4, NGL | 104.6 (103.6–105.3) | 96.7 (95.7–97.0) | 7.8 (7.7–8.5) | 96.7 (95.7–97.0) | 93.2 (86.0–97.6) | 32.4 | 28.0 |
| Qt Quick, OpenGL | 48.4 (47.3–48.9) | 40.9 (40.2–41.0) | 7.4 (7.1–8.0) | 40.9 (40.2–41.0) | 119.2 (114.8–124.7) | 50.2 (45.8–52.2) | 22.0 (20.0–34.8) |
| Qt Quick, Vulkan | 33.6 (33.1–35.0) | 24.8 | 8.8 (8.4–10.2) | 24.8 | 124.7 (115.6–130.4) | 87.3 | 36.6 |

The start sample is taken after the window has settled for 3 s, and #3297
releases the start's pages before that. So at `166e8741a` point 0 reads what
is left after the release (RSS file 94.8 → 10.6 MiB on the GPU), not what
the start touched. The lifetime peak below still shows that.

**Lifetime peak RSS and threads:**

| app | peak RSS | threads at start | threads at end |
|---|---|---|---|
| rinch software `166e8741a` | 49.5 (47.1–50.7) | 3 | 3 |
| rinch software `c387a973a` | 55.2 (54.4–55.6) | 3 | 3 |
| GTK 4, Cairo | 47.0 (44.2–47.3) | 6 | 5 |
| Qt Widgets | 127.7 (124.8–132.9) | 8 | 16 |
| Qt Quick, software | 135.8 (126.9–141.0) | 9 | 17 |
| rinch GPU `166e8741a` | 132.4 (130.3–132.4) | 13 (12–13) | 13 (12–13) |
| rinch GPU `c387a973a` | 131.1 (130.2–133.5) | 13 | 13 |
| GTK 4, Vulkan | 142.9 (139.9–143.9) | 16 (15–16) | 15 |
| GTK 4, Vulkan, `GskPath` graphs | 141.9 (136.4–144.2) | 16 (14–16) | 15 |
| GTK 4, NGL | 189.0 (183.0–194.4) | 20 (19–23) | 21 (18–22) |
| Qt Quick, OpenGL | 165.9 (159.4–166.6) | 23 (19–24) | 24 (19–24) |
| Qt Quick, Vulkan | 156.9 (152.3–164.0) | 20 | 20 |

How to read the columns:

- **Private dirty + swap** (`smaps_rollup`'s Private_Dirty + Swap) is what
  the process holds alone, resident or swapped. It does not depend on what
  else runs or how hard the kernel reclaims, so it is the fair number here.
- **PSS** splits shared pages among their users. The KWins under the runs are
  Qt apps, and the apps of a run share LLVM and Mesa, so PSS file reads as
  "on a desktop already running its toolkit".
- **RSS file** is reclaimable, and it fell differently in each run (hence the
  wide ranges).
- **Peak RSS** is the lifetime VmHWM. For rinch it is the highest `hwm_kb`
  its probe printed, because the probe resets VmHWM after each sample.
- **The probe's own cost:** rinch's side also carries the probe's
  in-process sampling (a counting allocator, `/proc/self` and wgpu's report
  every 15 steps). That is a small cost the copies do not pay.

**Where rinch wins.**

- **Every GPU configuration, on memory in the process's own address space**
  (VRAM and GTT not counted): 33.0 MiB private against 52.6 for GTK Vulkan,
  59.1 for Qt Quick Vulkan, 69.1 for Qt Quick OpenGL and 96.9 for GTK NGL.
  GTK's Vulkan renderer keeps a 43 MiB `[heap]`, and GTK NGL 72 MiB of
  `[anon]`; neither is attributed here. With VRAM and GTT added, rinch GPU's
  total (about 120 MiB) is above GTK Vulkan's (about 85).
- **Against Qt in software:** 13.7 against 17.0 (Widgets) and 34.8 (Quick).
  Qt Widgets on Wayland still loads Mesa's EGL and LLVM (its RSS file is 103
  MiB at start against rinch's 9), and Qt Quick adds its QML engine.
- **Peak RSS on the GPU:** 132 MiB against 142–189 for every other GPU
  configuration.
- **Start RSS after #3297:** RSS file 10.6 MiB (GPU) and 8.8 (software),
  against 31–125 for every GTK and Qt configuration. rinch GPU's start PSS
  (36.3) is now below GTK Vulkan's (61.5) and Qt Quick OpenGL's (48.4).
- **Threads:** rinch software runs 3, where Qt Widgets runs 8 at start and 16
  at the end.

**Where rinch loses**, ranked by gap (the targets for the memory work):

1. **VRAM on the GPU renderer: 69.6 MiB against GTK Vulkan's 21.9 (3.2x,
   +47.7 MiB).** GTK's `GskPath` graphs use 17.9 and Qt Quick OpenGL 60.2;
   only Qt Quick Vulkan (87.3) is higher. #3292 took it from 89.9 to 75.4
   and #3302 to 69.6. What is left is (b) above: Vello's compute pipeline's
   buffers and the passes' scratch, 54 MiB at start growing to 70 as the
   paths fill. How GTK draws these paths without holding that much was not
   measured here.
2. **Private memory in software: 13.7 MiB against GTK Cairo's 9.0
   (+4.7 MiB, 1.5x).** PSS + swap is 22.1 against 13.9.
   - rinch's `[heap]` is about GTK's (5.1 against 4.3 MiB).
   - The gap is 5.1 MiB of other anonymous mappings (`[anon]`, against GTK's
     2.4), plus rinch's own binary's relocated data.
   - With 3 threads it is not arenas. It may be large `mmap`ped allocations
     (caches, Stylo's and the text stack's tables), unconfirmed.
     `mem-probe`'s own `maps`/`malloc` detail at `end` can attribute them.
3. **GTT: 17.7 MiB against GTK Vulkan's 10.4 (+7.3).** That is the swap
   chain's linear copies for the headless compositor and a host-visible
   block, (b) above. Qt Quick on the GPU (20–37) is higher.
4. **GPU start, against Qt Quick Vulkan: 31.8 MiB anonymous against 24.8
   (+7.0).** It holds only for the first minutes: Qt Quick grows to 40.8 by
   the end, while rinch falls to 8.3 resident (its shader-compile arenas
   swapped out, #3289).
5. **Settled PSS file: 12.1 MiB (GPU) against 3.1–3.9 for the GTK and Qt
   GPU configurations.**
   - rinch's code is in its 85 MB binary, shared only with other copies of
     it: here, the other rinch of the pair.
   - Qt's and GTK's libraries are shared with every app of their toolkit,
     and with KWin.
   - A second rinch app pays it again. Only a shared library or fewer
     resident pages of the binary would change that; #3297 has already cut
     it at start (27.8 → 4.4).
6. **Peak RSS in software: 49.5 MiB against GTK Cairo's 47.0 (+2.5).** This
   is the start's high-water mark. #3297 releases those pages but does not
   avoid touching them.

## Fixes and issues

| what | saves | where |
|---|---|---|
| one compute pass for consecutive dispatches | 13–14 MiB VRAM settled, 294 buffer objects | joeleaver/vello-fork#18 |
| shader compile threads' arenas | cold driver cache: 9 MB RSS (1 thread), for 60–120 ms per renderer; warm: 0.7 MB | #3289 |
| release the pages only the start touched | GPU start 137 → 46 MB RSS, after 300 steps 144 → 63; software 49 → 24 / 58 → 42 | #3295 |
| reuse the bump counters' download buffer | a buffer created and freed every frame; no memory (8 MiB of empty allocator blocks stay, above) | joeleaver/vello-fork#23, #3299 |
