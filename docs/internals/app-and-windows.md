# App entry, fonts, windows and overlays

Read this page when your task touches: App builder, app fonts, Wayland app_id, transparent/borderless windows, overlay windows, hide/show, window control.

Which thread will own the window, its surface and its presents (#3893, #3894): `docs/design/interface-threads.md`. Built: the thread that presents, `App::presenter_thread` (`game-engine.md`, "The presenter thread"), and the interface on its own, `run_on_interface_thread` ("The interface thread" below; on Windows and macOS never run).

Moved verbatim from `CLAUDE.md` on 2026-10-22 (the index there points here). New mechanism notes for this area go on this page, not in `CLAUDE.md`. A code comment that cites a `CLAUDE.md` section by name means a section now on one of these pages: `grep -rn '<name>' docs/internals/`.

## Application Entry Point

**`App` is the entry point** (issue #493). Every startup option is one method and
they all compose. Theme and component CSS load automatically when those features
are enabled, so components work out of the box even with no `.theme(...)`:

```rust
use rinch::prelude::*;

#[component]
fn app() -> NodeHandle {
    let count = Signal::new(0);
    rsx! {
        div {
            p { "Count: " {|| count.get().to_string()} }
            button { onclick: move || count.update(|n| *n += 1), "+" }
        }
    }
}

fn main() {
    App::new(app).title("My App").size(800, 600).run();
}
```

| Method | Purpose |
|--------|---------|
| `App::new(component)` | Start configuring around the root component |
| `.title(title)` / `.size(w, h)` | Window title and initial logical size |
| `.theme(ThemeProviderProps)` | Colors, radius, dark mode |
| `.fonts(&[AppFont])` | Typefaces the build carries, `'static` or owned (`AppFont::from_data`; issues #286, #2101) |
| `.menu(Vec<(&str, Menu)>)` | Native menu bar |
| `.window_props(WindowProps)` | Borderless, transparent, icon, `app_id`, `on_close_requested`, … |
| `.renderer(Renderer)` | `Auto` (GPU, falling back to software), `Gpu` or `Software`; `RINCH_RENDERER` overrides it |
| `.gpu_config(RinchGpuConfig)` / `.external_gpu(ExternalGpu)` | GPU device (`gpu-renderer` feature, which `gpu` implies) |
| `.vsync(bool)` | Start with vsync on (default) or off (#2095; `rinch::window::set_vsync` at run time) |
| `.run()` | Start on desktop; runs until the event loop exits |
| `.run_android(android_app)` | Start on Android (`android` feature, Android target) |
| `rinch_web::AppExt::run()` | Start in the browser (`wasm32`, #1769) |

`.title()` / `.size()` are applied **over** `.window_props()` in either call
order, so an explicit title is never silently lost to a later `window_props`.
Everything else comes from `props`. Nothing runs until a terminal method.

```rust
fn main() {
    let theme = ThemeProviderProps {
        primary_color: Some("cyan".into()),
        default_radius: Some("md".into()),
        dark_mode: false,
        ..Default::default()
    };
    App::new(app)
        .title("My App")
        .size(800, 600)
        .theme(theme)
        .run();
}
```

**`App` also builds for `wasm32`** (#1769): the `app_builder` module and its
re-exports are gated `any(desktop, android on Android, target_arch = "wasm32")`,
and `rinch_web::AppExt::run` runs a builder chain in the browser, so a
cross-platform app writes one chain and imports
`#[cfg(target_arch = "wasm32")] use rinch_web::AppExt as _;`. rinch cannot call
rinch-web (rinch-web depends on rinch), so the web terminal method lives in
rinch-web and reads the builder through `App::into_web_parts` (doc-hidden,
pure; pinned by `app_builder::tests::web_parts_*`): the theme (installed as by
`mount`), the menus (`mount_with_menu_bar` when set, else `mount`) and the title
(`.title()`, else a `window_props` title that is not `WindowProps::default()`'s,
written to `document.title`; with neither the page keeps its own `<title>`).
`.menu()` is therefore no longer `windowing`-gated (an Android build has it too,
and `run_android` warns). The menu bar is a **compile-time** choice on the web:
`App<F, M = NoMenuBar>`, and on `wasm32` only `.menu()` returns
`App<F, WithMenuBar>` (elsewhere it returns `Self`, so desktop code is
unchanged); `AppExt` is implemented once per state, so an app with no menu does
not link `mount_with_menu_bar` (paint-web release wasm, pre-wasm-opt: a runtime
branch cost +93 KB over main). `.image_scheme()` registers when called, on both targets; `.size()` and the
rest of `.window_props()` have no web effect. `.fonts()` exists on every target and a web mount ignores the faces
(`WebParts::fonts`): `rinch::font` is ungated because `GenericFamily` is named
from `parlance` directly — the very type fontique re-exports, so nothing
changes for an `AppFont` user — and parlance builds for wasm with no
dependencies. The GPU and desktop-only methods do not exist there.
Pins: `rinch-web/tests/it/document/app_ext_1769.rs`, `app_ext_menu_1769.rs` (Chrome 155).

The seven `run_*` functions (`run`, `run_with_theme`, `run_with_menu`,
`run_with_window_props`, `run_with_window_props_and_menu`, `run_with_gpu_config`,
`run_with_external_device`) and the two Android ones (`run_android`,
`run_android_with_theme`) are now **`#[deprecated]` shims over `App`**, and each
deprecation note names its builder chain. Behaviour is unchanged with one
deliberate exception: unifying the startup paths also unified the Linux
**Wayland `app_id`**, which is now derived per application from the executable
name instead of the shared constant `"rinch-app"` (an explicit
`WindowProps::app_id` still wins). Every non-Linux platform is untouched. See
**Window identity on Wayland** below.
They exist because none of them could express its own combinations:
`run_with_menu` took no window props, `run_with_window_props` took no menu
without a second function, and neither could take whatever landed next.

### App-bundled fonts (`.fonts`)

`App::fonts(&[AppFont])` registers typefaces the build carries, before the
first layout pass — which is the whole reason it is a builder method and not a
function you call beforehand: a face that arrives after the first measurement
cannot un-measure it, so the first frame renders in a fallback and reflows.
Applies on Android too (the platform that needs it most), and it is the one
configuration method besides `.theme()` that does. A second `.fonts()` call
**appends**, unlike `.title()` / `.menu()`, which replace.

**A face is reachable by its own family name, and by nothing else, unless it
asks.** Registering `Newsreader.ttf` answers `font-family: Newsreader`
immediately. A *generic* — `serif`, `sans-serif`, `monospace`, `system-ui` — is
not the name of anything; it is a slot the platform fills, and a bundled face is
in one only by declaring it: `AppFont::serif/sans_serif/monospace(bytes)`, or a
struct literal over `generics` for the rest. Since essentially every real stack
ends in a generic, a face that claims none will usually not be picked at all.

**A claim is a prepend, not an append** (`rinch_dom::fonts::claim_generic_families`).
The #322 Android repair fills an empty generic slot by *appending* a platform
family into the collection's own list, at context construction, before any app
font can register — so an appended claim would sit behind it and silently lose,
on Android only. What was in the slot stays behind the claim, so a character the
declared face lacks still falls through to the platform's entry.

**`AppFont::script_fallback` is off by default and should stay off wherever the
platform has fonts.** fontique resolves a script's fallback from the app's own
list first and the platform's second — as an alternative, not a chain — so an
entry there *replaces* that script's platform fallback. Measured, not argued:
with it set on a Latin face, `漢字` in a stack headed by that face resolves to
the bundled face at **glyph 0** (`.notdef`), where without it the platform's CJK
face answers with real glyphs. It is on for `RinchApp::register_font_data`, the
wasm/embed front door, because wasm has no system fonts and a last-resort face
is the only thing that renders a character the author did not name a font for.

**`register_font_data` claims no generic** (#2102). It used to claim
`sans-serif` and `system-ui` for every face, so the last face registered won
them. It now fills only an *empty* slot of the face's own class
(`rinch_dom::fonts::fill_empty_generics`; the classification is on the
platform page, "Registered font data fills only empty generic slots"). The
registration is kept as a `PendingFont { font, fill_empty_generics }` so the
mount replays the same policy onto the document's context that the hit-test
context got.

**Faces registered while the app runs: `rinch::font::register_font`** (#3042).
The `RinchApp` that owns the font contexts belongs to the desktop shell, so
component code cannot call `register_app_font` itself. `register_font` (UI
thread only, like `set_zoom`) hands the face to
`shell/rinch_runtime/registered_fonts.rs`, which queues it on a thread-local
and decides from what will drain the native event queue (`Drainer`, #3015)
whether to wake anything:

- **A runtime is running** (`Drainer::Runtime`), or a `TestApp` is live on the
  thread: the face is queued, and the first face of a run sends
  `RinchNativeEvent::RegisterFonts`; faces queued behind it ride the same
  event, so a run of registrations costs one event. The runtime's turn
  (`RinchRuntime::register_queued_fonts`) takes the queue, registers the faces
  on every open window's app (`roles()`: main, DevTools, others), asks each OS
  window for a redraw, and appends them to `RinchRuntime::fonts`, which
  `new_other_window` makes later windows with. The registration's root-dirty
  mark (#2749) is what makes that frame re-shape text already drawn in a
  fallback. `TestApp` serves the event in `serve_window_requests`
  (`testing/registered_fonts.rs`): its window and its open children register
  the faces, and its `fonts` keep them for children opened later.
  `TestApp::mount` takes the queue after the builder's `fonts`, as `with_app`
  does, so a face registered before the mount reaches its window.
- **The event is the app's, and only a wake.** `handle_native_event` serves
  `RegisterFonts` before `role_for`, like `OpenWindow` and `Exit`, and
  `TestApp` before its child routing: a windowless app's tray or menu callback
  (`Sender(None)`), a call after the main window closed, or one from a window
  that closed before the turn has no window to route to, and the event used to
  be ignored ("not open") or handed to a child that dropped it. Since the next
  face sends an event only when the queue goes from empty to one, that left
  every later face queued for good. Now, besides, every turn
  (`run_native_events`) and every `TestApp` serve takes the queue whatever
  became of the event, so no lost or misrouted event can leave it stuck: the
  next turn of any kind registers the faces and empties the queue, and the
  face after that wakes the loop again.
- **No runtime yet** (`Drainer::Coming`, an app's `main`): the face is queued
  and no event is sent, so calls in `main` keep none of the queue's
  `KEPT_BEFORE_RUN` places. `RinchRuntime::with_app` takes the queue after the
  build's own `.fonts()`, so a face registered in `main` reaches the first
  frame.
- **An embed host** (`Drainer::EmbedHost`): nothing will ever take the face,
  so it is dropped (debug log) rather than kept; the host registers with
  `RinchContext::register_app_font`. Faces queued before the process turned
  out to be one (in `main`, before its first `RinchContext`) are dropped when
  it does (`wake::note_embed_host`), and so are any queued after the last turn
  of a run that ends in one (`run_unless_exit_asked`'s `RunEnds`), as the
  window requests kept for a runtime are. A run that ends with no
  context made keeps them for the next run's runtime, which takes them as it
  is made. When a desktop runtime is made after faces were dropped this way
  (an app that made a `RinchContext` in `main` before `App::run`),
  `RinchRuntime::with_app` logs one `warn` with the count
  (`registered_fonts::warn_dropped`); a plain embed host never makes a
  runtime, so it logs only the `debug` lines. A context's code calling it
  while a desktop runtime runs in the same process registers with the
  runtime's windows, not the context.

A face identical to one already queued or registered (`AppFont::is_same_face`:
the same bytes, generics and `script_fallback`) is skipped, at the queue and
against `RinchRuntime::fonts` (a `TestApp`'s `fonts`), so asking for one face
twice grows no font list. Web and Android builds compile it as a no-op.

**Font bytes are `FontData`, owned or `'static`** (#2101). `AppFont::data` is a
`FontData` (`&'static [u8]` or an `Arc<dyn AsRef<[u8]> + Send + Sync>`, from
`Vec<u8>`, `Box<[u8]>`, `Arc<[u8]>`, `Arc<Vec<u8>>` or `peniko::Blob<u8>`), so
`AppFont` is `Clone`, not `Copy`; the `const` constructors still take
`&'static [u8]`, and `AppFont::from_data` / `with_generics` cover owned bytes.
Each font context's `Blob` is built over a clone of the one `Arc`, so the
references are exactly: the app's `pending_fonts`, the hit-test context and
the document's context (plus whatever a live layout or scene holds). All go
with the app; `owned_font_bytes_are_released_when_the_app_is_dropped` and the
embed's `owned_font_bytes_are_released_with_the_context` pin the count back to
1 after a mount, layout and paint. **No unregistering:** fontique has
`Collection::unregister_font(family, width, style, weight)`, but the face is
also in the document's shaped layouts, text caches and glyph caches; dropping
the app (or `RinchContext`) is the only release.

Guide: `docs/src/guide/fonts.md`. Fixtures live in `crates/rinch/assets/fonts/`
and `crates/rinch-dom/assets/fonts/` rather than under `examples/`, because
`cargo package` does not carry `examples/` and each crate has to be able to
compile its own test target.

### Window identity on Wayland

A window's `app_id` is how a Wayland compositor decides which `.desktop` entry,
icon and taskbar group a window belongs to. rinch derives it from the
executable's file name unless `WindowProps::app_id` says otherwise
(`resolved_app_id`, `shell/rinch_runtime/app_identity.rs`), at **both** the initial
`create_window` and the `show_window` re-creation path that minimize-to-tray
restores through. On X11 an **explicit** `app_id` is the window's `WM_CLASS`
(instance and class) since #1519: a window has one platform-attributes box,
read by the backend the event loop runs on, and rinch used to hand X11 the
Wayland one, which X11 discards, so an explicit `app_id` never reached
`WM_CLASS`. Without one, X11 keeps winit's default (`argv[0]`'s file name,
`RESOURCE_NAME` for the instance), which can differ from the executable name
the Wayland `app_id` is derived from — deliberately unchanged.

**Linux and the BSDs alike (#3723).** winit's X11 and Wayland backends run on
FreeBSD, DragonFly, NetBSD and OpenBSD, so the whole winit X11/Wayland shell —
`overlay_window::Backend::of`, the platform attributes (`app_id`, `WM_CLASS`,
layer shell, initial scale, activation token), the X11 overlay hints and input
shape, layer surfaces, popups, outputs, the icon's desktop entry, the
colour-scheme portal — is under the `freedesktop` cfg alias
(`crates/rinch/build.rs`), not `target_os = "linux"`. Until #3723 `Backend::of`
answered `Other` there, so a BSD window had no `app_id` or `WM_CLASS` from
`WindowProps::app_id`. Still Linux-only, for want of the API on a BSD: the
system font watch (inotify), `malloc_trim` and the startup pages' release
(glibc); and the AT-SPI adapter, whose `accesskit_unix` table is Linux's
still. A BSD build is only cross-checked
(`check-freebsd`); nothing runs it.

It used to default to the constant `"rinch-app"` for every app that did not set
one. That is not merely a label: `install_wayland_icon` writes
`~/.local/share/applications/{app_id}.desktop` carrying `Name={app_id}`, so
under one shared constant the first rinch app to ship an icon supplied the dock
icon *and* the displayed name for every other rinch app on the machine, and
they grouped together as a single application. The whole name is used, not the
`file_stem` — a stem truncates at the last dot, so a reverse-DNS binary name
like `com.example.notes` would register as `com.example` and collide with its
own siblings.

**The stub entry, and when it goes** (`shell/rinch_runtime/desktop_entry.rs`).
`install_wayland_icon` (an app with `WindowProps::icon`) and the global-hotkeys
`ensure_desktop_entry` write a hidden stub, `NoDisplay=true` and marked
`X-Rinch-Stub=true`, at `$XDG_DATA_HOME/applications/{app_id}.desktop`, the icon
stub's icon at `$XDG_DATA_HOME/rinch/icons/{app_id}.png`. That directory comes
first in the XDG search order, so once the app is installed from a package a
stub left there hid the packaged entry: the app left the menu and `gtk-launch`
failed (#3412). So a **packaged entry** of the same name — a file in an
`$XDG_DATA_DIRS` directory (flat, or in a vendor subdirectory: by the desktop
entry specification `applications/acme/notes.desktop` is `acme-notes`) that is
not the user's own file seen through it (same device and inode) and carries no
rinch key — makes rinch write nothing, and
remove a stub it wrote with its icon: `retire_shadowing_stub`, run as the app
starts (`try_run_rinch_with_window_props_and_menu`, so the hotkey stub of an app
with no icon goes too), and again by both writers. Only a file rinch wrote is
removed: one with the marker, the hotkey stub from before it (only
`X-Rinch-Generated=`, #1530), or byte for byte the icon stub from before it
(#1641); a launcher of the app's own installer or one the user hid stays,
with the icon it may name. The directories follow the XDG Base Directory rules
(`DataDirs::from_values`): an unset or empty variable takes its default, a
relative path is ignored. Tests use temporary directories passed in, never the
environment (`desktop_entry/tests.rs`).

The `#[component]` macro auto-injects `__scope: &mut RenderScope` as the first parameter, which is required by the `rsx!` macro. Components return a `NodeHandle`. You can also write `fn app(__scope: &mut RenderScope) -> NodeHandle` manually if preferred.


## Transparent Windows

Transparent/borderless windows are configured via `WindowProps { transparent: true, borderless: true }`. The software renderer presents premultiplied pixels through softbuffer. The GPU renderer (`shell::desktop::WgpuRenderer::try_new_transparent`, PR #1597) renders Vello over a transparent base and configures the surface with `surface_alpha_mode`: `Auto` for an opaque window (unchanged), and for a transparent one the first of `PreMultiplied`, `PostMultiplied`, `Inherit` the surface offers, else `Auto` (wgpu's `Auto` is `Opaque` on Vulkan, which drew every unpainted pixel black). **Vello 0.7 stores straight alpha** (`fine.wgsl` divides by alpha at its final store), so `present_step` converts on the way to the surface: a `PreMultiplied` (or `Inherit`) surface gets Vello's frame through the compositor's `fs_present_premultiply` pass, a straight copy of which showed 50% white over green as opaque white; a `PostMultiplied` one gets it as it is; an opaque window is copied as before (a Bgra8 surface goes through a `REPLACE` pass that writes every pixel, where it blended over an uncleared image). The layer compositor's `fs_ui` premultiplies Vello's colour before its `One, OneMinusSrcAlpha` blend, so translucent UI over a video or render-surface layer is no longer too bright, in opaque windows too, and the composited texture holds premultiplied pixels (copied to a premultiplied surface, made straight by `fs_present_unpremultiply` for a `PostMultiplied` one). Measured in a nested KWin on RADV (`Opaque | PreMultiplied` only; Mesa's Wayland and X11 WSI never offer `PostMultiplied`): `rgba(255,255,255,0.5)` over green reads `(128,228,128)` on GPU and software alike; pinned by the `#[ignore]`d `compositor::gpu_alpha_tests` (run with `--ignored gpu_alpha` on a host with a GPU) and `desktop::alpha_mode_tests`. **macOS** (not tested): Metal offers `Opaque | PostMultiplied`, and wgpu's `PostMultiplied` there is a `CAMetalLayer` with `opaque = false`, whose contents Core Animation composites as premultiplied, so `present_step` premultiplies for it on macOS only; a transparent window there used to be opaque and now blends. A layer's own pixels (a `RenderSurface` frame) are blitted as they are and read as premultiplied.

> **Windows caveat:** true per-pixel transparency on Windows needs an alpha-capable presentation path (PreMultiplied alpha + DX12 DirectComposition + `WS_EX_NOREDIRECTIONBITMAP`) that is **not currently wired** into `WgpuRenderer` — so `transparent: true` renders opaque on Windows today. Tracked in **issue #89**. (The old `TransparentWindowRenderer` held that path but was never constructed by the runtime and has been removed as dead code.)

Configure via `WindowProps`:

```rust
use rinch::prelude::*;
use rinch_core::element::WindowProps;

#[component]
fn app() -> NodeHandle {
    rsx! {
        div { class: "custom-titlebar",
            // ... your custom titlebar and content
        }
    }
}

fn main() {
    let window_props = WindowProps {
        title: "My App".into(),
        borderless: true,      // Remove native decorations
        transparent: true,     // Enable transparency
        resize_inset: Some(12.0),  // Enable resize handles (matches CSS margin)
        ..Default::default()
    };

    App::new(app).window_props(window_props).run();
}
```

### Resize Handles for Borderless Windows

Borderless windows don't have native resize handles. Use `resize_inset` to enable custom resize handling:

- `resize_inset: Some(f32)` - Enables resize handles within **`inset`** px of the edges. The shell defaults it to `Some(8.0)` for any borderless resizable window.
- `resize_inset: None` (default before that fill-in) - Disables custom resize handles
- Only active when `borderless: true` AND `resizable: true`
- The cursor automatically changes to indicate resize direction on hover
- A **corner** is simply where two edge zones meet — an `inset` x `inset` square. It is *not* enlarged. `detect_resize_edge` used to carry a second `inset * 2` radius, but every guard reading it was implied by the `near_*` its arm already required, so the enlargement never took effect in any form the code has had; it has been removed rather than documented (#423). An app that wants bigger handles raises `resize_inset`.
- On Windows, transparent areas don't receive mouse events, so resize detection relies on the zone reaching into visible content

The `resize_inset` value should match your CSS content margin/padding to align the resize handles with the visible window edge. `BorderlessWindow` does **not** do this — its root is `100vw` x `100vh` with no margin — so on that component the zone genuinely overlaps your content, and the rule below is what keeps it usable.

**A visible scrollbar thumb wins an edge press (#399, #420).** Because the zone
overlaps content, the overlay scrollbar of a container flush with the window
edge is painted *entirely inside* it: at the default 8px inset the East zone is
`x > width - 8` and the thumb is drawn in `[width - 8, width - 2)`, so every
pixel of the thumb you could see used to be a resize handle. The rule now is
**what you can see, you can grab**, applied per axis. **Along** the track, a
press (and the hover cursor) at the thumb's extent goes to the scrollbar, while
the empty track past the thumb — and every edge with no bar on it — still
resizes. **Across** the bar the grab is edge-forgiving: the whole 16px hit
strip at thumb height goes to the scrollbar, *including* the 2px margin between
the thumb and the window edge — the way a browser's bar in a maximised window
is grabbable at the very last pixel. A **corner** never yields, so a diagonal
resize stays reachable however tall the thumb grows. The predicate is
`hit_testing::pointer_on_scrollbar_thumb`, which reads the thumb's along-axis
extent from the shared `rinch_dom::paint::scrollbar` geometry — the same
numbers paint draws with — over `find_scrollbar_hit`'s across-axis strip.

A browser has no equivalent conflict: its resize border lives in the window
frame *outside* the client area, so its scrollbars are grabbable right up to the
edge. A borderless window has no frame to put it in, so something has to give,
and the visible target is the one the user is aiming at.

**What true Windows transparency would require (see issue #89 — not yet wired):**
- DX12 backend with DirectComposition (`WGPU_DX12_PRESENTATION_SYSTEM=DxgiFromVisual`)
- `CompositeAlphaMode::PreMultiplied`
- `WS_EX_NOREDIRECTIONBITMAP` window style
- Rgba8Unorm storage textures for Vello: no longer a patched wgpu (see "wgpu Fork" below, removed in #1955); Vello writes rinch's Rgba8Unorm intermediate, never the surface

### Window size limits (`min_size` / `max_size`, #3296)

`WindowProps::min_size` / `max_size` (`App::min_size` / `max_size`,
`rinch::windows::set_current_window_min_size` / `_max_size`,
`WindowHandle::set_min_size` / `set_max_size`) are **CSS px**: the size the
app's layout needs, so they follow the zoom (at zoom 0.9 a 1180 x 1060 minimum
is 1062 x 954 of the display's logical px). That is unlike `width`/`height` and
`set_current_window_size`, which are the display's logical px whatever the zoom.

- `src/size_limits.rs`: `SizeLimits::of(props)` reads them once (CSS px; a
  value not finite or negative drops that limit, `invalid_in` names it for the
  warning; a content-sized window has none, `ContentSizing` having its own
  maximum). Where min and max disagree on an axis the minimum wins, as in CSS.
  `zoomed(zoom)` turns them into the display's logical px, the minimum rounded
  up and the maximum down (winit's Wayland backend keeps whole logical px, and
  the window must fit what rinch clamps to). `apply_to_attributes` /
  `apply_to_window` are the winit half. `SizeLimit::store` writes a run-time
  change into the props.
- **The window manager** gets them through winit: the attributes in
  `main_window_attributes` (every main and `open_window` window, at creation
  and at each re-creation by a show), and `set_min_surface_size` /
  `set_max_surface_size` when a limit changes or the zoom does
  (`shell/rinch_runtime/size_limits.rs`: `set_window_size_limit`,
  `enforce_size_limits`, called from `apply_zoom`). winit keeps them logical,
  so a display-scale change needs nothing. A borderless toplevel's resize
  edges call `drag_resize_window`, the compositor's interactive resize, which
  holds them. On Wayland they are `xdg_toplevel.set_min_size` hints (winit adds
  the CSD borders).
- **rinch holds them itself** wherever it sizes the window, since a window
  manager need not apply its own hints to a client's request:
  `main_window_attributes` clamps the size it creates with (the props' size,
  or the size saved at a hide: a window whose limits or zoom changed while
  hidden comes back inside them); `hidden_size` clamps the size a hidden
  window is prepared at, in CSS px; `ShellWindow::ask_window_size`
  (`set_current_window_size`, live, layer or hidden) clamps the request; a
  limit set while the window is open asks for the nearest size inside it
  when the window is outside (`apply_size_limits`; not while maximized or
  fullscreen, and to half a pixel, a fractional scale's rounding).
- **A layer surface's resize gesture** (`shell/layer_gesture.rs`, moved out
  of `layer_shell.rs` for #3296) is rinch's own resize path: the compositor
  has none for a layer surface. `Gesture::within(limits)` (the zoomed limits,
  given at `start_layer_gesture`) bounds the size each pointer move gives,
  never below `MIN_SIZE`, the edge opposite the dragged one staying put.
  The limits are read when the gesture starts; a change during the drag
  applies to the next one. A layer surface anchored to both edges of an axis
  is sized by the compositor on that axis: a limit on it asks for a size
  (`stage_layer_size`) only when the surface is outside it, which fixes that
  axis, so such a surface should not be given limits.
- **A window that is not resizable** is never given the limits by the window
  manager (winit's min = max hold stays). rinch still asks for a size inside
  them; on Wayland the compositor may keep it at winit's held size, as for
  any `set_current_window_size` on such a window.
- `apply_zoom` re-sends the limits only for a window that has some; a limit
  cleared by a setter is sent as `None` there.
- `rinch::testing`'s `TestApp` (and its child windows) records
  `WindowRequest::SetMinSize` / `SetMaxSize`, stores them in the props and
  clamps `SetSize` and a window outside a new limit the same way (no zoom
  there).
- Not applied on the web (the browser owns the window; the builder methods
  are accepted and do nothing) or on Android (`windows_stub`).

Pins: `size_limits::tests` (clamping, min over max, zoom rounding, invalid
values, attributes), `shell::layer_gesture::tests` (the gesture at the
limits), `shell/rinch_runtime/size_limits_tests.rs` (attributes at zoom 0.9,
a hidden window's show and prepare size, `ask_window_size`, a live window's
limits and resize through a zoom change, a layer surface's resize gesture,
with the shared `fake_os_window::FakeOsWindow`), `app_builder::tests`
(`min_and_max_size_reach_the_props_in_either_order`) and
`tests/it/test_app_window_size_limits_3296.rs` (the public API in `TestApp`).

### BorderlessWindow Component

The `BorderlessWindow` component provides a complete container for borderless/transparent windows with:
- Rounded corners
- Custom titlebar with drag support
- Window control buttons (minimize, maximize, close)
- Optional left/right custom sections in the titlebar
- Proper theming via CSS variables

```rust
use rinch::prelude::*;

#[component]
fn app() -> NodeHandle {
    // For custom left section (e.g., menu button)
    let menu_signal = Signal::new(false);
    let left_section: SectionRenderer = Rc::new(move |__scope| {
        rsx! {
            ActionIcon { onclick: move || menu_signal.update(|v| *v = !*v) }
        }
    });

    rsx! {
        BorderlessWindow {
            title: "My App",
            radius: "md",  // none, xs, sm, md, lg, xl
            left_section: Some(left_section),
            on_minimize: || minimize_current_window(),
            on_maximize: || toggle_maximize_current_window(),
            on_close: || close_current_window(),

            // Content goes here
            div { "Hello, world!" }
        }
    }
}
```

**Props:**
| Prop | Type | Description |
|------|------|-------------|
| `title` | `String` | Window title displayed in titlebar, as plain text (empty = not set) |
| `title_section` | `Option<SectionRenderer>` | Renders the title as nodes in place of `title` |
| `controls_layout` | `Option<WindowControlsLayout>` | Which controls go at which end; `None` follows the platform |
| `titlebar_height` | `u32` | Titlebar height in px (default 36) |
| `radius` | `String` | Corner radius: none, xs, sm, md, lg, xl (empty = default `md`) |
| `show_minimize` | `bool` | Show minimize button (default: true) |
| `show_maximize` | `bool` | Show maximize button (default: true) |
| `show_close` | `bool` | Show close button (default: true) |
| `left_section` | `Option<SectionRenderer>` | Custom content for left side of titlebar |
| `right_section` | `Option<SectionRenderer>` | Custom content before window controls |
| `on_minimize` | `Option<Callback>` | Callback for minimize button |
| `on_maximize` | `Option<Callback>` | Callback for maximize button |
| `on_close` | `Option<Callback>` | Callback for close button |

**Title, controls and height (#2196).** The title is plain text in
`--rinch-titlebar-text` in both layouts. In the inline layout it used to be a
fixed six-colour rainbow pill, one inline-styled span per character (demo
branding from UI Zoo that leaked into the component; UI Zoo now draws it
through `title_section`). The window controls are built per
`WindowControlsLayout`, a `left` and a `right` list:
`.rinch-borderlesswindow__controls--left` opens the titlebar row (in the inline
layout it opens the menu row instead, since that row is drawn over the
titlebar's left end) and `--right` closes it; the right box is rendered even
when empty. `WindowControlsLayout::platform()` is read once per process
(`OnceLock`): macOS `macos()`; Linux `WindowControlsLayout::linux(desktop,
gsettings, settings_ini)` — `gsettings get org.gnome.desktop.wm.preferences
button-layout` when `$XDG_CURRENT_DESKTOP` names GNOME, Unity, Budgie or
Pantheon (on GNOME the XSettings daemon overrides `settings.ini`, so GTK apps
follow gsettings there; `gsettings` is a closure, so the process is spawned
only on such a desktop, and the module is
`borderless_window/controls_layout.rs`), else `gtk-decoration-layout` from
`$XDG_CONFIG_HOME/gtk-3.0/settings.ini` (KDE Plasma's kde-gtk-config writes the
KWin button order there), else `windows()`; every other target `windows()`.
The rounded-corner rule follows the outer control at each end
(`--right > :last-child`, `--left > :first-child`), no longer the close button.
The height is the `titlebar_height` prop, written as `--rinch-titlebar-height`
on the window; the titlebar, the control buttons and
`.rinch-app-menu-bar__inline-row` read it (36px fallback), and the same number
goes into `--rinch-window-top-inset`. The shell builds the below-titlebar menu
bar with the default 36 (`app_builder`), so `BorderlessWindow` sets that bar's
`top` to its own height. Not done (still open on #2196): localized control
labels, a restore glyph while maximized, double-click to maximize, a
`draggable` prop.

**With `WindowProps::menu_in_titlebar` (Linux in-app menu bar)** the menu row —
`left_section`, the `title` and the top-level labels — is an absolutely
positioned layer drawn over the titlebar, and an empty
`.rinch-borderlesswindow__menu-spacer` in the titlebar's flex row holds that
space open for the right section and the controls. The spacer is sized from the
**row's measured box** (the row's right edge minus the spacer's left edge), not
from a count of the labels (#529): the shell's
`MenuBarContext::spacer_width` is only the estimate the first layout uses, made
before any document exists; the spacer's write from the row's measured box is
laid out again before that frame is painted (`RinchApp::settle_bounds_writes`,
#1764 — it took one more frame until then). The subtraction is
made in the window root's **layout** frame — `NodeHandle::get_layout_bounds`
summed over root > layer > row and root > titlebar > spacer — because the
result is written as a CSS width (#1375); the two `bounds_signal`s are painted
boxes, scaled by any transform on the window or above it, and are read only to
re-run the effect. No shell builds the inline layout on `rinch-web`, so this is
a desktop path; a web one could not reuse
`get_layout_bounds`, which is `getBoundingClientRect`-based (painted) on that
backend. Pins: `app/tests/inline_menu_spacer_529_tests.rs`.

### Window Control Functions

For custom window chrome (minimize/maximize/close buttons):

```rust
use rinch::prelude::*;

// In event handlers:
button { onclick: || minimize_current_window(), "−" }
button { onclick: || toggle_maximize_current_window(), "□" }
button { onclick: || close_current_window(), "×" }

// Window visibility (for minimize-to-tray):
button { onclick: || hide_current_window(), "Hide to Tray" }
// From a tray menu callback:
MenuItem::new("Show").on_click(|| show_current_window())

// Pointer events pass through the window, or stop doing so (any thread):
set_click_through_current_window(true);

// Geometry, logical px, any thread (#1546); kept while hidden:
let pos: Option<(f64, f64)> = current_window_position(); // None on Wayland
let size: Option<(f64, f64)> = current_window_size();
// What to persist and give back as WindowProps x/y, width/height, maximized:
let restore: Option<WindowRestore> = current_window_restore();
set_current_window_position(300.0, 200.0); // while hidden: where it comes back
set_current_window_size(700.0, 200.0);
```

These functions are available in the prelude and work from onclick handlers.

**Focus** (#2310, #2817). `focus_current_window()` and `WindowHandle::focus()` send
`RinchNativeEvent::FocusWindow(None)` (`FocusWindow(Some(t))` inside a tray or
notification callback whose click brought a token, and `show_current_window` /
`WindowHandle::show` then send that too instead of `ShowWindow`, so a covered
window is raised: `input_token.rs`, #3115, `platform.md` "System Tray"); `activate_current_window_with_token(t)`
and `WindowHandle::activate_with_token(t)` send `FocusWindow(Some(t))`. Handled in
`shell/rinch_runtime/native_events.rs`: a window with no OS window (hidden)
gets the app's `ShowWindow`, as `show_current_window` does; a shown one is
`set_minimized(false)`, then, unless `non_activating`, the step `raise_step`
picks (pure, unit-tested there): `focus_window()` off Wayland, token or not;
on Wayland, where winit's `focus_window` is empty (raising takes an
xdg-activation token from the input that asked), a toplevel with a token is
activated with it (the winit fork's `WindowExtWayland::activate_with_token`,
`xdg_activation_v1.activate(token, surface)`), and one without gets
`request_user_attention(Informational)`, which activates a token for its own
surface with no serial: the compositor shows it as urgency or, by its own
policy, raises it. A layer surface gets nothing either way. A token that
cannot be sent (no `xdg_activation_v1`) falls back to the attention request.
A hidden window shown by a request with a token gets it in its new window's
attributes: the handler stores it in `ShellWindow::activation_token` before
the show, and `main_window_attributes` hands it to `apply_to_attributes`,
which sets winit's `WindowAttributesWayland::with_activation_token`; winit
then activates the new surface before its initial commit (not after
`create_window`, which has already made that commit). It is left out off
Wayland, for a layer surface and for a non-activating window, and cleared
once a shown window is made (or the show made none). The same field carries
a first launch's own token: `App::activation_token(Option<String>)` stores it
(`shell::activation_tokens::set_launch_token`, a process global, as
`gpu_init_threads` stores its count), and the main window's `create_window`
takes it into the field; a main window that starts hidden keeps it for the
window its first show makes. The token is the second
launch's `XDG_ACTIVATION_TOKEN`, which `take_launch_activation_token()`
(`activation.rs`) reads and removes from the environment (an `unsafe fn`,
since `std::env::remove_var` is unsound with another thread reading the
environment). `TestApp` models it: a `Focus` or `ActivateWithToken` request
shows a hidden window and focuses any window but a non-activating one. Live,
on sway and KWin: `tests/it/activation_token_2501/raise_2817.rs` (below, "Activation
Tokens").

**Hide / show keeps the geometry** (#1546, `shell/window_geometry.rs`, with
`window_geometry/placement.rs` for reachability and placement,
`maximize.rs` for the maximize wait and `published.rs` for the published
geometry; tests in `window_geometry/tests/`).
`hide_window` still destroys the OS window (Wayland has no invisible toplevel;
macOS `set_visible(true)` is `makeKeyAndOrderFront`, which would activate a
non-activating panel). The normal (restore) geometry — outer position and
logical inner size — is noted while the window is live (`SavedGeometry::note`,
on creation, `Moved`, `SurfaceResized`, `ScaleFactorChanged`; not while it is
maximized or minimized — Windows reports a minimized window at -32000 — and
not for the never-shown sizing window of a hidden start), `record` at hide adds
whether it is maximized, and `main_window_attributes` creates the next window
with them
(`SavedGeometry::apply`: saved geometry, else `WindowProps::x`/`y` on a first
appearance only). The position is kept in desktop pixels (X11, Windows) or
points (macOS), the size in logical pixels; a maximized window comes back
maximized with its earlier normal geometry as the restore geometry. A
recorded position out of reach at show is dropped (`begin_appearance`). Wayland
restores the size only; a position set while hidden there is dropped.

**Reachable positions** (`window_geometry::reachable`, #1884). A position —
recorded at hide, or `WindowProps::x`/`y` — is kept only where a *grip* of the
window's top is on the desktop: `GRIP` = 64 x 12 logical pixels (each capped at
the window's width / height), anywhere in its top `GRIP_STRIP` = 24 (a
Windows outer frame a few pixels above a monitor leaves the title bar below
it). "On the desktop" is the union of the monitors (`grip_on_desktop`: x-slabs
between monitor edges, a row band starting at the strip's top or a monitor's
top edge), so a window across two adjacent monitors counts and a gap between
monitors does not. The grip is sized in the scale of a monitor the strip
overlaps. No monitors listed: kept.

**`WindowProps::x`/`y` on a mixed-scale desktop** (`place_requested`). A
logical desktop position is the outer position over the scale of the monitor
the window is on (what the getters publish), but winit converts a
`Position::Logical` with a guessed scale — X11 the monitor under the pointer
(`winit-x11` `window.rs`, `guessed_monitor`), Windows the scale the new window
starts with — so a position next to a scale-2 primary could be created at
twice its coordinates, on no monitor. `place_requested` tries each monitor as
the one the position is on (convert with its scale; the strip must overlap it
and be reachable) and gives winit the resulting `Position::Physical`. Where
two monitors both fit (a logical position is ambiguous on such a desktop) the
first in winit's order wins, unless `WindowProps::monitor` names one: the
monitors of that name are tried first (two of one name: the first on which the
window is reachable), then all of them. The name is what winit's
`MonitorHandle::name()` answers — `connected_monitors` stores it, and the
published `monitor` / `normal_monitor` come from the window's
`current_monitor()` at each reading (`monitor_name`; the monitor whose scale
the window has, so its scale is the one the logical position was computed
with), or from the monitor `place_requested` chose at a first appearance.
X11 names an output (`DP-1`), Windows a device (`\\.\DISPLAY1`), macOS
`Monitor #<model number>` (not unique for two of one model). A position the
app sets while hidden, a layer surface's, and Wayland's absent one carry no
name. macOS keeps
the logical position: `connected_monitors` gives its monitors in points at
scale 1, the unit AppKit positions in.

**Each monitor's rectangle is the platform's own** (`native_monitor_rect`,
#1884). winit gives a monitor's position and its current video mode, and on X11
the mode is the RandR mode, unrotated (`winit-x11` `util/randr.rs`), so a
1080x1920 portrait monitor read as 1920x1080 and a position in its lower half
was refused. On X11 rinch reads the CRTC's rectangle over RandR
(`overlay_window::x11_crtc_rect`; winit's `native_id` there is the CRTC id,
the same CRTC winit builds the monitor from); on Windows `GetMonitorInfoW`'s
`rcMonitor` (physical desktop pixels; winit's `native_id` is the
`HMONITOR`); on macOS `CGDisplayBounds` (points; `native_id` is the
`CGDirectDisplayID`), which follow the display's rotation. Where it cannot be
read (an X error, Wayland) the video mode is used as before. Pinned by
`a_portrait_monitor_takes_its_native_rectangle` and the `#[ignore]`d
`overlay_window::live_crtc` test against a live X server.

**First appearance and `current_window_restore`** (#1884). `begin_appearance`
runs before both `create_window` (visible) and `show_window`: on the first
appearance — a creation, or the first show after a hidden start —
`publish_created` publishes the geometry the window is created with as the
normal (restore) geometry, since a window created maximized has none to read.
`current_window_restore()` answers `normal_position` / `normal_size` and
`maximized` from the published geometry. **X11 maximizes late**: the window
manager applies `with_maximized` after creation, a `SurfaceResized` can come
while `is_maximized` (read off `_NET_WM_STATE`, which raises no winit event)
still answers false, and that reading would make the full-screen size the
normal geometry. `MaximizeWait` (set from the creation attributes; not for a
non-resizable window, which winit gives equal minimum and maximum sizes and
window managers refuse to maximize, nor a layer surface) takes not-maximized
readings as maximized for `MAXIMIZE_GRACE` (2 s) after the creation, while
the window is at its created size or at the first other size it reached (the
maximize). It ends — every reading believed — at the first reading that says
maximized, at the end of the grace, or at a reading at yet another size or
back at the created one after that first other size (an un-maximize, to the
created size or to a smaller one a window manager chose because the created
size does not fit the screen; or a resize by the person). Readings come only
with events (`Moved`, `SurfaceResized`, a scale change, creation, hide), so a
window the window manager never maximizes (tiling, a WM rule, none), moved
inside the grace and then left alone, would keep what the last reading in the
grace said: maximized, at the creation position. So the shell reads the window
once more when the grace ends — `MaximizeWait::deadline` is a timed wake in
`tick_caret_blink`, beside the caret blink, the `title` tooltip and the file
drop's — and at the main window's `CloseRequested`, before the app's
`on_close_requested` reads the restore (`settle_maximize_wait`). That reading
is believed and the wait is `Done`, which has no deadline, so the wake is not
armed again. Residue: a maximize done in two resizes of different sizes before
the property is set ends the wait at the second. Pins:
`window_geometry::tests`, `rinch_runtime::main_window::window_restore_tests`. **On
X11 the frame position is read by rinch** (`event_host::platform::outer_position`:
the client's root coordinates less `_NET_FRAME_EXTENTS`), because winit's
`outer_position` subtracts extents cached before the window manager wrote
them, which under KWin moved the window down by its title bar on every
hide/show; with no `_NET_FRAME_EXTENTS` published it falls back to winit's
answer. On Windows the content size is requested again after the menu bar is
re-attached (`SetMenu` takes it out of the client area). The published geometry the getters read is a `Mutex` updated on
creation, `Moved`, `SurfaceResized`, `ScaleFactorChanged` and hide. The native
menu bar is detached at hide (Windows: `remove_for_hwnd`, which also clears
`NATIVE_ACCELERATOR_ATTACHED`) and attached to the re-created window (#1533).
Pins: `shell::window_geometry::tests`, and the `#[ignore]`d live
`crates/rinch/tests/it/hide_show_geometry.rs` (a windowed Xwayland on the
session's own headless KWin, or an Xvfb where one is installed, and for its
`wm_` tests a headless KWin with Xwayland, each inside
`scripts/isolated-session.sh`; the recipes are in the file). Its
`wayland_` test runs on the headless KWin itself (`RV_WL`) and is skipped
with the X11 ones; `rv_negative_position_round_trips` uses a negative
position whose grip is still on the screen (y = -10), since a window whose
whole top strip is above the screen is out of reach and is placed by the
system (#1884).

**A show keeps the GPU renderer** (#2545). `hide_window` takes the
window's `WgpuRenderer`, drops its surface (`detach_surface`, before the OS
window goes) with the compositors, the composited texture and the
partial-frame target (all made again when first needed), and keeps the rest
in `ShellWindow::parked_renderer`: Vello's renderer and pipelines, the UI
texture, the `RenderSurface` registrations. `show_window` gives it to
`start_gpu_renderer`, which makes a surface for the new window from the
shared instance and configures it (`attach_window`: format, alpha and vsync
chosen as for a new renderer; the UI texture made again if the size did; the next frame is a
full one). Only when that fails (the shared adapter cannot present to the
new window) is a renderer built, as before. Building Vello's renderer cost
about 52 M instructions a show even with the shader translation cached
(#2499). The perf counter `gpu_renderers_built` counts the builds; the
`#[ignore]`d live `gpu_a_show_after_a_hide_keeps_the_renderer` pins it at 1
over two hide / show cycles. Every `ShellWindow` does this, the main
window's and a second window's alike; a window that presents with software
parks nothing.

**Preparing a hidden window** (#2633, `prepare_current_window`,
`WindowHandle::prepare`). `RinchNativeEvent::PrepareWindow` is the shell's
alone (`native_events.rs`): `ShellWindow::prepare_hidden` returns at once
while the OS window exists or nothing is mounted. Otherwise it takes the size
the show will create the window at (`hidden_size`: `saved_geometry.size`
unless it comes back maximized, else the last layout viewport, else the
props), hands the app a `Resized` at it when the document was laid out at
another (so the show's own `Resized` changes nothing), and paints one frame
there through the ordinary paint paths, which take the scale and size as
arguments (`paint_software_at`, `paint_gpu_at`) and present only when there is
an OS window (softbuffer) or a surface (`WindowPresenter::present` returns at
once without one). On the GPU, under the renderer choice
(`tries_gpu`), the renderer is the parked one (#2545) or one built with no
surface (`WgpuRenderer::try_new_offscreen`: the shared stack when there is
one, else an instance and an adapter requested with `compatible_surface:
None`, the device requested as for a `Bgra8Unorm` surface; it counts
`gpu_renderers_built` and keeps that instance and adapter as `own_stack`,
**unpublished**: `attach_window` presents with it while no other device has
been published (`attach_stack`) and publishes it once the surface is
configured, so an adapter that cannot present to the window is never pinned
for the session (#2646 review) — the show's fallback `try_new_for` then finds
no shared stack and asks for an adapter for that window's surface; a stack
published meanwhile by another window refuses the own one, and the show
builds on the shared device); its UI
texture is sized to the window (`size_detached`), it is put in `renderer` for
the paint and parked again after. A declined CPU adapter or a start failure
that falls back prepares the software painter instead. The show then goes
through `start_gpu_renderer` with the parked renderer, `attach_window` makes
the surface, and the next frame is a full one, as after any hide
(`repaint_whole_after_show`). The scale is the app's
(`PrepareWindow(Some(scale))`), else `likely_scale`: the window's own once it
has been on screen (`shown_once`), else the named output's
(`output_override`, `WindowProps::output`, `monitor`) or the first listed
one's in `crate::outputs` (fractional on Wayland, from the mode over the
`xdg_output` size), applied with `set_device_pixel_ratio`. The preparation is
its own performance frame, counting `prepared_frames`: `PerfCounters::end_frame`
counts it in `prepared()`, not `frames()`, and prints `[PERF] prepared N`.
`prepare_current_window` routes through `WindowHandle::current()`, so a
window's own content (during its mount too) prepares that window. **Pictures
that land later** (a file's or a scheme's, decoded on a worker; `data:` ones
are decoded in place): `ShellWindow::prepared` holds the scale and
`ImageCache::answers_taken` as of the preparation, and
`RinchRuntime::keep_prepared`, at the start of each `about_to_wait`, prepares a
still-hidden window again when its document has taken an answer since (a
`ReRender`'s resolve may have drained it already) or has one waiting
(`has_pending_images`). Nothing else re-prepares, so ticking hidden content
paints nothing; a hide or a show clears `prepared`. No OS window is
made for it: Wayland maps no toplevel without a buffer, but the window would
have to be kept unmapped until the show and destroyed at every hide anyway
(`hide_window`), and Vello renders into its own texture, so the surface is
needed only to present. Not prepared: the layer compositor's sampling
pipeline (built at the first present on a surface whose format is not
`Rgba8Unorm`) and what a `GameViewport` split composites. Pins:
`rinch_runtime/prepare_2633_tests.rs` (software, exact frames: the prepared
show does no style, layout or glyph rasterization; the unprepared one, its
twin, does all three; the likely scale; the marked frame),
the late pictures (`a_picture_landing_after_the_preparation_is_prepared_too`,
an app scheme held until after the preparation; its twin without
`keep_prepared` lays the picture out at the show),
`prepare_2633_pixels_tests.rs` (prepared then changed, shown: the same
pixels as an unprepared twin), `desktop::tests::a_prepared_renderers_stack_is_used_until_another_is_published`,
`open_windows_tests::prepare_current_window_in_a_windows_content_names_that_window_2633`.

**One present for one painted frame** (#2698). A show's first frame is
presented, and redraws that change no pixel can follow it: winit asks for a
redraw at every configure (`WinitState`'s layer and toplevel handlers set
`redraw_requested` whether the size changed or not, since a configure wants a
commit), and an input method enabled for the field a launcher focuses at its
show asked for one (`PlatformEvent::Ime(Enabled)` on a focused `<input>`
pushed `RequestRedraw`; it no longer does, it changes nothing on screen).
Every `RedrawRequested` paints, and on the software renderer each copied the
whole frame into the surface again (`present_pixels`, about 4M instructions at
640x420 under Callgrind), in some runs and not others: one that landed before
the show's first present was coalesced into it. Traced in a nested KWin with
the `prepare_probe` example (`PROBE_LAYER=1 PROBE_FOCUS=1`): the first show
gave `Ime(Enabled)`, a redraw and a present of a cached frame
(`paint_cached_frames=1`), then `Focused(true)` and `Ime(Enabled)` again and a
third present; later shows had no `Ime` events. Now the software painter
numbers its pixels (`RinchApp::pixels_generation`, moved by a `build_pixels`
that painted, drew an overlay or resized), and `SoftbufferRenderer` keeps the
number its surface shows (`ShownFrame`): `present_frame` skips a frame the
surface already shows when the surface keeps its contents, which is a Wayland
surface (its last committed buffer stays until another). An X11 window's can
be lost (an `Expose` is a redraw), so elsewhere every redraw still presents.
A skipped redraw commits nothing; xdg-shell and layer-shell do not require a
commit after `ack_configure`, and the next frame carries it. So does anything
else that waits for the surface's next commit: winit's double-buffered window
state (min/max size, resizable, blur) and, on GNOME, the frame redrawn after a
same-size state change would wait for the next changed frame. rinch calls none
of those setters at runtime today; one that does should ask for a frame that
presents (`mark_scene_dirty`) or commit the surface itself. Counted as
`soft_presents` and `soft_presents_skipped`. The GPU renderer presents its UI
texture again on an unchanged frame (`GpuFrame::Unchanged`), a blit, not a
conversion; its configure redraws are unchanged. Pins: `prepare_2633_tests.rs`
(the configure before and after the first present, a resizing configure, a
partial repaint after it,
a change after it, an X11 surface), `input_ime_tests::an_input_method_enabled_asks_for_no_redraw_2698`.

**A Wayland surface's first frame at its output's scale** (#2652). A
compositor sends a surface its scale (`wp_fractional_scale_v1.preferred_scale`,
`wl_surface.preferred_buffer_scale`, the outputs it entered) only once the
surface is mapped, which takes a first buffer. Headless sway 1.11 at scale 2
sends `preferred_scale(240)` right after the first `attach` (foot's protocol
log shows the same, and foot guesses the output's scale for its first buffer,
as GTK does); KWin 6 sends `preferred_scale` before the first configure; sway
gives a layer surface its output's scale before its first configure too. So
holding the first configure until the scale is known would hang on sway: the
scale needs a buffer. winit started every surface at scale 1 (a child at its
parent's), and an xdg-toplevel on a scaled output painted its first frame at
scale 1 and everything again at the output's (`[PERF]`: `surface_px=28800`
then `115200` for a 240x120 window at scale 2, glyphs rasterized at both).
`main_window_attributes` now gives a Wayland window
`WindowAttributesWayland::with_initial_scale_factor(initial_surface_scale)`
(the winit fork, below): the scale its frame was prepared at
(`ShellWindow::prepared`, #2633); else the scale of the output it asks for
(`requested_output`: `output_override`, the layer surface's `output_id`,
`WindowProps::output`, `monitor`), exact for a layer surface; else on a
first appearance the first output listed (`crate::outputs`, fractional from
the mode over the `xdg_output` size) and on a later show the scale the
document has (the one it was last on screen at); with no outputs listed, the
document's, except that a second window's mount scale (`mount_scale`, chosen
before its document is mounted, whose own scale is still the unset 1.0) uses
the main window's (`initial_surface_scale_or`, #2886). `create_window` already read `window.scale_factor()` into the
document; `show_window` now hands the document a `ScaleFactorChanged` when the
new window's scale differs from it, because the fork sends none when the
compositor's scale equals the one the window started at (a hidden window whose
output was rescaled while it was hidden comes back at the new scale with no
event). A wrong guess is corrected: the compositor's scale arrives as a
`ScaleFactorChanged` and the next frame is painted at it, with or without
fractional scaling (checked on sway behind a proxy that hides
`wp_fractional_scale_manager_v1`). It costs a frame: a guess too high paints
a frame at it and then one at the real scale (115200 then 28800 px for the
240x120 probe shown again at 2 after its output went to 1), where the old
start at 1 painted one; a guess too low paints the frame the old start
painted.
Pins: `rinch_runtime/initial_scale_2652_tests.rs` (the guess and the
attributes) and the live `tests/it/first_frame_scale_2652.rs` (`#[ignore]`d;
sway in `scripts/isolated-session.sh`, the probe
`examples/first_frame_scale_probe.rs`: toplevel, fractional 1.5, hidden start,
re-show, layer surface, and a re-show after the output went from 2 to 1 while
hidden, which also checks the document's scale).

### Window facts on every target (`rinch::window`, #1770)

`crates/rinch/src/window.rs`, with `window/open_url.rs`, `window/presentation.rs`
(vsync), and the per-target halves `window/native.rs` and `window/web.rs`. `scale_factor`, `window_size`,
`window_physical_size` and `window_focused` read thread-local signals made
`unowned` on first use.

Desktop and Android: `RinchApp::publishes_window_state` (set by
`RinchRuntime::new` for the main window and by Android's `run_component`;
off for `RinchContext`) makes `mount_component`, turning the flag on and
`set_device_pixel_ratio` publish everything the app has but its focus
(`RinchApp::window_facts`: the scale, the logical size, the surface size),
so `show_window`'s re-creation and Android's `InitWindow` are followed, not
only `ScaleFactorChanged`. A resize, the `Resized` arm and
`RinchContext::resize` alike, goes through `RinchApp::window_resized`
(layout, the logical size, one publish with the surface size). The
`WindowFocus` arm publishes the focus **last**, after the app's own blur
handling, and `hide_window` publishes not focused (`window::publish`, one
`batch`, `set_if_changed`). The size is `Resized`'s logical `u32`s.

**A desktop window other than the main one publishes facts of its own**
(#2416; `RinchApp::set_publishes_own_window_state`, set for DevTools):
`window::publish_for_window(doc, …)` writes signals kept per document
(`window::WINDOWS`, each window's owned by a `Scope`, disposed by
`forget_window` when it closes), and a reader resolves
`current_dispatching_doc()`: that document's signals when it has its own,
the thread's (the main window's) otherwise — outside any document, on
another thread, or in the main window's document. The main window's
publishing is unchanged.

A window with facts of its own never reads the thread's from inside its
document (#2789), from its mount to its close:

- `mount_component` publishes its facts under the new document's key
  (`publish_window_state_as`; `self.doc` is set only after the build, so
  `doc_key()` is still 0 there) before the component is built, so its
  signals exist before any of its code reads them. DevTools turns its own
  facts on before its mount (`devtools_app`). Before the fix an effect made
  in such a mount read the thread's signals, stayed subscribed to them, and
  never heard the window's own.
- `ShellWindow::close` disposes the document before it forgets what the
  window published, and `RinchApp::dispose_document` runs as the document's
  code (`push_disposing_doc`), so an `on_cleanup` reads its own window's facts.
  It is the one teardown of a document: `rinch::testing` disposes a
  `TestApp`'s main document with it too.
  What a disposal makes records no document (`push_disposing_doc`): an
  effect or memo made in a cleanup runs its first, immediate run under no
  document already (a memo over a window fact read there gets the thread's
  facts); a timer or parked callback made there is owned by the dying scope
  and dropped with it; only unowned work (a `queue_main_callback` closure)
  runs later, under no document. A registration the cleanup makes directly
  (an app key, a dismiss handler) is still keyed to the dying document, and
  the document's sweep takes it (below). A title a cleanup stores is dropped
  with the window's facts (`forget_published`).
- **The sweep of registries keyed by document (#2797).** A thread-local
  registry keyed by document is declared with `rinch_core::doc_keyed!`
  (`DocMap<V>` for one value per document, `DocList<E>` for an ordered list
  whose entries each name their document, or a registry's own `ForgetDoc`
  type) and joins its thread's inventory on its first write.
  `rinch_core::forget_doc(doc)` takes the document's entries out of every
  registry in the inventory and drops them after each registry's borrow ends.
  It runs once per document, where the document dies:
  - desktop: at the end of `RinchApp::dispose_document`, so every window's
    close (a second window, DevTools, the main window closed while the app
    runs on) and `TestApp`'s teardown;
  - embed, Android, and the desktop main window at the end of the event loop:
    `Drop for RinchApp`, which disposes a document still there, so the drop
    is that document's teardown (the cleanups run first, as the document's
    code, then the sweep);
  - the web: `rinch_web::RootHandle::unmount`, after the root's scope is
    disposed and its tree removed. A `mount()` root never ends, so its
    document is never swept. The unmount disposes the root's scope under
    `push_disposing_doc(doc_key)`, so what a cleanup registers as the root
    goes (an app key, an interceptor, a selection callback) is the
    document's and the sweep takes it, with what the root's code registered
    while it lived and the entries made with the document's key (dismiss
    handlers, parked focus and text-selection requests, focus targets).

  **A web root's code runs as its document's** (#2811), as a desktop
  window's does. `mount_tree` pushes the document around the build, so
  every effect, memo, timer and parked callback the build makes records it
  and re-enters it. The delegated listeners push the document of the root an
  event belongs to (`rinch_web::mark_event_root`, `root_doc_of`): the deepest
  mounted root whose host (an island's element, a whole-page root's
  `#rinch-body`) contains the target; for a target in no root, the root
  being built during a build (`BUILDING_DOC`: it is not in `MOUNTED_ROOTS`
  until its build ends), else the whole-page root if there is one, else the
  only root when one is mounted, else none (nothing is pushed, so a listener run synchronously inside a
  root's code stays that root's). An event on the editor's capture textarea,
  which lives in the page's `<body>`, is the focused editor's root's
  (`editor_input::capture_target_doc`). Marked: `pointerdown` around its
  handler dispatch, `click`, `auxclick`, `contextmenu`, `keydown` (after the
  Escape drag cancel), `keyup`, `input`, `change`, the focus attribute
  handlers, `paste`, file `drop`, and the editor's `keydown`, `mousedown`,
  `click`, `auxclick`, `contextmenu`, `drop` and capture-textarea listeners.
  The click a release dispatches (a quick press on a `draggable`, a
  touch/pen tap inside a scroller) is marked as the clicked element's root's
  around that dispatch alone.
  Not marked: the rest of the pointer stream after the press (`pointermove`, `pointerup`,
  `pointercancel`, `pointerout`, the editor's `mousemove`/`mouseup`), wheel
  and scroll: a gesture may cross into another root, and a `Drag` armed in
  the press records its root, so a move marked as another root's would be
  refused as foreign (#139). App keys are dispatched under document `0`
  (none) inside the marked `keydown`/`keyup`: `on_app_key` is the page's on
  the web, every root's keys reaching every listener.

  So a document-scoped slot (the keyboard and paste interceptors, the
  selection and selection-sync callbacks) is per root: each root's install
  serves its own events, and a root's clear takes its own entry (or the
  ownerless fallback it is served, #478) and leaves another root's. The
  fallback is filled by code no root runs: the page's own script before or
  outside a mount, a listener whose event belongs to no root, and the
  handlers the unmarked listeners above run (a `data-onpointerup`, a wheel
  or scroll handler). With two islands, a key on the page's `<body>` (nothing focused) is
  no root's, so it is served the fallback only, not either island's own
  interceptor. Pins: `rinch-web/tests/it/focus/per_root_slots_2811.rs`,
  `rinch-web/tests/it/document/doc_forget_2797.rs`.

  The registries swept: `focus_registry` `TARGETS`, `CLAIMED`, `FREED`;
  `events` `LISTENERS` (app keys), `STACK` (dismiss), `CHANGES` (display
  scale), the selection module's `SAVED_SELECTION`, `PENDING_FOCUS_REQUEST`,
  `PENDING_RELEASES` and `PENDING_TEXT_SELECTIONS`; the four
  document-scoped slots (`KEYBOARD_INTERCEPTOR`, `PASTE_INTERCEPTOR`,
  `SELECTION_CALLBACK`, `SELECTION_SYNC_CALLBACK`, through
  `DocScopedSlotMap`'s `ForgetDoc`); the editor's virtualization `WINDOWS`;
  in `rinch-editor-view`, the registry's `EDITORS`, `DRAG`, `LINK_HOVER`,
  `IMAGE_HOVER` and `OVERLAY_PASSES_OWED`, the stylesheet guard `INJECTED`
  and the blink `CLOCKS`; in `rinch-components`, `dropdown_menu_sub`'s `SUBS`
  and sortable's `LISTS`, `GHOST_WRAPPERS`, `LENT_TABINDEX` and `PENDING_FOCUS` (one slot, its
  own `ForgetDoc`). An entry whose document is otherwise read from a node
  (`SUBS`, `LISTS`) stores the key when it is made: once the document is gone
  a node's `doc_key()` reads 0, and the sweep runs after the disposal has
  dropped it. Pins: `doc_forget_tests.rs` (every kind, many windows, the
  editor view's lookups) and `sortable_2154_tests/review_round_2.rs`
  (`a_dropped_apps_preview_wrapper_and_focus_request_are_forgotten`), and
  `sortable_2091_tests/keyboard.rs` for `LENT_TABINDEX`
  (`a_lent_tabindex_is_forgotten_with_its_document`, `..._with_its_item`).
  `rinch_core::doc_entries(doc)` (hidden) counts a document's entries in
  each, by name (its static's path, such as
  `rinch_core::events::app_key::LISTENERS`), for the tests that pin the
  sweep. A registry the sweep finds borrowed is skipped, the rest swept, and
  then reported (`debug_assert!` and `tracing::warn!`, naming it and the
  document): a sweep from inside a registry's `with` is a bug.
- The physical size stays `(0, 0)` until the OS window's surface exists
  (`create_window`'s `Resized` publishes it): a window mounted before its
  OS window has no surface to report.

Pins: `app/tests/window_facts_1770_tests.rs`
(`an_effect_made_in_a_windows_mount_reads_and_follows_its_own_facts`),
`open_windows_tests.rs` (`two_windows_readers_each_follow_their_own_window`,
`a_closing_windows_cleanup_reads_its_own_facts`,
`what_a_closing_windows_cleanup_leaves_belongs_to_no_document`), `devtools.rs`
(`the_devtools_panel_reads_and_follows_its_own_facts`).

`window_physical_size` is the surface's own size, never the logical size
times the scale. The shell sets it with `RinchApp::set_surface_size` (which
is `pub(crate)`) from winit's `surface_size()`: before the mount
(`create_window`), in `ShellWindow::surface_resized` (the `SurfaceResized`
arm, beside the GPU renderer's `resize`) before the `Resized` it becomes, in
`show_window`, and in DevTools before its mount. Every caller sets the
surface before the scale (the shells, DevTools, `RinchContext::new`), and
`RinchContext::set_scale_factor` sets its new logical size (host size ÷
scale) before it, so a new scale goes out with its sizes in one batch; on
the desktop the logical size has not moved yet at a `ScaleFactorChanged`, so
that publish wakes nothing more than before. Android sets the native
window's size at `InitWindow` and `WindowResized`; `RinchContext` the host's
size, which it is given in physical pixels, at `new` and each `resize`
(published once the host turns publishing on); `TestApp` has no surface and
stands in round(logical × scale). A surface of no size reads `(1, 1)`, the
renderers' `max(1)`. The software renderer's pixmap and softbuffer surface
are this size too (#2786; see `paint-and-damage.md` "The software buffer is
the surface"); they were round(round(W/s) × s), a pixel off the surface at a
fractional scale off Wayland. Pins: `shell/rinch_runtime/physical_size_tests.rs`
(1282 px at 1.25, whose recomputation is 1283; the software buffer at 1.75
and 0.75), `tests/main_thread/embed_scale_factor.rs`.

Web (`cfg(wasm32)`, in `rinch` itself, no rinch-web code): the first read
installs window `resize`, `focus`/`blur` (bubble phase, target must be the
`Window`: a synthetic bubbling element blur reaches `window` too) and a
re-armed `(resolution: Ndppx)` media query; the physical size there is
round(`innerWidth` × `devicePixelRatio`) by round(`innerHeight` ×
`devicePixelRatio`), published with each.

`set_window_title` stores the title in `window::STORED_TITLE` and, only
while a shell's event loop runs (`GLOBAL_PROXY` set), wakes it with
`RinchNativeEvent::ApplyWindowTitle`; `create_window` takes a stored title
too, and `ShellWindow::title` keeps it for re-creation. Web:
`document.title`. `open_url` first refuses non-URLs (one-letter schemes
included: `C:\…` would be run by `ShellExecuteW`) and
`javascript:`/`vbscript:`/`data:` (`ScriptScheme`; Chrome runs
`window.open("javascript:…")` with the opener's origin even after
`opener = null`). Then `launch` spawns `xdg-open`/`open` with null stdio and
reaps it on a thread; Windows `ShellExecuteW` (`Win32_UI_Shell`); web
`window.open(url, "_blank")` then `opener = null` (`noopener` would make it
answer null and hide a block). Pins: `window::tests`,
`app/tests/window_facts_1770_tests.rs`, `rinch-web/tests/it/document/window_facts_1770.rs`
(Chrome 155, Firefox). The browser's `resize` and resolution listeners have
no fixture (a test cannot resize the page or change its scale).

### Zoom (`rinch::window::set_zoom`)

`src/zoom.rs`. The zoom is a thread-local `Cell<f64>` on the UI thread (plus a
lazily made unowned `Signal` for the reactive `zoom()`), so test threads never
see each other's. `crate::zoom::apply(os_scale)` is the one place the display's
scale and the zoom are combined; the shell reads the document's scale through
it everywhere a winit scale becomes a document's:

- `WinitWindow::scale_factor()` (the `PlatformWindow` impl) answers
  `apply(winit)`; `WinitWindow::os_scale_factor()` is winit's own, for winit's
  logical units. `ShellWindow::scale_factor()` with no window answers
  `apply(1.0)`, its fallback `window_size()` being the requested size.
- winit's `ScaleFactorChanged` becomes `display_scale_changed(os)`, which
  applies the zoom, so a display change keeps it.
- Raw `dyn Window::scale_factor()` reads that feed a document (window
  creation in `main_window.rs`, `show_window`'s re-creation, DevTools'
  creation) wrap it in `apply`; `likely_scale` applies it to an output's
  scale. `initial_surface_scale` stays the display's (winit's Wayland
  initial scale): it divides the document scales it returns by the zoom, and
  its document-side callers (`mount_scale`, `start_at_surface_scale`, the
  content-sized main mount) apply it again.
- Document (CSS) px handed to winit's logical units are multiplied by the
  zoom: the IME cursor area (`sync_ime`), a content-sized window's request
  (`follow_content_size`), the Wayland input region (`set_input_region`; X11
  gets the zoomed scale and makes device px), a layer surface's move or
  resize gesture (the pointer, and the surface's size from
  `os_scale_factor`), a content-sized window's creation size
  (`with_content_size`, its first buffer at the content's size), and a
  window's size limits (`SizeLimits::zoomed`, applied again by `apply_zoom`,
  #3296).
- Display logical px read as CSS px are divided by it: a content-sized
  window's largest size (`ShellWindow::content_max`, so a zoomed window asks
  for no more of the output), a hidden window's saved or requested size
  (`hidden_size`, what `prepare_hidden` lays out at), and the debug
  screenshot's no-window size (`logical_size`).
- A layer surface's `Moved` (`layer_moved`) is read at
  `ShellWindow::os_scale_factor()` (1x with no window): the fork sends its
  margins times the display's scale only.
- `set_zoom` sends `RinchNativeEvent::ApplyZoom` while a loop runs;
  `apply_zoom` calls `ShellWindow::rezoom` on every open window: a
  `ScaleFactorChanged` at the new scale, then the `Resized` the same surface
  is at that scale (`surface_resized`), and a full repaint. The renderer is
  not reconfigured (the surface keeps its size). A hidden window takes it from
  its new surface at `show_window`.
- Not applied: rinch-web (the browser's own zoom is the page's), Android and
  `RinchContext` (the host owns the scale). `TestApp` does not apply it
  either; its `scale_factor` is the document's scale.

Pins: `zoom::tests` (clamping, reactivity) and
`shell/rinch_runtime/zoom_tests.rs` (the viewport shrinks by the zoom, a
pointer at zoom 1.5 hits what is drawn under it, a display change keeps it;
with a fake winit window (`FakeOsWindow`): `WinitWindow::scale_factor`, a
layer surface's `Moved` and gesture start; and the content-sized creation
size and cap, `hidden_size` and the screenshot fallback).

### Outputs (`rinch::outputs`, #2414)

Public API: `crates/rinch/src/outputs.rs` — `Output` (name, logical
position and size, scale), `outputs()` and `output_tracking()` reading two
thread-local `unowned` signals made on first use (the `rinch::window`
pattern), `output_changes(before, after)` (pure: removals in `before`'s
order, then additions and changes in `after`'s, paired by `Output::id`
when the names do not disagree, `same_output`: an X11 CRTC is from a fixed
pool and a dock or profile change can give one to another monitor in a single
RandR event, which must read as a removal and an addition, not a rename), and
`publish` (one `batch`, `set_if_changed`).

**A window per output iterates ids (#2705).** `output_ids()` and `output(id)`
read the same list signal: the first maps it to ids, which stay equal through a
move, resize or rescale, and the second finds one output by id (`None` once it
is gone). They exist because a keyed `for` renders a kept key's row again when
its item changes by `PartialEq` (`for_each_dom_typed_with_key_source`'s
`eq_fn`), and a row whose item was the whole `Output` closed its `Window` and
opened another at every move or rescale (deskrinch's wallpaper). Iterating ids
keeps the row, so its window lives until the id leaves the list. `output_ids()`
is a `Memo` over the list (made with the signals, `unowned`), so a move or
rescale wakes none of its readers. `output(id)` reads a memo too, one per id
(#2837): `outputs.rs`'s `BY_ID`, made `unowned` on the first read of that id
and kept for the thread's life (a reader holds the memo it read, so one made
again would never wake it; one nobody reads is only marked stale at a change).
Its value is that output's record or `None`, so a reader runs again only when
its own output changes, appears or goes, not when another output moves or
comes; #2836's `readers_run_again_on_each_change` table pins the counts. **On an unplug the row's readers of
`output(id)` run once with `None` before the row goes**: the list write wakes
both the content's effect and the `ids` memo's `for`, and the content's effect
runs first. Pinned by
`a_per_output_windows_content_follows_its_output_and_sees_none_once_on_unplug_2705`;
the guide and `output()`'s docs say never to unwrap it. The `for`'s
re-render on item change is its documented contract (the todo pattern relies on
it), so it was left alone. Pins: `open_windows_tests.rs`
`a_window_per_output_survives_its_output_moving_resizing_and_rescaling_2705`,
`a_row_whose_item_is_the_whole_output_reopens_its_window_when_it_moves_2705`;
`outputs::tests::output_ids_stay_equal_while_output_follows_its_changes`; live,
`windows_unplug_probe` with `CHANGE_CMD`.

**Identity (#2658).** `Output::id: OutputId` (`rinch-core/src/element.rs`,
opaque, `Copy + Ord + Hash + Display` so it can be an rsx `key:`) is winit's
`MonitorHandle::native_id`, read into `MonitorReading::id`: the `wl_output`
global's name on Wayland (sctk's `OutputInfo::id`), the RandR CRTC on X11,
the `HMONITOR` on Windows, the `CGDirectDisplayID` on macOS. Each is unique
among the connected outputs and kept through a mode, scale, position or
rotation change, which is all the API promises; a re-plugged output may get
another (a new `wl_output` global, possibly another CRTC). Before it the
name was the only handle: a `wl_output` older than v4 has none, the guide's
`name.unwrap_or_default()` key gave two such outputs one window, and
`output_changes` could pair an unnamed output only while it was unchanged
(and paired same-named macOS monitors by order, so unplugging the first
read as the second's removal). Placing by id is
`LayerSurface::output_id`, below; X11, Windows and macOS always name their
outputs, so `WindowProps::monitor` stays a name.

Shell: `shell/outputs.rs`. `MonitorReading::of` reads each winit monitor
once (name, position, mode, scale, `native_monitor_rect`, and on Wayland
`xdg_output`'s logical rectangle through the fork's
`MonitorHandleExtWayland`). The placement list `connected_monitors`
(`MonitorReading::rect`, unchanged from #1884: desktop pixels, or points at
scale 1 on macOS) and the public list (`MonitorReading::output`) come from
the same reading, so `Output::name` is the string `WindowProps::monitor` is
matched against. `output` converts to logical pixels: X11/Windows the
rectangle over its scale; macOS the points as they are, with the backing
scale; Wayland the `xdg_output` rectangle, at the scale mode-long-side over
logical-long-side (rotation-proof: winit's mode is unrotated, the logical size
rotated), rounded to 1/120 (the fractional-scale protocol's unit; KWin rounds
logical sizes, 1366 / 1.25 = 1093); with no `xdg_output`, winit's reading over
its integer scale. `tracking_of`: Wayland and X11 `Live`, the rest
`Snapshot`.

The runtime publishes at the top of `can_create_surfaces` (before the window
is created and mounted, so the first render reads the list) and in
`ApplicationHandler::monitors_changed`, which also asks the window for a
frame when a signal changed or layout is pending (`proxy_wake_up`'s rule).
Nothing else in the shell publishes: a `Snapshot` list never moves, rather
than moving whenever some unrelated path happened to read the monitors. The
one other caller is `rinch::testing` (#2836): `TestApp::set_outputs`
(`testing/played_outputs.rs`) publishes the test's list with `Live`, then
does what `monitors_changed` does (each window's `follow_outputs`, a turn).
The store is the thread's (`unowned` signals in a `thread_local`), so two
`TestApp`s on one thread share it; the last `TestApp` on a thread to drop
calls `outputs::unpublish` (empty, `NotListed`), which the shell never needs.
A child the harness opens goes through `RinchRuntime::refuse_stale_output`,
an associated function both share, with the played ids as `connected`, and
only while the tracking is not `NotListed`. A child's content sizing asks
whether the layer shell is offered (`content_window.rs`,
`layer_shell_offered`): the published window roles, or, on a thread a
`TestApp` drives, the harness standing in a compositor with it
(`testing::stands_in_layer_shell`); the roles are the process's and the
harness's tests run in parallel, so it publishes none. Without it a child
was sized against the first output, not its layer surface's. The
harness's main window is sized by the shell's own `content_max_of`
(`content_window.rs`), the function `ShellWindow::content_max` calls, with
no layer position and no output chosen at run time: a copy in the harness
drifted twice (the output, then a window whose compositor sizes both axes,
which is not content-sized). Pins:
`tests/it/test_app_outputs_2836.rs`,
`testing::children::tests::a_content_sized_childs_largest_size_follows_its_output`.

Windows and macOS (in issue #2414): winit-win32's thread event-target window is
a hidden top-level, so it receives the `WM_DISPLAYCHANGE` broadcast; a scale
change may need `WM_SETTINGCHANGE` too. winit-appkit would observe
`NSApplicationDidChangeScreenParametersNotification`. Neither is in the fork.

Pins: `outputs::tests` (the diff, publishing wakes once), `shell::outputs::tests`
(units per platform, fractional, rotated and rounded Wayland scales, the
`xdg_output`-less fallback, `an_outputs_name_is_what_window_props_monitor_and_output_accept`,
tracking per backend). Example: `examples/outputs` (prints `OUTPUTS …` and
`CHANGE …` lines).

**Live test** (a nested KWin; one physical output is enough). KWin's virtual
backend makes `--output-count` outputs, and `kscreen-doctor` disables (the
`wl_output` global and the RandR output are withdrawn), enables, rescales and
rotates them while the example runs, once on Wayland and once under Xwayland.
Then `examples/wayland-bar` (`BAR_SCRIPT=outputs`), a layer surface, is moved
from one output to the other with `set_current_window_layer`, and one of its
outputs is disabled under it.

It runs inside `scripts/isolated-session.sh` (#2429), which gives it a
private runtime and XDG directories, none of the desktop's display or bus
variables, a `dbus-daemon` with no service activation, a headless KWin, and
one process group that is ended and checked for leftovers. Never run it any
other way: on 2026-11-10 an earlier, unisolated version of this procedure
started the desktop portals and the secret service with the real session's
runtime directory, Wayland display and home; one of them crashed 391 times,
and orphans were left running. With activation off, KScreen's backend (which
`kscreen-doctor` talks to over the bus) is started by the test itself, inside
the session; its path is the `Exec=` of
`/usr/share/dbus-1/services/org.kde.kscreen.service` (Ubuntu's below).

```bash
#!/bin/bash
# outputs-live.sh OUTPUTS_BINARY BAR_BINARY: the live test of #2414, run as
#   scripts/isolated-session.sh --kwin --xwayland --output-count 2 \
#     --width 1920 --height 1080 -- ./outputs-live.sh \
#     target/release/outputs target/release/wayland-bar
set -u
T=$RINCH_SESSION_DIR BIN=$(realpath "$1") BAR=$(realpath "$2")
export QT_QPA_PLATFORM=wayland

/usr/lib/x86_64-linux-gnu/libexec/kf6/kscreen_backend_launcher > "$T/kscreen.log" 2>&1 &
"$BIN" >> "$T/wayland.log" 2>&1 &
env -u WAYLAND_DISPLAY "$BIN" >> "$T/x11.log" 2>&1 &   # Xwayland
sleep 3

# Each step is marked in every log, then applied, then given time to arrive.
step() {
  echo "== $*" | tee -a "$T/wayland.log" "$T/x11.log" "$T/bar.log" > /dev/null
  kscreen-doctor "$@" >> "$T/steps.log" 2>&1
  sleep 4
}
for s in -o output.Virtual-1.disable output.Virtual-1.enable \
    output.Virtual-0.scale.1.5 output.Virtual-1.rotation.left \
    output.Virtual-0.scale.1 output.Virtual-1.rotation.none \
    output.Virtual-1.scale.2; do
  step "$s"
done

# The bar: on Virtual-0 (1920 wide), moved to the next output (Virtual-1,
# 960 wide at scale 2) every other 6 s step; Virtual-1 disabled under it
# 1.5 s after its first move there, enabled again 9 s later; the tour ends
# after eight steps.
echo "== bar" | tee -a "$T/wayland.log" "$T/x11.log" "$T/bar.log" > /dev/null
BAR_OUTPUT=Virtual-0 BAR_SCRIPT=outputs BAR_STEP_MS=6000 "$BAR" >> "$T/bar.log" 2>&1 &
bar=$!
until grep -q 'BAR move to Virtual-1' "$T/bar.log"; do sleep 0.1; done
sleep 1.5
step output.Virtual-1.disable
sleep 5
step output.Virtual-1.enable
wait "$bar"

for log in wayland x11 bar; do
  echo "### $log"
  grep -E '^(OUTPUTS|CHANGE|BAR|==)|layer surface|no wl_output' "$T/$log.log"
done
```

Before and after a run, `coredumpctl list` should show no new entry and
`~/.config/kwinoutputconfig.json` the same modification time.

Measured on KWin 6.6.6 (both instances at once), last through
`scripts/isolated-session.sh` exactly as above (2026-11-10). In the earlier
written-out session the nested KWin's request for the desktop portal failed
("not provided by any .service files"), so nothing was started on the bus,
and its `kwinoutputconfig.json` was written in the session's own `config`.
After each run nothing of the session was left, and the real
`kwinoutputconfig.json`'s modification time and `coredumpctl list` (for the
session's programs) were as before. Each step printed one
`OUTPUTS` list and the `CHANGE` it implies, and the window's table followed
(checked with the MCP `screenshot`). Wayland, from two 1920x1080 outputs:
disable gives `removed Virtual-1`, enable `added Virtual-1`, scale 1.5
`changed Virtual-0 … -> 1280x720 … scale 1.5`, rotation left
`changed Virtual-1 … -> 1080x1920`. Xwayland reports the same steps in X's
terms: one global scale (`Xft.dpi`, so every output's scale moves together)
and, while KWin rescales Xwayland, an intermediate RandR list in the old
scale followed by the `RESOURCE_MANAGER` change that settles it.

The bar (2026-11-10, with fork PR #2's head carrying #2413 too): on
`Virtual-0` it is 1920 wide; moved with `set_current_window_layer` to
`Virtual-1` (960 x 540 at scale 2) it is 960 wide, and back 1920, at each
step. Disabled while the bar was on it, `Virtual-1` took the surface with it:
rinch logged "the compositor closed the layer surface (its output went away);
making it again", and the bar came back on `Virtual-0`, 1920 wide; after
`Virtual-1` was enabled again the tour moved it there and back as before. A
move asked for an output that had just gone (an earlier run, where the move
raced the disable) is placed by the compositor, with winit-fork's warning "no
wl_output named …".

### iOS (`target_os = "ios"`)

The `windowing` shell on winit-uikit, not a runtime of its own as Android has.
User-facing page: `docs/src/guide/ios.md`. What differs from the desktop:

- **Window size** (`main_window/appearance.rs`, `create_window`): the app's
  `surface_size` is dropped before the window is made. winit-uikit takes one
  literally, and the window would cover part of the screen.
- **Touch** (`rinch_runtime/touch_input.rs`): `window_event_for` hands every
  touch and pencil event to `touch_event`, which feeds Android's recogniser
  (`shell/touch_gesture`) and dispatches what it makes; none goes on as a
  mouse. `about_to_wait` turns its clocks before layout (`tick_touches`), and
  arms the next wake last (`wait_for_touches`), since `about_to_wait_inner`
  sets the control flow. winit sends `PointerLeft` after a lift as well as for
  a cancelled touch, so only a contact still followed is cancelled. The
  contact logic is compiled for host tests (`touch_input_tests.rs`).
- **Safe area** (`note_safe_area`, `window::safe_area_insets`): published on a
  move, a resize and a scale change on every platform, and at `RedrawRequested`
  on iOS, because `safeAreaInsetsDidChange` only asks for a redraw there.
- **Keyboard** (`event_host/platform/ios.rs`, `window::keyboard_inset`): winit
  reports nothing, so an observer of UIKit's keyboard notifications keeps the
  end frame and wakes the loop. It must do no more: `becomeFirstResponder`
  posts "will show" inside winit's handler. `note_keyboard`, every turn before
  layout, converts the frame to the view's coordinates; `keyboard_cover` (host
  tested) says what of it counts. `RinchApp::set_keyboard_inset`
  (`app/keyboard_inset.rs`) publishes it, and `after_layout` runs
  `follow_keyboard`, which reveals the field or its caret
  (`reveal_above_keyboard`) when the inset, the viewport, the field or the caret
  changed, never for a scroll alone. `tree.scroll.keyboard_pan` is the range
  `<body>` has past its content while lifted. All of it is idle at inset zero.
  The safe area's bottom is what the keyboard leaves of it (`above_keyboard`).
  `sync_ime` turns the input method off for a field that has left the document
  (`typing_field_is_gone`), or the keyboard would stay up with no field.
- **Text** (`event_host/platform/ios/text_input.rs`): winit's view is only a
  `UIKeyInput`, which gets letters and a backspace, so it is never the first
  responder and `request_ime_update` is not called. `RinchTextInputView`, an
  empty `UITextInput` beside it in the window, is. Beside and not inside: a
  responder that resigns hands on to the next in its chain that will have it,
  which would be winit's, its keyboard up.
  - UIKit reads and edits the text in the middle of a key, inside winit's
    handler, so the view works on a copy, `shell::typing_mirror` (UTF-16, host
    tested), and queues a `TypingEdit` for each change. `apply_typing`
    (`rinch_runtime/ios_typing.rs`) does them on the next turn, and before any
    window event so that a touch finds the text typed before it. Text, Return,
    Tab and Backspace go as winit key events, through the path every shell
    has; a composition goes as `ImeEvent`s; a selection through
    `select_for_typing`.
  - `sync_ime`, in its own version there, then gives the view
    `RinchApp::typing_state` (`app/typing.rs`): the text, the selection and the
    keyboard the attributes ask for. Where the copy differs the field wins, and
    `UITextInputDelegate` is told. With edits still queued nothing is compared.
  - Marked text is in the copy and not in the field: rinch draws a composition
    beside the value. `reconcile` takes it out before comparing.
  - For an editor the text is the caret's textblock, one character a position.
    A text target of the app's own (`FocusTarget::Node`) has no text to read,
    `knows_text: false`, and the copy is what was typed.
  - The view has no geometry but the caret's rectangle. What needs more is
    asked of the app: the view queues an `Ask` beside the edits, in order, and
    the app answers with its own hit testing on the next turn. So Up and Down
    of a hardware keyboard (`keyCommands`) are rinch's arrow keys, and the
    space bar's trackpad (the floating-cursor methods) is
    `RinchApp::move_caret_by`.
  - `selectionWillChange:` makes the keyboard take the correction it had ready
    for the word at the old caret, with a space after it. The app has moved on
    by then, so `edit` drops what comes while `follow` is telling it.
- **Selecting text** (`rinch_runtime/ios_selection.rs` for the window,
  `app/touch_selection.rs`, host tested, for the text): UIKit's own
  `UITextInteraction` is not used. It wants a view of the text's size that
  takes the touches, and answers about geometry inside a touch.
  - **Edit menu**: a `UIEditMenuInteraction` on the text view, where the
    standard `cut:`, `copy:`, `paste:` and `selectAll:` find their target. The
    shell sets `TextContextMenuPresentation::Shell`, as Android does, so an
    app's `oncontextmenu` still comes first. `sync_text_touch`, after layout,
    opens it once the finger is up, moves it with its anchor and closes it when
    the text or the selection is another. `paste:` reads the pasteboard inside
    the call: iOS asks the user about any other read.
  - A tap is dispatched as a click, whatever it is on. `before_text_tap` notes
    the selection, and `after_text_tap` puts it back if the tap was on it.
  - **Handles** (`platform/ios/handles.rs`): two views over winit's, so that a
    touch on one is theirs and a touch beside it winit's. A drag is the
    pointer's drag-select, begun at the other end. The magnifier is
    `UITextLoupeSession` over winit's view (over the window it gives none).
  - A press in a field ends its composition first
    (`RinchApp::field_composition`): the keyboard is not told of a touch.
  - Before iOS 16 there is no such menu, and the DOM one opens; the magnifier
    is iOS 17's. A read-only field or editor has no first responder for the
    menu to be about, and has the DOM one too.
- **Colour scheme** (`color_scheme::ios_system`): winit-uikit reports no theme
  and no change of one, so it is read from `UIScreen` at the start and on every
  turn (`about_to_wait`); an unchanged value costs an atomic compare.
- **Keymaps** follow `target_vendor = "apple"`: a hardware keyboard on an iPad
  has the Mac's.
- **Elsewhere**: `open_url` (`window/native.rs`) and reduced motion
  (`UIAccessibilityIsReduceMotionEnabled`) are posted to the main thread. The
  clipboard (`rinch-clipboard/src/ios.rs`, text and HTML) calls `UIPasteboard`
  on the caller's. File dialogs: `file/ios.rs`, "iOS's file dialogs" in
  `platform.md`.

### The event-thread seam (`shell/event_host/`, #3893)

winit's loop, the real windows and the native backends belong to the **event
thread**; signals, documents and app code to the **interface thread**. With
`App::run` both are the process's main thread; `run_on_interface_thread` parts them
(next section), and this module is the one place that knows which case it is, by a
thread-local `Role`:

- `OneThread` (`App::run`, and any thread nobody named): the real winit
  objects are used and every closure runs at once, in place.
- `Interface(queue)`: closures go through the `Queue`.
- `Event`: closures run in place; waiting for the interface or a presenter fails a
  debug assertion (`assert_may_wait`, `ask_event_thread`).

**What to call.** For a window: `on_window(w, f)` (posted), `ask_window(w, f)`
(waits), `resize_window(w, f)` (posted; for calls that may grant a size at once,
which winit then sends no `SurfaceResized` for: `EventHost::take_resized` is what
the interface is owed). For anything else of the OS's main thread:
`on_event_thread(f)` and `ask_event_thread(f)`. Posts and questions share one
queue, so their order is the order of the calls. A question answers `LoopGone`
when the loop is over, also when it was already waiting. Closures are `Send +
'static`: compute what comes from a thread-local (the zoom, a signal) before.
**The event thread never waits for the interface.**

**Stand-ins.** `HostWindow` (winit's `Window`) and `HostLoop` (`ActiveEventLoop`)
answer getters from `WindowFacts` and `LoopFacts`, post setters, and make a round
trip where a call needs the answer. A setter whose getter is read back before the
next event remembers what was asked. The treatment of each method is the list in
`event_host/window_tests.rs`; a method missing there fails a test, a method winit
dropped fails to compile. A **new method with a default body** in a winit bump does
neither: look for them.

**Casts live in `event_host/platform.rs`** (and `platform/{x11,win32,macos}.rs`):
every `…Ext…` trait, `cast_ref` to a backend's type and raw handle. They fail on a
stand-in, so the runtime calls that module's functions, which reach the real window
in either case. `source_tests.rs` fails for a cast anywhere else in the crate.
On an interface thread softbuffer is given raw handles taken on the event thread.

**Who else goes through it.** Beginning an asynchronous dialog (`Parent::begin`); a
blocking one stays on its caller's thread (`dialogs/blocking.rs` says why). Hotkeys on macOS
(`hotkey/host.rs`). macOS notifications. The native menu and the tray, as plans
(`docs/internals/menus.md`).

**Tests.** `test_host::TestHost::start()` makes the test's thread the interface and
starts an event thread; `os_window` puts a fake OS window there and hands back a
`HostWindow`. `over_host_window! { a_test, … }` runs the enclosing module's tests
once more that way; a runtime test that uses `FakeOsWindow` belongs in it.

### The interface thread (`shell/interface_thread/`, #3893)

`run_on_interface_thread` (guide: `docs/src/guide/interface-thread.md`; design:
`docs/design/interface-threads.md`), on the desktop systems; never run on Windows and
macOS. The process's main thread
becomes the event thread; `rinch-interface` runs `build` and the whole `RinchRuntime`,
over the stand-ins above. **The event thread never waits for another of rinch's
threads.** The interface may wait for the event thread (round trips) and, 2 s at most,
for a presenter; a presenter waits for neither. At its end it also waits, 1 s at most, for
surface workers in a step (`FinishAtExit`; `game-engine.md` "Surface workers").

| File | What |
|---|---|
| `mod.rs` | the entry points, `serve` (the event thread's life), `end_process` |
| `relay.rs` | the event thread's `ApplicationHandler`: presenter, raw input, then the mail |
| `mail.rs` | event thread to interface, in order; a stuck interface's pointer moves are merged past 10 000 |
| `run.rs` | the interface's loop: mail, queue, timers, `RedrawRequested`, `publish_raw_input` at the end of each turn |
| `closes.rs`, `ending.rs` | unanswered close requests, `on_unresponsive`, how the two threads end |

**What the event thread does alone.** It tells a presenter the window's size and
whether it is seen (`event_host/presenters.rs`), and routes raw input and holds the
pointer lock (`event_host/raw.rs`, `docs/internals/game-engine.md` "Raw input").

**An event older than the facts.** The interface publishes the map, the focus and what
it refuses; each press is counted, and its word on the keyboard is taken only when it
has handled the last one (`Published::seen`). A `RawMark` sent before an event says
what became of it: the interface goes by the mark, not by the handlers set by then.

**Dialogs.** An asynchronous file dialog is published as a refusal the moment it is
shown, not at the end of the turn. A blocking one stops the interface before it could
publish anything, so `event_host::dialogs::BlockingDialog` posts its opening and its
end: meanwhile raw surfaces get no presses, wheels or keys, and close requests are not
counted; patience starts again when it closes.

**An ordinary end.** The runtime's loop returns, its thread-locals drop (windows
included, each after its presenter has ended), `rinch-interface-end` joins the thread
and wakes the event loop, which runs what is left in the queue and exits. A panic goes
the same way and is resumed on the main thread. If winit's loop ends first, it waits 5 s
for the interface, then leaks the windows.

**A presenter the driver holds.** The interface gives up on it after 2 s and leaks its
stand-in; the event thread, which has the real window, keeps each presenter's
`Reports` until it has ended, and hides and leaks a window still in use
(`Presenters::uses`), when it is closed and when the program ends.

**A redraw from another thread** (`Redraws::ask`, a worker's `submit_frame`) wakes the
interface's loop through its mail, as winit's `request_redraw` would. On X11 a software
present also wakes the event loop, which flushes the connection the two share: softbuffer
does not, and an idle app's last frame would stay in the buffer
(`softbuffer_renderer.rs::send_off`).

**An unresponsive end.** A second close request 5 s after an unanswered one starts
`rinch-unresponsive`, which asks the app. On `Exit` it posts to the event thread: stop
every presenter's mailbox, hide the windows. It waits for the presenters'
`Reports`, 2 s in all, and calls `_exit(1)`: not `exit`, whose handlers would take the
graphics driver apart under the interface that still uses it.

**Refusals, on the GPU renderer.** `layer_shell/refusal.rs`: every layer window, at the
three places one can be asked for (the main window, `open_window`,
`set_current_window_layer`), only where the compositor has a layer shell;
`window_roles().layer_shell` is `false`. It asks `renderer::windows_want_gpu`: the build has
`gpu-renderer`, and the choice is not `Software` or the app set the device up itself. Popups
are not refused: each has a presenter thread. The
software renderer has layer windows: winit's commits on the event thread may fall anywhere among
its requests, since a shared-memory buffer carries no sync points.

**Windows and macOS.** Written from the code of winit, softbuffer and rfd and the
systems' documentation; **no app has run this way on either** (2026-12-28). The logic is
tested on Linux. What is theirs alone:
- *Before the loop.* `build` and the start of `App::run` already need the main thread (muda's
  bar, a tray icon), and the loop comes later, as the app's options choose it. So the main
  thread answers the queue from the beginning (`interface_thread/start.rs`), on every system.
  A blocking file dialog asked for then is shown by the main thread itself.
- *Software frames, macOS.* Only the main thread may draw on an `NSView`, and softbuffer
  refuses elsewhere. `shell/softbuffer_hosted.rs` keeps the real surface in `EventHost`,
  hands it a copy of the newest frame, and drops it before its window.
- *Touchpad, Windows.* DirectManipulation reports on the window's thread, so the relay hooks
  each window (`ensure`) and takes the gestures at its `about_to_wait`. The runtime does both
  only with one thread.
- *Blocking dialogs* run on the interface's thread. A closure sent to the event thread runs
  inside winit's handler, and a dialog's nested loop there would make the next event a
  re-entry: winit-win32 buffers it until the dialog closes, winit-appkit panics. On macOS rfd
  hands a file dialog to the main run loop itself, outside the handler; its blocking message
  dialog would stop that loop, so the asynchronous one is waited for instead, on every thread of a
  process with an interface thread (`is_anywhere`).
- *Drags, macOS.* A drag keeps its id (`draggingSequenceNumber`) when it enters again, so
  `FileDrags` and `HostLoop` both count `DragEntered`s (`Entry`) and the interface asks about
  the one it handles.
- *`drag_window`, macOS.* AppKit wants the press; a trackpad's pressure event may have come
  since, and winit panics with no current event. `platform/late_drag.rs` decides: the current
  event, a press made for the purpose, or none once the button is up.
- *The unresponsive end, Windows* is `TerminateProcess`, for `_exit`'s reason.
- *Quit, macOS.* `terminate:` drops the relay, which waits its 5 s for the interface; then
  AppKit calls `exit` whatever the interface does.

**What must be in a frame's own commit is waited for.** A posted request can reach the
compositor after the frame that needed it. Two are round trips for that reason:
- `platform::set_input_region` with `commit: false` on Wayland. The region is staged for
  the present that follows; posted, it went out a commit later.
- `resize_window`, for a content-sized window's new size and a layer surface's turn. The
  new content was painted once at the old size and shown stretched. A size granted at once
  is the caller's to handle, as with one thread, and no `SurfaceResized` follows. Mail
  already on its way has the size from before: it carries fewer `WindowFacts::grants`,
  so its facts and its `SurfaceResized` are skipped (`RinchRuntime::window_news`). Handled
  late, it would pass for the compositor's answer to the last ask and limit the content's size to it.

**A file drag's source is answered on the event thread** (`event_host/file_drags.rs`). It hears
whether the drag is accepted with its first position, may drop right after, and winit ends a drop
nobody has asked the data of. So the event thread accepts a drag that offers a URI list and asks for
the list as the events come, at the moments `OsFileDrag` does with one thread, and keeps the types and
the request for the interface, which may get to the events after the drag is over.

**A closed popup ends the queue's run** (`Queue::run`). winit takes a popup down only at the
end of its loop's iteration, and one made before that is a protocol error. The runtime
puts a close and the next open in separate turns of its own loop, but the event thread can find both
in its queue at once. So after a popup's close the rest waits for the next iteration.

**Software pacing on Wayland** (`shell/soft_pacing.rs`). winit's `pre_present_notify`
asks for the frame callback of the *next* commit; from another thread it could miss the
commit it belongs to. So there the monitor's interval paces the frames, as on X11.
Accepted: a frame can be a refresh late, and a window out of sight goes on drawing.

**Tests.** `crates/rinch/tests/interface_thread_ends_3893.rs` (a real app on a private
Xvfb: stuck, busy, in a blocking dialog, panicking, and idle until a worker submits a
frame), `raw_input_stuck_3893.rs` (raw
input and the lock with the interface stuck) and `interface_thread_services_3893.rs` (a
dropped file, a global hotkey, the tray and an assistive technology's action, on a private
D-Bus as well), all `harness = false`; the unit tests are
beside the code, and `raw_events_tests/two_threads.rs` runs the raw input table over a
`TestHost`. By hand on 2026-12-27, on lavapipe: `gpu-surface --interface-thread
--raw-input --stuck` and `ui-zoo-desktop --interface-thread` under Xvfb, headless sway
and headless KWin (pointer lock, relative motion and two close requests included);
with the interface stuck, both compositors got 60 commits a second.

**The live tests with an interface thread.** The probes they start
(`crates/rinch/examples/*_probe.rs`, `hide_show_geometry.rs`) run through
`examples/support/probe_run.rs`: set `PROBE_INTERFACE_THREAD=1` for a test's documented
command and the same test runs that way. `POPUP_INTERFACE_THREAD=1` does it for the
`popup-menu` example, so for `scripts/popup-measure.sh`. On 2026-12-27 all passed both
ways with the software renderer: activation tokens and raising (sway, KWin), focus and an input
method (sway, labwc), first-frame scale and input regions (sway), layer surfaces (KWin),
geometry over hides (Xvfb, KWin), popup menus (sway, labwc, KWin).

GPU popups the same day, on lavapipe, in headless sway and KWin (`RINCH_RENDERER=gpu
POPUP_TOPLEVEL=1 POPUP_PRESENTER=1 POPUP_INTERFACE_THREAD=1`, with `scripts/popup-input`): a menu, a
submenu and one on that; Escape closing the topmost only; a press on the button closing the
chain; 10 rounds of two opens each with a press right after each close; 16 menus closed by Escape,
half of them opened while the last one was closing; and the interface stuck for 3 s with a menu open,
where its picture went on (seen in sway), an Escape waited and then closed it, and a press outside the
app closed it (`Dismissal::System`) once the interface was back. No protocol error.

**Accessibility with the tray or `file-dialogs` in one build** (an interface thread or not) works since
#3930: `accessibility.md`, "zbus and tokio". The services test runs in both of zbus's modes.

### Pointer lock and raw motion (#2092)

State and API: `crates/rinch/src/pointer_lock/` (private module, re-exported
through `rinch::window`), per thread: the lock state in `mod.rs`, motion
delivery and `on_pointer_motion` in `motion.rs`, the tests' `FakeHost` in
`test_host.rs`. `HELD` is the lock asked for or held (its
`PointerLockTarget` — `Window` or `Element(NodeHandle)` —, the
`RenderSurface` id that asked, if one did, and the asking app's `doc`: the
element's `doc_key`, else `current_dispatching_doc`, `None` from outside any
dispatch); `MODE` is the granted mode, mirrored
into a lazily made `unowned` signal that `pointer_lock()` reads; `HANDLERS` are
the `on_pointer_motion` handlers (removed by `on_cleanup` of the ambient owner;
with no owner, by dropping the `#[must_use]` `PointerMotionSubscription` or
`cancel`).
`pointer_lock_changed(Some)` with nothing in `HELD` changes nothing and answers
`false` (it used to adopt the grant as a window lock, which turned a withdrawn
request into a lock). The grab is a `PointerLockHost`'s
(`set_pointer_lock_host`; a swap releases a held lock through the old host
first). `lock` answers `Ok(Some(mode))` (granted now: desktop), `Ok(None)`
(pending: the browser, confirmed by `pointer_lock_changed`) or `Err`; a host is
called out of its cell (`with_host`), so it may call back in.

Release paths, all through `release()` (host `unlock` once, mode `None`):
`exit_pointer_lock`; `RinchApp::handle_event`'s first step — `prune()` (an
`Element` target that is no longer `NodeHandle::is_connected`, checked on every
event, `AboutToWait` included), `WindowFocus(false)` (`window_blurred`), and
a `KeyDown(Escape)` while a lock is granted (`escape(doc_key, fresh)`: released
and the event returned with only `RequestRedraw`, so DnD's Escape, the dismiss
stack and every key handler never see it). Both act only on a lock whose
`doc` is the handling app's (or `None`): several `RinchApp`s share the
thread's state (embedded contexts), and another's blur or Escape used to end
this one's. `ESCAPE_HELD` keeps that Escape's later presses that are not
`KeyRepeat::Fresh` (repeats, and `Unknown`) consumed until its `KeyUp`
(`escape_released`), a fresh press or a blur — a held Escape's repeats used to
reach the dismiss stack and close a modal; `unregister_render_surface` (`surface_gone`, at the surface's unmount,
before any event); `hide_window` (`set_pointer_lock_host(None)`, before the
window is dropped). The host's own loss (`pointer_lock_changed(None)`) clears
without calling `unlock`.

Desktop shell (`shell/pointer_lock.rs`): `WindowPointerLock` holds the main
window as a `Weak<dyn Window>`, installed by `create_window` and `show_window`
(`install_pointer_lock_host`). `grab` refuses an unfocused window
(`PointerLockError::NotFocused`, `Window::has_focus`): X11's `Confined` is an
active `XGrabPointer` the server grants an unfocused window, which then caught
and hid the pointer over a window a click could not focus, with Escape going
elsewhere and no focus loss to end it. Then it tries `CursorGrabMode::Locked`, then
`Confined` (winit-x11 has no lock; it reports `NotSupported`), then hides the
cursor; `ungrab` is `None` + visible. `device_event` sums
`DeviceEvent::PointerMotion` into `pending_motion` (`MotionSum`) only while
`wants_motion()` (a lock granted or a handler registered), and
`flush_pointer_motion` hands it to the app as one `PlatformEvent::PointerMotion`
at the start of each `window_event` and in `about_to_wait`. While a lock is
granted the `PointerMoved` arm keeps the move in `held_pointer_move` instead
of queueing it, so the document's pointer stays where the lock found it
(Confined on X11 still moves the cursor); `restore_held_pointer_move`, in
`about_to_wait`, queues it once the lock has ended (unless a newer move
waits), so hover is not left stale, and the KeyboardInput arm skips `try_menu_shortcut` for Escape.
`RinchApp` dispatches `PointerMotion` through `dispatch_pointer_motion` (the
surface holding a granted lock hears `SurfaceEvent::PointerMotion`, then the
handlers, in one batch, untracked) and resolves layout when a handler dirtied
it. winit delivers device events only while the window is focused
(`DeviceEvents::WhenFocused`, the default; rinch does not change it). Measured
live in a headless KWin with Xwayland in an isolated session
(`scripts/isolated-session.sh --kwin --xwayland -- env POINTER_LOCK_LOG=1
POINTER_LOCK_AUTO=1 timeout 5 target/release/pointer-lock`, and the same with
`env -u WAYLAND_DISPLAY` for Xwayland): Wayland grants `Locked`, Xwayland `Confined`, and
under Xwayland XTest's relative moves arrive as raw motion and Escape releases.
Each raw motion arrives once under the X11 grab since the winit-fork fix for #2114
(see "winit Fork" below); before it, the server's second copy doubled the deltas.

Web (`crates/rinch-web/src/pointer_lock.rs`, installed by
`ensure_event_delegation`): `BrowserPointerLock` resolves the target
(`document.documentElement`, or `web_document::element_of`), answers
`Some(Locked)` at once when `pointerLockElement` already is it, else calls
`requestPointerLock` through `Reflect` (so the promise Chrome and Firefox
return can be caught) and answers pending; either way it records the element
in `REQUESTED` (and whether it is granted), which `unlock` clears.
`pointerlockchange` (`on_change`) marks the request granted when the browser
locked the element asked for; a lock on any other element, or after the
request was withdrawn, is given back (`exitPointerLock`, rinch told `None`);
a lock lost after its grant is reported; an unlock while a request is pending
is waited through. `pointerlockerror` (`on_error`) ends a pending request and
gives back whatever the browser still holds (a refused move from A to B used
to leave A locked and labelled B's). While a lock is granted the canvas's
`pointermove` sends the surface nothing, as on the desktop; a capture-phase
passive `mousemove` on the document feeds `movementX/Y` to
`dispatch_pointer_motion`. The browser ends a lock itself on Escape, blur and
the locked element's removal. Measured (headless Chrome 155, a CDP click): the
click on the canvas locks it, CDP moves arrive as `movementX/Y`, and
`exit_pointer_lock` and the surface's unmount each end it; a CDP Escape does
not (it skips the browser's own Escape handling), so the browser's Escape has
no automated test. Firefox (Playwright's build, through geckodriver): the
synthetic half and the refusal of an ungestured request.

Element liveness is `NodeHandle::is_connected`, whose id carries a slot
generation; the desktop slab reuses slots at generation 0 until #723's second
half, so a handle to a freed node whose slot went to a new attached node still
reads as connected there.

Pins: `pointer_lock::tests` (incl. an unowned subscription dropped, a grant
with no request), `shell::pointer_lock::tests` (lock vs confine, unfocused
refused, cursor), `shell::rinch_runtime::actions::pointer_lock_2092_tests` (device motion summed
and gated, hide), `app/tests/pointer_lock_2092_tests.rs` (motion to the surface and
the handlers, focus loss, Escape consumed ahead of the dismiss stack and an app
key listener, its repeats, another app's blur and Escape, a surface's and an
element's unmount, confine reported), the runtime's held move restored,
`rinch-web/tests/it/pointer/pointer_lock_2092.rs` (Chrome and Firefox),
`rinch-web/tests/pointer_lock_real_2092.rs` (trusted input,
`run_real_keys.sh`, which `real_keys.mjs`'s `RINCH-REAL-MOVE` serves).
Live: `examples/pointer-lock` with `POINTER_LOCK_LOG=1 POINTER_LOCK_AUTO=1`.

### Activation Tokens

`rinch::windows::request_activation_token(callback)` (#2501, `activation.rs`)
asks the compositor for an xdg-activation token for the current window, to
hand to a program the app starts (`XDG_ACTIVATION_TOKEN`, or the
`activation-token` platform data of a D-Bus activation), so that program's
first window gets the focus. Wayland only: winit's X11 backend answers the
same request with a startup-notification ID, a different mechanism this API
does not offer.

- **Only from a user action.** `RinchApp::handle_event` holds
  `app::user_input::enter`'s guard while it dispatches a `KeyDown`, a
  `MouseDown` or a `MouseUp`; a request made with none (a timer, an effect, a
  move, a wheel, a later turn, another thread) is answered
  `ActivationTokenError::NotFromInput`. The release counts, as a browser
  grants user activation on `pointerup`: rinch fires an `onclick` on the
  release for an element with a pending drag whose threshold was never
  crossed (`on_mouse_up` in `pointer_release.rs`), and `onmouseup` is a
  deliberate act. The fork takes the seat and serial of the window's latest
  input itself (see "winit Fork"): during a key's dispatch the key press,
  during a button's the button's press, since the fork notes a press and not
  its release (Mutter accepts only the press's serial). Either is a serial
  the compositor sent the client for that click, which is what wlroots and
  KWin check, so the fork needs no change for releases.
- **The callback stays on the UI thread.** It is parked
  (`rinch_core::park_main_callback`) under the ambient owner and the asking
  document, and only its `MainCallbackId` travels in
  `RinchNativeEvent::RequestActivationToken`, whose queue is `Send`. A
  component unmounted before the answer is never called (the parked
  callback's owner is checked at resume, the rule of
  `reactive-rendering.md` #141); otherwise it is called exactly once, untracked
  (`untracked_handler`), and always in a later turn: every answer goes through
  `activation::answer`, which queues the resume on the main-thread queue.
- **The window is the asking document's.** The native event carries the
  sending document (#2416 3b), so `role_for_doc` gives it to that document's
  window, which calls winit's `request_activation_token`.
- **Pending requests are kept by winit's `AsyncRequestSerial`**, in
  `shell::activation_tokens`, with the asking window's `facts_key`; not on
  the `ShellWindow` by `WindowId`. winit delivers
  `WindowEvent::ActivationTokenDone` even after the window that asked was
  dropped, under that window's id, and a window made later can have the same
  id (a Wayland window's id is its surface object's address), so
  `RinchRuntime::window_event` takes the event before it looks the window up,
  and the serial alone finds the request.
- **A window that goes ends its requests.** Whether a compositor answers for
  a surface that is gone is its own choice (it may answer with a token that
  grants no focus, or never), so `ShellWindow::hide_window` and the DevTools
  window's close call `activation_tokens::window_gone`, which answers each of
  the window's requests `WindowClosed`; an answer that comes after is dropped.
  A request whose window is already hidden when the shell handles it is
  answered `WindowClosed` too. Hence the rule the API states: an app that
  hides after starting something hides in the callback.
- **No refusal error.** The protocol always answers with a token; what it is
  worth (focus, or only urgency) is decided when the child uses it.

Tests: `app/user_input.rs` (what counts as a user action),
`shell/activation_tokens.rs` (an answer by serial, once; a window that goes
ends its own requests and drops their late answers),
`shell/rinch_runtime/activation.rs` (refused outside a user action, once and in a
later turn; inside a key press it reaches the shell as the asking document's
request; a drag source's `onclick`, which comes on the release, asks and is
not refused; a move handler is refused; an unmounted component is never
called). Live, on a compositor:
`tests/it/activation_token_2501/`.

**Using a token given to the app** (#2817) is the other direction: a
single-instance app's second launch takes the token it was started with
(`take_launch_activation_token`) and hands it to the running copy, which
calls `activate_current_window_with_token` (see "Focus" above for the
shell's side). The protocol answers nothing to an `activate`, so there is no
callback and no error: a token the compositor does not trust changes
nothing. Live: `tests/it/activation_token_2501/raise_2817.rs`, a submodule of the
2501 test (its sway, keyboard, waiter and probe): the probe
(`examples/activation_token_probe.rs`, with `PROBE_ACTIVATE_FILE`) is mapped
first, the waiter maps over it and takes the keyboard, Enter is pressed into
the waiter, which asks for a token naming that press, and the token goes to
a second run of the probe as `XDG_ACTIVATION_TOKEN` (`PROBE_RELAY_TO`), which
takes it, checks the variable is gone, and writes it to the file the first
probe watches. The first probe then activates its window with it and gets
the keyboard back. Two controls: `focus_current_window()` (no token, what an
app could do before) and a token the waiter made for itself with no input
serial both leave the keyboard with the waiter. A window *made* with a token
(a first launch's, or a hidden window shown by a request with one) cannot show
a difference in focus there, since KWin and sway focus a new window when it
maps; its two tests read the probe's `WAYLAND_DEBUG=client` log instead and
check that `xdg_activation_v1.activate` names the new surface before that
surface's first commit.

### Overlay windows (non-activating, click-through, skip-taskbar)

`WindowProps::non_activating`, `click_through` and `skip_taskbar` (#1519,
`shell/overlay_window.rs`) make a window that never takes keyboard focus or
activation — on creation, on `show_current_window`, or on a click — while its
DOM still takes pointer clicks. The decision is pure (`WindowSteps::plan`, per
`Backend`), executed as an ordered action list (`after_create_actions`, also
pure). A window without the three fields gets **no** action — no hit-test call
— and a tray re-show is not moved to `WindowProps::x/y` (only the first
appearance is placed; a re-show comes back where it was hidden, #1546). On Windows and X11 a window that needs a tweak
winit cannot make at creation is created hidden, adjusted, and then shown:

- **Windows**: the window procedure is replaced (`SetWindowLongPtrW`) so
  `WM_MOUSEACTIVATE` answers `MA_NOACTIVATE` and every `WM_STYLECHANGING` of
  `GWL_EXSTYLE` re-adds `WS_EX_NOACTIVATE` / `WS_EX_TOOLWINDOW` (minus
  `WS_EX_APPWINDOW`) — winit rewrites the whole extended style on every flag
  change (`set_cursor_hittest`, `set_visible`), so setting them once is not
  enough; `with_active(false)` gives the first show `SW_SHOWNOACTIVATE`.
- **macOS**: winit's `with_panel(true)` (a `NonactivatingPanel` `NSPanel`),
  then `setBecomesKeyOnlyIfNeeded:YES` and `setHidesOnDeactivate:NO` through
  `objc2`. **Not** created hidden: in winit-appkit `set_visible(true)` is
  `makeKeyAndOrderFront` whatever `active` says, which would make the panel
  key; only the creation-time show honours `with_active(false)`
  (`orderFront`). A tray re-show re-creates the window, so it takes the same
  path. A click on the inactive panel acts at once: winit 0.31.0-beta.3
  removed `with_accepts_first_mouse` (which rinch set to `true`) and always
  accepts the first mouse, tagging that press `is_macos_activation_click`,
  which rinch does not filter (#1962).
- **X11**: `WM_HINTS.input = False` and `_NET_WM_STATE_SKIP_TASKBAR` /
  `_SKIP_PAGER` written over a separate `x11rb` connection before the map,
  then a round trip; `always_on_top` is asked again after the map, since a
  level set on an unmapped window is a client message the WM ignores.
- **Wayland** (#1523, `shell/layer_shell.rs`): xdg-toplevel cannot refuse
  focus or a taskbar entry (KWin decides activation at map time and ignores
  winit's `with_active(false)`), so a `non_activating` window (or
  `WindowProps::wayland_layer_shell: Some(true)`; `Some(false)` opts out,
  `skip_taskbar` alone does not opt in) is a `wlr-layer-shell` surface instead,
  through the winit fork's `WindowAttributesWayland::with_layer_shell`
  (`zwlr_layer_surface_v1` on the window's `wl_surface`; its configure goes
  through the window state's ordinary resize path, so both renderers and
  input are unchanged; see "winit Fork" below). Layer `top`, keyboard none (on-demand when forced and
  not non-activating), anchored top-left with the #1546 position as margins
  (output-relative logical px; no position = unanchored, compositor-centred),
  `WindowProps::output` / `set_current_window_output` by connector name. The
  compositor has no move or resize for it, so `AppAction::DragWindow` /
  `DragResizeWindow` (`data-drag-window`, `resize_inset`,
  `start_window_drag` / `start_window_resize`) start a `layer_shell::Gesture`
  that the shell's `PointerMoved` intercept follows (consuming the moves) and
  that starts only while the primary button is held (so does a
  `start_window_*` call on any window). It belongs to the pointer whose press
  asked for it (`Gesture::pointer`, #3951): only that pointer's moves drive
  it, and only its press, its release or its being taken away ends it; the
  events of other pointers go to the page, and none of them takes the gesture
  over while the first is down (pinned in `rinch_runtime::touch_cancel_tests`); the fork commits a
  margin change at once and sends only requests the bound layer-shell version
  has. **A move is confirmed in the event stream** (PR #1597): after a
  margin commit the fork sends a `wl_display.sync` and, when its callback is
  done, pushes `WindowEvent::Moved` (the margins times the scale) in order
  with the pointer's events; `LayerState` (`layer_shell.rs`) reads each
  pointer position against the origin the last `Moved` reported
  (`LayerState::applied`), never against the position last set, and drops
  none. Reading against the last set position added each move again for
  every position already on its way (one burst read in one batch ran the
  window to 18380,11040); dropping positions until the compositor caught up
  put fast drags 30–590 px off. Measured in a nested KWin with fake input:
  60 moves at 0–16 ms apart all land exactly under the pointer, and nothing
  moves after the release. Pins: `layer_shell::tests::a_drag_lands_under_the_pointer_at_every_lag`,
  `rinch_runtime::main_window::layer_drag_tests`. The compositor closes a layer surface whose output went away: the
  shell's `CloseRequested` for a layer surface re-creates it
  (`layer_surface_closed`, output name dropped; with no output left it retries
  every second) instead of quitting. A
  mouse `PointerEntered` now queues a pointer move for every window, so a press
  with no move before it is judged where the pointer is. Where the compositor
  has no layer shell (GNOME) the fork makes an xdg-toplevel and one
  `tracing::warn!` says so (`AfterCreate::CheckLayerShell`);
  `current_window_surface_kind()` answers which. Tested live in a headless
  KWin in an isolated session (`scripts/isolated-session.sh --kwin -- env
  OVERLAY_SCRIPT=1 target/release/wayland-overlay` runs the scripted part;
  no focus taken on map, click, hide/show; move,
  resize, output, hide/show geometry; software and GPU); the GNOME fallback
  is not (no such compositor on the host). An app's own configuration of
  the role (`WindowProps::wayland_layer`, #2413) is the next section.
  `App::prefer_x11(true)`
  builds the event loop on X11 whenever `DISPLAY` is set (XWayland), and
  falls back to the default backend with a warning when that server refuses
  the connection.
- **Click-through** is an empty input region (`overlay_window::set_input_region`
  with an empty slice, below). On X11 winit's XFixes requests are refused (it
  never negotiates the XFixes version), so rinch sets the `ShapeInput` region
  itself over its own x11rb connection (`xfixes_query_version` first) and
  restores `None` to turn it off; on Wayland it goes through the winit fork's
  `set_input_region` and is **committed at once** (#2741: winit's
  `set_cursor_hittest` set the region and never committed it, so a toggle on a
  window that drew nothing new waited for its next frame); on Windows and
  macOS it is `set_cursor_hittest(false)`. It is kept by the runtime
  (`ShellWindow::click_through`) across a hide/show re-creation;
  `set_click_through_current_window` posts `RinchNativeEvent::SetClickThrough`,
  which the shell applies without reaching the app.

#### Input regions (`WindowProps::input_region`, #2741)

`InputRegion::{All, None, Painted, Marked}` (rinch-core, with
`INPUT_REGION_ATTRIBUTE = "data-input-region"`). The pieces:

- **Computation** (`app/input_region.rs`): `compute(tree, mode)` is
  `hit_testing::hit_test_node` run forwards. Where the hit tester moves a probe
  point into each box (`descend`: the fixed hoist, the IFC content-box offset,
  the inverse transform, the body re-seed), this moves each box out by the same
  steps, keeping an `Affine` to the viewport and a viewport-space clip. A
  stacking root walks the *same* cached sequence the hit tester probes
  (`hit_testing::plain_paint_order`, the hit cache's), so a hoisted box is
  under exactly the clips `PaintOrder::clips_for` gives it, and a fixed entry
  escapes its root's own clip (#545). A box's contribution is its transformed
  border box's bounding box cut by the clip; a rounded box (when the transform
  keeps rectangles rectangles) is cut into strips (`rounded_strips`: a middle
  band, and up to six strips per corner band, each inset at the ellipse's depth
  at the strip's middle row). `Painted` counts `paints_own_box` (a non-zero-alpha
  background colour, any image layer, a visible border side, a replaced element
  or form control by tag, `data-render-surface`/`data-viewport`) and, for an IFC
  root, each line of its text (`text_lines`, parley's line offset/advance and
  block min/max coords). Not hidden (`visibility::hides_own`, with the
  `shows_below` descent for a visible child of a hidden box), not
  `pointer-events: none`. The attribute is looked up the **DOM** ancestors
  (`nearest_mark`), not the walk's path, because a hoisted box is visited from
  its stacking root. Rects inside another are dropped (`dedupe`).
- **Invalidation** (`InputRegionState`): keyed on `(hit_cache.generation(),
  tree.region_generation, logical viewport)`. The hit cache's generation moves
  on every mutation, style resolution, layout and scroll (`hit_cache` module
  docs), so a still window computes once. It does **not** move for a
  transition or animation tick that writes a new `transform` value (the hit
  cache keys only whether it is `none`, so a slide from `translateX(200px)` to
  `0` never moved it, review of #2741) or fades a colour from alpha 0. So the
  ticks (`transition::tick_transitions`, `animation::tick_animations`) bump a
  separate `NodeTree::region_generation` when the node has a `transform`
  transition/animation, or when `hit_cache::region_paint_key` (which of the
  background, underlay and border colours have any alpha) differs before and
  after. Apart from the hit cache, so a pointer move keeps its memo through
  such a tick; only `Painted`/`Marked` windows read it. A sliding popup
  therefore recomputes the region per frame while it slides. `All` and `None`
  walk nothing. The `data-input-region="none"` lookup walks the DOM ancestors,
  memoised per node for one computation (`Walk::excluded`).
- **Sending** (`shell/rinch_runtime/input_region.rs`): each paint computes the
  region from the layout it draws and, if the pixel rects (`to_pixels`, edges
  rounded outwards) differ from what the OS window was given
  (`ShellWindow::applied_region`, keyed by the winit window id so a re-created
  window is given its region again), stages it **right before the present**:
  `paint_software_at` just before `present_frame`, `paint_gpu_at` just before
  `last_gpu_frame`/`paint_frame` (nothing between there and the present
  commits; any layer-shell size request of the turn was committed earlier, by
  winit). On Wayland the region is double-buffered, so it lands in the commit
  that attaches that frame's buffer. A paint that then presents nothing (an
  unchanged software frame, a GPU present skipped for a stale swapchain:
  `WgpuRenderer::presented`) commits the surface itself (`commit_input_region`),
  with the buffer it already shows, which is the frame the region came from. A
  GPU present held for a frame callback (#2669, `WgpuRenderer::held`) is not
  committed: the frame goes out at the redraw the hold asks for, and the staged
  region with it. A new OS window starts at
  `All` without a request. A mode change (`RinchNativeEvent::SetInputRegion`, or
  a click-through toggle) invalidates the state, sends `All`/`None` at once
  committed, and asks for a redraw for `Painted`/`Marked`. Counters:
  `input_region_computes`, `input_region_nodes_visited`, `input_region_sends`
  (all `0` for a window left at `All`).
- **Platforms** (`overlay_window::set_input_region`): X11 builds an XFixes
  region from physical-px rects (`x11::set_input_shape`); Wayland calls the
  winit fork's `WindowExtWayland::set_input_region(rects, commit)` with
  surface-local logical px; elsewhere only `set_cursor_hittest` (false for an
  empty region), so Windows and macOS take the pointer everywhere for
  `Painted`/`Marked`. `WM_NCHITTEST` → `HTTRANSPARENT` would pass a press only
  to windows of the same thread, and `SetWindowRgn` also clips what the window
  draws; neither is done.
- **rinch's own dispatch**: the desktop press handler drops a press outside the
  region **as sent** (`AppliedRegion::takes_press_at`: the whole-pixel rects,
  edges rounded outwards, so a press the compositor delivers just inside a
  rounded edge is kept) before it reaches the app, on every platform.
- **X11** negotiates XFixes once per connection (`XFIXES_NEGOTIATED`), not per
  region.
- **Not counted by `Painted`** (documented on `InputRegion::Painted`): an
  inline element's background padding above or below its line, a scroller's
  scrollbars outside its content's boxes; text with a transparent colour is
  counted (lines, not pixels).

Tests: `app/tests/input_region_tests.rs` (painted/marked/nested/transformed/
scrolled/hidden/rounded/recompute/press filter) and the live
`tests/it/input_region_2741/` on headless sway with a virtual pointer (a gap click
reaches the window below with `Painted` and not with `All`; the region goes in
the commit of the first buffer of the grown size; a click-through toggle needs
no frame), driven by `examples/input_region_probe.rs`.

**Level and workspaces** (#1549): `WindowProps::level: WindowLevel`
(`Normal` / `Floating` / `StatusBar` / `ScreenSaver`, macOS's names;
`always_on_top` is `Floating`, read through `WindowProps::effective_level()`)
and `visible_on_all_workspaces`. Every raised level is winit's `AlwaysOnTop`
at creation (`HWND_TOPMOST`, `_NET_WM_STATE_ABOVE`, `NSFloatingWindowLevel`),
and is re-asserted after an X11 map; macOS then `setLevel:`s 25 or 1000 for
`StatusBar` / `ScreenSaver`. All workspaces: macOS `canJoinAllSpaces |
fullScreenAuxiliary`; X11 `_NET_WM_DESKTOP = 0xFFFFFFFF` +
`_NET_WM_STATE_STICKY` before the map (so the window is created hidden);
**Windows and Wayland nothing**. On macOS `skip_taskbar` now adds `ignoresCycle
| stationary` (out of Cmd-` and Mission Control; Cmd-Tab is the app's
activation policy, #1528). Collection bits are merged into the window's own,
dropping the ones AppKit says exclude them (`overlay_window::mac::merge`). The
steps come from the props on every creation, so a hide/show re-creation (#1546)
keeps them. On native Wayland a level places a layer-shell window (#1523):
`Normal`/`Floating` in the `top` layer, `StatusBar`/`ScreenSaver` in
`overlay`; it does nothing for an xdg-toplevel.

Only the Linux paths have run; Windows and macOS are type-checked. Examples:
`examples/overlay-pill`, `examples/wayland-overlay`. Guide:
`docs/src/guide/windows.md#overlay-windows`.

**`on_close_requested` callback:** Intercept the window close button to hide instead of exit:

```rust
use std::sync::Arc;

let window_props = WindowProps {
    on_close_requested: Some(Arc::new(|| {
        hide_current_window();
        false // Return false to cancel exit, true to proceed
    })),
    ..Default::default()
};
```

### Window roles before any window (`rinch::window::window_roles`, #2659)

`crates/rinch/src/window_roles.rs` (private, re-exported through
`rinch::window` and the prelude): `WindowRoles { layer_shell }`
(`#[non_exhaustive]`, so a popup's role, #2552, can join), `window_roles()
-> Option<WindowRoles>` and `layer_shell_available() -> bool`. The answer is
one process-wide `AtomicU8` (a known bit plus one bit per role), so it is
callable from any thread; `None` until published, and so `None` in a native
embed host on every platform (its display is the host's). The browser
answers `Some(NONE)` at once (`cfg!`); the Android runtime publishes `NONE`
when its loop starts.

The desktop shell publishes it in `can_create_surfaces` right after the
outputs, through `RinchRuntime::start_surfaces(layer_shell::window_roles_of(..))`,
which publishes and then mounts a windowless root, so the root's first run
reads it (`a_windowless_roots_first_run_sees_the_window_roles`); the main
window is made after it too. `exit()` only queues the loop's end, so a root
that refuses must return before it builds any `Window` (the guide's and the
rustdoc's examples do). On Wayland the decision is `WindowRoles::of_wayland_interfaces` over the
fork's `wayland_globals()` (pure, unit-tested): `zwlr_layer_shell_v1`
advertised. It reads what the compositor offers, not what winit bound; the
fork binds `LayerShell` whenever the global exists, so the two agree. Not
reactive and read once: a compositor does not withdraw its shell globals
mid-session. Under X11 (XWayland included) every role is `false`.

Measured (2026-11-13, `crates/rinch/examples/window_roles_probe.rs` in
`scripts/isolated-session.sh`): a nested `kwin_wayland --virtual` (KWin
6.6.6) and a headless sway answer `layer_shell: true` before any window, and
the probe's panel per output, placed by `output_id`, came up as wide as its
own output on sway (1600 and 1024; with the id not sent to the fork both were
1600, the compositor's choice). KWin's Xwayland answers `false`, and the
probe opens nothing there. No compositor without the layer shell (Weston,
Mutter) is installed on the host the measurement ran on; that answer rests
on `the_layer_shell_is_offered_when_the_registry_advertises_it`.
`windows_unplug_probe` keys and places its panels by id and passed on sway.

**`swaymsg output … unplug` after a mode was set corrupts sway's heap
(#2707).** Under headless sway 1.11 on wlroots 0.19.2, unplugging an output
whose mode was set during the session (`swaymsg output HEADLESS-2 resolution
1024x768`, or a resolution set on any output, which re-commits them all) ends
a layer-shell client's connection: the app's `WAYLAND_DEBUG=client` log shows
the same `wl_surface.leave/enter`, `preferred_buffer_transform` and
`zwlr_layer_surface_v1.configure` events, with the **same serials**, hundreds
of times (and `delete_id`s of objects destroyed long before), rinch acks each,
and the connection ends (`Broken pipe`, once `Message length … exceeds limit
4096`). None of that is rinch's doing. The repeated events are bytes the
client already read, sent again: sway's own log (`sway -d`, with
`WAYLAND_DEBUG=server`) shows it sent `leave` and `closed()` once each, then
`[wayland] Data too big for buffer (101273541496832 + 8 > 1048576)` (a heap
pointer where the connection's buffer size should be) and `error in client
communication`, within 5 ms of the unplug and before the client sent
anything. sway under valgrind names the cause, with **no client connected**:
an invalid 8-byte write in `wl_list_remove` from `wlr_damage_ring_finish` in
`wlr_scene_output_destroy` (at the unplug), into a block freed by
`wlr_swapchain_destroy` during the earlier mode-setting output commit. Whichever
allocation reuses that block is corrupted; with the probe connected it was the
probe's connection, every time (4 of 4 runs, 93 to 218 acks). The same layout
moved by `pos` only, with no mode set, never failed, and with sway under valgrind
(which keeps freed blocks out of reuse) the probe passed with the mode set:
the removed output's panel closed on `closed()`, rinch released the
`wl_output`, the other panel stayed, exit 0. `swaybar` and `swaybg` happened
to survive the same unplug. So a test of an output's removal on sway sets no
mode before an `unplug` (or uses `disable`, which keeps the scene output);
rinch's handling of `closed()` and the `wl_output`'s removal is what the
passing runs exercise. Not measured: a real DRM output unplugged under that
wlroots.

### Layer surfaces of the app's own (`WindowProps::wayland_layer`, #2413)

The overlay above is one configuration of the `wlr-layer-shell` role, which
rinch picks. `WindowProps::wayland_layer: Option<LayerSurface>`
(`rinch-core/src/element.rs`, with `LayerShellLayer`, `LayerAnchor`,
`LayerMargins`, `LayerExclusiveZone`, `LayerKeyboard`, `LayerAxes`; named
after the protocol, re-exported at the `rinch` root) is any other: a panel,
a dock, a wallpaper, kiosk or signage. Everything goes through
`shell/layer_shell.rs`:

- **Which configuration.** `LayerSpec::for_window` (pure) answers the
  surface a window is created as: `wayland_layer` when it is `Some` — it
  **wins over the shorthands**: a layer surface even with
  `wayland_layer_shell: Some(false)` (`uses_layer_shell`), its own keyboard
  whatever `non_activating` says, its own layer whatever `level` says, no
  `x`/`y` margins, its own output rather than `WindowProps::output` — else
  the overlay, `LayerRequest::surface()`, which spells today's overlay as a
  `LayerSurface` (top-left anchor and margins or none, exclusive zone 0,
  layer `top`/`overlay`, keyboard none/on-demand). An output chosen since
  (`ShellWindow::output_override`: `set_current_window_output`, or none
  after the compositor closed the surface) replaces either's. The shell and
  the tests both go through `LayerSpec`, and `LayerRequest::to_winit` (test
  only) pins that the overlay reaches the fork field for field as before.
- **Compositor-assigned size.** `LayerSurface::compositor_size` asks for the
  protocol's size 0 on an axis, which the compositor then assigns (a bar's
  width: the output's width less the margins, and again on a mode change).
  The protocol allows it only on an axis anchored to both edges
  (`LayerSurface::assigned_axes`); asked elsewhere the window's own size is
  used and `warn_unassignable` logs it. The fork does the protocol side
  (below): it creates the surface with 0 there, sends 0 there on every later
  `set_size` (so a resize of the other axis does not pin the compositor's
  width), keeps the axis at the compositor's size against
  `request_surface_size`, and takes each axis a configure gives. The
  configure goes through the window's ordinary resize path
  (`SurfaceResized`), so the document lays out to the compositor's size with
  nothing layer-specific in the shell. `WindowProps::width`/`height` is the
  first frame's size on an assigned axis, and the toplevel's on GNOME.
- **No gestures, no position.** The app places its own surface by anchors and
  margins, so the shell keeps `LayerState::app_placed()` for it
  (`take_surface_kind`, the window-free half of `note_surface_kind`): no
  position, and `start_layer_gesture` takes a drag or resize request
  (`data-drag-window`, `resize_inset`, `start_window_*`) and does nothing
  (answering `true`, so it does not fall through to the compositor's move,
  which a layer surface has not got); `place_layer` (`set_current_window_position`)
  never re-anchors it. `current_window_position` is `None` for it (Wayland
  readings carry no position and none is published). Re-anchoring a move
  for every other anchor would mean choosing which margins a drag changes on
  a stretched or centred axis, and a panel has no use for it; an app that
  wants a draggable surface changes its margins from a `Drag` itself. The
  overlay keeps its gestures exactly (#1604 is about them, and is untouched).
- **Output by id** (#2658). `LayerSurface::output_id: Option<OutputId>`
  wins over `output` and reaches the fork as
  `LayerShellAttributes::output_id` (the `wl_output` global's name, matched
  against sctk's `OutputInfo::id`), so a surface can go on an output with no
  name. A change of either is `Recreate` in `layer_update`. An output chosen
  since (`output_override`: `set_current_window_output`, or none after the
  compositor closed the surface) clears the id as well as setting the name,
  or the id would still win in the fork.
  **A gone id makes no surface.** An id comes only from `outputs()`, so one
  no connected output has is an output that went since; the compositor's
  choice would double a wallpaper or a panel on another output.
  `layer_shell::stale_output_id(props, backend, connected)` (pure; Wayland
  only, the id only, never a name) is checked against
  `available_monitors()`' `native_id`s in `open_pending_window`
  (`refuse_stale_output`: `window_handle::note_closed`, as for a window
  closed before it was made, so `is_open` turns false, `on_closed` runs once,
  nothing asks `on_close_requested`) and on `SetWindowLayer` (`close_soon`).
  The fork still treats an unknown id as the compositor's choice; rinch
  never sends one it knows is gone. Pins:
  `only_a_gone_output_id_on_wayland_is_stale`,
  `open_windows_tests::a_window_on_an_output_that_went_is_not_made`.
  `OutputId::from_raw` is public and documented for apps' tests (`raw` stays
  hidden); `examples/outputs` has such a test.
- **Runtime changes.** `set_current_window_layer(LayerSurface)` posts
  `RinchNativeEvent::SetWindowLayer`; `ShellWindow::set_layer_surface` stores
  it in `WindowProps::wayland_layer` (what a hide/show re-creation and a
  later call start from), clears `output_override`, and on a live layer
  surface takes `layer_update(was, new)` (pure): the changed fields
  (`LayerSet`: layer, anchor, margins, exclusive zone, keyboard,
  compositor-size axes), sent to the fork together as one
  `LayerShellChanges` (`winit_changes`, `set_layer_shell_changes`) and so in
  **one commit** — one setter per field was a commit per field, and a bar
  moved to the top edge with a new margin showed the compositor the top
  anchor with the old margin first — or
  `Recreate` when the output differs — `get_layer_surface` fixes it and the
  protocol has no request to change it, so the surface is made again over
  the same document through `hide_window`/`show_window`, as
  `SetWindowOutput` already did. `was` is computed by `for_window` from the
  props before the change, so an overlay turned into an app's own surface is
  diffed from its overlay configuration. A live window that was not asked to
  be a layer surface is re-created as one; a toplevel given for one (GNOME)
  keeps the configuration for nothing. A change of anchors or axes is not a
  protocol hazard: the fork sends 0 only on an axis anchored to both edges
  in the same commit.
- **A turn is one commit** (#2464). The changes are not sent when the event
  is handled: they are staged on the window (`ShellWindow::pending_layer`),
  and so are an overlay's position (`set_current_window_position`,
  `stage_layer_placement`: a top-left anchor and the position as margins,
  `layer_shell::placement_sets`), in the order asked.
  So is a size (`set_current_window_size`, `stage_layer_size`, into
  `ShellWindow::pending_layer_size`, the newest winning): since the fork's
  one-request-in-flight rework (#2552, joeleaver/winit-fork#10),
  `request_surface_size` on a layer surface sends its `set_size` and
  **commits at once** (its marker sync follows that commit), so a size asked
  for when its event is handled was a commit of its own before the turn's
  other changes (#2826, the regression the live test found; it came in with
  the pin move in #2703). `RinchRuntime::drain_native_events` sends what the
  turn staged when its loop ends (`flush_layer_turn`, `flush_layer_changes`)
  as one `layer_shell::LayerTurn`, one request to the fork and so one
  commit: `request_surface_size` for a size alone,
  `set_layer_shell_changes_and_size` (joeleaver/winit-fork#12) for changes
  with or without a size. A content-sized surface's size in a changed
  configuration is staged then too (#2829, "Windows sized by their
  content"). A size applied at once comes back from it and is
  handed to the window's resize path as a `SurfaceResized`, as an at-once
  resize is; a held one comes as winit's own `SurfaceResized`. Nothing is
  sent before the drain ends but for a debug screenshot taken inside it:
  `ready_for_screenshot` sends what the turn staged so far first (one
  commit), so a `SetWindowSize` before it in the same drain is the size it
  is painted at (#2829), and the drain's end sends what later events stage.
  `paint`/`paint_window` do not flush (they used to, when a staged
  `set_size` was already on the surface and a frame's commit would have
  split it from the changes). Before, the order of the
  calls decided the commits: size then layer was one (the size waited for
  the layer change's commit), layer then size two (the layer change
  committed at once, the size with the next frame), and a position was
  already two (`set_layer_shell_anchor`, then `set_layer_shell_margins`,
  each a commit). `hide_window` drops what is staged: the props and the
  saved geometry already hold it for the surface `show_window` makes, and a
  staged size is put in the saved geometry and published
  (`publish_hidden`), so `current_window_size()` reports it while the window
  is hidden (#2829). A
  move gesture still places the surface at once (`place_layer`), since it
  is not a native event. Pinned live (`#[ignore]`d) by
  `crates/rinch/tests/it/layer_one_commit_2464.rs`, which counts the commits
  that carry layer state in `WAYLAND_DEBUG=client` output, in both orders,
  for a panel and an overlay, and by `main_window::layer_commit_2464_tests`,
  which pin without a compositor that a turn's changes and size, in either
  order, are taken as one `LayerTurn` (one request) and nothing is left,
  and `rinch_runtime::layer_drain_2829_tests`, which run the drain
  (`RinchRuntime::run_native_events`, the half of `drain_native_events`
  past the shared queue) on a live layer surface with a stand-in OS window
  that applies each size request at once: a turn's sizes are one request
  at the drain's end, its at-once size reaches the resize path, a
  screenshot in the drain is at the size asked before it, a content-sized
  surface's size goes with the layer changes, and a hidden staged size is
  published.
  No CI job runs the live tests (they need a compositor with
  wlr-layer-shell): run them under `scripts/isolated-session.sh --kwin`
  after any change to this path or any move of the winit pin.
- **The namespace** (#2821). `LayerSpec::for_window` names the surface by
  `LayerSurface::namespace`, else by the app id it is handed (an overlay,
  whose `LayerRequest::surface` names none, always by the app id).
  `ShellWindow::layer_spec` is the one place a window's spec is made, for
  the main window and every `open_window`/`Window {}` alike, with the app id
  of `ShellWindow::wayland_app_id` (`WindowProps::app_id`, else the one
  `resolved_app_id` derives from the executable), and `"rinch"` for a window
  with no props. The protocol fixes it at `get_layer_surface`, so
  `set_layer_surface` on a **live** layer surface (one with layer-shell
  state, `ShellWindow::layer`, which `take_surface_kind` sets when the
  surface is made and `hide_window` clears) puts the old namespace back into
  the new configuration before it stores it
  (`ShellWindow::store_layer_surface`, testable without an OS window;
  `layer_shell::NamespaceKept::keep`, pure) and logs the warning that
  returns the first time for the name the surface was made under (again
  after the window was renamed while hidden and made under the new name):
  a `Recreate` (new output) or the
  compositor closing the surface then makes it again under the same name. A
  window not made yet, hidden, waiting for an output after the compositor
  closed its surface (`layer_awaiting_output`), or a toplevel becoming a layer surface has no
  live surface, and is made with the namespace given. Pinned live
  (`#[ignore]`d) by `crates/rinch/tests/it/layer_namespace_2821.rs`, which reads
  the namespace from the probe's `get_layer_surface` request in
  `WAYLAND_DEBUG=client` output (the probe and its parsing are shared with
  the 2464 test, `tests/it/support/layer_probe.rs`).
- **GNOME.** No `zwlr_layer_shell_v1`: the fork makes an xdg-toplevel of
  `width` x `height`, `AfterCreate::CheckLayerShell` warns once, and
  `take_surface_kind(Toplevel)` keeps no layer state, so moves and resizes go
  to the compositor as for any window.

Pins: `layer_shell::tests` (precedence, the shorthands' configuration, the
output, the fork's attributes, the exclusive zone's values, assignable axes,
`layer_update`), `rinch_runtime::main_window::layer_drag_tests` (`an_app_placed_…`,
`an_overlay_layer_surface_keeps_its_position`,
`without_layer_shell_an_explicit_surface_is_an_ordinary_toplevel`), and the
fork's `layer_shell::tests`. Live: `examples/wayland-bar` (a bottom bar;
`BAR_SCRIPT=1` changes its exclusive zone at run time, `BAR_SCRIPT=edges`
moves it between the bottom and top edges by its anchors, `BAR_EDGE=top`
starts it on top) and
`examples/wayland-wallpaper` (a `background` surface, run as its own
process; one process can also open both as windows, #2416), checked in a nested
`kwin_wayland --virtual` and a headless sway (PR for #2413).

### Several windows (`open_window`, #2416 stage 4)

- **Registry** (`crates/rinch/src/window_handle.rs`, thread-local). A `WindowHandle`
  is an id from it, not a document key: a window has no document until it is
  mounted. Each entry has an `unowned` `Signal<bool>` (`is_open`) and, once mounted,
  its document key (what `WindowHandle::current` resolves the running document
  against). `windows()` is a `Signal<Vec<WindowHandle>>`, main first. `open_window`
  queues a `Pending` (props and content) and an `OpenWindow(id)` native event, and
  registers `handle.close()` with the ambient owner (`on_cleanup`).
- **Routing.** A queued native event carries an `EventFor`: `Sender(doc)`, the
  document whose code sent it (the `*_current_window` functions, as in 3b), or
  `Window(id)`, a handle's. `RinchRuntime::role_for` resolves it to a `WindowRole`
  (`Main`, `DevTools`, `Other(id)`), or to none: a handle's event for a closed window,
  and anything addressed to the main window once it has closed, does nothing.
- **Making a window** (`shell/rinch_runtime/open_windows.rs`). On `OpenWindow` the
  runtime builds a `RinchApp` from the content with the app's fonts,
  `set_publishes_own_window_state` and `scope_context_to_doc` (its stores live in its
  own context root, falling back to root 0). It **mounts it before its OS window**
  (`ShellWindow::mount_before_window`) at its props' size and the main window's scale
  (1.0 with no main window on screen). A layer surface whose compositor sizes an axis
  is mounted at its props' size on that axis (0 as 1 px) and gets the real one from
  the compositor's first configure. Then `ShellWindow::create_window`, the main
  window's creation path, makes the OS window; for a document already mounted it
  sends `ScaleFactorChanged` and `Resized` with the window's real scale and size
  before the first frame instead of mounting. Its facts publish under its document
  key (`facts_key`). A popup measuring its content first (#2552) uses this path.
- **What stays the main window's:** taking every title stored before the loop, the
  published vsync pacing (`rinch::window`), handing frames to `on_frame_composited`,
  the native menu bar, and a layer surface re-made on another output when the
  compositor closes it. A second window's layer surface closed by the compositor
  closes the window (`CloseRequested` on `Other` with a layer), with no veto.
- **Closing** is deferred to the end of the handler running
  (`close_soon` → `settle_closes`, as DevTools' close since 3a), so no handler finds
  its window gone. `ShellWindow::close`: its document goes first
  (`RinchApp::dispose_document`, as the document's code: component, scopes, document, which
  disposes the windows it owns), then what it published (`forget_published`), then
  its renderer and OS window, then `window_handle::note_closed` turns `is_open`
  false. A window closed before it was
  made only leaves the pending list.
- **`Window { … }` in `rsx!`** (stage 4b, `rinch-macros/src/dom_codegen/window_codegen.rs`).
  The name had been reserved as a shell element (a compile error); it now has its
  own path. Its props build a `WindowProps` literal (`..Default::default()`): a
  literal goes into its field as written (the field's type decides an integer's),
  everything else through the component props' `.into()` rules, and
  `on_close_requested` into its `Arc`. A closure-valued prop is a compile error
  naming the `WindowHandle` method that changes it after opening (`changed_by`).
  `on_open` and `on_closed` are its own. The children become the content closure
  `generate_children_closure` makes for an `if` body (captures shadowed by
  `site_shadows`), handed to `rinch::__window_component`
  (`window_handle::window_component`), which opens the window under the building
  scope, calls `on_open` with the handle, and answers a comment node. The registry
  calls `on_closed` from `note_closed` unless the owner's cleanup marked the entry
  `owner_gone` first.
- **A windowless app** (`App::windowless`, stage 4c). The builder sets a flag the
  runtime reads at construction (`window_handle::set_windowless`, as `exit_when`) and
  `ExitWhen::Explicitly`. The runtime registers no main handle, starts with
  `main_closed`, and does not let the root publish window facts; on
  `can_create_surfaces` it mounts the root (`mount_windowless_root`) at the props' size
  and scale 1 with no OS window instead of `create_window`. Every path that skips a
  closed main window skips it (`roles`, `role_for`, `ReRender`, `AboutToWait`). A
  `ReRender` looks for painted content in the root (`warn_windowless_root_content`:
  visible text, `img`, `svg`, `canvas`, `video` and the form controls) and warns once.
- **A viewport name in two windows** is warned of once per surface
  (`render_surface::warn_viewports_in_two_windows`, from `note_window_surfaces`): a
  named surface one window's paint shows that another window's last paint showed.
  A surface moved between windows can be warned of once, before the window it left
  paints again.
- **Exit rule** (`exits_after_close`, `App::exit_when`): `MainWindowCloses` exits on
  the main window's close as before; `LastWindowCloses` closes the main window as a
  hide plus a document disposal (`close_main`, `main_closed`) and exits when no other
  is left; `Explicitly` only on `rinch::exit()` (`RinchNativeEvent::Exit`).
- **An exit before the run** (#3015). A native event sent before any
  `RinchRuntime` exists is kept for the one to come (`Drainer::Coming` in
  `wake/queue.rs`), and that runtime's first wake delivers it (`owe_startup_wake`).
  At most `KEPT_BEFORE_RUN` (1024) are kept, so a process that never runs cannot
  grow the queue; past it a request is dropped with one warning, and an `Exit` is
  kept past the bound, once. `App::try_run` first calls `take_exit_before_run`: a
  kept `Exit` empties the queue and the run returns `Ok(())` before the display is
  connected to. The entry point (`try_run_rinch_with_window_props_and_menu`) looks
  again just before `run_app`, after `note_runtime_made`, for an exit another thread
  sent while the display was connected to (`wake::run_unless_exit_asked`, which also
  makes the runtime, so a panic in that (the fonts, the menu handler, the debug attach) that the app
  catches ends the run too, #3033; the deprecated `run_rinch` goes through it as
  every entry does: the
  component is not mounted and no window is made); one sent after that is the running
  loop's, so a window may already be open. When the run ends (its loop returns, or it
  ends at that second look) `note_run_ended` drops what the runtime left queued (a
  second exit sent as the loop stopped must not end the next run) and returns the
  drainer to `Coming`, or `EmbedHost` if a context was ever made: what is sent after a
  run is kept for the next, bounded again. Emptying the queue replaces its `VecDeque`
  with a fresh one, so a cleared queue holds no memory. The drainer state lives under the queue's lock,
  so a send racing the runtime's construction is kept or queued, never lost. #2801
  had dropped every event sent with no runtime made, which lost an exit from a
  signal-watching thread started before the run (deskrinch: the app ran on until
  killed). What is dropped now is an embed host's (a `RinchContext` made and no
  runtime), but never its exit: see `game-engine.md`. Pins: `wake/queue/tests.rs`,
  `wake/tests.rs` (the second look), `rinch/tests/exit_before_run_3015.rs` and
  `exit_before_run_embed_3015.rs` (each its own process).
- **Each turn,** every open window gets its `AboutToWait` (`about_to_wait_others`),
  so a process-wide change (a theme, a shared signal) restyles every window in the
  turn after it.

### How the event loop ends: the display going away (#2531), or gone before it runs (#2761), a window destroyed from outside (#2489)

- **The display going away.** winit's Wayland and X11 backends end the loop with
  `EventLoopError::ExitFailure` when the connection's flush or dispatch fails
  (`ExitFailure(1)` from a failed flush, the errno, `EPIPE` 32, from a failed
  dispatch): the compositor exited, crashed or dropped the connection.
  `run_app(...).expect("Event loop error")` in `rinch_runtime/entry.rs` panicked on
  it, every time (7 of 7 under sway and KWin in #2531). Now
  `try_run_rinch_with_window_props_and_menu` returns `Result<(), RunError>`
  (`shell/run_error.rs`): `run_result` maps the error, never panicking, and
  `RunError::from_event_loop` reads `ExitFailure` as `DisplayLost` on Linux, any
  other error (and `ExitFailure` elsewhere, where rinch sets no failure code) as
  `EventLoop`. `App::try_run` returns it. `App::run`, the deprecated `run_*`
  functions and the public `run_rinch_with_window_props_and_menu` go through
  `exit_on_run_error`: one `tracing::error!` line and `std::process::exit(1)`.
  The runtime is dropped inside winit's `run_app` whichever way it ends, so its
  `Drop` (`RinchRuntime::shutdown`: DevTools and the other windows closed,
  documents disposed, renderers then windows dropped) has run before the error is
  seen; that is the shutdown an ordinary exit has. `std::process::exit` does not
  unwind, so `main`'s locals are not dropped (said in `App::run`'s docs; `try_run`
  is the way round it). `App` has no exit hook of its own; the document disposal
  (effects' cleanups, `on_cleanup`) is what an app hears. Live check:
  `examples/display_loss_probe.rs`.
- **The display gone, or never there, before the loop runs (#2761).**
  `overlay_window::new_event_loop` used to `.expect("Failed to create event
  loop")`, so an app started with no display, or whose compositor went away in
  the gap before the loop was built (deskrinch's windowless daemon does D-Bus work
  first), panicked with status 101 where a moment later it got `DisplayLost`. It
  now returns `Result<EventLoop, RunError>`; `try_run_rinch_with_window_props_and_menu`
  `?`s it before anything of the app is built, so every `App` start (windowed,
  windowless, `prefer_x11`, macOS's activation policy through
  `activation::new_event_loop`) answers through it, and `exit_on_run_error` makes
  `run()` log and exit 1. The deprecated `run_rinch` does the same.
  `build_event_loop` takes a fallible default and answers the default backend's
  error (X11's refusal is only warned about, as before) — except with no
  `WAYLAND_DISPLAY`/`WAYLAND_SOCKET`: the default is then X11 again, and
  winit-x11 sets its "loop made" flag before `XOpenDisplay`, so the retry would
  answer `RecreationAttempt` (`EventLoop`); X11's own error (`NoDisplay`) is
  answered instead and the default is not tried (review of PR #2764). Classification is
  `RunError::from_event_loop_start(error, display_named)`, and the rule is
  whether a connection was ever made:
  - `NoDisplay`: winit's `NotSupported` when no `WAYLAND_DISPLAY` /
    `WAYLAND_SOCKET` / `DISPLAY` is set (`run_error::display_named` reads the same
    variables winit chooses by; with one set, `NotSupported` is an X server
    without an extension winit needs, so `EventLoop`); wayland-client's
    `ConnectError::NoCompositor` or `InvalidFd` (rinch takes `wayland-client` as
    an optional dependency to downcast it); Xlib's `XOpenDisplay` failing, matched
    on winit-x11's text "Failed to open connection to X server" because
    `XNotSupported` is private (`NoWaylandLib` and a missing Xlib are `EventLoop`).
    wayland-client maps every failed `connect()` to `NoCompositor`, so a
    compositor that finished exiting before the app connected is `NoDisplay`,
    not `DisplayLost`; the docs say so rather than promise "never coming back".
  - `DisplayLost`: an `io::Error` of a broken connection (`ConnectionReset`,
    `BrokenPipe`, `ConnectionAborted`, `UnexpectedEof`, `NotConnected`) in the
    error's source chain, bare or inside `WaylandError::Io`. `WaylandError`
    implements only the deprecated `cause`, so the walk downcasts it where it
    meets it rather than following `source()` into it. What the issue hit is
    winit-wayland's `registry_queue_init` failing with
    `Backend(Io(ConnectionReset))`.
  - anything else, including `RecreationAttempt`: `EventLoop`. Off Linux every
    start error is `EventLoop`.
  `tests/start_without_display_2761.rs` (`harness = false`: winit builds a loop
  only on the main thread, and libtest runs tests on others) re-runs itself as a
  child per case with the display variables pointed at nothing, a socket that
  does not exist, an X display number with no server, and a fake compositor
  (a Unix socket that accepts and closes) for `DisplayLost`; no compositor
  needed. A winit bump that rewords the X11 text fails its `stale DISPLAY` case.
- **The abort: a closed stderr.** #2531's one abort (SIGABRT, a panic inside
  `run_app` and a second one while winit's `WinitState` dropped) is what happens
  when stderr is a pipe whose reader has gone, as when the session that started
  the app has ended (found in review; 3 of 3 with sway killed). The first panic
  is an `eprintln!` failing on the closed pipe: tracing-subscriber's report of
  its own failed write, and wayland-backend's and calloop-wayland-source's error
  lines, which are `eprintln!` when their `log` feature is off; the second is the
  same while `WinitState` drops, and a panic during a panic's unwinding aborts.
  So rinch's subscriber (`logging.rs`) is built with `log_internal_errors(false)`
  (a failed write is dropped), `rinch`'s Linux dependencies turn on the `log`
  feature of `wayland-backend` and `calloop-wayland-source` (their errors go
  through `log`, bridged into that subscriber), the paint error is a
  `tracing::error!`, and `exit_on_run_error`'s line goes through `tracing`. The
  subscriber change alone is not enough: wayland-backend's `eprintln!` still
  aborted. An app that installs its own subscriber needs the same setting, and an
  app's own `eprintln!` can still panic there (the guide's `try_run` example uses
  `writeln!` with the result ignored).
- **X11 is not caught.** When the X server goes away or drops the app's connection
  (`xkill`, `xdotool windowkill`: `XKillClient`), the first Xlib call to notice runs
  Xlib's I/O error handler, which prints "X connection to :N broken" and calls
  `exit(1)` inside the event loop: no `RunError`, no runtime drop, `try_run` never
  returns. Catching it would take an `XSetIOErrorExitHandler` (libX11 1.7+) that
  does not return to Xlib, and running rinch's shutdown from inside an Xlib call;
  not done.
- **A window destroyed from outside.** On X11 another client's `XDestroyWindow`
  (`xdotool windowclose`) reaches the app as winit's `WindowEvent::Destroyed` (its
  `DestroyNotify` handler). `window_event_for` takes it first, before anything asks
  the window for anything, and `RinchRuntime::window_destroyed` closes the window
  through `close_soon`, as an agreed close: no `on_close_requested`, and the exit
  rule decides whether the loop ends (a second window's going leaves the app
  running). A window rinch drops itself is no longer one of its roles when its own
  `Destroyed` arrives (`role_of` finds no window), so the event is only ever someone
  else's doing. The events queued before the `DestroyNotify` (the focus-out's
  `ModifiersChanged`) still reach the window first, and reading its size there
  panicked inside winit; that is the fork's half (see "winit Fork"). `xdotool
  windowkill` and `xkill` are not this case: they kill the app's X connection
  (above). Pins: `open_windows_tests::a_destroyed_event_closes_its_window_through_the_event_path`
  (through `window_event_for`, with a recording `ActiveEventLoop`), `open_windows_tests::
  a_second_window_destroyed_from_outside_closes_and_the_app_runs_on`,
  `a_main_window_destroyed_from_outside_closes_as_the_exit_rule_says`, and
  `run_error::tests`.

### A window sized by its content (`app/content_size.rs`, #2552 R0)

The mode a window sized by its content is in: `WindowProps::size_to_content`
(below), and later popups (R1). **The mode is fixed at construction:**
`RinchApp::new_content_sized(component, max, fill)` makes an app in it, and
there is no call to switch an app into or out of it, so nothing can be asked
of a mounted document. `fill` names the axes the window's compositor assigns
(a layer surface's `compositor_size`): there the content box fills the
window (`left: 0; right: 0` or `top: 0; bottom: 0` in place of
`max-content`) and that axis is measured as the viewport's, so it is never
asked for. The largest size can change (`restart_content_limit(max)`: a new
negotiation, every dimension free again, laid out at once and not counted);
`remeasure_content` makes the next `content_size_changed` measure and ask if
the size differs.

- **The content box.** The mount makes one `div` under `<body>`, marked
  `data-rinch-content-box`, before the component runs, and mounts the
  component in it instead of in `<body>`. Its inline style is rinch's alone,
  written when it is made and by each grant, and nothing of the mode is written
  on `<body>` or `<html>`: `position: fixed; left: 0; top: 0; margin: 0;
  width: max-content; height: max-content; max-width; max-height;
  overflow: auto; box-sizing: border-box`, with the maxima the box's limit.
- **The limit, per dimension: the grant limits the content only in a
  dimension where it is smaller than what was asked.** A dimension is free
  (`max`) until the compositor grants (`set_granted_size`) less than was
  asked; from then on its limit is the largest size the compositor has
  granted since, never above `max` (a grant before anything was asked is the
  limit, clamped to `max`). So after a grant of what was asked in a free
  dimension, content that grows (a longer label that could wrap) asks for
  more instead of wrapping at the old width; and in a limited dimension, a
  grant of exactly the constrained size asked for keeps the limit (it says
  nothing about whether more would be given), a smaller grant of a smaller
  ask does not lower it, and a larger grant raises it. A grant that leaves the
  limit as it is writes nothing, so the ordinary configure dirties nothing.
- **Known limit: a limited dimension does not become free again on its
  own.** rinch cannot learn that the compositor would now give more without
  asking for more than it was last refused, and R0 does not probe. Content
  that later wants more than the limit wraps or scrolls at it until the
  compositor grants more on its own.
- rinch-dom lays the box out with no change: a component node
  of `width: 300px` gives exactly 300, one with no width shrinks to its
  content, and text wraps at the most the box may take.
- **It is the window, whatever `<html>` and `<body>` say.** rinch's UA sheet
  gives `<body>` `margin: 0; overflow-y: auto`, and rinch's body clips what it
  holds by its own padding box (the viewport does not take the body's
  overflow, as a browser's does). An absolutely positioned box under it was
  cut by a body margin or border (the first build, measured: three corners of
  a 300×40 box unhittable under `body { margin: 20px }`). A fixed box is
  hoisted out of the body's clip (#545) and placed against the viewport, so
  margin, padding and border on `<html>` and `<body>` neither offset nor clip
  it, and are not part of the size. **For an author: in a window sized by its
  content, pad the content, not the body.** Keep it fixed: an absolute box
  is the first thing a simplification reaches for, and it is the one that
  was cut.
- **A `position: fixed` descendant** resolves against the viewport, which is
  the window the box fills, so it is where an author expects: it stays put
  when the box scrolls, and under a grant larger than the box it sits at the
  window's edge, outside the box, and is painted and hit there. It is not part
  of the measured size (the box's extent does not count it), so a window whose
  content is only fixed boxes measures 0×0. Before the window exists the
  viewport is `max`, so a fixed descendant is placed against that until the
  first grant.
- **A background on `<body>`** paints the body's box, which rinch stretches
  to the viewport: with no body margin it covers the whole window, behind the
  content. rinch does not propagate it to the canvas, so a body margin leaves
  that strip unpainted, as in every rinch window.
- **What changes for content inside.** The content's parent is the box, not
  `<body>`: a selector such as `body > .x` does not match the component's
  node, and `RenderScope::parent()` at the root answers the box. Only
  documents in the mode have it. The box is the scroller: the wheel and
  `scroll_into_view` reach it as they reach any scroller, and resetting the
  body's scroll (`RenderScope::reset_document_scroll`) does not move it.
  What is appended to `<body>` itself (the portals of `ContextMenu`,
  `DropdownMenu` and `Sortable`'s drag ghost) is outside the box: neither
  measured nor scrolled with the content. A popup holding one of those is
  R1's question.
- **For R1 to decide:** whether `[data-rinch-content-box]` becomes something
  an author may select on (it is an internal marker today).
- **The measured size** (`content_size`, `content_size_changed`) is the box's
  border box, or its scrollable extent (`paint::scrollbar::content_extents`)
  where larger, rounded up to whole logical pixels, at most `max`. In a free
  dimension it is what the content wants, up to `max`; in a limited one it is
  the content's extent at the limit.
- **The guard is by cause.** `content_size_changed` answers a size only after a
  layout a change of the document caused, and only when it differs from the
  size last asked for. The cause is read before each layout
  (`note_content_sized_layout`, from `resolve_and_repaint` and from
  `resize_layout`, the `Resized` event's layout; the passes inside either,
  such as bounds subscribers' writes settled in the same frame, belong to its
  cause): the nodes waiting
  for layout (`dirty_nodes`, `style_dirty_nodes`, which every layout empties);
  any is the document's. A grant that changes the limit takes the waiting
  changes first, writes the box, and lays the document out at once at the
  granted size, a layout not counted: its dirt is gone with it, and anything
  dirty afterwards is the document's. Keeping the grant's dirt as a set until the
  frame and counting only nodes beyond it would miss a change that lands on a
  node the grant dirtied (an effect between the configure and the frame
  setting an existing node's style); laying the grant out at once leaves no
  such window. A resize dirties no node; a viewport change restyles inside
  the layout, after the read; the paint-only lists are not read (a paint empties
  them, and a repaint changes no size). So a smaller grant scrolls, text that
  wraps at the granted width asks nothing, and content sized against the
  viewport settles after one request per change of the document.
- **For R1's guide text:** viewport-relative sizes (`vw`, `vh`, a percentage of
  the viewport) in a content-sized window are relative to the window, which is
  itself sized by the content, so they are best avoided there.
- **Off the mode** nothing runs but one `Option` check in the mount and one in
  `resolve_and_repaint`; the content goes in `<body>` as before.
- **Tests:** `content_size_tests.rs` (sizes and the guard),
  `content_size_limit_tests.rs` (the limit across grants), and
  `content_size_body_tests.rs` (the app's `<html>`/`<body>` styles in every
  order with rinch's writes, the box against body margin, padding, border and
  background, the wheel and `scroll_into_view`, a fixed descendant). `TestApp`'s builder
  takes the props (`window_props`, #2742) and mounts a content-sized window the
  way the shell does: made by `app_for_window`, mounted at its largest size,
  measured and granted, and after each turn given its new size when the content
  changed it (as `follow_content_size` does for a window that applies a size at once).

### A window sized by its content: the shell (`shell/content_sizing.rs`, `shell/rinch_runtime/content_window.rs`)

`WindowProps::size_to_content: Option<ContentSizing>` (`ContentSizing` is in
rinch-core, `#[non_exhaustive]`, built with `new()` and `with_max_*`). The
guide's "A window sized by its content" has what an app sees; here is how.

- **Pure decisions** (`shell/content_sizing.rs`, tested without a
  compositor): `content_axes` (Content or Fill per axis; `None`, with a
  warning, when the compositor assigns both), `content_max` (the app's
  maximum, else the output less a layer surface's margins on its anchored
  edges, else the props' size when no output is listed), `sizing_output`
  (the layer surface's output by id, then by name, else `monitor`, else the
  first listed). `width`/`height` are not used for the size; they are only
  the maximum's last resort, when no output is listed.
- **Made** in the mode by `content_window::app_for_window`, for an
  `open_window` window (`new_other_window`) and for the main window
  (`entry::build_runtime` through `RinchRuntime::with_app`).
- **Mounted before its OS window** at its largest size
  (`mount_document_before_window`, laid out at once): every `open_window`
  window already was; a main window with `size_to_content` is too, in
  `create_window`, at `initial_surface_scale(true)` (next bullet). A main
  window without it keeps today's order, mounted after creation (#211).
  `create_window`'s branch for a document mounted before its window then
  gives it the real scale and size.
- **At the scale it starts at** (#2652): a content-sized `open_window`
  window is mounted at its `initial_surface_scale(true)`
  (`ShellWindow::mount_scale`, with the main window's scale where no outputs
  are listed yet, #2886; every other `open_window` window still at the
  main window's scale), a content-sized main window too, and before each new
  surface `start_at_surface_scale` gives the document that surface's
  starting scale, so the content is measured at it and #2652's scale sync
  after creation is a no-op. A later scale change of a shown window is
  measured again (`remeasure_content`), and asks once if its logical size
  moved.
- **Each new surface** (`create_window`, `show_window`, which covers a
  re-creation for a new output and a surface the compositor closed) is made
  at `start_surface_negotiation()`, after `start_at_surface_scale` (above), a
  separate step: `restart_content_limit` at the largest size for where it
  goes (which lays out what is waiting: a new scale, a change of the content
  made while hidden), then `content_size()`. A hidden window is prepared
  (#2633) at the same negotiation: `prepare_hidden_as` starts it instead of
  reading `hidden_size`, so the prepared size is the one the show makes.
- **Each change of the content** (or of its scale: `set_device_pixel_ratio`
  calls `remeasure_content`, since borders and text snap to device pixels
  and the logical size can move): `follow_content_size` lays out what is
  waiting (`ShellWindow::content_size_to_ask`), then asks
  (`request_surface_size`) when `content_size_changed()` answers, at the end
  of each turn (`about_to_wait_for`) and before each frame, so the frame is
  drawn at the new size. A stateless toplevel applies the size at once and
  answers with it, which is handled as the `SurfaceResized` it is. A layer
  surface does the same: the winit fork applies a request that goes out at
  once, keeps one request in flight per layer surface, holds a newer one,
  and ends a request only at its marker, where the newest configure since it
  went out is the compositor's answer (`window::layer_asks` in
  `winit-wayland`; see "winit Fork"). So in the ordinary case
  `set_granted_size` is told only the app's own request, the compositor's
  answer to it, or the compositor's own size, not a configure that answered
  an older commit (the sway map configure, another surface's commit).
  **Two corners can still hand rinch a stale size:** KWin silent on the
  request while a stale configure sent just before the commit is the newest
  remembered, and a configure from a compositor that defers past the marker
  crossing a newer request. The fork applies that size and sends the request
  once more, and the answer to the re-send reaches `set_granted_size` too.
  But R0's limit rule has by then limited that dimension to the stale size,
  and a larger grant only raises the limit to what was granted, which is at
  most the size asked for: the dimension stays limited (at the asked size,
  not free), so content that later grows past it wraps or scrolls instead of
  asking for more, until a new negotiation. A toplevel in a state answers in
  a configure.
- **Each size the window is given** (`SurfaceResized`, from a configure or
  from that answer) goes to `set_granted_size` before the `Resized` event,
  so R0's limit rule applies.
- **A change of the layer configuration** (`set_current_window_layer`'s
  `Apply` path) calls `restart_content_size`: a new negotiation at the new
  largest size. Its size is staged with the configuration's changes when
  the drain sends them (`ShellWindow::stage_content_size_for_layer_turn`,
  from `flush_layer_turn`, #2829), so the new configuration and its size are
  one commit; asked by `follow_content_size` after the drain, as it was, the
  size was a commit of its own after the changes'. **A change of the outputs**
  (`monitors_changed`) calls `follow_outputs`, which starts one only when
  this window's own largest size changed (its output, that output's size, or
  its margins), so a change of another output leaves a limited dimension
  limited.
- **Not done:** the exclusive zone does not follow the content (no
  `OwnSize`); a limited dimension frees up only with a new surface; no
  minimum size.
- **Tests:** `shell/content_sizing_tests.rs` (the pure decisions),
  `shell/rinch_runtime/content_window_tests.rs` (made, mounted at the
  maximum, made at the content's size, one request and one layout per
  change, content past the maximum scrolling, a new surface starting free;
  and the scale: measured at the starting scale, a window not sized by its
  content still mounted at the main window's, and counted requests for a
  surface made at scale 2, one hidden at 1 and shown at 2, one at 1.5, and
  a shown window moved to scale 2, each asking once),
  and R0's own (`app/content_size_*tests.rs`, including the fill axis and
  the restart).

### Popup windows (`popup.rs`, `shell/rinch_runtime/popups.rs`, #2552 stage 1)

The guide's "Popup windows" has what an app sees. Wayland only in stage 1:
`popup::set_supported` is set in `can_create_surfaces` from
`Backend::Wayland`; everywhere else `open_popup` answers `Unsupported`
(decision F). Under `rinch::testing`, `popups_supported` follows
`testing::captures()`. `App::popup_windows(false)` sets a thread-local off
switch at once.

- **Types.** `Placement`/`Side`/`Align`, `Adjust` (a `u8` newtype, bit for
  bit `WindowConstraintAdjustment`), `PopupKind`, `PopupPlaced`, `Dismissal`
  are data in `rinch-core/src/popup_placement.rs`, re-exported from
  `rinch_core::element`. `PopupProps`, `PopupAnchor` and `PopupError` are in
  `rinch::popup`, because `PopupAnchor::Rect` names a `WindowHandle`.
- **Registry.** `open_popup` resolves the parent (a node's document through
  `window_handle::window_of_doc`: the window mounted as that document, else
  the main window, else `0`, the harness's mounted app, which is no registry
  window), checks the rules (`MenuOnTooltip`; `NoUserInput` when neither the
  parent nor a popup below it in its chain has had a press within
  `popup::PRESS_RECENT` (10 s, on `rinch_core::timer::now`, the harness's
  virtual clock there): `note_press`, called from `RinchApp::handle_event`
  for `MouseDown`/`KeyDown`, keeps each window's newest press, decision C;
  the fork's own `NoGrabCause` still answers later as `Failed`), builds
  `WindowProps` (`popup::window_props_for`: content-sized up to `max_size`,
  never a layer surface, a tooltip's `input_region: None`, `transparent` as
  asked: opaque by default, so white outside rounded corners, #3932, which
  the `popup-menu` example's own test pins), wraps the content
  to push a `push_dismiss_handler_within` entry at its root (Escape →
  `dismiss(id, Escape)`), and opens it through `window_handle::open` with a
  `PopupEntry` on the registry entry: parent, props, the placement signal (in
  the entry's scope), the recorded `Dismissal`, `asked_at`, the anchor rect
  last sent. `note_closed` calls `on_dismissed` when a cause was recorded,
  even when the owner's going is what closed it after (a `ParentClosed`
  popup's owner is usually disposed with its parent). The first cause wins
  (`note_dismissal`).
- **The chain** is the parent relation (`popup::chain`, pure, over
  `(id, parent, kind)` links): `close_order` is every popup above a window,
  newest first (a popup always opens after its parent, so that is each one
  before the one it is on); `key_target` is the newest menu of the window's
  chain; `press_closes` is every menu not below-or-equal to the pressed
  window. Ownership plays no part: a popup owned by the main window but
  anchored in a menu is above the menu.
- **Made** (`open_pending_window` → `open_pending_popup` → `make_popup`):
  - Decision E: menus in the way (`press_closes(parent)`) close at once,
    told `Replaced`; a popup closed in this loop iteration
    (`PopupState::closed_this_turn`) defers a new one to the next
    (`popups_end_of_turn`, at the end of `about_to_wait`, re-sends its
    `OpenWindow`): winit has no close-and-reopen in one iteration (#4834).
    With presenter threads it waits until the closed popups' windows are gone
    (`waits_for_old_popups`; `game-engine.md`, "The presenter thread").
  - An `OpenWindow` for a popup no longer pending (made, closed, the keyboard
    wait's late one) does nothing.
  - `max_size: None` becomes the parent output's logical size
    (`output_size_of`: `rinch::outputs` by `native_id`, else winit's mode).
  - The app is `new_other_window`'s (content-sized by the props), with the
    parent's own theme CSS when it has one, mounted at the parent document's
    `device_pixel_ratio` (fractional scales included), measured
    (`start_surface_negotiation`; 0×0 is refused), then
    `ShellWindow::create_popup_window`: `WindowType::Popup`, the parent's raw
    handle (`rwh_06_window_handle`), `shell::popup_positioner::positioner`
    (the anchor rect is the anchor's bounds × zoom, kept inside the parent
    and rounded outward, `popup::anchor_rect`; a `NodeAcross` anchor is then
    stretched across the parent's cross axis, `popup::across`, on every
    reposition too), `with_active(kind == Menu)`
    (the grab), the measured size × zoom. The GPU renderer when the parent
    has one (`has_gpu_renderer`), else software: the app's renderer, never a
    silent fallback (`start_gpu_renderer` warns on its own fallback). A menu's
    document is sent `WindowFocus(true)` (keys are forwarded to it on
    wlroots, where it never gets `Focused`). A tooltip's empty input region
    goes with its first frame (`send_input_region(false)`).
  - `[PERF] window N popup: kind=… parent=…` after the `opened` line
    (`window_perf::popup_opened`; the harness prints it too) and
    `[PERF] window N first frame: … ms after open_popup (queued …, mount …,
    measure …, create …, renderer …, size …, to frame …, paint …)` after its
    first paint (`ShellWindow::popup_first_frame`, a
    `window_perf::PopupTimeline` marked as each step ends: stage 2).
- **`keyboard_via_parent`** (`raise_parent_keyboard`): only for the first
  menu of a chain from a layer surface without the keyboard
  (`app.window_focused` false) whose interactivity is not `exclusive`: the
  interactivity is set `exclusive` (`set_layer_shell_keyboard_interactivity`,
  committed by the fork), the pending popup waits in
  `PopupState::awaiting_keyboard` until the parent's `Focused(true)`
  (`parent_got_keyboard`), at most `KEYBOARD_WAIT_MS` (300; a timer re-sends
  its `OpenWindow`, which makes a waiting popup at once: a seat with no
  keyboard never sends `enter`). `PopupState::raised` remembers what to put
  back; `restore_raised_keyboards` (from `note_popup_closed`) puts it back
  once its chain has no menu (and after a make that failed). Never raised
  while a grab is held (`chain::may_raise_keyboard`, pure) (F0: grab
  then raise fails on wlroots and dismisses on KWin). The check excludes the
  popup being made, whose entry exists already (a live run found it
  answering "a menu is open" for itself).
- **Closed** (`close_other` → `close_popups_above`, then `close_one_other`):
  every popup above the window closes first, newest first, each told
  `ParentClosed` unless it has a cause. Also before a hide (`hide_role`),
  before the main window's close (`close_main`), before a main layer
  surface the compositor closed is made again (`CloseRequested` on `Main`
  with a layer), and at shutdown for the main window's popups. A popup's
  `CloseRequested` is `popup_done`: `Dismissal::System`, `close_soon`, no
  veto. The harness's `close_child` does the same.
- **Input** (`window_event_for`):
  - `input_role` first: a `KeyboardInput`, `Ime` or `ModifiersChanged`
    reaching a window of a chain with a menu goes to its topmost menu (the
    window it reached keeps the modifiers too).
  - `Focused(false)` on a window of such a chain is held (KWin moves the
    keyboard from the parent to the menu; `hold_focus_change`) and replayed
    through `window_event_for` at the end of the turn the chain closed in
    (`popups_end_of_turn`), unless a `Focused(true)` came first.
  - A `PointerButton` press runs `light_dismiss_press`: `popup::light_dismiss`
    records `PressOutside { on_anchor }` (the press point against the
    anchor's bounds in the anchor's window) and the menus are `close_soon`ed,
    so they close at the end of the handler, after the press is delivered
    (and after the press's `onclick`, which rinch runs on the press).
  - `focus_queries.rs::key_owner` answers `AllKeys` while any menu is open, which
    holds the menu chords.
- **Placement**: `Moved` and `SurfaceResized` on a popup update its
  `PopupPlaced` (`popup_placed`, `popup::placed_from`: only the side's axis is
  judged for a flip, with half a pixel of slack); `follow_popup_anchors`
  (each `about_to_wait`) re-places a popup whose anchor rect changed
  (`request_popup_reposition`). A content change goes through
  `follow_content_size` → `request_surface_size`, which the fork turns into a
  reposition; its answer is the `SurfaceResized` grant.
- **Live** (examples/popup-menu, `POPUP_SCRIPT=1`): on headless sway (1.11)
  with a virtual pointer and keyboard (zwlr_virtual_pointer_v1,
  zwp_virtual_keyboard_v1) at scale 1 and 1.5: a menu above a bottom bar
  with a 4 px gap, a submenu to its right, Escape (forwarded from the bar)
  closing only the submenu, a press on the button closing the menu with
  `on_anchor: true`, reopening, the output disabled with a menu and submenu
  open closing the submenu then the menu (`ParentClosed`) with no protocol
  error, `keyboard_via_parent` raising and restoring. On KWin (6.6, virtual,
  no pointer input) only tooltips: placed, flipped at both edges
  (`POPUP_TIP_FLIP=1`), closed with the bar. With a presenter thread for each
  menu (`--features gpu`, `POPUP_PRESENTER=1`, `RINCH_RENDERER=gpu`, on
  lavapipe; #3894), on sway and on KWin with fake input: three nested menus
  closed one by one with Escape, all at once by a press outside, by an item
  and with the bar; presses and Escape within milliseconds of each other,
  through the bar's keyboard too (`POPUP_KEYBOARD=1`); and the interface stuck
  for 3 s (the "Busy" row) with a submenu open, dismissed by the compositor
  meanwhile or not. The `POPUP …` lines are those of a run in line, and on
  sway the menus' pictures went on.
- **Not in stage 1:** the rsx `Popup { … }` element (a follow-up), portals
  into the content box (decision D: what a component appends to `<body>`
  stays outside the measured box), any component default (decision A),
  X11/Windows/macOS. `[data-rinch-content-box]` stays an internal marker.
- **Tests:** `popup_tests.rs` (chain order, key target, press closes, anchor
  rect, flip reading), `shell/popup_positioner.rs` (placement and adjust
  mapping), `shell/rinch_runtime/popups_tests.rs` (a bar, menu and submenu
  through the runtime without an event loop: the bar closing, keys, a press,
  `popup_done`, a replaced chain waiting a turn), `testing/popup_tests.rs`
  (the harness: every dismissal cause, sizes, perf line).

### The cost of opening a popup (#2552 stage 2)

Measured with `scripts/popup-measure.sh` (the popup-menu example in a nested
sway or KWin, a virtual pointer and keyboard from `scripts/popup-input`,
release builds) from the `first frame` line's steps. The figures and the
table are in the stage 2 PR; what they showed:

- **Not the compositor.** `create` (`event_loop.create_window`, winit's
  popup and its first commit) is 0.2–0.3 ms on sway and KWin: the fork does
  not wait for the first configure, and the size comes from the measurement,
  so nothing blocks on a roundtrip.
- **The first menu of a process** was 80–560 ms, almost all of it in
  `mount` (the layout's text measurement): resolving the generic font
  families for glyphs the first fonts lack, once per process (see
  `platform.md`, "The generic families are resolved after the first frame").
  Not idle-related: a menu after 5 s and after 60 s idle costs what the
  tenth does, and the idle trim (#2843) touches only the bar's buffers.
- **The GPU renderer per popup.** Each popup built a `WgpuRenderer`
  (Vello's pipelines): 5 ms on RADV, 55–85 ms on llvmpipe. A popup's
  renderer is now kept when it closes (`popups::keep_spare_renderer`, from
  `ShellWindow::close`): its surface goes (`detach_surface`), and the next
  popup's `create_popup_window` takes it as its parked renderer
  (`take_spare_renderer`), so `start_gpu_renderer` only attaches a surface
  (`attach_window`, about 2 ms on RADV, the surface's configure and its
  error scopes). Up to `App::popup_renderers_kept` are kept (3 by
  default, `popup::DEFAULT_RENDERERS_KEPT`: a chain three deep), the last
  closed given first; only the first menu and submenu of a process build
  theirs. The pool (`SparePool`) goes all at once when the closing popup's
  idle period (`WindowProps::idle_trim`, 2 s by default; `Never` keeps
  them) has passed with nothing kept: `keep_spare_renderer` arms a
  no-op timer, and the wake's `proxy_wake_up` calls
  `trim_spare_renderers` (`[PERF] popup renderers trimmed: N`). Measured on
  RADV: each kept renderer holds about 8 MB of GTT (two kept: 59.8 MB GTT
  against 43.4 MB once trimmed) and no VRAM or RSS that a trim gives back. One that holds anything of its document beyond its next
  full frame (`holds_document_state`: split slices, surface frames, layers)
  is dropped. A device replacement drops it with the rest
  (`replace_gpu_device`, `drop_spare_renderers`). The pool
  (`SparePool`) never drops what it holds as a thread-local: a renderer
  dropped while the thread's locals are destroyed touched others already
  gone and aborted a test process on lavapipe, so what is left at the
  thread's end is let go. Pins:
  `gpu_a_closed_popups_renderer_is_kept_for_the_next_2552`,
  `the_spare_pool_keeps_the_last_few_until_idle_2552`. The runtime drains
  the pool in `shutdown`, while the thread's locals live (the abort was
  wgpu-core reading a destroyed thread-local in a `Queue`'s drop); the
  forget is only for a runtime that never shut down.
- **labwc and a fractional scale.** `popup-measure.sh` also runs a
  headless labwc 0.9 (`COMPOSITOR=labwc`, scale 1: no output-management
  client here sets another) and sway at 1.5 (`SWAY_SCALE=1.5`,
  `BAR_Y=440`): the same figures as sway at 1 (software 3–8 ms, RADV
  12–17 ms, first popups included), menus placed at fractional logical
  positions. On labwc, as on sway, keys reach a menu only through
  `keyboard_via_parent`.
- **KWin, driven live.** KWin offers `org_kde_kwin_fake_input` only to an
  executable a desktop file grants it to
  (`X-KDE-Wayland-Interfaces=org_kde_kwin_fake_input`, `Exec` its absolute
  path) in `$XDG_DATA_HOME/applications` before KWin starts;
  `popup-measure.sh` installs one for `popup-input`. With it the menu,
  submenu and press-outside paths run on KWin 6.6 as on sway, and Escape
  reaches the grabbing submenu with nothing raised (the bar's keyboard
  interactivity stays `none`, no `keyboard_via_parent`).
- **What is left** is the document: about 4–8 ms software and 7–19 ms on
  RADV from `open_popup` to the first presented frame (the first menu and
  submenu of a process build their renderer, 5–7 ms of it; on llvmpipe that
  build is 55–75 ms, the one case over two frames), of which `mount` is
  3–6 ms (style, layout, text; per-document font state, see `platform.md`)
  and the GPU's first paint and present 2–3 ms. The bench `popup_open`
  (`rinch-bench`) counts a menu document's mount, layout and first software
  paint beside a bar's, so the Perf workflow sees it move.

### winit Fork

**winit 0.31.0-beta.4 from `joeleaver/winit-fork`, branch
`rinch-patch-beta4`, pinned by rev** (`f18ecc97926cd1b9280391b4dd74b8bca08cceb8`,
#1962, moved for #2114, #2413, #2414, #2501, #2552, #2656, #2659/#2658,
#2652, #2489, #2552's content sizing, #2741's input regions and #2826's
one-commit layer turn, #2817's activation of an existing window, #2850's split surrogate
pairs on Windows, and #3328's Occluded events). It is a workspace dependency, not a `[patch.crates-io]` entry, so an
app on rinch copies no patch lines (and should delete any old winit, dpi or
wgpu ones). rinch does not re-export winit, and no rinch API takes a winit
type; an app that drives winit itself (`examples/game-embed`, beside the embed
API) declares its own dependency, and naming this git rev keeps one winit in
its build. The rev is pinned so a push to the fork's branch
never changes rinch; moving it is a commit here.

The branch is upstream's `v0.31.0-beta.4` tag plus: seven commits in
`winit-wayland`, all the `wlr-layer-shell` window role (#1523, #1597, #2413;
the last two through joeleaver/winit-fork#3, merged as `bd30ec7c`); one taking
crates.io `dpi` (below); one in `winit-x11` for raw pointer events under a
grab (#2114, joeleaver/winit-fork#1, merged as `d99384ed`); the monitor
changes (#2414, joeleaver/winit-fork#2: the event and a note on its X11
sources, two X11 fixes without which it and winit-x11's own scale-change path
never ran, a merge of the branch after #3, and a rustfmt commit); and the
activation token's input serial (#2501, joeleaver/winit-fork#4); popups
(#2552, joeleaver/winit-fork#5); released seat devices (#2656,
joeleaver/winit-fork#6, one commit, `1a3ef8b1`); and the registry's globals
and a layer surface's output by global name (#2659, #2658,
joeleaver/winit-fork#7, one commit, `4a2a9ee7`). Both #6 and #7 are merged:
#6 fast-forwarded the branch from `6f69d8c4` (the merge commit of #5) to
`1a3ef8b1`, and #7 merged on top of it as `79d2e046`, the branch's tip. The
initial scale factor (#2652, branch `initial-scale-2652`, two commits on
`79d2e046`: `b05b9caa` and its review fix `3a83f08a`; joeleaver/winit-fork#8)
is on the branch, and so is the X11 destroyed-window fix (#2489, branch
`fix-2531-2489`, one commit on `3a83f08a`: `0d01ca6b`;
joeleaver/winit-fork#9). A layer surface's size requests (#2552's content
sizing, branch `layer-one-ask-in-flight`, three commits on `0d01ca6b`:
`becd4b33`, `cbc51611` and the review rework `9610ebc4`;
joeleaver/winit-fork#10) are on the branch, and a surface's input region
(#2741, branch `input-region-2741`, one commit on `9610ebc4`: `70dcdc7c`;
joeleaver/winit-fork#11) is on the branch, and a layer surface's changes and
size request in one commit (#2826, branch `layer-one-commit-2464`, one
commit on `70dcdc7c`: `43f05ac8`; joeleaver/winit-fork#12) is on the branch.
An existing window's activation with a token (#2817, branch `rinch-2817`, one
commit on `43f05ac8`: `19bfe4da`; joeleaver/winit-fork#13) is on the branch.
The split surrogate pairs (#2850, branch `fix-2850-surrogates`, one commit on
`19bfe4da`: `debcf476`; joeleaver/winit-fork#14) are on the branch, merged as
`d3f881d9`. Occluded for a window that cannot be seen (#3328, branch
`rinch-3328-occluded`, one commit on `d3f881d9`: `f18ecc97`;
joeleaver/winit-fork#16) is the pin:

- **Occluded on Wayland, X11 and Windows (#3328, fork PR 16).** Upstream
  sends `WindowEvent::Occluded` only for X11 `VisibilityNotify`, macOS, iOS
  and web. winit-wayland sends it when a configure changes the
  `xdg_toplevel` `suspended` state (popups and layer surfaces never are);
  winit-x11 on `UnmapNotify`/`MapNotify` of its own windows (iconified or
  on another workspace); winit-win32 when `WM_SIZE` enters or leaves
  `SIZE_MINIMIZED`. rinch stops ticking animations in such a window
  (`docs/internals/reactive-rendering.md`, "Hidden windows and the rate cap").

- **A surrogate pair split across two presses (#2850, fork PR 14).**
  `SendInput` with `KEYEVENTF_UNICODE` sends a character outside the BMP as
  two `VK_PACKET` presses, one surrogate each. winit-win32's
  `KeyEventBuilder` holds a high surrogate that ends a press's `WM_CHAR`
  text and joins it to a low surrogate that starts the next press's
  (`pair_split_surrogates`), so the second press reports the whole
  character; any other press and `WM_KILLFOCUS` drop the held unit.
  `docs/internals/focus-and-keyboard.md` has rinch's side.

- **An existing window activated with a token (#2817, fork PR 13).**
  `WindowExtWayland::activate_with_token(token)` sends
  `xdg_activation_v1.activate(token, surface)` for the window's surface,
  which upstream does only at creation (`with_activation_token`). `Ok` says
  only that the request went out: the protocol answers nothing. A popup, X11
  and a compositor without `xdg_activation_v1` get `NotSupported`. Works for
  an xdg-toplevel and a layer surface (rinch sends none for a layer surface).
  rinch's `activate_current_window_with_token` uses it.

- **Layer changes and a size in one commit (#2826, fork PR 12).**
  `WindowExtWayland::set_layer_shell_changes_and_size(changes, size)` makes
  `set_layer_shell_changes` and a size request in one commit: the size is
  asked after the changes (read against the new anchors) and answered as
  `request_surface_size` answers it (sent with the changes, committed,
  applied, its marker started; or held, the changes going out with the
  newest request's `set_size`). Not a layer surface: the changes are ignored
  and the size requested as before. `request_surface_size` goes through the
  same halves (`WindowState::ask_layer_size`, `answer_layer_ask`). rinch's
  #2464 turn uses it (`layer_shell::LayerTurn`).

- **A surface's input region (#2741, fork PR 11).**
  `WindowExtWayland::set_input_region(rects, commit)` sets
  `wl_surface.set_input_region` to the union of surface-local logical rects
  (`None` the whole surface, an empty slice an empty region), for a toplevel, a
  layer surface or a popup. `commit: false` leaves it for the surface's next
  commit (rinch's present of the frame it was computed from); `commit: true`
  commits at once. Upstream has only the whole-window `set_cursor_hittest`,
  which never commits.

- **A layer surface's size requests (#2552, fork PR 10).** A layer surface's
  size is the client's on the axes the compositor does not assign, and the
  protocol does not say which commit a configure answers. Upstream's
  `resize()` sent `set_size` back for every configure applied, so the answer
  to an older request replaced a newer one. Now (`window/layer_asks.rs`, a
  pure state machine, and `types/layer_ask.rs`, the marker):
  - A configure is applied with no `set_size` back (`apply_configured_size`).
  - One request is in flight per layer surface. A request that goes out
    (`set_size`, a commit carrying only that, then a marker) is applied at
    once, and `request_surface_size` answers its size, so the next frame is
    drawn at it. One made while another is in flight is held (a newer one
    replaces it), and `request_surface_size` answers `None`.
  - **A request ends only at its marker**: a `wl_display.sync` sent behind
    the commit and, when it is done, a second. wlroots sends its answer from
    the commit handler (before the first `done`); KWin from a zero timer
    (after the first `done`, before the second). A configure can answer an
    earlier commit: sway's map configure (answering the first buffer) can
    arrive after a new request was committed, and sway reconfigures every
    layer surface on an output when any one commits, so another surface's
    commit carries this one's old size. While a request is in flight a
    configure is therefore remembered, not applied; only the newest is kept,
    and at the marker it is the compositor's answer. With nothing in flight a
    configure is the compositor's own word, applied at once; the first
    configure is always applied (with a request in flight, on the assigned
    axes only).
  - At the marker: a held request goes out, applied at once, keeping the
    compositor's size on an axis it assigns; else an answer equal to the
    request changes nothing, and one that differs is applied and the request
    is sent once more (not applied), a second end at another size standing.
    That resend covers the corner left: KWin silent on the request (its size
    equals the client's buffer) while a stale configure sent just before the
    commit is the newest remembered. A size applied at a marker is reported
    as a resize (`WinitState::queue_resize`).
  - The first version ended a request at the first configure after its
    commit. On sway that applied stale sizes, and rinch's grant rule made the
    smaller one a permanent limit: a note stuck at 60 to 156 wide when 300 was
    asked (review of rinch PR 2703: 2 of 6 runs of a ten-change probe on one
    window, 6 of 11 with a note and a bar anchored to both side edges, at
    30 to 60 ms between changes).
  - Pins: `window::layer_asks_tests` (26, among them both review traces).
    Live: `content_size_probe` in `scripts/isolated-session.sh` under
    headless sway and nested KWin.

- **A window another X client destroyed (#2489, fork PR 9).** When another
  client destroys one of the app's windows (`XDestroyWindow`, `xdotool
  windowclose`), winit's `DestroyNotify` handler reports
  `WindowEvent::Destroyed`, but the events queued before it (the focus-out's
  `ModifiersChanged`) reach the app first, and rinch reads the window's size
  for each. `surface_size_physical` unwrapped `XGetGeometry`, whose
  `BadDrawable` panicked the app. It now answers the last size the window
  reported (its last `ConfigureNotify`), `inner_position_physical` a stale
  position, and `get_frame_extents_heuristic` zero extents, each with a debug
  log. rinch closes the window on the `Destroyed` that follows (see "A window
  destroyed from outside").

- **Initial scale factor (#2652).**
  `WindowAttributesWayland::with_initial_scale_factor(f64)` is the scale a
  window starts at until the compositor sends one. `starting_scale`
  (`window/mod.rs`): the guess when finite and positive, else the parent's
  scale, else 1. A window's or popup's surface is made at it
  (`create_surface_at`), because sctk keeps each surface's whole scale and
  reports only a change from it (`preferred_buffer_scale`, or the outputs
  entered): made at 1, a window started at 2 on an output at 1 never heard of
  the 1 where there is no fractional scaling (review of #2652). Whenever the
  starting scale is not 1, `WindowState::set_initial_scale_factor` sets the
  buffer scale too, rounded up where there is no fractional scaling (the
  viewport maps the buffer otherwise); a popup or parented window used to
  start at its parent's scale with buffer scale 1.
  `WinitState::scale_factor_changed` (`state.rs`) ignores a scale equal to the
  window's current one: no `ScaleFactorChanged`, no `SurfaceResized`, no
  redraw (it used to send them for any preferred scale, the same one
  included). Pins: `window::starting_scale_tests`, against
  `seat::released_tests`' stand-in compositor.

- **Released seat devices (#2656, fork PR 6).** When the seat loses its
  pointer or touch, `remove_capability` releases the proxy, but events the
  compositor wrote for it before seeing the release (a `leave` and `frame`
  behind the `wl_seat.capabilities` event) can already be in the queue, and
  wayland-client dispatches them with no user data on the dead proxy.
  `WinitPointerDataExt::winit_data` and `TouchDataExt::seat` return an
  `Option` and the handlers drop such events; they used to `expect` the data
  and the app panicked ("failed to get pointer data."). The key-repeat timer
  reads its keyboard's data the same way. `seat::released_tests` in the fork
  runs the real `WinitState` against an in-process stand-in compositor
  (wayland-server) that writes the capability change and the device's last
  events in one flush.

- **Registry globals (#2659, fork PR 7).**
  `ActiveEventLoopExtWayland::wayland_globals() -> Vec<WaylandGlobal>`
  (`name`, `interface`, `version`) copies sctk's `RegistryState::globals()`,
  the list winit keeps up to date as globals come and go. rinch reads it
  once, at the event loop's start, for `window_roles` (see "Window roles
  before any window"). It is in `winit-wayland/src/lib.rs`;
  `LayerShellAttributes::output_id` in `window/layer_shell.rs` and its
  lookup in `window/mod.rs` (an unknown id warns and lets the compositor
  choose, as an unknown name does).

- **Popups (#2552, fork PR 5).** Upstream winit#4819 is taken, resolved against
  the layer-shell role: a popup's surface outlives `popup_done` until the app
  drops the window, and a child window holds its parent alive. As a result a
  layer surface given a parent window is refused. A popup's grab is named by
  the newest press of its parent chain; with no such press, creation fails with
  `CreateWindowError::NoGrabCause`. A popup's placement is reported as
  `WindowEvent::Moved`, and `request_popup_reposition` repositions it with a
  token answered by `PopupRepositioned`. One upstream let chain is rewritten
  as nested `if`s, because the branch keeps beta.4's minimum Rust (1.86).

- `WindowAttributesWayland::with_layer_shell(LayerShellAttributes)` makes the
  window a `zwlr_layer_surface_v1` (layer, keyboard interactivity, anchors,
  margins, exclusive zone, output by `wl_output` name, namespace) when the
  compositor has `zwlr_layer_shell_v1`, else an ordinary xdg-toplevel with a
  warning; `WindowExtWayland::wayland_surface_role` says which.
  `set_layer_shell_{margins,anchor,layer,keyboard_interactivity,exclusive_zone}`
  change it at run time and commit at once (a move needs no new frame).
  In beta.4's window state it is a third `WindowType` variant, `Layer`, beside
  upstream's toplevel and popup, with its own configure (`configure_layer`:
  only a size, no states, no decorations). A popup whose parent is a layer
  surface gets it with `get_popup`.
- Requests are sent only within the bound `zwlr_layer_shell_v1` version
  (`set_layer` v2, on-demand keyboard interactivity v4, which falls back to
  none): wayland-client does not check, and the compositor kills the
  connection.
- **Compositor-assigned size** (#2413): `LayerShellAttributes::compositor_size`
  (`LayerShellCompositorSize { width, height }`, changed at run time by
  `set_layer_shell_compositor_size`) asks for the protocol's size 0 on an
  axis, sent only while it is anchored to both edges
  (`LayerShellAttributes::assigned_axes` / `requested_size`; 0 elsewhere is
  `invalid_size`). The surface is created with it, `WindowState::resize`
  sends it on every size request, `request_surface_size` keeps an assigned
  axis at the compositor's size, every attribute change re-sends the size
  (`send_layer_size`: new anchors can start or end an assignment), and
  `configure_layer` takes each axis a configure gives (it took the size only
  when both were given).
- **Several changes in one commit** (#2413):
  `set_layer_shell_changes(LayerShellChanges)` takes any of the properties
  above (`None` keeps one) and sends them under a single commit; the
  single-property setters stay, one commit each (the overlay's moves use
  `set_layer_shell_anchor` and `set_layer_shell_margins`).
- The role's public enums are `#[non_exhaustive]`, as the crate's
  `clippy::exhaustive_enums` asks of upstream's.
- A margin change is confirmed by `WindowEvent::Moved` after a
  `wl_display.sync`, so an app following the pointer with the surface knows
  which origin each pointer position is relative to (#1597;
  `shell::layer_shell`).
- **X11: one `DeviceEvent` per raw pointer event under a grab** (#2114).
  While a window holds `CursorGrabMode::Confined` (an `XGrabPointer` on the
  window with `owner_events`; X11 has no `Locked`, so rinch's pointer lock
  ends up here), the X server delivers each `XI_RawMotion` /
  `XI_RawButtonPress` / `XI_RawButtonRelease` twice to winit's raw selection
  on the root. `dix` `DeliverRawEvent` delivers once through the grab's
  owner-events path, which walks up to the root, and once more in its loop
  over root windows, because `FilterRawEvents` skips the grabbing client only
  when the grab window is the root. The two copies are identical and
  adjacent, so `PointerMotion`, raw `Button` and valuator `MouseWheel` came
  doubled. Mouse-look turned twice as far as on Wayland, Windows or macOS.
  The fork's `XConnection` records which window holds the client's pointer grab
  (cleared by every ungrab, unmap and destroy), and while one is held
  `winit-x11/src/raw_duplicate.rs` passes the first of each identical
  back-to-back pair and drops the second. It pairs rather than dropping every
  repeat, so genuine identical events in one millisecond survive; without a
  grab it filters nothing. Raw keys arrive once (winit never grabs the
  keyboard) and are not filtered. Measured in Xwayland under a nested
  `kwin_wayland --virtual` with XTest, before and after; not measured on a
  real X.Org server with a physical mouse (it shares the `dix` code).
- **`ApplicationHandler::monitors_changed`** (#2414; winit-core, a default
  no-op, forwarded by the `&mut A` / `Box<A>` impls). No detail: the app reads
  `available_monitors`, current by then. Wayland: sctk's `new_output`,
  `update_output` (`wl_output.done`, which follows an `xdg_output` change too)
  and `output_destroyed` set `WinitState::monitors_changed`, and the next
  `single_iteration` calls it after the whole dispatch (sctk drops a removed
  output from its list only after `output_destroyed` returns), before the
  windows' compositor updates; the flag is cleared after the initial
  roundtrip, so start-up outputs are not announced. X11: in
  `process_dpi_change`, after the cached monitor list is dropped and before the
  windows' scale changes (also when nothing had cached a list), so on every
  RandR `RRScreenChangeNotify` and every root `RESOURCE_MANAGER` /
  XSETTINGS change (`Xft.dpi`, winit-x11's scale). Not emitted on Windows,
  macOS or elsewhere.
- **X11: RandR events reach the event processor** (#2414). winit-x11 selects
  `RRScreenChangeNotify` on the root but reads events through Xlib, which drops
  an extension event no library registered a converter for, and winit made its
  RandR requests over x11rb only: `process_dpi_change` never ran from RandR.
  `XConnection::new` calls `XRRQueryExtension` (libXrandr through x11-dl, as
  it calls `XFixesQueryExtension`), so libXrandr is now required by the X11
  backend, like libXfixes and libXi.
- **X11: property changes on the root are selected** (#2414). `property_notify`
  treats a `RESOURCE_MANAGER` change as a scale change, but nothing selected
  `PropertyChange` on the root. The event loop adds it to the client's root
  mask. KWin writes `Xft.dpi` there for Xwayland when an output's scale
  changes; before, winit saw the new scale only at the next RandR event.
- **`MonitorHandleExtWayland::{logical_position, logical_size}`** (#2414):
  `xdg_output`'s logical rectangle. winit's `position()` is the logical
  position times the integer `wl_output.scale` and its video mode is
  unrotated, so neither gives an output's logical rectangle under fractional
  scaling or rotation.
- **An activation token names the input that asked for it** (#2501). Each
  Wayland window notes the seat and serial of the latest input it received
  (`WindowState::note_input`: a key press, repeat or release while it has the
  keyboard focus; a pointer button press, not its release, since Mutter
  accepts only the press's serial; a touch down), and
  `Window::request_activation_token` sets them on the token request
  (`set_serial(serial, seat)`) before its commit. The window's own latest
  input, not the seat's, so the serial belongs to the surface the same
  request names. A window that has received no input requests the token
  without a serial, as upstream does, and the compositor decides what it is
  worth. winit still delivers `WindowEvent::ActivationTokenDone` after the
  window is dropped, under the dropped window's id: rinch matches it by
  serial (see "Activation Tokens").

The beta.2 branch (`rinch-patch`, kept for apps still on it) also carried
Wayland drag and drop (SCTK's `DataDeviceManager`) and its fix to report DnD
positions in physical pixels (#1656). Upstream beta.4 has its own Wayland DnD,
through the data transfer API every platform now uses, and scales its
positions to physical pixels as a pointer's, so neither is carried. rinch
translates the data transfer events in `shell::os_file_drag` (see
`pointer-drag-tooltips.md` "File Drop").

**`dpi`: one crate, crates.io's.** Upstream's workspace takes its in-repo
`dpi` by path (master's, not byte-identical to crates.io 0.1.2), while the
published `winit` 0.31.0-beta.4 depends on crates.io `dpi ^0.1.2`, as muda
does. The fork's commit `34f153bd` makes its workspace take crates.io
`dpi = "0.1.2"` too, so the graph has one `dpi` and an app that names
crates.io `dpi` itself never meets "expected `dpi::PhysicalSize`, found
`dpi::PhysicalSize`". `cargo tree -d` shows no second `dpi`; keep it so on a
bump.

**Features: winit's defaults, with skrifa-drawn decoration titles (#2434).**
rinch depends on winit with `default-features = false` and names `x11`,
`wayland`, `wayland-dlopen` and `wayland-csd-adwaita-skrifa`. winit's
`default` has `wayland-csd-adwaita` in that last place, and it draws the
client-side decorations' title text (sctk-adwaita, used on compositors without
server-side decorations, such as GNOME) with `ab_glyph`, which brings in
`owned_ttf_parser` and `ttf-parser`. `ttf-parser` is unmaintained
(RUSTSEC-2026-0192), and every app on rinch with `desktop` got the advisory.
The skrifa flavour draws the same titled decorations with skrifa 0.44, the
version parley already links, so it adds no crate. The lockfile lost those
three crates and `ab_glyph_rasterizer`. Keep the four flags in step with the
fork's `default` on a bump. The other advisory the issue names,
`proc-macro-error` (RUSTSEC-2024-0370, through muda's gtk-rs 0.18 on Linux),
is still in the graph.

On a winit bump: rebase the branch's commits onto the new tag on a new branch
(apps on the old one keep building), move the rev here, and read upstream's
changelog for API breaks (beta.3 made most public enums `#[non_exhaustive]`;
beta.3/4 replaced the path-carrying `DragEntered`/`DragMoved`/`DragDropped`
with the data transfer API).

### wgpu Fork

**Removed in #1955** (wgpu 27 → 30, Vello 0.7 → 0.11). rinch builds against
crates.io wgpu 30, and (since #1962) `Cargo.toml` has no `[patch.crates-io]` for wgpu or winit (its one
entry, since the Stylo fork, is `selectors`: `dependencies.md` "Stylo Fork").

The fork (`joeleaver/wgpu-fork`, branch `rinch-patch`, one commit `54b7ce08`
touching `wgpu-core/src/instance.rs`) forced the `STORAGE` flags for
Rgba8Unorm/Rgba8Snorm/Bgra8Unorm in `Adapter::get_texture_format_features`,
for transparent Vello windows on DX12 + DirectComposition. Its upstream
counterpart, gfx-rs/wgpu#8908, was closed unmerged on 2026-01-28. It was dead
code for rinch: wgpu-core consults that function only for a device with
`TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES` or a downlevel one, and rinch asks
for `Features::default()` (`shell::desktop`) on DX12, which is not downlevel.
Otherwise wgpu applies the format's guaranteed features, and Rgba8Unorm always
includes `STORAGE_BINDING` (WebGPU guarantees it). The only storage texture
rinch binds is its own Rgba8Unorm intermediate (`WgpuRenderer::create_render_texture`);
the window surface is configured `RENDER_ATTACHMENT | COPY_DST` and is only
copied or drawn into. (wgpu-core 30's `present.rs` still gives a surface
texture `RENDER_ATTACHMENT` alone, so Vello could not write the surface
directly with or without the patch.)

So downstream projects copy no wgpu patch any more; a wgpu upgrade is a
version bump. The DX12 transparent-window case still wants a check on a
Windows host after each upgrade.

**Apps that share rinch's `Device`** (`App::gpu_config`, `App::external_gpu`,
`gpu_handle`, `GpuTextureRegistrar`, the embed API) must build their wgpu
types from `rinch::wgpu`, which is now wgpu 30, and Vello types from
`rinch::vello`. The migration from wgpu 27:
`docs/src/guide/game-engine.md#migrating-from-wgpu-27-to-30`.

### Vello Fork

**Carried since #1955** (Vello 0.11). The workspace depends on `vello` from
https://github.com/joeleaver/vello-fork, pinned by rev
(`02f1b4fc9b9f4c45f336282979c7e0e4bd8d5db8`, the head of joeleaver/vello-fork#32,
edges that start far outside the target (#4013), over `d44a99d6`, the merge of #30,
naga modules named relative to `OUT_DIR` (#3946), and #31 (CI only), over `865e6072`, the merge of #29,
hard stops in gradients drawn where they are (#3613), over `d5a3fd6d`, #28,
sweeps with coinciding angles drawn as Skia draws them (#3593), blurred rects
at pixel centres (#3594) and the COLR Porter-Duff composites held to Chrome
(#3600), over `4f123b4f`, the merge of #27,
gradients sampled at pixel centres (#3564) and COLR held to Chrome (#3592),
into `rinch-patch` over `ed6a7222`, the merge of #26,
COLR glyphs drawn to the spec (#3153), over `8a1bf11e`
(#22, #24 and #25: the fork's CI, its LFS store and the `debug_layers`
buffers, none of which changes what rinch builds), over `632339dd`, the merge of #23,
the bump download going back to the pool once read (#3299),
over `2696f671`, the merge of #20,
learned bump sizes (#3300), over `e85698bd`, the merge of #19,
the image atlas starting at 256, over `88a4d4be`, the merge of #18,
one compute pass for consecutive dispatches (#2688), over
`0484a19a`, the merge of #17,
COLR glyphs skrifa cannot paint (#3155), over #16's head
`433e3e6e`, the atlas keeping no image, on top of the merge of #15's glyph sources (#3148) into
branch `rinch-patch` at `867255c7`, itself over `b800513d`: joeleaver/vello-fork#11's
bilinear taps (#2528) merged with #13's bump reports and #14, over #10, #9 and #8):
the vello `v0.11.0` tag plus the image atlas below, **Bump buffers**, the **Blend
stack**, **Tinted alpha-mask images**, **Subpixel (LCD) mask images**, **Shaders
from build-time naga IR**, **Bind groups reused** and **One compute pass** after it, **COLR to
the spec** below, and the public
**glyph sources**: `vello::GlyphSources::get` (a glyph's COLR glyph, if
skrifa paints its graph without an error, else the bitmap `glyph_for_size`
picks for the run's font size, else its outline; before #17 a graph skrifa
could not paint, a cycle or a bad offset, panicked on `paint().unwrap()`) and
`vello::bitmap_image` (a bitmap's decoded pixels, `None` where `draw` skips
it), which `DrawGlyphs::draw` calls and `rinch_dom::ink` asks (see
`platform.md`, "Which characters draw no ink"). The
fork's `vello` takes `vello_encoding` and `vello_shaders` by path, so all three
come from the fork.
It is a dependency, not a `[patch.crates-io]` entry, so an app on rinch gets it
with nothing to copy; apps build Vello types from `rinch::vello` (a second
`vello` from crates.io would be an unpatched copy whose types do not match).
Nothing in the graph may pull crates.io `vello`: `anyrender`/`anyrender_vello`
did and were unused, so #1955 removed them. The rev is pinned so a push to the
fork's branch never changes rinch; moving it is a commit here.

Vello 0.9 made the image atlas persistent: an image stays resident across
renders, keyed on its blob's id, and is uploaded again only when new or marked
dirty. Three parts of that broke rinch, and none has a cheap rinch-side fix:

1. **A render of a scene with no late-bound resources wiped the atlas.**
   `Resolver::resolve` returned `Images::default()` (size 0) for a scene with
   no image, gradient or glyph run, so the renderer replaced the persistent
   atlas texture with a 1x1 one, and the next render with images replaced
   that with an empty full-size one, while the cache still held its images as
   uploaded: every resident image drew transparent until marked dirty. A
   solid-colour partial frame (a hover) was enough. The patch reports the
   current atlas size with nothing to upload.
2. **An image stayed resident for two renders after its last use**
   (`EVICT_AFTER_GENERATIONS = 2`), with no call to free it, so the 8192x8192
   atlas had to hold three scenes' images. Large or many images re-encoded per
   paint, live frames, and a resized `RenderSurface`'s old texture beside its
   new one (#1861 item 2) went undrawn. The patch sets it to 0: when an image
   does not fit, any image the current render does not draw gives up its space.
3. **The atlas kept every image it drew alive** (joeleaver/vello-fork#16). A
   resident entry held the image's `ImageData`, so its pixel buffer, for as
   long as the image stayed resident (it leaves only when a new image does not
   fit, so up to the 8192x8192 atlas, about 256 MiB of pixels per renderer),
   to repack the atlas from when it grew; and the upload and pending lists
   held the last uploads until the next render that had images. A picture
   rinch's image cache dropped, or a `RenderSurface` frame after unmount,
   stayed in memory until then or until the renderer was dropped (a frame's
   buffer was still held three times after unmount and another render). The
   patch keeps a blob id and a place per entry; an upload, new or marked
   dirty, takes the pixels from the image the scene draws (the same bytes: a
   `Blob` is immutable and its id never reused); a grown atlas starts empty,
   since its new texture is empty and every image was uploaded again anyway
   (the current scene's at once, any other when next drawn); and the resolver
   drops its pending images after each resolve and its uploads when the
   renderer has recorded them (`Resolver::release_uploads`).
4. **The atlas started at 1024x1024** (joeleaver/vello-fork#19), 4 MiB of
   Rgba8 VRAM from the first frame, which an app with few glyphs never
   fills (the mem-probe `monitor` scene uses 63 KiB of it). The patch starts
   it at 256x256 (`DEFAULT_ATLAS_SIZE`, 256 KiB). A scene that needs more
   grows it by doubling inside the same resolve, as before
   (`resolve_pending_images` restarts its pass), so a larger need costs a
   re-upload per doubling, never a frame. With rinch's 4 MiB allocator
   blocks (`DEVICE_MEMORY_BLOCK`), the monitor scene's settled VRAM went
   from 75.3–75.5 to 69.6–69.9 MiB (`memory-gpu.md`).

**Why 0 is safe.** A render's atlas writes are `Queue::write_texture` for CPU
images and `copy_texture_to_texture` for override textures, recorded in that
render's own command encoder ahead of its dispatches (`wgpu_engine.rs`,
`Command::WriteImage`). wgpu documents that `write_texture`/`write_buffer`
transfers "begin GPU execution only on the next call to `Queue::submit()`,
just before the explicitly submitted commands" (`Queue::write_buffer` docs,
wgpu 30), and a queue executes its submissions in order (WebGPU's queue
timeline), with wgpu-core's resource tracking placing the barriers between a
texture's uses. So the write for render N+1 runs after every command of
render N, including render N's reads of the space being reused. The same
ordering is what stock Vello 0.11 already relies on when it re-uploads a
resident image marked dirty: that write lands on the very region the previous
render read, recorded and submitted the same way. (Vello 0.7 is no precedent:
it created a new atlas texture every render.)

Pins: `compositor::gpu_alpha_tests::gpu_alpha_vello_image_survives_a_solid_only_render`
(1), `gpu_alpha_vello_repaints_keep_every_large_image` and
`render_surface::gpu_atlas_tests::gpu_render_callback_atlas_share_holds_for_idle_surfaces`
(2); each fails with stock `vello_encoding`.
`render_surface::frame_release_tests::gpu_an_unmounted_surface_frame_is_held_by_its_handle_alone`
and `gpu_vello_keeps_no_image_it_drew` (3), on a real device with the renderer
alive; each fails at the fork's `867255c7`. The fork carries unit tests in
`image_cache.rs` and `resolve.rs`.

rinch also hands Vello one blob per image (`DecodedImage::blob`, and
`paint::frame_blob::frame_blob` for a live frame's shared buffer), so an image
repainted unchanged stays resident and is not uploaded again. Since the atlas
keeps no blob, the id has to last between paints without anything holding the
pixels for it: a picture's blob lives in its `DecodedImage`, and a frame's is
the frame's own `Arc` (the `Arc<Vec<u8>>` becomes the blob's
`Arc<dyn AsRef<[u8]>>`, one allocation), so the weak blob `frame_blob` keeps
upgrades, same id, for as long as anything holds the buffer, the surface's
`SurfaceBuffer` between paints, and keeps nothing alive itself. Its weak
reference also makes `submit_frame`'s `Arc::get_mut` fail, so a new frame goes
into a new buffer, a new id. rinch keeps a
`RenderSurface` texture it draws into in place fresh with
`mark_override_image_dirty` (`SurfaceImages::sync`).

**Bump buffers (#2066, #2071, #2466).** Vello's GPU stages allocate tiles,
command lists and the like from bump-allocated buffers, and a frame that needs
more than they hold is not drawn, which on a transparent window is a blank
window. Stock Vello gives them fixed, hand-picked sizes (2^21 tiles, 2^23 ptcl
words, 2^21 lines and segments): about 165 MiB of GPU memory per renderer
whatever it draws, a 1280x40 bar included (#2466). The fork does four things
about it.

1. *First sizes from the frame (#2466, joeleaver/vello-fork#8).*
   `BumpSizes::initial` sizes each buffer from the target's 16x16 tiles `T` and
   256x256 bins `B` and the resolved scene's path tags `S`, paths `P`, draw
   objects `D` and deepest clip/layer nesting `N` (`Encoding::max_open_clips`,
   kept as the scene is encoded), each capped at the device's limit after the
   pool's rounding:

   | buffer | first size | margin over the most measured |
   |---|---|---|
   | tiles | max(min(P, 64) x T, 2^12) | 2.1 (30.7 per target tile, overlapping floating panels) |
   | ptcl | 512 T | 4.6 (110 words per target tile) |
   | lines | max(8 S, 2^14) | 2.2 (3.6 per segment: large circles, wide round strokes) |
   | segments, seg_counts | max(16 S + 4 T, 2^15) | 3.1 (8.2 per segment at 4K, rising with the target) |
   | binning | clamp(D x B, 2^10, 2^18) | an exact bound |
   | blend spill | 2^12 if N <= 4; else clamp(512 x (N - 4) x T, 2^12, 2^20) | exact below the cap: `coarse.wgsl` spills a tile only `if max_blend_depth > BLEND_STACK_SPLIT` (4), 2 x (depth - 4) x 256 words; capped at Vello's 2^20, so a scene that fits today still fits |

   The calibration rendered rinch's examples (ui-zoo's 18 sections,
   markdown-editor, node-graph-demo, tree-demo, todo-app,
   floating-panels-demo) and a deliberately curve-heavy scene at 1280x720,
   1080p and 4K on a Radeon 890M; its table is in joeleaver/vello-fork#8, and
   `vello_encoding`'s `config::initial` tests pin each rule against recorded
   counts. Pimble and other GPUs were not in it. Since #3300 these rules are
   the first size, and the ceiling unless a frame needed more. They are not
   every frame's size (item 5).
   `use_cpu` and WebAssembly, which read no counters back and so would
   never see an overflow, keep Vello's sizes raised to the target floors of
   joeleaver/vello-fork#3 and #4 (`BumpSizes::floors`: tiles 32 and ptcl 512
   words per target tile); rinch uses neither. With the readback, 512 ptcl
   words a tile is the floor #2071 set: 8 sequential full-window opacity layers
   overflow 256 at 4K. It is now most of what is left at 4K (64 MiB of about
   90), at 4.6 times what anything measured used.
2. *No wait.* `render_to_texture` submits and returns. Its counters are mapped
   after submit and collected with `PollType::Poll`. From #2066 until #2071 it
   waited for the GPU after every frame, once per split slice, and on a shared
   device for the embedder's work too: a 110 ms GPU frame held the main thread
   110 ms, where it now holds it 1.7 ms (Radeon 890M, 4K). Do not add back
   a blocking poll here; `device.poll(wait_indefinitely)` waits for everything on
   the device.
3. *Recovery.* A frame that overflowed has gone out undrawn by the time its
   counters arrive, along with any frame submitted meanwhile. The buffers grow,
   and `Renderer::check_frames` answers `Lost`. So it does, conservatively, for a
   frame whose counters are never seen: pushed out of the 64-entry queue, or a
   failed map. It is the caller's job to draw again, because the frame's damage
   is long spent:
   - `RinchRuntime::check_vello_frames` runs in `about_to_wait`, where
     `WgpuRenderer::check_frames` tells `UiTextureState`, so `ui_invalid_reason`
     makes the next frame full (`repaint_full_invalidated`). A full frame paints every
     kept split slice again, and repairs a lost partial frame's rects. Then it
     requests the redraw. On `Pending` it arms a `WaitUntil` every 8 ms, so a
     window at rest is back on `Wait` soon after the GPU finishes. It asks
     every open window's renderer (`RinchRuntime::roles`: the main window,
     DevTools and each `open_window` window, so in a windowless app all of
     them), and the wake stays armed while any one is `Pending`. Until #2781
     it asked only the main window's and DevTools': a second window's
     overflowed frame stayed undrawn while it was at rest, and its buffers
     grew only when a later frame's render collected the counters. A hidden
     window is asked through the renderer parked for its show (#2545), which
     a prepared window (#2633) draws with: on `Lost` it is prepared again at
     its scale, inline, and that frame keeps the wake armed; any other hidden
     window's next frame is its show's, full. A window with nothing out costs
     a call that returns before polling (Vello's `collect_bump_readbacks`
     returns on an empty queue), and closed windows are gone from the list.
     With a shared device (`gpu_handle`) each window still has its own Vello
     renderer and readback queue; a poll from one maps the others' counters,
     which their own look then reads.
     The buffer a frame's counters are copied into (`"download"`) goes back
     to the renderer's pool once read, so later frames reuse it (#3299,
     joeleaver/vello-fork#23). One dropped unread, pushed out of the queue or
     failed to map, is freed.
   - `RinchOverlayRenderer::check_frames` sets `fed` to 0 and tells its
     `UiTextureState`, so the next frame is full. `render` calls it, which is enough for a host rendering every
     frame; an event-driven host calls it itself (`game-engine.md`). Android's
     loop asks for a redraw and has a timed wake as the
     desktop does.
   - A test or tool calling `render_to_texture` directly gets none of this:
     after it, `check_frames` until not `Pending`, and render again on `Lost`.

   A failed buffer grows to what it asked for plus a quarter. The stages after
   a failed one stop short of saying what they need, so a frame can be lost
   once per buffer; since #2466 a frame that ran out of lines also grows its
   segments and segment counts to 8 per line asked for, so it does not then
   run out of those in turn.
4. *No dead sizes in the pool.* The engine's pool keeps buffers for reuse by
   size class and label. Once one of the six bump buffers (tiles, segments,
   ptcl, lines, seg_counts, blend spill) is created at a new size, the pool
   drops its other sizes of that label (`BUMP_BUFFERS`), smaller or larger, so
   a learned shrink (item 5) frees memory. Until #3300 it dropped only smaller
   ones. `bin_data` is not among them: its size also counts the scene's
   binning info, so it moves both ways.
5. *Learned sizes (#3300, joeleaver/vello-fork#20).* Each renderer has a
   `vello_encoding::BumpPolicy`:
   - Each fitted frame's bump report gives its need per rule unit. The policy
     keeps the high-water mark of each.
   - After 120 fitted frames, a frame is given twice that need times its own
     units, never less than the most any recorded calibration frame needed
     per unit (`BumpSizes::most_recorded`). A scene no denser than those
     recorded fits from its first frame, whatever the renderer drew before.
   - Each field has a ceiling. It is the rule, unless a frame needed more
     than its rule. Then it is the rule times the most any frame needed over
     its rule, +25%. That part is never more than the most any frame needed,
     +25%, so a sparse scene past a floor-sized rule cannot lift a dense
     scene's size. A per-unit peak never carries a size past the ceiling.
   - Every 120 frames, the sizes shrink to the most that window asked for,
     where that is under ¾ of them.
   - An overflow (item 3) puts the sizes back to at least the rules (and what
     the failed stage asked for, +25%), so the redraw fits. If the rules, or
     what an earlier overflow grew a buffer to, would have held the frame, the
     warm-up doubles. A
     scene that keeps jumping thus soon stays on the rules.
   - Blend spill is not learned: its rule is the exact bound.
   - A window's partial frames, slices and full frames share one size per
     buffer.

   The cost: a scene denser than twice anything the renderer has seen and
   than every recorded frame, but within its rules, loses one frame where the
   fixed rules held it, and is redrawn at once.
   The system-monitor scene settles 10 MiB of VRAM lower (`memory-gpu.md`).

Pins: `app::tests::gpu_bump_overflow_2071_tests` (overflow found, repaired, never
forgotten; eight full-window layers at 4K draw first time) and
`app::tests::gpu_bump_sizes_2466_tests` (a 1280x40 window holds under 4 MiB of Vello
buffers; the eight-layer page, the calibration's curve scene and a page of
cards draw first time on a new renderer at 1080p and 4K; four full-target
layers nested at 4K fit the blend floor, five are lost once and then draw).
The fork's `vello_research_tests` snapshots, `deep_blend` (7 nested layers)
among them, pass with it; their images come from upstream Vello's LFS store,
since the fork's has none. How deep real apps nest is unmeasured: no
calibrated rinch scene went past 4.

**Recalibrating: `examples/bump-calibration` (#2466).** The rules above are
measured, not derived, so they are measured again on a new GPU, for a new kind
of scene, or after a change to Vello's shaders. The fork's bump reports
(joeleaver/vello-fork#13) say, for each frame whose counters come back, what it
needed of each buffer (`BumpReport::needed`, the counters with the ptcl's 64
words a tile added: `BumpSizes::needed`, which `grown_for` grows from too),
what it was given, and the rules' first sizes for its target and scene
(`BumpReport::initial`). `vello::Renderer::record_bump_reports(capacity)` turns
them on (off, the renderer keeps nothing; 20 unchanged frames cost the same
instructions either way, measured in #13) and `take_bump_reports` drains them;
`RinchOverlayRenderer` passes both through. The example renders the curve
scene and ui-zoo's sections (all but those that use media or the network,
`ui_zoo::Section::uses_media_or_network`: an exhaustive match, so a new
section is in the calibration or does not compile) at
720p, 1080p and 4K, each on a new renderer, and prints per scene and size each
buffer's smallest first size over need (the margin the rule leaves, under 1
where a first frame runs out), lines and segments per path tag, tiles and ptcl
words per target tile, and the deepest nesting. Run it in an isolated session:
`scripts/isolated-session.sh cargo run --release -p bump-calibration`
(`-- --size WxH --scene curves|ui-zoo`, each repeatable). With `--shared`,
each size has one renderer for all the scenes, in the order given, and a scene
may be given more than once. A later scene then meets the sizes the renderer
learned from the earlier ones. The `given/need` column is the smallest size a
frame was given over its need: under 1 where it ran out. On the Radeon 890M it
gives #2466's figures for these scenes exactly (curves at 4K: 27.58 tiles and
64.5 ptcl words a target tile; ui-zoo at 720p: 5.90 and 81.0). The calibration's
other examples (markdown-editor, node-graph-demo, tree-demo, todo-app,
floating-panels-demo) are not in it: their component functions are not
exported. Pinned by `tests/main_thread/embed_bump_reports_2466.rs` (off until asked, a
frame's needs beside its sizes, drained by a take, stopped by 0).

**Blend stack (#2103).** `fine.wgsl` keeps the backdrop of each open clip or
layer while it paints the layer's content, and composites the content over it
at the pop. Stock Vello packs that backdrop to 8 bits a channel
(`pack4x8unorm`). The fork packs it to 16 (`pack2x16unorm`, two words a pixel,
in registers and in the spill buffer past four levels; `coarse.wgsl` allocates
twice the spill). The 8-bit stack rounded the premultiplied backdrop once more.
Over an opaque backdrop it rounds the colour. Over a translucent one it rounds
the alpha as well, and the alpha's error is later multiplied by whatever the
result is composited over. A split surface's above slice
(`docs/design/split-layer-gpu-surfaces.md`) is rendered over transparent and
composited over the surface. Where a glyph's antialiased edge was under a later
box-shadow's clip layer over the surface, the split was 2 levels off the
in-scene frame, past D10's one. The window's scene changes too, by at most a
level in tiles a clip's edge crosses, towards the float result. Pinned by
`shell::split_pages_1865_tests::gpu_split_pages_2103_glyph_edge_shadow_tail`
(red with the 8-bit stack).

**Tinted alpha-mask images (#2286).** An image draw carries one more word, a
premultiplied tint, and a mask mode in bits 16-17 of its sample word
(`DrawTag::IMAGE` is `0x2D0`, info 11 and scene 4 words; upstream `0x28C`, 10
and 3). In mode 1 (`IMAGE_MASK_ALPHA`) the fine shader's `image_paint` reads the
sampled texel's alpha as coverage and paints the tint in it, in every quality
arm; the pixel format is read as one bit, so the mode never reaches it.
`Encoding::encode_image_mask`, `Scene::fill_image_mask` and
`Scene::draw_image_mask` are the API. The glyph-mask atlas draws every glyph
this way (`paint-and-damage.md`, "Glyph-mask atlas"): one mask for every colour.
Pins: the fork's `encoding::tests::image_mask_draw_data` (the draw data and the
tag's sizes) and `gpu_glyph_atlas_2286` (pixels).

**Subpixel (LCD) mask images (#2286 stage 3, joeleaver/vello-fork#7).** Mask
mode 2 (`IMAGE_MASK_LCD`; `Encoding::encode_image_lcd_mask`,
`Scene::draw_image_lcd_mask`): the texel's RGB is per-channel coverage, its
alpha their mean. Only the nearest arm composites it per channel
(`lcd_composite` in `fine.wgsl`; `image_paint` draws any mask mode as grey
coverage in the bilinear and bicubic arms). `lcd_composite` takes the current
layer's pixel and, while it is not opaque, composites it over the next clip's
backdrop down the blend stack (registers, then the spill buffer at depth four
and past); over an opaque result it blends per channel and writes the opaque
pixel into the current layer, else it paints the grey coverage as mode 1. The
fold is exact only for source-over layers, so rinch draws mode 2 only with no
opacity, blend or isolated layer open (`paint-and-damage.md`, "Subpixel (LCD)
text"). Pins: `image_mask_draw_data` (mode 2's words) and
`gpu_subpixel_text_2286` (pixels, including the spill at depth 6).

**Shaders from build-time naga IR (#2468, joeleaver/vello-fork#9).** Stock
Vello hands wgpu each shader's WGSL, so every `Renderer::new` (one per window,
overlay and embed renderer) parsed all 21 shaders with naga: 119 M of its
149 M instructions with a warm driver cache, which no cache removes. The
fork's `vello_shaders` build script already parses each shader to read its
bindings. Its `naga_ir` feature also serializes that module (postcard) and
embeds it as `ComputeShader::naga_ir` (about 106 KB). vello's `naga_ir` feature,
which `crates/rinch/Cargo.toml` turns on for native targets (on WebGPU, wgpu
would write the module back out as WGSL), creates the shader from
`ShaderSource::Naga`, so wgpu still validates the module and translates it for
the backend; only the parse goes. `Renderer::new` falls to 36.5 M instructions,
and 9-16 ms of CPU from 24-42 ms (one init thread, RADV). A module that does not
decode, which would need the build script's naga and wgpu's to differ (cargo
resolves one 30.x for both), falls back to its WGSL with a warning. Pin: the
fork's `vello_shaders/tests/naga_ir.rs` (each shader's IR is byte-for-byte a
fresh parse of its WGSL).

The generated `shaders.rs` names each module with
`include_bytes!(concat!(env!("OUT_DIR"), …))`, never by an absolute path
(#3946, joeleaver/vello-fork#30). A written-out path made the source differ in
every build folder, so the shared compiler cache missed for `vello_shaders`,
`vello`, `rinch-dom` and `rinch`. Keep it that way through a Vello rebase.

rinch builds every window, overlay and embed renderer, and the Android
shell's, through `gpu_init::new_renderer` (the Android GPU self-test in
`android_runtime.rs` keeps Vello's options).
That function caps the shader-compile threads at 4 (Vello's own default is
`max(parallelism, 4) - 2`) and calls glibc's `malloc_trim` afterwards. With a
cold driver cache, Vello's default 20 threads left 52 MB of freed compiler memory
in their malloc arenas; with the cap and the trim, 12-16 MB is left. The table is
in `gpu_init.rs`, and the knob is `App::gpu_init_threads` /
`RINCH_GPU_INIT_THREADS`.

**Bind groups reused (#2469, joeleaver/vello-fork#10).** Stock Vello made
every dispatch's bind group again on every frame: 15 a frame for a small
scene, a third of `render_to_texture`'s instructions. The fork's engine keeps
them in a `BindGroupCache`, keyed by the layout and the exact buffers (with
offset and size) and texture views they bind (wgpu's identity `Hash`/`Eq`).
A frame binds the pool's same buffers as the frame before it, so a repeated
frame makes at most 2. A group unused for 16 recordings is dropped. Groups that
bind something the caller passed in (rinch's target view, new each frame, and
its texture, new each resize) are never cached, and a group binding an image
the recording destroys (the gradient ramps) goes with it: otherwise each
cached group kept a window-sized texture alive, about 16 MB more per 1440p
resize. A 1280x32 bar's `render_to_texture` went from 780 K to 650 K
instructions a frame. When the pool lets a grown buffer's old sizes go
(joeleaver/vello-fork#8), the cache starts afresh so it does not keep them. Pins: the fork's `bind_group_cache_tests` (ignored, need
an adapter), including `a_target_made_per_frame_is_released`.

An overflow costs a visible frame, or one per buffer that runs out, since a stage
after one that failed stops short of saying what it needs: 400 window-sized
layers at 1024x768 took three frames to draw. A frame that needs more than the
device's largest buffer stays undrawn, logged, and is not reported as lost, or
the shell would repaint it forever. `Limits::default()` caps a buffer at 128 MiB
unless the app asks for more (`GpuInit`). Growth is not undone, and the pool keeps
a buffer of each size class it has used.

A lost device is not reported by any of this. wgpu's `Device::poll` panics on
one rather than returning an error (`handle_error_fatal`; a `DeviceError::Lost`
is no `PollError`), and the check polls, as the desktop's present always has.

Pins: `app::tests::gpu_bump_overflow_2071_tests` (full frame, frames in flight, partial
frame, a frame pushed out of the queue, 8 layers at 4K drawing first time) and
`gpu_split_runtime_an_overflowed_slice_is_painted_again`, all without a blocking
poll before the decision; `shell::desktop` and `a_lost_vello_frame_makes_the_next_frame_full`
for `UiTextureState`, with no adapter; the fork's `bump_sizes_tests` for the
floors. A failed map has no test. The loop's half, which windows are asked and what a
lost frame does to each, is `shell::rinch_runtime::actions::frame_check_2781_tests`
(#2781): two tests with no adapter, each window's renderer a stand-in that
answers as Vello does and keeps the real `UiTextureState` (a second window's
lost frame is redrawn in full, its buffers grow, and the wake is armed while
only it has frames out; a windowless app's windows are each asked), and two
`gpu_bump_overflow_second_window_*` with an adapter: a shown second window
healed by the looks alone, and a hidden prepared one through
`check_vello_frames` itself, its parked renderer and its preparation again. A
shown window's `request_redraw` needs an OS window, which no test has: to see
it, run a page of 400 layers in a nested compositor with `RINCH_PERF=1` and see
the frames repeat with no input.

**One compute pass (#2688, joeleaver/vello-fork#18).** Stock Vello began a
compute pass for each dispatch, about 15 a frame. wgpu-core records every
compute pass into two Vulkan command buffers (the pass and its barriers), and
RADV keeps a command stream for every command buffer an encoder records, so
each encoder in flight held about 30 of them. The fork's `run_recording`
keeps one pass open across consecutive dispatches (`Encoding` in
`wgpu_engine.rs`) and ends it only where the encoder itself is needed: a
clear, a buffer or texture copy, the debug layers' render pass. A frame is now 3
passes. In the `mem-probe` `monitor` scene the command-stream objects went
from 405 (21.8 MiB) to 111 (6.7 MiB) and settled VRAM from 89 to 75–76 MiB
(`memory-gpu.md`). wgpu still puts barriers between the dispatches of one
pass, so the order of their reads and writes is unchanged. Pin: the fork's
`consecutive_dispatches_share_a_compute_pass` (ignored, needs an adapter).

**COLR to the spec (#3153, joeleaver/vello-fork#26).** The fork's
`DrawColorGlyphs` (`scene/colr.rs`; the PR moved it and `DrawGlyphs` out of
`scene.rs`) departed from the OpenType COLR spec in three ways. The software
painter followed the spec (#3151), so one emoji could look different on the
two renderers:

1. **Blend modes.** Every W3C blend of a `PaintComposite` (`multiply`,
   `screen`, the HSL modes and the rest) fell through to source-over. They
   now map one for one to Vello's `Mix` modes, composited source-over
   (`blend_mode`). The Porter-Duff modes were already its `Compose` modes.
2. **Sweep gradients.** COLR measures a sweep's angles counter-clockwise in
   the font's y-up space. skrifa hands them over clockwise, and Vello's sweep
   turns from +x towards +y of the space it is given, so a sweep came out
   mirrored. The gradient is now defined in font units mirrored in y, under a
   `FLIP_Y` brush transform. glifo uses the same bridge.
3. **A bare `fill` under a clip box.** skrifa sends a solid or gradient
   inside a composite under a clip glyph as `fill` of the whole clip. The fork
   filled the clip box's font-unit rectangle with no transform, so away from
   the origin the fill missed the glyph and drew nothing. The fill area is now
   kept in device space: the outermost clip box under its transform, or ±100,000
   font units under the glyph's transform when the glyph has none. It also
   bounds the blend layers.

Pins: the fork's `vello_research_tests/tests/colr_composite_sweep.rs` and
`colr_spec_coverage.rs` (#3592) check pixels on the GPU and through the CPU
shaders against Chrome: sweeps through a bare fill, under a brush transform,
from a start angle, repeated and reflected; all 15 blend modes; and clip
boxes inside their clip glyph, nested (one crossing the other), absent, far
from the origin and on a glyph drawn rotated and scaled. They use
`assets/rinch_colr_test`, a byte-for-byte copy of `RinchColrTest.ttf`
(`make_colr_font.py` lists its glyphs; regenerate it here and copy it
there). rinch's `tests/it/gpu_colr_glyphs_3153.rs` (release tier, lavapipe)
checks the GPU painter against the software painter on every one of those
glyphs, to one tolerance, and against Chrome. What still differs on purpose:
the software painter scales the whole glyph by the text colour's alpha, and
Vello does not apply it to palette layers (`paint-and-damage.md`, "Colour
glyphs on the software painter"). Known difference: a graph nested about 60
layers deep overflows Vello's blend-stack spill buffer, which never grows past 2^20
words, so the frame is not drawn (three composites deep is enough at 1080p
for a glyph with no clip box; `ink/colr.rs` vouches for two).

**Gradients at pixel centres (#3564, joeleaver/vello-fork#27).** Vello's
fine shader (`fine.wgsl`) evaluated linear, radial and sweep gradients at
each pixel's top-left corner, half a pixel from where CSS, Chrome and
tiny-skia evaluate them; its image arm had moved to the centre in Vello 0.9.
rinch made up for it by moving each gradient brush half a device pixel
up-left (`vello_painter::centre_sampling`, #1798), but only for its own
`fill`s: a COLR glyph's gradients (drawn by the fork's `DrawColorGlyphs`)
stayed half a pixel off, 5-6 levels on steep ramps. The fork now samples
gradients at `xy + 0.5`, and `VelloPainter::fill` draws a gradient with the
shape's transform alone. `centre_sampling` remains for the split-layer
compositor's own shader, which still looks at the corner. The fork's
`gradient_pixel_centres.rs` holds every pixel of a linear, radial and sweep
gradient to its centre's colour; rinch's `gpu_gradient_mask_1798`,
`gpu_conic_gradient_2719` and `gpu_backdrop_2719` fail if the shift and the
fix are both applied. `CMD_BLUR_RECT` moved to the centre too
(joeleaver/vello-fork#28, #3594), held by the fork's
`blurred_rect_pixel_centres.rs` (a blurred rect centred on a pixel corner
mirrors itself across it). rinch does not draw through it: its box shadows
are its own.

**Coinciding sweep angles (#3593, joeleaver/vello-fork#28).** Vello encoded a
sweep whose start and end angles are under 1/2^15 turn apart as transparent,
so a COLR glyph with one (skrifa passes it on for `pad` only) drew nothing
where Chrome and the software painter draw a hard stop. The fork's
`vello_encoding::degenerate_sweep` now encodes it as Skia's `MakeSweep`
does: under `pad` with the end angle past 0, the stops (0, first),
(1, first), (1, last) over 0 to the end angle; under `pad` otherwise, the
last colour; under `repeat` or `reflect`, the colour line's average colour.
The hard stop at 1 needed the ramp's last sample to be the last stop's
colour (`make_ramp` gave the first stop at 1, so a padded gradient ending in
a hard stop never drew its last colour). `ink/colr.rs` dropped its minimum
sweep span with it: such a glyph is vouched for and inked. Pins: the fork's
`degenerate_sweep.rs` and `colr_spec_coverage.rs` (`sweep_flat`, U+E12F,
against Chrome), and `sweep_flat` in rinch's `gpu_colr_glyphs_3153`.

**Edges from far outside the target (#4013, joeleaver/vello-fork#32).**
`path_count.wgsl` packs a segment's index within its line into 16 bits, beside
its slot in its tile, and `path_tiling.wgsl` reads both back. The index counted
tiles from the line's top end, so an edge that starts more than 65536 tiles (a
million pixels) above or beside the target spilled into the slot: its segment
was written to a wrong place or nowhere, and the tile column or row the edge
crosses showed whatever its slot held before. `clip_shape` makes such edges for
every clip on one axis (`AXIS_UNBOUNDED`, 10,000,000 px each way). Which frames
showed it depended on what the segment buffer still held, so a whole frame could
be right and a partial one not. Both shaders now count from the first step that
can be in the path's tiles (`line_first_step`, `shared/segment.wgsl`). Pins: the
fork's `long_lines.rs`, and rinch's `embed_clip_tiles_4013.rs`.

**Hard stops where they are (#3613, joeleaver/vello-fork#29).** The fine
shader read a gradient's colour from the ramp sample nearest the pixel's place
on the colour line, `round(t * 511)`, so a hard stop changed colour halfway
between two samples. That is up to half a sample (1/1022 of the line) from
where it is. A hard stop at 1 took the last colour 0.1% early: at 89.91° for
a 90° sweep. On a 1024px `linear-gradient(to right, red 0%, red 100%, blue
100%)` the last pixel was blue where Chrome draws it red.

- **The fix.** Each ramp row is now 1024 texels: the 512 samples, then one
  hard-stop texel per sample. `make_ramp` marks a hard stop (stops sharing an
  offset) in the sample whose reach holds it: RGB says where, as a 24-bit
  fraction, and alpha says which side the sample's colour is on.
- **The shader.** Its `ramp_texel` serves all three gradient arms. A pixel on
  the other side of the mark reads the neighbouring sample on that side.
- **The flag.** Bit 2 of the draw's index word says whether a ramp has a
  mark, so a ramp without one still costs one texture load.
- **The colour at a stop.** A sample's colour at a hard stop's own offset is
  the colour after it, as Skia's is.
- **The limit.** A mark is skipped if another hard stop lies between it and
  that neighbour (review of #29: two marks either side of a half sample drew
  red, blue, red, blue). So a band narrower than a sample between two hard
  stops can be drawn narrower than it is, or dropped, but never out of order.
- **Pins.** The fork's `gradient_hard_stops.rs` (linear, radial and sweep, and
  close hard stops) and `ramp_cache`'s unit tests. In rinch,
  `gpu_gradient_hard_stops_3613` holds three 1024px boxes (a linear gradient
  ending on a hard stop, one with a hard stop at 30%, and a conic with one at
  25%) to Chrome 159's pixels on both painters, exactly.
  `gpu_gradient_extend_3625` (#3625) holds the rest of the shader's paths to
  Chrome 159: hard stops under `repeat` (CSS repeating linear and radial
  gradients, both painters) and `reflect` (linear and concentric radial Vello
  scenes), and in two-point radials, one ending on a point (`RAD_GRAD_SWAPPED`,
  read as `1 - t`), one between two circles, and one from a focal point. Each
  is a 2048x128 strip, red and blue between four hard stops, compared exactly
  except within 0.02px of a stop, where Chrome's own two-point radials stray
  by up to 0.0117px. Each strip has at least 150 pixels (and 150 in a
  repeated or mirrored period) that the nearest sample draws the other
  colour, and with `ramp_texel`'s marks turned off every GPU case failed.
  Chrome's page is `gpu_gradient_extend_3625.html` beside the test.
  `gpu_gradient_focal_outside_3748` (#3748) holds, the same way, the radials
  whose focal point is outside the end circle (the shader's `radius < 1.0`
  branch, `less_scale` both ways, and the unpainted rest outside the cone,
  white) or on it (`RAD_GRAD_KIND_FOCAL_ON_CIRCLE`, a half-plane), also
  skipping 0.02px about the cone's edge. Chrome is exact on those strips
  (one pixel 0.00001px from a stop), but strays by up to 0.37px with the
  focal-outside axis tilted and by 1.1px from the circle of radius 400 about
  (600, 64) to the one of radius 100 about (1400, 64), so the strips keep a
  level axis where it is exact; check Chrome again before changing one.
  With the marks off all four failed, and with `is_valid`'s `t >= 0.0` or
  `less_scale`'s sign broken the strips those reach failed. The modules run
  in `test-gpu (lavapipe)`; until #3625 neither of the first two did, and
  `the_release_tier_runs_every_gpu_module` (`tests/it/main.rs`) now fails on
  a `gpu_*` module `release.yml` does not name.

**Porter-Duff composites held to Chrome (#3600).** `ink/colr.rs` vouches for
`src`, `dest`, `src_atop`, `dest_atop`, `plus`, `dest_over` and `clear`
(#3565). The fixture face has a glyph for each (U+E131 to U+E137): a blue
source at alpha 0.6 over a partly overlapping red backdrop at alpha 0.8,
which the fork's `colr_spec_coverage.rs` holds to Chrome and
`gpu_colr_glyphs_3153` holds to the software painter and to Chrome.

**Downstream apps copy nothing for Vello**, and delete the five wgpu-fork
patch lines they used to copy. On a Vello bump, rebase the commits onto the new
tag (or go back to crates.io if upstream behaves the same), move the pinned rev,
and rerun the pins.

### Bounds signals on the web (#1781)

`NodeHandle::bounds_signal()` registers in `rinch_core::reactive::bounds`
and, for a new entry, calls `DomLayout::watch_bounds` (default no-op: desktop
refreshes every registered node after each layout, `RinchApp::refresh_bounds_signals`).
`WebDocument::watch_bounds` hands the element to `rinch-web/src/bounds.rs`, which
while anything is watched holds one `ResizeObserver` over the watched elements,
a `MutationObserver` on the document (subtree, child list, attributes, text),
a window `resize` listener, capturing document `scroll`, `load`,
`transitionend` and `animationend` listeners and a `document.fonts`
`loadingdone` listener. Each only schedules one `requestAnimationFrame`
refresh, which measures the connected watched elements with
`getBoundingClientRect()` under its own borrow and then publishes through
`update_bounds_signals` with no borrow held. The refresh drops elements whose
signals are all gone (`registered_bounds_nodes`) and, once none is left,
disconnects the observers and removes the listeners, so a page with no bounds
signal pays nothing; `WebDocument`'s `Drop` forgets its document's elements.
A disconnected element is not measured and its signal keeps its value.
`bounds_signal()` asks for the watch on **every** call (a repeat is one lookup):
a first call made while the document is borrowed cannot reach the backend, and
the next call starts it. Not seen: a `:hover` rule that moves a box without
resizing it, the middle frames of a transition that moves one, and a DOM write
or scroll inside a shadow root (an island mounted in one) — the
`MutationObserver` and the `scroll` listener are on `document`; the element's
own resize is still seen. A change reaches the signal one frame after it
happens (the observers report after layout; the refresh is the next frame),
where desktop's refresh lands in the frame that paints it. While anything is
watched, every DOM write in the page makes a mutation record and asks for a
refresh (at most one per frame). Pins:
`rinch-web/tests/it/document/bounds_signal_1781.rs` (Chrome 155, Firefox 155).

**On desktop a subscriber's write is laid out in the frame that woke it**
(#1764). `RinchApp::resolve_and_repaint` and `resize_layout` follow
`refresh_bounds_signals` with `settle_bounds_writes`: while the document has a
change its layout does not show (`dirty_nodes`, `styles_dirty`,
`DomLayout::layout_pending`), it lays out again and publishes the bounds
again, at most `BOUNDS_SETTLE_PASSES` (3) times (a `debug!` line says when the
cap is hit); a subscriber that never settles carries on next frame, as every
one did before. Each pass runs the frame's own post-layout work
(`RinchApp::after_layout`: owed scrolls, the editor's virtualization and
caret/selection/margin overlay pass, clamped-scroll events), so a subscriber's
write that re-wraps an editor leaves no overlay measured against the layout
before it. So a placement written
from a measurement (a dropdown kept inside the viewport, the #529 spacer) is
never painted at its old geometry. The cost is a layout per pass, only in a
frame where a subscriber wrote. `mount_component`'s own layout is published
the same way when anything is registered (#4009): it leaves nothing dirty, so
in an idle app no later frame would. Those passes apply no
`scroll_into_view` / `scroll_to_fraction` (`hold_scroll_requests`, #4011): a
request made while mounting waits in the queue for the first frame, by when the
window may have another size than it asked for. The size at mount is a guess, so
a reader must not act on it once and for all: the graph canvas's `fit_on_mount`
follows the size until the canvas is pressed or the view or the graph changes. Pins:
`rinch/src/app/tests/dropdown_viewport_1764_tests.rs`,
`app/tests/inline_menu_spacer_529_tests.rs`.

The registry is a `BTreeMap` keyed by `(doc_key, node_id)` (one document is
a range); the web state and both refreshes look rects up in hash maps, so no
step is quadratic in the number of watched nodes. Entries are shared per
`(doc_key, node_id, owner)` (`current_owner()`, `None`
for app lifetime): a repeated call from one owner returns the same signal and
registers nothing; another owner gets its own, because the signal belongs to
the scope that made it and is freed with it. `registered_bounds_nodes` lists
each node once. Pins: `rinch-core` `reactive::bounds::dedupe_tests_1781`,
`rinch` `app::tests::layout_notification_tests::repeated_bounds_signal_calls_share_one_signal`.
