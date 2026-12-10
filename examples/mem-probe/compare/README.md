# mem-probe's monitor scene in GTK 4 and Qt 6

Copies of rinch's `mem-probe --scene monitor` (`../src/monitor.rs`) in GTK 4
and in Qt 6, and the script that measures all of them the same way, from
outside, so rinch's memory can be compared with the toolkits' apps. The
results are in `docs/internals/memory-gpu.md`, "Against GTK and Qt".

| app | toolkit | graphs drawn with | renderers |
|---|---|---|---|
| `gtk4-monitor` | GTK 4 (C) | a `GtkDrawingArea` with Cairo, the way GTK monitors draw (`--snapshot`: `GskPath`s appended to the widget's `GtkSnapshot`) | `GSK_RENDERER=vulkan`, `ngl`, `cairo` |
| `qt-widgets-monitor` | Qt 6 Widgets (C++) | `QPainter` and a `QPainterPath` in `paintEvent` | raster only (Qt Widgets' backing store) |
| `qt-quick-monitor` | Qt 6 Quick (C++ backend, QML) | `QtQuick.Shapes` `Shape`/`PathPolyline`, curve renderer | OpenGL (default), `QSG_RHI_BACKEND=vulkan`, `QT_QUICK_BACKEND=software` |

Every copy draws the same window as the probe: 1280x800, a header of five
labels, 20 cards in a 4x5 grid, each with a title, a reading and a graph of
a 300-point ring (even graphs a filled band and a line, odd ones a line,
three grid lines each), with the same values, colours and labels
(`scene.h` is the scene, ported from `monitor.rs`). They step the same way:
3 s to settle, then one step every `--period` ms (1000 by default, one a
second as a monitor does; `--period 20` is the fast mode), a `series` line on
stdout every 15 steps, and they stop stepping after 900 steps. Each takes
`--screenshot PNG` to save its window when the history has filled, for
checking that the copies look alike (never in a measured run).

## Building

The copies link the system's GTK and Qt, as a distribution's app does. With
the development packages installed:

```bash
sudo apt install libgtk-4-dev qt6-base-dev qt6-base-dev-tools qt6-declarative-dev
make -C examples/mem-probe/compare
```

Without root, when the libraries are installed (any GNOME or KDE desktop has
them) but their -dev packages are not, `fetch-dev-headers.sh` downloads the
-dev packages of the installed versions (`apt download`) into a user-space
prefix and points their pkg-config files at it; `moc` and `rcc` come from
`qt6-base-dev-tools`, which a KDE desktop has:

```bash
examples/mem-probe/compare/fetch-dev-headers.sh
make -C examples/mem-probe/compare DEVROOT=$HOME/.local/opt/mem-probe-compare-dev
```

The probe itself: `cargo build --release -p mem-probe`.

## Measuring

```bash
examples/mem-probe/compare/run-compare.sh            # 3 runs at the real pace, ~50 min
examples/mem-probe/compare/run-compare.sh --period 20 --runs 1   # the fast mode, to check
```

`run-compare.sh` runs every configuration (`--list` names them; give names
to run some) in its own headless KWin (`scripts/isolated-session.sh --kwin
--width 1920 --height 1080`), all of a run at once and the runs one after
another, writes one JSONL per run to `target/mem-compare/DATE-pPERIOD/`, and
prints the table (`summary.py OUT [--files N]` prints it again, `--files`
with each app's biggest mappings).

`measure.py` is the one method: it starts the app, reads its `series`
lines (rinch's probe prints the same ones), and at points 0 (start), 300
(the history filled) and 900 (it has scrolled twice its length: 15 minutes
at the real pace) stops the process with `SIGSTOP`, reads `/proc/PID/status`,
`smaps_rollup`, `smaps` by mapping and the DRM fdinfo (`drm-resident-vram`,
`drm-resident-gtt`, each DRM client once), and lets it go on. measure.py
runs nothing inside the measured process, so every app is read alike. The
probe does run its own sampling inside rinch, which the copies do not: a
counting global allocator, `/proc/self` and wgpu's allocator report every 15
steps, `maps` and `malloc_info` at its `detail` points. That costs rinch a
little, never the copies.

Two things the probe does differently, which `summary.py` handles:

- It resets VmHWM after each of its samples (`clear_refs`), so the VmHWM
  read from outside covers only its last period. The peak column takes the
  highest `hwm_kb` the probe printed instead, which covers its whole life.
- After its last `series` line it writes its `end` detail, then calls
  `malloc_trim` and exits, so the stop at 900 races with the trim.
  `summary.py` warns for any run whose end sample is nearer the probe's
  `trimmed` RssAnon than its `end` one, where the trim freed more than
  256 kB (in these runs it freed under 100 kB, so the race moves nothing).

## Reading the numbers

- **Private dirty + swap** is what the process holds alone, resident or
  swapped out: its heap, its drivers' allocations, its own copies of
  relocated data. It does not move with what else runs or how hard the
  kernel reclaims, so it is the fairest single number.
- **PSS** divides each shared page among the processes mapping it. On a
  KDE desktop Qt's libraries are shared with KWin and every other Qt app,
  GTK's with every GTK app; rinch's code is in its own binary, shared only
  with other copies of that binary (`run-compare.sh` runs rinch GPU and
  rinch software at once from the same `mem-probe`, which roughly halves
  each one's share of it). The runs of one round run at once, so libraries such as LLVM and
  Mesa are shared among them too, and PSS file depends on what else is
  running. Read it as "what this app adds on a desktop full of its toolkit".
- **RSS file** is file-backed pages resident: code and data the kernel can
  drop and read again. On a machine under memory pressure it falls over the
  15 minutes as startup-only pages are reclaimed, so it is reported apart.
- **VRAM / GTT** are the process's DRM clients' resident buffer objects.
- **Peak RSS** is the lifetime high-water mark (see above for rinch);
  threads are counted at start and at the end.
