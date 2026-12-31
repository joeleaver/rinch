# Rendering backends, damage, scrollbars, viewport holes

Read this page when your task touches: the painters, damage/dirty regions, software caches, GPU partial frames, scrollbars, viewport holes.

Moved verbatim from `CLAUDE.md` on 2026-10-22 (the index there points here). New mechanism notes for this area go on this page, not in `CLAUDE.md`. A code comment that cites a `CLAUDE.md` section by name means a section now on one of these pages: `grep -rn '<name>' docs/internals/`.

## Features

### Rendering Backends

Rinch has two rendering backends. Every desktop build carries the software one;
the `gpu-renderer` feature (which `gpu` implies) adds the GPU one, and the window picks between them at run time.
`gpu` is one of `rinch`'s default features (`default = ["desktop", "gpu"]`, 2026-11-24); the workspace dependency
is declared `default-features = false`, so a workspace member names `gpu` to get it:

| Backend | Feature | Renderer | Presentation |
|---------|---------|----------|--------------|
| **GPU** | `"gpu"` (a default) | Vello + wgpu | GPU compositing |
| **Software** | (always on desktop) | tiny-skia | softbuffer |

Set in `Cargo.toml`:
```toml
# GPU, with software as the fallback and on request:
rinch = { workspace = true, features = ["desktop", "gpu"] }
rinch = { version = "…" }  # outside the workspace: the defaults

# Software only:
rinch = { workspace = true, features = ["desktop"] }
rinch = { version = "…", default-features = false, features = ["desktop"] }
```

A software-only build is the opt-out for a small tool: it leaves out the GPU
shell, `rinch-renderer`, tokio and the wgpu code only the GPU renderer reaches
(measured 2026-11-24 on `hello-rinch-dom`, release, stripped: the software-only
binary is 31.4 MB against 39.3 MB with the GPU renderer, and the GPU build's
release build took about 276 s longer), and opens no GPU device at
run time. It still compiles wgpu and Vello: `rinch-dom` depends on `vello`
unconditionally (its `Scene` is the display list), and Vello's default
features bring wgpu. A GPU build stays
off the GPU with `RINCH_RENDERER=software|cpu` or `App::renderer(Renderer::Software)`.
CI covers both: the software-only `rinch` lines say `--no-default-features`
(`.github/workflows/landing.yml`'s `feature-gated` test shard (`rinch`'s sets), and `ci.yml`'s
crate-scoped clippy step and `check-macos`), and `--workspace` and `test-gpu` run the GPU half.

On a `gpu-renderer` build, `App::renderer(Renderer)` chooses (`shell/renderer.rs`):
`Renderer::Auto` (the default) creates the GPU renderer when the window opens
and presents with software, logging a warning, when the GPU will not start (no
surface, adapter or device, or a validation error while configuring them);
`Renderer::Gpu` panics instead; `Renderer::Software` never touches wgpu. The
`RINCH_RENDERER` environment variable (`auto`, `gpu`, `software`, or `cpu` as
an alias of `software`; trimmed, any case) overrides the app's choice; an empty
value is ignored and an unrecognised one is logged and ignored. **An app that
configured the device itself (`gpu_config`, `external_gpu`) always presents on
the GPU**: it gets no fallback (a GPU that will not start panics), and a
`Software` choice — the app's own or a user's `RINCH_RENDERER=cpu` — is logged
as a warning and ignored (`renderer::tries_gpu`), because its pipelines need
the device `gpu_handle()` hands it. Everywhere else `gpu_handle()` is `None`
for the whole session while software presents. Whether the GPU compositor is
presenting is a run-time question on a `gpu-renderer` build
(`renderer::gpu_presenting()`), never `cfg!(not(software_shell))`.

