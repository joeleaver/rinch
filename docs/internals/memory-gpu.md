# GPU renderer memory (2026-12-10)

Read this page when your task touches: what the GPU renderer costs in resident
memory, VRAM or GTT, the `monitor` scene of the memory probe, attributing VRAM
to who made it (`bo-trace`), Vello's buffers and compute passes, or the
threads that compile Vello's shaders. The probe itself and the CPU-side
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
`end` and `trimmed` (after `malloc_trim`). Beside the usual sample:

- `vram_kb`, `gtt_kb`, `drm`: the process's DRM fdinfo, one entry per client
  (`gpu_mem.rs`), which says which device it opened.
- `wgpu_allocated_kb`, `wgpu_reserved_kb`, `wgpu_blocks`, `labels`:
  `Device::generate_allocator_report`, by resource label.
- `maps`: `/proc/self/smaps` by class (`maps.rs`): `heap`, glibc `arena`s
  (64 MiB-aligned anonymous), `stack`, other `anon`, `dri`, `shmem`, `file`,
  `reserved` (anonymous `---p` address space: guard pages, arenas' unused
  tails), and the resident files by name, each with RSS, PSS, private dirty
  and swap.
- `malloc`: each glibc arena from `malloc_info` (`MEM_PROBE_MALLOC_XML=PATH`
  keeps the XML).

```text
RINCH_RENDERER=gpu scripts/isolated-session.sh --kwin --width 1920 --height 1080 -- \
    target/release/mem-probe --scene monitor --period 20 > gpu.jsonl
```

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

Against the software renderer, the GPU start adds about 86 MB of RSS:

- **File-backed, about 65 MB, reclaimable and shared.** `libLLVM.so.22.1`
  41 MB resident (PSS 10–22 MB, as other Mesa users map it too), linked by
  `libvulkan_radeon.so` itself (`ldd`: RADV needs it to load at all, whatever
  compiler it uses), so `VK_LOADER_DRIVERS_SELECT='*radeon*'` leaves it at
  42.4 MB; `libvulkan_radeon.so` 11 MB; the rest of the probe's binary the GPU
  path touches (wgpu, naga, Vello) about 10 MB; the other ICDs the Vulkan loader
  opens on `vkCreateInstance` (lavapipe 1.9–2.4 MB, asahi 1.8 MB). Of it only
  private dirty pages (2.2 MB of LLVM's relocations, 0.4 MB of each ICD's) are
  the process's own.
- **glibc arenas, 12–16 MB.** The four threads compiling Vello's shaders each
  get an arena; what their compilers free stays in each arena's top chunk,
  which `malloc_trim` cannot give back on an arena other than the main one (it
  returned 1.2 MB). By thread count, three runs each, warm driver cache:

  | init threads | arenas resident | RSS at start | `Renderer::new` |
  |---|---|---|---|
  | 1 | 1.2–1.9 MB | 119–120 MB | 143–147 ms |
  | 2 | 10.6–11.2 MB | 125–126 MB | 101–122 ms |
  | 4 (the default) | 14.2–14.7 MB | 128 MB | 67–75 ms |

  One thread saves about 9 MB of RSS (the main heap takes some of the work
  back) for 75 ms more per renderer built. That trade, and making one thread
  fast instead, is #3289.
- **The rest, about 5 MB of anonymous memory**: the main heap grows 4.4 MB
  (driver state, wgpu's tracking), stacks and the driver's mappings.

Rinch could avoid the arenas (#3289) and, at most, the two ICDs it does not use
(about 4 MB of shared file pages, by filtering the loader's drivers, which
would also hide adapters an app may want). LLVM comes with RADV.

### (b) What VRAM is, and why it grows from 60 to 89 MB

At the end of a run, the buffer objects traced at the ioctl (91.9 MiB in the 437
VRAM objects, of 442 in all; VRAM with GTT fallback):

| who | at start | settled |
|---|---|---|
| wgpu's memory blocks for buffers (8 MiB each, #2473) | 20.5 MiB | 36.9 MiB |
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
  has needed, which is right for a scene that stays as large. Superseded size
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
  it may not happen at all. Not memory rinch holds; a smaller binary or fewer
  startup-only pages is the only lever.
- **Anonymous memory falls 5 MB.** Startup's transient heap is freed (the
  `[heap]` mapping 4.4 → 3.6 MB) and cold anonymous pages go to swap (2.3 MB
  swapped by minute 5).
- **Shmem rises 7.8 MB.** At `start` the window had been idle 8 ticks, so
  the idle trim (#2843) had dropped softbuffer's two buffers; a window
  updating every second keeps both (1280x800, 4 MB each).

The GPU renderer settles the same way, and further, measured at real pace:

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
arenas in swap. On a machine with free memory nothing is reclaimed and the
start's numbers stand.

## Fixes and issues

| what | saves | where |
|---|---|---|
| one compute pass for consecutive dispatches | 13–14 MiB VRAM settled, 294 buffer objects | joeleaver/vello-fork#18 |
| shader compile threads' arenas | 9 MB RSS (1 thread), for 75 ms per renderer | #3289 |
