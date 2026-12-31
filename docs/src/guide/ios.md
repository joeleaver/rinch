# iOS

An iOS app is the same `App` as a desktop one, run by the same window shell
(the `windowing` feature) on winit's UIKit backend. Support is new: it draws,
scrolls, takes taps, typing and the clipboard, and has been run on the iOS
simulator only.

`examples/hello-ios` is a whole app with the script that bundles it.

## Dependencies

Leave the default features off: `desktop` adds native menus, which iOS does not
have.

```toml
[target.'cfg(target_os = "ios")'.dependencies]
rinch = { version = "0.1", default-features = false, features = [
    "windowing",
    "components",
    "theme",
    "clipboard",
] }
```

`main` is an ordinary `main`. `App::run` does not return on iOS.

## Building for the simulator

You need Xcode and the Rust target of the simulator (`aarch64-apple-ios-sim` on
an Apple silicon Mac, `x86_64-apple-ios` on an Intel one):

```bash
rustup target add aarch64-apple-ios-sim
examples/hello-ios/run-sim.sh
```

An iOS app is a folder: the binary and an `Info.plist` naming it. The script
builds, makes the folder, signs it ad hoc and starts it. The `Info.plist` needs
a `UILaunchScreen` entry, or iOS runs the app letterboxed.

## The safe area

The document covers the whole screen, under the status bar, the Dynamic Island
and the home indicator. Pad what must stay clear of them:

```rust
use rinch::prelude::*;

#[component]
fn screen() -> NodeHandle {
    rsx! {
        div {
            style: {|| {
                let safe = safe_area_insets();
                format!(
                    "padding: {}px {}px {}px {}px;",
                    safe.top, safe.right, safe.bottom, safe.left
                )
            }},
            "Clear of the notch"
        }
    }
}
```

`safe_area_insets` is reactive: rotating the phone runs the closure again. CSS
`env(safe-area-inset-*)` is always zero.

## Dark mode

`rinch::color_scheme()` and a theme that follows it take the phone's appearance,
and change with it while the app runs.

## Touch

| The finger | Becomes |
|---|---|
| lifts without moving | a click |
| moves | a scroll, which coasts after the lift |
| stays still for half a second | a right click (`oncontextmenu`) |

One finger at a time. A `RenderSurface` sees these clicks and wheels, not the
fingers themselves.

## Not there yet

- File dialogs (`file-dialogs`), images on the clipboard, menus, the tray,
  notifications and global hotkeys.
- Moving content out from under the on-screen keyboard.
- Marked text, which Japanese, Chinese and Korean keyboards compose with.
