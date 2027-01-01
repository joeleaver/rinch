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

## The on-screen keyboard

The keyboard covers the bottom of the document; the layout does not change for
it. What rinch does on its own is keep the focused field in sight: when the
keyboard comes or grows, or focus moves, it scrolls the boxes around the field
by as much as is missing, and for a field too tall for the room, or an editor,
it does that for the caret. A page with nothing left to scroll moves up as a
whole. A field already in sight moves nothing, and hiding the keyboard puts
back what its coming moved, unless the user has scrolled since. A tap outside
the field hides it.

Something that must stay above the keyboard, such as a bar at the bottom, makes
room by `keyboard_inset()`, how much of the window's bottom the keyboard covers:

```rust
div {
    style: {|| format!(
        "position: fixed; left: 0; right: 0; bottom: {}px;",
        keyboard_inset() + safe_area_insets().bottom,
    )},
    "Send"
}
```

- It is reactive, in CSS pixels, and zero with no keyboard, a hardware one or an
  iPad's floating one. On every other platform it is always zero.
- It counts from the window's edge, home indicator included, so
  `safe_area_insets().bottom` is zero while the keyboard is up and the sum above
  is right either way.
- Pad a list by it to let its last rows be scrolled out from under the keyboard.
- A `position: fixed` box is the app's to move; scrolling does not.

### Which keyboard

A field asks for its keyboard with the attributes a browser reads, on an
`input` or a `textarea`:

```rust
input { "type": "email", enterkeyhint: "next", placeholder: "Email" }
input { inputmode: "decimal", placeholder: "Tempo" }
textarea { autocapitalize: "none", autocorrect: "off", spellcheck: "false" }
```

| Attribute | What it does |
|---|---|
| `inputmode` | `numeric`, `decimal`, `tel`, `email`, `url` or `search`; any other is the plain keyboard |
| `type` | `email`, `url`, `tel` and `number` bring theirs when there is no `inputmode`; `password` is secure entry |
| `enterkeyhint` | the Return key: `done`, `go`, `next`, `search`, `send`. It changes the key's look, not what it does. Without one, `type="search"` has Search and an `input` with an `onsubmit` has Go |
| `autocapitalize` | `none`/`off`, `sentences`/`on` (the default), `words`, `characters` |
| `autocorrect` | `off` for none, and for quotes, dashes and double spaces as typed |
| `spellcheck` | `false` for none |

An `email`, `url` or `password` field has no capitals, corrections or spelling
whatever it says. The text components pass `inputmode` on, and not the others.

### What the keyboard can do

Corrections, predictions, emoji, and keyboards that compose (Japanese, Chinese,
Korean) work in `input`, `textarea` and the rich-text editor. A composition is
underlined at the caret and is not in the field's value until it is chosen, as
on the desktop, so `oninput` does not see it. Moving to another field keeps
what was composed.

The keyboard reads the field's text to make its suggestions. In the rich-text
editor it reads the paragraph the caret is in. From a component that handles
its own text (`FocusEntry::on_ime`) it knows only what was typed, so it corrects
nothing there.

## Dark mode

`rinch::color_scheme()` and a theme that follows it take the phone's appearance,
and change with it while the app runs.

## Touch

| The finger | Becomes |
|---|---|
| lifts without moving | a click |
| moves | a scroll, which coasts after the lift |
| stays still for half a second | a right click (`oncontextmenu`), or the edit menu on text |

One finger at a time. A `RenderSurface` sees these clicks and wheels, not the
fingers themselves.

### Selecting text

In an `input`, a `textarea` and the rich-text editor:

- A long press or a double tap selects a word, and a third tap the paragraph. A
  password is selected whole.
- The selection has the system's two handles, with the magnifier (iOS 17) over
  the one being dragged. A drag past the field's edge scrolls it.
- iOS's edit menu opens for a new selection, and for a tap on the selection or
  on the caret: Cut, Copy, Paste, Select All, as far as each applies. A password
  has no Cut or Copy. Pasting from it does not ask for permission, which
  `rinch::clipboard::paste_text` may.
- Holding the space bar and dragging moves the caret.

An `oncontextmenu` on the field or around it takes the long press instead, as
everywhere. A read-only field, and any field before iOS 16, has rinch's own
text menu.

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
- The edit menu and handles in read-only text, and its other items: spelling
  suggestions, Look Up, Translate.
- Passwords and one-time codes offered above the keyboard (`autocomplete`).
