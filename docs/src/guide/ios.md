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

## Files

The `file-dialogs` feature gives [`FilePicker`](./platform.md#files-from-the-user-web-and-desktop)
and [`save_bytes`](./platform.md#saving-a-files-bytes), over the system's
document picker. The path-based `rinch::dialogs` is not there: an iOS app
cannot keep a path to a file outside its container.

```rust
use rinch::file::{FileAnswer, FilePicker, save_bytes};

button {
    onclick: move || {
        FilePicker::new()
            .add_filter("PDF", &["pdf"])
            .try_open(move |answer| match answer {
                FileAnswer::Chosen(files) if files[0].size() > LIMIT => {
                    status.set("Too big".into());
                }
                FileAnswer::Chosen(files) => files[0].read(move |bytes| { /* … */ }),
                FileAnswer::Cancelled => {}
                FileAnswer::Failed(e) => status.set(e.to_string()),
            });
    },
    "Open…"
}
button {
    onclick: move || save_bytes("notes.txt", notes(), move |answer| { /* … */ }),
    "Save…"
}
```

- **Files opened are copies.** iOS downloads a file that is in iCloud only, and
  hands the app a copy of it. The copy is deleted with the last clone of its
  `LocalFile`, and `path()` is `None`: read the bytes and keep those.
- **A filter's extensions** become the system's file types, so `jpg` offers
  `.jpeg` files too. The filters' names and `set_title` are not shown.
- **One dialog at a time.** A second one asked for while the first is up is
  `Failed` (`ErrorKind::ResourceBusy`), and so is one with no window to show it
  from. Swiping the sheet away is `Cancelled`.
- No `Info.plist` entry or permission is needed. An app that wants its own
  Documents folder in Files sets `UIFileSharingEnabled` and
  `LSSupportsOpeningDocumentsInPlace`.

## Not there yet

- Picking a folder, message dialogs, images on the clipboard, menus, the tray,
  notifications and global hotkeys.
- Moving content out from under the on-screen keyboard.
- Marked text, which Japanese, Chinese and Korean keyboards compose with.
