# Game Engine Integration

Rinch supports two complementary integration patterns for game engines and custom renderers:

1. **Embed API** — Your game owns the window and GPU. Rinch provides UI as a Vello scene you composite on top.
2. **RenderSurface** — Rinch owns the window. Your game/renderer submits frames (CPU pixels or GPU textures) into a DOM component.

## RenderSurface (Recommended)

`RenderSurface` is a component that embeds external pixel content into rinch's layout. Your renderer submits frames via a thread-safe `SurfaceWriter` (CPU pixels) or `GpuTextureRegistrar` (GPU textures), and rinch composites them during paint. Input events (mouse, keyboard) are routed back to your event handler.

This is the simpler pattern — rinch handles windowing, layout, and event dispatch. You just provide pixels and handle surface-local events.

### Quick Start

```rust
use rinch::prelude::*;

#[component]
fn app() -> NodeHandle {
    let surface = create_render_surface();

    // Handle input events from the surface
    surface.set_event_handler(|event| {
        match event {
            SurfaceEvent::MouseDown { x, y, button } => { /* handle click */ },
            SurfaceEvent::MouseMove { x, y } => { /* handle hover */ },
            SurfaceEvent::MouseWheel { delta_y, .. } => { /* handle zoom */ },
            SurfaceEvent::KeyDown(key) => { /* handle keyboard */ },
            _ => {}
        }
    });

    // Submit frames from a worker thread
    let writer = surface.writer();
    std::thread::spawn(move || {
        loop {
            let pixels = render_frame(); // your renderer
            writer.submit_frame(&pixels, width, height);
            std::thread::sleep(std::time::Duration::from_millis(16));
        }
    });

    rsx! {
        div { style: "display: flex; height: 100%;",
            div { style: "width: 200px;",
                // Sidebar with rinch UI controls
                Button { onclick: || do_something(), "Tool" }
            }
            RenderSurface { surface: Some(surface), style: "flex: 1;" }
        }
    }
}

fn main() {
    App::new(app).title("My App").size(1280, 720).run();
}
```

### CPU Pixel Submission

`SurfaceWriter` is `Send + Sync + Clone` — safe to use from any thread:

```rust
let surface = create_render_surface();
let writer = surface.writer();

// From any thread:
let pixels: Vec<u8> = render_rgba(width, height);
writer.submit_frame(&pixels, width, height);
```

Pixels are RGBA8, row-major. The surface redraws automatically after `submit_frame()`.

### Drawing with the GPU (`set_gpu_render_callback`)

The simplest GPU path: rinch hands your callback a device and a target at the surface's
size, and draws what you render **as the surface element's content**, in the scene, the way
an `<img>` is drawn.

```rust
use rinch::render_surface::GpuSurfaceFrame;
use rinch::wgpu;

let surface = create_render_surface();
surface.set_continuous(true); // a game: every frame. `false` + request_frame() for an editor.
surface.set_gpu_render_callback(move |f: &GpuSurfaceFrame| {
    // f.device / f.queue: rinch's device. f.target: this frame's view,
    // f.size: physical px, f.format: build your pipelines for it.
    // Rebuild device resources when f.generation changes.
    let mut encoder = f.device.create_command_encoder(&Default::default());
    // ... a render pass into f.target ...
    f.queue.submit(Some(encoder.finish()));
});
// Optional fallback when no GPU frame can be given (software renderer, embed):
surface.set_render_callback(move |writer, w, h| { /* CPU pixels */ });

rsx! { div { style: "flex: 1;", RenderSurface { surface: Some(surface) } } }
```

- **It is an element.** Ancestor backgrounds are beneath it; an element painted after it, or
  with a higher `z-index`, covers it; `border-radius` and `overflow` clipping on an ancestor
  clip it; an ancestor's `opacity` fades it; a transform moves, scales and rotates it; it
  scrolls with its scroller. Its own background, border, padding, outline and shadow are
  painted as an `<img>`'s are, with the frame in the **content box**, rounded by the inner
  radius. There is no hole and nothing to opt into.
- **Pacing.** The target is reallocated when the surface's size changes, and the callback is
  paced by `set_continuous` / `request_frame` (see below) — **on demand until you call
  `set_continuous`**: a frame at the first size, at each new size, and for each
  `request_frame()`. (An unset CPU render callback runs at every paint, but only damages
  when it submits a frame; a GPU frame always damages, so it is not run for a caret blink.)
  A frame drawn is the next paint's damage; a quiet surface costs nothing.
- Draw with `queue.submit` before the callback returns. The texture is drawn as
  premultiplied alpha: clear an opaque viewport to an opaque colour. Its bytes are
  sRGB-encoded (`f.format` is `Rgba8Unorm` on desktop); for linear-light blending, create a
  view of `f.texture` with format `Rgba8UnormSrgb`, which it allows.
- **Size and transforms.** The target is the surface's content box at the window's scale,
  times the transform's scale along each axis, as a CPU frame's is: under a `scale(2)` it is
  twice the layout size, so it stays sharp; under a `rotate()` it keeps the box's shape and
  turns with it. The surface's own `border-radius` rounds the frame, as an `<img>`'s does.
- **Large and many surfaces.** A frame drawn in the scene lives in Vello's image atlas for the paint: one
  texture of at most 8192×8192 shared by every image in the scene. A surface past the
  device's largest texture or 8192 px a side gets a target scaled down to fit (aspect kept;
  `f.size` says how big; `layout_size()` stays the real size), and when the GPU frames of a
  paint together pass half the atlas, all of them — idle ones included, which are redrawn —
  are drawn at one smaller scale, and at full size again once there is room. Either way the
  frame is drawn — scaled up into the box, so softer — and rinch logs a warning once. A
  surface laid out off screen counts toward the share; one under `display: none` does not.
