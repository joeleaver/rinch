# Sharing rinch's code between processes

**Status:** Exploration, 2026-12-10. Nothing here is a supported build yet.
The prototype is on branch `shared-rinch-dylib` (commit `c7e29b429`, pushed,
not merged into `develop`): the crate
`crates/rinch-dylib`, the `shared-rinch` feature of `mem-probe` and
`hello-rinch-dom`, and the measuring scripts in `examples/mem-probe/shared/`.
Numbers were measured on develop `c387a973a`, release, on a Ryzen 9 9950X3D
with an RX 9070 XT (RADV, Mesa 26.2.4), in headless KWin sessions.

## Question

On private memory, rinch already uses less than Qt and GTK (14 MiB on
software and 38 MiB on GPU, against 17–71 MiB; the comparison is the Qt/GTK
baseline on branch `claude/lucid-liskov-d3ba52`). It loses on file-backed
memory: each rinch app is one static binary of 56–86 MB that shares no page
with any other process, while a Qt or GTK app shares its `.so` files with
KWin and every other app on the desktop.

rinchdesk will be a suite of rinch processes: a panel, a launcher,
notifications and more, all running at once. Can they share rinch's code the
way Qt and GTK apps do, and what would it cost?

## Recommendation

- **For rinchdesk, ship one multi-call binary** (option (c)): one executable
  holding every rinchdesk app, which picks its app from `argv[0]` or a
  subcommand, installed once and started N times. It shares more than a
  shared library does at every N measured (six apps: 128–130 MiB of PSS in all on the software renderer and 173–178 MiB on the GPU one, against 158–160 and 205–210 on the dylib and 226–232 and 298–300 static), has no startup or ABI
  cost, and keeps LTO open. It suits a suite that is built and shipped
  together, which is the only case a Rust `dylib` could serve anyway.
- **Do not ship a Rust `dylib` of rinch** (option (a)). It works: the
  prototype builds two different apps against one `librinch_dylib.so` and they
  share its pages, so PSS per app falls as N grows (PSS per app on the software renderer: 55, 32–33 and 26–27 MiB at N = 1, 3 and 6). But it costs
  more than a static app at N = 1, saves less than (c) at every N, and brings
  an unchecked ABI between files that must come from one build, a split heap
  under an app's `#[global_allocator]`, and no LTO.
- **Do not build a C-ABI library** (option (b)) for this. It is the only way
  separately built apps from other people could share rinch, at the price of
  a few hundred `extern "C"` functions designed and kept in step with every
  feature. That is worth it only if third-party apps sharing rinch becomes a
  goal of its own.
- **What else processes share is already shared**: fonts and fontconfig's
  caches are mapped from files, and Mesa keeps compiled shaders on disk (see
  "Other things processes could share").

## The options

### (a) A Rust `dylib` of rinch

`crates/rinch-dylib` is the whole prototype:

```toml
[lib]
crate-type = ["dylib"]

[dependencies]
rinch = { workspace = true, features = ["desktop", "gpu", "components", "theme"] }
```

```rust
pub use rinch::*;
```

An app names it once (`use rinch_dylib as _;`, behind its `shared-rinch`
feature) and keeps writing `rinch::…`. rustc then takes `rinch` and every
crate under it (rinch-dom, stylo, parley, taffy, wgpu, vello, …) from the
dylib instead of linking their rlibs into the executable; a crate the app
depends on directly, such as `rinch-dom` or `parley` in mem-probe, comes
from the dylib too, because it is inside it. The `rsx!` macro emits
`rinch::core::…` paths, so generated code needs nothing. No `-C
prefer-dynamic` was needed: a `dylib` links libstd dynamically, and an
executable linking it follows.

What came out (release, unstripped; `size -A`):

| file | size | `.text` | `.rodata` | `.data.rel.ro` | dynamic symbol tables |
|---|---|---|---|---|---|
| `librinch_dylib.so` | 115 MB (82 MiB stripped) | 41.8 MiB | 9.4 MiB | 2.6 MiB | 8.3 MiB |
| mem-probe, static | 86 MB | 40.2 MiB | 7.5 MiB | 2.0 MiB | 0.2 MiB |
| mem-probe on the dylib | 26 MB | 13.7 MiB | 0.8 MiB | 0.4 MiB | 0.1 MiB |
| hello-rinch-dom, static | 56 MB | 25.0 MiB | 5.7 MiB | 1.3 MiB | 0.2 MiB |
| hello-rinch-dom on the dylib | 1.4 MB | 0.5 MiB | 0.0 MiB | 0.0 MiB | 0.0 MiB |

