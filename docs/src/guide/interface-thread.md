# The Interface on Its Own Thread

Normally everything a window does shares the process's main thread: answering the desktop, handling
events, running your handlers and effects, laying out and painting. A handler that takes two seconds
stops all of it, and the desktop soon says the app does not respond.

An app can run its interface on a thread of its own instead (on the desktop; [untested on Windows and
macOS](#windows-and-macos)):

```rust
fn main() {
    rinch::run_on_interface_thread(|| App::new(app).title("Editor").size(1200, 800));
}
```

Then, while the interface is slow or even stuck for good:

- the window still answers the desktop, and can be moved and resized;
- the picture of a `GameViewport` or a `RenderSurface` that your own thread
  [publishes](game-engine.md#two-or-three-textures-from-your-own-thread), or submits through a
  `SurfaceWriter`, or that a [surface
  worker](game-engine.md#a-surface-on-its-own-thread-desktop-and-web-surface_worker) draws, goes on at the display's
  rate, with the interface around and over it as it was last painted (GPU renderer; it implies
  [`presenter_thread`](game-engine.md#while-the-interface-is-busy-presenter_thread));
- a [raw input handler](game-engine.md#raw-input-one-ordered-stream) hears the mouse and keyboard at
  once, and the pointer lock is taken and released at once.

What does not go on is the interface: its text, hover, animations, ordinary event handlers,
render callbacks (`set_render_callback`, `set_gpu_render_callback`), a `Video`, whose player hands
over its frames on the interface thread, and a surface that the interface has to draw
([ask its `status()`](game-engine.md#while-the-interface-is-busy-presenter_thread)).

**When to use it.** For an app with a live picture beside the interface: a game or an engine's editor,
a 3D or video view driven by its own thread. An app that is only interface gains little: move the slow
work to a [background worker](workers.md) instead, which keeps the interface itself quick.

`App::run` is unchanged, and an app that does not call this behaves as it always did.

## What must move

`run_on_interface_thread` must be called on the process's main thread. Its closure runs on the new
thread, so the component, menus, signals and `Rc`s need not be `Send`, but they must be **made there**:

```rust
fn main() {
    // Plain data may be read here and moved in.
    let config = load_config();

    rinch::run_on_interface_thread(move || {
        // Signals, stores, menus and the theme are made here.
        let dark = Signal::new(config.dark);
        App::new(move |scope: &mut RenderScope| {
            // What lives as long as the app is made in the component and
            // kept by its scope.
            let tray = build_tray(dark);
            scope.on_cleanup(move || drop(tray));
            editor(scope, dark)
        })
        .title("Editor")
    });
}
```

- **A signal made in `main`** belongs to the main thread, which is not the interface's any more:
  reading it in the component panics. Make it inside the closure.
- **What `main` kept in a variable for the whole run** (a tray icon, a hotkey, a window handle) would
  be dropped when the closure returns, which is before the app starts. Keep it in the component's scope.
- **Per-thread settings**, such as `rinch::setup_theme_css`, are made in the closure too.
- **`run_on_main_thread` still means the interface's thread**, and so does `Signal::send`. Neither
  reaches the process's main thread, which is rinch's own now.
- **Code that must run on the process's main thread** cannot run in such an app.

`try_run_on_interface_thread` returns the error `run_on_interface_thread` would exit with. A panic on
the interface's thread is resumed on the main thread, so the process ends as it would have.

## When the interface is stuck: `on_unresponsive`

The desktop cannot tell that the interface is stuck, because the window still answers. So rinch
watches the one thing a user does then: closing the window. If they ask again, 5 seconds or more after
a request the interface has not answered, rinch calls your handler:

```rust
App::new(app).on_unresponsive(|| {
    save_emergency_copy();
    rinch::Unresponsive::Exit
})
```

- `Unresponsive::Exit`, also the default without a handler, ends the process with status 1. Threads
  that present stop first (2 seconds at most), then the windows go. **Nothing else is cleaned up**: no
  destructors and no `atexit` handlers run, and what the interface had not saved is lost.
- `Unresponsive::Wait` goes on; the next request 5 seconds later asks again.

The handler runs on a thread of its own and may take its time, but must return: until it does, further
close requests change nothing. If the interface has answered meanwhile, `Exit` is not carried out. It cannot read signals or the document,
which belong to the stuck interface: share what it needs through an `Arc<Mutex<_>>`.

A file or message dialog that blocks its caller (`pick_file`, `confirm`, …) is not a stuck interface:
while one is open, close requests are not counted, and raw surfaces get no presses or keys. The
interface answers nothing meanwhile, though, so prefer the `_async` ones.

## Windows and macOS

**Untested there.** The code is written from the systems' documentation and checked by the compiler and
by tests of its logic on Linux; no app has run with it on either. Try yours before you ship it, and keep
`App::run` where you cannot.

What differs, by design:

- **macOS, software renderer**: each frame is copied and shown by the process's main thread, the only one
  that may draw on a view. A frame is skipped when a newer one is ready.
- **macOS, quitting from the application menu or the Dock** ends the event loop at once, with no close
  request. With a stuck interface the app waits 5 seconds for it, then ends, and `on_unresponsive` is not
  asked.
- **macOS, a window drag** (`drag_window`, a borderless window's title bar) starts when the interface gets
  to the press; if the button is up by then, there is none.
- **macOS, message dialogs that block** (`confirm`, `ask`, `show`) are the system's own notices, not tied to
  a window of the app, so that they do not stop the main thread.
- **Windows, a precision touchpad**: scrolling while a window is moved or resized by its frame arrives when
  that ends, as with `App::run`.

As with `App::run`, there are no screen readers and no popups in windows of their own there.

## Not supported yet

- **Wayland layer surfaces on the GPU renderer** (`wayland_layer`, and overlay windows that would
  become one). A main window that is one ends the run with `RunError::Unsupported`; one opened later
  is not made, its `on_closed` runs and an error is logged; an ordinary window stays ordinary.
  `window_roles().layer_shell` is `false`. The software renderer has them:
  `App::renderer(Renderer::Software)`, in an app without `gpu_config` or `external_gpu`. Otherwise an
  overlay can be an ordinary window with `wayland_layer_shell: Some(false)`, or the app can use
  `App::prefer_x11(true)`.
- **DevTools and the debug server** run on the interface's thread, and do not answer while it is stuck.

The limit on layer surfaces asks which renderer the app *would* try, so `Renderer::Auto` counts as the
GPU on every machine, also on one where it falls back to software.

Everything else around a window works as with `App::run`: popups in windows of their own (`open_popup`,
on Wayland), input methods, screen readers (Linux and the BSDs), dropped files,
activation tokens, the tray and global hotkeys. (As with `App::run`,
`a11y` does not work yet in a build that also has `system-tray` or `file-dialogs`.) Their callbacks run on the interface's thread, so they
wait while it is stuck; a file dropped on a stuck window reaches the app when it runs again.

**The software renderer** works, but has no presenter: its picture waits for the interface, and only
the desktop's questions and raw input do not. On Wayland its frames are paced by the monitor's refresh
interval rather than by the compositor's frame callbacks, so a frame can now and then be shown one
refresh late, and a window that is out of sight goes on drawing its animations.

`cargo run -p gpu-surface -- --interface-thread --raw-input --stuck` shows an interface stuck for good
under a picture that goes on. `cargo run -p ui-zoo-desktop -- --interface-thread` is the whole
component showcase.
