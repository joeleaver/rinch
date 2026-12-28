# Interface, event and presenter threads (#3893, #3894)

**Status:** design, 2026-12-27; every stage of [Stages](#stages) is built. The
picture can be shown from a thread of its own, the interface can run on one too, and
a surface worker draws on one from the same code on the desktop and the web. The
interface thread has not been run on Windows or macOS (E6).

Related: #3891 (a guard around configure and submit) and #3895 (several
interface threads), both merged; `windowing-layer.md` (stage 0's seam);
`split-layer-gpu-surfaces.md` (the compositor the presenter runs).

## The result

> An interface update that takes 50 ms, or never ends, does not delay a
> surface's picture or its input.

Today one thread runs the event loop, the app's signals, layout, painting and
presenting, so a long update stops all of them. This design splits that thread
in three, each step opt-in.

**What each stage gives.** "Picture" and "input" are those of a surface whose
frames come from a thread of the app's: textures through `GpuTextureRegistrar`
from P3, `SurfaceWriter` frames from P4. "Stuck" is an interface update
that never returns.

| After stage | Picture, 50 ms update | Picture, stuck | Input, 50 ms | Input, stuck | Resize, close, compositor's ping while stuck |
|---|---|---|---|---|---|
| Today | delayed | stops | delayed | stops | stop |
| P1, P2 (groundwork, free answers) | delayed | stops | delayed | stops | stop |
| P3, P4 (presenter) | **not delayed** | **goes on** | delayed | stops | stop: the event loop is the stuck thread, so the desktop may call the window unresponsive |
| E1 to E3 (groundwork, raw input types) | as P4 | as P4 | delayed | stops | stop |
| **E4 (interface thread, Linux)** | not delayed | goes on | **not delayed** | **goes on** | **resize and ping go on; close: see [Closing](#closing-and-shutdown)** |
| E6 (Windows, macOS) | the same, expected from code, not run | | | | |

**Where it cannot be given:**

1. **Software renderer.** There is no presenter: a surface's pixels are painted
   by the interface. Input is freed by E4, the picture is not.
2. **The page's thread on the web.** A DOM interface cannot leave it. A surface
   in a worker keeps its picture; its input arrives on the page's thread, so an
   interface stuck there stops the input.
3. **A surface drawn by a callback on the interface thread**
   (`set_render_callback`, `set_gpu_render_callback`). The callback is not `Send`
   and runs inside the interface's paint, in a `GameViewport` too. An app that
   needs the result draws on a thread of its own.
4. **A surface the compositor cannot split** (under a group effect or a
   transform, overlapping another split surface, or over the memory cap:
   `Refusal` in `rinch-dom/src/paint/painter_split.rs`) is drawn into the
   interface's scene and moves only with it. An app that needs the result uses
   `GameViewport`, or keeps its `RenderSurface` out of those cases.
   `SurfaceStatus` (P4) tells it which happened.
5. **GPU time.** One `wgpu::Queue` runs its work in order. An update that takes
   50 ms of CPU costs the surface nothing; an interface *paint* that takes 50 ms
   on the GPU delays every later submit, the surface's included.
6. **A device lost while the interface is stuck.** The interface rebuilds the
   device, so the picture stays at its last frame until it returns.
7. **Layer-shell windows** on the GPU renderer (panels, wallpapers and, on
   Wayland, `non_activating` overlays): they get no presenter, and an app with an
   interface thread cannot open them, without a winit fork change
   ([why, and what happens instead](#who-may-commit-a-wayland-surface)).

## What was measured

Throwaway prototypes, not merged. Linux, llvmpipe (Mesa 26.2.4), on private
displays; the machine was busy with other builds (load about 45), so the gaps are
upper bounds rather than costs. The first prototype ran a winit loop on the main
thread, a real `RinchContext` painting with Vello on a second, a thread filling
three textures on a third, and a presenter owning the wgpu surface on a fourth.

| Phase (about 1 s each) | Xvfb: presents/s, longest gap | headless KWin, own frame callback |
|---|---|---|
| Baseline | 149, 17.8 ms | 59, 20.6 ms |
| **Interface stuck, never released** | 124, 11.0 ms | 60, 18.2 ms |
| Also event thread held 1 s | 124, 10.2 ms | 60, 20.2 ms |
| 40 resizes, interface still stuck | 161, 12.7 ms | 60, 26.1 ms |
| Minimised | 123 (Xvfb has no window manager) | 0 |

- **Every present in those phases carried new surface frames under the last
  interface frame** (one interface frame, 111 to 122 surface frames on Xvfb). A
  screenshot taken while the interface was held showed the translucent interface
  box over a changed surface.
- **Three textures were enough:** the producer never found none free.
- **Input:** 1200 pointer moves sent with xdotool on Xvfb arrived at the event
  thread complete and in the order sent, 220 of them in 0.9 s while the interface
  was stuck, 6.1 ms the longest gap. Not tried on Wayland.
- **Close with the interface stuck:** the presenter joined in 0.4 ms (Xvfb) and
  1.0 ms (KWin), the window was destroyed and the loop ended.
- **No configure failed** with a lock around configure and submits (the shape of
  #3891's guard).
- **Relay prototype** (interface thread asks the event thread for a window and
  paints it with softbuffer; X11 and Wayland): window made by a round trip in 1.1
  and 4.9 ms; 500 round trips, median 11 µs (X11) and 4 µs (Wayland), worst
  0.9 ms; 107 and 110 software frames presented off the event thread in 0.9 s
  while that thread was held.
- **Compiled:** `WindowEvent`, `DeviceEvent`, `WindowAttributes` and
  `wgpu::Surface<'static>` are `Send`.
- **Browsers** (headless Chrome 159 and Firefox 162, cross-origin isolated page):
  with the page's thread blocked for 1 s, a worker's `requestAnimationFrame` loop
  on an `OffscreenCanvas` ran on, 60 callbacks, longest gap about 17 ms (callbacks
  counted, displayed pixels not checked). `Atomics.wait` threw on the page's
  thread in both. Posting a `GPUDevice` to a worker failed with `DataCloneError`
  in Chrome; Firefox had no adapter to try.

**Not run: Windows and macOS.** Everything said about them below is read from
winit's, wgpu's, softbuffer's and muda's code.

## The threads

| Thread | Owns | Never |
|---|---|---|
| **Event** (the process's main thread) | winit's loop, the real windows, the native menu, tray and hotkey backends that need this thread, file drags, the AccessKit adapter, the raw-input router | runs app code other than raw-input handlers and `on_unresponsive`; lays out, paints, configures or submits; waits for another rinch thread |
| **Interface** | signals, `RinchRuntime`, documents, layout, Vello or tiny-skia painting, the surface registry, the renderer, the device's rebuild | touches a real window directly |
| **Presenter**, one per presented GPU window | the `wgpu::Surface` after creation, its configuration, the `SplitCompositor`, the composited texture, pacing | calls a window method; waits for the interface or the event thread |
| **Surface producers** (the app's) | their textures | |

In P3 and P4 the event and interface threads are still one, as today. In E4 they
part. The interface thread calls `claim_main_thread()`: in #3895's terms it is
the *main interface thread*, which "says nothing about running the platform's
loop". Further interface threads (#3895) are embedded contexts whose output is a
surface's texture, so they need nothing from this design but the registrar.

### What the platforms force

| | Wayland | X11 | Windows | macOS |
|---|---|---|---|---|
| Event thread is the process's main thread | no | no | no (window's own thread) | **yes** |
| Make window and `wgpu::Surface` on | event | event | event | **event** (`wgpu-hal` metal `surface.rs:73-87`) |
| Configure, acquire, present on | presenter | presenter | presenter | presenter (`dimensions()` is documented safe off the main thread) |
| Raw window handle off the event thread | yes | yes | yes, `borrow_raw` | **no** (`Unavailable`), so handles are taken at creation |
| Window setters from another thread | safe | safe | posted, some `SendMessageW` | every method blocks until the main thread runs it, `id()` too |
| Software present on | interface | interface | interface | **event** (softbuffer `cg.rs:136` refuses elsewhere) |
| Menus, tray, hotkeys | any | any | menu, tray and touchpad: event | **event** |
| Blocking dialogs | interface | interface | interface | interface, which rfd has the main run loop show them for |

One layout serves all four: windows, handles and `wgpu::Surface`s are made on the
event thread and handed over. **No platform's window object is called from
another thread**, even where that is allowed, so macOS needs no special case. The
one exception is the macOS software renderer, which posts the finished buffer to
the event thread.

### Who may wait for whom

```
interface ──may wait──► event       (round trips below, bounded where possible)
interface ──may wait──► presenter   (stop, screenshot; at most 2 s)
interface ──may wait──► surface workers (at its end, at most 1 s)
presenter ──waits only──► its mailbox, the GPU driver, #3891's gate
event     ──never waits for──► interface or presenter
```

The graph has no cycle, so the threads cannot deadlock. To keep it so:

- **Mailboxes are swaps.** Each side holds the lock only to move values in or
  out. No callback, wgpu call or drop of a texture happens under it.
- **App code runs outside every rinch lock.**
- **A debug assertion** in the round-trip and join functions fails when they are
  called on the event thread while the interface is another thread.
- **Windows:** DXGI may send messages to the window's thread while presenting or
  resizing (known, not checked here). That is safe only because the event thread
  keeps pumping: it must never join a presenter.
- **The event thread takes no submit guard.** It neither configures nor submits.
  A raw-input handler must not take one: during a configure it can wait up to 1 s.

## Messages

### Event to interface

A channel plus a wake of the interface's loop, in the order winit gave them.

```rust
pub(crate) enum ToInterface {
    Window(WindowId, WindowEvent, WindowFacts), // facts as they were at this event
    Device(Option<DeviceId>, DeviceEvent),
    RawDelivered(WindowId, RawSerial),          // the next event went to a raw handler
    Wake,                                       // proxy_wake_up
    Outputs(OutputFacts),
    Lifecycle(Lifecycle),                       // surfaces may be made, suspended, ...
    MenuChosen(MenuId), TrayEvent(..), Hotkey(..),
    A11y(WindowId, A11yRequest),
}
```

Pointer moves are not coalesced in the channel: the runtime already coalesces
them, and raw handlers need each. An interface that is stuck lets the channel
grow by about 100 bytes an event; at 1000 events/s that is 6 MB a minute. After
10 000 queued events a run of moves of one pointer, with nothing between, is
merged into its last one, their deltas added.

### Interface to event

`HostCommand`, run in order in `proxy_wake_up`: a closure
`FnOnce(&mut EventSide) + Send`, through two functions.

```rust
pub(crate) fn on_event_thread(f: impl FnOnce(&mut EventSide<'_>) + Send + 'static);
pub(crate) fn ask_event_thread<R: Send + 'static>(f: impl FnOnce(&mut EventSide<'_>) -> R + Send + 'static) -> Result<R, LoopGone>;
```

`LoopGone` is answered at once when the event loop is ending or over, to a request
already waiting too, so a thread-local dropped late cannot hang. With one thread
both run at once, as today. Commands and round trips share one
queue, so `set_visible(true)` then a question about the window keeps its order.

### Interface to presenter, event to presenter, presenter to both

```rust
enum ToPresenter {              // one mailbox slot each; the newest replaces
    Ui(UiFrame),                // from the interface
    SurfaceFrame(SurfaceId),    // from any thread: the surface's slot holds a newer frame
    Os { size, scale, visible },                // from the event thread
    Vsync(PresentMode), Pace(Option<SurfaceId>),
    Commit,                     // apply state the event thread staged (Wayland)
    Composited { hooks: Arc<[FrameHook]> },     // P4; whether copies are wanted is a shared flag
    Capture(Sender<Pixels>), Stop,
}
enum FromPresenter {            // to the interface's queue
    Taken(UiSlot),              // paint the next one
    Composited,                 // a copy waits in the composited queue
    DeviceLost(Generation), Status(SurfaceId, SurfaceStatus), Ended,
}
```

`Os` comes straight from the event thread, not through the interface. That is
what keeps resizing alive while the interface is stuck.

## Calls that answer at once today

**Cached** means the event thread sends the fact with each event that can change
it, and the interface reads its own copy. It is as old as the last event the
interface has handled, so facts and events always agree.

| Call | Now |
|---|---|
| `rinch::window::{scale_factor, window_size, window_physical_size, window_focused}`; `WindowHandle::{position, size, restore, surface_kind, is_open}`; `windows()`; `current_window_*`; zoom | cached |
| `outputs`, `output`, `output_ids`, `output_tracking`; `window_roles`, `layer_shell_available`; `color_scheme`, `system_color_scheme` | cached |
| `vsync`, `presentation` | interface state; `set_vsync` posts to the presenter |
| `set_window_title`, size, position, cursor, minimise and all other setters; IME area; input region | posted |
| Move and resize drags (`drag_window`) | posted. The OS wants the press still held, so a stuck interface starts none |
| `open_window`, `open_popup` | the handle is answered at once as today (the window is made later in the loop); making it is a round trip. A [refused layer window](#who-may-commit-a-wayland-surface) closes its handle then |
| Clipboard | unchanged: it has its own thread, with blocking, timed and asynchronous forms |
| `open_url`, notifications | unchanged (worker threads); on macOS and iOS notifications are posted |
| File and message dialogs, blocking form | on the caller's thread everywhere. Posted to the event thread, the dialog's nested loop would run inside winit's handler, which then delivers nothing (Windows) or panics (macOS) at the next event. macOS: rfd has the main run loop show a file dialog, outside the handler |
| File dialogs, asynchronous form | *beginning* one is a round trip (it needs the parent's real window, and macOS begins its sheet there); its answer comes later, as today |
| Hotkey `register`, `rebind`, `backend`, `permission`, `request_permission` | round trip on macOS, the one backend that lives on the event thread; unchanged elsewhere. Dropping a hotkey is posted there |
| Tray `build`, `set_icon`, `set_tooltip`, drop | round trip on Windows and macOS: the first three have an error to return, and the drop releases the callbacks once the icon is gone. Unchanged on Linux |
| Tray `set_menu` | posted on Windows and macOS (it returns nothing); unchanged on Linux |
| `request_pointer_lock`, `request_pointer_lock_on` | round trip. The guide promises that after `Ok`, `pointer_lock()` already says `Some`, and that a refusal says why (`NotFocused`), so the desktop host cannot answer `Ok(None)` |
| `on_frame_composited` | see [below](#on_frame_composited) |
| `held_buttons::any_mouse_button_held` | round trip; used only to heal a missed release |
| `gpu_handle()`, `gpu_generation()` | unchanged (process-wide) |
| `capture_screenshot`, the debug server's screenshot | asks the presenter, at most 2 s, then an error |
| `on_close_requested` | runs on the interface; the OS is not waiting (closing means dropping the window) |

E2 found these besides, all inside the runtime:

| Call | Now |
|---|---|
| `request_surface_size` (winit says at once when it granted the size, and then sends no event) | posted. The event thread keeps a size granted at once and owes the interface a `SurfaceResized` for it (`EventHost::take_resized`) |
| `rinch::activation`'s token request; activating a window with a token | round trips: the request's serial and the yes or no are needed |
| Making a popup or a child window from the parent's raw handle | round trip; the event thread looks the parent up by id |
| Popup reposition; input region; IME requests | posted. The answer is predicted from the windowing system, whose support for each is fixed |
| Making the GPU surface | round trip |
| A window's frame position on X11 (rinch's own query) | cached, as part of `WindowFacts` |
| A file drag: reading its types, accepting it, `fetch_data_transfer` | done on the event thread as the drag's events come; the interface asks for what was learned |
| Attaching the native menu by `HWND` | round trip: whether it worked decides if rinch matches the bar's chords itself. On macOS (`init_for_nsapp`, which cannot fail) and removing it: posted |
| Windows touchpad: hooking a window, its queue of gestures | the event thread's; its relay calls `windows_touchpad::take_events` at the end of the loop's turn (E6) |

`run_on_main_thread` keeps meaning "the interface thread", which is what every
use of it means. `dialogs`, `hotkey`, `tray` and Apple's notifications never
called it for the OS's main thread: they relied on *being called* there. E2 sends
them through `on_event_thread` and `ask_event_thread`, and E3 the tray.

`shell::window::WinitWindow::raw` hands out the winit window. Called on a stand-in
it still answers the trait's methods; a cast to a platform extension fails there.

## Presenting (#3894)

### Interface frames

The painter keeps updating one texture in place, with partial frames as now. To
hand it over, the interface **copies it into a ring of three immutable
textures**, copying only the rectangles that slot lacks (each slot keeps the
damage painted since it was last written). A frame the presenter has not taken
is replaced, and its slot is free at once, so the interface never waits for a
slot.

```rust
pub(crate) struct UiFrame {
    serial: u64, generation: u64,       // the device's
    slot: UiSlot,                       // its texture has the frame's size
    base_color: Color, transparent: bool,
    split: Option<SplitSnapshot>,       // SplitFrame's Kept regions, shared textures
    layers: Vec<LayerSnapshot>,         // composite layers, as set_composite_layers
    surfaces: Vec<SurfacePlace>,        // id, its slot (Arc), rect, clip, wanted size, base or split
}
```

**Transparent interface parts over a surface** need nothing new. A `UiFrame`
carries the split's slices (`below`, `own`, `above_in`, `above_out`), which the
presenter composites with a new surface texture exactly as `compose_into` does.
Slices are immutable once published: a repainted slice gets a new texture, and
unchanged ones are shared by `Arc`.

### Surface textures and free answers

All additions; `set_texture_source`, `set_texture_source_on` and
`notify_frame_ready` keep their meaning.

```rust
impl GpuTextureRegistrar {
    /// Hand over a finished texture. Never waits.
    pub fn publish(&self, frame: SurfaceTexture) -> Result<(), SurfaceTexture>; // Err: replaced device
    /// Textures rinch no longer reads. Never waits.
    pub fn take_free(&self) -> Vec<SurfaceTexture>;
    /// Called on whichever thread freed one. Must not block.
    pub fn on_free(&self, f: impl Fn() + Send + Sync + 'static);
    pub fn is_visible(&self) -> bool;
}
pub struct SurfaceTexture { pub texture: wgpu::Texture, pub view: wgpu::TextureView,
                            pub size: (u32, u32), pub generation: u64, pub token: u64 }
```

**The newest texture belongs to the surface, not to the presenter.** Each surface
has a slot, shared by its handle, its registrars and the frames that place it.
The slot keeps the newest texture until another replaces it. Everyone who reads
it (the presenter, an in-line composite, a read-back, an interface paint that
draws it in its scene) takes a *hold* from the slot: a counted reference, kept
until the submission that reads the texture has been made.

**A texture is free when it has been replaced and no hold on it is left.** One
replaced before anything read it is free at once. No wait for the GPU is needed:
one queue runs submissions in order, so whatever the producer submits next runs
after the last read. `token` is the app's own number. A texture given through
`set_texture_source` never appears in `take_free`, but it does replace a
published one.

**One `on_free` callback a surface.** It is not called from inside itself: what its
own `publish` frees is there for `take_free` when it returns, since two textures
would otherwise free each other without end. After the last handle is dropped and
the textures the slot had have come back, it drops the callback, which may own a
registrar. A texture published after that is dropped and not handed back: otherwise a
producer that goes by its free textures would never run out of them, nor learn that the
surface is gone.

| Event | The newest texture | Textures already replaced |
|---|---|---|
| Hide, then show | **stays in the slot, not free**; the new presenter shows it | free when the old presenter has dropped its holds |
| Unmount, or the window closes | stays: the app may mount the handle again, as today | the same |
| The last `RenderSurfaceHandle` is dropped | free once the presenter's current `UiFrame` no longer places it either | the same |
| The device is replaced | free, with its old generation, to be dropped | the same |

So a producer that publishes only when something changes need not publish again
after a hide, an unmount or a new window. It must after a lost device, as today.
A new presenter needs no special start: its first `UiFrame` places the surfaces,
and it takes the newest texture from each one's slot.

`publish` and `take_free` take only the slot's lock, for a swap; the presenter
takes a hold under it and lets go of the lock before using wgpu. The
read-back (`readback_on`, `render_surface/gpu_frames.rs`) takes a hold too, where
before P2 it kept the texture locked while it waited for the GPU. The hold ends when the copy is submitted, not when the lock is released: until
then the texture counts as in use, though it may have been replaced. It need not
last through the wait for the mapped buffer.

A producer that writes one texture over and over and calls `notify_frame_ready`
still works: the presenter shows its content as of the composite.

### Pace

- **No pacing surface named:** anything new is presented at the next opportunity,
  limited by vsync.
- **`RenderSurfaceHandle::set_pace(true)`** (also a prop on `GameViewport` and
  `RenderSurface`): the presenter wakes for that surface's textures. Other
  surfaces and interface frames ride along with its next one. If it has published
  nothing for 100 ms, everything presents as if none were named, until it
  publishes again. The last surface named in a window wins.
- **Wayland:** the rule of `frame_pacing.rs` stays (`Auto`: use a frame callback
  only where the compositor lacks `wp_fifo_v1`). The callback is the presenter's
  own, requested on its own `wayland-client` queue before each present. It waits
  for it with `poll` on the connection and a wake descriptor, so a stop or resize
  interrupts it. winit's `pre_present_notify` is not used by a presented window.
- **Interface frames:** the interface paints its next frame after `Taken`, or at
  once if the presenter is parked and the window visible. This replaces the pacing
  it got from blocking in present. Animation clocks keep reading time as now.

### Size

The presenter always configures to the size **the event thread** last reported,
on every platform. A swapchain of another size would be stretched on Wayland with
a fractional scale (winit has already set the viewport's destination) and refused
or stretched elsewhere.

- The old interface frame is drawn 1:1 at the top left; the uncovered part shows
  the window's base colour. Surfaces stay in their last laid-out rectangles.
- **A new size alone does not present at once.** It waits for the next interface
  or surface frame, or 100 ms. So a resizing window without a busy surface shows
  no strip, and a busy surface never waits.
- **Interface and surface agree by size.** `SurfacePlace` carries the wanted
  pixel size. While the newest texture has another size it is scaled to the slot.
  Nothing waits for the producer. **The split compositor does not do this by
  itself:** it samples with the slice's stored `extents` and `device_from_image`,
  and today a texture of another size makes the interface repaint
  (`SplitFrame::stale_ids`). The presenter cannot wait for that, so for a texture of
  `new` pixels under a slice made for `old` it uses `extents = new` and
  `device_from_image · scale(old.w / new.w, old.h / new.h)`. The interface still
  repaints when it can, which gives the exact picture again.
- One commit may fall between winit setting a new Wayland viewport and the
  presenter reading the new size; that frame is scaled by the resize step. Accepted.
- **#3891's `configure` answering `false`** means no frame may be acquired. The
  presenter tries again every 20 ms and presents nothing meanwhile. This happens
  only when a thread submits without the guard.

### Hidden and sleeping windows

**A hidden window has no presenter.** `hide_window` destroys the OS window
(`main_window/appearance.rs`), because `set_visible(false)` does nothing on
Wayland. So hiding is `Stop`, `Ended`, then destroying the window, and showing
makes a new window, `wgpu::Surface` and presenter; the renderer is kept, as today
(`parked_renderer`). Where the interface is the event thread the old window waits
for `Ended` in a list of closing windows, and a show meanwhile does not wait for
it.

Hiding does not touch the surfaces' slots. The old presenter drops its holds before `Ended`; the
newest textures stay, and the new presenter shows them. A frame painted while
hidden (`prepare_current_window`) finds them too. A texture published while the
window is hidden replaces the newest one, and the replaced one is freed by a timer
on the interface, at the rate below. The same timer serves an unmounted surface.
`is_visible()` is false for both, and before a window's first paint of the surface.
What still waits is freed at the first paint that shows the surface again.

**A minimised or occluded window** keeps its presenter. The event thread reports
the state straight to it, and it parks. While parked:

- newest-wins still holds, and a replaced texture is free, but at most one a
  second is freed, so a producer waiting for free textures slows down instead of
  spinning. `is_visible()` lets it stop. (From P3: with P2 alone such a window
  counts as shown.)
- the interface gets no `Taken`, so animations stop as they do today.
- on waking it presents the newest of everything at once.

A compositor that hides a window without saying so stops the frame callback (or
the fifo barrier); the presenter then waits on that alone, which blocks nobody.

### A lost device

The presenter stops acquiring, reports `DeviceLost`, and drops its holds and
textures of that generation. The interface rebuilds as today
(`rinch_runtime/device_loss.rs`). The old presenter ends first, dropping its
surface, since a window can have only one. The new `wgpu::Surface` is made on the
event thread and handed to a new presenter. Textures and frames of the old
generation are refused by number. Producers learn through `gpu_generation()` as
today. A slot gives up its newest texture when that is of a replaced device, mounted
or not, so all of a producer's textures come back from `take_free` with the old
generation and can be dropped. The surface is empty until the producer publishes on
the new device.

### Who may commit a Wayland surface

With explicit sync, a commit from another thread landing inside the driver's own
present can carry a buffer without its sync points, or the reverse. Both are
protocol errors (`linux-drm-syncobj-v1`: `no_buffer`, `no_acquire_point`), which
end the connection. So **once a window has a presenter, only the presenter
commits its `wl_surface`.**

In the pinned winit fork (`f18ecc9`), winit commits a window's own surface after
making it in two cases:

- **`set_input_region(.., commit: true)`** (`window/common.rs:313`), which rinch
  calls when the region's mode changes (`rinch_runtime/input_region.rs:65`) and when
  a staged region gets no present (`commit_input_region`). A window with a
  presenter always passes `commit: false`, then sends the presenter `Commit`. The
  presenter calls `wl_surface.commit` between two presents, or lets its next
  present do it. This is part of P3.
- **Layer-shell windows**, from many places: the setters (`window/mod.rs:515`,
  `window/state.rs:587`, `:595`) and winit's own handling of a configure and of size
  markers (`layer_step`, `window/state.rs:651`), which runs on the event thread
  whenever the compositor likes. rinch cannot order those against a GPU present on
  another thread. So a layer window on the GPU renderer must be presented on the
  event thread, or not exist.

**Which windows are layer windows.** Those for which `uses_layer_shell`
(`shell/layer_shell.rs`) says so: on Wayland, `wayland_layer`,
`wayland_layer_shell: Some(true)`, and **`non_activating` overlays**, unless they
set `wayland_layer_shell: Some(false)`. Where the compositor has no layer shell
(GNOME) they become toplevels, as today, and count as toplevels below.

**With the presenter thread (P3, P4)** a layer window works as today: it is
presented in line, on the event thread, and that is logged once. The choice is made
for each OS window when it is made, from the role it got (`surface_kind_of`).

`set_current_window_layer` can turn a toplevel into a layer window. Today
`set_layer_surface` hides and shows it in one call. A window with a presenter does
it in steps: send `Stop`; on `Ended` destroy the old window; then make the layer
window, in line. The event loop does not wait meanwhile. A second call only replaces
the stored configuration, and a hide cancels the making. If `Ended` has not come in
2 s, the old window is leaked as in [Closing](#closing-and-shutdown) and the new one
is made. On a hidden window the configuration is stored, and the next show makes a
layer window without a presenter.

**With an interface thread (E4)** a layer window on the GPU renderer is
**refused**. It must not become a toplevel instead: a wallpaper or panel would
cover the desktop. The refusal applies when `uses_layer_shell` is true, the
compositor offers the layer shell, and the window would try the GPU: the build has
`gpu-renderer` and `tries_gpu(resolved(), gpu_init_installed())` says so
(`shell/renderer.rs`). `resolved()` alone is not enough: with an app's own GPU setup
(`external_gpu`, `gpu_config`) a request for `Software` still presents on the GPU, and
a build without `gpu-renderer` resolves to `Auto`. An `Auto` that would fall back to
software is refused too, so the answer is the same on every machine. Layer windows on the software renderer are made
(E5; E4 refused them too). One function decides, before any OS window is made:

| Asked through | What happens |
|---|---|
| The main window's props, also with `visible: false` | `try_run_on_interface_thread` returns `RunError::Unsupported` (a new variant); `run_on_interface_thread` logs it and exits with status 1, as `App::run` does with a `RunError` |
| `open_window`, the `Window` element | The handle is returned as today. When its turn to be made comes, the window is not made and its content is never built: an error is logged, and `window_handle::note_closed` runs. So `is_open()` turns false, it leaves `windows()`, `on_closed` runs once where there is one (the `Window` element), and `on_close_requested` is not asked. This is what `refuse_stale_output` (`open_windows.rs`) does today for an output that is gone |
| `set_current_window_layer`, `WindowHandle::set_layer` | An error is logged and nothing else changes: the window stays the toplevel it is, shown or hidden. The check comes before the configuration is stored, or the next show would make a layer window, and before the check for an output that is gone, which closes the window |

The error names the window, the reason and the ways out: `App::run`,
`App::renderer(Renderer::Software)`, and for an overlay
`wayland_layer_shell: Some(false)` (a toplevel, which can take the keyboard) or
`App::prefer_x11(true)`.

`window_roles().layer_shell` answers `false` wherever layer windows are refused, since
a window that asks for a layer surface does not get one. An app that asks first, as
the docs of `window_roles` tell wallpapers to, then opens nothing. The refusal itself reads the compositor's own
list, not this answer.

Lifting the limit takes a fork change that leaves the commit to rinch; it is a
follow-up, not a stage.

Viewports and window geometry set by the event thread are state that the
presenter's next commit applies. An input region staged for a frame (#2741) is set
on the event thread when the presenter reports that frame `Taken`, followed by
`Commit`, so it takes effect with that frame or right after it.

### `on_frame_composited`

Its handlers (`composited_frame.rs`) are `Rc` closures in a thread-local, called on
the interface thread with each composited frame just before its present. On the
presenter's thread that list is empty, so a recorder would silently stop. Instead:

- **The presenter knows whether a handler is registered** from a shared flag, which
  each presenter of the main window gets at its start, so a hide and show
  keeps the handlers. Other windows' presenters get none: only the main window hands
  frames over today (`hands_over_frames`).
  With no handler nothing is copied.
- **The frame comes back through a queue.** The presenter copies each composited
  frame into one of three textures, puts it in a small queue both threads can
  reach, with its size, format, alpha kind and device, and sends `Composited` as a
  wake. The interface takes the frames out one at a time, in order, and calls the
  handlers with each. This is after the present and not before it.
- **A copy is never overwritten while a handler uses it.** A copy the interface has
  taken is in use until the handlers have returned and their `encoder` has been
  submitted. If no copy is unused, the presenter takes back the oldest one *still in
  the queue*, drops that frame, and a counter says so. The interface has at most one
  taken, so there is always one to use, and the presenter never waits.
- **At the end** (`Ended`) the interface delivers what is still queued. After a lost
  device it drops it.
- **An added `Send` form,** `on_frame_composited_on_presenter`, runs on the
  presenter's thread before the present and misses none (P4). Its handlers are the
  `hooks` of the message. Without a presenter it runs where the other does.

### Software renderer, embedding, Android

The software renderer has no presenter; `presenter_thread(true)` logs once and
changes nothing. In E4 it presents on the interface thread. The event thread may
still commit the same `wl_surface`: for an input region, and in winit's own code for
a layer window (E5). That is safe here, unlike on the GPU: shared-memory buffers
carry no sync points, so no commit can part a buffer from them. At worst such a
commit shows a finished buffer a moment before the interface's own commit gives its
damage. On Wayland its frame callback (`shell/soft_pacing.rs`)
comes today from winit's `pre_present_notify`; posted to another thread, that
request could miss the commit it belongs to. So with an interface thread the
monitor's interval paces it, as on X11. `RinchContext` hosts present for themselves. Android keeps its
own loop. All three are out of scope.

## The interface thread (#3893)

### Entry point

```rust
fn main() {
    rinch::run_on_interface_thread(|| App::new(app).title("Editor").size(1200, 800));
}
pub fn run_on_interface_thread<F, M>(build: impl FnOnce() -> App<F, M> + Send + 'static);
pub fn try_run_on_interface_thread<F, M>(build: ..) -> Result<(), RunError>;
```

The closure runs on the new thread, so components, menus and captured state need
not be `Send`. `App::run` is unchanged. The interface thread gets a 16 MB stack
(the prototype's; main threads have 8 MB or more). It implies the presenter for
GPU windows.

### How the runtime moves

`RinchRuntime` stays as it is and runs on the interface thread. It takes winit's
`Window` and `ActiveEventLoop` as **trait objects**, so it is given stand-ins:

- `HostWindow: winit::window::Window`: getters answer from `WindowFacts`, setters
  post. `FakeOsWindow` in `rinch_runtime/fake_os_window.rs` shows the trait can be
  implemented outside winit.
- `HostLoop: ActiveEventLoop`: about a dozen methods are used. `create_window`
  is a round trip that also makes the `wgpu::Surface`; `set_control_flow` becomes
  the interface loop's own timeout; `exit` starts the shutdown below.
- Casts to platform extension traits do not work on a stand-in. Each of them moves
  into an `on_event_thread` closure (E2). One is left: softbuffer keeps an
  `Arc<dyn Window>` and takes the raw handles itself, so E4 must give the software
  renderer handles taken on the event thread.
- `Window` and `ActiveEventLoop` have methods with default bodies, which a stand-in
  would answer wrongly without a compile error. The lists in
  `event_host/{window_tests,loop_tests}.rs` are compared with the stand-in's source; a winit bump
  must be read for new ones.

`request_redraw` is local to the interface loop: a flag, delivered as
`RedrawRequested` once the presenter has taken the last frame.

Reading `WindowFacts` costs several round trips to the X server, so the relay must
read them for the events that can change them, not for each pointer move.

On the event thread a small `Relay: ApplicationHandler` updates `WindowFacts`,
sends `Os` to the presenter, runs raw input, and forwards the event. When
`windowing-layer.md`'s stage 0 lands, `ToInterface` takes its event types and the
stand-ins become the seam's traits; neither has to wait for the other.

### Raw input

```rust
impl RenderSurfaceHandle {
    pub fn set_raw_input_handler(&self, options: RawInputOptions,
                                 handler: impl FnMut(&RawInput) + Send + 'static) -> RawInputControl;
}
pub struct RawInputOptions { pub keys: RawKeys, pub focus_on_press: bool }
pub enum RawKeys { None, Shared, Exclusive } // Exclusive: the interface does not act on them
#[non_exhaustive] pub enum RawInput {
    PointerMoved { at: (f32, f32), .. }, Motion { delta: (f64, f64) },
    Button { .. }, Wheel { .. }, Touch { .. },
    Key { code, key, text, repeat, pressed, modifiers },
    KeyboardGained, KeyboardLost, LockGained, LockLost, Entered, Left, Resized { .. },
}
#[derive(Clone)] pub struct RawInputControl { /* Send + Sync */ }
impl RawInputControl { pub fn request_lock(&self); pub fn release_lock(&self); pub fn remove(&self); }
```

Every value is plain data. The handler runs on the event thread, returns nothing
and must not block; one that takes over 4 ms is logged once.

- **One stream, one order.** Focus and lock changes are applied on the event
  thread and delivered to the same handler between the events they separate.
  Before `KeyboardLost` rinch releases the keys the surface holds, before
  `LockLost` its buttons; a key held through the end of a lock stays held, as the
  keyboard is still the surface's.
- **Where it goes.** After each layout the interface publishes the surface's
  rectangle, clip and *holes*: every box above it that the interface's own hit test
  would find, a transparent one too, so that a press is never both the surface's
  and a button's (`app/hit_testing/surface_map.rs`, the hit test's walk run
  forwards; `input_region.rs` answers another question, what is painted). The
  event thread routes by the last map published. From press to release the pointer
  belongs to whoever got the press. While locked, all motion and buttons go to the
  surface. In a browser the page itself is the map.
- **Keyboard.** With `focus_on_press`, a press on the surface gives it the
  keyboard **at once** on the event thread, and the interface's focus arbiter
  follows. Otherwise the arbiter decides, once it has handled the press, and
  posts. A press elsewhere, window blur
  and a removed surface take it away at once, so a stuck interface can neither
  hold the keyboard nor withhold it.
- **Pointer lock.** `request_lock` goes straight to the event thread. Escape and
  blur release it there; the interface is told through `pointer_lock_changed`.
  The Escape that ends a lock is not delivered as a key.
  `request_pointer_lock_on` from the interface still works.
- **The interface still sees the events**, marked `RawDelivered`: it updates hover
  and focus, but does not call the surface's ordinary `SurfaceEvent` handler for
  them, nor act on exclusive keys.
- IME text goes to the interface only. IME is off while any surface has the
  keyboard, raw or not, as it was before raw input.

In one-thread mode (E1) the same router runs in front of the runtime's own
dispatch, so an app can move to it before E4. There, `request_lock` acts after the
interface has had the event the handler asked in: a lock taken before a press's
dispatch would hold the pointer before the press gave its surface the interface's
focus. (A browser grants a lock only inside the user's gesture, so there it acts at
once.) How it is built: `docs/internals/game-engine.md`, "Raw input".

### The rest of the shell

- **Native menus.** `Menu` holds `Rc` callbacks. The interface turns it into a
  `Send` plan (ids, labels, shortcuts, enabled, checked) that the event thread
  builds with muda and keeps by key; callbacks stay on the interface, found by id
  as before. The ids are rinch's own, one counter for the process, never reused.
  Check marks, moved before E3 by an effect on the muda item, are posted
  `set_checked`s.
  The DOM menu bar is unaffected.
- **Drag and drop.** DOM drags are the interface's own. The event thread accepts a
  file drag and asks for its files as the events come, as an app with one thread does,
  and passes the events on. A stuck interface gets the drop when it runs again.
- **IME.** The area and purpose are posted. The OS's question "where is the caret"
  is answered from winit's stored area.
- **Accessibility.** The adapter lives on the event thread; the interface posts
  tree updates. Requests already arrive as messages, and the first tree is already
  asynchronous. Assistive tools see the last tree while the interface is stuck.
- **Windows' nested loop** in a move or resize drag keeps dispatching window
  messages. `wake_up` is a `PostMessageW`, so posted commands and round trips run
  inside it. Today everything rinch does shares that thread; here only the relay
  does.
- **Debug server and DevTools** run on the interface thread, so they do not answer
  while it is stuck.

### Closing and shutdown

Normal close, started on the interface (after `on_close_requested`):

1. Send `Stop`; the presenter drops its swapchain and `wgpu::Surface`, then
   reports `Ended`. The interface waits at most 2 s.
2. Drop the document, the renderer and the stand-in window.
3. Post "destroy the window"; the event thread drops the real one.
4. After the last window the interface loop returns, its thread-locals drop, and
   the event thread exits its loop and joins the finished thread.

The surface goes before the window, always. If a presenter does not end in 2 s
its surface and window are leaked, hidden, and an error is logged. In P3 and P4,
where the interface *is* the event thread, there is no wait: the window is hidden
where the platform can, and destroyed on `Ended`, so Windows' message pump keeps
running.

**A stuck interface never answers `CloseRequested`,** and the desktop will not
offer to kill the app, because the event thread still answers its pings. So the
event thread keeps the time of the first unanswered request. A second request 5 s
or more later calls `App::on_unresponsive(impl Fn() -> Unresponsive + Send)`,
which answers `Wait` or `Exit`; the default is `Exit`. `Exit` stops the
presenters, hides the windows and ends the process with status 1 without joining
the interface thread. See [Decisions](#decisions).

A panic on the interface thread ends its loop: the event thread closes the
windows and resumes the panic, so the process ends as it does today.

## On the web

From the study posted on #3891 and the checks above:

- A DOM interface stays on the page's thread, and one `GPUDevice` serves one
  thread. So there is no interface thread, no presenter and no guard on the web.
- `presenter_thread`, `set_pace` and `publish` exist there and do the natural
  thing: a texture published is drawn to the canvas and free at once. (As built, the
  registrar and its calls are desktop-only: see the surface worker below.)
  `run_on_interface_thread(f)` runs `f` on the page.
- Raw handlers run on the page's thread and may not wait, which is why `RawInput`
  is plain data, the handler returns nothing, and all mailboxes the handler can
  reach are swaps.

**A surface on its own thread, from one piece of code** (stage W1, built as
`rinch::surface_worker`, feature `surface-worker`):

```rust
pub trait SurfaceWorker: Sized + 'static {
    type Init: WorkerMessage; type Message: WorkerMessage; type Reply: WorkerMessage;
    fn start(init: Self::Init, cx: &SurfaceWorkerContext<Self::Reply>) -> Self; // on its own thread
    fn input(&mut self, input: &RawInput) {}
    fn message(&mut self, message: Self::Message) {}
    fn frame(&mut self, frame: &GpuSurfaceFrame<'_>) -> Next; // one step, then returns
}
let worker = SurfaceWorkerHandle::<MyWorker>::new(init);
RenderSurface { surface: worker.surface() }
```

- **Desktop:** a thread with a pool of three textures, `publish` and `take_free`
  run by rinch.
- **Web:** a worker made as `rinch::worker` makes one (a second instance of the
  module, messages as bytes), with an `OffscreenCanvas` and its own device. It
  needs neither shared memory nor cross-origin isolation.
- **Where workers cannot draw:** the same steps run in turn on the interface's
  thread. (In the browser; on the desktop a window without a GPU draws none, and
  the app is told.)

**What the code changed in the design:**

- `start` gets no GPU. A surface can wait for a device, lose it or never have one,
  and still has input and messages to hear; and pipelines have to be made again
  after a loss anyway, so `frame` makes them whenever `generation` is new. That is
  one place instead of two.
- `start` gets a context to reply, ask for a frame and lock the pointer, and there
  is a `Reply` type: a score or an error has to reach the interface, and an
  associated type cannot be added later without breaking every worker.
- The surface is `worker.surface()`, not a field of `RenderSurface`: everything
  else a surface does (status, pace, a key handler) works as it is, and the
  component's props stay the same.
- A frame is drawn once the last one was **read**. With `publish` and `take_free`
  alone a texture replaced before anything read it is free at once, so a loop over
  them draws as fast as it can.
- The web's worker is asked first whether it can draw, and gets the init and the
  canvas after its answer: a canvas handed over cannot be taken back.
- The registrar stays desktop-only: the web's canvas has no textures to publish, and
  a surface worker is the way to a thread there.

The worker is constructed on its thread because wgpu objects are not `Send` in
wasm builds with atomics. Whether rinch compiles with `+atomics` has not been
tried, and this does not need it.

## Opt-in or default

**Opt-in, both.** `App::run` stays one thread and `App::presenter_thread(bool)`
defaults to off. The presenter costs up to three interface-sized textures (4K:
about 32 MB each) and a copy of the damage per frame. An interface thread changes
which thread app code runs on, which breaks apps that call main-thread platform
APIs themselves. Reconsider the presenter as default after a release in use.

No stage changes an existing public signature, and none moves the wgpu or winit
version or their pins.

## Stages

**#3894 comes first.** It is useful alone, it is the part wanted first, and #3893
needs it: with the interface off the event thread, winit's `RedrawRequested` can no
longer pace painting. Nothing in the code argues for the other order.

```
P1 ─► P3 ─► P4 ──────────────┐
P2 ─► P3                     ├─► E4 ─► E5
E1 ──────────────────────────┤      └► E6
E2 ─► E3 ────────────────────┘
E1, P2 ─► W1
```

**In parallel:** P2, E1 and E2 can start now. P1 starts when #3891 has merged (it
moves the code that calls #3891's `configure` and `submit`). P1 and E2 both touch
`rinch_runtime/paint.rs` and `lifecycle.rs`, and P1 and P2 both touch
`present.rs` and `paint/gpu.rs` (P2 only to
carry holds), so whichever lands second merges `develop` first. E4 also waits for
#3895.

Each stage is one PR (E4 and E5 may be two), adds to `docs/internals/` and the
guide, and leaves every perf baseline unchanged unless stated.

### P1. Separate painting from presenting, on one thread

- **Files:** new `shell/presenter/{mod,surface,ui_frame,present}.rs`; `shell/desktop/
  {mod,present,paint,partial_frame}.rs`; `rinch_runtime/paint.rs` and `paint/gpu.rs`;
  `split_frame/{mod,snapshot}.rs` (a `SplitSnapshot` of `Arc`ed slices).
- **What:** `WindowPresenter` owns surface, configuration, compositor and
  composited texture. The renderer produces a `UiFrame`; `present(UiFrame)` is
  called in line. An in-line frame holds clones of the renderer's texture handles: no
  ring, no copy.
- **As built:** `UiFrame` holds what compositing reads today: the UI texture, the
  base colour, both kinds of layer and the `SplitSnapshot`. The serial, generation,
  ring slot, scale and `SurfacePlace`s come with P3, which reads them. The renderer's
  unsubmitted encoder (a partial frame's copies) goes beside the frame, in a
  `FrameWork`, because the composite must share its submission (#2688); `present`
  answers with the submission that ended the frame, for the renderer's frames in
  flight. The snapshot's slices never change once made, but the uploaded video
  frames in it (`pixels`) are textures the renderer writes again in place, so P3 has
  to give those a ring or upload them in the presenter.
- **Tests:** the existing split oracle, presented-texture and pacing tests, all
  unchanged; a compile-time check that `UiFrame` is `Send`, with no lifetime.
- **Done when:** no call on a desktop window's `wgpu::Surface` is left outside
  `shell/presenter/`, which a test checks. The event thread makes the surface
  (`event_host::platform::gpu_surface`, E2); `gpu_submit.rs` (the shared configure,
  #3891), Android and the web keep their own calls.
- **API or version change:** none.

### P2. Free answers from the registrar

- **Built.** `docs/internals/game-engine.md`, "Published textures and free answers".
- **Files:** `render_surface/{gpu_types,gpu_frames,frames,handle,registry,redraw}.rs`,
  new `render_surface/texture_slots.rs`; `rinch_runtime/paint/gpu.rs` and
  `shell/desktop/{mod,construct,platform_renderer,paint}.rs` (the renderer keeps a
  `GameViewport`'s hold, for its layer and its split base alike, until the presenter
  has submitted the composite, also when the present is held).
- **What:** the slot and its holds; `publish`, `take_free`, `on_free`, `is_visible`,
  working with today's in-line present; the read-back without the lock. **Usable by
  itself:** an app can keep two or three textures safely from any thread.
- **Tests:** a replaced texture is free only after the last submit that reads it;
  one replaced between a read-back's hold and its submit is not free yet; replaced
  unseen is free at once; **one texture published, then hide and show, or unmount and
  mount: it is never reported free and is drawn again**; dropping the last handle
  frees it; old generation refused, and the newest returned after a loss; `on_free`
  may call `publish`; hidden windows free one replaced texture a second; the four
  calls from another thread.
- **Done when:** `examples/gpu-surface` runs a three-texture producer.
- **API:** additions only, on the desktop's GPU renderer.

### P3. The presenter thread

- **Files:** `shell/presenter/{thread,mailbox,ui_ring,pacing,size}.rs`;
  `app_builder/window_options.rs`;
  `rinch_runtime/{lifecycle,window_events,device_loss,input_region}.rs`;
  `rinch_runtime/main_window/{appearance,layer_surface}.rs` (hide, show, a new
  role); `render_surface/{frames,gpu_types,redraw}.rs`; `split_compositor.rs`
  (sizes); `composited_frame.rs`; `shell/frame_pacing.rs` (the callback queue).
- **What:** `App::presenter_thread(true)` for toplevel windows on the GPU
  renderer, opaque or transparent. Size, hiding, loss, input
  regions, `on_frame_composited` and closing as above. Popups,
  overlays and layer windows stay in line; a toplevel that becomes a layer window
  ends its presenter first. `RenderSurface` textures from a
  registrar take the split route instead of today's CPU read-back
  (`render_surface/frames.rs::surface_route`).
- **This is the first stage with the result,** for the picture.
- **Tests:** with a fake target (no GPU, landing tier): mailbox order, ring damage,
  size rules, minimised, hide then show before `Ended`, stop during each wait, no
  `commit: true` from a window with a presenter; a surface that published once is in
  the new presenter's first frame after a show; `set_current_window_layer` makes the
  layer window only after `Ended`, and without a presenter; a composited copy held by
  a handler is not written while more than three frames pass, and the drops are
  counted; a handler registered after the presenter started, and one kept over a hide
  and show, get frames. On lavapipe under Xvfb: the [stuck
  test](#the-test-of-the-result), picture half; pixels equal to in-line presenting; a texture of
  another size fills its slot with no interface repaint; a composited-frame handler
  gets every frame of a slow run.
- **Done when:** those pass, and by hand on KWin and sway through
  `scripts/isolated-session.sh`, with a resize and a minimise.
- **Counters:** the ring's copy gets its own, `0` when off.
- **API:** additions only.
- **Built.** `docs/internals/game-engine.md`, "The presenter thread". Different from the
  plan above:
  - The files: the option is in `app_builder/render_options.rs`; the runtime's side is in
    `rinch_runtime/{presenting,closing}.rs` and `shell/presenter_choice.rs`; the
    Wayland callback queue is `shell/presenter/wayland.rs`, woken by a pipe.
  - A `UiFrame` has no `size` or `scale`: its texture has the size, and nothing the
    presenter does needs the scale.
  - A surface's slot counts the frames that place it, so that a closed surface's newest
    texture stays until none does.
  - While a window is minimised or occluded the presenter frees the waiting textures, not
    the interface's timer, or a stuck interface would stop a producer for good.
  - A texture of another size is stretched and the interface is asked to repaint as well.
  - The first texture of a surface still takes an interface paint, which gives it its
    place. So does one of a surface that is drawn in the scene.
  - A registrar's `RenderSurface` texture that Vello's image atlas could not take
    (another format, no `COPY_SRC`, too large) is still read back.
  - Ending the process waits for a presenter, 2 s at most: its thread uses the driver,
    which must not be torn down under it.
  - A panic on the presenter's thread is resumed on the interface thread, so the app
    ends as with any other panic.
  - A new surface after a lost device is tried again until the old presenter has ended;
    if it does not in 2 s, the window is leaked and made again.

### P4. Pace, status, remaining windows (built)

- **Files:** `shell/presenter/{pacing,uploads}.rs`,
  `render_surface/{component,writer,frames}.rs`, `split_frame/mod.rs`,
  `rinch-dom/src/paint/surface_frames.rs`, `app/render_surfaces.rs`,
  `rinch_runtime/paint/gpu.rs`, `composited_frame.rs`,
  `rinch_runtime/{popups,debug}.rs`.
- **What:** `set_pace`, `SurfaceStatus { Presented, InScene(reason), Hidden }`,
  popups, overlays that are not layer windows, screenshots,
  `on_frame_composited_on_presenter`.
- **CPU frames** stop depending on the interface too. The presenter reads the newest
  frame from the surface's own buffer, which like a texture slot outlives a hide, and
  uploads it when its serial is new. The work:
  - *Video and `GameViewport`* are split already. `upload_split_frames` moves to the
    presenter.
  - *A `RenderSurface` fed by a `SurfaceWriter`* is not: `paint_surface_frame`
    offers only GPU images to `split_surface`, and paints CPU pixels in line. In a
    window with a presenter it must offer the CPU frame too, with its size and
    `straight_alpha: true`. If
    refused, it is painted in line as today. Once split, a new frame is no damage
    (`paint/gpu.rs` marks every collected one today); a new size is, so that the
    slice is made again.
  - `SurfaceWriter::submit_frame` copies the pixels while holding the buffer's lock.
    It must fill a spare buffer first and swap it in, or the presenter waits for the
    copy.
- **Tests:** ride-along and the 100 ms fallback on a fake clock; a refused surface
  reports why; `SurfaceWriter` frames of a `RenderSurface` and of a `GameViewport` go
  on with the interface stuck; a split CPU frame has the pixels of the in-line one,
  half-transparent texels included.
- **Done when:** ui-zoo-desktop runs wholly on it, screenshots equal to in-line.
- **API:** additions only, but for `pace` (below).
- **Built: CPU frames, pace and status.** `docs/internals/game-engine.md`, "The presenter
  thread". Different from the plan above:
  - The files: a surface's shared pace is `render_surface/shared.rs`, the status
    `render_surface/status.rs`, a placed CPU frame `render_surface/placed_pixels.rs`.
  - `set_pace` counts at once, without a paint. The surface asked last wins; when it is
    turned off or no longer placed, the one asked before does.
  - `SurfaceStatus` and `InSceneReason` are `#[non_exhaustive]`. The reasons are those a
    paint can give, a refusal of the split among them, and `NoFrame`: the first
    frame takes a paint.
  - `SurfaceWriter` keeps a spare buffer only while a presenter thread places its
    surface. Elsewhere it copies under the lock, as before.
  - A frame larger than the device's largest texture is not placed, nor is the CPU frame
    of a surface with a GPU render callback (but for a `GameViewport` that is a layer), nor a texture that has to be read back.
  - A frame that comes while the interface paints is checked against what that paint
    placed, and asks for another paint if it does not suit it. P3 did not look, for
    textures: one of the size before, published during the paint for a new size, stayed
    stretched until the next paint.
  - A `Video`'s frames are placed too, but do not go on under a stuck interface: the
    player takes them out of libmpv on the interface thread (`MpvPlayer::poll_updates`).
  - **`pace` is a new public field** of `RenderSurface` and `GameViewport`. A literal of
    either written outside `rsx!` without `..Default::default()` no longer compiles.
- **Built: popups, the presenter's hook, screenshots.** `docs/internals/game-engine.md`,
  "The presenter thread". Different from the plan above:
  - *Closing* has an order of its own, in `rinch_runtime/closing.rs`: a popup's window goes
    after the popups above it and before its parent, and a new popup waits until those of
    all closed popups are gone, because a menu's grab is the seat's.
  - A popup whose presenter does not end in 2 s is **not leaked**, as other windows are:
    left on the screen it would stay the topmost popup, and the compositor would end the
    app at the next one. It is kept, new popups are refused with `Dismissal::Failed`, and
    they open again once its thread has ended.
  - Popups of a layer window have presenters though the layer window itself has none.
  - An overlay that is not a layer window is an ordinary toplevel, and needed only a test.
  - `on_frame_composited_on_presenter` is the main window's only, as `on_frame_composited`
    is. Its handlers are a list shared with the presenter, not part of the message.
    A panic in one ends the app.
  - A frame callback that came just before the presenter's wait left the newest frame in
    the mailbox, and the window on its old picture, until some other message. This was in
    P3 too, and a run of ui-zoo-desktop found it.
- **Added: the GPU time of the interface's paints** (`paint_gpu_time.rs`), which "GPU time"
  under [The result](#the-result) leaves an app to wonder about.
  `App::measure_paint_gpu_time(true)`, and `rinch::paint_gpu_time()` from any thread. A paint
  during which another thread submitted is not measured; `TIMESTAMP_QUERY` is needed.
- **Checked:** ui-zoo-desktop in headless sway on lavapipe, its opened drawer and eleven of its
  pages: every pixel as in line. `examples/popup-menu` with `POPUP_PRESENTER=1` in headless
  sway and KWin: the same events in the same order as in line, and a menu's surface going on
  while the interface is stuck.

### E1. Raw input, on one thread (built)

- **Files:** new `raw_input/{mod,route,state,map,web}.rs`,
  `app/{raw_host,hit_testing/surface_map}.rs`, `rinch_runtime/raw_events.rs`;
  `render_surface/{handle,dispatch}.rs`; `rinch_runtime/{window_events,actions}.rs`;
  `pointer_lock/`; `rinch-web/src/event_delegation/keys.rs` for the page's keys.
- **What:** the types, router and map above, before the runtime's own dispatch.
- **Tests:** a table of event sequences to exact raw streams: capture, holes, blur
  with keys held, lock and Escape, focus on press, exclusive keys; the ordinary
  handler not called twice; the web in Chrome and Firefox.
- **Done when:** `examples/pointer-lock` runs on it.
- **API:** additions only. **Gives:** order and focus events, not independence.

### E2. The event-thread seam

- **Files:** new `shell/event_host/{mod,facts,window,event_loop}.rs`; every
  `rinch_runtime/` file that casts to a platform extension or calls
  `ActiveEventLoop`; `dialogs/`, `hotkey/`, notifications on Apple. The tray moved
  to E3: its backend cannot be sent anywhere while it holds the menu's callbacks.
- **What:** `on_event_thread`, `ask_event_thread`, `WindowFacts`, `HostWindow` and
  `HostLoop`. In one-thread mode the real objects are still used and closures run
  at once.
- **Tests:** a compile-time list of the `Window` methods the stand-in answers; the
  runtime's `FakeOsWindow` tests run once more over `HostWindow`; a source test
  that no platform cast is left outside `event_host/`.
- **Done when:** that source test passes, and `cargo check` for Windows, macOS and
  FreeBSD.
- **API or version change:** none.

### E3. Menus, tray and hotkeys as plans

- **Files:** new `menu/{plan,host}.rs`, `tray/{host,native}.rs`;
  `rinch_runtime/entry.rs` (an app's own `muda::Menu` is kept by key too).
  `hotkey/` needed only tests: E2 had made its messages plain data.
  `rinch_runtime/native_events.rs` needed nothing: clicks were ids already.
- **What:** the `Send` menu plan and posted check marks; the tray of Windows and
  macOS on the event thread. Linux's tray (ksni) already was a plan on threads of
  its own and is unchanged.
- **Tests:** plan from menu, round-tripped ids; a check mark moved by a signal
  arrives as one command.
- **Done when:** no `Rc` or signal is captured by anything muda holds.
- **API or version change:** none.

### E4. The interface thread, on Linux (built)

- **Files:** new `shell/interface_thread/{mod,relay,run,shutdown}.rs`;
  `app_builder/launch.rs`; `rinch_runtime/{entry,app_handler,wake,open_windows,
  native_events}.rs`, `shell/run_error.rs` and `window_roles.rs` (the refusal);
  `shell/soft_pacing.rs`.
- **What:** `run_on_interface_thread`, one or more toplevel windows, X11 and
  Wayland, both renderers, raw input on the event thread, `on_unresponsive`,
  shutdown, and the [refusal of layer windows](#who-may-commit-a-wayland-surface). On
  other systems it returned `RunError::Unsupported` until E6.
  `open_popup` answers `PopupError::Unsupported` until E5.
- **Tests:** the [stuck test](#the-test-of-the-result), whole; closing while an
  update runs, while the presenter waits and with a dialog open; a panic on the
  interface thread; `ask_event_thread` on the event thread fails its assertion. The
  refusal, each way of asking: `wayland_layer` and `non_activating`, as main window
  and through `open_window` (no OS window made, `on_closed` once), and
  `set_current_window_layer` on a shown and a hidden toplevel (still a toplevel after
  the next show); no refusal on X11 or without a layer shell.
- **Done when:** they pass, and ui-zoo-desktop and `gpu-surface` run on it on Xvfb,
  KWin and sway.
- **API:** additions only (`RunError` is `#[non_exhaustive]`).
- **As built** (`docs/internals/app-and-windows.md`, "The interface thread"), where it
  differs from the above:
  - The files are `interface_thread/{mod,mail,run,relay,closes,ending}.rs`. The
    layer-window refusal is `layer_shell/refusal.rs`, and it refuses software ones too:
    they are E5's.
  - The event thread does not join the interface: a thread of its own does and wakes
    the loop, so windows are answered until the last thread-local is dropped.
  - Software frames on Wayland are paced by the monitor's interval, not by a frame
    callback on the presenter's queue: simpler, at the price of a frame that can be a
    refresh late and of a hidden window that goes on drawing.
  - Close requests are not counted while a blocking file or message dialog is open, and
    raw surfaces hear no presses then.
  - An unresponsive end waits for the presenters, 2 s in all, off the event thread.
  - The ends (stuck, busy, in a dialog, panicking) are tested in real processes with the
    real 5 s, not a fake clock; the fake clock is in the unit tests.

### E5. Parity on Linux

- **What:** popups, overlays, software layer windows, file drops, IME,
  accessibility, activation, tray and hotkeys from the interface thread. Layer windows
  on the GPU renderer stay refused, tested also with `external_gpu` plus
  `Renderer::Software` (refused) and in a build without `gpu-renderer` (allowed).
- **Files:** `rinch_runtime/{popups,a11y_events,activation,file_dialogs}.rs`,
  `shell/os_file_drag.rs`, `shell/event_host/`.
- **Done when:** the live tests that `scripts/isolated-session.sh` runs pass with
  the interface thread on.
- **API or version change:** none.
- **Built** (2026-12-27):
  - Input methods, accessibility, activation tokens, the tray and hotkeys needed no
    change; each is now tested from outside the app.
  - File drags are answered on the event thread. With the interface answering, a drop right
    after the drag was accepted lost its files, and a pointer that came to rest was refused.
  - Overlays, layer windows and popups are made with the software renderer.
  - GPU popups were refused until P4's popups with a presenter thread were merged with
    this stage; now they are made too.
  - Found by the live tests: an input region that missed its frame, and a
    content-sized window that showed its new content once at the old size. The interface
    now waits for the event thread at both.
  - A close and an open of popups that reach the event thread together are kept in
    separate iterations of winit's loop.

### E6. Windows and macOS (built, not run)

- **What:** the same code, plus the macOS software present on the event thread.
- **As built** (`docs/internals/app-and-windows.md`, "Windows and macOS"), found by
  reading winit, softbuffer, rfd and AppKit's documentation:
  - The main thread answers the queue before it has a loop: the native menu bar and
    what `build` makes (a tray icon, a hotkey) come earlier than the loop.
  - The relay takes the Windows touchpad's gestures, which the interface's thread
    could never see.
  - Blocking dialogs left the event thread (see [Calls that answer at
    once](#calls-that-answer-at-once-today)).
  - macOS gives a drag that enters again the id it had, so the two threads count
    entries.
  - `drag_window` on macOS needs a press of its own when AppKit's current event has
    moved on.
  - The unresponsive end is `TerminateProcess` on Windows: `exit` would run each
    library's detach code under the interface.
- **Tests:** the logic on Linux, `clippy` for both targets in CI; the stuck test by
  hand on a Windows machine, dragging and resizing the window during it.
- **Done when:** that run is recorded in `docs/internals/app-and-windows.md`. Until
  then both ship marked untested; **macOS has no machine to run on.**
- **API or version change:** none.

### W1. A surface worker, desktop and web (built)

- **Files:** `crates/rinch/src/surface_worker/` (`native.rs` and `pool.rs` for the
  desktop; `web.rs`, `instance.rs`, `in_turn.rs` and `wire.rs` for the web);
  `render_surface/texture_slots.rs` (when a texture was read), `web_gpu.rs` (a frame on
  either kind of canvas), `rinch::worker` (hands an object over).
- **Tests:** one worker, both targets, same input stream and messages
  (`tests/support/surface_worker_script.rs`); the desktop's rules without an adapter
  (`surface_worker/tests.rs`) and in a window on lavapipe, also with the interface
  stuck; in the browser that frames go on while the page's thread is busy
  (`crates/rinch-web/tests/it/surface_worker_3894.rs`). CI's headless browsers have no
  WebGPU, so there it is the steps in turn that run; how to see the other half is in
  that file.
- **Done:** `examples/surface-worker` runs unchanged on the desktop, in Chrome and in
  Firefox (each on a software driver): 120 frames while the interface spins for 2 s.
- **At exit** an app waits up to a second for a step that is running, so that no thread is
  inside the GPU driver when the process ends; a step stuck for longer is left behind.
- **Size:** nothing without the feature. An app with `web-gpu` that turns it on and uses
  no worker (`examples/webgpu-surface-web`): 3 KB more of 3.2 MB after `wasm-opt -Oz`,
  no more after gzip.
- **API:** additions only.
- How it works: `docs/internals/game-engine.md` "Surface workers".

## The test of the result

`crates/rinch/src/shell/rinch_runtime/paint/stuck_3894_tests.rs`, on lavapipe. It runs in
the `test-gpu (lavapipe)` job (release tier); its fake-target half,
`shell/presenter/stuck_tests.rs`, runs per landing.

It counts and compares; it does not time, so a loaded runner cannot fail it.

1. Show an interface with a translucent box over a surface; a producer thread
   publishes numbered textures. Wait until number 10 is presented.
2. **Block the interface thread on a channel that is never sent to.**
3. The producer publishes until **100 more** numbers have been presented. If the
   presenter waited for the interface this would never end; a 60 s limit fails it.
   Read back a frame: newest colour, old box over it, right blend.
4. *(E4)* Send 200 moves, 20 keys and 20 buttons with XTEST. The handler has all
   of them, in order, before anything is released. **As built** this is a program of its
   own, `crates/rinch/tests/raw_input_stuck_3893.rs`, a real app on a private Xvfb with
   the software renderer (the lavapipe test's window has no event loop); it runs per
   landing, and takes and loses the pointer lock too.
5. *(E4)* Resize the window. A frame of the new size is presented, with the base
   colour in the new strip.
6. *(E4)* Send `WM_DELETE_WINDOW` twice, 5 s apart. `on_unresponsive` runs; the
   process ends. **As built:** `crates/rinch/tests/interface_thread_ends_3893.rs`.
7. Again from the start with the interface blocked 50 ms in every update: at least
   90% as many surface frames are presented in the time the interface runs 40
   updates as in the same time with it idle. **As built (P3)** it compares no rates, which
   a loaded runner can upset: each of 40 updates lasts until three more frames of
   each surface have been shown. The rate was measured by hand under sway: 61
   commits a second with 50 ms updates, 62 idle, and 14 without the thread.

P3's version has two surfaces side by side, each with a producer of its own, in both
halves.

## Decisions

All four recommendations were taken on 2026-12-27.

1. **Opt-in or default?** Recommended: opt-in for both.
2. **Closing a window whose interface is stuck.** Recommended: a second close
   request, 5 s or more after an unanswered first, ends the process, unless the
   app's `on_unresponsive` says to wait. The alternative is a window that cannot be
   closed, as the desktop no longer sees the app as hung. Unsaved work in a stuck
   interface is lost either way.
3. **Newly uncovered area during a resize.** Recommended: old interface at its size
   and the window's base colour beside it. The alternative, stretching the old
   frame, blurs text and moves the surface.
4. **Clicking a raw-input surface gives it the keyboard at once,** before the
   interface agrees. Recommended: yes, per surface through `focus_on_press`, on by
   default. Otherwise a slow interface delays the first keys after a click.