- **Cost.** On the desktop GPU window the frame is composited outside the scene when it
  can be (#1865, the split path): a new frame under a still UI renders no Vello at all, about
  what a compositor layer cost, and the pixels are the scene's. A surface inside an opacity
  group, a blend or a mask, under a rotating or skewing transform, overlapping another split
  surface, or past the window's split memory cap is drawn in the scene instead, where each
  frame costs a Vello render of (at least) its region. Measured in the scene on an
  integrated GPU (Radeon 890M): a 640×360 surface 3–7 ms a frame, a full-window 1080p one
  about 12 ms, a full-window 4K one about 15 ms. Nothing in the app chooses between the two.
- A GPU frame needs a GPU renderer presenting the window (`gpu_frames_available()`). Under
  the software renderer and in an embedded context the ordinary render callback runs
  instead, if you set one. `Renderer::Auto` presents with the software renderer where the
  only adapter is a software driver (lavapipe, WARP): set `RINCH_RENDERER=gpu`, ask for
  `Renderer::Gpu` or use `App::gpu_config` for GPU frames there.
- Every desktop window — including one re-created by hiding and showing — presents with one
  device: the one rinch made first (or yours, with `App::external_gpu`). It is replaced only
  after a device loss, and then `f.generation` changes and the target is a new texture on the
  new device; see [When the GPU device is lost](#when-the-gpu-device-is-lost).
- **Mixing with `set_texture_source`.** The GPU render callback draws into a target of its
  own; a texture registered with `set_texture_source` is not drawn into and, while the GPU
  callback draws, not shown. Use one or the other per surface.
- **Off screen still draws.** Pacing does not look at visibility: a continuous surface
  scrolled out of view (or under `visibility: hidden`) keeps drawing every frame. Switch it to
  `set_continuous(false)` while it is out of view if that matters.

Example: `examples/gpu-surface` (a rotating triangle, Pause / One frame).

#### On the web

The same callback, the same code, in the browser: turn on `rinch`'s **`web-gpu`** feature
(off by default; a web build without it links no wgpu).

```toml
rinch = { version = "…", default-features = false, features = ["components", "theme", "web-gpu"] }
```

- **The target is the canvas.** `f.texture` is the `<canvas>`'s current texture, at the
  canvas's device-pixel size (`layout_size()`: CSS px × `devicePixelRatio`), and it follows
  the canvas when it resizes. The browser composites the canvas with the page, as it does on
  the web anyway. `f.format` is the browser's preferred canvas format (`Bgra8Unorm` on most
  desktops, `Rgba8Unorm` elsewhere), with its `…Srgb` view allowed; build pipelines for
  `f.format`, as on desktop. Premultiplied alpha, and the same usages as the desktop target.
- **The device.** rinch requests one WebGPU device for the page the first time a mounted
  surface with a GPU callback has a size. Raise its features and limits with
  `rinch::web_gpu::set_gpu_config(RinchGpuConfig { … })` (the desktop's `App::gpu_config`
  type; `optional_features` and `optional_limits` are taken as far as the browser's adapter
  offers them, as on desktop), or hand over your own with `rinch::web_gpu::set_external_gpu(ExternalGpu { … })`
  (the desktop's `App::external_gpu` type; a WebGPU adapter). Call `set_gpu_config` before
  the first such surface mounts (in `main`, before `rinch_web::mount`).
- **It is asynchronous.** Until the device is ready the surface draws nothing — neither
  callback runs — and `gpu_frames_available()` is `false`; then it turns `true` and the
  surface draws a frame.
- **WebGPU only.** Where the browser has no WebGPU adapter, `gpu_frames_available()` stays
  `false` and the ordinary render callback runs instead (`submit_frame`), as under the
  desktop's software renderer. rinch asks for an adapter before it touches the canvas, so a
  canvas that falls back is still free for the 2D context. There is no WebGL path.
- **Device loss.** A device rinch made that is lost is requested again: the surface waits,
  then draws on the new device with a new `f.generation` — rebuild what you made on the old
  one. A device that keeps getting lost within 10 seconds of its first use is requested again after
  500 ms, 1 s and 2 s, and given up on at the fifth such loss in a row, as on the desktop. Then, or
  where none can be had (the browser blocks WebGPU after repeated GPU crashes), or the
  device was `destroy()`ed, GPU frames stop being available and the render callback runs. A
  surface that drew GPU frames then gets a new `<canvas>` in the old one's place (a canvas
  keeps its first kind of context): the surface's node handle and a `bounds_signal()` on it
  follow the new element, and a press the old canvas held ends there, as a press whose
  release never arrives does (`PointerCancel`, or a `MouseUp` at the last position without
  pointer events). A device you handed over is yours to watch: after losing it, call
  `set_external_gpu` again.
- **Pacing** is the desktop's: on demand until `set_continuous`, a frame at the first size,
  at each new size and for each `request_frame()`. The ordinary render callback's
  `requestAnimationFrame` loop is unchanged.

Example: `examples/webgpu-surface-web` (the same triangle, Pause / One frame, in a rinch DOM
page).

### GPU Texture Compositing

> **For new code, use the GPU render callback above.** It draws on the same shared device
> with no readback, and its frame is an element: in paint order, clipped, rounded and
> faded like an `<img>`, and composited outside the scene when it can be. A texture
> registered with `set_texture_source` is the older route: the compositor draws it as a
> layer, which neither takes the element's place in paint order nor splits. The ui-zoo cube
> and `examples/gpu-device-config`'s `zerocopy` mode moved to the callback (#1865).

To hand rinch a `wgpu::TextureView` you render yourself, use `GpuTextureRegistrar`:

```rust
let surface = create_render_surface();
let registrar = surface.gpu_registrar();

// Get the shared wgpu Device via gpu_handle(). It is None while the window
// presents with the software renderer (RINCH_RENDERER=cpu, or the fallback
// when the GPU would not start or is a software driver), so handle that case.
let Some(gpu) = gpu_handle() else {
    // No GPU device: submit CPU pixels through surface.writer() instead.
    return;
};
let device = &gpu.device;
let queue = &gpu.queue;

// Create your texture and render to it
let texture = device.create_texture(&wgpu::TextureDescriptor { /* ... */ });
// ... render into texture ...

// Register the texture for compositing — pass BOTH the texture and its view.
// rinch needs the texture for the GPU→CPU readback path (inline-painted
// RenderSurface) and the view for compositing it directly.
let view = texture.create_view(&Default::default());
registrar.set_texture_source(texture, view, width, height);
registrar.notify_frame_ready();
```

`GpuTextureRegistrar` is also `Send + Sync + Clone`. The texture must be created on the same `wgpu::Device` (available via `gpu_handle()`). That device can be replaced after a device loss; see [When the GPU device is lost](#when-the-gpu-device-is-lost).

#### Two or three textures, from your own thread

With one texture, the window may read it while your thread draws the next frame into it. To keep
two or three, hand each finished one over with `publish`, and draw only into textures that
`take_free` gives back:

```rust
let registrar = surface.gpu_registrar();
let (freed, wait) = std::sync::mpsc::sync_channel(1); // one message is enough
registrar.on_free(move || { let _ = freed.try_send(()); });

std::thread::spawn(move || {
    // SurfaceTexture { texture, view, size, generation: gpu.generation(), token }
    let mut free: Vec<SurfaceTexture> = (0..3).map(|token| make_texture(&gpu, token)).collect();
    loop {
        free.extend(registrar.take_free());
        let Some(target) = free.pop() else {
            if wait.recv().is_err() { return } // the surface is gone
            continue;
        };
        draw_and_submit(&gpu, &target.view); // the submit under gpu_submit_guard(), below
        if registrar.publish(target).is_err() { return } // the device was replaced
        wait_for_your_next_frame();
    }
});
```

- **`publish(texture)`** shows the texture from the window's next paint on, until another replaces
  it. It needs no `notify_frame_ready`. Submit the drawing first, and leave the texture alone until
  it comes back. `Err` hands back a texture of a [replaced device](#when-the-gpu-device-is-lost).
- **`take_free()`** answers the textures rinch no longer reads, each once: replaced, and the last
  submission that reads them made. You need not wait for the GPU: what you submit next on the
  shared queue runs after it. The newest is not among them: it stays on screen, and is shown again
  after the window was hidden or the surface unmounted, without publishing it again.
- A texture a frame reads comes free after that frame's `on_frame_composited` handlers have run, so
  a handler must not wait for one.
- **`on_free(f)`** calls `f` when there is something to take, on whichever thread freed it. It must
  not block; it may call `publish`, whose own frees do not call it again from inside. One callback
  a surface. After the last `RenderSurfaceHandle` is dropped, the textures the surface had come
  back and the callback is dropped, which ends the loop above. One published after that is
  dropped and does not come back.
- **`is_visible()`** is `false` while the window is hidden, or the surface unmounted or not painted
  yet. Replaced textures then come back one a second, so the loop above slows down by itself. A
  minimised or covered window counts as visible, unless a
  [presenter thread](#while-the-interface-is-busy-presenter_thread) shows it.

None of them waits, from any thread. `publish` does not pace you either: a texture replaced before
the window read it is free at once, so keep your own frame rate. `token` is yours, to tell the
textures apart. In a `GameViewport` the texture is composited as it is; in a `RenderSurface` it is
read back to the CPU at each paint and needs `COPY_SRC` usage. Desktop with the GPU renderer only.
`examples/gpu-surface` runs two such threads, resizes and device changes included.

#### While the interface is busy (`presenter_thread`)

By default a new texture is shown by the interface thread's next paint, so an update that takes
50 ms delays your picture by 50 ms. Ask for a thread that presents:

```rust
App::new(app).presenter_thread(true).run();
```

Each window's picture is then composited and presented on a thread of its own. What you `publish`
for a `GameViewport` or a `RenderSurface` is shown at the window's next refresh, whatever the
interface thread is doing, even if it never comes back. Nothing else in your code changes. The
interface over and around the surface stays as it was last painted, translucent parts included, and
the surface keeps its place and size: a texture of another size is stretched to fill it until the
interface paints again.

- **The first texture of a surface needs a paint,** which gives it its place. So does a surface that
  is drawn in the scene (inside an opacity group, or under another surface it overlaps).
- For a `RenderSurface`, the texture must be `Rgba8Unorm`, single-sampled, and usable as
  `TEXTURE_BINDING | COPY_SRC`. Any other is read back at each paint, as without the thread.
- CPU frames that a thread of yours submits (`SurfaceWriter`) are shown this way too. A `Video` player
  is not freed by it: the thread shows its frames, but the player takes each one out of libmpv on the
  interface thread, so a stuck interface stops the picture. What a render callback draws
  (`set_render_callback`, `set_gpu_render_callback`) waits for the interface, which runs it.
- **Input is not included.** Events still come through the interface thread, and on most desktops a
  window whose interface is stuck is soon called unresponsive.
  [An interface on its own thread](interface-thread.md) changes both.
- `is_visible()` is also `false` while the window is minimised or covered, where the system says so.
- `on_frame_composited` handlers get a copy of each frame after it is shown. They miss frames when
  they are slower than the window (`composited_frames_dropped` in the
  [counters](performance.md)). A recorder that must miss none registers with
  [`on_frame_composited_on_presenter`](windows.md#from-the-presenter-thread).
- **Popups** have a thread each too, as have overlays that are not layer windows. A new popup's
  window waits until those of closed ones are gone, which takes a turn or two of the event loop. If a
  driver call holds one for more than two seconds, new popups are dismissed with
  `Dismissal::Failed` until it returns.
- **Cost:** three more textures of the window's size, a copy of what each interface paint changed
  (`presenter_pixels_copied`), and up to a frame more latency for the interface.
- **As without it:** the software renderer, layer-shell windows on Wayland (most overlays too)
  and the DevTools window. The log says so once for the first two.

`cargo run -p gpu-surface -- --presenter-thread` shows it: "Block 5 s" stops the interface, and both
viewports go on.

**Set the pace.** Without more, the window presents whenever anything in it is new. When one surface is
what people watch, a game at 40 frames a second say, let it set the pace:

```rust
surface.set_pace(true);                          // from code, or
rsx! { GameViewport { name: "game", pace: true } } // from the mount on
```

Everything else that is new in the window, the interface's changes and other surfaces' frames, then
goes out with that surface's next frame. If it has none for 100 ms, everything is shown as it comes
until it has one again. When several surfaces ask, the one that asked last sets the pace. A change
counts at once. It does nothing in a window without a presenter thread, in an embedded context, on
Android or on the web.

`pace` is a new field of both components. Code that builds one outside `rsx!` now has to end it in
`..Default::default()`: `GameViewport { name: "game".into(), ..Default::default() }`.

**Ask how a surface is shown.** `status()`, on the `RenderSurfaceHandle`, the `SurfaceWriter` and the
`GpuTextureRegistrar`, answers from any thread and never waits:

| `SurfaceStatus` | Meaning |
|---|---|
| `Presented` | The presenter thread shows its next frame, whatever the interface is doing |
| `InScene(reason)` | Its next frame waits for the interface. `reason` is an `InSceneReason` |
| `Hidden` | It is not on the screen: not mounted or painted yet, out of view, or in a window that is hidden, minimised or covered |

| `InSceneReason` | What to do about it |
|---|---|
| `NoPresenterThread` | Ask for one. Always the answer for a `RenderSurface` in an embedded context, on Android and on the web |
| `RenderCallback` | Draw on a thread of your own, with a `SurfaceWriter` or `publish` |
| `NoFrame` | Nothing: the first frame takes a paint |
| `UnsuitableFrame` | See the texture's requirements above. A `SurfaceWriter`'s frame is larger than the device's largest texture |
| `GroupEffect`, `Transform` | Take the surface out of the element with the `opacity`, or that is rotated or skewed |
| `Overlap` | Move it off the other surface |
| `MemoryCap` | Show fewer or smaller surfaces |
| `Suspended` | Take away the CSS `filter` over a surface, or the opacity or rotation around a `GameViewport`; it is tried again after some frames |

Both enums may grow, so match them with a `_` arm. Without a presenter thread, a surface that is out
of view, or in a minimised or covered window, says `InScene(NoPresenterThread)`.

**Is it the interface or your own drawing that is slow?** Both run on the one GPU. Ask rinch how long
its part took:

```rust
App::new(app).measure_paint_gpu_time(true).run();

// on any thread; it never waits
if let PaintGpuTime::Measured { paint, time } = rinch::paint_gpu_time() {
    // `paint` tells a new measurement from the one you have seen
}
```

It is the GPU time of the newest paint of the interface that was measured, in any window. Compositing
and presenting are not in it, nor is your own work, if every thread that submits holds a
[`gpu_submit_guard`](#submitting-from-your-own-threads): a paint during which another thread
submitted has no time, and the last one stays. `Pending` means that nothing has been measured yet,
`NotAvailable` that nothing will be: it was not asked for, the window uses the software renderer, or
the GPU has no `TIMESTAMP_QUERY`. With `App::external_gpu`, create your device with that feature. On
Metal the times are less exact.

`gpu_handle()` returns `None` until the window's GPU renderer has started, and for the whole session when the window presents with the software renderer: `Renderer::Software` was chosen, a user set `RINCH_RENDERER=cpu`, or the GPU would not start and `Renderer::Auto` fell back (see [Rendering Backends](windows.md#rendering-backends)). Under `Auto` a software GPU driver counts as a GPU that will not start: where the only adapter that can present is lavapipe or Windows' WARP (a headless compositor, a VM, CI), the window presents with the software renderer, GPU frames do not run and `gpu_handle()` is `None`. To use such an adapter anyway, ask for `Renderer::Gpu` or set `RINCH_RENDERER=gpu` (tests and CI jobs on lavapipe that need GPU frames must), or configure the device with `App::gpu_config`. An app that configures the device with `App::gpu_config` or `App::external_gpu` (below) is exempt: it always presents on the GPU, or panics at startup if the GPU will not start, so once its window is up the handle is there.

> **Use `rinch::wgpu` and `rinch::vello`.** rinch re-exports the exact crates it links: `rinch::wgpu` (**wgpu 30**, crates.io) and `rinch::vello` (**Vello 0.11** from `joeleaver/vello-fork` at a pinned rev, with `rinch::vello::peniko` and `rinch::vello::kurbo`). Construct every `wgpu` or Vello type you hand to rinch (`TextureView`, config features/limits, a `Scene`, colours, shapes, …) from these, instead of declaring your own `wgpu`/`vello` dependencies, so the versions can never drift. If you need an extra wgpu feature (e.g. `webgpu`), keep `wgpu = "30"` in your `Cargo.toml` with just that feature; Cargo unifies it with rinch's.

### A surface on its own thread, desktop and web (`surface_worker`)

A `SurfaceWorker` is your drawing as a value with four methods. rinch runs them away from the
interface, so frames go on while the interface is busy, and the same code runs on the desktop
and in a browser. Turn on the feature `surface-worker` (with `gpu` on the desktop):

```rust
use rinch::prelude::*;
use rinch::surface_worker::{Next, SurfaceWorker, SurfaceWorkerContext, SurfaceWorkerHandle};
use rinch::worker::WorkerEvent;

struct Game {
    cx: SurfaceWorkerContext<String>,
    speed: f32,
    angle: f32,
    gpu: Option<Pipelines>, // yours
}

impl SurfaceWorker for Game {
    type Init = String;     // String, Vec<u8>, (), or your own WorkerMessage
    type Message = String;
    type Reply = String;

    fn start(level: String, cx: &SurfaceWorkerContext<String>) -> Self {
        cx.reply(format!("loaded {level}"));
        Game { cx: cx.clone(), speed: 1.0, angle: 0.0, gpu: None }
    }

    fn input(&mut self, input: &RawInput) {
        if let RawInput::Button { pressed: true, .. } = input {
            self.cx.request_lock(); // mouse look
        }
    }

    fn message(&mut self, speed: String) {
        self.speed = speed.parse().unwrap_or(self.speed);
    }

    fn frame(&mut self, frame: &GpuSurfaceFrame<'_>) -> Next {
        // What was made on a device goes with it.
        if self.gpu.as_ref().is_none_or(|g| g.generation != frame.generation) {
            self.gpu = Some(Pipelines::new(frame.device, frame.format, frame.generation));
        }
        self.angle += 0.02 * self.speed;
        let commands = self.gpu.as_ref().unwrap().draw(frame.target, frame.size, self.angle);
        frame.submit([commands]);
        Next::Frame // Next::Wait: draw again when something happens
    }
}

#[component]
fn app() -> NodeHandle {
    let game = SurfaceWorkerHandle::<Game>::new("level-1".into());
    let news = Signal::new(String::new());
    game.on_event(move |event| match event {
        WorkerEvent::Message(text) | WorkerEvent::Error(text) => news.set(text),
        _ => {}
    });
    let fast = game.clone();
    rsx! {
        div {
            Button { onclick: move || fast.send("4".into()), "Fast" }
            p { {|| news.get()} }
            div { style: "width: 640px; height: 480px;",
                RenderSurface { surface: game.surface() }
            }
        }
    }
}
```

- **Input** is the surface's [raw input](#raw-input-one-ordered-stream), in one order with your
  messages. What comes before the worker has started is kept for it. `SurfaceWorkerOptions`
  sets which keys it hears.
- **Frames** come at the screen's pace after `Next::Frame`; after `Next::Wait`, for input, a
  message, a new size, a new device or `request_frame()`. None while the surface is unmounted,
  has no size or is in a hidden window; one when it is back.
- **Its life** is the component's that made it. The surface can unmount and mount again
  meanwhile, and the worker keeps its state. Made outside a component, it lives as long as the
  handle. `stop()` ends it.
- **A panic** ends the worker, not the app: `on_event` gets an `Error`, `status()` is `Ended`, and
  the last frame stays. In a Web Worker what it said is in the browser's console. (Where the steps
  run on the page's thread a panic is one of the page: see
  [After a panic](wasm.md#after-a-panic).)
- **Data** crosses as bytes, so statics and thread-locals are not shared on the web.

| | Where it runs (`status()`) | While the interface is busy |
|---|---|---|
| Desktop, `gpu` | `OwnThread` | Frames are drawn and shown with `App::presenter_thread(true)`; input arrives meanwhile with [`run_on_interface_thread`](interface-thread.md) |
| Browser with WebGPU in workers | `OwnThread`: a Web Worker with an `OffscreenCanvas` | Frames are drawn and shown; input waits, as the page's thread is what hears it |
| Browser with WebGPU on the page only | `InterfaceThread` | Nothing runs |
| No GPU (software renderer, a browser without WebGPU) | `NoGpu`: input, messages and replies work, no frames, one `Error` event | |

On the web it is a [`rinch::worker`](workers.md), with that page's conditions: no shared
memory and no cross-origin isolation, but `wasm-bindgen --target web` glue (Trunk's) and a
content security policy that allows `blob:` workers. **Your start function runs in the worker
too**: return early if `rinch::worker::is_worker()`. Do not make a context on the surface's canvas
yourself.

Example: `examples/surface-worker`, one app for `cargo run` and `trunk serve`, with a button that
keeps the interface busy.

### Submitting from your own threads

An app may submit to the shared queue from any thread. Hold a guard around each submission:

```rust
use rinch::prelude::*;

let commands = encoder.finish();
let guard = gpu_submit_guard();
gpu.queue.submit([commands]);
drop(guard);
```

wgpu configures a window's surface (when the window opens, is resized, or changes its vsync) only
while the queue is empty, and fails if another thread submits in the meantime. While you hold the
guard rinch does not configure, and while rinch configures `gpu_submit_guard()` waits.

- `Queue::on_submitted_work_done` and `Buffer::map_async` can submit too (writes wgpu has not sent
  yet), so call them under the guard as well.
- Any number of threads can hold a guard at once, and one thread can take several.
- **Keep it short**, around the `submit` alone. The guard can wait for the GPU to finish its work
  (a second at most), so take it on your render thread, not on the interface thread. Do not hold
  it while you wait for the interface thread or for another thread that submits: rinch waits a
  quarter of a second for a guard, then configures anyway. Do not take it while you hold a mutex
  that one of your wgpu callbacks locks: rinch may be running that callback.
- A wgpu callback must not wait for the interface thread, for the same reason: rinch may be
  running it there.
- You need none inside rinch's callbacks (`set_gpu_render_callback`, `on_frame_composited`).
- **Without the guard** the app keeps running (before #3891 it panicked), but a window can keep
  showing its last frame for as long as other threads keep the queue busy, and wgpu can lose the
  `map_async` and `on_submitted_work_done` callbacks of that work. Each try costs the interface thread 20 ms or
  more, so the app also feels slow until then. rinch logs a warning once.
- **On the web** the guard does nothing and never waits, so the same code runs on the page's main
  thread. A browser configures a canvas without waiting for the queue, and a WebGPU device
  belongs to one thread, so there is nothing to guard against.

The guard is process-wide: it needs no window or device, and holds across a device's replacement.
An app that configures surfaces of its own, or hosts rinch through the embed API, must keep its
own submissions and configures apart. If it configures a surface on the shared device, it holds the
guard meanwhile, which keeps rinch from configuring but not from submitting: that configure can
still fail, and wgpu then loses callbacks of finished work, rinch's included.

### Sharing a High-Capability GPU Device

Zero-copy compositing requires your texture to live on **the same device rinch composites with**. By default rinch requests that device with `Features::default()` / `Limits::default()`. If your renderer needs more (extra features, larger storage buffers, more bind groups, …), raise the device's requirements at startup so the shared device — the one published via `gpu_handle()` — can host your pipelines too.

**Let rinch own the device (recommended).** rinch still creates the instance, picks a *surface-compatible* adapter, and creates the device, so presentation is always correct — you only add the capabilities you need:

```rust
use rinch::prelude::*;
use rinch::wgpu;

let gpu = RinchGpuConfig {
    required_features: wgpu::Features::FLOAT32_FILTERABLE,
    required_limits: wgpu::Limits {
        max_storage_buffers_per_shader_stage: 32, // wgpu default is 8
        ..Default::default()
    },
    // Nice to have: requested only where the adapter supports it.
    optional_features: wgpu::Features::TIMESTAMP_QUERY,
    // Limits to ask for as far as the adapter goes: here a 1 GiB storage
    // binding where the adapter offers one, its own largest elsewhere. A
    // binding cannot be larger than its buffer, so raise `max_buffer_size`
    // (256 MiB by default) with it.
    optional_limits: Some(wgpu::Limits {
        max_storage_buffer_binding_size: 1 << 30,
        max_buffer_size: 1 << 30,
        ..Default::default()
    }),
    // Keeps this compiling when RinchGpuConfig gains a field.
    ..Default::default()
};
App::new(app).gpu_config(gpu).run();
```

After startup, `gpu_handle()` returns the shared `device`, `queue`, **and `adapter`**. **Optional limits** are raised as far as the adapter offers each one and no further (never below the required ones), so a device can take a large buffer where the hardware allows without failing where it does not; `device.limits()` says what it got. The required features and limits are passed through verbatim — if the adapter can't satisfy them, device creation fails loudly, naming the missing features, rather than silently dropping a capability.

**Optional features** are the ones you can do without: rinch requests those the adapter has and leaves out the rest, and the device still starts. Experimental features (`Features::all_experimental_mask()`) are never requested from this set, since wgpu refuses them without an opt-in rinch does not give, so even `Features::all()` is safe here. `TIMESTAMP_QUERY` for timing GPU frames is the usual one. Ask the handle what you got:

```rust
let handle = gpu_handle().unwrap();
if handle.granted_optional_features().contains(wgpu::Features::TIMESTAMP_QUERY) {
    // create the query set
}
```

`granted_optional_features()` is empty when you asked for none, and with `App::external_gpu`, whose device is yours (read `device.features()` there). Build `RinchGpuConfig` with `..Default::default()` so a field added later does not break your code. In the browser rinch makes no device of its own — your canvas code requests its device — so the same idea is one line there: `required_features: adapter.features() & wanted`.

**Bring your own device.** If you must keep your renderer's exact `DeviceDescriptor`, build the whole GPU stack and hand it to rinch. rinch creates only the window surface (from your `instance`), validates that your adapter can present to it, and composites directly onto your device — no `request_device`, no CPU readback:

```rust
use std::sync::Arc;
use rinch::prelude::*;

let gpu = ExternalGpu {
    instance,                    // rinch creates the window surface from this
    adapter: Arc::new(adapter),  // must be able to present to the window
    device: Arc::new(device),
    queue: Arc::new(queue),
};
App::new(app).external_gpu(gpu).run();
```

The provided device is published through `gpu_handle()`. On a single-GPU machine a headless adapter (`compatible_surface: None`) usually presents fine; on multi-GPU systems create the adapter from a surface-compatible one, or prefer `App::gpu_config` (which guarantees compatibility). See the `gpu-device-config` example for both modes.

### When the GPU device is lost

A driver reset, a GPU removed or a TDR on Windows loses the device, and everything made on it. On
desktop rinch notices, makes a new device, rebuilds every window on it and carries on drawing.
What your app sees:

- **`gpu_handle()` returns the new device** (it and the other names here are in `rinch::prelude`). Fetch it again rather than keeping one handle for the
  session. `handle.generation()` says which device a handle is (`1` for the first), and
  `gpu_generation()` is the current one, readable from any thread without a lock: a render
  thread that sees the two differ knows its device is gone.
- **`on_gpu_device_replaced(|gpu| …)`** is called on the main thread once every window is
  rebuilt, before the next frame, with the new handle — or `None` when no GPU would start and the
  window now presents with the software renderer. Register it once, at startup, **on the main
  thread**: a listener is kept for the thread that registers it, and one registered on a render
  thread is never called (that thread watches `gpu_generation()` instead). It is not called for
  the first device.
- **The new device can take a moment.** A driver reset or a TDR is often still recovering when
  the loss is reported, and a request for a new device fails. rinch tries again, after 100 ms and
  then twice as long each time, for up to 5 seconds; the windows paint nothing meanwhile. If no
  device comes by then, the startup rule decides: an app that chose the GPU or configured the
  device itself (`Renderer::Gpu`, `App::gpu_config`, `App::external_gpu`) panics with the error,
  and any other presents with the software renderer for the rest of the session (the listener
  hears `None`). A window shown or opened in those 5 seconds (a tray app's window, DevTools), or prepared
  then with `prepare_current_window`, waits with the others instead of taking that rule at once;
  a prepared window is prepared again on the new device.
- **A device that keeps getting lost is given up on.** With a failing driver every new device can
  be lost again at once. A loss within 10 seconds of the device's first use counts as part of the
  same recovery: rinch waits longer before each new device (500 ms, 1 s, 2 s), and at the fifth
  such loss in a row the same startup rule decides, and the log says so once: the panic, or the
  software renderer for every window, for the rest of the session. A device that ran for longer
  and is then lost is replaced at once, however often that happens in a session. A device you hand
  over with `replace_external_gpu` (below) is not a loss and is never counted.
- **Textures registered with `GpuTextureRegistrar::set_texture_source` are dropped** (they belong
  to the dead device). Make your resources again on the new device and register the texture again,
  from the listener or when your render thread sees the generation move. A render thread that
  made a texture from a handle it held should register it with
  `registrar.set_texture_source_on(handle.generation(), …)`: a texture of a device replaced in the
  meantime is then dropped instead of being drawn on the new one. (`set_texture_source` takes the
  texture as made on the device `gpu_handle()` has at the call.) A surface that was unmounted
  during the replacement drops its old target and texture when it is mounted again. Textures you
  gave to `publish` all come back from `take_free`, with their old `generation`: drop them.
- **Do not set your own `set_device_lost_callback` on rinch's device.** wgpu keeps one per device,
  and yours would replace rinch's: rinch would no longer learn of the loss.
- **A `RenderSurface` GPU render callback needs nothing:** its next frame has a new target on the
  new device, it gets that frame without asking, and `frame.generation` has changed — rebuild the
  pipelines and buffers you made for the old one when it does.

```rust
on_gpu_device_replaced(move |gpu| {
    let Some(gpu) = gpu else { return }; // presenting with software now
    engine.change_device(gpu.device.clone(), gpu.queue.clone(), format);
    let texture = engine.render_target();
    registrar.set_texture_source(texture.clone(), texture.create_view(&Default::default()), w, h);
});
```

**With `App::external_gpu` the device is yours, so the loss is too.** rinch does not watch it
(wgpu keeps one device-lost callback per device, and rinch's would take yours away). Watch it with
`device.set_device_lost_callback`, and from that callback report the loss with the stack's
`loss_reporter()`: rinch then stops presenting frames on the lost device. Until you hand over a replacement every call on
the device fails, and wgpu's default error handler panics on a validation error from a resource
the loss made invalid, so install a `device.on_uncaptured_error` handler that drops errors once
the device is lost (rinch installs one like it on its own device). Then make a new stack and hand
it over with `replace_external_gpu(ExternalGpu { … })`, from any thread: rinch rebuilds its windows
on it and calls the listeners as above. It works with no loss too, to move the app to another
GPU. Give each device a callback with its own reporter, made from the `ExternalGpu` you hand over:
it names that device, so a device that reports its loss late, or that you destroy after the move,
leaves its successor alone, and a replacement lost before rinch takes it up is not drawn on.
The reporter knows the device by the `Arc` in `ExternalGpu::device`, so hand rinch that stack or a
clone of it, not one with the device in a new `Arc`. It does not keep the device alive.

```rust
// For every stack: the one given App::external_gpu, and each replacement.
let gpu = ExternalGpu { instance, adapter, device, queue };
let loss = gpu.loss_reporter();
let lost = Arc::new(AtomicBool::new(false));
let l = lost.clone();
gpu.device.set_device_lost_callback(move |_reason, _message| {
    l.store(true, Ordering::Release);
    loss.report_lost();
    // if this is the stack you use now, tell your engine to make a new one,
    // then call replace_external_gpu
});
gpu.device.on_uncaptured_error(Arc::new(move |error| {
    if !lost.load(Ordering::Acquire) {
        panic!("wgpu error: {error}");
    }
}));
```

`note_external_gpu_lost()`, which this replaces, is deprecated: it names no device, so rinch takes
it to mean the one it draws on now, even when the report is a replaced device's.

The embed API is unaffected: there the host owns the device and the `RinchOverlayRenderer`, and
makes them again itself.

### Migrating from wgpu 27 to 30

rinch moved from wgpu 27 / Vello 0.7 to **wgpu 30 / Vello 0.11** (#1955), and
dropped its patched wgpu fork: there is no wgpu `[patch.crates-io]` to copy any
more. An app that shares rinch's `Device` (`App::gpu_config`,
`App::external_gpu`, `gpu_handle()`, `GpuTextureRegistrar`, a GPU render
callback, the embed API) uses the same wgpu, so its own wgpu code moves with
it. The changes rinch's own code and examples needed:

| wgpu 27 | wgpu 30 |
|---|---|
| `Instance::new(&InstanceDescriptor { .. })` | `Instance::new(InstanceDescriptor { .., display: None })` (by value) |
| `InstanceDescriptor::default()` / `from_env_or_default()` | `new_without_display_handle()` / `new_without_display_handle_from_env()` (or the `with_display_handle` forms) |
| `SurfaceTargetUnsafe::RawHandle { raw_display_handle: h, .. }` | `raw_display_handle: Some(h)` |
| `RequestAdapterOptions { .. }` | add `apply_limit_buckets: false` (or `..Default::default()`) |
| `SurfaceConfiguration { .. }` | add `color_space: SurfaceColorSpace::Auto` (the old behaviour) |
| `surface.get_current_texture()` → `Result<SurfaceTexture, SurfaceError>` | → `CurrentSurfaceTexture::{Success, Suboptimal, Timeout, Occluded, Outdated, Lost, Validation}` |
| `frame.present()` | `queue.present(frame)` |
| `slice.get_mapped_range()` → `BufferView` | → `Result<BufferView, MapRangeError>` |
| `device.push_error_scope(f); … device.pop_error_scope()` | `let g = device.push_error_scope(f); … g.pop()` |
| `PipelineLayoutDescriptor { bind_group_layouts: &[&l], push_constant_ranges: &[] }` | `bind_group_layouts: &[Some(&l)], immediate_size: 0` |
| `RenderPipelineDescriptor { multiview: None, .. }` | `multiview_mask: None` |
| `RenderPassDescriptor { .. }` | add `multiview_mask: None` |
| `VertexState { buffers: &[layout] }` | `buffers: &[Some(layout)]` |
| `DepthStencilState { depth_write_enabled: true, depth_compare: Less, .. }` | `Some(true)`, `Some(CompareFunction::Less)` |

Each row was checked against the wgpu 27.0.1 and 30.0.1 sources; wgpu's own
changelog has the rest (v28.0.0, v29.0.0, v30.0.0 sections). A `RenderSurface`
frame, a registered texture and a Vello scene from the embed API composite as
before; Vello 0.9 began sampling images at pixel centres, and rinch's painter
adjusted, so its images are drawn at the same pixels.

**Use `rinch::vello`; no patch line is needed.** rinch depends on Vello 0.11
from `joeleaver/vello-fork` at a pinned commit (#1955): stock Vello 0.11 makes
every image already in its atlas draw transparent after any render of a scene
with no image, gradient or text, and keeps an image in its atlas for two renders
after its last use, so large or many images can go undrawn; the fork fixes both.
An app on rinch gets it as an ordinary dependency. Build Vello types (a
`Scene`, `peniko` colours, `kurbo` shapes, a `vello::Renderer` for the embed
API's `scene()`) from `rinch::vello`, `rinch::vello::peniko` and
`rinch::vello::kurbo`, not from a `vello` dependency of your own, which would
be a second, unpatched copy whose types do not match rinch's. If you register your own textures with
`Renderer::register_texture` and draw into them in place, call
`Renderer::mark_override_image_dirty` before each render that should show the
new contents (Vello 0.9+ copies an override texture into its atlas only when it
is new or marked).

**Migrating an app from the wgpu-27 rinch:**

- Delete your wgpu-fork `[patch.crates-io]` lines (`wgpu`, `wgpu-core`,
  `wgpu-hal`, `wgpu-types`, `naga`); rinch no longer uses a wgpu fork. Delete
  the winit and dpi ones too (rinch takes its winit fork as a pinned
  dependency since #1962), and add nothing for Vello.
- If you share rinch's GPU device or build Vello types, use `rinch::wgpu` and
  `rinch::vello` instead of declaring your own `wgpu`/`vello` dependencies, so
  the versions can never drift.
- If you need an extra wgpu feature (e.g. `webgpu`), keep `wgpu = "30"` with
  just that feature; Cargo unifies it with rinch's.

**An app that drives winit itself** (an engine's own window and event loop
beside the embed API, as `examples/game-embed` does) declares its own winit;
no rinch API takes a winit type. rinch is on winit 0.31.0-beta.4 (#1962);
naming the same dependency (the rev in rinch's workspace `Cargo.toml`) keeps
one winit in the build:

```toml
winit = { git = "https://github.com/joeleaver/winit-fork", rev = "3a83f08a16df9bfab45bcd6d983621f1910e1621" }
```

From beta.2, winit's public enums are `#[non_exhaustive]` (a `match` on
`MouseScrollDelta`, `PointerSource`, `ButtonSource` and the rest needs a `_`
arm), and an OS drag is a data transfer: `DragEntered { id, position }`,
`DragPosition`, `DragDropped { id, .. }` and `DragLeft`, with the dragged
data fetched by `ActiveEventLoop::fetch_data_transfer` and accepted with
`set_valid_dnd_actions` (winit's changelog, beta.3 and beta.4).

### Layout Size

Query the surface's current layout dimensions (set by CSS/Taffy) to match your render resolution:

```rust
let (w, h) = surface.layout_size();
// or from the registrar:
let (w, h) = registrar.layout_size();
```

### Surface Events

Events are dispatched to the handler set via `set_event_handler()`. Coordinates are in logical pixels relative to the surface's top-left corner.

| Event | Fields | Description |
|-------|--------|-------------|
| `MouseDown` | `x, y, button` | Mouse button pressed |
| `MouseUp` | `x, y, button` | Mouse button released |
| `MouseMove` | `x, y` | Mouse moved over surface |
| `MouseWheel` | `x, y, delta_x, delta_y` | Scroll wheel |
| `MouseEnter` | `x, y` | Cursor entered surface |
| `MouseLeave` | — | Cursor left surface |
| `KeyDown` | `SurfaceKeyData` | Key pressed (when focused) |
| `KeyUp` | `SurfaceKeyData` | Key released (when focused) |
| `TextInput` | `String` | Text input (when focused) |
| `FocusGained` | — | Surface received keyboard focus |
| `FocusLost` | — | Surface lost keyboard focus |
| `PointerMotion` | `dx, dy` | Raw mouse motion while the surface holds the pointer lock (below) |

**A key you use, claim.** A `KeyDown` your event handler acts on still gets rinch's
default action unless `set_key_handler` claims it: an arrow scrolls the page, Ctrl+A
selects the page's `user-select: text`, and Ctrl+C copies what is selected. A terminal
or a game that uses such keys claims them.

**A press keeps the pointer.** From a press on the surface until the release of the button
that started it, every move of that pointer and that release go to the surface wherever it is
(coordinates then fall outside the surface's size), and it hears no `MouseLeave` until
then; a `MouseLeave` follows a release off the surface. A press of another button on it
meanwhile is a chord: the surface hears it and its release, and keeps the pointer (the
browser reports no chord). Every press ends once, and a surface hears no release of a
press it did not hear: one that started elsewhere, or another finger's. (In a browser,
a canvas you take out of the page during a press while its surface stays mounted hears no
end until that pointer presses it again.) The browser backend does
this with `setPointerCapture`. Desktop routes the *surface's* events the same way, but
not the document's: DOM hover (`:hover`, `onmouseenter` / `onmouseleave`) and the cursor
still follow the element under the pointer during the press, where a browser routes them
to the capturing canvas.

A press whose release never arrives is ended without one, and the surface hears it ended —
one `PointerCancel` with pointer events, else a `MouseUp` for each button it held, where
that pointer was last: on desktop when
the window loses focus, when the same pointer presses the left button again (another
finger's press proves nothing) or another button it already holds, on a platform
`PointerCancel` (Android's touch-scroll takeover), and silently when the surface unmounts; in the browser on `pointercancel`.

**Pen, touch and pinch: pointer events (opt-in).** A drawing surface wants to know which
device pressed and how hard. `surface.set_pointer_events(true)` replaces `MouseDown` /
`MouseMove` / `MouseUp` with these (every other surface hears exactly what it did before):

| Event | Fields | Description |
|-------|--------|-------------|
| `PointerDown` | `x, y, button, pointer` | A button, pen tip or finger went down |
| `PointerMove` | `x, y, pointer` | It moved (or its pressure changed) |
| `PointerUp` | `x, y, button, pointer` | The press ended |
| `PointerCancel` | `pointer` | The platform took the pointer away mid-press; no `PointerUp` follows |
| `Pinch` | `x, y, scale` | Two touches spreading or closing, a trackpad pinch, or Ctrl+wheel; `scale` multiplies the zoom (above 1 is in), relative to the last `Pinch` |

`SurfacePointer` is `{ id, kind, pressure, primary }`: `kind` is `Mouse`, `Pen`, `Eraser`,
`Touch` or `Unknown`; `pressure` is `0.0..=1.0`, and a device that cannot measure it
reports `0.5` while down and `0` otherwise (the Pointer Events rule); `id` tells pointers
that are down at once apart (two fingers) and stays the same from a press to its release.
Compare ids for equality only: their values are the platform's. On desktop the mouse is
`1`, a tablet tool `2` and each finger an id of its own above both; in the browser `id` is
the event's `pointerId`, whose value for a mouse differs between engines. What each host
reports:

- **Browser**: Pointer Events (`pointerType`, `pressure`, `pointerId`, `isPrimary`, the
  eraser button); two touches pinch; Ctrl+wheel (a trackpad pinch) pinches.
- **Desktop**: winit's pointer source (a tablet tool's force, a touch's force where
  measured); two touches pinch; a trackpad pinch (macOS, iOS, Wayland) and Ctrl+wheel
  pinch. One move per pointer per frame, as the browser does without
  `getCoalescedEvents`.
- **Android**: every finger is folded into one mouse pointer (id `1`, kind `Mouse`) by the
  touch translation, so there is no `Touch` kind and no two-finger `Pinch`.
- **Embed** (`RinchContext`): the host feeds plain mouse events, so every pointer is the
  mouse (`Mouse`, id `1`); Ctrl+wheel still pinches.

`SurfaceKeyData` contains `key`, `code`, `ctrl`, `shift`, `alt`, `meta`. `key` is spelled like the browser's `KeyboardEvent.key` on both backends, so the space bar is `key == " "` and `code == "Space"`. `code` is the physical key's `KeyboardEvent.code` name, the same on a press and its release whatever modifier changed in between: track held keys by it.

**A focused surface only swallows the keys it claims (issue #482).** `set_event_handler`
keeps receiving every `KeyDown`/`KeyUp` exactly as above — that delivery is unaffected.
`set_key_handler(handler: impl Fn(&SurfaceKeyData) -> bool)` is a separate, additive
registration asked *after*: should this key stop at the surface? Leave it unset — the
default — and the surface claims nothing, so a host's own `window`-level keybindings (and,
on the web, the browser's own reload/find/… shortcuts) keep working the moment the canvas
is focused, and on desktop so do DevTools (F12, unless the app turned it off with
`App::devtools(false)`) and Tab:

```rust
surface.set_key_handler(|key| matches!(key.code.as_str(), "KeyW" | "KeyA" | "KeyS" | "KeyD" | "Space"));
```

The document-level keyboard interceptor (`set_keyboard_interceptor`) is unaffected either
way — it already sees every key before a focused surface does, on both backends.

**Claiming is also how a surface says it used a key** (`RinchApp::key_down_unused`, #3062).
A key the event handler acted on but `set_key_handler` did not claim goes on to rinch's
defaults like any other, and if none applies it is reported unused, so the shell may hand
it to the platform. On Android that matters for Back, which reaches the app as Escape: a
game that opens its pause menu on Escape from `set_event_handler` alone opens the menu
*and* the system goes back, leaving the app. Claim the key the game used:

```rust
surface.set_key_handler(|key| key.code == "Escape" && game_has_a_menu_to_open());
```

The rule runs this way on purpose: if every key a surface heard counted as used, Back could
never leave a game.

**On the web, an unclaimed key also keeps the browser's default action** — no longer
`preventDefault()`ed just because the surface is focused, matching an unfocused `<canvas>`.
Space, PageUp/Down and the arrow keys can scroll the page, and Tab leaves the canvas. A web
game steering with any of those must claim them via `set_key_handler`, or the page scrolls
under it. The same holds on the desktop since #2977: an unclaimed arrow, page key or
Space scrolls the scroller around the surface, or the page.

### Raw input: one ordered stream

`set_event_handler` is the interface's view of a surface's input: pointer moves
come once a frame, and focus changes after the events around them. A game that
tracks held keys or steers a camera wants every event in the order it happened.
Ask for that with `set_raw_input_handler` (issue #3893):

```rust
use rinch::raw_input::{RawInput, RawInputOptions, RawKeys};

let (tx, rx) = std::sync::mpsc::channel();
let control = surface.set_raw_input_handler(
    RawInputOptions { keys: RawKeys::Exclusive, ..Default::default() },
    move |input| {
        let _ = tx.send(input.clone()); // plain data: hand it over and return
    },
);

// The game's thread:
for input in rx.try_iter() {
    match input {
        RawInput::Key { code, pressed, .. } => keys.set(&code, pressed),
        RawInput::Motion { delta, .. } => camera.turn(delta),
        RawInput::Button { pressed: true, .. } => control.request_lock(),
        _ => {}
    }
}
```

| `RawInput` | Meaning |
|---|---|
| `PointerMoved`, `Entered`, `Left` | The mouse or a pen: every move, in the surface's logical pixels |
| `Button`, `Wheel` | With position and modifiers. The wheel's sign is the DOM's: positive is towards the user |
| `Touch` | One finger: `Started`, `Moved`, `Ended`, `Cancelled` |
| `Key` | `code`, `key`, `text`, `repeat`, `pressed`, `modifiers` |
| `KeyboardGained`, `KeyboardLost` | The surface has the keyboard, or not |
| `Motion`, `LockGained`, `LockLost` | The pointer lock |
| `Resized` | Physical size and scale, first and at each change |

- **Nothing sticks.** Before `KeyboardLost` rinch sends the release of every held
  key, and before `LockLost` of every held button. A click elsewhere, a window
  switch and an unmount need no code of yours.
- **Keys** (`RawKeys`): with `Shared`, the default, the interface acts on them as
  well, menu shortcuts included. `Exclusive` keeps them from it, and from the
  page's listeners in a browser. `None` leaves keys to the ordinary handler.
- **A click gives the surface the keyboard** before the click itself arrives. With
  `focus_on_press: false` the interface's own focus rules decide, a moment later.
- **The control** works from any thread: `request_lock()`, `release_lock()`,
  `remove()`. `LockGained` answers a request; a refusal is only logged. In a
  browser, call `request_lock` inside the handler, on a press or a key: a lock
  needs the user's gesture. Escape ends a lock and is not delivered as a key.
- **The ordinary handler** no longer hears what the raw stream carries, only drags
  onto the surface and trackpad pinches. The interface still hears everything, for
  hover, focus and shortcuts.
- **Text from an input method** goes to the interface only.
- **Do not block.** The handler is `Send`, and runs on the thread that hears the desktop.
  With `App::run` that is the interface's too, so a busy interface delays it; with
  [an interface on its own thread](interface-thread.md) it does not. One that takes
  over 4 ms is logged, once.

The surface must be shown by a `RenderSurface` component. On Android and in an
embedded context the stream holds what the host feeds in: one pointer, and the moves
it sends. `examples/pointer-lock` runs on it.

### Mouse look (pointer lock)

`surface.request_pointer_lock()` hides the cursor, keeps it in the window, and
sends the mouse's raw motion to the surface as `SurfaceEvent::PointerMotion { dx,
dy }`: deltas in the platform's units that do not stop at the window's or the
screen's edge, for a first-person camera or an editor's fly camera (issue #2092).
`rinch::window::pointer_lock()` says, reactively, whether it holds and how
(`Locked`, or `Confined` on X11); `has_pointer_lock()` asks the surface. Call it
from the surface's `MouseDown` (in a browser a lock needs a user gesture), and
let go with `exit_pointer_lock()`:

```rust
let s = surface.clone();
surface.set_event_handler(move |event| match event {
    SurfaceEvent::MouseDown { .. } if pointer_lock().is_none() => {
        let _ = s.request_pointer_lock();
    }
    SurfaceEvent::PointerMotion { dx, dy } => camera.turn(dx, dy),
    _ => {}
});
```

The lock ends on Escape (consumed: it closes nothing else), when the window
loses focus, and when the surface unmounts. The whole API, the units and each
platform's behaviour: [Pointer Lock and Raw Mouse Motion](windows.md#pointer-lock-and-raw-mouse-motion).
`examples/pointer-lock` is a working mouse-look surface, on the raw stream above.

#### A surface whose element you built

The lock is held by the surface's element, which the `RenderSurface` component
makes. A surface whose element the app builds itself — a named surface from
`create_render_surface_with_name` whose `data-viewport` element you write, or a
`<canvas>` of your own — has none, and `request_pointer_lock()` answers
`PointerLockError::NotConnected` (issue #2219). Give it the element with
`bind_element`:

```rust
let surface = create_render_surface_with_name("stage");
// While rendering the component that builds the element:
let stage = rsx! { div { "data-viewport": "stage", style: "width: 100%; height: 100%" } };
surface.bind_element(&stage);
```

The surface's lock is then that element's and the surface's own: its motion
reaches the surface's event handler (also for a handle no `RenderSurface`
component mounted), `has_pointer_lock()` answers for it, and it ends with the
binding. Binding gives the surface an element and nothing else: it does not
mount the surface or route the element's pointer events to it. A binding wins
over the component's element while both exist; `unbind_element()` goes back to
it, and `element()` says which one is in force. A binding made where no
component owns the running code lasts until it is unbound, re-bound, or the
handle's last clone drops. Re-binding the same element inside its owner (a
handler or an effect that binds on every run) changes nothing.

| When | What happens (default) | Option |
|------|------------------------|--------|
| the binding was made inside a component (while it rendered, or in its event handlers or effects), and it unmounts | unbound; the lock ends at once | `BindElementOptions::scoped(false)` keeps it |
| the element leaves the document | the lock ends (desktop: on the next event; web: the browser ends it), the binding stays | — |
| `unbind_element()` | the bound element's lock ends | — |
| re-bound to another element while locked (granted or pending) | the lock ends, as on unmount | `lock_on_rebind(LockOnRebind::Move)` asks for it on the new element without releasing first |
| the element is bound to another surface | taken from it, as `appendChild` takes a node from its old parent; that surface's lock on it ends | `if_bound_elsewhere(IfBoundElsewhere::Refuse)` answers `BindElementError::BoundElsewhere` |
| the handle's last clone is dropped | the binding and the surface's lock end | — |

```rust
surface.bind_element_with(
    &other,
    BindElementOptions::new().lock_on_rebind(LockOnRebind::Move),
)?;
```

`Move` is granted at once on the desktop. In a browser it asks `requestPointerLock`
on the new element while the old one is still locked, which is how the Pointer
Lock API moves a lock between elements; if the browser refuses, the old lock is
exited too and none is held. A move to an element that is not in a document ends
the lock.

### How often the render callback runs

`set_render_callback` keeps each backend's original pacing until you choose one: on desktop
it runs whenever the window paints (for any reason), on the web on every animation frame.
`set_continuous` picks the same behaviour on both:

```rust
// A game in play: every frame, on desktop and in the browser.
surface.set_continuous(true);

// An editor viewport: only when something changed.
surface.set_continuous(false);
// …and wherever the scene changes (an event handler, a signal effect):
surface.request_frame();
```

- `set_continuous(true)` — every frame while the surface is mounted. On desktop each run asks
  the window for the next paint; on the web the `requestAnimationFrame` loop keeps going.
- `set_continuous(false)` — on demand: once when the surface first has a size, once more
  whenever its size changes, and once for each `request_frame()` (several requests before the
  next frame are one frame). Nothing else runs it, and the web's loop stops in between.
- `request_frame()` works in every mode, including from inside the render callback — an
  on-demand surface that is mid-animation calls it each frame until it is done.
- A surface with no size is not run, in any mode: one under `display: none`, one whose node
  has left the document (a handle hidden by an `if`), or one not laid out yet. A
  `request_frame()` made meanwhile waits, and draws once the surface has a size; it does not
  keep the app, the browser's animation-frame loop or an embedding host busy in between.
- A surface under `visibility: hidden` **is** run: it is still rendered, with its size, the
  way a `Loader` in a closed `Drawer` keeps animating. A continuous surface in an overlay that
  closes that way goes on drawing every frame; call `set_continuous(false)` when you close it
  (and `true` when you open it again).
- **The callback runs while the surface's node is in the document of a window that paints.**
  For a `RenderSurface` that is its element; for a surface made by name (a `GameViewport`,
  a video, `create_render_surface_with_name`) it is its `data-viewport` node. A named surface
  whose node is unmounted (an `if` that switched views away, a node not mounted yet) is not
  run until the node is back, as a `RenderSurface` component's is not (#2416; before, a named
  surface went on at its last size). A hidden node follows the two bullets above:
  `display: none` has no size and is not run, `visibility: hidden` is. **Work that must go on
  whatever is shown, a simulation's tick or audio, does not belong in the render callback**:
  drive it from outside (a timer, a thread that hands results back with `send()`, or the loop
  that owns the simulation), and let the callback draw the state it finds.
- `RenderSurfaceHandle` is not `Send`, so `set_continuous` and `request_frame` are
  main-thread calls. From another thread, deliver a frame with the `SurfaceWriter` from
  `writer()` (`submit_frame` is `Send + Sync` and asks for the paint itself).

`layout_rect()` returns `(x, y, width, height)`: the top-left of the surface's painted box
(its border box after any transform) in logical (CSS) pixels relative to the window — on the
web, the canvas's `getBoundingClientRect`, read when you call it — and its frame size
(`layout_size()`, the content box on desktop) in physical pixels. Use it to place a menu or tooltip at a
surface-local point on both targets.

### Web (canvas viewport)

The **same** `RenderSurface` + `create_render_surface()` API works on `rinch-web`. On the web the **browser** composites, so rinch creates and manages a real `<canvas>` sized by layout. To draw it with the GPU, prefer the [GPU render callback](#on-the-web) (the `web-gpu` feature), which is the same code as on desktop. Without it, the **app owns the GPU context**: it builds its own WebGPU (or WebGL) surface on the canvas, as below, and rinch links no wgpu.

```rust
use rinch::prelude::*;
use rinch::render_surface::{create_render_surface, RenderSurface};

let surface = create_render_surface();

// After mount, grab the <canvas> and create your own wgpu WebGPU surface on it.
// (canvas_element() returns None until the component has mounted.)
if let Some(canvas) = surface.canvas_element() {
    let wgpu_surface = instance
        .create_surface(wgpu::SurfaceTarget::Canvas(canvas))?;
    // request adapter/device (async on web), configure, and render each frame.
}

// Resize notification (ResizeObserver-driven). Size is PHYSICAL px
// (CSS px × devicePixelRatio), matching desktop — HiDPI-correct out of the box.
surface.set_resize_callback(move |w, h| reconfigure_wgpu_surface(w, h));

// Per-frame tick (drives requestAnimationFrame on web).
surface.set_render_callback(move |_writer, w, h| render_triangle(w, h));

rsx! { div { style: "flex:1;", RenderSurface { surface: Some(surface) } } }
```

Notes:

- **HiDPI out of the box.** `layout_size()` reports **physical** pixels (`CSS px × devicePixelRatio`), rinch sizes the canvas backing store to match, and `set_resize_callback` pushes the new physical size on every resize so you can reconfigure your wgpu/WebGL surface.
- **Input** (pointer / wheel / keyboard incl. `KeyUp` / focus) over the canvas is delivered to `set_event_handler` — rinch does not swallow it. Click the canvas to focus it for keyboard events.
- **CPU path still works & is portable.** `SurfaceWriter::submit_frame` blits via a lazily-created 2D context; it self-disables once you claim a WebGPU/WebGL context. So the same app can run on desktop and web.
- **Clean teardown.** The ResizeObserver and canvas listeners are removed when the component unmounts — no leaks.
- See `examples/webgpu-surface-web` (a WebGPU triangle in a rinch DOM UI, drawn with the GPU render callback). Build with `trunk serve` over `localhost` (so `navigator.gpu` is available).

### API Reference: RenderSurface

| Function / Type | Description |
|----------------|-------------|
| `create_render_surface()` | Create a new surface handle |
| `RenderSurfaceHandle` | Main handle — set event handler, get writer/registrar |
| `SurfaceWriter` | Thread-safe CPU pixel submission (`Send + Sync + Clone`) |
| `GpuTextureRegistrar` | Thread-safe GPU texture hand-over (`Send + Sync + Clone`): `publish`, `take_free`, `on_free`, `is_visible`, or `set_texture_source` |
| `SurfaceTexture` | A texture to `publish`, and as `take_free` hands it back |
| `RenderSurface` | Component — use in RSX with `surface: Some(handle)` |
| `SurfaceEvent` | Input event enum dispatched to handler |

**RenderSurfaceHandle methods:**

| Method | Description |
|--------|-------------|
| `writer()` | Get a `SurfaceWriter` for CPU pixel submission |
| `gpu_registrar()` | Get a `GpuTextureRegistrar` for GPU texture compositing |
| `set_event_handler(handler)` | Set input event callback (main thread closure) |
| `set_key_handler(handler)` | `Fn(&SurfaceKeyData) -> bool`; whether a key already delivered to `set_event_handler` should stop here instead of continuing to a window-level host keybinding (web) or DevTools/inspect/Tab (desktop). Unset: claims nothing (issue #482) |
| `set_raw_input_handler(options, handler)` | One ordered stream of keys, buttons, wheel, motion, focus and lock changes, to a `Send` handler ahead of the interface; returns a `RawInputControl` ([Raw input](#raw-input-one-ordered-stream)) |
| `set_render_callback(cb)` | Per-frame `FnMut(&SurfaceWriter, w, h)` — drives `requestAnimationFrame` on web |
| `set_continuous(on)` | `true`: run the render callback every frame; `false`: on demand (first size, each resize, each `request_frame`). Same on desktop and web (#1768) |
| `request_frame()` | Run the render callback once more at the next frame; callable from inside it |
| `layout_rect()` | `(x, y, w, h)`: the painted box's top-left in logical window px (web: the canvas's client rect), and the frame size (as `layout_size()`) in physical px |
| `set_resize_callback(cb)` | `FnMut(w, h)` fired on backing-size change (physical px) — reconfigure a GPU surface |
| `layout_size()` | Get the current frame size in physical px: desktop, the content box (inside border and padding) × transform scale × display scale; web, the canvas's CSS px × devicePixelRatio |
| `canvas_element()` | **(web only)** the `<canvas>` after mount — create a WebGPU/WebGL context on it |
| `set_gpu_render_callback(cb)` | **(gpu, web-gpu)** `FnMut(&GpuSurfaceFrame)`: draw the surface with rinch's device into a target — desktop: drawn in the scene as the element's content; web: the canvas's current texture; paced like `set_render_callback`, which runs instead when no GPU frame can be given (#1768) |
| `gpu_frames_available()` | **(gpu, web-gpu)** whether a GPU frame can be given now: desktop, a GPU renderer presents the window; web, the page's WebGPU device is ready |
| `set_texture_source(texture, view, w, h)` | **(desktop, gpu)** Set GPU texture directly (main thread only) |
| `has_texture_source()` | Check if a GPU texture is registered |
| `id()` | Surface ID |
| `viewport_name()` | Internal viewport name |

---

## Embed API

The embed API is for when **your game owns the window and wgpu device**. Rinch runs headless — you feed it platform events, it produces a Vello scene, and you render/composite it yourself.

Enable with: `features = ["embed"]`, the headless embed API without the desktop
shell. `rinch::embed` is also there in any build with the GPU renderer (`gpu`,
one of rinch's default features, or `gpu-renderer`), so an app on the default
features needs nothing extra; `desktop` alone (with `default-features = false`)
does not include it.

### Quick Start

```rust
use rinch::prelude::*;
use rinch::embed::{RinchContext, RinchContextConfig, RinchOverlayRenderer};

#[component]
fn game_hud() -> NodeHandle {
    let health = Signal::new(100);
    rsx! {
        div { style: "position: absolute; top: 10px; left: 10px;",
            Text { size: "lg", color: "white", {|| format!("HP: {}", health.get())} }
        }
    }
}

fn main() {
    // Your game creates the window and wgpu device
    let (device, queue, surface, window) = my_engine::init();

    // Create rinch UI context
    let mut ctx = RinchContext::new(
        RinchContextConfig {
            width: 1280,
            height: 720,
            scale_factor: window.scale_factor(),
            theme: None,
            fonts: Vec::new(),
        },
        game_hud,
    );

    // Create overlay renderer from your device
    let mut overlay = RinchOverlayRenderer::new(
        &device, 1280, 720, wgpu::TextureFormat::Rgba8Unorm,
    );

    // Game loop
    loop {
        let events = collect_platform_events(&window);
        let actions = ctx.update(&events);

        for action in &actions {
            match action {
                AppAction::SetCursor(cursor) => { /* set cursor */ },
                AppAction::Exit => return,
                _ => {}
            }
        }

        game.render(&device, &queue);
        let ui_texture = overlay.render(&device, &queue, &mut ctx);
        composite(&device, &queue, &surface, game_texture, ui_texture);
    }
}
```

**Replacing the overlay renderer.** `RinchOverlayRenderer` is bound to the
device it was created on, and the `RinchContext` is not. After a device loss,
drop the renderer, create a new one on the new device and keep the context:
the new renderer's first `render` draws the whole UI, the HUD over a
`GameViewport` included, with nothing changed in the document and nothing to
mark dirty (#1976). The same holds for two renderers taking turns on one
context, and for one renderer drawing several contexts in turn: a renderer
that does not hold the context's last painted frame has that frame painted
again for it.

**Only what changed is drawn** (#3933). A `render` redraws the parts of the
interface that changed since the last one: a counter ticking over a full-window
game costs the counter, and nothing changed costs no drawing of the interface.
The pixels are the ones a whole redraw gives. You need do nothing for it, and
you may skip renders or not show one: what changed waits for the next `render`.
A resize, a scale change or a new renderer redraws everything, and so does the
first `render` after that.

From then on the overlay keeps the interface in a texture of its own and copies
all of it to `overlay.texture()` at every `render`, so your engine may draw into
that texture as it likes. If it only ever reads the texture, say so once and
save the copy and the second whole redraw too:

```rust
let mut overlay = RinchOverlayRenderer::new(&device, width, height, format);
overlay.set_texture_read_only(true);
```

A `render` then writes only the pixels that changed, and none when nothing did.
Without a `GameViewport` the overlay also needs one texture of the surface's
size less. If you made that promise and did write to the texture, call
`overlay.repaint_all()` before the next `render`.

**Frames in flight.** `render` waits for the GPU only to keep the overlay's
frames in flight at `rinch::gpu_frames_in_flight()` (two by default, #2688): it
first waits until every earlier `render` but the last has finished on the GPU.
Each frame in flight holds wgpu command encoders, and wgpu and the driver keep
the most that were ever alive at once for the life of the device (on RADV 1.3
to 4 MB each), so a host that renders several overlays before the GPU catches
up would otherwise keep that much more memory for good.
`rinch::set_gpu_frames_in_flight(n)` changes the limit from the next frame
(`0` is none); `RINCH_GPU_FRAMES_IN_FLIGHT` overrides it. The overlay's frame
ends with a submission made after everything your engine had submitted by
then, so the limit also holds your own frames in flight to it: with the
default, `render` waits until your frame before last has finished on the GPU.
The setting is one for the process, shared by every renderer: an engine that
keeps more of its own frames in flight sets a higher limit, or `0`, which
lifts it for all of them.

**A frame that does not fit.** `render` does not wait for its frame's GPU work,
so a frame too large for Vello's buffers goes out undrawn and is found out a frame or so
later; the buffers grow and the frame is drawn again. A host rendering every
frame gets this from the next `render`. A host that renders only when
`needs_update` says so does not: a lost frame is about the renderer's buffers,
and the context cannot know of it. After each `render`, call
`overlay.check_frames(&device)`, again at `check_again_at` until that is `None`,
and `render` when `needs_render` is true. It also says so when what is painted
over a `GameViewport` could not be drawn, until a `render` succeeds (#3916). It never waits. (A lost device is
different: wgpu's `Device::poll` panics on one rather than returning an error,
so a call that polls cannot be your way of finding out. `set_device_lost_callback`
is; stop calling into the renderer once it fires.)

**What frames needed of Vello's buffers.** `overlay.record_bump_reports(n)`
keeps, for each of the next frames whose counters come back (the newest `n`),
a `rinch::vello::BumpReport`: what the frame needed of each buffer
(`needed()`), what it was given (`given`) and the first sizes Vello's rules
give its target and scene (`initial()`). `overlay.take_bump_reports()` drains
them; `record_bump_reports(0)` stops. Off by default, and off it keeps
nothing. It is for measuring those rules on your GPU and your scenes;
`examples/bump-calibration` does that for rinch's.

### RinchContext

`RinchContext` is the main handle. Create it during initialization, call
`update()` each frame.

**Multiple contexts.** Several `RinchContext`s can coexist on one thread — a
screen HUD plus N render-to-texture panels, say. Each context tracks signal
changes through its own subscription (so creating or dropping one never
silences another) and keeps its own document-scoped element-bounds signals,
editor registrations, and focus requests. Stores/contexts are **namespaced
per context** (#136): a `create_store` inside a context's component lands in
that context's own namespace, its effects and event handlers resolve that
namespace first — and so do a timer, an `rinch-http` completion, a
`run_on_main_thread` closure, a `rinch-ws` event and a menu, tray, hotkey,
notification or focus-target callback made inside it, wherever it is fired
(#1032; a menu item built in `main` is no context's, even clicked in a
context's DOM bar, and an `unowned` timer that outlives its context runs in
that dead namespace, where `create_store` leaves an entry nothing clears;
the dismiss stack and the interceptors still run at the thread-global root,
#1665) — and lookups **fall back to the thread-global namespace** for
stores created outside any context (e.g. before mounting). Two contexts can
therefore create the *same* store type without overwriting each other, and
dropping a context clears its namespace. One caveat remains: each context
still processes the input events *you* feed it — route each window's events
only to its own context.

**Background threads.** The documented cross-thread pattern works in embed:
`Signal::send()` / `Signal::update_send()` from a worker, and
`run_on_main_thread()` for anything else, marshal the write onto the thread that
created the context and apply it at the top of the **next `update()`** — before
the events of that frame, so a queued write and an event handler are absorbed by
the same layout pass. Everything that rides that transport comes with it:
`set_timeout`, `rinch-http` completions, `rinch-ws` events. `Signal::set()` and
`Signal::update()` still panic off that thread — only the `_send` variants
marshal.

The queue is the thread's, so a `RinchContext` you drive drains work queued
against *any* context on that thread. That is fine: the payload writes its own
signals, signals belong to a thread rather than a document, and the document it
touches is still repainted by its own `update()`.

**Contexts on several threads.** A context may live on a thread of its own,
beside a rinch window (`App::run`) or other contexts. Create it there, and call
`update()` there: it never moves. Each such *interface thread* runs by itself,
with its own signals, timers, pictures and queue, so a slow frame or a blocked
handler on one delays no other.

```rust
std::thread::spawn(|| {
    let mut ctx = RinchContext::new(config, panel);
    let me = std::thread::current();
    ctx.set_waker(move || me.unpark()); // something arrived for this thread
    loop {
        for action in ctx.update(&next_events()) {
            // draw on RequestRedraw, …
        }
        if !ctx.needs_update() {
            std::thread::park();
        }
    }
});
```

`set_waker` is for a host that sleeps between frames: it is called, on whichever
thread the news came from, when a timer comes due, a `send` or a worker's answer
arrives, a picture has loaded or a `RenderSurface` gets a frame. Have it only
nudge your thread. A host that calls `update()` every frame does not need it.
(The caret's blink is not an arrival: sleep no longer than
[`next_wake()`](#rinchcontext) says.)

What crosses threads:

- `signal.send(..)` and `signal.update_send(..)` go to the thread that made the
  signal. Writing or reading another interface thread's signal directly panics,
  with a message that says so.
- `run_on_main_thread(..)` from a thread you started goes to the **main** interface
  thread: the window's, or the first context's where there is no window. (In a
  [`rinch::worker`](./workers.md) handler it goes to the interface thread that made
  the worker.) To answer another
  one, take a `HostThread` on it before the work starts:

```rust
let home = rinch::HostThread::current(); // on the context's thread
std::thread::spawn(move || {
    let answer = slow_work();
    home.run(move || show(answer)); // runs in that context's next update()
});
```

- Timers, `spawn_local`, `rinch-http`, `rinch-ws`, `rinch-rtc`, `rinch::worker`, the
  clipboard and pictures answer on the thread that asked, with nothing to do.
- Font defaults set once (`rinch::font::set_font_defaults`) hold on every thread
  that starts laying out afterwards.
- Menus, the tray, hotkeys and notifications are the main interface thread's: use
  them there.

Beside `App::run`, start timers, tasks and `run_on_main_thread` work in the root
component, not in `main()` before `run()`: until the app starts, that work goes to
a context that is already running.

When an interface thread ends, its timers stop and what is still on its way to it
is dropped.

> Before issue #172 an embedded context registered the main thread but no
> dispatcher, and a background-thread `send()` panicked on the calling thread.
> If you pinned an older rinch and wrapped your worker writes to avoid it, you
> can drop the workaround.

**In a browser (wasm32).** A page whose only rinch host is a `RinchContext` —
a game that owns the canvas and composites rinch's scene, with no `rinch-web`
root — gets the browser's scheduling from the context: `RinchContext::new`
installs the timer backend (`setTimeout`) and the task scheduler
(microtasks) on wasm32, so `set_timeout`, `set_interval`, `sleep`,
`spawn_local` and the timers inside `rinch-ws` / `rinch-rtc` run with no
`update()` needed to start them (issue #1956). `update()` still drains polled
signals once a frame. Work that arms a timer **before** the first context is
created needs the runtime first: call `rinch::install_web_runtime()` at
startup (idempotent; it also installs a between-frames poll drain). It is a
no-op on native targets, so a cross-platform app needs no
`#[cfg(target_arch = "wasm32")]` around the call. See
[Running on WASM](wasm.md#a-page-with-no-rinch-root).

**Timed work: the caret blink.** A focused rich-text `Editor`'s caret toggles
every 530 ms, and `update()` ticks that clock just as the desktop runtime does
after each event-loop turn (issue #331). A host that calls `update()` every
frame needs nothing more. An **event-driven** host — one that renders only when
input arrives — asks `ctx.next_wake()` after each `update()`: it is the instant
the caret next toggles (what desktop arms its `ControlFlow::WaitUntil` with), or
`None` when nothing is blinking. Schedule a wake for it, or the caret toggles
only when some unrelated event happens to arrive. `needs_update()` answers
`true` once that instant has passed. A blurred host window
(`PlatformEvent::WindowFocus(false)`) stops the blink with the caret solid and
arms no wake. Each context has its own blink clock (issue #1149): two contexts
on one thread that each have a focused editor both blink, each on its own
phase, and blurring or typing in one leaves the other's blink alone.

**RenderSurface in an embedded context.** A `RenderSurface` works inside a
`RinchContext` the way it does on desktop: `scene()` tells each surface in
that context's document its physical layout size, runs its render callback, and
paints its latest frame inline at the surface's box (issue #331). Call `scene()`
once per frame — every call runs the render callbacks again. A frame submitted
from another thread makes `needs_update()` true and the next `update()` answer
`RequestRedraw`. Several contexts on one thread each drive only their own
surfaces, and a thread with no `RenderSurface` at all pays nothing for this in
`scene()`.
Three things are **not** composited by rinch in an embedded context, because
the host owns compositing there: a surface registered under a `data-viewport`
name (`create_render_surface_with_name`), a `<video>` / `VideoViewport` (whose
frame sink is installed only by the desktop runtime), and a
`GpuTextureRegistrar` texture on a `RenderSurface` (read back only through the
desktop runtime's own device, so in an embedded context it draws nothing, and
its `notify_frame_ready` asks for no redraw). Treat them like a [`GameViewport`](#split-layout-viewport-hole)
hole: render into your own target and composite it under rinch's overlay.

### Input Routing

For HUD overlays, use `wants_mouse` and `wants_keyboard` to decide whether input goes to the UI or the game:

```rust
if ctx.wants_mouse(mouse_x, mouse_y) {
    ctx.update(&[mouse_event]); // UI element under cursor
} else {
    game.handle_mouse(mouse_x, mouse_y); // game content
}

if ctx.wants_keyboard() {
    ctx.update(&[key_event]); // text input focused
} else {
    game.handle_key(key); // game shortcuts
}
```

`wants_keyboard()` asks before the key; **`RinchApp::key_down_unused()`
answers after it** (#3062). Give the UI the key first, then read
`ctx.app().key_down_unused()`: `true` means rinch did nothing with that
`KeyDown` — no handler, dismiss entry, popup or editor took it, and none of
rinch's default actions applied — so the game may use it:

```rust
ctx.update(&[key_event]);
if ctx.app().key_down_unused() {
    game.handle_key(key); // the UI had no use for it
}
```

A default action counts only when it did something: an arrow with nothing
focused and nothing to scroll is unused (so it can steer a camera), as are
Enter with no field to commit, Enter or Space on a focused element with nothing
to click (no `onclick` on it or around it), Tab with nothing focusable, and a
character with no field to type into. An arrow in a focused text field, a
scroll, a Tab that moves the focus and Enter that submits are used. A focused
field owns the clipboard, select-all and undo chords; with no field focused,
copy is used when there is selected text, select-all when it selected some
(with nothing selected it takes the page's `user-select: text`), and the others
are unused.

The auto-repeats of a press rinch used are used too, until the key's release,
even after the press closed the dialog it was for: a held Enter never reaches
the game. That needs `repeat: KeyRepeat::Repeat` on them. A focused
`RenderSurface` uses a key only by claiming it with `set_key_handler` (see
[Surface Events](#surface-events)). The answer is for the last `KeyDown` only; a `KeyUp` leaves it, and it is `false`
before any key.

So never ask it about a release: **send a key's release to whoever got its
press.** With W held in the game, an Enter the interface uses makes the answer
`false`, and it is still `false` at W's `KeyUp`: a host that asked again there
would keep the release from the game, and W would stick. Give rinch every
release, and the game those of the keys whose press you gave it:

```rust
ctx.update(&[key_event]);
if pressed {
    if ctx.app().key_down_unused() {
        held_by_game.insert(key);
        game.key_down(key);
    }
} else if held_by_game.remove(&key) {
    game.key_up(key);
}
```

> **A mouse-clicked plain button does not claim `wants_keyboard()` —
> a Tab-focused one still does** (issue #548). A `<button>`/`<a href>` is
> focusable with no `tabindex` needed, so a single click on one (no Tab
> involved) used to make `wants_keyboard()` answer `true` until the next
> click landed somewhere else — a host following the pattern above then
> stopped seeing its own Esc/hotkey presses the moment the user clicked
> *any* button in a HUD. The fix follows the browser's own `:focus-visible`
> split rather than "is a node focused" or "did it register anything":
>
> - A **mouse click** on a plain button/link only ever consumes Enter/Space
>   through rinch's own activation path, so it does not need the host's
>   keyboard — `wants_keyboard()` is `false`.
> - **Tab** (or a programmatic `NodeHandle::focus()`) onto that same plain
>   button sets its keyboard-focus ring (`is_focus_visible`), and
>   `wants_keyboard()` is `true` — so Tab navigation and Enter/Space
>   activation of ordinary controls keep reaching rinch under the pattern
>   above, exactly as before #548's fix.
> - A **custom widget** that registered its own
>   [`FocusEntry::on_key`](rinch::focus_registry::FocusEntry::on_key)
>   (`register_focus_target` — arrow-key navigation, a shortcut of its own)
>   is `true` whichever way it was focused: the runtime can't know which
>   keys it wants without seeing them.
> - An open native **`<select>`** popup is always `true` too — its own
>   arrow/Enter/Escape handling needs every key (a separate, pre-existing
>   gap folded into the same fix).
>
> The ring is Chrome's `:focus-visible`, so a key that *reaches* rinch while a
> clicked button has the focus rings it (#3749), and `wants_keyboard()` is
> `true` from then on, as after Tab. A host following the pattern above never
> hands rinch that key, so the button stays out of its way; a host that gives
> rinch every key first (`key_down_unused`, above) gets Chrome's behaviour.
> A clicked native `<select>` and a clicked focusable element of editable
> content (a `contenteditable` with a `tabindex`, or a `tabindex` element
> inside one), which match `:focus-visible` on any focus as in Chrome
> (#3758), answer `true` too: keys go to them there. "Editable" is the computed
> `-webkit-user-modify` (#3768), so a `tabindex` element styled `read-write`
> counts. A `focus_with(FocusOptions::new().focus_visible(b))` (#3767) moves
> only the ring: `wants_keyboard()` answers as a plain `focus()` would, so a
> `<select>` focused without its ring still takes its arrow keys.

> **A viewport hole must stay hittable — that is what routes the mouse.**
> `wants_mouse` only reports "the game wants this" when the hit-tested node has a
> `data-viewport` ancestor. A hole that is *not* hittable inverts the routing: the
> hit falls through to `body` behind it, the walk up from `body` finds no
> `data-viewport`, and `wants_mouse` answers `true` — **everywhere**. The game
> silently receives no mouse input at all, with nothing in the layout or the
> render looking wrong.
>
> Since #207 `GameViewport` needs no defending: every `data-viewport` node gets
> `pointer-events: auto; background: transparent;` from the UA stylesheet, so both
> `GameViewport { name: "main" }` and `GameViewport { name: "main", style: "flex: 1;" }`
> route correctly. Because those defaults are a UA rule rather than an inline
> style, restyling the hole cannot strip them. (A component's universal `style:`
> prop is merged over the component's inline style per property since #647, so
> it would only displace an inline default by declaring that same property.)
> Being a UA declaration, it also survives `pointer-events: none`
> inherited from a HUD root, and still loses to any `pointer-events` you declare on
> the viewport yourself (which is how you deliberately hand a region back to the
> UI).
>
> **The inheritance trap is still real for everything you build yourself.**
> `pointer-events` is inherited, so `pointer-events: none` on a HUD root — the
> natural way to let clicks fall through to the game — reaches every descendant.
> Your own HUD controls, and any hand-rolled hole that isn't a `data-viewport`
> node, need an explicit opt-in:
>
> ```rust
> div { style: "pointer-events: none;",          // HUD root: clicks fall through
>     GameViewport { name: "main", style: "flex: 1;" }   // hittable by default
>     div { style: "pointer-events: auto;", /* real HUD controls */ }
> }
> ```
>
> That inheritance is spec-correct, not a bug — but the overlay idiom that triggers
> it is the obvious one to reach for, so it is worth designing around up front.
> (`visibility: hidden` works the same way: it is inherited, so a hidden HUD root
> makes its whole subtree unhittable, and a descendant that sets
> `visibility: visible` is painted and takes pointer events again, on desktop as
> in a browser — issue #843.)

#### `title` tooltips in a context

An element's `title` shows as a tooltip after the pointer rests over it, as on
desktop (#1646). The rest is timed, so an event-driven host must call `update`
at [`next_wake()`](#rinchcontext), which includes the tooltip's deadline. When
the pointer leaves the UI's surface — the window, or the part of it you route
to rinch — send `PlatformEvent::MouseLeft` in the next `update`, or call
`ctx.pointer_left()`, which does the same at once and answers whether a frame
is owed. Otherwise a tooltip showing at the time stays until the next press,
key or move, and what the pointer was over stays `:hover` and never hears its
`onmouseleave`. `ctx.app_mut().set_title_tooltips(false)`
turns tooltips off for a HUD that does not want them.

#### Pointer lock in a context

Your engine owns the window, so it owns the cursor grab too. Pointer lock in a
context (#2092) needs three things from the host, and without the first
`request_pointer_lock` answers `PointerLockError::Unsupported`:

1. **A `PointerLockHost`**, installed on the UI thread with
   `rinch::window::set_pointer_lock_host(Some(Box::new(host)))`. Its `lock`
   grabs the pointer and hides the cursor and answers what it got
   (`Ok(Some(PointerLockMode::Locked))`, `Confined` where the platform cannot
   hold the pointer still, an `Err` when it refused, or `Ok(None)` when the
   platform answers later — then call `rinch::window::pointer_lock_changed`
   when it does); `unlock` gives the pointer back. With winit it is
   `set_cursor_grab(Locked)`, else `Confined`, and `set_cursor_visible`;
   refuse with `PointerLockError::NotFocused` while the window has no focus
   (X11's confinement is an active grab an unfocused window also gets). Call
   `pointer_lock_changed(None)` too when the platform takes the grab away on
   its own.
2. **The raw motion**, as `PlatformEvent::PointerMotion { dx, dy }` in
   `ctx.update` (winit's `DeviceEvent::PointerMotion`, SDL's relative motion).
   Summing a burst into one event per frame is fine and cheaper.
3. **Focus loss and Escape**, which the host already forwards:
   `PlatformEvent::WindowFocus(false)` releases the lock, and an Escape
   `KeyDown` while it holds releases it and is consumed, with its repeats until
   the `KeyUp` (route it to rinch, not to your game, while `pointer_lock()` is
   `Some`). An element holding the lock that leaves the document releases it
   on the next `update`. With several contexts on one thread the lock belongs
   to the context that asked (the one dispatching, or the element's): only its
   focus loss and Escape end it, so feed those to every context as usual, and
   feed `PointerMotion` to one.

A WASI guest (`wasm32-wasip1`, rinch built with `components,theme`) has the
same API and no `RinchApp` to feed events to, so it has no host either until
the guest installs one: a `PointerLockHost` that forwards the grab across the
plugin boundary to the real window. The guest's glue then calls
`rinch::window::dispatch_pointer_motion(dx, dy)` with the motion the host sends
it, and `pointer_lock_changed(None)` when the host reports the lock gone — on
its Escape and its focus loss, which the host decides there, since nothing in
the guest sees them. Or keep mouse look on the host's side of the boundary.

### Input methods (IME)

Your engine owns the window, so it owns the platform input method (IBus, a
Wayland `text-input`, Windows TSF, macOS's input sources). rinch tells you what
the focused target wants; you switch the input method on and off and place its
candidate window, and feed the composition back in:

```rust
// The caret area is an `ElementBounds` in the context's logical px; your
// platform probably wants physical px.
let to_physical = |b: ElementBounds, s: f32| (b.x * s, b.y * s, b.width * s, b.height * s);

let actions = ctx.update(&events);
match ctx.take_ime_change() {
    Some(ImeChange::Enable { cursor_area, .. }) => {
        // Switch the platform IME on, its candidate box at the caret — or
        // wherever the platform likes while the target has no caret yet.
        platform_ime_enable(cursor_area.map(|b| to_physical(b, scale)));
    }
    Some(ImeChange::Update { cursor_area, .. }) => {
        platform_ime_move_candidate_box(to_physical(cursor_area, scale));
    }
    Some(ImeChange::Disable) => platform_ime_disable(),
    // `ImeChange` is `#[non_exhaustive]`: a later request kind lands here.
    Some(_) | None => {}
}
// The platform's composition events go back in on the next update:
// PlatformEvent::Ime(ImeEvent::Enabled / Preedit { .. } / Commit(..) / Disabled)
```

`take_ime_change()` answers the change from what it last reported, so call it
once per frame and apply every answer: it is the same decision the desktop
shell makes for its window after every event-loop turn. An editor that commits a
composition itself (a press elsewhere, `finish_composition`) answers a `Disable` and,
on the next call, an `Enable`, so the input method drops the text. `ime_state()` reads the
wanted state itself (`ImeState { enabled, cursor_area, .. }`) without consuming
anything. The IME is on for a focused `<input>`/`<textarea>`, an editor that is
not read-only, and a node registered with `FocusEntry::on_ime`; it is off for
everything else and while you have reported the window blurred
(`PlatformEvent::WindowFocus(false)`). That is not `wants_keyboard()`: a node
that reads keys but takes no text wants the keyboard and no input method. The
caret area is where the caret is painted, so it follows transforms and a text
field's horizontal scroll.

### Window requests

Your content may ask for things of its window: `set_window_title`,
`rinch::windows::hide_current_window` and `show_current_window`,
`set_current_window_size`, `rinch::exit`, and the rest of `rinch::windows`.
Your engine owns that window, so the context keeps these requests for you
instead of carrying them out. Read them after each `update` with
`take_window_requests()` and honour the ones you want for your own window:

```rust
let actions = ctx.update(&events);
for request in ctx.take_window_requests() {
    match request {
        WindowRequest::SetTitle(title) => my_window.set_title(&title),
        WindowRequest::Hide => my_window.hide(),
        WindowRequest::Show => my_window.show(),
        WindowRequest::SetSize(w, h) => my_window.resize_logical(w, h),
        WindowRequest::Exit => quit = true,
        // `WindowRequest` is `#[non_exhaustive]`; ignore what you don't support.
        _ => {}
    }
}
```

The requests come oldest first and are taken once. They are the same
`WindowRequest` values `rinch::testing`'s `TestApp` reports. A request
belongs to a context when that context's code made it: in its component,
including the component's first line, in a handler or effect, or in a
`rinch::exit` call. Two contexts each read only their own. A request made
outside any context's code goes to the desktop runtime if your process runs
one. If the process made a `RinchContext` and no desktop runtime, the
request is dropped, because nothing would ever carry it out, except
`rinch::exit`: one exit is kept, so that an app that renders offscreen and then
calls `App::run` still ends at once when asked to before the run (it does
nothing in a process that never runs one). Needs the `windowing` feature,
which `desktop` includes; without it, `rinch::windows` does not exist.

### Split Layout (Viewport Hole)

Use `GameViewport` to mark a transparent region where the game renders:

```rust
use rinch::embed::GameViewport;

#[component]
fn editor_ui() -> NodeHandle {
    rsx! {
        div { style: "display: flex; flex-direction: column; height: 100%;",
            div { class: "toolbar",
                Button { onclick: || save(), "Save" }
            }
            div { style: "display: flex; flex: 1;",
                div { style: "width: 200px;", /* side panel */ }
                GameViewport { name: "main", style: "flex: 1;" }
            }
        }
    }
}
```

Query the viewport rect to set your game's render region:

```rust
if let Some(rect) = ctx.viewport_rect("main") {
    game.set_viewport(rect.x, rect.y, rect.width, rect.height);
}
```

#### The viewport is the base layer

**Nothing behind a `GameViewport` is ever visible.** Its box shows the game's
pixels: everything painted beneath the viewport — ancestor backgrounds
(whether or not they clip), earlier siblings, the window's base colour — is
replaced there by the game (or, in an embedded context, left transparent for
yours). What
is painted *after* it draws over the game as usual: its own border, its
children, later siblings, an element with a higher `z-index`, popups, your
HUD. So a full-window panel with a background around the viewport needs no
special treatment.

The clear is the viewport's own shape — a `border-radius` on it rounds the
game's corners, the UI covering them — and it is clipped by the viewport's
clipping ancestors and moved by its transform, like any paint of the element.
It holds on the desktop GPU window, which composites the game under the UI and
replaces what is beneath the viewport there; in an embedded context, where
`RinchOverlayRenderer::render(&device, &queue, &mut ctx)` leaves the texture
transparent inside the viewport for your host to composite the game under;
and on the software window, which clears the box and draws the frame in the
scene. A clipping ancestor with a background — an `overflow: hidden` panel,
square or rounded, or a scroller the viewport is partly scrolled out of — is
replaced under the viewport's visible part, edges included, on all three.

> **Rendering `ctx.scene()` yourself.** A host that renders the scene with
> its own Vello renderer, instead of `RinchOverlayRenderer`, gets the
> viewport cleared *in the scene*, clipping ancestors' backgrounds included.
> Render it at its own origin and size: appended to another scene under a
> transform (other than a move by whole 16px tiles), a clipping ancestor's
> background can show over the game along that ancestor's edges.
> The desktop GPU window falls back to the same in-scene clear for a frame in
> which the viewport sits in a group effect or under a rotation (below), which
> the debug warnings name.
>
> Such a host also keeps its own Vello's buffers honest. `render_to_texture`
> does not wait for the GPU, so a frame too large for its buffers goes out
> undrawn and is found out a frame or so later. A host that renders every frame
> repairs it by rendering the next one; one that stops rendering when nothing
> changes calls `Renderer::check_frames` until it stops answering `Pending`, and
> renders again on `Lost`.

**The game fills the viewport's border box.** The viewport is a base layer,
not a framed element: the game's layer (or, on the software window, its
frame, fitted `contain`) covers the whole box, and the viewport's own border
and its children are painted over it, so a border hides the game's edge and
the padding shows the game. That differs from a `RenderSurface`, whose frame
sits in its content box, inside its padding. `RinchContext::viewport_rect`
reports that border box, so render the game at its size.

Two things break the rule, and a **debug build warns once per viewport**,
naming it and the element responsible:

- **A group effect** on the viewport or an ancestor — `opacity` below 1,
  `mask-image`, or `filter`. The viewport is cleared inside the group, and the
  group is then composited over what is beneath it, so that shows through over
  the game. Put the effect on the viewport's siblings instead, or move the
  viewport out of the element.
- **A transform other than a translation** (a rotation, scale or skew) on the
  viewport or an ancestor: the clear turns with the element, but the game's
  layer is composited axis-aligned at the viewport's box. Keep the viewport's
  transforms to translations. (The software window draws the frame under the
  same transform, so there only the group warning applies; the desktop GPU
  window composites a translated or scaled viewport exactly, and warns only
  for a rotation or skew.)

> **A hole with nothing behind it: `data-viewport-ready`.** The clear removes
> everything beneath the viewport, the window's base included, so on a
> transparent window a hole nothing fills is see-through to the desktop, not
> to your app ([#186]). A viewport whose
> content can be *absent* opts out by stamping `data-viewport-ready="false"` on
> the hole; paint then clears nothing and the node paints its own
> `background`, which is the natural seat for a poster or an error affordance.
> Set it back to `"true"` once there is something to show.
>
> The attribute is an **opt-out, and absence means ready**: a `data-viewport`
> node that never stamps it punches unconditionally, exactly as before.
> `GameViewport` is therefore unaffected — it stamps nothing, keeps its hole
> from the first frame, and needs no change. `VideoViewport` (rinch-video) is
> the one built-in that opts in: it stays `"false"` until the decoder has
> handed a real frame to the compositor, and flips back to `"false"` on a
> `PlaybackState::Error`. A node that *does* carry the attribute must say
> exactly `"true"` to punch, so a mis-stamped value fails to the safe side — an
> opaque placeholder, never a see-through window.
>
> **Not ready also means no frame**, on both backends. A surface keeps the last
> buffer it was given, so a video that errors mid-stream still has one; while
> its node says `"false"` that frame is not drawn — the node paints as an
> ordinary element (on both backends since #1768; the GPU backend used to hand
> the compositor no layer for it) — and the node's own `background` is what
> shows. Say `"true"`
> again and the frame the surface holds is back, with no new frame needed.
>
> Since [#358] software cuts no hole for a video at all (see below), so there
> the gate decides only whether the frame or the node's `#000` placeholder is
> drawn.

> **A hole bigger than what fills it: black bars (GPU `GameViewport`).** The
> complementary case ([#354]). Since #1768 this is the `GameViewport` CPU-frame
> path only: video is drawn in the scene on the GPU too (below), with the same
> black bars the software backend paints. The GPU compositor **aspect-fits** a frame inside its viewport,
> so a source whose aspect ratio differs from the box leaves letterbox or
> pillarbox bars — inside the cleared box, but covered by no layer. That was
> see-through to the desktop for a video playing perfectly. The compositor now
> pushes an opaque black layer over the **whole** viewport box under the frame's
> own layer, so the bars come out black exactly as a browser paints them for
> `<video>`, and the hole is always fully covered.
>
> The black is painted by the **compositor**, not by the viewport element. That
> distinction is the whole design: the compositor draws *under* the Vello UI, so
> giving the element an opaque `background` would hide the video entirely.
> `GameViewport` is unaffected — its surface fills its box, so the fit is exact
> and the backdrop is entirely overdrawn.
>
> On the **software** backend the same bars are black for a different reason —
> see the next note.

> **Software paints every viewport inline.** The two backends route viewport
> frames differently, and the split is worth knowing if you are reading the
> compositing code ([#358], [#361]).
>
> | | `RenderSurface` | video | `GameViewport` |
> |---|---|---|---|
> | **software** | inline | **inline** | **inline** |
> | **GPU** | split, or inline when it can't be (#1768, #1865) | **split**, or inline (#1768, #1865) | compositor |
>
> Software used to blit its compositor frames onto the **finished** pixel
> buffer, after the whole UI had been painted, clipped only by the viewport's
> overflow-clipping ancestors. That write has no notion of occlusion, so every
> overlay above a playing video or a game — the nav drawer, `Modal`,
> `DropdownMenu`, `Select`'s popup, tooltips, a HUD, DevTools — was overwritten.
> GPU has no such problem: its layers go down *first* and the Vello UI
> alpha-blends on top, so an opaque drawer already covers the layer there. But a
> layer under the UI showed only through the backgrounds of *clipping* ancestors
> (where paint then cut its hole; since #1866 the viewport clears its own box),
> and took no ancestor's opacity or transform, so
> since #1768 video is drawn in the scene on the GPU as on software: an element
> like any other. Cost, measured on an integrated GPU (Radeon 890M): a 4K
> full-window video is about 25 ms a frame in the scene against 6 ms as a layer;
> a 640×360 one 3–6 ms against 1–3.
>
> Since #1865 the desktop GPU window gets the layer's cost back without its
> limits: a video or a GPU `RenderSurface` is composited outside the scene
> with the UI above it cut out around it, so a new frame under a still UI is
> an upload and a composite, about what a layer cost. Its pixels are the
> scene's except on the edge classes the design record's D10 bounds
> (`docs/design/split-layer-gpu-surfaces.md`). A surface inside an opacity group, a blend or a mask, under a
> rotating or skewing transform, or overlapping another split surface is
> drawn in the scene instead. So is one past the window's split memory cap:
> what splitting adds over the scene (slice textures and a scratch target,
> not the video frame, which the scene holds too) may be four times the
> window's own texture bytes (33 MB at 1080p, 133 MB at 4K). The surfaces
> kept split from earlier frames are counted first, then this frame's in
> paint order.
>
> So on software a frame goes through **paint** instead, on the same inline
> path a `RenderSurface` component has always used: the `data-viewport` node
> draws the frame `object-fit: contain` inside its box, at its own z-order.
> Overlays occlude it by ordinary paint order, with no occlusion tracking
> anywhere, and a new frame's damage is the viewport's box — not a full repaint.
> A paint with no new frame (a hover elsewhere over a paused game) does not
> damage the viewport; it is repainted only where something else's damage
> reaches it — a box moving across it, an overlay above it closing — and then
> from the frame it already holds.
>
> It is not slower than the blit was. `submit_frame` checks, on the thread that
> submits, whether every pixel is opaque; an opaque frame is never
> premultiplied, and one that lands on whole pixels — at its natural size, or
> scaled to a box whose edges are whole pixels — is copied into the surface row
> by row, byte-identical to the sampled draw. Measured in release on one host
> (`game_viewport_inline_bench`), per frame on the UI thread, inline vs the old
> blit: a 1920×1080 frame in a 1920×1080 viewport 1.5 vs 4.8 ms, the same frame
> in a 960×540 viewport 2.3 vs 2.3 ms, a 320×180 frame in 640×360 0.7 vs 0.8 ms.
> A frame with any translucent pixel is premultiplied and sampled per draw, as
> any image is.
>
> What still tells video and `GameViewport` apart is the **hole**:
>
> - **Video** punches none: it is no compositor frame, so its name is absent from
>   the active-viewport set and #186's filter reads "absent ⇒ do not punch". The
>   node fills opaque black under the frame, and the `contain` fit plus that fill
>   *are* #354's letterbox bars on this backend.
> - **`GameViewport`** keeps its hole while it has a frame: it is the base layer
>   (above), so its box is cleared of everything painted beneath it and no black
>   is drawn, and where the frame does not reach — a letterbox, or pixels the
>   game left transparent — is the hole: see-through on a transparent window,
>   black on an opaque one.
>
> The two are told apart by an explicit flag set at video's registration site,
> **not** by the viewport's name — they share `create_render_surface_with_name`,
> so a naming rule would treat the game viewport as video. A surface carrying a
> GPU texture source never takes the inline path: it has no CPU pixels to paint,
> and is the GPU compositor's.

[#186]: https://github.com/joeleaver/rinch/issues/186
[#354]: https://github.com/joeleaver/rinch/issues/354
[#358]: https://github.com/joeleaver/rinch/issues/358
[#361]: https://github.com/joeleaver/rinch/issues/361

> **Overlays: which ancestor sizes them.** A `position: absolute` overlay is
> sized and placed against its **containing block**, as in a browser and under
> `rinch-web`: the padding box of its nearest positioned (or transformed)
> ancestor, however many unpositioned elements sit between them ([#386]), or
> the window when it has none ([#204]). So `position: absolute; inset: 0`
> inside `position: relative` chrome fills the chrome even when the element
> directly enclosing it has auto height, and dropped into unpositioned
> containers it fills the window.
>
> Two things to know. An overlay meant to cover one panel needs that panel to
> be `position: relative`, or it covers the next positioned ancestor up. And a
> `position: relative` **inline** element (a `<span>`) is a containing block
> too ([#631]): an overlay inside one resolves against the span's text, not
> the block that holds the line. On one line that is the text's box. For a
> span that **wraps**, the block runs from the first line's start of the text
> to the last line's end of it, so `inset: 0` is usually **zero wide** there
> (the last line ends left of where the first began), as in a browser. Make
> the wrapper `display: inline-block` (or a block) when the overlay should
> cover a box.

[#204]: https://github.com/joeleaver/rinch/issues/204
[#386]: https://github.com/joeleaver/rinch/issues/386
[#631]: https://github.com/joeleaver/rinch/issues/631

### Resize and Scale Factor

```rust
ctx.resize(new_width, new_height);
overlay.resize(&device, new_width, new_height);
ctx.set_scale_factor(window.scale_factor());
```

`set_scale_factor` also feeds Stylo's `device_pixel_ratio` (issue #211): CSS
`resolution` media queries (`@media (min-resolution: 2dppx)`), `image-set()`
candidate selection, and border-width device-pixel snapping all follow the
value you pass. A changed scale restyles the document on the next `update()`,
which also re-lays it out at the new logical size. The initial value comes
from `RinchContextConfig::scale_factor` and is live from the first layout.

Hit testing is transform-aware, so the usual `position: absolute; left: 50%;
top: 50%; transform: translate(-50%, -50%)` centering idiom is fully clickable —
a transformed subtree is hit where it is *painted*.

> **Caveat at HiDPI on the embed path.** The embed path resolves layout at logical
> size, so `set_scale_factor` genuinely matters here — and paint currently applies
> a CSS `translate` without multiplying it by that scale ([#202]). At any scale
> other than `1.0`, a **translated** element therefore paints slightly off from
> where it hit-tests. Only `translate` is affected (`rotate`/`scale`/`skew` are
> unit-invariant), and only on the embed path. Centering with flexbox instead of a
> `translate` sidesteps it entirely until that fix lands.

[#202]: https://github.com/joeleaver/rinch/issues/202

### Images in a context

A context loads images as a desktop window does, on every target, for `<img
src>` and `background-image: url(…)` alike:

- **`data:` URLs** (base64 or percent-encoded) are decoded in place, by the layout that meets them,
  and are never offered to a loader.
- **The app's own schemes** (`register_image_scheme`, `App::image_scheme`) are
  answered by the app's loader. This is how a game hands rinch the pictures it
  keeps in memory: register a scheme over its asset store and name
  `myassets:hero.png`.
- **Files** and every other source go to the document's default loader, which
  reads files: on the desktop, and in a WASI guest from the directories its
  host preopened. In the browser it has no files to read.

On **wasm32** (the browser, or a `wasm32-wasip1` guest) there are no load
threads, so the loader is called **on the UI thread**, by the `update()` (or
`RinchContext::new`) of the frame that first names the source, and its bytes
are decoded there too (#2100). It is called with no document borrowed, never
inside a DOM write or a layout, so it may write signals. A loader that answers
from memory shows its picture in that same frame. What that costs and rules
out:

- **It must not block.** There is no `http(s)` loader on wasm32 (the default
  loader only reads files), so a URL fails. To show a remote
  picture, fetch it yourself (asynchronously), answer `ImageLoadResult::Failed`
  until the bytes are in your store, then call `rinch::image::reload_image(src)`:
  the next `update()` loads it again, lays it out and asks for a redraw.
- **The decode is the frame's.** A large PNG or JPEG is decoded inside the
  `update()` that asks for it, once per source; there is no background decode on
  wasm32. An SVG file is parsed there too, and rasterised during the paint of
  each new size it is drawn at (#2111), as on the desktop. Decode a very large picture ahead of time, off the frame, if a hitch
  matters.

On the desktop the loader runs on a background thread, and an image arrives on
a later `update()`. Either way a landed image dirties the boxes that show it,
so `update()` returns `AppAction::RequestRedraw` for it.

### Showing the host's own GPU textures

A game often draws a picture into a texture every frame — a minimap, a
security-camera monitor, a portrait from a second camera — and wants an element
of its in-game UI to show it. Register the texture with the context under a
name, and put a `HostTexture` (or any element with `data-host-texture="<name>"`)
where it should show:

```rust
use rinch::embed::{HostTexture, HostTextureOptions, TextureRefresh};

#[component]
fn hud() -> NodeHandle {
    rsx! {
        div { class: "minimap-card",
            HostTexture { name: "minimap", style: "width: 200px; height: 200px; border-radius: 8px;" }
        }
    }
}

// Once, and again whenever the texture behind the name changes:
ctx.register_texture("minimap", &minimap_texture)?;

// Each frame: draw into the texture on the shared device, then
let ui = overlay.render(&device, &queue, &mut ctx);
```

The texture stays on the GPU: each render copies it into Vello's image atlas,
and the element draws it as its content. Nothing is read back to the CPU, and
the tree is not rebuilt.

- **Layout.** The element is a `div`: it has no size of its own, so give it one
  with CSS. The texture fills its content box, fitted by `object-fit` (`fill`,
  stretched, by default, as for a `<canvas>` or `<video>`; `contain`, `cover`,
  `none` and `scale-down` work too), inside its border, rounded by its
  `border-radius`, clipped and transformed as the element is, under its
  children (`HostTexture { name: "cam", div { class: "badge", "LIVE" } }`
  draws the badge over the picture, as a canvas or video with overlays would). Its background shows where the texture does not reach, and while
  nothing is registered under the name.
- **Every frame.** Draw into the texture before `render`, and that render shows
  it: a texture is copied again at every render by default. A picture that
  changes now and then can say `HostTextureOptions::new().refresh(TextureRefresh::OnChange)`
  and call `ctx.texture_changed(name)` after it draws, which saves the copy on
  the other frames.
- **Double buffering.** `register_texture` under a name that has one replaces
  it. Swapping between two textures of the same size each frame is cheap: the
  scene does not change, the renderer copies from the other texture. A texture
  of a new size (or another alpha mode) repaints the UI once.
- **Formats.** `Rgba8Unorm` with `COPY_SRC` is copied as it is.
  `Rgba8UnormSrgb`, `Bgra8Unorm`, `Bgra8UnormSrgb` and `Rgba8Unorm` without
  `COPY_SRC` need `TEXTURE_BINDING`: the renderer converts them, texel for
  texel, with one render pass per copy into a texture of its own (4 bytes a
  texel). The bytes are drawn as sRGB-encoded colour, like every image's;
  an `…Srgb` texture's are decoded and encoded again, so they come through
  unchanged. Anything else (a float HDR target, say) is refused with
  `HostTextureError::UnsupportedFormat`: tone-map it into one of these.
- **Alpha.** Premultiplied by default (what blending usually leaves in a render
  target, and a WebGL canvas's default); `HostTextureOptions::new().alpha(TextureAlpha::Straight)`
  for straight colour.
- **Lifetime.** The context holds a handle to the texture until
  `unregister_texture(name)` or a new registration under the name, and the
  renderer one until its next `render`. Unregister a texture before you
  `destroy()` it.
- **Which renderer.** `RinchOverlayRenderer::render` draws host textures. A host
  that renders the scene with its own Vello calls
  `ctx.scene_with_textures(&device, &queue, &mut vello, &mut images)` instead of
  `ctx.scene()`, keeping one `HostTextureImages` beside that Vello renderer;
  plain `scene()` draws none. One renderer (an overlay renderer or a Vello
  with its `HostTextureImages`) may draw several contexts in turn: it keeps
  each context's textures registered, and drops a context's once that context
  is dropped. Two renderers taking turns on one context also work, but the
  scene is painted again at each change, since each renderer's images are its
  own.
- **Event-driven hosts.** The context cannot see the texture change. A host that
  renders only when `needs_update()` says so renders after it draws into a
  texture.

On a desktop window, the same picture comes from a `RenderSurface` with a GPU
render callback ([Drawing with the GPU](#drawing-with-the-gpu-set_gpu_render_callback)),
which draws into a texture rinch allocates.

### Platform Events

Translate your engine's events to `rinch_platform::PlatformEvent`:

```rust
use rinch_platform::{PlatformEvent, MouseButton, KeyCode, KeyRepeat, Modifiers};

PlatformEvent::MouseMove { x: 100.0, y: 200.0 }
PlatformEvent::MouseDown { x: 100.0, y: 200.0, button: MouseButton::Left }
PlatformEvent::MouseUp { x: 100.0, y: 200.0, button: MouseButton::Left }
PlatformEvent::MouseWheel { x: 100.0, y: 200.0, delta_x: 0.0, delta_y: -30.0 }
// A mouse wheel's notches, in lines (40 logical px each): its default scroll
// glides, as Chrome's does (#2287). `MouseWheel` above is pixels, and direct.
// While it glides `needs_update()` is true: keep calling `update` each frame.
PlatformEvent::MouseWheelLines { x: 100.0, y: 200.0, lines_x: 0.0, lines_y: -1.0 }
// The mouse left the UI's surface: `:hover` clears, `onmouseleave` fires,
// the `title` tooltip goes (#2672).
PlatformEvent::MouseLeft
PlatformEvent::KeyDown {
    key: KeyCode::KeyA,
    // The layout-produced `KeyboardEvent.key` value, case-accurate ("A" under
    // Shift). `None` = unknown; the app then falls back to the physical `key`.
    logical_key: Some("a".into()),
    text: Some("a".into()),
    modifiers: Modifiers::default(),
    // Is this a fresh physical press, or the OS repeating a key still held
    // (issue #463)? Say `KeyRepeat::Repeat` for a re-sent held key, and
    // `KeyRepeat::Unknown` if your engine cannot tell — the runtime then
    // infers it from the press/release pair, as it always did. Answering
    // where you can is what keeps a swallowed release from stranding the
    // Enter/Space activation of a focused node.
    repeat: KeyRepeat::Fresh,
}
PlatformEvent::KeyUp {
    key: KeyCode::KeyA,
    // Spell it like the press, or a consumer pairing press with release by
    // key string ("is A still held") never matches.
    logical_key: Some("a".into()),
    modifiers: Modifiers::default(),
}
// `KeyCode` holds the keys rinch acts on; any other is `KeyCode::Other`. Give
// every press and release its physical key's name too, spelled as
// `KeyboardEvent.code`, and handlers hear it as `code`. Without it they hear
// the `KeyCode`'s own name, and `""` for `Other`.
PlatformEvent::KeyUp {
    key: KeyCode::Other,
    logical_key: Some(",".into()),
    modifiers: Modifiers::default(),
}
.with_code("Comma")
PlatformEvent::Resized { width: 1920, height: 1080 }
```

From winit, the name is its physical `KeyCode`'s: rinch's fork displays it as
the W3C name (`code.to_string()`). Upstream winit 0.30's `format!("{code:?}")`
is the same name except `SuperLeft` and `SuperRight`, which are `MetaLeft` and
`MetaRight`.

> **Pointer coordinates are logical (CSS) pixels, not physical ones** (issue
> #299). `MouseMove`/`MouseDown`/`MouseUp`/`MouseWheel`, `MouseWheel`'s
> `delta_x`/`delta_y`, and the `File*` positions are all in the space the
> document is laid out in and `hit_test` probes. A windowing system that reports
> physical pixels — winit does — must divide first, and
> `rinch_platform::to_logical_point(point, scale)` is the shared conversion:
>
> ```rust
> let (lx, ly) = rinch_platform::to_logical_point((position.x, position.y), window.scale_factor());
> events.push(PlatformEvent::MouseMove { x: lx as f32, y: ly as f32 });
> ```
>
> Forwarding the physical position instead displaces every click, hover, drag
> and scroll by the scale factor times its distance from the window origin — it
> is invisible at scale 1.0 and wrong everywhere else. Note this is the opposite
> of `resize(w, h)` and `RinchContextConfig`'s `width`/`height`, which stay
> **physical**; `scale_factor` is how rinch reconciles the two. `wants_mouse(x,
> y)` takes the same logical pair, so ask it with exactly what you put on the
> event. `examples/game-embed` does this.

### API Reference: Embed

**RinchContext:**

| Method | Description |
|--------|-------------|
| `new(config, component)` | Create and mount a rinch UI |
| `update(&events) -> Vec<AppAction>` | Process events, update layout, return actions. The same from a loop, a timer, a task or a handler: see [Event handlers run as batches](./reactivity.md#event-handlers-run-as-batches) |
| `scene() -> &Scene` | Get the Vello scene (lazy rebuild). Draws no host texture |
| `scene_with_textures(device, queue, &mut vello, &mut images) -> &Scene` | `scene()` with the host textures drawn, for a host rendering with its own Vello (one `HostTextureImages` per Vello renderer) — see [Showing the host's own GPU textures](#showing-the-hosts-own-gpu-textures) |
| `register_texture(name, &texture)` / `register_texture_with(name, &texture, options)` | Show a host-owned texture in every `data-host-texture="<name>"` element (`HostTexture` component); again under the name replaces it. `Err(HostTextureError)` for an unsupported format or usage |
| `unregister_texture(name) -> bool` | Stop showing it |
| `texture_changed(name) -> bool` | Copy a `TextureRefresh::OnChange` texture at the next render |
| `resize(w, h)` | Notify of window resize (physical pixels) |
| `set_scale_factor(scale)` | Update DPI scale factor |
| `set_theme(&props)` | Replace this context's theme (restyles on the next `update()`) |
| `viewport_rect(name) -> Option<LayoutRect>` | Query a GameViewport's computed rect |
| `wants_mouse(x, y) -> bool` | True if point hits UI (not viewport hole) |
| `wants_keyboard() -> bool` | True for a text input, the editor, an open `<select>` popup, a generic node that registered `on_key`, or a *keyboard-focused* (Tab/`NodeHandle::focus()`) generic node — **not** a plain button/link a mouse click merely focused (issue #548; the click-vs-Tab split follows `:focus-visible`) |
| `ime_state() -> ImeState` | Whether the focused target wants the platform IME, and its caret area (logical px) — see [Input methods](#input-methods-ime) |
| `take_ime_change() -> Option<ImeChange>` | The `Enable` / `Update` / `Disable` that takes the host's IME from what it last reported to `ime_state()` |
| `take_window_requests() -> Vec<WindowRequest>` | What the context's code asked of its window since the last call (title, show/hide, size, exit, …), oldest first, for the host to honour — see [Window requests](#window-requests). `windowing` feature |
| `set_waker(impl Fn() + Send + Sync)` | Called, from any thread, when something arrives for the context's thread, for a host that sleeps between frames — see [Contexts on several threads](#rinchcontext) |
| `needs_update() -> bool` | True if UI needs repaint (including work queued for the thread, a due `next_wake`, a new `RenderSurface` frame, or a wheel glide still running, #2287) |
| `next_wake() -> Option<Instant>` | When to call `update()` again with no input (the caret blink), or `None` |
| `register_font(data)` | Register font data for text rendering after the mount: `&'static [u8]` or owned bytes (`Vec<u8>`, `Arc<[u8]>`, `Blob<u8>`; see [Fonts](#fonts)) |
| `register_app_font(AppFont)` | Register a face **and the generics it claims** (`AppFont::sans_serif`, `.with_generics(..)`), ahead of the platform's mapping |
| `app() / app_mut()` | Access the underlying RinchApp |

**RinchOverlayRenderer:**

| Method | Description |
|--------|-------------|
| `new(device, w, h, format)` | Create from game's wgpu device |
| `render(device, queue, &mut ctx) -> TextureView` | Render the context's UI to a texture, transparent inside each `GameViewport` (straight alpha), with its host textures drawn. Call it in place of `ctx.scene()`. Before #1866 it took `ctx.scene()`. A new renderer on an existing context (after a device loss) draws the whole UI on its first call (#1976) |
| `check_frames(device) -> OverlayCheck` | Whether another `render` is owed (a frame that did not fit, slices that failed), and when to ask again. Never waits |
| `set_texture_read_only(bool)` | Promise that only the overlay writes `texture()`: each `render` then writes only the pixels that changed (#3933). Off by default |
| `repaint_all()` | Draw the next `render` whole. Only for a host that made that promise and wrote into the texture |
| `resize(device, w, h)` | Resize render target |
| `texture()` | Get the underlying wgpu Texture |

**RinchContextConfig:**

| Field | Type | Description |
|-------|------|-------------|
| `width` | `u32` | Initial viewport width (physical pixels) |
| `height` | `u32` | Initial viewport height (physical pixels) |
| `scale_factor` | `f64` | Display scale factor |
| `theme` | `Option<ThemeProviderProps>` | Theme configuration |
| `fonts` | `Vec<FontData>` | Font files registered before the mount, so the first layout has glyphs (mandatory on wasm). `BYTES.into()` for `&'static [u8]`, or owned bytes; see [Fonts](#fonts) |

### Fonts

The faces in `RinchContextConfig::fonts` and those given to `register_font`
are font data that declares nothing. Each is reachable by its own family name
(`font-family: "Liberation Sans"`), joins the last-resort fallback chain for
every script, and fills the generic slots of its own class — `sans-serif` and
`system-ui` for a sans-serif face, `serif` for a serif one, `monospace` for a
fixed-pitch one, none for a script, symbol, icon or color-emoji face — **only
where the plain slot is empty**. On wasm, where there are no platform fonts, the first sans-serif face
you register is what `font-family: sans-serif` means, whatever else you
register before or after it. On a desktop, where the platform fills every
slot, registering data changes no generic slot (`ui-monospace` and the other
`ui-*` slots included): `sans-serif` stays the platform's face. An embed that
used its registered face as `sans-serif` before this change keeps it by
claiming it or by naming its family (see [Fonts](./fonts.md#migrating-from-before-2102)). A face you want to *be* a generic there is claimed explicitly with
`register_app_font(AppFont::sans_serif(BYTES))` (or
`AppFont::from_data(bytes).with_generics(AppFont::SANS_SERIF)`); a claim goes
ahead of the platform's face. Before issue #2102 every registered face was
put at the head of `sans-serif`, so the one registered **last** — a game's
script face as easily as the UI face — drew every `sans-serif` element.

The bytes can be owned: `Vec<u8>`, `Box<[u8]>`, `Arc<[u8]>` or a parley
`Blob<u8>` (`FontData`, each with `.into()`), as well as `&'static [u8]`. An
owned face lives as long as the context that registered it and is released
when the context is dropped, so fonts a game loads at run time need not be
leaked (issue #2101). A face cannot be unregistered from a live context; a
game whose fonts change for good builds a new context and drops the old one.
See [Fonts](./fonts.md) for how a face is matched.

**Theming is per-context.** Each `RinchContext` owns the theme CSS generated
from its `config.theme` (or the default theme when `None`) — creating a second
context, or a shell app changing the thread-global theme, never restyles an
existing context (issue #138). To change an embedded context's theme at
runtime, call `ctx.set_theme(&props)`; the document restyles on its next
`update()`.

> **Caveat:** an embedded `ThemeProvider` component with a reactive
> `dark_mode_fn`/`primary_color_fn` writes the *thread-global* theme slot,
> which embed contexts deliberately ignore — `RinchContext::set_theme` is the
> supported path for runtime theme changes in the embed API.

**LayoutRect:**

| Field | Type | Description |
|-------|------|-------------|
| `x` | `f32` | Absolute X position (logical pixels) |
| `y` | `f32` | Absolute Y position (logical pixels) |
| `width` | `f32` | Width (logical pixels) |
| `height` | `f32` | Height (logical pixels) |

## Which Pattern to Use?

| Scenario | Use |
|----------|-----|
| Adding UI overlay to an existing game engine | **Embed API** — game keeps its window/GPU ownership |
| Building a tool with embedded viewports (e.g., level editor, paint app) | **RenderSurface** — rinch handles the window, you embed content |
| Terminal emulator, video player, or custom canvas inside a rinch app | **RenderSurface** — component-level integration |
| WASM game with HTML-based UI | Neither — use the browser-native DOM backend |

## Examples

- `examples/game-embed/` — Spinning cube with rinch HUD overlay (embed API)
- `examples/gpu-surface/` — A RenderSurface drawn with wgpu through `set_gpu_render_callback`, as an element in the page, and two `GameViewport`s fed by threads (`--presenter-thread`)
- `examples/render-surface-demo/` — Painting app with canvas and navigator (RenderSurface)
- `examples/surface-worker/` — One app for the desktop and a browser, whose surface draws on its own thread (`surface-worker`)
- `examples/webgpu-surface-web/` — **(web)** the `gpu-surface` triangle in a rinch DOM UI, drawn with `set_gpu_render_callback` on the page's WebGPU device (`web-gpu`)
