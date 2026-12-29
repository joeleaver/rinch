# Windows

Rinch supports multi-window applications with window configuration at the runtime level. Windows are created using `WindowProps` when launching the application.

## Basic Window

```rust
use rinch::prelude::*;

#[component]
fn app() -> NodeHandle {
    rsx! {
        div {
            h1 { "Window Content" }
        }
    }
}

fn main() {
    // Window title, size, and root component
    App::new(app).title("My Application").size(800, 600).run();
}
```

## Window Properties

Configure windows using `WindowProps`:

```rust
use rinch::prelude::*;
use rinch_core::element::WindowProps;

#[component]
fn app() -> NodeHandle {
    rsx! {
        div { "Content" }
    }
}

fn main() {
    let props = WindowProps {
        title: "My Application".into(),
        width: 800,
        height: 600,
        x: Some(100),           // Initial x position
        y: Some(100),           // Initial y position
        borderless: false,      // Show window decorations
        resizable: true,        // Allow resizing
        transparent: false,     // No transparency
        always_on_top: false,   // Normal z-order
        maximized: false,       // Open un-maximized
        visible: true,          // Show on creation
        resize_inset: None,     // No custom resize handles
        ..Default::default()
    };

    App::new(app).window_props(props).run();
}
```

| Property | Type | Default | Description |
|----------|------|---------|-------------|
| `title` | `String` | "Rinch Window" | Window title bar text |
| `width` | `u32` | 800 | Initial window width in pixels |
| `height` | `u32` | 600 | Initial window height in pixels |
| `x` | `Option<i32>` | `None` | Initial outer x, logical pixels (system-placed if `None`, or if the window would be out of reach there: see [Reachable positions](#reachable-positions)) |
| `y` | `Option<i32>` | `None` | Initial outer y, as `x` |
| `monitor` | `Option<String>` | `None` | The monitor `x`/`y` is on, by the platform's name for it (from `current_window_restore`); settles a position on a desktop whose monitors have different scales |
| `borderless` | `bool` | `false` | Remove native window decorations |
| `resizable` | `bool` | `true` | Allow window resizing |
| `min_size` | `Option<(f32, f32)>` | `None` | Smallest inner size, in CSS pixels (follows the zoom); see [Minimum and maximum size](#minimum-and-maximum-size) |
| `max_size` | `Option<(f32, f32)>` | `None` | Largest inner size, in CSS pixels, as `min_size` |
| `transparent` | `bool` | `false` | Enable window transparency |
| `always_on_top` | `bool` | `false` | Keep window above others |
| `maximized` | `bool` | `false` | Open the first appearance maximized, `width` x `height` at `x`/`y` being what an un-maximize returns to (see [Bringing the window back as it was](#bringing-the-window-back-as-it-was)) |
| `visible` | `bool` | `true` | Whether the window is on screen at startup; `false` starts a tray-only app (see below) |
| `resize_inset` | `Option<f32>` | `None` | Resize handle inset for borderless windows |
| `non_activating` | `bool` | `false` | Never take keyboard focus or activation, even when clicked (see [Overlay Windows](#overlay-windows)) |
| `click_through` | `bool` | `false` | Let pointer events pass through to the window underneath |
| `input_region` | `InputRegion` | `All` | Where the window takes pointer input: everywhere, nowhere, where it paints, or over marked elements ([Input regions](#input-regions)) |
| `skip_taskbar` | `bool` | `false` | No taskbar entry (and on Windows, none in Alt+Tab) |
| `level` | `WindowLevel` | `Normal` | How high the window sits: `Normal`, `Floating`, `StatusBar`, `ScreenSaver` (see [Level and workspaces](#level-and-workspaces)) |
| `visible_on_all_workspaces` | `bool` | `false` | Show the window on every workspace / Space, fullscreen ones included |
| `idle_trim` | `IdleTrim` | `After(2 s)` | When a software-rendered window gives back its presentation buffers after it stops drawing; `IdleTrim::Never` keeps them (see [Memory of an idle window](#memory-of-an-idle-window)) |
| `wayland_layer_shell` | `Option<bool>` | `None` | Make a Wayland window a layer-shell overlay (`None`: when `non_activating`; see [Wayland layer-shell overlays](#wayland-layer-shell-overlays)) |
| `wayland_layer` | `Option<LayerSurface>` | `None` | The whole `wlr-layer-shell` role on Wayland: a panel, dock, wallpaper or kiosk surface; wins over `wayland_layer_shell` and `non_activating` (see [Wayland layer surfaces](#wayland-layer-surfaces-panels-docks-wallpapers)) |

### Starting with no window (tray-only apps)

`visible: false` starts the app with no window on screen (issue #1520): the
tray is the whole UI until something calls `show_current_window()`, for
example a "Settings…" tray item. The root component is mounted at startup all
the same, at the window's size, so its effects, timers and stores run while
nothing is shown. Showing the window creates the OS window over that same
document, without mounting it again. `hide_current_window()` hides it again,
and so does an `on_close_requested` that calls `hide_current_window()` and
returns `false` (returning `false` alone only cancels the exit). Desktop only; no frame
is presented before the window is first shown (on X11 the window is created
unmapped and destroyed again, measured with `xev`). No renderer exists before
the first show either, so `gpu_handle()` is `None` while the root mounts. It
stays `None` after a [preparation](#preparing-a-hidden-window-for-its-first-show)
too, until the window has presented: the prepared renderer's device is
published only once it has been shown to present to the window.

```rust
let props = WindowProps {
    title: "Settings".into(),
    visible: false,
    on_close_requested: Some(Arc::new(|| {
        hide_current_window();
        false
    })),
    ..Default::default()
};
App::new(app).window_props(props).run();
```

`examples/tray-only` is a complete one. Before #1520, `visible` was accepted and
ignored: the window was always shown.

On macOS a hidden window still leaves the app's icon in the Dock, because the
Dock icon belongs to the app, not the window. A tray-only app pairs
`visible: false` with the accessory activation policy (issue #1528), which
removes the Dock icon and the app's menu bar while its window can still be
shown and typed into:

```rust
App::new(app)
    .window_props(props)
    .activation_policy(ActivationPolicy::Accessory)
    .run();
```

`visible: false` does not imply it: an app that only starts hidden and is
otherwise an ordinary app keeps its Dock icon. Without `activation_policy` the
policy is winit's default, unchanged: `Regular` for a bare executable, and the
bundle's `Info.plist` (`LSUIElement`) for a `.app`; setting one overrides the
`Info.plist`. `ActivationPolicy::Prohibited` forbids windows altogether. On
Windows and Linux the call does nothing — an app has a taskbar entry there only
while a window is shown.

### Memory of an idle window

On the software renderer a window presents through two buffers of shared
memory, each the size of its surface: 31.6 MiB apiece at 3840 x 2160. Once a
window has drawn nothing for two seconds, it gives both back, and the
compositor keeps showing the last frame. A wallpaper or a dashboard that has
settled holds none of them itself. A compositor may keep the last frame's
buffer mapped until the window's next commit (KWin and wlroots' pixman
renderer do), so there only the spare's memory is freed system-wide; under
wlroots' GLES renderer both are. The window's next frame allocates them again, at about
10 ms more for that frame and the one after it at 4K. `idle_trim` sets the
period per window, or turns it off for an app that draws in bursts and would
rather keep them:

```rust
use rinch::prelude::*;
use std::time::Duration;

let props = WindowProps {
    // An app that redraws every few seconds: keep the buffers.
    idle_trim: IdleTrim::Never,
    // Or give them back sooner: IdleTrim::After(Duration::from_millis(500)).
    ..Default::default()
};
```

A software window made much smaller gives back memory too, on every desktop
platform: once it presents at a quarter of the largest area its buffers have
held, or less, it replaces them with buffers of its new size. A window
resized to 4K and back no longer keeps 4K buffers for the rest of its life.

The idle trim applies to the software renderer on Wayland (issue #2843). A hidden window
holds no presentation buffers on any platform: they go with its OS window.
The GPU renderer keeps its swapchain for as long as the window is shown, and
this setting does not change that.

## Frameless Windows (Custom Chrome)

Create frameless windows for custom title bars and window chrome using `borderless: true`:

```rust
use rinch::prelude::*;
use rinch_core::element::WindowProps;

#[component]
fn app() -> NodeHandle {
    rsx! {
        div { class: "custom-titlebar",
            "My Custom Title Bar"
        }
        div { class: "content",
            "Window content"
        }
    }
}

fn main() {
    let props = WindowProps {
        title: "Frameless".into(),
        width: 800,
        height: 600,
        borderless: true,
        ..Default::default()
    };

    App::new(app).window_props(props).run();
}
```

### Custom Title Bar with Window Controls

```rust
use rinch::prelude::*;
use rinch_core::element::WindowProps;

#[component]
fn app() -> NodeHandle {
    rsx! {
        style {
            "
            * { margin: 0; padding: 0; box-sizing: border-box; }
            body {
                font-family: system-ui;
                background: #1e1e1e;
                color: white;
            }
            .titlebar {
                height: 32px;
                background: #2d2d2d;
                display: flex;
                align-items: center;
                justify-content: space-between;
                padding: 0 8px;
                -webkit-app-region: drag;
            }
            .titlebar-buttons {
                display: flex;
                gap: 8px;
                -webkit-app-region: no-drag;
            }
            .titlebar-button {
                width: 12px;
                height: 12px;
                border-radius: 50%;
                border: none;
                cursor: pointer;
            }
            .close { background: #ff5f57; }
            .minimize { background: #febc2e; }
            .maximize { background: #28c840; }
            .content {
                padding: 16px;
                height: calc(100vh - 32px);
                overflow: auto;
            }
            "
        }
        div { class: "titlebar",
            span { "My App" }
            div { class: "titlebar-buttons",
                button {
                    class: "titlebar-button minimize",
                    onclick: || minimize_current_window()
                }
                button {
                    class: "titlebar-button maximize",
                    onclick: || toggle_maximize_current_window()
                }
                button {
                    class: "titlebar-button close",
                    onclick: || close_current_window()
                }
            }
        }
        div { class: "content",
            h1 { "Welcome" }
            p { "This window has a custom title bar." }
        }
    }
}
```

### Window Control Functions

For custom window chrome, use the window control functions from the prelude:

```rust
use rinch::prelude::*;

// In event handlers:
button { onclick: || minimize_current_window(), "−" }
button { onclick: || toggle_maximize_current_window(), "□" }
button { onclick: || close_current_window(), "×" }
```

These functions work from onclick handlers and affect the window containing the element.
`set_click_through_current_window(bool)` and
`set_input_region_current_window(region)` belong to the same family; see
[Overlay Windows](#overlay-windows) and [Input regions](#input-regions).

### Minimum and maximum size

A window can refuse to be resized smaller (or larger) than its layout can draw
(issue #3296). Give the limits when the app starts, on the builder or in
`WindowProps`:

```rust
App::new(app)
    .title("Monitor")
    .size(1280, 1100)
    .min_size(1180.0, 1060.0)   // the smallest layout that makes sense
    .max_size(2400.0, 1600.0)
    .run();

// or, for a window opened with `open_window` / `Window { }`:
WindowProps { min_size: Some((400.0, 300.0)), ..Default::default() }
```

and change them while the window is open, when the smallest sensible size
depends on what it shows:

```rust
rinch::windows::set_current_window_min_size(Some((900.0, 700.0)));
rinch::windows::set_current_window_max_size(None); // no maximum
// or through a window's handle:
handle.set_min_size(Some((400.0, 300.0)));
```

- **The units are CSS pixels**, the ones the layout is written in, so the
  limits follow the [zoom](#zoom) and the display's scale. At zoom 0.9, a
  1180 x 1060 minimum keeps the window at least 1062 x 954 of the display's
  logical pixels, and it changes when the zoom does. The window's size itself
  (`width`/`height`, `set_current_window_size`) stays in the display's logical
  pixels, as before.
- **Where they hold:** the window manager keeps them for its own frame and
  resizing, and rinch keeps them for everything it sizes itself: a
  [borderless window's resize edges](#custom-resize-handles), including a
  Wayland layer surface's, `set_current_window_size`, a window shown again
  after a hide (it comes back inside limits that changed while it was hidden),
  and a window opened smaller than its minimum. A limit set while the window is
  open resizes a window that is outside it, unless it is maximized or
  fullscreen.
- Where a minimum and a maximum disagree on an axis, the minimum wins, as
  CSS's `min-width` wins over `max-width`. A value that is not finite, or is
  negative, is ignored with a warning.
- **On Wayland** the limits are hints to the compositor
  (`xdg_toplevel.set_min_size`), as every window size there is.
- A window [sized by its content](#a-window-sized-by-its-content) ignores
  them: its `ContentSizing` has its own maximum.
- **On the web** the browser owns the window, so the builder's `min_size` /
  `max_size` do nothing there (the page's own CSS, `min-width` on its root,
  is the tool). On Android they do nothing either.

To start at a zoom that fits the screen, read the monitor's size from
[Outputs](#outputs-monitors). That is the whole output: rinch does not report
its work area (the part panels and docks leave free) yet.

### Hiding, showing, and where the window comes back

`hide_current_window()` takes the window off screen and
`show_current_window()` puts it back. The window comes back **where it was
and at the size it had** when it was hidden, including a position and size the
user gave it by dragging (issue #1546). On Wayland only the size comes back:
the compositor places windows, and a client cannot learn or choose its
position — except a [layer-shell overlay](#wayland-layer-shell-overlays),
which is placed by rinch and comes back where it was. A maximized window comes back maximized, and un-maximizing it
returns it to the last place and size it had before it was maximized. A
minimized window's position is never recorded (Windows reports it as
(-32000, -32000)), and a position [out of reach](#reachable-positions) when the
window is shown (on a monitor unplugged while it was hidden) is dropped, so
the system places the window.

The shell does this by recording the window's outer (frame) position and inner
size at the hide and creating the new window with them, rather than by keeping
an invisible window: Wayland has no invisible toplevel, and on macOS winit's
`set_visible(true)` makes the window key, which would activate a
[non-activating](#overlay-windows) panel. A non-activating window is still
shown without taking focus, and click-through and skip-taskbar are kept.

The first time a window is shown after a [hidden start](#starting-with-no-window-tray-only-apps),
it appears at `WindowProps::x`/`y`, as a window created visible does.

### Bringing a running window to the front

`show_current_window()` does nothing to a window that is already shown. An app
asked from outside to show something — a second launch handing the running
copy a link it was started with — calls `focus_current_window()` instead
(`WindowHandle::focus()` for any of its windows): a hidden window is shown, a
minimized one restored, and the window asks for the keyboard. A
[non-activating](#overlay-windows) window is shown or restored but never takes
the keyboard.

The system has the last word. A system that prevents focus stealing may only
mark the window as wanting attention. On Wayland an app cannot raise its own
shown window without an xdg-activation token from the input that asked for it,
so `focus_current_window()` only marks the window as wanting attention (KDE and
GNOME show that in the taskbar or as a notification); a hidden window is shown
as a new window, which KWin and sway focus when it maps, while GNOME's
focus-stealing prevention may hold it back without a token.

#### Raising it on Wayland: pass the launch's token

The launcher that started the second copy (a desktop's menu, a browser opening
a link) gave it a token in `XDG_ACTIVATION_TOKEN`, tied to the click that asked.
Take it first thing in `main`. If a copy is already running, hand the token to
it, and it raises its window with it. If none is, this launch is the first one
and the token is its own: give it to `App::activation_token`, which creates the
first window with it (as GTK and Qt do with theirs), since once taken from the
environment nothing else would use it.

```rust
use rinch::prelude::*;

fn main() {
    // First thing in main: it removes XDG_ACTIVATION_TOKEN from the
    // environment, so programs this one starts do not inherit it.
    // SAFETY: no other thread is running yet.
    let token = unsafe { rinch::windows::take_launch_activation_token() };
    if let Some(running) = my_ipc::connect_to_running_copy() {
        running.send_open(std::env::args().nth(1), token);
        return;
    }
    App::new(app).activation_token(token).run();
}

// In the running copy, when the IPC message arrives (on the UI thread or not):
fn on_open(link: Option<String>, token: Option<String>) {
    match token {
        Some(token) => rinch::windows::activate_current_window_with_token(&token),
        None => rinch::windows::focus_current_window(),
    }
    // ... open the link
}
```

`activate_current_window_with_token(token)` (`WindowHandle::activate_with_token`
for any window) does what `focus_current_window()` does, and on Wayland
activates the window with the token: a shown window is raised and given the
keyboard, and a hidden one is shown with the token in its new window's
attributes (activated before the window first appears, as a first launch's
window is). The compositor decides what
the token is worth: one from a recent click raises the window on KWin, and on
sway with `focus_on_window_activation focus` (sway's default marks the window
urgent); a stale or unknown token is ignored without an error. Off Wayland the
token is not used and the call is `focus_current_window()`. A Wayland
layer-shell window is not activated, and a non-activating window is only
shown or restored, token or not.

**Which window.** The *current* window is the window of the document whose
code is running. Called from anywhere else, such as the IPC thread above, or a
timer or `main` outside any component, `activate_current_window_with_token`
(like `focus_current_window`) acts on the main window. A multi-window app
that wants another window raised, and a
[windowless](#starting-with-no-window-tray-only-apps) app, which has no main
window, call `WindowHandle::activate_with_token(&token)` on the window's
handle instead.

**From a tray or notification click.** You need no token of your own there:
inside a tray callback or a notification's `on_click` (or action), rinch hands
the click's token to `show_current_window()` and `focus_current_window()`, which
then activate the window with it. See
[Platform › Raising the window from a click](platform.md#raising-the-window-from-a-click-wayland).
`input_activation_token()` returns that token while the callback runs.

`take_launch_activation_token()` is `unsafe` because it changes the process's
environment, which is undefined behaviour while another thread reads it: call
it before anything starts a thread. It reads only `XDG_ACTIVATION_TOKEN`
(X11's `DESKTOP_STARTUP_ID` is left alone) and answers `Some` once.

### Preparing a hidden window for its first show

A window's first show pays for everything its first frame needs, because a
hidden window presents nothing and rinch does that work only while painting a
frame it is about to present: on the GPU the device and Vello's renderer and
pipelines (shader compiles, on a cold shader cache), and on both renderers the
style and layout of what changed while it was hidden, the glyphs its text
needs rasterized and its images decoded. A launcher or a menu kept hidden
until summoned is therefore slowest the first time, which is the summon the
user notices most (issue #2633).

`prepare_current_window()` (and `WindowHandle::prepare()` for a window
`open_window` opened) does that work while the window is hidden, at a time the
app chooses — at start-up, or after it has changed the hidden window's content.
Whatever is pending is styled and laid out at the size the window will be shown
at, and a frame is painted there and not presented. The window is not mapped
and nothing reaches the screen. The next show then costs what a show after a
hide does (#2545 keeps the renderer across a hide):

```rust
#[component]
fn launcher() -> NodeHandle {
    // Started with `visible: false`; queued, and run once the root is mounted.
    prepare_current_window();
    rsx! { /* ... */ }
}
```

It is off by default — a browser does not paint what is not shown — because it
costs memory for as long as the window stays hidden: what a shown window holds,
on the GPU its renderer and UI texture (about 16 MiB of device memory measured
for #2577), in software its pixmap and glyph atlas. Content changed after the
call is styled, laid out and painted by the show as usual; call it again to
prepare that too (a call with nothing changed paints nothing).

**The scale.** A hidden window has no display scale of its own before its
first show (a Wayland surface learns its scale only once mapped, and a layer
surface its output), and glyphs rasterized at the wrong scale are rasterized
again by the show. So a preparation paints at the scale the window had when it
was last on screen; before its first show, at the scale of the output it asks
for (`set_current_window_output`, `WindowProps::output`, else
`WindowProps::monitor`), else of the first output [`outputs()`](#outputs-monitors)
lists — the fractional scale on Wayland, `1.5` where the compositor renders at
1.5. An app that knows better passes the scale:
`prepare_current_window_at_scale(1.5)` / `WindowHandle::prepare_at_scale`. A
wrong guess costs only what the preparation would have saved: the show
restyles and rasterizes again at the real scale, and paints the same pixels.

On Wayland every shown window starts at such a guess, prepared or not (#2652):
a compositor may tell a surface its scale only after its first frame (sway
does; KWin tells it before), so rinch
creates the surface at the scale it was prepared at, else of the output it asks
for, else (a first show) of the first output listed or (a later show) the one
it had, and paints the first frame there. On a single scaled output, or for a
layer surface on a named output, the first frame is the only one. A wrong guess
is followed by a frame at the compositor's scale; a guess too high (a window
shown again after its output's scale went down, or a first output scaled more
than the one the window opens on) costs one more frame than starting at 1 did.

**Which window.** `prepare_current_window()` prepares the window the calling
code is in, as `WindowHandle::current()` names it: in the content of a
`Window { … }` or an `open_window` window (its mount included) that window,
elsewhere the main one.

**Knowing it is done.** The preparation runs when the event loop next handles
its event, and paints in that turn. Under `RINCH_PERF` its frame has a line of
its own, `[PERF] prepared N: … prepared_frames=1`; it is not a `[PERF] frame`
line, it is not counted in the `frames` that the `perf_stats` debug command
reports (that reports `prepared_frames` beside it), and nothing is presented,
so a check that a hidden window draws no frames holds. What the GPU driver
does with the commands after rinch submits them is not observable: a hardware
driver compiles the pipelines when they are created, inside the preparation
(measured on RADV: the first show after a preparation on a cold shader cache
costs what a later show does), but Mesa's lavapipe compiles them when it first
runs them, on its own queue thread, after the preparation's turn has ended,
and nothing tells the app when that is done.

Pictures are the other part that can land late. A `data:` image is decoded
inside the preparation's turn, but one whose bytes come from a file or an app
image scheme is loaded and decoded on a worker thread and arrives in a later
turn. A prepared window that is still hidden is therefore prepared again by
itself, at the scale it used, at the end of the turn a picture lands in
(another `[PERF] prepared` line), so the show lays out and decodes nothing the
preparation missed. Only pictures do this: any other change to a hidden
window's content waits for the app to call `prepare_current_window()` again.
A hide ends the preparation, and so does a show.

It does nothing while the window is shown (its frames are its preparation), in
an embedded `RinchContext` (no window of its own), and on Android, where it is
a no-op stub; the web backend has no such function, the browser painting
itself. On the GPU, with no window yet to ask, the adapter is the one wgpu
prefers with no surface named, and it is not made the shared one until it has
presented to the window: where it cannot (a laptop whose high-performance GPU
does not drive the display), the show builds a renderer for the window as it
would have without the preparation.

### Reading and setting the window's geometry

| Function | Description |
|----------|-------------|
| `current_window_position() -> Option<(f64, f64)>` | Outer top-left in logical pixels; `None` before the window exists and on Wayland (a layer-shell overlay answers its position on its output) |
| `current_window_size() -> Option<(f64, f64)>` | Inner (content) size in logical pixels; `None` before the window exists |
| `current_window_restore() -> Option<WindowRestore>` | What to persist to bring the window back as it is: its normal (un-maximized) position and size, and whether it is maximized; `None` before the window exists |
| `set_current_window_position(x, y)` | Move the outer top-left (ignored on Wayland, except a layer-shell overlay) |
| `current_window_surface_kind() -> Option<WindowSurfaceKind>` | `Toplevel`, or `LayerShell` for a Wayland layer-shell overlay |
| `set_current_window_output(Option<&str>)` | The output a layer-shell overlay is on, by connector name |
| `set_current_window_layer(LayerSurface)` | Change a Wayland layer surface's layer, anchors, margins, exclusive zone, keyboard or compositor-sized axes at run time (a new output makes it again there) |
| `start_window_drag()` / `start_window_resize(edge)` | Move or resize the window with the pointer, from a press handler |
| `set_current_window_size(width, height)` | Resize the content area |

They are in the prelude and callable from any thread. The getters keep
answering while the window is hidden, so an app can read them at exit and
persist them; the setters, called while it is hidden, decide where and how big
it comes back — except for a window hidden while maximized, which comes back
maximized, the set geometry becoming the one it returns to when
un-maximized. On Wayland the position setter does nothing and the position
getter always answers `None`, except for a layer-shell overlay. A setter takes effect on the event loop's next turn, so a getter
called right after it still answers the old value. The window manager may
adjust a requested size or position.

```rust
// At exit (or in on_close_requested): remember the geometry.
if let (Some((x, y)), Some((w, h))) = (current_window_position(), current_window_size()) {
    save_geometry(x, y, w, h);
}

// At startup: pass it back through WindowProps.
let props = WindowProps {
    x: saved.map(|g| g.x as i32),
    y: saved.map(|g| g.y as i32),
    width: saved.map_or(800, |g| g.w as u32),
    height: saved.map_or(600, |g| g.h as u32),
    ..Default::default()
};
```

For a window that can be maximized, persist `current_window_restore()`
instead (below): the getters above answer the maximized geometry while it is
maximized.

The position is in logical pixels, like `WindowProps::x`/`y`: the outer
position over the scale of the monitor the window is on. On a desktop whose
monitors have different scale factors, rinch reads a `WindowProps::x`/`y` back
the same way, in the scale of the monitor it falls on, and creates the window
at the desktop pixels that names (winit alone would convert it with a guessed
scale, such as the monitor under the pointer on X11). A logical position can
name a point on two such monitors (a window at desktop pixel 2100 on a scale-2
monitor to the right of a 1920-pixel scale-1 one is at logical 1050, which is
also on the scale-1 one); `WindowProps::monitor`, the name
`current_window_restore` gives with the position, says which. Without it, or
when no connected monitor has that name, the first the platform lists wins.
Two monitors of one name (macOS names a monitor by its model number, so two of
one model share it): the first of them on which the window is reachable. The hide/show round
trip itself does not go through a logical position (it keeps desktop pixels on
X11 and Windows and points on macOS), so a window comes back to the pixel.

### Bringing the window back as it was

`current_window_restore()` answers a `WindowRestore`:

| Field | Type | Description |
|-------|------|-------------|
| `position` | `Option<(f64, f64)>` | Outer top-left, logical pixels, of the window when it is neither maximized nor minimized (what an un-maximize returns to); `None` on Wayland |
| `size` | `(f64, f64)` | Inner (content) size, logical pixels, likewise |
| `maximized` | `bool` | Whether the window is maximized |
| `monitor` | `Option<String>` | The platform's name for the monitor `position` is on; `None` with no position or where the platform names no monitor |

Give them back as `WindowProps::x`/`y`, `width`/`height`, `maximized` and
`monitor`. A
window that opens maximized answers the geometry it was created with until it
is first un-maximized. On X11, where the window manager maximizes it a moment
after creation, rinch keeps that answer for up to two seconds until the
window says it is maximized, so the maximize itself is not mistaken for a
resize; an un-maximize or a resize to another size within them is still
taken. A window manager that refuses the maximize (a tiling one) has its
geometry read again at the end of those two seconds, and at close.
It keeps answering while the window is hidden, and after a
[hidden start](#starting-with-no-window-tray-only-apps) it answers from the
first show.

```rust
// At exit:
if let Some(r) = current_window_restore() {
    save_restore(r.position, r.size, r.maximized, r.monitor);
}

// At startup:
let props = WindowProps {
    x: saved.position.map(|(x, _)| x as i32),
    y: saved.position.map(|(_, y)| y as i32),
    width: saved.size.0 as u32,
    height: saved.size.1 as u32,
    maximized: saved.maximized,
    monitor: saved.monitor.clone(),
    ..Default::default()
};
```

### Reachable positions

A position — `WindowProps::x`/`y`, or the one a hidden window comes back to —
is used only where the person can reach the window to move it: a grip of its
top, **64 x 12 logical pixels** (or all of a narrower or shorter window),
must be on the desktop somewhere in the window's top 24 pixels. The desktop is
all the connected monitors together, so a window across two adjacent monitors
is reachable; one whose title bar is above every monitor, or with only its
bottom edge or a sliver of its side on one, is not, and the system places it.
A position saved on a monitor that has since been unplugged therefore never
opens the window out of reach. When the platform lists no monitors, the
position is used.

### Fixed Overlays and Custom Chrome

When you draw your own titlebar (or use `BorderlessWindow`, or the Linux in-app
menu bar), that chrome is an ordinary in-flow element — so normal content sits
below it automatically, but a `position: fixed` overlay does not. Fixed elements
resolve against the real viewport, exactly as in a browser, so a `top: 0` drawer
or modal renders *underneath* your titlebar and covers its close button.

`BorderlessWindow` and the menu bar publish their height as
`--rinch-window-top-inset` for this. Offset full-height overlays by it:

```rust
div { style: "position: fixed; top: var(--rinch-window-top-inset, 0px); bottom: 0; left: 0; right: 0;" }
```

Give a fixed overlay an inset on **both** axes. An axis with neither inset
(`left` and `right` both `auto`, or `top` and `bottom`) keeps the box where it
stands in the flow on that axis — its *static position*, as in a browser — so
`top: 0; bottom: 0` alone starts wherever the element's parent put it
horizontally, not at the window's left edge. (Before #633 such a box went to
the window's origin on the desktop backend.)

If you hand-roll the titlebar shown above, publish the variable yourself on a
wrapper around your content so overlays inside it inherit the value:

```rust
div { style: "--rinch-window-top-inset: 36px;",
    // titlebar + content + any fixed overlays
}
```

`Drawer`, `Modal`, and top-anchored `Notification`s already consume it. See
[Theming → Window Chrome Inset](./theming.md#window-chrome-inset).

## Transparent Windows

For windows with transparency (useful for rounded corners or non-rectangular shapes):

```rust
use rinch::prelude::*;
use rinch_core::element::WindowProps;

#[component]
fn app() -> NodeHandle {
    rsx! {
        style {
            "
            body { background: transparent; }
            .window-content {
                background: rgba(30, 30, 30, 0.95);
                border-radius: 12px;
                margin: 8px;
                padding: 16px;
                height: calc(100vh - 16px);
            }
            "
        }
        div { class: "window-content",
            h1 { "Rounded Window" }
        }
    }
}

fn main() {
    let props = WindowProps {
        title: "Transparent".into(),
        width: 400,
        height: 300,
        borderless: true,
        transparent: true,
        resize_inset: Some(8.0),  // Enable resize handles
        ..Default::default()
    };

    App::new(app).window_props(props).run();
}
```

Both renderers composite a transparent window with its alpha where the
platform can: the software renderer through softbuffer, the GPU renderer by
configuring its surface with a blending alpha mode and converting Vello's
straight alpha to what that mode reads. A translucent fill looks the same on
either. On Windows the GPU surface offers no blending mode yet, so a
transparent window renders opaque there (issue #89).

### Custom Resize Handles

When creating borderless windows, native resize handles are not available. Rinch provides custom resize handle support through the `resize_inset` property.

The `resize_inset` value defines the distance (in logical pixels) from the window edges where resize handles are active. This is useful for transparent windows where the visible content is inset from the actual window edges for shadow effects.

**How it works:**
- Resize handles are active within `resize_inset` from each edge — the inset is the whole grab zone, with nothing added to it
- A corner is simply where two edge zones meet, a `resize_inset` x `resize_inset` square; it is not enlarged, so raise `resize_inset` if you want bigger diagonal handles
- A visible scrollbar thumb takes an edge press (and the hover cursor) off the zone where the two overlap; the empty track past the thumb still resizes, and a corner never yields to the thumb
- The cursor automatically changes to indicate resize direction when hovering edges
- Only works when both `borderless: true` and `resizable: true` are set (for such windows the shell defaults `resize_inset` to `Some(8.0)`)
- On Windows, transparent areas don't receive mouse events, so the resize detection only works on visible content

**Example with shadow:**
```rust
#[component]
fn app() -> NodeHandle {
    rsx! {
        style {
            "
            body { background: transparent; }
            .window {
                margin: 12px;  /* Same as resize_inset */
                background: #1e1e1e;
                border-radius: 8px;
                box-shadow: 0 4px 20px rgba(0,0,0,0.3);
                height: calc(100vh - 24px);
            }
            "
        }
        div { class: "window",
            "Your content here"
        }
    }
}

fn main() {
    let props = WindowProps {
        borderless: true,
        transparent: true,
        resize_inset: Some(12.0),  // Match CSS margin
        ..Default::default()
    };
    App::new(app).window_props(props).run();
}
```

## Window Facts on Every Target

`rinch::window` (also in the prelude) works the same in a desktop window and in
the browser (issue #1770):

| Function | Desktop | Web |
|----------|---------|-----|
| `open_url(url) -> Result<(), OpenUrlError>` | `xdg-open` / `open` / `ShellExecuteW` | a new tab (`window.open`, `opener` cleared) |
| `set_window_title(title)` | the main window's title bar (any thread) | `document.title` |
| `scale_factor() -> f64` | the main window's display scale times the app's [zoom](#zoom) | `devicePixelRatio` |
| `set_zoom(z) -> f64`, `zoom() -> f64` | the app's [zoom](#zoom) | not applied (`1.0`): the browser's own zoom |
| `window_size() -> (f64, f64)` | the main window's content size, logical px | `innerWidth`, `innerHeight` |
| `window_physical_size() -> (u32, u32)` | the main window's surface size, device px | `innerWidth`, `innerHeight` times `devicePixelRatio`, rounded |
| `window_focused() -> bool` | the main window has the system's focus | the page's window has focus |

The last four are **reactive**: a `{|| …}`, a `Memo` or an `Effect` that reads
one runs again when it changes, and an equal value wakes nothing. That is how an
app hears a resize, a move to a display with another scale, or the window losing
focus:

```rust
#[component]
fn status() -> NodeHandle {
    rsx! {
        p { {|| { let (w, h) = window_size(); format!("{w}x{h} at {}x", scale_factor()) }} }
        p { {|| if window_focused() { "" } else { "Paused while in the background" }} }
        button {
            onclick: || { let _ = open_url("https://example.com/help"); },
            "Help"
        }
    }
}
```

Notes:

- `open_url` refuses, on every target, a string that is not a URL — no
  scheme, a one-letter "scheme" (a Windows path such as `C:\…`), a leading
  `-`, a control character: `OpenUrlError::Invalid` — and the schemes that
  run code, `javascript:`, `vbscript:` and `data:`
  (`OpenUrlError::ScriptScheme`; in a browser `window.open("javascript:…")`
  runs with the page's own origin).
- **Everything else goes to the system's handler, which can launch a
  program.** A `file:` URL opens the file with its default application (an
  executable or script runs), and a custom scheme hands the rest of the URL to
  whatever program registered it. Never pass a URL from untrusted input (a
  document, a message, a server response) without checking its scheme —
  usually allow only `https:` (and `http:`, `mailto:`).
- On the desktop `Ok` means the launcher started. In a browser call it from a
  click handler, or the popup blocker answers `OpenUrlError::Blocked`. On
  Android it is `OpenUrlError::Unsupported`.
- `set_window_title` replaces `App::title` and is kept across
  `hide_current_window` / `show_current_window`. On the desktop the title is
  stored and the running window updated; nothing is queued, so an embed host
  (which owns its window's title) is unaffected. A no-op on Android.
- On the desktop the values describe the main window (not the DevTools
  window); a window hidden to the tray reads as not focused; the size is the
  logical size layout uses, in whole pixels. `current_window_size()` answers
  the same size from any thread without subscribing.
- `window_physical_size()` is the size of the buffer the window is drawn
  into, for pixels made to be shown one per device pixel (a picture scaled in
  advance to cover the window). On the desktop it is the surface's own size,
  as winit reports it and both renderers size their buffers, not
  `window_size()` times `scale_factor()`: at a fractional scale the two can
  differ by a pixel. On Android it is the native window's size.
- The four getters belong to the UI thread; read on another thread they
  answer that thread's defaults (and log a warning once per thread).
- In a native embed (`RinchContext`) nothing publishes them — the host owns
  the window — so they answer `1.0`, `(0.0, 0.0)`, `(0, 0)` and `false` unless the host
  turns publishing on for its `RinchApp`
  (`set_publishes_window_state(true)`, which publishes the current scale and
  sizes at once, so it can follow `RinchContext::new`'s mount). From then on
  `resize` publishes the logical and physical sizes, and `set_scale_factor`
  the scale, the new logical size and the physical size, each in one batch;
  the physical size is the host's own, the size `RinchContext` is given in
  physical pixels. The focus stays the host's to publish.
- A surface of no size (a minimized window's, on some platforms) reads as a
  physical size of `(1, 1)`, the smallest the renderers configure.

An element's own size is still its `bounds_signal()`, which the runtime
refreshes after every layout pass. In a browser it is refreshed from
`getBoundingClientRect()` in the frame after anything that can move the element:
its own resize (an animated one included), a DOM write anywhere in the page, a
scroll, a window resize, an image or font load, or the end of a transition or
animation. Two things move a box without any of those and are not seen until
the next one: a `:hover` rule that moves but does not resize it, and the middle
frames of a transition that moves it. It starts at the zero rect on both
backends; the first real rect arrives after the next layout (the next frame on
the web). On desktop, a style a subscriber writes from the rect it is handed is
laid out again before that frame is painted (up to three rounds), so a layout
built from a measurement never shows its old geometry for a frame.

Calling `bounds_signal()` again for the same element from the same owner — the
same component render, effect run or handler — returns the same signal, so
asking for it per event costs nothing after the first call. A call from
another component gets a signal of its own, freed with that component.

## Zoom

`rinch::window::set_zoom(z)` draws everything in the app's windows `z` times
larger (or smaller), as a browser's `Ctrl` `+` / `Ctrl` `-` zooms a page: for
people who read more easily at another size. `zoom()` reads it back
(reactive); `1.0` is actual size, and the value is clamped to
`ZOOM_MIN..=ZOOM_MAX` (0.25 to 5, as browsers allow).

```rust
#[component]
fn zoom_controls() -> NodeHandle {
    rsx! {
        button { onclick: || { set_zoom(zoom() * 1.25); }, "Zoom in" }
        button { onclick: || { set_zoom(1.0); }, "Actual size" }
        span { {|| format!("{:.0}%", zoom() * 100.0)} }
    }
}
```

- **It multiplies the display scale.** A window on a 2x display zoomed to
  1.5 is laid out and painted at 3 device pixels per CSS pixel: text, borders,
  images, SVG and `RenderSurface`s are drawn at that scale, so they stay sharp.
  `scale_factor()` answers that scale, zoom included (the browser's
  `devicePixelRatio` includes its zoom too), from the event loop's next turn
  after `set_zoom` (when the windows apply it; `zoom()` changes at once), and
  a move to a display with another scale keeps the zoom.
- **The window keeps its size on screen; the viewport changes.**
  `window_size()` (CSS pixels) shrinks by the zoom, as a browser's
  `innerWidth` does, and `window_physical_size()` does not change. Window
  geometry (`set_current_window_size`, positions) stays in the display's
  logical pixels.
- Pointer positions, hit testing, the IME's caret area, input regions and the
  size a content-sized window asks for all follow the zoom, so an app that
  reads pointer positions in CSS pixels (every `PlatformEvent`, the click
  context, a `Drag`, a surface's pointer events) needs no change.
- It is the app's, for every window it opens (DevTools too), and it is not
  saved: an app that remembers it sets it again at start, before its first
  window when it can, so the first frame is drawn at it. Call it on the UI
  thread; elsewhere it is ignored with a warning.
- **Web:** not applied. The browser zooms the page itself (its own
  `Ctrl` `+`), which already reaches the app as `devicePixelRatio`;
  `set_zoom` changes nothing and `zoom()` answers `1.0`, so an app can tell
  and point the person to the browser's zoom. **Android:** not applied either.
- **Native embed:** `RinchContext` keeps the scale its host gives it. A host
  that wants the app's zoom passes `scale * zoom()` to `set_scale_factor`.

## Outputs (Monitors)

`outputs()` lists the monitors connected to the desktop, and it is reactive:
read it in a `{|| …}` expression, a `Memo` or an `Effect`, and that code runs
again when a monitor is plugged in or out, moved, rotated or rescaled. There
is nothing to poll.

```rust
use rinch::prelude::*;

#[component]
fn monitor_list() -> NodeHandle {
    rsx! {
        ul {
            for output in outputs() {
                // Keyed by every field, so a changed output's row is rebuilt.
                li {
                    key: format!("{output:?}"),
                    {format!("{}: {} x {} at {:?}, scale {}",
                        output.name.clone().unwrap_or_default(),
                        output.size.0, output.size.1, output.position, output.scale)}
                }
            }
        }
    }
}
```

Each `Output` has:

| Field | |
|---|---|
| `id` | Its identity while it is connected (`OutputId`): every output has one, named or not, and no two connected outputs share one. **Key a window per output by it**, iterating `output_ids()` (below), and put a layer surface on it with `LayerSurface::output_id`. On X11 it is a RandR CRTC, which a dock or display-profile change can hand to another monitor; `output_changes` then reports the old output removed and the new one added (an id under another name is another output), and a row keyed by `format!("{}{:?}", output.id, output.name)` is rebuilt the same way. It means nothing across runs (an output connected again may come back with another); remember the `name` between sessions. |
| `name` | The platform's name for it: the connector on Wayland and X11 (`DP-1`, `HDMI-A-1`), `\\.\DISPLAY1` on Windows, `Monitor #<model>` on macOS. It is exactly what `WindowProps::monitor` and, for a Wayland layer-shell window, `WindowProps::output` / `set_current_window_output` take, so it is how you put a window on that monitor. `None` where the platform names none (a Wayland compositor whose `wl_output` is older than version 4): key by `id`, not by `name.unwrap_or_default()`, or two unnamed outputs share one window. |
| `position` | Top-left on the desktop, logical pixels. |
| `size` | Width and height, logical pixels (rotated with the monitor). |
| `scale` | Physical pixels per logical pixel: `1.0`, `2.0`, `1.5`, … |

Positions and sizes are in the units window positions use: logical pixels,
each monitor's desktop rectangle over its own scale on X11 and Windows,
points on macOS, the compositor's logical layout on Wayland (a Wayland
layer-shell window's position is relative to its output's top-left).
Outputs need not be contiguous in any of these: under KWin, giving one output
scale 1.5 shrinks its logical size and leaves its neighbour where it was, with
a gap between them. Read each output's own `position`; do not work it out
from its neighbours.

To act on each change rather than redraw a list, keep the last list and ask
`output_changes` what changed: `OutputChange::Added`, `Removed` or
`Changed { before, after }`, matched by name.

```rust
use rinch_core::Effect;

let mut last: Vec<Output> = Vec::new();
Effect::new(move || {
    let now = outputs();
    for change in output_changes(&last, &now) {
        match change {
            OutputChange::Added(o) => println!("plugged in: {:?}", o.name),
            OutputChange::Removed(o) => println!("unplugged: {:?}", o.name),
            OutputChange::Changed { after, .. } => println!("changed: {after:?}"),
            _ => {}
        }
    }
    last = now;
});
```

**Not every platform reports changes.** `output_tracking()` (reactive too)
says which you have:

| | `output_tracking()` | |
|---|---|---|
| Wayland, X11 | `Live` | Every change, as it happens. |
| Windows, macOS | `Snapshot` | Listed at start-up; later changes are not reported yet ([#2414](https://github.com/joeleaver/rinch/issues/2414)). |
| Before `App::run`, a native embed host, the web, Android | `NotListed` | The list is empty. |

The list is published before the window is created, so the first render
already has it. `examples/outputs` shows the list and logs each change.

### A window per output

A keyed `for` renders a row again when its item changes, not only when its key
does. A row whose item is the whole `Output` is therefore built again whenever
that output moves, is resized or is rescaled: its `Window` closes and a new one
opens on the same output, a frame with nothing there and the window's whole
first-frame cost again. So iterate the ids, which stay equal while the same
outputs are connected, and read the rest of the output inside the row with
`output(id)`, which is reactive and `None` once the output is gone. A reader
of `output(id)` runs again only when that output changes, appears or goes, so
one window's content does not run when another monitor changes:

```rust
use rinch::prelude::*;

#[component]
fn Wallpapers() -> NodeHandle {
    rsx! {
        div {
            for id in output_ids() {
                Window {
                    key: id,
                    wayland_layer: Some(LayerSurface {
                        layer: LayerShellLayer::Background,
                        output_id: Some(id),
                        ..Default::default()
                    }),
                    div {
                        {move || output(id)
                            .map(|o| format!("{} x {} at scale {}", o.size.0, o.size.1, o.scale))
                            .unwrap_or_default()}
                    }
                }
            }
        }
    }
}
```

The window stays open through every move, resize and rescale of its output,
and closes when the output is unplugged (its id leaves `output_ids()`). What
the content shows of the output comes from `output(id)`.

**Never unwrap `output(id)` in the row.** When the output is unplugged, the
row's readers of `output(id)` run once more, with `None`, before the `for`
removes the row: both wake on the same change, and the row's own effects run
first. An `output(id).unwrap()` panics on every unplug. Show nothing then (the
`unwrap_or_default()` above), keep the last value, or return early:

```rust
#[component]
fn PanelBar(output_id: OutputId) -> NodeHandle {
    rsx! {
        div {
            {move || {
                // `None` for one run as the output goes; the row goes after.
                let Some(o) = output(output_id) else { return String::new() };
                format!("{} at scale {}", o.name.unwrap_or_default(), o.scale)
            }}
        }
    }
}
```

`output_ids()` itself is a memo over the list: a move or rescale does not wake
its readers, so the `for` runs again only when an output comes or goes or the
order changes. The same holds for
anything else a row owns, a timer or per-row signals: make the item only what
decides the row.

On X11 an id can pass to another monitor (above). A window placed there by
name (`WindowProps::monitor`) should then be made again, so make the item both:
`for (id, name) in outputs().into_iter().map(|o| (o.id, o.name)) { Window { key: format!("{id}{name:?}"), monitor: name.clone(), … } }`.

## Pointer Lock and Raw Mouse Motion

A game's mouse look or an editor's fly camera needs the pointer hidden and
kept in the window, and the mouse's motion as deltas that do not stop at the
edge of the screen (issue #2092). `rinch::window` (and the prelude) has both:

| Function | What it does |
|----------|--------------|
| `request_pointer_lock() -> Result<(), PointerLockError>` | lock the pointer to the window |
| `request_pointer_lock_on(&element) -> Result<(), PointerLockError>` | the same, held by an element: it ends when the element leaves the document |
| `surface.request_pointer_lock()` | the same, held by a `RenderSurface`, which hears the motion as `SurfaceEvent::PointerMotion { dx, dy }` |
| `exit_pointer_lock()` | let it go |
| `pointer_lock() -> Option<PointerLockMode>` | **reactive**: `Some(Locked)`, `Some(Confined)`, or `None` |
| `on_pointer_motion(\|m: PointerMotion\| …)` | hear raw motion (`m.dx`, `m.dy`); removed when the component unmounts |

```rust
#[component]
fn viewport() -> NodeHandle {
    let yaw = Signal::new(0.0_f64);
    let surface = create_render_surface();
    let s = surface.clone();
    surface.set_event_handler(move |event| match event {
        // A click locks (in a browser a lock needs a gesture like this one).
        SurfaceEvent::MouseDown { .. } => { let _ = s.request_pointer_lock(); }
        SurfaceEvent::PointerMotion { dx, .. } => yaw.update(|y| *y += f64::from(dx) * 0.15),
        _ => {}
    });
    rsx! {
        div {
            p { {|| if pointer_lock().is_some() { "Escape to let go" } else { "Click to look around" }} }
            RenderSurface { surface: Some(surface), style: "flex: 1;" }
        }
    }
}
```

`examples/pointer-lock` is this, with a readout.

**What is granted.** The desktop asks winit for a lock (`CursorGrabMode::Locked`:
Wayland, Windows, macOS) and, where the platform refuses it, for a confinement
(`Confined`: X11, whose winit backend has no lock), and hides the cursor for
either. `pointer_lock()` says which it got. The answer is immediate on the
desktop: after `Ok`, `pointer_lock()` already says `Some(…)`. Under either the
document's pointer position is held where the lock found it — hover does not
move, and a press lands there — and the motion arrives only as deltas; when
the lock ends, hover catches up with where the pointer really is. **The
window must have the focus**: an unfocused window's request is refused with
`PointerLockError::NotFocused` (an X11 confinement would otherwise catch the
pointer over a window a click cannot focus). A click in the window gives it
the focus, which is why a click is the usual moment to ask.

**In the browser** the lock is the Pointer Lock API: `requestPointerLock` on the
element (the page's root element for `request_pointer_lock`, the surface's
`<canvas>` for a surface, or the element bound with `bind_element`). **The browser grants it only during a user gesture**
— call it from a click, press or key handler; from a timer or at startup it is
refused. It also answers later: `Ok` means asked, and `pointer_lock()` turns
`Some(Locked)` when the browser has locked (or stays `None` if it refused).
`exit_pointer_lock()` while the answer is pending withdraws the request: a
grant that arrives afterwards is given straight back (a quick press-to-look
click leaves nothing locked), as is any lock rinch did not ask for.

**Release.** A lock ends on `exit_pointer_lock()`; when the window loses focus
(alt-tab, another window, a tab switch); on **Escape**; when the element or
surface that holds it unmounts (for a surface whose element the app bound,
also when it is unbound or re-bound, or the handle's last clone drops: see
[A surface whose element you built](game-engine.md#a-surface-whose-element-you-built));
and when the desktop window is hidden. An
Escape that ends a lock is the lock's alone: it closes no modal, popup or menu
and reaches no key handler, as in a browser, and neither do its auto-repeats
while it is held — the next press is the app's as usual. With several apps on
one thread (embedded contexts), a lock is the requesting app's: only its own
focus loss and Escape end it. In the browser the browser itself handles Escape and a focus loss, and
`pointer_lock()` follows. Read `pointer_lock()` in a `{|| …}` or an effect to
hear any of these.

**Motion units.** `dx`/`dy` are the platform's own, not logical pixels:
unaccelerated device counts on X11 and Windows, unaccelerated surface units on
Wayland, points on macOS, `movementX`/`movementY` in the browser. Multiply by a
sensitivity of your own. On the desktop `on_pointer_motion` also hears motion
while nothing is locked (whenever the window has focus, wherever the cursor
is), which is enough for a drag-to-orbit camera; a burst within one turn of the
event loop arrives summed as one step. Called while a component renders, the
handler goes with the component; called from an event handler, it lives as
long as the returned `PointerMotionSubscription` (dropping it removes the
handler), so keep that value. In the browser it hears `mousemove`s
over the page, and every motion while locked.

**Where there is none.** Android, a WASI guest, and a native embed host that
installed nothing answer `PointerLockError::Unsupported`; see
[Pointer lock in a context](game-engine.md#pointer-lock-in-a-context) for what an
embed host forwards.

## Starting Other Programs (activation tokens)

An app that starts another program (a launcher, a file manager opening a
file, a terminal opening a link) wants that program's first window to get
the focus. On Wayland the compositor gives it only to a window that brings
an xdg-activation token, which the starting app asks for and hands to the
child:

```rust
use rinch::prelude::*;

div {
    onkeydown: move |k| {
        if k.key != "Enter" {
            return false;
        }
        request_activation_token(move |token| {
            let mut child = std::process::Command::new("foot");
            if let Ok(token) = &token {
                child.env("XDG_ACTIVATION_TOKEN", token.as_str());
            }
            let _ = child.spawn();
        });
        true
    },
}
```

- **Ask from the user action that starts the program**: a key press
  (`onkeydown`) or a pointer button's press or release (`onclick`,
  `onmousedown`, `onmouseup`). The token is tied to that action, and the
  compositor checks it. Asked from anywhere else (a timer, an effect, a move,
  another thread), the answer is `ActivationTokenError::NotFromInput`.
- **The callback runs once, in a later turn**, with the token or an
  `ActivationTokenError`: `Unsupported` off Wayland or on a compositor without
  xdg-activation (start the program without a token then), `NotFromInput`, or
  `WindowClosed`. A component unmounted before the answer is not called.
- **Hide after the callback, not when you ask.** A request whose window is
  hidden or closed before the compositor answers ends with `WindowClosed`:
  once the window's surface is gone, the compositor need not answer, or may
  answer with a token that grants nothing. A launcher that hides once it has
  started something hides in the callback, after the start.
- Give the child the token as `XDG_ACTIVATION_TOKEN` in its environment, or
  as the `activation-token` platform data of a D-Bus `Activate` or `Open`.
  One token is for one start.

## Recording the Window (the composited frame)

To record or stream the whole window — its panels and chrome as well as any
render surface — register a handler with `rinch::window::on_frame_composited`
(desktop, the `gpu` or `gpu-renderer` feature). It is called on the UI thread once for every frame the
window presents, after the frame is composited and before it is presented, with
the finished frame as a GPU texture on the window's own device:

```rust
use rinch::window::{on_frame_composited, CompositedFrame};

#[component]
fn recorder() -> NodeHandle {
    // Removed when this component unmounts.
    let _ = on_frame_composited(move |frame: &mut CompositedFrame<'_>| {
        // frame.device, frame.queue, frame.encoder, frame.texture / frame.view,
        // frame.size, frame.format, frame.alpha.
        // Copy the frame with an encoder of your own, submit it, then map:
        let buffer: wgpu::Buffer = my_next_free_buffer(frame.size);
        let mut encoder = frame.device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            frame.texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo { buffer: &buffer, layout: my_layout },
            wgpu::Extent3d { width: frame.size.0, height: frame.size.1, depth_or_array_layers: 1 },
        );
        frame.queue.submit(Some(encoder.finish()));
        buffer.slice(..).map_async(wgpu::MapMode::Read, move |result| {
            // Ok once the copy is done: hand the bytes to your encoder.
        });
    });
    rsx! { div {} }
}
```

- **What it is.** The texture the window is presented from: the UI texture
  (`Rgba8Unorm`, straight alpha) when the window has no composite layers, the
  composited texture (the surface's format, `Rgba8Unorm` or `Bgra8Unorm`, with
  premultiplied alpha) while it has. `frame.format` and `frame.alpha` say
  which; for an opaque window the two alphas are the same. Both have
  `TEXTURE_BINDING | COPY_SRC`. After a partial frame, which redraws only what
  changed, it still holds the whole frame. (The composited texture's format is
  the surface's: `Rgba8Unorm` or `Bgra8Unorm` where the surface offers either,
  else the first it offers.)
- **Read it only.** It is the window's own texture and also carries the usages
  rinch draws it with, so a write is possible, and corrupts the frame the next
  partial frame builds on.
- **Reading it back.** A buffer written by a copy you record into
  `frame.encoder` cannot be mapped inside the handler (the copy is not
  submitted yet, and `map_async` fails): record into an encoder of your own,
  submit it on `frame.queue` and map, as above, or record into `frame.encoder`
  and map at the next frame's call. A map's callback runs only when the device
  is polled. rinch polls without waiting once per presented frame, so the last
  frame before the window goes idle arrives only if the app polls the device
  itself (`device.poll`, from a timer or another thread).
- **What it costs.** Nothing is copied for it: the texture is one the window
  already has. While a handler is registered, one command encoder per frame
  carries the handlers' work (`frame.encoder`, submitted right after the
  handlers return and before the present). The frame's own commands are
  submitted before the call, so work you submit yourself on `frame.queue` sees
  the finished frame too. Nothing waits for the GPU.
- **Valid during the call.** The next frame draws into the same texture, and a
  resize replaces it (with `frame.size` following the window): copy what you
  need inside the handler.
- **Which frames.** Only presented ones. rinch draws when something asks (an
  event, an animation, a continuous `RenderSurface`) and sleeps otherwise; a
  recorder that wants a steady rate repeats its last frame across a gap. A
  hidden window, or one whose surface is unavailable for a frame, hands nothing
  over. The DevTools window is not handed over.
- **Lifetime.** Registered while a component renders, the handler goes when the
  component unmounts. Registered elsewhere (or under `rinch_core::unowned`, to
  outlive the component that started it), the returned `FrameSubscription` is
  its lifetime: dropping it removes the handler. `cancel()` removes it early.
- **Software renderer.** Never called: the software renderer has no GPU frame
  (`rinch::window::presentation()` answers `Unsupported` there). Nor on the web,
  Android or in a native embed, where the host owns the frame.

### From the presenter thread

With [`App::presenter_thread`](game-engine.md#while-the-interface-is-busy-presenter_thread) the
handler above gets a copy of each frame, on the UI thread, and misses frames while that is busy. A
handler that is `Send` can run on the presenter thread instead, on every frame the window shows and
with no copy made for it:

```rust
use rinch::window::on_frame_composited_on_presenter;

let recording = on_frame_composited_on_presenter(move |frame| {
    // The same `CompositedFrame`, before it is presented.
});
```

- **The same in the rest:** the main window only, the same frame, owned by the component it is
  registered in or by the `FrameSubscription`, which can be cancelled from any thread, also by the
  handler itself. Without a presenter thread it runs where the other form does.
- **Be quick, and never wait for the UI thread there:** nothing is presented meanwhile. Use
  `Signal::send` or a channel to tell the interface something.
- **A panic** in it ends the app, as one on the UI thread does.

## Overlay Windows

An overlay — a status pill, a HUD, an indicator — sits on top of another
application while the user keeps typing into that application. It must not
take the keyboard: not when it is created, not when it is shown, and not when
it is clicked. Three `WindowProps` fields ask for that (issue #1519):

```rust
use rinch::prelude::*;
use rinch_core::element::WindowProps;

App::new(pill)
    .window_props(WindowProps {
        width: 360,
        height: 44,
        borderless: true,
        transparent: true,
        always_on_top: true,
        non_activating: true, // never takes focus or activation
        skip_taskbar: true,   // no taskbar / Alt+Tab entry
        click_through: false, // the pill's buttons take clicks
        ..Default::default()
    })
    .prefer_x11(true) // see "Wayland" below
    .run();
```

A non-activating window still takes **pointer** clicks in its DOM, so it can
have buttons; it does not take **keystrokes**, so a text field in it cannot be
typed into. `show_current_window()` shows it without activating it.

`click_through: true` lets pointer events pass to whatever is under the window.
Change it at run time with `set_click_through_current_window(bool)`, from any
thread. A click-through window receives no pointer events at all, so nothing
inside it can turn click-through off again: do it from a hotkey, a tray item, a
timer or another thread. The setting is kept when the window is hidden and
shown again.

| Platform | `non_activating` | `click_through` | `skip_taskbar` |
|---|---|---|---|
| Windows | `WS_EX_NOACTIVATE`; `WM_MOUSEACTIVATE` answers `MA_NOACTIVATE`; first shown with `SW_SHOWNOACTIVATE` | `WS_EX_TRANSPARENT \| WS_EX_LAYERED` | `WS_EX_TOOLWINDOW` (no taskbar button, no Alt+Tab entry) |
| macOS | a non-activating `NSPanel` with `becomesKeyOnlyIfNeeded`, kept on screen while its app is inactive, ordered front at creation without becoming key | `ignoresMouseEvents` | a window has no Dock entry of its own (the app's Dock icon and Cmd-Tab entry are the activation policy's business); the window is kept out of Cmd-` cycling and Mission Control (`ignoresCycle \| stationary`) |
| X11 | `WM_HINTS.input = False` | an empty input shape (set by rinch over its own connection, XFixes version negotiated) | `_NET_WM_STATE_SKIP_TASKBAR` and `_SKIP_PAGER` |
| Wayland | a `wlr-layer-shell` surface with no keyboard ([below](#wayland-layer-shell-overlays)); **no effect** on GNOME | an empty input region, committed at once | a layer surface has no taskbar entry; alone, **no effect** |

### Input regions

`click_through` is all or nothing. A transparent overlay whose content has
gaps (a column of notification popups, a HUD with a few buttons, a card with
rounded corners) wants the pointer only where it shows something, and clicks
in the transparent parts to reach the window below. That is
`WindowProps::input_region` (issue #2741):

```rust
use rinch::prelude::*;

App::new(notifications)
    .window_props(WindowProps {
        transparent: true,
        input_region: InputRegion::Painted,
        size_to_content: Some(ContentSizing::new()),
        wayland_layer: Some(LayerSurface::default()),
        ..Default::default()
    })
    .run();
```

| `InputRegion` | The window takes the pointer… |
|---|---|
| `All` (default) | everywhere, as always |
| `None` | nowhere (what `click_through: true` does) |
| `Painted` | over the border boxes of elements that paint: a background colour or image, a visible border, text (each line's extent), an image, an SVG, a form control, a render surface. A transparent box that only holds others is not in it, nor is a box shadow or an outline, nor anything `visibility: hidden` or `pointer-events: none` |
| `Marked` | only over the border boxes of elements with a `data-input-region` attribute |

The attribute works in both modes: `data-input-region` (any value but `none`)
puts an element's border box in the region whether it paints or not, and in
`Painted` mode `data-input-region="none"` takes an element and everything in it
out (a marked element inside still counts):

```rust
rsx! {
    div { class: "column",                                  // transparent: not in the region
        div { class: "popup", "New message" }               // painted: in
        div { class: "drag-strip", "data-input-region": "" } // transparent but marked: in
        div { class: "glow", "data-input-region": "none" }  // painted, but taken out
    }
}
```

The region follows the content. It is computed after layout, from the boxes
as they are painted (moved by scrolling, the bounding box of a transformed box,
cut by the `overflow` clips around them), and given to the windowing system
only when it changed. On Wayland it goes in the same commit as the frame it was
computed from, so a column that grows with a new popup never has a frame whose
region and picture disagree. An empty region is empty, not the whole window:
a `Painted` window with nothing painted takes no clicks at all. Regions are
rectangles, so a `border-radius` corner is approximated by a few strips
stepping along the curve; a click a pixel or two outside a rounded corner can
still land on the window.

Change it at run time with `set_input_region_current_window(region)` or
`WindowHandle::set_input_region(region)`; like click-through, it is kept when
the window is hidden and shown. While `click_through` is on it wins, and the
window takes nothing.

| Platform | `input_region` |
|---|---|
| Wayland | `wl_surface.set_input_region`, in the commit of the frame it was computed from |
| X11 | the window's input shape (XFixes `ShapeInput`) |
| Windows, macOS | `All` and `None` as above; for `Painted` and `Marked` there is **no OS region**: the window takes the pointer everywhere, and rinch drops a press outside the region instead of dispatching it, so it reaches neither the window's content nor the window below |

On every platform rinch itself does not dispatch a press outside the region.
The region follows animations too: a popup sliding in with a `transform`
transition or keyframes moves the region with each frame, and one fading in
from a transparent background or border colour joins it at its first frame
with any alpha. **For anything animated, marking the box with
`data-input-region` is the robust choice**: its border box is in from the
first frame, whatever it paints at that moment.

`Painted` counts boxes and text lines, so a few things are approximate: an
inline element's background padding above or below its line is not in the
region, nor is a scroller's scrollbar outside its content's boxes; text with a
transparent colour is (its lines are counted, not its pixels).

On Windows and X11 such a window is created hidden, adjusted, and only then
shown, so it is never on screen in a state that could take focus. On macOS it is
shown at creation (winit orders a window created inactive to the front without
making it key) and adjusted right after, before any event is handled: showing a
hidden window later would make it key. A window without these fields takes
exactly the path it always did.

### Level and workspaces

Two more fields place an overlay among other windows and workspaces (issue
#1549):

```rust
use rinch_core::element::{WindowLevel, WindowProps};

WindowProps {
    level: WindowLevel::StatusBar,    // above floating windows, the menu bar and the Dock
    visible_on_all_workspaces: true,  // every Space / desktop, fullscreen apps' included
    non_activating: true,
    skip_taskbar: true,
    ..Default::default()
}
```

`level` is `Normal` (the default), `Floating`, `StatusBar` or `ScreenSaver`.
`always_on_top: true` is `Floating`; it never lowers a higher `level`. The
names are macOS's, the one platform with several levels; elsewhere every
raised level is the same "above" state.

| Platform | `Floating` | `StatusBar` | `ScreenSaver` | `visible_on_all_workspaces` |
|---|---|---|---|---|
| macOS | `NSFloatingWindowLevel` (3) | `NSStatusWindowLevel` (25) | `NSScreenSaverWindowLevel` (1000) | `canJoinAllSpaces \| fullScreenAuxiliary` collection behavior |
| Windows | `HWND_TOPMOST` | `HWND_TOPMOST` | `HWND_TOPMOST` | **no effect** (no public API pins a window to every virtual desktop) |
| X11 | `_NET_WM_STATE_ABOVE` | `_NET_WM_STATE_ABOVE` | `_NET_WM_STATE_ABOVE` | `_NET_WM_DESKTOP = 0xFFFFFFFF` and `_NET_WM_STATE_STICKY`, set before the map |
| Wayland | a [layer-shell window](#wayland-layer-shell-overlays): `top` layer; a toplevel: no effect | layer-shell: `overlay` layer | layer-shell: `overlay` layer | no effect |

On macOS a window shows over another app's fullscreen window only with
`visible_on_all_workspaces` (`fullScreenAuxiliary` lets it into that app's
Space) and a raised level. Overlays that do this on macOS are usually
non-activating panels, which is what `non_activating: true` makes; an ordinary
window with the same settings has not been tried on a Mac. Keeping the **app** out of Cmd-Tab and the Dock is
the activation policy (`App::activation_policy(ActivationPolicy::Accessory)`),
not a window setting. On X11 a window with `visible_on_all_workspaces` is
created hidden and shown after the hints are set. All of these come from the
props whenever the window is created, so hiding and showing it again keeps
them.

### Window identity on Linux (`app_id` and `WM_CLASS`)

On Wayland a window's `app_id` is `WindowProps::app_id`, or the executable's
file name when that is not set. On X11 an explicit `WindowProps::app_id` is the
window's `WM_CLASS` (instance and class) since #1519; before, X11 never saw it.
Without one, `WM_CLASS` is unchanged: winit's default, `argv[0]`'s file name,
with `RESOURCE_NAME` as the instance when it is set. The two defaults can
differ (a binary run through a symlink has `argv[0]` naming the link), so a
`.desktop` file whose `StartupWMClass` must match on both should set
`WindowProps::app_id`.

A Wayland compositor finds a window's taskbar icon through the desktop entry
named like its `app_id`. When the app has a `WindowProps::icon` and no entry is
installed, rinch writes a hidden one (`NoDisplay=true`, marked
`X-Rinch-Stub=true`) to `$XDG_DATA_HOME/applications/<app_id>.desktop` (by
default `~/.local/share/applications`), with the icon under
`$XDG_DATA_HOME/rinch/icons`. Once the app is installed from a package that
ships `<app_id>.desktop` in a system directory (`$XDG_DATA_DIRS`, by default
`/usr/local/share` and `/usr/share`), rinch writes nothing and removes the stub
and icon it wrote earlier as the app starts, so the packaged entry is the one
the menu and `gtk-launch` see. It never removes an entry it did not write.

### Wayland layer-shell overlays

A plain xdg-toplevel cannot refuse keyboard focus or a taskbar entry: the
compositor decides (KWin decides whether to activate a window when it is
mapped, and ignores a request to show it inactive). So on native Wayland a
`non_activating` window is not an xdg-toplevel: it is a **`wlr-layer-shell`
surface** (issue #1523) — the kind of surface panels, docks and on-screen
indicators are. It never takes the keyboard (keyboard interactivity *none*),
has no taskbar entry, and sits in the `top` layer, above ordinary windows —
or in the `overlay` layer, above panels and fullscreen windows, when its
`level` is `StatusBar` or `ScreenSaver`.
KWin, wlroots compositors (sway, labwc), Hyprland, niri and COSMIC support it.

This is rinch's overlay configuration of the role; for a panel, dock or
wallpaper of your own see [Wayland layer surfaces](#wayland-layer-surfaces-panels-docks-wallpapers).
`WindowProps::wayland_layer_shell: Option<bool>` decides: `None` (the default)
makes a window a layer surface when it is `non_activating`; `Some(true)` makes
any window one (a focusable overlay, whose keyboard is then *on-demand*: it
takes focus when clicked); `Some(false)` never does. `skip_taskbar` alone does
not: a decorated tool window that only wants no taskbar entry keeps its
decorations and compositor move. Under `App::prefer_x11(true)` the app runs on
XWayland and the X11 column applies instead.

**This changed what a `non_activating` window is on KWin and wlroots**: before
#1523 it was an ordinary window there (with a warning). A layer surface has no
server decorations, title bar, minimize, maximize or fullscreen, and **the
compositor does not move or resize it**. rinch does, so the app's own controls
keep working:

- **Position.** The surface is anchored to its output's top-left corner and
  placed by its margins: `WindowProps::x`/`y`, `set_current_window_position`
  and `current_window_position` are logical pixels **relative to its output**,
  not the desktop. With no position it is not anchored and the compositor
  centres it; `current_window_position` answers `None` until it is moved.
- **Output.** `WindowProps::output` names the output by its connector name
  (`"DP-1"`, `"eDP-1"`, as `wlr-randr` or `kscreen-doctor -o` list them);
  `set_current_window_output(Some("HDMI-A-1"))` moves it there (the surface is
  made again, at the same position and size). An unknown name, or `None`,
  leaves the choice to the compositor.
- **Size.** `set_current_window_size` and `WindowProps::width`/`height` set it.
- **Move and resize by the user.** A `data-drag-window` region and
  `resize_inset` edges work as on any borderless window: rinch follows the
  pointer until the button is released and moves or resizes the surface
  itself. From a handler of your own, call `start_window_drag()` or
  `start_window_resize(edge)` (with `rinch::platform::ResizeDirection`) on the
  press; on an ordinary window they ask the window manager for its
  interactive move or resize. Called with no button held (from a timer, or
  after the press already ended) they do nothing, on every window.
- **Hide and show** keep the position and size, as for any window, and
  showing it takes no focus.
- **Its output going away** (unplugged, or turned off) makes the compositor
  close a layer surface. rinch does not take that for a close: it makes the
  window again on an output the compositor picks (the `output` name is
  dropped until `set_current_window_output` names one again), at the same
  position and size, or, with no output left, as soon as one appears.

`current_window_surface_kind()` answers what the window got:
`Some(WindowSurfaceKind::LayerShell)`, or `Some(WindowSurfaceKind::Toplevel)`
on a compositor without layer shell — **GNOME/Mutter**, where the window is
an ordinary xdg-toplevel as before and rinch logs one warning. There, two
ways to live with it:

- **`App::prefer_x11(true)`** builds the event loop on X11 whenever an X server
  is reachable (`DISPLAY` is set), which under a Wayland session means
  XWayland, where the X11 column above applies. The backend is chosen once per
  process, so this is an application option, not a window one. It changes the
  whole app's backend (fractional scaling and input go through XWayland).
- **Create the overlay once and keep it mapped.** Since activation is decided
  at map time, create the overlay at startup, keep it on screen (fully
  transparent while idle) and click-through, and change its content rather
  than hiding and showing it per use. What remains is a taskbar entry.

The layer role comes from rinch's winit fork
(`WindowAttributesWayland::with_layer_shell`); the renderers, input and
scaling are those of any window. `examples/wayland-overlay` is a bar to try it
with.

### Wayland layer surfaces (panels, docks, wallpapers)

The overlay above is one use of the `wlr-layer-shell` role, configured by
rinch. `WindowProps::wayland_layer: Some(LayerSurface)` (issue #2413) gives
the window the role with a configuration of your own: the protocol's fields,
for panels, taskbars, docks, wallpapers, kiosk and signage surfaces.

```rust
use rinch::prelude::*;
use rinch::{LayerAnchor, LayerAxes, LayerExclusiveZone, LayerSurface, WindowProps};

App::new(bar)
    .window_props(WindowProps {
        width: 800, // the compositor's; the first frame's, and GNOME's
        height: 32,
        borderless: true,
        wayland_layer: Some(LayerSurface {
            anchor: LayerAnchor::BOTTOM | LayerAnchor::LEFT | LayerAnchor::RIGHT,
            exclusive_zone: LayerExclusiveZone::Reserve(32),
            compositor_size: LayerAxes::WIDTH,
            ..Default::default()
        }),
        ..Default::default()
    })
    .run();
```

| `LayerSurface` field | What it is |
|---|---|
| `layer` | `Background` (wallpaper), `Bottom` (desktop widgets), `Top` (panels; the default), `Overlay` (above fullscreen windows) |
| `anchor` | Any combination of `LayerAnchor::TOP`, `BOTTOM`, `LEFT`, `RIGHT` (`ALL`, `NONE`), joined with `\|`. One edge: against it, centred along it. Two adjacent: in that corner. Both edges of an axis: centred on it, or stretched with `compositor_size`. None: centred on the output |
| `margins` | `LayerMargins { top, right, bottom, left }`, logical pixels from the anchored edges |
| `exclusive_zone` | `KeepClear` (reserve nothing, stay out of others' reserved space; the default), `Ignore` (lie under it too: a wallpaper), `Reserve(px)` (keep ordinary windows, a maximised one included, that far from the anchored edge: a panel's thickness) |
| `keyboard` | `None` (never takes focus; the default), `OnDemand` (when clicked), `Exclusive` (all keyboard input while mapped in `Top` or `Overlay`: a launcher, a lock screen) |
| `output` | The connector name (`"DP-1"`), or `None` for the compositor's choice |
| `output_id` | The output by its `Output::id`, which every output has, named or not; it wins over `output`. How a surface goes on an output with no name. An id no connected output has (the output went between `outputs()` and the window being made) is **not** the compositor's choice: the window is not made (below) |
| `compositor_size` | `LayerAxes::WIDTH` / `HEIGHT` / `BOTH`: the compositor assigns that axis (the protocol's size 0) — the output's extent less the margins, given again when it changes. Only on an axis anchored to both of its edges; anywhere else the window's own size is used and a warning is logged |
| `namespace` | What the surface is, as the protocol names it (`Some("dock".into())`); `None` (the default) uses the window's app id. Fixed when the surface is made (below) |

**The namespace.** Some compositors read a layer surface's namespace as its
role. KWin gives the window a type by it alone (the layer, the keyboard mode
and the app id play no part, and case does not matter), and the type decides
how it opens and closes, whether show-desktop hides it and whether the
overview lays it out as a window. Shown on KWin 6.6.6:

| `namespace` | Type KWin gives | Opening | Closing |
|---|---|---|---|
| `desktop` | Desktop | none | none |
| `dock` | Dock | none | none |
| `notification` | Notification | fade, about 150 ms | fade, about 600 ms |
| `on-screen-display` | OnScreenDisplay | fade, about 150 ms | fade, about 600 ms |
| `tooltip` | Tooltip | fade, about 150 ms | fade, about 600 ms |
| `dialog` | Dialog | scale, about 200 ms | scale, about 200 ms |
| `utility` | Utility | none | none |
| any other name | Normal | scale, about 200 ms | scale, about 200 ms |

By KWin's source, show-desktop hides every window but docks and desktops, and
the overview lays out normal windows (and dialogs) as windows: a panel or a
wallpaper named by its app id is hidden by show-desktop and shown in the
overview, where `dock` and `desktop` keep them as a panel and a wallpaper. sway
1.11 and labwc 0.9.3 use the namespace for nothing (read in their sources). It is a separate field because the app
id is the app's identity elsewhere too (the shortcuts portal, a notification's
`desktop-entry`, the window icon): a panel names its surface `dock` and keeps
its own app id.

The protocol fixes the namespace when the surface is made. A different one
given to the live surface with `set_current_window_layer` is ignored, with a
warning the first time for the name it was made under, and the surface keeps its namespace, also when a new
output makes it again. A window that is not a layer surface yet, is hidden,
or waits for an output after the compositor closed its surface, is made with
the one given.

The window's content lays out to the size the compositor gives, as it would
to a resize; `WindowProps::width`/`height` is the size on the other axes,
and the first frame's on an assigned one.

**It wins over the overlay shorthands.** With `wayland_layer: Some(..)`, the
window is a layer surface on native Wayland whatever `wayland_layer_shell`
says (`Some(false)` included), its keyboard is the surface's whatever
`non_activating` says (which still applies on X11, Windows and macOS),
`level` does not change its layer, `x`/`y` are not its margins and
`WindowProps::output` is not its output. Without it the shorthands make
exactly the overlay they always did.

**You place it, not rinch.** Its anchors and margins are yours, so rinch
runs **no** move or resize gesture on it: a `data-drag-window` region,
`resize_inset` edges, `start_window_drag()` and `start_window_resize()` do
nothing, `set_current_window_position` is ignored, and
`current_window_position()` answers `None`. Move it by changing its margins.
`set_current_window_size` still sets the size on the axes the compositor
does not assign.

**Changing it while it is open.** `set_current_window_layer(surface)`
(any thread) replaces the configuration: layer, anchors, margins, exclusive
zone, keyboard and `compositor_size` change on the live surface at once. A
panel that grows reserves its new height like this:

```rust
set_current_window_size(width, 48.0);
set_current_window_layer(LayerSurface {
    exclusive_zone: LayerExclusiveZone::Reserve(48),
    ..bar_surface
});
```

Changes made in one turn of the event loop (one handler, effect, timer or
`run_on_main_thread` closure on the UI thread) through
`set_current_window_size`, `set_current_window_position` and
`set_current_window_layer` reach the compositor in **one** commit, in
whatever order you call them, so the panel above is arranged once, at its
new height with its new zone.

A different `output` (or `output_id`) makes the surface again on that output (the protocol
fixes a layer surface's output when it is made), over the same document, so
the UI keeps its state. While the window is hidden the configuration is
what `show_current_window` makes. An axis the compositor stops assigning
keeps the size it had until you set another.

**GNOME** has no layer shell: there the window is an ordinary window of
`width` x `height`, with one warning, as for an overlay, and
`current_window_surface_kind()` answers `Toplevel`.

**An output that went before its window was made.** A window per output reads
`outputs()`, and the output can go before its window is made. With `output_id`
rinch knows that and makes no surface, where the compositor's choice would put a
second wallpaper, or a second panel with a second reserved strip, on an output that
has its own: the window's handle reports closed (`is_open()` is `false`, it is not
in `windows()`), the `Window` element's `on_closed` is called once,
`on_close_requested` is never asked, and a warning is logged. The row for the
gone output leaves `outputs()` in the same moment, so a keyed `for` drops the
element anyway. `set_current_window_layer` with a gone id closes the window the
same way. A gone *name* (`output`) is still the compositor's choice.

**Building outputs in your tests.** `OutputId::from_raw(n)` makes an id for a
test of a component that takes an output list (`Output { id:
OutputId::from_raw(1), name: None, .. }`). Ids are opaque: outside tests an app
reads them from `outputs()` and never makes one.

**Asking before opening anything.** For a panel an ordinary window is a fair
fallback; a wallpaper, a screen-edge overlay or an OSD made an ordinary window
covers the desktop instead. `window_roles()` says, before any window exists,
which roles the display offers (issue #2659):

```rust
use rinch::prelude::*;

#[component]
fn wallpapers() -> NodeHandle {
    if !layer_shell_available() {
        eprintln!("this compositor has no layer shell: no wallpaper");
        exit();
        // `exit()` ends the loop after this returns; return now, or the
        // windows below still open.
        return __scope.create_element("div");
    }
    rsx! { div { for id in output_ids() { /* a Background surface per output */ } } }
}

fn main() {
    App::windowless(wallpapers).run();
}
```

| `window_roles()` | |
|---|---|
| `Some(roles)`, `roles.layer_shell == true` | Wayland, and the compositor's registry advertises `zwlr_layer_shell_v1` (KWin, sway, Hyprland, …) |
| `Some(roles)`, `roles.layer_shell == false` | Wayland without it (GNOME/Mutter, Weston), X11 (XWayland included), Windows, macOS, Android, the web |
| `None` | Not known: before the event loop starts (before `App::run`), and in a native embed host (`RinchContext`), on every platform |

It is known from the moment the event loop starts, so `App::windowless`'s root and
a main window's first render can read it; it is callable from any thread and does
not change during the session. `layer_shell_available()` is
`window_roles()`'s `layer_shell`, `false` while unknown. `exit()` only ends the
loop once the current code returns, so a root that refuses returns at once, as
above, rather than build its windows. `WindowRoles` is
`#[non_exhaustive]`: more roles (a popup's) will join it.

The examples run a bar and a wallpaper as two separate processes:
`examples/wayland-bar` (a bottom bar with a clock that reserves its height,
and changes its height or moves to the other edge at run time) and
`examples/wayland-wallpaper` (a `Background` surface the size of its output).
One process can also hold both, and a surface per output: a layer surface is
a window like any other (see [More than one window](#more-than-one-window),
and `App::windowless` for an app made only of such windows).

### A window sized by its content

`WindowProps::size_to_content` makes a window take the size its content lays
out to, up to a maximum, and follow it as the content changes: a notification,
an on-screen display, a tooltip-like panel. Content that wants more than the
maximum scrolls inside the window.

```rust
use rinch::prelude::*;

#[component]
fn notification() -> NodeHandle {
    rsx! {
        Window {
            size_to_content: ContentSizing::new().with_max_width(360),
            wayland_layer: LayerSurface {
                layer: LayerShellLayer::Overlay,
                anchor: LayerAnchor::TOP | LayerAnchor::RIGHT,
                margins: LayerMargins { top: 8, right: 8, ..Default::default() },
                ..Default::default()
            },
            div { style: "padding: 12px", "Your build finished" }
        }
    }
}
```

- **The maximum** is `ContentSizing`'s `max_width` / `max_height`, in logical
  pixels. Without one, an axis's maximum is the size of the output the window
  is on (its layer surface's output, by id, then by name; else its `monitor`;
  else the first of `outputs()`), less a layer surface's margins on the edges
  it is anchored to on that axis.
- **It wins over `width` / `height`**, which are not used for the size. They
  are only the maximum's last resort, when no output is listed at all.
- **The compositor decides, and the window follows.** The window is measured
  before it exists and made at its content's size; each change of the content
  asks for the new size, once. Where the compositor gives less than was asked
  in a dimension, the content is laid out at most that size there (text wraps
  at that width) and scrolls; from then on that dimension is limited to the
  largest size the compositor has given, until a new negotiation (below): a
  new surface (it is hidden and shown, or moved to another output), a change
  of its layer surface, or a change of its own maximum. rinch does not probe
  the compositor for more on its own.
- **On a layer surface**, an axis `LayerSurface::compositor_size` assigns
  (anchored to both its edges) is the compositor's: the content fills the
  window on it, and sizes the other axis. A bar across the top whose height
  is its content is `compositor_size: LayerAxes::WIDTH` with the three edges
  anchored. With both axes assigned there is nothing left to size:
  `size_to_content` is ignored, with a warning. The exclusive zone stays the
  number the app gives; it does not follow the content's size.
- **A new negotiation** (every dimension free again, at the new maximum)
  starts in two cases besides a new surface: a change of the layer surface
  (`set_current_window_layer`), and a change of the window's own maximum (its
  output's size, or the output it is on). A change of another output starts
  none, so a limited dimension stays limited.
- **Elsewhere** (a layer surface where the compositor has none, so an
  ordinary window; X11, Windows, macOS) the window asks for its content's size
  the same way and the window manager decides; a resize the person or the
  window manager makes is read like the compositor's answer.
- **A main window** can be sized by its content too: it is then mounted before
  its OS window, at the scale its surface starts at (see **Scale** below), as
  a content-sized `open_window` window is. A main window without
  `size_to_content` is mounted as before.
- **What the content sees:** it is mounted inside one element rinch makes
  (`data-rinch-content-box`) under `<body>`, so a selector such as
  `body > .x` does not match it. Pad the content, not the body.
  Viewport-relative sizes (`vw`, `vh`) are relative to the window, which is
  itself sized by the content: avoid them on an axis the content sizes.
- **Hidden windows:** `prepare_current_window` prepares a hidden window at
  its content's size, and showing it makes it at that size.
- **Scale:** the content is measured at the scale the window's surface starts
  at (its output's), so the first frame is the content's size and no second
  request follows. A shown window that moves to an output of another scale is
  measured again there, and asks for its size once if the logical size moved.

## More than one window

An app can open as many windows as it likes, each with its own content (#2416).
They all run on the UI thread, in one reactive graph: a `Signal` made in one window
can be read and written in any other.

```rust
use rinch::prelude::*;

#[component]
fn app() -> NodeHandle {
    rsx! {
        button {
            onclick: || {
                // Its own document, its own OS window, built from this closure.
                open_window(
                    WindowProps { title: "Inspector".into(), width: 360, height: 480, ..Default::default() },
                    |__scope| rsx! { Inspector {} },
                );
            },
            "Open the inspector"
        }
    }
}
```

`open_window(props, content)` returns a `WindowHandle` at once; the window appears on
the event loop's next turn. `props` mean what they mean for the main window (title,
size, position, `wayland_layer`, `output`, `on_close_requested`, …), except
`menu_in_titlebar`: the native menu bar is the main window's. The menu's keyboard
shortcuts work in every window.

### The `Window` element

In `rsx!`, a window is an element: it is open while the element is mounted, and its
children are the window's content, built in the window's own document (not the one
the element sits in).

```rust
let settings = Signal::new(false);
rsx! {
    button { onclick: move || settings.set(true), "Settings" }
    if settings.get() {
        Window {
            title: "Settings",
            width: 480,
            height: 360,
            // Called once the window has closed for any cause but this element
            // going: its close button, the compositor, `close_current_window()`
            // from its content, or `handle.close()` from the app's own code.
            on_closed: move || settings.set(false),
            SettingsPage {}
        }
    }
}
```

- **Its props are `WindowProps` fields, read when it opens.** A prop can't follow a
  signal: `title: {|| name.get()}` is a compile error naming what changes it later
  (`WindowHandle::set_title`, `set_size`, `set_position`, `set_output`, `set_layer`,
  `set_click_through`, `set_input_region`, `show`/`hide`). A literal goes into its field as written, so
  an `Option` field takes `Some(…)` (`x: Some(40)`).
- **`on_open: move |handle: WindowHandle| …`** is called with the window's handle as
  it opens: keep it in a `Signal<Option<WindowHandle>>` to reach the window from
  outside it. Inside its content, `WindowHandle::current()` is the window.
- **`on_closed`** is called once, after the window has closed, for every cause but
  the element itself going (unmounting it calls nothing: the element's state already
  says it is gone). Clear the state that mounted it there, as above, and the next
  mount opens a new window. A window closed under its element does not reopen by
  itself: the element stays mounted with nothing open until its state changes.
- **In a keyed `for`** it is one window per row, and the row's window lives as long as
  the row: a row whose item changes is rendered again, which closes its window and opens
  another. A panel on every output is therefore
  `for id in output_ids() { Window { key: id, wayland_layer: Some(LayerSurface { output_id: Some(id), .. }), PanelBar { output_id: id } } }`,
  with `PanelBar` reading `output(output_id)` for the size and scale it shows, and showing
  nothing when it is `None` (it is, once, as the output goes) (keyed and placed by
  `id`, which every output has; see [A window per output](#a-window-per-output)). Iterating
  `outputs()` instead re-creates the panel whenever its output moves or is rescaled.
  An output unplugged closes its panel once, whether the compositor's close of the
  panel's surface or `outputs()` dropping the output comes first.

`open_window(props, content)` is the same outside `rsx!`.

### An app with no main window

A desktop shell, a panel per output, a tray-and-popups app: `App::windowless(root)`
runs `root` in a document that has no window. It draws nothing; its job is to hold the
components that open the windows.

```rust
use rinch::prelude::*;

fn main() {
    App::windowless(Shell).app_id("my-panel").run();
}

#[component]
fn Shell() -> NodeHandle {
    create_store(ShellConfig::load()); // seen in every panel
    rsx! {
        div {
            // The ids, not the outputs: a panel is kept while its output moves
            // or is rescaled, and closed when it is unplugged.
            for id in output_ids() {
                Window {
                    key: id,
                    height: 32,
                    wayland_layer: Some(LayerSurface {
                        anchor: LayerAnchor::TOP | LayerAnchor::LEFT | LayerAnchor::RIGHT,
                        exclusive_zone: LayerExclusiveZone::Reserve(32),
                        output_id: Some(id),
                        ..Default::default()
                    }),
                    PanelBar { output_id: id } // reads `output(output_id)`; never unwraps it
                }
            }
        }
    }
}
```

- It runs until `rinch::exit()` (`ExitWhen::Explicitly`): with no output connected it
  has no window and keeps running. `.exit_when(…)` changes that.
- **Content in the root shows nowhere.** Put it in a `Window`'s content; rinch warns
  once if the root holds visible text, an image or a control.
- In the root, `WindowHandle::current()` and `WindowHandle::main()` are `None`, and a
  `*_current_window` call does nothing (there is no window to act on). `windows()`
  lists only the windows it opened. Every other `App` option (theme, fonts, renderer,
  `app_id`, …) applies as for `App::new`.

### What a window's code can do

- **To its own window:** every `*_current_window` function above acts on the window
  whose code calls it (`set_current_window_size` from the inspector's content resizes
  the inspector), and `WindowHandle::current()` names it. That holds from the first
  line of the window's content: a root component can keep
  `let me = WindowHandle::current();` in its body and it is its own window. Code
  outside any window's document (`main`, a worker thread, a menu or tray callback)
  addresses the main window.
- **To another window:** the same operations through its handle: `show`, `hide`,
  `minimize`, `toggle_maximize`, `focus`, `set_title`, `set_position`, `set_size`,
  `set_output`, `set_layer`, `set_click_through`, `set_input_region`, `close`, and the getters `position`,
  `size`, `restore` and `surface_kind`. A handle is `Copy` (keep it in a `Signal` or a
  store) and stays valid after its window closes: its operations then do nothing and
  `is_open()` answers `false`.
- `windows()` lists the open windows, the main one first, then oldest first.
  `windows()` and `is_open()` are reactive.
- **A window destroyed from outside the app** (on X11, another client's
  `XDestroyWindow`, such as `xdotool windowclose`) is closed as if its close had
  been agreed to: its `on_close_requested` is not asked (there is nothing left to
  keep open), its handle reports closed, and the app runs on or exits as
  `exit_when` says. A window manager's close button is not this: it asks, as
  always.

### When the display goes away

When the Wayland compositor goes away under a running app (a logout, a compositor
restart or crash), the event loop ends with an error. The app's state is dropped as
at an ordinary exit (its windows close, their documents are disposed and their
cleanups run), then `run()` logs one line and exits the process with status 1. That
exit does not unwind, so the locals of `main` (a log flusher's guard, say) are not
dropped. To handle it yourself, call `try_run()`, which returns instead:

```rust
use rinch::prelude::*;
use std::io::Write;

fn main() {
    match App::new(app).try_run() {
        Ok(()) => {}
        // The session is over: an ordinary end for a panel or a launcher.
        // `writeln!` with its result ignored, not `eprintln!`: stderr may be a
        // pipe nobody reads any more, and `eprintln!` panics on it.
        Err(e) if e.is_display_lost() => {
            let _ = writeln!(std::io::stderr(), "{e}");
        }
        Err(e) => {
            let _ = writeln!(std::io::stderr(), "{e}");
            std::process::exit(1);
        }
    }
}
```

**On X11 this is not caught.** When the X server goes away, or another client kills
the app's connection (`xkill`, `xdotool windowkill`), Xlib prints "X connection to
:N broken" and exits the process with status 1 from inside the event loop, before
rinch hears of it: nothing is dropped, no cleanup runs and `try_run()` does not
return.

`rinch::RunError::DisplayLost` is the display going away;
`rinch::RunError::NoDisplay` there being no display to connect to;
`rinch::RunError::EventLoop` any other error of the event loop, or of building it.

**Before the loop runs.** The same holds when the event loop cannot be made: with no
display, or a compositor that went away while the app was starting, `run()` logs one
line and exits with status 1, and `try_run()` returns the error. Which of the two
display errors it is depends on whether the app ever connected:

- `NoDisplay` (`e.is_no_display()`): nothing to connect to. No `WAYLAND_DISPLAY`,
  `WAYLAND_SOCKET` or `DISPLAY` is set, or the one that is names no compositor or X
  server: a stale variable, a compositor not started yet, or **one that has already
  finished exiting before the app tried to connect** (Wayland reports every failed
  connect the same way, so a compositor restart can land here as well as in
  `DisplayLost`). With `prefer_x11(true)` it means neither backend had one. Linux
  only; elsewhere a loop that cannot be made is `EventLoop`.
- `DisplayLost` (`e.is_display_lost()`): the app connected and the connection
  broke, here before the loop ran (the compositor exited in the moment between). A
  desktop component restarts after it, as it does after the display going away
  later.

So `NoDisplay` is not proof that no display will come: a component that is
restarted with its session can retry it, more slowly or a bounded number of times,
rather than give up at once.

```rust
match App::windowless(daemon).try_run() {
    Ok(()) => {}
    Err(e) if e.is_display_lost() => std::process::exit(75), // restart now
    Err(e) if e.is_no_display() => std::process::exit(76),   // retry later, with a limit
    Err(_) => std::process::exit(1),
}
```

`RunError` is `#[non_exhaustive]`, so a `match` on it keeps a catch-all arm. Other
failures at startup (a window or a presentation surface that cannot be made) still
panic, as `run()`'s do.

### Who owns a window

A window belongs to the owner in scope when it is opened, exactly as a store does,
and closes when that owner goes:

| opened in | closes when |
|---|---|
| a component body | that component goes |
| a `for` row, an `if` or `match` branch | the row or branch goes |
| an event handler | the scope that built the handler goes: its component, or the row or branch its element is in |
| `main`, a menu or tray callback, or `rinch_core::reactive::unowned(\|\| …)` | it is closed |

A row's button that opens a details window closes it when the row is deleted:

```rust
for item in items.get() {
    div {
        key: item.id,
        {item.name.clone()}
        // Owned by this row: deleting the row closes the window.
        button { onclick: move || { open_window(details_props(&item), details(item.id)); }, "Details" }
        // Outlives the row: it stays open until it is closed.
        button { onclick: move || { rinch_core::reactive::unowned(|| open_window(details_props(&item), details(item.id))); }, "Pop out" }
    }
}
```

The same holds for everything a window's code creates. **A timer, an effect or a store
made by a window's code goes with that window's document**: when the window closes,
they stop. Work that must outlive a window is set up outside it, or under `unowned`.

### State shared between windows

- **Signals** are shared: an effect in one window that reads a signal another window
  writes runs in the same flush as the write.
- **Stores:** one created outside any window, or in the main window's content, is seen
  in every window. One created in a second window's content is that window's alone,
  and `use_store` there falls back to the app-wide one. So several panels can each
  `create_store(PanelState::new())` without colliding, and all read one
  `use_store::<ShellConfig>()`.
- **The theme** is the app's: `rinch::update_theme` restyles every open window, and a
  window opened afterwards is made with the theme current when it opens.
- **Viewport names** name one surface in the whole app, not one per window:
  `GameViewport { name: "main" }` in two windows would be one surface drawn by both.
  Give each window's viewports their own names (for example with an output's name in
  them).

### How a window closes, and when the app ends

A window closes when the user or the compositor asks (its `on_close_requested` is asked
first, except for a layer surface the compositor closed because its output went), when
the app calls `handle.close()` or `close_current_window()` from its code (no veto: the
app is deciding), or when its owner goes. Then its document is disposed (its effects,
handlers, stores and the windows it owns), its OS window goes, and `is_open()` turns
`false`.

When the app ends is `App::exit_when`:

- `ExitWhen::MainWindowCloses`, the default: closing the main window ends the app,
  whatever else is open. Every app written before #2416 behaves as it did.
- `ExitWhen::LastWindowCloses`: the other windows outlive the main one; the last close
  ends the app. With the main window gone, `WindowHandle::main()` and, outside any
  window's document, `WindowHandle::current()` answer `None`.
- `ExitWhen::Explicitly`: the app runs, with or without windows, until `rinch::exit()`.

`rinch::exit()` ends the app under any of them. It can be called from any thread, and
before the app runs: an exit asked for before `App::run` (by a thread that watches for
`SIGTERM`, started first) is kept, and the run then returns at once, `Ok(())` from
`App::try_run`, without connecting to the display or opening a window. One that arrives
while the run is connecting to the display ends it as soon as the app's component is
mounted, before any window is shown. This holds in an app that made a `RinchContext`
first (rendered offscreen, say), whether the exit came before the context or after it. One
asked for while a run is going ends that run; what it leaves unanswered when it ends is
dropped with it, so a second `exit()` racing the first does not end a later run. It takes a lock, so
it is not async-signal-safe: never call it from inside a signal handler itself, but from a
thread the handler wakes (signal-hook's `iterator::Signals`, for instance).

```rust,ignore
let mut signals = signal_hook::iterator::Signals::new([SIGTERM, SIGINT])?;
std::thread::spawn(move || {
    if signals.forever().next().is_some() {
        rinch::exit();
    }
});
App::new(app).try_run()?; // returns promptly if the signal came first
```

To keep a window's geometry across runs, persist [`current_window_restore()`](#bringing-the-window-back-as-it-was) (or `handle.restore()`) and give it back as `WindowProps` at the next start.

---

## Popup windows

A popup is a window the system places against an element of another window,
sized by its content: a menu from a 40 px panel, a tooltip above a bar, a
submenu. Unlike the menus and tooltips rinch draws inside a window, it can
leave its parent's surface. On Wayland it is an `xdg_popup` (#2552).

```rust
use std::rc::Rc;
use rinch::prelude::*;
use rinch::{Adjust, Dismissal, Placement, PopupAnchor, PopupProps};

#[component]
fn TrayButton() -> NodeHandle {
    let button: Signal<Option<NodeHandle>> = Signal::new(None);
    let menu: Signal<Option<WindowHandle>> = Signal::new(None);
    let open_menu = move || {
        // Open already: this press closes it (see "Closing" below).
        if menu.get().is_some_and(|m| m.is_open()) {
            return;
        }
        let Some(anchor) = button.get() else { return };
        let opened = open_popup(
            PopupProps {
                // The button across the bar's height: the menu never covers the bar.
                anchor: PopupAnchor::NodeAcross(anchor),
                placement: Placement::TOP_START, // above a bottom bar
                adjust: Adjust::BAR_MENU,
                offset: (0.0, -4.0),             // a 4 px gap
                on_dismissed: Some(Rc::new(|why: Dismissal| println!("{why:?}"))),
                ..PopupProps::default()
            },
            |__scope: &mut RenderScope| rsx! { div { class: "menu", "Open" "Quit" } },
        );
        match opened {
            Ok(handle) => menu.set(Some(handle)),
            // Not on this platform: draw the menu in the window instead.
            Err(e) => eprintln!("no popup: {e}"),
        }
    };
    rsx! { button { ref: button, onclick: open_menu, "Menu" } }
}
```

- **Where.** [`popups_supported()`](rinch::popups_supported) is `true` in a
  Wayland session. On X11, Windows and macOS (for now), on the web and on
  Android it is `false`, and `open_popup` answers `PopupError::Unsupported`:
  keep your in-window popup for those. `App::popup_windows(false)` turns
  popups off for the whole app.
- **A popup is a window.** It has its own document, built once from the
  content closure, and a [`WindowHandle`](rinch::WindowHandle):
  `is_open`, `close`, `is_popup`, `placement()` (where the system put it,
  relative to its parent, and whether it flipped; reactive) and
  `close_popup_chain()` (from a menu item: the whole menu, submenus
  included). It belongs to the owner in scope as an `open_window` window
  does, takes its parent's theme, and is drawn at its parent's scale from
  its first frame with the renderer the parent uses.
- **Rounded corners and shadows** need `transparent: true`: a popup is opaque
  by default, and an opaque window is white wherever its content paints
  nothing.
- **Its parent** is the anchor's window: a node's window for
  `PopupAnchor::Node`, the named window for `PopupAnchor::Rect` (the
  current one with `window: None`). A popup anchored in a popup is above it
  in the same **chain**: a submenu.
- **Its size** is its content's (the box rinch sizes, as in "A window sized
  by its content" above: pad the content, not `<body>`; avoid viewport
  units), up to `max_size`, by default its parent's output. With
  `Adjust::RESIZE_Y` the system may give it less height than it asked for
  (a menu taller than the space left); the content then scrolls.
- **Placement** is `side` and `align` ([`Placement`](rinch::Placement)
  constants such as `BOTTOM_START`, `TOP_START`, `RIGHT_START`), an
  `offset` in logical px, and what the system may do when it does not fit
  ([`Adjust`](rinch::Adjust), default flip and slide). The area a popup is
  kept inside is the compositor's: the work area on KWin, the whole output on
  sway and labwc. When a node anchor moves, the popup is placed again.
- **A menu from a bar.** Anchor it with `PopupAnchor::NodeAcross(button)`:
  the button's columns across the bar's whole height, so the menu opens past
  the bar's edge and never covers the bar (it follows the button, a resize
  and the zoom). Open it away from the edge (`TOP_START` from a bottom bar,
  `BOTTOM_START` from a top one) with `Adjust::BAR_MENU` (slide along the
  bar, flip only when better, made shorter with its content scrolling when
  taller than the space left). A `PopupAnchor::Rect` is in CSS px; the app's
  zoom is applied to it.
  A submenu goes `RIGHT_START` with a negative `offset.1` to line its first
  row up with its opener.

### Kinds: menus and tooltips

- **`PopupKind::Menu`** (the default) takes a grab: it needs a press in its
  parent chain to name, within the last 10 s (`popup::PRESS_RECENT`; a click,
  a key; `Err(NoUserInput)` with none, as from a timer at start-up or a D-Bus
  signal long after the last click), has the keyboard, and the system closes it on a press
  in another app. Calendars, volume sliders and other popups that take input
  are menus too for now; a kind of their own may come later. A menu cannot
  open on a tooltip (`Err(MenuOnTooltip)`).
- **`PopupKind::Tooltip`** takes no grab, never the keyboard, and no pointer
  input (an empty input region), so a tooltip that appears under a resting
  pointer leaves it with the element it describes. Nothing closes it but the
  app and its parent going.
- **One menu chain at a time.** A menu whose parent is neither the topmost
  menu nor the foot of the open chain closes the menus in its way
  (`Dismissal::Replaced`) and is made a turn later, once they are gone: moving
  from one tray item's menu to the next is close, then open.

### Closing

- A window's popups close before it, topmost first, whatever owns them: a
  bar closed (its output removed) closes its menu and submenus, each told
  `Dismissal::ParentClosed`.
- `on_dismissed` is told once why a popup went, for every cause but the
  app's own close (its handle's `close`, `close_popup_chain`, its owner
  going): `System` (the compositor dismissed it), `PressOutside { on_anchor }`,
  `Escape`, `ParentClosed`, `Replaced`, `Failed(..)`.
- **A press in any of the app's windows** outside the popups above it closes
  them (a press in a menu closes its submenus only). The press is delivered
  too, and the menus close at the end of its handling: the press's own
  handlers (rinch runs `onclick` on the press) still find the menu open, so a
  toggle button that returns when its menu is open closes it. `on_anchor`
  says the press was on the popup's anchor. **But** a toggle that is
  draggable (`draggable`, a drag source) gets its `onclick` on the release,
  after the press has closed the menu: it finds the menu closed and opens it
  again. Such a toggle remembers `PressOutside { on_anchor: true }` from
  `on_dismissed` and skips the next click.
- **Escape** closes the topmost menu.

### The keyboard

- While a menu is open, the keys that reach any window of its chain go to
  the topmost menu's document (on sway and labwc the compositor leaves them
  with the bar), and the app's menu shortcuts are held. The bar's loss of the
  keyboard to its menu (KWin) is not a blur of the bar.
- **A bar whose keyboard interactivity is `none`** gets no keys on sway and
  labwc, and so neither does its menu. `PopupProps::keyboard_via_parent`
  raises the bar to `exclusive` before the menu is made, waits for the
  keyboard to arrive (at most 300 ms), and puts the bar back when the chain
  closes; the compositor then gives the keyboard back to the window that had
  it (sway and labwc do; in a session with no other window sway leaves it on
  the bar). Leave it off on KWin, which gives a grabbing menu the keyboard by
  itself, and where raising leaves the bar holding the keyboard. It is never
  done while a menu is open. A menu closed while it waits puts the bar back
  too. A submenu opened in the same handler as its menu, while that menu
  still waits for the keyboard, cannot be made (its parent has no window
  yet): it closes at once, told `Dismissal::Failed`. Open submenus from the
  menu's own handlers.
- A window's loss of the keyboard while its chain has a menu open is held,
  and told (a blur) once the chain closes, unless the keyboard came back
  first.

### Testing popups

`rinch::testing` drives popups as it drives child windows: `open_popup` in a
`TestApp` opens one (the harness stands in a Wayland compositor), it is in
`app.windows()`, sized by its content, and `app.window(handle)` drives it.
A click in the app or a child closes the menus above it, `key_down` goes to
the topmost menu, a child closed by the system closes its popups first, and
`app.dismiss_popup_by_system(handle)` plays the compositor's dismissal.

### Performance lines

Under `RINCH_PERF`, a popup's lines carry its window id, and two more lines
say what it is and when it first showed:
`[PERF] window 5 popup: kind=menu parent=2` and

```text
[PERF] window 5 first frame: 6.1 ms after open_popup (queued 0.1, mount 4.3, measure 0.0, create 0.2, renderer 0.0, size 0.1, to frame 0.1, paint 1.2)
```

The steps say where the time went: `queued` until the event loop made the
popup (a `keyboard_via_parent` menu's wait for the keyboard included),
`mount` its document built and laid out, `measure` its content's size,
`create` its OS window, `renderer` its GPU renderer (0 on the software
renderer), `size` its first size handled, `to frame` until its first redraw,
and `paint` the frame painted and presented.

### What opening a popup costs

In a release build a menu shows in about 4–8 ms on the software renderer and
7–19 ms on a GPU (Vello on RADV), from `open_popup` to its first presented
frame, the first menu of a process included, and the same after the app has
been idle (measured on sway and KWin). On a software Vulkan driver (llvmpipe)
the first popup of each depth takes 60–100 ms to build its renderer, and the
ones after it about 10 ms: rinch's own software renderer is the better choice
there. Two things make that so:

- **The system's generic fonts are looked up after the first frame**, on a
  thread of their own. Text with a glyph its fonts' first families lack (a
  menu's `✓`) otherwise looked them up one by one on the UI thread the first
  time: a panel's first menu took 80–560 ms. `App::font_warmup` chooses
  when: `FontWarmup::AfterFirstFrame` (the default), `AtStart` or `Off`.
  Choose `AtStart` for an app whose first text comes late and must show at
  once: a launcher that starts hidden and is summoned by a key, or a
  notification daemon with no window until its first notification. It
  starts as the app starts, window or not, and makes the font scan itself
  if no document has (the first document may then wait for it). It costs 250–670 ms of one core once, after the first
  frame (a host with 578 font families), and about 1 MB of memory kept; an
  app with no text pays it too (the font scan is made for its first
  document), and a windowless app, which shows no frame, never runs it
  unless it asks for `AtStart`.
  Under `RINCH_PERF` it says when it is done:
  `[PERF] font warm-up: 249 families in 510.8 ms (look-ups 248.0 ms, longest 2.3 ms, thread CPU 248.7 ms)`;
  `longest` is about the longest a window's own text waited for it.
- **A closed popup's GPU renderer is the next popup's.** Building one is
  most of what a GPU window costs (5 ms on RADV, far more on a software
  Vulkan driver such as llvmpipe). Up to three are kept
  (`App::popup_renderers_kept(n)`; `0` keeps none), so a menu with a
  submenu three deep reopens with none built. Each kept one holds about
  8 MB of GPU memory (GTT on RADV) and no measurable process memory; they
  go once the popups' idle period (`WindowProps::idle_trim`, 2 s by
  default) has passed with none closed, and when the app ends. Under
  `RINCH_PERF` that prints `[PERF] popup renderers trimmed: 2`.

A debug build is several times slower: measure popups in release.

## Rendering Backends

Rinch has two rendering backends. Every `desktop` (or `windowing`) build carries the software one; the `gpu` (or `gpu-renderer`) feature adds the GPU one beside it, and such a build chooses between them **at run time**, when the window opens. **`gpu` is one of rinch's default features**, so a plain `rinch = "…"` dependency carries both renderers and presents on the GPU, falling back to software when the GPU will not start.

| Dependency | Renderers it carries |
|------------|----------------------|
| `rinch = "…"` (the defaults: `desktop` and `gpu`) | GPU and software, chosen at run time |
| `default-features = false, features = ["desktop"]` | Software only |
| `default-features = false, features = ["windowing", "gpu-renderer"]` | GPU and software, chosen at run time, no native menus |
| `default-features = false, features = ["windowing"]` | Software only, no native menus |

A software-only build has to turn the defaults off: `features = ["desktop"]`
alone adds to the defaults, and still carries the GPU renderer. Inside this
repository's workspace the `rinch` dependency is already declared with
`default-features = false`, so a member that writes `workspace = true,
features = ["desktop"]` is software only, and names `"gpu"` to get the GPU
renderer.

**Why leave the GPU renderer out.** A small tool (a tray helper, a dialog, a
panel) gains little from it and pays for it: it makes a release binary about
8 MB larger (39.3 MB against 31.4 MB, stripped, for a hello-world window) and
its release build about 276 s (four and a half minutes) longer than the
software-only build's (both measured on `hello-rinch-dom`), and at run time opening a GPU device costs startup time and GPU
and driver memory that the software renderer does not. Without rebuilding, `RINCH_RENDERER=software` or
`App::renderer(Renderer::Software)` keeps a GPU build off the GPU (below), but
the GPU renderer is still compiled in.

`windowing` is `desktop` without the native menus, and `gpu-renderer` is the
GPU renderer on it; `gpu` is `desktop` and `gpu-renderer` together (see
[Menus → Without native menus](menus.md#without-native-menus)).

### GPU (`features = ["gpu"]`, the default)

Windows are rendered using Vello, a GPU-accelerated 2D graphics library via wgpu. This provides:

- Smooth animations
- High-quality text rendering
- Efficient GPU-accelerated repaints
- Cross-platform consistency (Vulkan, Metal, DX12, WebGPU)

### Software (always available on desktop)

Windows are rendered using tiny-skia (CPU rasterizer) and presented via softbuffer. It is the only renderer of a build without the GPU renderer (`gpu` or `gpu-renderer`), and the fallback of a build with it. This provides:

- No GPU required — works in headless, CI, containers, SSH sessions
- Full rendering fidelity (same visual output as the GPU renderer)
- Dirty region caching — only changed areas are repainted for fast incremental updates
- Subtree pruning — nodes outside the dirty region are skipped during paint

### Choosing the renderer at run time

On a `gpu` (or `gpu-renderer`) build, `App::renderer` picks which renderer presents the window:

```rust
use rinch::prelude::*;

App::new(app)
    .renderer(Renderer::Auto) // the default
    .run();
```

| `Renderer` | What it does |
|------------|--------------|
| `Auto` (default) | Presents on the GPU. When the GPU will not start (no adapter, no surface, no device, or a validation error or a lost device while setting them up), or the only adapter that can present is a software driver, logs a warning and presents with the software renderer instead |
| `Gpu` | Presents on the GPU, on whatever adapter can present (a software driver included), and panics when the GPU will not start |
| `Software` | Presents with the software renderer without touching the GPU |

On a build without `gpu` or `gpu-renderer` there is only the software renderer, whatever you choose; asking for `Renderer::Gpu` there logs a warning.

**Under `Auto`, a software GPU driver counts as no GPU.** Where the GPU cannot present (a headless compositor rendering with pixman, a VM without GPU passthrough, Windows with no GPU driver), the only adapter wgpu can offer is a software driver: Mesa's lavapipe (`llvmpipe`), or Windows' WARP. It runs the GPU renderer on the CPU, at many times the cost of rinch's own software renderer: for a small panel under headless sway, about 4.8 s of CPU and 380 MB to its first frames against under 0.5 s and 90 MB. So `Auto` declines such an adapter as soon as wgpu offers it, before it creates a device, and presents with the software renderer, saying so in the log. What follows is what follows any software fallback: GPU frames (`RenderSurface::set_gpu_render_callback`) do not run, the surface's pixel callback runs if it has one, and `gpu_handle()` is `None`. To use the software driver anyway, ask for the GPU: `Renderer::Gpu`, or `RINCH_RENDERER=gpu` — which is what a test or CI job that runs on lavapipe and needs GPU frames must set. An app that configured the device (`App::gpu_config`, `App::external_gpu`) always uses it.

**`RINCH_RENDERER` overrides the app's choice**, so a user can force a renderer without a rebuild:

```bash
RINCH_RENDERER=cpu ./my-app      # software
RINCH_RENDERER=gpu ./my-app      # GPU, panic if it will not start
```

It accepts `auto`, `gpu`, `software`, and `cpu` (an alias of `software`), trimmed and in any case. An empty value is ignored, and any other value is logged as a warning and ignored, so the app's own choice applies.

**The log names the GPU adapter.** When the GPU renderer starts, rinch logs at `info` the adapter's name, driver, driver info, device type and backend. When the device type is `Cpu` (a software Vulkan driver such as lavapipe, which is what is left where the GPU cannot present: a headless compositor, a VM without GPU passthrough), it also logs a warning, because such a driver costs far more than rinch's own software renderer; `RINCH_RENDERER=software` selects that.

**An app that configures the GPU device itself always presents on the GPU.** `App::gpu_config` and `App::external_gpu` exist so the app can build its own pipelines on rinch's device (see [Game Engine Integration](game-engine.md)), and that app needs the device `gpu_handle()` hands it. So for such an app:

- there is no fallback: a GPU that will not start panics at startup, even under `Renderer::Auto`;
- a `Software` choice, whether from `App::renderer` or from a user's `RINCH_RENDERER=cpu`, is logged as a warning and ignored.

Everywhere else, `gpu_handle()` returns `None` for the whole session while the software renderer presents, so code that reads it should handle `None`.

### Which GPU

On a machine with more than one GPU, the GPU renderer uses **the system's GPU**, the one the desktop itself is drawn with, as a browser does. On a hybrid laptop that is the integrated GPU, so a rinch window doesn't wake the discrete GPU or keep it awake while the window is open. On a desktop whose discrete GPU drives the display, it is the discrete GPU. On Linux the choice follows Mesa (the compositor's GPU, or the one `DRI_PRIME` names), and on Windows it usually follows the GPU setting under Settings › Display › Graphics. On macOS it is the integrated GPU. A software driver such as lavapipe is used only when there is no hardware GPU.

An app that wants a particular kind of GPU asks for it:

```rust
App::new(app)
    .gpu_preference(GpuPreference::HighPerformance) // the discrete GPU
    .run();
```

`GpuPreference::LowPower` asks for the integrated GPU, and `GpuPreference::System` is the default. The `RINCH_GPU_PREFERENCE` environment variable (`system`, `low-power`, `high-performance`; also `low`/`integrated` and `high`/`discrete`) overrides the app's choice. Unlike `App::gpu_config`, this doesn't count as configuring the device: `Renderer::Auto` still falls back to software, and `RINCH_RENDERER` still applies. A device the app supplies with `App::external_gpu` is used as it is. In the browser, `rinch::web_gpu::set_gpu_preference` passes the choice to WebGPU as a hint, and by default rinch passes none.

### GPU antialiasing

The GPU renderer antialiases every shape, image edge and glyph with **area coverage** (`GpuAntialiasing::Area`, Vello's `AaConfig::Area`), which gives an edge any of about 240 levels and is the cheapest mode Vello has. Until issue #2286 the desktop window and the embed overlay drew with 16-sample MSAA, which gives an edge at most 15 levels between ground and ink; on lavapipe a full page of 13px text took 37.7 ms with it and 24.8 ms with area coverage, and on a phone GPU MSAA cost 3.5 times as much for the whole frame (Android always drew with area coverage).

MSAA stays available as an escape hatch:

```rust
use rinch::prelude::*;

App::new(app).gpu_antialiasing(GpuAntialiasing::Msaa16).run();
```

```bash
RINCH_GPU_AA=msaa16 ./my-app      # area, msaa8 or msaa16; overrides the app
```

Area coverage adds up a path's signed area in each pixel, so where one path overlaps itself (a self-crossing stroke, overlapping contours in a variable font) an edge pixel is shaded by the sum of the overlaps, where MSAA counts the samples their union covers. That is the case for choosing MSAA. It does not help seams between separate shapes that abut: the GPU renderer blends each shape with its own coverage in either mode, and such seams look about the same under area coverage, MSAA and the software renderer. The mode is fixed when the first GPU renderer is made: an embedding host calls `rinch::set_gpu_antialiasing` before it creates its `RinchOverlayRenderer`, and a later call is logged and ignored. The software renderer and Android ignore the setting.

### GPU shader compile threads

A GPU renderer compiles its shaders when it is created. The compile runs on at most 4 threads (one on macOS). After it, rinch hands the memory the compilers freed back to the system. A start with a cold driver shader cache, the first start after a driver update, then keeps about 14 MB, where Vello's default of one thread per core kept about 50 MB on a 24-core machine. Each start pays about 0.1 s more for this. With a warm cache the thread count makes no measurable difference. To choose the count:

```rust
use rinch::prelude::*;
use std::num::NonZeroUsize;

App::new(app).gpu_init_threads(NonZeroUsize::new(8).unwrap()).run();
```

```bash
RINCH_GPU_INIT_THREADS=1 ./my-app   # overrides the app
```

An embedding host calls `rinch::set_gpu_init_threads` before it creates its overlay renderer.

### GPU frames in flight

The GPU renderer lets at most two frames be in flight on the GPU: before a frame's GPU work starts, it waits until every earlier frame but the last has finished. The CPU still encodes a frame while the GPU draws the one before. More overlap is not free: wgpu keeps every command encoder it has made for the life of the device, and the driver keeps each one's memory at the largest frame it held. On Mesa's RADV that is 1.3 to 4 MB per encoder, and a frame uses three or four of them, so a window whose frames once piled up (a slow GPU, a present that was held while the app kept rendering) kept that memory for good. To choose the limit:

```rust
use rinch::prelude::*;

App::new(app).gpu_frames_in_flight(1).run(); // least memory: each frame waits for the last
```

```bash
RINCH_GPU_FRAMES_IN_FLIGHT=3 ./my-app   # overrides the app; 0 is no limit
```

The embed API's `RinchOverlayRenderer::render` keeps the same limit, and since its wait is on a submission made after the host's own work, it holds the host's frames in flight to it too (see the game-engine guide); a host sets it with `rinch::set_gpu_frames_in_flight`, which takes effect from the next frame. It is one setting for the whole process. The software renderer has no GPU frames and ignores it.

### Vsync on and off

The GPU renderer presents with vsync on: each frame waits for the display's next refresh, so on a 60 Hz panel frame-to-frame times never read below 16.7 ms, however cheap the frame. To see what a frame costs — profiling, a benchmark, comparing against another engine — or to offer it as a player setting, turn vsync off, at startup or while the app runs:

```rust
use rinch::prelude::*;

App::new(app).vsync(false).run(); // start with vsync off

// Later, from a handler (or any thread):
let honoured: Presentation = set_vsync(true);
```

`set_vsync` answers what the window's surface does with the request, worked out from the present modes the surface offers:

| `Presentation` | Meaning |
|---|---|
| `Vsync` | Paced to the refresh (`Fifo`, or `FifoRelaxed` where offered). Vsync on, or off on a surface with no uncapped mode |
| `Immediate` | Uncapped; a frame goes to the display as soon as it is drawn, and may tear |
| `Mailbox` | Uncapped without tearing: the display shows the newest frame at each refresh. Used when the surface has no `Immediate` |
| `Pending` | No window renderer yet (before the event loop, or while the window is hidden); the setting is stored and the window takes it |
| `Unsupported` | Nothing to switch: the software renderer, the web, Android |

`rinch::window::presentation()` reads the same answer reactively, and `rinch::window::vsync()` whether vsync is asked for (also reactive), so a settings toggle can show both and grey itself out on `Unsupported`. Both are for the UI thread: `presentation()` read on another thread stays `Pending` (keep what `set_vsync` returned there), and a `set_vsync` made on another thread reaches the UI thread's readers when the shell applies it, on the event loop's next turn.

**Vsync off does not make an idle window spin.** rinch draws a frame when something asks for one — a continuous `RenderSurface`, a running animation or transition, a texture source's new frame, input — and with vsync off those frames follow each other as fast as they can be drawn. A window with nothing to draw still sleeps.

The setting applies to the main window's surface and to the DevTools window's, and a window re-created by hide/show takes it. **The software renderer ignores it**: softbuffer has no present mode, and an app's frames are paced to the display: on Wayland by the compositor's frame callbacks, on X11, Windows and macOS by the refresh rate of the window's monitor (60 Hz when it reports none). A running animation therefore draws once per refresh, not as fast as the CPU allows (a `RenderSurface` asking for its own repaints is not held), and a window the platform reports hidden draws nothing until it is shown again: macOS reports it, X11 only without a compositing window manager. The `gpu-device-config` example's `RINCH_GPU_MODE=frames` shows the frame time with a vsync button; `RINCH_MEASURE_FRAMES=300` makes it print a summary of each mode and exit.

**Windows the compositor is not showing (Wayland, #2669).** With vsync on, a GPU present on Wayland can wait for the compositor's go-ahead for the previous frame, which a compositor sends only while it shows the window: a layer surface hidden under another, a window on a workspace that is not shown, on some compositors a minimised one. rinch therefore waits for that go-ahead itself (a `wl_surface.frame` callback) before presenting again, without blocking: the hidden window simply stops drawing, picks up again when it is shown (at its current size), and the app's other windows run on. Where the compositor offers `wp_fifo_v1` (KWin) the driver paces vsync with it and a hidden window cannot stall, so rinch does not add its own wait there. `App::wayland_frame_pacing(WaylandFramePacing::On | Off | Auto)` or `RINCH_WAYLAND_FRAME_PACING=on|off|auto` (over the app's choice) forces it; `Auto` is the default. Vsync off and other platforms are not affected; the software renderer is paced as described above.
