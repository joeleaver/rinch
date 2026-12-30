# Game engine integration (RenderSurface, embed)

Read this page when your task touches: RenderSurface, GPU device sharing, the embed API, RinchContext.

Showing a surface while the interface is busy or stuck (#3894): "The presenter thread" below. Its input meanwhile (#3893): "Raw input" below, with the interface on a thread of its own (`app-and-windows.md`, "The interface thread"). Drawing it on a thread rinch runs, on the web too: "Surface workers" below. Design: `docs/design/interface-threads.md`.

Moved verbatim from `CLAUDE.md` on 2026-10-22 (the index there points here). New mechanism notes for this area go on this page, not in `CLAUDE.md`. A code comment that cites a `CLAUDE.md` section by name means a section now on one of these pages: `grep -rn '<name>' docs/internals/`.

## Game Engine Integration

Two complementary patterns for integrating with game engines and custom renderers:

### RenderSurface (Recommended)

Rinch owns the window. Your renderer submits frames into a `RenderSurface` component. Rinch handles layout, compositing, and event routing.

**Key types** (all re-exported in prelude):

| Type | Purpose |
|------|---------|
| `RenderSurfaceHandle` | Main handle — `writer()`, `gpu_registrar()`, `set_event_handler()`, `set_key_handler()`, `set_pointer_events()`, `set_render_callback()`, `set_continuous()`, `request_frame()`, `layout_rect()` |
| `RenderSurface` | Component — `RenderSurface { surface: Some(handle) }` |
| `SurfaceWriter` | Thread-safe CPU pixel submission (`Send + Sync + Clone`) |
| `GpuTextureRegistrar` | Thread-safe GPU texture hand-over (`Send + Sync + Clone`): `publish`/`take_free`/`on_free`/`is_visible`, or `set_texture_source` |
| `SurfaceEvent` | Input events dispatched to surface handler (with `set_pointer_events(true)`: `PointerDown/Move/Up/Cancel` carrying a `SurfacePointer { id, kind, pressure, primary }`, and `Pinch`, instead of `MouseDown/Move/Up`) |
| `create_render_surface()` | Factory function |

**Usage:**
```rust
let surface = create_render_surface();
surface.set_event_handler(|event| { /* handle mouse/keyboard */ });

let writer = surface.writer();
std::thread::spawn(move || {
    writer.submit_frame(&pixels, w, h); // CPU pixels
});

// Or for GPU textures:
let registrar = surface.gpu_registrar();
registrar.set_texture_source(wgpu_texture, wgpu_view, w, h);
registrar.notify_frame_ready();

rsx! { RenderSurface { surface: Some(surface), style: "flex: 1;" } }
```

**Published textures and free answers** (#3894, stage P2 of `docs/design/interface-threads.md`;
desktop GPU renderer only). Each surface has a `TextureSlot` (`render_surface/texture_slots.rs`),
shared by its handle's clones (`Rc<SlotOwner>`, whose drop closes it) and its registrars. It keeps
the newest texture through a hide, an unmount or a new window. A reader takes a *hold*
(`TextureSlot::hold`: a `TextureSource` with an `Arc<TextureHold>`) and drops it after the
submission that reads the texture; the slot's own entry is one too, so a published texture is
free at the drop of the last `TextureHold`, and one queue's order makes waiting for the GPU
needless. The readers:
- the window's composite: `paint_gpu_at` gives the frame's holds to `WgpuRenderer::hold_textures`,
  beside the layers and split base views that read them; `WgpuRenderer::present` drops them once
  the presenter says it has presented the frame, so after the `on_frame_composited` handlers. A held or unacquired present keeps them, the next paint replaces them, and
  `detach_surface` and a paint with no surface drop them. A new composite path must do the same.
- `readback_on` (inline `RenderSurface`s), until its copy is submitted, not through the map wait.

*Not visible* (unmounted, no window has painted it, or its window has no redraw callback, which a
hide clears): replaced textures queue in `waiting`, and a timer on the surface's own interface
thread frees one a second; `note_window_surfaces` frees the rest at the first paint that shows
it. A minimised or occluded window counts as visible, unless a presenter thread shows it (below). *A lost device:*
`forget_gpu_device` walks every slot (`SLOTS`), mounted or not, after the generation has moved,
and `publish` checks the generation under the slot's lock, so no old texture stays behind.
`on_free` runs with no lock held and not from inside itself (`CALLING`). Never drop a hold with a
slot's lock, the registry or `REDRAW_CALLBACKS`/`SURFACE_WINDOWS` borrowed: the drop calls the app
(so `with_live` skips a lost published texture and leaves it to `drop_lost`). *Closed* (the last
handle is gone): the slot drops the callback once what it had is free, and drops what is published
later instead of handing it back, or a producer's loop would never end.
Pins: `render_surface/free_answers_3894_tests.rs` (wgpu's no-op backend) and
`shell/rinch_runtime/paint/free_answers_3894_tests.rs` (`gpu_`, lavapipe).

**The presenter thread** (#3894, stages P3 and P4 of `docs/design/interface-threads.md`; off by default,
`App::presenter_thread`, a process-wide choice in `shell/presenter_choice.rs`). With it a window's
`WindowPresenter`, and so its `wgpu::Surface`, moves to a thread (`shell/presenter/thread.rs`):
- **To the thread:** `Mailbox`, one place per message, the newest wins. Never call wgpu or the app,
  or drop a frame or texture, under its lock. **Back:** `Reports` (taken serial, lost, copies,
  ended, a panic's payload) and a wake; `RinchRuntime::settle_presenters` (`rinch_runtime/presenting.rs`)
  reads them each turn of the event loop. The next paint waits until the last frame is taken
  (`defers_paint`).
- **A frame** (`UiFrame`) has the interface in a texture of the `UiRing`: three, each written only
  while no frame has it, and only where it lacks something. `Painted` must name every pixel a
  paint wrote.
- **Textures:** the frame carries a `Placement` per surface, not a texture. Each present takes the
  newest from the slot, holds it through its submission, and stretches one of another size
  (`split_frame/snapshot.rs::fitted`). `redraw.rs::present_texture` wakes the thread from `publish`.
  A slot that is closed keeps its newest texture while something places it. A registrar's
  `RenderSurface` texture is composited like this too when `draws_as_image` accepts it.
- **CPU frames** (`SurfaceWriter`; video, `GameViewport`, `RenderSurface`) are placed too. A
  `SurfacePlace` names its source, `PlaceSource::Texture` or `Pixels` (`render_surface/placed_pixels.rs`),
  fixed at paint: a frame of the other `FrameKind`, or of another size, asks for a paint. The thread
  clones the buffer's `Arc` under its lock and uploads outside it, only for a new `serial`, into one
  texture per surface (`shell/presenter/uploads.rs`). The interface uploads none of them. A
  `RenderSurface`'s CPU frame is offered to `split_surface` in such a window only
  (`rinch_dom::paint::set_surface_split_ids`), and then a new one of the same size is no damage. In the
  layered fallback the frame's `CompositeLayer` has no pixels (`PlacedAt::PixelLayer`). The buffer to
  read is settled where the paint collects the frame (`WgpuRenderer::place_pixels`), so a surface that
  gets a texture during the paint goes on with its CPU frames until the next one. A frame larger than
  the device's largest texture is not placed: its layer has nothing, and the presenter skips it. While a
  surface is placed by its pixels, `submit_frame` copies outside the lock into a spare buffer; the
  last `PlacedPixels` drops the spare. A surface drawn in the scene (refused) still takes a paint
  for each frame, as does a texture that is read back.
- **A frame that comes during a paint** (CPU or texture), after the paint looked at its surface: the
  mailbox still has the places of the frame before, so it notes the news (`Places::news`), and
  `Mailbox::put_frame` answers the surfaces whose news the new places do not suit (another size or
  kind, or no longer placed). `hand_to_thread` asks for a paint for those, so a producer that
  submits once and stops ends with the exact picture.
- **A `RenderSurface` with a GPU render callback** is never placed by its pixels, though its buffer
  keeps the last CPU frame (nor is a viewport that has one, but as a layer, which shows the buffer in
  line too). That frame marks the surface as damage at each paint, which is also what splits it
  again: a slice made for CPU frames (straight alpha) does not suit the callback's premultiplied image.
- **Pace** (`RenderSurfaceHandle::set_pace`; `shell/presenter/pacing.rs`). The setting is a number in
  `SurfaceShared` (`render_surface/shared.rs`), 0 for off, which each `SurfacePlace` carries: the
  placed surface with the highest one is `Mailbox::pacer()`, so a change needs no paint, only the wake
  `pace_changed`. The inbox lists the ids with news. For 100 ms (`PACE_WAIT`) after the pacer's last
  news nothing is presented and the interface's frame is not taken (`held_until`), so the interface
  is paced too and the thread sleeps with a timer; the pacer's next news ends that and everything goes
  out. That news is remembered until a present succeeds (`Pacing::fresh`): the compositor may have
  asked for no frame yet. The first frame, a window that can be seen again, a lost device, a capture
  and a stop wait for nothing. A held present holds no texture, so no producer waits longer for a
  free one. Not the same list as `Places::news`, which only a new interface frame clears.
- **Status** (`SurfaceStatus`, `render_surface/status.rs`). The answer is put together when asked, from
  what the paint left and what changed since: mounted (`SurfaceShared`), the window that shows it and
  its redraw callback (`redraw.rs`), then `Mailbox::status`: not visible, the presenter `done` (device
  lost, ended), the newest frame's `in_scene` reasons, its places. The reasons are gathered in
  `paint_gpu_at` (`needs_paint`, then `RinchApp::split_refusal`), and `place_surfaces` drops those of
  the surfaces it places, but not a render callback's. The painter records what it leaves in the
  scene (`VelloPainter::refused_splits`); `RefusedSurfaces` (`app/split_seen.rs`) keeps that over
  partial frames, until damage covers the surface's ink. A window whose paints split nothing (the
  layered fallback) still offers its surfaces to the painter, for the refusal: that is how one in view
  is told from one that is not. `Presented` is only said of a placed one with `SurfacePlace::seen`: a
  `GameViewport` out of view that gives textures, or is a layer, keeps its place, so that its frames
  ask for no paint, but is `Hidden` and sets no pace.
- **Not seen** (`WindowEvent::Occluded`, minimised): nothing is presented or taken, `is_visible()` is
  false, and the thread itself frees one waiting texture of each surface a second.
- **Closing** (`rinch_runtime/closing.rs`): hide and close send `Stop` and keep the OS window in a list
  until the thread has ended, since the surface must go first. After 2 s it is leaked, with an error.
  Until then the composited frames of a window shown again wait behind the old one's, three at most.
  Only the end of the process waits (2 s at most). After a device loss the new surface waits for the old
  thread; `set_current_window_layer` makes the layer window after it, in line.
- **The wait on Wayland** is for a frame callback or for mail, and only the callback wakes it for a
  frame left in the mailbox. The event loop reads the connection too, so the callback can come
  between the presenter's look at it and its wait: `WindowTarget::wait` then returns at once. Without
  that the window kept its old picture until some other message (`callback_race_tests.rs`).
- **Popups** (P4) have one each. An xdg popup must be destroyed before its parent, topmost first, and
  before a new grab, so `Closing` knows whose popup each window is: one goes when its own thread has
  ended and every popup above it has gone, an in-line window too. A new popup waits
  (`popups::waits_for_old_popups`) for all closed ones, not only its parent's: a grab is the seat's.
  A popup whose thread is stuck past the limit is not leaked while the app runs, since a leaked one
  stays the topmost for good: it is kept (`OldPopups::Stuck`), new ones are refused with
  `Dismissal::Failed`, and all is well again if the thread ends. After a device loss such a popup
  closes instead of being made again. winit commits a popup's surface only when it makes it, so the
  thread may own every later commit. An overlay that is no layer window is a toplevel here.
- **Screenshots** are the presenter's (`Mailbox::capture`, 2 s, then an error): the newest interface
  frame with the surfaces' newest, taken also while the window is minimised or a pacer is waited for.
- **`on_frame_composited_on_presenter`** (`composited_frame/on_presenter.rs`): the interface thread's
  `SentHandlers` list is shared with its main window's presenter, which runs it in `compose_into`,
  after the submit and before the present. Under the list's lock the entries are only cloned; each
  handler has a lock of its own, which also keeps two presenters (a window hidden and shown) apart,
  and a `removed` flag for one cancelled in between. In line `hand_over_frame` merges both kinds by
  their registration number; a copy goes to the interface's kind only.
- **A panic** on the thread is resumed on the interface thread.
- **Wayland:** the thread asks for its own frame callback on its own queue (`shell/presenter/wayland.rs`)
  where `frame_pacing` says to pace, and only it commits the surface: the interface passes
  `commit: false` for input regions, once the region's frame is taken, and sends `Commit`.
- **Submits and configures** go through `gpu_submit`, like everything else.

- **GPU time of a paint** (`paint_gpu_time.rs`; also without a presenter thread). Vello submits by
  itself, so no pass of it can carry rinch's timestamps: each render is put between two submissions of
  an empty pass with one. Work submitted before the first is done when it is written; work another
  thread submits before the second would count, so `gate.rs`'s `Watch` says whether another thread
  held or took a guard, and that paint is dropped. A paint has two spans at most, the split slices and
  the picture, as uploads come between them. Four paints' answers may be out; one more is not
  measured. The answer belongs to a `DeviceLife`, so a lost device's is never given.

Pins: `composited_frame/on_presenter_tests.rs`, `paint_gpu_time/tests.rs`,
`rinch_runtime/{closing_tests,popups_presented_3894_tests}.rs`,
`shell/presenter/{thread,pacing,ring,stuck,cpu_frame,callback_race}_tests.rs` (a target the test leads step by step),
`shell/rinch_runtime/{presenting,closing}_tests.rs` and
`rinch_runtime/paint/surface_status_3894_tests.rs` (a fake OS window, wgpu's no-op backend), and
`rinch_runtime/paint/{stuck,presenter_picture,cpu_frames}_3894_tests.rs` (`gpu_`, lavapipe). By hand:
`examples/gpu-surface --presenter-thread` with `--stuck` or `--slow`.

**A press on a surface keeps the pointer** (#1502), on desktop and the web: its moves
go to that surface wherever they are, until the release of the button that
started it (a chord's release ends nothing, #1087). Desktop keeps one capture per pointer
(`RinchApp::surface_captures`, so two fingers each hold one) and routes only the
surface's events: DOM hover and the cursor still follow the pointer.

**Every press a surface hears ends exactly once** (#3951), and a surface hears no release
of a press it did not hear. Desktop records each: the capture, and beside it
(`surface_chords`) the presses of other buttons made while the pointer was held, on
whatever surface each was. A release takes the entry of its pointer *and* button and goes
to that surface (`release_surface_press`, which an open text menu does not keep it from);
with no entry it is no surface's, focused or not. A chord outlives its capture (left
down, right down, left up), and left presses after that leave it alone; a press of a
button already held ends the earlier one first (`end_repeated_surface_press`). The web
keeps a `HeldPress` per `pointerId`, since the browser sends one down and one up however
many buttons are pressed; its release names the button that went down. A press whose
release went missing is ended through the missed-release heal (`release_press_gestures` →
`release_surface_captures`): a window blur and a platform `PointerCancel` end every
press (a `PointerCancel` that names its pointer, desktop's for a touch or a pen taken away,
only that pointer's), a left press only the pressing pointer's (another finger's press proves nothing,
and two fingers holding a surface is a pinch), and the OS's confirmed "no mouse button
held" (#381, see `pointer-drag-tooltips.md`) only the mouse's, a chord that outlived its
capture included (#3981). Where the OS cannot be asked (Wayland), a lost release of any
button keeps `pointer_captured` true until the next press of that button, a blur or a cancel:
until then leaving the window clears no hover and a still pointer is not hovered again.
Compositors grab the pointer while a button is held, so this should be rare. At its end
the surface hears one `PointerCancel` or, without
pointer events, a `MouseUp` per button, where that pointer was last (`SurfaceCapture::at`).
A surface whose node leaves the document while it is registered hears the same; an
unregistered one (it unmounted) hears nothing (`prune_surface_captures`). Ctrl+wheel on a surface with
pointer events is a `Pinch`; desktop negates winit's `delta_y` so the direction matches the
browser's `deltaY` (`wheel_zoom_scale` takes the DOM sign). Pointer ids: desktop mouse `1`,
tablet tool `2`, fingers above `1 << 32`; the web passes `pointerId` through; Android and
embed report every pointer as the mouse. Pins: `app/tests/surface_pointer_tests.rs`,
`app/tests/surface_release_3951_tests.rs`,
`shell/rinch_runtime/winit_input/pointer_source_tests.rs`, `rinch-web/tests/it/pointer/render_surface_pointer_events.rs`.

**Pointer lock on a surface** (#2092). `RenderSurfaceHandle::request_pointer_lock`
is the window's lock held by the surface's element (`element`, set by
`RenderSurface::render` — the desktop `<div>`, the web `<canvas>` — and cleared
at its cleanup), with the surface id recorded so `dispatch_pointer_motion` sends
it `SurfaceEvent::PointerMotion` while the lock is granted;
`unregister_render_surface` releases it. An embed host installs a
`PointerLockHost` and forwards `PlatformEvent::PointerMotion`; mechanism and
pins: `app-and-windows.md`, "Pointer lock and raw motion (#2092)".

**Bound elements** (#2219). A surface whose element the app builds (a named
surface's `data-viewport` element, an app canvas) gets one with
`RenderSurfaceHandle::bind_element`. The handle's `element` field is an
`Rc<SurfaceElement>` shared by the clones: `mounted` is the component's element,
and its `Drop` (the last clone gone) forgets the binding and calls
`pointer_lock::surface_dropped` (a `try_with` release, safe in TLS teardown).
Note the registry holds a clone of every registered surface, so a named or
mounted surface's handle "drops" only after `unregister_render_surface`, which
releases anyway. Bindings live in the thread-local `BINDINGS` (surface id,
element, a serial, a `Weak` of the event handler), not in the handle, so a
scoped binding's `on_cleanup` captures only `(id, serial)` and undoes only its
own binding, never a later one. `element()` is the binding, else `mounted`. A scoped re-bind of the same element whose binding is already `owned` returns early, so a handler or effect that binds on every run does not pile cleanups on its owner (a handler or effect runs with its component as owner, so its binding is scoped too).
A binding change ends the surface's lock when `pointer_lock::held_element(id)`
is some other element than the new one (and the other surface's, when the
element is taken from it); `LockOnRebind::Move` calls `pointer_lock::request`
on the new element instead, and releases only if that is refused. A lock's
motion goes through `dispatch_locked_surface_event`: the registry like any
surface event, else the binding's handler, so a handle that was never mounted
still hears it. The element leaving the document is the existing element-lock
path (`pointer_lock::prune` on desktop; the browser on the web). Pins:
`app/tests/surface_bind_element_2219_tests.rs`, `rinch-web/tests/it/pointer/surface_bind_element_2219.rs`.

**A focused surface only swallows the keys it claims (issue #482).** `set_event_handler`
still receives every `KeyDown`/`KeyUp` while the surface is focused — that delivery is
unaffected. `set_key_handler(|key: &SurfaceKeyData| -> bool)` answers a separate, additive
question asked *after*: should this key stop at the surface, or continue past it? Leave it
unset (the default) and the surface claims nothing, so a host's own `window`-level
keybindings (and, on the web, the browser's own shortcuts — reload, find, …) keep working
the moment a canvas takes focus, and on desktop so do DevTools (F12)
and Tab. Return `true` only for a key the surface genuinely uses (WASD steering a
character, Space to jump):

```rust
surface.set_key_handler(|key| matches!(key.code.as_str(), "KeyW" | "KeyA" | "KeyS" | "KeyD" | "Space"));
```

Before this existed, a focused surface swallowed **every** key unconditionally — on the web
via `preventDefault()`/`stopPropagation()` on every `keydown`, on desktop by never falling
through to the same DevTools/inspect/Tab handling an unfocused canvas always had. The
document-level keyboard interceptor (`rinch_core::events::set_keyboard_interceptor`) is
unaffected either way: it already saw every key before a focused surface did, on both
backends, and still does — a host that wants an app-global chord to win regardless of
surface focus should register it there rather than through `set_key_handler`.

**On `rinch-web`, an unclaimed key also keeps the browser's own default action** — no
longer `preventDefault()`ed just because the surface is focused, matching how an unfocused
`<canvas>` already behaves. Space, PageUp/Down and the arrow keys can scroll the page, and
Tab leaves the canvas for the next tab stop. A web game that steers with any of those must
claim them through `set_key_handler`, or the page scrolls under it.

**Render-callback pacing and position (#1768).** `RenderSurfaceHandle::continuous` is an
`Option<bool>`: `None` (never set) keeps each backend's original pacing — desktop runs the
callback in every paint, the web's rAF loop every frame — and `Some(true)` / `Some(false)` are
"every frame" / "on demand" on both. The rule is two pure functions, `draws_this_frame` and
`wants_next_frame`, used by both drivers: desktop's `invoke_render_callbacks_where` (and through
it an embedded context's `scene()`) and the web's `start_raf_loop`. `frame_requested` is taken
(`replace(false)`) just before the callback, so a `request_frame()` made inside it is seen
afterwards: desktop then calls `request_repaint()` once the `IN_RENDER_CALLBACK` guard is down
(inside it the call is suppressed), the web keeps its loop going. A request is not taken while
the surface has no size. `set_and_notify_size` requests a frame for an on-demand surface on every
size change, and `schedule_canvas_init` on every web mount (a new canvas is blank). An embedded
context reports a wanted frame through `render_surface::surfaces_want_frame` in `needs_update`
and as `update`'s `RequestRedraw` — only for a surface with a non-zero size, or a continuous
surface under `display: none` made the host spin at 100% with no callback run (review of
#1790). No size, no frame, everywhere: the web loop also stops at size 0 and
`set_and_notify_size` restarts it at the next size. The desktop paint runs **every** registered
surface's callback, and a surface whose node left the document while its component lived on (a
captured handle hidden by an `if`) kept its last size, so `RinchApp::update_render_surface_layouts`
(`forget_absent: true` on the desktop window only — the registry is per thread, and an embedded
context sharing it would zero another context's surfaces; it runs only its own ids) zeroes the
size of every registered inline surface not in the document, with no resize callback;
`all_surface_layout_rects` also skips a surface node inside a detached subtree. On the web `wake_for_frame` uses `try_borrow` on the callback
cell: inside the callback it is borrowed, and the running loop picks the request up. Position:
an inline `RenderSurface` got only its size before (`update_layout_size_by_id`), so
`layout_rect()` said `(0, 0)` on desktop, in embed and on the web alike; the desktop paints and
`RinchContext::prepare_render_surfaces` now call `update_layout_rect_by_id` with the painted
box, and on wasm `layout_rect()` reads the canvas's `getBoundingClientRect` when called. Pins:
`render_surface::pacing_tests_1768`, `app/tests/render_surface_pacing_1768_tests.rs`,
`tests/main_thread/embed_render_surface_pacing_1768.rs`,
`rinch-web/tests/it/pointer/render_surface_pacing_1768.rs` (Chrome 155; also passes in Firefox via
Playwright).

**A GPU texture layer composites in an opaque window too (#1774).** With composite layers
present, `WgpuRenderer` renders the Vello UI over a transparent base (`desktop::ui_base_color`)
and the compositor clears the window base under the layers, blits them, then blends the UI on
top. That base used to go transparent only for CPU-pixel layers (`composite_layers`), so a
window whose only layer was a zero-copy GPU texture (`gpu_layers`, a `GpuTextureRegistrar`
surface named by `data-viewport`) rendered its UI over opaque white, which covered the layer;
a transparent window's base is transparent anyway, so it worked there. Pin:
`shell::compositor::gpu_alpha_tests::gpu_alpha_a_gpu_layer_shows_in_an_opaque_window_1774`
(`#[ignore]`d, needs a GPU: `cargo test -p rinch --features gpu --lib -- --ignored gpu_alpha`).

**The GPU render callback (#1768 part 3, desktop): frames drawn in the scene.**
`set_gpu_render_callback` stores a `FnMut(&GpuSurfaceFrame)`. How a surface is drawn is decided in
**one place**, `render_surface::surface_route` → `SurfaceRoute` (`Pixels` | `GpuImage(device)`):
the GPU route needs a GPU callback, a device (`gpu_frame_device`: `renderer::gpu_presenting` and
`gpu_handle()`), and a host that can draw a registered image (`invoke_render_callbacks` from the
desktop window passes `true`; an embedded context's `invoke_render_callbacks_for` passes
`false`, since its host renders the scene with a renderer of its own, and an image registered
with another renderer panics in Vello). A future split-layer fast path (the UI rendered below
and above the surface, the compositor applying clip, radius, opacity and transform) is meant to
be another variant there, behind the same callbacks. `draw_gpu_frame` draws into the surface's
own `gpu_target` (`Rgba8Unorm`, `RENDER_ATTACHMENT | TEXTURE_BINDING | COPY_SRC | COPY_DST`,
`Rgba8UnormSrgb` view), never the app's `texture_slot` (review of #1861, D3), reallocating
it when the size moves, and sets `gpu_frame_fresh`. `paint_gpu` then takes
`collect_gpu_surface_frames(&ids)` for its window's surfaces (#2416),
has `WgpuRenderer::sync_surface_images` register each target
with the window's Vello renderer (`register_texture`, kept while the texture is the same one,
dropped otherwise; declared `AlphaPremultiplied`), marks the fresh surfaces' nodes paint-dirty
(their boxes are the frame's damage, so a GPU partial frame #1718 re-renders them), and hands
the images to paint (`rinch_dom::paint::set_surface_gpu_images`). Paint draws them where a CPU
frame is drawn — the `data-render-surface` node's content, `object-fit: contain`, through
`Painter::draw_gpu_image` (a no-op by default; `VelloPainter` fills with the image brush and the
half-pixel brush transform of #1027; `ClipTrackingPainter` forwards it — a wrapper that does not
draws nothing) — so every clip, layer, opacity group and transform around the node applies.
Nothing is a hole or a `data-viewport` any more; the surface is sized like a CPU surface (its
layout box times the transform's axis scales, see review 2 below), which also ended the two-sizes-a-paint under a transform of the layer version
(review D1). **Atlas:** Vello packs every image of a scene into one atlas of at most 8192²
(`VELLO_ATLAS_SIDE`), re-created each frame, and silently drops an image it cannot place.
`gpu_target_size` clamps a target to `min(max_texture_dimension_2d, 8192)` a side and
`gpu_atlas_scale` shrinks all GPU frames of a paint alike when together they pass half the
atlas (`GPU_FRAME_ATLAS_BUDGET`); each warns once. **Video** left the GPU compositor in the same
change: `surface_takes_compositor_path(is_inline, is_video, gpu)` is false for video, so on the
GPU window `collect_viewport_frames_by_name` hands its CPU frames to paint
(`RinchApp::install_gpu_viewport_frames`, with the `GameViewport` hole set) and they are drawn
inline, as on software — black bars and all. The retention of the last layers while a video
was loaded went with it. `GameViewport` and `GpuTextureRegistrar` textures stay compositor
layers. Cost (spike, integrated Radeon 890M, wall time): a 640×360 surface 3–7 ms a frame in
the scene against 1–3 as a layer, full-window 1080p 12 against 2, 4K 15 against 3; 4K video
25 against 6. Pins (`#[ignore]`d, real GPU: `--ignored gpu_`): `gpu_render_callback_frames_are_drawn_as_elements`
(non-clipping ancestor background beneath, rounded clip, ancestor opacity, a later translucent
element above, z-index order, ancestor transform, overflow clip),
`…_frames_scroll_with_their_scroller`, `…_frames_go_to_the_scene`, `…_under_a_transform_has_one_size`,
`…_target_is_clamped_to_the_device_limit`, `…_frames_share_the_atlas`,
`…_never_draws_into_an_app_texture`, `…_frames_are_rounded_by_their_own_radius`,
`…_atlas_share_holds_for_idle_surfaces`, `…_unset_pacing_is_on_demand`,
`a_later_window_presents_with_the_shared_device`, `gpu_video_frames_are_drawn_as_elements`; and
`without_a_gpu_compositor_the_gpu_callback_falls_back_to_the_render_callback` everywhere.
**Review 2 of #1861.** *One device:* `WgpuRenderer::try_new_transparent` used to request a
new instance, adapter and device for every window, and a window re-created by hide/show (a tray
app, a layer-shell output loss) got a second device while `gpu_handle()` kept the first — GPU
frames were drawn on one and registered with a renderer on the other. Now the first window's
instance is kept beside `GPU_HANDLE` (`RINCH_INSTANCE`) and `shared_gpu_stack` hands every later
window that stack (as `App::external_gpu` always did); a shared adapter that cannot present to
the new window is an `Err`, i.e. the software fallback under `Renderer::Auto`. Checked live: a
hide/show in a nested KWin makes two renderers and one instance, and the surface draws after.
*Atlas:* a target whose size differs from the one it has (a new layout size, or the share
moving) is drawn again, idle or not, so the share holds for every surface and a shrunk one
recovers. *Size:* `all_surface_layout_rects` reports the layout size times the transform's axis
scales (not the painted bounding box, which letterboxed a rotated frame). *Radius:* the surface
arm in paint clips its frame to its own `border-radius`, GPU and CPU. *Pacing:* an unset GPU
surface is on demand (`invoke_render_callbacks_where`). The registration is
`desktop::SurfaceImages`, which the GPU tests drive too.

**Review 3 of #1861: the frame is the element's content.** The `data-render-surface` arm that
painted a frame over the whole border box (background square, border never painted) is gone:
the generic element arm paints the surface's background, shadow, border and outline as for any
element, and then `paint_surface_frame` draws the frame — GPU image or CPU pixels — into the
**content box** (`paint::content_box_insets`: border plus padding; a percentage padding counts
as zero there), `contain`-fitted, clipped to the inner radius (`BorderRadii::inner` by those
insets). The target size follows (`all_surface_layout_rects`: content box × the transform's axis
scales), so `layout_size()`, `layout_rect()`'s size and the resize callback report the content
box now, where they reported the border box. Pins: `gpu_render_callback_frames_sit_in_the_content_box`
(rounded background, square and rounded border, padding; GPU and CPU),
`gpu_render_callback_target_is_the_content_box`.

**Configuring while another thread submits (#3891).** `wgpu::Surface::configure` waits once for the
queue to be empty; a submission made in that wait leaves work in flight, and wgpu 30 reports the
validation error `ConfigureSurfaceError::GpuWaitTimeout`, a panic by default. wgpu-core returns it
before it touches the swapchain, so configuring again is safe, but `wgpu::Surface` already holds
the new size, so no frame may be acquired until a configure succeeds. Everything goes through
`src/gpu_submit.rs`:
- `gpu_submit_guard()` (public) is a shared hold on one process-wide gate (`gpu_submit/gate.rs`);
  `gpu_submit::configure` takes the gate alone. Guarded submits never cause the error; `on_submitted_work_done` and
  `map_async` flush pending writes, which submits, so they belong under the guard too.
- For unguarded ones `configure` tries again for 20 ms. A retry alone is not enough: a thread that
  always has work in flight never leaves the queue empty. It then answers `false`: the desktop's
  `WindowPresenter` sets `reconfigure` and `configure_failed`, presents nothing, and `check_frames` answers
  `Lost` once so that the loop asks for another frame; Android's `acquire` returns no frame, which
  its loop retries anyway. Opening a window does not fail for it either.
- A failed configure drops, uncalled, the callbacks of work that finished in its wait, Vello's
  counter readbacks among them. `call_finished` has them called first, by submitting nothing until
  the queue's earlier work is done (`Device::poll` would panic on a loss), however long that takes:
  wgpu's configure waits for the same work, so the thread is held for about as long (it looks every
  2 ms or more often, and can miss a shorter gap between unguarded submissions). (Until #3901 it gave up
  after 250 ms, and a GPU further behind than that lost the callbacks.) A destroyed device whose loss
  rinch has not heard of calls nothing back: every 5 ms `device_is_gone` asks, by mapping a buffer,
  which wgpu refuses at once on such a device. When the wait took over 250 ms and unguarded threads
  submitted meanwhile, `configure` answers `false` instead of waiting for their work too.
  The wait's own callback can be taken by another thread. A failing configure there drops it: the
  wait notices (`Ask`'s `Drop`) and asks again, and answers `false` when no answer has come 250 ms
  after the first drop. A
  poll there may be stuck in an earlier callback, so the wait asks anew every 5 ms: any later answer
  shows that wgpu has handed out the earlier callbacks. As a last resort it logs an error and
  answers `false` after 30 s (`GIVE_UP`): nothing is lost by that, but the window's thread was held
  so long and its next frame tries again.
  What can still be lost is the callbacks of unguarded work submitted during wgpu's own wait.
  Tested against a model of the queue (`gpu_submit/backlog_tests.rs`): lavapipe blocks a submitter
  while an earlier submission is pending, so it is never behind.
- *No deadlock:* a thread's own holds never keep it waiting (a guard in a guard, a configure under
  a guard, a guard in a callback wgpu runs while configuring); a thread waiting to configure does
  not hold up another configure with its guards; a waiting configure goes before new guards; and
  each wait at the gate is bounded (250 ms for a configure, 1 s for a guard). The wait for the GPU
  that follows lasts as long as its work does: up to 30 s in `call_finished`, and without a limit
  inside wgpu's own configure.
- *rinch's own submits* use `gpu_submit::submit`, and Vello's (`DeviceLife::render`), the app's GPU
  render callback and `on_frame_composited` handlers run under a guard, so nothing assumes that
  configuring and submitting share a thread. `queue.present` is not under it. A test
  (`everything_goes_through_the_gate`) scans the sources for a call past the module.
- *Web:* the guard is empty and `configure_canvas` calls wgpu directly: the page's main thread may
  not block, and the browser's configure does not wait.
Pins: `gpu_submit/tests.rs` (the gate), and `gpu_submit/surface_tests.rs`, a real X11 surface on a
private Xvfb with lavapipe (in test-gpu).

**Device loss (#1788).** The shared device lives in `shell/gpu_device.rs`'s `GpuSlot` (`GPU`):
the published `(Instance, GpuHandle)` behind an `RwLock`, a **generation** moved on by every
`publish` (a window's renderer starting with no device published) and every `retire`, a `due`
flag and an `announce` flag. `gpu_handle()` returns a clone (three `Arc`s) of what is published —
it returned `Option<&'static GpuHandle>` from a `OnceLock` before, which could never change — and
`GpuHandle::generation()` / `gpu_generation()` say which device it is. *Detection:*
rinch sets `set_device_lost_callback` on a device as soon as it has made it (`DeviceWatch`,
`shell/gpu_device/watch.rs`); once the device is published (`GpuSlot::watch`) the callback (any
thread) marks the slot due and wakes the loop through `GLOBAL_PROXY`, and a callback from a device
already retired is ignored. *Lost during setup:* wgpu 30 drops an `ErrorType::DeviceLost` error
before the error scopes see it, so the scopes around `surface.configure` and Vello's pipelines
pass on a device that died there; the callback used to be set only after them, so that device was
published as working and its next poll reported `Destroyed` with no message (wgpu's answer for any
invalid device whose callback has not run). `lost_in_setup` (`desktop/construct.rs`) now asks the
watch, and such a device is an `Err`, the GPU did not start, with the driver's reason: the startup
rule at startup, a retry in a rebuild. A hidden window's own unpublished device is asked again at
`attach_window`.
A driver's loss calls it at once (wgpu-core's `Device::lose`); `Device::destroy` marks the device
invalid at once but calls it (with `Destroyed`) only at a poll that finds the queue empty.
*Between the loss and the replacement* every call on the device fails. wgpu drops the
`ErrorType::DeviceLost` errors, but not a validation error on a resource the loss made invalid
(mapping a buffer created on the dead device), and its default handler panics on those; and
`DeviceExt::create_buffer_init` `expect`s a mapping a lost device does not give. Found by
destroying the device under `examples/gpu-device-config` in `frames` mode, which panicked both
ways before these: `watch` also installs an `on_uncaptured_error` handler that drops errors from a
device known lost (logging the first) and panics on any other, as wgpu's default does, after
first polling the device with a wait so a destroyed one has reported itself; the split
compositor's uniforms are written through `split_compositor::uniform_buffer`, which leaves the
buffer unwritten where `create_buffer_init` panicked; `settle_gpu_device` polls the published
device (without waiting) before deciding; `WgpuRenderer::paint_frame` presents nothing once the
device is known lost after Vello's render; and `present` polls when it cannot acquire a frame. An
app that sets its own `on_uncaptured_error` on rinch's device replaces the handler. *Replacement:* `RinchRuntime::settle_gpu_device`
(`shell/rinch_runtime/device_loss.rs`), called at the top of `proxy_wake_up` and before every
`RedrawRequested` paint, drops every window's renderer and parked renderer, retires the device,
calls `render_surface::forget_gpu_device` (every surface's `gpu_target` and registered texture:
drawing either on the new device would be a device-mismatch validation error, which panics),
then builds each window that presented on the GPU again exactly as at startup
(`ShellWindow::start_gpu_renderer`; DevTools with `WgpuRenderer::try_new`) — the first makes and
publishes the next device from a **new instance and adapter** (the GPU may have gone), later
ones share it. Every window that had a frame on the old device (a shown GPU window, or a hidden
one keeping a renderer) is then marked dirty and redrawn the way a frame Vello lost is (#2071,
`ShellWindow::redraw_lost_frame`): a shown window requests a redraw, a hidden window the app
prepared (#2633) is prepared again on the new device, any other hidden one builds its renderer
at its show; a software window lost nothing and does nothing. The frames still out to Vello went
with their renderers, so the per-window lost-frame look (`look_at_frames`, #2781, which also asks
parked renderers) has nothing on the old device left to wait for. The device publish is
`desktop.rs`'s `publish_gpu_stack`, shared by `try_new_for` and by `attach_window` publishing a
prepared window's own device at its show (#2633), so a device first published there is watched
too. A window whose GPU will not start
falls back or panics by the startup rules (`on_gpu_failure`). Then the `on_gpu_device_replaced`
listeners (main thread) get `gpu_handle()`, or `None` (software fallback, or every window hidden:
the next show publishes a device and announces it then). A surface with a GPU callback needs no
request: a missing target is a resize, so the next paint allocates one on the new device and
draws, with `GpuSurfaceFrame::generation` the device's. *External devices:* never watched (wgpu
keeps one device-lost callback per device, and rinch's would replace the app's); the app calls
`replace_external_gpu(ExternalGpu)`, which `shared_gpu_stack` then prefers over the configured
stack (`GpuSlot::external_source`), and the same replacement runs. The embed API's host owns its
device and its `RinchOverlayRenderer`; nothing there changed. Pins:
`shell/gpu_device_1788_tests.rs` (on slots of their own: a real loss through `Device::destroy`
is due once, a retired device's loss is ignored, a retire then a publish is announced with the
new device, an external replacement is due and presented with; listeners), and
`render_surface/device_loss_1788_tests.rs` (a surface's target and registered texture are
dropped, and the next paint draws a frame unasked), and
`gpu_device_errors_on_a_lost_device_do_not_panic_1788`. The rebuild of real windows has
no test; it was checked live (Wayland, a Radeon 890M) by destroying the device from another
thread under `gpu-device-config`'s `frames` mode: the listener heard generation 3 and the surface
went on drawing at generation 3. An idle window (nothing drawing) notices a loss at its next
redraw, when `settle_gpu_device`'s poll reports it.

*Review fixes (#1788).* **Stale resources by generation:** `TextureSource` and `GpuTarget` carry the
generation of the device they were made on (`TextureSource::generation`, `GpuTarget::generation`),
and `render_surface::made_on_current_device` says whether that is the current one (`0`, a texture
an external-device app registered before rinch published, counts as the first device). Every use
goes through it: `TextureSlot::with_live` (each reader of a surface's slot, `has_texture_source`
among them) answers no stale texture (it drops a texture source, and leaves a published one to
`drop_lost`); `invoke_window_render_callbacks`
treats a stale target as a resize and `draw_gpu_frame` makes a new one; `collect_gpu_surface_frames`
skips one. So a surface unmounted during the replacement (not in `SURFACE_REGISTRY`, which
`forget_gpu_device` walks) and a texture a render thread registers after `forget_gpu_device` are
dropped where they would be used. `GpuTextureRegistrar::set_texture_source_on(generation, …)` takes
the generation of the handle the thread made the texture with and refuses a stale one;
`set_texture_source` stamps `gpu_generation()` at the call. **Retry:** `replace_gpu_device` only
drops and retires; `device_loss.rs`'s `GpuRebuild` holds the shown GPU windows, and
`run_gpu_rebuild` (from `settle_gpu_device`, which `AboutToWait` now also calls; its `next` is the
loop's sixth timed wake) tries each with `ShellWindow::try_start_gpu_renderer` (the startup path
without `on_gpu_failure`) at 0, 100, 300, 700 ms … (doubling, at most 1 s apart) until 5 s
(`GPU_REBUILD_LIMIT`), then once more by the startup rule (`start_gpu_renderer`: panic or software
fallback). A waiting window paints nothing (`awaits_gpu` in the redraw arm). The listeners hear
the device only once the rebuild is over, and `redraw_lost_frame` runs then for every lost-frame
window still open (#2891: a window closed during the rebuild is skipped, through
`RinchRuntime::open_w`; `w` panicked on it). A hidden window prepared on the GPU is in the rebuild
too (#2891), so it is prepared again on the renderer the rebuild built it, or, when the GPU did
not come back in time, by the startup rule at the rebuild's end; a window shown during the rebuild
that already has its renderer is settled rather than built a second one. The shown windows are
tried first (`GpuRebuild::run_shown_first`, #2896), and a hidden one is not tried while a shown
one still waits: built first, a hidden window's `try_new_offscreen` finds no device published and
makes a private one, which its show then refuses once a shown window has published another. A second loss
during a rebuild folds the earlier rebuild's windows into the new one. **A window shown or made during the recovery** (`device_loss::gpu_recovering`: under 5 s since
the retirement, `note_retired`): `ShellWindow::start_gpu_renderer` goes through
`start_renderer_with`, which tries without the startup rule and, if the GPU will not start yet,
sets `ShellWindow::awaits_gpu`; DevTools opened then does the same. `settle_gpu_device`'s
`adopt_waiting_windows` hands such windows to the rebuild (starting one, its limit counted from
the retirement, when the earlier one was over). A waiting window asks for no redraws
(`AppAction::RequestRedraw` is dropped: nothing presents, so nothing would pace them) and a debug
screenshot of it is an error, not a software paint. `set_texture_source_on` answers whether it
registered the texture. **A window prepared during the recovery** (#2824,
`prepare_current_window`): `ShellWindow::prepare_gpu` builds its offscreen renderer through
`start_offscreen_with`, which also tries without the startup rule there (it used to take it: an
`Auto` app's preparation painted with software, a `Renderer::Gpu`/`gpu_config`/`external_gpu`
app's painted nothing, and neither was prepared again when the device came back) and, when the GPU
will not start yet, sets `awaits_gpu` and prepares nothing. The rebuild adopts it;
`rebuild_window` for a window with no OS window (`ShellWindow::rebuild_hidden_with`) builds a
prepared window's offscreen renderer at the size and scale it was prepared at, with the renderer
choice it was prepared with (`ShellWindow::prepared_with`), and parks it, retrying with the
others; at the limit it settles with nothing. The rebuild's end prepares every hidden prepared
window again (`redraw_lost_frame`), on that parked renderer though no shown window published a
device, else by the startup rule. Any other hidden window is settled at once, as before. Pins:
`device_loss/tests.rs`'s `a_window_prepared_during_the_recovery_waits_and_is_rebuilt_on_the_new_device`
(both `Auto` and `Gpu`, the first two device requests failing) and
`outside_a_recovery_the_preparation_takes_the_startup_rule`, `a_window_closed_during_the_rebuild_is_skipped`,
and on test-gpu
`gpu_device_loss_a_prepared_hidden_window_is_prepared_again_on_its_rebuilt_renderer_2891`
(every window hidden, so only the parked renderer can carry the preparation). **External devices:**
the app reports the loss through `ExternalGpu::loss_reporter()`, which marks that device's
`DeviceLife` lost (not due: the replacement is the app's; see *Which external device* below), so its windows draw nothing until then; `poll_published` no longer polls an app's device. Pins:
`render_surface/device_loss_1788_tests.rs` (the replacement done on the test device itself: retired,
forgotten, published again, generation +2; an unmounted surface remounts with a fresh target; a
late stale registration is refused, and one slipped in is dropped at use), `device_loss/tests.rs`
(an injected first failure retries and succeeds; a device that never comes ends with the startup
rule at 5 s).

*A device lost again and again:* `GpuRebuild`'s backoff and limit are for a renderer that will not
start. One that starts and loses its device at once used to begin a new rebuild, tried at once,
every time, several times a second without end. `QuickLosses` (`device_recovery.rs`, which the
Android shell and the web's device share: #3886, #3887) counts
the losses in a row that each came within `GPU_SETTLED_AFTER` (10 s) of the device's publish
(`GpuSlot::uptime`): the first is replaced at once, the next after 500 ms, 1 s and 2 s, and the
fifth (`GPU_QUICK_LOSS_LIMIT`; Windows stops the machine at the sixth TDR in a minute) gives up
(`give_up_on_gpu`, `device_loss/recovery.rs`): the startup rule's panic, or `gpu_given_up()`, set for the session, which
`try_start_gpu_renderer`, `prepare_gpu` and `rebuild_window` ask first, so a popup opened later makes
no device either (`open_devtools` need not ask: it tries the GPU only when the main window has it). A
longer-lived device clears the count at its loss. `GpuSlot::take_due` says which it is, `Due::Loss`
or `Due::Handover` (`replace_external_gpu`); a handover waits for nothing and does not touch the
count. Pins: `device_loss/recovery_tests.rs`, through `settle_gpu_slot` on a slot of the test's
own; `gpu_device_1788_tests.rs`'s `a_loss_before_the_publish_is_kept_and_reported` and, on
test-gpu, `gpu_device_loss_during_setup_is_known_before_the_publish`.

*Never poll a device known to be lost.* wgpu's `Device::poll` panics (`handle_error_fatal`) when the
driver answers with "device lost", which Vulkan's semaphore query may do. A submission polls too,
but returns the error, so submissions are safe. Vello polls as well: `Renderer::check_frames`, and
every `render_to_texture`, while an earlier frame's counters are out. So each device has one
`DeviceLife` (`device_life.rs`), marked by its `DeviceWatch` or, for an app's device, by
its `ExternalGpuLossReporter`, and carried by the `GpuHandle` and by every renderer on the device,
published or not. Its `poll`, `check_frames` and `render` are the only polls in the desktop and Android shells,
`render_surface` and the embed overlay, and do nothing once the device is lost
(`every_poll_goes_through_the_device_life` scans the sources for others). On a lost device a frame
is dropped without an error; no Vello frame is pending; a window whose renderer's device is lost
waits like one in a rebuild (`awaits_gpu`: no paint, no redraw requests); and `prepare_gpu` drops a
parked renderer whose own unpublished device died and builds another. Skipping a poll means its
callbacks may never run, so do not block on one afterwards. Pins: `device_life_tests.rs`, and
`gpu_device_*` in `gpu_device_1788_tests.rs` and `device_loss/tests.rs`.
What is left: a loss that a poll is the first to report (or that another thread causes between the
check and the poll) still panics inside wgpu. The embed overlay is not told of the loss of its
host's device, so the host must stop calling it.

*On Android* (`android-gpu`) the `GpuContext` and its window's `GpuSurface` share the device's
`DeviceLife`, marked by the device-lost callback, and their polls go through it too: the wait in
`GpuSurface::drop` (pressing Home on a lost device used to be able to panic there), the frame
(`present_scene`) and `check_vello_frames`. Since the shell does not build for the host, the source
scan is what pins this; `retry_owed_frame`'s `can_present` is host-tested.
*Its replacement there* (#3887): a new window replaces a lost device at once (`GpuContext::attach`,
which also replaces, once, one whose loss only setting up that window's swapchain brings out). A
device lost under a window on screen is replaced from the loop body
(`LoopState::replace_lost_gpu_device`: drop the `GpuSurface`, then the `GpuContext`, then
`attach_once` on the same `ANativeWindow`), when `GpuRecovery` (`shell/android_gpu_recovery.rs`)
says so: the desktop's quick-loss waits and limit, and its tries for one device (100 ms, doubling
to 1 s, for 5 s). `poll_timeout` wakes the loop for each. A loss is noticed by the frame that meets
it, as on an idle desktop window. After giving up, by either limit, there are no frames until the
next window, which starts the count again: a GPU build of the Android shell has no software
renderer to fall back to. If that window's own try finds no working device, the 5 s of tries
happen again, as long as some window once had a device (#3959; one that never started is not tried
for). The wait after a failed try counts from its end. While a device is being replaced the window may have no surface, and the
loop runs for it all the same (`has_window`), so its input is still read. No app has to be told: this
shell publishes no `gpu_handle`, and `RenderSurface` has no GPU callback on Android. Pins:
`android_gpu_recovery.rs`'s tests, on the host; the wiring is compiled only, and has not run on a
phone.

*Which external device was lost* (`shell/gpu_device/external.rs`). `ExternalGpu::loss_reporter()`
gives an `ExternalGpuLossReporter`, a `Weak` of the stack's `Arc<Device>`, so the device's own lost
callback can hold it without a cycle. `GpuSlot`'s `External::lives` maps each device handed over or
reported to its one `DeviceLife`, whatever the order: a report marks that entry only, so a late one
from a replaced device leaves its successor alone, and one that comes before the handover, or before
the replacement is published, is found by `external_source` when the device is taken up. A renderer
does start on a lost device (wgpu gives device-lost errors to no error scope), so such a replacement
is published and its windows wait on it, blank, for the next one. Devices are compared by
`Weak::ptr_eq`, **never by `Device`'s `==`**: wgpu 30 compares ids that each `Instance` counts for
itself, so the first devices of two instances are equal. The deprecated `note_external_gpu_lost()`
names no device and keeps its old guess: the published device, or the configured one while nothing is
published and no replacement waits. A loss laid by it is dropped when the same device is handed over
again, as it may have been another's; a reported one is kept. Pins: `gpu_device_1788_tests.rs`.

**The GPU render callback on the web (#1768 part 4).** Behind `rinch`'s off-by-default
`web-gpu` feature (`dep:wgpu` with its default features, of which only `webgpu` builds on
wasm32, and `wasm-bindgen-futures`). `build.rs` emits two cfg aliases: `web_gpu`
(`wasm32-unknown-unknown` with the feature; the feature does nothing on other targets) and
`surface_gpu` (`gpu` or `web_gpu`), which gates what both halves share: `GpuSurfaceFrame`,
`set_gpu_render_callback`, `gpu_frames_available`, the handle's `gpu_render_callback` and
`scale_to_fit`. `RinchGpuConfig`, `ExternalGpu`, `device_features` and `device_limits` moved from
`shell::desktop` to `gpu_device.rs` (re-exported from `shell::desktop` unchanged, and from
`rinch::web_gpu`). The decisions (Joe, 2026-10-22, on the issue): WebGPU only, no WebGL (D1,
D2); rinch owns the device by default with the desktop's config and external-device options
(D3, `optional_limits` included: `web_gpu::acquire` asks for `device_limits` against the WebGPU
adapter's limits, as the desktop does); on-demand pacing as on
desktop, the CPU callback's rAF loop unchanged (D6).
- **One device per page**, `web_gpu.rs`'s thread-local `STATE`: `Phase` `Idle` → `Pending`
  (rinch's request in a `spawn_local` task) → `Ready(ExternalGpu)` | `Unavailable`, and a
  `generation` (1 for the first device, +1 for each new one; frames carry it).
  `device_for_frame` starts the request the first time a mounted surface with a GPU callback
  and a size runs a frame. `set_gpu_config` is refused (`WebGpuAlreadyStarted`) once the
  phase left `Idle`; `set_external_gpu` may be called at any time and replaces the device (a
  new generation); an adapter that is not `Backend::BrowserWebGpu` is refused
  (`Unavailable`).
- **No canvas is claimed before a device exists.** The adapter is requested with
  `compatible_surface: None` (on WebGPU any adapter presents to any canvas), and a canvas's
  `wgpu::Surface` is made at its first GPU frame. A browser without an adapter therefore
  leaves the canvas free for `web_blit_surface`'s 2D context. While `Pending`, neither
  callback runs (a fallback frame would claim the canvas for 2D first); when the phase
  settles, `render_surface::wake_gpu_surfaces` requests a frame of every surface with a GPU
  callback and starts its loop.
- **A lost device** (`web_gpu/device_loss.rs`): the lost callback of a device rinch made requests
  another. A device lost right after every request used to be requested again without end (#3886,
  shown with a stand-in `navigator.gpu`); now `QuickLosses` decides, as on the desktop: at once
  after the first loss or a device that ran 10 s (if a surface with a GPU callback is mounted; with
  none, when one next asks, #3986), then after 500 ms, 1 s and 2 s, and at the fifth
  quick loss `Unavailable`, with one error in the log. During a wait the phase is `Waiting(until)`,
  which surfaces see as pending; the first to ask after it starts the request, and a surface's
  asking sets the one timer (`WaitTimer`), so a page whose last GPU surface was unmounted
  (`surfaces_gone`) has no timer and requests nothing, and a later mount goes on with the rest of
  the wait. A surface worker without a canvas is the same (#3959): it takes its timer back, asks
  for nothing, not even the replacement made at once, and asks again when a canvas comes. A
  request that fails is still final, with no retries as on the desktop. An app's device is not
  watched or counted. Pin: `rinch-web/tests/it/render_surface_gpu_lost_again_3886.rs`,
  which needs no adapter.
- **The frame** (`web_gpu::draw_frame`, from `run_web_frame`, the rAF loop's body): the
  surface's `web_gpu_canvas` (`CanvasGpu::Ready { surface, config, generation }`, or
  `Refused` when `create_surface` fails because another context owns the canvas — warned
  once, retried only after a remount) is made or re-made for a new generation; the browser's
  preferred format (`caps.formats[0]`) with its `…Srgb` view, `PreMultiplied` alpha (the
  desktop draws frames premultiplied too; WebGPU canvases take `opaque` and `premultiplied`.
  wgpu 30.0.1, the version `Cargo.lock` pins, lists only `Opaque` in the web caps, and 30.0.2
  lists `PreMultiplied` as well; `configure` maps it in both, so rinch sets it without
  consulting the caps), `Fifo`, and the desktop target's usages (`RENDER_ATTACHMENT |
  TEXTURE_BINDING | COPY_SRC | COPY_DST`; wgpu's web caps report `RENDER_ATTACHMENT` only,
  statically, but WebGPU canvases accept the others). The target is `layout_size()` through
  `scale_to_fit` at `max_texture_dimension_2d`. It is reconfigured when the config's size or
  the canvas's own `width`/`height` differ from the target: wgpu sizes the canvas in
  `configure`, and the ResizeObserver sets it to the layout size, past the target when the
  limit scaled it — and wgpu's `SurfaceTexture` reports the config's size, not the canvas's.
  `Outdated`/`Lost` reconfigure once; other statuses skip the frame. The callback gets the
  current texture and a default view, then `queue.present`.
- **Pacing.** In `run_web_frame` a GPU-routed surface's unset pacing is on demand
  (`continuous.unwrap_or(false)`), as on desktop; a target or generation that changed draws
  regardless (`web_gpu::target_changed`). `draws_on_demand` (an unset surface with a GPU
  callback counts) decides whether `set_and_notify_size` and `schedule_canvas_init` request
  a frame, and `frame_callbacks` (either callback; `None` while one runs, its cell borrowed)
  whether they and `wake_for_frame` start the loop.
- **Device loss** (`watch_for_loss`, a device-lost callback holding only the generation, as
  it must be `Send`): a loss of the current rinch-made device goes back to `Pending` and
  requests a new one; `DeviceLostReason::Destroyed` (an explicit `destroy()`) goes to
  `Unavailable`, as does a failed re-request (Chrome blocks WebGPU after repeated GPU-process
  crashes). An app-supplied device is not watched: the app hands over its replacement.
- Pins: `rinch-web/tests/it/render_surface_gpu_1768.rs` (`--features web-gpu`): with an adapter,
  the first frame's size is the canvas's device-pixel size on generation 1 and the fallback
  does not run; unset pacing is on demand, a request and a resize each draw one frame,
  continuous draws every frame; without one (headless CI), `gpu_frames_available` stays
  false, the render callback draws, and the canvas still takes a 2D context. Under
  SwiftShader WebGPU, `a_destroyed_device_hands_the_canvas_to_the_fallback` pins the renewal
  below.
- **A canvas after the device is gone** (`render_surface::renew_gpu_canvas`, from
  `run_web_frame` on `DeviceFor::Unavailable`): a canvas keeps the first kind of context made
  on it, so one that drew GPU frames (`web_gpu_canvas` is `Ready`) would refuse the fallback's
  2D context and every `submit_frame` would be dropped. The surface's node gets a fresh
  backing element through `DomTree::renew_element` (`WebDocument`: a shallow
  `cloneNode`, same id and attributes, put in its place, the node id moved to it in both
  node maps); then `teardown_web_surface` and `schedule_canvas_init` set it up as on a
  mount, and the render callback draws on it from the next frame. CI's
  `clippy-wasm` builds `rinch-web --features web-gpu`. The renewal itself is
  `render_surface::renew_canvas` (GPU-free; the test hook
  `RenderSurfaceHandle::__renew_canvas` calls it), and it carries two things over (#2813):
  `WebDocument::renew_element` moves a bounds watch to the new element
  (`bounds::renew`: unobserve the old, observe the new, schedule a refresh), so a
  `bounds_signal()` taken before keeps updating; and the presses the old canvas held
  (`HeldPresses` in `WebSurfaceCleanup`, kept by the pointerdown/move/up/cancel listeners)
  end from a microtask after the renewal through `dispatch_surface_pointer_cancel` at the
  last delivered position — the old canvas took the pointer capture and listeners with it,
  so the release would reach nothing, or the new canvas as a release with no press. The
  capture is not moved to the new canvas: a `setPointerCapture` outside a real press cannot
  be tested, and a cancel is the documented ending of a press whose release never arrives.
  Pins: `rinch-web/tests/it/pointer/render_surface_renewal_2813.rs`, and
  `bounds_signal_1781.rs` (`the_signal_follows_a_renewed_element`).
- **CI and WebGPU** (#2813): `test-wasm` has no adapter, so the adapter halves of
  `render_surface_gpu_1768` and `render_surface_gpu_lost_1768` return early there. Headless
  Chromium with `--enable-unsafe-webgpu --enable-features=Vulkan
  --use-webgpu-adapter=swiftshader` gives an adapter, but SwiftShader loses every device a few
  frames after creation (plain JavaScript too), so the adapter half of
  `render_surface_gpu_1768` fails there; no CI job runs WebGPU until a reliable adapter (a
  GPU runner) exists. (Chrome 159 over a software GL keeps its device while it is
  drawn with: the options are in `surface_worker_3894.rs`, tried by hand only. After about a
  second without a frame its GPU process goes, in plain JavaScript too.) The renewal's GPU-free half is covered without one (above). The
  "request a new device" loss path is tested with stand-in devices only (#3886): SwiftShader's
  loss and `destroy()` both report `Destroyed`.

**Split-layer fast path (#1865, in progress).** Design record:
`docs/design/split-layer-gpu-surfaces.md`. PR 1 adds the compositor,
`shell/split_compositor.rs` (`SplitCompositor`, not yet wired into the present
path): below around the regions, then per surface `above_out ∘ mix(below,
above_in ∘ (surface · own ∘ below), ancestors)` in one pass with no blend
state, every blend in the shader in f32, the surface sampled with Vello's own
image arithmetic, so a split matches in-scene bit for bit except in the D10
classes. The ancestors' clip coverage is applied once, to the surface and
what is painted over it inside those clips (`above_in`, rendered without
them), as the scene does; applying it to each separately conflated on a
rounded card's ring (#1887 review).
The oracle is `shell/split_compositor_1865_tests.rs` (per-pixel allowances
computed from each case's own renders; `0` everywhere no class names), the
Vello facts it stands on are pinned in `shell/split_slices_1865_tests.rs`
(a registered texture no scene draws is never read; a whole-pixel clip has
binary coverage; the below slice is in-scene but one level near R; an
inverse clip must be non-zero with the hole wound backwards, since even-odd
nested in a clip drops coverage on lavapipe). Both are `#[ignore]`d GPU tests
named `gpu_split_*`; `split_composite_cost_probe` is the cost measurement.

**The split path in the desktop window (#1865 PR 3).** `paint_gpu` enables
splitting (`RinchApp::set_split_enabled`) unless a `GameViewport` layer is
under the UI; `build_gpu_frame_split` paints with `VelloPainter::begin_slicing`
and hands back a `shell::split_frame::SplitChange` (the surfaces whose kept
slices it replaces, and the new slices); `WgpuRenderer::apply_split` renders
the new slices into region textures (`SplitFrame`, each slice rendered where
the window draws it into a scratch target, region kept) and the window's
presenter composites the frame's snapshot of them (`SplitSnapshot::composite`) when anything is split. A fresh frame of
a split surface is not damage (`RinchApp::mark_fresh_surfaces`): the window
composites without repainting. Damage meeting a kept region has the region
added, so the region's slices are replaced whole. **A surface the frame may
split that it does not keep** (splitting back on, a suspension run out, its
D7a blocker repainted, a cap retry) has its region added the same way, from
where a sliced paint last found it (#2511): `app/split_seen.rs`'s
`SeenSurfaces`, fed after each sliced pass with the slices and the painter's
overlap refusals (`VelloPainter::blocked_splits`), and read after the kept
regions' growth and the S4 watch, which it leaves as they were. A surface
blocked by a kept one is offered only when the frame's own damage, before
any region is added, holds all of the blocker's region: a blocker that moves,
resizes or goes damages its box where it was painted, and a change painted
over it (a HUD over a viewport) damages only its own rect, so the blocked
surface, which would be blocked again, does not repaint its region on every
such frame. A blocker partly clipped by an ancestor has its old box damaged
only inside the clip, so its move leaves the blocked surface to the safety
net. Before it,
such a slice came out short and the safety net painted the frame a second
time. The safety net stays, for a region no record predicted (a stale one).
A tainted slice repaints the frame in-scene and suspends splitting for 120
frames. Debug builds log each
surface's placement change (`tracing::debug!`). **Video (PR 4):**
`split_frame::prepare_split_viewports` names the video viewports paint may
split (`set_viewport_split_ids`) and drops a split video's new frame from the
viewport damage, unless its size is not the slice's (a size change is caught
there, where the frame arrives; `stale_ids` covers `RenderSurface` textures).
Paint's video arm offers the frame to `split_surface` after its black
backdrop. After the frame's change is applied,
`SplitFrame::upload_split_frames` uploads the frames of the videos the window
keeps split, and only those (one texture per surface id, straight alpha;
counter `split_frame_uploads`). **Memory cap (PR 5, D6):** a window's split
memory (the scratch target at the size its kept slices need, each slice's
masks and above slices; not the window's own textures, a `RenderSurface`'s,
or the uploaded video frames, which in the scene sit in Vello's atlas:
`split_frame::cost::COUNT_UPLOADS`) may be `SPLIT_MEMORY_CAP_WINDOWS` (4) times
the window's texture bytes (`split_frame::cost::split_bytes`, `over_cap`). After
paint, `RinchApp::gpu_frame_kind` adds this frame's slices in paint order to
what stays split from earlier frames; the first that passes the cap and every
one after it are refused (`VelloPainter::refuse_split`,
`Refusal::MemoryCap`) and the frame is painted again with them in the scene.
They stay refused until the cap grows (a bigger window: a resize that shrinks
it keeps them), a split surface the cap did not refuse goes, or 120 painted
frames pass. A painter that splits what it was told to refuse sends every
surface to the scene, logs an error once and suspends splitting as taint
does. The scratch target is dropped
when it is larger than the kept slices need. Oracle:
`crates/rinch/src/split_runtime_1865_tests.rs` (`gpu_split_runtime_*`, a child of `render_surface`),
the runtime's own steps against an in-scene window.

**Sharing a high-capability GPU device (issue #57):** zero-copy compositing needs your texture on the *same* device rinch composites with (`gpu_handle()` → `device`/`queue`/**`adapter`**). `gpu_handle()` is `None` whenever the window presents with the software renderer (`RINCH_RENDERER=cpu`, or the `Renderer::Auto` fallback), so handle `None` unless you use one of the two entry points below — they always present on the GPU. By default that device is created with `Features::default()` / `Limits::default()`. To raise it:

| Entry point | Ownership | Use when |
|---|---|---|
| `App::new(component).gpu_config(RinchGpuConfig { required_features, required_limits, optional_features, optional_limits })` | rinch creates the device (surface-compatible adapter) with your extra features/limits, and the optional features and limits as far as the adapter has them | You just need more capability — **recommended**, always presents correctly |
| `App::new(component).external_gpu(ExternalGpu { instance, adapter, device, queue })` | You create the whole stack; rinch makes only the surface, validates present-support, composites onto your device | You must keep your exact `DeviceDescriptor` |

Construct `wgpu` types from **`rinch::wgpu`** (wgpu 30; a separately pinned `wgpu` of another major won't type-match). Both are `#[cfg(feature = "gpu-renderer")]` (which `gpu` implies), re-exported in the prelude. Example: `examples/gpu-device-config` (`RINCH_GPU_MODE=external` toggles the two modes).

**`GameViewport` is the base layer (#1866).** A `GameViewport`'s (and a
`GpuTextureRegistrar` texture's) frame is a layer *under* the UI — the desktop GPU compositor's,
or the embed host's under `RinchOverlayRenderer`'s texture — so the UI must be transparent over
it. Paint erases the viewport's box (its own radius, its clip chain, its transform) when it
reaches the node in paint order, so nothing painted before it shows there — ancestor
backgrounds whether or not they clip, earlier siblings, the window base — and what paints after
it (its border, later siblings, popups, a HUD) covers the game as usual. It replaced the hole
cut into *clipping* ancestors' backgrounds (#974), under which a non-clipping ancestor with a
background covered the game and the documented fix was `overflow: hidden` on it. A debug
build warns once per viewport where the rule cannot hold: an ancestor (or the viewport) with
`opacity < 1`, `mask-image` or a `filter`, whose group is composited over what is beneath it
after the erase, and a rotate/scale/skew transform, whose erase is not the axis-aligned rect the
layer is blitted at. The software window draws the frame in the scene right after the erase,
under the same transform, so only the group warning applies there. The game fills the viewport's **border box** (its border and children paint over it, its
padding shows it; `viewport_rect` reports that box), where a `RenderSurface` frame sits in its
content box. On the GPU window and the embed overlay the viewport is not erased in the scene: it
is split out as a **base** slice and the split compositor replaces what is beneath it inside its
box (#1865's compositor with one term changed); a refused split falls back to the layered path
with an in-scene erase, through the clips open around it (#3927), for as long as its reason lasts
(next paragraph). `RinchContext::scene()` erases in the
scene too. Mechanism and pins:
`paint-and-damage.md`, "Viewport holes". `RenderSurface` frames are drawn in the scene and erase
nothing.

**The fallback lasts as long as its reason (#3929).** A refused base split builds that frame twice,
the second time in full, so it must not be tried again while it would be refused again
(`shell/base_fallback.rs`). Until #3929 it was, every 120 frames.
- *Asking.* Every paint of a layered window asks in the paint it makes anyway:
  `set_bases_probed` and `VelloPainter::begin_probe` run the split's own checks (stack, transform,
  overlap, taint, slice cost) while every surface stays in the scene, whose encoding does not
  change. `SplitProbe` (`slicing/probe.rs`) names what would be split, with where it shows and
  what is over it; a surface's own frame, drawn in the scene and not in a split, is not counted.
- *Remembering.* A partial paint sees part of the page, so "not found" proves nothing by itself.
  `app/base_reasons.rs` keeps each reason with the places one of which is damaged by whatever ends
  it (`at`), and with what paint finds it for certain (`Judge`). A paint that does not meet `at`
  leaves the reason standing. One that does either finds it again (it stands), judges it without
  finding it (it is gone), or leaves it **in doubt**, and it stands until it is judged.

  | Reason | `at` | Judged by |
  |---|---|---|
  | opacity, blend, mask; rotation, skew; a `filter`; no frame that fits | what shows of the viewport | a paint of `at` |
  | overlap, one for each surface under it | where the two show together | a paint of `at` |
  | something over it reads its backdrop (grayscale, a half-covered clip edge) | where the two show together | a paint of `at` |
  | the last two, one of them showing nothing or of unknown bounds | the same | a full paint |
  | a drag ghost that reads its backdrop | the window | any paint: each draws it |
  | the memory cap | the split surfaces and what is over them | a full paint |

  Whatever ends one of the first three damages all of `at`, so that very frame shows it.
- *Doubt.* Damage is never grown for a reason, or a page with a lasting one would repaint the window
  for every change of a HUD. When something is in doubt, `BaseFallback` builds the next frame in
  full, which judges every reason, **at most once in `BASE_FALLBACK_FRAMES` (120) frames** a window,
  however many reasons and changes there are; the full build of a refused frame counts as one
  (#3986). So a lasting cap costs one full paint in 120 frames
  and only while something over the game changes, and a cap that ended is noticed at most 120 frames
  later. Two things damage nothing and are a doubt too (`BaseFallback::note_games`): a game that
  comes or goes, and frames of another size while a reason stands that may depend on it.
  A viewport that shows nothing in the window refuses nothing (`base_reasons::refuses`).
- *What one refusal can hide.* A viewport that is refused has no region, so what lies over it is not
  asked about. If a second reason was under the first, the split is tried and refused once more
  after the first ends, and the second stands from then on.
- *Idle.* Only frames count; nothing asks for one.
- *Coming back.* `BASE_SETTLE_FRAMES` (10) frames after a paint shows that nothing refuses, the split is tried. If it
  is refused again within `BASE_FALLBACK_FRAMES` (120) frames, the next wait is twice as long, up to
  120, and the log does not repeat it.
- *Not a refusal:* a viewport cleared in a copy the frame draws something from
  (`viewport_frames::SecondPaint`: what is behind a `backdrop-filter`, the shadow raster of a
  `drop-shadow`). The frame paints and splits that viewport itself. Glass over a game used to
  refuse every split whose frame repainted its backdrop.
- *Still a refusal:* a kept `filter` raster with a viewport cleared in it, drawn again without
  painting the viewport (`viewport_frames::ViewportInRaster`).

Pins: `app/tests/base_fallback_3929_tests.rs` (which frames are layered, no GPU) and
`gpu_game_under_glass_or_in_a_filter_shows_on_every_frame_3929` (the pictures).

**Web (canvas viewport, issue #91):** the **same** `RenderSurface` + `create_render_surface()` API works on `rinch-web`, but the model is inverted — the **browser** composites, so rinch only creates and manages a `<canvas>` "viewport hole". With the `web-gpu` feature the GPU render callback draws it on rinch's WebGPU device (above, #1768); without it the **app owns the GPU context** and rinch links **no wgpu** on web.

- `handle.canvas_element() -> Option<web_sys::HtmlCanvasElement>` (wasm only) — returns the `<canvas>` after mount (populated in a post-mount microtask; `None` before). Call `wgpu::Instance::create_surface(SurfaceTarget::Canvas(canvas))` on it to render via WebGPU/WebGL. (The lazy 2D-blit CPU path — `SurfaceWriter::submit_frame` — still works and is portable with desktop; it self-disables once you claim a GPU context.)
- **HiDPI out of the box:** `layout_size()` reports **physical** px (`CSS px × devicePixelRatio`, matching desktop), rinch sizes the canvas backing store to match, and `set_resize_callback(|w, h| …)` pushes the new physical size on every resize (ResizeObserver-driven) so you can reconfigure your wgpu surface.
- **Input** (pointer/wheel/keyboard incl. **`KeyUp`**/focus) over the canvas is delivered to `set_event_handler` — rinch does not swallow it. `set_render_callback` drives a `requestAnimationFrame` loop (every frame unless `set_continuous(false)`, which stops it between requested frames).
- **Teardown** is clean: the ResizeObserver and canvas listeners are removed when the component unmounts (no leaks).
- Example: `examples/webgpu-surface-web` (rinch DOM chrome + a WebGPU triangle drawn with `set_gpu_render_callback`, the same code as `examples/gpu-surface`; `trunk serve` over localhost so `navigator.gpu` is available).

**Source files:**
- `crates/rinch/src/render_surface/` — all RenderSurface types and the registry, one module per responsibility (#3052); every item is re-exported at `rinch::render_surface::*`:
  - `mod.rs` — the surface id counter and the thread-local registry (`SURFACE_REGISTRY`, `FOCUSED_SURFACE`)
  - `handle.rs` — `RenderSurfaceHandle` and its methods (incl. the wasm32 `canvas_element` and `set_resize_callback`), the pacing rule (`draws_this_frame`, `wants_next_frame`)
  - `registry.rs` — `create_render_surface*`, video surfaces and frame sinks, `mount_render_surface`, `unregister_render_surface`, the registry queries
  - `writer.rs` — `SurfaceBuffer`, `SurfaceWriter`; `events.rs` — `SurfaceEvent`, pointers, `PinchTracker`, key data
  - `gpu_types.rs` — `TextureSource`, `GpuSurfaceFrame`, `GpuTextureRegistrar`; `gpu_frames.rs` — texture readback, `collect_texture_sources`, the atlas budget, `draw_gpu_frame`, `GpuTarget`, `forget_gpu_device`
  - `frames.rs` — `surface_route`/`SurfaceRoute`, inline-surface and compositor frame collection; `layout.rs` — layout sizes and positions
  - `callbacks.rs` — `invoke_render_callbacks*`; `dispatch.rs` — event, pointer, pinch, key dispatch and the focused surface; `redraw.rs` — the direct window redraws
  - `binding.rs` — bound elements (#2219); `component.rs` — the `RenderSurface` component
  - `web.rs` (`WebSurfaceCleanup`, the rAF loop, canvas renewal, the blit) and `web_events.rs` (`setup_canvas_events`, `setup_resize_observer`) — the wasm32 canvas path
  - tests: `compositor_routing_tests.rs` (and its GPU helpers), `gpu_element_tests.rs`, `gpu_atlas_tests.rs`, `pacing_tests_1768.rs`, `device_loss_1788_tests.rs`, `frame_release_tests.rs`, `video_surface_lifetime_tests.rs`, `focused_surface_per_document_tests.rs`; `crates/rinch/src/split_runtime_1865_tests.rs` is a child module too, kept beside the directory
- `crates/rinch-web/src/event_delegation/` (`keys.rs`, `pointer_down.rs`) — document-level keyboard/focus routing into the surface (`KeyDown`/`KeyUp`/`TextInput`, focus-clear on outside click)
- `crates/rinch/src/shell/desktop.rs` — `GpuHandle`, `WgpuRenderer::new` device injection
- `crates/rinch/src/gpu_device.rs` — `RinchGpuConfig`, `ExternalGpu`, `device_features` (desktop and web)
- `crates/rinch/src/web_gpu.rs` — the web's device (`set_gpu_config`, `set_external_gpu`, loss) and a canvas's GPU frame
- `crates/rinch/src/shell/gpu_device.rs` — the desktop's shared device slot, `gpu_handle`, its generation, device-loss detection and replacement (#1788); `shell/rinch_runtime/device_loss.rs` rebuilds the windows

**Optional device features (#2085).** `request_rinch_device` (`shell/desktop.rs`) asks for
`device_features(required, optional, adapter.features(), bgra_surface)`: the required features,
`optional & adapter`, and `BGRA8UNORM_STORAGE` for a `Bgra8Unorm` surface where the adapter has it.
A required feature the adapter lacks is an `Err` naming it, before `request_device` (which used to
report it as a generic failure); a `gpu_config` app panics on it at startup as before.
`GpuHandle::granted_optional_features()` is `device.features() & optional` (empty for
`external_gpu`). The shared paths are untouched: a later window, the DevTools window and a
`RenderSurface` reuse the one device, and `external_gpu` and the embed API never request one. The
web's device, with `web-gpu`, is rinch's too: `web_gpu::acquire` asks for
`device_features(.., bgra_surface: true)`, since the canvas format is not known before a canvas
surface exists (without the feature the app requests its own). Android's shell requests
every adapter feature but the experimental ones. Pins: `pacing_and_features_tests` (pure), and
`gpu_optional_features_follow_the_adapter_2085` (`#[ignore]`d, lavapipe in CI: a feature the
adapter has is granted, one it lacks is left out, and the same one required fails, named).
**Optional device limits (#2121).** The limits are `device_limits(required, optional, adapter.limits())`:
`required.or_better_values_from(optional.or_worse_values_from(adapter))`, so each wanted limit is clamped to
the adapter's (a maximum lowered, an alignment raised) and never below the required one; a required limit the
adapter cannot meet still fails device creation. The web's `web_gpu::acquire` uses the same function.
Pin: `optional_limits_follow_the_adapter_2121` (pure).

**Memory blocks of 4 MiB (8 MiB from #2473, now 4).** `request_rinch_device` asks for
`MemoryHints::Manual { suballocated_device_memory_block_size: 4..4 MiB }`
(`DEVICE_MEMORY_BLOCK`). With `MemoryUsage`, wgpu-hal gave gpu-allocator a range of 8 to 64 MiB,
and each block it opened was twice the last, so a window-sized app reserved far more than it
allocated. #2473 fixed the size at 8 MiB; 4 MiB, with Vello's 256-square first image atlas,
took the mem-probe `monitor` scene from 75.3–75.5 to 69.6–69.9 MiB settled (`memory-gpu.md`). 4 MiB is
gpu-allocator's smallest block, so host-visible blocks (wgpu asks half the range) are 4 MiB too,
and an allocation larger than a block is a dedicated one. Android's two device requests
keep `MemoryHints::Performance` (not measured), and `external_gpu`'s device is the app's own.
Pin: `gpu_memory_blocks_stay_at_4_mib_2473` (`#[ignore]`d, lavapipe in CI: ten 3 MiB buffers
open several blocks, none larger than 4 MiB).
- `crates/rinch/src/app_builder/` — the `App` builder (`gpu_config` / `external_gpu` in `render_options.rs`); `crates/rinch/src/shell/mod.rs` holds the deprecated shims

### Raw input (#3893)

`RenderSurfaceHandle::set_raw_input_handler(options, FnMut(&RawInput) + Send)`:
stage E1 of `docs/design/interface-threads.md`. One ordered stream, ahead of the
interface's own dispatch. It is on the interface's thread today, so a busy
interface still delays it; E4 moves the same router to the event thread.

| Piece | What it is |
|---|---|
| `raw_input/route.rs`, `route/keys.rs` | `Router`: which surface an event is for, and what each has been told. Plain data in (`Facts`, a `Place`), a list of deliveries out. No document, signal or thread-local, which is what lets E4 move it. |
| `raw_input/state.rs` | `RawSlot`, the `Send` home of the handler, its control's wishes (atomics) and the over-4-ms log. `deliver` runs handlers with nothing borrowed; `in_use()` is false until the thread's first raw handler, and nothing below runs until then. |
| `raw_input/map.rs`, `app/hit_testing/surface_map.rs` | The desktop's `Place`: each surface's shape, clips and the boxes over it, made by the hit test's walk run forwards. Remade when the hit cache's generation, the region generation or the set of surfaces changes. |
| `app/raw_host.rs` | The app's side: publishes the facts, routes an event, settles after the dispatch. |
| `shell/rinch_runtime/raw_events.rs` | The desktop shell: each winit event, uncoalesced, before the runtime acts on it. It sets `RawHost::routed`, so `handle_event` does not route again. Embed, Android and the debug server call `handle_event`, which routes for itself. |
| `raw_input/web.rs` | The page: `window` capture listeners, put in by the first handler; `Place` is the event's target, or `elementFromPoint`. Keys come from rinch-web's `keys.rs`. |

**An event's course** (desktop): `publish_raw` (facts as they are), `Router::<event>`,
the handlers, the interface's dispatch, then `settle_raw`: `apply_raw_wishes` (the
lock, handlers taken off) and a second publish. Wishes wait for the dispatch: a
lock taken before it would hold the pointer before the press gave its surface the
focus. **On the web** the lock is asked for right after the handlers, still in
the user's gesture, and a handler taken off goes at the next event, so that the
canvas's own listeners do not hear the same one. Outside an event a wish is acted on in a
timer's turn (`web::later`): nothing drains a page's main-thread queue. An embedded
context's host, which does drain it, is woken as well.

**`settle` sends differences, losses first.** The router keeps what is so apart from
what each surface was told, so a press elsewhere, a blur, an unmount and a new
handler all end things the same way: buttons up then `LockLost`, keys up then
`KeyboardLost`, then `Left`; then the gains. A new handler is told everything
from the start, and the old one nothing more.

**The ordinary handler** is not given what the raw stream carries
(`raw_carries`, `surface_is_raw`), whether or not the router told it. What the stream
has no word for stays ordinary: drags (`DragEnter` to `Drop`), and a trackpad `Pinch`
on the desktop. A surface only bound with
`bind_element` has nothing that routes to it, and keeps its ordinary events.

**The map against the hit test.** `surface_map_tests.rs` compares them point by
point. They differ in one place, on purpose: a line of text over a surface counts
whole, not glyph by glyph, and an inline element's padding does not count.

Pins: `raw_input/tests` (the router's tables), `surface_map_tests.rs`,
`shell/rinch_runtime/raw_events_tests.rs`,
`rinch-web/tests/it/pointer/raw_input_3893.rs` (Chrome and Firefox, scripted
events). Live: `examples/pointer-lock` in an isolated KWin session, Wayland and
Xwayland.

### Surface workers (#3894)

`rinch::surface_worker` (feature `surface-worker`, cfg `surface_worker` in a build with
`surface_gpu`). `steps.rs` is the same everywhere: a `SurfaceWorker` behind `dyn RunSteps`,
given steps in order; a **due** flag says whether a frame is wanted. `mod.rs` has the handle.
`FromWorker` is what a worker says; a thread-local map from id to receiver gives it to the
handle, since the raw input handler and a `Link` are `Send` and hold only the id. The
component that made the handle owns the worker (`on_cleanup` holds a strong `Rc`); with no
owner, dropping the last handle ends it.

- **Desktop** (`native.rs`): the thread waits on one condvar for steps, a request, or a
  **watcher** call from the surface's `TextureSlot`: a texture came free, the newest was read
  for the first time (`unread`, set by `publish`, cleared by `hold`), a mount, a size, a device
  that came or was given up (`GpuSlot` and `set_gpu_presenting(false)` call `device_changed`). Without a device it reports
  `NoGpu` only if there never was one or `gpu_presenting()` is false: after a loss the windows
  wait for another first. It draws when a frame is due, or the size or
  device is not the last frame's, and only if the newest texture has been read. Without that
  rule it would spin: a texture replaced unread is free at once. `pool.rs` counts textures
  alive, at most three, and every published one comes back through `take_free`, old devices'
  too. No lock is held while app code runs. A panic is caught, reported and ends it.
  `FinishAtExit` in `App::run` stops the threads and waits up to a second for a step to return,
  so the process's exit does not take the driver from under one. Not at an end that never
  returns to it: a stuck interface, or `App::run` on macOS quit from the application menu.
- **Web, page side** (`web.rs`): `Asking` keeps everything until the worker answers `Probe`.
  `CanDraw`: init, kept steps and the canvas go over (`Worker::give_object` posts the
  `OffscreenCanvas`, `ToWorker::Canvas` follows it; messages keep their order). `NoGpu` or an
  error: the worker is dropped and `in_turn.rs` runs the steps. `CanvasTaker` is how the
  surface's mount, resize and unmount reach it; a canvas that was handed over must not be sized
  by the page. A remount has a new `<canvas>`, handed over again.
- **Web, worker side** (`instance.rs`): `web_gpu`'s device state, of this instance; its settle
  hook is a thread-local `fn` set by the probe, so a build without a worker links none of it.
  Frames are the worker's own `requestAnimationFrame`.
- **In turn** (`in_turn.rs`): steps in a microtask, frames through the surface's GPU render
  callback, on demand. The pixel render callback only reports that there is no device.
- `wire.rs` is the byte codec. **A new `RawInput` variant or field goes there** (the `match` in
  `write_input` does not compile without a variant; a field is caught by `tests/wire.rs`).

### Embed API

Your game owns the window and wgpu device. Rinch runs headless — you feed it events, it produces a Vello scene.

**Enable it — the module is feature-gated and the gate is not `desktop`.** `rinch::embed` is
`#[cfg(any(feature = "gpu-renderer", feature = "embed"))]` (`crates/rinch/src/lib.rs`; `gpu` implies `gpu-renderer`).
The default features include `gpu`, so it is there by default; on `default-features = false,
features = ["desktop"]` every type below is a compile error rather than the documented behaviour. Use
`features = ["embed"]` for the headless case this section describes — it pulls in `rinch-dom`,
`parley`, `peniko`, `vello` and `wgpu` without the desktop shell — or nothing extra if you already
build with `"gpu"` or `"gpu-renderer"`.

**Key types** (all in `rinch::embed`, re-exported in prelude):

| Type | Purpose |
|------|---------|
| `RinchContext` | Main handle — `new()`, `update()`, `scene()`. Stays on the thread that made it, which becomes an interface thread with its own queue, timers and wakers (`set_waker`, #3895; `state-and-threading.md` "Interface threads"). Multiple contexts can coexist on one thread (#134): each holds its own `subscribe_signal_change` guard, and bounds signals / editor registrations / focus requests are scoped per document via `DomTree::doc_key()`. Stores/contexts are namespaced per context with a thread-global fallback (#136): `create_store` inside a context lands in that context's namespace (cleared on drop), its effects/handlers resolve it first, and lookups fall back to stores created outside any context. |
| `RinchContextConfig` | Width, height, scale factor, optional theme, and `fonts: Vec<FontData>` registered before the mount (owned or `'static`, #2101; font data, so it fills only empty generic slots, #2102). After the mount: `register_font(impl Into<FontData>)`, and `register_app_font(AppFont)` for a face that claims a generic |
| `RinchOverlayRenderer` | Renders a context's UI to a texture: `render(device, queue, &mut ctx)` (since #1866; it took `ctx.scene()` before). Its `GameViewport`s are cut out by the split compositor, exactly; a host rendering `ctx.scene()` with its own Vello gets an in-scene erase (#3927). A renderer that does not hold the context's last sliced frame (new after a device loss, or another renderer or context took a turn) has the frame painted again: the stamp check below (#1976). Draws only what changed (#3933) into a texture of its own, and writes the host's whole one from it, unless the host promised `set_texture_read_only(true)`; `repaint_all()` for one that promised and wrote |
| `OverlayCheck` | From `RinchOverlayRenderer::check_frames(device)`, never waiting (#2071). `render` calls it, so a host rendering every frame can ignore it; an event-driven host must call it, because a lost frame is the renderer's and `needs_update` belongs to the context, of which several renderers may take turns. `needs_render` stays true until a `render` succeeds (a failed slice counts, #3916); `check_again_at` until Vello's counters are in. On a lost frame `fed` goes to 0, which repaints the slices. Pin: `gpu_an_event_driven_host_gets_a_lost_overlay_frame_back_2071` |
| `GameViewport` | Component marking a transparent hole for game rendering. **Hittable by default** (#207): `wants_mouse` routes input by hit-testing the hole and walking up to `data-viewport`, so an unhittable hole makes the UI claim the mouse *everywhere*. `pointer-events: auto; background: transparent;` come from the UA stylesheet rule for `[data-viewport]` — not an inline style — so restyling the hole can't strip them, and a HUD root's inherited `pointer-events: none` can't reach it. Your own HUD controls under such a root still need `pointer-events: auto`. It also stamps **no** `data-viewport-ready`, and absence means ready, so its hole is unconditional (#186) — see the **Viewport holes** note under Rendering Backends. |
| `LayoutRect` | `{x, y, width, height}` in logical pixels |

**Host textures** (#2082, `crates/rinch/src/host_texture.rs`). `RinchContext::register_texture(_with)` stores the host's `wgpu::Texture` (a clone of the handle), its `HostTextureOptions` and its route (`Direct`: `Rgba8Unorm` + `COPY_SRC`; `Convert(view format)`: the other three 8-bit formats, or `Rgba8Unorm` without `COPY_SRC`, which need `TEXTURE_BINDING`) in `HostTextures`, by name, with a version bumped on every registration and `texture_changed`. Each Vello renderer keeps a `HostTextureImages` (the overlay renderer's own, or one the host keeps beside its Vello for `scene_with_textures`), which keeps **each context's registrations apart** (`per_context`, keyed by the context's `HostTextures::token`, an `Arc<()>` held as a `Weak`; a dropped context's images are unregistered at the next sync), so one renderer drawing several contexts in turn (#1976) registers nothing again. The context records which `HostTextureImages` its scene was painted with (`painted_with`, a per-value id) and repaints for another one, since the cached scene names that renderer's images. Before the paint, `RinchContext::install_host_textures` syncs it — a name whose texture has the same size, alpha and route keeps its `ImageData` (a swapped texture is pointed at with `vello::Renderer::override_image`, the same blob id, so the cached scene stays valid; a converted one is converted again into the same target), anything else is re-registered, a gone name unregistered, and any of those makes the next frame a full one; an `EveryRender` texture, or one whose version moved, is marked dirty for Vello's atlas (`mark_override_image_dirty`) or converted (a texel-for-texel `textureLoad` pass into an `Rgba8Unorm` texture that allows an `Rgba8UnormSrgb` view, written through that view for an sRGB source so the bytes survive the decode). The map goes to rinch-dom's `HOST_TEXTURE_IMAGES` (`paint::set_host_texture_images`) for the paint and is cleared after; `paint_host_texture` draws a `data-host-texture` element's image in its content box by its `object-fit` (initial `fill`), clipped by the inner radius, never split (#1865's `split_surface` is not offered it). `scene()` installs nothing, so it draws none. Cost with no host texture: two `is_empty` checks a render. Pins: `crates/rinch/tests/main_thread/embed_host_texture_2082.rs` (5 `#[ignore]`d GPU tests: draw-into / swap / resize / `OnChange` / unregister with `paint_frames` counts; the converted formats and both alphas on four-quadrant textures sampled at eight points; refusals and the `scene_with_textures` route; `HostTexture`'s children over the texture; one overlay renderer taking turns on two contexts with a constant `host_texture_registrations`, and two Vello renderers taking turns on one context).

**Typical game loop:**
```rust
let mut ctx = RinchContext::new(config, my_ui);
let mut overlay = RinchOverlayRenderer::new(&device, w, h, format);

loop {
    let actions = ctx.update(&events);
    game.render();
    let ui = overlay.render(&device, &queue, &mut ctx);
    composite(game_texture, ui);
}
```

**Overlay renderer ↔ context frame stamps (#1976).** The overlay's slices live in the renderer
(`SplitFrame`) with the texture, the damage in the context, and `RinchContext::overlay_frame` paints
only what changed since its last frame (#3933, `paint-and-damage.md`), so a renderer that missed
that frame would miss what it changed. Each
frame a context paints takes a stamp from one process-wide counter (`NEXT_SLICED_STAMP`, so a
stamp names one frame of one context; `0` is "none"); the renderer keeps the stamp of the frame
it holds (`fed`) and passes it in, and a mismatch paints a full frame. That covers a new
renderer (a host's device loss: the host used to call `mark_scene_dirty` itself), two renderers taking
turns on one context, and one renderer on several contexts. A failed `SplitFrame::apply` clears
the split and resets `fed`, so the next frame is full, and sets `render_owed`, so `check_frames`
answers `needs_render` until a `render` succeeds (#3916). Pins:
`gpu_a_new_overlay_renderer_on_an_existing_context_draws_the_hud_1976` and
`gpu_overlay_renderers_taking_turns_draw_their_contexts_current_frame_1976` in
`crates/rinch/tests/main_thread/embed_game_viewport_base_layer_1866.rs` (the second kills "repaint only a
never-fed renderer" and "a per-context counter").

**`update()` runs outside any open batch** (#3962). The desktop loop calls its frame
step with no batch open; a host may call `update()` from a timer or task, which rinch
runs as one. `rinch_core::reactive::outside_batch` (hidden) ends the open batch first
(effects run, hosts told, before the perf frame turns over and before `InContext`, so they
count as the caller's work), runs the step with the flag lowered, and restarts the batch
with a fresh write count, so its exit does not mark the context dirty again for the step's
own writes. `flush_pending_effects` at a few points would not do: the step's handlers and
queued callbacks would still join the outer batch, and `dirty` would be set only at its
exit. A host's own `batch` gets the same: it cannot hold effects back across an `update()`.
In an effect body or memo computation of an open batch the step stays inside it, as
`flush_pending_effects` does. `needs_update()` also asks `batch_wrote()`, for a write made
in the still open batch (not where the flush is barred: a `while needs_update()` loop
there would never end). The effects of the caller's earlier writes run inside the step,
under whatever it borrowed to call it: in a timer or batch
`n.set(1); ctx.borrow_mut().update(&[])` panics with `BorrowMutError` if an effect of `n`
borrows `ctx`. The host calls `flush_pending_effects()` before borrowing.
`scene()` does no reactive work of its own. `new()` (mount and first layout), `resize()` (a
layout) and a `process_debug_commands()` that has commands do the same (#3987): each would
otherwise lay out before the effects of writes made in it had run. `set_scale_factor`,
`set_theme` and the font calls lay nothing out, and leave that to the next `update()`. Pin:
`crates/rinch/tests/main_thread/embed_update_in_batch_3962.rs`.

**`update()` runs the desktop loop's per-frame housekeeping** (#172, #141, #331):
the cross-thread queue, `drain_polls`, the deferred-work inbox, the events, the
**caret blink** (the one timed wake — `RinchContext::next_wake()` hands an
event-driven host the instant desktop would arm `WaitUntil` with; the clock is
one per **document**, keyed by `doc_key` — `rinch-editor-view/src/blink.rs`,
#1149 — so two contexts, or a desktop window beside a context, each blink their
own focused editor; a clock is held only for a registered editor), layout, then `AboutToWait`
(transitions, animations, images, the editor overlay pass, focus requests).
`scene()` drives the inline `RenderSurface`s **in its own document** as
desktop's paint does — physical layout size, render callbacks, frames painted
inline — and skips the pass (a document walk) while the thread has no inline
surface registered, so an unchanged `scene()` stays a cache hit. The compositor path
(named `data-viewport` surfaces, video, a `GpuTextureRegistrar` texture) is the
host's to composite.

**The host drives its own input method** (#1147): `RinchContext::ime_state()`
is the focus arbiter's `ImeState { enabled, cursor_area }` — on for a focused
`<input>`/`<textarea>`, a non-read-only editor or an `on_ime` target, off
otherwise and after a host-fed `WindowFocus(false)`; the area is the painted
caret as an `ElementBounds` in the context's **logical** px — and
`take_ime_change()` answers the `ImeChange::{Enable, Update, Disable}` that
takes the host from what it last reported to that state, through the
crate-private `ImeState::change_to`, the decision the desktop shell's
`sync_ime` applies to winit. `ImeState`, `ImeChange` and its two struct
variants are `#[non_exhaustive]` (a purpose hint or surrounding text can be
added later). Composition comes back in through
`update` as `PlatformEvent::Ime`. A `wants_keyboard()` node that takes no text
wants no IME. Pins: `rinch/tests/main_thread/embed_ime_state_1147.rs`.

**A context's window requests are its host's** (#2801). `send_native_event_for`
(`shell/rinch_runtime/wake.rs`) hands an event to `testing::capture_native_event`,
then to `embed::window_requests::capture`. That takes a window request
(`WindowRequest::from_native` is `Some`) for a live context: the document
`EventFor::Sender` names, else for `Sender(None)` (`rinch::exit`) the one
dispatching, else the context being mounted (`window_requests::mounting`, which
`RinchContext::new` runs around `mount_component`, since the document has no
key before the build). `EventFor::Window` (a handle) is never a context's. A
re-render or debug command goes on as before. Requests are kept in a
`doc_keyed!` `DocMap<Vec<WindowRequest>>`, so they go with the context's
document. `RinchContext::take_window_requests` takes them. `set_window_title`
from a context's code is kept there too (`capture_title`) and not put in
`STORED_TITLE`. Then `NativeEventQueue::push` (`wake/queue.rs`) decides by
what will drain the queue (`Drainer`, #3015): `RinchContext::new` calls
`wake::note_embed_host` from `window_requests::mounting`, and in a process
where no `RinchRuntime` was made yet that makes it an embed host
(`Drainer::EmbedHost`): what was kept for a runtime is dropped, and so is
every later request from outside a context, with a `tracing::debug!`, since
nothing would drain it, except one `Exit`: an app may render offscreen through
a context and then run, and an exit asked for before or after the context
must still end that run (#3015). The queue holds at most that one exit, so an
embed-only process cannot grow it, and nothing acts on it but a run's start
(`take_exit`): no runtime drains it and no wake is sent. A runtime made later still takes over
(`note_runtime_made`, from `RinchRuntime::with_app`). Before either, events
are kept for the runtime to come (see `app-and-windows.md`, "An exit before
the run"). The crate's own unit tests drive the queue with no runtime, so its
static starts at `Drainer::Runtime` there (`cfg!(test)`). `WindowRequest` lives in
`window_request.rs` (`windowing`); `rinch::testing` and `rinch::embed` both
re-export it. Pins: `rinch/tests/main_thread/embed_window_requests_2801.rs` (a module of
`tests/main_thread/`, whose modules make no runtime, so none is ever made there).

**`wants_mouse`/`wants_keyboard` decide HUD input routing, and `wants_keyboard`
does not mean "any node is focused"** (#548). A `<button>`/`<a href>` is
focusable with no `tabindex` (issue #252's tag-implied set), so a plain mouse
click on one claims `FocusTarget::Node` exactly like Tabbing onto a custom
widget — but `wants_keyboard()` used to OR in `has_focused_node()`
unconditionally, so clicking *any* button made it answer `true` until the next
click landed off a button, and a host following the documented pattern above
("route keyboard to rinch while `wants_keyboard()`") silently stopped seeing
its own Esc/hotkeys. `wants_keyboard()` now asks
`RinchApp::has_focused_key_consumer()` instead, which follows **how the node
got focus**, not whether anything is registered (the review of #1311 caught a
first cut that gated purely on registration, which made Tab-focus on a plain
button answer `false` exactly like a mouse click — breaking Tab navigation
and Enter/Space activation of ordinary controls under the documented
pattern):

- A **mouse-clicked** plain button/link: `false` — it only ever consumes
  Enter/Space through the runtime's own activation path and does not need
  the host to give up its keyboard just because a click focused it. This is
  #548's actual repro.
- A **Tab-focused** (or programmatic `NodeHandle::focus()`-ed) plain
  button/link: `true` — matching a browser's `:focus-visible` split, read
  from [`Node::is_focus_visible`](rinch_dom::node::Node::is_focus_visible):
  Tab/`request_focus` set it, a mouse press claiming `FocusTarget::Node`
  never does (`claim_press_focus` in `app/press_targets.rs` only clears the
  *previous* node's ring on a press).
- A **registered** custom widget
  ([`FocusEntry::on_key`](crate::focus_registry::FocusEntry::on_key) via
  `register_focus_target` — arrow-key navigation, a shortcut of its own):
  `true` either way, click or Tab — the runtime can't know which keys it
  wants without seeing them.
- An open native **`<select>`** popup (`FocusTarget::Select`): `true`
  unconditionally — a separate, pre-existing gap (neither
  `has_focused_input`/`has_focused_contenteditable` nor, before or after
  #548's first cut, the generic-node check ever covered it) folded into the
  same fix, since its own arrow/Enter/Escape handling needs every key.

`RinchApp::has_focused_node()` keeps its original, broader meaning ("is *any*
generic node focused") for callers that genuinely want that question; it is
the wrong one for input routing.

**Source files:**
- `crates/rinch/src/embed.rs` — `RinchContext`, `GameViewport`; under `embed/`: `context.rs` (`new`, `update`), `scene.rs` (`scene`, host textures, render surfaces), `host.rs` (`resize`, `wants_mouse`, `wants_keyboard()`, IME), `overlay.rs` (`RinchOverlayRenderer`), `debug.rs`
- `crates/rinch/src/host_texture.rs` — host textures (#2082): `HostTexture`, `HostTextureImages`, the conversion pass
- `crates/rinch/src/app/viewports.rs` — `viewport_rect()`; `app/focus_queries.rs` — `has_focused_input()`, `has_focused_contenteditable()`, `has_focused_node()`, `has_focused_key_consumer()`, `node_is_focus_visible()` (#548)
- `crates/rinch/src/focus_registry.rs` — `wants_key_routing()`, the `FocusEntry::on_key` check behind `has_focused_key_consumer()`

**Documentation:** `docs/src/guide/game-engine.md`