**Every GPU renderer names its adapter (#2436).** `WgpuRenderer::try_new_transparent`
logs, at `info`, the backend, surface format, adapter name, driver, driver info and
device type (`renderer::adapter_report` builds the message, `log_adapter` logs it),
and warns when the device type is `Cpu`: a software Vulkan driver such as lavapipe,
which is what wgpu is left with where the GPU cannot present (headless sway on
pixman, a VM without passthrough), costs many times rinch's own software renderer,
and the warning names `RINCH_RENDERER=software`. wgpu itself names the adapter only
at `debug`.

**`Auto` declines a software adapter (#2436).** Where `on_gpu_failure` would fall
back (`Renderer::Auto`, no app-configured device), `renderer::adapter_use` declines an
adapter whose device type is `Cpu` (lavapipe; WARP, which wgpu's DX12 backend reports as
`Cpu` from `DXGI_ADAPTER_FLAG_SOFTWARE`; Metal never reports it). `try_new_for` asks it
right after `request_adapter`, before the device, the surface configuration or Vello's
pipelines, and returns `GpuStartError::DeclinedCpuAdapter`; `start_gpu_renderer`
presents with software and warns with `renderer::declined_adapter_warning`, which names
the adapter, says that GPU frames will not run and `gpu_handle()` is `None`, and names
`RINCH_RENDERER=gpu` / `Renderer::Gpu`. rinch's adapter choice ranks `Cpu` adapters last
(below), so being offered one means no hardware adapter can present to the surface. `examples/wayland-bar`
under headless sway (pixman), start to exit of a short scripted run: 33.6 G instructions
on lavapipe before, 2.0 G after (1.9 G with `RINCH_RENDERER=software`). The `test-gpu (lavapipe)` fixtures
build their own device and set `gpu_presenting` themselves, so they never pass through
this decision. `WgpuRenderer::try_new` / `try_new_transparent` (public) use any adapter,
as `Renderer::Gpu` does. **Android is excluded on purpose**: the rule needs a way to insist on
the GPU, and Android has no renderer choice (`shell::renderer` is desktop-only), so its
shell keeps any Vulkan adapter it gets, a `Cpu` one (an emulator's SwiftShader) included.

**Which GPU: the system's, not the discrete one (#3364).** rinch's own desktop device
goes on the adapter `gpu_preference::request_adapter` picks: every adapter the
instance enumerates that can present to the window (all of them for a hidden window's
`try_new_offscreen`), ranked by `gpu_preference::choose` under the resolved
`GpuPreference` (`RINCH_GPU_PREFERENCE`, else `App::gpu_preference`, else `System`).
`System` keeps the platform's order and takes the first hardware GPU (integrated or
discrete), then `Other`, `VirtualGpu`, `Cpu`. The order is the policy: Mesa's
`VK_LAYER_MESA_device_select` lists the compositor's (or X server's) GPU first and
honours `DRI_PRIME` (a headless or nested compositor can change that order: the
headless KWin of `memory-gpu.md` lists the iGPU first on a desktop whose session uses
the discrete GPU); DXGI, and recent Vulkan loaders, usually follow Windows' per-app
GPU setting.
On macOS `System` is `LowPower`, because Metal's list has no such order. Before #3364
rinch asked wgpu for `HighPerformance`, whose sort by device type put the discrete GPU
first and overrode both: on a hybrid laptop every window woke the discrete GPU, held it
awake, and drew each frame there to be copied to the integrated GPU that presents. On a
desktop whose discrete GPU drives the display (RX 9070 XT + 9950X3D iGPU, Mesa 26.2)
device-select lists it first, so `System` still picks it, where `LowPower` would have
picked the iGPU. rinch does not use `request_adapter(PowerPreference::None)`, which
also keeps the order, because without device-select Vulkan lists ICDs alphabetically
and lavapipe (`lvp`) can come first. Neither the preference nor the variable counts as
configuring the device (`GPU_INIT` stays unset), so `Auto`'s software fallback and
`RINCH_RENDERER` still apply. An `external_gpu` device ignores it (the app chose the
adapter). On the web, `web_gpu::set_gpu_preference` maps it to WebGPU's
`powerPreference` (`System` sends none and the browser chooses); Android, with one GPU,
keeps `HighPerformance`.

**Painting and presenting are apart (#3894, stage P1 of
`docs/design/interface-threads.md`).** `WgpuRenderer` (`shell/desktop/`) paints:
it owns Vello, the UI texture, the partial-frame target, the split slices and
the frames in flight. `WindowPresenter` (`shell/presenter/`) owns the window's
`wgpu::Surface`, its configuration and present modes, the compositors, the
composited texture and the frame pacing, and is the only desktop code that
calls the surface (`presenter::tests` scans for that) once the event thread has
made it (`event_host::platform::gpu_surface`). Between them goes a
`UiFrame`: the UI texture, the base colour, the layers and a `SplitSnapshot`
(the kept slices, shared by `Arc`, and the textures drawn between them). It is
owned and `Send`, checked at compile time. `WgpuRenderer::present` makes it and
calls `WindowPresenter::present` in line, on the same thread, with a
`FrameWork`: the frame's unsubmitted encoder, which the composite shares
(#2688). The answer (`Done`) says whether the frame was presented, held or
skipped, and which submission ended it. In line, the frame holds the
renderer's own UI texture, not a copy, so it must be presented before the next
frame is painted.

**Present mode and vsync (#2095).** `surface_configuration` resolves the present mode
itself (`choose_present_mode`, `shell/desktop/present_mode.rs`) rather than passing wgpu's
`AutoVsync`, so the shell can say what the surface does: vsync on is
`FifoRelaxed` where offered, else `Fifo` (what `AutoVsync` picked before);
off is `Immediate`, else `Mailbox`, else `Fifo` (`AutoNoVsync`'s order). The request lives in `rinch::window` (`VSYNC_OFF`, any thread;
`App::vsync` stores it before the loop); a renderer reads it when it is made,
so a hide/show re-creation and the DevTools window take it. `set_vsync` while
the loop runs sends `RinchNativeEvent::ApplyVsync`; `RinchRuntime::apply_vsync`
calls `WgpuRenderer::set_vsync` on the main and DevTools renderers (an
uncapped main window beside a FIFO DevTools window that repaints with it would
be paced by the DevTools present), publishes, and requests a redraw of both.
`set_vsync` only sets the presenter's `config.present_mode` and a `reconfigure` flag
(`retarget_present_mode`: no flag when the mode is unchanged); `present()`
configures the surface before `get_current_texture`, so no surface texture is
held when it changes, and `resize` (which configures anyway) clears the flag.
The UI texture, `UiTextureState`, the split slices and Vello's in-flight frames
(`check_frames`, #2077) are untouched: the next present copies the UI texture
as it stands. What the app reads: `set_vsync` answers from `PACING`, the main
window's `PacingOutcomes` (both answers, computed from the surface's present
modes when its renderer is made: `renderer_started` / `note_renderer_pacing`
at create and show; `UNSUPPORTED` for the software renderer; `None`, read as
`Pending`, while hidden and after shutdown, `clear_pacing`), and
`rinch::window::presentation()` is a thread-local signal the runtime
republishes on each of those — so it is UI-thread only; off it, a thread
reads its own `Pending`. `rinch::window::vsync()` reads a thread-local signal
too (for subscribing) and answers the `VSYNC_OFF` atomic: `set_vsync` updates
the calling thread's copy, and `publish_pacing` the UI thread's, so an
off-thread request reaches UI readers when the shell applies it. The shell
reads the request with `vsync_requested()`, which subscribes nothing.
Experimental features are never requested as optional ones
(`device_features` subtracts `Features::all_experimental_mask()`; wgpu
refuses them without an `ExperimentalFeatures` opt-in, as Android's shell
already handles). The frame loop itself is unchanged: it
paints on request (`AboutToWait`, render-surface pacing, input), so with an
uncapped mode a continuous surface draws back to back and an idle window
still waits (`ControlFlow::Wait`). Software (softbuffer)
has no present mode; Android presents `Fifo` and does not read the setting.

**GPU presents on Wayland are paced by frame callbacks (#2669,
`shell/frame_pacing.rs`).** A `Fifo` present on Wayland (Mesa's Vulkan WSI;
EGL at swap interval 1 alike) waits inside the driver, on the main thread, for
the previous frame's `wl_surface.frame` callback, and a compositor answers it
only while it shows the surface. A second present to a surface it does not
show (a layer surface under another on overlapping outputs, a toplevel on a
workspace not shown, a minimised window on some compositors) never returned,
and every window of the app stopped. Now `WindowPresenter::present`, for a
Wayland surface in `Fifo`/`FifoRelaxed`, calls `Window::pre_present_notify`
just before `queue.present`: winit's own frame callback rides the driver's
commit, and the compositor answers both together. winit then holds the
window's `RedrawRequested` until it arrives (`FrameCallbackState::Requested`
in the winit fork's event loop) and keeps a redraw requested meanwhile, so
the next present cannot wait and no redraw is lost; a starved surface simply
stops being presented to, and resumes when its callbacks do. The presenter's
`FramePacing` (the window, from `pace_by` in `paint_gpu` and
`paint_devtools_gpu`) keeps a `FrameGate`: `awaiting` is set by a paced
present and cleared at the top of the `RedrawRequested` arm, and a present
while it is set (one that did not come from a `RedrawRequested`, such as a
debug screenshot) is held (`PresentStep::Hold`): the frame stays in the UI
texture and a redraw is requested. `detach_surface` and a new window reset
it. Not paced: `Mailbox`/`Immediate` (they never wait, and pacing them would
cap `set_vsync(false)`), a compositor offering `wp_fifo_v1` by default
(see below), X11, Windows and macOS (`pre_present_notify` is a
no-op there, so no callback is requested; presents as before), the software
renderer (paced separately, below), and #2633's
prepare (no surface, so `present` returns before the gate). Pins:
`frame_pacing::tests`. The stall itself was reproduced in a headless sway
(two outputs at one position, a background layer surface on each, and a
toplevel moved to a workspace not shown), see the PR for #2669.

**The software renderer is paced to the display too (#3317,
`shell/soft_pacing.rs`).** softbuffer has no vsync, so before this a running
animation presented as fast as the loop could turn (about 194 fps and a whole
core on a 144 Hz display). Two ways, the window's software renderer's
(`SoftbufferRenderer::paced_by_interval`, false on Wayland; a window's first
frame, before it has one, is not held), kept per OS window (`WindowPacing::of`,
fresh for a new window id):
- **Wayland: frame callbacks.** `Presenter::present_pixels` calls the
  target's `request_frame_callback` (`SoftSurface`: `pre_present_notify`)
  just before `present`, so winit holds the next `RedrawRequested` until the
  compositor answers, exactly as for GPU presents above. A held redraw costs
  winit at most one extra loop turn (its `request_redraw` pings only when no
  redraw is pending), so nothing spins.
- **X11, Windows, macOS: the monitor's refresh interval.** `pre_present_notify`
  is a no-op there. Holding a frame inside `RedrawRequested` would spin, since
  `AboutToWait` ticks the animations and asks again at once; so the gate holds
  the frame *request*. `AppAction::RequestRedraw` and the app-wake path in
  `app_handler.rs` go through `ShellWindow::request_frame`
  (`rinch_runtime/frame_requests.rs`): a frame due later is remembered
  (`FrameRequest::Later`), `tick_caret_blink` folds its due time into the
  loop's `WaitUntil` and `release_due_frame` requests it then. Frames are due
  on a grid one interval apart (`SoftPacing::presented`: a late present moves
  the grid, an early one keeps it), the interval from
  `current_monitor().current_video_mode().refresh_rate_millihertz()`, read
  again each second (a window moved to another monitor), 60 Hz without one.
- **Occlusion.** `WindowEvent::Occluded(true)` (macOS; X11 only from
  `VisibilityNotify`, which a compositing window manager never sends as
  obscured; win32 sends none)
  drops app frame requests and remembers that one was missed;
  `Occluded(false)` requests it.

Not paced: the shell's own one-off redraws (a resize, an expose, a debug
screenshot, a shortcut, DevTools hover), a `RenderSurface`'s own
`request_repaint`, and the GPU renderer (its own pacing above). Pins:
`soft_pacing::tests` (fake clock and a fake callback source). Measured on a
144 Hz KDE Wayland display with `mem-probe keyframes` (release): Wayland
560–620 fps at 100% CPU → 142.4–144.0 fps at 28–34%; X11 (XWayland) 338–502
fps at 81–90% → 143.9–144.0 fps at 29–38%. The CPU left is the frame's own
paint and style cost.

**fifo-v1 (deskrinch's KWin measurement on #2674).** KWin 6.6 offers
`wp_fifo_v1`; Mesa 26 then paces `Fifo` with `set_barrier`/`wait_barrier` and
requests no frame callback, so the stall cannot happen there, while KWin does
stop answering a hidden window's callbacks. Pacing by callbacks on top added a
second wait per frame: a visible window's presents fell from 48.5/38.9 to
24.7/27.9 per second (debug build). So `paces(wayland, fifo_v1, mode)` decides
per surface at `pace_by`: `WaylandFramePacing::Auto` (default) paces only
without `wp_fifo_manager_v1` in the registry (sway 1.11 and labwc have none);
`On`/`Off` force it. The mode is `App::wayland_frame_pacing` /
`set_wayland_frame_pacing`, under `RINCH_WAYLAND_FRAME_PACING`. Whether the
global exists is read once in `can_create_surfaces` (`note_compositor`) from
the winit fork's `ActiveEventLoopExtWayland::wayland_globals`, the registry
winit already bound (what `window_roles_of` reads for #2659): no extra
connection or roundtrip, and no new fork API. Known gap of `Auto`: a driver
that does not use fifo-v1 although the compositor offers it (a Mesa older than
its support, or a driver without it) is not paced, and can stall as before;
`On` covers it. Pins: `frame_pacing::tests::auto_paces_only_without_fifo_v1_and_on_off_force_it_2669`,
`fifo_v1_is_read_from_the_registry_interfaces_2669`.
Pins: `pacing_and_features_tests` (`shell/desktop.rs`, including the
`apply_vsync_to` fan-out over fake surfaces),
`window::tests::set_vsync_answers_what_the_surface_will_do`,
`rinch_runtime::main_window::window_restore_tests::the_runtime_publishes_its_windows_pacing_2095`
(renderer start, apply, hide and shutdown without a surface). Not pinned by
a test: the reconfigure call in `present()`, and the call sites in
`create_window`/`show_window` (they need a real surface); the uncapped
frame rate itself was measured by hand (`gpu-device-config`,
`RINCH_GPU_MODE=frames RINCH_MEASURE_FRAMES=N`), as no CI job has a window.

**Command encoders, frames in flight (#2688).** wgpu-core keeps every hal
command encoder it makes in `CommandAllocator::free_encoders`, a stack it
never trims, and an encoder goes back on it only when a submit's or a poll's
`maintain` finds its submission done. wgpu-hal resets each encoder's
`VkCommandPool` without `RELEASE_RESOURCES`, so the driver keeps each pool at
the longest stream it has held: on RADV 1.3 MiB of GTT for a short stream,
3 to 4 MiB once it has held a Vello frame's. A process keeps (most encoders
ever alive at once) x (their peak sizes). Two things rinch controls:
- **How many.** `gpu_frames_in_flight::FramesInFlight` (one per
  `WgpuRenderer` and per `RinchOverlayRenderer`): `begin` waits
  (`PollType::Wait`, 1 s limit, then goes ahead) until fewer than
  `gpu_frames_in_flight()` frames are unfinished, else polls; `end` records
  the frame's last `SubmissionIndex` (the composite's; the overlay's own
  encoder, after Vello's, with a partial frame's copies and the split
  composite, or an empty `queue.submit(None)`: Vello does not return its index). Default 2, `App::gpu_frames_in_flight` /
  `set_gpu_frames_in_flight`, `RINCH_GPU_FRAMES_IN_FLIGHT` over both, 0 = none;
  one process-wide setting. The overlay's last submission comes after
  everything the host has submitted, so in an embedding host it also caps the
  host's own frames in flight.
  Every exit from `present` that does not present (no surface, a held
  frame, an acquire that fails) still submits the frame encoder when the
  frame rendered: a partial frame's copies are in it, and the next present
  of the UI texture shows them.
  An idle window's frame uses four (the frame encoder, Vello's, wgpu's
  pending-writes encoder in flight with Vello's uploads and its replacement);
  each further frame in flight adds three. The overlay's whole frame uses
  three (no encoder of its own, since Vello renders into the host's texture)
  and each further one adds two; with a partial frame, or a whole one kept
  apart (#3933), it is the window's four and three, for the encoder with the
  copies. A viewport's composite adds one more: its uniform buffers are
  mapped at creation, which wgpu uploads through the pending-writes encoder,
  so a submission after Vello's takes a second one along. That is why the
  overlay's copy with no viewport split is a texture copy and not a
  compositor pass.
- **Which ones hold Vello's stream.** `WgpuRenderer::begin_frame` takes the
  frame encoder *before* Vello takes its own, and a partial frame's copies go
  into it (`render_partial_into`) with the composite: one submission after
  Vello's, not two. A frame then pops in the order the last frame pushed
  (frame encoder, Vello's, pending-writes), so Vello's stream stays in one
  encoder. Taken after Vello (the old order), Vello got a different encoder
  each frame and the driver grew every pooled encoder to Vello's size: the
  offscreen probe climbed 11.8 MiB over five idle frames, now 1.3 MiB once.
  This is only as stable as the pop/push order: anything else that takes an
  encoder between frames (wgpu's own submission in `Queue::present` when it
  has to transition or clear a swapchain image, which a window does on its
  first presents; a `RenderSurface`'s submissions; a frame of another shape)
  moves the order, and another encoder grows. Measured on RADV in a headless
  sway: `examples/wayland-bar` (1 Hz) 31.8-32.6 MiB before, 25.9-28.2 after;
  the rest needs wgpu (trimming the free list, or resetting pools with
  `RELEASE_RESOURCES`).
Pins: `app/tests/gpu_encoder_pool_2688_tests.rs` (`gpu_`: hal encoder counts through
wgpu's `counters` feature, a dev-dependency, the window's and the overlay's
pending frames against the limit, and a held partial frame drawn by the next
present; `_probe_2688`: RADV GTT, by hand),
`tests/main_thread/embed_frames_in_flight_2688.rs`.

Both use the same `Painter` trait (`crates/rinch-dom/src/paint/painter.rs`):
- `VelloPainter` — records commands into `vello::Scene`
- `TinySkiaPainter` — rasterizes directly to RGBA pixmap

**GPU antialiasing is area coverage (#2286 stage 1a).** Every Vello render of a
window or overlay scene reads `crate::gpu_antialiasing::scene_aa()` and every
renderer is made with `scene_aa_support()` (`crates/rinch/src/gpu_antialiasing.rs`):
`desktop.rs`'s window and offscreen renderers, `render_ui` and `render_partial`,
`split_frame::render_slice`, `embed/overlay.rs`'s `RinchOverlayRenderer`, and the test
oracles that stand in for them. The default is `AaConfig::Area`; it was `Msaa16`
on the desktop and the embed overlay until #2286 (Android was already `Area`, and
`android_runtime.rs` keeps its own constant and ignores the option). The mode is
`App::gpu_antialiasing`, `rinch::set_gpu_antialiasing` or `RINCH_GPU_AA`
(`area`/`msaa8`/`msaa16`, over the app's), and is latched by the first renderer
made, since a Vello renderer has the pipelines of the modes in its `AaSupport`
only (a renderer made with `area_only()` cannot render `Msaa16`; a later set is
logged and ignored). Why: Msaa16 gave text edges at most 15 partial levels
(#2286's probe: mean coverage error to FreeType 0.049 against Area's 0.041), and
its fine pass (`fill_path_ms`, workgroup atomics and barriers per fill) cost
37.7 ms for a 1280×800 page of 13px text on lavapipe against 24.8 ms for Area's
pure-ALU `fill_path`; on an Adreno 619 the whole frame was 58 ms against 17. MSAA stays
selectable for a path that overlaps itself: area coverage sums a path's signed
area per pixel, so a self-crossing stroke or overlapping contours (variable
fonts) shade an edge pixel by the sum, where MSAA counts the samples the union
covers. It is not a fix for seams between separate abutting paths: Vello
blends each path with its own coverage in both modes (`fine.wgsl`, the blend
after the fill), and the #2286 review measured those seams about equal under
tiny-skia, Msaa16 and Area. (#2286's probe: ≤ 81 pixels of abutting cells,
borders and rounded grids differed from Msaa16 by more than 8/255, none by more
than 32, at scales 1, 1.25 and 1.5.) The MSAA even-odd race below matters wherever
MSAA renders: an app that selects it, and the exact-comparison fixtures. Pins: `gpu_the_window_draws_text_with_area_coverage_2286`
(`app/tests/gpu_text_aa_2286_tests.rs`, CI's `test-gpu`: more than 64 distinct partial
levels in a text window, where Msaa16 has at most 15), and
`gpu_antialiasing::tests` (the env and request order, one mode's pipelines).
`text_aa_cost_probe_2286` (same file, skipped by name in CI) times both modes.

**An area-coverage render is not repeatable on a parallel GPU (±1/255).**
`path_count.wgsl` hands each tile's segments their slots with `atomicAdd`, so
their order in the tile changes from run to run, and Area's `fill_path`
(`fine.wgsl`) sums their float area contributions in that order: two renders of
one scene differ by 1/255 here and there (the #2286 review: a dense page
differed in 16 of 16 runs, up to 429 channels; Msaa16, whose coverage is an
integer count of samples, differed in 0 of 16). This holds on any GPU that runs
the segments in parallel, lavapipe included. So **exact pixel comparisons
between two renders are pinned to Msaa16**: in `rinch`'s own test build
`scene_aa()` is a per-thread mode that defaults to `Msaa16` (and every renderer
`scene_aa_support()` makes has every mode), which keeps the damage, cull,
clip-group, split and base-layer fixtures exact and keeps MSAA covered; the
area fixtures pin `GpuAntialiasing::Area` with `TestAa::pin` and compare within
1/255 (2/255 where an inversion's rounding adds another). The embed integration
tests (`tests/embed_*`, built against the non-test library) call
`rinch::set_gpu_antialiasing(Msaa16)` before their first renderer. A new
fixture that compares two GPU renders exactly must not pin Area.

**Text rendering policy (#2286 stages 1b and 1c).** `rinch_dom::paint::text_rasterization`
holds the app's `TextRasterization` (`antialias`, `hinting`, `stem_darkening`, each
`Auto` by default; `#[non_exhaustive]` with setters, so stages 2 and 3 add
fields — the subpixel order and LCD filter, a contrast curve), the OS's
`SystemTextSettings`, and their resolution, `ResolvedTextRasterization`. The resolved
policy is a thread-local (`thread_policy()`), filled on a thread's first glyph
run from the source the facade installs (`rinch::text_rasterization::set_text_rasterization`,
called by `App::run`/`run_android`, resolves the app's choice against
`system_text_settings()`); without a source, as in every test, it is the default
resolved against nothing (grayscale, hinted, darkening 0.10 px). Tests override
it per thread with `set_thread_policy`/`reset_thread_policy`, so parallel
tests do not see each other's. Both leaf painters read it in their glyph draw —
`vello_painter::glyphs::encode_glyphs` and `TinySkiaPainter::draw_glyphs` — so every
caller of `draw_text` (text, shadows, tooltips, the editor) gets it without a
parameter:
- **hinting**: the run's `hint` is ANDed with `policy.hint()` (off only for
  `TextHinting::None`; both painters have one hinted mode).
- **stem darkening**: `darkening_for(colour, device font size)` — only a solid
  brush, judged by the text colour alone (Skia keys its contrast LUT the same
  way; paint does not know the backdrop): sRGB luma × alpha ramps 0.5 → 0.85,
  full up to 24 device px per em, none from 64, × the policy's amount (0.10 px
  per side by default), quantised to 1/64 px so the glyph caches see few
  values. Vello gets it as `DrawGlyphs::font_embolden` (`kurbo::expand_path`,
  the amount on every side; Vello's glyph cache keys on it). tiny-skia gets
  swash's `Render::embolden` with the offset `glyph_atlas::embolden_offset`
  gives, `(-a, -a)`: swash's embolden (FreeType's `EmboldenXY` without the
  halving) is an even expansion by `a` plus a move of `(a, a)` up and right,
  so a glyph grows by `2a` at the right and the top and none at the left and
  the bottom, and the offset moves it back. Measured on the stems of `l`
  (#2296): with the offset the left and right edges each move out by `a`.
  Stage 1 moved it back down only, which left every darkened (and, later,
  faux-bold) mask `a` to the right of Vello's centred `expand_path`; its
  test measured the ink's centre over mixed text, where an even band also
  moves the centre (by about 0.06 px for that text, towards where the outline
  is longest) and the two happened to cancel within 0.04 px. The amount is in
  the atlas key (`embolden_bits`, the image-space amount's bits). A face with colour
  outlines asks for the COLR glyph without the offset first (COLR glyphs are not
  emboldened by swash). Why: sRGB-encoded blending gives light-on-dark text
  0.73–0.79 of its linear-light weight against 1.21–1.27 dark-on-light; 0.10 px
  **The amount is in device pixels under any transform** (#2286 review):
  `run_darkening_px(brush, font_size, transform)` judges the run at
  `font_size × device_scale(transform)` (√|det| of the linear part), and each
  painter converts it to its outline space. Vello hints a uniform-scale run at
  device size (it folds the scale into the font size in
  `vello_encoding::resolve`), so it takes the device amount there and the
  device amount over the scale otherwise; tiny-skia rasterises at `font_size`
  and scales the image, so it always takes the amount over the scale. Before,
  both judged the unscaled size, and under `scale(2)` Vello grew 0.094 device px
  and tiny-skia 0.19. **Blurred `text-shadow` masks** (`text_shadow::masked::draw_masked`)
  rasterise their copy in the shadow's colour at full alpha, so a black shadow
  is not darkened and a light one is, as unblurred shadows and the kernel of
  copies already were (the copy used to be white, so every blurred shadow was
  thickened); `CallHasher::draw_glyphs` keys the mask on the run's darkening and
  hinting, not its colour. **Light-grey text on a light background is
  darkened too** (the light theme's placeholder, `#adb5bd` on white): the
  policy reads the text colour only, as Skia's does.
  lifts it to 0.93 (#2286 §5). Pins: `crates/rinch-dom/tests/it/text_and_fonts/stem_darkening_2286_tests.rs`
  (software: with `Off` the white row is the black row's exact inverse; on, it
  carries 8–35% more ink, the black row is byte-identical, the ink's centroid does
  not move; Vello: the encoded `font_embolden` and `hint` per run, and under
  `scale(2)` and `scale(2) rotate(90deg)`; tiny-skia under `scale(2)` against
  the same device size unscaled; a black blurred shadow unchanged, a light one
  darkened and cached apart),
  `gpu_light_text_is_darkened_and_off_turns_it_off_2286` (the same on lavapipe),
  and the module's unit tests.
- **synthetic bold and italic** (#2296): below.

**Synthetic (faux) bold and italic** (#2296). Parley marks a run set in a weight
or a style its family has no face for (`Run::synthesis()`: `embolden()` when the
weight asked for is over the face's by more than 200, as for `bold` in a
family with only a regular face; `skew()`, 14 degrees, for `italic` with no
italic face or axis). `paint::text::draw_text` hands both to the painter as a
`painter::GlyphSynthesis` (`Painter::draw_glyphs`'s fourth argument, which was
`glyph_transform: Option<Affine>`): `embolden`, px per side in the run's own
units, and `skew`, `tan(angle)`. Before #2296 only the skew was read, and only
the Vello outline path applied it: no painter emboldened, and the software
painter drew faux italics upright.
- **The amount is Chrome's**: `text_rasterization::synthetic_bold_px(css
  size)`. Skia draws fake bold by stroking the outline as it fills it, with a
  stroke `size × k` wide, `k` 1/24 of the em up to 9px, 1/32 from 36px, linear
  between (`kStdFakeBoldInterpKeys`/`Values` in `SkScalerContext`); each side
  moves out by half. Measured in Chrome 156 on Linux with Inter registered as
  its regular face only: an `l`'s stem grew 0.401 px at 9px, 0.660 at 16px,
  0.866 at 24px, 1.124 at 36px, 1.498 at 48px, 3.004 at 96px (em/22.4, /24.2,
  /27.7, /32.0, /32.0, /32.0), centred (its left edge moved left by half, its
  top and bottom out by half), advances unchanged. FreeType's own
  `FT_GlyphSlot_Embolden` (ppem/24 at every size, growing right and up) is not
  what Chrome draws. **The size is the device size before any CSS transform**:
  Chrome folds the device scale factor into the font size before the curve
  (measured at 2x: 0.349, 0.459, 0.518 and 0.751 CSS px of growth at 9, 13,
  16 and 24px, where taking the curve at the CSS size and scaling it gives
  0.375, 0.522, 0.623 and 0.861), so `draw_text` takes `synthetic_bold_px` of
  `font_size × paint scale`. A CSS transform is not folded in: under
  `scale(2)` the stroke is scaled with the text, by the painters, like the
  darkening.
- **It adds to the stem darkening.** Both are one outline expansion: Vello's
  `font_embolden` gets the sum (`encode_glyphs`; folded into device size where
  Vello folds a hinted uniform scale, as the darkening is); the atlas's
  `RunSpec` carries `embolden` (the darkening) and `synthetic_bold` apart, keys
  both (`synthetic_bold_bits`, `skew_bits`: a faux-bold mask never serves a
  regular run, nor one darkened by the same amount, though they rasterise the
  same pixels), and rasterises with their sum and the centring offset.
- **The skew** is applied after emboldening, about the glyph's origin in the
  outline's y-up space, as swash's `Render` and Vello's `glyph_transform` both
  order it; the centring offset is sheared with it (`(-a(1 + k), -a)`). On the
  software painter it is rasterised into the mask (`RunSpec::skew`; an LCD
  run's stretch is composed after it). On Vello a skewed run still leaves the
  atlas for outlines (a `glyph_outline_fallbacks` count, unchanged); its faux
  bold reaches those outlines. Colour bitmap glyphs (CBDT/sbix) are neither
  emboldened nor slanted on the software painter.
- **Shadows**: every `text-shadow` pass draws through `draw_text`, so it is
  emboldened and slanted with its text; `CallHasher` keys a blurred shadow's
  mask on both (two runs of the same glyphs, one bold, would otherwise share a
  mask).
- **`font-synthesis-weight: none`** turns faux bold off, per element and
  inherited, as Chrome does: `ComputedStyle::font_synthesis_weight` (Stylo's
  servo build parses this longhand), read at paint, since Parley has no knob
  for it: `paint::text::paint_text::WeightSynthesisOff` gives an IFC's bytes that are under
  `none` (`for_ifc`, from `text_ranges` and each range's element, skipped with
  no walk until some element has computed `none`, the sticky
  `PaintFeatures::font_synthesis_weight_off`), and `draw_text` draws those glyphs
  with `GlyphSynthesis::embolden` 0, splitting a run glyph by glyph as a
  recolour does. A form control's text, a `contenteditable` field, a
  `<select>`, an image's alt text and an ellipsis cut's "…" take their element's
  value through `render_text_with_shadow`'s / `paint_ellipsis`'s
  `weight_synthesis` (`WeightSynthesisOff::uniform`). **There is no way yet to
  turn faux italic off**: `font-synthesis-style` and the `font-synthesis`
  shorthand are `engine = "gecko"` in Stylo 0.22 and dropped at parse (#2345).
- **Not done here**: which face is synthesised from is fontique's choice (its
  rule is "over the face's weight by more than 200"; Chrome synthesises from
  600 up over a face under 600, and not for a 600 face asked for 900: #2343),
  and the advance is not widened (Chrome does not widen it either).
- Pins: `crates/rinch-dom/tests/it/text_and_fonts/faux_bold_2296_tests.rs` (stem growth against
  Chrome's numbers at 16px and 48px, hinted and not, and at 2x at 9, 13, 16 and
  24px; even growth for faux bold,
  darkening, both, and faux bold under a faux italic; the software painter's
  slant, grey and LCD, and its blurred shadow's; `font-synthesis-weight: none`
  on an element, inherited, on a span inside a run, on form-control text and an
  ellipsis, on Vello, and repainted when it is turned on; Vello's encoded
  amounts with and without darkening and under
  `scale(2)` and a rotation; the software painter's under `scale(2)` on and off
  the grid; blurred and hard shadows; both painters' atlas keys),
  `glyph_atlas::tests::keys::synthesis_is_in_the_key`,
  `text_shadow::call_hasher::call_hasher_synthesis_tests`, the kept-outline parity cases
  with faux bold and skew, and `crates/rinch/tests/it/gpu_faux_bold_2296.rs` (GPU
  atlas against the software painter; Vello's outlines at 48px with the atlas
  off and at 80px grow by Chrome's amount, centred).
- **antialias**: `ResolvedAntialias::Subpixel { order, filter }` turns on
  subpixel text (stage 3, "Subpixel (LCD) text" below; `policy.subpixel()` /
  `lcd_mode()`); `None` draws grayscale (no aliased path). The app's
  `subpixel_order`/`lcd_filter` override the OS's; `Some(SubpixelOrder::None)`
  turns it off; `SystemTextSettings::subpixel_capable == Some(false)` (macOS)
  makes `Auto` and `Subpixel` grayscale.

The OS read (`rinch::text_rasterization`, cached in a `OnceLock`, made by the
painters' policy source on the first glyph run, so the first frame draws with
it; platform.md "The text settings read on the shared scan", #2773): Linux asks
the shared font scan's own fontconfig configuration
(`rinch_dom::fonts::system_render_properties`, parley-fork's
`Collection::system_render_properties`): a `sans-serif` pattern,
`FcConfigSubstitute`, `FcDefaultSubstitute`, `FcFontMatch`, then `antialias`,
`hinting`, `hintstyle`, `rgba` and `lcdfilter` from the match (the route Chromium's `FontRenderParams` and #2286's
`ftref2286.c` take; KDE writes its settings as `fonts.conf` edits, which only a
match applies). GNOME's GSettings/XSETTINGS values are not read. Windows reads
`SPI_GETFONTSMOOTHING`, `…TYPE` (ClearType) and `…ORIENTATION`; macOS is fixed
(grayscale, no hinting, no subpixel, `subpixel_capable: false`). `print_the_system_text_settings` (ignored)
prints the host's.

The software renderer includes **dirty region caching**: when only a few nodes change, only the affected rectangular area is cleared and repainted. Subtrees outside the dirty region are skipped during paint traversal.

**A software frame paints each damage rect in a pass of its own, and presents only them** (#3312, `app/software_frame.rs`, `paint::paint_document_damage`). A dashboard's steady frame changes a few small things far apart: a clock, a counter, a sparkline. Under the GPU's cap of 8 rects (`MAX_DAMAGE_RECTS`) they merged into boxes spanning the gaps, the merged area passed `FULL_REPAINT_FRACTION`, and every steady frame was a full repaint; painting them through one clip, their union, also gave that clip the bounds of the whole surface, so no clipped box inside a rect could take `push_clip`'s skip (#907) and each made a mask. The software frame now keeps up to `MAX_SOFTWARE_DAMAGE_RECTS` (32; `compute_damage_with_max_rects`, `DamageRegion::with_max_rects`), clears each, and paints the document once per rect, clipped to that rect alone (`DamageRegion::rect_region`), with `set_dirty_rects` naming only that rect so the prune drops everything else. The per-frame clocks (the raster cache's invalidate and sweep, the background tiles', SVG and image-minify frames, text residency) run once around the passes (`begin_frame` / `end_frame` in `paint/document.rs`), not per pass. A partial frame equals a full repaint pixel for pixel; the pin paints ten bars scattered across a grid of clipped rounded tiles (`app/software_frame_tests.rs`). The GPU keeps 8: Vello renders one target for all the rects, so more rects buy it nothing. `build_pixels` then logs what the frame changed (`app/pixels_log.rs`, `PixelsLog`, one entry per `pixels_generation`): the damage rects, the overlays' rects, and the strip past the document's edge when a damaged rect reaches the last covered column or row (`cover_surface_edges` copies those out), or `Full`. The present reads softbuffer's buffer age (0 is a new buffer, 1 the frame on screen, 2 the one before), looks up which generation that buffer was given (`SoftSurface::presented`), and copies only what changed since (`shell/softbuffer_damage.rs`, `rects_to_copy`); a new buffer, one past the history, a resize, or a `Full` entry copies the whole frame. On a surface that keeps its contents (Wayland) only those rects are damaged (`present_with_damage`); elsewhere the whole surface is, since a present there also repairs an expose. `present_pixels` (DevTools) has no generation and always copies everything.

**A test reads the presented frame from the painter's own pixmap** (#3200,
`rinch/src/testing/frame.rs`). `TestApp` paints through `build_pixels` into the
persistent `TinySkiaPainter` and presents to a `NoSurface` presenter, so the
pixmap after a turn's paint *is* the presented frame: `TestApp::frame()` copies
it (`RinchApp::software_pixels`, testing only) into a `Frame` without painting
again, so reading it changes no counter, damage or cache. It is `None` while the
window is hidden or before the first present (`TestApp::presentation` is unset
then, and a hide resets it), because a hidden window's pixmap holds the frame
from before it was hidden. After a partial frame the pixmap still holds the whole
frame (damage passes repaint into it in place). The bytes are premultiplied RGBA8,
as painted; an opaque window's are plain. `frame_region` crops to the target's
`bounds` times the scale, rounded outwards. Child windows a component opens are
not painted by the harness, so there is no `TestWindow::frame`. Pins:
`rinch/tests/it/test_app_frame_3200.rs`, `option_hover_selected_2727.rs`.

**A software redraw that changed no pixel presents nothing on Wayland**
(#2698). `RinchApp::pixels_generation` moves with every `build_pixels` that
painted, drew an overlay or resized the pixmap, and `SoftbufferRenderer`'s
`ShownFrame` skips presenting a generation its surface already shows when the
surface keeps its contents (a Wayland one); elsewhere every redraw presents
(an X11 `Expose`). A frame that painted nothing (`paint_cached_frames`,
`repaint_none`) leaves the generation where it was, so a configure's redraw at
the size the window has costs no second copy of the frame (`soft_presents_skipped`).
See `app-and-windows.md` "One present for one painted frame".

**An idle software window drops its softbuffer surface** (#2843,
`shell/softbuffer_presenter.rs`, beside `softbuffer_renderer.rs`). softbuffer's Wayland surface allocates two
`wl_shm` buffers at its first `next_buffer` (each resident only once written,
so one frame holds 31.6 MiB at 3840x2160 and a second frame 63.3 MiB) and
keeps both for its life. `Presenter` holds the surface as an `Option` with a
`make` closure: once the window has presented nothing for
`WindowProps::idle_trim` (`IdleTrim`, default 2 s), the surface is dropped,
which destroys both `wl_buffer`s and pools and unmaps them, and the next
present makes a new one. Dropping is safe whether or not the compositor has
released the front buffer: `wl_surface.attach` allows destroying a buffer
before its release as long as its storage is not written again, and the
compositor keeps showing the last frame (checked under headless sway with
both the gles2 and pixman renderers; the review also checked labwc and KWin
through screenshots, output transform, power cycle, a second output,
reconfigure, and resize and scale changes while idle). **The app gives back
both buffers; the compositor may keep the last one.** KWin and wlroots'
pixman renderer keep the front buffer's pool mapped until the surface's next
commit, so there only the spare's 32 MiB is freed system-wide; wlroots' GLES
renderer (sway, labwc) has its own copy and both are freed. Nothing is lost for damage: the
painter's pixmap is rinch's retained frame and its dirty-region history, and
a new surface's buffers have softbuffer's age 0, so its presents copy the
whole pixmap and damage the whole surface (#3312 copies less only into a
buffer that holds an earlier frame), and the frame after a trim is complete
however little the painter repainted. A redraw of the generation the surface still shows
presents nothing and allocates nothing (`ShownFrame` survives the trim). Only
a surface that keeps its contents (`ShownFrame::retains`, Wayland) is
trimmed: an X11 `Expose` presents anyway, and on macOS dropping the surface
removes its `CALayer`, and the picture, from the view. The wake:
`IdleTrimmed` keeps one `rinch_core::set_timeout` armed for the deadline with
a no-op callback; its fire is a main-thread callback, so the loop wakes in
`proxy_wake_up`, which calls `SoftbufferRenderer::service_idle_trim` for every
window whose wake asks for no frame; a wake that asks for one leaves the trim
to that frame, and a frame that presents nothing (its generation is shown)
serves it then (`IdleTrimmed::present_frame`), or the spent timer would leave
the buffers held. Only the runtime's windows trim: they are made with
`SoftbufferRenderer::with_idle_trim`, while `SoftbufferRenderer::new` (DevTools,
and any caller outside the runtime) is `IdleTrim::Never` and arms no timer. A present while the timer is armed does
not re-arm it (no timer work per frame); the wake finds the later deadline
and arms for it, so an animating window pays one wake per period, and a
stopped one a single wake, then none (the trim cancels the timer, as does the
renderer's drop at a hide or close; #2832 made a cleared timer wake nothing).
Measured (release, `idle_trim_probe` as a 3840x2160 background layer surface
under headless sway, gles2): `RssShmem` 32400 kB after one frame, 64800 kB
after three, 0 kB from the idle deadline on; with `IdleTrim::Never` 64800 kB
throughout. The first frame after a trim presents in about 15 ms against 4–5
ms with the buffers kept (the first write to the new memory); the frame
after it pays the same for the second buffer. A hidden window held nothing
before this either: a hide drops the renderer with the OS window. It keeps
the painter's pixmap (private memory, the surface's size), which a prepare
paints into. Pins: `shell/softbuffer_idle_trim_2843_tests.rs` (the
bookkeeping, against a stand-in for softbuffer's two-buffer surface).

**A window presented far smaller than its surface has been gets a new
surface** (the shrink rule, `SHRINK_REMAKE_RATIO`). softbuffer never shrinks
a surface's buffers: Wayland's `WaylandBuffer::configure` grows each of its
two `wl_shm` pools to the next power of two of the bytes and never shrinks
them, and X11's `alloc_segment` reallocates its MIT-SHM segment only to grow
(the wire fallback's `Vec` keeps its capacity too). The pages a large frame
wrote stay resident in the memfd, so a window resized to 4K and back to
800x600 kept its 4K buffers (`RssShmem` 45 MB to the end, `examples/mem-probe`
scene `resize`). `Presenter` tracks each surface's high-water area (the
largest it was presented or `resize`d at since it was made); a present at a
quarter of that area or less drops the surface first and makes a new one at
the frame's size in the same call, so two are never held at once and the
window is never without one (which on macOS would take its layer off). A
quarter because a new surface for `n` bytes gets under `2n` and the old one
holds at least the high-water `h`: at `n <= h/4` a remake gives back at least
half of every buffer. A drag-resize that shrinks a little each frame remakes
nothing until it is down to a quarter of the area, once, and the remake resets
the high-water; a grow never remakes. A `resize` to such a size leaves the
remake to the present rather than configure buffers about to go. It is
backend-agnostic (X11 included; it needs no retained contents, since the new
surface presents at once), is not an idle trim (no `[PERF] trimmed` line), and
moves no counter. Measured (release, `mem-probe` scene `resize`, software,
headless KWin): back at 1920x1080 `RssShmem` is 8.1 MB (was 46.8), at
1280x800 12.1 MB (one 1920x1080 buffer kept: 1280x800 is half its area, no
remake), at 800x600 1.9 MB; RSS at 1280x800 194 MB against 230 MB. Pins:
`shell/softbuffer_shrink_tests.rs`.

**The damage is named, and it is a short list of rects** (`paint::compute_damage` → `paint::DamageRegion`). A software frame repaints what its damage names: the paint-dirty nodes, removed nodes' rects, and the drag ghost's and inspect highlight's old *and* new rects (`last_ghost_rect`, `last_inspect_rect` — both translucent, so their rect is repainted every frame they are up). **A frame in which nothing was marked paints nothing** (`repaint_none`): an empty damage used to mean "repaint everything", which made every alt-tab, focus move, selection clear, IME preedit and scroll into view a full repaint and hid sites that forgot to name their node. So a change that reaches pixels without a `DomDocument` write — a shell-written attribute such as `data-text-sel`, `data-focused`, `data-preedit`, a `scroll_offset` — must call `NodeTree::mark_paint_dirty` on its node. **A marked node that names no rect of its own still damages something**: `compute_damage` falls back to the ancestor that paints it (`boxed_owner`: the `<select>` for an `<option>` or its text, else the nearest ancestor with a box), and names nothing only for a node that is detached or has a `display: none` *ancestor* (its own `display` is not asked: a span that has just become `display: none` still has last frame's glyphs on screen). An IFC root whose text layout is rebuilt, or that stops being a root, is pushed paint-dirty too: new glyphs are a paint change whether or not its box moved. "Stops being a root" is read from the root's IFC signature, not from its `text_layout`, which a move verb has usually dropped already — a block whose only span was moved to another parent kept its glyphs on screen until #1064. `<style>`, `<script>`, `<head>`, `<meta>`, `<link>` and `<title>` compute `display: none` (the UA sheet's value; `apply_stylo_styles_to_taffy` skips them and used to leave the default `Flex`, which made a `<style>`'s CSS text an IFC line that flipped its box every structural pass and dragged the fallback to the page root). A box-less element with children (a `display: contents` wrapper, a 0x0 positioned anchor) names its subtree's painted bounds now *and* where they were last painted, so a moved tooltip anchor takes its child's old pixels along. `RinchApp::request_repaint` schedules a frame whose damage is named; `RinchApp::mark_scene_dirty` says "something changed, I don't know what" and repaints in full when nothing else is damaged (`repaint_full_unattributed` — the framework's own caller is window re-creation; the software `GameViewport` frames were one until #361 painted them inline with the viewport's box as their damage). A whole-document restyle (`NodeTree::note_full_restyle`: stylesheet, viewport, DPR, root font-size, theme) sets `whole_document_damaged` and repaints in full (`repaint_full_restyle`). The rects are up to `MAX_DAMAGE_RECTS` (8) on the GPU and `MAX_SOFTWARE_DAMAGE_RECTS` (32) in software, pairwise disjoint, merged only where they overlap or one rect wastes little; each is cleared on its own, and the software frame paints each in a pass of its own (#3312, above), whose prune drops subtrees not touching it and which draws through one clip — that rect, opened with `TinySkiaPainter::push_damage_clip`, not a plain `push_clip`. That clip is not a mask to what it contains (#1007): tiny-skia draws an opaque fill through a different pipeline with a mask than without one (`Source` + lerp against scale + `SourceOver`), and the two round an anti-aliased edge pixel one LSB apart, so while it is the only clip open, a fill or stroke lying inside one damage rect is drawn unmasked, as the full repaint draws it. Any clip pushed above it — one `push_clip` skips as covering the damage included — ends that until its pop; an opacity layer does not. A box that straddles a damage rect's edge is still masked, so its opaque edge pixels inside the damage can still be one LSB from a full repaint's. Pins: `crates/rinch-dom/tests/it/clip_damage_and_culling/damage_clip_pipeline_tests.rs`, `damage_clip_escape_tests.rs` (nothing drawn unmasked leaves the damage, miter spikes included), and `r2d-round` in `game_viewport_inline_tests::fresh_frames_match_the_reference_draw`. "Too big" is the **sum** of their areas against `FULL_REPAINT_FRACTION`. Pins: `crates/rinch/src/app/tests/named_damage_tests.rs` (a local pixel oracle per converted site, each killed by removing that site's damage) and `rinch_dom::paint::damage`'s unit tests.

**A text child of an IFC root keeps the box its lines give it** (#2734). `write_inline_positions` writes a direct text child the root's width and its lines' height when the lines are shaped; Taffy lays the text out `0x0` (a measure leaf), and `read_layout_results` reads it as the lines would write it instead (the root's new width, the kept lines' height), not as Taffy does. It used to take Taffy's `0x0`, so the first layout after a paragraph was shaped that kept its lines changed the text's box and pushed it paint-dirty: a width change on one absolutely positioned box named every paragraph on the page, often a full repaint for the region, and invalidated a kept backdrop over text. Pins: `crates/rinch-dom/tests/it/clip_damage_and_culling/text_restyle_damage_2734_tests.rs` (no text pushed; partial repaints equal a fresh page's full paint for inherited colour and font, `currentcolor` decorations and shadows, theme changes and `:hover`) and `perf_regression_tests::repaint::a_relayout_beside_a_page_of_text_repaints_only_the_change`.

**The desktop GPU window repaints its damage too** (#1718). `RinchApp::build_gpu_frame` makes the same decision `build_pixels` does (`frame_damage`, shared) against the renderer's own state (`WgpuRenderer::ui_invalid_reason`: the UI texture has never been rendered, was resized, or was rendered over another base colour — composite layers came or went), and returns `GpuFrame::Full`, `Unchanged` (nothing rendered, the UI texture presented again) or `Partial`: a scene encoded with the damage's prune (`set_dirty_rects`, no clip) that `partial_frame::render_partial_into` renders **untranslated** into a target reaching from the surface origin to the damage's far corner and copies each damage rect from into the UI texture. That target grows in 128-px steps and is dropped after 120 painted frames (full or unchanged) that did not use it (`PARTIAL_TARGET_IDLE_FRAMES`, #3334); a window that stops painting keeps it until it paints that many: reaching from the origin, it is often the window's size, and the memory probe's `monitor` scene kept 4.4 MiB of VRAM for it after its first frames, the only partial ones. Untranslated because Vello's output depends on where the target puts a pixel: a scene translated by 31px drew a glyph edge 7 levels off. Vello renders before the surface is acquired, so a skipped present loses no damage. Inline `RenderSurface` frames mark their nodes paint-dirty on GPU as on software. `build_scene` (`RinchContext::scene`, Android, DevTools) still encodes everything; after a partial frame it re-encodes (`scene_is_full`). Measured (1200x800, RADV 890M, a 170-row `Tree` beside a long document, hover sweep): full encode 0.3–0.7 ms + Vello 1.2–2.3 ms per frame, partial 0.17–0.32 ms + 0.54–0.92 ms; about 0.4–1 ms of Vello's cost is fixed per render whatever the target. Pins: `app/tests/gpu_partial_frame_1718_tests.rs` (GPU-free frame decisions; `#[ignore]`d pixel identity with a full render over a hover and scroll sweep, and the probe).

**The embed overlay repaints its damage too** (#3933). It went through `build_scene`, which has no damage region, so every `RinchOverlayRenderer::render` encoded and rendered everything, a cached scene included. It now goes through `RinchApp::gpu_frame_kind` as the desktop window does, in overlay mode (`app/overlay_frame.rs`, `SplitPaint::overlay`), and `partial_frame.rs` (`UiTextureState`, `render_partial_into`, the partial target and its idle drop) is shared. The cfg aliases `damage_frames` and `gpu_frames` (`crates/rinch/build.rs`) are the builds with this code. What differs:
- **Transparent background.** A rect is *copied* from a target cleared to transparent, never drawn over the old pixels, so nothing has to be cleared first.
- **A viewport's slices are patched.** The desktop repaints the whole region of a split surface the damage meets; under a HUD over a full-window `GameViewport` that is everything. The overlay's slices are its renderer's alone, so a slice of the same shape (`SliceShape`: rect coverages only) is repainted inside the damage and copied into the kept textures (`split_frame/patch.rs`, `SplitChange::{patch, rects}`). One with a mask coverage, or that is new or changed shape, has its region added to the damage and is replaced whole. The compositor then redraws the damage rects only (`LoadOp::Load`, scissored).
- **Taint is sticky.** Which viewports are split must not depend on what a partial frame reaches, so while something over a viewport reads its backdrop, and while a drag ghost is shown over one, every painted frame is full.
- **The host's texture.** The host may draw into the texture `render` returns (it is a `RENDER_ATTACHMENT`), which nothing can detect. So a frame builds on a copy of the renderer's own, `below`, and every `render` writes the host's whole texture from it, an unchanged one included: with `copy_texture_to_texture`, or with the compositor while a viewport is split. `below` is made late: whole frames go straight into the host's texture, as they did before #3933, until the first frame that could draw less (`can_build_on_last`). That one is drawn whole once more, into `below`, and from then on (until a resize) whole frames go there too. So a host whose every frame is whole pays neither the texture nor the copy's command encoder (#2688, below). After `set_texture_read_only(true)` only the damage is written, and `below` exists only while a viewport is split.
- **Damage is whole Vello tiles** (`tile_rect`, 16 device px). `fine.wgsl` keeps what is under a clip or layer in 16 bits a channel (`pack_backdrop`) in every tile the clip reaches, so a layer that comes, goes or moves can round pixels past its own edges the other way (1/255), up to its tiles' edges. The changes attributed to nodes (S4) are widened alike, or a slice's `below` would keep such pixels. The desktop does not do this: its partial frames can be 1/255 off there.
- **Full frames.** `UiTextureState` (first frame, resize, `repaint_all`, a lost Vello frame, failed slices), a frame stamp the renderer does not hold (#1976), another scale or size (`RinchContext::overlay_geometry`), a host texture that came, went or changed size, another paint of the document in between (`scene_sliced` false: `scene()`, `build_pixels`), and, in a read-only texture, the first viewport split or the last one gone (the UI moves between `render_texture` and `below`).
- **Host textures.** `HostTextureImages::sync` names what it refreshed, and the elements showing it are damage. With nothing else to paint and a whole scene cached, that scene is rendered again inside the damage without being encoded; over a viewport, or after a partial frame, the elements are painted.

Pins: `tests/main_thread/embed_partial_3933.rs` (random changes with fixed seeds, pixel for pixel against `repaint_all`; `RINCH_3933_SEED=<n>` replays one, `RINCH_3933_SEEDS=<n>` runs more).

**The composited frame handed to the app** (#2215, `rinch::window::on_frame_composited`, `crates/rinch/src/composited_frame.rs`). `WindowPresenter::present` has one tail for its three paths (layers, split surfaces, the plain UI texture): submit the frame's encoder, then, on the app's window only (`hands_over_frames`, set in `ShellWindow::renderer_started`; the DevTools renderer never), `hand_over_frame` with `desktop::presented_frame` — the texture the screenshot reads (`presented_texture` is its first half): the composited texture (`FrameAlpha::Premultiplied`, the surface's format) while there are layers or split surfaces, else the UI texture (`Straight`, `Rgba8Unorm`). Both are made `TEXTURE_BINDING | COPY_SRC` already, so **no intermediate texture or copy exists for the hook**: the swapchain texture (`RENDER_ATTACHMENT | COPY_DST` only, and not `TEXTURE_BINDING` on every backend) is never handed over. The UI texture holds the whole frame after a partial frame because `render_partial` copies its rects into it in place. With no handler registered `hand_over_frame` is one thread-local read; with one it creates one encoder, calls the handlers (batched, `untracked_handler`) and submits it before `queue.present`. A frame whose surface was not acquired (occluded, timeout) returns before the tail and hands nothing over. Handlers live in a thread-local list with the pointer-motion lifetime (component-owned through `on_cleanup`, else the `FrameSubscription`'s `Drop`). `present` is the surface acquire and present around `compose_into(target)` (composite, submit, hand over), which a test drives through `WgpuRenderer::compose` on a `WgpuRenderer::offscreen` (cfg(test)) with a texture standing in for the swapchain's. The handed-over texture also carries rinch's own usages (`STORAGE_BINDING | COPY_DST`, `RENDER_ATTACHMENT`): the docs say read it only, since a write corrupts the next partial frame's base. A buffer that a copy in `frame.encoder` writes cannot be mapped inside the call (the copy is unsubmitted; `map_async` fails), so the documented readback records into the app's own encoder, submits it on `frame.queue` and maps; the callback runs at a `device.poll`, which rinch does once per presented frame. Pins: `app/tests/gpu_composited_frame_2215_tests.rs` (`#[ignore]`d: the layered path through `compose` with the documented readback, equal to the stand-in's pixels, and the trap failing; a full then a partial frame, the handed-over texture read back by the handler's own copy through `frame.encoder` — left box from the full frame, right box in its new colour — and a cancelled handler not called), `composited_frame::tests` (lifetimes), `presented_texture_tests` (which texture and alpha).

**A dirty region clears what the last paint drew, not what the tree says now.** Each node keeps what it was last *painted* with — `prev_layout` (its box) and `Node::painted` (its own `box-shadow`/`outline`/`text-shadow` reach — the last is one and a half blur radii (three standard deviations, where the blurred mask of `paint/text_shadow/masked.rs` stops) around its offset, measured from the border box, so text that overflows its box casts past it; an IFC root's reach also holds the `text-shadow` lists its inline elements declare, since it draws their text (#1048; on a line `text-overflow: ellipsis` cuts too, #1065), its line boxes where they leave the border box by a CSS pixel or more (`ink_outsets::lines_past_box`: a definite height with more lines than fit; a box of no area is still damaged for them, `PaintedState::lines_past_box`, unless it was `display: none` or under a box that was, `PaintedState::hidden`: it keeps its lines and draws none), and what it draws past its unshifted line boxes — `vertical-align`-shifted text, its inline elements' backgrounds and borders (which reach past the line by their padding and border), wavy underlines, and glyphs where they leave the lines' room (`InlineLayout::glyph_overflow`, measured once per line build: a `nowrap` line or an unbreakable word wider than the box, #1632, and ascenders and descenders past a line box whose `line-height` is under the fonts' ascent plus descent, #1724 — by font metrics, not outlines, so a diacritic taller than the ascent is still not counted) — from `paint::text::inline_ink_past_lines`, the function the clip proof reads (#1815, #1817; a root counts none of it on an axis it clips, and shifted text casts its shadows from where it is drawn) — its own transform, and whether it clipped and how it was positioned — #909) — all **parent-relative**, and only the paint that consumes the region writes them (`NodeTree::consume_paint_dirty`, O(1) per dirty node — O(text runs) for an IFC root, and a box-less inline's consumption re-reads its root's ink — always, not only while an inline element casts its own `text-shadow`, since a transition writes an inline's padding with no re-shape and the root would keep a pill's old reach (#1815) — once per root per consume, however many of its members were dirty, and not when the root was dirty itself; each span walks only the lines its byte range is on (`inline_span_line_visits`, pinned in `perf_regression_scenarios`); the software dirty-region frame, a full software repaint and `build_scene` all call it). `paint::previous_painted_rect` sums them up the box-tree chain, so a node's old rect is exact however many resolves ran since, when an *ancestor* moved rather than the node, and when its ink or transform changed in the same frame. `compute_dirty_region` takes, per dirty node, that painted rect and its current box grown by its current own ink (a box-less inline names its IFC root's rect, grown by that root's ink, where it is and where it was painted); a box whose position changed is also grown by its subtree's reach (`opacity_layer_bounds`), which is what carries an untouched overflowing child along with a dragged panel, a reflow-shifted `relative` row or a static box moved by a margin change (a subtree that walk cannot bound repaints in full). Until #2222 only **positioned** boxes were walked (walking every row a reflow shifts was thought too dear), so a static box moved by its own or a sibling's margin left its overflowing child, a contained absolute badge, a child's shadow (#880's probe J2) and overflowing text at their old place. Since #2948's review the walk is not repeated for a box that only moved: the paint that consumes a frame records the subtree reach of each box it painted for the first time or that moved on `PaintedState::subtree_reach` (`layer_bounds::measure_subtree_reach`, in CSS px from the border box, deepest first, reading the children's recorded reaches, so linear in the tree on a first paint); a box keeps it while it only moves, and loses it when a node under it changes (every ancestor of a consumed dirty node, and a parent a subtree left; the anonymous box round a run is on no `parent` chain of what it holds, so each step also names its `Node::run_box`, and a split inline names the boxes of its runs: `NodeTree::boxes_over`, the one climb behind this and `DirtyAncestors`, #3955), or its own size, shadow and other ink, filter, scroll offset or clip changes, or whether it contains absolute or fixed boxes, or on a whole-document restyle. **Two questions, two answers (#3955).** *How far did it reach when last painted* is `PaintedState::subtree_reach`: only the consume of a paint writes it, so it still stands while the next frame's damage is worked out, whatever has changed since (what a resized box left behind is read from it). *How far does it reach now* is `Node::kept_reach`, the same record, and it answers only for a box with nothing dirty under it. **What keeps that true: every push to `paint_dirty_nodes` unsettles the record of the node and of every box over it, whatever the push was for.** Before the paint, `DirtyAncestors` reads the list, so there is nothing to clear and nothing to forget to clear; at the consume the boxes over a dirty node lose their record, and a dirty box keeps its own only where its size, ink, filter, scroll offset and clips are what they were. The kept one is then made to hold the ink as it is now (`SubtreeReach::hold_ink`): the ink is one number a side, the largest of what the box draws plus its own filter's spread, and a part that changes under the largest does not show in it. The spread is **added**, as the walk adds it: taken as one more part of the largest, it hid a text shadow that moved inside the box, and the kept reach fell short by the filter. So a new writer owes one thing, which it owes for the pixels anyway: a node that draws differently is pushed. **Raw text (a text leaf in a flex or grid box) is all in its own ink (#3979):** nothing is under it, so `ink_outsets::leaf_ink_outsets` holds what it draws past its box: its line boxes and its glyphs past them (a negative indent, a `line-height` less than the font's, the last glyph under a negative `letter-spacing`), grown by its parent's `text-shadow` and `-webkit-text-stroke`. How far the lines and glyphs reach is measured once, where the lines are made (`LeafLines`, `node/leaf_lines.rs`), and only the shadow, the stroke and the box are read each time. It is recorded, kept and damaged as any box's ink is, with no walk. A change that names the flex or grid box and not its text (`color`, `visibility`) damages the leaves, and the anonymous boxes round its runs, that reach past the box too (`paint/text_leaves.rs`; none under a box that clips both axes). Nodes that draw with *another* node's style are the one case where the changed node is not the one that draws: where the cascade sees `text-shadow`, fill or stroke change (`PriorStyle::text_ink_changed`), `RinchDocument::note_text_ink_change` gives the element's anonymous boxes the new values, and pushes them, its raw text and the roots that lay its text out. (An anonymous box used to keep the old values until the next structural pass: a `text-shadow` set on a block of mixed content was not drawn.) Descendants that inherit are restyled themselves and come there themselves, so nothing is walked. New lines push their node too, an IFC root's (`shape_ifc_root_paint_layout`) and raw text's (`copy_cached_text_layouts`). A sticky or viewport-`fixed` box is not in the record, and the clips and containing blocks *above* the box are not part of it. A moved box with a reach and nothing paint-dirty under it is damaged from that reach where it was and where it is; otherwise it is walked (`moved_subtree_bounds`). The walk reads the recorded reach of what nothing touched instead of entering it (`DirtyAncestors::untouched`, #3979), so a moved subtree of more than `MAX_DAMAGE_VISITS` nodes stays a partial frame unless that many boxes are beside what changed (one box with more than 4,096 direct children). That walk, and the recorded reach, leave a viewport-`fixed` descendant out (it does not move with the box; before, it made the walk give up and the frame repaint in full). A box changed in place is not measured until it moves (a text edit does not pay for it). And any dirty box whose rect now and as painted, each grown by its ink and reach, both lie off the surface is skipped before its clip chains are walked, which is most of what a reflow's off-window rows cost. Removing a row near the top of a 2000-row list is benchmarked as `row_shift_damage` (14.30M instructions on main, 12.08M with these). A static box that clips on both axes, now and as painted, is still not walked: its own rect holds its in-flow content. A box whose clip axes differ from how it was painted (it started or stopped clipping, moved or not) is walked with its own clip left out (`group_reach`'s `skip_root_clip`), so the overflow it painted unclipped is cleared and the overflow it now draws unclipped is painted (#2222; before, starting to clip left the child's old overflow on screen). Pins: `moved_static_subtree_damage_2222_tests.rs`. **a box whose place in the paint order changed is walked whatever its `position`** (#1384): `PaintedState::order` keeps a `stacking::PaintOrderKey` — whether the box was an entry of an ancestor's sequence (`paints_at_stacking_root`), the `z-index` that entry sorted by, and whether it was a stacking context — and `paint::reorders_subtree` compares it with the node's answer now, which is how a restyle and a transition or animation tick (which writes `computed_style` with no cascade) are caught alike. **Any** difference owes the subtree's reach, now and where it was painted. There is deliberately no shortcut for a positioned `z-index: auto` box that becomes a context at `z` 0 with its own entry staying put: besides trapping descendants that sort away from 0, becoming a context starts group opacity over everything under it and puts its entry's clip chain around absolute descendants that otherwise escape it (a fixed one escapes it either way, #549) — a shortcut on "no `z-index` descendant" left all of that stale (review of #1399). The subtree is measured as a **group** (`paint/recomposited.rs`, `layer_bounds::group_reach`): what it draws under the clips around the box, clipped by the box's own chain, and the boxes in it that are drawn **apart** from it, each named as a group of its own at its own place and under its own clips, now and as painted. Apart are a viewport-`fixed` box, and an absolute one whose containing block is above the changed box (now or as painted) or that escapes a clipper in the subtree (#550, #1408); a `sticky` box is placed by paint's own `sticky_y`. So a flip scrolled wholly out of a clipper repaints nothing unless it holds such a descendant, and that descendant repaints its own rect. A box that clips both axes and holds nothing that escapes it (`holds_escaping_absolute`, `holds_escaping_fixed`, kept per node until the document changes) is its own rect, and the walk does not enter it, however many rows it has. Nor does it enter a box that nothing has touched since the last paint (not paint-dirty, nothing paint-dirty under it: `DirtyAncestors::untouched`) and that holds nothing drawn apart: the reach that paint recorded answers for it, so a fade with one box changing in it visits the way down to that box and the siblings on it, not the subtree (#3955). **What still repaints more than the group draws:** a subtree no clip of its own holds, whose recorded reach no longer stands, where more than 4,096 nodes (`MAX_DAMAGE_VISITS`, all the groups of one box together) are left to visit: more changed at once than that, one box with more direct children than that, or no reaches recorded, as after a whole-document restyle. It names all that the clips around the box let through, and the window when nothing clips it or it holds a box that escapes. A layer's bounds and the cull, asked every frame, keep the 512-node budget. A node whose order held pays one compare and no walk. Before it, opacity crossing 1, a `z-index` or `position` change, or a transform starting left a `z-index` descendant that overflows the box in its old order over a sibling (10000 of 10000 px). A `transform` **value** change on a box that stays a stacking context (every frame of a translate transition) moves its subtree as a layout move does: the box counts as moved when its composed transform as painted differs from now, asked only of a box with a transform of its own (a sortable item's `::before` slot past the box was left at its old place while the item slid; `transformed_subtree_damage_tests.rs`). An `opacity`, `filter` or mask **value** change on a box that stays a stacking context composites its whole subtree anew, so it damages the subtree's reach too (#1395): the painted values are kept in `PaintDamage::painted_effects`, a table beside the tree with an entry only for a box that has one, and compared per dirty node. The paint that consumes such a change records the box's reach, so the next step of a fade reads it instead of walking; not where the subtree holds a box drawn apart from it (`PaintedState::reach_apart`), which is walked for those. The reach of a box at `opacity: 0` is measured as though it showed, for the frame it fades in or out; one at 0 both then and now is not walked, moved or not. An inline element has no box, so each box in its text is named as a group (`boxes_in_inline`); an atomic inline (an `inline-flex` button, an icon) is a box and is measured like any other, one of no area (`height: 0`) as any box of no area is (#3955). A box that was **resized as well as moved** reached past its old rect by another amount than past its new one, so its old content is named apart, from its old corner. An anonymous box minted since the last paint adds no offset to a painted position. An absolute box in a span is painted from the block that held it (`Node::hoisted_out_of_flow_to`); when the span stops being an inline, that box's painted position still counts from the old one (`PaintDamage::painted_hosts`, read by `Frame::box_parent`). One freed (`RinchDocument::free_retired_anonymous_boxes`) records its lines and the boxes on them as a removal does, and a removal records a removed box's own anonymous boxes. A scroll offset on an axis the box does not clip moves what it draws all the same, and is compared like an effect value (`PaintedEffects::shift`). The region stops being measured once it reaches `paint::FULL_REPAINT_FRACTION` of the surface. A removal records each removed node's painted rect, children before the parent's state is forgotten. This is what let the editor overlays (caret, selection, node outline) and the inset fast path (#280) stop forcing a full repaint per keystroke and per drag move: a second resolve used to overwrite the old rect, and the forced full repaint also hid a move and an ink change landing in one frame (#880's review). An IFC's direct write of an atomic inline's position pushes the box paint-dirty when it moves, so a chip moved by the text before it is repainted, overflowing children and all; so does a change of the content origin it is placed from (its root's padding and border), which the paint records beside `prev_layout` (`PaintDamage::painted_content_origins`, #3956). `build_scene` also sets `has_previous_frame = false`, so a software frame after a GPU one is full. **What a node damages and what the paint cull tests are one extent (#3979):** `ink_outsets_with_lines` measures a node's own ink for the damage, and the cull (`paint_node`, `paints_nothing_without_visit`) asks `ink_outsets::own_ink_can_show`, which reads the same function, raw text's lines included. So damage over a shadow's or an outline's bleed (#889 item 1), or over text past its box, and not over the box, draws it there again; a node measured in only one of the two is cleared and left blank. Text that overflows its box gets 2 device px more in the cull (`GLYPH_SLOP`), for hinting and anti-aliasing past its lines; the damage has its margin for that. The box is asked first, so only a node whose box is outside is measured. For a whole subtree both sides ask `layer_bounds`; an IFC root outside the damage is still drawn when an atomic inline on its lines may paint inside it (`zero_box::atomics_paint`, at most 128 nodes looked at). A `filter` that moves pixels is covered since #2719 (a filtered box's own ink, the subtree's extent when the box itself is damaged, and an ancestor's reach for a change inside it: *Filters that move pixels* below); a filtered **inline span** (#2869), which has no box, damages its IFC root's rect and ink grown by the span's reach now and as painted (`PaintedState::filter_reach`, `inline_filter_damage_2869_tests.rs`). Not covered: the #550 partial escape of an absolute from an `overflow` box inside a subtree that **moved** without changing its paint order (a flip names it apart, above). Pins: `crates/rinch/src/app/tests/repaint_old_rect_tests.rs` (and `build_scene_consume_tests.rs`, `--features embed`), `stacking_flip_damage_1384_tests.rs`, `stacking_flip_damage_1384_review_tests.rs`, `glyph_ink_damage_tests.rs` (#1724, #1632). `rinch-dom/tests/it/clip_damage_and_culling/partial_repaint_fuzz_tests.rs` holds all of this together: random edits (style, text, scroll, insert, remove, move) on boxes with overflowing content at scales 1, 1.25 and 1.5, each partial frame compared with a whole one; a failure prints its seed and a shortened plan (`RINCH_DAMAGE_FUZZ_SEEDS`, `RINCH_DAMAGE_FUZZ_SEED`). `overflow_damage_tests.rs` beside it pins the causes it found.

**Damage is clipped by what clips the damaged box** (#909). Every rect `compute_damage` names for a node — where it paints now, where it was painted, its IFC root's or owner's box — is intersected with that node's clip chain (`paint::clip_chain_bounds`) before it joins the region, and a removed node's rect is intersected when it is recorded; so a row a scroller moved below its viewport names nothing, and a keyed `for` change in a 300x400 scroller repaints 304 x 404, not the column down to the window's edge. The walk mirrors what clips a box in paint and errs wide in three places: a `position: fixed` box takes no clip above it (paint still applies the ones above a transformed, filtered or masked ancestor, and a transformed or filtered one's own, #549), an `absolute` box skips every clipper below its containing block (whose own clip it takes, as `Collector::span` does), and a `display: contents` or degenerate clipper is not taken. The **current** chain answers for where a box paints now — it is exactly what the next paint clips with. The **painted** chain answers for its old pixels from each node's `PaintedState` (`clips`, `position`, transform) and `prev_layout`, walked along the **current** parents. Two things make that true. Every style change pushes its node, so a painted state holds between two consumptions; and the paint consuming a whole-document restyle, which pushes nothing, re-reads **every** painted node's state (`NodeTree::consume_paint_dirty` — O(n) on a frame that has just restyled and repainted all n, and it also stops ink and transform going stale after a theme change). And a move to another parent (`append_child`, `insert_before`, `insert_child`, `replace_node`'s incoming node) records the subtree's old rects under the old chain and forgets its painted state first (`record_pixels_left_by_move`), exactly as a removal does, so a moved node is not placed along parents it was not painted under; a reorder within one parent and a never-painted or parentless node pay nothing. A node never painted gives no clip. Every detach does the same before the subtree leaves (#966): `remove_node`, `remove_child`, `replace_node`'s displaced node, `set_text_content`'s orphans, and what `set_inner_html` and the pseudo-element pruning free — they used to repaint only the parent's box, leaving an overflowing child or a shadow on screen, and an orphan appended elsewhere had its old rect placed (and clipped) along its new parents. `Frame::Painted` places a box by the `position` it was **painted** with (`PaintedState::position`, #961), so a box that goes static↔fixed in one frame clears where it was — except that the painted frame still reads the **current** IFC content-box offset (`ifc_content_box_offset`), so an atomic inline that goes out of flow in a padded IFC root keeps its old pixels (#1621); a box that becomes or stops being a containing block changes its paint order, which the #1384 rules above already answer (in full when it clips, #1408). A rect clipped away entirely still counts as *named*, so the `boxed_owner` fallback does not repaint the clipper's box in its place. The contents-wrapper subtree rects are not clipped (one chain cannot speak for a subtree whose boxes may escape it). Pins: `crates/rinch/src/app/tests/damage_clip_chain_tests.rs`, `damage_position_change_961_tests.rs`, `detach_damage_966_tests.rs`.

**The software buffer is the surface** (#2786). `build_pixels` sizes the pixmap, and through it the softbuffer surface (`SoftbufferRenderer::present_frame` resizes to the pixmap), at the window's surface size as the shell set it (`RinchApp::set_surface_size`, what `window_physical_size()` answers and the GPU renderer configures at) whenever the logical size it paints at is that surface's (`to_logical(surface, scale) == size`, which is how the desktop, Android and DevTools shells call it); otherwise (no surface, a hidden window prepared at its show's size, a test calling it with its own size) at round(size × scale) as before. That product was the buffer everywhere until #2786, and it can be a pixel off the surface: 1000 px at 1.75 is laid out 571 wide and 571 × 1.75 rounds to 999. Layout stays at the logical size, so the document covers size × scale device pixels, and the logical size is the surface over the scale, rounded, so that can fall short of the surface by up to half the scale in device pixels, at any scale: 0.75 px at 1.75 (999.25 of 1000), 0.25 px at 0.75 (1333 logical, 999.75 device), a whole column at 3 (1000 px is laid out 333 wide, 999 device px). After each frame that paints the document (full or damaged), before the overlays, `RinchApp::cover_surface_edges` copies the last column and row the document covers whole (`document_cover`, floor(size × scale)) out to the surface's edge: a browser's viewport is the surface over the scale, unrounded, so its root background and any box at the viewport's edge cover those pixels, where here they showed the white (or transparent) base, or a blend of it with the edge. One cost is accepted: content whose edge falls inside the last whole device column (or row) is duplicated outward by a device pixel, where a browser would show the background past it; that happens only off Wayland, where a surface need not be the logical size times the scale (at a fractional scale, or an integer one such as 3), and the difference is cosmetic. The whole strip is recopied every painted frame (at most ceil(scale / 2) columns and rows; no counter); damage is in the buffer's pixels already (`DamageRegion::new(w, h)` and the overlay rects clip to it), so a damage rect at the edge reaches the surface's last column. `surface_px` and a full repaint's `repainted_px` are the surface's area, which they were already wherever the surface is round(size × scale) (every test harness, and the baselines). The GPU path takes its damage's size from the same function (`RinchApp::frame_pixel_size`; the product alone cut the damage a pixel short of the surface, so the last column went stale in a partial frame), renders the same scene into a surface-sized texture and does not copy the edge: its partly covered column shows Vello's base colour blended in. Pins: `shell/rinch_runtime/physical_size_tests.rs` (1000 × 601 at 1.75, 1000 × 751 at 0.75, a partial repaint at the edge).

**The software painter's caches.** `TinySkiaPainter` keeps three things across draws and frames (`paint/skia_painter/`). **Rasterised glyphs** now come from the glyph-mask atlas both painters share (#2286, below): keyed by font blob id, face index, exact device size, hinting and stem darkening as the thread's text-rasterization policy gives them (#2286 stage 1; on the grid the device amount, off it the amount over the transform's scale), variation coords and a quarter-pixel x bucket. On the atlas's grid (no rotation, skew or uneven scale) a glyph is blitted at a whole device pixel, so tiny-skia's `draw_pixmap` never sees a fractional translation; left to it, a translation of exactly `k + 0.5` covers pixels from `k + 1` but samples the image's row (column) 1 there, so the glyph lost its first row and its first column and drew its last twice. Layout puts a line on a half pixel wherever centring splits odd space (a table cell's `vertical-align: middle`), and since parley 0.12 snaps baselines inside the layout, the sum is often exactly `k + 0.5`: text there read with flat-cut tops and a sliver off a line's first glyph. Pinned by `half_pixel_glyph_blit_tests` (vertically the same pixels one row down; horizontally, since #2286, the half-pixel mask with the same ink). Under any other transform the painter draws the bucket-0 mask at the run's size through it, placed by `glyph_placement` (an axis-aligned one with its edges on whole pixels since #2254, below). swash gets one stable `CacheKey` per font file, where `FontRef::from_index` minted a fresh one per call and defeated swash's own scaler cache. A colour **bitmap** glyph (CBDT/CBLC — Noto Color Emoji, Android's emoji — or sbix) is kept the same way (#804; it painted nothing before): read at its strike's own ppem (the smallest at least the font size, else the largest), premultiplied, then area-averaged to the font size (`glyph_atlas::color_bitmap_glyph`, `scale_strike`) — premultiplied first because swash's own resize filters straight alpha and drags the colour under transparent pixels into the edge; a face with no colour strikes takes the one swash `Render` it always did. The GPU path (Vello) draws colour glyphs itself. **Clip masks** cover only their clip (#3314): each is allocated at its clip's device bounds within the enclosing mask's bounds, so under a damage clip (one paint pass per damage rect since #3312) no mask is bigger than the damage. This needs the tiny-skia fork (`dependencies.md` "tiny-skia Fork"): a fork `Mask` has an origin and reads coverage 0 outside its rect, so drawing through it is byte-identical to drawing through the surface-sized mask it stands for. Each mask's bytes are indexed in its own coordinates; the painter's hand-written reads (the subpixel glyph blit, the opaque image copy, the whole-pixel alpha-mask path, the debug check of a full rect) all go through `skia_painter::mask_view` (`MaskView::at`/`row`/`row_slice`, 0 outside the mask, and `mask_row_mut`), never `data()` with surface strides. A clip that misses the enclosing clip is a 1x1 zero mask with empty bounds. A clip whose path, transformed, is an axis-aligned rect with whole-pixel corners is a **full mask** (#3660): the fork's `Mask::new_full_at`, coverage 255 over its rect and none outside, holding no bytes, so nothing is filled, multiplied or pooled for it and `clip_mask_px` adds 0. The test is on the path tiny-skia rasterises, not on the shape (#3737, `skia_painter/exact_rect.rs`): one contour of at most 32 points, every point a corner of its bounds, visiting all four along the sides (a curve only where it goes nowhere, as a zero-radius corner arc does), so a `Rect`, a `RoundedRect` with no radius and a `BezPath` tracing a rect all qualify, under a flip or a turn by a right angle as much as upright; debug builds check each answer against the rasteriser (`exact_rect::debug_assert_exact`). It is one when there is no enclosing mask, or when its part inside the enclosing mask's bounds lies in that mask's fully covered rect (for a full enclosing mask, always: their intersection); a one-rect damage clip is one too. A mask of bytes whose rect lies in the enclosing mask's fully covered rect (under a full mask, always) is filled and not intersected. `MaskView` reads 255 inside a full mask and `row_slice` gives no slice for one. Reference mode never makes one. A page-sized scroller cost a byte a pixel each frame before (`memory.md`, "A scroller's clip holds no mask"). Every mask is given `set_pixmap_size(surface)`, without which tiny-skia's `fill_path`/`intersect_path` reject a mask smaller than the pixmap. The pool holds byte buffers, not masks: a mask takes the closest pooled buffer that fits, else grows the largest one, and capacities round up to a power of two (at least 4 KiB, at most the surface) so masks that change size a little from frame to frame do not reallocate each time (`paint_surface_allocs` counts each growth). `clip_mask_px` counts each mask's own area, once for its fill and once more for its intersection. **Layer pixmaps** stay surface-sized and pooled as before. A clip is filled, intersected and later zeroed over its own bounds — and not at all when its shape (a rect or rounded rect, kept axis-aligned by its transform) covers every pixel the enclosing clip can let through, since the intersection would be the enclosing mask byte for byte, and filled but not intersected when the enclosing clip is 255 wherever it can be non-zero: a partial repaint inside a scroller no longer fills the scroller's whole box, and one around a scroller no longer intersects it (#907; the painter tracks each mask's fully covered rect, and debug builds check every such claim against the mask itself) — and a layer composites back — and is cleared — only over the area its draws touched (the painter's own bookkeeping, `Touched`: up to four disjoint rects, a draw far from the rest kept apart and one overlapping a kept rect cut to its parts outside it while joining would add more than the smaller covers, so two draws at opposite corners composite two small rects and not the window, #2057; it still ignores `push_layer`'s bounds, so tiny-skia stays blind to `layer_bounds` bugs). Clips under a `position: fixed` box are lifted in place (`Painter::lift_clips`, `clipping-stacking-hit-testing.md`), with no mask rasterised again. **Premultiplied images** live on `DecodedImage::premultiplied()`, made on the first software paint; a live frame source is still premultiplied per draw — unless `SurfaceWriter::submit_frame` found every pixel opaque (checked on the submitting thread, `SurfacePixelData::opaque` / `PaintImage::opaque`), in which case it is never premultiplied, and a draw with no rotation or skew, a positive scale (scaled draws included), whole-pixel destination edges and no clip partial where it lands is a row copy (`TinySkiaPainter::copy_opaque_image`, #361; byte-identical to `draw_pixmap`, pinned by `opaque_image_copy_tests` and the randomized `opaque_image_copy_differential_tests`; counter `opaque_image_copies`). The frame's pixels are an `Arc` shared between the surface and paint (`SurfacePixelData::data`), so collecting a frame for a paint copies nothing. **What stays resident:** the glyph atlas (above, shared with the GPU painter); each translucent cached image's premultiplied copy, beside its straight-alpha pixels for as long as the image is cached (an opaque image keeps none); and the pooled buffers — mask bytes up to 8 surfaces' worth (1 byte/px: 8.3 MB a surface at 4K, 2.6 MB at 1080x2460; in practice far less, the masks being clip-sized) and 8 layer pixmaps (4 bytes/px: 33 MB each at 4K, 10.6 MB at 1080x2460). The pool is trimmed at the end of every software frame (`TinySkiaPainter::end_frame`, called by `build_pixels`): the mask pool to the most mask bytes (buffer capacity) open at once in the last 8 frames, keeping its largest buffers that fit and none larger than any one mask of those frames needed (so a small clip that kept reusing a surface-sized buffer lets it go and allocates its own size once), the layer pool to the most layers open at once, so a deep nesting is given back 8 frames later; an app that goes idle straight after one keeps what that frame needed until it paints again, is resized, or is dropped (`paint_surface_trims` counts releases). `TinySkiaPainter::resize` (`skia_painter/resize.rs`) drops every surface-sized buffer — the clip mask, saved layers, both pools and the surface itself — before it allocates the new surface; assigning the new pixmap over the old held both sizes at once (the heap's high-water rose 14.4 MB above the 4K steady state on the step to it; now 1.4 MB, `mem-probe` scene `resize`). Measured at 1200x800, release, `skia_painter_perf_tests` (before → after): a 40-paragraph text page 116 → 5.4 ms, 40 rounded scrollers 112 → 6.1 ms, 30 opacity layers 205 → 7.9 ms, 60 images 5.6 → 2.4 ms, a 200x40 partial repaint 5.6 → 0.23 ms. What remains of a text frame is the per-glyph `draw_pixmap` (about 0.85 µs a glyph). `TinySkiaPainter::set_reference_mode` turns all of it off, and `skia_painter_oracle_tests` demands byte-identical pixels against it, cold and warm; counters `glyph_atlas_*`, `clip_mask*`, `paint_layers`/`layer_px`, `paint_surface_allocs`/`paint_surface_trims`, `image_premultiplies`.

**A thin software stroke closes its contour explicitly (#2344).** A stroke at most one device pixel wide is a *hairline* to tiny-skia's `stroke_path` (`treat_as_hairline`), as it is to Chrome's Skia, whose coverage is not the stroke's area. tiny-skia's anti-aliased hairline scan converter smears a contour's *implicit* closing segment over two pixels, so a uniform `border: 1px solid` (the fast path in `paint_borders` strokes the border's closed centre-line rect) and a square `outline: 1px` drew their **left** edge half in the page at scale 1, where Chrome 156 and Vello draw a solid line on every side. `TinySkiaPainter::stroke` now gives such a stroke a path whose closing edge is an explicit `line_to` the contour's start: a `Rect` is built that way directly (`explicit_rect`), and any other shape is rebuilt only when a contour closes away from its start (`close_explicitly`); everything else is drawn as before. The hairline itself stays: filling the stroke's outline instead (the first version of this fix) moved a 1px SVG circle's edge from Chrome's 152/103 to 128/127, lost a 0.1px line to tiny-skia's quarter-pixel vertical supersampling, and made a table of 1px borders much slower. Pins: `crates/rinch-dom/tests/it/paint_and_effects/border_edges_2344_tests.rs` and `gpu_border_edges_2344` (one scene, `tests/support/border_edges_2344.rs`: odd positions, a dashed box whose dashes and gaps are sampled, and an outline, at 1x and 2x), `svg_thin_strokes_2344_tests` (a 1px circle and a 0.1px line at 1x, 0.5px lines at 1.5x, against Chrome 156), and the 1px border pixels of `img_content_box_2311_tests`. The 1px dotted border and the dash phase at corners were fixed after it (#2371, #2372; next paragraph).

**Dashed and dotted borders are laid out as Chrome lays them out (#2371, #2372).** `paint/border_dashes/` ports Blink's geometry: `DashEffectFromStrokeStyle`/`SelectBestDashGap` (`styled_stroke_data.cc`), and `DrawLineWithStyle`/`EnforceDotsAtEndpoints`/`DrawCurvedDashedDottedBoxSide` (`box_border_painter.cc`), all in device pixels. A dash is `3w` long with a `2w` gap under 3 device px wide, and `2w` with a `w` gap from 3 px. A straight side is an open line from outer corner to outer corner, with its gap fitted so that whole dashes start and end it (a side too short for two dashes and a gap gets two scaled dashes, and one too short for two dashes is solid). Dotted is square `w` dots up to 3 device px, so a 1px dotted border at 2x is square, and its end dots are drawn whole by Blink's remainder rules (a 1px side of even length doubles its first dot). Over 3 px the dots are round, diameter `w`, with the first and last touching the side's ends. **Corners, sides that differ (`paint_straight_sides`):** the sides paint in Blink's `kStylePriority` order (dashed, dotted and double first, then the 3D styles, then solid), and `blink_cuts` is Blink's `ComputeMiter`. A side is cut on the outer-to-inner diagonal where its neighbour differs in colour or style, unless the neighbour is still to paint and fills its whole band. A solid side beside a dashed or dotted one is mitred there too (`solid_cuts`, filled as a polygon), so an `8px dotted` side keeps the area outside its round dot clear. When a side is dashed or dotted, the sides of each alpha below 1 paint opaque into one layer of that alpha, lowest opacity first (Blink's opacity groups, here one after another where Blink nests them), so a shared corner is not darkened twice (126 as Chrome, not 64). Opaque sides paint last with no layer. **Rounded:** Blink's `BorderWillArcInnerEdge` decides per side. A side whose padding-box corners are both square (a radius no larger than the width) is drawn straight, with its own fitted dashes, under the outer ring clip. A side whose inner edge arcs takes the closed centre line dashed over its perimeter (`n` dashes, `n` gaps), starting at the **left end of the top edge, clockwise** (`centre_line`). Measured: of the eight starts and two directions, only that start (or its mirror image) reproduces Chrome on both a 1px and a 2px rounded border. The path is measured and dashed as Skia measures it (`Measure`): each corner (one cubic, as Skia keeps one conic) is split at its middle until the curve's midpoint is within half a pixel of the chord's, and distances map linearly within a chord. That polyline is shorter than the arc. With true arc length, a 2x `2px dashed; border-radius: 12px` on a 180px box got 76 dashes where Chrome has 75, and drifted a pixel along its edges. A thin pattern is stroked `2.2w` wide under a clip to the ring (`push_clip`). Round dots are filled. A side of a mixed rounded border is clipped to its 45° quad as well. A uniform rounded border with both kinds of side paints them into one layer of its alpha when it is translucent, because they overlap where they meet (`6px dashed rgba(0,0,0,.5); border-radius: 20px 0 0 0`: Chrome's top-right corner is 127, and without the layer it was 64). No dash pattern reaches a painter. Straight sides are filled rects and dots in one non-zero fill per side, or one for a whole uniform border. A dot no cut crosses is kurbo's four-cubic circle, and only a cut dot is flattened: flattening every dot at 0.05 px tripled Vello's path tags on 500 boxes (review of #2391). Before this, dotted was a `[w, w]` dash with round caps, so the caps closed every gap. At 1px tiny-skia drew it as a near-solid line (levels 24 to 28) and Vello as a flat grey one, and every dashed border's phase was fixed at the path's start. Outlines take the same code on their own box. `make_border_stroke` no longer returns dashes. Cost: `dom::full_paint.dashed_borders_500` and `dom::vello_paint.dashed_borders_500` in `rinch-bench`, and `dom::full_paint.dashed_translucent_500` for the opacity layer. Pins: `crates/rinch-dom/tests/it/paint_and_effects/border_dashes_2371_tests.rs` and `gpu_border_dashes_2371` share one scene (`tests/support/border_dashes_2371.rs`, Chrome's rows in `border_dashes_2371_chrome.rs`). It covers widths 1, 2, 3, 5 and 8px, dashed and dotted, odd and even sides, per-side styles and colours, a same-colour mixed-style corner, a translucent dashed/solid border, one whose dashed and solid sides have different alphas (no shared layer then), an `8px dotted` side against solid ones, and rounded borders: radius larger than the width, smaller than it (`8px; 4px`), one corner only, and a long box at 2x. Each box's top-border middle row and left-border middle column must agree with Chrome on every pixel Chrome draws dark (under 64) or light (over 192), and the translucent and dotted-against-solid corners are checked by level. A rounded box may miss 3 per row (antialiasing on the arcs, measured on tiny-skia). Not modelled: Blink's nesting of the opacity groups (where two groups overlap at a corner the blend can differ slightly), a solid side's mitre against a 3D or double neighbour (it keeps its whole-band stroke), and the exact clip polygon Blink uses for a curved side (`ClipBorderSidePolygonCloseToEdges`; this uses the 45° quad). A rounded border with unequal widths still takes the straight path without its outer clip (pre-existing). **Inline elements (#2396):** each fragment of an inline element's box (`paint_inline_backgrounds`, the rects of `inline_background_rects`) draws its border through the same painter as a block (`borders::paint_border_sides`, which `paint_borders` calls with the box's own sides), with `box-decoration-break: slice`: a fragment that does not close the element's left or right edge passes that side at width 0, so the dash layout runs over the fragment's own sides. Before, the fragment's four edges were filled as solid strips whatever the style. The fragment's border is square (the inline background's `border-radius` is not applied to it). Pins: `crates/rinch-dom/tests/it/paint_decorations_2396_tests.rs` and `gpu_paint_decorations_2396` (Chrome's rows of a dashed and a dotted top side, a groove's colours down its top side, and a border wrapped onto two lines whose first fragment has only its left side and second only its right, exact to Chrome 157's pixels since #2607).

**An inline element's image layers (#2884).** A gradient or `url()` on a `display: inline` element is recorded as an `InlineBackgroundSpan` (`ifc::has_inline_background` / `has_inline_image`; the span's colour is transparent, the colour under the layers is `background_underlay`), and `paint_inline_backgrounds` draws each fragment of such an element through the block painter (`background::paint_background`, which also takes its `background-clip: text` mask): the fragment is the painting area and the positioning area is the fragments laid side by side on one line in line order, the fragment at its place in that strip (`box-decoration-break: slice`, Chrome's default), so a wrapped `linear-gradient(to right, …)` continues on the next line where the first stopped. The fragments' widths are measured in a first pass over `inline_background_rects`, only when an element in the paint's window has an image layer. Before, only `background-color` was recorded and a gradient alone drew nothing. Whether an element has an image layer is part of `same_inline_background_inputs` (a change rebuilds the lines). Pins: `crates/rinch-dom/tests/it/paint_and_effects/inline_filter_gradient_2869_tests.rs` (Chrome 158 pixels, both clip routes, scale 1 and 2). Not modelled: a right-to-left element's slice order (fragments are laid in line order, left to right), `box-decoration-break: clone`, and the fragment's own height for a gradient that runs vertically (each fragment takes its own height, as Chrome's slice does for one line).

**What an inline element's fragment holds (#2597, #2607).** A fragment's horizontal extent is the union of the element's glyphs on the line, the **atomic inlines it holds** on the line (any depth of inline elements down), and its edge boxes there less their margins. Each line's content is read once per paint (`ifc::LineContent::of`, through `paint::text::backgrounds::FragmentLines`): its edge boxes, its atomic inlines, and its clusters in byte order. What each element holds is gathered once per walk too (`backgrounds::boxes_held`), as one extent per line in line order, the union of its atomic inlines and inner edge boxes there; each fragment takes that line's entry from a cursor that only moves forward, so a span around a paragraph of padded pills reads at most one entry per line, not every box on every line (#3850: a repaint of a span around 80 pills read 12960 boxes and reads 81, `inline_held_box_visits`, pinned in `perf_held_boxes_3850_scenarios.rs`; its output in `inline_held_boxes_3850_tests.rs`). Three things were missing before: (1) a line holding no text (only atomic inlines) has parley's text range `usize::MAX..0`, which `lines_of_span`'s binary search never matched, so `<span style="border; background"><img></span>` drew nothing; the range is now the empty one where the text before it ends; (2) an element with no text and no edge boxes (a background, no padding or border) recorded no `InlineBackgroundSpan` at all (`walk_inline_children` now records one when it holds an atomic inline, `IfcText::holds_inline_box_since`); (3) the atomic inlines were not in the extent, so a wrapped element's middle line holding only an inline-block had no fragment. **The collapsible spaces a line ends with are no part of a fragment**: CSS Text 3 §4.1.3 removes them, parley hangs them past the line's visual end (the right of a left-to-right line, the left of a right-to-left one or of a left-to-right word set in one), and Chrome 157 ends the fragment at the glyph before them, moving an end edge box that follows them back against that glyph (`MMMM </span>` at a wrap: the right border abuts the M). Not removed: an NBSP, and a preserved space (`pre-wrap`, `break-spaces`); an IFC that preserves spaces anywhere (`InlineLayout::preserves_spaces`, contenteditable roots included) takes nothing out (`ifc::collapsible_space_at`), as Chrome keeps `pre-wrap`'s hanging space in the fragment. Spaces are at the line's end only where they stand visually past all its other content, atomic inlines included: an atomic inline has no byte, so the spaces that end a line in byte order can sit on both sides of one (`<i></i> </span>` at a wrap removes the space after the box, not the one before it), and a space with an inline-block after it on its line is not removed. An element holding nothing but the space its line ends with is its padding and border alone (Chrome: 4px for a 2px border). The same rule takes them out of `getClientRects` (`out_of_flow::measure_span_fragments`' first and last fragment, so `bounding_rect`) and out of hit testing (`text_query::glyph_cluster_in_inline` finds no text over them, so a press there is the block's, as `elementFromPoint` answers). **Each fragment's edges are on whole device pixels** (rounded, as Blink pixel-snaps a fragment's rect; the IFC root's content origin is on the device grid), and a **solid side beside an absent one ends at the box's edge**: the per-side painter (`paint_border_side`) stroked a solid side with kurbo's default round cap, which reached half the width past each end, so an open end's top and bottom sides were a pixel too long; it is `Cap::Butt` now, as the 3D styles' sides already were (a block with only a `border-top` drew the same overhang), and its two ends are on whole device pixels (`snap_side_ends`, under a transform with no rotation or skew), as Chrome snaps box edges: the round caps had hidden that two boxes meeting at a fractional device pixel (a collapsed table's cells, `flex: 1` siblings in 100.4px, at 1.5x) each covered part of the pixel they share, which left a lighter seam (lum 165 in a 136 line; 64 in a black one) once the caps were butt (review of #2623). Pins: `crates/rinch-dom/tests/it/bidi_caret_and_selection/inline_fragments_2597_tests.rs` and `gpu_inline_fragments_2597`, one scene (`tests/support/inline_fragments_2597.rs`) in Inter: an element holding only an inline-block (border and padding, background only, right-to-left with uneven padding), three inline-blocks wrapped onto three lines, text wrapped onto two and three lines and onto three right-to-left, an element ending in its line's space, a `pre-wrap` and an NBSP line; every fragment's ink box and sides against Chrome 157 at 1x and (horizontally) 2x, each element's `bounding_rect` against its `getBoundingClientRect`, and `elementFromPoint` over the removed spaces. Not matched: at 2x Chrome takes the font's ascent and descent rounded at the device size (a fragment is 47 device px tall, rinch's 48); at 1.5x a fractional border width (3px is 4 device px in Chrome, 4.5 here) and Chrome's text advances at the zoomed size differ by a pixel; (fixed since: a fragment's height was the line's content area, which took in an atomic inline taller than the font where Chrome keeps the element's own font's, #3790, below; a wrapped right-to-left element's `bounding_rect` took its border on the wrong side, #2616; an inline element's padding and border were not hit, #2618, see `clipping-stacking-hit-testing.md`). A `double` side is one thin stroke on a block and an inline alike (#1079).

**An inline element's fragment is its primary font's content area (#3790).** Vertically a fragment (its background, its border box, what a point over its padding finds) is the ascent and descent of the element's **primary** font, each rounded (`ComputedStyle::content_area_px`), around its baseline: the line's, or, for an element `vertical-align` moved, its text's where parley put it (`ifc::span_baseline`; `paint::text::backgrounds::span_fragment_rects`). It used to be the line's extent (`ifc::line_ascent`/`line_descent`), and for a moved element its first glyph run's font (`ifc::span_content_box`). Chrome 159 at 20px Inter, its text 19 + 5: a span in `"Rinch Axis Test", Inter` holding a `y` (the face has none, so the glyph is Inter's) is 3..23 from the line top, the axis face's 16 + 4, raised by 10px too; a 12px span is 7..22; a span holding a 40px inline-block is 21..45 in its 45px line; an Inter span in an axis-face line 0..24. It is the box `getClientRects` already answered (`out_of_flow::measure_span_fragments`). An element whose style has no font's metrics read keeps the old answer. **A selection** over a line is cut into pieces where the content area of its text changes (#3826): each piece covers the line box and, where its text stands out of that box (a `line-height` smaller than the font), the content area of the primary font of the element that text is in, around that text's own baseline (one a `vertical-align` moved included). `ifc::line_text_extents` lists a line's text, a glyph run each, with its content area (`IfcTextRange::content_area`, read when the lines are built); `text_query::selection::line_pieces` cuts the range at each change and joins neighbours of one height. What lies between two pieces of text and is not text is left out (#3839, `text_query::selection::Boxes`): an inline element's padding, border and margin (its edge boxes) and every atomic inline but an `<img>` are gaps, as Chrome 159 leaves them (`aaa<span style="padding: 0 10px">yyy</span>bbb` at 20px Inter: `0..34`, `44..77`, `87..124`; nothing over an empty inline-block, an `<svg>`, a `<canvas>`, an `<input>` or a `<button>`); an `<img>` in the range (`InlineLayout::image_boxes`) is a stretch of its own, the line box tall, as is a box the editor names selected (#1120), whose path leaves edges out too. **A selected `<img>` is tinted over** (#3853): the wash under the text leaves the images out (`text_query::text_selection_rects_for_inline`), and each image paints its own stretch (#3866, #3868): `paint::img_element` draws it over the picture and the border, under the outline, inside the image's transform, `opacity` and filter, so a moved, turned or faded image carries its tint and an `opacity: 0` one has none. It is the border box wide and, vertically, the union of the line box (which `position: relative` does not move; rinch moves an atomic inline by a relative span's offset and not yet by its own) and the box where it is drawn (`text_query::selected_image_stretch`, `contenteditable::selected_image_tint`). The stretch is the image's ink (`ink_outsets_in`), and it is damage of its own, since the image may be drawn far from its root. It depends on the image **and** its line box, so nothing of the image's own need change for it to change: `PaintDamage::painted_image_tints` keeps the tint the last paint drew on each image, and an image whose tint is another now is paint-dirty, whatever changed it (`contenteditable::changed_image_tints`, asked by `set_read_only_selection` and when a selected root's lines are built; `RinchDocument::mark_changed_image_tints`, asked of every painted tint after each layout, for lines that are gone). Both are free with nothing selected. Where the images stand in the lines is measured once per layout (`InlineLayout::image_rows`), when a selected image first asks. An empty border box (`height: 0`, no border) has no tint, in Chrome 159 too. Chrome 159, a red 10x10 `<img>` in `20px/30px` under `::selection { background: rgba(51, 154, 240, 0.392) }` (rinch's wash): `175,60,94` over the image, `175,215,249` above and below it; under an opaque `::selection` Chrome draws the tint at 80% (`#00f` over red: `51,0,204`), which rinch's translucent wash never is. The editor's selected boxes (#1120) are its own overlays and are not tinted this way. Pins: `text_and_fonts/selected_image_3853_tests.rs` and `gpu_selected_image_3853` (one scene, `tests/support/selected_image_3853.rs`). Also `selection_paint_3866_tests.rs` and `gpu_selection_paint_3866` (`tests/support/selection_paint_3866.rs`). A zero-height block whose text still shows is washed like any other (`node_paint::degenerate`, #3867). Hit testing over a span's drawn text (`text_query::inline`) still covers the boxes (`Boxes::Covered`). A line box's top is its own block-start and, under positive leading, its bottom the next line's block-start: its *box*, not where that line's text stands out above it, so a line under a line holding a 40px span in `20px/30px` keeps its own `0..30` and the next one's highlight reaches up over it, both painted over the rows they share, as Chrome paints them (#3842). Chrome 159 at `font: 20px/10px`, rows from the line top: Inter then Space Grotesk `-7..17`, `-8..18`; a `y` in `"Rinch Axis Test", Inter` between Inter text `-7..17`, `-4..16`, `-7..17`; a 12px span `0..15` between; a `vertical-align: 10px` span `-7..20` with the rest `0..27`. A layout with no IFC takes its node's primary font (#3829): a text leaf laid out on its own (`text_query::selection_rects_for_leaf`, its parent's style, from `query_selection_rects` and the paint of a leaf's selection) and a text control's value (`paint::field_value`, which scales the content area around the device baseline; each rect carries its line's index, not found from where it stands, #3842; so do its caret and a composition's underline, `form_control::field_caret_on_line`, #3854: at a `line-height` of a few pixels neither the caret's midpoint nor its line's top names its line, and Chrome 159 at 1.25x draws the caret after `bbb` in a 20px/3px `"Rinch Axis Test", Inter` textarea holding `aaa\nbbb` on device rows 55..79, where rinch drew it on line 0's, 51..75; pins `selection_edges_3842_tests.rs`). A control's clip is chosen from what its lines can draw — each line's box, its glyphs' content area and its primary font's around its baseline — not from whether a caret or a selection is up, so a glyph standing out of the padding box is cut focused or not, as Chrome 159 cuts it (#3842: a 10px `font: 20px/10px Inter` textarea holding `Ågjy` draws rows `0..10`; before, it was cut only once its caret or selection stood out). A 20px/10px `<textarea>` in `"Rinch Axis Test", Inter` holding `xyy` selects `0..15`, cut at its top, where it selected the line box, `0..10`. **An element that holds no text on a line** (only an atomic inline) and that `vertical-align` moved has its fragment around the baseline it was moved to (#3829): the inline-block's own baseline on the line, where every element between it and the moved one is at `baseline` (`node::inline_shift::element_baseline_by_boxes`), else the line's moved by the shift. That needs the element's vertical-align span, which `ifc::inline_spans::push_inline_spans` now records for an element without text too (an empty byte range, which `span_shift` reads as no shift). Chrome 159, `a` then a span holding a 10x10 inline-block at 20px Inter: `vertical-align: 10px` gives `0..24` (it was `10..34`), `sub` `5..29`, `middle` `2..26`. Pins: `crates/rinch-dom/tests/it/text_and_fonts/span_primary_font_3790_tests.rs`, `selection_pieces_3826_tests.rs`, `primary_font_paths_3829_tests.rs`, `selection_gaps_3839_tests.rs`, `selection_edges_3842_tests.rs`.

**Rounded clip corners differ between the painters (#2321, open).** Measured against Chrome 156 (headless, software raster) with a black box in one to three nested `overflow: hidden; border-radius: 5px` boxes: all three **multiply** nested clip coverages (Chrome 73 → 21 → 6, tiny-skia 80 → 25 → 8, Vello 65 → 16 → 4 at one corner pixel at 1x), so compounding is right and a difference in one clip's coverage grows with depth. One clip's coverage is where they part: tiny-skia (supersampled, the curve from kurbo at 0.1 px) is near the true area at every scale; Vello flattens every curve at a fixed 0.25 device px (`let tol = 0.25` in the fork's `flatten.wgsl`), so its polygon lies inside the arc and a corner pixel is up to 52 levels short of the area at 1x; Chrome is within about 16 levels of the area at 1x and, at 2x, matches Vello to within 15 levels (its own flattening). At a fractional scale Chrome also snaps the clip box and the box it clips to whole device pixels; rinch drew both at their fractional edges (an edge column 143 against Chrome's 255 at 1.25x on both painters) until #2368, below.

**Box edges on device pixels (#2368).** At a fractional scale factor a box's edges fall between device pixels (a box at `left: 13px` is at 16.25 at 125%), and Chrome draws it from whole ones (`ToPixelSnappedRect`): measured in Chrome 158 at 1.25x and 1.5x, a background, a 1px and a 3px border, an `overflow: hidden` clip (square, rounded, inside a border, nested in another) all have hard edges where rinch drew a one-pixel blend. `paint/pixel_snap.rs` holds the one rule, `snap_edge`: each edge to the nearest device pixel, a tie (19.5 at 150%) up, as `LayoutUnit::Round` (so `-1.5` goes to `-1`), with a millionth of a pixel of slack. It is arithmetic, not `f64::floor`/`round`: on the x86-64 baseline (no SSE4.1) those are libm calls, which were over half of the 9.5% the first version added to `row_shift_damage`; adding and subtracting `1.5 * 2^52` rounds without one, branch-free, so `snapped_rect`/`reach_of` compile to vector code (exact below 2^51 device px, where an `f64` still holds a half pixel; past it within two ulps; an infinity or a NaN comes back as it is). Three things about *where* it applies, each measured: **each edge rounds on its own** (a box is `round(x)..round(x + w)`, so boxes that touch still touch); **from the box's accumulated position**, not its parent's snapped one (a box 1px inside a box at 13px is at 17.5 and starts at 18, not 16 + 1.25 → 17), so `paint_node_unmasked` snaps `device_box` for what the box draws itself (background, borders, box shadows, outline, table-cell fills, backdrop, replaced content: `<img>`, `<svg>`, viewports, surfaces, host textures) and hands its children, its text and its transform origin the unsnapped `x`/`y`; and **in the box's own space, before its transform**, which is never snapped (under `translateX(0.4px)` at 125% the box is snapped to 16 and moved to 16.5, and blends there as in Chrome). `clip_shape` and the damage walk's clip chain cut with the same edges (`clip::padding_edges`: the padding box inset from the border box, each edge snapped). Border widths need nothing: Stylo already rounds a computed border width down to whole device pixels (3px is 3 device px at 125%, as in Chrome), so a padding box inset from a snapped border box is on the grid. The inline-fragment backgrounds (#2607) round by `snap_edge` too. **What must hold the snapped box** — it is up to half a device pixel past the layout box — reads `pixel_snap::box_reach` (the box and its snapped self): the paint cull's `ink_rect`, the damage rects of `compute_damage` and `painted_rect_with`, and the layer-bounds walk (`Walk::node`'s own rect, in the box's own space before its transform, so a transform that scales the box scales its half pixel too). **The recorded subtree reach (#2222) is measured unsnapped**, because it is read back at a scale and a position its measurement does not know: `measure_subtree_reach` walks every box and clip as laid out (`clip::unsnapped_clip_shape`) and records with the rect a per-axis **snap gain** (`SubtreeReach::Within { rect, snap_gain }`): `[0, 0]` when no transform inside moves a box and no box in it has an edge off its own rect (a shadow, outline or tint, or a filter's spread, whose edges are snapped with the box but lie anywhere in a pixel: `[1, 1]`, #3955), else the largest factor any transformed box's transforms carry a pixel of its own space by (`pixel_snap::snap_gain_through`, `|a| + |c|` and `|b| + |d|` of the linear part, folded up through each recorded child reach). `layer_bounds::placed_subtree_reach` places it for the damage: the rect scaled, snapped out (`reach_of`: the untransformed boxes are snapped on its grid, and rounding is monotonic), and grown by half a device pixel times the gain. Before PR #2995's review the reach was snapped at scale 1 and grown by half a pixel after the descendants' transforms, so a child under `scale(12)` moved with its parent at 1.25x left 338 stale pixels (`moved_static_subtree_damage_2222_tests.rs`, `a_scaled_up_childs_snapped_edges_…`). In device space a damage rect is rounded out to whole pixels, which already holds a snapped edge, so nothing changes there without a transform; Vello clips a group layer to its bounds, anti-aliased, so an `opacity` group from unsnapped bounds would cut the snapped background back to a blend. Not snapped: text (glyph placement has its own rules, #1543, #2251), scrollbars (drawn from the unsnapped box), hit testing (CSS px, unsnapped, as in Chrome). Pins: `rinch-dom/tests/it/scroll_and_transforms/fractional_scale_box_snap_2368_tests.rs` (software) and `rinch/tests/it/gpu_box_snap_2368.rs` (lavapipe), one scene (`rinch-dom/tests/support/box_snap_2368.rs`) against Chrome 158's pixels at both scales; `pixel_snap`'s unit tests for the rule.

**Images, shadow masks and nearest tiles on whole device pixels (#2254).** What #2251 fixed for glyphs held for everything else the software painter places with `draw_pixmap` and nearest sampling: at an image edge of exactly `k + 0.5` the fill starts at pixel `k + 1`, whose centre is the boundary between texels 0 and 1 and takes texel 1, so an `<img>` (or a blurred `text-shadow` mask drawn through a non-translation transform, `text_shadow::masked::draw_masked`) lost its first row and column and drew its last twice; under `scale(2)` the first texel was drawn once and the last three times. `skia_painter::snap_image_placement` now rounds each edge of the image's device rect to a whole pixel, half up, and stretches the image to that rect whenever the transform is axis-aligned (any scale, flips included; a rotated or skewed one is drawn as it is, and a rect that would round to nothing keeps its transform). `draw_image` and `draw_alpha_mask` take it, so a half-pixel opaque image is the row copy again (`copy_opaque_image`) and a half-pixel mask the whole-pixel mask fill; `glyph_placement` is the same function, so a glyph mask drawn off the atlas's grid under an uneven scale keeps every texel's share too. A nearest repeating tile (`fill_repeating` with `RepeatTile::smooth` false: `image-rendering: pixelated`/`crisp-edges`, or a whole-pixel tile on the grid) has its phase rounded the same way (`snap_pattern_phase`). Chrome rounds a replaced element's layout position to device pixels: Chrome 156 draws a 4x4 `<img>` at `left: 100.5px; top: 70.5px` at (101, 71), at (100.3, 100.7) at (100, 101), and at `left: -0.5px` from 0, each texel once. It does not snap a CSS transform's own translation: under `translate(0.5px, 0.5px)` Chrome blends the edge pixels, where this painter (nearest, with no blend to give) rounds the edges as for any other axis-aligned placement — a known difference, left as it is. The GPU painter is unchanged (Vello's own sampling at the fractional rect). Not snapped: the element's own background and border, which both painters still draw at their fractional edges, anti-aliased, where Chrome snaps the box. Pins: `half_pixel_image_blit_2254_tests` (half up below zero too, each edge rounded where it falls rather than the width rounded; each texel's pixel count driven through `draw_image`/`draw_alpha_mask` at half pixels and under `scale(2)`; Chrome's pixels for half and other fractional `<img>`s; the issue's logo centred in a cell; rotated and unevenly scaled text keeping its transform, which #2251's translation-only guard had no fixture for).

**The viewport's overflow is `<html>`'s, on the page scroller** (#3501, CSS
Overflow 3 §3.3). rinch has no viewport box: `<body>` stands for it as the page
scroller, and the UA sheet's `body { overflow-y: auto }` for the viewport's
default. When `<html>` is rendered and its `overflow` is not `visible` on both
axes, `<body>` takes `<html>`'s values (`visible` read as `auto`, `clip` as
`hidden`, as on any viewport), and `<html>` stores `visible` as its own used
value, so no ancestor walk (the wheel's chain, scroll into view, the scroll
offset sums) meets it as a scroller or a clip; the computed values are kept in
`ScrollState::root_overflow`. A body that is a scroll container of its own in
Chrome keeps its own: one the **author** gives a non-`visible` overflow (the UA
sheet's value is not the author's) keeps its horizontal overflow, being as
wide as the viewport, and its vertical one only under an author `height` or
`max-height`, since otherwise it grows to its content and cuts nothing. So
`html { overflow: hidden }` stops the page scrolling whatever the body says
(`body { overflow-x: hidden }` or `overflow-y: auto` included), and `html {
overflow: hidden } body { overflow: auto; height: 100% }` scrolls the body, as
in Chrome. `html { overflow: auto } body { overflow: hidden }` scrolls the
page, as in Chrome, whose body grows to its content and so clips nothing. A restyle of
`<html>` that moves these values syncs `<body>` again after the pass
(`style_resolution/taffy_sync/root_element.rs`). With `<html>` `visible`,
`<body>`'s own overflow applies, as before. It used to be that `<html>`'s stored
`overflow-y: auto` (since #3498) made the wheel scroll `<html>`, whose offset
nothing paints. Pins: `rinch-dom/tests/it/style_and_selectors/root_element_viewport_3500_3501_tests.rs`,
`rinch/tests/it/html_root_viewport_3500_3501.rs`.

**Scrollbars.** A scroll container paints an overlay thumb on each axis that is scrollable (`overflow-{x,y}: scroll | auto`) *and* overflowing — 6px thick, 2px margin, 20px minimum thumb (but never longer than its track: a track shorter than 20px is filled by a thumb that cannot travel, #1141), fully rounded, and a neutral 40% that follows the container's palette (see **Styling the bar** below). Both bars are hit-tested over a wider 16px strip along their edge and can be dragged (issue #178). A press on the **thumb** grabs it where it is and only the motion after it scrolls; a press on the empty **track** jumps, mapping its position along the track linearly onto the scroll range (#443 — it used to jump on the thumb too, so grabbing a thumb moved it before the drag began). `ScrollbarTrack::thumb_contains` is the one "is this on the thumb" question, asked by the press and by the resize-zone rule below. Where both are present the bottom-right **corner belongs to neither**: a 16px square (`scrollbar::HIT_THICKNESS`, the hit strip's width) that each painted track gives up at its far end and each hit strip stops at (`Scrollbars::hit_strip`), so nothing paints there, clicking it falls through to the container, and every thumb pixel is grabbable, a short track's included (#1141: the minimum thumb used to be drawn past a track shorter than 20px — into the corner on a box under about 38px with both bars up). Paint used to give up only the other bar's 8px drawn footprint, which left the last ~6px of a thumb at full scroll painted in the square no strip claims (#444). A press that computes no new offset — a grab, or a track press whose jump clamps to where it already is — writes, dirties and fires nothing. **The bars are drawn above the scroller's own positioned descendants** (#1717): a scroller that is no stacking context has its `relative`/`z-index`/contained-absolute rows hoisted to the enclosing stacking context's sequence, so `stacking_paint_order` records it in `PaintOrder::bars` (`DeferredBars`: after the last entry at `z >= 0` whose clip chain runs through the scroller) and `paint_children_with_stacking` draws its bars there, under the scroller's own clip chain, while its `paint_node` skips them (`bars_deferred`). Chrome 155's order, measured with overlay scrollbars: a later positioned sibling, a box above every row's `z-index`, and an absolute that escapes the scroller still cover the bar. **A press takes the bar only where the bar is the topmost thing painted** (#1727), as in Chrome. `find_scrollbar_hit`, asked before any click, is the hit test's own walk (`hit_test_node` under a `Probe`, here `BarSearch`) that also tries each scroller's bars where paint draws them: a scroller's own bars before its children (paint draws them after everything the scroller draws itself, a stacking context's whole sequence included), and a deferred scroller's bars in the enclosing sequence right after its `DeferredBars::after` entry, under its clip chain and the root's clip. That walk reads the sequence with `PaintOrder::bars` (`stacking_paint_order`), cached in the hit cache apart from the plain hit test's copy (`HitCache::order`'s `bars` flag). So a modal backdrop, a popover, a fixed header or a later positioned sibling over a bar takes the press, while a positioned or `z-index` child under it (an `Editor`, whose sheet makes it `relative; z-index: 0`) does not, nor does a positioned box earlier in the sequence than the scroller's last contained entry, which the deferred bar is drawn over. Being the hit test's walk, the search agrees with `hit_test` on what reaches the point (#2684): a scroller past an ancestor's box that does not clip, such as one wider than its parent or under a `display: contents` wrapper (a 0x0 box), is grabbed (#2678, #1441); a clip applies only on the containing-block chain, so an absolute scroller escaping a static `overflow: hidden` box, or a fixed one inside an `overflow: hidden; z-index` panel, is grabbed too; a masked ancestor's box, `visibility: hidden` and `pointer-events: none` (on the scroller; a `pointer-events: none` overlay lets the press through) offer no bar. It costs what a hit test at the point costs, and counts its nodes in `scroll_probe_nodes_visited`. The wheel's geometric fallback (`find_scroll_container_at_point` and its horizontal twin) is the same walk with `ScrollerSearch`: the topmost scroller painted under the point that overflows on the axis, passing over boxes painted above it. Desktop only — on the web the browser draws its own.

That geometry lives in **one place**, `crates/rinch-dom/src/paint/scrollbar/mod.rs`
(`scrollbars(tree, node_id, scale)` → a `Scrollbars` holding an `Option<ScrollbarTrack>` per axis — `None` where that axis has no bar): paint draws
the thumb from it, and `find_scrollbar_hit` plus the `MouseDown`/`MouseMove`
arms in `crates/rinch/src/app/` press and drag it by it. They used to derive it
separately and had drifted (#400) — paint measured the track across the
container's **border** box and input across its **content** box, and input never
knew about the 20px minimum thumb — so a drag did not move the thumb the
distance the pointer moved. A drag now converts pointer distance to scroll
distance through `ScrollbarTrack::scroll_for_drag`, whose denominator is the
thumb's **travel** (`track_len - thumb_len`), not the track length. Anything new
that needs to know where a bar is should ask that module rather than re-derive
it.

**What counts as scrollable content (#765, #396).** `content_extents` measures
the scroll range from the container's **child boxes**, and only from those the
container is the **containing block** of — `out_of_flow::contributes_to_scrollable_overflow`,
which mirrors `out_of_flow_kind`'s walk. The two **must not drift apart**, and
nothing enforces it — `scrollable_overflow_tests` pins this predicate against
Chrome, but no test compares it with `out_of_flow_kind`. They share
`Node::establishes_abs_containing_block` (and, for a fixed box a transformed
ancestor contains, `Node::establishes_fixed_containing_block`, #1372), but
each spells its own `match` on `position` and its own initial-containing-block
test, so a change to either has to be made in both. A `position:
fixed` child whose containing block is the viewport is no part of any scroll
range below it (one under a transformed ancestor reads `absolute` from
`Node::box_position`, and counts as an absolute box against that ancestor); an `absolute` child counts only where its containing block is
the container or below it — walking its DOM ancestors up to the container, one
is positioned or transformed (`Node::establishes_abs_containing_block`), or the
container *is* the initial containing block, which in rinch is the `<html>` box.
Below the container that walk crosses `display: contents` wrappers and, for a
box hoisted into its host out of a flowed inline element (#591), the inline
elements it was hoisted out of — a `position: relative` span among them is its
containing block and the container's content, so the box counts (#1049). A
`display: contents` element is neither, whatever its `position` or `transform`
compute to: it generates no box, so the predicate answers `false` for it and an
absolute under a `display: contents; position: relative` wrapper resolves
against whatever contains the wrapper (#994, measured in Chrome 153). Taffy lays
every out-of-flow box out against its direct parent whatever CSS says, so
without that filter a closed `Drawer` — `position: fixed`, and still rendered
since #751/#761 — made an `overflow: auto` ancestor report 800x600 of content
and paint **both** bars over a div holding 100x50. `visibility: hidden` is not
the rule and must not become it: a hidden box still has a box and still counts,
in rinch as in Chrome. `display: none` generates none and its zeroed rect
contributes nothing without a special case.

A child box is a direct child, or a box reached **through** `display: contents`
children, at any depth (#396): a wrapper generates no box, its children are laid
out in the container's own frame, and the containing-block rule is asked of the
container for each of them — a wrapper contains nothing. `rsx!` emits such a
wrapper for a `for`/`if`/`match` that is an rsx root or a branch's lone node,
for a branch of several nodes, for an embedded `Vec<NodeHandle>` and around
every reactive `{|| text}` (a `for` written straight into an element is *not*
wrapped — its rows are the element's own children), so before
#396 a scroll region whose rows came from one reported no content, painted no
bar and ignored the wheel. An **IFC root's** own inline content is measured from
its inline layout (`Node::text_layout`, at the content origin), not from its
text nodes' boxes: a text node under a contents wrapper or an inline `<span>`
has no box at all, and a direct one's proxy box is border-box-sized, which
over-reported a padded text scroller. Text beside a block child is laid out
by anonymous block boxes (and inside a split inline, #513, by the box around its
fragment), which are in no `children` list — so the walk reads the **box
tree** (`RinchDocument::box_tree_children`), not `children` (#995): each such
box is measured by its rect and by its own lines, so a `nowrap` line wider than
the container counts. The same list holds an out-of-flow box hoisted out of a
flowed inline element into its host (#591), which the element walk never
reached (it saw the inline's `0x0` box); the containing-block rule is asked of
it as of any child, walking its DOM ancestors up to the host: under a
`position: relative` span the span is the containing block and the host's
content, so the box counts when the scroller **is** the block holding the
span's line (#1049), at the span's fragment (#631); with another block between
the scroller and the line it is measured through `overflow_absolutes` (#770, below).
The range the wheel and `scroll_into_view` clamp to is
`content_extents` for a scroll container (`scrollbar::scroll_extents`; a box
that does not scroll joins its descendants' overflow to it, below), less
`visible_extents`; `DomScroll::scroll_height` / `scroll_width` answer it in the
browser's padding-box frame (`max(extent, visible) + padding`, #3212), so
`scroll_* - client_*` is that same range. That holds for a scroll container
only: css-overflow-3 §2.2 extends a scroll container's *in-flow* content by
its end padding and nothing else, so a box that is no scroll container
measures its drawn boxes (absolute, offset, transformed, deep) as they are
(`PaddingAdded::StartOnly`) and gains only its inline-start and top padding;
an `overflow: hidden` box takes the end padding off its deep boxes as the
bars' measure does (Chrome 156 rows in `client_box_3212_tests.rs`). So is layout's own clamp of a scrolled container
(`clamp_scroll_offsets`, which runs after `copy_cached_text_layouts`, since the
range reads this pass's `text_layout`s); each used to be a copy of the walk over `children`
alone, and the clamp copy took back on every layout pass the range the others
granted (a scroller at the bottom of #995's shape snapped from 150 to 50, a
text scroller from 100 to 0). **The walk reads `children` in one pass** where
the box tree is `children` (no anonymous box, no hoist, no split inline child)
and takes `box_tree_children` whole otherwise: `box_tree_children`'s own
borrow test is a second pass over every child, +37% per call on 500 rows.

**Absolutes below the first box (#770).** The walk stops at the first
**box**, so an absolute laid out in any box but its scroll container — under a
`position: relative` wrapper that is no scroll container, a level below its
containing block, or escaping a scroller between it and a containing block
further up — was in no box's range (before #765, in the wrong box's: the
phantom bar). css-overflow-3 gives it to the **nearest scroll container at or
above its containing block** (Chrome 156: a scroller between the box and its
containing block gets nothing, one above the first gets nothing, a
non-scrolling box between passes it up transformed). The layout read-back
lists every laid-out absolute box with its kind (`OutOfFlowState::overflow_absolutes`,
one push), and the container each belongs to is `out_of_flow::overflow_scroller`'s:
from the
containing block — the layout parent, an ancestor further up, or for a
positioned span the block holding its line (`chain_end`) — up the
**containing-block chain** (an in-flow box to its parent, an `absolute` box on
the way to its own containing block, a `fixed` one to the viewport: none) to the
first box that clips; a scroll container (`overflow` `hidden`/`scroll`/`auto`) takes it,
an `overflow: clip` box drops it (it clips what overflows it; not modelled:
`clip` on one axis with `visible` on the other). The initial containing block's
scroll is the page's, which in rinch is the `<body>`'s (UA `overflow-y: auto`;
its scroll carries an ICB box, `chain_to_containing_block`), and the `<html>`
box's when the body does not scroll or does not hold the box. A box its layout
parent already measures (`contributes_to_scrollable_overflow`) is left out.
`content_extents` ends with `extend_with_overflow_absolutes`, which reads a
**memo**, `paint::scrollbar::OverflowAbsolutes` (beside the list):
the first range asked for after the geometry changed walks each listed box up
once (`place_listed`: it finds the container as `overflow_scroller` does and
sums the offsets on the way — each box's layout offset less its scroll, since
`replace_after_scroll` writes an escaped scroller's scroll into the box's
`layout`), and keeps one `(container, right, bottom)` per container; every
later call is one binary search. It is keyed on `HitCache::shape_generation`,
which every invalidation moves — a layout, a mutation, a restyle, a tick that
changes a `HitStyleKey`, and `out_of_flow::replace_all` (it moves boxes after
the clamp below measured them) — and a scroll moves only when it reaches an
extent (a box that does not clip on both axes): a scroll of a clipping box
leaves every listed box's measure where it was. A box with a **transform** on
its way (its own or any box's to the container, identity included) is listed
`live` instead and measured by every call (`border_box_in`, transforms composed
as paint composes them), because a tick writes a transform's value without an
invalidation; so is a box whose way up the walk does not follow (an `absolute`
box between its containing block and the container). Either way, less the
container's end padding, as an `absolute` child counts. **Cost:** a document
with no absolute box pays an `is_empty` per call; with 500 badges a warm call
is a binary search (`abs_badge_extents`), and the read-back pays one push per
box. Layout's clamp first asks `content_extents_in_flow` — the range without
the listed boxes, which only add to it — and measures them only for an offset
past that, so a relayout of a long list scrolled anywhere but its end measures
none of them (`abs_badge_relayout`). An absolute box with no area counts nothing, here and as a child (Chrome
156: `0x500`, `10x0`, `0x0` boxes scroll nothing). Rows:
`tests/it/positioning/abs_scroll_range_770_tests.rs`.

**In-flow boxes below the first box (#2054).** A box that overflows its own
parent inside a scroller — a 300px box in a `height: 50px` child — is in the
range, as in Chrome 158 (it scrolled 0; its absolute twin did since #770):
`content_extents` joins `scrollbar::deep_overflow` to what the walk over the
children measured, where it is drawn (no end padding, no margins). The walk
(`descendant_reach`, shared with `scroll_extents` for a box that does not
scroll) goes down through every box that neither clips nor is transformed nor
is collapsed by block virtualization (`estimated_height`: its estimate stands
for its content); a fixed box, and an absolute one contained above the
scroller, count nothing; a transformed box is listed and measured where it is
drawn on each read. **Cost:** the walk is the subtree, so it is kept per
container (`OutOfFlowState::deep_overflow`, `scrollbar::DeepOverflow` in
`paint/scrollbar/deep_memo.rs`; the walk is `deep_walk.rs`) with a
`WalkSnap` of every box it met: everything the walk reads of it — its box,
the offset `box_origin` adds to it for an atomic inline, its own **content
origin** (padding+border, `ifc_root_content_origin`), its lines' extent, its
`DisplayMode`, whether it clips, is transformed, positioned, displayed or
collapsed, and whether it is the containing block of an absolute or a fixed
box below it. The content origin is there because a box's lines, and the
atomic inlines its inline formatting context places (whose `layout` is
relative to its content box), move with its padding or border while its box
and their `layout` stay put: without it a `padding-left: 150px` on a 280px
border-box box kept an inline-block inside it out of the range (review of
#2961, round 3). The containing-block bits are there because a `filter`
taken off a box puts an inset-less absolute box below it out of the
scroller's overflow with nothing else of either changed. Every read first
checks the boxes pushed paint-dirty, and the parents a subtree left
(`bar_check_parents`), since the last check, and `consume_paint_dirty` runs
the same check before it drains those lists, and starts the next check from
the empty lists only once it has drained both (`after_paint_consumed`): the
bars it records in between read the walk, and a check there that started
from 0 took the parents already checked as new and walked a second time on
every frame a subtree left (`dom::row_shift_damage`, 2000 rows with one
removed: +93% on the batch, perf review of #2961). The walk is not dropped
for what it can follow: it is **brought up to date in place**
(`deep_record.rs`, #2054 perf rework). Every box it met has a record
(`Rec`), kept by box across containers: its `WalkSnap`, the container whose
walk met it, its box-tree parent then, what its children contribute in its
own children frame (`kids`, from where the box places its children, so a box
that moves carries what is below it unchanged) and its own contribution.
The records and the entries are stored by the node's slab slot
(`deep_slots.rs`: a dense list and a slot-to-index table, the whole id
compared on lookup), not hashed, since a check looks up a few per box
pushed. A box has one record, of the
nearest scroller above it, so whatever keeps a walk must be a scroller to
layout too: a split `<span>` with `overflow: auto` counted as one, took the
records of the block in it, and the real scroller above never heard that
block had grown. `Node::scrolls_x`/`scrolls_y` answer false for a
non-atomic inline element, as `clip_axes` does (#4001). **A record lives as long as its box is where the walk met it**
(review of ec70c112c, where 200 rows appended, read and removed left 400
records, and 50 scrollers left their walks): a subtree taken out of the
tree drops the records of its boxes, and the walks of the scroll containers
in it, when it is taken out (`DeepOverflow::forget_detached`, from
`mark_subtree_paint_dirty`, which every removal and every move of a painted
box calls). Both are found by walking the subtree's element tree and its
anonymous block boxes, each box's record dropped by its id whether or not the
box above it has one (a split inline or a `display: contents` wrapper may
have none, #3044), so a removal costs one look at each of its own nodes, and
nothing while no walk is kept
(`testing::deep_overflow_forget_steps`); it used to ask every kept walk
whether its container was in the subtree, climbing from each, and taking
out N rows that each held a scroller cost O(N² · depth) (329 ms for 2000
rows). The element walk also reaches an out-of-flow box hoisted past the
subtree's root to a host above it, which the box tree under the root does
not hold: its walk and records go too. A freed node drops its own (`forget_freed`, from
`NodeTree::remove_subtree` and the anonymous-box frees in `ifc/`); and a
walk dropped to be taken again drops the records it made. The parent of
the subtree's top box is noted, at the next check, as one that lost a child,
and so is a scroll container in the subtree whose walk is kept — only a box
found moved by the check, since a removal drops those walks first (its
children are recorded again); the other parents in the subtree go with it, unnoted
(noting each row of a hidden 1000-row branch made the next check climb from
each, `branch_hide` in `rinch-bench`). So
the memo holds at most one record per box of the kept walks, and a freed
slot's new node (another generation) finds none. The check
(`deep_mark.rs`, `Marker`) marks, scoped to the check by an epoch on each
record: a recorded box pushed paint-dirty is `SELF`, and each record above
it up to the container is `BELOW` (the climb stops at a record already
marked; a climb from the box the last one started from is folded into it,
and still answers the container that one reached); a box with no record
marks from its parent; a freed box is forgotten; a recorded box now under
another box-tree parent is forgotten with its subtree and marks both
parents; a split inline marks its container to be walked again. Each marked
box also **lists the children the marking came up from** (`Rec::first` /
`Rec::next`), unless a child was added or lost under it, which marks it
`STRUCT` (sum all its children again; the parents that lost a child are
noted first, so the rows of a list one was taken from are not listed).
Then each marked container goes once through its children: a child nothing
was marked of answers its kept contribution, a child with no record is
recorded fresh, and a marked one is measured where it is now — its
`WalkSnap` taken again (an absolute box's out-of-overflow rule asked again,
since its size decides it) and only its listed children visited, each one's
new contribution joined to the kept `kids`, unless its old one held an edge
of that span which the new one no longer reaches (`Span::holds_an_edge_of`),
which only the sum over all the children can say. So a box resized among
many siblings visits that box and its parent, not the siblings. The
container is walked again only where the records cannot follow: a box whose
kind changed (`WalkSnap::same_kind`: whether it clips, is transformed,
positioned, displayed, `contents`, collapsed or a containing block, its
`DisplayMode` or its content origin; its box, inline offset and lines may
change), a box met under another parent or by another walk, a box that
entered or left the container's overflow, a split inline, or a change to the
container's own kind. The reach is then taken from the children's records as
a fresh walk takes it: what is below each top box (the first box below the
scroller, through `display: contents` wrappers), unless all of it is inside
that box's border box (`containing_rect`), which the scroller's own measure
counts at least as far. A hover colour measures the one box; a row removed
from a long list measures each row that moved (one box each: nothing below a
row moved with it) and nothing else. **What it still costs:**
`row_shift_damage` (2000 rows, one removed) is +9.3% on `main` (12.44M →
13.60M Ir in one local run; the dropped-walk version was 15.10M), because main counts
none of this: main's range is the scroller's children alone, which is wrong
for #2054 (a box overflowing its own parent is in Chrome's range) and only
happens to equal the right answer when, as there, nothing below a row
overflows it. Measuring a moved row exactly is about 600 instructions
(`WalkSnap::of`, its contribution, the climb that marks it and the visit;
the check was about 1.17M Ir for the 1986 rows that moved), so
the cost is the price of the right range on such a frame, not a walk. A
whole-document restyle drops every entry and record; a removed container's
entry is freed. A read in between is a lookup,
the check of what was pushed since the last one, and a measure of the listed
transformed boxes. Layout's clamp asks the in-flow range first
(`content_extents_in_flow` leaves this out, as it leaves out the listed
absolutes), so a relayout scrolled within it walks nothing. Pins: `tests/it/bidi_caret_and_selection/geometry_queries_2257_tests.rs`
(`SCROLLERS`), `tests/it/scroll_and_transforms/scroll_range_descendants_2054_tests.rs`,
`tests/it/scroll_and_transforms/deep_overflow_kept_2054_tests.rs` (the walk and measure counts
`testing::deep_overflow_walks` / `deep_overflow_measured`, and the
`kept_matches_fresh` scenarios, each against a fresh document) and
`tests/it/deep_overflow_kept_fuzz_2054_tests.rs` (random edit sequences against
a fresh document at every read, in two sibling scrollers, with text replaced
and boxes moved between them; `RINCH_KEPT_FUZZ_SEEDS=<n>` runs more), and
`tests/it/scroll_and_transforms/deep_overflow_kept_records_2054_tests.rs` (what the memo holds as rows
and scrollers come and go, `testing::deep_overflow_held`; a move pinned by
its walk and measure counts; one child resized among 51).

**A box that does not scroll (#2223).** It has no range for a bar or the
wheel to agree with, so `DomScroll::scroll_width` / `scroll_height` on it
answer `scrollbar::scroll_extents` (plus its start padding, #3212): its own measure with drawn boxes counted as they are, joined with every
descendant that overflows its own parent, as Chrome 158 counts them — each
box's border box (no margins), at its offsets down the chain, transformed
where it is drawn (and not entered), its own lines (a `nowrap` line wider
than it), walking into each box that neither clips nor is transformed; a
fixed box, and an absolute one contained above the container, count nothing.
A `260px` box holding a `260px` child holding a `460px` grandchild answers
460 (it answered 260). The walk is the whole subtree, run only when asked;
`content_extents` itself, and so every scroll range, is unchanged. Pins:
`tests/it/bidi_caret_and_selection/geometry_queries_2257_tests.rs`.

**A range that moves damages the bars.** A bar is drawn from its container's
range, and the range moves with content the container's own box does not
change for — a box moved past its edge, a row grown, a child removed — so
nothing named the bar: a partial frame kept no thumb where one had appeared,
or the old thumb's length. It was reachable with a narrow in-flow row before
#770; #770 made it reachable from every absolute box on a page (the split
runtime's random sequence moved a 200px bar to `left: 210px` in a 400px page,
and the partial frame drew no page bar where the full frame did — batch
#2062). Now `PaintDamage::painted_bars` holds each scroll container's
`Scrollbars` (scale 1) as the last paint consumed it, and
`paint::bar_watch_scrollers` names the containers to check: every scroll
container that is an ancestor of a paint-dirty node whose **geometry** may
have moved (never painted, `prev_layout != layout`, its unrounded Taffy rect changed (#2116), its `position` changed, or
a transform on it now or when painted) or of a parent a subtree left
(`PaintDamage::bar_check_parents`, pushed by `mark_subtree_paint_dirty` for the
subtree's root), and every dirty container itself. Any container whose range
a box reaches is its ancestor (an absolute box's is at or above its
containing block). A dirty node whose geometry held — a colour, a caret blink
— measures no range. `compute_damage` names, for each whose bars differ from
the record, the strip of each axis whose track changed (10px along that edge:
the 6px bar 2px in, and its anti-aliased edge; both strips when anything but
the tracks differs), clipped by its clip chain and attributed to no node (a
bar is drawn by its container's paint or after its last positioned
descendant, #1717). The two strips share one rounded edge, so they stay two
rects instead of merging into the container's box. `consume_paint_dirty`
records the same set, and after a whole-document restyle (which pushes
nothing) re-reads every scroll container, so a container with no record
painted no bar. Pins: `crates/rinch/src/app/tests/scrollbar_range_damage_tests.rs`.

Limits, all pre-existing. **#769 is fixed**:
the wheel's finders — `find_scroll_container` / `find_horizontal_scroll_container` (test-only since #2084's review; the wheel now walks with `wheel_scroll_target` over `scrollbar::can_scroll_toward`, itself on `overflows`),
their `_at_point` twins, and the body fallback the two walks share — used to
compare the content extent against the container's **border**-box size where
`scrollbars` compares it against the content box, so a padded or bordered
container whose overflow was smaller than its `padding + border` painted and
let you drag a thumb the wheel routed straight past. That window is narrow,
which is why it was rarely seen — not because components avoided it: the
`Drawer` body, `FloatingPanel` body, `Select` dropdown, the menu-bar dropdowns
and `Code` are all padded or bordered scroll regions, and had the bug.
`paint::scrollbar::visible_extents` is now the one content-box computation:
`scrollbars`, `DomScroll::client_height`/`client_width` (which add the
padding to it: they answer the padding box, as a browser's do, #3212), layout's
`clamp_scroll_offsets` and the four wheel-routing walks all call it, the walks
through `paint::scrollbar::overflows` — the same move #400 made for
`content_extents`. `overflows` is the scrollable-and-overflowing half of
`scrollbars`' test and deliberately **not** its `--rinch-scrollbar-width: none`
half: that removes the bar, not the scrolling (as `scrollbar-width: none` does
in Chrome). The body fallback now also asks `scrolls_y()`/`scrolls_x()`, so an
`overflow: hidden` body is no fallback wheel target (CSS-correct). The
clamp holds the x offset too since #3928 (#1368).
(`apply_scroll_into_view` measured a scroller's band from its border-box top
against its content-box height until #842 made it the padding box, #1367.)

**A scroller's range is Chrome's whole-pixel range (#2116).** Taffy rounds
a box's edges where they are on the page (its *location* too since #2437,
`round(abs) - round(parent abs)`; it used to round that on its own), so the
rounded rects of a container's children need not add up to its rounded size:
the in-window menu bar's two-item dropdown (border 1, padding 4, two 32.8px
rows and a separator) fits exactly and measured a pixel past its content box at
some vertical positions, so it painted a bar and took the wheel. An IFC root
did the same from the other side: its lines are unrounded (three 24.8px lines
are 74.4px) and its box rounded to 74. Chrome 156 rounds the scrollable
overflow and the padding box each to a whole CSS pixel (from 1/64px layout
units), independently of the box's position and of the device scale (measured
at 1, 1.25 and 1.5), and shows a bar when the first is larger: 0.4px of
overflow is none, 0.5px is a pixel's range. So for a box that scrolls on either
axis, `content_extents` (`scroller_extents`) measures from Taffy's
**unrounded** layout — the container's size, and the rect of every box Taffy
laid out directly in it (`child_rect`; a box whose `layout` is not Taffy's
rounding of its unrounded rect — `rounded_location` from the container's
unrounded origin — such as an absolute one moved by a scroll, is read
rounded) — and an overflowing scrolling axis reports the content box plus that
whole-pixel range, so the bar, `overflows`, `can_scroll_toward`, the wheel's
walks, layout's clamp and `scrollHeight` all read one number; an axis that
fits keeps its measure, capped at the content box. The rounded rects also
mis-sized real overflow: a 100.4px box with 2.3px padding and ten pixels of
overflow measured a range of 8.3 at some positions (Chrome: 10). The range
then lands on the device grid as before (#1543). Pins:
`rinch-dom/tests/it/scroll_and_transforms/subpixel_overflow_2116_tests.rs` (the dropdown, an IFC root,
Chrome's threshold at three client heights, and whole-pixel overflow, each at
ten positions and three scales; the half-pixel thresholds on both sides; the
horizontal axis). On the web the browser decides, and these are its answers
for the same markup.

**Right-to-left scroll containers (#2546).** A `direction: rtl` box scrolls
from its **right** edge, as Chrome does (`scrollbar::scrolls_from_right`):
its scrollable overflow is measured leftward from its content box's right
edge — every contribution `content_extents` counts also grows a left reach
(`scrollbar::Reach`): an in-flow box's margin box at its static position
(`margin-left` counting as `margin-right` does in ltr), a box where it is drawn
with the container's `padding-left` (its inline-end padding) taken off, and an
IFC's or anonymous box's lines from their leftmost line offset (parley aligns
an rtl line wider than its box to the right edge, so it overflows to the
left, `lines_left`) — so overflow past the inline-start (right) edge is
never scrollable, as overflow past the left edge of an ltr box is not. The
horizontal offset (`scroll_offset.0`, `scrollLeft`) is **Chrome's**: `0` at
the start, where the content's right end shows, and negative toward the left,
down to `-range`; `scrollbar::scroll_bounds` is the one `(min, max)` every
writer clamps to — the wheel and drag auto-scroll
(`RinchApp::scroll_horizontally_by`, the smooth-wheel targets),
`can_scroll_toward`, the bar (`ScrollbarTrack::min_scroll`: the thumb is at
the right at `0` and a drag or track press writes negative offsets) and
`scroll_into_view` (whose `nearest` is mirrored, so a target wider than the
scrollport aligns to its right edge, Chrome's `inline: 'nearest'`). Paint, hit
testing, damage and the absolute boxes placed past a scroller subtract the
offset as they always did, so a box laid out at `x = -100` shows at the left
edge at `scrollLeft = -100` with nothing direction-aware there. An offset goes
on the device grid **toward 0** on both sides (`snap_to_device`), so a
negative one clamped to the range stays in it. An empty range is `(0, 0)` and a snapped offset is never `-0.0`.
An rtl `nowrap` line is aligned within its box whatever its `text-align`
(`aligned_away`): a short one lands where its alignment puts it, and one
wider than the box is start-aligned at the right edge and overflows to the
left, where the scroller reaches it (CSS Text 3; Chrome 157). `onscroll`'s `scroll_left` and
`DomScroll::scroll_left` report the negative value, which is what the
browser reports on rinch-web. Before #2546 an rtl scroller's content was laid
out left to right instead (#2543's stopgap, `lays_out_rtl`), and an rtl page's
own left overflow could not be scrolled to. The viewport's direction is the
`<body>`'s here (the box that scrolls the page), where CSS takes the root
element's; they differ only when `<body>` sets its own `direction`. Not
clamped on layout, as on ltr: layout's clamp is vertical-only. Pins:
`rinch-dom/tests/it/scroll_and_transforms/rtl_scroll_container_tests.rs` (Chrome 157: block, flex,
grid, padding, margins, absolute and relative boxes, an IFC's lines, an rtl
page), `rinch/src/app/tests/rtl_scroll_2546_tests.rs` (wheel, bar, reveal,
`onscroll`).

**Cost.** Only the in-flow boxes' margin boxes are read unrounded (the walk
keeps them apart from its other contributions, `Measured::flow`), and that
walk is memoized per container (`scrollbar::KeptExtents::flow`) keyed on
`Invalidation::layout_epoch` — moved by a layout pass, a text-only IFC rebuild,
`out_of_flow::replace_all` and a subtree's removal, and deliberately not by a
paint-only restyle or a scroll (`HitCache::shape_generation` moves on every
paint-dirty push, so a hover frame walked every row unrounded: +3.8% on
`shell::hover_frame`). Every measure makes the rounded walk it made before,
monomorphized so it has no per-box unrounded branch
(`extend_with_children::<false>`), and then a lookup. Layout's clamp first
asks the rounded in-flow measure (`content_extents_in_flow_rounded`) and
skips any offset more than `ROUNDED_RANGE_SLACK` (4px) inside it, so a
relayout of a long list scrolled anywhere but its end measures nothing
unrounded. Callgrind against main (`abs_badge_extents`, 500 rows): 143904 →
142082; `abs_badge_relayout` unchanged.

**A container's whole extents are kept too** (#3934,
`scrollbar::KeptExtents::extents`), so a read of the range — a bar's paint, a
wheel event, a drag, a write of `scrollTop` — with nothing changed since the
last one walks nothing. Before, each made the rounded walk, and since #3928 so
did every write (`abs_badge_scroll`, 500 rows: 73,393 → 169,152 instructions).
Kept for a box that scrolls and for an `overflow: hidden` one; `scroll_height`
of any other box walks each time. A `<textarea>` is measured each time too: its
extent is its text, which a typed edit writes with no mutation that
`shape_generation` counts, and it has no rows to walk. What drops them:

| Change | What says so |
|---|---|
| A layout, a mutation, a restyle, a removal | `HitCache::shape_generation` (and `layout_epoch`, which clears the memo) |
| A scroll of a box below that does not clip on both axes | `shape_generation`; a scroll of one that clips changes no extent |
| A tick of a transform the extents read | `NodeTree::region_generation`, compared only by extents that read one, so an animation elsewhere drops nothing |
| A tick that takes a transform to or from the identity | `KeptExtents::note_tick`, called by both ticks: a box at the identity is not noted as a transform read |
| A push that changed the walk of what is below the children | `DeepOverflow::changes`: every read of a box that scrolls has that walk checked, as when every read measured (an `overflow: hidden` box does not use it) |
| A box `resolve_layout` places after its clamp has measured (a list marker) | `resolve_layout` drops them before it settles the scroll writes, if anything in it invalidated |

With a layout owed (`NodeTree::layout_is_current` is false) they are neither
read nor stored: a tick or a restyle may have written a style whose boxes are
not laid out yet. A paint-only restyle drops them although most cannot move a
range; the paint it asks for measures them again for its bars, before the next
write. A new way to move a box or change what `measure_content` reads, with
none of these moving, must call `KeptExtents::forget_extents`. Pins:
`tests/it/scroll_and_transforms/scroll_extents_kept_3934_tests.rs`, one test
per kind of change, and the count of children measured
(`testing::scroll_extent_children_measured`), 0 for a write at 50 and at 500
rows. One read is not free: the first after a scroll of a scroller *inside* this
one, whose push has the check go over this one's own children once, with none of
them measured.

**Table cells are aligned before the clamp measures** (#3935).
`vertical-align` moves a cell's content after the compute, and it used to do so
after the clamp too: the clamp measured the content at the cell's top, a range
short by the shift, so an offset at the end was pulled back on every layout, and
`DeepOverflow` went on answering the short range until something below the cell
was pushed. `align_table_cells` now runs first on every path that clamps, and
pushes each box it moves and each cell whose shift is not the one it had
(`TableCell::settled`), which is what `DeepOverflow` listens to. Pins:
`tests/it/scroll_and_transforms/table_cell_scroll_range_3935_tests.rs`.

Two limits. Only an in-flow box Taffy laid out directly in the scroller is
read unrounded: an absolute, hoisted, `sticky` or `relative`-offset or
transformed box *where it is drawn* (whose `layout` is written after Taffy,
or which is measured with the rounded walk's other contributions) and an
inline one placed by its line are still read at their rounded rects, against
the unrounded client box, so their sub-pixel overflow can still decide a
pixel the wrong way. And only the *difference* is Chrome's:
`content_extents`/`visible_extents` (from which `scrollHeight`/`clientHeight`
are made, adding the padding) can each be a pixel off Chrome's rounded value
while the range between them is right.

**A sub-pixel change that moves the range damages the bar.** The range is
measured unrounded, so content growing from 100.4 to 100.55px in a 100px
scroller gives it a pixel's range while every rounded rect holds (the row stays
`{y: 10, h: 90}`). `PaintedState::unrounded` records each node's unrounded
Taffy rect at `consume_paint_dirty`, and `geometry_may_have_moved` compares it
last, after the rounded checks, so a dirty node whose box held at both
precisions still measures no range. Pin:
`scrollbar_range_damage_tests::a_sub_pixel_growth_that_crosses_the_whole_pixel_range_damages_the_bar`.

**How each box counts (#776, #775).** `extend_with_child` gives every box two
contributions, as Chrome 156 measures them. An **in-flow** box (anything but
`absolute`) counts its **margin box** at its *static* position — the layout
rect less a `relative`/`sticky` offset (Taffy places the box at the offset),
grown by the *declared* end margins (a percentage against the container's
content width, `auto` as 0, negative never below the border box; an
over-constrained block's used `margin-right` is negative and Chrome still
counts the declared one). Chrome extends that in-flow area by the container's
end padding, which cancels against the frame difference, so it is measured as
is. Separately, the box **where it is drawn** — an `absolute` box's border box,
a `relative` box at its offset, and either one's `transform`ed bounding box
(`compose_node_transform`, then `transform_rect_bbox`) — counts with no
margins and **without** the end padding, so it is measured less the
container's `padding-right`/`padding-bottom`. An `absolute` box has only that
second contribution: translated back inside the padding box it overflows
nothing, whatever its untransformed size. Before this every box counted its
untransformed border box plus the end padding — no margins, no transforms, an
`absolute; inset: 0` overlay (`LoadingOverlay`) in a padded scroller painted
two bars, and a `relative` box offset toward the start lost range Chrome gives
it. Two kinds of in-flow box count their border box alone: a non-replaced
`display: inline` box (its block-axis margins do nothing, CSS 2.1 §10.6.1, and
its inline-axis ones are in the line the container's inline layout measures;
a replaced element at `display: inline` is `DisplayMode::InlineBlock` and keeps
its margins), and a **grid item** (`ContainerFrame::grid`): Chrome counts the
grid's *tracks*, not an item's margin box, and layout does not keep them, so a
margin box overshoots (`margin-right: 300px` past a 100px column: Chrome 0) and
the border box, as before #776, under-counts only where a margin grows an
`auto` track (Chrome 86x46 and 0x120 in the pinned rows, rinch 0). Rows:
`tests/it/scroll_and_transforms/scroll_range_margin_transform_776_tests.rs`. Not counted yet:
a margin that collapses through a child's end (a `height: auto` child whose
last child has `margin-bottom: 80px`: Chrome 30px of travel, rinch 0).

**Styling the bar (#416, #3512).** The real `scrollbar-color` (inherited) and
`scrollbar-width` (not inherited), and two inherited custom properties,
`--rinch-scrollbar-color: <thumb> [<track>]` and `--rinch-scrollbar-width: auto
| thin | none`: a real value that is not `auto` wins, and the custom property
decides where it is `auto` (`computed_style/from_stylo/scrollbar.rs`). One
custom declaration on `:root` restyles every scroll region.
`thin` is a 4px thumb; **`none` removes the bar from paint *and* from hit
testing**, so an app drawing its own can switch rinch's off rather than cover
it up. A track is painted only when a second colour is given.

The custom properties came first: until stylo 0.21 both real properties were
**gecko-only in Stylo**, a codegen-time filter that made the servo build drop
the declaration. Stylo 0.21 parses them behind `layout.unimplemented` (which
rinch turns on), and #3512 started reading them.

**The page's bar takes `<html>`'s real values** (css-scrollbars-1 §2, §3), and
the page scroller's programmatic scrolls take `<html>`'s `scroll-behavior`
(CSSOM View §12.1); `<body>`'s own real values of the three reach neither, as in
Chrome. `<html>`'s are kept in `ScrollState::root_scroll_style` and stored into
`<body>`'s style (`RinchDocument::apply_viewport_style`), unless `<body>` keeps
its own vertical overflow (a scroll container of its own, above), whose bar and
scrolls are then its own. One style per box: a `<body>` that keeps only its
horizontal overflow draws both bars with `<html>`'s values. `<body>`'s
`--rinch-scrollbar-*` still apply where `<html>`'s real value is `auto` (it
inherits them from `<html>` unless it declares its own). A restyle of `<html>`
that moves these values syncs `<body>` again after the pass, with no layout.
`scroll-padding` belongs to the viewport too (css-scroll-snap-1 §5.1): `<body>`
stores `<html>`'s (`RootScrollStyle::scroll_padding`) on the same terms, and a
scroll into view reads it (`rinch/src/app/scroll_into_view.rs`).
`scroll-snap-type`, `scroll-padding`, `scroll-margin` and `scrollbar-gutter`
were gecko-only in Stylo 0.22 and dropped at parse; rinch's Stylo fork parses
them (`dependencies.md`, "Stylo Fork"). The snap properties drive scroll
snapping ("Scroll snapping", below), and rinch's bars are overlays, so
`scrollbar-gutter` reserves nothing, as for overlay bars in a browser. Pins:
`rinch-dom/tests/it/style_and_selectors/root_element_scroll_style_3512_tests.rs`,
`scroll_snap_properties_tests.rs` beside it, and
`rinch/src/app/tests/scroll_padding_tests.rs`.


### Scroll snapping

css-scroll-snap-1 on the desktop (#3630); the design, with every Chrome number
the tests pin, is `docs/design/scroll-snap.md`. The web backend gets it from
the browser.

- **Registry.** `assign_shared_style` lists each scroll container whose
  `scroll-snap-type` is not `none` in `ScrollState::snap` (one field test per
  assignment; nothing is listed in a document without snapping, and every entry
  point returns at once on an empty list). A change to a snap property
  (`snap_style_eq`: type, align, stop, margin, padding) sets
  `ScrollState::snap_owed`, so the layout pass re-snaps even when the layout
  epoch did not move.
- **Choice** (`rinch_dom::scroll_snap`). `geometry.rs` measures a container's
  areas (border box plus `scroll-margin`, aligned in the snapport, which is the
  scrollport less `scroll-padding`; rtl swaps start and end on x) on each call,
  uncached. `choose.rs` picks per axis by `SnapStrategy`: `End` (nearest the
  intended offset, `scroll-snap-stop` ignored, as Chrome does for a pixel
  scroll), `Wheel` (nearest the notch's end among the positions ahead; a
  covering area's edges are not stops), `LineKey` (the next position ahead,
  covering edges included) and `PageKey` (nearest the page's end among those
  ahead, held at the first `always` area it would pass). Inside an area that
  covers the snapport a notch or arrow moves a line. Proximity snaps only
  within a third of the snapport.
- **Programmatic writes** (`dom_impl::scroll`) snap as written with `End`,
  unless a layout is owed (`layout_is_current`), in which case the write stands
  and the re-snap after the layout settles it. A smooth write glides to the
  snapped offset.
- **Re-snap after a layout** (`resnap.rs`): each container returns to the area
  it last rested on (`SnapRecord`) if that area is still there, else chooses
  `End` from where it is. A container mid-gesture (`snap_gesture_began` until
  `snap_gesture_ended`, `snap_busy`) is skipped; its gesture settles it.
- **Gestures** (`rinch/src/app/scroll_snap.rs`, `SnapGestures`). A line wheel
  counts whole lines (fractions add up; a turn of direction resets) and moves
  to the `Wheel` choice from where the running glide is headed. Keys choose
  `LineKey`/`PageKey`; Home and End go to the edges. A pixel wheel, a scrollbar
  drag, a drag auto-scroll and a page scroll owe a settle (`Wait`): a pixel
  wheel's comes `WHEEL_SETTLE_MS` (150) after its last event; with
  `PlatformEvent::ScrollGesture` phases (winit's touchpad phases on macOS and
  Wayland) it waits while fingers rest, `MOMENTUM_GRACE_MS` (100) after the
  lift for a coast, and for the coast's end. A lost end is made up after
  `LOST_END_MS` (500, Chromium's wheel latching timeout), even for resting
  fingers; a press, the pointer leaving the window and a focus loss end the
  fingers' gesture at once (#3658). A fling (a momentum cycle) chooses `PageKey`
  from where its decaying deltas predict it ends and glides there on
  Chromium's snap-fling curve (`scroll_snap_fling.rs`, `CurveKind::Fling`).
  The settle glides on the wheel curve (`CurveKind::Wheel`) to the `End`
  choice, exempt from a `lock_scroll` (`WheelAnimation::settle`); it is skipped
  within `max(0.5, 1 / scale)` px. A line or key glide that stops short of its
  target settles from where it stopped. Windows touchpads come through
  DirectManipulation (`shell/rinch_runtime/windows_touchpad.rs`, untested on
  Windows, linted by `check-windows`); a window whose setup failed keeps wheel
  messages until the shell drops it, when `WinitWindow`'s `Drop` forgets it,
  so a later window with the same handle is set up afresh (#3686:
  `touchpad_failures.rs`). `animation_deadline` includes the next settle, so
  the loop wakes for it. A scroll into view aligns the target, then snaps with
  `End`.
- **Events** (#3694, design §5). `SnapRecord` keeps `reported`, `heading`
  and `fresh`; `scroll_snap/events.rs` queues `SnapEventRecord`s in
  `ScrollState::snap_events` as a rest names its areas (`rest`, from
  `snap_gesture_ended` and `resnap_one`) and as a gesture heads somewhere new
  (`snap_heading_to` where the target is chosen, `snap_track` after a pixel
  move; both only for a container with `data-onscrollsnapchanging`). An event
  is queued only for a container with its handler's attribute (`snap_hears`);
  the record follows either way. The re-snap reports `scroll-snap-type: none`
  as a change naming nothing and drops a container without a box (its own or
  an ancestor's `display: none`, `lacks_box`) silently. The shell drains the queue with the
  `onscroll` clamps (`dispatch_scroll_clamp_events`): `changing`s, then
  `onscroll`s, then `change`s (`app/scroll_snap_events.rs`); a non-empty queue
  is owed work (`has_owed_scroll`). The web hands the browser's own events to
  the handlers (`rinch-web/src/event_delegation/scroll_snap.rs`).
- **Not done**: scroll anchoring, touchscreen flings, writing modes (design
  §6).

Pins: `rinch-dom/src/scroll_snap/choose_tests.rs`,
`rinch-dom/tests/it/scroll_and_transforms/scroll_snap_{,events_}tests.rs`, and
`rinch/src/app/tests/scroll_snap_{wheel,keys,gesture_end,events}_tests.rs` on the
shared fixture `scroll_snap_fixture.rs`; the web's in
`rinch-web/tests/it/document/scroll_snap_events_3694.rs`.

The `auto` default is **not a fixed colour**: the thumb is 40% black or 40%
white, chosen by the luminance of the container's computed `color`. A light
theme's text is dark, so the thumb is the 40% black it has always been; a dark
theme's text is light, so it flips to white and becomes visible — which is the
whole of #416, with no opt-in. Only the polarity follows the palette, so a
`color: red` container does not get a red thumb; `color` is read rather than
`background-color` because backgrounds are transparent by default.

**Viewport holes: a `GameViewport` is the base layer (#1866).** Nothing painted beneath a
punching `data-viewport` node in paint order shows inside its box (its border box, rounded by
its own `border-radius`); what paints after it (its border and children, later siblings, a
higher `z-index`, popups) draws over it as usual. Where paint reaches the node (in the element
arm of `crates/rinch-dom/src/paint/node_paint/element.rs`, after its own background and inset shadow, before
its border), one of two things happens:

- **The GPU window and the embed overlay split it** (`offer_base_split`): the node is offered to
  the painter as a **base** surface (`SurfaceSplit::base`, `BaseSplit`), which #1865's slicing
  takes out of the scene like a `RenderSurface` (region, `own` = the fitted image, `ancestors` =
  the clips open around it, `above_in`/`above_out`) plus a `clear` coverage, the box under its
  radius (`BaseSlice`). **Nothing is erased in the scene**: below keeps the viewport's own
  background and everything beneath it, and the split compositor replaces it inside the clear
  (`fs_surface`'s base term: `below · (1 − clear)`, black under a letterboxed CPU frame, #354, then
  the game `· own` over that, then `above_in`, the ancestors' `mix`, `above_out`; *How
  `GameViewport` fits on the split path* in `docs/design/split-layer-gpu-surfaces.md`). The
  runtime hands paint the viewports it may split (`set_base_viewports`, name → id, frame size,
  letterbox) and the GPU textures (`SplitFrame::set_base_views`) or uploaded CPU frames
  (`upload_split_frames`) the compositor samples; the UI is then rendered over the window's own
  base, not transparent. A new game frame is a recomposite from the kept slices, no repaint; a
  frame of another size marks the node damaged. The embed overlay
  (`RinchOverlayRenderer::render(device, queue, &mut ctx)`) paints with
  `set_bases_without_game`: every punching viewport is a base with no texture, keyed
  `BASE_WITHOUT_GAME_IDS + node id`, and `composite_straight` writes the overlay texture in
  straight alpha. A renderer that does not hold the context's last sliced frame (a new one after a device loss, or after another renderer's or context's turn) has the frame painted again (frame stamps, #1976: `docs/internals/game-engine.md`). A tainted slice (grayscale over a viewport: D5a) repaints that frame with the
  viewports cleared in the scene, as `scene()` does; with no game to keep out of the scene there
  is nothing to suspend, and the next painted frame tries the split again.
- **Otherwise it is erased in the scene** (`clear_viewport_box` → `Painter::erase`, an opaque fill
  composited `destination-out`): the software painter always, `RinchContext::scene()` (a host
  rendering the scene with its own Vello), and a GPU frame whose base split was **refused** (a
  group effect around it, a rotation or skew, an overlap with an earlier split, the memory cap,
  a taint). A refusal is reported (`take_base_refused`) and the runtime paints that frame again
  with nothing split and the games composited as layers under the UI (`LayerCompositor`, the
  pre-#1865 path) for as long as the reason lasts (R1; `shell/base_fallback.rs`, which `paint_gpu`
  builds every frame through; how it knows: `game-engine.md`, "The fallback lasts as long as its
  reason"). The
  second build is forced **full**: the first consumed the frame's damage, and left to it the
  second was `Unchanged`, so a change on the retry frame was never rendered (#1883 review, D1;
  `a_flickering_reason_is_retried_less_and_less`). The first frame that splits base viewports after one that did not (the fallback's end, the
  window's first) is built in full as well: on a transparent window the UI texture's base is
  transparent with layers and without, so the renderer asks no full frame there, and a partial
  frame that missed the viewport neither split nor refused it while the layers were dropped, a
  hole with no game (#1883 verification, D2;
  `a_lasting_reason_refuses_the_base_split_once`,
  `gpu_game_viewport_base_layer_survives_the_end_of_a_fallback_on_a_transparent_window`). A CPU
  frame is uploaded only when it is new (`collect_surface_frames_shared`'s flag,
  `gpu_game_viewport_base_layer_uploads_a_cpu_frame_only_when_new`). A refusal that persists (two overlapping
  `GameViewport`s, D7a) keeps the window layered for good, video and `RenderSurface` splitting
  included. A GPU `GameViewport` punches only once its texture source exists (before, it was
  cleared with nothing behind it). On Vello the erase is a `BlendMode::DestinationOut` layer, drawn
  **once where it is and once beneath each open clip** (`vello_painter/erase.rs`, #3927). Vello
  renders a clip, in every 16px tile its outline crosses, as a layer (backdrop saved, content
  drawn from transparent, composited back, `fine.wgsl` `CMD_BEGIN_CLIP`/`END_CLIP`), and in a tile
  it covers whole as nothing. An erase inside the clip alone therefore left the clipping box's own
  background in a band along the clip's edges, over the game, in every layered frame and in
  `scene()` (since 0b366f58). What is beneath a clip can be erased only before the clip opens, so
  while a paint may erase (`viewport_frames::erases_expected`: the document has had a
  `data-viewport`, and a punching viewport is not offered as a base) each clip opens in a scene of
  its own, appended to the one beneath it when it closes; the erase is added to the end of each
  scene beneath, cut to the clips inside it and to the tiles that clip's outline crosses, so each
  backdrop is erased once per pixel. It stops at the innermost group layer, whose backdrop is not
  its to clear. Cost: one scene and one `Scene::append` per clip pushed on such a paint (nested content is
  copied once per level), and per erased viewport, beneath each open clip, a layer and that clip
  and every one inside it again, in edge tiles. A desktop split frame, and a page that never had a
  viewport, pays one thread-local read per clip; every embed frame of a page with one keeps the
  scenes, as a base refused there is erased in the same paint. The tiles are those of a scene
  rendered at its own origin: a host that appends `ctx.scene()` to its own scene moved by anything
  but whole 16px tiles, or scaled, has part of the band again.
  Closing the clips, erasing and reopening them (461d5e9e) also
  removed the band, but composited each clip's content in two halves, a halo of up to 64/255 along
  every closed clip's whole ring and a partial frame that differed from a full one. Pins:
  `gpu_a_layered_surface_fills_its_clipping_box{,_on_a_presenter_thread}_3927` (the window's own
  picture through a refusal and partial frames), `gpu_game_viewport_base_layer_{no_halo_along_closed_clip_edges,
  partial_frame_equals_full}` (both paths), `…_replaces_what_is_beneath`,
  `…_under_clipping_ancestors_on_the_{desktop_window,embed_overlay}`
  (square, rounded, part-scrolled scroller), and `game_viewport_base_split_1866_tests` (rinch-dom,
  the painter's split and refusal, no GPU).

The **software** painter blends the erase in place;
a square box under no rotation, skew or clip mask where it lands is written `Source`
transparent instead (the same pixels; 0.16 ms against 3.6–5.3 ms for a 1080p game frame),
counted as `rect_erases`. On the **software window** a `GameViewport` with a frame no longer
takes the inline arm (which drew the frame and nothing else, not its border or children —
review D2): the element arm erases, draws the frame `contain`-fitted in the border box
(`paint_viewport_frame`), then the border and children over it, as the GPU window composites
its layer under them. **The game fills the border box** on every backend: a border covers its
edge, the padding shows it (a `RenderSurface` frame sits in its content box instead, #1861).
The letterbox is the erase: on an opaque software window it is
presented black (softbuffer drops alpha; it was the window's white base before), the colour
the GPU compositor's backdrop gives a `GameViewport` frame's bars (#354). A `visibility: hidden` viewport erases nothing (#854's paint half). Where it used to be
a hole cut out of the backgrounds of **clipping** ancestors only (`find_viewport_rects`, #974,
with `BorderRadii::path_with_holes` keeping the cut inside a rounded box, #1030): a
non-clipping ancestor's background covered the game, the cut ignored the viewport's own
radius, and it was cut at the untransformed rect outside every clip (#1386). An arc pixel of a
rounded clipping ancestor keeps `c (1 - c)` of its background at coverage `c` (the two edges
conflate; at most a quarter). **Where the rule cannot hold** a debug build warns once per
viewport (`tracing::warn!`, and `paint::take_viewport_warnings` for tests), naming the viewport
and the element: a **group effect** on the viewport or an ancestor (`opacity < 1`,
`mask-image`, and the `filter` functions paint approximates; rinch parses no
`mix-blend-mode`), where the erase clears only the group's own pixels and the group is then
composited over what is beneath it; and, for a compositor layer only, a **transform other
than a translation**, where the erase turns or scales while the layer is blitted axis-aligned.
Pins: `crates/rinch-dom/tests/it/game_viewport_base_layer_1866_tests.rs` (software painter),
`crates/rinch/src/app/tests/game_viewport_base_layer_1866_tests.rs` (desktop GPU window, `#[ignore]`d
`gpu_…`), `crates/rinch/tests/main_thread/embed_game_viewport_base_layer_1866.rs` (`RinchOverlayRenderer`,
`#[ignore]`d `gpu_…`), `game_viewport_inline_tests::a_game_letterbox_clears_a_non_clipping_ancestors_background`.
On a **transparent** window a hole nothing fills is
see-through to the desktop, so a viewport whose content can be absent opts out by
stamping **`data-viewport-ready="false"`** — paint then erases nothing and
the node paints its own `background` (a placeholder, poster, or error affordance). The
attribute is an **opt-out and absence means ready**: `GameViewport` stamps nothing and
punches unconditionally, unchanged. `VideoViewport` opts in — it stays `"false"` until
mpv hands a real frame to the compositor (`VideoPlayer::has_frame`, reset by
`set_source`) and returns to `"false"` on a `PlaybackState::Error`, which is issue #186.
A node that carries the attribute must say exactly `"true"` to punch, so a mis-stamped
value fails safe. **A not-ready viewport shows no frame either** (#348), on both backends:
the software inline arm reads the same rule (`rinch_dom::paint::viewport_ready`) and lets
the node paint as a plain element even while its surface still holds a buffer — a video
that errored mid-stream keeps its last one (video is drawn inline on the GPU window too
since #1768, so this arm is video's on both) — and the GPU shell hands the compositor no
layer for a not-ready `GameViewport` (`RinchApp::viewport_ready(name)`, in `paint_gpu`). It used to be a frozen
frame on software and the placeholder on GPU. The flip is the attribute write's own
damage, the node's box. **A new frame under a not-ready node is no damage** (#1400):
`RinchApp::mark_fresh_viewports` marks only the fresh-framed nodes that are ready, per
node (the rule paint reads), and requests a repaint only if it marked one, so a loading or
paused `GameViewport` whose renderer keeps submitting costs nothing (it used to repaint its
box every frame to draw the same placeholder); the write that makes it ready again names
the box, and paint draws the newest frame. Pins: `crates/rinch/src/app/tests/viewport_ready_348_tests.rs`
(software pixels and `viewport_ready`), `viewport_frames_1387_tests.rs` (#1400, and
`viewport_ready`'s connectivity walk), `perf_regression_tests::idle::a_not_ready_viewports_fresh_frames_repaint_nothing`;
the two `paint_gpu` call sites have no fixture.

**Rings are filled non-zero, not even-odd (#1865 D9).** Every shape rinch cuts a hole
out of where the hole lies inside the outline — a rounded solid border, an elliptical
solid outline, an outer shadow's layers when the border box fits inside them and the
clip round the border box when it does not, an unblurred inset shadow — is one path
filled `Fill::NonZero`, the hole's contours appended wound against the outline
(`punched` in `paint/borders/mod.rs`). They used to be `Fill::EvenOdd` with both contours
wound the same way. Vello 0.7's MSAA even-odd fill (`fill_path_ms_evenodd`,
`vello_shaders/shader/fine.wgsl`, unchanged on upstream `main` as of 2026-10-23) clears
its workgroup winding words before its first barrier, and nothing orders that after the
previous fill's last reads of them, so a subgroup narrower than the 64-invocation
workgroup can zero a row another has not read. Lavapipe (8-wide subgroups, run one after
another) does it every time: a rounded border's corner tile came out as a 1/8-coverage
wash (`(223, 239, 223)` for green on white). A `workgroupBarrier()` at the end of that
function, in a patched `vello_shaders`, cured it with the even-odd fills left in place.
On RADV (one 64-wide wave per workgroup, so no race) the switch moves a few pixels by
one MSAA sample (at most 16/255): the #1891 review's 379-style sweep found 25 such pixels
in 9 cases, not confined to tile edges, and against analytic coverage they lean neither
way, so they are two MSAA routines disagreeing, not an even-odd error. tiny-skia is
byte-identical. Under Area anti-aliasing (Android) the switch also removes a solid band
main painted for a zero-size ring such as `box-shadow: 0 0 0 0`. Non-zero with the hole
reversed is also what Vello's analytic area coverage needs (see
`BorderRadii::path_with_holes`). Pinned backend-neutrally by
`crates/rinch-dom/tests/it/images_and_svg/ring_fill_rule_1865_tests.rs` (no compound path is even-odd; the
hole's centre winds to 0) and on a real adapter by
`gpu_render_callback_frames_sit_in_the_content_box`, which CI's `test-gpu (lavapipe)` job
runs. **Still even-odd:** the backgrounds and inset-shadow clips with viewport holes
(`path_with_holes`, whose holes need not be disjoint) and an SVG `fill-rule="evenodd"`,
both drawn by the same Vello code on the GPU painter.

**Which viewports have a frame, and which punch, is a paint input, so a change in it is
damage** (#349). No DOM write carries it: a surface that unregisters while its
`data-viewport` node stays in the document, or one that delivers its first frame, changes
what that node draws with the node untouched. The shell hands every paint's sets to the app
— `RinchApp::install_viewport_frames` (software: the inline frame map and the hole set) or
`RinchApp::install_viewport_holes` (GPU: the hole set; `None` is "every viewport punches")
— and `note_viewport_paint_inputs` compares them with the last paint's
(`ViewportPaintInputs`) and marks paint-dirty the viewport nodes whose membership in either
set changed (every viewport node on a change between `None` and a set), plus
`request_repaint`: the viewport's painted, clipped box on software, a re-encoded scene on
GPU, and nothing at all on a frame whose sets are the last one's. **That box is the frame
and the hole**: since #1866 the hole is the node's own erase, through its clip chain and
transform (it used to be cut out of ancestor backgrounds at the untransformed rect, and hole
pixels outside the damage outlived the surface, #1386). Before, the cached pixmap
or scene kept the last frame and its hole until something unrelated repainted that area. A
shell that calls `rinch_dom::paint::set_active_viewports` itself, around the app, gets none
of this. `unregister_render_surface` also asks the window for a redraw when it removed a
registered surface, since a surface can go with nothing else changing. The memory is by
name **and surface id** (#1388): `ViewportFrames::sources` names the surface each frame is
from, so when two surfaces share a name and the one on screen goes, the other's frame
taking the slot is a change too (an id, not the pixel `Arc`: a second owner would make
`submit_frame` allocate every frame). The `RenderSurface` map is covered the same way
(#1387): `RinchApp::install_surface_pixels` (software) and `note_render_surface_ids` (GPU:
the CPU-frame ids and the texture-drawn ids together) remember the `data-render-surface`
ids the last paint drew and mark the nodes whose id joined or left, so a surface that
unregisters, or empties its buffer, while its node stays gives the node's box back. The
embed context (`RinchContext`) has none of this memory. Pins: `crates/rinch/src/app/tests/viewport_inputs_349_tests.rs`,
`viewport_inputs_349_more_tests.rs` (membership swaps at a constant count, among others)
and `viewport_frames_1387_tests.rs` (#1387, #1388);
`perf_regression_tests::idle::idle_viewports_repaint_nothing` is the exact-frame pin that an
unchanged set costs nothing. The GPU shell's own call site
(`paint` in `shell/rinch_runtime/paint.rs`) has no fixture: it needs a window and a device.

**SVG paint.** `paint/svg/` draws an `<svg>`'s shapes (`path`, `rect`,
`circle`, `ellipse`, `line`, `polyline`, `polygon`) itself, walking `<g>`
groups to any depth (#1539) iteratively, in document order (`mod.rs`; the
shapes are `geometry.rs`, the stroke `stroke.rs`, an element's own
transform `transform.rs`, the properties read from the element `attrs.rs`,
the damage ink `ink.rs`). Each element derives an `Inherited` from its
parent's: the transform, the parent's times the element's own computed CSS
`transform` (below; the `<svg>`'s own is its box's, applied by
`paint_node`), and `paint-order`. The painters stroke in the transform's space, so a `scale`
scales the stroke, as in a browser. `<rect rx/ry>` and `<ellipse rx/ry>`
follow SVG 2's `auto` rule (an absent, `auto` or negative radius takes the
other; an attribute that is no length is `0`, as in Chrome 156, which also
reads the attribute keyword `auto` as `0` where rinch keeps SVG 2's `auto`;
#1538); a
rect's radii are clamped to half its width and height separately, equal radii
are a `RoundedRect` and unequal ones a path of quarter ellipses
(`elliptical_rounded_rect`); a zero-size rect, circle or ellipse draws
nothing, stroke included. The `<svg>` box is what culls its content: a
transform that moves a shape outside it paints unclipped where a browser
clips (`overflow: hidden` on a non-root `<svg>`), as for coordinates outside
the `viewBox` before (#1990). Pins:
`crates/rinch-dom/tests/it/images_and_svg/svg_groups_transforms_shapes_1538_1539_tests.rs`
(Chrome 156 `elementFromPoint` answers), the parser's unit tests in
`paint/svg/tests.rs`.

**SVG transforms are CSS's (#3308, part 3).** A shape's or a group's
`transform` is the CSS property, as in browsers:

- **The attribute is a hint.** `svg_hints/transform.rs` parses the
  `transform` attribute in SVG's grammar (unitless numbers and angles,
  commas or spaces, `translate(10-5)` two numbers, `rotate(a cx cy)`) and
  writes it as a CSS function list (`rotate(a cx cy)` as
  `translate(cx, cy) rotate(a) translate(-cx, -cy)`), so a transition from
  it interpolates function by function. An unparsable list, or one with a
  number past `f64`, is dropped whole, as Chrome does. A rule or the `style`
  attribute beats it; there the CSS grammar holds (`translate(5, 0)` is
  invalid, a length needs a unit). The `<svg>`'s own attribute is not mapped.
  `opacity` is a content hint too (it used to be read off the attribute
  beneath any CSS value but `1`, so a rule's `opacity: 1` lost to it); the
  `<svg>`'s own `opacity` attribute is still the painter's.
- **`transform-origin`** is `0 0` on SVG content: a UA-sheet rule naming the
  SVG elements a transform applies to (`ua_stylesheet.css`; rinch has no
  namespaces, so it names tags, and a nested `<svg>` is left out).
- **`transform-box`** is Gecko-only in Stylo's servo build, so it is carried
  through the cascade as the custom property `--rinch-transform-box`
  (`webkit_box/rewrite.rs`, as `field-sizing` is) and read back off the
  element's own winning declaration (`transform_box.rs`) into
  `ComputedStyle::transform_box`. `content-box` is `fill-box` and
  `border-box` `stroke-box`, as CSS Transforms 1 says for SVG.
- **Resolving** (`paint/svg/transform.rs`, `own_transform`): the reference
  box is the viewBox's size at the user space's origin (`view-box`), the
  object bounding box in the element's own space (`fill-box`: a shape's
  geometry, a group's children's boxes under their own transforms), or that
  with each stroke's outline (`stroke-box`, `kurbo::stroke`). Percentage
  translates take the box's size (`TransformValue::pct_translate_*`), the
  origin resolves against it, and the matrix is `T(origin) M T(-origin)`,
  composed after the parent's.
- **No box effects.** SVG content is `display: inline` here, so
  `Node::transform_applies` is false and a transformed shape makes no
  stacking context or containing block; the painter reads
  `computed_style.transform` itself. A `transform` change is paint-only
  (`TransitionProperty::affects_layout`). rinch does not hit-test inside an
  `<svg>` (its box is one hit target), so there is nothing to transform there.

Pins: `crates/rinch-dom/tests/it/images_and_svg/svg_transform_3308_tests.rs`
(the cascade in both grammars, origin and reference boxes, a percentage
translate per box, a group's fill box, a rotate transition on both painters,
`@keyframes`, `opacity` transitions, the damage) and
`svg_hints/transform_tests.rs` (the attribute grammar against the computed
matrix).

**SVG paint properties are cascaded (#3308).** `fill`, `fill-opacity`,
`fill-rule`, `stroke`, `stroke-width`, `stroke-dasharray`,
`stroke-dashoffset`, `stroke-linecap`, `stroke-linejoin`,
`stroke-miterlimit` and `stroke-opacity` are properties in rinch's Stylo
build (struct `inherited_svg`; until #3308 this page said they were
Gecko-only, which was wrong). They reach the painter through the cascade:

- A presentation attribute is a presentational hint (`svg_hints.rs`, read by
  `sync_presentational_hints` like the HTML legacy hints), parsed as its
  property with unitless lengths allowed; one that does not parse is
  dropped, so the inherited value applies. A stylesheet rule beats it, the
  `style` attribute beats both, `var()` works wherever CSS takes it, and
  `initial`/`inherit`/`unset` mean what CSS says. Changing a mapped
  attribute restyles the element (`attribute_invalidation.rs`). On SVG
  content the block is built from the attributes, not parsed from CSS text,
  and found again by the attributes' own text
  (`DeclarationBlocks::get_or_build_hints`, #3527).
- `ComputedStyle::svg` (`computed_style/svg.rs`, `from_stylo/svg.rs`) holds
  the computed values, for SVG elements only (`None` elsewhere), behind an
  `Arc` a child shares with its parent while they are equal.
  `currentcolor` stays symbolic (`SvgPaintValue::CurrentColor`) and resolves
  against each shape's own `color`; a paint server, which rinch does not
  draw, is its fallback colour or `none`; the `context-*` values are `none`.
- Not cascaded, read from the element by `attrs.rs` (`declared`: the inline
  `style` declaration, then the attribute, `var()` substituted):
  `paint-order` and `vector-effect` (Gecko-only in Stylo), and `opacity` as
  an attribute (below).
- Transitions and `@keyframes` move `fill`, `stroke` (a colour against a
  colour interpolates; `none` and `currentcolor` are discrete),
  `fill-opacity`, `stroke-opacity`, `stroke-width`, `stroke-dashoffset`, and
  `stroke-dasharray` item by item when both lists are the same length
  (discrete otherwise). They are `TransitionProperty::is_svg`, written into
  `ComputedStyle::svg` by `apply_svg`; none affects layout. They inherit,
  so a `<g>`'s sample goes through the cascade, as `color`'s does, when the
  group has an element child (`animated_cascade.rs`), and its shapes paint
  the animated value. A changed `inherited_svg` struct re-cascades the
  children (`child_cascade.rs`; before #3308 it did not, and a class change
  on a `<g>` left its shapes on the old paint).

Pins: `crates/rinch-dom/tests/it/images_and_svg/svg_stroke_cascade_3308_tests.rs`
(a rule's offset, the precedence of attribute, rule and `style`, a
transition at half its duration, colour, width and `@keyframes`, on
tiny-skia and Vello) and `svg_paint_var_1800_tests.rs` (`var()`).

**SVG geometry is cascaded too (#3308, part 2).** `cx`, `cy`, `r`, `rx`,
`ry`, `x`, `y` and `d` are servo longhands in Stylo's `svg` struct, not
inherited; a `<rect>`'s `width` and `height` are the CSS `width` and
`height`. The painter reads them from the cascade, never the attributes:

- Each attribute is a presentational hint on the elements it applies to only
  (`svg_hints::GEOMETRY`: `r` on a circle, `x`/`y`/`width`/`height` on a
  rect, `d` on a path, …; an `<svg>`'s own `width`/`height` stay
  `replaced.rs`'s). It parses as its property, so units, percentages,
  `calc()` and `var()` work and a bad value is dropped (initial: `0`, or
  `auto` for `rx`/`ry`, or `none` for `d`). Two exceptions: `d="…"` is the
  `d` property's string, `path("…")` (escaped with
  `cssparser::serialize_string`, so the data cannot add a declaration),
  and path data with a syntax error is the path up to the error (SVG 2
  §9.5.4, Chrome's answer, #3321): Stylo's `SVGPathData::parse_bytes` keeps
  the valid prefix, which is serialized back as the value; and
  an `rx`/`ry` that is no length at all is `0` where a negative one is
  dropped, keeping #1538's Chrome 156 answers.
- `ComputedStyle::svg_geometry` (`computed_style/svg.rs`'s `SvgGeometry`,
  set by `set_svg_from_stylo` beside `svg`) holds them, one shared `Arc` for
  the all-initial case, so a shape's paint `Arc` stays shared with its
  group's. `d` is an `SvgPath` (`computed_style/svg_path.rs`): Stylo's own
  `SVGPathData` and the kurbo outline built once from it (normalized to
  absolute `M`/`L`/`C`/`A`/`Z`, arcs to cubics at kurbo's `from_svg`
  tolerance), so the painter never re-parses a path.
- Percentages are of the viewBox (`geometry::ViewportSize`): `x`, `cx`, `rx`
  and `width` of its width, the `y` ones of its height, `r` of its
  normalized diagonal, as the stroke lengths are.
- **A `<rect>`'s `width`/`height` are no box size.** Mapping them onto CSS
  `width`/`height` is what a browser does, and it is clean for layout here
  because nothing lays a shape out (its `<svg>` is a hollow replaced box
  that paints it): `taffy_style_from_computed` gives a rect `size: auto`
  (`svg_hints::sizes_by_geometry`), so a change of them changes no Taffy
  style and runs no compute, and `TransitionProperty::affects_layout_of`
  answers `false` for `Width`/`Height` on a rect, so an animation frame of
  them only repaints. The alternative, reading the attributes, would have
  left a rule, `style` and transitions without effect on the rect's size.
- Transitions and `@keyframes` move all eight (`TransitionProperty::Cx` …
  `D`, `is_svg_geometry`; `diff_svg_geometry`, `apply_svg_geometry`, which
  clamps an overshooting radius at `0`, and `svg_stop_values.rs` for a
  keyframe's declaration). `rx`/`ry` against `auto` is discrete. `d`
  interpolates through Stylo's own `Animate` for `SVGPathData`, which makes
  both paths absolute and pairs their commands; a pair it rejects (a
  different command list) answers `None`, so an animation switches at 50%
  and a transition jumps at once (no `transition-behavior:
  allow-discrete`): such a pair is not *transitionable*, so
  `start_transitions` starts none, delay or not, and cancels a running one
  retargeted to it (#3320; it used to hold the old path through the delay
  and the duration). None affects layout, and none inherits, so
  `animated_cascade.rs` writes no sample for them: the node's own style is
  the whole effect.

Pins: `crates/rinch-dom/tests/it/images_and_svg/svg_geometry_3308_tests.rs`
(attribute < rule < `style` and a dropped value, a rect from a rule with a
percentage radius, `r` and `cx` half-way on tiny-skia and Vello, a rect's
`width` transition running no layout, `@keyframes` on `cx`, `d` between
paths of the same and of different commands, and a moving circle's damage),
`svg_path_errors_discrete_3320_3321_tests.rs` (a path drawn up to its error,
a delayed or retargeted `d` transition that cannot interpolate) and
`svg_hints.rs`'s unit tests.

**Reading them (#3333).** `ComputedStyle::svg` and `svg_geometry` are
flattened into the style's JSON (`computed_style/svg_serde.rs`), one key per
property in its CSS spelling (`stroke_dashoffset: "40px"`, `fill:
"#008000"`, `d: "path(\"M 0 5 H 10\")"`), so the MCP
`get_computed_styles` tool and `TestApp::computed_style` read them, a
running transition's value included.

**SVG strokes.** Values are SVG's: initial `stroke-width` **1**, butt, miter,
miter limit 4, no dashes, opacities 1. A stroke follows the shape's computed
geometry (above), so a moving or growing shape carries its stroke, dashes
and `pathLength` scaling with it.
- `stroke-width`, `stroke-dasharray`, `stroke-dashoffset` are
  `<length-percentage>`s; a percentage is of the viewport's normalized
  diagonal, `sqrt((vbw² + vbh²) / 2)` of the viewBox, resolved by
  `ShapeStroke::new`. A zero width strokes nothing (tiny-skia would draw a
  hairline).
- `stroke-dasharray`: an odd list is repeated (tiny-skia's `StrokeDash`
  takes only even ones); all zero, or `none`, is solid. The offset is
  brought into the first period (`rem_euclid`) so kurbo (Vello) and
  tiny-skia agree on a negative one.
- `pathLength` scales the dash lengths and the offset by the shape's real
  length over the author's (`path_length_scale`; Blink's rule: a negative
  value is ignored, a zero-length shape scales them to 0). The real length
  is exact for a circle and a line, the perimeter for a rect, and each
  segment's arc length for a path.
- `stroke-opacity`/`fill-opacity` multiply the paint's alpha.
- `opacity` (not inherited) on a shape or `<g>` is a layer, so a stroke over
  its own fill, or overlapping children, are composited whole. It is read
  from `computed_style.opacity` (Stylo resolves it from a rule or `style`),
  else the attribute; a rule saying exactly `1` cannot be told from none, so
  there the attribute wins. A shape's layer is its ink box; a group's is the
  `<svg>` box, which a browser clips to anyway. The `<svg>`'s own CSS opacity
  is `paint_node`'s; its `opacity` attribute is a layer here.
- `paint-order` (inherited): only whether the stroke precedes the fill
  matters (no markers are drawn).
- `vector-effect: non-scaling-stroke` (not inherited): the outline is
  transformed into device space (`shape_path` + `apply_affine`) and stroked
  with the identity transform, its width and dashes times the device scale,
  so they are CSS px on screen whatever the SVG and CSS transforms. The fill
  is unaffected. The other values are `none`, as in Chrome.
- Not drawn: markers (`marker-*`). A dash pattern far shorter than a pixel is drawn as
  asked, however many dashes that makes.

Both painters take the `kurbo::Stroke` (`to_skia_stroke` already carried
dashes and the miter limit into tiny-skia). Ink bounds: tiny-skia's draw and
damage-mask bounds already grow by `width / 2 * max(miter_limit, 1.5)`;
Vello's routing bounds use `stroke_outset` (half width times the miter limit
at a miter join, `√2` at a square cap). Pins:
`crates/rinch-dom/tests/it/svg_stroke_properties_tests.rs`, one table of
Chrome 152 pixel answers (canvas `getImageData`) run on tiny-skia and, in
the `#[ignore]`d `gpu_*` test, on Vello.

**SVG damage (#3308).** A shape or a `<g>` has no box (its `<svg>` is a
replaced element that paints it), so a changed one used to fall to
`boxed_owner` and damage the whole `<svg>`: an easing gauge repainted its
box every frame. `compute_damage_impl` now asks `svg::content_ink` first:
for SVG content it answers the `<svg>` and the ink of what the element
draws (a shape's `DrawnShape::ink`, a group's drawn shapes' union), in the
`<svg>`'s border-box space in CSS px, measured by the painter's own
geometry. `svg::content_damage` places it where the `<svg>` is now, and the
ink recorded when it was painted (`PaintDamage::painted_svg_ink`) where
the `<svg>` was painted, both under the
`<svg>`'s clip chain; the change is attributed to the `<svg>`. The record is renewed for the
whole `<svg>` whenever anything in it (or the `<svg>` itself) is consumed
by a paint (`record_content_inks`, one walk), not per changed node: a
shape's ink depends on its groups' transforms and the `<svg>`'s viewBox and
size, and a group's on its shapes, so a per-node record went stale and the
next change left pixels behind (#3308 review). It lives beside
`PaintedState` rather than in it, which every `Node` holds inline. A node with
no recorded SVG ink damages its `<svg>`'s painted box, as before. The ink
grows the outline by `shape_stroke_outset`: half the width, `√2` of it at a
square cap or a rect's mitered corner, the miter limit only for a general
path (a line, a circle or a rounded rect has no corner to spike). A
geometry change (#3308, part 2) takes the same path: the ink is measured by
`DrawnShape::new` from the computed geometry, so the damage is the recorded
old ink and the new one, and the node is only paint-dirty, no relayout
(`affects_layout_of`, above). Pins:
`svg_stroke_cascade_3308_tests::a_transitioning_stroke_damages_only_its_stroke_bounds`
(each frame's rects inside the stroke's ink box, and the partial repaint
equal to the full one) and
`svg_geometry_3308_tests::a_moving_circle_damages_only_its_old_and_new_ink`
(each frame's rects inside the old and the new ink, no Taffy compute, the
partial repaint the full one's). A transform change takes it too (the ink
is measured under the computed transform). One more case: a group whose
transform resolves against its content (`fill-box`/`stroke-box`,
`transform::depends_on_content`) moves every child when any one changes, so
`content_ink` names that group (the outermost such) as the change's
*subject*, and its old and new ink are damaged. Pins:
`svg_transform_3308_tests::a_transform_transition_damages_only_its_old_and_new_ink`
and `a_child_moving_a_fill_box_group_damages_the_group`.

### Filters that move pixels (#2719)

`filter: blur()` and `drop-shadow()` are drawn by `paint/filter/` on both painters (`mod.rs` the paint and its cull, `kernels.rs` the blur, shadow and colour passes, `shifted.rs` the raster's painter), through one path: `paint_node` sends a box whose list has a function that moves pixels (`FilterOp::moves_pixels`; the list is `ComputedStyle::filter`, every function in order) to `filter::paint_filtered`, which paints the box again, through `paint_node`, into a `TinySkiaPainter` (the `filter-raster` feature: tiny-skia and the software painter's code, on in the `embed` build too, where tiny-skia was already in the graph through resvg). The thread-local `FILTERING` stops the second visit from starting the filter again and, when the raster is composited at the box's `opacity`, drops the box's own opacity layer (`filter::own_opacity`). The raster's painter is `Shifted`, which prepends a whole-pixel translation to every transform, inside a fresh `ClipTrackingPainter`, so the raster has the device's pixels exactly. The list is applied to the raster (`apply`: Skia's three box blurs, rounded to 8 bits per pass; a shadow is the blurred alpha in its colour, moved by its offset rounded to whole device pixels, under the source; colour functions as Filter Effects 1's sRGB matrices on straight alpha) and composited with `Painter::draw_raster` (premultiplied, nearest, one texel per device pixel; Vello gets a premultiplied image of its own). A list of drop-shadows alone at opacity 1 composites only the shadows (`shadow_layer`) and paints the box again with the painter it was given, so its text is the painter's own.

- **The raster's size** is the part that can show, grown by the reach: `opacity_layer_bounds` of the box (which grows a filtered box by its reach, `layer_bounds::Walk::node`), intersected with the visible part (damage bounds, open clips, window cull), grown by the largest side of the device reach and cut to the content. Past 16M pixels the box is painted unfiltered. The device reach is `device_outsets` (the boxes' exact reach, `blur_reach`); the CSS one, for damage, is `list_outsets` (3σ + 1 per blur).
- **The cull inside the raster** (`CullScope`): `DIRTY_REGION`, the `VIEWPORT` target and cull, and the top of `CLIP_CULL` are grown by the reach for as long as the raster is painted and put back after, because a pixel outside them is blurred into them. Every cull that reads them — the node prune, the clip elision, the blurred `text-shadow`'s mask crop, and #2314's per-line text cull (`visible_paint_rect`) — sees the grown rects inside the filter, so a line or a node whose ink misses the visible area but whose blur reaches it is drawn. `paints_nothing_within` answers `false` for a filtered box: its subtree's spread is not measured there, and the raster's own test decides.
- **Damage.** `ink_outsets_in` adds the list's reach to all else the box draws, so the box's own rect and the paint cull's `ink_rect` cover it. A paint-dirty box with such a filter, now or as painted (`PaintedState::filter_reach`), damages its subtree's extent (`opacity_layer_bounds`, which includes the new reach) grown by the old reach, as a moved layer does: a filter change spreads every overflowing child's pixels. A change inside a filtered box is grown, with the clip it is cut to, by `filter::ancestor_reach` (the largest side of each filtered ancestor's reach, scaled by its transform, summed), and so is a removed node's recorded rect (`dom_impl`'s removal path). The ancestor walk runs only once some element has had such a filter (`PaintFeatures::raster_filters`, sticky). Pins: `crates/rinch-dom/tests/it/paint_and_effects/filter_blur_2719_tests.rs` (partial repaints byte-compared with full ones).
- **Stacking and containing blocks.** Any non-`none` filter (`ComputedStyle::has_filter`, cached in `Node::filter_creates_stacking_context`) is a stacking context and an absolute and fixed containing block (`establishes_abs_containing_block`, `establishes_fixed_containing_block`); `was_abs_containing_block` is captured before the cascade writes that bit, so a filter flip re-syncs the absolute descendants. It used to be four colour scalars, which missed `brightness(1)` and a `blur()`-only list.
- **The kept raster** (#2719 review; `paint/raster_cache.rs`). `Node::raster_cache` holds the last raster (`RasterImage`, a shared blob, so Vello keeps its atlas entry and uploads nothing on a hit) with a `CacheKey`: the raster's device rect, the box's painted origin, its transform, the scale, its size, the list and whether it is shadows-only. A paint with the same key draws it (`filter_cache_hits`). **Invalidation runs where the change lists are drained**: `raster_cache::invalidate` at the start of `NodeTree::consume_paint_dirty`, which every shell path (`repaint_scene`, the desktop `frame_damage`) calls *before* it paints, and again at the start of `paint_document` for a caller that paints first. `note_fonts_registered` (a late registration, a system-font refresh) drops every kept raster (`raster_cache::clear_all`): text in one may now shape with another face, and the embed path pushes no node for it. It clears the filter raster of every paint-dirty node and its ancestors, everything on a whole-document restyle, and both rasters of a box that has no box (`display: none`). Ids are looked up with `NodeTree::get`, never `get_live`: the holder list and `paint_dirty_nodes` outlive freed nodes. All kept images of one document may hold `BUDGET_BYTES` (48 MiB; the budget is per `NodeTree`, so each window has its own), least recently drawn evicted first (`raster_serial`) — filtered content needing more than that on screen thrashes, re-rasterising every full repaint — and `raster_cache::sweep`, at the end of a windowed `paint_document`, drops the rasters of boxes more than one window away. A miss rasterises all that shows (clips and window, not the damage) and keeps it, unless a partial repaint shows less than a quarter of that (`KEEP_RATIO`): then it rasterises the damage grown by the reach and keeps nothing. Such a part has another origin than the whole and can differ from it by 1/255 at a curve, so the embed overlay, whose partial frames are exact, always makes the whole (`set_whole_rasters`, #3933). Pins: `tests/it/paint_and_effects/filter_kept_raster_2719_tests.rs` (the review's probes in the shell's order, freed slots, a late font and image load, the budget, the sweep) and `crates/rinch/src/app/tests/kept_raster_2719_tests.rs` (through `RinchApp`: `build_scene` and a desktop frame).
- **Not applied:** a `filter` on `<html>` (paint starts at the body), and a `url()` filter (the servo build does not parse one, so it is not even a stacking context).
- **Not drawn in the raster:** `draw_gpu_image` (a GPU `RenderSurface` frame, a `GameViewport`, a host texture: the default draws nothing), and a split surface (`Shifted` refuses the split, so it falls back in-scene to that draw). Counters: `filter_rasters`, `filter_raster_pixels`.

### `backdrop-filter` (#2719)

`paint/backdrop.rs`. No painter reads back what it drew (the GPU painter only encodes), so an element's backdrop is **painted again**. While some element has a `backdrop-filter` that changes something (`ComputedStyle::has_backdrop_effect`, flagged sticky in `PaintFeatures::backdrop_filters`; a list of identity functions, such as the component library's default `blur(0)` on `Modal`, turns nothing on), `paint_node` pushes a `RootGuard` for each backdrop root it enters (`backdrop::is_root`: any `filter` or `backdrop-filter` — both in `Node::has_filter` — an `opacity` below 1, a `mask-image`) and `paint_document` pushes the body. `paint_node_unmasked` calls `backdrop::draw` right after the box's opacity layer opens: it takes the innermost root that is not the element itself, sets `STOP` to the element, `BARE` to the root, pushes the root on the root stack again (another backdrop element painted behind this one must not find this one as its root), `DIRTY_REGION` to the region and a fresh `CLIP_CULL` (`Repaint`, restored on drop), and paints the root through `paint_node` into a `TinySkiaPainter` behind `filter::Shifted`. A bare root skips its raster filter, its mask and its own opacity (`filter::own_opacity`) and its own backdrop; `paint_node` returns at once for the element (`backdrop::stop_here`) and for everything after it, and a box's scrollbars and filter overlays, drawn after its children, are skipped once stopped. The region is the part of the element's box that shows (damage, clips, window), grown by the filter's reach and cut to the box; the list is applied with `filter::Edge::Mirror` (Chrome reads nothing past the box and mirrors its edges, measured), the result cut to what shows and composited through the rounded border box, before the background.

- **The kept backdrop** (#2719 review). The filtered, cropped backdrop is kept in `Node::raster_cache` (`raster_cache::Kind::Backdrop`), keyed on the part of the box that shows, the root and its origin, the element's transform, size, list and the scale (`backdrop_cache_hits`). `backdrop::invalidate`, run by `raster_cache::invalidate` where the change lists are drained, measures each change as damage does (`compute_damage_attributed`, at the scale the backdrops were drawn at, on an unbounded surface: the box grown by its own ink — shadows, outlines, text past the box — and by the reach of the filters above it, now and as painted, and removed nodes' rects) and clears a backdrop that a change **behind** it reaches, by the rule below. One last drawn at another scale goes too, and the kept `filter` raster of a box with both goes with its backdrop, which is in it. A damage that cannot be bounded clears them all, and so does a whole-document restyle; a backdrop element with no box drops its backdrop (`raster_cache::invalidate`). A modal panel scrolling over its blurred overlay keeps the overlay's backdrop. Any restyle currently marks every text node paint-dirty (#2734), so a backdrop over text is repainted on every restyle anywhere. Pins: `tests/it/paint_and_effects/backdrop_kept_raster_2719_tests.rs`.
- **What a change reaches** (`paint/backdrop/spread.rs`, #3933) is one rule for the frame's damage (`grow_damage`, at the end of `compute_damage_impl`) and for the kept backdrops. The filter reads nothing past the element's box, so a change counts only where it is **inside the box**; from there it spreads by the filter's reach, inside the box. What it makes of the element is a change behind the backdrop elements over that one (grown by the filters above the element), and goes on through them. Elements that do not overlap pass nothing on, however close they are. A change is not behind an element when it is the element's own or inside it, or certainly painted after it (`paint_order`: by `z-index`, then tree order, of the outermost stacking contexts below the common ancestor; no order is certain for a box in no stacking context there, drawn with its line, hoisted elsewhere, or under other clips than the element). An uncertain order counts as behind: a repaint too many, never a stale pixel. An element takes at most `MAX_SPREADS` rects before all of it counts, so the cost is bounded by the number of elements squared, and a change that meets no box costs one rect test an element.
- **Nesting:** a backdrop element painted inside another's second paint paints its own (`DEPTH`, at most `MAX_DEPTH` = 4 deep; past that it draws the one it has kept, or none). A raster, of a backdrop or of a `filter`, painted with one left out is not kept (`CutShort`). A partial repaint too small to keep whole backdrops can still leave out the lowest of five or more stacked ones itself, until the next repaint there. The cost of `n` backdrop elements in one root is up to `n` second paints each.
- **Not in a backdrop:** `draw_gpu_image` content, a `GameViewport`'s game (its box is cleared in the raster, as a raster splits nothing; the frame's own paint splits it, so the game shows through the glass unblurred), and what the embed host draws under the overlay. That clear is not a refused split (`viewport_frames::SecondPaint`, #3929). Counters: `backdrop_rasters`, `backdrop_raster_pixels`.
- **Measured against Chrome 157** (`tests/it/paint_and_effects/backdrop_filter_2719_tests.rs`): within 4 levels inside the box; along the edges of a box in an `opacity` group Chrome reads one pixel past the box (the 1px row directly above it bleeds in, up to 18 levels at 1x); the exact rule is still open.

### Glyph-mask atlas (#2286)

Both painters draw text from one cache of swash coverage masks,
`paint/glyph_atlas.rs` (feature `glyph-atlas`: on with the software painter, and
in the `embed` build without it). Stage 2 of the text-antialiasing plan in
#2286's design study.

- **Key.** Font blob id and face index, the exact device font size
  (`f32::to_bits`), hinting, the stem darkening in device pixels (stage 1's
  `run_darkening_px`; swash embolden with the `(-amount, -amount)` centring
  offset), the faux bold and faux italic shear (#2296), variation coords, glyph id, and the horizontal
  sub-pixel bucket: `place` rounds the device x to the nearest quarter pixel,
  and a fraction past the last bucket rounds up to the next pixel's bucket 0
  (glifo clamps it to bucket 3 instead, up to 0.25 px off; this is at most
  0.125). The baseline is rounded to a whole device row, half up, as hinting
  assumes and as Chrome draws text: so on the GPU too a line's glyphs now sit
  on whole rows (Vello's outlines were placed at the exact fractional
  baseline), the same rows as the software painter's.
- **Font identity.** The blob id names a face only while the file keeps one
  blob. parley prunes each context's source cache on every layout it starts,
  and a file no layout asked for in 128 builds left it and came back as a new
  blob, so the atlas rasterised the face again in a new run (ui-zoo's sections
  over and over: ~85 runs a round, `docs/internals/memory.md` "The glyph
  atlas"). Every font context now shares one fontique source cache in shared
  mode (`fonts::shared_source_cache`), which hands a file back as the blob it
  already loaded while anything holds it, and each run holds its font's blob,
  so the face keeps its id for as long as the atlas has masks for it.
  That hold must not keep an app's own bytes alive past the app (#2101): the
  thread's atlas outlives any one app, so when an app's font list is dropped
  (`font::registry::AppFontList`) each owned face goes through
  `rinch_dom::fonts::release_font_bytes`, which drops the runs drawn in those
  bytes (`GlyphAtlas::forget_font_bytes`, matched by address, since every font
  context wraps them in a blob of its own). `'static` faces keep their masks.
- **Transforms.** `atlas_scale` admits a transform with no rotation or skew and
  the same positive scale on both axes: the glyph is rasterised at `font_size ×
  scale` (so a HiDPI factor or a CSS `scale()` stays crisp) and its origin
  mapped to the device. Anything else is not on the grid: Vello draws outlines,
  tiny-skia the bucket-0 mask through the transform.
- **Vello.** Each glyph is `Scene::draw_image_mask`, a fork addition: an image
  draw whose alpha is coverage, painted in a tint (`fine.wgsl`'s `image_paint`,
  mask mode 1). The image is the mask with the coverage in all four channels
  (premultiplied), made once (`GlyphMask::gpu_image`), one `Blob` for the
  mask's life, so Vello's image atlas (keyed by blob id) uploads it once and
  keeps it resident while it is drawn; drawn at a whole device pixel with
  `ImageQuality::Low`, it is copied texel for texel, under Area and MSAA alike.
  Not drawn from the atlas, and counted in `glyph_outline_fallbacks`: a run in
  a face with colour glyphs (a COLR, CBDT or sbix table, checked once per font,
  so nothing is rasterised to be thrown away; Vello's own COLR and bitmap
  paths), a glyph swash cannot render (cached as failed; a font swash cannot
  read at all goes to Vello only if skrifa can, as Vello's `draw_glyphs`
  panics on an unreadable font), a run whose size is animating (below), a device size past
  `ATLAS_MAX_FONT_PX` (64), a synthetic italic (Vello's glyph transform; the
  software painter rasterises its shear into the mask, #2296), a
  non-solid brush, and a transform off the grid. A split frame routes a run by
  the union of its masks' rects.
- **Why a tint and not a colour baked into each image.** Baking works with no
  fork change (the design's prototype), but multiplies the masks by the colours
  text is drawn in, and stage 3's subpixel text needs a per-channel composite
  against the destination pixel, which only the fine shader can do: mask mode 2
  (below).
- **Ownership.** One atlas a thread (`thread_atlas`), shared by every painter on
  it: the window's Vello painter, its snapshots and split slices, a software
  window, the text-shadow scratch painter. A painter can be given its own
  (`set_glyph_atlas`), which the fixtures do. Counted per painter: the shell adds
  the window painter's `take_glyph_stats` to a GPU frame, and the software
  painter's `SkiaPainterStats::atlas` to a software frame.
- **Eviction.** Each entry remembers the generation it was last drawn in
  (`begin_frame`, called from each painter's `reset`). Past the budget (32 MiB
  accounted: mask bytes, the GPU copies, 128 a entry) the oldest go first, down
  to three quarters of it, but **never what any painter's last or current
  frame drew**. Each painter registers with the atlas (`register_painter`,
  given back on drop) and starts its frames with `begin_painter_frame`; the
  atlas keeps, per painter, the generations its last two frames started at,
  and protects everything drawn since the oldest of those (painters that have
  not started a frame in 64 generations, a hidden window or an idle scratch
  painter, protect nothing). So a screen bigger than the budget (6,000 distinct
  CJK glyphs at 2x are about 40 MB) is not rasterised again on every repaint
  (#2301 review: it was, 2,550 glyphs a static frame), and two windows sharing
  the thread's atlas, each a big screen, do not evict each other's (round 2:
  they did, about 4,000 glyphs a repaint). The bound is the budget, or what the
  painters' last frames drew, whichever is larger: one huge text node (all its
  lines are painted, off-screen ones too, #2314) can take a frame far past the
  budget. That overshoot is given back as each painter starts its next frames,
  whether or not they draw text, once nothing drew it in the protected frames;
  an app that paints no frame at all keeps it until it does. Past 512 runs, the
  quarter drawn longest ago go whole, none protected.
- **Animated sizes.** A `font-size` or `scale()` animation, or animated
  variation coordinates, would make a new set of masks every frame: about twice
  the CPU of outlines. `SizeChurn`, one per Vello painter, calls a run's size
  (device size, emboldening, hinting, coords) new when its font file did not
  draw it in the last 8 frames (`SIZE_MEMORY_FRAMES`); a new size in a font
  file that drew new sizes in each of the two frames before is animating and is
  drawn as outlines in the first 4 frames that draw it (`OUTLINE_DRAWS`), then
  from the atlas. So text whose size has stopped changing is back on the atlas
  after 4 repaints, the animation's last frame included, however far apart they
  are (every frame, every second one, a caret blink); nothing asks for those
  repaints, so a page that goes still keeps the outlines until something
  repaints it. Not sooner, since text is drawn in whole 1/64 px (#3860): one
  `font-size` animating alone and growing by about a pixel a second draws some sizes twice, and
  twice more if it turns round, and would go back and forth between outlines
  and masks. A frame that draws such a repeated size as outlines keeps the
  animation going as a new size does. **Known limit (#3960):** 4 draws are
  enough only for a size animating alone. New sizes are counted per font file,
  so when several sizes of one file animate together and one holds each 1/64 px
  step for more than 4 frames (under about 0.23 px/s at 60 Hz), the others keep
  the file animating and the slow text switches between outlines and masks at
  every step (edges move by about a quarter px). A still text that first appears in a font
  file while a size animates there is drawn as outlines for the same 4 frames:
  it cannot be told from an animation that holds its size. Remembering 8 frames
  matters for partial frames, which draw only their damage: a caret line and a
  clock in one face repainted on alternate frames, or a size that comes back
  (A, B, A), are not new (round 2 of the review: they were, and stayed on
  outlines). Three sizes of one face that are each away for more than 8 frames
  and then drawn in frames running do still count as an animation. A still page
  draws no new size after its first frame, and a translation changes no size,
  so neither falls back; a static heading beside an animating run in the same
  face keeps the atlas. Per painter, because a frame may reset several
  painters; a painter made fresh each frame never sees an animation. The global
  switch is `TextRasterization::gpu_glyph_outlines`. **The switch is visible**: outlines
  (Vello's rasteriser) and masks (swash) differ, so the frame an animation
  starts drawing outlines, and the frame it settles back onto masks, moves
  glyph edges by about a quarter pixel and changes the ink by about 1%
  (measured in the review: +0.23 to 0.42 px horizontally, 0.9% ink). Accepted:
  a mask per animation frame costs about twice the CPU of outlines. Evicting is safe at any point
  between lookups: a Vello scene holds its own reference to every image it
  draws.
- **GPU lifetime.** rinch holds no GPU object here. The texture is Vello's image
  atlas, the renderer's: a renderer made again after a device loss starts empty
  and uploads each mask when a scene first draws it, from the blob. Its own
  eviction (age 0, "Vello Fork" in `app-and-windows.md`) drops what a render does
  not draw when it needs the space. `glyph_atlas_uploads` counts the GPU copies
  rinch makes, not Vello's re-uploads.
- **Text shadows.** An unblurred shadow is the same run in the shadow colour:
  the same masks, another tint. A blurred one is rasterised by the scratch
  software painter, from the atlas; its cache key (`CallHasher::glyph_x`,
  `glyph_y`) is the atlas's placement, the quarter pixel and the row.

Pins: `glyph_atlas::tests` (placement, keys, buckets, the GPU copy, colour
glyphs, eviction order, a frame over budget, size churn),
`crates/rinch-dom/tests/it/text_and_fonts/glyph_atlas_2286_tests.rs` (counted frames: a static
page over budget rasterises nothing again; `font-size` and `scale()`
transitions draw outlines with 0 uploads mid-animation and settle back; a
`translateX` one never falls back; a colour face is not rasterised; a glyph
swash cannot render is an outline; an unreadable font does not panic), the `#[ignore]`d
`crates/rinch/tests/it/gpu_glyph_atlas_2286.rs` (GPU pixels equal to the software
painter's at 1x and 1.5x, one mask in two colours, every fallback, a new
renderer, eviction under the GPU), and the fork's `image_mask_draw_data`.

### Colour glyphs on the software painter (#3151)

The software painter's atlas draws a COLR glyph (v0 and v1) through skrifa's
paint graph, `paint/colr/` (`ColorGlyph::paint` with a tiny-skia
`ColorPainter`); a bitmap glyph (CBDT, sbix) is still swash's
(`glyph_atlas/colour_bitmap.rs`). The GPU painter never comes here: a colour
face is Vello's (`DrawColorGlyphs` in the fork).

- **Why skrifa, and why v0 too.** swash 0.2 reads COLRv0 only: a COLRv1-only
  glyph (Noto Color Emoji's COLRv1 build) fell back to its base outline, usually
  empty, and drew blank. skrifa is the reader parley and Vello already use, and
  `color_glyphs().get` prefers v1 over v0 as Vello does. COLRv0 takes the same
  path, so one code path draws both, and a v0 foreground layer (palette index
  0xFFFF) is the text colour, as on Vello, where swash drew it black.
- **Two passes.** `Bounds` unions every clip in force (skrifa pushes the clip
  box, or the glyph's own outline under each `PaintGlyph`), capped at 8 em about
  the origin against a malformed font; `raster::RasterPainter` then draws into a
  pixmap of that size: a stack of clip masks (each the parent's intersected
  with the new path), a stack of layers composited on `pop_layer` with the
  `CompositeMode`'s tiny-skia `BlendMode` (all of them map 1:1: `Clear`,
  `DestOut`, the Porter-Duff set and every W3C blend), transforms composed
  `pre_concat` as the spec nests them.
- **Gradients are shaded per pixel** (`colr/shade.rs`), not by tiny-skia's
  shaders: the spec interpolates premultiplied colours, which tiny-skia does not,
  and its radial gradient is the two-point conical one with negative radii
  allowed (only the larger `t` with `r(t) >= 0` paints, as Skia), which
  tiny-skia refuses. Pad, repeat and reflect; a degenerate linear gradient and
  two identical circles draw nothing; a sweep runs counter-clockwise in the
  font's y-up space. Colours interpolate in sRGB, as Chrome and Vello do, not in
  the linear light the spec text names. `ColorLine::at` is total: a `t` with no
  place on the line (NaN, an infinity under repeat or reflect) is transparent.
- **The font is untrusted** (this painter also answers `inkless_chars`, #3148),
  so no font may panic it or exhaust memory:
  - **Collapsed transforms.** Every site that maps a pixel back into paint
    space, or decides whether a paint or clip under a transform reaches a pixel,
    asks `colr::inverse`, which refuses a non-finite or singular transform; such
    a fill draws nothing and such a clip lets nothing through. tiny-skia's own
    `Transform::invert` is not enough: for a scale and translate it divides
    with no check, so `PaintScale(0)` came back as `Some` with infinities, every
    pixel mapped to NaN, and the colour line indexed before its first stop.
  - **Memory.** One raster has at most `colr::MAX_PIXELS` (1024 x 1024), and
    the pixmaps and masks it holds at once (base, gradient scratch, each layer,
    each clip mask) at most `colr::MAX_LIVE_BYTES` (64 MiB): skrifa lets a graph
    nest 64 deep, two layers per composite, and the software atlas has no size
    limit of its own. Past either, the glyph is `Colr::OverLimit`, which the
    atlas returns as `Raster::Failed` (`Looked::Failed`) with no fallback to the
    base outline. It is never `Empty`: "could not rasterise" is not "no ink",
    and a reader of the atlas such as `inkless_chars` must not read it as
    inkless. The software painter draws nothing for it.
  - **A graph skrifa cannot paint** (a cycle, nesting past its depth limit, an
    offset or format that does not read) is not a colour glyph (#3155): the
    bounds pass sees the error and `rasterise` returns `Colr::NotColour`, so the
    atlas draws the glyph's outline, as Chrome does and as the Vello fork's
    `GlyphSources::get` chooses (nothing, where the outline is empty). It used
    to draw what the traversal reached before the error. The errors come from
    the table's structure, so the raster pass, which sees the same graph,
    always completes; should a traversal still stop part way, `finish` merges
    each open layer through the clip it was pushed under, dropping clips pushed
    inside it.
- **Where this differs from the Vello fork, on purpose.** The text colour's
  alpha scales the whole glyph here, as for every software colour glyph since
  #804. Vello does not apply it to palette layers. The fork drew blend modes as
  source-over and sweeps mirrored until #3153 (joeleaver/vello-fork#26). Both
  painters now follow the spec there, and `rinch`'s
  `tests/it/gpu_colr_glyphs_3153.rs` holds them to each other.
- **Atlas key.** The image bakes the foreground in, so a run of a face with COLR
  and CPAL tables (`colr::face_has_colr`, read once per run) is keyed by the
  text colour's RGB too (`RunKey::foreground`); other faces ignore it, so
  ordinary text keeps one mask for every colour. Size, sub-pixel bucket and
  faux italic shear are the outline path's; emboldening is not applied to a
  colour glyph (as before).

Pins: `crates/rinch-dom/tests/it/text_and_fonts/colr_glyph_3151_tests.rs` over
`assets/fonts/colr-test/RinchColrTest.ttf` (generated by `make_colr_font.py`
beside it, which lists each glyph's paint), `colr::shade::tests`, and
`colr::tests` (the memory caps, `inverse`, an aborted graph).

### Subpixel (LCD) text (#2286 stage 3)

- **Masks.** A run whose `RunSpec::lcd` is `Some(LcdMode { order, filter })`
  is rasterised by `rasterise_lcd`: swash's `Render` with `transform(scale(3,
  1))` (`(1, 3)` for VRGB/VBGR) and the bucket offset scaled with it, so the
  outline is hinted at the real size, emboldened (stem darkening) before the
  stretch, and only then stretched, as FreeType's `FT_RENDER_MODE_LCD` does.
  `lcd_mask` filters the 3x coverage with FreeType's filters in FreeType's
  arithmetic (`lcddefault` `[8, 77, 86, 77, 8]/256` and `lcdlight`
  `[0, 85, 86, 85, 0]/256`, shifted down and clamped; none). `lcdlegacy` is
  drawn as `lcddefault`: current FreeType has no legacy filter (2.14's
  `FT_Library_SetLcdFilter(LEGACY)` returns `Invalid_Argument`), and stage 3's
  first matrix for it was transposed against 2.9's. It groups each three subpixels into one pixel,
  swapping red and blue for BGR/VBGR. The five-tap filters widen the mask by a
  pixel each side. `MaskKind::Subpixel`, three bytes a pixel, logical RGB; the
  GPU copy is `[r, g, b, mean]` (premultiplied in name only: the shader reads
  it raw). The `LcdMode` is part of the run key. Colour glyphs are colour in
  an LCD run.
- **Who asks for LCD masks.** Both painters, under the same rule: the policy
  is subpixel, the run is on the atlas's grid (`atlas_scale`), the painter
  allows it (`set_subpixel_text`, default on; off for the blurred-shadow
  scratch painter), and **no layer is open** — any `push_layer` or
  `push_isolated_layer`, counted the same way on both (`VelloPainter::layers_open`,
  `TinySkiaPainter::layer_marks`, so tiny-skia's no-op layers for opacity 1
  within epsilon count as Vello's real ones do). Clips do not count. Inside a
  layer the destination is the layer's own pixels, composited later, and a
  layer may hold a blend that would see the folded backdrop (below); Skia and
  Chrome draw grey there too. The decision is per run, so text fading in with
  an `opacity` animation is grey until the layer goes away.
- **Vello: mask mode 2** (`Scene::draw_image_lcd_mask`, the fork's
  `IMAGE_MASK_LCD`; `app-and-windows.md` "Vello Fork"). The fine shader's
  `lcd_composite`, in the nearest-sampling arm, finds the destination per pixel:
  the current layer's pixel over each open clip's backdrop (the blend stack, and
  its spill past four), innermost out, until one makes it opaque (alpha ≥
  0.998). Opaque: each channel takes `dst * (1 - c * tint.a) + tint * c`, and the
  opaque result is written into the current layer. Folding the backdrop into a
  layer is exact for source-over clip layers (the composite is linear in the
  backdrop: `mix(B, Y over B, k) = (kY) over B`, and it holds through any
  nesting), which is why the CPU side allows LCD only inside clips. Not opaque
  (transparent base, a translucent background, a split slice rendered over
  transparent): the grey coverage in the texel's alpha, as mode 1. So a
  transparent window draws subpixel text exactly where something opaque is
  under it. Partial frames are re-rendered by Vello from the scene, so they
  find the same destination.
- **The window's base colour decides more than it looks.** `ui_base_color`
  (`shell/desktop.rs`) renders the UI over transparent while composite layers or
  split GPU surfaces are present, so text over no opaque box of its own flips
  LCD to grey when a `RenderSurface`, `GameViewport` or video layer appears and
  back when it goes. Embed hosts render over transparent always; the guide
  tells them to ask for grayscale when the UI texture is not shown 1:1.
- **Snapshots.** The drag ghost's painters (`activate_drag` in
  `app/dom_drag.rs`, Vello and software) are `set_subpixel_text(false)`:
  the ghost is appended at the pointer's fractional `Affine::translate`. Its
  damage (`RinchApp::ghost_overlay_rect`, old and new place every frame) is, on
  a software frame, the blit rectangle at the truncated translate the software
  path blits at, unioned with the snapshot's painted bounds
  (`paint::paint_subtree_bounds`, kept on `ActiveDrag::snapshot_bounds`) at the
  real fractional translate, rounded out; on a GPU frame, those bounds alone.
  Those bounds are measured once when the drag starts, without the per-frame
  visit budget (`layer_bounds::unbudgeted_subtree_bounds`; `MAX_DEPTH` still
  applies), so a ghost of more than 512 nodes is bounded. One still unbounded (a
  `fixed` descendant the ghost's root does not contain, a `sticky` one, or
  deeper than `MAX_DEPTH`) has its Vello snapshot recorded inside a clip to its
  box as drawn — the bounding box of the border box through the root's own
  transform (`compose_node_transform(..).transform_rect_bbox`), so a scaled or
  rotated ghost is not cut to its untransformed box — and its bounds are that
  clip: it used to damage the whole surface on every frame of the drag (#3065).
  The software pixmap holds those bounds (the clip, for an unbounded ghost), cut
  to a surface's width and height either side of the grab point, the most the
  window can show with the pointer over it
  (`drag_ghost_software::ghost_pixmap_rect`): a `box-shadow` spread 9999px is at
  most twice the surface each way, not the shadow's reach. Its buffer is
  allocated fallibly, as zeroed memory, not written
  (`TinySkiaPainter::try_new`): allocating it commits none of the pages the
  ghost never paints, where a fill committed them all (a small buffer may still
  be cleared by the allocator). It does not make the pages safe: a ghost whose
  shadow covers its reach writes every page as it paints, and under Linux
  overcommit that paint can still be OOM-killed; the pixmap's size bound above
  is what limits it. Where the buffer cannot be had at all, the box alone is
  tried, and then no ghost at all, never a panic. An empty pixmap draws and
  damages nothing on a software frame, and does not touch a GPU frame, which
  draws the scene. The pixmap is painted only for a window that presents with
  software: `RinchApp::presents_gpu_frames` records which builder made the last
  frame (`build_gpu_frame`, `build_overlay_frame` or `build_scene`, which an
  embedded `RinchContext` presents through, against `build_pixels`; `RinchApp::note_gpu_frame`), and a
  drag that starts after a GPU frame owes its pixmap
  (`drag_ghost_software::SoftwareSnapshot`, its `ghost` `None`), so a build
  carrying both renderers (`gpu`, or `windowing` + `embed`) no longer allocates
  and paints up to four surfaces at every drag start for nothing. A GPU frame
  also drops a pixmap a software frame painted earlier in the drag, owing it
  again. Should software take over mid-drag (a lost GPU falling back), its first
  frame paints the owed pixmap from the document as it then is. A transformed
  root contains its `fixed` descendants, so their reach is measured. Until the
  earlier fix the GPU frame damaged only the truncated box, so the right column
  and bottom row of every place a bordered ghost passed stayed painted after the
  drag. Pins: `gpu_drag_ghost_damage_tests`, `drag_ghost_dirty_region_tests`.
- **tiny-skia** (`blit_subpixel_mask_into`): straight into the pixmap at whole
  pixels, through the clip mask; per channel where the pixel's alpha is 255,
  grey source-over elsewhere, in `f32` then rounded, as the shader does.
  Layers start transparent, so the per-pixel test alone would already be grey
  in most of them; the layer count makes it agree with Vello in the no-op ones.
- **Gamma and contrast.** No LUT: coverage is blended in sRGB-encoded space, as
  for grey text and as FreeType's callers (cairo, Qt: KDE's text) blend LCD
  output. Light text gets the same stem darkening (applied to the outline
  before the stretch, so the same device amount). The design's §5 Skia-style
  LUT is not done for either kind.
- **Not done / not known.** A rotated display's order is not read on any
  platform (winit does not expose `wl_output`'s subpixel or transform, and
  Windows' SPI orientation is system-wide); `TextRasterization::subpixel_order`
  is the app's fix. Fractional scale factors keep LCD: masks are in device
  pixels, so the grid lines up wherever the compositor shows the buffer 1:1.
  The painters differ at the edge pixels of rounded clips, grey text or not
  (tiny-skia's 4x supersampling against Vello's area coverage; see "Rounded
  corners on the GPU painter" below); the GPU fixtures keep their clip edges
  on whole pixels.
- **Against FreeType** (`lcd_quality_probe_2286` writes the atlas's masks and
  the glyph list; design-2286's `ftref2286` renders it with
  `FT_RENDER_MODE_LCD`, lcddefault, hintslight, on the same quarter-pixel
  origins). Per-channel mean absolute error, of full scale, over inked pixels:
  Inter 11px 0.0067, 16px 0.0077; Noto Sans 11/13/16px 0.0079/0.0085/0.0083
  (correlation 0.997–0.999, the fringe strength and the ink equal to 1%);
  DejaVu Sans 0.029–0.039. Inter 13px is 0.196, all of it vertical hinting:
  swash's autohinter puts that size's cap height a row above FreeType's light
  autohinter, and FreeType's own grey and LCD agree with each other, so the
  grey masks (stage 2) differ there the same way. DejaVu's gap is hinting too
  (its bytecode against FreeType's light autohinting). The filter and the
  grouping match.
- **Cost.** A 1280x800 page of 13px text (`lcd_cost_probe_2286`, Area):
  lavapipe on a loaded host, three runs of grey against LCD masks, 38.8/44.1,
  39.5/37.9, 25.5/21.1 ms: no difference above the noise (mode 2 is a few
  more ALU operations on text pixels only, and reads the blend stack only
  inside clips). The atlas holds 50% more bytes (70 KiB to 105 KiB for that
  page: three coverage bytes a pixel, masks a pixel wider each side). The
  instruction benches track the warm paint: on the Vello painter
  `vello_paint::text_page_subpixel` is 3,579,697 instructions against the grey
  `text_page_unsliced`'s 3,577,349 (+0.07%); on tiny-skia
  `full_paint::text_page_subpixel_warm` is 28.7M against the grey
  `text_page_warm`'s 39.8M, cheaper, because `blit_subpixel_mask_into` writes
  the pixmap directly where a grey glyph is coloured into scratch and drawn
  through `draw_pixmap` (the subpixel page also fills a white background).
- **Pins.** `glyph_atlas::tests` (`an_lcd_run_is_per_channel_coverage`,
  `subpixel_orders`, `the_filters_are_freetypes`,
  `lcd_masks_are_keyed_and_uploaded_as_rgb`, `lcd_masks_take_the_stem_darkening`),
  `text_rasterization::tests` (`never_subpixel_on_macos`,
  `the_app_overrides_order_and_filter`),
  `crates/rinch-dom/tests/it/subpixel_text_2286_tests.rs` (software pixels: opaque
  page, clip, BGR swap, opacity/no-op opacity/mask/filter layers, transparency
  and translucency per pixel, rotation and scale; Vello's mask choice), and
  `crates/rinch/tests/it/gpu_subpixel_text_2286.rs` (lavapipe: parity with the
  software painter under Area and Msaa16 at 1x and 1.5x, nested clips to depth
  6 on an opaque page, the page found in the blend stack's spill, the grey
  fallbacks, BGR).

### Rounded corners on the GPU painter (#2321)

Vello flattens every curve it is given to lines at a fixed 0.25 device px
(`let tol = 0.25` in `vello_shaders`' `flatten.wgsl`, the fork's too). Each
chord lies inside a convex arc, so a rounded corner covered less than its
area: a corner pixel up to 52 levels short at 1x (a 5px radius gets about
three chords), and every level of nesting multiplied the shortfall (clip
coverages multiply, in Chrome and tiny-skia too). **`VelloPainter` now hands
Vello its curves already flattened** (`vello_painter::flatten::fine`, applied in the
`dispatch_fill`, `dispatch_stroke`, `dispatch_clip` and `dispatch_push_layer`
macros, so the sliced and routed paths get it as well), at most
`CURVE_TOLERANCE` (0.03) device px from the curve, in the shape's own space
with the tolerance divided by the transform's largest stretch (so the
transform, a brush transform and a stroke width are unchanged). Vello's area
coverage of lines is exact (`GpuAntialiasing::Area`, the default; MSAA
samples them), so a corner pixel is now within about 8 levels of its area. A
shape with no curves (rects, lines, a square rounded rect, a path of lines)
is passed as it was.

- **How.** `fine` returns a `Flat`, a kurbo `Shape` whose path elements are
  worked out as Vello's encoder reads them (`FlatIter`); no polygon is built
  first. A rounded rect or circle (`PaintShape::RoundedRect`/`Circle`) is a
  few operations whose arcs are `ArcPolygon`s: vertices just outside the
  circle, as far out as each chord's middle is in, so the polygon strays half
  as far as an inscribed one with the same vertices, either way, and its
  coverage errors partly cancel; each arc starts and ends on the circle. One
  `sin_cos` per distinct corner radius, no `acos`. In a `BezPath` (a solid
  rounded border's ring, a shadow's shape, elliptical corners, SVG), a cubic
  that is a circular arc — what kurbo makes of `BorderRadii`'s circular
  corners: endpoints on one circle, tangent to it, equal arms, its middle on
  it (`circular_arc`) — is drawn as an `ArcPolygon` too; any other quad or
  cubic is cut into equal parameter steps counted by Wang's formula.
- **Shape and direction are kept.** The rounded rect runs as kurbo's
  `RoundedRect` path does — from `(x0, y0 + r)` on the left edge, round the
  top-left corner, then clockwise on screen — so a dashed or dotted rounded
  border, stroked along it, has the same dash phase on both painters (the
  first version started on the top edge and moved every dash by a quarter
  arc). A path keeps every subpath's start and its direction.
- **Blurred shadows are left to Vello.** The eight soft layers that
  approximate a blur (`paint_box_shadow`) are filled with
  `Painter::set_coarse_curves(true)`: a 0.03px edge buys nothing there, and
  they were most of the cost. A hard shadow, and the clip outside the
  element, are flattened.
- **What it covers.** Rounded backgrounds and clips, rounded borders (the
  solid ring, and the same ring filled per side for a border in several
  colours; the arc strokes of a rounded double side, where Vello strokes the
  polyline, so the joins between its segments are the stroke's join,
  invisible at these angles; a round cap or round join is still Vello's own
  0.25px arc), hard shadows, and SVG paths, which come through the same
  `fill`/`stroke`. SVG moves toward the true area with the rest: measured on
  the first version (0.02, `kurbo::flatten`), a Bezier and an arc got closer
  to Chrome, while a circle got further at 2x (8 → 21 levels) and a hard
  shadow at 1x (21 → 34), where Chrome itself is off the area.
- **What it does not touch: glyphs.** `draw_glyphs` hands Vello its own glyph
  outlines (`Scene::draw_glyphs`) or atlas masks (images), never a
  `PaintShape`, so no text pixel changes; the wavy underline is built of
  lines.
- **Why not the fork.** Lowering `tol` in `flatten.wgsl` would do the same for
  every curve, glyph outlines drawn as paths included (which would change
  text), and cost GPU flattening work on every glyph.
- **Against Chrome** (156, software raster; the screenshots' exact command is
  in the test's module docs). Chrome is not the area either: within about 20
  levels of it for a 3px corner at 1x, but up to 64 for a 25px one, and up to
  73 at 2x, where Skia flattens at its own 0.25px. So
  `gpu_rounded_corners_2321` pins Vello against the area (9 levels, 11 for
  two nested clips; the oracle is the exact clipped area) and against Chrome
  by Chrome's own distance from the area plus 9. Worst corner pixel against
  Chrome, before → after (tiny-skia for comparison), 1x: radius 3, 70 → 23
  (tiny-skia 39); radius 8, 45 → 41 (47); radius 25, 50 → 57 (67); two nested
  radius-8 clips, 56 → 46 (44); a 3px border, 51 → 40 (40). 2x: radius 3,
  70 → 36 (35); radius 25, 107 → 65/62 (63/66, clip/background). Against the
  area the worst is 3–8 after (9 nested), where it was 44–71; tiny-skia's is
  17–51 (its 4x supersampling).
- **Cost** (Callgrind, `hot_paths::dom::vello_paint`, `main` → this). Each
  line costs about 130 instructions to work out and encode, and a corner's
  lines go as `1 / sqrt(tolerance)`; the tolerance was chosen by sweeping it
  (0.02–0.06) against these benches and the GPU test. 140 boxes with a 4px
  radius (`split_surface_140_boxes`, `split_140_unsliced`): about level
  (−0.1%, −0.6%). 140 boxes of 50x30 with a 6px radius: a 1px border
  (`rounded_border_140`, two rounded outlines a box) +45%, a hard shadow
  (`hard_shadow_140`) +37%, a blurred one (`soft_shadow_140`) +8%, a card
  with a border and two blurred shadows (`cards_140`) +11%. The first version
  of this (0.02, `kurbo::flatten` for every path, blurred layers included)
  cost +138%, +114%, +202% and +225% on those. The text pages, which draw no
  curve, are unchanged.
- **Fractional scales.** Chrome snaps box edges (and clip rects) to device
  pixels; so does rinch since #2368 (the paragraph on box edges on device
  pixels), on both painters. At 1.25x that was the largest difference at a
  clip's straight edge (143 against 255).
- **Pins.** `crates/rinch/tests/it/gpu_rounded_corners_2321.rs` (lavapipe, both
  corners of each box, at 1x and 2x, against
  `tests/fixtures/rounded_corners_2321_chrome_{1,2}x.png` and the exact area:
  clips of radius 3, 8 and 25, two nested clips, rounded backgrounds of 8 and
  25, a 3px rounded border in one colour (a filled ring) and in four (the
  ring filled per side, #2375, the corner diagonals included), and a radius-3 clip under
  `transform: scale(3)`; `the_area_oracle_is_exact` checks the oracle with no
  GPU) and `vello_painter::flatten::flattened_tests` (the tolerance, the stretch, what
  it leaves alone, kurbo's start point and dash phase, a path's starts and
  winding, a ring's arcs drawn as circular polygons).

### A rounded border's sides in different colours (#2375)

A rounded border whose sides share a width but differ in colour or style
(`paint_borders_arc_per_side`) used to stroke each side's centre line, half
of each adjacent corner arc included, with kurbo's default round caps. Where
two sides met on a corner's diagonal the caps overlapped and the edge pixels
there were covered twice (`1 - (1 - a)^2`): 160 levels where the area is
115 and Chrome draws 112.

**Now, where the node's transform is a translation, the solid, `inset` and
`outset` sides are the ring cut into pieces on the device grid**
(`paint_ring_by_corners`). Each corner gets a square on the grid, the
corner's larger radius or the width plus 2 px. Outside the squares the ring
is four straight bands (rects). Inside one it is the corner's piece: the
border box's corner less the padding box's (`BorderRadii::path` of the
square with only that corner rounded, punched by the same for the padding
box). A corner whose two sides share a colour is its piece as it is; one
where they differ is cut on its diagonal by a staircase on the device grid
(`stairs`, Blink's aliased side clip), so each pixel on the diagonal belongs
to one side whole, its coverage the ring's and its colour the side's, with no
seam (two anti-aliased edges meeting on a line conflate to `a + b - ab`).
The cut is geometry, not a clip (`split_ring`, `Cut`): each half is one
closed path of the two outlines' own segments, curves split where the
staircase crosses them (found by bisection on an analytic inside test, then
`PathSeg::intersect_line` on the few segments there), and the staircase
between the two outlines, which stops once past the padding box's corner.
Every cut is on the device grid, so the pieces tile the ring; each colour is
one fill, and a `transparent` side is none. Where two corners' squares would
overlap (a circle, a pill), each colour fills the whole ring under a clip of
its sides' parts of the box (`side_region`, `side_quad` with staircase
diagonals), one clip per colour.

That clip was the first version of this fix, for every box, and its review
measured it at 400 clips and 0.9M mask px a frame for 200 cards with one
coloured side (`2px solid #ccc; border-left-color: #36f; radius 8px`), and
800 clips and 1.3M px for four colours (`3px`, radius 12). Callgrind, a
full software frame of those cards (`paint_decorations_2396_tests`'
`multi_colour_rounded_border_timings`): main (round-capped strokes) 76.2M /
84.0M instructions, the clip version 194.5M / 318.4M, the pieces 81.6M /
113.3M, with no clip. `full_paint.rounded_one_side_200` and
`rounded_four_colour_200` in `rinch-bench` measure it, and
`multi_colour_rounded_borders_take_no_clips` pins `clip_masks` and
`clip_mask_px` at 0.

Under a scale, rotation or skew no staircase follows the device grid, so
those sides stay strokes of their half-arcs, now with butt caps, which meet
on the diagonal with a light anti-aliased seam and no double cover. That
also keeps a spinning loader (a rotated two-colour ring, every frame) off
clip layers: `a_running_loader_costs_the_same_bounded_frame_every_turn`
pins its clip-mask area. A dashed or dotted side is as before (#2371); a
double side is still its arc stroke (#1079).

Pins: the four-colour border's red channel against the one-colour
border's, at 1x and 2x, on three boxes (circular, per-corner and elliptical
radii; the last overlaps and takes the clip), in
`paint_decorations_2396_tests` (within 48 levels: tiny-skia flattens each
cut curve on its own and counts coverage in sixteenths; the old strokes were
60 to 255 off) and `gpu_paint_decorations_2396` (within 16: Vello flattens a cut arc as a cubic; 11 measured), and
`gpu_rounded_corners_2321` no longer leaves the diagonals out.

### Straight text decorations on device rows (#2373)

`draw_text` draws an underline or a line-through as a filled rect
(`decoration_rows`), not a round-capped stroke: at least one device pixel
thick, and, when the text's transform only translates, a whole number of
device rows (its thickness rounded to the nearest: Chrome draws a
`text-decoration-thickness` of 1.4, 1.6, 2.5, 3.4 and 3.6px as 1, 2, 3, 3 and
4 rows, pinned by `a_decorations_thickness_rounds_to_the_nearest_row`)
starting on a row (its top rounded), as
Chrome 156 draws both (measured: every decoration row fully covered at 13 to
45px). Before, it was placed at its fractional position and blended over two
rows, and its round caps reached half its thickness past each end. Under a
scale or rotation it keeps its exact position. A text shadow's decoration
is the text's snapped one moved by the shadow's offset, which can be
fractional (`DECORATION_SNAP_SHIFT`, set around each pass by
`render_text_shadows`), as Chrome draws a shadow of the snapped line; a pass
snapped on its own grid would move by a whole row instead. The
`text_shadow_*_tests` recorders take a filled rect as the decoration stroke
they used to see. The position and thickness
are still the font's (`strikethrough_offset`/`_size`, `underline_offset`/
`_size`); Chrome's own thickness (`font-size / 10`, rounded down, for
`text-decoration-thickness: auto`) and line-through position are not
modelled. A wavy underline is unchanged. Pins: every inked pixel of a
column through six line-throughs and six underlines at fractional tops is
fully covered, at 1x and 1.5x, in `paint_decorations_2396_tests` and
`gpu_paint_decorations_2396`.

### Outlines of inline elements (#2973)

A flowed inline element (`<a>`, `<span>`) owns no box, so the box path's
`paint_outline` never reaches it; its outline, the keyboard focus ring among
them, is drawn by its IFC root's paint, after the lines' text and atomic
inlines (`text::paint_inline_outlines`). The fragments are the element's
background fragments (`span_box_rects`, which `inline_background_rects`
calls with the recorded background spans): border boxes snapped to the device
grid. A focus ring is a restyle that re-shapes nothing, so the outlined
elements are found at paint from the lines' `child_positions` and their
bytes from `text_ranges` and the places of the atomic inlines under them
(`text::inline_outline_spans`), not recorded at the build. So a link
holding only an `<img>`, an `<svg>` or an inline-block icon is outlined
round it, as Chrome 158 draws it: round the union of its fragments (each
the element's own font box since #3790) and the border box of every atomic
inline under it (`text::outlines::atomic_border_boxes`; review of #2986),
moved by the `position: relative` spans it is drawn under
(`inline_box_relative_offset`, #3829), so
a link holding an image and text has Chrome's stepped ring, the text's font
box beside the taller image. **A layered descendant's fragments are part of
it** (#3838, Blink's `AddOutlineRectsForDescendant`): every inline element
under it with a paint layer of its own (`position: relative` or `sticky`, or a
static one with an `opacity`, a filter or a mask; `outlines::OutlineSpans::layers`)
adds its own fragments where it draws them, so a relative one's are moved by
its composed offset, and a resting 40px one adds its 40px font box. A
descendant without a layer adds nothing beyond the outer's own fragment,
which holds the inner elements' edge boxes (their padding, border and margin
on the line, `backgrounds::boxes_held`, as it holds the atomic inlines; the
same fragment is the background's and hit testing's). Chrome 159's rows are
pinned in `inline_outline_layered_3838_tests.rs`. A `visibility: hidden`
layered descendant adds its fragments as a visible one does (Chrome 159), so
`span_box_rects` skips a hidden owner only for recorded backgrounds (`live`);
the outline's caller leaves out a hidden outlined element itself, which draws
no outline (#3851). The other edges #3851 measured already agreed and are
pinned in `inline_outline_edges_3851_tests.rs`: right-to-left lines (a moved
relative span, a wrapped one, an inner element's edge boxes in a background),
an unmoved `font-size: 0` span's background and outline (its padding and
border round the baseline), and a drag ghost of a plain box, which draws its
relative spans with their IFC root (`layered_entry_is_painted`) and rings
them as the document does. An edge box beside a run of the other direction
(an RTL line ending in Latin text) stands at its element's own side, as in
Chrome (#3870, `dependencies.md` "Parley Fork" item 35). A layered descendant
keeps its root's lines resident, so an evicted root's `outline_reach` has none
to count. Left out: an element holding neither text nor
an atomic inline (an empty `<a>`) and a split inline. Nothing is looked for until some inline element has
computed an outline (`PaintFeatures::inline_outlines`, set by the cascade, sticky).

Measured in Chrome 158 (`rinch-dom/tests/it/inline_formatting/inline_outline_2973_tests.rs`): a
fragment whose band meets no other's is outlined alone, as a box (any style,
square corners); fragments whose bands touch or overlap (`outline_groups`)
are outlined as one shape: the union `O` of the fragments grown by
`outline-offset + outline-width`, less `O` shrunk by the width
(`outline_union_ring`). The shrink matters: two lines 2px apart under a 2px
outline get one band round both and none in the gap. A group is drawn solid
whatever its style (no Chrome measurement of a dashed group yet).

Damage and the clip proof see the outlines through
`text::inline_ink_past_lines(.., outlines)`: each fragment grown by its
owner's offset and width. `ink_outsets_in`'s members flag is
`NodeTree::walks_inline_members()` (text shadows, strokes, or outlines), so
the root's damage ink and its painted state count a ring now and as it was
painted; the partial-frame cases (focus onto and off a link, one line and
wrapped, at 1x and 2x) are in the same test file.

### Text stroke and `background-clip: text` (#2719)

Both painters, through the `Painter` trait alone (no new trait method):

- **Fill and stroke.** `paint::text::paint_text::TextEffects` is each stretch of a text's
  `ComputedStyle::text_paint` (fill colour, stroke width and colour,
  `paint-order`), per element, looked up by byte as a recolour is
  (`LiveColours`). `PaintText::set_effects` carries it to every pass;
  `TextEffects::for_ifc` is `None`, with no walk, until some element has
  computed one (`PaintFeatures::text_paint_effects`, sticky), so plain text draws
  as before. `draw_text` splits a glyph run where the style changes and
  `draw_painted_glyphs` draws the fill (`draw_glyphs`, the atlas as ever; none
  for a transparent fill) and then the stroke: the glyphs' outlines from
  skrifa, unhinted, with a faux italic's skew (`paint/text_outline.rs`),
  stroked by the painter (`Painter::stroke`, mitred at Skia's limit 4, butt
  caps, `width × scale`). The atlas holds fills only; a stroke is never a mask.
- **Order against shadows.** Chrome casts a `text-shadow` with the fill alone
  (`TextPass::Shadow` ignores the effects), so a stroke drawn over the fill
  covers the shadow and one `paint-order` draws first is covered by it. A text
  with any stroke-first style is drawn in two passes (`text_passes`):
  `TextPass::StrokesUnder` (those strokes alone, before the shadows) and
  `TextPass::OverStrokes` (the rest). Per text fragment where the fragments
  are painted in order (#1060).
- **`background-clip: text`** (`paint/text_clip.rs`): `paint_background`
  draws a clipped layer (or the whole background, when every layer is) into
  an isolated layer, then the text into a `BlendMode::DestinationIn` layer
  over it, opaque (`TextPass::Mask`: each glyph's fill **and** its stroke,
  whatever their colours; decorations dropped by the `GlyphsOnly` painter
  wrapper). The mask is the glyphs paint draws, so the background's edge is
  the text's own. `draw_subtree_text_mask` walks the element's IFC, text
  leaves and in-flow descendants through the box tree
  (`RinchDocument::box_tree_children`, so an inline run beside a block child,
  an anonymous block box, is in it; not out-of-flow or transformed ones),
  placed as paint places them. An inline element's background (colour or
  image layers) is cut by its own byte range (`TextMask::only`) in
  `paint_inline_backgrounds`.
  Chrome 157's answers: the stroke is in the clip, shadows and decorations are
  not, hidden text is not.
- **Ink.** A stroke reaches `2 × width` past the outlines (a mitred tip):
  `paint::text_stroke_reach`, in `own_ink_outsets` (an element's own and
  inherited stroke, measured from the border box like a `text-shadow`), in
  `ink_outsets_in` for an IFC root's members (an inline element whose stroke
  reaches further than its parent's sets `PaintFeatures::inline_text_shadows`, so
  its root's members are walked) and past glyphs drawn beyond the box, and in
  the line cull (#2314, `TextEffects::stroke_reach` added to a line's ink),
  and in `layer_bounds`' walk (`inline_extent` for the root and its members,
  the text-leaf arm), which the overflow-clip elision, `opacity` layers and
  `drop-shadow` rasters are sized by. An `<input>`/`<textarea>` value is
  filled and stroked as its style says (`field_value.rs`).
  A shadow pass draws no stroke, so a blurred shadow's mask is not grown.
- **Not done.** Selected text is not restyled (Chrome draws it in the
  `::selection` style, which drops the stroke under an author rule); a faux
  bold's emboldening is not in the stroked outline; an inline element's
  gradient background (inline backgrounds are colours only); the ellipsis
  "…" (`paint_ellipsis`) is drawn without the effects.
- **Outlines are read once.** `text_outline::append_glyph_outlines` keeps
  each glyph's outline per thread (font blob and index, size, skew,
  variation coordinates, glyph; up to 4096, then it starts again), shared by
  the mask pass, the stroke pass and every frame, and translates it to each
  glyph's origin: a HUD whose numerals change every frame reads each digit
  once (the `hud_numerals_24` benches).

Pins: `crates/rinch-dom/tests/it/text_clip_stroke_2719_tests.rs` (the page
against Chrome 157 at 1x and 2x, region by region, through a blurred
difference; computed values and the cascade; layout and hit testing equal to
the plain text's; damage of a recoloured stroke past its box, the element's
and an inline member's; the line cull keeping a line whose stroke reaches the
damage), `crates/rinch/tests/it/gpu_text_clip_stroke_2719.rs` (the same page on
Vello), `crates/rinch-web/tests/it/document/text_clip_stroke_2719.rs` (the declarations
reach the browser), and the benches `full_paint::hud_numerals_24` and
`vello_paint::hud_numerals_24`.

### `vello_clip_tiles`: what a frame asks Vello for

`VelloPainter::clip_tiles` estimates the tiles a frame's clips and layers cost;
the shell adds it to `Counter::VelloClipTiles`. The guide has the meaning and the
limits (`docs/src/guide/performance.md`, *Vello's tiles*); this is the mechanism.

- **The arithmetic** is `vello_painter::tile_cost(bounds, target)`, a pure
  function: `tile_alloc.wgsl`'s rounding (floor the near edges, ceil the far
  ones, 16px, empty is 0) applied to the box cut by the target. Vello's
  `draw_bboxes` are also cut by the enclosing clips' bounds (`clip_leaf.wgsl`);
  the estimate is not, by definition, so a nested clip reads high.
- **The window's scene** is counted in `VelloPainter::opened`, the one place
  every clip and layer that reaches it passes through, split path included. An
  elided clip never gets there.
- **The split path** adds the rest in `Slicing::kept_tiles`, read by
  `take_slices`: the inverse clip per open, the mask scenes, and each above
  scene, whose mirrored and replayed pushes are tallied per scene and dropped
  when the scene has no draw (`finish` drops it, so it is never rendered). A
  slice's target is R's far corner (`Slice::tile_target`), not the scratch
  texture `render_slice` rounds it up to.
- **The target** comes from the shell, `set_tile_target`, after `reset` and
  `begin_slicing`. `paint_frame_scene` sets the damage's far corner on a partial
  frame, because that is the target `GpuFrame::Partial` renders to; S4's
  `below_kept` shrinks that target after the paint, so such a frame reads high.
  With none set, nothing is cut: a drag snapshot, whose count `append_scene` adds.
- **Reporting.** `reset` zeroes it, so of a frame's several paints (taint, the
  memory cap, a damage grown over a region) the last, the rendered one, is what
  `gpu_frame_kind` and `repaint_scene` add. `build_gpu_frame_split` adds
  nothing when it painted nothing: the painter still holds the previous scene.

The fixtures in `crates/rinch-dom/tests/it/clip_damage_and_culling/window_tiles_tests.rs` were each checked
by removing the fix they pin. Two traps found doing that: `opacity_layer_shape`
proves a hidden dimmed box empty, so the `display: none` guard moves no tile
unless the box holds something that defeats the proof (a fixed descendant); and
paint opens no clip around content that fits it, so a clip fixture needs an
entry crossing the clip's edge, or the elision has nothing to elide.

### Split GPU surfaces in the Vello painter (#1865)

Design record: `docs/design/split-layer-gpu-surfaces.md`, *Painter split*.
`paint_surface_frame` offers each GPU frame to `Painter::split_surface`
before drawing it; the default refuses (`Refusal::Unsupported`) and the frame
is drawn in the scene as before. `VelloPainter` takes it only on a frame
opened with `begin_slicing(window)` (after `reset`, which closes it), and the
surfaces it took come back from `take_slices()` as `paint::slicing::SurfaceSlice`:
region R; `above_in` and `above_out` (scenes in window coordinates, rendered where the window draws them and R kept, or `None`);
`own` and `ancestors` coverage (each a whole-pixel rect or a mask scene); the
in-scene image transform; `tainted`.

- **Refusals**, the frame then drawn in-scene: a group effect open around it
  (a layer with opacity below 1 or a non-normal blend, or any isolated
  layer: masks, text-shadow groups), a transform that rotates or skews, or a
  region overlapping an earlier split surface's, or a surface the runtime
  named with `refuse_split(ids)` after `begin_slicing` (`Refusal::MemoryCap`,
  its memory cap, D6). R is the content box snapped out to whole pixels, a
  pixel further left only when that left edge (or the fitted frame's, in R's
  first column) is fractional; routing bounds grow the same way. Two surfaces
  touching at whole pixels both split.
- **Per-region repainting (S4)**: `compute_damage_attributed` names the
  node whose paint draws each change (`NodeDamage`); paint reports watched
  nodes' starts (`set_paint_order_watch`, `Painter::note_node_start`,
  forwarded by `ClipTrackingPainter`) as counts of surfaces split so far
  (`VelloPainter::node_starts`). A frame whose every change in a kept region
  started after its surface skips below over that region
  (`split_below_kept`). A change to a box that is no stacking context with a
  negatively z-indexed descendant hoisted out of it is never placed: that
  descendant paints before the box starts (`hoists_negative_z`, bounded at
  256 nodes, `split_hoist_walk_nodes`; #1929 is the older damage bug next to
  it). Design record: *Damage per slice → As built (S4)*.
- **No surface costs one bool per draw**: `route!` (a macro, not a generic)
  tests `VelloPainter::routing`, set when a surface splits, and otherwise is
  the draw itself; no closure or bounds are built.
- **Routing** (`paint/slicing/`): every draw after the split goes by its
  device bounds. Disjoint from every R: the window's scene, unclipped. Inside
  one R: that surface's above scene only. Across an edge, or bounds unknown
  (`append`): every above scene it meets, and the window's scene inside the
  inverse clip (the window with every R cut out, holes wound backwards,
  **non-zero**; even-odd nested in a clip drops coverage on lavapipe). The
  inverse clip is opened only around such draws and closed before any push or
  pop, so it never wraps a layer boundary.
- **Two above scenes.** `above_in` takes what is painted while every entry
  open at the split is still open, **without** those entries: the compositor
  applies the ancestors' coverage once, to the surface and `above_in`
  together, as the scene does (applying it to each separately conflated on a
  rounded card's ring, #1887 review). `above_out` starts when the first of
  them closes, with those still open replayed; a draw over R while one of
  those is not a whole-pixel rect clip taints the slice. Pushes and pops
  after the split go to whichever is current. Without `begin_slicing` nothing is mirrored
  and no shape is copied; a sliced frame with nothing split encodes the
  window's scene byte for byte as an unsliced one
  (`tests/it/clip_damage_and_culling/split_surface_painter_1865_tests.rs`).
- **Taint** (D5a): a non-normal blend layer (grayscale's saturation overlay)
  over an R, not inside an isolated layer opened after the split, marks the
  slice: the runtime must paint the frame again with it in-scene.
- Not routed yet: content the runtime appends to `scene_mut()` after
  `paint_document` (drag ghost, inspect highlight, tooltip) — PR 3.

### Native range inputs (#3774)

`paint/range_control.rs` draws a range's track in place of the box's own
background and border, and its thumb as content, in both painters. As in
Chrome, an author `background` (colour and images), `border` and
`border-image` are not drawn under `appearance: auto` (the border still takes
its space); `box-shadow` and `outline` are, with the author's
`border-radius`, in the order shadow, track, inset shadow, thumb, outline.
Sizes and colours are
Chrome 159's, measured: an 8px track on the border box, inset 1px sideways; a
15px circle centred where `form_control::range_track` puts the 16px thumb; no
`:hover` change; a pressed accent is 0.11 HSL lightness lighter (darker in a
dark scheme); an accent under 3:1 contrast on its scheme's track takes the
other scheme's track.

- `ComputedStyle::control` carries what it reads: `appearance` (the UA sheet
  sets `auto` on a range), `accent-color` (no Stylo longhand in the servo
  build, so `webkit_box::rewrite` carries it as `--rinch-accent-color`) and
  `color-scheme`, resolved at paint against `NodeTree::prefers_dark`.
- A value write damages the input as any attribute write does. `:active` has
  no style rule to notice it, so `update_active` marks a native range
  paint-dirty itself.
- The thumb is centred in the content box, so a small box or uneven padding
  puts it past the border box. `Parts::at` places track and thumb, for paint
  and for `range_outsets`, the reach at any value: added to the node's ink
  (`grow_by_thumb`: the paint cull, the damage, the painted record) and to its
  layer bounds (opacity groups, clip elision, a moved subtree). It reads the
  layout's insets, so `ink_outsets_in`, which has no layout, leaves it out.
- The press agrees (#3990): `range_thumb_hit` answers for the thumb past the
  box in the hit test's `own_hit`, and `range_thumb_reach` grows its flow
  extent. An axis the range clips (`overflow`) clips the thumb, and both
  reaches stop there.
- A range of zero width or height still draws its thumb (#3990), so it takes
  the path of a box with an area in paint, the paint cull, the layer bounds
  and the damage, not the zero-box one.
- An outer `box-shadow` is knocked out 1px inside a native range's border box,
  as Chrome 159 does.
- `accent-color`'s `light-dark()` is chosen by `webkit_box::light_dark_branch`
  (Stylo computes none inside a custom property), one colour per scheme, and
  `currentcolor` on an uncoloured range is Chrome's `#9d968e` (`#c5c5c5`
  disabled), which the UA sheet gives its `color`.
- Not as in Chrome: `appearance: none` draws no thumb (Chrome keeps its
  `::-webkit-slider-thumb`), and a percentage `padding-top` on a `display:
  block` range is left out of the layout's padding (the Taffy fork's block
  layout resolves it against the height), so the thumb sits too high.

### Stack depth of layout, paint and hit testing (#3177, #3554)

Layout and paint recurse once per level of the tree, so the stack a tree
needs is its depth times what each level holds while the levels below it are
laid out or drawn. A function on either path keeps only what is live across
its call into the level below; the rest of a level's work is in helpers that
return before that call. In a debug build every local gets its own slot, so a
long function on the path costs its every local once per level; a debug build
never inlines, so a separate function is all it takes there. A release build
does inline, and which helpers it may is chosen by measuring (#3566): Taffy's
block in-flow and float hand-off helpers and flex's base size, cross size,
intrinsic contribution and absolute-child helpers run once per child and are
`#[inline]`, since a call per child cost the relayout benchmarks 3.6–6.4% more
instructions, and inlined they did not grow the spine's release frame (the
other per-child helpers stay out of line until measured); one with large locals that a release build would fold into a
spine is `#[inline(never)]` (Taffy's block content-based width: `compute_inner`
held 1,088 bytes a level with it inlined, 560 without). The fork writes the
rule down in `compute/mod.rs`.

- **Layout:** Taffy's algorithms (the fork's item 38, `docs/internals/dependencies.md`)
  and rinch's glue, `LayoutView::compute_child` → `compute_uncached`, whose
  leaf measure is `measure_leaf`, out of line.
- **Paint:** `paint_children_with_stacking` (`paint/children.rs`: the
  stacking and flow lists are helpers of their own) → `paint_node` (its
  masked branch is `node_paint::paint_masked`) → `paint_node_unmasked`
  (`paint/node_paint/`: a spine, with the zero-area branch, the dirty-region
  cull and every arm out of line) → `element::paint_element`, which only
  calls `open_element` (everything the box draws before its children),
  `paint_own_text`, the children and `close_element`.

Bytes per level (x86-64, a chain of nested boxes with a line of text at the
bottom, peak stack at depth 300 less depth 100, over 200). "Before" is the code
before #3177, "#3177" its split, "#3566" the release inlining on top, and "#3595"
the fork's `flexbox.rs` split with the flex final layout's helpers inlined (fork
PR #37). Its "develop before" column is the same probe on the develop it started
from (flex measured 1,200 there; the #3566 column's 1,119 was measured on
#3566's own branch, and nothing here says which change between them moved it). The split
on its own made `position: absolute` 2,480 and `float: left` 2,527, until block's
in-flow final layout was kept out of line (`dependencies.md` "Taffy Fork" item 40).
"develop `d918a90d`" is the same probe on the develop the second fork change was
measured on. "#3595 grid, floats, #3623" is that change: grid's and float layout's long
files split, which moves no frame, and the absolutely positioned children's layout kept
out of the flex and block spines (fork PRs #38 and #39, items 41 and 42).

Release flex measured 1,087 on #3603's branch but 1,775 to 1,919 on several develop
commits around it, with the same fork (#3623). The cause is in the disassembly. Flexbox's
`perform_absolute_layout_on_absolute_children` has one caller and had no inline attribute,
so whether the optimizer inlined it into `compute_flexbox_layout` depended on unrelated
code in the binary. When it did, the spine's frame went from 328 to 1,032 bytes on every
flex level, absolutely positioned child or not. Item 42 makes it, and the other helpers the
spines call that lay children out, `#[inline(never)]`, so flex holds at about 1,100. Plain paint's 1,232 → 1,168 is a real change, from the paint module split
(#3601). Debug is unchanged by the second fork change:

| | debug before | debug #3177, #3566 and #3595 | release before | release #3177 | release #3566 | release develop before #3595 | release #3595 | release develop `d918a90d` | release #3595 grid, floats, #3623 |
|---|---|---|---|---|---|---|---|---|---|
| layout, `display: flex` | 13,104 | 3,984 | 3,264 | 1,328 | 1,119 | 1,200 | 1,087 | 1,775 | 1,103 |
| layout, `display: block` | 19,280 | 4,896 | 3,759 | 2,224 | 1,936 | 1,935 | 1,936 | 1,935 | 1,920 |
| layout, `display: grid` | 29,696 | 6,192 | 3,199 | 2,208 | 1,760 | 1,739 | 1,765 | 1,807 | 1,807 |
| layout, `float: left` | | 4,160 | | 2,608 | 2,320 | 2,320 | 2,320 | 2,304 | 2,320 |
| layout, `position: absolute` | | 4,464 | | 2,128 | 1,584 | 1,584 | 1,584 | 1,568 | 1,584 |
| paint, plain boxes | 12,560 | 2,960 | 2,416 | 1,232 | 1,232 | 1,232 | 1,232 | 1,168 | 1,168 |
| paint, stacking contexts | | 4,992 | | 1,840 | 1,824 | 1,856 | 1,840 | 1,824 | 1,824 |

The probe that measures them is `probe_stack_per_level` in
`rinch-dom/tests/it/deep_nesting_stack_3177_tests.rs` (ignored; run it with
`--ignored --nocapture`, once without and once with `--release`). It fills a
large thread's unused stack with a pattern and finds the deepest byte the
layout or paint overwrote. The release numbers #3177 first gave here (layout
976, 1,600 and 1,775, stacking-context paint 1,856) were measured another way;
the probe, and gdb at the leaf's measure, both give the numbers in the table
for that code.

So a debug build fits about 320 levels of grid, 400 of block and 500 of flex
in a 2 MiB thread, and a release build more than 1,000 of each (900 of
floats); Chrome's HTML
parser stops nesting at 512. 140 nested flex boxes needed just over 2 MiB
before. `rinch-dom/tests/it/deep_nesting_stack_3177_tests.rs` lays out and
paints 256 levels of each kind on a 2 MiB thread (it overflows on the code
before). To measure a function's frame, break in gdb at the deepest call (the
leaf's measure, `paint_text_leaf`) and subtract consecutive frames' `rsp`.
The other tree walks outside layout, paint and hit testing (below) are not
measured.

**Paint's other ways down (#3554).** Two branches of paint go down to the
children by another way than the drawing path, and held their own frames on
every level that takes them. A box outside the damage whose children may
reach back in is drawn by `node_paint::skips_outside_dirty`, which now holds
only the children's call (the decision is `outside_dirty`, the clip
`push_children_clip`). A real box collapsed to zero
(`node_paint::degenerate::paint_zero_box`) opens its group and clip in
`open_zero_box` and draws its own text in `paint_zero_box_text`. The probe
measures both (a chain of `height: 0` boxes, and a block chain painted with
only a strip below it damaged); 256 levels of each run on a 2 MiB thread.
The damage probe measures from 200 levels up: the cull answers for the top
128 levels of a chain without visiting them (`zero_box::PAINTS_NOTHING_BUDGET`).

| bytes per level | debug before | debug #3554 | release before | release #3554 |
|---|---|---|---|---|
| paint, `height: 0` | 3,616 | 3,376 | 1,536 | 1,248 |
| paint, outside the damage | 3,328 | 2,640 | 1,424 | 928 |

A `display: contents` chain (1,424 debug, 640 release) did not move: it was
already below a plain box.

#### Hit testing (#3554)

The hit test recurses once per level too: `hit_testing::walk::hit_test_node`
(`crates/rinch/src/app/hit_testing/walk/`) and, inside a phased run (#2276),
`PhasedRun::member`; the hit cache's `extent::flow_extent` recurses on its
own when it is cold. `hit_test_node` is a spine: `enter` (everything decided
before the children: the box's own bars, the stacking-context miss, the clip
axes) and `own_hit` (the box itself, after its children missed) are out of
line, and the children are walked by `walk/sequence.rs` (a stacking root's
paint-order sequence) or `walk/flow.rs` (plain flow children). The helpers
that run once per child (`may_hit`, `SequenceWalk::step`, `entry_clip`,
`extent::child_place`, `own_extent`) are `#[inline]`: out of line they cost
`pointer_move_warm` 24% more instructions and `pointer_move_cold` 6%.

The probe is `probe_hit_test_stack_per_level` in
`crates/rinch/src/app/hit_test_deep_nesting_3554_tests.rs`; the same file
hit-tests 256 levels of each kind on a 2 MiB thread. Bytes per level, a
pointer over the innermost box ("cold" is the first hit test after layout,
"warm" the next; "bars" the scrollbar search):

| bytes per level | debug before | debug #3554 | release before | release #3554 |
|---|---|---|---|---|
| warm, plain boxes (block, flex, clipping flex) | 2,624 | 736 | 464 | 192 |
| warm, stacking contexts | 2,624 | 912 | 464 | 352 |
| warm, blocks in a phased run | 2,624 | 448 | 464 | 144 |
| cold, plain boxes | 2,624 | 1,296 | 464 | 448 |
| bars, plain boxes | 2,624 | 1,296 | 688 | 640 |
| cold, stacking contexts | 2,624 | 912 | 464 | 352 |
| bars, stacking contexts | 2,624 | 928 | 688 | 496 |

The cold hit test and the scrollbar search used to be bounded by rinch-dom's
`stacking::Collector`, which builds a stacking root's paint-order sequence by
recursing through its flow descendants: 1,296 bytes a level in debug
(`descend` 888 + `collect_hoisted` 392), 448 in release.

**The collector's spine (#3614).** `stacking/collector.rs` recurses through
one function, `collect_hoisted`, which holds the loop over a level's
children, the offset they are placed at, the `Level` that `enter` returns
for `leave` to restore, and the next level's children: 320 bytes a level in
debug, 144 in release (its frame, read from the disassembly). The rest is in
helpers: `visit` (skip a child, hoist it, or pass through it) and `enter`
(fold a box's offset, scroll and clip into the walk's state) run per child
and are `#[inline]` (`visit` out of line cost `pointer_move_cold` 7% more
instructions); their rare or bulky parts are `#[inline(never)]`, so they stay
out of the spine's release frame: `hoist` (a child that is an entry of the
sequence), `push_clip` (the clip's rect and radii, 104 bytes) and
`open_bar_owner`. `stacking.rs` (1,311 lines) was split for it: `mod.rs`
(the module docs, the types, the public entry points), `collector.rs` (the
walk) and `clip_groups.rs` (`grouped_by_clip` and its tests).

The hit walk's own frames now bound the cold probe too. Bytes per level,
the same probe as above:

| bytes per level | debug #3554 | debug #3614 | release #3554 | release #3614 |
|---|---|---|---|---|
| cold, plain boxes (block, flex) | 1,296 | 736 | 448 | 304 |
| cold, clipping flex | 1,296 | 736 | 448 | 272 |
| cold, blocks in a phased run | 1,296 | 672 | 448 | 224 |
| cold, `display: contents` | 1,296 | 416 | 448 | 304 |
| bars, plain boxes | 1,296 | 928 | 640 | 496 |
| bars, clipping flex | 1,296 | 736 | 640 | 272 |
| bars, `display: contents` | 1,424 | 1,424 | 640 | 496 |
| cold and bars, stacking contexts | 912 / 928 | 912 / 928 | 304 / 512 | 304 / 496 |

(The release "#3554" column is develop as #3614 started from, measured
again: warm plain boxes read 272 there, not the 192 above.) What bounds the
cold `display: contents` row now is not the collector: its spine is 320
bytes in debug. A `display: contents` chain is the one shape whose layout
and warm walk do not recurse per level, so
`a_deep_contents_chain_is_hit_tested_cold_in_2_mib_of_stack` (in the same
file as the 256-level tests) hit-tests 2,500 levels cold with 2 MiB of
stack left; it overflowed before. It lays the chain out on a larger thread
first: layout reads its results back down the element tree
(`read_layout_results`), about 1,200 bytes a level in debug, which is the
next bound on such a chain.

**Every shape, and the raw input map (develop, 2026-12-30).** The probe also
measures transforms, scrollers, inline-blocks and inline boxes, and
`hit_testing::surface_map` (#3893), the same walk run forwards for raw
input, which recurses through its own `visit` → `sequence`/`flow`:

| bytes per level, debug / release | hit test, cold | hit test, warm | scrollbar search | surface map |
|---|---|---|---|---|
| plain blocks, flex | 736 / 288 | 736 / 208 | 928 / 496 | 1,792 / 624 |
| scrollers, clipping flex | 736 / 208 | 736 / 208 | 736 / 192 | 1,792 / 624 |
| stacking contexts | 912 / 368 | 912 / 368 | 928 / 496 | 3,296 / 1,328 |
| transforms | 912 / 368 | 912 / 368 | 912 / 368 | 3,296 / 1,328 |
| blocks in a phased run | 672 / 224 | 448 / 144 | 927 / 495 | 1,792 / 624 |
| inline-blocks | 736 / 288 | 736 / 208 | 928 / 496 | 1,792 / 624 |
| inline boxes | 416 / 288 | no recursion | 928 / 496 | 1,792 / 624 |
| `display: contents` | 415 / 287 | no recursion | 1,488 / 496 | 1,792 / 624 |

The surface map is the deepest of them and still below paint on the same
trees (2,960 / 1,232 for plain boxes, 5,024 / 1,904 for stacking contexts, the
same day), so it was left as it is: 256 stacking contexts take about 850 KB
of a 2 MiB thread in debug, and the 256-level tests run it too.

### Where the paint walk's code lives (#3555)

`crates/rinch-dom/src/paint/mod.rs` declares the modules, re-exports the
public API (callers still write `rinch_dom::paint::compute_dirty_region` and
the like), holds the per-paint thread-local registries and `paint_node`. The
rest is one file per responsibility:

| file | what |
|---|---|
| `dirty_region.rs` | `compute_dirty_region`, `compute_damage` and its variants, `NodeDamage`, `previous_painted_rect` |
| `damage_walk.rs` | `compute_damage_impl`, the walk those entry points share |
| `damage_reach.rs` | the subtree questions the walk asks (moved geometry, a paint-order change, escaping absolute boxes, negative-z hoisting) and `clip_chain_bounds` |
| `ink_outsets.rs` | how far a node's ink reaches past its box (`own_ink_outsets`, `ink_outsets_in`) |
| `clip_tracking.rs` | `ClipTrackingPainter`, the open-layer stack, `GroupLayer`, the clip and text-line cull rects |
| `escaping_boxes.rs` | fixed and absolute boxes that escape clips: `FixedFloor`, `LiftedClips` |
| `paint_cull.rs` | the render target and dirty region a paint culls against (`set_dirty_region`, `can_show`) |
| `surface_frames.rs` | `RenderSurface` frames and host textures, and the per-paint registries that hand them in |
| `viewport_frames.rs` | `data-viewport` holes, base-layer splits, the inline frame, the debug warnings, and the per-paint viewport registries |
| `box_position.rs` | absolute position, the current and painted `Frame`, `painted_border_box` and its point maps (tests in `box_position/tests.rs`) |
| `ifc_placement.rs` | an IFC root's content-box offset, which boxes their IFC draws |
| `transform_compose.rs` | `compose_node_transform` |
| `sequence_scopes.rs`, `sequence_entry.rs` | a stacking sequence's deferred bars and snapshot scope; painting one entry of it |
| `held_highlights.rs` | highlight boxes held for their owner (#2666) |
| `zero_box.rs` | whether a `0x0` box or a culled subtree can be skipped (`paints_nothing_within`) |

`children.rs` and `node_paint/` hold the recursion itself (see "Stack depth of
layout and paint" above).