mem-probe keeps 26 MB of its own because ui-zoo and its media dependencies
are mem-probe's, not rinch's. The dylib exports **57,406 symbols**; the
mem-probe executable imports 1,284 Rust symbols from it. A Rust dylib
exports every public item any downstream crate could reach, since generic
and `#[inline]` code instantiated in the app may call any of them. That
export table is where the dylib's extra startup work goes, and part of its
extra memory at N = 1 (both below).

Traps the prototype hit:

- **An app's `#[global_allocator]` does not reach the dylib.** mem-probe's
  counting allocator is linked into the executable (a local
  `__rust_alloc`), and the dylib resolves `__rust_alloc` from libstd's
  default (`nm -D`). The process then has two allocators, and a `Box` made
  on one side is freed on the other: harmless here, because both end in
  glibc's `malloc`, but heap corruption with mimalloc or jemalloc in the app.
  rustc does not warn. A dylib build must forbid `#[global_allocator]` in
  apps, or define it inside the dylib.
- **No LTO.** rustc refuses `-C lto` for a `dylib` ("lto cannot be used for
  `dylib` crate type without `-Zdylib-lto`"). rinch's release profile has
  no LTO today, so nothing is lost now, but (a) closes that door; a profile
  that sets `lto` stops building the dylib at all.
- **The run path belongs at link time.** `patchelf --set-rpath` on the
  dylib moved its dynamic symbol tables into a new writable segment (7.3 MiB
  that every process mapped). The prototype's apps set `-Wl,-rpath,$ORIGIN`
  from a `build.rs` (`cargo::rustc-link-arg-bins`), only under
  `shared-rinch`.
- **Feature unification decides what the dylib holds.** It is built with
  the union of the features of the apps in the same `cargo` invocation;
  building one app alone rebuilt rinch with fewer features and a new dylib,
  whose symbols the other app's executable did not find. Every app of the
  suite has to be built in one invocation, against one feature set.

### (b) A C-ABI `cdylib`

A stable boundary would let separately built apps share one library. Where
to put it decides everything:

- **Above the reactive layer** (the whole `rinch` API behind C) is not
  practical: `Signal<T>`, `Memo<T>`, effects, `Callback`, the component
  props and the `rsx!` output are generic over the app's types and closures,
  which a C ABI cannot carry except as `void *` with a drop function per
  value. That is a second API in another language's style.
- **Below it, at the DOM and the shell**, is the plausible cut, and rinch
  already has its outline: `DomDocument` is five traits (`DomTree` 30
  methods, `DomContent` 12, `DomFocus` 13, `DomLayout` 32, `DomScroll` 18:
  105), implemented by rinch-dom and by rinch-web, whose `WebDocument` drives
  the browser's DOM across a boundary much like this one. Events already
  travel as handler ids (`data-rid`), not closures. The reactive runtime,
  `rsx!`, the components and the theme would stay in each app (small, and
  statically linked); stylo, parley, taffy, wgpu and vello, which are most
  of the code, would sit behind the boundary.

Its size, counted on develop: the 105 DOM methods; the shell (the `App`
builder, windows, popups, outputs, the window functions in the prelude: about
80); input, focus, the dismiss stack, drag and the clipboard (about 40);
fonts, images, the theme's fonts and text settings (about 30). **About 250
`extern "C"` functions** to start, each with `repr(C)` mirrors of its enums
and structs, rules for who frees each returned string and vector, and a safe
wrapper on the app side. What would not fit:

- APIs that hand out third-party types: `rinch::wgpu` and `rinch::vello`,
  `RenderSurface` and GPU device sharing, parley's layouts, peniko colors.
  They would need opaque handles or to leave the shared part.
- The rich-text editor, whose view works on the document through rinch-dom
  internals as well as the traits, and `testing::TestApp`, the debug server
  and the perf counters, which read rinch-dom's internals.

The `rsx!` syntax and the reactive API would not change for apps, since they
stay above the cut, but every DOM call they make would go through the C
layer, and every new DOM, shell or text feature would need its C mirror
before an app could use it. Memory would behave like (a): the heavy code is
shared, the reactive layer is not. It would export only the boundary, so it
would avoid (a)'s symbol table cost, and LTO works inside a `cdylib`. Its
cost is the design and the upkeep, which this exploration does not size
beyond the count above.

### (c) No dylib: one file, many processes

Processes that map the same file share its page cache, so N processes of
one static binary already share all of rinch's code. A multi-call binary
makes a suite into one file: every app is a module of one executable, which
chooses the app from `argv[0]` (symlinks `rinchdesk-panel`,
`rinchdesk-launcher`, … to one `rinchdesk`) or from a subcommand.

The measurement runs N processes of one static mem-probe (`static-same`).
A real suite binary differs in that each app touches its own code, which only
that app's processes share. Two different apps in one file were not
measured. What bounds the difference is how much of its own code an app
touches, which is small next to rinch's: in the dylib layouts, where an
app's own code is its executable, mem-probe touches 2.0 MiB of it and
hello-rinch-dom 0.8 MiB, against 33–37 MiB of the dylib. A suite binary of
K apps would add about that much file-backed PSS per app over `static-same`,
shared only among the processes of the same app. (`dylib-mix` against
`dylib` does not test this: both apps map about as much of the dylib.)

## Memory: N apps at once

`examples/mem-probe/shared/run.sh` starts N apps in one headless KWin
(`multi.py`): mem-probe's `monitor` scene, or that and `hello-rinch-dom`
alternating (`-mix`). It waits 12 s for them to settle, stops them all, and
reads each one's `smaps_rollup` and `smaps`. Every app is a copy of the build
output in a file of its own (`cp`), so two apps share no page of their own
executable, as two different apps would not.

- `static-copies`: N copies of the static mem-probe: N static apps, today.
- `static-mix`: static mem-probe and hello-rinch-dom alternating.
- `dylib`: N copies of the dylib-linked mem-probe, one `librinch_dylib.so`
  and one `libstd-*.so` beside them.
- `dylib-mix`: both apps on the dylib, alternating.
- `static-same`: N processes of one static file: the multi-call binary.

**Totals are PSS + SwapPss.** The machine is never idle and swaps (17 of
23 GiB of swap in use during these runs). Swap touched few samples (SwapPss
summed over every sample is about 38 MiB, none at N = 1), but in a first,
discarded run it took half the anonymous pages of some apps, which PSS alone
read as a saving. A file page
under pressure is dropped rather than swapped and is counted nowhere, so the
file-backed column can read low, never high. "rinch code, clean" is the PSS
of the executable, `librinch_dylib.so` and `libstd` less their private dirty
pages: what sharing divides. "relocated" is those files' private dirty pages
(and their swap): the pages relocation wrote, which every process holds for
itself. "anon+swap" is everything not file-backed, so it also holds the
relocated pages and, on the software renderer, the half of softbuffer's
8 MiB `memfd` buffer that KWin shares; that is why it reads 18.2 MiB on the
dylib against 17.1 static.

MiB, min–max over three runs:

| renderer | layout | N | total | per app | file-backed | anon+swap | rinch code, clean | rinch code, relocated | runs |
|---|---|---|---|---|---|---|---|---|---|
| software | static-copies | 1 | 39.0–39.2 | 39.0–39.2 | 21.9–22.1 | 17.1 | 20.4–20.8 | 2.1 | 3 |
| software | static-copies | 3 | 112.2–115.8 | 37.4–38.6 | 20.3–21.5 | 17.1 | 19.2–20.5 | 2.1 | 3 |
| software | static-copies | 6 | 226.2–232.0 | 37.7–38.7 | 20.6–21.6 | 17.1 | 19.9–20.8 | 2.1 | 3 |
| software | static-mix | 3 | 100.7–106.8 | 33.6–35.6 | 19.1–21.1 | 14.5 | 18.2–19.9 | 1.9 | 3 |
| software | static-mix | 6 | 196.2–200.3 | 32.7–33.4 | 19.4–20.1 | 13.2 | 18.6–19.3 | 1.7 | 3 |
| software | dylib | 1 | 55.1–55.8 | 55.1–55.8 | 36.9–37.5 | 18.2 | 35.7–36.0 | 3.2 | 3 |
| software | dylib | 3 | 96.4–98.9 | 32.1–33.0 | 13.9–14.8 | 18.2 | 13.1–13.6 | 3.2 | 3 |
| software | dylib | 6 | 157.8–159.7 | 26.3–26.6 | 8.1–8.4 | 18.2 | 7.4–7.6 | 3.2 | 3 |
| software | dylib-mix | 3 | 88.4–89.9 | 29.5–30.0 | 13.7–14.2 | 15.8 | 12.8–13.0 | 3.1 | 3 |
| software | dylib-mix | 6 | 130.9–132.8 | 21.8–22.1 | 7.2–7.6 | 14.6–14.6 | 6.4–6.9 | 3.0 | 3 |
| software | static-same | 3 | 74.1–75.6 | 24.7–25.2 | 7.6–8.1 | 17.1 | 6.6–7.1 | 2.1 | 3 |
| software | static-same | 6 | 128.1–129.8 | 21.3–21.6 | 4.3–4.5 | 17.1–17.2 | 3.6–3.7 | 2.1 | 3 |
| gpu | static-copies | 1 | 52.1–56.3 | 52.1–56.3 | 32.0–36.0 | 20.0–20.2 | 24.1–24.6 | 2.1 | 3 |
| gpu | static-copies | 3 | 152.2–156.1 | 50.7–52.0 | 30.6–32.0 | 20.0–20.3 | 24.1–24.9 | 2.1 | 3 |
| gpu | static-copies | 6 | 298.0–299.5 | 49.7–49.9 | 29.4–29.9 | 20.1–20.2 | 24.5–25.2 | 2.1 | 3 |
| gpu | static-mix | 3 | 150.0–152.7 | 50.0–50.9 | 30.3–31.3 | 19.6–19.7 | 23.5–24.5 | 1.9 | 3 |
| gpu | static-mix | 6 | 288.9–292.4 | 48.2–48.7 | 28.7–29.3 | 19.5–19.5 | 23.8–24.2 | 1.7 | 3 |
| gpu | dylib | 1 | 70.3–72.7 | 70.3–72.7 | 48.9–51.5 | 21.1–21.5 | 40.9–42.4 | 3.2 | 3 |
| gpu | dylib | 3 | 128.0–133.4 | 42.7–44.5 | 21.3–23.0 | 21.4–21.4 | 14.8–15.3 | 3.2 | 3 |
| gpu | dylib | 6 | 204.9–210.1 | 34.1–35.0 | 12.8–13.6 | 21.3–21.4 | 8.1–8.3 | 3.2 | 3 |
| gpu | dylib-mix | 3 | 124.1–129.6 | 41.4–43.2 | 20.6–22.2 | 20.8–21.0 | 14.5–14.9 | 3.1 | 3 |
| gpu | dylib-mix | 6 | 198.1–202.2 | 33.0–33.7 | 12.2–12.9 | 20.8–20.8 | 7.6–7.8 | 3.0 | 3 |
| gpu | static-same | 3 | 103.0–108.0 | 34.3–36.0 | 14.1–15.9 | 20.1–20.3 | 8.5–8.7 | 2.1 | 3 |
| gpu | static-same | 6 | 173.1–178.3 | 28.8–29.7 | 8.6–9.5 | 20.2 | 4.2–4.4 | 2.1 | 3 |

Read across N for each renderer:

- **Static today, nothing is shared.** PSS per app stays at 38–39 MiB
  (software) and 50–56 MiB (GPU) whatever N is: each app's 20–25 MiB of rinch
  code is its own. Six apps cost 226–232 and 298–300 MiB. (The GPU apps'
  file-backed PSS falls a little with N because libLLVM and the Vulkan
  drivers are shared with every GPU process.)
- **The dylib costs more alone and less in company.** At N = 1 it adds
  16 MiB on software (55 against 39) and about 17 on GPU (70–73 against
  52–56). It breaks even at about two apps; at N = 3 it saves 4–6 MiB an app
  on software and 6–9 on GPU, at N = 6 11–12 and 15. Six apps: 158–160 and
  205–210 MiB, so 66–74 and 88–95 MiB less than static. The shared code an
  app carries falls from 36 MiB to 7.5 at N = 6, but the 3.2 MiB that
  relocation writes stays each app's own.
- **One file shares the most.** The multi-call layout (`static-same`) is
  below the dylib at every N: 24.7–25.2 MiB an app at N = 3 and 21.3–21.6 at
  N = 6 on software (28.8–29.7 on GPU), six apps in 128–130 and 173–178 MiB:
  about 100 and 120 MiB less than static, about 30 less than the dylib. Its
  shared code is the 20 MiB that a static app touches, against the dylib's
  36, divided the same way, and it relocates 2.1 MiB a process against 3.2.
- **Anonymous memory does not move**: 17–18 MiB on software and 20–21 on
  GPU for mem-probe, whatever the linking. Sharing code cannot touch the
  heap, the glyph atlas or the driver's state; those are `memory.md`'s and
  `memory-gpu.md`'s.

### Why the dylib costs more at N = 1

The table above puts it at 15–16 MiB of extra code PSS (35.7–36.0 against
20.4–20.8) and 1.1 MiB of extra relocation. By mapping, one dylib-linked
mem-probe on the software renderer against the static one (KiB resident;
one run in a separate session, in which the dylib's mapping read about
5 MiB lower than in all three matrix runs):

| | static mem-probe | dylib: `librinch_dylib.so` | dylib: its executable |
|---|---|---|---|
| read-only (headers, symbol tables, `.rodata`, `.eh_frame`, relocations) | 5,276 | 9,332 | 880 |
| code (`.text`) | 16,484 | 19,584 | 696 |
| relocated (`.data.rel.ro`, private dirty) | 2,132 | 2,804 | 388 |

- **About 4 MiB of symbol tables**, read by the dynamic loader to bind
  36,142 symbol relocations (15,307 static) against 57,406 exports.
- **About 3.6 MiB more code**: the dylib holds every public item of every
  crate in it (41.8 MiB of text against the 40.2 MiB mem-probe links of
  them), so what one app runs is spread over more pages, and the kernel maps
  neighbouring pages around each fault.
- **About 1.1 MiB more relocated data**, nearly all `.data.rel.ro` (2.6 MiB
  in the dylib against 2.0 MiB static, and 0.4 MiB in the dylib's
  executable): the vtables and pointer tables of everything the dylib holds,
  not only what one app reaches. The GOT differs by about 20 KiB.

These explain about 9 of the 16–17 MiB. The rest was not pinned down: the
matrix runs map about 5 MiB more of the dylib than the separate session, in
every run, and the measurement here does not say which pages.

Exporting only what the suite's apps import (a version script built from
their undefined symbols) would cut the first item; it is a build step of its
own, it needs every app known when the dylib is linked, and it fails at load
time if one is missed.

