# Getting Started

From zero to window in about ninety seconds.

## Prerequisites

- **Stable Rust**, edition 2024. Rinch itself is built and tested with the one
  version its `rust-toolchain.toml` names (1.99.0 today); no nightly feature is
  needed.
- A C/C++ compiler (Stylo has native dependencies)
- On Linux: `libfontconfig-dev` and `pkg-config` (for font discovery)

Building the repository's own examples needs more. `ui-zoo-desktop` and
`video-call` use real-time audio and video (rinch-rtc's `media` feature:
H.264 and Opus, built from source, which needs cmake), so on Debian or
Ubuntu they also need `libclang-dev` (bindgen, for the camera bindings) and
`libasound2-dev` (audio); `nasm` is optional (openh264's assembly). VP8 is
opt-in (rinch-rtc's `media-vp8`, which neither example turns on) and needs
`libvpx-dev` as well. rinch-rtc's tests and
`cargo clippy --workspace --all-targets` also need `libssl-dev`, for the
test-only interop peer, which links the system OpenSSL.

## Create a Project

```bash
cargo new my-app
cd my-app
```

## Add Rinch

```toml
# Cargo.toml
[dependencies]
rinch = { git = "https://github.com/joeleaver/rinch.git", features = ["desktop", "components", "theme"] }
```

**What the features do:**
- `"desktop"` — windowing, event loop, software renderer and the native menus. Required for desktop apps: it is `"windowing"` and `"native-menus"` together.
- `"windowing"` — `"desktop"` without the native menus: an app that never shows an OS menu bar (a layer-shell panel, a borderless overlay, a game) takes this with `default-features = false`, and on Linux and the BSDs links no GTK 3. A `Menu` set on its window is the in-document bar on every platform (see [Menus](menus.md#without-native-menus)).
- `"native-menus"` — the OS menu bar (Windows, macOS) and the menus a tray shows, through muda; implies `"windowing"`. On Linux and the BSDs muda links GTK 3.
- `"components"` — the 60+ component library (Button, TextInput, Modal, etc.).
- `"theme"` — CSS variable generation, color palettes, dark mode. Auto-enabled by `"components"`.
- `"gpu"` — adds GPU rendering via Vello/wgpu beside the software renderer; the window uses the GPU and falls back to software when it will not start or is only a software driver such as lavapipe (see [Rendering Backends](windows.md#rendering-backends)). It is `"desktop"` and `"gpu-renderer"` together, and **on by default**: the dependency above has it.
- `"gpu-renderer"` — the same GPU renderer on `"windowing"` alone, with no native menus. Optional.
- `"clipboard"` — clipboard read/write. Optional.
- `"file-dialogs"` — native open/save dialogs. Optional.

`desktop` and `gpu` are rinch's default features. For a software-only build,
which is smaller (31.4 MB against 39.3 MB for a stripped hello-world
release binary), builds faster (its release build is about 276 s shorter than
the GPU build's) and opens no GPU device (a good fit for a small
tool), turn the defaults off and name `desktop` yourself:

```toml
rinch = { git = "https://github.com/joeleaver/rinch.git", default-features = false, features = ["desktop", "components", "theme"] }
```

A GPU build can also be kept off the GPU at run time, with
`RINCH_RENDERER=software` or `App::renderer(Renderer::Software)`.

**No `[patch]` lines are required.** rinch depends on crates.io wgpu 30, on Vello
0.11 from `joeleaver/vello-fork`, on winit 0.31.0-beta.4 from
`joeleaver/winit-fork` and on Stylo 0.22.0 from `joeleaver/stylo-fork`, each
fork at a pinned rev, as ordinary dependencies, so an app copies no patch for
any of them. One line is optional: `rinch-html`'s `css-inline` depends on
crates.io's `selectors` 0.41, so without it your build compiles `selectors`
and `servo_arc` twice (no type crosses between the two copies, so nothing
breaks). To build them once, copy rinch's own entry, with the rev from
rinch's root `Cargo.toml`:

```toml
[patch.crates-io]
selectors = { git = "https://github.com/joeleaver/stylo-fork", rev = "7456f6cbb3141d8c5c0e019a765eb800c1f23a77" }
```

Delete any other old `[patch.crates-io]` lines: those for winit (`winit`, `winit-core`, `winit-common`, `winit-wayland`,
`winit-x11`, `dpi`) and for wgpu (`wgpu`, `wgpu-core`, `wgpu-hal`,
`wgpu-types`, `naga`): the winit ones now point Cargo at a branch rinch no
longer uses. Use `rinch::wgpu` and `rinch::vello` rather than a `wgpu`/`vello`
dependency of your own, so the versions never drift; add `wgpu = "30"`
yourself only to turn on an extra feature (e.g. `webgpu`), and Cargo unifies
it with rinch's.

## Write Your App

```rust
use rinch::prelude::*;

#[component]
fn app() -> NodeHandle {
    let count = Signal::new(0);

    rsx! {
        Stack { gap: "md", p: "xl",
            Title { order: 1, "Hello, Rinch!" }
            Text { color: "dimmed", "Your first app. It only goes up from here." }

            Group { gap: "sm",
                Button { onclick: move || count.update(|n| *n += 1), "+" }
                Button { variant: "outline", onclick: move || count.set(0), "Reset" }
            }

            Text { size: "xl", {|| format!("Count: {}", count.get())} }
        }
    }
}

fn main() {
    App::new(app)
        .title("My App")
        .size(800, 600)
        .theme(ThemeProviderProps {
            primary_color: Some("cyan".into()),
            ..Default::default()
        })
        .run();
}
```

## Run It

```bash
cargo run --release
```

> **Always use `--release`** for running apps. Debug mode is slow because Stylo and Parley do serious work. Release builds are fast.

You should see a window with a title, description, two buttons, and a count that updates when you click "+".

## What Just Happened

1. `#[component]` injected a `__scope: &mut RenderScope` parameter. You never see it, but `rsx!` needs it.
2. `rsx!` built a DOM tree: created elements, set attributes, wired event handlers.
3. `{|| format!("Count: {}", count.get())}` created an Effect that reads `count` and updates a text node. When `count` changes, that closure re-runs and updates *only that text node*.
4. `App::new(app)…run()` opened a window, loaded theme CSS, mounted the component, and started the event loop. `App` is the one entry point: every startup option — title, size, theme, menu bar, window props, GPU device — is a method on it, and they all compose.

Your `app` function ran exactly once. It will never run again. The closures handle everything from here.

## What's Next

- [RSX Syntax](./rsx-syntax.md) — The full macro syntax: elements, attributes, events, control flow.
- [State Management](./hooks.md) — Signals, Memos, Stores, Context.
- [Components](./components.md) — The full component library.
- [Theming](./theming.md) — Colors, dark mode, CSS variables.
- [Writing Components](./writing-components.md) — Build your own.
- [WASM](./wasm.md) — Run in the browser: the same `App` chain runs there through `rinch_web::AppExt`.