## Startup

Measured on headless runs of mem-probe (`--nodes 10`: the probe starts,
builds a 10-row document and exits), 20 runs of `LD_DEBUG=statistics` and 10
of `perf stat` each:

| | static | dylib |
|---|---|---|
| dynamic loader, total (TSC at 4.29 GHz) | 0.36–0.39 ms | 0.57–0.65 ms |
| of it relocation | 0.26–0.27 ms | 0.46–0.50 ms |
| symbol relocations / relative relocations | 15,307 / 41,241 | 36,142 / 42,794 |
| user instructions, whole run | 291.3 M | 319.5 M |
| task clock, whole run | 19.2 ms | 22.5 ms |
| page faults, whole run | 2,089 | 2,613 |

`perf record` puts the 28 M extra instructions in `ld-linux-x86-64.so.2`,
and within it in symbol lookup: `_dl_lookup_symbol_x` and `do_lookup_x` grow
from about 4 M instructions to about 31 M, while `__tls_get_addr` is not among
its top functions. That is more than `LD_DEBUG`'s 0.2 ms of extra startup
relocation can hold, so part of it is lookups after startup: modules loaded
later with `dlopen` (GTK's, GIO's) search the global scope, which now holds
the dylib's 57,406 exports. A few milliseconds per process start; the panel
and the notifications start once a session.

## Runtime

`perf stat -r 5` user instructions over headless work (cycles are not
compared: the machine was loaded):

| workload | static | dylib | difference |
|---|---|---|---|
| `--text-residency text` (shape, lay out and paint 3,000 paragraphs) | 12,266.9 M | 12,289.1 M | +0.18% |
| `--high-water 20000` (build, lay out, paint and free 20,000 rows, three times) | 72,052.3 M | 71,597.4 M | −0.63% |

There is little to lose: rinch's release profile has no LTO and 16 codegen
units, so a static build inlines across crates only what is generic or
`#[inline]` (and small functions rustc marks inlinable), and those are still
instantiated in the app against the dylib. Calls from the app into the dylib
go through the PLT, but the app's own code is thin. `thread_local!` in a
dylib uses the general-dynamic TLS model (`__tls_get_addr`; the dylib carries
68 `DTPMOD64` relocations) where an executable uses local-exec, and the
reactive runtime and rinch-dom's registries are thread-locals; that cost is
inside the counts above, which moved less than 1%. What does not show here
is LTO, which (a) rules out.

## Packaging, if a dylib were shipped

- **Naming.** A Rust dylib has no ABI check at load time beyond symbol
  names. Symbols carry the crate's `-C metadata` hash, which depends on the
  package, its version, features and profile, not on the source: rebuilding
  rinch after a code change keeps every symbol name, and an executable from
  the old build loads the new `.so` and runs with the old struct layouts in
  its inlined code. The file must therefore be named by its build, for
  example `librinch-<hash of the build>.so` with that `SONAME` (a link
  argument of `rinch-dylib`'s own build script), so an executable names the
  exact file it was linked with and fails to start against any other.
  `libstd-<hash>.so` is already named this way, by the toolchain.
- **Finding it.** `RUNPATH` `$ORIGIN/../lib/rinchdesk` set at link time
  (`-Wl,-rpath`, from each app's `build.rs` as in the prototype), never
  `LD_LIBRARY_PATH` (a session started by `isolated-session.sh` does not
  pass it on, nor does a `.desktop` launch) and never `patchelf` afterwards.
  The toolchain's `libstd-<hash>.so` ships beside it.
- **Debug and release** each need their own dylib and their own apps; one
  never loads the other's. A dylib does not make development faster here:
  relinking `hello-rinch-dom` after touching `main.rs` took 1.5–3.7 s static
  and 1.5–1.9 s on the dylib (release, two runs each).
- **Flatpak.** Each Flatpak has its own `/app`, so apps in different
  Flatpaks share nothing unless the library is a runtime or an extension of
  its own; rinchdesk's panel and launcher are session components, which are
  not Flatpaks anyway. One package (a `.deb`, an image's `/usr`) holding the
  suite is where either (a) or (c) shares.
- **Android** loads each app as its own `cdylib` from its own APK, and apps
  share no libraries outside the system's. Nothing to gain; Android stays
  static.
- **macOS** bundles carry their own frameworks, signed with the app; sharing
  needs a framework installed outside the bundles. rinch does not ship on
  macOS now (`windowing-layer.md`).
- **`rinch::` re-exports.** An app that uses `rinch::wgpu`, `rinch::vello`
  or a crate inside the dylib under the same version and features gets it
  from the dylib, as mem-probe gets `rinch-dom` and `parley`. An app that
  depends on a different version of such a crate links a second copy
  statically, and its types do not meet rinch's (as today). A suite must
  take its heavy crates through rinch's re-exports or the workspace's own
  versions.

## Other things processes could share

Measured on the same runs (`smaps`):

- **Fonts are already shared.** System fonts are mapped from their files
  (Arial's PSS in one app: 9–19 KiB), and fontconfig's caches in
  `/var/cache/fontconfig` are mapped too (under 0.3 MiB of PSS in all).
  A font an app bundles as `&'static` bytes (`FontData::from_static`,
  `include_bytes!`) is wrapped in a `Blob` without a copy, so it stays in the
  file's `.rodata`: shared between processes of one file, which (c) gives a
  suite for free.
- **The GPU driver's pipeline cache** is shared on disk: Mesa's shader cache
  (`$XDG_CACHE_HOME/mesa_shader_cache`) serves every process, so only the
  first process after a Mesa update compiles cold (`memory-gpu.md`). The
  compiled pipelines in memory are each process's own; sharing those needs
  one GPU process, not a shared library.
- **libLLVM and the Vulkan drivers** (65 MiB resident in a GPU app) are
  shared with every Mesa user already; a rinch app's PSS of them falls as
  more GPU processes run, whatever rinch links.
- **Theme data** (the generated CSS variables, the component styles) is
  built on each process's heap at start, from strings in the binary's
  `.rodata` (shared under (c)). Its heap size was not measured here; the
  anonymous column above, 13–21 MiB per app, is the ceiling on everything a
  process builds for itself.
- **The glyph atlas** is each process's own rasterized glyphs (up to its
  budget; `memory.md`). Sharing it between processes would need shared
  memory and cross-process invalidation; the saving is bounded by what
  several apps draw in the same faces and sizes. Not pursued.

## Reproducing

On the prototype branch `shared-rinch-dylib`:

```text
cargo build --release -p mem-probe -p hello-rinch-dom
CARGO_TARGET_DIR=target-dylib cargo build --release -p mem-probe -p hello-rinch-dom \
    --features mem-probe/shared-rinch,hello-rinch-dom/shared-rinch
examples/mem-probe/shared/run.sh OUTDIR target target-dylib 3
python3 -I examples/mem-probe/shared/summary.py OUTDIR
```

Build both in one invocation each (see feature unification above), and do
not rebuild either target dir while `run.sh` runs: it copies each app from it
the first time a layout uses it. `MESA_SHADER_CACHE_DIR` is set to a fixed
directory so GPU starts are warm (`memory-gpu.md`).
